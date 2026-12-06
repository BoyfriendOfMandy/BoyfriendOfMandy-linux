//! Descriptor tables as the title describes them at its fill (build plan part B1, `VICTORY_TABLES`; ported from the
//! larp project's `crates/larp-gpu/src/tablefill.rs`, GPL-3.0, as this program is): what a table bound by address
//! holds, told where the title makes it.
//!
//! The title's unit is the fill. A flush that needs a table allocates it in the context's transient page, fills it
//! whole in one call (`descriptor_table_fill`, `cctx_descriptor_table_fill_impl`: the table's address and its layout)
//! and binds it in the same call, on the same thread. Nothing writes the table after the fill, and a table bound again
//! with no fill is the same table: the title forgets its cached tables at every list begin and kick
//! (`crate::fillclose`). The front end detours both fill functions (victory-loader `tables`, victory-hle
//! `tables_front`); after the title's own fill each leaves a note for its thread ([`filled`]), which the bind call of
//! that very address takes ([`noted`]). With the list calls written down (`crate::list::thin`) the note is taken at
//! the title's call and goes with the bind into the stream, so the thread that translates it later binds the fill the
//! title made.
//!
//! The persistent tables of the title's global blocks are bound by address with no fill before the bind. Each is a
//! table object made once at the title's init with its address and its layout (the same layout type), and the objects
//! stand in one array of the title's, read here once the title has made them ([`persistent_tables`]). Their entries
//! are written through the device's descriptor copies and view creations, which tell each write here ([`written`]):
//! a table's count of writes is what a description of it stands under.
//!
//! A bind call's address is so described in one of two ways or not at all ([`Described`]); what a description turns
//! into on the card is `crate::descriptor::stage`'s. Unlike larp, a table nothing described is not dropped: it takes
//! the layer's path as before (`crate::draw`'s `State::tables`), and the check (`VICTORY_ARCH_CHECK=1`, diagnostics
//! builds) names it when it lies where fills lie ([`TableCheck`]).

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// Whether the part is on: `VICTORY_TABLES=1`, or `VICTORY_ARCH=new` (`crate::switch::part`; its own `0` wins), read
/// once. Not turned by `VICTORY_AB`: the hooks that tell the fills are placed before the title runs, or not.
pub fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    crate::larp_part_fixed!("VICTORY_TABLES")
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`on`], for its thread only.
    static TEST_ON: Cell<Option<bool>> = const { Cell::new(None) };
}

/// A test's choice for [`on`] on its thread, for as long as it lives.
#[cfg(test)]
pub(crate) struct OnForTest(Option<bool>);

#[cfg(test)]
impl OnForTest {
    pub(crate) fn set(on: bool) -> Self {
        OnForTest(TEST_ON.replace(Some(on)))
    }
}

#[cfg(test)]
impl Drop for OnForTest {
    fn drop(&mut self) {
        TEST_ON.set(self.0);
    }
}

/// One fill the title made: the layout it was given (title data, of the title's layout type) and its number among all
/// fills, so that a table filled again at the same address is another table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fill {
    pub layout: u64,
    pub serial: u64,
}

/// What describes a table bound by address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Described {
    /// Nothing: not the table of the thread's last fill, not a persistent table.
    #[default]
    None,
    /// The table of a fill.
    Transient(Fill),
    /// Persistent table `i` of the title's array.
    Persistent(u32),
}

/// An entry's class in a layout: its run of words (shader resource views, unordered access views, constant buffer
/// views), in the order the title lays them out. An entry of [`layout_entries`] is its index in the table with the
/// class at [`CLASS_SHIFT`].
pub(crate) const SRV: u32 = 0;
pub(crate) const UAV: u32 = 1;
pub(crate) const CBV: u32 = 2;
pub(crate) const CLASS_SHIFT: u32 = 16;
/// The entry's index in the table.
pub(crate) const INDEX: u32 = 0xFFFF;

/// Fills so far: each takes the next number.
static FILLS: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The thread's last fill no bind has taken: the table's address and the fill (address 0: none).
    static NOTE: Cell<(u64, Fill)> = const { Cell::new((0, Fill { layout: 0, serial: 0 })) };
}

