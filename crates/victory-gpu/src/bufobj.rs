//! Buffer objects of the write-combined and coherent heaps that the CPU writes and the GPU only reads (adapted from
//! the larp project's `bufobj.rs`, GPL-3.0, as this program is; `VICTORY_BUFOBJ=1`, or `VICTORY_LARP=1`).
//!
//! **The class**, decided at the title's buffer creation (`crate::wcheap`): the creation allocated the object's
//! memory, all of it lies in the write-combined heap or in a reservation labelled GPU coherent, it has no GPU-write
//! bind (0x80, 0x104, 0x108; a member of a ring made inside the rec64 ring's maker is judged without its
//! copy-destination bit) and no "the CPU reads this" mark (bit 2 of the GPU's kind). A creation on borrowed memory
//! (its memory set by the caller) starting in one of the two heaps is a candidate by the same rule and two more: the
//! layer registered no resource for it inside the creation, and no registered buffer or object holds a byte of it
//! (an alias over a live owner); its release is seen at the title's buffer release, which names it.
//!
//! **What is done with it.** In larp an object gets a host copy of its own, uploaded whole at its first use and at
//! each close of a write lock on it. Here, without larp's registry of copies, the object's bytes are a final range
//! (`crate::finals`, [`crate::finals::Class::Object`]) from its creation and again from each close of a write lock
//! on it (whether its opening was seen or not) while no other write lock on it is open: every host copy that holds
//! its bytes brings them up at its first refresh of each generation (as a refresh always did: `crate::finals`, "the
//! one copy") and asks nothing about them after. A write lock's opening ends the range; while it is open the bytes
//! are brought up to date as before. Title memory stays the truth.
//!
//! **Leaving the class** ([`Leave`]): a read lock on it (the CPU reads GPU output there), shader writes a list
//! declares on it, what shaders wrote put back over it. Its range ends and it is never final again: brought up to
//! date as before, for good.
//!
//! Left out of larp's: the per-object upload copies and their upload arenas, the miss count and the record of every
//! creation (`bufobj/seen.rs`), and the open-lock diagnostic of the two rings locked across the render frame
//! (`bufobj/rings.rs`): they serve larp's copies, which this port does not make.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, RwLock};

use crate::finals::{Class, Ended};

/// The heap an object of the class lies in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Heap {
    WcHeap = 0,
    Coherent = 1,
}

/// Why a candidate is not in the class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Out {
    /// A GPU-write bind (0x80, 0x104, 0x108).
    GpuWrite = 0,
    /// Marked "the CPU reads this" (a readback ring).
    Readback = 1,
    /// Memory outside the two heaps, or partly outside.
    Elsewhere = 2,
    /// Borrowed memory another registered buffer or object holds (an alias).
    Over = 3,
    /// Borrowed memory the layer registered a resource for inside the creation (mirrored, as before).
    Api = 4,
}

const OUTS: usize = 5;
const OUT_WORDS: [&str; OUTS] =
    ["a GPU-write bind", "the readback mark", "memory elsewhere", "over a registered buffer", "a resource of its own"];

/// Why an object left the class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Leave {
    /// A read lock on it (the CPU reads GPU output there).
    ReadLock = 1,
    /// A list declares shader writes to it.
    ShaderWrites = 2,
    /// What shaders wrote was put back into its title memory.
    CopiedBack = 3,
}

const LEAVES: usize = 3;
const LEAVE_WORDS: [&str; LEAVES] = ["a read lock", "shader writes declared", "a copy-back"];

/// A buffer object of the class (or one that left it).
pub(crate) struct Object {
    pub(crate) start: usize,
    pub(crate) len: usize,
    bind: u16,
    mem_flags: u16,
    heap: Heap,
    /// 0 while in the class, else the [`Leave`] it left by.
    left: AtomicU8,
    /// Write locks open on it now.
    open: AtomicU32,
    /// Its memory is the caller's (the creation's memory field): its release is seen at the title's buffer release.
    borrowed: bool,
}

impl Object {
    pub(crate) fn new(start: usize, len: usize, bind: u16, mem_flags: u16, heap: Heap, borrowed: bool) -> Arc<Object> {
        Arc::new(Object {
            start,
            len,
            bind,
            mem_flags,
            heap,
            left: AtomicU8::new(0),
            open: AtomicU32::new(0),
            borrowed,
        })
    }

    fn end(&self) -> usize {
        self.start + self.len
    }

    /// Whether it is in the class still.
    pub(crate) fn in_class(&self) -> bool {
        self.left.load(Relaxed) == 0
    }

