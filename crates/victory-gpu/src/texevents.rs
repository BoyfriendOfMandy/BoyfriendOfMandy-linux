//! Textures brought up to date from the title's events only (build plan part A3, `VICTORY_TEXTURES`; off unless the
//! part is on, read once, and with it the pager's group, which it needs). Adapted from the larp project's
//! `crates/larp-gpu/src/texevents.rs` (GPL-3.0, as this program is).
//!
//! **Today's path** (tier 3, `crate::texture`): before a submission samples a title texture, its memory is asked of
//! the write watch, or, in views of the title's pages, guarded and hashed whole now and then; what changed is detiled
//! again. Asked for every texture at every submission that samples it.
//!
//! **The event path** (tier 1). larp keeps no texture in title memory: its loaded textures and mip levels live under
//! handles of its own on the card, and their state follows the title's events (a view made, a release, an unlock, a
//! video write-back), never a look at memory. Here the mip levels are under handles too, with the title's mip streaming
//! replaced and the pager in its full mode (`crate::mips`, victory-hle `mips_front`), and their registry is below
//! ([`Hosted`]); the loaded textures stay in the layer's arena (`crate::pager::in_arena`: the textures of the streamed
//! resource maps), on the event path, and the rest on today's path. A texture in the arena is detiled again only where
//! one of the title's events since its last detiling covers its memory ([`Book`]):
//! - a storage read that finished into it (victory-hle `stream_dest`);
//! - the close of a lock that may write it (`crate::wcheap`'s unlock);
//! - the video player's write-back of a decoded frame's planes (victory-hle `mips_front`);
//! - its memory handed out or given back by the arena (`crate::pager`).
//!
//! Nothing else is asked: no write watch, no guard, no hash of the whole texture ([`crate::resource::texture_path`]).
//! A write of the title's with no event is not seen; with `VICTORY_ARCH_CHECK=1` (diagnostics builds) each event
//! states the bytes it covers (`crate::check::stated`) and each submission that samples a texture the event path
//! passed over hashes them again (`crate::check::read_by_submission`), so such a write is named with its address.
//!
//! **The handles' registry** (larp's `Hosted`, `handle_shows` and the rest the mips need): each live mip handle with
//! the description its views are of, the first level its last complete change shows, and the console resource object
//! the layer made at the handle (`crate::resource::texture_at`), whose host copy is the handle's texture. A handle
//! enters at its hand-out ([`handle_registered`]) and leaves at its release ([`handle_released`]); a view at a handle
//! not in it shows nothing, as a texture whose memory is gone (`crate::texture::mapped_bytes`, [`crate::mips::mapped`]).
//! larp's registry also holds a texture per change and the slots made again when a change completes; here a handle's
//! texture is one for its life (`crate::mips`, "The texture"), so it holds none of that.
//!
//! Left out of larp's: the slots' holds across frees (`crate::slotfree` defers the frees), and the diagnostics of the
//! texture levels and their writers (`texlevels.rs`, `writers.rs`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

/// Whether the part is on for this run: `VICTORY_TEXTURES` ([`crate::switch::part`], read once; `VICTORY_AB` does
/// not turn it) with the pager's group, which it needs (`VICTORY_PAGER`); asked without the pager, it says so once
/// and stays off.
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = ON_IN_TEST.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let asked = crate::larp_part_fixed!("VICTORY_TEXTURES");
        let pager = crate::switch::part("VICTORY_PAGER");
        if asked && !pager {
            tracing::warn!("VICTORY_TEXTURES needs the pager's group (VICTORY_PAGER): it stays off");
        }
        asked && pager
    })
}

#[cfg(test)]
thread_local! {
    /// [`on`] for this thread's tests, whatever the switches say; `None`: as they say.
    static ON_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For the tests of the classes that follow the part (`crate::streamed`): [`on`] for this thread, whatever the
/// switches say; `None`: as they say.
#[cfg(test)]
pub(crate) fn on_in_test(on: Option<bool>) {
    ON_IN_TEST.set(on);
}

/// The class's tier for this run (`crate::tiers`: tier 1 with the part on, else the tracked path's 3).
pub(crate) fn tier() -> u8 {
    crate::tiers::tier_from(crate::tiers::Class::Textures, on(), false)
}

/// A title event that changes texture memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Event {
    /// A storage read finished into it.
    StorageRead = 0,
    /// A lock that may write it closed.
    LockClosed = 1,
    /// The video player wrote a decoded frame's planes back.
    VideoPlanes = 2,
    /// The arena handed it out (fresh pages).
    HandedOut = 3,
    /// The arena gave it back.
    GivenBack = 4,
}

const EVENTS: usize = 5;
const EVENT_WORDS: [&str; EVENTS] = ["storage reads", "lock closes", "video write-backs", "hand-outs", "give-backs"];