/// The title has filled the table at `table` (its CPU address, which is the address its bind passes: the layer's
/// heaps have one address for the CPU and the GPU) whole, as `layout` lays it out. Called by the front end's detour of
/// each fill function after the function returned, on the thread that filled; a fill with no bind after it (a table
/// of no slots on a compute flush) leaves a note the next fill replaces.
///
/// The transient fill reads the shader resource views' words by the count at +11 and the unordered access views' by
/// +13; the persistent tables' writer adds +10 and +12 to those runs. A transient layout with either set would be read
/// in the wrong words by the title's own fill: counted, and the first said.
pub fn filled(table: u64, layout: u64) {
    add(N::Fills, 1);
    if layout != 0 {
        // SAFETY: the layout the title's fill has just read, title data.
        let [a, b] = unsafe { [((layout + 10) as *const u8).read(), ((layout + 12) as *const u8).read()] };
        if a | b != 0 {
            add(N::OddLayouts, 1);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::warn!(
                    layout = format_args!("{layout:#x}"),
                    "descriptor tables: a transient table's layout has bytes +10 or +12 set, which its fill does not read \
                     (said once; counted)"
                )
            });
        }
    }
    let fill = Fill { layout, serial: FILLS.fetch_add(1, Relaxed) };
    NOTE.set((table, fill));
    check_filled(table);
}

/// The fill the calling thread made of the table at `table`, which it binds now: the note is taken. A table with a
/// note is a table just filled, whatever was bound at its address before. None without the part.
pub fn noted(table: u64) -> Option<Fill> {
    if !on() {
        return None;
    }
    let (at, fill) = NOTE.get();
    (at == table && at != 0 && fill.layout != 0).then(|| {
        NOTE.set((0, Fill::default()));
        fill
    })
}

/// The calling thread's note, dropped (`crate::fillclose`: the title forgets its tables at a list begin and a kick).
pub(crate) fn forget_note() {
    NOTE.set((0, Fill::default()));
}

/// What describes `table`, bound with no fill of the calling thread's before it: the persistent table at that address,
/// else nothing.
pub(crate) fn unfilled(table: u64) -> Described {
    persistent().and_then(|p| p.at(table)).map_or(Described::None, Described::Persistent)
}

/// What a root slot that had `was` (the table's address and what described it) has once the title binds `handle`
/// there, `fill` being the fill the binding thread made of it, if any. A table the thread has just filled is a new
/// table with that fill's layout, whatever the slot had. With no fill before it, the address the slot had last is the
/// table it had (the title binds a table again with no fill only within the list it filled it in) and nothing changes;
/// another address is a persistent table's (`unfilled`) or nothing described it, and a slot nothing described asks
/// again at its next bind (the persistent tables are read once the title has made them).
pub(crate) fn at_bind(
    was: (u64, Described),
    handle: u64,
    fill: Option<Fill>,
    unfilled: impl FnOnce(u64) -> Described,
) -> (u64, Described) {
    match fill {
        Some(fill) => (handle, Described::Transient(fill)),
        None if was.0 == handle && was.1 != Described::None => was,
        None => (handle, unfilled(handle)),
    }
}

/// The size in slots of the table a layout lays out, with its entries put into `out` (each its index in the table,
/// its class at [`CLASS_SHIFT`]): `layout` is the layout's bytes (24, then 4 per word), `persistent` whether a
/// persistent table's writer reads it (+10 and +12 counted with +11 and +13). An entry at or past the table's size is
/// left out (said once). None if the bytes are fewer than the layout says it holds.
pub(crate) fn layout_entries(layout: &[u8], persistent: bool, out: &mut Vec<u32>) -> Option<u32> {
    let byte = |at: usize| layout.get(at).copied().map(u32::from);
    let count = u32::from(u16::from_le_bytes(layout.get(8..10)?.try_into().ok()?));
    // The runs as the title's code that fills such a table reads them.
    let runs = if persistent {
        [(SRV, byte(10)? + byte(11)?), (UAV, byte(12)? + byte(13)?), (CBV, byte(15)?)]
    } else {
        [(SRV, byte(11)?), (UAV, byte(13)?), (CBV, byte(15)?)]
    };
    let words: u32 = runs.iter().map(|r| r.1).sum();
    let end = 24 + 4 * words as usize;
    let mut at = layout.get(24..end)?.chunks_exact(4);
    out.reserve(words as usize);
    for (class, n) in runs {
        for _ in 0..n {
            let word = u32::from_le_bytes(at.next()?.try_into().ok()?);
            let k = word >> 16 & 0x3FF;
            if k >= count {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    tracing::warn!(k, count, "descriptor tables: a layout names an entry past the table's size; left out (said once)")
                });
                continue;
            }
            out.push(k | class << CLASS_SHIFT);
        }
    }
    Some(count)
}