    /// Its bytes are final from now on, with a new generation, if it is in the class and no write lock on it is
    /// open (`how`: the title event).
    fn final_again(&self, how: &'static str) -> bool {
        if !self.in_class() || self.open.load(Relaxed) > 0 {
            return false;
        }
        crate::finals::make(Class::Object, self.start, self.end(), self.start, how);
        // (A leave meanwhile: what it ended may have come before this range; it ends this one too.)
        if !self.in_class() {
            crate::finals::end_origin(Class::Object, self.start, Ended::Left);
            return false;
        }
        true
    }

    /// It leaves the class for `why` (the first reason only): its range ends, for good; counted, said once per
    /// reason.
    pub(crate) fn leave(&self, why: Leave) {
        if self.left.compare_exchange(0, why as u8, Relaxed, Relaxed).is_err() {
            return;
        }
        crate::finals::end_origin(Class::Object, self.start, Ended::Left);
        add(LEFT + why as usize - 1, 1);
        static SAID: [AtomicBool; LEAVES] = [const { AtomicBool::new(false) }; LEAVES];
        if !SAID[why as usize - 1].swap(true, Relaxed) {
            tracing::info!(
                address = format_args!("{:#x}", self.start),
                size = self.len,
                bind = format_args!("{:#x}", self.bind),
                mem_flags = format_args!("{:#x}", self.mem_flags),
                heap = ?self.heap,
                "buffer objects: an object left the class ({}), brought up to date as before from now on (said once \
                 per reason; counted in the buffer objects line)",
                LEAVE_WORDS[why as usize - 1]
            );
        }
    }
}

/// The objects by start; they do not overlap.
static OBJECTS: RwLock<BTreeMap<usize, Arc<Object>>> = RwLock::new(BTreeMap::new());
/// Whether any object was registered (asked first by the hot paths).
static ANY: AtomicBool = AtomicBool::new(false);

fn objects() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Object>>> {
    OBJECTS.read().unwrap_or_else(|e| e.into_inner())
}

fn objects_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Object>>> {
    OBJECTS.write().unwrap_or_else(|e| e.into_inner())
}

/// The objects of `map` sharing a byte with `[at, end)`.
fn meeting(map: &BTreeMap<usize, Arc<Object>>, at: usize, end: usize) -> impl Iterator<Item = &Arc<Object>> {
    map.range(..end).rev().take_while(move |(_, o)| o.start + o.len > at).map(|(_, o)| o)
}

/// Whether a bind lets the GPU write the buffer: unordered access, or a copy destination.
pub(crate) fn gpu_write_bind(bind: u16) -> bool {
    bind & 0x80 != 0 || bind == 0x104 || bind == 0x108
}

/// The class's rule for a creation of `[start, start + len)` with these bind flags and mem_flags, where `wc_heap`
/// and `coherent` say whether all of it lies in that heap: the heap it lies in, or why it is left out.
pub(crate) fn decide(bind: u16, mem_flags: u16, wc_heap: bool, coherent: bool) -> Result<Heap, Out> {
    if gpu_write_bind(bind) {
        return Err(Out::GpuWrite);
    }
    if (mem_flags >> 3) & 2 != 0 {
        return Err(Out::Readback);
    }
    if wc_heap {
        Ok(Heap::WcHeap)
    } else if coherent {
        Ok(Heap::Coherent)
    } else {
        Err(Out::Elsewhere)
    }
}

/// A candidate of the class was left out for `why` (counted).
pub(crate) fn left_out(why: Out) {
    add(OUT + why as usize, 1);
}

/// The title's creation of `object` (on memory it allocated) returned true: it is in the registry from now on, in
/// place of any other object over its bytes (one whose release was not seen: counted, must be 0), and final.
pub(crate) fn created(object: &Arc<Object>) {
    let stale = {
        let mut map = objects_mut();
        let over: Vec<usize> = meeting(&map, object.start, object.end()).map(|o| o.start).collect();
        for s in &over {
            map.remove(s);
        }
        map.insert(object.start, object.clone());
        ANY.store(true, Relaxed);
        over.len()
    };
    add(CREATED + object.heap as usize, 1);
    add(CREATED_BYTES + object.heap as usize, object.len as u64);
    ever_add(EVER_STALE, stale as u64);
    object.final_again("a creation");
}

