//! A recording's blocks of dynamic descriptor slots ([`slot_blocks`]): a
//! list takes the slots its tables are made in from the heap a block at a
//! time, and hands them out to its tables itself, without the heap's lock.

/// A range of dynamic slots as a list holds it until it has run: the title
/// heap, its host heap's identity, the first slot and the count, as
/// `crate::descriptor::release_dynamic` takes them.
pub(crate) type Range = (usize, u64, u32, u32);

/// The slots of a recording's first block. Each block after it holds twice
/// as many as the one before, up to [`MOST`]: a list of a few tables holds
/// few slots it does not use, and one of thousands asks the heap seldom.
pub(crate) const FIRST: u32 = 64;

/// The most slots a block holds. A table of more than half as many is asked
/// of the heap on its own, as without blocks.
pub(crate) const MOST: u32 = 1024;

/// Whether a list takes its tables' dynamic slots a block at a time
/// (`VICTORY_SLOT_BLOCKS=1`; off by default; `VICTORY_AB` can name it).
///
/// Without it, every table a draw makes afresh takes its slots from the
/// heap on its own: the heap's one mutex, and a linear search from a cursor
/// of a `Vec<bool>` of 262,144 slots (`HostHeap::dynamic`,
/// `crates/victory-gpu/src/descriptor/host.rs:3413-3460`). A frame asks for
/// up to 16,000 tables (the note on `host::DYNAMIC`), from the eight
/// threads that translate lists, which all wait on that one mutex. The
/// audit's final report, section 4.6 and slice 03 section 3.2, names it
/// among the per-draw costs of the `list` threads (172.7 / 289.8 ms a frame,
/// M) and of the descriptor family with its lock (73 / 121 ms, M).
///
/// With it, a recording takes a block of [`FIRST`] slots, then of twice as
/// many each time up to [`MOST`], and bumps through it with no lock
/// ([`Blocks::slots`]). A recording of 2,000 slots takes the heap's lock 6
/// times for them, against once per table without (D), and gives them back
/// in as few ranges. How much of the 73 / 121 ms that is, is not known
/// (A): `DynamicAsked` and `DynamicNs` of a diagnostics build size it.
///
/// Slots go back to the heap as before: what a list handed out, once it
/// has run. What its last block did not hand out goes back at its close
/// ([`Blocks::finish`]); a block too full for the next table is held whole,
/// its last few slots (fewer than that table's) unused until the list has
/// run. A block the heap has no room for is not asked for again in that
/// recording (one search that fails, at most): its tables are asked for
/// one by one, as without the switch.
#[cfg(windows)]
pub(crate) fn slot_blocks() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_SLOT_BLOCKS") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_SLOT_BLOCKS"))
}

/// Whether any recording has taken a block since the start: until one has,
/// a list's close has no block to give back and takes no lock for it.
static ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether any recording has taken a block since the start.
pub(crate) fn any_taken() -> bool {
    ANY.load(std::sync::atomic::Ordering::Relaxed)
}

/// The block a recording hands its tables' slots out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    /// The title heap and its host heap's identity the slots are of.
    heap: usize,
    id: u64,
    /// The first slot, how many the block holds, and how many of them,
    /// from the first on, are handed out.
    first: u32,
    len: u32,
    used: u32,
}

/// A recording's blocks: the one it hands slots out of, the length of the
/// next it takes, and whether the heap had no room for one.
#[derive(Debug, Default)]
pub(crate) struct Blocks {
    current: Option<Block>,
    /// 0: [`FIRST`].
    next: u32,
    /// The heap had no room for a block: the rest of the recording asks for
    /// its tables one by one.
    refused: bool,
}

