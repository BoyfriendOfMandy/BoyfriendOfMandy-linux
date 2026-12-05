//! `VICTORY_EVENT_CHECK` (diagnostics builds; off unless asked for): the event census. At every asking of the
//! write tracking (each refresh's, and a submission's asking ahead for its refreshes), what it found written is
//! compared with what the events the layer already sees would have named: a storage request done, a view placed
//! or pages mapped under it, a view the books held made real, what shaders wrote landed, a copy the layer ran into
//! title memory, a read the kernel made for the title. One line a window of the log gives, per area and per
//! writer, the bytes found, the bytes named, and the bytes **found but not named** (`victory_re::event_check`,
//! where the arithmetic and its tests are, says how each is decided).
//!
//! **Why.** Stage 0 of the agreed design "track the layer-made texture areas by the events the layer sees" (the
//! audit's section 4.2 and its tracking items; `notes/TRACKING-COSTS.md` section 3, `:95-109`: the textures the
//! layer makes for views the title places are filled by our own storage emulation, and are still found by guarding
//! and asking). Those areas cost 63.8 ms a frame in the harness, 50.5 of it guarding (M, harness, recorder on,
//! summed over threads); in plain play the guards' lock is 16.2 ms summed and refreshes 8.3 ms on the submitting
//! thread (M). Tracking such an area by its events alone would take that away, but only if no writer is missing
//! from the list: the census finds a writer nobody listed, and says which writer dominates. "Never" (found, not
//! named, nothing seen) must stay 0 for an area over long runs before its events may stand for its tracking.
//!
//! **What is counted.** `1` (or `on`, `true`): the textures the layer made for views the title placed
//! (`crate::re_mem::layer_made`), by the harness's keys (`09742b0729f9249a`, `42f7c1c9b6475ede`, ...). `all`:
//! every area the memory hooks know (the reservation the title maps its pages into, `645aab108518de72`, too).
//! Memory in no such area is not counted, but its askings and events are kept all the same (an area can begin
//! over memory asked before).
//!
//! **Nothing changes what tracking decides.** Askings ask, guards guard and refreshes copy as without it; the
//! hooks read their arguments and the guards' bits, and take one lock of their own (the title's faulting threads
//! too), under which no other is taken: areas and other views are looked up before it. It turns the memory hooks'
//! address map on by itself, as the flush census's check mode does (no `VICTORY_RE` needed; with none, nothing is
//! written), and takes that lock for every event and asking: a check run is not a timed run. Off, each hook is
//! one load and a branch.
//!
//! **What it cannot see.** In memory the kernel's scan tracks (not guarded), the title's own stores fault
//! nowhere: they count as "none seen". A store into a view the runtime keeps in its books alone makes the view real
//! first, and counts as that ("views made real"). The values the queue writes into title memory are counted as
//! layer copies; a writer the layer has no hook for at all is what "never" is for.

use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};

use victory_re::event_check::Census;
pub use victory_re::event_check::Writer;

/// What `VICTORY_EVENT_CHECK` asks: 0 nothing; 1 the layer's texture areas (`1`, `on`, `true`); 2 every area
/// the memory hooks know (`all`).
pub fn mode_of(set: Option<&str>) -> u8 {
    match set.map(str::trim) {
        Some("1" | "on" | "true") => 1,
        Some("all") => 2,
        _ => 0,
    }
}

/// The switch, read once.
fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| mode_of(std::env::var("VICTORY_EVENT_CHECK").ok().as_deref()))
}

/// Whether the census runs: one load once read.
#[inline]
pub fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = tests::running() {
        return on;
    }
    mode() != 0
}

/// Whether the memory hooks are to keep their address map though nothing records (the census names areas by
/// it). Never in a test: a test's own census reads a test's own map.
#[inline]
pub(crate) fn tracks_areas() -> bool {
    mode() != 0
}

/// Whether every area is counted, or the layer's texture areas alone.
fn every_area() -> bool {
    #[cfg(test)]
    if let Some(all) = tests::every_area() {
        return all;
    }
    mode() == 2
}

/// The clock every event and asking reads: an event after its bytes are in memory, an asking before it asks.
static CLOCK: AtomicU64 = AtomicU64::new(1);

fn tick() -> u64 {
    CLOCK.fetch_add(1, SeqCst)
}

/// The run's census.
static STATE: Mutex<Option<Census>> = Mutex::new(None);

/// `f` on the census, under its lock. The lock is the last one anything takes: nothing is looked up under it.
fn with<R>(f: impl FnOnce(&mut Census) -> R) -> R {
    #[cfg(test)]
    let f = match tests::run(f) {
        Ok(r) => return r,
        Err(f) => f,
    };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(state.get_or_insert_with(Census::new))
}

