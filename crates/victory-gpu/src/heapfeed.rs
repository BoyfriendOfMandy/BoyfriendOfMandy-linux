//! The title's graphics heap as one buffer in the card's memory, fed from
//! title memory at the moments the title states a range of it written
//! (`VICTORY_HEAP_FEED=1`, or `VICTORY_LARP=1` for every part of the
//! redesign; off without them: the layer as before).
//!
//! Adapted from the larp project's `heapfeed.rs` (GPL-3.0, as this program
//! is).
//!
//! **What the heap is.** One reservation of the title's, its parts made
//! graphics memory with the flags [`GRAPHICS_HEAP_FLAGS`] (victory-hle's
//! `XMemVirtualAlloc` tells each part, [`reserved`]), and in it one title
//! buffer of some 174 MiB (the "constants heap" of `notes/TRACKING-COSTS.md`
//! section 3): the transient pool, the frame heaps, the material constants
//! and the record pool, with hundreds of smaller title buffers inside it.
//!
//! **What was done with it** (without the switch, still): a host copy in the
//! card's memory for each title buffer asked for, the innermost; refreshes
//! that ask the write watch or the guards which pages the title wrote; a
//! shader write declared over all of it (one unordered view covers the heap)
//! so the card's copy is hashed and compared after every submission, what
//! differs fetched and landed in title memory (`crate::land`), and every
//! constant read out of it on the CPU waiting for those flights.
//!
//! **What is done with the switch.** Every ask of a range inside the heap's
//! title buffer gets one copy ([`lookup`]: `crate::shadow::lookup` asks here
//! first, and `peek` finds it once made), made at the first ask with a buffer
//! in the card's memory (`crate::shadow::fed_copy`), the only copy of the
//! heap. Its whole range goes up once (`Feed::fill`). After that the
//! title's statements
//! (victory-loader `heap_events`: the cache write-backs through the flush
//! hook, the frame heaps' flip, the transient pages at enqueues, kicks and
//! ends of phase, the material constants' writers and first binds, the
//! record pool, the draw packets, the views' instance lists) come to
//! [`written`]: the bytes are taken from title memory into the copy's CPU
//! side at once, on the caller's thread, and go to the card buffer ahead of
//! the next submission (the copies in the card's memory's own way,
//! `Host::card_before`, which takes them into the submission's own memory
//! first). Nothing comes back from the card and nothing is compared: a
//! refresh of the copy copies nothing and asks nothing (no write watch, no
//! guard), a declared shader write of it is not snapshotted, hashed,
//! fetched or landed (`Shadow::refresh`, `Shadow::gpu_writes`), and so no
//! step on the CPU waits for flights on its account. The card's own writes
//! live in the card buffer alone; the ranges only the card writes (the
//! title's frame heap 4, [`cards_own`]) are never sent over.
//!
//! **Constants.** A table's constant view in the heap is bound where it is
//! in the card buffer when it lies on 256 bytes ([`constants_in_place`];
//! victory-loader patches the title's constant uploads to allocate on 256
//! bytes for it); else it is filled from title memory at submission as
//! before, with no wait. `VICTORY_HEAP_FEED_FILLS=1` fills them all as
//! before (and leaves the patches out), but for views of the card's own
//! ranges, which title memory does not hold.
//!
//! **What it assumes.** That the title's statements cover every byte its
//! CPU writes into the heap for the card, before the submission whose lists
//! read it (larp's measurements, and the check below), and that only the
//! card reads what the card writes there. A byte the CPU writes and no
//! statement carries stays as it went up; a CPU read of what the card wrote
//! (a fill of the card's own ranges off 256 bytes, counted) reads title
//! memory, which does not have it.
//!
//! **Read once.** What the layer makes with the switch (one copy of the
//! heap, fed) and without it (copies of its buffers, refreshed, compared and
//! landed) cannot take each other's place while the title runs: neither
//! holds what the other's way needs (the card's own writes are in no title
//! memory; buffers' copies made before hold nothing of the feed's). So
//! `VICTORY_AB` cannot turn it ([`crate::larp_part_fixed!`]); compare runs.
//!
//! **Check** (`VICTORY_HEAP_FEED_CHECK=1` beside it, diagnostics builds,
//! not for timing): a model in the PC's memory of every byte that went up;
//! at each flip title memory over the heap but the transient pool against
//! it (a difference: a CPU write no statement carried), and at each
//! submission the ranges its lists' binds asked for against it (a
//! difference: bytes a list was sent to read that had not gone up as they
//! are). Larp's following of each difference to the statements after it,
//! and its naming of the program and queue that read it, are left out.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{OnceLock, RwLock};

/// What the title's statement was (for the counts only). The first nine
/// have victory-loader `heap_events::event`'s numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Event {
    /// A cache write-back of a range.
    WriteBack = 0,
    /// The frame heaps' flip: what the write-back job did not write back.
    Flip = 1,
    /// A transient page released.
    TransientRelease = 2,
    /// A kept transient page at a kick, from its cursor up.
    TransientKick = 3,
    /// A transient page its context retired and still holds, at an enqueue.
    TransientRetired = 4,
    /// The material constants.
    Material = 5,
    /// The record pool.
    RecordPool = 6,
    /// A draw packet's record.
    DrawPacket = 7,
    /// The instance lists a view's finish job fills.
    InstanceLists = 8,
    /// A write of the layer's own into title memory ([`layer_wrote`]).
    Layer = 9,
}

/// How many [`Event`]s there are.
pub const EVENTS: usize = 10;

/// The events' names, by number (the first nine as victory-loader's).
pub const EVENT_NAMES: [&str; EVENTS] = [
    "write-backs",
    "the flip",
    "transient releases",
    "transient kicks",
    "retired transient pages",
    "material constants",
    "the record pool",
    "draw packets",
    "views' instance lists",
    "writes of ours",
];

impl Event {
    const ALL: [Event; EVENTS] = [
        Event::WriteBack,
        Event::Flip,
        Event::TransientRelease,
        Event::TransientKick,
        Event::TransientRetired,
        Event::Material,
        Event::RecordPool,
        Event::DrawPacket,
        Event::InstanceLists,
        Event::Layer,
    ];

    /// The event of victory-loader's number `code` (not [`Event::Layer`],
    /// which is ours).
    pub fn from_code(code: u8) -> Option<Event> {
        Event::ALL.get(usize::from(code)).copied().filter(|e| *e != Event::Layer)
    }
}