impl Blocks {
    /// `n` slots for a table in title heap `heap` (its host heap `id`): the
    /// first's index, out of the block. When the block has no room for
    /// them it joins `held` whole; when it is another heap's it is finished
    /// ([`Blocks::finish`]); either way a new one is taken by `take(len)`
    /// (the heap's `dynamic`).
    ///
    /// `None`: the table is to be asked of the heap on its own (more than
    /// half of [`MOST`] slots, or no room for a block now or earlier in
    /// this recording).
    pub(crate) fn slots(
        &mut self,
        heap: usize,
        id: u64,
        n: u32,
        take: impl FnOnce(u32) -> Option<u32>,
        held: &mut Vec<Range>,
        give_back: impl FnMut(Range),
    ) -> Option<u32> {
        if n == 0 || n > MOST / 2 {
            return None;
        }
        if let Some(block) = &mut self.current
            && (block.heap, block.id) == (heap, id)
            && block.len - block.used >= n
        {
            let first = block.first + block.used;
            block.used += n;
            return Some(first);
        }
        if self.refused {
            return None;
        }
        // A block too full for this table is held whole with the list's
        // ranges, its last few slots unused until the list has run: a take
        // of the heap's lock fewer. One of another heap is finished.
        match self.current.take() {
            Some(block) if (block.heap, block.id) == (heap, id) => {
                held.push((block.heap, block.id, block.first, block.len));
            }
            other => {
                self.current = other;
                self.finish(held, give_back);
            }
        }
        let len = self.next.max(FIRST).max(n);
        let Some(first) = take(len) else {
            self.refused = true;
            return None;
        };
        ANY.store(true, std::sync::atomic::Ordering::Relaxed);
        self.next = (len * 2).min(MOST);
        self.current = Some(Block { heap, id, first, len, used: n });
        Some(first)
    }

    /// The block is done with: the slots it handed out go to `held`, the
    /// list's ranges given back once it has run; the rest are given back
    /// now (`give_back`), as nothing of the list names them.
    pub(crate) fn finish(&mut self, held: &mut Vec<Range>, mut give_back: impl FnMut(Range)) {
        let Some(block) = self.current.take() else {
            return;
        };
        if block.used > 0 {
            held.push((block.heap, block.id, block.first, block.used));
        }
        if block.used < block.len {
            give_back((block.heap, block.id, block.first + block.used, block.len - block.used));
        }
    }

    /// The recording is over and all the list holds goes back now (it has
    /// run, or is reset or released): the whole block joins `held`, and the
    /// next recording starts again from a block of [`FIRST`].
    pub(crate) fn end(&mut self, held: &mut Vec<Range>) {
        if let Some(block) = self.current.take() {
            held.push((block.heap, block.id, block.first, block.len));
        }
        *self = Blocks::default();
    }