/// Another creation allocated `[start, start + len)` and is not of the class: objects still registered over it
/// (releases not seen) are taken out (counted).
pub(crate) fn allocated_over(start: usize, len: usize) {
    if !ANY.load(Relaxed) || len == 0 {
        return;
    }
    let gone: Vec<Arc<Object>> = {
        let mut map = objects_mut();
        let over: Vec<usize> = meeting(&map, start, start + len).map(|o| o.start).collect();
        over.into_iter().filter_map(|s| map.remove(&s)).collect()
    };
    for o in &gone {
        crate::finals::end_origin(Class::Object, o.start, Ended::Allocated);
    }
    ever_add(EVER_STALE, gone.len() as u64);
}

/// Whether a registered object, in the class or not, shares a byte with `[start, start + len)`.
pub(crate) fn meets(start: usize, len: usize) -> bool {
    ANY.load(Relaxed) && meeting(&objects(), start, start.saturating_add(len.max(1))).next().is_some()
}

/// The title's creation of `object` on borrowed memory returned true: it is in the registry from now on, and final,
/// unless another object holds a byte of its memory (false: nothing changes, the memory has a live owner).
pub(crate) fn created_borrowed(object: &Arc<Object>) -> bool {
    {
        let mut map = objects_mut();
        if meeting(&map, object.start, object.end()).next().is_some() {
            return false;
        }
        map.insert(object.start, object.clone());
        ANY.store(true, Relaxed);
    }
    add(BORROWED_IN, 1);
    add(BORROWED_IN_BYTES, object.len as u64);
    object.final_again("a creation on borrowed memory");
    true
}

/// A creation on borrowed memory in the two heaps was left out for `why` (counted).
pub(crate) fn borrowed_out(why: Out) {
    add(BORROWED_OUT + why as usize, 1);
}

/// The release of the object at `start` (memory the buffer owned): out of the registry, its range ended. An object
/// on borrowed memory there stays (its own release is [`released_borrowed`]).
pub(crate) fn released(start: usize) -> bool {
    if !ANY.load(Relaxed) {
        return false;
    }
    let gone = {
        let mut map = objects_mut();
        if map.get(&start).is_none_or(|o| o.borrowed) {
            return false;
        }
        map.remove(&start)
    };
    gone.is_some_and(|o| {
        crate::finals::end_origin(Class::Object, o.start, Ended::Released);
        add(RELEASED, 1);
        true
    })
}

/// The release of a buffer on borrowed memory at `start`: the object on borrowed memory there, if any, out of the
/// registry, its range ended.
pub(crate) fn released_borrowed(start: usize) -> bool {
    if !ANY.load(Relaxed) {
        return false;
    }
    let gone = {
        let mut map = objects_mut();
        if !map.get(&start).is_some_and(|o| o.borrowed) {
            return false;
        }
        map.remove(&start)
    };
    gone.is_some_and(|o| {
        crate::finals::end_origin(Class::Object, o.start, Ended::Released);
        add(RELEASED, 1);
        true
    })
}

/// The object of the class a lock is on: the one at its resource's memory (`resource`), else the one holding its
/// pointer; `None` if there is none or it left the class.
pub(crate) fn lock_object(resource: Option<usize>, ptr: usize) -> Option<Arc<Object>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    let map = objects();
    let object = resource
        .and_then(|memory| map.get(&memory))
        .or_else(|| map.range(..=ptr).next_back().map(|(_, o)| o).filter(|o| ptr < o.start + o.len))?;
    object.in_class().then(|| object.clone())
}

/// A write lock (any mode but read) was opened on `object`: its range ends until the lock's close.
pub(crate) fn lock_opened(object: &Object) {
    object.open.fetch_add(1, Relaxed);
    crate::finals::end_origin(Class::Object, object.start, Ended::LockOpened);
    add(LOCKS, 1);
}

/// A write lock on `object` closes (the title's unlock, at its entry, mode other than read): the whole object is
/// final again with a new generation once no write lock on it is open, whether this one's opening was seen or not.
pub(crate) fn lock_closing(object: &Object) {
    if object.open.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)).is_err() {
        add(CLOSES_UNSEEN, 1);
    }
    if object.final_again("a write lock's close") {
        add(CLOSES, 1);
        add(CLOSE_BYTES, object.len as u64);
    }
}

/// The objects of the class sharing a byte with `[at, at + len)` leave it for `why`.
fn leave_over(at: usize, len: usize, why: Leave) {
    if !ANY.load(Relaxed) || len == 0 {
        return;
    }
    let hit: Vec<Arc<Object>> =
        meeting(&objects(), at, at.saturating_add(len)).filter(|o| o.in_class()).cloned().collect();
    for o in hit {
        o.leave(why);
    }
}

