//! The flat map of title addresses to the copies that live as long as the process (build plan of 2026-12-06, part
//! B2; `VICTORY_ADDR_MAP=1`, or `VICTORY_ARCH=new`): a title address to the host buffer, the offset in it, the class
//! and the tier of the copy that holds it, so a bind finds a tier 1 or tier 2 copy without asking the copies'
//! directory (`crate::shadow`).
//!
//! The parts that make such copies register them here (the pieces and mip levels, the in-place regions, the fed
//! heap's buffer; `crate::shadow::hold` registers a copy it can hand out); a bind looks here first. With the switch
//! off every call does nothing and [`lookup`] finds nothing, so the layer works as before.
//!
//! The map is indexed by page of 64 KiB ([`Pages`]). Each page of title memory has a slot naming the ranges that touch
//! it, as a chain of records that never change once written. A read takes no lock: one load of its page's slot, then
//! the records that slot names. A write (rare: a copy made, retired or demoted) takes the writers' lock, writes new
//! records, and stores the slots of the pages it changes one at a time. A read during a write sees its page as it was
//! before the write or as it is after it, never a mix, since a slot names a whole chain.
//!
//! Records are never given back, so a read never meets one that changed under it. A write adds one record for the
//! range it adds and one for each other range on a page that range shares. Past [`RECORDS`] the map forgets every
//! range and takes no more (said once): every bind then takes today's path.

use std::cell::UnsafeCell;
use std::collections::BTreeMap;
use std::mem::MaybeUninit;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicPtr, AtomicU32};
use std::sync::{Mutex, OnceLock};

use crate::tiers::Class;

/// What holds a range of title addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The range's end (exclusive).
    pub(crate) end: u64,
    /// The host buffer holding it: a handle the registering part understands (for a copy `crate::shadow::hold`
    /// registered, the copy's number with the top bit set; else a resource's address, or a GPU address).
    pub(crate) host: u64,
    /// Where the range's start lies in the host buffer.
    pub(crate) offset: u64,
    pub(crate) class: Class,
    pub(crate) tier: u8,
}

/// The size of a page of the map: 64 KiB, the console's page.
const PAGE_SHIFT: u32 = 16;
/// Pages a leaf of slots holds: 65,536 (4 GiB of title addresses, 256 KiB of slots).
const LEAF_SHIFT: u32 = 16;
const LEAF: usize = 1 << LEAF_SHIFT;
/// Title addresses below this are mapped (a process's address space); nothing at or past it is held.
const TOP: u64 = 1 << 47;
/// Leaves: one per 4 GiB below [`TOP`], made at the first range held in it.
const LEAVES: usize = (TOP >> (PAGE_SHIFT + LEAF_SHIFT)) as usize;
/// The longest range held, 16 GiB (262,144 pages): a longer one is not held (said once), and takes today's path.
const LONGEST: u64 = 16 << 30;
/// Records a chunk holds; chunks are made as the records reach them.
const CHUNK: usize = 1 << 10;
/// The most records the map writes (record 0 is none).
pub(crate) const RECORDS: u32 = 1 << 20;

/// A range as a page's chain names it. Never changed once written.
#[derive(Clone, Copy)]
struct Record {
    start: u64,
    entry: Entry,
    /// The next record of the same page's chain (0: none). Always an earlier record, so a chain ends.
    next: u32,
}

type Slot = UnsafeCell<MaybeUninit<Record>>;

/// The page-indexed map (see the module's comment).
pub(crate) struct Pages {
    /// Per 4 GiB of title addresses, its leaf of [`LEAF`] page slots (null until a range there is held): each slot
    /// names the first record of its page's chain (0: nothing on the page).
    leaves: Box<[AtomicPtr<AtomicU32>]>,
    /// The records, [`CHUNK`] to a chunk (null until the records reach it).
    chunks: Box<[AtomicPtr<Slot>]>,
    /// The most records this map writes ([`RECORDS`]; fewer in a test).
    most: u32,
    writer: Mutex<Writer>,
}

// SAFETY: the records (the only part not made of atomics) are written by the writer alone, under its lock, before any
// slot or record naming them is stored with release; they are read only after a slot naming them was loaded with
// acquire (or by the writer), and never written again.
unsafe impl Sync for Pages {}
// SAFETY: as above; the map owns its leaves and chunks.
unsafe impl Send for Pages {}

