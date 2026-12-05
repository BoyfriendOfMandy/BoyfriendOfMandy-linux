//! Diagnostics: what a change of the title's views costs, counted while views change, in a line per frame
//! window ([`line`]). Counted only, nothing changes; diagnostics builds (and tests) alone count.
//!
//! Stage 0 of design 4 (the guards' lock split, "written" carried by the page, the tracker's lock split, fewer
//! calls per view; independent audit, section 4.7 and slices 02 and 06). Its later stages are sized by numbers
//! nobody has counted on the street, while the title streams:
//! - the host calls that change a mapping, by kind, and their time ([`Call`], [`timed`]). The audit derives 460
//!   to 840 a frame from 3,000 to 5,500 views a second (D, slice 06, `crates/victory-hle/src/modules/xmem.rs`
//!   map path); hands off at the boat it is 1 a frame (M, J:371). If it is a few a frame on the street too,
//!   the design drops its stage 4;
//! - the locks a change takes ([`Lock`], [`locked`]): about ten by the code (D, slice 06), counted here by
//!   lock;
//! - the views shown at an address over the very page it showed last ([`Before::Same`]), against over another
//!   page or where nothing was: what the design's stage 2 would stop telling as wholly written (7 to 13 MB a
//!   frame from this cause, D, slice 06);
//! - the pages shown at a second address while shown at another (the title maps each streamed page into its
//!   pool and then into its tiled heap, `xmem.rs` at `lean`);
//! - the waits for the guards' lock (`crate::watch`'s `GUARDS`) by what the thread holding it and the thread
//!   waiting were doing ([`Doing`]): 42 waits a frame, 16.2 ms over threads at the boat (M, J:374), not yet
//!   told apart. The design's stage 3 splits that lock; this says between whom the waits are.
//!
//! A change is what `crate::title_memory_remapping` is held for: one of the title's mapping calls, or a group
//! of up to 64 pages of a scatter or of the card's page-mapping copies. Its locks are those its thread, and a
//! mapping thread helping it, take of the eleven [`Lock`] names; not counted: Wine's own lock inside each
//! host call (slice 09), and `xmem`'s mapping window, taken once in 250 ms. Host calls are counted wherever
//! they are made, in a change or not.
//!
//! The counts are added by the title's mapping thread, `xmem`'s mapping pool, the fault handler and the
//! submitting threads: [`Striped`], a cache line apart by thread. Nothing here allocates, and the fault
//! handler's part is a few thread-local reads, an atomic store and adds.

#![cfg_attr(not(feature = "diagnostics"), allow(dead_code))]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::stripes::Striped;

/// Whether this build counts.
pub(crate) const COUNTING: bool = cfg!(any(test, feature = "diagnostics"));

/// The host calls that change a mapping, by kind ([`timed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// A view taken away: unmapped to a placeholder, or decommitted under Wine with `VICTORY_WINE_MAP=1`.
    Hide,
    /// A placeholder cut to a view's size.
    Split,
    /// A view mapped: `MapViewOfFile3`, or the host's `mmap` under Wine.
    Map,
    /// The kernel tracker's own part of showing or hiding a view (`VICTORY_WRITE_TRACK=scan`): its userfaultfd
    /// calls, the scan of a view that goes, its books. Not the map or unmap it wraps, which count apart.
    Track,
    /// A view's pages committed.
    Commit,
}

const CALLS: usize = 5;
const CALL_NAMES: [&str; CALLS] = ["hide", "split", "map", "track", "commit"];