/// The bytes of the layout at `layout` (title data) that [`layout_entries`] reads.
fn layout_bytes(layout: u64, persistent: bool) -> Vec<u8> {
    let byte = |at: u64| -> usize {
        // SAFETY: a layout the title's fill or table object names, title data that lives as long as the program or
        // the object using it.
        usize::from(unsafe { ((layout + at) as *const u8).read() })
    };
    let words = if persistent { byte(10) + byte(11) + byte(12) + byte(13) } else { byte(11) + byte(13) } + byte(15);
    let len = 24 + 4 * words;
    let mut bytes = vec![0u8; len];
    // SAFETY: as above, the layout's head and its words.
    unsafe { std::ptr::copy_nonoverlapping(layout as *const u8, bytes.as_mut_ptr(), len) };
    bytes
}

/// The size in slots of the table `described` describes, with its entries put into `out`, read from its layout now
/// ([`layout_entries`]). None for no description or no layout.
pub(crate) fn entries(described: Described, out: &mut Vec<u32>) -> Option<u32> {
    let (layout, persistent) = match described {
        Described::None => return None,
        Described::Transient(fill) => (fill.layout, false),
        Described::Persistent(i) => (*persistent()?.layouts.get(i as usize)?, true),
    };
    if layout == 0 {
        return None;
    }
    layout_entries(&layout_bytes(layout, persistent), persistent, out)
}

/// The front end's place of the title's array of persistent table objects ([`persistent_tables`]): the array's
/// address, its count, the address of the byte that says they are made, and in an object the offsets of the layout
/// pointer and of the table's address.
static OBJECTS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

/// Where the title keeps its persistent tables: `count` pointers from `array` to table objects, each with its layout
/// pointer at `layout_at` (the low two bits the table's root index) and its table's address at `table_at`; an object
/// is null for a block that has no layout. The title makes them all in one call at its init and then sets the byte at
/// `made`: the array is read once that byte is set. Called by the front end before the title runs.
pub fn persistent_tables(array: usize, count: usize, made: usize, layout_at: usize, table_at: usize) {
    for (slot, value) in OBJECTS.iter().zip([array, count, made, layout_at, table_at]) {
        slot.store(value, Relaxed);
    }
}

/// One persistent table: its slots' addresses and its index in the title's array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Table {
    start: u64,
    end: u64,
    index: u32,
}

/// The persistent tables, by address, and by its index in the title's array each one's layout (0: no table there)
/// and count of writes.
struct Persistent {
    tables: Vec<Table>,
    layouts: Box<[u64]>,
    writes: Box<[AtomicU64]>,
    /// The first table's start and the last one's end.
    low: u64,
    high: u64,
}

impl Persistent {
    /// From the tables the title's objects name: (index in the array, layout, start, slots); `count` places in all.
    fn of(count: usize, found: impl IntoIterator<Item = (usize, u64, u64, u64)>) -> Self {
        let mut tables = Vec::with_capacity(count);
        let mut layouts = vec![0u64; count].into_boxed_slice();
        for (i, layout, start, slots) in found {
            if i >= count || layout == 0 || start == 0 {
                continue;
            }
            layouts[i] = layout;
            tables.push(Table { start, end: start + 32 * slots, index: i as u32 });
        }
        tables.sort_by_key(|t| t.start);
        let (low, high) = (tables.first().map_or(0, |t| t.start), tables.iter().map(|t| t.end).max().unwrap_or(0));
        let writes = (0..count).map(|_| AtomicU64::new(0)).collect();
        Persistent { tables, layouts, writes, low, high }
    }

    /// The index of the table that begins at `table`.
    fn at(&self, table: u64) -> Option<u32> {
        let i = self.tables.partition_point(|t| t.start < table);
        self.tables.get(i).filter(|t| t.start == table).map(|t| t.index)
    }