/// The writers' side of [`Pages`].
struct Writer {
    /// The ranges held, by start, each with the record that names it alone (the last record of its chain on every
    /// page it touches). None overlap.
    ranges: BTreeMap<u64, (Entry, u32)>,
    /// The next record's number.
    records: u32,
    /// Whether the records ran out: nothing is held from then on.
    spent: bool,
}

/// What a write stores: each page it changes, with the first record of the page's new chain (0: none), in page
/// order.
type Stores = Vec<(u64, u32)>;

/// The pages `[at, end)` lies on, as `[first, last)` (`at < end`).
fn pages_of(at: u64, end: u64) -> (u64, u64) {
    (at >> PAGE_SHIFT, ((end - 1) >> PAGE_SHIFT) + 1)
}

/// Says once that ranges are not held, and why.
fn not_held(why: &'static str) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&why) {
        said.push(why);
        tracing::warn!("the address map (VICTORY_ADDR_MAP): {why}; binds of such ranges take today's path (said once)");
    }
}

impl Pages {
    pub(crate) fn new() -> Self {
        Self::with_records(RECORDS)
    }

    /// A map that writes at most `most` records.
    fn with_records(most: u32) -> Self {
        let chunks = (most as usize).div_ceil(CHUNK);
        Pages {
            leaves: (0..LEAVES).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(),
            chunks: (0..chunks).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(),
            most,
            writer: Mutex::new(Writer { ranges: BTreeMap::new(), records: 1, spent: false }),
        }
    }

    fn writer(&self) -> std::sync::MutexGuard<'_, Writer> {
        self.writer.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The range holding all of `[at, at + len)` (a `len` of 0 is 1), if one does: its start and what holds it.
    /// Takes no lock.
    pub(crate) fn find(&self, at: u64, len: u64) -> Option<(u64, Entry)> {
        let end = at.checked_add(len.max(1))?;
        if end > TOP {
            return None;
        }
        let page = at >> PAGE_SHIFT;
        let leaf = self.leaves[(page >> LEAF_SHIFT) as usize].load(Acquire);
        if leaf.is_null() {
            return None;
        }
        // SAFETY: a leaf is `LEAF` slots, made before its pointer was stored, and let go only with the map.
        let mut at_record = unsafe { &*leaf.add(page as usize & (LEAF - 1)) }.load(Acquire);
        while at_record != 0 {
            let record = self.record(at_record);
            if record.start <= at && at < record.entry.end {
                return (end <= record.entry.end).then_some((record.start, record.entry));
            }
            at_record = record.next;
        }
        None
    }

    /// The range holding all of `[at, at + len)`, if one does, and where `at` lies in its host buffer.
    pub(crate) fn lookup(&self, at: u64, len: u64) -> Option<(Entry, u64)> {
        self.find(at, len).map(|(start, entry)| (entry, entry.offset + (at - start)))
    }

    /// Record `n`, named by a slot loaded with acquire, by a record read after one, or by the writer.
    fn record(&self, n: u32) -> Record {
        let chunk = self.chunks[n as usize / CHUNK].load(Acquire);
        // SAFETY: the chunk was made before any record in it was written, and the record before anything naming it
        // was stored; it never changes, and is let go only with the map.
        unsafe { (*(*chunk.add(n as usize % CHUNK)).get()).assume_init() }
    }

    /// Writes `record`: its number, or `None` if the records ran out. The writer's.
    fn add(&self, w: &mut Writer, record: Record) -> Option<u32> {
        let n = w.records;
        if n >= self.most {
            return None;
        }
        let at = &self.chunks[n as usize / CHUNK];
        // (Only the writer stores chunks.)
        let mut chunk = at.load(Relaxed);
        if chunk.is_null() {
            let made: Box<[Slot]> = (0..CHUNK).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
            chunk = Box::into_raw(made).cast();
            at.store(chunk, Release);
        }
        // SAFETY: record `n` lies in this chunk, and nothing names it yet: no reader reads it before a slot or record
        // naming it is stored.
        unsafe { (*chunk.add(n as usize % CHUNK)).get().write(MaybeUninit::new(record)) };
        w.records += 1;
        Some(n)
    }

