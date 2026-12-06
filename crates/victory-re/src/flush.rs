//! The title's cache-line flushes, recorded and counted (`VICTORY_FLUSH_HOOK=1`; docs/reverse-engineering.md,
//! "The title's flushes").
//!
//! The title has one small function it calls right after filling memory the card reads: a start and a length,
//! every 64-byte cache line of that range written back. The loader makes its entry a jump to [`handler`]
//! (victory-loader `flush_hook`), which keeps the two arguments in a buffer of the calling thread
//! ([`Ring`]); the layer takes them out once a frame ([`drain`]).
//!
//! **The lines are not written back.** On the console the write-back is what makes the bytes visible to the
//! card. On a PC the card never reads the title's memory behind the processor's back: what it reads of PC memory
//! goes through the same coherent caches every processor core reads through, and our layer copies the bytes
//! itself, with ordinary loads. A line still in a cache and a line written back read the same to all of it, so
//! leaving the write-back out changes no byte anyone can see. (`console_insn` already makes the instruction a
//! no-op on processors that lack it.)
//!
//! **The census** ([`Census`]) is the arithmetic of the question the calls raise: are they a complete list of
//! what the title changed for the card? Per area it counts the calls and their bytes, and in check mode, for
//! every byte a refresh of a host copy found changed, whether a flush covered it since that copy's refresh
//! before. It decides nothing and changes nothing: the layer's write tracking runs as before.
//!
//! This file is pure (no title memory is read here) and tested on any host; victory-gpu `flush` feeds it.

use std::cell::{Cell, UnsafeCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::atomic::Ordering::{Acquire, Release};

/// A cache line: what one write-back covers.
pub const LINE: u64 = 64;

/// The bytes a flush of `length` bytes at `start` covers, as `[from, to)`: every line from the one holding
/// `start` to the one holding the range's last byte. `None` for no bytes (what the title's loop does with a
/// length of 0 is not known; it names no byte that changed).
pub fn lines(start: u64, length: u64) -> Option<(u64, u64)> {
    if length == 0 {
        return None;
    }
    let last = start.saturating_add(length - 1);
    Some((start & !(LINE - 1), (last | (LINE - 1)).saturating_add(1)))
}

// ---------------------------------------------------------------------------------------------------------------
// The recorder: a ring a thread, drained by the layer.

/// Flushes one thread's ring holds between two drains; one more is counted lost, not kept.
pub const RING: usize = 1 << 14;

/// The flushes of one thread, oldest first: written by that thread only, read by one drainer at a time.
pub struct Ring {
    slots: Box<[UnsafeCell<(usize, usize)>]>,
    /// Flushes written, and flushes read: both only ever rise; `written - read` are waiting.
    written: AtomicUsize,
    read: AtomicUsize,
    /// Flushes that found the ring full.
    lost: AtomicU64,
    /// A live thread writes it.
    owned: AtomicBool,
}

// SAFETY: a slot is written by the owning thread before `written` passes it and read by the drainer only below
// `written`; the counters are atomics.
unsafe impl Sync for Ring {}
// SAFETY: as above; the slots are plain numbers.
unsafe impl Send for Ring {}

impl Ring {
    pub fn new(slots: usize) -> Ring {
        Ring {
            slots: (0..slots.max(1)).map(|_| UnsafeCell::new((0, 0))).collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            lost: AtomicU64::new(0),
            owned: AtomicBool::new(false),
        }
    }

    /// Keeps a flush; `false` (and one more lost) if the ring is full. For the one thread that owns the ring.
    #[inline]
    pub fn push(&self, start: usize, length: usize) -> bool {
        let written = self.written.load(Relaxed);
        if written.wrapping_sub(self.read.load(Acquire)) >= self.slots.len() {
            self.lost.fetch_add(1, Relaxed);
            return false;
        }
        // SAFETY: the slot is past what the drainer may read (`written` has not passed it), and no other
        // thread writes this ring.
        unsafe { *self.slots[written % self.slots.len()].get() = (start, length) };
        self.written.store(written.wrapping_add(1), Release);
        true
    }

    /// Moves what waits into `out`, oldest first, and gives the flushes lost since the last call. For one
    /// drainer at a time.
    pub fn drain(&self, out: &mut Vec<(usize, usize)>) -> u64 {
        let written = self.written.load(Acquire);
        let mut read = self.read.load(Relaxed);
        while read != written {
            // SAFETY: below `written`: the owner wrote it before `written` passed it and does not write it
            // again until `read` has passed it.
            out.push(unsafe { *self.slots[read % self.slots.len()].get() });
            read = read.wrapping_add(1);
        }
        self.read.store(read, Release);
        self.lost.swap(0, Relaxed)
    }
}

/// The rings of every thread that flushed, and whether flushes are kept at all.
pub struct Recorder {
    on: AtomicBool,
    slots: usize,
    rings: Mutex<Vec<&'static Ring>>,
    /// Flushes of a thread whose own storage was gone already (it was ending).
    lost: AtomicU64,
}

impl Recorder {
    pub const fn new(slots: usize) -> Recorder {
        Recorder {
            on: AtomicBool::new(false),
            slots,
            rings: Mutex::new(Vec::new()),
            lost: AtomicU64::new(0),
        }
    }

    pub fn enable(&self) {
        self.on.store(true, Relaxed);
    }

    #[inline]
    pub fn enabled(&self) -> bool {
        self.on.load(Relaxed)
    }

    /// A ring for a thread: one a thread that ended gave back, else a new one (never freed: a later thread
    /// takes it over).
    pub fn claim(&self) -> &'static Ring {
        let mut rings = self.rings.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ring) = rings
            .iter()
            .find(|r| r.owned.compare_exchange(false, true, Relaxed, Relaxed).is_ok())
        {
            return ring;
        }
        let ring: &'static Ring = Box::leak(Box::new(Ring::new(self.slots)));
        ring.owned.store(true, Relaxed);
        rings.push(ring);
        ring
    }

    /// Gives a ring back ([`Recorder::claim`]): its thread writes it no more. What waits in it is still drained.
    pub fn release(&self, ring: &'static Ring) {
        ring.owned.store(false, Relaxed);
    }

    /// How many rings there are.
    pub fn rings(&self) -> usize {
        self.rings.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Moves every thread's flushes into `out` (each thread's in its order; the threads one after another) and
    /// gives the flushes lost since the last call.
    pub fn drain(&self, out: &mut Vec<(usize, usize)>) -> u64 {
        // (The lock is the "one drainer at a time" of [`Ring::drain`].)
        let rings = self.rings.lock().unwrap_or_else(|e| e.into_inner());
        let mut lost = self.lost.swap(0, Relaxed);
        for ring in rings.iter() {
            lost += ring.drain(out);
        }
        lost
    }

    /// One flush of this thread, whose ring `mine` holds once it has one. Nothing while not [`enabled`].
    #[inline]
    fn record(&self, mine: &Cell<Option<&'static Ring>>, start: usize, length: usize) {
        if !self.enabled() {
            return;
        }
        let ring = match mine.get() {
            Some(ring) => ring,
            None => {
                let ring = self.claim();
                mine.set(Some(ring));
                ring
            }
        };
        ring.push(start, length);
    }
}

