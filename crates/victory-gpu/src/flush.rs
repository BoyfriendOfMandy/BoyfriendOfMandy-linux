//! The title's cache-line flushes in the layer (`VICTORY_FLUSH_HOOK=1`; off without it): drained once a
//! frame, counted by area, and in check mode compared with what the write tracking finds changed
//! (docs/reverse-engineering.md, "The title's flushes").
//!
//! The title calls one small function right after it fills memory the card reads; with the switch the loader
//! makes that function's entry a jump to `victory_re::flush::handler`, which keeps each call's start and length
//! in a buffer of the calling thread. Here the layer takes them out, at every present ([`presented`]), and
//! counts them into a census (`victory_re::flush::Census`, where the arithmetic and its tests are). A line a
//! window of the log says what the window held ([`line`]).
//!
//! **Nothing else changes.** The write tracking asks, guards, compares and copies as it does without the
//! switch; no copy takes a flushed range for a change. This is the census that says whether one could.
//!
//! **Areas.** A flush is counted for the area its bytes lie in, by the context key the reports use. The layer
//! knows areas only while the memory hooks keep their address map (`crate::re_mem`): in a `--mem` session, or
//! with check mode, which turns the map on by itself. Without it the line gives the totals alone.
//!
//! **Check mode** (`VICTORY_FLUSH_CHECK=1` beside the hook, diagnostics builds): at every refresh of a host
//! copy by the write tracking (`Shadow::copy_stale`), the pages it takes again are compared before and after,
//! and every byte the refresh changed in the copy is looked up: did a flush cover it since this copy's refresh
//! of those bytes before? Bytes none covered, per area and window, are the whole question: 0 over a long run
//! says the flushes are a complete list of that area's changes. It costs a second copy of everything a refresh
//! takes and the memory hooks' map, so a check run is not a timed one. What it cannot see is written at
//! [`refreshed`].

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use victory_re::flush::{Area, Census};

/// Check mode is on: refreshes are compared, and the memory hooks keep their address map.
static CHECK: AtomicBool = AtomicBool::new(false);

struct State {
    census: Census,
    /// Flushes just drained (kept for its room).
    drained: Vec<(usize, usize)>,
}

impl State {
    fn new(check: bool) -> State {
        State { census: Census::new(check), drained: Vec::new() }
    }

    /// Every flush the threads' buffers hold goes into the census.
    fn drain(&mut self) {
        self.drained.clear();
        #[cfg(test)]
        let lost = tests::drain(&mut self.drained);
        #[cfg(not(test))]
        let lost = victory_re::flush::drain(&mut self.drained);
        if !self.drained.is_empty() || lost != 0 {
            self.census.flushes(&self.drained, lost, &mut area_of);
        }
    }
}

/// The run's census, once the title's function is hooked.
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    #[cfg(test)]
    let f = match tests::run(f) {
        Ok(r) => return r,
        Err(f) => f,
    };
    STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f)
}

/// `[from, to)` by area: the keys of the memory hooks' chunks there, `None` where there is no chunk or no map.
fn area_of(from: u64, to: u64) -> Vec<(u64, u64, Area)> {
    #[cfg(feature = "diagnostics")]
    if let Some(pieces) = crate::re_mem::keyed(from, to) {
        return pieces;
    }
    vec![(from, to, None)]
}

/// Whether the layer can name areas now.
fn areas_known() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        crate::re_mem::on()
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        false
    }
}

/// `VICTORY_FLUSH_CHECK`: `1` (or `on`, `true`) asks for check mode.
pub fn check_asked(set: Option<&str>) -> bool {
    matches!(set.map(str::trim), Some("1" | "on" | "true"))
}

/// The address the loader makes the title's flush function jump to.
pub fn handler() -> usize {
    victory_re::flush::handler as unsafe extern "win64" fn(usize, usize) as usize
}

/// From now on the handler hands each of the title's flushes to `feed` too (`VICTORY_HEAP_FEED`: victory-loader
/// `heap_events::written_back`, the fed graphics heap's main statement), whether or not the census keeps them.
pub fn feed_to(feed: fn(usize, usize)) {
    victory_re::flush::feed_to(feed);
}