    /// Whether there is a block to finish.
    pub(crate) fn is_empty(&self) -> bool {
        self.current.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A heap's dynamic slots as `HostHeap::dynamic` and `release` keep
    /// them: a run of free slots found from a cursor, and a count of slots
    /// taken.
    struct Heap {
        taken: Vec<bool>,
        cursor: usize,
        /// Of each slot: the table (a number) that has it now, if one does.
        owner: Vec<u32>,
    }

    impl Heap {
        fn new(slots: usize) -> Self {
            Heap { taken: vec![false; slots], cursor: 0, owner: vec![0; slots] }
        }

        /// `n` consecutive free slots from the cursor on, then from the
        /// start.
        fn take(&mut self, n: u32) -> Option<u32> {
            let n = n as usize;
            let end = self.taken.len();
            // (A run cannot wrap past the end.)
            let (mut run, mut last) = (0, usize::MAX);
            for at in (self.cursor..end).chain(0..self.cursor) {
                if at != last.wrapping_add(1) {
                    run = 0;
                }
                last = at;
                run = if self.taken[at] { 0 } else { run + 1 };
                if run == n {
                    let first = at + 1 - n;
                    self.taken[first..=at].fill(true);
                    self.cursor = (at + 1) % end;
                    return Some(first as u32);
                }
            }
            None
        }

        fn give_back(&mut self, (_, _, first, n): Range) {
            for slot in first..first + n {
                assert!(self.taken[slot as usize], "slot {slot} given back while free");
                assert_eq!(self.owner[slot as usize], 0, "slot {slot} given back while table {} has it", self.owner[slot as usize]);
                self.taken[slot as usize] = false;
            }
        }

        fn free(&self) -> usize {
            self.taken.iter().filter(|t| !**t).count()
        }
    }

    /// A list as `crate::draw::State` keeps what it took: its blocks, its
    /// ranges held until it has run, and its tables (first slot, count,
    /// number).
    #[derive(Default)]
    struct List {
        blocks: Blocks,
        held: Vec<Range>,
        tables: Vec<(u32, u32, u32)>,
        closed: bool,
    }

    fn next(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// A table of `n` slots for `list`, as `crate::draw::State` asks for
    /// one: from its blocks, else of the heap on its own. Each slot is
    /// marked as the table's: one another table has is a slot handed out
    /// twice.
    fn table(heap: &mut Heap, list: &mut List, which: usize, n: u32, number: u32) -> bool {
        let id = 7;
        let first = {
            let List { blocks, held, .. } = list;
            let mut back = Vec::new();
            let got = blocks.slots(which, id, n, |len| heap.take(len), held, |r| back.push(r));
            for r in back {
                heap.give_back(r);
            }
            got.or_else(|| {
                let first = heap.take(n)?;
                list.held.push((which, id, first, n));
                Some(first)
            })
        };
        let Some(first) = first else { return false };
        for slot in first..first + n {
            let was = std::mem::replace(&mut heap.owner[slot as usize], number);
            assert_eq!(was, 0, "slot {slot} handed out to table {number} while table {was} has it");
            assert!(heap.taken[slot as usize], "slot {slot} handed out while the heap has it free");
        }
        list.tables.push((first, n, number));
        true
    }

    /// The list is closed: what its block did not hand out goes back.
    fn close(heap: &mut Heap, list: &mut List) {
        let List { blocks, held, .. } = list;
        let mut back = Vec::new();
        blocks.finish(held, |r| back.push(r));
        for r in back {
            heap.give_back(r);
        }
        list.closed = true;
    }

    /// The list has run: its tables are done with, and every range it holds
    /// goes back.
    fn done(heap: &mut Heap, list: &mut List) {
        for &(first, n, number) in &list.tables {
            for slot in first..first + n {
                assert_eq!(std::mem::replace(&mut heap.owner[slot as usize], 0), number);
            }
        }
        list.tables.clear();
        list.blocks.end(&mut list.held);
        for r in list.held.drain(..) {
            heap.give_back(r);
        }
    }

    /// Lists recorded side by side, some closed and run, some reset while
    /// recording, with tables of a few slots, now and then one too big for
    /// a block, now and then of another heap, and a heap that runs full: no
    /// slot is ever two tables' at once, a slot is never given back twice
    /// or while a table has it, and once every list is done every slot is
    /// free again.
    #[test]
    fn a_slot_is_one_tables_at_a_time_and_all_come_back() {
        for slots in [2048usize, 4096] {
            let mut heap = Heap::new(slots);
            let mut seed = 0x2545_F491_4F6C_DD1D_u64 ^ slots as u64;
            let mut lists: Vec<List> = (0..6).map(|_| List::default()).collect();
            let (mut number, mut refused, mut from_blocks) = (0u32, 0u32, 0u32);
            for round in 0..20_000 {
                let l = (next(&mut seed) % lists.len() as u64) as usize;
                let list = &mut lists[l];
                match next(&mut seed) % 100 {
                    0..=84 if !list.closed => {
                        let n = match next(&mut seed) % 50 {
                            0 => MOST / 2 + 1 + (next(&mut seed) % 600) as u32,
                            1 => MOST / 2,
                            _ => 1 + (next(&mut seed) % 16) as u32,
                        };
                        let which = if next(&mut seed).is_multiple_of(40) { 2 } else { 1 };
                        number += 1;
                        let blocks_before = list.blocks.current;
                        if !table(&mut heap, list, which, n, number) {
                            refused += 1;
                        } else if blocks_before.is_some_and(|b| b.heap == which && b.len - b.used >= n) {
                            from_blocks += 1;
                        }
                    }
                    85..=92 if !list.closed => close(&mut heap, list),
                    _ => {
                        // Run (if closed) or reset (if not): all goes back.
                        done(&mut heap, list);
                        list.closed = false;
                    }
                }
                // Every slot taken of the heap is a table's, or in a block
                // or range a list holds.
                let mut accounted = vec![false; slots];
                for list in &lists {
                    for &(_, _, first, n) in &list.held {
                        for slot in first..first + n {
                            assert!(!std::mem::replace(&mut accounted[slot as usize], true), "round {round}: slot {slot} held twice");
                        }
                    }
                    if let Some(b) = list.blocks.current {
                        for slot in b.first..b.first + b.len {
                            assert!(!std::mem::replace(&mut accounted[slot as usize], true), "round {round}: slot {slot} in a block and held");
                        }
                    }
                }
                assert_eq!(accounted, heap.taken, "round {round}: slots taken of the heap and slots lists hold differ");
            }
            for list in &mut lists {
                done(&mut heap, list);
            }
            assert_eq!(heap.free(), slots, "every slot is free once every list is done");
            assert!(heap.owner.iter().all(|&o| o == 0));
            assert!(refused > 0, "the heap ran full ({slots} slots)");
            assert!(from_blocks > 1000, "{from_blocks} tables out of blocks");
        }
    }

    /// Blocks grow from [`FIRST`] by doubling to [`MOST`]; a table bigger
    /// than half of [`MOST`] is not taken from one; a refusal ends blocks
    /// for the recording, and `end` begins them again.
    #[test]
    fn blocks_grow_and_stop_at_a_refusal() {
        let mut heap = Heap::new(1 << 16);
        let mut list = List::default();
        let mut lens = Vec::new();
        for number in 1..=4000 {
            let before = list.blocks.current.map(|b| (b.first, b.len));
            assert!(table(&mut heap, &mut list, 1, 3, number));
            let now = list.blocks.current.map(|b| (b.first, b.len));
            if now != before {
                lens.push(now.unwrap().1);
            }
        }
        assert_eq!(lens[..6], [64, 128, 256, 512, 1024, 1024]);
        // Too big for a block: the heap's own, the block unchanged.
        let before = list.blocks.current;
        assert!(table(&mut heap, &mut list, 1, MOST / 2 + 1, 4001));
        assert_eq!(list.blocks.current, before);
        // Handed out from the block, each after the one before.
        let b = list.blocks.current.unwrap();
        let mut blocks = Blocks { current: Some(Block { used: 0, ..b }), ..Blocks::default() };
        let mut held = Vec::new();
        assert_eq!(blocks.slots(1, 7, 5, |_| panic!("no new block"), &mut held, |_| panic!()), Some(b.first));
        assert_eq!(blocks.slots(1, 7, 2, |_| panic!("no new block"), &mut held, |_| panic!()), Some(b.first + 5));
        // Another heap's identity: a new block, the old one finished.
        let mut back = Vec::new();
        assert_eq!(blocks.slots(1, 8, 2, |len| Some(900_000 + len), &mut held, |r| back.push(r)), Some(900_000 + FIRST));
        assert_eq!(held, [(1, 7, b.first, 7)]);
        assert_eq!(back, [(1, 7, b.first + 7, b.len - 7)]);
        // Too full for a table, of the same heap: held whole, nothing given
        // back, and a new block twice as long.
        let fresh = blocks.slots(1, 8, 63, |len| Some(800_000 + len), &mut held, |_| panic!("nothing given back"));
        assert_eq!(fresh, Some(800_000 + 2 * FIRST));
        assert_eq!(held[1..], [(1, 8, 900_000 + FIRST, FIRST)]);
        // Refused: none asked for again until the recording ends.
        let mut blocks = Blocks::default();
        assert_eq!(blocks.slots(1, 7, 2, |_| None, &mut held, |_| panic!()), None);
        assert_eq!(blocks.slots(1, 7, 2, |_| panic!("asked again"), &mut held, |_| panic!()), None);
        blocks.end(&mut held);
        assert_eq!(blocks.slots(1, 7, 2, Some, &mut held, |_| panic!()), Some(FIRST));
        assert_eq!(blocks.slots(1, 7, 0, |_| panic!(), &mut held, |_| panic!()), None);
        // A block that handed nothing out more than its first table.
        let mut held = Vec::new();
        let mut back = Vec::new();
        blocks.finish(&mut held, |r| back.push(r));
        assert_eq!((held, back), (vec![(1, 7, FIRST, 2)], vec![(1, 7, FIRST + 2, FIRST - 2)]));
        assert!(blocks.is_empty());
    }

    /// Lists recorded with blocks on six threads at once, of a host heap's
    /// own books (`HostHeap::dynamic` and `release`): a slot is never two
    /// tables' at a time (each table marks its slots as its own while it
    /// has them), what a block did not hand out goes back at the close, and
    /// once every list has given its slots back all of them are free.
    #[cfg(windows)]
    #[test]
    fn blocks_of_a_host_heap_from_threads_at_once() {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        let Some(heap) = crate::descriptor::host::HostHeap::new(false, 4) else {
            eprintln!("no host descriptor heap; skipped");
            return;
        };
        let (count, all) = (heap.count(), heap.dynamic_free());
        let owner: Vec<AtomicU32> = (0..all).map(|_| AtomicU32::new(0)).collect();
        let from_blocks = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for t in 1..=6u32 {
                let (heap, owner, from_blocks) = (&heap, &owner, &from_blocks);
                scope.spawn(move || {
                    let mut seed = 0x9FB2_1C65_1E98_DF25_u64 ^ u64::from(t) << 24;
                    let give_back = |(_, id, first, n): Range| heap.release(id, first, n);
                    for _ in 0..60 {
                        let (mut blocks, mut held, mut tables) = (Blocks::default(), Vec::new(), Vec::new());
                        for _ in 0..1 + next(&mut seed) % 300 {
                            let n = if next(&mut seed).is_multiple_of(50) { MOST } else { 1 + (next(&mut seed) % 12) as u32 };
                            let first = match blocks.slots(1, heap.id(), n, |len| heap.dynamic(len), &mut held, give_back) {
                                Some(first) => {
                                    from_blocks.fetch_add(1, Relaxed);
                                    Some(first)
                                }
                                None => heap.dynamic(n).inspect(|&first| held.push((1, heap.id(), first, n))),
                            };
                            let Some(first) = first else { continue };
                            for slot in first..first + n {
                                let was = owner[(slot - count) as usize].swap(t, Relaxed);
                                assert_eq!(was, 0, "slot {slot} handed out while a table of thread {was} had it");
                            }
                            tables.push((first, n));
                        }
                        // Closed: the block's rest goes back now.
                        blocks.finish(&mut held, give_back);
                        // Run: the tables are done with, and all goes back.
                        for (first, n) in tables {
                            for slot in first..first + n {
                                assert_eq!(owner[(slot - count) as usize].swap(0, Relaxed), t);
                            }
                        }
                        blocks.end(&mut held);
                        for range in held {
                            give_back(range);
                        }
                    }
                });
            }
        });
        assert_eq!(heap.dynamic_free(), all, "every slot is free once every list has given its slots back");
        assert!(from_blocks.load(Relaxed) > 10_000);
    }
}