/// The unit the book keeps events in.
const PAGE: usize = 64 << 10;

/// The last event over each 64 KiB page of title memory, by a count every event moves.
#[derive(Default)]
pub(crate) struct Book {
    epoch: u64,
    pages: HashMap<usize, u64>,
}

impl Book {
    /// An event over `[at, at + len)`: its pages' last event is a new one.
    pub(crate) fn written(&mut self, at: usize, len: usize) {
        if len == 0 {
            return;
        }
        self.epoch += 1;
        for page in at / PAGE..=(at + len - 1) / PAGE {
            self.pages.insert(page, self.epoch);
        }
    }

    /// The count of the last event; a detiling that read memory after this count sees every event up to it.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Whether an event after `seen` covers any of `[at, at + len)`.
    pub(crate) fn since(&self, at: usize, len: usize, seen: u64) -> bool {
        len > 0 && (at / PAGE..=(at + len - 1) / PAGE).any(|page| self.pages.get(&page).is_some_and(|&e| e > seen))
    }

    /// The memory `[at, at + len)` is given back: its pages are no texture's any more (whole pages only).
    pub(crate) fn forget(&mut self, at: usize, len: usize) {
        let (first, end) = (at.div_ceil(PAGE), (at + len) / PAGE);
        for page in first..end {
            self.pages.remove(&page);
        }
    }
}

/// What a refresh of a texture's staging does ([`refresh`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// Today's path: the write watch, the guard and the hash decide (tier 3).
    Tracked,
    /// The event path, no event since its last detiling: nothing is read.
    Unchanged,
    /// The event path, an event since: detiled again, the book's count noted.
    Detile,
}

/// The refresh of a texture on `path` (`crate::resource::texture_path`) last detiled at count `seen` (`None`: never),
/// with `changed` whether an event after it covers the texture, and `exact` a detiling asked whatever changed.
pub(crate) fn refresh(path: crate::resource::TexturePath, seen: Option<u64>, changed: bool, exact: bool) -> Refresh {
    match path {
        crate::resource::TexturePath::Tracked => Refresh::Tracked,
        crate::resource::TexturePath::Events if seen.is_none() || changed || exact => Refresh::Detile,
        crate::resource::TexturePath::Events => Refresh::Unchanged,
    }
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);
/// Whether any event was told: until then every call below is one relaxed load.
static ANY: AtomicBool = AtomicBool::new(false);

fn book() -> std::sync::MutexGuard<'static, Option<Book>> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

// Counts since the last line: events by kind, their bytes; refreshes passed over and detiled.
static COUNT: [AtomicU64; EVENTS + 3] = [const { AtomicU64::new(0) }; EVENTS + 3];
const EVENT_BYTES: usize = EVENTS;
const PASSED: usize = EVENTS + 1;
const DETILED: usize = EVENTS + 2;

/// The title's event `why` changed `[at, at + len)` (any title memory: only the arena's textures look). With the
/// check, its bytes are stated (`crate::check::stated`, not for memory given back).
pub(crate) fn written(at: usize, len: usize, why: Event) {
    if len == 0 || !on() {
        return;
    }
    let mut g = book();
    let b = g.get_or_insert_with(Book::default);
    if why == Event::GivenBack {
        b.written(at, len);
        b.forget(at, len);
    } else {
        b.written(at, len);
    }
    drop(g);
    ANY.store(true, Relaxed);
    COUNT[why as usize].fetch_add(1, Relaxed);
    COUNT[EVENT_BYTES].fetch_add(len as u64, Relaxed);
    if why != Event::GivenBack {
        crate::check::stated(crate::tiers::Class::Textures, at as u64, len as u64, crate::frame::current());
    }
}

/// A storage read finished into `[at, at + len)` (victory-hle `stream_dest`): an event of the textures there.
pub fn storage_read(at: usize, len: usize) {
    written(at, len, Event::StorageRead);
}

/// The video player wrote one plane of a decoded frame back, `[at, at + len)` (victory-hle `mips_front`).
pub fn video_plane(at: usize, len: usize) {
    written(at, len, Event::VideoPlanes);
}

/// The arena gave `[at, at + len)` back ([`Event::GivenBack`]).
pub(crate) fn unmapped(at: usize, len: usize) {
    written(at, len, Event::GivenBack);
}

/// The book's count now, read before a detiling reads memory.
pub(crate) fn epoch() -> u64 {
    if !ANY.load(Relaxed) {
        return 0;
    }
    book().as_ref().map_or(0, Book::epoch)
}

/// Whether an event after count `seen` covers any of `[at, at + len)`.
pub(crate) fn since(at: usize, len: usize, seen: u64) -> bool {
    ANY.load(Relaxed) && book().as_ref().is_some_and(|b| b.since(at, len, seen))
}