/// The locks a change of views takes, by lock ([`locked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    /// The change's own (`crate::title_memory_remapping`): every read of title memory in place waits for it.
    Remapping,
    /// The guards' (`crate::watch`).
    Guards,
    /// The GPU side's census of the views (`crate::inplace`).
    Views,
    /// The descriptors' notes of ranges remapped (`crate::descriptor::host::remapped`).
    Descriptors,
    /// The tickets of textures copied back (`crate::texback`).
    Textures,
    /// The runtime's views (`victory-hle`'s `xmem`, `PHYSICAL`).
    Physical,
    /// Where each page is shown (`xmem`'s `SHOWN`).
    Shown,
    /// The title's pages (`xmem`'s `PAGES`).
    PageTable,
    /// Views kept in the books alone (`xmem`'s `LAZY`).
    Lazy,
    /// The reservations standing for placeholders (`wine_map`'s `SPACES`).
    Spaces,
    /// The kernel tracker's books (`victory_core::linux_abi::Tracker`).
    Tracker,
}

const LOCKS: usize = 11;
const LOCK_NAMES: [&str; LOCKS] =
    ["remapping", "guards", "views", "descriptors", "textures", "physical", "shown", "page table", "lazy", "spaces", "tracker"];

/// What a thread that holds or waits for the guards' lock is doing ([`doing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    /// None of the others.
    Other,
    /// Asking what of title memory was written (a submission's refreshes: `crate::watch`'s `guard`).
    Asking,
    /// The fault handler: a write of the title's to a guarded block.
    Fault,
    /// A change of the title's views (`crate::title_memory_remapping` held, or a mapping thread helping one).
    Change,
    /// Being told of title memory written, allocated or freed outside a change.
    Told,
}

const DOINGS: usize = 5;
const DOING_NAMES: [&str; DOINGS] = ["other", "asking", "fault", "change", "told"];

/// What a 64 KiB page shown at an address is, against what the address showed last ([`shown_over`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Before {
    /// Nothing was shown there yet.
    Nothing,
    /// The same page: the same bytes are back.
    Same,
    /// Another page.
    Other,
}

/// Changes of views (each `crate::title_memory_remapping` held), and their nanoseconds.
const CHANGES: usize = 0;
const CHANGE_NS: usize = 1;
/// 64 KiB pages shown; of them over the same page, over another ([`Before`]); shown at another address too.
const SHOWN: usize = 2;
const SHOWN_SAME: usize = 3;
const SHOWN_OTHER: usize = 4;
const SHOWN_TWICE: usize = 5;
/// 64 KiB pages taken away.
const GONE: usize = 6;
/// Locks taken in changes, by [`Lock`].
const LOCKS_AT: usize = 7;
/// Host calls by [`Call`]: calls, nanoseconds of their own.
const CALLS_AT: usize = LOCKS_AT + LOCKS;
/// Waits for the guards' lock by holder and waiter ([`Doing`]): waits, nanoseconds.
const WAITS_AT: usize = CALLS_AT + 2 * CALLS;
const COUNT: usize = WAITS_AT + 2 * DOINGS * DOINGS;

/// A value on a cache line of its own.
#[repr(align(64))]
struct Apart<T>(T);

/// The counts, and what the guards' lock's holder is doing.
pub(crate) struct Census {
    counts: Striped<COUNT>,
    holder: Apart<AtomicU8>,
}

static CENSUS: Census = Census::new();

thread_local! {
    /// This thread is in a change of views, its own or one it helps.
    static IN_CHANGE: Cell<bool> = const { Cell::new(false) };
    /// What this thread is doing outside a change ([`Doing`] as a number).
    static DOING_NOW: Cell<u8> = const { Cell::new(Doing::Other as u8) };
    /// Nanoseconds of the timed calls made inside the one under way on this thread ([`timed`]).
    static INNER_NS: Cell<u64> = const { Cell::new(0) };
}

/// What this thread is doing, for the guards' lock.
fn doing_now() -> usize {
    if IN_CHANGE.get() { Doing::Change as usize } else { usize::from(DOING_NOW.get()) }
}

impl Census {
    pub(crate) const fn new() -> Census {
        Census { counts: Striped::new(), holder: Apart(AtomicU8::new(Doing::Other as u8)) }
    }