    /// The slot of `page`, its leaf made if there is none and `make` is set (the writer's).
    fn slot(&self, page: u64, make: bool) -> Option<&AtomicU32> {
        let at = &self.leaves[(page >> LEAF_SHIFT) as usize];
        let mut leaf = at.load(Acquire);
        if leaf.is_null() {
            if !make {
                return None;
            }
            let made: Box<[AtomicU32]> = (0..LEAF).map(|_| AtomicU32::new(0)).collect();
            leaf = Box::into_raw(made).cast();
            at.store(leaf, Release);
        }
        // SAFETY: as in `find`.
        Some(unsafe { &*leaf.add(page as usize & (LEAF - 1)) })
    }

    /// The first record of `page`'s chain as the ranges are now (0: none): a new record for each range on the page
    /// but the last, whose own record ends the chain. `None` if the records ran out.
    fn chain(&self, w: &mut Writer, page: u64) -> Option<u32> {
        let (from, to) = (page << PAGE_SHIFT, (page + 1) << PAGE_SHIFT);
        // (Ranges do not overlap: below `to`, from the highest start down, they touch the page while they end past
        // its start.)
        let on: Vec<(u64, Entry, u32)> =
            w.ranges.range(..to).rev().take_while(|(_, (e, _))| e.end > from).map(|(s, (e, n))| (*s, *e, *n)).collect();
        let Some((last, rest)) = on.split_last() else {
            return Some(0);
        };
        let mut head = last.2;
        for &(start, entry, _) in rest.iter().rev() {
            head = self.add(w, Record { start, entry, next: head })?;
        }
        Some(head)
    }

    /// The stores that make `[at, end)` held as `entry` says (or by nothing, for `None`) in place of every range
    /// overlapping it, with the records they name written. Under the writers' lock; a read sees none of it until the
    /// stores are made ([`Pages::store`]).
    fn plan(&self, w: &mut Writer, at: u64, end: u64, entry: Option<Entry>) -> Stores {
        let mut touched = Vec::new();
        let overlapping: Vec<u64> =
            w.ranges.range(..end).rev().take_while(|(_, (e, _))| e.end > at).map(|(start, _)| *start).collect();
        for start in overlapping {
            if let Some((e, _)) = w.ranges.remove(&start) {
                touched.push(pages_of(start, e.end));
            }
        }
        if let Some(entry) = entry.filter(|_| !w.spent) {
            match self.add(w, Record { start: at, entry, next: 0 }) {
                Some(alone) => {
                    w.ranges.insert(at, (entry, alone));
                    touched.push(pages_of(at, end));
                }
                None => return self.spend(w, touched),
            }
        }
        touched.sort_unstable();
        let mut stores = Vec::new();
        let mut done = 0;
        for &(first, last) in &touched {
            for page in first.max(done)..last {
                match self.chain(w, page) {
                    Some(head) => stores.push((page, head)),
                    None => return self.spend(w, touched),
                }
            }
            done = done.max(last);
        }
        stores
    }

    /// The records ran out: every range is forgotten (each page a range or `touched` lies on stores none), and
    /// nothing is held from now on.
    fn spend(&self, w: &mut Writer, mut touched: Vec<(u64, u64)>) -> Stores {
        if !w.spent {
            not_held("its records ran out, so it holds nothing from now on");
        }
        w.spent = true;
        touched.extend(std::mem::take(&mut w.ranges).iter().map(|(start, (e, _))| pages_of(*start, e.end)));
        touched.sort_unstable();
        let mut stores = Vec::new();
        let mut done = 0;
        for (first, last) in touched {
            stores.extend((first.max(done)..last).map(|page| (page, 0)));
            done = done.max(last);
        }
        stores
    }

    /// Makes `stores`, one page at a time. The writer's.
    fn store(&self, stores: &[(u64, u32)]) {
        for &(page, head) in stores {
            if let Some(slot) = self.slot(page, head != 0) {
                slot.store(head, Release);
            }
        }
    }