/// A refresh of the texture `[at, at + len)` on the event path did what `r` says; one passed over is about to be read
/// by the submission being prepared, which the check hashes it for (`crate::check::read_by_submission`).
pub(crate) fn refreshed(at: usize, len: usize, r: Refresh) {
    match r {
        Refresh::Tracked => {}
        Refresh::Unchanged => {
            COUNT[PASSED].fetch_add(1, Relaxed);
            crate::check::read_by_submission(at as u64, len as u64);
        }
        Refresh::Detile => {
            COUNT[DETILED].fetch_add(1, Relaxed);
        }
    }
}

/// The line every 300 presents while any event was told.
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    if !ANY.load(Relaxed) || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        return;
    }
    let c: [u64; EVENTS + 3] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    tracing::info!("{}", line(&c));
}

fn line(c: &[u64; EVENTS + 3]) -> String {
    let events: Vec<String> = EVENT_WORDS.iter().enumerate().map(|(i, w)| format!("{} {w}", c[i])).collect();
    format!(
        "textures by events (VICTORY_TEXTURES), last 300 presents: {} ({:.1} MB); refreshes of the arena's textures: \
         {} detiled, {} passed over with no event",
        events.join(", "),
        c[EVENT_BYTES] as f64 / 1e6,
        c[DETILED],
        c[PASSED],
    )
}

// ----- The handles' registry (larp's `Hosted`, `handle_shows`) -----

/// A live mip handle as the registry has it: the description its views are of, the first title level its last
/// complete change shows (`u32::MAX`: none yet), and the console resource object the layer made at the handle (0
/// until a view or an upload asks for it, `crate::resource::texture_at`).
#[derive(Debug)]
pub(crate) struct Hosted {
    pub(crate) key: [u32; 14],
    shown: AtomicU32,
    object: AtomicUsize,
}

impl Hosted {
    /// The first title level shown; none before the first change is complete.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn shown(&self) -> Option<u32> {
        Some(self.shown.load(Relaxed)).filter(|&f| f != u32::MAX)
    }

    /// The console object made at the handle; 0: none yet.
    pub(crate) fn object(&self) -> usize {
        self.object.load(Relaxed)
    }

    /// The object made at the handle, `made` if none was before (then `made` is the one kept): the one kept.
    pub(crate) fn object_or(&self, made: usize) -> usize {
        match self.object.compare_exchange(0, made, Relaxed, Relaxed) {
            Ok(_) => made,
            Err(kept) => kept,
        }
    }
}

static HANDLES: RwLock<Option<HashMap<u64, Arc<Hosted>>>> = RwLock::new(None);
/// Whether a handle was ever registered: until then [`handle_hosted`] is one relaxed load.
static ANY_HANDLE: AtomicBool = AtomicBool::new(false);

/// A mip handle was handed out (`crate::mips::hand_out`), of the description `key`.
pub(crate) fn handle_registered(handle: u64, key: [u32; 14]) {
    let hosted = Arc::new(Hosted { key, shown: AtomicU32::new(u32::MAX), object: AtomicUsize::new(0) });
    HANDLES.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(handle, hosted);
    ANY_HANDLE.store(true, Relaxed);
}

/// The change of `handle` to the levels from `first` on is complete: those are what it shows from now on.
pub(crate) fn handle_shows(handle: u64, first: u32) {
    if let Some(h) = handle_hosted(handle) {
        h.shown.store(first, Relaxed);
    }
}

/// The registry's entry of a live handle.
pub(crate) fn handle_hosted(handle: u64) -> Option<Arc<Hosted>> {
    if !ANY_HANDLE.load(Relaxed) {
        return None;
    }
    HANDLES.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&handle).cloned()
}

/// `handle` was released (`crate::mips::release`): its entry leaves, and is given back for its object to be let go.
pub(crate) fn handle_released(handle: u64) -> Option<Arc<Hosted>> {
    HANDLES.write().unwrap_or_else(|e| e.into_inner()).as_mut()?.remove(&handle)
}