/// The loader hooked the title's function (`victory_loader::flush_hook`, `Hooked::Done`): from now on its
/// calls are kept and counted. Check mode with `VICTORY_FLUSH_CHECK=1`, in a diagnostics build.
pub fn hooked() {
    let asked = check_asked(std::env::var("VICTORY_FLUSH_CHECK").ok().as_deref());
    let check = asked && cfg!(feature = "diagnostics");
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State::new(check));
    CHECK.store(check, Relaxed);
    victory_re::flush::enable();
    if asked && !check {
        tracing::warn!("flush check: VICTORY_FLUSH_CHECK is ignored, this is a release build (the check is in the diagnostics build)");
    } else if check {
        tracing::info!(
            "flush check: on (VICTORY_FLUSH_CHECK): every refresh of a host copy is compared with the title's \
             flushes, and the memory hooks keep their address map; slow, not a timed run"
        );
    }
}

/// The title's function was not hooked (the switch off, or the site refused): check mode asked for alone does
/// nothing, and says so.
pub fn not_hooked() {
    if check_asked(std::env::var("VICTORY_FLUSH_CHECK").ok().as_deref()) {
        tracing::warn!("flush check: VICTORY_FLUSH_CHECK does nothing without the hook (VICTORY_FLUSH_HOOK=1, and a site that matches)");
    }
}

/// Whether the title's flushes are kept: one relaxed load.
#[inline]
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if tests::running() {
        return true;
    }
    victory_re::flush::enabled()
}

/// Whether refreshes are compared (check mode): one relaxed load.
#[cfg(feature = "diagnostics")]
#[inline]
pub(crate) fn checks() -> bool {
    #[cfg(test)]
    if let Some(check) = tests::checking() {
        return check;
    }
    CHECK.load(Relaxed)
}

/// Whether the memory hooks are to keep their address map though nothing records (check mode names areas by
/// it). Never in a test: a test's own census reads a test's own map.
#[cfg(feature = "diagnostics")]
#[inline]
pub(crate) fn tracks_areas() -> bool {
    CHECK.load(Relaxed)
}

/// The title presented: the frame's flushes are taken out of the threads' buffers and counted.
#[inline]
pub(crate) fn presented() {
    if !on() {
        return;
    }
    with(|s| {
        s.drain();
        s.census.presented();
    });
}

/// Check mode: a refresh of copy `copy` took `[from, to)` of pages it had taken before, and changed `changed`
/// (ranges inside it, in address order, apart) in the copy.
///
/// The flushes made so far are counted first, so that a flush counts as made before this refresh exactly if
/// the title's thread had called it by now.
///
/// What this cannot tell apart, all counted as changed and not flushed where no flush covers them:
/// - bytes the title wrote and has not flushed *yet* (the refresh ran between the write and the flush): the
///   census follows them for two presents and counts them "late" when the flush comes;
/// - bytes shaders wrote that a landing put into the copy while the refresh ran;
/// - bytes written by something that never flushes (the runtime's own writes into title memory, DirectStorage).
///
/// And what it can miss: a flush that came late for one change stays on the books, and covers a later change
/// of the same lines found before the copy's next refresh.
#[cfg(feature = "diagnostics")]
pub(crate) fn refreshed(copy: u64, from: u64, to: u64, changed: &[(u64, u64)]) {
    with(|s| {
        s.drain();
        s.census.refreshed(copy, from, to, changed, &mut area_of);
    });
}

/// Check mode: host copy `copy` is let go; what the census remembered of its refreshes goes with it.
#[cfg(feature = "diagnostics")]
#[inline]
pub(crate) fn copy_dropped(copy: u64) {
    if checks() {
        with(|s| s.census.dropped(copy));
    }
}

/// Check mode: a refresh took `[from, to)` of pages its copy had never taken (nothing to compare).
#[cfg(feature = "diagnostics")]
pub(crate) fn first(from: u64, to: u64) {
    with(|s| s.census.first(from, to, &mut area_of));
}