    fn timed<T>(&self, call: Call, f: impl FnOnce() -> T) -> T {
        let inner = INNER_NS.get();
        let began = std::time::Instant::now();
        let done = f();
        let ns = began.elapsed().as_nanos() as u64;
        let nested = INNER_NS.get().wrapping_sub(inner);
        INNER_NS.set(inner.wrapping_add(ns));
        self.counts.add(CALLS_AT + 2 * call as usize, 1);
        self.counts.add(CALLS_AT + 2 * call as usize + 1, ns.saturating_sub(nested));
        done
    }

    fn locked(&self, lock: Lock) {
        if IN_CHANGE.get() {
            self.counts.add(LOCKS_AT + lock as usize, 1);
        }
    }

    /// The guards' lock was taken by this thread.
    fn taken(&self) {
        self.holder.0.store(doing_now() as u8, Ordering::Relaxed);
        self.locked(Lock::Guards);
    }

    /// This thread waited `ns` for the guards' lock, which a thread doing `holder` held when it began to.
    fn waited(&self, holder: u8, ns: u64) {
        let pair = usize::from(holder).min(DOINGS - 1) * DOINGS + doing_now();
        self.counts.add(WAITS_AT + 2 * pair, 1);
        self.counts.add(WAITS_AT + 2 * pair + 1, ns);
    }

    fn shown(&self, before: Before, twice: bool) {
        self.counts.add(SHOWN, 1);
        match before {
            Before::Same => self.counts.add(SHOWN_SAME, 1),
            Before::Other => self.counts.add(SHOWN_OTHER, 1),
            Before::Nothing => {}
        }
        if twice {
            self.counts.add(SHOWN_TWICE, 1);
        }
    }
}

/// A change of views begins on this thread (`crate::title_memory_remapping`, its lock just taken); it ends
/// when what this returns goes.
pub(crate) fn change_begins() -> Change {
    if !COUNTING {
        return Change { began: None, was: false };
    }
    let was = IN_CHANGE.replace(true);
    CENSUS.locked(Lock::Remapping);
    Change { began: Some(std::time::Instant::now()), was }
}

/// A change of views under way ([`change_begins`]).
pub(crate) struct Change {
    began: Option<std::time::Instant>,
    was: bool,
}

impl Drop for Change {
    fn drop(&mut self) {
        let Some(began) = self.began else { return };
        IN_CHANGE.set(self.was);
        if !self.was {
            CENSUS.counts.add(CHANGES, 1);
            CENSUS.counts.add(CHANGE_NS, began.elapsed().as_nanos() as u64);
        }
    }
}

/// A thread of `victory-hle`'s mapping pool does part of a change begun on another, until what this returns
/// goes: its locks count with the change's.
pub fn helping() -> Helping {
    Helping(COUNTING.then(|| IN_CHANGE.replace(true)))
}

/// Part of a change on a thread that helps it ([`helping`]).
pub struct Helping(Option<bool>);

impl Drop for Helping {
    fn drop(&mut self) {
        if let Some(was) = self.0 {
            IN_CHANGE.set(was);
        }
    }
}

/// `lock` was taken: counted when this thread is in a change of views.
#[inline]
pub fn locked(lock: Lock) {
    if COUNTING {
        CENSUS.locked(lock);
    }
}

/// Runs `f`, a host call that changes a mapping, counted and timed as `call`. Its time is its own: a timed
/// call inside it (the map a tracker's part wraps) counts apart and not twice.
#[inline]
pub fn timed<T>(call: Call, f: impl FnOnce() -> T) -> T {
    if !COUNTING {
        return f();
    }
    CENSUS.timed(call, f)
}

/// This thread does `what` until what this returns goes, unless it does something already (the outer counts)
/// or is in a change of views.
pub(crate) fn doing(what: Doing) -> Doer {
    if !COUNTING || DOING_NOW.get() != Doing::Other as u8 {
        return Doer(false);
    }
    DOING_NOW.set(what as u8);
    Doer(true)
}

/// What a thread does ([`doing`]): whether this one set it.
pub(crate) struct Doer(bool);