/// The handles registered now.
pub(crate) fn handles() -> usize {
    HANDLES.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, HashMap::len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::TexturePath::{Events, Tracked};

    #[test]
    fn an_event_covers_the_pages_it_touches_and_no_other() {
        let mut b = Book::default();
        let base = 0x10_0000_0000usize;
        let seen = b.epoch();
        b.written(base + PAGE - 4, 8);
        assert!(b.since(base, PAGE, seen), "its first page");
        assert!(b.since(base + PAGE, 16, seen), "and its second");
        assert!(!b.since(base + 2 * PAGE, PAGE, seen), "not the third");
        let seen = b.epoch();
        assert!(!b.since(base, 2 * PAGE, seen), "nothing after the count seen");
        b.written(base + 3 * PAGE, 1);
        assert!(b.since(base, 4 * PAGE, seen));
        assert!(!b.since(base, 3 * PAGE, seen));
        b.forget(base, 4 * PAGE);
        assert!(!b.since(base, 4 * PAGE, 0), "given back: no texture's");
    }

    /// The decision by tier: on the event path a texture is detiled at its first refresh and after an event only;
    /// on today's path (tier 3, negative control) the watch and the hash decide, as before.
    #[test]
    fn the_refresh_goes_by_events_on_tier_1_and_as_before_on_tier_3() {
        assert_eq!(refresh(Events, None, false, false), Refresh::Detile, "never detiled");
        assert_eq!(refresh(Events, Some(0), false, false), Refresh::Unchanged, "detiled before any event, none since");
        assert_eq!(refresh(Events, Some(5), false, false), Refresh::Unchanged, "no event since");
        assert_eq!(refresh(Events, Some(5), true, false), Refresh::Detile, "an event since");
        assert_eq!(refresh(Events, Some(5), false, true), Refresh::Detile, "asked exactly");
        for (seen, changed, exact) in [(None, false, false), (Some(5), false, false), (Some(5), true, true)] {
            assert_eq!(refresh(Tracked, seen, changed, exact), Refresh::Tracked, "a tier 3 texture still hashes");
        }
    }

    /// The plan's negative control: a write of the title's whose unlock event is missed leaves the host copy with a
    /// stale texel, and the check names the texture (its class, address, size and the frame it was last stated in).
    #[test]
    fn a_missed_unlock_leaves_a_stale_texel_and_the_check_names_the_texture() {
        let at = 0x1000u64;
        let len = 0x400u64;
        // Title memory, the host copy, the events and the check's ledger.
        let mut memory = vec![0u8; len as usize];
        let mut copy = memory.clone();
        let mut book = Book::default();
        let mut ledger = crate::check::Ledger::default();
        // Detiled once before any event (zeros), at count 0.
        let mut seen = Some(book.epoch());
        // A storage read fills the texture, an event: stated, and the next refresh detiles it.
        memory.fill(7);
        book.written(at as usize, len as usize);
        ledger.stated(crate::tiers::Class::Textures, at, &memory, 1);
        let changed = |book: &Book, seen: Option<u64>| seen.is_some_and(|s| book.since(at as usize, len as usize, s));
        assert_eq!(refresh(Events, seen, changed(&book, seen), false), Refresh::Detile, "the first event is seen");
        seen = Some(book.epoch());
        copy.copy_from_slice(&memory);
        assert_eq!(copy, memory);
        // A write lock's close with its event: detiled again, nothing found.
        memory[16] = 9;
        book.written(at as usize, len as usize);
        ledger.stated(crate::tiers::Class::Textures, at, &memory, 2);
        assert_eq!(refresh(Events, seen, changed(&book, seen), false), Refresh::Detile);
        seen = Some(book.epoch());
        copy.copy_from_slice(&memory);
        assert!(ledger.verify(at, len, |a, l| memory[(a - at) as usize..(a - at + l) as usize].to_vec()).is_empty());
        // The title writes a texel and its unlock is missed: the refresh passes the texture over.
        memory[32] = 5;
        let r = refresh(Events, seen, changed(&book, seen), false);
        assert_eq!(r, Refresh::Unchanged);
        assert_ne!(copy[32], memory[32], "the host copy keeps a stale texel");
        // The submission that samples it: the check names the texture.
        let found = ledger.verify(at, len, |a, l| memory[(a - at) as usize..(a - at + l) as usize].to_vec());
        assert_eq!(
            found,
            [crate::check::Finding { class: crate::tiers::Class::Textures, at, len, stated_in: 2 }],
            "named once, with its class, address, size and the frame of its last statement"
        );
    }

    /// Negative control: with the part off no event is kept, and the arena's textures go today's way.
    #[test]
    fn off_no_event_is_kept() {
        ON_IN_TEST.set(Some(false));
        written(0x7000_0000, 0x100, Event::StorageRead);
        assert_eq!(tier(), 3);
        assert_eq!(crate::resource::texture_path_for(tier(), true), Tracked);
        ON_IN_TEST.set(None);
    }

    #[test]
    fn the_line_names_the_events() {
        let mut c = [0u64; EVENTS + 3];
        c[Event::StorageRead as usize] = 12;
        c[Event::LockClosed as usize] = 3;
        c[PASSED] = 40;
        let text = line(&c);
        assert!(text.contains("12 storage reads, 3 lock closes, 0 video write-backs"), "{text}");
        assert!(text.contains("0 detiled, 40 passed over"), "{text}");
    }
}