/// Whether what `writer` changes at one address changes the same pages at their other addresses too, as the
/// guards take it (`crate::watch`'s `open` opens every view of a page written through one). Storage requests
/// are told at every address by the runtime already, and a remap changes what one address shows.
fn spreads(writer: Writer) -> bool {
    !matches!(writer, Writer::Storage | Writer::Remap)
}

/// `writer` changed title memory `[at, at + len)` (or, for [`Writer::Remap`], what it shows). Told when the bytes
/// are there: an asking that began before this stamp and found them unwritten is followed by one that finds
/// them, and this event names them for it.
pub fn told(at: usize, len: usize, writer: Writer) {
    if !on() || len == 0 {
        return;
    }
    let stamp = tick();
    // (Looked up before the census's lock is taken.)
    let others = if spreads(writer) { crate::watch::other_views(at, len) } else { Vec::new() };
    let end = at.saturating_add(len);
    with(|census| {
        census.event(at as u64, end as u64, writer, stamp);
        for (other, n) in others {
            census.event(other as u64, other.saturating_add(n) as u64, writer, stamp);
        }
    });
}

/// A write of the title's faulted on guarded block `block`: its own store, told as such.
pub(crate) fn title_stored(block: usize) {
    told(block * crate::watch::PAGE, crate::watch::PAGE, Writer::TitleStore);
}

/// An asking is about to ask: its stamp, if the census runs.
#[inline]
pub(crate) fn began() -> Option<u64> {
    on().then(tick)
}

/// The asking that took the stamp `begin` asked the 64 KiB pages `ranges` (`[first, last)` each), found
/// `written` (pages, each with its 4 KiB parts), and of those the guards left the blocks `open` writable.
pub(crate) fn asked(begin: u64, ranges: &[(usize, usize)], written: &[(usize, u16)], open: &[usize]) {
    let page = crate::watch::PAGE as u64;
    let ranges: Vec<(u64, u64)> = ranges.iter().map(|&(a, b)| (a as u64 * page, b as u64 * page)).collect();
    // By area, looked up before the census's lock is taken.
    let mut found = Vec::new();
    for (from, to) in written_runs(written) {
        found.extend(area_of(from, to));
    }
    let open = joined(open.iter().map(|&block| (block as u64 * page, (block as u64 + 1) * page)));
    with(|census| census.asked(begin, &ranges, &found, &open));
}

/// The bytes of `written` (pages with their 4 KiB parts, in page order), as ranges apart, in order.
fn written_runs(written: &[(usize, u16)]) -> Vec<(u64, u64)> {
    let page = crate::watch::PAGE as u64;
    let part = page / 16;
    let mut runs = Vec::new();
    for &(at, parts) in written {
        let mut parts = u32::from(parts);
        while parts != 0 {
            let lo = u64::from(parts.trailing_zeros());
            let hi = lo + u64::from((!(parts >> lo)).trailing_zeros());
            parts &= if hi >= 32 { 0 } else { u32::MAX << hi };
            let base = at as u64 * page;
            runs.push((base + lo * part, base + hi.min(16) * part));
        }
    }
    joined(runs.into_iter())
}

/// Ranges in order, those that touch or overlap as one.
fn joined(ranges: impl Iterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// `[from, to)` by the areas the census counts: the context key where one lies, `None` elsewhere.
fn area_of(from: u64, to: u64) -> Vec<(u64, u64, Option<u64>)> {
    crate::re_mem::census_areas(from, to, every_area()).unwrap_or_else(|| vec![(from, to, None)])
}

/// The title presented: bytes that waited two presents for an event were never named.
pub(crate) fn presented() {
    if !on() {
        return;
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            "event check: on (VICTORY_EVENT_CHECK): every asking of the write tracking is compared with the events \
             the layer saw, and the memory hooks keep their address map; slow, not a timed run"
        );
    });
    with(Census::presented);
}