    /// `[at, entry.end)` is held as `entry` says, in place of any range it overlaps. A range reaching [`TOP`], or
    /// longer than [`LONGEST`], is not held (said once); what it overlaps is let go all the same.
    pub(crate) fn insert(&self, at: u64, entry: Entry) {
        if entry.end <= at || at >= TOP {
            return;
        }
        let held = if entry.end > TOP {
            not_held("a range reaches past the process's addresses");
            None
        } else if entry.end - at > LONGEST {
            not_held("a range is longer than 16 GiB");
            None
        } else {
            Some(entry)
        };
        let mut w = self.writer();
        let stores = self.plan(&mut w, at, entry.end.min(TOP), held);
        self.store(&stores);
    }

    /// Every range overlapping `[at, end)` is no longer held.
    pub(crate) fn remove(&self, at: u64, end: u64) {
        let end = end.min(TOP);
        if end <= at {
            return;
        }
        let mut w = self.writer();
        let stores = self.plan(&mut w, at, end, None);
        self.store(&stores);
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        for leaf in self.leaves.iter() {
            let leaf = leaf.load(Relaxed);
            if !leaf.is_null() {
                // SAFETY: made by `slot` as a box of `LEAF` slots, and let go once, here.
                drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(leaf, LEAF)) });
            }
        }
        for chunk in self.chunks.iter() {
            let chunk = chunk.load(Relaxed);
            if !chunk.is_null() {
                // SAFETY: made by `add` as a box of `CHUNK` records (plain values: nothing in them to drop), and let
                // go once, here.
                drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(chunk, CHUNK)) });
            }
        }
    }
}

/// Whether binds ask the map (`VICTORY_ADDR_MAP`, a part of the build plan: `crate::switch::part`); with `VICTORY_AB`
/// naming it (diagnostics builds), on and off while the title runs.
pub(crate) fn on() -> bool {
    crate::larp_part!("VICTORY_ADDR_MAP")
}

/// Whether the map is kept: with its part on, or while `VICTORY_AB` turns it, so that a phase with it on finds what
/// was registered and let go in a phase with it off. Read once.
pub(crate) fn kept() -> bool {
    static KEPT: OnceLock<bool> = OnceLock::new();
    *KEPT.get_or_init(|| {
        #[cfg(all(windows, feature = "diagnostics"))]
        if crate::ab::bit("VICTORY_ADDR_MAP").is_some() {
            return true;
        }
        crate::switch::part("VICTORY_ADDR_MAP")
    })
}

fn pages() -> &'static Pages {
    static PAGES: OnceLock<Pages> = OnceLock::new();
    PAGES.get_or_init(Pages::new)
}

/// `[at, entry.end)` is held as `entry` says ([`Pages::insert`]; nothing unless the map is [`kept`]).
pub(crate) fn insert(at: u64, entry: Entry) {
    if kept() {
        pages().insert(at, entry);
    }
}

/// `[at, end)` is no longer held ([`Pages::remove`]; nothing unless the map is [`kept`]).
pub(crate) fn remove(at: u64, end: u64) {
    if kept() {
        pages().remove(at, end);
    }
}

/// What holds `[at, at + len)` ([`Pages::lookup`]; nothing with the switch off).
pub(crate) fn lookup(at: u64, len: u64) -> Option<(Entry, u64)> {
    if !on() {
        return None;
    }
    pages().lookup(at, len)
}

/// The range holding `[at, at + len)`, as its start and what holds it ([`Pages::find`]; nothing with the switch off).
pub(crate) fn find(at: u64, len: u64) -> Option<(u64, Entry)> {
    if !on() {
        return None;
    }
    pages().find(at, len)
}

/// The tier a range the map holds is on now: its tier as registered, or its class's tier now if that is lower (3
/// once the range was demoted), as `tier_of` gives it for the class and the range's start (`crate::tiers::tier_of`).
pub(crate) fn tier_with(start: u64, entry: &Entry, tier_of: impl FnOnce(Class, u64) -> u8) -> u8 {
    entry.tier.max(tier_of(entry.class, start))
}