/// A list declares shader writes to `[at, at + len)` (`crate::shadow::Shadow::gpu_writes`): the objects of the class
/// there leave it (one relaxed load while there is none).
#[inline]
pub(crate) fn shader_writes(at: usize, len: usize) {
    if ANY.load(Relaxed) {
        leave_over(at, len, Leave::ShaderWrites);
    }
}

/// What shaders wrote is about to be put back into title memory `[at, at + len)` (`crate::finals::written`): the
/// objects of the class there leave it.
#[inline]
pub(crate) fn layer_wrote(at: usize, len: usize) {
    if ANY.load(Relaxed) {
        leave_over(at, len, Leave::CopiedBack);
    }
}

// ----- Counts -----

const CREATED: usize = 0;
const CREATED_BYTES: usize = CREATED + 2;
const OUT: usize = CREATED_BYTES + 2;
const RELEASED: usize = OUT + OUTS;
const CLOSES: usize = RELEASED + 1;
const CLOSE_BYTES: usize = CLOSES + 1;
const CLOSES_UNSEEN: usize = CLOSE_BYTES + 1;
const LOCKS: usize = CLOSES_UNSEEN + 1;
const LEFT: usize = LOCKS + 1;
const BORROWED_IN: usize = LEFT + LEAVES;
const BORROWED_IN_BYTES: usize = BORROWED_IN + 1;
const BORROWED_OUT: usize = BORROWED_IN_BYTES + 1;
const N: usize = BORROWED_OUT + OUTS;

/// Since the last line.
static FRAME: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
/// Since the start: objects let go at a creation over them (release not seen; expected 0), objects that left.
const EVER_STALE: usize = 0;
const EVER_LEFT: usize = 1;
static EVER: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[inline]
fn add(what: usize, n: u64) {
    FRAME[what].fetch_add(n, Relaxed);
    if (LEFT..LEFT + LEAVES).contains(&what) {
        ever_add(EVER_LEFT, n);
    }
}

fn ever_add(what: usize, n: u64) {
    EVER[what].fetch_add(n, Relaxed);
}

/// The objects now: in the class and their bytes, and those that left it.
fn now() -> (u64, u64, u64) {
    objects().values().fold((0, 0, 0), |(n, b, left), o| {
        if o.in_class() { (n + 1, b + o.len as u64, left) } else { (n, b, left + 1) }
    })
}

/// The buffer objects' line from `c` (the counts over `frames` frames) and the objects now.
fn line_of(c: &[u64; N], now: (u64, u64, u64), ever: [u64; 2], frames: u64) -> String {
    let f = frames.max(1) as f64;
    let per = |i: usize| c[i] as f64 / f;
    let mb = |i: usize| c[i] as f64 / 1e6 / f;
    let outs: Vec<String> = (0..OUTS).map(|i| format!("{} {:.1}", OUT_WORDS[i], per(OUT + i))).collect();
    let leaves: Vec<String> = (0..LEAVES).map(|i| format!("{} {:.2}", LEAVE_WORDS[i], per(LEFT + i))).collect();
    format!(
        "buffer objects (VICTORY_BUFOBJ), per frame: now {} in the class ({:.1} MB), {} that left it; created {:.1} in \
         the write-combined heap ({:.2} MB) and {:.1} in the coherent heaps ({:.2} MB), {:.1} on borrowed memory; \
         candidates left out: {}; final again at a write lock's close {:.1} ({:.2} MB), write locks opened {:.1}, \
         closes with no lock seen open {:.1}; released {:.1}; left the class: {} ({} since the start); since the start \
         {} objects let go at a creation over them (expected 0)",
        now.0,
        now.1 as f64 / 1e6,
        now.2,
        per(CREATED + Heap::WcHeap as usize),
        mb(CREATED_BYTES + Heap::WcHeap as usize),
        per(CREATED + Heap::Coherent as usize),
        mb(CREATED_BYTES + Heap::Coherent as usize),
        per(BORROWED_IN),
        outs.join(", "),
        per(CLOSES),
        mb(CLOSE_BYTES),
        per(LOCKS),
        per(CLOSES_UNSEEN),
        per(RELEASED),
        leaves.join(", "),
        ever[EVER_LEFT],
        ever[EVER_STALE],
    )
}

