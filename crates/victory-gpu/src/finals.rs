//! Final ranges of title memory (adapted from the larp project's `finals.rs`, GPL-3.0, as this program is): bytes
//! the title said, through one of its own calls, it will not write until a later call of its own says otherwise.
//! A host copy takes them once per generation and from then on neither asks the write watch or the guards about
//! them nor copies them again.
//!
//! Each class has its own title events (the loader's detours, victory-loader `finals`; what they say is read in
//! `crate::wcheap` and `crate::bufobj`); the mechanism is this one:
//!
//! - [`Class::WcHeap`] (`VICTORY_FINALS=1`): a buffer of the title's write-combined heap, from the close of a write
//!   lock (or its creation with initial data) to the next write lock, its release, or a fresh allocation over it.
//! - [`Class::Object`] (`VICTORY_BUFOBJ=1`): a buffer object of the write-combined or the coherent heap that the
//!   CPU writes and the GPU only reads, from its creation and from each close of a write lock on it to the next
//!   write lock; for good once it leaves its class (`crate::bufobj`).
//! - [`Class::Taken`] (`VICTORY_TAKEN_RINGS=1`): a buffer of the write-combined heap the GPU owns from its creation
//!   to its release (`crate::wcheap`). Its own registry: its host copy is the card's only (nothing snapshotted,
//!   compared or put back), so only that copy takes these ranges, once at its creation's generation and again at
//!   each close of a write lock on it; a write lock's opening does not end them, nor does a write of ours.
//! - [`Class::Streamed`] (`VICTORY_TEXTURES=1`, build plan part A3): a streamed resource's physical chunk, from its
//!   placement to its release (`crate::streamed`).
//!
//! A final range has a generation no other range has had. A new event over a final range replaces it; the class's
//! own ends end it. A host copy (`crate::shadow::Shadow`, its [`Held`]) takes the bytes of a final range from title
//! memory once per generation and from then on passes over them, nothing asked ([`update`], [`nothing_new`]).
//! Outside final ranges, and for a range that stopped being final, everything is as before.
//!
//! **The one copy.** In larp it copies the range whole. Here a generation's first refresh in a copy goes as every
//! refresh went (`crate::shadow::Shadow`'s refresh: the write watch or the guards asked once, what was written
//! since copied), and the copy holds the generation from then on. Two reasons. Copies of ours keep on the card what
//! title memory lacks: what shaders write in big write-combined copies (`VICTORY_WC_NO_BACK`, a default), in copies
//! the processor maps on the card, and what shaders store by address in the windows kept for them; a whole copy at
//! each generation would put title memory's older bytes over it, where a refresh as before takes only what the
//! title wrote. And the copy's books of what it took stay right, so a range that stops being final (a write lock
//! opened, the A/B turning its class off) is brought up as before from its next refresh on, not taken again whole.
//! A taken buffer's copy (the card's only, nothing asked ever) takes its range whole, as larp's.
//!
//! **The layer's own writes.** The title's statements are about its CPU. The layer writes title memory too (what
//! shaders wrote put back, a title copy carried out in title memory, a file read the kernel makes): a final range
//! such a write touches stops being final before the write ([`written`], from `crate::watch`), and the write watch
//! and the guards cover it as before.
//!
//! **Off** (no switch, no `VICTORY_LARP=1`): the loader places no hook, no range is ever made final, and the host
//! copies go as before ([`any`] is one relaxed load). `VICTORY_FINALS` and `VICTORY_BUFOBJ` can be turned on and
//! off while the title runs (`VICTORY_AB`): the ranges are kept whatever the turn, and a host copy passes over a
//! range of a class only while that class is on; a range of a class turned off is brought up to date as before.
//!
//! Diagnostics builds, with `VICTORY_FINALS_CHECK=1`, check the title's statement ([`check`]): each final range's
//! title bytes are hashed at its first copy, and again once a frame when a copy passes over it and when a write lock
//! of the title's opens over it; a difference is said once per range.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

/// The classes of final ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Class {
    /// A buffer of the write-combined heap (`crate::wcheap`, `VICTORY_FINALS`).
    WcHeap = 0,
    /// A buffer object the CPU writes and the GPU reads (`crate::bufobj`, `VICTORY_BUFOBJ`).
    Object = 1,
    /// A buffer the GPU owns (`crate::wcheap`, `VICTORY_TAKEN_RINGS`).
    Taken = 2,
    /// A streamed resource's physical chunk (`crate::streamed`, `VICTORY_TEXTURES`, build plan part A3).
    Streamed = 3,
}

pub(crate) const CLASSES: usize = 4;
const ALL: [Class; CLASSES] = [Class::WcHeap, Class::Object, Class::Taken, Class::Streamed];

/// Why final ranges stopped being final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Ended {
    /// An event of the title's over them made another range final there.
    Replaced = 0,
    /// A write lock of the title's opened over them.
    LockOpened = 1,
    /// The buffer's memory went back to the heap.
    Released = 2,
    /// A buffer's fresh allocation over them.
    Allocated = 3,
    /// A write of ours (a title copy carried out in title memory) or of the kernel (a file read).
    Written = 4,
    /// What shaders wrote put back into title memory.
    CopiedBack = 5,
    /// The buffer object left its class (`crate::bufobj::Leave`).
    Left = 6,
    /// The creation that made it failed.
    Failed = 7,
}

const ENDS: usize = 8;
const END_WORDS: [&str; ENDS] = [
    "replaced",
    "a write lock",
    "released",
    "allocated over",
    "a write of ours",
    "a copy-back",
    "left the class",
    "a failed creation",
];

/// A final range: title addresses `[start, end)`.
pub(crate) struct Final {
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// No other range has had it.
    pub(crate) generation: u64,
    pub(crate) class: Class,
    /// Where the class's title calls name it: the buffer's memory (its allocation, which a release names).
    pub(crate) origin: usize,
    /// Which title event made it final (said by the check).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) how: &'static str,
    #[cfg(feature = "diagnostics")]
    check: check::State,
}

/// Final ranges by start; they never overlap. One for the classes every host copy takes ([`SHARED`]: the
/// write-combined heap's and the buffer objects'), one for the buffers the GPU owns ([`TAKEN`]).
pub(crate) struct Registry {
    map: RwLock<BTreeMap<usize, Arc<Final>>>,
    /// The lowest start and highest end any range had (never narrowed): most ranges asked about lie outside, and
    /// are answered without a lock.
    span: [AtomicUsize; 2],
}

static SHARED: Registry = Registry::new();
static TAKEN: Registry = Registry::new();
/// Whether any range was ever made final or taken: the host copies' way out while the switches are off.
static ANY: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Whether any range was ever made final or taken (one relaxed load).
#[inline]
pub(crate) fn any() -> bool {
    ANY.load(Relaxed)
}

/// The ranges of `map` sharing a byte with `[from, to)`, in address order.
fn overlapping(map: &BTreeMap<usize, Arc<Final>>, from: usize, to: usize) -> Vec<Arc<Final>> {
    // Ranges do not overlap, so their ends rise with their starts.
    let mut v: Vec<Arc<Final>> =
        map.range(..to).rev().take_while(|(_, f)| f.end > from).map(|(_, f)| f.clone()).collect();
    v.reverse();
    v
}