    /// The device wrote the view descriptors `[dst, dst + len)` (bytes): each table it meets has its count of writes
    /// moved.
    fn written(&self, dst: u64, len: u64) {
        let end = dst.saturating_add(len);
        if end <= self.low || dst >= self.high {
            return;
        }
        // Tables are disjoint: from the last that begins at or before `dst`.
        let from = self.tables.partition_point(|t| t.start <= dst).saturating_sub(1);
        for t in self.tables[from..].iter().take_while(|t| t.start < end) {
            if t.end > dst {
                self.writes[t.index as usize].fetch_add(1, Relaxed);
            }
        }
    }
}

static PERSISTENT: OnceLock<Persistent> = OnceLock::new();

/// The persistent tables, read from the title's array once the title has made its objects; none before (or without
/// the front end's place of it).
fn persistent() -> Option<&'static Persistent> {
    if let Some(p) = PERSISTENT.get() {
        return Some(p);
    }
    let [array, count, made, layout_at, table_at] = OBJECTS.each_ref().map(|a| a.load(Relaxed));
    // SAFETY: a byte of the title's image, which the front end placed.
    if array == 0 || count == 0 || made == 0 || unsafe { (made as *const u8).read_volatile() } == 0 {
        return None;
    }
    let found = (0..count).filter_map(|i| {
        // SAFETY: the title's array of `count` pointers, in its image.
        let object = unsafe { ((array + 8 * i) as *const usize).read_volatile() };
        if object == 0 {
            return None;
        }
        // SAFETY: a table object the title made, which lives until its shutdown.
        let (layout, start) =
            unsafe { (((object + layout_at) as *const u64).read() & !3, ((object + table_at) as *const u64).read()) };
        if layout == 0 || start == 0 {
            return None;
        }
        // SAFETY: the object's layout, title data.
        let slots = u64::from(unsafe { ((layout + 8) as *const u16).read_unaligned() });
        Some((i, layout, start, slots))
    });
    let p = PERSISTENT.get_or_init(|| Persistent::of(count, found));
    tracing::debug!(
        tables = p.tables.len(),
        "descriptor tables: the persistent ones read from the title's table objects, {:#x} to {:#x}",
        p.low,
        p.high
    );
    Some(p)
}

/// The count of writes into persistent table `i` so far.
pub(crate) fn writes(i: u32) -> u64 {
    PERSISTENT.get().and_then(|p| p.writes.get(i as usize)).map_or(0, |w| w.load(Relaxed))
}

/// The device wrote the view descriptors `[dst, dst + len)` (bytes; `crate::descriptor`'s copies and view
/// creations): each persistent table it meets has its count of writes moved. Nothing before the tables are read.
pub(crate) fn written(dst: u64, len: u64) {
    if let Some(p) = PERSISTENT.get() {
        p.written(dst, len);
    }
}

/// What is counted of described tables, since the start.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum N {
    /// Fills noted ([`filled`]).
    Fills,
    /// Binds of a draw or dispatch that read a described table: transient, persistent.
    Transient,
    Persistent,
    /// Of those, binds whose table's key stood (the table not read again), and those that found it.
    KeysKept,
    KeysFound,
    /// Described tables made into ranges of their own that today's path would have read in the title's slots.
    Made,
    /// Described tables that found no room for a range of their own: today's path.
    NoRoom,
    /// Records the heaps' sync left to described tables (`crate::descriptor::sync_heaps`).
    SyncLeft,
    /// Fills whose layout has +10 or +12 set.
    OddLayouts,
}

const COUNTS: usize = N::OddLayouts as usize + 1;