/// The process's recorder: what [`handler`] writes and [`drain`] reads.
static RECORDER: Recorder = Recorder::new(RING);

/// This thread's ring of [`RECORDER`], given back when the thread ends.
struct Mine(Cell<Option<&'static Ring>>);

impl Drop for Mine {
    fn drop(&mut self) {
        if let Some(ring) = self.0.take() {
            RECORDER.release(ring);
        }
    }
}

thread_local! {
    static MINE: Mine = const { Mine(Cell::new(None)) };
}

/// From now on [`handler`] keeps what it is called with. Called once the loader has hooked the title's
/// function; before it (and in every run without the hook) nothing is kept, and no ring is made.
pub fn enable() {
    RECORDER.enable();
}

/// Whether flushes are kept ([`enable`]).
#[inline]
pub fn enabled() -> bool {
    RECORDER.enabled()
}

/// Moves the flushes of every thread since the last call into `out` (each thread's in its order) and gives
/// the count of those lost (a ring full, or a thread that was ending).
pub fn drain(out: &mut Vec<(usize, usize)>) -> u64 {
    RECORDER.drain(out)
}

/// Where every flush goes besides the census, as a `fn(start, length)`; 0: nowhere ([`feed_to`]).
static FEED: AtomicUsize = AtomicUsize::new(0);

/// From now on [`handler`] hands each flush to `feed` too, on the title's thread that made it, before the census
/// keeps it (the heap fed in the card's memory: victory-loader `heap_events::written_back`, `VICTORY_HEAP_FEED`).
/// Without it, one load more per flush and nothing else.
pub fn feed_to(feed: fn(usize, usize)) {
    FEED.store(feed as usize, Release);
}

/// What [`handler`] calls with the title's two arguments: one flush of this thread, handed to the feed if there
/// is one ([`feed_to`]) and kept. No line is written back (the top of this file says why that is the same on a
/// PC).
extern "win64" fn record(start: usize, length: usize) {
    let feed = FEED.load(Acquire);
    if feed != 0 {
        // SAFETY: stored by `feed_to`, a `fn(usize, usize)`.
        let feed: fn(usize, usize) = unsafe { std::mem::transmute::<usize, fn(usize, usize)>(feed) };
        feed(start, length);
    }
    if !RECORDER.enabled() {
        return;
    }
    // (A thread that is ending has no storage of its own left: counted, not kept.)
    if MINE.try_with(|mine| RECORDER.record(&mine.0, start, length)).is_err() {
        RECORDER.lost.fetch_add(1, Relaxed);
    }
}

/// What the title's flush function jumps to: its two arguments (`rcx`: start, `rdx`: length) go to [`record`],
/// and it returns to the title's caller as the function itself would have.
///
/// It keeps every register, the ones a called function may change too. The title's function is a few
/// instructions that change almost none, and nothing here knows what the title's compiler concluded from
/// that at its call sites (a compiler that sees a whole program may keep a value in a register across a call to
/// a function it has seen leave that register alone). Only the flags are changed, as the function's own loop
/// changes them. On entry the stack is as at any function's (the caller's 32 bytes of home space above the
/// return address, `rsp` 8 off a multiple of 16): seven pushes align it.
///
/// # Safety
/// Not for calling from Rust but through a pointer with the Windows x64 convention; it reads and writes nothing
/// its arguments name.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub unsafe extern "win64" fn handler(start: usize, length: usize) {
    core::arch::naked_asm!(
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        // The callee's home space, and the six vector registers a called function may change.
        "sub rsp, 0x80",
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "call {record}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x80",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "ret",
        record = sym record,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// Ranges with a value: which bytes hold what.

/// Disjoint ranges of addresses, each with a value; a byte holds the value last put over it.
#[derive(Clone, Debug)]
pub struct Spans<V> {
    /// By start: end and value. Ranges that touch and hold the same value are one.
    map: BTreeMap<u64, (u64, V)>,
}

impl<V> Default for Spans<V> {
    fn default() -> Self {
        Spans { map: BTreeMap::new() }
    }
}

impl<V: Copy + PartialEq> Spans<V> {
    /// How many ranges are held.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Every range, in address order.
    pub fn all(&self) -> impl Iterator<Item = (u64, u64, V)> + '_ {
        self.map.iter().map(|(&a, &(b, v))| (a, b, v))
    }

    /// The parts of `[from, to)` that hold a value, in address order.
    pub fn pieces(&self, from: u64, to: u64) -> Vec<(u64, u64, V)> {
        let mut out = Vec::new();
        if from >= to {
            return out;
        }
        // The range that begins before `from` may reach into it.
        let first = self.map.range(..from).next_back().filter(|(_, (end, _))| *end > from).map(|(&a, _)| a);
        for (&a, &(b, v)) in self.map.range(first.unwrap_or(from)..to) {
            out.push((a.max(from), b.min(to), v));
        }
        out
    }

    /// Takes `[from, to)` out: what it held, in address order.
    pub fn take(&mut self, from: u64, to: u64) -> Vec<(u64, u64, V)> {
        let held = self.pieces(from, to);
        for &(a, b, v) in &held {
            // The range `[a, b)` is cut from: its start is the last one at or before `a`.
            let (&start, &(end, _)) = self.map.range(..=a).next_back().expect("a piece lies in a range");
            self.map.remove(&start);
            if start < a {
                self.map.insert(start, (a, v));
            }
            if b < end {
                self.map.insert(b, (end, v));
            }
        }
        held
    }

    /// `[from, to)` holds `value` from now on.
    pub fn put(&mut self, mut from: u64, mut to: u64, value: V) {
        if from >= to {
            return;
        }
        self.take(from, to);
        // Joined with a neighbour that touches and holds the same.
        if let Some((&a, &(b, v))) = self.map.range(..from).next_back()
            && b == from
            && v == value
        {
            self.map.remove(&a);
            from = a;
        }
        if let Some(&(b, v)) = self.map.get(&to)
            && v == value
        {
            self.map.remove(&to);
            to = b;
        }
        self.map.insert(from, (to, value));
    }

    /// Takes out every range `gone` says yes to: what they were.
    pub fn take_where(&mut self, gone: impl Fn(&V) -> bool) -> Vec<(u64, u64, V)> {
        let out: Vec<(u64, u64, V)> = self.all().filter(|(_, _, v)| gone(v)).collect();
        for (a, _, _) in &out {
            self.map.remove(a);
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The census.

/// An area: the context key the reports name it by; `None` for memory in no known area.
pub type Area = Option<u64>;

/// `[from, to)` cut by area, in address order and without gaps: what the layer's address map says
/// (`victory-gpu`'s memory hooks).
pub type AreaOf<'a> = &'a mut dyn FnMut(u64, u64) -> Vec<(u64, u64, Area)>;

/// What one area saw in a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Flush calls whose first byte lies in the area, and the bytes of flush calls that lie in it (as the
    /// title gave them, not rounded to lines).
    pub calls: u64,
    pub bytes: u64,
    /// Check mode. Bytes refreshes of host copies found changed in the area; of them, those a flush covered
    /// since the same copy's refresh before, and those none did.
    pub changed: u64,
    pub covered: u64,
    pub uncovered: u64,
    /// Of the bytes none covered: those a flush covered within [`WAIT_FRAMES`] presents after (a refresh that
    /// ran between the title's write and its flush), and those none did by then. Each byte once, however many
    /// copies found it; what is neither was still waiting at the window's end, or not followed
    /// ([`WAITING_MOST`]).
    pub late: u64,
    pub never: u64,
    /// Bytes of pages a copy took for the first time: nothing to compare them with.
    pub first: u64,
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        self.calls += other.calls;
        self.bytes += other.bytes;
        self.changed += other.changed;
        self.covered += other.covered;
        self.uncovered += other.uncovered;
        self.late += other.late;
        self.never += other.never;
        self.first += other.first;
    }
}

/// A window of the census: what [`Census::take`] gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub areas: BTreeMap<Area, Counts>,
    /// Flush calls of no bytes, and flush calls lost before they were counted (a thread's ring full).
    pub empty: u64,
    pub lost: u64,
    /// Refreshes compared (check mode).
    pub refreshes: u64,
    /// Times the flushes kept for the check were forgotten ([`FLUSHED_MOST`]): changes flushed before then
    /// read as not covered.
    pub forgot: u64,
}

impl Window {
    /// Every area's counts added up.
    pub fn total(&self) -> Counts {
        let mut total = Counts::default();
        for counts in self.areas.values() {
            total.add(counts);
        }
        total
    }
}

/// Presents a changed range no flush covered waits for a flush that covers it late.
pub const WAIT_FRAMES: u32 = 2;
/// Ranges that wait at once; past it a range is not followed (neither late nor never).
pub const WAITING_MOST: usize = 1 << 16;
/// Ranges of flushed lines kept for the check; past it all are forgotten ([`Window::forgot`]).
pub const FLUSHED_MOST: usize = 1 << 21;

/// The census: flush calls by area, and in check mode what refreshes found changed against them.
///
/// Check mode's clock is `refreshes`, the count of refreshes compared so far. A flush is stamped with the count
/// as it is when the flush is counted, and the bytes a refresh took, for its copy, with the count that refresh
/// made. The caller counts every flush that waits before it reports a refresh ([`Census::flushes`], then
/// [`Census::refreshed`]), so a flush whose stamp is at least that of a copy's bytes was made after the refresh
/// that last took them was compared.
#[derive(Default)]
pub struct Census {
    check: bool,
    window: Window,
    frame: u32,
    refreshes: u64,
    /// Flushed lines: the stamp of the last flush over each.
    flushed: Spans<u64>,
    /// Changed bytes no flush covered, waiting for a late one: the area and the frame they were found in.
    waiting: Spans<(Area, u32)>,
    /// By copy: the stamp of the last refresh that took each of its bytes.
    last: HashMap<u64, Spans<u64>>,
}

impl Census {
    /// `check`: refreshes are compared against the flushes too.
    pub fn new(check: bool) -> Census {
        Census { check, ..Census::default() }
    }

    pub fn checks(&self) -> bool {
        self.check
    }

    fn area(&mut self, area: Area) -> &mut Counts {
        self.window.areas.entry(area).or_default()
    }

    /// Flushes drained from the rings (`lost`: those the rings dropped), as (start, length).
    pub fn flushes(&mut self, flushes: &[(usize, usize)], lost: u64, area_of: AreaOf) {
        self.window.lost += lost;
        for &(start, length) in flushes {
            let (start, length) = (start as u64, length as u64);
            if length == 0 {
                self.window.empty += 1;
                continue;
            }
            let pieces = area_of(start, start.saturating_add(length));
            let first = pieces.first().and_then(|p| p.2);
            self.area(first).calls += 1;
            for (a, b, area) in pieces {
                self.area(area).bytes += b - a;
            }
            if !self.check {
                continue;
            }
            let Some((from, to)) = lines(start, length) else { continue };
            // What waited for these lines was flushed late.
            for (a, b, (area, _)) in self.waiting.take(from, to) {
                self.area(area).late += b - a;
            }
            if self.flushed.len() >= FLUSHED_MOST {
                self.flushed.clear();
                self.window.forgot += 1;
            }
            self.flushed.put(from, to, self.refreshes);
        }
    }

    /// A refresh of copy `copy` took `[from, to)` of pages it had taken before, and `changed` (ranges inside
    /// it, in address order, apart) is what it changed in the copy. Every flush made before it has been
    /// counted ([`Census::flushes`]).
    pub fn refreshed(&mut self, copy: u64, from: u64, to: u64, changed: &[(u64, u64)], area_of: AreaOf) {
        if !self.check || from >= to {
            return;
        }
        self.refreshes += 1;
        self.window.refreshes += 1;
        let now = self.refreshes;
        // When this copy last took each part of the range (bytes it takes for the first time were last
        // refreshed before the census began: any flush counts), then all of it as of now.
        let last = self.last.entry(copy).or_default();
        let before = last.pieces(from, to);
        last.put(from, to, now);
        for &(a, b) in changed {
            let (a, b) = (a.max(from), b.min(to));
            let mut at = a;
            for (c, d, since) in before.iter().copied().filter(|&(c, d, _)| c < b && d > a).chain([(b, b, 0)]) {
                let c = c.max(a);
                if at < c {
                    self.judge(at, c, 0, area_of);
                }
                let d = d.min(b);
                if c < d {
                    self.judge(c, d, since, area_of);
                }
                at = at.max(d);
            }
        }
    }

    /// Copy `copy` is gone: what was remembered of its refreshes goes too.
    pub fn dropped(&mut self, copy: u64) {
        self.last.remove(&copy);
    }

    /// `[from, to)` changed in bytes last refreshed at `since`: covered where a flush was stamped since.
    fn judge(&mut self, from: u64, to: u64, since: u64, area_of: AreaOf) {
        let mut covered = Spans::<()>::default();
        for (a, b, stamp) in self.flushed.pieces(from, to) {
            if stamp >= since {
                covered.put(a, b, ());
            }
        }
        let frame = self.frame;
        for (a, b, area) in area_of(from, to) {
            let within: u64 = covered.pieces(a, b).iter().map(|&(c, d, ())| d - c).sum();
            let counts = self.area(area);
            counts.changed += b - a;
            counts.covered += within;
            counts.uncovered += b - a - within;
            if within == b - a {
                continue;
            }
            // The rest waits for a late flush.
            let mut gap = a;
            for (c, d, ()) in covered.pieces(a, b).into_iter().chain([(b, b, ())]) {
                if gap < c && self.waiting.len() < WAITING_MOST {
                    self.waiting.put(gap, c, (area, frame));
                }
                gap = d;
            }
        }
    }

    /// A refresh took `[from, to)` of pages a copy had never taken: nothing to compare.
    pub fn first(&mut self, from: u64, to: u64, area_of: AreaOf) {
        if !self.check || from >= to {
            return;
        }
        for (a, b, area) in area_of(from, to) {
            self.area(area).first += b - a;
        }
    }

    /// The title presented: what has waited [`WAIT_FRAMES`] presents for a flush was never flushed.
    pub fn presented(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        if self.waiting.is_empty() {
            return;
        }
        let now = self.frame;
        for (a, b, (area, _)) in self.waiting.take_where(|&(_, found)| now.wrapping_sub(found) >= WAIT_FRAMES) {
            self.area(area).never += b - a;
        }
    }

    /// The window that ends; the next begins empty. (What waits and the flushes kept stay.)
    pub fn take(&mut self) -> Window {
        std::mem::take(&mut self.window)
    }
}

/// Areas a line names; the rest are added up.
pub const LINE_AREAS: usize = 12;

fn name(area: Area) -> String {
    area.map_or_else(|| "no known area".to_owned(), |key| format!("{key:016x}"))
}

/// The log's line on the flush calls of a window of `frames` frames: a frame, in all and by area (the busiest
/// [`LINE_AREAS`]). `areas_known`: whether the layer has an address map to name areas by.
pub fn calls_line(window: &Window, frames: f64, areas_known: bool) -> String {
    let frames = frames.max(1.0);
    let total = window.total();
    let unknown = window.areas.get(&None).copied().unwrap_or_default();
    let mut line = format!(
        "the title's flushes, a frame (VICTORY_FLUSH_HOOK): {:.1} calls of {:.0} bytes, {:.1} of no bytes, {} \
         lost in the window (a thread's buffer full)",
        total.calls as f64 / frames,
        total.bytes as f64 / frames,
        window.empty as f64 / frames,
        window.lost,
    );
    if !areas_known {
        line.push_str(
            "; areas not known (the memory hooks do not record: a diagnostics build with VICTORY_FLUSH_CHECK=1, \
             or a --mem session)",
        );
        return line;
    }
    line.push_str(&format!(
        "; in no known area {:.1} calls of {:.0} bytes; by area (calls, bytes):",
        unknown.calls as f64 / frames,
        unknown.bytes as f64 / frames
    ));
    let mut areas: Vec<(u64, Counts)> =
        window.areas.iter().filter_map(|(area, c)| Some(((*area)?, *c))).filter(|(_, c)| c.calls + c.bytes > 0).collect();
    areas.sort_by_key(|&(key, c)| (std::cmp::Reverse(c.bytes), key));
    if areas.is_empty() {
        line.push_str(" none");
    }
    for (key, c) in areas.iter().take(LINE_AREAS) {
        line.push_str(&format!(" {key:016x} {:.1} {:.0},", c.calls as f64 / frames, c.bytes as f64 / frames));
    }
    if areas.len() > LINE_AREAS {
        let rest = &areas[LINE_AREAS..];
        line.push_str(&format!(
            " and {} more areas with {:.0} bytes",
            rest.len(),
            rest.iter().map(|(_, c)| c.bytes).sum::<u64>() as f64 / frames
        ));
    }
    line.trim_end_matches(',').to_owned()
}

/// The log's line on check mode's window: per area (those with the most bytes not flushed first, then the most
/// changed; [`LINE_AREAS`] of them) the bytes refreshes found changed, those a flush covered, those none did,
/// and of these the bytes flushed late and never. Totals of the window, not a frame: the question is whether
/// "not" stays 0.
pub fn check_line(window: &Window) -> String {
    let total = window.total();
    let mut line = format!(
        "bytes refreshes found changed against the title's flushes, this window (VICTORY_FLUSH_CHECK): {} \
         refreshes compared, changed {}, flushed since the copy's refresh before {}, not {} (flushed within {} \
         frames after {}, never {}), first takes {}",
        window.refreshes, total.changed, total.covered, total.uncovered, WAIT_FRAMES, total.late, total.never, total.first,
    );
    if window.lost > 0 || window.forgot > 0 {
        line.push_str(&format!(
            "; NOT COMPLETE: {} flushes lost, the flushes kept forgotten {} times (what they covered reads as not flushed)",
            window.lost, window.forgot
        ));
    }
    let mut areas: Vec<(Area, Counts)> =
        window.areas.iter().map(|(a, c)| (*a, *c)).filter(|(_, c)| c.changed + c.first + c.late + c.never > 0).collect();
    areas.sort_by_key(|&(area, c)| (std::cmp::Reverse(c.uncovered), std::cmp::Reverse(c.changed), area));
    line.push_str("; by area (changed, flushed, not, late, never, first takes):");
    if areas.is_empty() {
        line.push_str(" none");
    }
    for (area, c) in areas.iter().take(LINE_AREAS) {
        line.push_str(&format!(
            " {} {} {} {} {} {} {},",
            name(*area),
            c.changed,
            c.covered,
            c.uncovered,
            c.late,
            c.never,
            c.first
        ));
    }
    if areas.len() > LINE_AREAS {
        let rest = &areas[LINE_AREAS..];
        line.push_str(&format!(
            " and {} more areas with {} bytes changed, {} not flushed",
            rest.len(),
            rest.iter().map(|(_, c)| c.changed).sum::<u64>(),
            rest.iter().map(|(_, c)| c.uncovered).sum::<u64>()
        ));
    }
    line.trim_end_matches(',').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny xorshift, seeded.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    thread_local! {
        /// What the feed of [`a_flush_goes_to_the_feed_whether_or_not_the_census_keeps_it`] was handed on this
        /// thread.
        static FED: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn fed(start: usize, length: usize) {
        FED.with(|f| f.borrow_mut().push((start, length)));
    }

    /// Without a feed a flush reaches none (the census alone, as before); with one, every flush reaches it, in
    /// order, the census on or not, a length of 0 too (what it names is the feed's to decide).
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_flush_goes_to_the_feed_whether_or_not_the_census_keeps_it() {
        let take = || FED.with(|f| std::mem::take(&mut *f.borrow_mut()));
        if FEED.load(Acquire) == 0 {
            record(0x1000, 64);
            assert!(take().is_empty(), "no feed: nothing handed on");
        }
        feed_to(fed);
        for (start, length) in [(0x7000_0040usize, 0x80usize), (0x1_2345_6789, 1), (64, 0)] {
            record(start, length);
        }
        assert_eq!(take(), [(0x7000_0040, 0x80), (0x1_2345_6789, 1), (64, 0)]);
        // Through the naked handler as the title's code reaches it: the same.
        // SAFETY: called with the Windows x64 convention, as from title code.
        unsafe { handler(0x5000, 0x10) };
        assert_eq!(take(), [(0x5000, 0x10)]);
    }

    /// The lines of a flush, against the plain form: every line that holds a byte of the range.
    #[test]
    fn a_flush_covers_the_lines_its_bytes_lie_in() {
        assert_eq!(lines(0, 0), None);
        assert_eq!(lines(4096, 0), None);
        assert_eq!(lines(0, 1), Some((0, 64)));
        assert_eq!(lines(63, 1), Some((0, 64)));
        assert_eq!(lines(63, 2), Some((0, 128)));
        assert_eq!(lines(64, 64), Some((64, 128)));
        assert_eq!(lines(100, 300), Some((64, 448)));
        assert_eq!(lines(u64::MAX - 3, 100), Some((u64::MAX - 63, u64::MAX)));
        let mut rng = Rng(0x1357_9bdf_0246_8ace);
        for _ in 0..20_000 {
            let (start, length) = (rng.below(4096), 1 + rng.below(1024));
            let held: Vec<u64> = (start..start + length).map(|byte| byte / 64).collect();
            let plain = (held[0] * 64, (held[held.len() - 1] + 1) * 64);
            assert_eq!(lines(start, length), Some(plain), "{start} {length}");
        }
    }

    /// A ring gives back what was pushed, in order, across its end; full, it counts and drops; drained, it
    /// takes more.
    #[test]
    fn a_ring_keeps_flushes_in_order_and_counts_what_does_not_fit() {
        let ring = Ring::new(8);
        let mut out = Vec::new();
        assert_eq!((ring.drain(&mut out), out.len()), (0, 0));
        let mut rng = Rng(0x0bad_cafe_dead_beef);
        let (mut next, mut expected_lost) = (0usize, 0u64);
        for round in 0..5000 {
            let pushes = rng.below(12) as usize;
            let mut kept = Vec::new();
            for i in 0..pushes {
                let fits = i < 8;
                assert_eq!(ring.push(next, next * 3 + 1), fits, "round {round}");
                if fits {
                    kept.push((next, next * 3 + 1));
                } else {
                    expected_lost += 1;
                }
                next += 1;
            }
            out.clear();
            assert_eq!(ring.drain(&mut out), std::mem::take(&mut expected_lost), "round {round}");
            assert_eq!(out, kept, "round {round}");
        }
    }

    /// One thread pushes while another drains: every flush pushed and kept arrives once, in order.
    #[test]
    fn a_ring_is_drained_beside_its_writer() {
        let ring: &'static Ring = Box::leak(Box::new(Ring::new(64)));
        const N: usize = 200_000;
        let writer = std::thread::spawn(move || {
            let mut kept = 0usize;
            for i in 0..N {
                if ring.push(i, !i) {
                    kept += 1;
                }
            }
            kept
        });
        let (mut out, mut lost) = (Vec::new(), 0);
        while !writer.is_finished() {
            lost += ring.drain(&mut out);
        }
        let kept = writer.join().unwrap();
        lost += ring.drain(&mut out);
        assert_eq!(out.len(), kept);
        assert_eq!(out.len() as u64 + lost, N as u64);
        assert!(out.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(out.iter().all(|&(a, b)| b == !a));
    }

    /// A recorder that is not enabled keeps nothing and makes no ring; enabled, each thread's flushes go to a
    /// ring of its own and all are drained; a ring given back goes to the next thread, with what still waited.
    #[test]
    fn the_recorder_keeps_nothing_until_enabled_then_every_threads_flushes() {
        let recorder: &'static Recorder = Box::leak(Box::new(Recorder::new(1024)));
        let mine = Cell::new(None);
        for i in 0..100 {
            recorder.record(&mine, i, 1);
        }
        let mut out = Vec::new();
        assert_eq!((recorder.drain(&mut out), out.len(), recorder.rings()), (0, 0, 0));
        assert!(mine.get().is_none() && !recorder.enabled());
        recorder.enable();
        let threads: Vec<_> = (0..4usize)
            .map(|t| {
                std::thread::spawn(move || {
                    let mine = Cell::new(None);
                    for i in 0..500 {
                        recorder.record(&mine, t << 32 | i, i + 1);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(recorder.drain(&mut out), 0);
        assert_eq!((out.len(), recorder.rings()), (2000, 4));
        for t in 0..4usize {
            let of: Vec<usize> = out.iter().filter(|f| f.0 >> 32 == t).map(|f| f.0 & 0xffff_ffff).collect();
            assert_eq!(of, (0..500).collect::<Vec<_>>());
        }
        assert!(out.iter().all(|&(start, length)| length == (start & 0xffff_ffff) + 1));
        // A thread ends with a flush still in its ring: the ring is given back, taken by the next thread, and
        // both flushes are drained.
        let ring = recorder.claim();
        assert_eq!(recorder.rings(), 5);
        ring.push(7, 8);
        recorder.release(ring);
        let again = recorder.claim();
        assert!(std::ptr::eq(ring, again));
        assert_eq!(recorder.rings(), 5);
        again.push(9, 10);
        out.clear();
        assert_eq!(recorder.drain(&mut out), 0);
        assert_eq!(out, [(7, 8), (9, 10)]);
        // More than a ring holds between two drains: counted lost.
        for i in 0..1030 {
            again.push(i, 1);
        }
        out.clear();
        assert_eq!((recorder.drain(&mut out), out.len()), (6, 1024));
    }

    /// The handler as the title's function reaches it (a call with the Windows convention): off, nothing is
    /// kept and no ring is made; on, the two arguments are kept, in order, by this thread and by others. And it
    /// gives back every register a called function may change as it got it. (The one test of the process's own
    /// recorder: nothing else in these tests enables it.)
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_handler_keeps_its_arguments_and_every_register() {
        type Flush = unsafe extern "win64" fn(usize, usize);
        let flush: Flush = handler;
        let mut out = Vec::new();
        assert!(!enabled());
        for i in 0..100 {
            // SAFETY: the handler reads and writes nothing its arguments name.
            unsafe { flush(0x1000 + i * 64, 64) };
        }
        assert_eq!((drain(&mut out), out.len(), RECORDER.rings()), (0, 0, 0));
        enable();
        assert!(enabled());
        for i in 0..100 {
            // SAFETY: as above.
            unsafe { flush(0x1000 + i * 64, i) };
        }
        let others: Vec<_> = (1..4usize)
            .map(|t| {
                std::thread::spawn(move || {
                    for i in 0..50 {
                        // SAFETY: as above.
                        unsafe { flush(t << 40 | i, 7) };
                    }
                })
            })
            .collect();
        for thread in others {
            thread.join().unwrap();
        }
        assert_eq!(drain(&mut out), 0);
        let mine: Vec<(usize, usize)> = out.iter().copied().filter(|f| f.0 >> 40 == 0).collect();
        assert_eq!(mine, (0..100).map(|i| (0x1000 + i * 64, i)).collect::<Vec<_>>());
        for t in 1..4usize {
            let of: Vec<(usize, usize)> = out.iter().copied().filter(|f| f.0 >> 40 == t).collect();
            assert_eq!(of, (0..50).map(|i| (t << 40 | i, 7)).collect::<Vec<_>>());
        }
        // The ended threads gave their rings back: at most four were ever made.
        assert!(RECORDER.rings() <= 4);
        // Every register a called function may change, the arguments' too, comes back as it went in.
        let gprs: [u64; 7] = [0x1111, 0x7000_0040, 0x80, 0x8888, 0x9999, 0xaaaa, 0xbbbb];
        let (mut rax, mut rcx, mut rdx, mut r8, mut r9, mut r10, mut r11) =
            (gprs[0], gprs[1], gprs[2], gprs[3], gprs[4], gprs[5], gprs[6]);
        let x = [1.5f64, 2.5, 3.5, 4.5, 5.5, 6.5];
        let [mut x0, mut x1, mut x2, mut x3, mut x4, mut x5] = x;
        // SAFETY: a call of the handler as the title makes it: the stack stepped past what this function may
        // keep below it (160 bytes: the red zone and the home space) and still aligned; every register the
        // block names is given and taken back.
        unsafe {
            core::arch::asm!(
                "sub rsp, 0xa0",
                "call {handler}",
                "add rsp, 0xa0",
                handler = sym handler,
                inout("rax") rax, inout("rcx") rcx, inout("rdx") rdx, inout("r8") r8, inout("r9") r9,
                inout("r10") r10, inout("r11") r11,
                inout("xmm0") x0, inout("xmm1") x1, inout("xmm2") x2, inout("xmm3") x3, inout("xmm4") x4,
                inout("xmm5") x5,
            );
        }
        assert_eq!([rax, rcx, rdx, r8, r9, r10, r11], gprs);
        assert_eq!([x0, x1, x2, x3, x4, x5], x);
        out.clear();
        assert_eq!(drain(&mut out), 0);
        assert_eq!(out, [(0x7000_0040, 0x80)]);
    }

    /// The plain form of [`Spans`]: a value a byte.
    fn plain_pieces(bytes: &[Option<u8>], from: u64, to: u64) -> Vec<(u64, u64, u8)> {
        let mut out: Vec<(u64, u64, u8)> = Vec::new();
        for at in from..to.min(bytes.len() as u64) {
            let Some(v) = bytes[at as usize] else { continue };
            match out.last_mut() {
                Some((_, end, value)) if *end == at && *value == v => *end = at + 1,
                _ => out.push((at, at + 1, v)),
            }
        }
        out
    }

    /// Pieces joined where they touch and hold the same (a query may cut a range a neighbour continues).
    fn joined(pieces: Vec<(u64, u64, u8)>) -> Vec<(u64, u64, u8)> {
        let mut out: Vec<(u64, u64, u8)> = Vec::new();
        for (a, b, v) in pieces {
            match out.last_mut() {
                Some((_, end, value)) if *end == a && *value == v => *end = b,
                _ => out.push((a, b, v)),
            }
        }
        out
    }

    /// Puts, takes and queries of seeded ranges give what a value a byte gives, and the ranges held are
    /// always apart, in order, and joined where they touch with one value.
    #[test]
    fn spans_hold_what_a_value_a_byte_holds() {
        let mut rng = Rng(0x6a09_e667_f3bc_c908);
        for round in 0..300 {
            const N: u64 = 256;
            let mut spans = Spans::<u8>::default();
            let mut bytes: Vec<Option<u8>> = vec![None; N as usize];
            for step in 0..200 {
                let (a, len) = (rng.below(N), rng.below(40));
                let b = (a + len).min(N);
                match rng.below(4) {
                    0 => {
                        let taken = spans.take(a, b);
                        assert_eq!(joined(taken), plain_pieces(&bytes, a, b), "round {round} step {step}");
                        bytes[a as usize..b as usize].fill(None);
                    }
                    1 => {
                        let gone = rng.below(3) as u8;
                        let mut taken = spans.take_where(|&v| v == gone);
                        taken.sort_unstable();
                        let all = plain_pieces(&bytes, 0, N);
                        let plain: Vec<_> = all.into_iter().filter(|p| p.2 == gone).collect();
                        assert_eq!(taken, plain, "round {round} step {step}");
                        for byte in bytes.iter_mut().filter(|b| **b == Some(gone)) {
                            *byte = None;
                        }
                    }
                    _ => {
                        let v = rng.below(3) as u8;
                        spans.put(a, b, v);
                        bytes[a as usize..b as usize].fill(Some(v));
                    }
                }
                let all: Vec<_> = spans.all().collect();
                assert_eq!(all, plain_pieces(&bytes, 0, N), "round {round} step {step}");
                assert_eq!(spans.len(), all.len());
                let (c, d) = (rng.below(N), rng.below(N + 8));
                assert_eq!(joined(spans.pieces(c, d)), plain_pieces(&bytes, c, d), "round {round} step {step}");
            }
        }
        let mut spans = Spans::<u8>::default();
        assert!(spans.is_empty());
        spans.put(8, 8, 1);
        spans.put(9, 3, 1);
        assert!(spans.is_empty() && spans.pieces(0, 100).is_empty() && spans.take(5, 5).is_empty());
    }

    /// The census in its plain form: a byte array of who lies where, of the stamp of the last flush over each
    /// byte, of what waits; every count made a byte at a time.
    struct Plain {
        check: bool,
        area: Vec<Area>,
        stamp: Vec<Option<u64>>,
        waiting: Vec<Option<(Area, u32)>>,
        last: HashMap<u64, Vec<u64>>,
        refreshes: u64,
        frame: u32,
        window: Window,
    }

    impl Plain {
        fn new(check: bool, area: Vec<Area>) -> Plain {
            let n = area.len();
            Plain {
                check,
                area,
                stamp: vec![None; n],
                waiting: vec![None; n],
                last: HashMap::new(),
                refreshes: 0,
                frame: 0,
                window: Window::default(),
            }
        }

        fn counts(&mut self, area: Area) -> &mut Counts {
            self.window.areas.entry(area).or_default()
        }

        fn flush(&mut self, start: u64, length: u64) {
            if length == 0 {
                self.window.empty += 1;
                return;
            }
            let first = self.area[start as usize];
            self.counts(first).calls += 1;
            for at in start..start + length {
                let area = self.area[at as usize];
                self.counts(area).bytes += 1;
            }
            if !self.check {
                return;
            }
            for at in start / 64 * 64..(start + length - 1) / 64 * 64 + 64 {
                if let Some((area, _)) = self.waiting[at as usize].take() {
                    self.counts(area).late += 1;
                }
                self.stamp[at as usize] = Some(self.refreshes);
            }
        }

        fn refreshed(&mut self, copy: u64, from: u64, to: u64, changed: &[(u64, u64)]) {
            if !self.check || from >= to {
                return;
            }
            self.refreshes += 1;
            self.window.refreshes += 1;
            let n = self.area.len();
            let last = self.last.entry(copy).or_insert_with(|| vec![0; n]);
            let since: Vec<u64> = last[from as usize..to as usize].to_vec();
            last[from as usize..to as usize].fill(self.refreshes);
            for &(a, b) in changed {
                for at in a..b {
                    let area = self.area[at as usize];
                    let covered = self.stamp[at as usize].is_some_and(|s| s >= since[(at - from) as usize]);
                    let frame = self.frame;
                    let counts = self.counts(area);
                    counts.changed += 1;
                    if covered {
                        counts.covered += 1;
                    } else {
                        counts.uncovered += 1;
                        self.waiting[at as usize] = Some((area, frame));
                    }
                }
            }
        }

        fn first(&mut self, from: u64, to: u64) {
            if !self.check {
                return;
            }
            for at in from..to {
                let area = self.area[at as usize];
                self.counts(area).first += 1;
            }
        }

        fn presented(&mut self) {
            self.frame += 1;
            for at in 0..self.waiting.len() {
                if let Some((area, found)) = self.waiting[at]
                    && self.frame - found >= WAIT_FRAMES
                {
                    self.waiting[at] = None;
                    self.counts(area).never += 1;
                }
            }
        }
    }

    /// `[from, to)` by area, from the plain map: in order, without gaps.
    fn area_pieces(area: &[Area], from: u64, to: u64) -> Vec<(u64, u64, Area)> {
        let mut out: Vec<(u64, u64, Area)> = Vec::new();
        for at in from..to {
            let here = area[at as usize];
            match out.last_mut() {
                Some((_, end, a)) if *a == here => *end = at + 1,
                _ => out.push((at, at + 1, here)),
            }
        }
        out
    }

    /// A window without the areas nothing was counted for (the census makes an entry before it knows).
    fn counted(mut window: Window) -> Window {
        window.areas.retain(|_, c| *c != Counts::default());
        window
    }

    /// Seeded sessions of flushes, refreshes, first takes, presents and window ends over a small address
    /// space cut into areas: the census counts what the plain form counts, a byte at a time, in every window.
    /// `broken`: the control, a census told of a refresh's changes one byte short.
    fn census_against_plain(check: bool, broken: bool) -> Result<(), String> {
        let mut rng = Rng(0xbb67_ae85_84ca_a73b);
        for round in 0..60 {
            // An address space in areas of seeded lengths, some of it in no area.
            const N: u64 = 200_000;
            let mut area: Vec<Area> = Vec::with_capacity(N as usize);
            while (area.len() as u64) < N {
                let who = match rng.below(5) {
                    0 => None,
                    k => Some(0x1000 + k),
                };
                let len = 1 + rng.below(40_000);
                area.extend(std::iter::repeat_n(who, len.min(N - area.len() as u64) as usize));
            }
            let mut census = Census::new(check);
            let mut plain = Plain::new(check, area.clone());
            let mut area_of = |from: u64, to: u64| area_pieces(&area, from, to);
            // Where things happen: a few hot spots, so that flushes and changes meet.
            let spots: Vec<u64> = (0..6).map(|_| rng.below(N - 2048)).collect();
            for step in 0..400 {
                let spot = spots[rng.below(6) as usize];
                match rng.below(10) {
                    0..=3 => {
                        let mut flushes = Vec::new();
                        for _ in 0..1 + rng.below(3) {
                            let (start, length) = (spot + rng.below(512), rng.below(300));
                            flushes.push((start as usize, length as usize));
                            plain.flush(start, length);
                        }
                        let lost = rng.below(2);
                        plain.window.lost += lost;
                        census.flushes(&flushes, lost, &mut area_of);
                    }
                    4..=6 => {
                        // A refresh of one of two copies, over a run around the spot (the runs of one spot
                        // overlap in part), with a few changed ranges in it.
                        let copy = rng.below(2);
                        let from = spot + rng.below(700);
                        let to = (from + 1 + rng.below(1500)).min(N);
                        let mut changed = Vec::new();
                        let mut at = from;
                        loop {
                            let a = at + rng.below(200);
                            let b = a + 1 + rng.below(200);
                            if b > to {
                                break;
                            }
                            changed.push((a, b));
                            at = b + 1;
                        }
                        plain.refreshed(copy, from, to, &changed);
                        if broken && let Some(last) = changed.last_mut() {
                            last.1 -= 1;
                        }
                        census.refreshed(copy, from, to, &changed, &mut area_of);
                    }
                    7 => {
                        let to = (spot + rng.below(3000)).min(N);
                        plain.first(spot, to);
                        census.first(spot, to, &mut area_of);
                    }
                    8 => {
                        plain.presented();
                        census.presented();
                    }
                    _ => {
                        let (got, want) = (counted(census.take()), counted(std::mem::take(&mut plain.window)));
                        if got != want {
                            return Err(format!("round {round} step {step}: {got:?} is not {want:?}"));
                        }
                    }
                }
            }
            let (got, want) = (counted(census.take()), counted(std::mem::take(&mut plain.window)));
            if got != want {
                return Err(format!("round {round}, the end: {got:?} is not {want:?}"));
            }
        }
        Ok(())
    }

    #[test]
    fn the_census_counts_what_a_byte_at_a_time_counts() {
        assert_eq!(census_against_plain(true, false), Ok(()));
        assert_eq!(census_against_plain(false, false), Ok(()));
    }

    /// The negative control: a census told one changed byte less fails the test above.
    #[test]
    fn a_census_told_a_byte_less_fails_the_test() {
        assert!(census_against_plain(true, true).is_err());
    }

    /// The cases by hand: the question the census is for.
    #[test]
    fn covered_uncovered_late_and_never_by_hand() {
        let key = Some(0x58ad_c691_2321_028e);
        let mut area_of = |from: u64, to: u64| vec![(from, to, if from >= 0x10_0000 { key } else { None })];
        let at = 0x10_0000u64;
        let mut census = Census::new(true);
        // The title fills 200 bytes and flushes exactly them; the refresh finds them changed: all covered,
        // the bytes beside them in the same lines too.
        census.flushes(&[((at + 100) as usize, 200)], 0, &mut area_of);
        census.refreshed(1, at, at + 4096, &[(at + 64, at + 320)], &mut area_of);
        let window = census.take();
        assert_eq!(
            window.areas[&key],
            Counts { calls: 1, bytes: 200, changed: 256, covered: 256, ..Counts::default() }
        );
        assert_eq!(window.refreshes, 1);
        // The same bytes change again with no new flush: the old flush is from before that copy's last
        // refresh, so none of it is covered. Another copy, refreshed for the first time, has no refresh
        // before: any flush counts.
        census.refreshed(1, at, at + 4096, &[(at + 100, at + 300)], &mut area_of);
        census.refreshed(2, at, at + 4096, &[(at + 100, at + 300)], &mut area_of);
        let window = census.take();
        assert_eq!(window.areas[&key], Counts { changed: 400, covered: 200, uncovered: 200, ..Counts::default() });
        // The flush arrives after the refresh (the refresh ran between the write and the flush): late, each
        // byte once. A part it does not cover is never flushed, two presents on.
        census.flushes(&[((at + 100) as usize, 150)], 0, &mut area_of);
        census.presented();
        assert_eq!(census.take().areas[&key], Counts { calls: 1, bytes: 150, late: 156, ..Counts::default() });
        census.presented();
        assert_eq!(census.take().areas[&key], Counts { never: 44, ..Counts::default() });
        // A refresh of other bytes of the same copy does not make a flush old: bytes this copy takes for
        // the first time, flushed before its refreshes of their neighbours, are covered.
        census.flushes(&[((at + 20_000) as usize, 64)], 0, &mut area_of);
        census.refreshed(1, at + 12_288, at + 16_384, &[], &mut area_of);
        census.refreshed(1, at + 16_384, at + 20_480, &[(at + 20_000, at + 20_064)], &mut area_of);
        // Taken again with no flush since: not covered. And forgotten with its copy: any flush counts again.
        census.refreshed(1, at + 16_384, at + 20_480, &[(at + 20_000, at + 20_064)], &mut area_of);
        census.dropped(1);
        census.refreshed(1, at + 16_384, at + 20_480, &[(at + 20_000, at + 20_064)], &mut area_of);
        assert_eq!(
            census.take().areas[&key],
            Counts { calls: 1, bytes: 64, changed: 192, covered: 128, uncovered: 64, ..Counts::default() }
        );
        census.presented();
        census.presented();
        census.take();
        // A changed range half flushed since: half covered. A flush of no bytes covers nothing, and bytes in
        // no area are counted for none.
        census.flushes(&[((at + 8192) as usize, 64), (0x9000, 0), (0x9000, 10)], 3, &mut area_of);
        census.refreshed(1, at + 8192, at + 8192 + 128, &[(at + 8192, at + 8192 + 128)], &mut area_of);
        census.first(at + 16384, at + 16384 + 4096, &mut area_of);
        let window = census.take();
        assert_eq!(
            window.areas[&key],
            Counts { calls: 1, bytes: 64, changed: 128, covered: 64, uncovered: 64, first: 4096, ..Counts::default() }
        );
        assert_eq!(window.areas[&None], Counts { calls: 1, bytes: 10, ..Counts::default() });
        assert_eq!((window.empty, window.lost), (1, 3));
        // Without check mode refreshes count nothing, and flushes only their calls and bytes.
        let mut census = Census::new(false);
        census.flushes(&[((at + 100) as usize, 200)], 0, &mut area_of);
        census.refreshed(1, at, at + 4096, &[(at, at + 4096)], &mut area_of);
        census.first(at, at + 4096, &mut area_of);
        census.presented();
        let window = census.take();
        assert_eq!(window.areas[&key], Counts { calls: 1, bytes: 200, ..Counts::default() });
        assert_eq!(window.refreshes, 0);
    }

    /// The lines as the log has them and `scripts/bench/frames.py` reads them.
    #[test]
    fn the_lines() {
        let mut window = Window::default();
        assert_eq!(
            calls_line(&window, 10.0, false),
            "the title's flushes, a frame (VICTORY_FLUSH_HOOK): 0.0 calls of 0 bytes, 0.0 of no bytes, 0 lost in \
             the window (a thread's buffer full); areas not known (the memory hooks do not record: a diagnostics \
             build with VICTORY_FLUSH_CHECK=1, or a --mem session)"
        );
        assert_eq!(
            check_line(&window),
            "bytes refreshes found changed against the title's flushes, this window (VICTORY_FLUSH_CHECK): 0 \
             refreshes compared, changed 0, flushed since the copy's refresh before 0, not 0 (flushed within 2 \
             frames after 0, never 0), first takes 0; by area (changed, flushed, not, late, never, first takes): \
             none"
        );
        window.areas.insert(
            Some(0x58ad_c691_2321_028e),
            Counts { calls: 12_000, bytes: 3_000_000, changed: 900, covered: 900, ..Counts::default() },
        );
        window.areas.insert(
            Some(0x645a_ab10_8518_de72),
            Counts { calls: 10, bytes: 640, changed: 5000, covered: 100, uncovered: 4900, late: 40, never: 4000, first: 65536 },
        );
        window.areas.insert(None, Counts { calls: 5, bytes: 50, changed: 7, uncovered: 7, ..Counts::default() });
        window.empty = 20;
        window.lost = 3;
        window.refreshes = 77;
        window.forgot = 1;
        assert_eq!(
            calls_line(&window, 10.0, true),
            "the title's flushes, a frame (VICTORY_FLUSH_HOOK): 1201.5 calls of 300069 bytes, 2.0 of no bytes, 3 \
             lost in the window (a thread's buffer full); in no known area 0.5 calls of 5 bytes; by area (calls, \
             bytes): 58adc6912321028e 1200.0 300000, 645aab108518de72 1.0 64"
        );
        assert_eq!(
            check_line(&window),
            "bytes refreshes found changed against the title's flushes, this window (VICTORY_FLUSH_CHECK): 77 \
             refreshes compared, changed 5907, flushed since the copy's refresh before 1000, not 4907 (flushed \
             within 2 frames after 40, never 4000), first takes 65536; NOT COMPLETE: 3 flushes lost, the flushes \
             kept forgotten 1 times (what they covered reads as not flushed); by area (changed, flushed, not, \
             late, never, first takes): 645aab108518de72 5000 100 4900 40 4000 65536, no known area 7 0 7 0 0 0, \
             58adc6912321028e 900 900 0 0 0 0"
        );
        // More areas than a line names: the rest added up.
        let mut window = Window::default();
        for key in 0..LINE_AREAS as u64 + 3 {
            window.areas.insert(
                Some(key + 1),
                Counts { calls: 1, bytes: 100 * (key + 1), changed: 10, uncovered: key, ..Counts::default() },
            );
        }
        assert!(calls_line(&window, 1.0, true).ends_with(" 0000000000000004 1.0 400, and 3 more areas with 600 bytes"));
        assert!(check_line(&window).ends_with(" 0000000000000004 10 0 3 0 0 0, and 3 more areas with 30 bytes changed, 3 not flushed"));
    }
}