impl Registry {
    pub(crate) const fn new() -> Registry {
        Registry { map: RwLock::new(BTreeMap::new()), span: [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)] }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<usize, Arc<Final>>> {
        self.map.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<usize, Arc<Final>>> {
        self.map.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether `[from, to)` may share a byte with a range. No lock.
    #[inline]
    fn touches(&self, from: usize, to: usize) -> bool {
        from < to && from < self.span[1].load(Relaxed) && to > self.span[0].load(Relaxed)
    }

    /// The ranges sharing a byte with `[from, to)`, in address order.
    fn meeting(&self, from: usize, to: usize) -> Vec<Arc<Final>> {
        if !self.touches(from, to) {
            return Vec::new();
        }
        overlapping(&self.read(), from, to)
    }

    /// `[start, end)` is final from now on, of `class`, with a new generation, in place of any range it overlaps
    /// (counted as replaced). Returns the generation.
    fn make(&self, class: Class, start: usize, end: usize, origin: usize, how: &'static str) -> u64 {
        let generation = GENERATION.fetch_add(1, Relaxed);
        let f = Arc::new(Final {
            start,
            end,
            generation,
            class,
            origin,
            how,
            #[cfg(feature = "diagnostics")]
            check: check::State::made(),
        });
        {
            let mut map = self.write();
            let gone = overlapping(&map, start, end);
            for g in &gone {
                map.remove(&g.start);
            }
            gone_for(&gone, Ended::Replaced);
            map.insert(start, f);
        }
        counts::made(class, end - start);
        self.span[0].fetch_min(start, Relaxed);
        self.span[1].fetch_max(end, Relaxed);
        ANY.store(true, Relaxed);
        generation
    }

    /// Ends the ranges sharing a byte with `[from, to)` (of the classes `which` says), counted under `why`. Returns
    /// how many.
    fn end_where(&self, from: usize, to: usize, why: Ended, which: impl Fn(&Final) -> bool) -> usize {
        if !self.touches(from, to) {
            return 0;
        }
        let over: Vec<Arc<Final>> = overlapping(&self.read(), from, to).into_iter().filter(|f| which(f)).collect();
        if over.is_empty() {
            return 0;
        }
        // A lock of the title's is open and its pointer not yet back with the title: the last moment the range's
        // bytes are as its event left them.
        #[cfg(feature = "diagnostics")]
        if why == Ended::LockOpened {
            for f in &over {
                check::again(self, f, "the next lock");
            }
        }
        let gone: Vec<Arc<Final>> = {
            let mut map = self.write();
            let mut gone = Vec::with_capacity(over.len());
            for f in &over {
                // (Only the generation found: one made since is another event's.)
                if map.get(&f.start).is_some_and(|g| g.generation == f.generation) {
                    gone.extend(map.remove(&f.start));
                }
            }
            gone
        };
        gone_for(&gone, why);
        gone.len()
    }

    /// Ends the ranges of `class` whose origin is `origin`, from `origin` on in address order (a buffer's: they lie
    /// in its allocation, which starts at its origin and holds no other buffer's). Returns how many.
    fn end_origin(&self, class: Class, origin: usize, why: Ended) -> usize {
        if !self.touches(origin, usize::MAX) {
            return 0;
        }
        let mine = |map: &BTreeMap<usize, Arc<Final>>| -> Vec<usize> {
            map.range(origin..).take_while(|(_, f)| f.class == class && f.origin == origin).map(|(&s, _)| s).collect()
        };
        if mine(&self.read()).is_empty() {
            return 0;
        }
        let gone: Vec<Arc<Final>> = {
            let mut map = self.write();
            let starts = mine(&map);
            starts.iter().filter_map(|s| map.remove(s)).collect()
        };
        gone_for(&gone, why);
        gone.len()
    }

    /// The range starting at `start`, if any.
    fn at(&self, start: usize) -> Option<Arc<Final>> {
        if !self.touches(start, start.saturating_add(1)) {
            return None;
        }
        self.read().get(&start).cloned()
    }

    /// The ranges now, and their bytes, by class.
    fn now(&self) -> [(u64, u64); CLASSES] {
        let mut out = [(0u64, 0u64); CLASSES];
        for f in self.read().values() {
            let c = &mut out[f.class as usize];
            c.0 += 1;
            c.1 += (f.end - f.start) as u64;
        }
        out
    }
}

/// `gone` stopped being final for `why` (counted).
fn gone_for(gone: &[Arc<Final>], why: Ended) {
    for f in gone {
        counts::add(f.class, counts::ENDED + why as usize, 1);
    }
}

/// Whether a host copy passes over the ranges of `class` now: the write-combined heap's while `VICTORY_FINALS` is
/// on, the buffer objects' while `VICTORY_BUFOBJ` is (both turned by `VICTORY_AB`), the taken ones always (their
/// copies are the card's only, which nothing turns).
pub(crate) fn class_now(class: Class) -> bool {
    #[cfg(test)]
    if let Some(on) = CLASSES_IN_TEST.get() {
        return on;
    }
    match class {
        Class::WcHeap => crate::larp_part!("VICTORY_FINALS"),
        Class::Object => crate::larp_part!("VICTORY_BUFOBJ"),
        Class::Taken => true,
        Class::Streamed => crate::streamed::on(),
    }
}

#[cfg(test)]
thread_local! {
    /// [`class_now`] on (or off) for every class, for this thread's copies, whatever the switches say (a test run
    /// under `VICTORY_ARCH=new` turns them on); `None`: as the switches say.
    static CLASSES_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `[start, end)` is final from now on, of `class` (not [`Class::Taken`]: [`take`]), with a new generation, in
/// place of any final range it overlaps. `origin`: the buffer's memory; `how`: the title event. Returns the
/// generation.
pub(crate) fn make(class: Class, start: usize, end: usize, origin: usize, how: &'static str) -> u64 {
    debug_assert!(class != Class::Taken);
    if start >= end {
        return 0;
    }
    SHARED.make(class, start, end, origin, how)
}

/// Ends the final ranges sharing a byte with `[from, to)` (not the taken ones), counted under `why`.
pub(crate) fn end(from: usize, to: usize, why: Ended) {
    SHARED.end_where(from, to, why, |_| true);
}

/// Ends the final ranges of `class` whose origin is `origin` (a buffer's, by its memory).
pub(crate) fn end_origin(class: Class, origin: usize, why: Ended) {
    SHARED.end_origin(class, origin, why);
}

/// A write of ours or of the kernel's into title memory `[at, at + len)` is about to be made (`crate::watch`:
/// `writing`, `kernel_writing`, `title_memory_written`); `copy_back`: it puts what shaders wrote back
/// (`crate::watch::landing`, `landed_beside`), and the buffer objects there leave their class (`crate::bufobj`).
/// What is final there stops being so: the write watch and the guards see the write, as everywhere else. A taken
/// buffer keeps its range (its host copy is the card's only; larp's rule): such a write is counted.
pub(crate) fn written(at: usize, len: usize, copy_back: bool) {
    if len == 0 || !any() {
        return;
    }
    let to = at.saturating_add(len);
    if copy_back {
        crate::bufobj::layer_wrote(at, len);
    }
    SHARED.end_where(at, to, if copy_back { Ended::CopiedBack } else { Ended::Written }, |_| true);
    if !TAKEN.meeting(at, to).is_empty() {
        counts::ever_add(counts::EVER_TAKEN_WRITES);
    }
}

// ----- Taken buffers -----

/// The buffer at `[start, start + len)` is the GPU's from now on, with a first generation: its host copy takes title
/// memory once at its first use. False, and nothing changes, if any of it is taken already.
pub(crate) fn take(start: usize, len: usize) -> bool {
    let Some(end) = start.checked_add(len).filter(|_| len > 0) else { return false };
    if !TAKEN.meeting(start, end).is_empty() {
        return false;
    }
    TAKEN.make(Class::Taken, start, end, start, "a creation");
    true
}

/// The taken buffer at `start` is no longer the GPU's (its release, or a creation that failed). False if none was
/// taken there.
pub(crate) fn untake(start: usize, why: Ended) -> bool {
    TAKEN.end_origin(Class::Taken, start, why) > 0
}

/// A write lock on the taken buffer at `start` closed: its whole range goes up again at the next refresh of its
/// copy (a new generation). False if none is taken there.
pub(crate) fn taken_written(start: usize) -> bool {
    let Some(f) = TAKEN.at(start) else { return false };
    TAKEN.make(Class::Taken, f.start, f.end, f.origin, "a write lock's close");
    true
}

/// Whether `[start, start + len)` is exactly a taken buffer: the host copy the layer makes for that buffer's
/// resource is the card's only (`crate::shadow::Shadow`).
pub(crate) fn taken_exact(start: usize, len: usize) -> bool {
    any() && TAKEN.at(start).is_some_and(|f| f.end - f.start == len)
}

/// Whether all of `[at, at + len)` lies in one taken buffer.
pub(crate) fn in_taken(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    matches!(TAKEN.meeting(at, end).as_slice(), [f] if f.start <= at && end <= f.end)
}

/// The starts of the taken buffers sharing a byte with `[at, at + len)`.
pub(crate) fn taken_meeting(at: usize, len: usize) -> Vec<usize> {
    TAKEN.meeting(at, at.saturating_add(len.max(1))).iter().map(|f| f.start).collect()
}

/// Whether all of `[at, at + len)` lies in one buffer object's final range (while its class is on) or in one taken
/// buffer: bytes a title event made final, which the copy sends of the build plan's part A2 (`crate::host`'s `upq`)
/// may send straight into the card buffer. One relaxed load while no range was ever made.
pub(crate) fn event_final(at: usize, len: usize) -> bool {
    if !any() {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    let inside = |r: &Registry, class: Class| {
        matches!(r.meeting(at, end).as_slice(), [f] if f.class == class && f.start <= at && end <= f.end)
    };
    (class_now(Class::Object) && inside(&SHARED, Class::Object)) || inside(&TAKEN, Class::Taken)
}

/// For tests of the classes: the generation of the final range (not a taken one) starting at `start`, if any.
#[cfg(test)]
pub(crate) fn shared_generation_at(start: usize) -> Option<u64> {
    SHARED.at(start).map(|f| f.generation)
}

/// For tests of the classes: the generation of the taken range starting at `start`, if any.
#[cfg(test)]
pub(crate) fn taken_generation_at(start: usize) -> Option<u64> {
    TAKEN.at(start).map(|f| f.generation)
}

// ----- What a host copy holds -----

/// What a host copy holds of final ranges: per range (by start), its generation and the parts of it copied at that
/// generation, in order and apart.
#[derive(Default)]
pub(crate) struct Held(Mutex<BTreeMap<usize, (u64, Vec<(usize, usize)>)>>);

impl Held {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, (u64, Vec<(usize, usize)>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `[a, b)` of `f` is in the copy now, at `f`'s generation.
    fn mark(&self, f: &Final, a: usize, b: usize) {
        let mut held = self.lock();
        let entry = held.entry(f.start).or_insert_with(|| (f.generation, Vec::new()));
        if entry.0 != f.generation {
            // Another generation took the entry meanwhile: what was copied here is not its bytes.
            return;
        }
        let parts = &mut entry.1;
        parts.push((a, b));
        parts.sort_unstable();
        let mut joined: Vec<(usize, usize)> = Vec::with_capacity(parts.len());
        for &(x, y) in parts.iter() {
            match joined.last_mut() {
                Some(last) if x <= last.1 => last.1 = last.1.max(y),
                _ => joined.push((x, y)),
            }
        }
        *parts = joined;
    }
}

/// `[a, b)` without `parts` (in order, apart).
fn missing(parts: &[(usize, usize)], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = a;
    for &(x, y) in parts {
        if y <= at {
            continue;
        }
        if x >= b {
            break;
        }
        if x > at {
            out.push((at, x));
        }
        at = at.max(y);
        if at >= b {
            break;
        }
    }
    if at < b {
        out.push((at, b));
    }
    out
}

/// `[from, to)` without the ranges of `skip` (any order), in order.
fn outside(from: usize, to: usize, skip: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut skip = skip.to_vec();
    skip.sort_unstable();
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in skip {
        if b <= at {
            continue;
        }
        if a >= to {
            break;
        }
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

/// The final ranges of `registry` a host copy takes in `[from, to)`: those of the classes `on` says, in order.
fn takes(registry: &Registry, from: usize, to: usize, on: &dyn Fn(Class) -> bool) -> Vec<Arc<Final>> {
    let mut finals = registry.meeting(from, to);
    finals.retain(|f| on(f.class));
    finals
}

/// Brings `[from, to)` of a host copy up to date as far as the final ranges of `registry` (of the classes `on`
/// says) go: the parts of them the copy does not hold at their current generation are copied with `copy` (from
/// title memory into the copy, returning the bytes it counts) and noted in `held`; the parts it holds are left
/// alone, nothing asked. Returns the parts outside those ranges, in order, for the caller to bring up to date as
/// before, and what `copy` returned in all. `None` if no such range meets `[from, to)`: nothing was done.
fn refresh(
    registry: &Registry,
    held: &Held,
    from: usize,
    to: usize,
    on: &dyn Fn(Class) -> bool,
    copy: &mut dyn FnMut(usize, usize) -> usize,
) -> Option<(Vec<(usize, usize)>, usize)> {
    let finals = takes(registry, from, to, on);
    if finals.is_empty() {
        return None;
    }
    let mut plain = Vec::new();
    let mut upload: Vec<(usize, usize, &Arc<Final>)> = Vec::new();
    #[cfg(feature = "diagnostics")]
    let mut passed: Vec<&Arc<Final>> = Vec::new();
    {
        let mut h = held.lock();
        // Entries of ranges no longer final, inside what is asked: gone.
        h.retain(|&start, (generation, _)| {
            !(from <= start && start < to) || finals.iter().any(|f| f.start == start && f.generation == *generation)
        });
        let mut at = from;
        for f in &finals {
            let (a, b) = (f.start.max(from), f.end.min(to));
            if at < a {
                plain.push((at, a));
            }
            let entry = h.entry(f.start).or_insert_with(|| (f.generation, Vec::new()));
            if entry.0 != f.generation {
                *entry = (f.generation, Vec::new());
            }
            let wanted = missing(&entry.1, a, b);
            let taking: usize = wanted.iter().map(|r| r.1 - r.0).sum();
            if taking < b - a {
                counts::add(f.class, counts::SKIPS, 1);
                counts::add(f.class, counts::SKIP_BYTES, (b - a - taking) as u64);
                #[cfg(feature = "diagnostics")]
                passed.push(f);
            }
            upload.extend(wanted.into_iter().map(|(x, y)| (x, y, f)));
            at = b;
        }
        if at < to {
            plain.push((at, to));
        }
    }
    let mut copied = 0;
    for &(a, b, f) in &upload {
        copied += copy(a, b);
        held.mark(f, a, b);
        counts::add(f.class, counts::UPLOADS, 1);
        counts::add(f.class, counts::UPLOAD_BYTES, (b - a) as u64);
        #[cfg(feature = "diagnostics")]
        check::taken(f);
    }
    #[cfg(feature = "diagnostics")]
    for f in passed {
        check::passed(registry, f);
    }
    Some((plain, copied))
}

/// [`update`] with `registry` for the shared classes and `taken_registry` for a taken copy, and `on` for which
/// classes count.
#[allow(clippy::too_many_arguments)]
fn update_in(
    registry: &Registry,
    taken_registry: &Registry,
    held: &Held,
    taken: bool,
    from: usize,
    to: usize,
    busy: &[(usize, usize)],
    on: &dyn Fn(Class) -> bool,
    copy: &mut dyn FnMut(usize, usize) -> usize,
    plain: &mut dyn FnMut(usize, usize) -> usize,
) -> Option<usize> {
    if taken {
        // A taken buffer's copy: its range once per generation, and nothing else ever (nothing asked).
        return Some(refresh(taken_registry, held, from, to, &|_| true, copy).map_or(0, |r| r.1));
    }
    let _ = copy;
    let gaps = outside(from, to, busy);
    let mut any = false;
    let mut bytes = 0;
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    for &(a, b) in &gaps {
        // A generation's one copy goes as a refresh always went (`plain`): see the file.
        match refresh(registry, held, a, b, on, plain) {
            Some((rest, copied)) => {
                any = true;
                bytes += copied;
                pieces.extend(rest);
            }
            None => pieces.push((a, b)),
        }
    }
    if !any {
        return None;
    }
    Some(bytes + pieces.into_iter().map(|(a, b)| plain(a, b)).sum::<usize>())
}

/// `crate::shadow::Shadow::update` of `[from, to)` (inside the copy; `busy`: the ranges shaders of submissions not
/// yet copied back may be writing) where final ranges lie: a taken buffer's copy (`taken`) takes its range whole with
/// `copy` once per generation and nothing else; any other copy brings each gap between `busy` up to date with
/// `plain`, as before, except the parts of final ranges (of the classes on now) it holds at their generation, which
/// it passes over: a generation's one copy is `plain` too. `None` (nothing done) if no final range of a class on now
/// meets a gap: the caller goes on as before.
pub(crate) fn update(
    held: &Held,
    taken: bool,
    from: usize,
    to: usize,
    busy: &[(usize, usize)],
    mut copy: impl FnMut(usize, usize) -> usize,
    mut plain: impl FnMut(usize, usize) -> usize,
) -> Option<usize> {
    update_in(&SHARED, &TAKEN, held, taken, from, to, busy, &class_now, &mut copy, &mut plain)
}

/// [`nothing_new`] with the registries and `on` given.
#[allow(clippy::too_many_arguments)]
fn nothing_new_in(
    registry: &Registry,
    taken_registry: &Registry,
    held: &Held,
    taken: bool,
    from: usize,
    to: usize,
    on: &dyn Fn(Class) -> bool,
    plain_same: &mut dyn FnMut(usize, usize) -> bool,
) -> Option<bool> {
    let finals = if taken { takes(taken_registry, from, to, &|_| true) } else { takes(registry, from, to, on) };
    if finals.is_empty() {
        // A taken buffer's copy is never brought up but by its range.
        return taken.then_some(true);
    }
    let mut plain = Vec::new();
    {
        let h = held.lock();
        let mut at = from;
        for f in &finals {
            let (a, b) = (f.start.max(from), f.end.min(to));
            if at < a {
                plain.push((at, a));
            }
            let holds = h.get(&f.start).is_some_and(|(g, parts)| *g == f.generation && missing(parts, a, b).is_empty());
            if !holds {
                return Some(false);
            }
            at = b;
        }
        if at < to {
            plain.push((at, to));
        }
    }
    if !taken && !plain.iter().all(|&(a, b)| plain_same(a, b)) {
        return Some(false);
    }
    for f in &finals {
        counts::add(f.class, counts::WHOLE, 1);
        counts::add(f.class, counts::WHOLE_BYTES, (f.end.min(to) - f.start.max(from)) as u64);
        #[cfg(feature = "diagnostics")]
        check::passed(if taken { taken_registry } else { registry }, f);
    }
    Some(true)
}

/// `crate::shadow::Shadow::nothing_new` of `[from, to)` (inside the copy) where final ranges lie: `Some(true)` if the
/// copy holds every final range there (of the classes on now) at its generation and `plain_same` says the rest is
/// as it was (it is asked of the parts outside them); `Some(false)` if a refresh would copy something; `None` if no
/// final range meets it (the caller answers as before). A taken buffer's copy (`taken`) asks nothing else.
pub(crate) fn nothing_new(
    held: &Held,
    taken: bool,
    from: usize,
    to: usize,
    mut plain_same: impl FnMut(usize, usize) -> bool,
) -> Option<bool> {
    nothing_new_in(&SHARED, &TAKEN, held, taken, from, to, &class_now, &mut plain_same)
}

// ----- Counts and the line -----

/// The counts per class, since the last line.
pub(crate) mod counts {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::{CLASSES, Class, ENDS};

    /// Ranges made final (a taken buffer's: each generation), and their bytes.
    pub(crate) const MADE: usize = 0;
    pub(crate) const MADE_BYTES: usize = 1;
    /// By `Ended` (`ENDS`).
    pub(crate) const ENDED: usize = 2;
    /// Pieces brought up once (a generation's first refresh in a copy) and their bytes.
    pub(crate) const UPLOADS: usize = ENDED + ENDS;
    pub(crate) const UPLOAD_BYTES: usize = UPLOADS + 1;
    /// Pieces of refreshes passed over because the copy holds them, and their bytes: not asked, not copied.
    pub(crate) const SKIPS: usize = UPLOAD_BYTES + 1;
    pub(crate) const SKIP_BYTES: usize = SKIPS + 1;
    /// Refreshes known to copy nothing without asking anything (`nothing_new`) for these ranges, and their bytes.
    pub(crate) const WHOLE: usize = SKIP_BYTES + 1;
    pub(crate) const WHOLE_BYTES: usize = WHOLE + 1;
    pub(crate) const N: usize = WHOLE_BYTES + 1;

    static FRAME: [[AtomicU64; N]; CLASSES] = [const { [const { AtomicU64::new(0) }; N] }; CLASSES];

    /// Since the start: writes of ours or of the kernel's into taken buffers (title copies placed on the card reach the
    /// copy there; a file read would not).
    pub(crate) const EVER_TAKEN_WRITES: usize = 0;
    /// Since the start (check): ranges whose title bytes changed while final; ranges not readable for a hash.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) const EVER_CHANGED: usize = 1;
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) const EVER_UNREADABLE: usize = 2;
    static EVER: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    pub(crate) fn add(class: Class, what: usize, n: u64) {
        FRAME[class as usize][what].fetch_add(n, Relaxed);
    }

    pub(crate) fn made(class: Class, bytes: usize) {
        add(class, MADE, 1);
        add(class, MADE_BYTES, bytes as u64);
    }

    /// The counts since the last take.
    pub(crate) fn take(class: Class) -> [u64; N] {
        std::array::from_fn(|i| FRAME[class as usize][i].swap(0, Relaxed))
    }

    pub(crate) fn ever(what: usize) -> u64 {
        EVER[what].load(Relaxed)
    }

    pub(crate) fn ever_add(what: usize) -> u64 {
        EVER[what].fetch_add(1, Relaxed) + 1
    }
}

/// Presents between lines.
const LINE_PRESENTS: u64 = 300;
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// The part of the line for one class, from its counts over `frames` frames and the ranges it has now.
fn class_line(class: Class, c: &[u64; counts::N], now: (u64, u64), frames: u64, on: bool) -> String {
    let f = frames.max(1) as f64;
    let per = |i: usize| c[i] as f64 / f;
    let mb = |i: usize| c[i] as f64 / 1e6 / f;
    let ends: Vec<String> = (0..ENDS)
        .filter(|&i| c[counts::ENDED + i] != 0)
        .map(|i| format!("{} {:.1}", END_WORDS[i], per(counts::ENDED + i)))
        .collect();
    format!(
        "{}{}: now {} final ({:.1} MB); made final {:.1} ({:.2} MB); brought up once {:.1} pieces ({:.2} MB); passed over \
         unasked {:.1} pieces ({:.2} MB); refreshes known unchanged without asking {:.1} ({:.2} MB); ended: {}",
        ["write-combined heap", "buffer objects", "taken", "streamed chunks"][class as usize],
        if on { "" } else { " (off now: as before)" },
        now.0,
        now.1 as f64 / 1e6,
        per(counts::MADE),
        mb(counts::MADE_BYTES),
        per(counts::UPLOADS),
        mb(counts::UPLOAD_BYTES),
        per(counts::SKIPS),
        mb(counts::SKIP_BYTES),
        per(counts::WHOLE),
        mb(counts::WHOLE_BYTES),
        if ends.is_empty() { "none".to_owned() } else { ends.join(", ") },
    )
}

/// The title presented: a line every [`LINE_PRESENTS`] presents while the loader's hooks are placed, with what each
/// class did per frame (`crate::wcheap` and `crate::bufobj` add theirs).
pub(crate) fn presented() {
    if !crate::wcheap::is_hooked() || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(LINE_PRESENTS) {
        return;
    }
    let shared = SHARED.now();
    let taken = TAKEN.now();
    let parts: Vec<String> = ALL
        .iter()
        .map(|&class| {
            let now = if class == Class::Taken { taken[class as usize] } else { shared[class as usize] };
            class_line(class, &counts::take(class), now, LINE_PRESENTS, class_now(class))
        })
        .collect();
    tracing::info!(
        "finals (larp port: VICTORY_FINALS, VICTORY_BUFOBJ, VICTORY_TAKEN_RINGS, VICTORY_TEXTURES), per frame over {} \
         presents: {}; {}; {}; {}; since the start {} writes of ours or of the kernel into taken buffers (a title copy placed on the card counts too, a file read there would not reach the card)",
        LINE_PRESENTS,
        parts[0],
        parts[1],
        parts[2],
        parts[3],
        counts::ever(counts::EVER_TAKEN_WRITES),
    );
    tracing::info!("{}", crate::wcheap::line(LINE_PRESENTS));
    tracing::info!("{}", crate::bufobj::line(LINE_PRESENTS));
    #[cfg(feature = "diagnostics")]
    check::line(LINE_PRESENTS);
}

/// `VICTORY_FINALS_CHECK=1` (diagnostics builds): whether the title's bytes of final ranges stay what their first
/// copy took. Each range's title bytes are hashed at its first copy, and again, once a frame, when a copy passes
/// over it (a taken buffer's only while no write lock is open on it) and when a write lock of the title's opens
/// over it; a difference is counted and said once per range, with the title's frames above the event that made it
/// final. At most [`check::PER_FRAME`] bytes are hashed again a frame.
#[cfg(feature = "diagnostics")]
pub(crate) mod check {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock};

    use super::{Final, Registry, counts};

    /// Title bytes hashed again a frame, at most.
    pub(crate) const PER_FRAME: u64 = 32 << 20;

    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = std::env::var_os("VICTORY_FINALS_CHECK").is_some_and(|v| v == "1");
            if on {
                tracing::info!(
                    "finals checked (VICTORY_FINALS_CHECK=1): each final range's title bytes are hashed at its first \
                     copy and again, once a frame, when a copy passes over it and when a write lock opens over it"
                );
            }
            on
        })
    }

    /// A final range's hash and what the check did with it.
    pub(crate) struct State {
        /// Taken at the range's first copy: `None` not yet, `Some(None)` its bytes could not be read.
        sum: Mutex<Option<Option<u64>>>,
        /// The frame (plus one) it was last hashed again in.
        frame: AtomicU64,
        /// Its difference was said.
        said: AtomicBool,
        /// The title's frames above the event that made it final (with the check on).
        chain: ([u32; 6], u8),
    }

    impl State {
        pub(super) fn made() -> State {
            let chain = if on() {
                let (_, chain, depth) = victory_re::hook_key(victory_re::Entry::Reader);
                (chain, depth)
            } else {
                ([0; 6], 0)
            };
            State { sum: Mutex::new(None), frame: AtomicU64::new(0), said: AtomicBool::new(false), chain }
        }
    }

    /// Checks done and bytes hashed this frame, and the frame.
    static BUDGET: Mutex<(u64, u64)> = Mutex::new((u64::MAX, 0));
    static CHECKS: AtomicU64 = AtomicU64::new(0);
    static CHECK_BYTES: AtomicU64 = AtomicU64::new(0);
    static OVER_BUDGET: AtomicU64 = AtomicU64::new(0);

    /// Whether `bytes` more may be hashed this frame (counted if so).
    fn spend(bytes: u64) -> bool {
        let frame = crate::frame::current();
        let mut b = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
        if b.0 != frame {
            *b = (frame, 0);
        }
        if b.1 + bytes > PER_FRAME && b.1 != 0 {
            OVER_BUDGET.fetch_add(1, Relaxed);
            return false;
        }
        b.1 += bytes;
        true
    }

    /// The hash of title memory `[start, end)`; `None` if a page of it cannot be read.
    fn sum(start: usize, end: usize) -> Option<u64> {
        let mut bytes = vec![0u8; end - start];
        if !crate::host::read_into(start as *const u8, &mut bytes) {
            return None;
        }
        CHECK_BYTES.fetch_add((end - start) as u64, Relaxed);
        Some(hash(&bytes))
    }

    /// The first eight bytes of the BLAKE3 hash of `bytes`.
    pub(crate) fn hash(bytes: &[u8]) -> u64 {
        let h = blake3::hash(bytes);
        u64::from_le_bytes(h.as_bytes()[..8].try_into().expect("eight bytes"))
    }

    /// A copy took part of `f` from title memory: its hash is taken if it has none.
    pub(super) fn taken(f: &Final) {
        if !on() {
            return;
        }
        let mut kept = f.check.sum.lock().unwrap_or_else(|e| e.into_inner());
        if kept.is_none() {
            let now = sum(f.start, f.end);
            if now.is_none() {
                counts::ever_add(counts::EVER_UNREADABLE);
            }
            *kept = Some(now);
        }
    }

    /// A copy passed over part of `f`: once a frame its title bytes are hashed again and held against the first.
    pub(super) fn passed(registry: &Registry, f: &Final) {
        if !on() {
            return;
        }
        // A taken buffer under an open write lock is the title's to write.
        if f.class == super::Class::Taken && crate::wcheap::lock_open_over(f.start, f.end) {
            return;
        }
        let frame = crate::frame::current() + 1;
        if f.check.frame.swap(frame, Relaxed) == frame {
            return;
        }
        again(registry, f, "a copy passing over it");
    }

    /// `f`'s title bytes are hashed again and held against the first (`found`: at what).
    pub(super) fn again(registry: &Registry, f: &Final, found: &'static str) {
        if !on() {
            return;
        }
        let Some(Some(first)) = *f.check.sum.lock().unwrap_or_else(|e| e.into_inner()) else {
            return;
        };
        if !spend((f.end - f.start) as u64) {
            return;
        }
        CHECKS.fetch_add(1, Relaxed);
        let Some(now) = sum(f.start, f.end) else { return };
        // The range ended while its bytes were read (a lock, a release, a placement): what was read may be the next
        // write, which says nothing about this range.
        if now != first && !registry.at(f.start).is_some_and(|g| g.generation == f.generation) {
            return;
        }
        if now != first && !f.check.said.swap(true, Relaxed) {
            let n = counts::ever_add(counts::EVER_CHANGED);
            let (chain, depth) = f.check.chain;
            let frames: Vec<String> = chain[..usize::from(depth).min(6)].iter().map(|o| format!("+{o:#x}")).collect();
            tracing::warn!(
                class = ["write-combined heap", "buffer objects", "taken", "streamed chunks"][f.class as usize],
                address = format_args!("{:#x}", f.start),
                buffer = format_args!("{:#x}", f.origin),
                size = f.end - f.start,
                generation = f.generation,
                made_final_by = f.how,
                its_title_frames = frames.join(" < "),
                found_at = found,
                ranges_so_far = n,
                "finals: a final range's title bytes changed while it was final, with no event of the title's \
                 (VICTORY_FINALS_CHECK; said once per range): a host copy that passed over it holds old bytes"
            );
        }
    }

    /// The check's line (with the finals line).
    pub(super) fn line(frames: u64) {
        if !on() {
            return;
        }
        let f = frames.max(1) as f64;
        tracing::info!(
            "finals checked (VICTORY_FINALS_CHECK) per frame: {:.1} ranges hashed again ({:.2} MB read for hashes in \
             all), {:.1} left for the budget of {} MB a frame; since the start {} ranges whose title bytes changed \
             while final (expected 0), {} not readable at their first copy (not checked)",
            CHECKS.swap(0, Relaxed) as f64 / f,
            CHECK_BYTES.swap(0, Relaxed) as f64 / 1e6 / f,
            OVER_BUDGET.swap(0, Relaxed) as f64 / f,
            PER_FRAME >> 20,
            counts::ever(counts::EVER_CHANGED),
            counts::ever(counts::EVER_UNREADABLE),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_on(_: Class) -> bool {
        true
    }

    /// Copies recorded, and the bytes they count.
    fn recorder(log: &mut Vec<(usize, usize)>) -> impl FnMut(usize, usize) -> usize + '_ {
        move |a, b| {
            log.push((a, b));
            b - a
        }
    }

    #[test]
    fn missing_parts_are_what_the_held_parts_leave() {
        assert_eq!(missing(&[], 10, 20), vec![(10, 20)]);
        assert_eq!(missing(&[(10, 20)], 10, 20), vec![]);
        assert_eq!(missing(&[(12, 14), (16, 18)], 10, 20), vec![(10, 12), (14, 16), (18, 20)]);
        assert_eq!(missing(&[(0, 5), (25, 30)], 10, 20), vec![(10, 20)]);
        assert_eq!(missing(&[(0, 15)], 10, 20), vec![(15, 20)]);
    }

    #[test]
    fn the_gaps_leave_out_what_shaders_write() {
        assert_eq!(outside(0, 100, &[]), vec![(0, 100)]);
        assert_eq!(outside(0, 100, &[(40, 60), (10, 20)]), vec![(0, 10), (20, 40), (60, 100)]);
        assert_eq!(outside(0, 100, &[(0, 100)]), vec![]);
        assert_eq!(outside(10, 20, &[(0, 15), (18, 30)]), vec![(15, 18)]);
    }

    #[test]
    fn a_final_range_is_copied_once_per_generation_and_then_passed_over() {
        let r = Registry::new();
        let held = Held::default();
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        let mut log = Vec::new();
        let (plain, copied) = refresh(&r, &held, 0x800, 0x2800, &all_on, &mut recorder(&mut log)).unwrap();
        assert_eq!(plain, vec![(0x800, 0x1000), (0x2000, 0x2800)], "the rest is the caller's, as before");
        assert_eq!(log, vec![(0x1000, 0x2000)]);
        assert_eq!(copied, 0x1000);
        // Again: held, nothing copied, nothing asked.
        log.clear();
        let (plain, copied) = refresh(&r, &held, 0x1000, 0x2000, &all_on, &mut recorder(&mut log)).unwrap();
        assert!(plain.is_empty() && log.is_empty() && copied == 0);
        // A new generation (a write lock's close): copied again, whole.
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        refresh(&r, &held, 0x1000, 0x2000, &all_on, &mut recorder(&mut log)).unwrap();
        assert_eq!(log, vec![(0x1000, 0x2000)]);
    }

    #[test]
    fn a_copy_takes_only_the_parts_it_was_asked_for_and_does_not_hold() {
        let r = Registry::new();
        let held = Held::default();
        r.make(Class::Object, 0x1000, 0x3000, 0x1000, "test");
        let mut log = Vec::new();
        refresh(&r, &held, 0x1800, 0x2000, &all_on, &mut recorder(&mut log)).unwrap();
        refresh(&r, &held, 0x1000, 0x3000, &all_on, &mut recorder(&mut log)).unwrap();
        assert_eq!(log, vec![(0x1800, 0x2000), (0x1000, 0x1800), (0x2000, 0x3000)]);
    }

    #[test]
    fn an_ended_range_is_as_before_and_no_range_means_nothing_done() {
        let r = Registry::new();
        let held = Held::default();
        let mut log = Vec::new();
        // Negative control: nothing final, nothing done.
        assert!(refresh(&r, &held, 0, 0x10000, &all_on, &mut recorder(&mut log)).is_none());
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        refresh(&r, &held, 0x1000, 0x2000, &all_on, &mut recorder(&mut log)).unwrap();
        assert_eq!(r.end_where(0x1800, 0x1801, Ended::LockOpened, |_| true), 1, "a lock over one byte ends it");
        assert!(refresh(&r, &held, 0x1000, 0x2000, &all_on, &mut recorder(&mut log)).is_none(), "as before");
        assert!(r.read().is_empty());
    }

    #[test]
    fn a_class_turned_off_is_brought_up_as_before() {
        let r = Registry::new();
        let held = Held::default();
        r.make(Class::Object, 0x1000, 0x2000, 0x1000, "test");
        let mut log = Vec::new();
        let objects_off = |c: Class| c != Class::Object;
        assert!(refresh(&r, &held, 0x1000, 0x2000, &objects_off, &mut recorder(&mut log)).is_none());
        assert!(log.is_empty());
    }

    #[test]
    fn ranges_end_by_their_origin_and_a_new_range_replaces_what_it_overlaps() {
        let r = Registry::new();
        r.make(Class::WcHeap, 0x1000, 0x1800, 0x1000, "a");
        r.make(Class::WcHeap, 0x1800, 0x2000, 0x1000, "b");
        r.make(Class::WcHeap, 0x2000, 0x3000, 0x2000, "another buffer");
        assert_eq!(r.end_origin(Class::WcHeap, 0x1000, Ended::Released), 2);
        assert_eq!(r.read().len(), 1, "the other buffer's stays");
        assert_eq!(r.end_origin(Class::Object, 0x2000, Ended::Released), 0, "another class's origin is not this");
        r.make(Class::Object, 0x1f00, 0x2100, 0x1f00, "over it");
        let map = r.read();
        assert_eq!(map.len(), 1);
        assert_eq!(map.values().next().unwrap().start, 0x1f00);
    }

    #[test]
    fn an_end_counted_for_a_generation_does_not_take_its_successor() {
        let r = Registry::new();
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        let old = r.at(0x1000).unwrap();
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        assert_ne!(r.at(0x1000).unwrap().generation, old.generation);
        assert!(r.touches(0x1000, 0x2000));
        assert!(!r.touches(0x3000, 0x4000));
        assert!(!r.touches(0x1000, 0x1000), "an empty range touches nothing");
    }

    #[test]
    fn the_update_takes_finals_once_and_the_rest_as_before_around_shader_writes() {
        let r = Registry::new();
        let t = Registry::new();
        let held = Held::default();
        r.make(Class::WcHeap, 0x2000, 0x4000, 0x2000, "test");
        let mut copies = Vec::new();
        let mut plains = Vec::new();
        let mut copy = |a: usize, b: usize| {
            copies.push((a, b));
            b - a
        };
        let mut plain = |a: usize, b: usize| {
            plains.push((a, b));
            1
        };
        let busy = [(0x3000, 0x3800)];
        let n = update_in(&r, &t, &held, false, 0x1000, 0x5000, &busy, &all_on, &mut copy, &mut plain).unwrap();
        assert_eq!(n, 4, "each piece brought up as a refresh brings it up");
        // Held now: only the parts outside are brought up again.
        update_in(&r, &t, &held, false, 0x1000, 0x5000, &busy, &all_on, &mut copy, &mut plain).unwrap();
        // Negative control: nothing final there, nothing done, the caller goes on as before.
        assert!(update_in(&r, &t, &held, false, 0x8000, 0x9000, &[], &all_on, &mut copy, &mut plain).is_none());
        assert!(copies.is_empty(), "a whole copy is a taken buffer's only");
        assert_eq!(
            plains,
            vec![
                (0x2000, 0x3000),
                (0x3800, 0x4000),
                (0x1000, 0x2000),
                (0x4000, 0x5000),
                (0x1000, 0x2000),
                (0x4000, 0x5000)
            ],
            "the final range once, not under shader writes; the rest every time"
        );
    }

    #[test]
    fn a_taken_copy_takes_its_range_per_generation_and_never_asks() {
        let r = Registry::new();
        let t = Registry::new();
        let held = Held::default();
        t.make(Class::Taken, 0x1000, 0x2000, 0x1000, "a creation");
        let mut copies = Vec::new();
        let mut asked = 0;
        let mut copy = |a: usize, b: usize| {
            copies.push((a, b));
            b - a
        };
        let mut plain = |_: usize, _: usize| {
            asked += 1;
            0
        };
        assert_eq!(update_in(&r, &t, &held, true, 0x1000, 0x2000, &[], &all_on, &mut copy, &mut plain), Some(0x1000));
        assert_eq!(update_in(&r, &t, &held, true, 0x1000, 0x2000, &[], &all_on, &mut copy, &mut plain), Some(0));
        // A write lock's close: a new generation, taken whole once more.
        t.make(Class::Taken, 0x1000, 0x2000, 0x1000, "a close");
        assert_eq!(update_in(&r, &t, &held, true, 0x1000, 0x2000, &[], &all_on, &mut copy, &mut plain), Some(0x1000));
        // Released: nothing comes up any more, and still nothing is asked.
        t.end_origin(Class::Taken, 0x1000, Ended::Released);
        assert_eq!(update_in(&r, &t, &held, true, 0x1000, 0x2000, &[], &all_on, &mut copy, &mut plain), Some(0));
        assert_eq!(copies.len(), 2);
        assert_eq!(asked, 0);
    }

    #[test]
    fn nothing_new_is_known_only_when_every_final_range_is_held_and_the_rest_unchanged() {
        let r = Registry::new();
        let t = Registry::new();
        let held = Held::default();
        // Negative control: no final range, the caller answers.
        assert_eq!(nothing_new_in(&r, &t, &held, false, 0x1000, 0x2000, &all_on, &mut |_, _| true), None);
        r.make(Class::WcHeap, 0x1000, 0x2000, 0x1000, "test");
        assert_eq!(nothing_new_in(&r, &t, &held, false, 0x1000, 0x2000, &all_on, &mut |_, _| true), Some(false));
        refresh(&r, &held, 0x1000, 0x2000, &all_on, &mut |a, b| b - a).unwrap();
        assert_eq!(nothing_new_in(&r, &t, &held, false, 0x1000, 0x2000, &all_on, &mut |_, _| false), Some(true));
        let mut asked = Vec::new();
        let mut same = |a: usize, b: usize| {
            asked.push((a, b));
            true
        };
        assert_eq!(nothing_new_in(&r, &t, &held, false, 0x800, 0x2000, &all_on, &mut same), Some(true));
        assert_eq!(asked, vec![(0x800, 0x1000)], "only the part outside is asked about");
        assert_eq!(nothing_new_in(&r, &t, &held, false, 0x800, 0x2000, &all_on, &mut |_, _| false), Some(false));
        // A taken copy with nothing taken has nothing to bring up.
        assert_eq!(nothing_new_in(&r, &t, &held, true, 0x1000, 0x2000, &all_on, &mut |_, _| false), Some(true));
    }

    #[test]
    fn the_class_line_says_what_was_done_per_frame() {
        let mut c = [0u64; counts::N];
        c[counts::MADE] = 600;
        c[counts::MADE_BYTES] = 300 * 2_000_000;
        c[counts::UPLOADS] = 300;
        c[counts::ENDED + Ended::LockOpened as usize] = 900;
        let text = class_line(Class::WcHeap, &c, (12, 5_000_000), 300, true);
        assert!(text.starts_with("write-combined heap: now 12 final (5.0 MB); made final 2.0 (2.00 MB)"), "{text}");
        assert!(text.contains("brought up once 1.0 pieces"), "{text}");
        assert!(text.contains("ended: a write lock 3.0"), "{text}");
        assert!(class_line(Class::Object, &[0; counts::N], (0, 0), 300, false).contains("(off now: as before)"));
    }
}

/// The final copy classes on real host copies of title memory (`crate::shadow::Shadow`): what a refresh takes, passes
/// over and asks about, what goes back, and the layer's writes that end a range.
#[cfg(all(test, windows))]
mod copy_tests {
    use super::*;
    use crate::shadow::Shadow;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    const PAGE: usize = crate::watch::PAGE;
    const MEM_WRITE_WATCH: u32 = 0x20_0000;

    /// Title memory of `len` bytes, write-watched as the runtime makes it.
    fn title(len: usize) -> usize {
        // SAFETY: a plain allocation.
        let at = unsafe {
            VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) as usize
        };
        assert_ne!(at, 0);
        at
    }

    /// A copy's memory.
    fn memory(len: usize) -> *mut u8 {
        // SAFETY: a plain allocation.
        let at: *mut u8 = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast() };
        assert!(!at.is_null());
        at
    }

    /// The byte at `at` (the test's own memory).
    fn byte(at: usize) -> u8 {
        // SAFETY: the test's own memory.
        unsafe { (at as *const u8).read_volatile() }
    }

    /// `n` bytes of `value` at `at` (the test's own memory).
    fn fill(at: usize, value: u8, n: usize) {
        // SAFETY: the test's own memory.
        unsafe { std::ptr::write_bytes(at as *mut u8, value, n) };
    }

    /// A copy takes a final range once and then passes over it, a write the title makes there with no event
    /// included (what the check is for); once the range ends the write is brought up as before. The parts outside
    /// are brought up as ever.
    #[test]
    fn a_copy_passes_over_what_is_final_and_takes_the_rest_as_before() {
        CLASSES_IN_TEST.set(Some(true));
        let len = 4 * PAGE;
        let region = title(len);
        let data = memory(len) as usize;
        let copy = Shadow::unbacked(region as u64, data as *mut u8, len as u64, false);
        assert!(!copy.gpu_only(), "an ordinary copy");
        fill(region, 7, len);
        let (from, to) = (region + PAGE, region + 3 * PAGE);
        make(Class::WcHeap, from, to, from, "a test");
        copy.update(region, len);
        assert!((0..len).step_by(4096).all(|at| byte(data + at) == 7), "all of it brought up the first time");
        assert_eq!(copy.update(from, 2 * PAGE), 0, "the final range is held: nothing copied");
        assert!(copy.nothing_new(from, 2 * PAGE), "and known without asking");
        // Written with no event of the title's: passed over.
        fill(from + 10, 9, 1);
        fill(region + 10, 9, 1);
        copy.update(region, len);
        assert_eq!(byte(data + PAGE + 10), 7, "passed over while final");
        assert_eq!(byte(data + 10), 9, "the part outside brought up as ever");
        // A write lock opened over it: as before from now on.
        end(from + 5, from + 6, Ended::LockOpened);
        assert!(!copy.nothing_new(from, 2 * PAGE));
        copy.update(region, len);
        assert_eq!(byte(data + PAGE + 10), 9, "brought up once no longer final");
        CLASSES_IN_TEST.set(None);
    }

    /// Negative control: with the classes off the same range is brought up as before, final or not.
    #[test]
    fn with_the_classes_off_a_final_range_is_brought_up_as_before() {
        CLASSES_IN_TEST.set(Some(false));
        let len = 2 * PAGE;
        let region = title(len);
        let data = memory(len) as usize;
        let copy = Shadow::unbacked(region as u64, data as *mut u8, len as u64, false);
        fill(region, 7, len);
        make(Class::WcHeap, region, region + len, region, "a test");
        copy.update(region, len);
        fill(region + 10, 9, 1);
        copy.update(region, len);
        assert_eq!(byte(data + 10), 9, "not passed over");
        end(region, region + len, Ended::Released);
        CLASSES_IN_TEST.set(None);
    }

    /// A taken buffer's copy takes its range at its first use and at each write lock's close, never anything else,
    /// and nothing of it goes back; a copy of part of it is no taken buffer's copy.
    #[test]
    fn a_taken_buffers_copy_is_the_cards_only() {
        let len = 2 * PAGE;
        let region = title(len);
        let data = memory(len) as usize;
        assert!(take(region, len));
        assert!(!take(region + PAGE, 16), "taken already");
        let copy = Shadow::unbacked(region as u64, data as *mut u8, len as u64, false);
        let part = Shadow::unbacked(region as u64, memory(PAGE), PAGE as u64, false);
        assert!(copy.gpu_only(), "nothing of it goes back");
        assert!(!part.gpu_only(), "a copy of part of it is no taken buffer's copy");
        fill(region, 7, len);
        assert!(!copy.nothing_new(region, len), "not taken yet");
        assert_eq!(copy.update(region, len), len, "taken at its first use");
        assert_eq!(byte(data + len - 1), 7);
        fill(region + 10, 9, 1);
        assert_eq!(copy.update(region, len), 0, "nothing asked, nothing taken");
        assert!(copy.nothing_new(region, len));
        assert_eq!(byte(data + 10), 7);
        // A write of ours there does not end a take.
        crate::watch::writing(region + 20, 4);
        assert!(in_taken(region, len));
        // Nothing goes back.
        copy.writing(region, len);
        fill(data, 5, 64);
        assert_eq!(copy.copy_back_with(region, len, None), 0);
        assert_eq!(byte(region), 7, "title memory not written");
        // A write lock's close: taken whole again.
        assert!(taken_written(region));
        assert_eq!(copy.update(region, len), len);
        assert_eq!((byte(data), byte(data + 10)), (7, 9));
        // Released: nothing comes up any more.
        assert!(untake(region, Ended::Released));
        fill(region, 3, len);
        assert_eq!(copy.update(region, len), 0);
        assert_eq!(byte(data), 7);
    }

    /// The layer's own writes end what is final there before they are made: a write of ours or of the kernel's
    /// (`crate::watch::writing`) and what shaders wrote put back (`crate::watch::landing`), which also takes buffer
    /// objects out of their class.
    #[test]
    fn the_layers_writes_end_final_ranges() {
        let len = 2 * PAGE;
        let region = title(len);
        make(Class::WcHeap, region, region + PAGE, region, "a test");
        crate::watch::writing(region + PAGE + 8, 8);
        assert!(shared_generation_at(region).is_some(), "a write beside it ends nothing");
        crate::watch::writing(region + 8, 8);
        assert!(shared_generation_at(region).is_none());
        let object = crate::bufobj::Object::new(region + PAGE, 64, 0x8, 0x8, crate::bufobj::Heap::WcHeap, false);
        crate::bufobj::created(&object);
        assert!(shared_generation_at(region + PAGE).is_some(), "final from its creation");
        crate::watch::landing(region + PAGE + 8, 8);
        assert!(shared_generation_at(region + PAGE).is_none() && !object.in_class(), "a copy-back takes it out");
        assert!(crate::bufobj::released(region + PAGE));
    }
}