impl Drop for Doer {
    fn drop(&mut self) {
        if self.0 {
            DOING_NOW.set(Doing::Other as u8);
        }
    }
}

/// The guards' lock was taken by this thread (`crate::watch`'s `guards`).
#[inline]
pub(crate) fn guards_taken() {
    if COUNTING {
        CENSUS.taken();
    }
}

/// What the guards' lock's holder is doing, as a thread about to wait for it finds it.
#[inline]
pub(crate) fn guards_holder() -> u8 {
    if COUNTING { CENSUS.holder.0.load(Ordering::Relaxed) } else { 0 }
}

/// The time now, in a build that counts (for [`guards_waited`]).
#[inline]
pub(crate) fn now() -> Option<std::time::Instant> {
    COUNTING.then(std::time::Instant::now)
}

/// This thread waited since `began` ([`now`]) for the guards' lock, held by a thread doing `holder`
/// ([`guards_holder`]).
#[inline]
pub(crate) fn guards_waited(holder: u8, began: Option<std::time::Instant>) {
    if let Some(began) = began {
        CENSUS.waited(holder, began.elapsed().as_nanos() as u64);
    }
}

/// A 64 KiB page was shown at an address: `before`, what the address showed last; `twice`, whether the
/// page is shown at another address too.
pub(crate) fn shown(before: Before, twice: bool) {
    if COUNTING {
        CENSUS.shown(before, twice);
    }
}

/// `pages` 64 KiB pages shown were taken away.
pub(crate) fn gone(pages: usize) {
    if COUNTING {
        CENSUS.counts.add(GONE, pages as u64);
    }
}

/// `page` (a section and the offset of a 64 KiB page in it) is shown at `at`: what `last` (by address, the
/// page each showed last) says of it. `last` then holds it.
pub(crate) fn shown_over(last: &mut BTreeMap<usize, (usize, u64)>, at: usize, page: (usize, u64)) -> Before {
    match last.insert(at, page) {
        None => Before::Nothing,
        Some(was) if was == page => Before::Same,
        Some(_) => Before::Other,
    }
}

/// The section `section` is let go (its handle may be given out again): what `last` held of it is
/// forgotten, so that a new section with the same handle is not taken for it.
pub(crate) fn section_gone(last: &mut BTreeMap<usize, (usize, u64)>, section: usize) {
    last.retain(|_, page| page.0 != section);
}

/// For tests of what feeds it: the census's views shown, of them over the same page, over another, at
/// another address too, and the views taken away, so far.
#[cfg(test)]
pub(crate) fn shown_so_far() -> [u64; 5] {
    [SHOWN, SHOWN_SAME, SHOWN_OTHER, SHOWN_TWICE, GONE].map(|which| CENSUS.counts.get(which))
}

/// For tests of what feeds it: the census's waits for the guards' lock held by a thread doing `holder` and
/// waited for by one doing `waiter`, so far.
#[cfg(test)]
pub(crate) fn waits_so_far(holder: Doing, waiter: Doing) -> u64 {
    CENSUS.counts.get(WAITS_AT + 2 * (holder as usize * DOINGS + waiter as usize))
}

/// The window's line, per frame, if anything was counted; the counts start again.
pub(crate) fn line(frames: f64) {
    if let Some(text) = text(&CENSUS.counts.take(), frames) {
        tracing::info!("{text}");
    }
}