static TOTAL: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `by` of `n`: always what is rare or says a premise is wrong, the rest in diagnostics builds only (the
/// recording threads count at every bind of every table).
pub(crate) fn add(n: N, by: u64) {
    if cfg!(feature = "diagnostics") || matches!(n, N::NoRoom | N::OddLayouts) {
        TOTAL[n as usize].fetch_add(by, Relaxed);
    }
}

/// The counts since the last call, per frame.
fn since(seen: &Mutex<[u64; COUNTS]>, frames: f64) -> [f64; COUNTS] {
    let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
    std::array::from_fn(|i| {
        let now = TOTAL[i].load(Relaxed);
        let n = now.wrapping_sub(seen[i]);
        seen[i] = now;
        n as f64 / frames
    })
}

/// The report's line, per frame (with the heaps' sync line, `crate::descriptor::sync_line`). Nothing without the
/// part, nor while no fill came.
pub(crate) fn line(frames: f64) {
    static SEEN: Mutex<[u64; COUNTS]> = Mutex::new([0; COUNTS]);
    if !on() {
        return;
    }
    let v = since(&SEEN, frames);
    let at = |n: N| v[n as usize];
    if at(N::Fills) + at(N::NoRoom) == 0.0 {
        return;
    }
    tracing::info!(
        "descriptor tables from the title's fills per frame (VICTORY_TABLES): {:.0} fills noted; binds of described \
         tables {:.0} transient and {:.0} persistent, {:.0} of them with the table's key kept and {:.0} that found it; \
         {:.1} made a range of their own; {:.2} with no room for one (today's path); {:.0} records the heaps' sync left \
         to them; {:.2} fills whose layout has +10 or +12 set",
        at(N::Fills),
        at(N::Transient),
        at(N::Persistent),
        at(N::KeysKept),
        at(N::KeysFound),
        at(N::Made),
        at(N::NoRoom),
        at(N::SyncLeft),
        at(N::OddLayouts),
    );
}

/// What the check (`VICTORY_ARCH_CHECK=1`, `crate::check`) finds of tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// A table bound with no fill noted, which nothing described, where fills lie: a fill the layer was not told of.
    /// It takes today's path.
    Unnoted(u64),
    /// A table bound again with no fill whose records changed since the fill that described it (in that frame): a
    /// fill the layer was not told of, at the same address.
    Changed { table: u64, frame: u64 },
}

/// The check's books of tables: where fills lie, and what was said.
#[derive(Default)]
pub(crate) struct TableCheck {
    /// The 64 KiB pages a noted fill lay in.
    pages: std::collections::HashSet<u64>,
    /// Tables named already.
    said: std::collections::HashSet<u64>,
}

/// The pages of fills ([`TableCheck`]): 64 KiB.
const PAGE_SHIFT: u32 = 16;

impl TableCheck {
    /// A fill was noted at `table`.
    pub(crate) fn filled(&mut self, table: u64) {
        self.pages.insert(table >> PAGE_SHIFT);
        self.said.remove(&table);
    }

    /// The table at `table` was bound with no fill noted, and `described` describes it: named once if nothing
    /// describes it and it lies in a page of fills.
    pub(crate) fn bound(&mut self, table: u64, described: Described) -> Option<Finding> {
        (described == Described::None && self.pages.contains(&(table >> PAGE_SHIFT)) && self.said.insert(table))
            .then_some(Finding::Unnoted(table))
    }

    /// The key of the table at `table` stood since its fill in `frame` (`then`), and its records give `now`: named
    /// once if they differ.
    pub(crate) fn kept(&mut self, table: u64, frame: u64, then: u64, now: u64) -> Option<Finding> {
        (then != now && self.said.insert(table)).then_some(Finding::Changed { table, frame })
    }
}

/// The check's books, in diagnostics builds with `VICTORY_ARCH_CHECK=1`.
fn table_check() -> Option<std::sync::MutexGuard<'static, TableCheck>> {
    static CHECK: OnceLock<Mutex<TableCheck>> = OnceLock::new();
    crate::check::on().then(|| CHECK.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()))
}

/// Says a finding, and counts it in the frame log.
fn found(finding: Finding) {
    match finding {
        Finding::Unnoted(table) => tracing::warn!(
            "check (VICTORY_ARCH_CHECK): descriptor table at {table:#x} bound with no fill noted where fills lie: a fill \
             the layer was not told of; it takes today's path"
        ),
        Finding::Changed { table, frame } => tracing::warn!(
            "check (VICTORY_ARCH_CHECK): descriptor table at {table:#x} changed with no fill noted since frame {frame}: \
             a draw reads its description as of that fill"
        ),
    }
    crate::tiers::count(crate::tiers::Count::CheckFindings, 1);
}

/// The check, at a noted fill.
fn check_filled(table: u64) {
    if let Some(mut check) = table_check() {
        check.filled(table);
    }
}

/// The check, at a bind with no fill noted (`crate::descriptor::stage`).
pub(crate) fn check_bound(table: u64, described: Described) {
    if let Some(finding) = table_check().and_then(|mut check| check.bound(table, described)) {
        found(finding);
    }
}

/// Whether the check runs (a key kept is then compared with the records' key now, `crate::descriptor::stage`).
pub(crate) fn checking() -> bool {
    crate::check::on()
}