/// The window's line in the log, and the next window begins.
pub(crate) fn line() {
    if !on() {
        return;
    }
    let window = with(Census::take);
    let scope = if every_area() { "every area the memory hooks know" } else { "the textures the layer made for placed views" };
    tracing::info!("{}", victory_re::event_check::line(&window, scope));
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use victory_re::event_check::{Counts, Window};

    thread_local! {
        /// This thread's census, in place of the run's, and whether it counts every area.
        static OWN: RefCell<Option<Census>> = const { RefCell::new(None) };
        static ALL: Cell<Option<bool>> = const { Cell::new(None) };
    }

    pub(super) fn running() -> Option<bool> {
        OWN.with(|o| o.try_borrow().map_or(Some(true), |o| o.is_some().then_some(true)))
    }

    pub(super) fn every_area() -> Option<bool> {
        ALL.get()
    }

    pub(super) fn run<R, F: FnOnce(&mut Census) -> R>(f: F) -> Result<R, F> {
        OWN.with(|o| match o.borrow_mut().as_mut() {
            Some(c) => Ok(f(c)),
            None => Err(f),
        })
    }

    /// `f` with a census of this thread's own (`all`: every area) in place of the run's; then its window.
    pub(crate) fn with_census<R>(all: bool, f: impl FnOnce() -> R) -> (R, Window) {
        OWN.with(|o| *o.borrow_mut() = Some(Census::new()));
        ALL.set(Some(all));
        let r = f();
        let mut census = OWN.with(|o| o.borrow_mut().take()).expect("a census");
        ALL.set(None);
        (r, census.take())
    }

    #[test]
    fn the_switch() {
        for (set, mode) in [(None, 0), (Some(""), 0), (Some("0"), 0), (Some("2"), 0), (Some("1"), 1), (Some(" on "), 1), (Some("true"), 1), (Some("all"), 2), (Some(" all"), 2)] {
            assert_eq!(mode_of(set), mode, "{set:?}");
        }
    }

    /// Without the switch (every run that does not ask): nothing is on, a hook does nothing, and there is no
    /// census.
    #[test]
    fn nothing_without_the_switch() {
        assert!(!on());
        assert!(!tracks_areas());
        assert_eq!(began(), None);
        told(0x7000_0000, 4096, Writer::Storage);
        title_stored(0x7000);
        presented();
        line();
        assert!(STATE.lock().unwrap().is_none());
    }

    /// The pages an asking found, as bytes: 4 KiB parts in runs, pages that touch as one.
    #[test]
    fn found_pages_are_their_parts() {
        const WHOLE: u16 = u16::MAX;
        let page = crate::watch::PAGE as u64;
        assert_eq!(written_runs(&[]), []);
        assert_eq!(written_runs(&[(3, WHOLE), (4, WHOLE), (6, 0)]), [(3 * page, 5 * page)]);
        assert_eq!(
            written_runs(&[(3, 0b1000_0000_0000_0110), (4, 0b11)]),
            [(3 * page + 4096, 3 * page + 3 * 4096), (3 * page + 15 * 4096, 4 * page + 2 * 4096)]
        );
        assert_eq!(joined([(0, 10), (5, 20), (20, 30), (40, 50)].into_iter()), [(0, 30), (40, 50)]);
    }

    /// Memory the kernel watches for writes, every page written once (as `re_mem`'s tests make theirs).
    fn watched(len: usize) -> usize {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        // SAFETY: a plain allocation, never freed (the test's copy would outlive it).
        let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) } as usize;
        assert_ne!(at, 0);
        for piece in (at..at + len).step_by(4096) {
            // SAFETY: inside the allocation just made.
            unsafe { (piece as *mut u8).write_volatile(0) };
        }
        at
    }

    /// The census at real refreshes (`Shadow::update` over memory the kernel watches, in an area the memory hooks
    /// know by a key): over seeded rounds, 4 KiB pages are written, some told as a storage request's and some
    /// not. Every page written counts as found; those told, as named by storage; the others wait, and two
    /// presents later count as never. And the refresh itself is as without the census: it copies the same bytes,
    /// and the copy holds the title's.
    #[test]
    fn refreshes_are_compared_with_the_events_and_copy_as_before() {
        use crate::shadow::Shadow;
        let _memory = crate::watch::memory_alone();
        const PAGES: usize = 8;
        const KEY: u64 = 0x0974_2b07_29f9_249a;
        let len = PAGES * crate::watch::PAGE;
        let title = watched(len);
        let mut side = vec![0u8; len];
        let copy = Shadow::unbacked(title as u64, side.as_mut_ptr(), len as u64, false);
        let side = side.as_ptr() as usize;
        let same = || {
            // SAFETY: the test's own memory, and the copy's.
            unsafe { std::slice::from_raw_parts(title as *const u8, len) == std::slice::from_raw_parts(side as *const u8, len) }
        };
        let mut seed = 0x5eed_e7e1_0000_0003u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let ((), records) = crate::re_mem::tests::recorded(|| {
            crate::re_mem::tests::allocated_with_key(KEY, title, len);
            // The first asking: nothing to compare, the pages it finds are first takes.
            let (taken, window) = with_census(true, || copy.update(title, len));
            assert_eq!(taken, len);
            let counts = window.areas.get(&KEY).copied().unwrap_or_default();
            assert_eq!((counts.found, counts.first), (len as u64, len as u64));
            for round in 0..200u32 {
                // Pages of 4 KiB written (each byte to a new value), every other one told.
                let pages: std::collections::BTreeMap<usize, bool> =
                    (0..1 + next() % 6).map(|i| (title + (next() % (len as u64 / 4096)) as usize * 4096, i % 2 == 0)).collect();
                let write = || {
                    for &at in pages.keys() {
                        for p in (at..at + 4096).step_by(512) {
                            // SAFETY: inside the test's own memory.
                            unsafe { (p as *mut u8).write_volatile((p as *const u8).read_volatile().wrapping_add(1)) };
                        }
                    }
                };
                let found = pages.len() as u64 * 4096;
                let named = pages.values().filter(|&&t| t).count() as u64 * 4096;
                // Without the census, then the same writes again with it: the same bytes copied.
                write();
                let off = copy.update(title, len);
                assert!(same(), "round {round}: without the census");
                write();
                let (on, window) = with_census(true, || {
                    for (&at, &tell) in &pages {
                        if tell {
                            told(at, 4096, Writer::Storage);
                        }
                    }
                    // A first asking with this census: what it finds is a first take. Then the same pages
                    // written and told again, and asked again: compared.
                    let first = copy.update(title, len);
                    assert_eq!(first, off, "round {round}: bytes copied");
                    write();
                    for (&at, &tell) in &pages {
                        if tell {
                            told(at, 4096, Writer::Storage);
                        }
                    }
                    let again = copy.update(title, len);
                    presented();
                    presented();
                    again
                });
                assert_eq!(on, off, "round {round}: bytes copied");
                assert!(same(), "round {round}: with the census");
                let counts = window.areas.get(&KEY).copied().unwrap_or_default();
                let mut want = Counts { found: 2 * found, first: found, ..Counts::default() };
                want.named[0] = named;
                want.unseen = found - named;
                want.never = found - named;
                assert_eq!(counts, want, "round {round}");
                assert_eq!(window.areas.len(), 1, "round {round}: {window:?}");
            }
        });
        drop(records);
    }

    /// The layer's own writes into title memory are told where they are made, once each, as their writer: a copy
    /// into title memory, a read the kernel made, a remap. A copy out of title memory is no write of it.
    #[test]
    fn the_layers_own_writes_are_told() {
        let _memory = crate::watch::memory_alone();
        let len = 2 * crate::watch::PAGE;
        let title = watched(len);
        let mut ours = vec![5u8; 4096];
        let ((), window) = with_census(true, || {
            crate::host::copy_mapped(title as *mut u8, ours.as_ptr(), 4096, true);
            crate::host::copy_mapped(ours.as_mut_ptr(), title as *const u8, 16, false);
            drop(crate::watch::kernel_writing(title + 4096, 100));
            crate::watch::title_memory_remapped(title + crate::watch::PAGE, crate::watch::PAGE);
        });
        let mut events = [0; 7];
        for writer in [Writer::LayerCopy, Writer::FileRead, Writer::Remap] {
            events[writer.index()] = 1;
        }
        assert_eq!(window.events, events);
        // SAFETY: the test's own memory.
        assert_eq!(unsafe { (title as *const u8).read_volatile() }, 5, "the copy was made");
    }

    /// Bytes in an area the census does not count (a title's own allocation, with the layer's texture areas
    /// alone counted) are not in the window; with every area counted, they are.
    #[test]
    fn only_the_areas_asked_for_are_counted() {
        use crate::shadow::Shadow;
        let _memory = crate::watch::memory_alone();
        const KEY: u64 = 0x645a_ab10_8518_de72;
        let len = 2 * crate::watch::PAGE;
        let title = watched(len);
        let mut side = vec![0u8; len];
        let copy = Shadow::unbacked(title as u64, side.as_mut_ptr(), len as u64, false);
        let ((), records) = crate::re_mem::tests::recorded(|| {
            crate::re_mem::tests::allocated_with_key(KEY, title, len);
            for all in [false, true] {
                // SAFETY: inside the test's own memory.
                unsafe { (title as *mut u8).write_volatile(7) };
                let (_, window) = with_census(all, || copy.update(title, len));
                assert_eq!(window.areas.contains_key(&KEY), all, "{window:?}");
                assert!(window.askings >= 1, "{window:?}");
            }
        });
        drop(records);
    }
}