/// The tier `[at, at + len)` is on now by the map ([`tier_with`]): 3, today's tracked path, where no range holds all
/// of it or the map is off.
pub(crate) fn tier_now(at: u64, len: u64) -> u8 {
    find(at, len).map_or(3, |(start, entry)| tier_with(start, &entry, crate::tiers::tier_of))
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: u64 = 1 << PAGE_SHIFT;

    fn entry(end: u64, host: u64) -> Entry {
        Entry { end, host, offset: 0x100, class: Class::Streamed, tier: 1 }
    }

    #[test]
    fn a_range_is_found_inside_and_not_past_its_end() {
        let map = Pages::new();
        map.insert(0x1000, entry(0x2000, 7));
        assert_eq!(map.lookup(0x1000, 0x1000), Some((entry(0x2000, 7), 0x100)));
        assert_eq!(map.lookup(0x1800, 0x10), Some((entry(0x2000, 7), 0x900)));
        assert_eq!(map.lookup(0x1ff0, 0x20), None, "past its end");
        assert_eq!(map.lookup(0xff0, 0x10), None, "before it");
        assert_eq!(map.lookup(0x2000, 1), None);
        assert_eq!(map.lookup(0x2000, 0), None, "an ask of no length is one byte");
        assert_eq!(map.find(0x1800, 0), Some((0x1000, entry(0x2000, 7))));
    }

    #[test]
    fn a_new_range_replaces_what_it_overlaps() {
        let map = Pages::new();
        map.insert(0x1000, entry(0x2000, 1));
        map.insert(0x3000, entry(0x4000, 2));
        map.insert(0x1800, entry(0x3800, 3));
        assert_eq!(map.lookup(0x1000, 1), None, "the first one went");
        assert_eq!(map.lookup(0x3900, 1), None, "the second one went");
        assert_eq!(map.lookup(0x2000, 1).map(|(e, _)| e.host), Some(3));
        map.remove(0x2000, 0x2001);
        assert_eq!(map.lookup(0x1800, 1), None);
        // An empty range is no range.
        map.insert(0x5000, entry(0x5000, 4));
        assert_eq!(map.lookup(0x5000, 0), None);
    }

    /// Ranges sharing a page each keep their own answer; one going leaves the others.
    #[test]
    fn ranges_sharing_pages_are_told_apart() {
        let map = Pages::new();
        // Three ranges on page 1, the middle one reaching over pages 2 and 3 into 4.
        map.insert(P + 0x100, entry(P + 0x800, 1));
        map.insert(P + 0x800, entry(4 * P + 0x10, 2));
        map.insert(4 * P + 0x10, entry(4 * P + 0x20, 3));
        assert_eq!(map.find(P + 0x7ff, 1).map(|(_, e)| e.host), Some(1));
        assert_eq!(map.find(P + 0x800, 1).map(|(_, e)| e.host), Some(2));
        assert_eq!(map.find(3 * P, 1).map(|(_, e)| e.host), Some(2));
        assert_eq!(map.find(4 * P + 0xf, 1).map(|(_, e)| e.host), Some(2));
        assert_eq!(map.find(4 * P + 0x10, 0x10).map(|(_, e)| e.host), Some(3));
        assert_eq!(map.find(4 * P + 0xf, 2), None, "across two ranges");
        map.remove(2 * P, 2 * P + 1);
        assert_eq!(map.find(P + 0x100, 1).map(|(_, e)| e.host), Some(1));
        assert_eq!(map.find(P + 0x900, 1), None);
        assert_eq!(map.find(4 * P + 0x10, 1).map(|(_, e)| e.host), Some(3));
    }

    /// A range past the process's addresses, or longer than 16 GiB, is not held, and what it overlaps goes all the
    /// same; one up to the top of the addresses is held.
    #[test]
    fn ranges_out_of_reach_are_not_held() {
        let map = Pages::new();
        map.insert(TOP - 2 * P, entry(TOP, 1));
        assert_eq!(map.find(TOP - 1, 1).map(|(_, e)| e.host), Some(1));
        map.insert(TOP - P, entry(TOP + P, 2));
        assert_eq!(map.find(TOP - 2 * P, 1), None, "the one it overlaps went");
        assert_eq!(map.find(TOP - 1, 1), None, "and it is not held");
        map.insert(TOP, entry(TOP + 1, 3));
        assert_eq!(map.find(TOP, 1), None);
        map.insert(P, entry(2 * P, 4));
        map.insert(0, entry(LONGEST + 1, 5));
        assert_eq!(map.find(P, 1), None);
        assert_eq!(map.find(0, 1), None);
        map.insert(0, entry(LONGEST, 6));
        assert_eq!(map.find(LONGEST - 1, 1).map(|(_, e)| e.host), Some(6));
    }

    /// Once the records run out, the map forgets every range and takes no more: every ask finds nothing, which is
    /// today's path.
    #[test]
    fn a_map_whose_records_ran_out_holds_nothing() {
        let map = Pages::with_records(8);
        let mut n = 0;
        // Ranges several to a page: each needs a record of its own, and the page's chain one for each of the others.
        while !map.writer().spent {
            map.insert(n * 0x800, entry(n * 0x800 + 0x400, n));
            n += 1;
        }
        assert!(n < 8, "{n}");
        for i in 0..n {
            assert_eq!(map.find(i * 0x800, 1), None, "{i}");
        }
        map.insert(16 * P, entry(17 * P, 99));
        assert_eq!(map.find(16 * P, 1), None, "nothing is held any more");
    }

    /// The reference the map is tested against: ranges by start, every question answered by looking at all of them.
    #[derive(Default)]
    struct Reference(BTreeMap<u64, Entry>);

    impl Reference {
        fn remove(&mut self, at: u64, end: u64) {
            self.0.retain(|&start, e| e.end <= at || start >= end);
        }

        fn insert(&mut self, at: u64, entry: Entry) {
            if entry.end > at {
                self.remove(at, entry.end);
                self.0.insert(at, entry);
            }
        }

        fn find(&self, at: u64, len: u64) -> Option<(u64, Entry)> {
            let end = at + len.max(1);
            self.0.iter().find(|(start, e)| **start <= at && end <= e.end).map(|(start, e)| (*start, *e))
        }
    }

    fn xorshift(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// Property: inserts and removes of ranges that begin and end anywhere in a page and cross pages (and a leaf's
    /// edge) leave every ask answered as the reference answers it.
    #[test]
    fn the_map_answers_as_a_btreemap_of_its_ranges() {
        for seed in 1..=12u64 {
            let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let map = Pages::new();
            let mut reference = Reference::default();
            // Addresses over 40 pages: high in the space, or across the edge of the first leaf.
            let base = if seed.is_multiple_of(2) { 0x7_0000_0000 } else { (1u64 << (PAGE_SHIFT + LEAF_SHIFT)) - 20 * P };
            let mut points = Vec::new();
            for op in 0..200 {
                let at = base + xorshift(&mut rng) % (40 * P);
                let len = match xorshift(&mut rng) % 4 {
                    0 => 1 + xorshift(&mut rng) % 0x400,
                    1 => 1 + xorshift(&mut rng) % P,
                    _ => 1 + xorshift(&mut rng) % (6 * P),
                };
                if xorshift(&mut rng).is_multiple_of(4) {
                    map.remove(at, at + len);
                    reference.remove(at, at + len);
                } else {
                    let e = Entry {
                        end: at + len,
                        host: op,
                        offset: xorshift(&mut rng) % 0x1_0000,
                        class: Class::PageArrays,
                        tier: 1 + (op % 2) as u8,
                    };
                    map.insert(at, e);
                    reference.insert(at, e);
                    points.extend([at, at + len - 1, at + len]);
                }
                // The latest ranges' edges, and asks here and there, of every length.
                points.extend((0..8).map(|_| base + xorshift(&mut rng) % (41 * P)));
                for &at in points.iter().rev().take(32) {
                    for len in [0, 1, 0x10, P, 3 * P] {
                        assert_eq!(map.find(at, len), reference.find(at, len), "seed {seed} op {op}: {at:#x}+{len:#x}");
                    }
                }
                if let Some((&start, e)) = reference.0.iter().nth(op as usize % reference.0.len().max(1)) {
                    let at = start + (e.end - start) / 2;
                    assert_eq!(map.lookup(at, 1), Some((*e, e.offset + (at - start))), "seed {seed} op {op}");
                }
            }
        }
    }

    /// A write against a read, interleaved by hand: before the write's first store, between each two of its stores
    /// and after its last, every ask sees its page wholly as it was or wholly as it is after the write (the pages
    /// stored so far as after, the others as before).
    #[test]
    fn a_read_during_a_write_sees_its_page_before_or_after() {
        let map = Pages::new();
        // Before: three ranges, two of them sharing a page.
        let before = [(P + 0x100, entry(3 * P + 0x200, 1)), (3 * P + 0x200, entry(5 * P, 2)), (6 * P, entry(7 * P, 3))];
        let mut reference = Reference::default();
        for (at, e) in before {
            map.insert(at, e);
            reference.insert(at, e);
        }
        // The write: a range over the first two's meeting point, to the middle of page 6.
        let (at, e) = (2 * P + 0x40, entry(6 * P + 0x80, 4));
        let mut after = Reference(reference.0.clone());
        after.insert(at, e);
        let stores = {
            let mut w = map.writer();
            map.plan(&mut w, at, e.end, Some(e))
        };
        assert_eq!(stores.iter().map(|s| s.0).collect::<Vec<_>>(), (1..7).collect::<Vec<_>>(), "pages 1 to 6 change");
        let asks: Vec<u64> = (0..8 * P).step_by(0x40).collect();
        for done in 0..=stores.len() {
            let stored: Vec<u64> = stores[..done].iter().map(|s| s.0).collect();
            for &ask in &asks {
                let want = if stored.contains(&(ask >> PAGE_SHIFT)) { after.find(ask, 1) } else { reference.find(ask, 1) };
                assert_eq!(map.find(ask, 1), want, "{done} stores made, ask {ask:#x}");
            }
            if done < stores.len() {
                map.store(&stores[done..=done]);
            }
        }
        for &ask in &asks {
            assert_eq!(map.find(ask, 1), after.find(ask, 1), "after: {ask:#x}");
        }
    }

    /// Readers on other threads while a writer puts ranges in and takes them out: each answer is one of the ranges
    /// held there at some time, whole, or none (a backstop to the test above).
    #[test]
    fn readers_meanwhile_see_whole_ranges() {
        let map = Pages::new();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let a = Entry { end: 9 * P + 0x300, host: 1, offset: 0x10, class: Class::GraphicsHeap, tier: 1 };
        let b = Entry { end: 5 * P, host: 2, offset: 0x20, class: Class::Streamed, tier: 1 };
        std::thread::scope(|s| {
            for t in 0..3u64 {
                let (map, stop) = (&map, &stop);
                s.spawn(move || {
                    let mut i = t;
                    while !stop.load(Relaxed) {
                        let ask = P + (i * 0x1234) % (9 * P);
                        i += 1;
                        if let Some(found) = map.find(ask, 1) {
                            assert!(found == (P + 0x300, a) || found == (2 * P, b), "{ask:#x}: {found:x?}");
                        }
                    }
                });
            }
            for round in 0..2_000 {
                if round % 2 == 0 {
                    map.insert(P + 0x300, a);
                } else {
                    map.insert(2 * P, b);
                }
                if round % 7 == 0 {
                    map.remove(0, 10 * P);
                }
            }
            stop.store(true, Relaxed);
        });
    }

    /// The tier a held range is on now: as registered, lower when its class is, 3 once demoted.
    #[test]
    fn a_held_range_is_on_its_tier_until_its_class_or_a_demotion_lowers_it() {
        let mut book = crate::tiers::Book::default();
        let e = Entry { end: 0x2000, host: 1, offset: 0, class: Class::WriteCombined, tier: 1 };
        assert_eq!(tier_with(0x1000, &e, |c, k| book.tier_of(c, 1, k)), 1);
        assert_eq!(tier_with(0x1000, &e, |c, k| book.tier_of(c, 3, k)), 3, "its class on today's path");
        assert!(book.demote(Class::WriteCombined, 1, 0x1000));
        assert_eq!(tier_with(0x1000, &e, |c, k| book.tier_of(c, 1, k)), 3, "demoted");
        assert_eq!(tier_with(0x3000, &e, |c, k| book.tier_of(c, 1, k)), 1, "another range's key is not");
    }

    /// With the switch off (as these tests run unless `VICTORY_ARCH=new` or `VICTORY_ADDR_MAP=1`), the layer's calls
    /// change nothing and find nothing.
    #[test]
    fn off_it_finds_nothing() {
        if on() || kept() {
            return;
        }
        insert(0x10_0000, entry(0x20_0000, 9));
        assert_eq!(lookup(0x10_0000, 1), None);
        assert_eq!(find(0x10_0000, 1), None);
        assert_eq!(tier_now(0x10_0000, 1), 3);
    }
}