/// Whether the heap is to be fed (`VICTORY_HEAP_FEED=1` or `VICTORY_LARP=1`;
/// read once, not by the A/B).
pub fn wanted() -> bool {
    crate::larp_part_fixed!("VICTORY_HEAP_FEED")
}

/// `VICTORY_HEAP_FEED_FILLS=1`: a table's constants in the heap are filled
/// from title memory as before, not bound in the card buffer (but those of
/// the card's own ranges).
fn fills() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HEAP_FEED_FILLS").is_some_and(|v| v == "1"))
}

/// Whether the loader's hooks of the title's statements are all in.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// Whether the heap is not fed after all ([`refused`]), and why.
static REFUSED: AtomicBool = AtomicBool::new(false);
static WHY: OnceLock<String> = OnceLock::new();

/// The loader's hooks of the title's statements are all in (victory-loader
/// `heap_events::install`): the heap is fed from its first ask on. Without
/// the switch, nothing.
pub fn hooked() {
    if wanted() {
        HOOKED.store(true, Release);
        tracing::info!(
            "the graphics heap fed (VICTORY_HEAP_FEED): the title's statements are heard; its title buffer gets one copy in \
             the card's memory at its first ask"
        );
    }
}

/// Whether the heap is fed (or is to be, at its first ask): the hooks' gate.
pub fn on() -> bool {
    HOOKED.load(Relaxed) && !REFUSED.load(Acquire)
}

/// The heap is not fed, for `why`: its buffers are copied as before (said
/// once).
pub(crate) fn refused(why: &str) {
    if !REFUSED.swap(true, Release) {
        let _ = WHY.set(why.to_owned());
        tracing::warn!(why, "the graphics heap is not fed: its buffers are copied as before (VICTORY_HEAP_FEED)");
    }
}

/// The flags of the title's reservations that make up its graphics heap
/// (`XMemVirtualAlloc`'s, the same for each of its parts).
pub const GRAPHICS_HEAP_FLAGS: u64 = 0x27;

/// The graphics heap's parts: `[start, end)`.
static PARTS: RwLock<Vec<(u64, u64)>> = RwLock::new(Vec::new());
/// The lowest start and the highest end of the parts (0, 0: none), for a
/// look with no lock at every ask until the heap's copy is made.
static BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The title reserved or made `[at, at + len)` with `flags`
/// (victory-hle's `XMemVirtualAlloc`): a part of the graphics heap if they
/// are its flags. Nothing without the switch.
pub fn reserved(at: usize, len: usize, flags: u64) {
    if flags != GRAPHICS_HEAP_FLAGS || len == 0 || at == 0 || !wanted() {
        return;
    }
    let part = (at as u64, (at + len) as u64);
    let mut parts = PARTS.write().unwrap_or_else(|e| e.into_inner());
    if !parts.contains(&part) {
        parts.push(part);
        parts.sort_unstable();
        let (low, high) = bounds(&parts);
        BOUNDS[0].store(low, Release);
        BOUNDS[1].store(high, Release);
    }
}

/// The lowest start and the highest end of `parts` (0, 0: none).
fn bounds(parts: &[(u64, u64)]) -> (u64, u64) {
    let low = parts.iter().map(|p| p.0).min().unwrap_or(0);
    let high = parts.iter().map(|p| p.1).max().unwrap_or(0);
    (low, high)
}

/// Whether `parts` (sorted by start) cover `[at, end)`, touching ones
/// together.
fn covered(parts: &[(u64, u64)], at: u64, end: u64) -> bool {
    let mut reached = at;
    for &(start, stop) in parts {
        if start <= reached && stop > reached {
            reached = stop;
        }
    }
    reached >= end
}

/// Whether all of `[at, end)` lies in the graphics heap (two loads where
/// it lies outside all of it).
pub(crate) fn in_graphics_heap(at: u64, end: u64) -> bool {
    if at < BOUNDS[0].load(Acquire) || end > BOUNDS[1].load(Acquire) {
        return false;
    }
    covered(&PARTS.read().unwrap_or_else(|e| e.into_inner()), at, end)
}