/// The buffer objects' line, from the counts since the last (`crate::finals::presented`).
pub(crate) fn line(frames: u64) -> String {
    let c: [u64; N] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
    let ever = std::array::from_fn(|i| EVER[i].load(Relaxed));
    line_of(&c, now(), ever, frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_is_cpu_written_gpu_read_buffers_in_the_two_heaps() {
        assert_eq!(decide(0x8, 0x8, true, false), Ok(Heap::WcHeap));
        assert_eq!(decide(0x4, 0x2, false, true), Ok(Heap::Coherent));
        assert_eq!(decide(0x88, 0x8, true, false), Err(Out::GpuWrite));
        assert_eq!(decide(0x104, 0, true, false), Err(Out::GpuWrite));
        assert_eq!(decide(0x108, 0, true, false), Err(Out::GpuWrite));
        assert_eq!(decide(0x100, 0, true, false), Ok(Heap::WcHeap), "a copy destination alone is no GPU write");
        assert_eq!(decide(0x8, 2 << 3, true, false), Err(Out::Readback));
        assert_eq!(decide(0x8, 0, false, false), Err(Out::Elsewhere));
    }

    /// An object is final from its creation, its range ends at a write lock's opening and comes back at the close
    /// of the last one open; a read lock takes it out for good. (Addresses no other test uses.)
    #[test]
    fn an_object_is_final_between_its_write_locks_and_leaves_for_good() {
        let at = 0x7a00_0000_0000usize;
        let object = Object::new(at, 0x4000, 0x8, 0x10, Heap::WcHeap, false);
        created(&object);
        assert!(crate::finals::any());
        let finals_at = || crate::finals::shared_generation_at(at);
        let first = finals_at().expect("final from its creation");
        lock_opened(&object);
        lock_opened(&object);
        assert!(finals_at().is_none(), "a write lock ends it");
        lock_closing(&object);
        assert!(finals_at().is_none(), "another lock is still open");
        lock_closing(&object);
        let again = finals_at().expect("final again at the last close");
        assert_ne!(again, first, "with a new generation");
        // A close whose opening was not seen makes it final again all the same.
        lock_closing(&object);
        assert_ne!(finals_at().unwrap(), again);
        assert_eq!(lock_object(Some(at), 0).map(|o| o.start), Some(at));
        assert_eq!(lock_object(None, at + 0x10).map(|o| o.start), Some(at), "found by the lock's pointer");
        object.leave(Leave::ReadLock);
        assert!(finals_at().is_none(), "left: its range ends");
        lock_closing(&object);
        assert!(finals_at().is_none(), "and never comes back");
        assert!(lock_object(Some(at), at).is_none(), "nor is it the class's any more");
        assert!(released(at));
        assert!(!meets(at, 0x4000));
    }

    #[test]
    fn copy_backs_and_shader_writes_take_objects_out_and_releases_go_by_kind() {
        let at = 0x7a10_0000_0000usize;
        let a = Object::new(at, 0x1000, 0x8, 0x10, Heap::WcHeap, false);
        let b = Object::new(at + 0x1000, 0x1000, 0x8, 0x12, Heap::Coherent, true);
        created(&a);
        assert!(created_borrowed(&b));
        assert!(!created_borrowed(&Object::new(at + 0x1800, 0x100, 0, 0, Heap::Coherent, true)), "over a live one");
        shader_writes(at + 0x10, 4);
        assert!(!a.in_class() && b.in_class());
        layer_wrote(at + 0x1ff0, 0x10);
        assert!(!b.in_class());
        assert!(!released(at + 0x1000), "borrowed memory goes with its own release");
        assert!(released_borrowed(at + 0x1000));
        assert!(!released_borrowed(at), "and owned memory with the parts' release");
        assert!(released(at));
    }

    #[test]
    fn a_fresh_allocation_lets_go_of_objects_whose_release_was_not_seen() {
        let at = 0x7a20_0000_0000usize;
        created(&Object::new(at, 0x1000, 0x8, 0x10, Heap::WcHeap, false));
        assert!(meets(at + 0x800, 1));
        allocated_over(at + 0x800, 0x2000);
        assert!(!meets(at, 0x1000));
        // Negative control: an allocation elsewhere lets go of nothing.
        created(&Object::new(at, 0x1000, 0x8, 0x10, Heap::WcHeap, false));
        allocated_over(at + 0x1000, 0x1000);
        assert!(meets(at, 1));
        assert!(released(at));
    }

    #[test]
    fn the_line_says_objects_and_leaves_per_frame() {
        let mut c = [0u64; N];
        c[CREATED] = 600;
        c[LEFT + Leave::ShaderWrites as usize - 1] = 3;
        let text = line_of(&c, (40, 8_000_000, 2), [1, 5], 300);
        assert!(text.contains("now 40 in the class (8.0 MB), 2 that left it; created 2.0 in the write-combined heap"), "{text}");
        assert!(text.contains("shader writes declared 0.01"), "{text}");
        assert!(text.contains("(5 since the start)"), "{text}");
    }
}