/// The check, at a bind whose table's key stood since its fill.
pub(crate) fn check_kept(table: u64, frame: u64, then: u64, now: u64) {
    if let Some(finding) = table_check().and_then(|mut check| check.kept(table, frame, then, now)) {
        found(finding);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A layout's bytes: the count at +8, the runs' bytes at +10 to +15, then the words (an entry's index at bits 16
    /// to 25).
    pub(crate) fn layout(count: u16, runs: [u8; 6], words: &[u32]) -> Vec<u8> {
        let mut bytes = vec![0u8; 24];
        bytes[8..10].copy_from_slice(&count.to_le_bytes());
        bytes[10..16].copy_from_slice(&runs);
        for w in words {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes
    }

    /// A transient layout reads its views' runs by +11, +13 and +15; a persistent one adds +10 and +12; an entry past
    /// the table's size is left out; too few bytes give nothing.
    #[test]
    fn a_layout_gives_its_entries_by_class() {
        // Two shader resource views (entries 0 and 3), one unordered access view (5), one constant buffer view (1).
        let words = [0, 3 << 16, 5 << 16, 1 << 16];
        let bytes = layout(8, [0, 2, 0, 1, 0, 1], &words);
        let mut out = Vec::new();
        assert_eq!(layout_entries(&bytes, false, &mut out), Some(8));
        assert_eq!(out, [0, 3, 5 | UAV << CLASS_SHIFT, 1 | CBV << CLASS_SHIFT]);
        // The same words read as a persistent table's: +10 and +12 are counted too.
        let bytes = layout(8, [1, 1, 1, 0, 0, 1], &words);
        out.clear();
        assert_eq!(layout_entries(&bytes, true, &mut out), Some(8));
        assert_eq!(out, [0, 3, 5 | UAV << CLASS_SHIFT, 1 | CBV << CLASS_SHIFT]);
        // Read as a transient one, +10 and +12 are not: one shader view, no unordered one.
        out.clear();
        assert_eq!(layout_entries(&bytes, false, &mut out), Some(8));
        assert_eq!(out, [0, 3 | CBV << CLASS_SHIFT]);
        // An entry past the table's size.
        let bytes = layout(2, [0, 2, 0, 0, 0, 0], &[1 << 16, 7 << 16]);
        out.clear();
        assert_eq!(layout_entries(&bytes, false, &mut out), Some(2));
        assert_eq!(out, [1]);
        // Fewer words than the runs say.
        let bytes = layout(8, [0, 3, 0, 0, 0, 0], &[1 << 16]);
        assert_eq!(layout_entries(&bytes, false, &mut Vec::new()), None);
        assert_eq!(layout_entries(&[0; 12], false, &mut Vec::new()), None);
    }

    /// The layout read from its address is the one read from its bytes.
    #[test]
    fn a_layout_is_read_where_it_lies() {
        let bytes = layout(4, [0, 1, 0, 1, 0, 1], &[2 << 16, 0, 3 << 16]);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let fill = Fill { layout: bytes.as_ptr() as u64, serial: 1 };
        assert_eq!(entries(Described::Transient(fill), &mut a), layout_entries(&bytes, false, &mut b));
        assert_eq!(a, b);
        assert_eq!(a.len(), 3);
        assert_eq!(entries(Described::None, &mut a), None);
    }

    /// A fill's note is taken by the bind of that very address on the same thread, once; another address leaves it;
    /// without the part nothing is noted; each fill has a number of its own.
    #[test]
    fn a_fill_is_noted_for_the_bind_of_its_table() {
        let bytes = layout(4, [0; 6], &[]);
        let layout = bytes.as_ptr() as u64;
        let on = OnForTest::set(true);
        filled(0x1000, layout);
        assert_eq!(noted(0x2000), None, "another table");
        let first = noted(0x1000).expect("the bind of the table filled");
        assert_eq!(first.layout, layout);
        assert_eq!(noted(0x1000), None, "taken");
        filled(0x1000, layout);
        let second = noted(0x1000).unwrap();
        assert_ne!(first.serial, second.serial, "filled again: another table");
        // Another thread's fill is not this thread's.
        std::thread::spawn(move || filled(0x3000, layout)).join().unwrap();
        assert_eq!(noted(0x3000), None);
        // Off: no note is taken (the old path is the only one).
        filled(0x1000, layout);
        let off = OnForTest::set(false);
        assert_eq!(noted(0x1000), None);
        drop(off);
        forget_note();
        assert_eq!(noted(0x1000), None, "dropped at a list begin or kick");
        drop(on);
    }

    /// The bind's decision: a fill makes a new table; the address the slot had, bound again with no fill, keeps what
    /// it had; another address is a persistent table's or nothing; a slot nothing described asks again.
    #[test]
    fn a_bind_takes_its_fill_or_keeps_what_the_slot_had() {
        let fill = Fill { layout: 0x40, serial: 7 };
        let none = |_| Described::None;
        let start = (0, Described::None);
        let a = at_bind(start, 0x1000, Some(fill), |_| panic!("a fill is not looked up"));
        assert_eq!(a, (0x1000, Described::Transient(fill)));
        assert_eq!(at_bind(a, 0x1000, None, |_| panic!("kept")), a, "bound again with no fill");
        assert_eq!(at_bind(a, 0x2000, None, none), (0x2000, Described::None), "another table, undescribed");
        assert_eq!(at_bind(a, 0x2000, None, |_| Described::Persistent(3)), (0x2000, Described::Persistent(3)));
        let again = Fill { layout: 0x40, serial: 8 };
        assert_eq!(at_bind(a, 0x1000, Some(again), none), (0x1000, Described::Transient(again)), "filled again");
        // Nothing described: asked again (the persistent tables may be read by now).
        let b = at_bind(start, 0x2000, None, none);
        assert_eq!(at_bind(b, 0x2000, None, |_| Described::Persistent(1)), (0x2000, Described::Persistent(1)));
    }

    /// The persistent tables are found by their start only; a write moves the count of each table it meets and no
    /// other.
    #[test]
    fn persistent_tables_are_found_by_address_and_count_their_writes() {
        let p = Persistent::of(6, [(0, 0x40, 0x1_0000, 4), (2, 0x80, 0x1_0100, 2), (3, 0, 0x2_0000, 4), (5, 0xc0, 0x1_0200, 8)]);
        assert_eq!((p.at(0x1_0000), p.at(0x1_0100), p.at(0x1_0200)), (Some(0), Some(2), Some(5)));
        assert_eq!(p.at(0x1_0020), None, "inside a table: not one's start");
        assert_eq!(p.at(0x2_0000), None, "no layout: no table");
        assert_eq!((p.low, p.high), (0x1_0000, 0x1_0300));
        let count = |i: usize| p.writes[i].load(Relaxed);
        p.written(0x1_0060, 0x40); // the last slot of table 0 and nothing of table 2
        assert_eq!((count(0), count(2), count(5)), (1, 0, 0));
        p.written(0x1_0060, 0x200); // the end of 0, all of 2, the start of 5
        assert_eq!((count(0), count(2), count(5)), (2, 1, 1));
        p.written(0x0, 0x1_0000); // below them all
        p.written(0x1_0300, 0x20); // above
        p.written(0x1_0080, 0x80); // between 0 and 2
        assert_eq!((count(0), count(2), count(5)), (2, 1, 1));
    }

    /// The check: a table bound with no fill, undescribed, in a page of fills is named once; one elsewhere, or a
    /// persistent one, is not; a key kept over records that changed is named once, until the next fill there.
    #[test]
    fn the_check_names_a_fill_the_layer_was_not_told_of() {
        let mut check = TableCheck::default();
        check.filled(0x7_0000);
        assert_eq!(check.bound(0x7_0400, Described::None), Some(Finding::Unnoted(0x7_0400)));
        assert_eq!(check.bound(0x7_0400, Described::None), None, "once");
        assert_eq!(check.bound(0x9_0000, Described::None), None, "where no fill lies");
        assert_eq!(check.bound(0x7_0800, Described::Persistent(1)), None, "described");
        assert_eq!(check.kept(0x7_0000, 12, 5, 5), None, "the same records");
        assert_eq!(check.kept(0x7_0000, 12, 5, 6), Some(Finding::Changed { table: 0x7_0000, frame: 12 }));
        assert_eq!(check.kept(0x7_0000, 12, 5, 6), None, "once");
        check.filled(0x7_0000);
        assert_eq!(check.kept(0x7_0000, 13, 6, 9), Some(Finding::Changed { table: 0x7_0000, frame: 13 }), "again after a fill");
    }
}