/// `[from, to)` without the ranges in `skip` (sorted and apart), in order.
fn outside(from: usize, to: usize, skip: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    for &(a, b) in skip.iter().filter(|&&(a, b)| a < to && b > from) {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

/// `ranges` without the empty ones, sorted, those that touch as one.
fn joined(ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut own: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
    own.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    for (a, b) in own {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Whether `[from, to)` shares a byte with `ranges` (sorted and apart).
fn touches(ranges: &[(usize, usize)], from: usize, to: usize) -> bool {
    let i = ranges.partition_point(|&(_, b)| b <= from);
    ranges.get(i).is_some_and(|&(a, _)| a < to)
}

/// The ranges `[from, to)` only the card writes (the title's frame heap 4),
/// sorted and apart ([`cards_own`]).
static CARDS_OWN: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());

/// The ranges of title memory only the card writes are now `ranges`: what a
/// statement holds there is refused ([`written`]). The flip tells it.
pub fn cards_own(ranges: &[(usize, usize)]) {
    let ranges = joined(ranges);
    let mut own = CARDS_OWN.write().unwrap_or_else(|e| e.into_inner());
    if *own != ranges {
        *own = ranges;
    }
}

/// The transient pool's title range `[from, to)`: the check leaves it out
/// at the flip, where pages of contexts still recording differ rightly.
static TRANSIENT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The title's transient pool is `[from, to)` (the flip tells it).
pub fn transient_pool(from: usize, to: usize) {
    TRANSIENT[0].store(from as u64, Relaxed);
    TRANSIENT[1].store(to as u64, Relaxed);
}

/// The heap's named parts are now `named` (the frame heaps' buffers and the
/// gpupool region): the check names where its differences lie by them.
pub fn regions(named: &[(&'static str, usize, usize)]) {
    #[cfg(all(windows, feature = "diagnostics"))]
    check::regions(named);
    #[cfg(not(all(windows, feature = "diagnostics")))]
    let _ = named;
}

/// The title's frame heaps flipped (after the flip's own statements): with
/// the check, title memory is compared with what went up.
pub fn flipped() {
    COUNTS.add(FLIPS, 1);
    #[cfg(all(windows, feature = "diagnostics"))]
    check::flipped();
}

/// The heap's title range `[start, end)` once its copy is made (0, 0
/// before): asked with no lock. Set once.
static RANGE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether the heap's copy is made.
pub(crate) fn made() -> bool {
    RANGE[1].load(Acquire) != 0
}

/// Whether title memory `[at, at + len)` lies in the fed heap (two loads).
pub(crate) fn holds(at: u64, len: u64) -> bool {
    let end = RANGE[1].load(Acquire);
    end != 0 && at >= RANGE[0].load(Acquire) && at.saturating_add(len) <= end
}

/// Whether a copy of title memory `[src, src + len)` reads what only the
/// card writes in the fed heap: title memory does not hold it, so the copy
/// is done on the card (`crate::host::place`).
pub(crate) fn cards_own_source(src: usize, len: usize) -> bool {
    holds(src as u64, len as u64) && touches(&CARDS_OWN.read().unwrap_or_else(|e| e.into_inner()), src, src.saturating_add(len))
}

// ---------------------------------------------------------------------------------------------------------------
// The counts and the line.

/// The counts, since the last line.
struct Counts([AtomicU64; COUNT]);

/// Per [`Event`]: statements, ranges taken, their bytes.
const STATED: usize = 0;
const RANGES: usize = EVENTS;
const BYTES: usize = 2 * EVENTS;
/// Ranges of statements refused in the card's own memory, and their bytes.
const REFUSED_RANGES: usize = 3 * EVENTS;
const REFUSED_BYTES: usize = REFUSED_RANGES + 1;
/// Statements before the copy was made (its first fill carries them), and
/// their bytes.
const DROPPED: usize = REFUSED_RANGES + 2;
const DROPPED_BYTES: usize = REFUSED_RANGES + 3;
/// Statements of memory outside the heap.
const OUTSIDE: usize = REFUSED_RANGES + 4;
/// Nanoseconds statements held the feed's lock.
const HELD_NS: usize = REFUSED_RANGES + 5;
/// Shader writes declared on the copy, left on the card, and their bytes.
const WRITES_LEFT: usize = REFUSED_RANGES + 6;
const WRITES_LEFT_BYTES: usize = REFUSED_RANGES + 7;
/// Refreshes asked of the copy, answered with no copy.
const REFRESHES: usize = REFUSED_RANGES + 8;
/// Asks that begin in the heap and end past it (copied as before).
const STRADDLING: usize = REFUSED_RANGES + 9;
/// Table constants bound in the card buffer; filled from title memory; of
/// those, of the card's own ranges (title memory does not hold them).
const IN_PLACE: usize = REFUSED_RANGES + 10;
const FILLED: usize = REFUSED_RANGES + 11;
const OWN_FILLED: usize = REFUSED_RANGES + 12;
/// Flips.
const FLIPS: usize = REFUSED_RANGES + 13;
const COUNT: usize = REFUSED_RANGES + 14;

impl Counts {
    const fn new() -> Counts {
        Counts([const { AtomicU64::new(0) }; COUNT])
    }

    fn add(&self, at: usize, n: u64) {
        self.0[at].fetch_add(n, Relaxed);
    }

    fn take(&self) -> [u64; COUNT] {
        std::array::from_fn(|i| self.0[i].swap(0, Relaxed))
    }
}

static COUNTS: Counts = Counts::new();

/// Presents between lines.
const LINE_PRESENTS: u64 = 300;
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// The line of the counts `c` over `frames` frames, after what the heap is
/// (`state`).
fn line(c: &[u64; COUNT], frames: f64, state: &str) -> String {
    let f = frames.max(1.0);
    let n = |v: u64| v as f64 / f;
    let mb = |v: u64| v as f64 / 1e6 / f;
    let ranges: u64 = (0..EVENTS).map(|e| c[RANGES + e]).sum();
    let bytes: u64 = (0..EVENTS).map(|e| c[BYTES + e]).sum();
    let stated: u64 = (0..EVENTS).map(|e| c[STATED + e]).sum();
    let by_event: Vec<String> = (0..EVENTS)
        .map(|e| format!("{} {:.1}/{:.1} ({:.2} MB)", EVENT_NAMES[e], n(c[STATED + e]), n(c[RANGES + e]), mb(c[BYTES + e])))
        .collect();
    format!(
        "the fed graphics heap (VICTORY_HEAP_FEED), {state}; per frame: {:.1} ranges fed, {:.2} MB, of {:.1} statements \
         ({:.1} outside the heap); by kind, statements/ranges fed (MB): {}; refused in the card's own memory {:.2} \
         ranges ({:.3} MB); before the copy was made {:.2} ({:.3} MB); shader writes left on the card {:.1} ({:.1} \
         MB); refreshes that copied nothing {:.0}; asks across the heap's edge {:.2}; table constants bound in the card \
         buffer {:.0}, filled from title memory {:.0}, of the card's own ranges filled {:.2}; the feed's lock held \
         {:.0} us; flips {:.2}",
        n(ranges),
        mb(bytes),
        n(stated),
        n(c[OUTSIDE]),
        by_event.join(", "),
        n(c[REFUSED_RANGES]),
        mb(c[REFUSED_BYTES]),
        n(c[DROPPED]),
        mb(c[DROPPED_BYTES]),
        n(c[WRITES_LEFT]),
        mb(c[WRITES_LEFT_BYTES]),
        n(c[REFRESHES]),
        n(c[STRADDLING]),
        n(c[IN_PLACE]),
        n(c[FILLED]),
        n(c[OWN_FILLED]),
        c[HELD_NS] as f64 / 1e3 / f,
        n(c[FLIPS]),
    )
}

/// What the heap is now, for the line.
fn state() -> String {
    if let Some(why) = WHY.get() {
        return format!("not fed ({why})");
    }
    if made() {
        let (start, end) = (RANGE[0].load(Relaxed), RANGE[1].load(Relaxed));
        return format!("fed: {start:#x}+{:#x} in the card's memory", end - start);
    }
    let parts = PARTS.read().unwrap_or_else(|e| e.into_inner()).len();
    format!("not made yet (no ask of its title buffer yet; {parts} parts of the graphics heap seen)")
}

/// The title presented: a line every [`LINE_PRESENTS`] presents while the
/// hooks are in.
pub(crate) fn presented() {
    if !HOOKED.load(Relaxed) || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(LINE_PRESENTS) {
        return;
    }
    let c = COUNTS.take();
    tracing::info!("{}", line(&c, LINE_PRESENTS as f64, &state()));
    #[cfg(all(windows, feature = "diagnostics"))]
    check::report(LINE_PRESENTS as f64);
}

// ---------------------------------------------------------------------------------------------------------------
// The statements, and the copy they feed.

/// `[address, address + len)` of title memory is final, a statement of the
/// kind victory-loader's number `code` names ([`Event::from_code`]).
pub fn written_code(address: usize, len: usize, code: u8) {
    if let Some(event) = Event::from_code(code) {
        written(address, len, event);
    }
}

/// These bytes of title memory, `[address, address + len)`, are final now
/// (`event`: what the title's statement was). Cut to the heap: their bytes
/// are taken now into the copy's CPU side and go up to the card buffer ahead
/// of the next submission; what lies in the card's own ranges
/// ([`cards_own`]) is refused (counted). Before the copy is made they are
/// dropped (counted): its first fill carries them. From any title thread.
pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    COUNTS.add(STATED + event as usize, 1);
    #[cfg(windows)]
    {
        let (start, stop) = (RANGE[0].load(Acquire) as usize, RANGE[1].load(Acquire) as usize);
        if stop != 0 && (address >= stop || address.saturating_add(len) <= start) {
            COUNTS.add(OUTSIDE, 1);
            return;
        }
        let held = std::time::Instant::now();
        let mut feed = FEED.lock().unwrap_or_else(|e| e.into_inner());
        let own = CARDS_OWN.read().unwrap_or_else(|e| e.into_inner());
        feed.state(address, len, event, &own, &COUNTS);
        drop(own);
        drop(feed);
        COUNTS.add(HELD_NS, held.elapsed().as_nanos() as u64);
    }
    #[cfg(not(windows))]
    let _ = address;
}

/// The layer itself wrote title memory `[at, at + len)` on the CPU (a title
/// copy done at submission, a value written when a list has run, a read-back
/// put in place): what of it lies in the fed heap goes up as a statement's
/// bytes do, since title memory is the truth of every byte the CPU writes.
pub(crate) fn layer_wrote(at: usize, len: usize) {
    let (start, end) = (RANGE[0].load(Acquire) as usize, RANGE[1].load(Acquire) as usize);
    if end != 0 && at < end && at.saturating_add(len) > start {
        written(at, len, Event::Layer);
    }
}

#[cfg(windows)]
pub(crate) use card::*;

#[cfg(windows)]
mod card {
    use std::sync::{Arc, Mutex, OnceLock};
    use std::sync::atomic::Ordering::{Acquire, Release};

    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

    use super::*;
    use crate::shadow::Shadow;

    /// What the feed holds, under one lock: a statement takes its bytes and
    /// marks them for the card in one section of it, so a later statement of
    /// the same bytes holds later bytes whatever threads state them.
    pub(super) struct Feed {
        pub(super) copy: Option<Arc<Shadow>>,
        pub(super) start: usize,
        pub(super) end: usize,
        /// With the check: the heap's bytes as they went up, from its start.
        #[cfg(feature = "diagnostics")]
        pub(super) model: Option<Vec<u8>>,
    }

    impl Feed {
        pub(super) const fn new() -> Feed {
            Feed {
                copy: None,
                start: 0,
                end: 0,
                #[cfg(feature = "diagnostics")]
                model: None,
            }
        }

        /// `copy` is made: its whole range goes up (with a model of it if
        /// `model`), and statements are taken into it from now on.
        pub(super) fn fill(&mut self, copy: Arc<Shadow>, model: bool) {
            let (start, len) = copy.span();
            let (start, end) = (start as usize, (start + len) as usize);
            #[cfg(feature = "diagnostics")]
            {
                self.model = model.then(|| vec![0; end - start]);
            }
            #[cfg(not(feature = "diagnostics"))]
            let _ = model;
            self.copy = Some(copy);
            (self.start, self.end) = (start, end);
            self.take(start, end);
        }

        /// Title memory `[a, b)` (inside the copy) into the copy's CPU side,
        /// through the model with the check, to go up before the next
        /// submission.
        fn take(&mut self, a: usize, b: usize) {
            let Some(copy) = &self.copy else {
                return;
            };
            #[cfg(feature = "diagnostics")]
            if let Some(model) = &mut self.model {
                copy.fed_take(a, b, Some(&mut model[a - self.start..b - self.start]));
                return;
            }
            copy.fed_take(a, b, None);
        }

        /// A statement of `[address, address + len)`, `event`, with the
        /// card's own ranges `own`: see [`written`]. Counted in `counts`.
        pub(super) fn state(&mut self, address: usize, len: usize, event: Event, own: &[(usize, usize)], counts: &Counts) {
            if self.copy.is_none() {
                counts.add(DROPPED, 1);
                counts.add(DROPPED_BYTES, len as u64);
                return;
            }
            let (from, to) = (address.max(self.start), address.saturating_add(len).min(self.end));
            if from >= to {
                counts.add(OUTSIDE, 1);
                return;
            }
            let mut kept = 0;
            for (a, b) in outside(from, to, own) {
                self.take(a, b);
                kept += b - a;
                counts.add(RANGES + event as usize, 1);
                counts.add(BYTES + event as usize, (b - a) as u64);
            }
            if kept < to - from {
                counts.add(REFUSED_RANGES, 1);
                counts.add(REFUSED_BYTES, (to - from - kept) as u64);
            }
        }
    }

    pub(super) static FEED: Mutex<Feed> = Mutex::new(Feed::new());

    /// The fed heap's copy once made, with no lock: made once and kept for
    /// the run.
    static FED: OnceLock<Arc<Shadow>> = OnceLock::new();

    /// The fed heap's copy if `[address, address + len)` lies in it, made at
    /// the first ask that lies in the heap's title buffer
    /// (`crate::shadow::lookup` asks here first). `None`: not fed, not in the
    /// heap, or across its edge (copied as before, counted).
    pub(crate) fn lookup(address: u64, len: u64) -> Option<Arc<Shadow>> {
        if !on() {
            return None;
        }
        let end = address.checked_add(len.max(1))?;
        match FED.get() {
            Some(fed) => {
                let (start, stop) = (RANGE[0].load(Acquire), RANGE[1].load(Acquire));
                if address >= start && end <= stop {
                    return Some(fed.clone());
                }
                if address < stop && end > start {
                    COUNTS.add(STRADDLING, 1);
                }
                None
            }
            None => make(address, end),
        }
    }

    /// The copy, made for an ask of `[address, end)` if that lies in the
    /// graphics heap's title buffer: one buffer in the card's memory over
    /// that title buffer (the outermost in the heap that holds the ask), its
    /// whole range taken. Made once, under a lock of its own.
    fn make(address: u64, end: u64) -> Option<Arc<Shadow>> {
        if !in_graphics_heap(address, end) {
            return None;
        }
        let (start, len) = crate::shadow::heap_title_buffer(address, end, in_graphics_heap)?;
        static MAKING: Mutex<()> = Mutex::new(());
        let _making = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if !on() {
            return None;
        }
        if let Some(fed) = FED.get() {
            return holds(address, end - address).then(|| fed.clone());
        }
        if crate::port::on() {
            refused("renderer port 1 (VICTORY_PORT_CONSTANTS) has this memory in place");
            return None;
        }
        let Some(copy) = crate::shadow::fed_copy(start, len) else {
            refused("no copy in the card's memory could be made for it (VICTORY_CARD_BUFFERS, or the card's room)");
            return None;
        };
        let filling = std::time::Instant::now();
        {
            let mut feed = FEED.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(feature = "diagnostics")]
            let model = super::check::on();
            #[cfg(not(feature = "diagnostics"))]
            let model = false;
            feed.fill(copy.clone(), model);
            // (Before the range: a caller that finds the range finds the copy.)
            let _ = FED.set(copy.clone());
            RANGE[0].store(start, Release);
            RANGE[1].store(start + len, Release);
        }
        tracing::info!(
            start = format_args!("{start:#x}"),
            len = format_args!("{len:#x}"),
            first_fill_ms = filling.elapsed().as_millis() as u64,
            "the title's graphics heap: one buffer in the card's memory, fed from title memory at the title's statements; \
             nothing compared, fetched back or guarded for it (VICTORY_HEAP_FEED)"
        );
        (address >= start && end <= start + len).then_some(copy)
    }

    /// The fed heap's copy if title memory `[at, at + len)` lies in it.
    pub(crate) fn copy_holding(at: u64, len: u64) -> Option<&'static Arc<Shadow>> {
        if !holds(at, len) {
            return None;
        }
        FED.get()
    }

    /// A shader write of `bytes` declared on the fed copy, left on the card
    /// (`Shadow::gpu_writes`).
    pub(crate) fn writes_left(bytes: u64) {
        COUNTS.add(WRITES_LEFT, 1);
        COUNTS.add(WRITES_LEFT_BYTES, bytes);
    }

    /// `list` asked for `[address, address + len)` of the fed copy to be up
    /// to date (`Shadow::refresh`): nothing to copy, what went up at the
    /// statements is there. With the check, the range is noted for the
    /// list's submission.
    pub(crate) fn refreshed(list: &crate::host::HostList, address: u64, len: u64) {
        COUNTS.add(REFRESHES, 1);
        #[cfg(feature = "diagnostics")]
        super::check::read(list, address, len);
        #[cfg(not(feature = "diagnostics"))]
        let _ = (list, address, len);
    }

    /// Whether a constant view of `size` bytes at `offset` of a copy whose
    /// buffer is `width` bytes, at the card address `gpu`, can be bound
    /// where it is: on 256 bytes, with the view's room in the buffer.
    pub(super) fn in_place_at(gpu: u64, offset: u64, size: u32, width: u64) -> bool {
        const LARGEST: u32 = 64 << 10;
        gpu.is_multiple_of(256) && offset + u64::from(size.min(LARGEST).next_multiple_of(256)) <= width
    }

    /// A table's constant view of `size` bytes at title address `address`:
    /// the card buffer and its address there if it lies in the fed heap and
    /// can be bound where it is ([`in_place_at`]); unless
    /// `VICTORY_HEAP_FEED_FILLS=1`, and then only for the card's own ranges.
    /// `None`: filled from title memory as before (counted).
    pub(crate) fn constants_in_place(address: u64, size: u32) -> Option<(ID3D12Resource, u64)> {
        let fed = copy_holding(address, u64::from(size))?;
        let own = touches(
            &CARDS_OWN.read().unwrap_or_else(|e| e.into_inner()),
            address as usize,
            (address + u64::from(size)) as usize,
        );
        let gpu = fed.gpu(address);
        if (own || !fills()) && in_place_at(gpu, fed.offset(address), size, fed.width()) {
            COUNTS.add(IN_PLACE, 1);
            return Some((fed.buffer.clone(), gpu));
        }
        COUNTS.add(FILLED, 1);
        COUNTS.add(OWN_FILLED, u64::from(own));
        None
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The check (diagnostics builds).

/// Differences between title memory and what went up, summed over runs of
/// bytes: bytes, the 4 KiB pages they lie in, those in the card's own
/// ranges, by named part (the last: in none), and the first sixteen
/// (address, the byte that went up, the byte there now).
#[cfg(any(test, feature = "diagnostics"))]
#[derive(Default, Debug)]
struct Differences {
    bytes: u64,
    pages: u64,
    in_own: u64,
    by_part: Vec<u64>,
    first: Vec<(usize, u8, u8)>,
    last_page: Option<usize>,
}

#[cfg(any(test, feature = "diagnostics"))]
impl Differences {
    fn new(parts: usize) -> Differences {
        Differences { by_part: vec![0; parts + 1], ..Default::default() }
    }

    /// `now` and `went` are title memory from `at` on and what went up of
    /// it; `own` sorted and apart; `parts` the named parts `[from, to)`.
    fn add(&mut self, at: usize, now: &[u8], went: &[u8], own: &[(usize, usize)], parts: &[(&'static str, usize, usize)]) {
        if now == went {
            return;
        }
        for (i, (&is, &was)) in now.iter().zip(went).enumerate().filter(|(_, (x, y))| x != y) {
            let address = at + i;
            self.bytes += 1;
            if self.last_page != Some(address >> 12) {
                self.last_page = Some(address >> 12);
                self.pages += 1;
            }
            self.in_own += u64::from(touches(own, address, address + 1));
            let part = parts.iter().position(|&(_, a, b)| (a..b).contains(&address)).unwrap_or(parts.len());
            if let Some(n) = self.by_part.get_mut(part) {
                *n += 1;
            }
            if self.first.len() < 16 {
                self.first.push((address, was, is));
            }
        }
    }

    /// The parts that differ, in words.
    fn parts(&self, parts: &[(&'static str, usize, usize)]) -> String {
        let named: Vec<String> = self
            .by_part
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(i, n)| format!("{} {n}", parts.get(i).map_or("elsewhere in the heap", |p| p.0)))
            .collect();
        named.join(", ")
    }

    fn first_words(&self) -> String {
        let first: Vec<String> = self.first.iter().map(|(a, went, is)| format!("{a:#x} {went:02x}>{is:02x}")).collect();
        first.join(", ")
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
mod check {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock};

    use super::*;

    /// `VICTORY_HEAP_FEED_CHECK=1`: the check of what went up against title
    /// memory, at each flip and at each submission.
    pub(super) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("VICTORY_HEAP_FEED_CHECK").is_some_and(|v| v == "1");
            if on {
                tracing::info!(
                    "the fed graphics heap's check (VICTORY_HEAP_FEED_CHECK): title memory against what went up, at each flip \
                     and at each submission over the ranges its lists asked for; slow, not a timed run"
                );
            }
            on
        })
    }

    /// The heap's named parts ([`regions`]).
    static PARTS: Mutex<Vec<(&'static str, usize, usize)>> = Mutex::new(Vec::new());

    pub(super) fn regions(named: &[(&'static str, usize, usize)]) {
        if on() {
            let mut parts = PARTS.lock().unwrap_or_else(|e| e.into_inner());
            if parts.as_slice() != named {
                *parts = named.to_vec();
            }
        }
    }

    /// Since the last report: flips checked, bytes that differed there, the
    /// pages they lay in, those in the card's own ranges; ranges compared at
    /// submissions, their bytes, ranges that differed, their differing
    /// bytes, those in the transient pool; asks left out for no size or for
    /// their width.
    static CHECKED: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
    const FLIPS: usize = 0;
    const FLIP_BYTES: usize = 1;
    const FLIP_PAGES: usize = 2;
    const FLIP_OWN: usize = 3;
    const RANGES: usize = 4;
    const RANGE_BYTES: usize = 5;
    const DIFFER: usize = 6;
    const DIFFER_BYTES: usize = 7;
    const DIFFER_TRANSIENT: usize = 8;
    const NO_SIZE: usize = 9;
    const WIDE: usize = 10;
    /// The widest ask compared: wider ones are views of a pool or a frame
    /// heap whose stage reads a part, most of it other lists' memory.
    const WIDEST: u64 = 1 << 20;
    /// Differing ranges said in full between two reports.
    const SAID_MOST: u64 = 8;
    static SAID: AtomicU64 = AtomicU64::new(0);

    fn add(at: usize, n: u64) {
        CHECKED[at].fetch_add(n, Relaxed);
    }

    /// Title memory `[at, at + into.len())`, as the kernel reads it.
    fn read_title(at: usize, into: &mut [u8]) -> bool {
        crate::host::read_into(at as *const u8, into)
    }

    /// At a flip: title memory over the heap but the transient pool against
    /// the model, under the feed's lock (no statement changes either
    /// meanwhile). A line when something differs.
    pub(super) fn flipped() {
        if !on() || !made() {
            return;
        }
        const CHUNK: usize = 1 << 20;
        let feed = FEED.lock().unwrap_or_else(|e| e.into_inner());
        let Some(model) = &feed.model else { return };
        let transient = (TRANSIENT[0].load(Relaxed) as usize, TRANSIENT[1].load(Relaxed) as usize);
        // Not before the transient pool is known: its pages would be compared.
        if transient.0 >= transient.1 {
            return;
        }
        let own = CARDS_OWN.read().unwrap_or_else(|e| e.into_inner()).clone();
        let parts = PARTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut d = Differences::new(parts.len());
        let mut unread = 0u64;
        let mut now = vec![0u8; CHUNK];
        for (a, b) in outside(feed.start, feed.end, &[transient]) {
            let mut at = a;
            while at < b {
                let n = (b - at).min(CHUNK);
                if read_title(at, &mut now[..n]) {
                    d.add(at, &now[..n], &model[at - feed.start..at - feed.start + n], &own, &parts);
                } else {
                    unread += n as u64;
                }
                at += n;
            }
        }
        drop(feed);
        add(FLIPS, 1);
        add(FLIP_BYTES, d.bytes);
        add(FLIP_PAGES, d.pages);
        add(FLIP_OWN, d.in_own);
        if d.bytes > 0 || unread > 0 {
            tracing::info!(
                "the fed graphics heap at the flip (VICTORY_HEAP_FEED_CHECK): {} bytes of title memory differ from what \
                 went up (CPU writes no statement carried), in {} pages of 4 KiB, {} of them in the card's own ranges; by \
                 part: {}; the first (address, the byte that went up > the byte there now) {}; {unread} bytes could not \
                 be read",
                d.bytes,
                d.pages,
                d.in_own,
                d.parts(&parts),
                d.first_words(),
            );
        }
    }

    /// The ranges each list asked for of the fed copy since its reset, by
    /// the list's address.
    static READS: Mutex<Option<HashMap<usize, Vec<(u64, u64)>>>> = Mutex::new(None);

    fn key(list: &crate::host::HostList) -> usize {
        std::ptr::from_ref(list) as usize
    }

    /// `list` asked for `[address, address + len)` of the fed copy.
    pub(super) fn read(list: &crate::host::HostList, address: u64, len: u64) {
        if !on() {
            return;
        }
        if len <= 1 {
            add(NO_SIZE, 1);
            return;
        }
        if len > WIDEST {
            add(WIDE, 1);
            return;
        }
        let mut reads = READS.lock().unwrap_or_else(|e| e.into_inner());
        let ranges = reads.get_or_insert_with(HashMap::new).entry(key(list)).or_default();
        if !ranges.contains(&(address, len)) {
            ranges.push((address, len));
        }
    }

    /// `list` is reset: what it asked for goes.
    pub(crate) fn list_reset(list: &crate::host::HostList) {
        if on()
            && let Some(reads) = READS.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        {
            reads.remove(&key(list));
        }
    }

    /// `runs` are submitted: each range their lists asked for of the fed
    /// copy, title memory against the model, under the feed's lock (every
    /// statement so far is in the model, and goes up ahead of this
    /// submission). The first [`SAID_MOST`] that differ between two reports
    /// are said.
    pub(crate) fn submitted(runs: &[&crate::host::HostList]) {
        if !on() || !made() {
            return;
        }
        let asked: Vec<(u64, u64)> = {
            let mut reads = READS.lock().unwrap_or_else(|e| e.into_inner());
            let Some(reads) = reads.as_mut() else { return };
            runs.iter().filter_map(|list| reads.remove(&key(list))).flatten().collect()
        };
        if asked.is_empty() {
            return;
        }
        let feed = FEED.lock().unwrap_or_else(|e| e.into_inner());
        let Some(model) = &feed.model else { return };
        let own = CARDS_OWN.read().unwrap_or_else(|e| e.into_inner()).clone();
        let parts = PARTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let transient = (TRANSIENT[0].load(Relaxed) as usize, TRANSIENT[1].load(Relaxed) as usize);
        let mut now = Vec::new();
        for (address, len) in asked {
            let (from, to) = ((address as usize).max(feed.start), (address.saturating_add(len) as usize).min(feed.end));
            for (a, b) in outside(from, to, &own) {
                now.resize(b - a, 0);
                if !read_title(a, &mut now) {
                    continue;
                }
                add(RANGES, 1);
                add(RANGE_BYTES, (b - a) as u64);
                let went = &model[a - feed.start..b - feed.start];
                let mut d = Differences::new(parts.len());
                d.add(a, &now, went, &own, &parts);
                if d.bytes == 0 {
                    continue;
                }
                let in_transient = (transient.0..transient.1).contains(&a);
                add(DIFFER, 1);
                add(DIFFER_BYTES, d.bytes);
                add(DIFFER_TRANSIENT, u64::from(in_transient));
                if SAID.fetch_add(1, Relaxed) < SAID_MOST {
                    tracing::warn!(
                        "the fed graphics heap at a submission (VICTORY_HEAP_FEED_CHECK, frame {}): the {:#x} bytes at {a:#x} a \
                         list asked for differ from what went up in {} bytes ({}; {}); the first (address, went up > there \
                         now) {}",
                        crate::frame::current(),
                        b - a,
                        d.bytes,
                        if in_transient { "in the transient pool".to_owned() } else { d.parts(&parts) },
                        if d.in_own > 0 { "some in the card's own ranges" } else { "none in the card's own ranges" },
                        d.first_words(),
                    );
                }
            }
        }
    }

    /// The check's line, per frame over `frames` frames.
    pub(super) fn report(frames: f64) {
        if !on() {
            return;
        }
        let c: [f64; 11] = std::array::from_fn(|i| CHECKED[i].swap(0, Relaxed) as f64 / frames);
        SAID.store(0, Relaxed);
        tracing::info!(
            "the fed graphics heap's check (VICTORY_HEAP_FEED_CHECK) per frame: {:.2} flips checked, {:.0} bytes of title \
             memory differing from what went up there, in {:.1} pages of 4 KiB, {:.0} of the bytes in the card's own \
             ranges; at submissions {:.1} ranges ({:.2} MB) of what lists asked for compared, {:.2} differing ({:.1} \
             bytes), {:.2} of them in the transient pool; not compared: {:.1} asks with no size, {:.1} wider than {} bytes",
            c[FLIPS],
            c[FLIP_BYTES],
            c[FLIP_PAGES],
            c[FLIP_OWN],
            c[RANGES],
            c[RANGE_BYTES] / 1e6,
            c[DIFFER],
            c[DIFFER_BYTES],
            c[DIFFER_TRANSIENT],
            c[NO_SIZE],
            c[WIDE],
            WIDEST,
        );
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) use check::{list_reset, submitted};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_events_have_the_loaders_numbers_and_one_of_ours() {
        for (i, e) in Event::ALL.iter().enumerate() {
            assert_eq!(*e as usize, i);
        }
        for code in 0..9u8 {
            assert_eq!(Event::from_code(code).map(|e| e as u8), Some(code));
        }
        assert_eq!(Event::from_code(Event::Layer as u8), None, "writes of ours are not the title's");
        assert_eq!(Event::from_code(200), None);
    }

    #[test]
    fn the_heap_is_what_its_parts_cover_together() {
        let parts = [(0x1000, 0x2000), (0x2000, 0x5000), (0x8000, 0x9000)];
        assert!(covered(&parts, 0x1000, 0x5000), "touching parts as one");
        assert!(covered(&parts, 0x1800, 0x4000));
        assert!(covered(&parts, 0x8000, 0x9000));
        assert!(!covered(&parts, 0x4000, 0x8800), "across the gap");
        assert!(!covered(&parts, 0x800, 0x1800), "begins before");
        assert!(!covered(&[], 0x1000, 0x1001), "no parts seen: nothing is the heap");
        assert_eq!(bounds(&parts), (0x1000, 0x9000));
        assert_eq!(bounds(&[]), (0, 0), "none: no address is inside (0 to 0)");
    }

    #[test]
    fn a_statement_is_cut_around_the_cards_own_ranges() {
        let own = [(0x100, 0x200), (0x300, 0x400)];
        assert_eq!(outside(0x0, 0x500, &own), vec![(0x0, 0x100), (0x200, 0x300), (0x400, 0x500)]);
        assert_eq!(outside(0x150, 0x180, &own), vec![], "all the card's");
        assert_eq!(outside(0x180, 0x250, &own), vec![(0x200, 0x250)]);
        assert_eq!(outside(0x500, 0x600, &own), vec![(0x500, 0x600)], "none of the card's");
        assert_eq!(outside(0x0, 0x500, &[]), vec![(0x0, 0x500)]);
    }

    #[test]
    fn the_cards_own_ranges_are_kept_sorted_and_apart() {
        assert_eq!(joined(&[(0x300, 0x400), (0x100, 0x200), (0x200, 0x250), (0x500, 0x500)]), vec![(0x100, 0x250), (0x300, 0x400)]);
        let own = joined(&[(0x100, 0x200), (0x300, 0x400)]);
        assert!(touches(&own, 0x1ff, 0x200));
        assert!(touches(&own, 0x0, 0x101));
        assert!(!touches(&own, 0x200, 0x300), "between them");
        assert!(!touches(&own, 0x0, 0x100), "up to the first");
        assert!(!touches(&own, 0x400, 0x500));
        assert!(!touches(&[], 0, usize::MAX));
    }

    #[test]
    fn the_line_says_what_was_fed_per_frame() {
        let mut c = [0u64; COUNT];
        c[STATED + Event::WriteBack as usize] = 600;
        c[RANGES + Event::WriteBack as usize] = 600;
        c[BYTES + Event::WriteBack as usize] = 300_000_000;
        c[RANGES + Event::Flip as usize] = 300;
        c[BYTES + Event::Flip as usize] = 30_000_000;
        c[REFUSED_RANGES] = 3;
        c[IN_PLACE] = 3000;
        c[FLIPS] = 300;
        let text = line(&c, 300.0, "fed: 0x34e10000+0xae00000 in the card's memory");
        assert!(text.contains("fed: 0x34e10000"), "{text}");
        assert!(text.contains("3.0 ranges fed, 1.10 MB"), "{text}");
        assert!(text.contains("write-backs 2.0/2.0 (1.00 MB)"), "{text}");
        assert!(text.contains("the flip 0.0/1.0 (0.10 MB)"), "{text}");
        assert!(text.contains("refused in the card's own memory 0.01 ranges"), "{text}");
        assert!(text.contains("bound in the card buffer 10"), "{text}");
        assert!(text.contains("flips 1.00"), "{text}");
        assert!(line(&[0; COUNT], 0.0, "x").contains("0.0 ranges fed"));
    }

    #[test]
    fn differences_are_counted_by_page_part_and_the_cards_own() {
        let parts = [("frame heap 1, buffer 0", 0x1000, 0x2000)];
        let own = [(0x2000, 0x3000)];
        let went = vec![0u8; 0x3000];
        let mut now = went.clone();
        now[0x10] = 1;
        now[0x1010] = 2;
        now[0x1011] = 3;
        now[0x2fff] = 4;
        let mut d = Differences::new(parts.len());
        d.add(0, &now, &went, &own, &parts);
        assert_eq!((d.bytes, d.pages, d.in_own), (4, 3, 1));
        assert_eq!(d.by_part, vec![2, 2]);
        assert_eq!(d.first[0], (0x10, 0, 1));
        assert!(d.first_words().starts_with("0x10 00>01, 0x1010 00>02"), "{}", d.first_words());
        assert!(d.parts(&parts).contains("frame heap 1, buffer 0 2"));
        assert!(d.parts(&parts).contains("elsewhere in the heap 2"));
        // The same bytes (the negative control): nothing.
        let mut same = Differences::new(0);
        same.add(0, &went, &went, &own, &parts);
        assert_eq!((same.bytes, same.pages), (0, 0));
    }

    #[cfg(windows)]
    #[test]
    fn a_constant_view_is_bound_where_it_is_on_256_bytes_with_its_room() {
        assert!(card::in_place_at(0x1_0000_0100, 0x100, 480, 0x10000));
        assert!(!card::in_place_at(0x1_0000_0110, 0x110, 480, 0x10000), "off 256 bytes");
        assert!(card::in_place_at(0x1_0000_FE00, 0xFE00, 512, 0x10000), "to the buffer's end");
        assert!(!card::in_place_at(0x1_0000_FF00, 0xFF00, 480, 0x10000), "the view's 512 bytes do not fit");
        assert!(card::in_place_at(0x1_0000_0000, 0, 1 << 20, 0x10000), "a view is 64 KiB at most");
    }

    /// A feed of an unbacked fed copy over memory of ours: the first fill
    /// takes all of it; a statement takes its bytes into the CPU side and
    /// marks them for the card, but not those in the card's own ranges or
    /// outside the heap; before the fill, statements are dropped.
    #[cfg(windows)]
    #[test]
    fn a_statement_takes_its_bytes_but_not_the_cards() {
        let len = 0x4000usize;
        let mut title: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
        let mut side = vec![0u8; len];
        let start = title.as_ptr() as usize;
        let copy = crate::shadow::fed_unbacked(start as u64, side.as_mut_ptr(), len as u64);
        let counts = Counts::new();
        let mut feed = card::Feed::new();
        feed.state(start, 16, Event::Flip, &[], &counts);
        let c = counts.take();
        assert_eq!((c[DROPPED], c[DROPPED_BYTES]), (1, 16), "before the copy: dropped");
        feed.fill(copy.clone(), false);
        assert_eq!(side, title, "the first fill: all of it");
        assert_eq!(copy.take_dirty(), vec![(0, len)]);
        // The title writes three places; one statement over them, with the
        // card's own range in the middle.
        for at in [0x100, 0x2100, 0x3100] {
            title[at] ^= 0xff;
        }
        let own = [(start + 0x2000, start + 0x3000)];
        feed.state(start, len, Event::WriteBack, &own, &counts);
        assert_eq!(side[0x100], title[0x100]);
        assert_eq!(side[0x3100], title[0x3100]);
        assert_ne!(side[0x2100], title[0x2100], "the card's own: not sent over");
        assert_eq!(copy.take_dirty(), vec![(0, 0x2000), (0x3000, len)]);
        let c = counts.take();
        assert_eq!((c[RANGES + Event::WriteBack as usize], c[BYTES + Event::WriteBack as usize]), (2, 0x3000));
        assert_eq!((c[REFUSED_RANGES], c[REFUSED_BYTES]), (1, 0x1000));
        // Outside the heap: nothing.
        feed.state(start + len, 0x100, Event::Material, &[], &counts);
        assert!(copy.take_dirty().is_empty());
        assert_eq!(counts.take()[OUTSIDE], 1);
        // Across its start: the part inside.
        feed.state(start - 0x10, 0x20, Event::Material, &[], &counts);
        assert_eq!(copy.take_dirty(), vec![(0, 0x10)]);
        drop(title);
    }

    /// The fed copy copies nothing at a refresh, asks nothing, and finds
    /// nothing new: what the card holds came at the statements.
    #[cfg(windows)]
    #[test]
    fn the_fed_copy_is_never_refreshed() {
        let len = 0x2000usize;
        let title: Vec<u8> = vec![7; len];
        let mut side = vec![0u8; len];
        let start = title.as_ptr() as usize;
        let copy = crate::shadow::fed_unbacked(start as u64, side.as_mut_ptr(), len as u64);
        assert!(copy.fed());
        assert_eq!(copy.update(start, len), 0);
        assert!(copy.nothing_new(start, len));
        assert!(side.iter().all(|&b| b == 0), "nothing taken");
        assert!(copy.take_dirty().is_empty());
        // The negative control: the same memory's copy not fed would have to
        // ask the write watch.
        let plain = crate::shadow::Shadow::unbacked(start as u64, side.as_mut_ptr(), len as u64, true);
        assert!(!plain.fed());
        assert!(!plain.nothing_new(start, len));
        drop(title);
    }
}