/// [`line`]'s text from the counts of a window of `frames` frames.
fn text(c: &[u64; COUNT], frames: f64) -> Option<String> {
    let waits: u64 = (0..DOINGS * DOINGS).map(|pair| c[WAITS_AT + 2 * pair]).sum();
    let calls: u64 = (0..CALLS).map(|call| c[CALLS_AT + 2 * call]).sum();
    if c[CHANGES] == 0 && waits == 0 && calls == 0 {
        return None;
    }
    let frames = frames.max(1.0);
    let per = |n: u64| n as f64 / frames;
    let ms = |ns: u64| ns as f64 / 1e6 / frames;
    let locks: u64 = c[LOCKS_AT..LOCKS_AT + LOCKS].iter().sum();
    let changes = c[CHANGES].max(1) as f64;
    let by_lock: Vec<String> = LOCK_NAMES
        .iter()
        .enumerate()
        .filter(|&(i, _)| c[LOCKS_AT + i] != 0)
        .map(|(i, name)| format!("{name} {:.1}", c[LOCKS_AT + i] as f64 / changes))
        .collect();
    let by_call: Vec<String> = CALL_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name} {:.0} ({:.2} ms)", per(c[CALLS_AT + 2 * i]), ms(c[CALLS_AT + 2 * i + 1])))
        .collect();
    let mut pairs: Vec<(usize, u64, u64)> =
        (0..DOINGS * DOINGS).map(|p| (p, c[WAITS_AT + 2 * p], c[WAITS_AT + 2 * p + 1])).filter(|p| p.1 != 0).collect();
    pairs.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    let by_pair: Vec<String> = pairs
        .iter()
        .map(|&(p, n, ns)| format!("{} held, {} waited {:.1} ({:.2} ms)", DOING_NAMES[p / DOINGS], DOING_NAMES[p % DOINGS], per(n), ms(ns)))
        .collect();
    let shown = c[SHOWN];
    Some(format!(
        "changes of the title's views per frame (design 4, stage 0): {:.1} changes, {:.2} ms on their threads; views of \
         64 KiB shown {:.1} ({:.1} over the page their address showed last, {:.1} over another, {:.1} where none was; \
         {:.1} of a page shown at another address too), taken away {:.1}; locks taken in changes {:.1}, {:.1} a \
         change ({}); host calls {}; waits for the guards' lock by what the holder and the waiter did: {}",
        per(c[CHANGES]),
        ms(c[CHANGE_NS]),
        per(shown),
        per(c[SHOWN_SAME]),
        per(c[SHOWN_OTHER]),
        per(shown.saturating_sub(c[SHOWN_SAME] + c[SHOWN_OTHER])),
        per(c[SHOWN_TWICE]),
        per(c[GONE]),
        per(locks),
        locks as f64 / changes,
        if by_lock.is_empty() { "none".to_string() } else { by_lock.join(", ") },
        by_call.join(", "),
        if by_pair.is_empty() { "none".to_string() } else { by_pair.join("; ") },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits awake `us` microseconds.
    fn busy(us: u64) {
        let began = std::time::Instant::now();
        while (began.elapsed().as_micros() as u64) < us {
            std::hint::spin_loop();
        }
    }

    /// A timed call's time is its own: the call it wraps counts apart, once, and the sum of both is the
    /// outer call's whole time.
    #[test]
    fn a_timed_call_inside_another_counts_apart() {
        static C: Census = Census::new();
        let began = std::time::Instant::now();
        let got = C.timed(Call::Track, || {
            busy(2000);
            let inner = C.timed(Call::Map, || {
                busy(3000);
                7
            });
            busy(1000);
            inner * 2
        });
        let whole = began.elapsed().as_nanos() as u64;
        assert_eq!(got, 14);
        let c = C.counts.take();
        let (track, map) = (CALLS_AT + 2 * Call::Track as usize, CALLS_AT + 2 * Call::Map as usize);
        assert_eq!((c[track], c[map]), (1, 1), "one call each");
        assert!(c[map + 1] >= 3_000_000 && c[track + 1] >= 3_000_000, "{} {}", c[map + 1], c[track + 1]);
        assert!(c[track + 1] < 3_000_000 + whole - c[map + 1], "the map's time is not the tracker's too");
        assert!(c[track + 1] + c[map + 1] <= whole);
        assert_eq!(c[CALLS_AT + 2 * Call::Hide as usize], 0);
    }

    /// Locks count only on a thread in a change, its own or one it helps; a change is counted once, when it
    /// ends, with its time.
    #[test]
    fn locks_count_only_in_a_change() {
        static C: Census = Census::new();
        std::thread::scope(|s| {
            s.spawn(|| {
                C.locked(Lock::Physical);
                assert_eq!(C.counts.get(LOCKS_AT + Lock::Physical as usize), 0, "not in a change");
                {
                    // (As `change_begins`, on this census.)
                    let was = IN_CHANGE.replace(true);
                    C.locked(Lock::Remapping);
                    C.locked(Lock::Physical);
                    C.locked(Lock::Physical);
                    std::thread::scope(|s| {
                        s.spawn(|| {
                            C.locked(Lock::Spaces);
                            let _helping = helping();
                            C.locked(Lock::Tracker);
                        });
                    });
                    IN_CHANGE.set(was);
                }
                C.locked(Lock::Shown);
            });
        });
        let c = C.counts.take();
        let at = |lock: Lock| c[LOCKS_AT + lock as usize];
        assert_eq!(
            [at(Lock::Remapping), at(Lock::Physical), at(Lock::Spaces), at(Lock::Tracker), at(Lock::Shown)],
            [1, 2, 0, 1, 0]
        );
        // And the change itself, on the real census's thread-local: counted once, with its time.
        std::thread::spawn(|| {
            let before = CENSUS.counts.get(CHANGES);
            {
                let _change = change_begins();
                assert!(IN_CHANGE.get());
                busy(100);
            }
            assert!(!IN_CHANGE.get());
            assert!(CENSUS.counts.get(CHANGES) > before);
        })
        .join()
        .unwrap();
    }

    /// Waits for the guards' lock are told by what the holder and the waiter were doing: a thread in a
    /// change holds a lock taken as the guards' is, and one asking waits for it.
    #[test]
    fn waits_are_told_by_holder_and_waiter() {
        static C: Census = Census::new();
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        /// Set once the waiter has found the lock held: the holder keeps it until then, so the test does not
        /// depend on when the waiter's thread is run.
        static FOUND_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        /// As `crate::watch`'s `guards` takes its lock.
        fn take(c: &Census) -> std::sync::MutexGuard<'static, ()> {
            let held = match LOCK.try_lock() {
                Ok(held) => held,
                Err(_) => {
                    let (holder, began) = (c.holder.0.load(Ordering::Relaxed), std::time::Instant::now());
                    FOUND_HELD.store(true, Ordering::Release);
                    let held = LOCK.lock().unwrap();
                    c.waited(holder, began.elapsed().as_nanos() as u64);
                    held
                }
            };
            c.taken();
            held
        }
        let (holding, held) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(move || {
                IN_CHANGE.set(true);
                let _held = take(&C);
                holding.send(()).unwrap();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                while !FOUND_HELD.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
                    std::thread::yield_now();
                }
                busy(20_000);
                IN_CHANGE.set(false);
            });
            held.recv().unwrap();
            s.spawn(|| {
                let _asking = doing(Doing::Asking);
                // (Inside another: the outer counts.)
                let _fault = doing(Doing::Fault);
                drop(take(&C));
            });
        });
        let c = C.counts.take();
        let pair = Doing::Change as usize * DOINGS + Doing::Asking as usize;
        assert_eq!(c[WAITS_AT + 2 * pair], 1, "a change held, an asking waited");
        assert!(c[WAITS_AT + 2 * pair + 1] > 1_000_000, "and waited the while");
        let others: u64 = (0..DOINGS * DOINGS).filter(|&p| p != pair).map(|p| c[WAITS_AT + 2 * p]).sum();
        assert_eq!(others, 0);
        assert_eq!(c[LOCKS_AT + Lock::Guards as usize], 1, "the guards taken once in a change");
        assert_eq!(DOING_NOW.get(), Doing::Other as u8);
    }

    /// A page shown again at its address is told from one shown over another page and from the first one
    /// there; a section let go is forgotten.
    #[test]
    fn a_page_shown_again_is_told_apart() {
        const K64: u64 = 64 << 10;
        let mut last = BTreeMap::new();
        let (a, b) = (0x10_0000_0000usize, 0x10_0001_0000usize);
        assert_eq!(shown_over(&mut last, a, (7, 0)), Before::Nothing);
        assert_eq!(shown_over(&mut last, a, (7, 0)), Before::Same);
        assert_eq!(shown_over(&mut last, a, (7, K64)), Before::Other);
        assert_eq!(shown_over(&mut last, a, (8, K64)), Before::Other, "another section, the same offset");
        assert_eq!(shown_over(&mut last, b, (8, K64)), Before::Nothing, "the same page at another address");
        assert_eq!(shown_over(&mut last, b, (8, K64)), Before::Same);
        section_gone(&mut last, 8);
        assert_eq!(shown_over(&mut last, a, (8, K64)), Before::Nothing, "its handle given out again");
        static C: Census = Census::new();
        for (before, twice) in [(Before::Nothing, false), (Before::Same, true), (Before::Same, false), (Before::Other, true)] {
            C.shown(before, twice);
        }
        let c = C.counts.take();
        assert_eq!([c[SHOWN], c[SHOWN_SAME], c[SHOWN_OTHER], c[SHOWN_TWICE]], [4, 2, 1, 2]);
    }

    /// Counts from many threads at once total once, each where it belongs.
    #[test]
    fn counts_from_many_threads_total_once() {
        static C: Census = Census::new();
        std::thread::scope(|s| {
            for t in 0..16 {
                s.spawn(move || {
                    let _helping = helping();
                    for i in 0..1000 {
                        C.locked(if i % 2 == 0 { Lock::Guards } else { Lock::Shown });
                        C.timed(if t % 2 == 0 { Call::Map } else { Call::Hide }, || ());
                    }
                });
            }
        });
        let c = C.counts.take();
        assert_eq!([c[LOCKS_AT + Lock::Guards as usize], c[LOCKS_AT + Lock::Shown as usize]], [8000, 8000]);
        assert_eq!([c[CALLS_AT + 2 * Call::Map as usize], c[CALLS_AT + 2 * Call::Hide as usize]], [8000, 8000]);
        assert_eq!(C.counts.take(), [0; COUNT]);
    }

    /// The line says each count per frame, and nothing when nothing was counted.
    #[test]
    fn the_line_says_per_frame() {
        assert_eq!(text(&[0; COUNT], 10.0), None);
        let mut c = [0u64; COUNT];
        c[CHANGES] = 40;
        c[CHANGE_NS] = 20_000_000;
        c[SHOWN] = 100;
        c[SHOWN_SAME] = 60;
        c[SHOWN_OTHER] = 30;
        c[SHOWN_TWICE] = 50;
        c[GONE] = 90;
        c[LOCKS_AT + Lock::Remapping as usize] = 40;
        c[LOCKS_AT + Lock::Guards as usize] = 120;
        c[CALLS_AT + 2 * Call::Map as usize] = 100;
        c[CALLS_AT + 2 * Call::Map as usize + 1] = 4_500_000;
        let pair = Doing::Change as usize * DOINGS + Doing::Asking as usize;
        c[WAITS_AT + 2 * pair] = 30;
        c[WAITS_AT + 2 * pair + 1] = 6_000_000;
        let line = text(&c, 10.0).unwrap();
        for part in [
            "4.0 changes, 2.00 ms on their threads",
            "views of 64 KiB shown 10.0 (6.0 over the page their address showed last, 3.0 over another, 1.0 where none was",
            "5.0 of a page shown at another address too), taken away 9.0",
            "locks taken in changes 16.0, 4.0 a change (remapping 1.0, guards 3.0)",
            "map 10 (0.45 ms)",
            "change held, asking waited 3.0 (0.60 ms)",
        ] {
            assert!(line.contains(part), "{part:?} in {line:?}");
        }
    }
}