/// The window's lines in the log (`frames`: its frames), and the next window begins.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    for line in with(|s| lines(s, frames)).unwrap_or_default() {
        tracing::info!("{line}");
    }
}

fn lines(state: &mut State, frames: f64) -> Vec<String> {
    let window = state.census.take();
    let mut out = vec![victory_re::flush::calls_line(&window, frames, areas_known())];
    if state.census.checks() {
        out.push(victory_re::flush::check_line(&window));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;

    thread_local! {
        /// This thread's census, in place of the run's, and the flushes its drain finds.
        static OWN: RefCell<Option<State>> = const { RefCell::new(None) };
        static FLUSHES: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn running() -> bool {
        OWN.with(|o| o.try_borrow().map_or(true, |o| o.is_some()))
    }

    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(super) fn checking() -> Option<bool> {
        OWN.with(|o| o.try_borrow().ok().and_then(|o| o.as_ref().map(|s| s.census.checks())))
    }

    pub(super) fn run<R, F: FnOnce(&mut State) -> R>(f: F) -> Result<Option<R>, F> {
        OWN.with(|o| match o.borrow_mut().as_mut() {
            Some(s) => Ok(Some(f(s))),
            None => Err(f),
        })
    }

    pub(super) fn drain(out: &mut Vec<(usize, usize)>) -> u64 {
        out.append(&mut FLUSHES.with_borrow_mut(std::mem::take));
        0
    }

    /// A flush of the title's on this thread, as the handler would keep it.
    pub(crate) fn flush(start: usize, length: usize) {
        FLUSHES.with_borrow_mut(|f| f.push((start, length)));
    }

    /// `f` with a census of this thread's own (`check`: in check mode) in place of the run's; then its window.
    pub(crate) fn with_census<R>(check: bool, f: impl FnOnce() -> R) -> (R, victory_re::flush::Window) {
        OWN.with(|o| *o.borrow_mut() = Some(State::new(check)));
        FLUSHES.with_borrow_mut(Vec::clear);
        let r = f();
        let mut state = OWN.with(|o| o.borrow_mut().take()).expect("a census");
        (r, state.census.take())
    }

    #[test]
    fn the_check_switch() {
        for (set, on) in [(None, false), (Some(""), false), (Some("0"), false), (Some("2"), false), (Some("1"), true), (Some(" on "), true), (Some("true"), true)] {
            assert_eq!(check_asked(set), on, "{set:?}");
        }
    }

    /// With nothing hooked (every run without the switch): nothing is on, a present and a window's end do
    /// nothing, there is no census and the handler's buffers are not read. The handler's address is that of
    /// the recorder's handler.
    #[test]
    fn nothing_without_the_hook() {
        assert!(!on());
        assert!(!CHECK.load(Relaxed));
        presented();
        line(100.0);
        assert!(STATE.lock().unwrap().is_none());
        assert!(!victory_re::flush::enabled());
        assert_ne!(handler(), 0);
    }

    /// A frame's flushes are drained at the present and counted; the line is the census's, with areas not
    /// known where no map is kept.
    #[test]
    fn a_present_counts_the_frames_flushes() {
        let ((), window) = with_census(false, || {
            assert!(on());
            flush(0x7000_0000, 256);
            flush(0x7000_1000, 0);
            presented();
            flush(0x7000_2000, 64);
            presented();
        });
        assert_eq!(window.total().calls, 2);
        assert_eq!(window.total().bytes, 320);
        assert_eq!(window.empty, 1);
        let lines = with_census(false, || {
            flush(0x7000_0000, 256);
            presented();
            OWN.with(|o| lines(o.borrow_mut().as_mut().unwrap(), 1.0))
        })
        .0;
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("the title's flushes, a frame (VICTORY_FLUSH_HOOK): 1.0 calls of 256 bytes"), "{}", lines[0]);
    }

    /// Memory the kernel watches for writes, every page written once (as `re_mem`'s tests make theirs).
    #[cfg(feature = "diagnostics")]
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

    /// Check mode at a real refresh (`Shadow::update` over memory the kernel watches, in an area the memory
    /// hooks know by a key): over seeded rounds of writes, some flushed as the title flushes and some not, the
    /// census counts as changed exactly the bytes written, as covered exactly those in a flushed line, the rest
    /// as not; all for the area's key. And the refresh itself is as without the check: it copies the same
    /// bytes, and the copy holds the title's.
    #[cfg(feature = "diagnostics")]
    #[test]
    fn a_refresh_is_compared_with_the_flushes_and_copies_as_before() {
        use crate::shadow::Shadow;
        let _memory = crate::watch::memory_alone();
        const PAGES: usize = 8;
        const KEY: u64 = 0x58ad_c691_2321_028e;
        let len = PAGES * crate::watch::PAGE;
        let title = watched(len);
        let mut side = vec![0u8; len];
        let copy = Shadow::unbacked(title as u64, side.as_mut_ptr(), len as u64, false);
        let side = side.as_ptr() as usize;
        let same = || {
            // SAFETY: the test's own memory, and the copy's.
            unsafe { std::slice::from_raw_parts(title as *const u8, len) == std::slice::from_raw_parts(side as *const u8, len) }
        };
        let mut seed = 0x5eed_f1a5_0000_0001u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // The first take, of pages the copy never held: counted as first takes, nothing compared.
        let ((), records) = crate::re_mem::tests::recorded(|| {
            crate::re_mem::tests::allocated_with_key(KEY, title, len);
            let (taken, window) = with_census(true, || copy.update(title, len));
            assert_eq!(taken, len);
            let counts = window.areas[&Some(KEY)];
            assert_eq!((counts.first, counts.changed), (len as u64, 0));
            for round in 0..300u32 {
                // Blocks of a few bytes written (each byte to a new value), every other one flushed.
                let mut model = std::collections::BTreeMap::new();
                let mut flushed_lines = std::collections::BTreeSet::new();
                let blocks: Vec<(usize, usize, bool)> = (0..1 + next() % 6)
                    .map(|i| (title + (next() % (len as u64 - 512)) as usize, 1 + (next() % 200) as usize, i % 2 == 0))
                    .collect();
                let write = |blocks: &[(usize, usize, bool)]| {
                    for &(at, n, _) in blocks {
                        for p in at..at + n {
                            // SAFETY: inside the test's own memory.
                            unsafe { (p as *mut u8).write_volatile((p as *const u8).read_volatile().wrapping_add(1)) };
                        }
                    }
                };
                write(&blocks);
                for &(at, n, flushed) in &blocks {
                    for p in at..at + n {
                        *model.entry(p).or_insert(0u32) += 1;
                    }
                    if flushed {
                        flushed_lines.extend((at / 64)..=((at + n - 1) / 64));
                    }
                }
                // (A byte written 256 times in a round would be as it was: no round writes one so often.)
                let changed = model.len() as u64;
                let covered = model.keys().filter(|p| flushed_lines.contains(&(*p / 64))).count() as u64;
                // Without the check, then the same writes again with it: the same bytes copied.
                let off = copy.update(title, len);
                assert!(same(), "round {round}: without the check");
                write(&blocks);
                let (on, window) = with_census(true, || {
                    for &(at, n, flushed) in &blocks {
                        if flushed {
                            flush(at, n);
                        }
                    }
                    copy.update(title, len)
                });
                assert_eq!(on, off, "round {round}: bytes copied");
                assert!(same(), "round {round}: with the check");
                let counts = window.areas.get(&Some(KEY)).copied().unwrap_or_default();
                assert_eq!((counts.changed, counts.covered, counts.uncovered), (changed, covered, changed - covered), "round {round}");
                assert_eq!(window.areas.len(), 1, "round {round}: {window:?}");
                assert_eq!(counts.first, 0, "round {round}");
            }
        });
        drop(records);
    }
}
