//! The title's write-combined heap and the write windows of its buffers (adapted from the larp project's
//! `wcheap.rs`, GPL-3.0, as this program is): what the title's own calls say, which the loader's detours hand here
//! (victory-loader `finals`), made into final ranges (`crate::finals`), buffer objects (`crate::bufobj`) and buffers
//! the GPU owns.
//!
//! **What the title says** (larp's reading of this build, `larp-gpu/src/wcheap.rs`). A buffer lies in the heap when
//! its creator's cpu_kind (mem_flags & 3) is 0 or 1 and the title's buffer creation allocated its memory (mem_flags
//! bit 2 says so). Every CPU write to such a buffer larp's analysis found is inside a window that ends at the
//! title's unlock: a ring's write lock or the title's lock, or the initial-data copy inside the creation. The unlock
//! carries the whole locked range. A buffer's memory goes back to the heap through the title's release of its parts,
//! which names it.
//!
//! **What is done with it** (`VICTORY_FINALS=1`, [`crate::finals::Class::WcHeap`]). A write lock opened over final
//! ranges ends them before the title has its pointer and is noted open ([`locked`]); its unlock ([`unlocking`]) makes
//! the locked part of the buffer final with a new generation if the lock was seen open, it was a write lock (mode 2)
//! and this was its last opener. A creation with initial data makes the buffer final; a fresh allocation and a
//! release end what is final there. Ranges outside the heap's reservation, and buffers that never had an event, are
//! as before.
//!
//! **Buffers the GPU writes** (`VICTORY_TAKEN_RINGS=1`; read once, not turned by `VICTORY_AB`). A buffer the creation
//! allocates in the heap with the unordered-access bind (0x80) or a copy-destination bind (0x104, 0x108), that is not
//! a readback ring (bit 2 of the GPU's kind) and not a ring member (made inside the ring fill, through which every
//! buffer ring makes its members), is the GPU's from its creation to its release; so are the members with that bind
//! of the rings the four taken-ring makers make (the shallow-water simulation's two rings, the ray-tracing objects'
//! instance rings, the rings of the three-member unordered-access ring maker, and one more ring with one caller: the
//! CPU writes the last three only between a ring lock and its unlock, shaders rewrite them in place, and no CPU code
//! reads them). Such a buffer is taken where the layer registers its resource, inside the title's creation
//! ([`registering`], from `crate::shadow::register`), before any copy of it is made: the host copy the layer makes
//! for that resource is the card's only (`crate::shadow::Shadow`, `taken`), nothing of it snapshotted, compared or
//! put back, and title memory goes up to it whole at its first use and at each close of a write lock on it. Its
//! release ([`parts_released`]) gives the range back. The members of the rings the rec64 ring's maker makes are
//! buffer objects of `crate::bufobj`'s class, their copy-destination bind notwithstanding.
//!
//! Left out of larp's: the readback objects (`copyback/readbacks.rs`: another class, with copy-backs of their own),
//! the registry of the heap's buffers and the refreshes classified by it (diagnostics of larp's that read its
//! registry of copies), the open-lock diagnostic of the rings locked across the render frame (it needs the ring
//! lock's detour and the title's thread state), and the texture events and the pages of the pager (another port).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, RwLock};

use crate::bufobj;
use crate::finals::{self, Class, Ended};

/// A title buffer as its object says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resource {
    pub mem_flags: u16,
    /// The bind flags (0x80: unordered access, written by shaders).
    pub bind: u16,
    pub memory: usize,
    /// count * stride: the buffer's bytes.
    pub len: usize,
}

impl Resource {
    /// `mem_flags & 0x1F80` (format << 7) is 0x980 for textures; the title's lock and unlock dispatch on it.
    fn texture(&self) -> bool {
        self.mem_flags & 0x1F80 == 0x980
    }

    /// Memory the creation allocated (bit 2), from the write-combined heap (cpu_kind 0 or 1).
    fn owned_here(&self) -> bool {
        self.mem_flags & 4 != 0 && self.mem_flags & 3 <= 1
    }
}

/// A title lock as it is at a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub ptr: usize,
    pub size: usize,
    /// 1 read, 2 write, 3 read-write, 4 discard, 5 no-overwrite.
    pub mode: u8,
    /// `None` for a null resource.
    pub resource: Option<Resource>,
}

// ----- The title's structures (larp's table of this build, `larp-game/src/hooks.rs`) -----

/// The buffer object: +8 the count (four bytes), +0xC the stride (low 12 bits of two bytes), +0xE the bind flags,
/// +0x10 mem_flags (two bytes: cpu_kind in bits 0-1, bit 2 memory it allocated, the GPU's kind from bit 3), +0x18 the
/// memory.
const BUF_COUNT: usize = 8;
const BUF_STRIDE: usize = 0xC;
const BUF_BIND: usize = 0xE;
const BUF_MEM_FLAGS: usize = 0x10;
const BUF_MEMORY: usize = 0x18;
/// The creation's initial data: +0 a source (none: no initial data), +0x10 memory to make the buffer at (none: the
/// creation allocates).
const INIT_SOURCE: usize = 0;
const INIT_MEMORY: usize = 0x10;
/// The lock (64 bytes): +0 the pointer, +0x18 the size (four bytes), +0x30 the resource, +0x3C the mode (a byte).
const LOCK_PTR: usize = 0;
const LOCK_SIZE: usize = 0x18;
const LOCK_RESOURCE: usize = 0x30;
const LOCK_MODE: usize = 0x3C;
/// The parts a release gives back: +0x10 cpu_kind (a byte), +0x18 the memory (0 if the buffer did not own it).
const PARTS_CPU_KIND: usize = 0x10;
const PARTS_MEMORY: usize = 0x18;

/// A value of `T` at `at`, any alignment.
///
/// # Safety
/// `at` is readable for `T`.
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by the caller.
    unsafe { (at as *const T).read_unaligned() }
}

/// The buffer object at `buf` as it is now.
///
/// # Safety
/// `buf` is a live buffer object of the title's.
unsafe fn resource_at(buf: usize) -> Resource {
    // SAFETY: the object's header, by the caller.
    unsafe {
        let count = get::<u32>(buf + BUF_COUNT) as usize;
        let stride = usize::from(get::<u16>(buf + BUF_STRIDE) & 0xFFF);
        Resource {
            mem_flags: get::<u16>(buf + BUF_MEM_FLAGS),
            bind: get::<u16>(buf + BUF_BIND),
            memory: get::<u64>(buf + BUF_MEMORY) as usize,
            len: count * stride,
        }
    }
}

/// What a creation's initial data says: whether the creation allocates the memory, and whether it copies initial
/// data in.
///
/// # Safety
/// `init` is null or the title's initial data, live.
unsafe fn init_says(init: usize) -> (bool, bool) {
    if init == 0 {
        return (true, false);
    }
    // SAFETY: by the caller.
    unsafe { (get::<u64>(init + INIT_MEMORY) == 0, get::<u64>(init + INIT_SOURCE) != 0) }
}

/// The title's lock at `lock` as it is now.
///
/// # Safety
/// `lock` is a live lock of the title's; its resource, if not null, is live too.
unsafe fn lock_at(lock: usize) -> Lock {
    // SAFETY: the lock's 64 bytes and its resource, by the caller.
    unsafe {
        let resource = get::<u64>(lock + LOCK_RESOURCE) as usize;
        Lock {
            ptr: get::<u64>(lock + LOCK_PTR) as usize,
            size: get::<u32>(lock + LOCK_SIZE) as usize,
            mode: get::<u8>(lock + LOCK_MODE),
            resource: (resource != 0).then(|| resource_at(resource)),
        }
    }
}

// ----- Switches -----

/// The parts on for this run, read once: a class's events are acted on if its switch is `1`, `VICTORY_LARP=1`, or
/// (`VICTORY_FINALS`, `VICTORY_BUFOBJ`) `VICTORY_AB` turns it; whether host copies pass over its ranges goes by the
/// switch now (`crate::finals::class_now`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Switches {
    wcheap: bool,
    objects: bool,
    taken: bool,
}

impl Switches {
    fn now() -> Switches {
        static S: OnceLock<Switches> = OnceLock::new();
        *S.get_or_init(|| Switches {
            wcheap: turned("VICTORY_FINALS") || once("VICTORY_FINALS"),
            objects: turned("VICTORY_BUFOBJ") || once("VICTORY_BUFOBJ"),
            taken: once("VICTORY_TAKEN_RINGS"),
        })
    }
}

/// Whether `VICTORY_AB` turns `name` (diagnostics builds).
fn turned(name: &str) -> bool {
    #[cfg(feature = "diagnostics")]
    {
        crate::ab::bit(name).is_some()
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = name;
        false
    }
}

/// Whether the part `name` is on ([`crate::switch::part`]: its own `1` or `0`, then `VICTORY_LARP=1`, then
/// `VICTORY_ARCH=new`).
fn once(name: &str) -> bool {
    crate::switch::part(name)
}

// ----- The loader's hooks -----

static HOOKED: AtomicBool = AtomicBool::new(false);

/// The loader placed the hooks (victory-loader `finals`): the events are told from now on.
pub fn hooked() {
    HOOKED.store(true, Relaxed);
    let s = Switches::now();
    tracing::info!(
        write_combined_heap = s.wcheap,
        buffer_objects = s.objects,
        taken = s.taken,
        "finals: the title's buffer creation, lock, unlock and releases hooked (larp port)"
    );
}

/// Whether the loader placed the hooks.
#[inline]
pub(crate) fn is_hooked() -> bool {
    HOOKED.load(Relaxed)
}

// ----- The heaps -----

/// How the title reserves its write-combined heap: `XMemVirtualAlloc(0, size, MEM_COMMIT | MEM_RESERVE | 2 MiB
/// pages, 0x283, 0x2404)`, the kind, the flags and the protection as asked; no other of its calls passes these three
/// (larp's `regions.rs`).
const WC_HEAP: (u32, u64, u32) = (0x2000_3000, 0x283, 0x2404);
/// The console's "GPU coherent" label in a reservation's protection: the title's coherent heaps (flags 0x183,
/// protection 0x22004), from which buffers with cpu_kind 2 or 3 are allocated.
const GPU_COHERENT: u32 = 0x2_0000;

static WC_HEAPS: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());
static ANY_WC_HEAP: AtomicBool = AtomicBool::new(false);
static COHERENT: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());
static ANY_COHERENT: AtomicBool = AtomicBool::new(false);

/// Which of the two kinds of heap a reservation with these arguments is: the write-combined heap's, one labelled
/// GPU coherent.
fn heap_kind(kind: u32, flags: u64, protect: u32) -> (bool, bool) {
    ((kind, flags, protect) == WC_HEAP, protect & GPU_COHERENT != 0)
}

/// Whether all of `[at, at + len)` lies in one of `ranges` (`len` 0: the byte at `at`).
fn holds(ranges: &[(usize, usize)], at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    ranges.iter().any(|&(base, n)| base <= at && end <= base + n)
}

/// Whether any of `[at, at + len)` lies in one of `ranges`.
fn meets(ranges: &[(usize, usize)], at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    ranges.iter().any(|&(base, n)| base < end && at < base + n)
}

/// `[base, base + len)` noted in `ranges` (once).
fn note(ranges: &RwLock<Vec<(usize, usize)>>, any: &AtomicBool, base: usize, len: usize) {
    let mut all = ranges.write().unwrap_or_else(|e| e.into_inner());
    if holds(&all, base, len) {
        return;
    }
    all.push((base, len));
    any.store(true, Relaxed);
}

/// The title reserved `[base, base + len)` with these arguments of `XMemVirtualAlloc` (the kind, flags and
/// protection as it asked): noted if it is the write-combined heap or a coherent heap, while the hooks are placed.
pub fn title_reserved(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    if !is_hooked() || base == 0 || len == 0 {
        return;
    }
    reserved(base, len, kind, flags, protect);
}

fn reserved(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    let (wc, coherent) = heap_kind(kind, flags, protect);
    if wc {
        note(&WC_HEAPS, &ANY_WC_HEAP, base, len);
        tracing::info!(base = format_args!("{base:#x}"), mb = len >> 20, "finals: the write-combined heap's reservation");
    }
    if coherent {
        note(&COHERENT, &ANY_COHERENT, base, len);
    }
}

/// Whether all of `[at, at + len)` lies in the write-combined heap (`len` 0: the byte at `at`).
pub(crate) fn in_wc_heap(at: usize, len: usize) -> bool {
    ANY_WC_HEAP.load(Relaxed) && holds(&WC_HEAPS.read().unwrap_or_else(|e| e.into_inner()), at, len)
}

/// Whether any of `[at, at + len)` lies in the write-combined heap.
fn meets_wc_heap(at: usize, len: usize) -> bool {
    ANY_WC_HEAP.load(Relaxed) && meets(&WC_HEAPS.read().unwrap_or_else(|e| e.into_inner()), at, len)
}

/// Whether all of `[at, at + len)` lies in one reservation labelled GPU coherent.
pub(crate) fn in_coherent(at: usize, len: usize) -> bool {
    ANY_COHERENT.load(Relaxed) && holds(&COHERENT.read().unwrap_or_else(|e| e.into_inner()), at, len)
}

// ----- Creations -----

/// What the title's creation of a buffer under way on this thread says, and what the layer registered inside it.
#[derive(Clone, Copy, Debug)]
struct Creating {
    bind: u16,
    mem_flags: u16,
    /// The creation allocates the memory.
    allocates: bool,
    initial_data: bool,
    /// Inside the ring fill: a ring member.
    ring: bool,
    /// Inside a maker of rings whose members are taken.
    taken_ring: bool,
    /// Inside a maker of rings whose members are buffer objects.
    object_ring: bool,
    /// The resource the layer registered inside it: (start, bytes), and whether it was taken.
    registered: Option<(usize, usize, bool)>,
}

thread_local! {
    static CREATING: Cell<Option<Creating>> = const { Cell::new(None) };
    static RING_DEPTH: Cell<u32> = const { Cell::new(0) };
    static TAKEN_RING_DEPTH: Cell<u32> = const { Cell::new(0) };
    static OBJECT_RING_DEPTH: Cell<u32> = const { Cell::new(0) };
}

fn depth(cell: &'static std::thread::LocalKey<Cell<u32>>, entering: bool) {
    cell.with(|d| d.set(if entering { d.get() + 1 } else { d.get().saturating_sub(1) }));
}

/// The title's ring fill begins (`entering`) or ends on this thread: the buffers made between are ring members.
pub fn ring_filling(entering: bool) {
    depth(&RING_DEPTH, entering);
}

/// A maker of rings whose members are taken begins or ends on this thread.
pub fn taken_rings_making(entering: bool) {
    depth(&TAKEN_RING_DEPTH, entering);
}

/// A maker of rings whose members are buffer objects (the rec64 ring) begins or ends on this thread.
pub fn object_rings_making(entering: bool) {
    depth(&OBJECT_RING_DEPTH, entering);
}

/// The bind the class's rules are asked with for `c`: a member of a ring made inside the rec64 ring's maker without
/// its copy-destination bit (0x100), which no GPU write of the title's uses on it.
fn class_bind(c: &Creating) -> u16 {
    if c.object_ring && c.bind & 0x80 == 0 { c.bind & !0x100 } else { c.bind }
}

/// The title's buffer creation at `buf` with initial data `init` is about to run (`done` `None`), or returned
/// (`Some(ok)`).
///
/// # Safety
/// `buf` is the live buffer object the title passed, `init` null or its live initial data.
pub unsafe fn create(buf: usize, init: usize, done: Option<bool>) {
    // SAFETY: by the caller.
    let resource = unsafe { resource_at(buf) };
    match done {
        None => {
            // SAFETY: by the caller.
            let (allocates, initial_data) = unsafe { init_says(init) };
            creating(resource.bind, resource.mem_flags, allocates, initial_data);
        }
        Some(ok) => {
            let s = Switches::now();
            if ok {
                created(resource, s);
            }
            create_ended(ok);
        }
    }
}

/// A creation for a buffer with these bind flags and mem_flags is about to run on this thread.
fn creating(bind: u16, mem_flags: u16, allocates: bool, initial_data: bool) {
    let ring = RING_DEPTH.with(Cell::get) > 0;
    CREATING.with(|c| {
        c.set(Some(Creating {
            bind,
            mem_flags,
            allocates,
            initial_data,
            ring,
            taken_ring: ring && TAKEN_RING_DEPTH.with(Cell::get) > 0,
            object_ring: ring && OBJECT_RING_DEPTH.with(Cell::get) > 0,
            registered: None,
        }))
    });
}

/// Why a candidate of the creation under way is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Left {
    /// A member of a ring whose members are not taken.
    Ring = 0,
    /// A readback ring.
    Readback = 1,
    /// Its range is taken in part already.
    Overlap = 2,
}

/// The layer registers a buffer resource over `[start, start + len)` (`crate::shadow::register`): if it is inside
/// the title's creation on this thread, it is noted; and taken, if it is a buffer the GPU writes (see the file).
pub(crate) fn registering(start: usize, len: usize) {
    if !is_hooked() {
        return;
    }
    registering_with(start, len, Switches::now());
}

fn registering_with(start: usize, len: usize, s: Switches) {
    let Some(mut c) = CREATING.with(Cell::get) else { return };
    if c.registered.is_some() {
        return;
    }
    // (Build plan part A4: a readback object is the card's from here on, copied back at the title's read locks,
    // `crate::copyback`; one load without the part.)
    let readback = crate::copyback::is_readback(
        c.allocates,
        bufobj::gpu_write_bind(class_bind(&c)),
        c.mem_flags,
        in_wc_heap(start, len) || in_coherent(start, len),
    );
    if crate::copyback::registering(start, len, readback) {
        c.registered = Some((start, len, true));
        CREATING.with(|cell| cell.set(Some(c)));
        return;
    }
    let candidate = s.taken
        && c.allocates
        && len > 0
        && bufobj::gpu_write_bind(class_bind(&c))
        && c.mem_flags & 3 <= 1
        && c.mem_flags & 0x1F80 != 0x980
        && in_wc_heap(start, len);
    let left = if !candidate {
        None
    } else if c.ring && !c.taken_ring {
        Some(Left::Ring)
    } else if (c.mem_flags >> 3) & 2 != 0 {
        Some(Left::Readback)
    } else if !finals::take(start, len) {
        Some(Left::Overlap)
    } else {
        None
    };
    if let Some(why) = left {
        add(LEFT + why as usize, 1);
    }
    c.registered = Some((start, len, candidate && left.is_none()));
    CREATING.with(|cell| cell.set(Some(c)));
}

/// The creation on this thread returned true for `resource`.
fn created(resource: Resource, s: Switches) {
    let c = CREATING.with(Cell::get);
    let allocates = c.map_or(resource.mem_flags & 4 != 0, |c| c.allocates);
    if allocates {
        created_owned(resource, c, s);
    } else {
        created_borrowed(resource, c, s);
    }
}

/// A creation that allocated `resource`'s memory returned true.
fn created_owned(resource: Resource, c: Option<Creating>, s: Switches) {
    let (memory, len) = (resource.memory, resource.len);
    let Some(end) = memory.checked_add(len).filter(|_| memory != 0 && len > 0) else { return };
    // A fresh allocation: nothing there is final any more (a range there was another buffer's, whose release ended
    // it; counted, expected 0), and takes over it are stale.
    finals::end(memory, end, Ended::Allocated);
    let mine = c.and_then(|c| c.registered).filter(|r| r.2).map(|r| r.0);
    stale_takes(memory, len, mine);
    let Some(c) = c else {
        bufobj::allocated_over(memory, len);
        return;
    };
    let taken = mine.is_some();
    // A buffer object (either heap): final from now on, its range the resource's the layer registered if any.
    if s.objects && !taken && !resource.texture() {
        let (start, n) = c.registered.filter(|r| r.0 == memory && r.1 > 0).map_or((memory, len), |r| (r.0, r.1));
        match bufobj::decide(class_bind(&c), c.mem_flags, in_wc_heap(start, n), in_coherent(start, n)) {
            Ok(heap) => {
                bufobj::created(&bufobj::Object::new(start, n, c.bind, c.mem_flags, heap, false));
                return;
            }
            Err(why) => {
                if in_wc_heap(memory, 0) || in_coherent(memory, 0) {
                    bufobj::left_out(why);
                }
            }
        }
    }
    bufobj::allocated_over(memory, len);
    // A taken buffer's range was made at its registration.
    if taken || !s.wcheap || !resource.owned_here() || !in_wc_heap(memory, len) {
        return;
    }
    if c.initial_data {
        finals::make(Class::WcHeap, memory, end, memory, "a creation with initial data");
        add(CREATE_FINAL, 1);
        add(CREATE_FINAL_BYTES, len as u64);
    }
}

/// A creation on borrowed memory (the caller's) returned true for `resource`: with the memory starting in one of
/// the two heaps, a buffer object by the class's rule and two more (`crate::bufobj`).
fn created_borrowed(resource: Resource, c: Option<Creating>, s: Switches) {
    let (start, len) = (resource.memory, resource.len);
    if !s.objects || start == 0 || len == 0 || resource.texture() || !(in_wc_heap(start, 0) || in_coherent(start, 0)) {
        return;
    }
    let Some(c) = c else { return };
    let decided = if c.registered.is_some() {
        Err(bufobj::Out::Api)
    } else {
        bufobj::decide(class_bind(&c), c.mem_flags, in_wc_heap(start, len), in_coherent(start, len)).and_then(|heap| {
            if crate::shadow::meets_registered(start as u64, len as u64) || bufobj::meets(start, len) {
                Err(bufobj::Out::Over)
            } else {
                Ok(heap)
            }
        })
    };
    match decided {
        Ok(heap) => {
            if !bufobj::created_borrowed(&bufobj::Object::new(start, len, c.bind, c.mem_flags, heap, true)) {
                bufobj::borrowed_out(bufobj::Out::Over);
            }
        }
        Err(why) => bufobj::borrowed_out(why),
    }
}

/// The creation on this thread returned (`ok`: it succeeded): a take inside one that failed is given back.
fn create_ended(ok: bool) {
    let Some(c) = CREATING.with(Cell::take) else { return };
    if let Some((start, len, true)) = c.registered {
        if ok {
            let ring = usize::from(c.ring);
            add(TAKEN + ring, 1);
            add(TAKEN_BYTES + ring, len as u64);
        } else {
            finals::untake(start, Ended::Failed);
            crate::copyback::released(start);
            add(FAILED, 1);
        }
    }
}

/// Creations over a taken buffer whose release was not seen, since the start (expected 0).
static STALE_TAKES: AtomicU64 = AtomicU64::new(0);

/// At a creation that allocated `[memory, memory + len)`: takes over it other than its own (`mine`) are ones whose
/// release was not seen, the memory handed out again: given back (counted, said once).
fn stale_takes(memory: usize, len: usize, mine: Option<usize>) {
    for start in finals::taken_meeting(memory, len) {
        if Some(start) == mine {
            continue;
        }
        finals::untake(start, Ended::Allocated);
        if STALE_TAKES.fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                taken = format_args!("{start:#x}"),
                memory = format_args!("{memory:#x}"),
                len,
                "finals: a buffer was created over a buffer the GPU owns whose release was not seen: the old one is \
                 given back (said once; counted)"
            );
        }
    }
}

// ----- Locks and releases -----

/// A write lock seen open, by its pointer.
struct Open {
    end: usize,
    /// Locks opened on the range and not yet unlocked.
    openers: u32,
}

static OPEN: Mutex<BTreeMap<usize, Open>> = Mutex::new(BTreeMap::new());

fn open() -> std::sync::MutexGuard<'static, BTreeMap<usize, Open>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a write lock seen open shares a byte with `[from, to)` (the check of the taken buffers).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn lock_open_over(from: usize, to: usize) -> bool {
    open().range(..to).any(|(_, o)| o.end > from)
}

/// Read locks on taken buffers since the start (expected 0).
static READ_LOCKS_TAKEN: AtomicU64 = AtomicU64::new(0);

/// The title's lock at `lock` succeeded.
///
/// # Safety
/// `lock` is the live lock the title passed; its resource, if not null, is live.
pub unsafe fn locked(lock: usize) {
    // SAFETY: by the caller.
    locked_with(unsafe { lock_at(lock) }, Switches::now());
}

fn locked_with(lock: Lock, s: Switches) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }
    let end = lock.ptr.saturating_add(lock.size);
    // A buffer object of the class: a read lock takes it out (the CPU reads GPU output there); a write lock ends its
    // range until its close.
    if s.objects
        && let Some(object) = bufobj::lock_object(lock.resource.map(|r| r.memory), lock.ptr)
    {
        if lock.mode == 1 {
            object.leave(bufobj::Leave::ReadLock);
        } else {
            bufobj::lock_opened(&object);
            finals::end(lock.ptr, end, Ended::LockOpened);
        }
        return;
    }
    if lock.mode == 1 {
        // (Build plan part A4: a readback object's bytes are copied back first, `crate::copyback`.)
        if lock.resource.is_some_and(|r| crate::copyback::read_locked(r.memory, r.len)) {
            return;
        }
        // A read lock on a buffer the GPU owns: the title reads GPU output that title memory does not hold.
        if let Some(resource) = lock.resource
            && resource.len > 0
            && finals::in_taken(resource.memory, resource.len)
            && READ_LOCKS_TAKEN.fetch_add(1, Relaxed) == 0
        {
            tracing::warn!(
                memory = format_args!("{:#x}", resource.memory),
                len = resource.len,
                bind = format_args!("{:#x}", resource.bind),
                "finals: a read lock on a buffer the GPU owns: the title reads GPU output that title memory does not \
                 hold (said once; counted)"
            );
        }
        return;
    }
    // A lock that may write: what is final under it ends before the title has its pointer.
    finals::end(lock.ptr, end, Ended::LockOpened);
    if !(s.wcheap || s.taken) || !meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    add(LOCKS, 1);
    let mut open = open();
    let entry = open.entry(lock.ptr).or_insert(Open { end, openers: 0 });
    entry.end = entry.end.max(end);
    entry.openers += 1;
}

/// Why an unlock in the heap made nothing final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum NotFinal {
    /// No lock was seen open at its pointer.
    NoLock = 0,
    /// Another lock on the range is still open.
    StillOpen = 1,
    /// Not a write lock (mode other than 2).
    NotWrite = 2,
    /// A texture.
    Texture = 3,
    /// Not memory the buffer owns from this heap, or the range lies outside the buffer or the heap.
    NotOwned = 4,
}

const NOT_FINALS: usize = 5;
const NOT_FINAL_WORDS: [&str; NOT_FINALS] =
    ["no lock seen", "another lock open", "not a write lock", "a texture", "not a buffer of the heap"];

/// The title's unlock at `lock` is about to run: the end of a write window.
///
/// # Safety
/// `lock` is the live lock the title passed; its resource, if not null, is live.
pub unsafe fn unlocking(lock: usize) {
    // SAFETY: by the caller.
    unlocking_with(unsafe { lock_at(lock) }, Switches::now());
}

fn unlocking_with(lock: Lock, s: Switches) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }
    // (Build plan part A3: a lock that may write a texture closes, an event of its memory, `crate::texevents`.)
    if lock.mode != 1
        && let Some(r) = lock.resource
        && r.texture()
    {
        crate::texevents::written(lock.ptr, lock.size, crate::texevents::Event::LockClosed);
    }
    // (Build plan part A4: a processor write into a readback object under its read lock goes up, `crate::copyback`.)
    if lock.mode == 1
        && let Some(r) = lock.resource
    {
        crate::copyback::read_unlocking(r.memory, r.len);
    }
    // A buffer object of the class: the whole object is final again once no write lock on it is open, whether this
    // lock's opening was seen or not.
    if lock.mode != 1
        && s.objects
        && let Some(object) = bufobj::lock_object(lock.resource.map(|r| r.memory), lock.ptr)
    {
        bufobj::lock_closing(&object);
        return;
    }
    let Some(resource) = lock.resource else { return };
    if !meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    let seen = {
        let mut open = open();
        match open.get_mut(&lock.ptr) {
            None => None,
            Some(entry) => {
                entry.openers = entry.openers.saturating_sub(1);
                let last = entry.openers == 0;
                if last {
                    open.remove(&lock.ptr);
                }
                Some(last)
            }
        }
    };
    // A taken buffer: no final range; the whole buffer goes up from title memory at its copy's next refresh.
    if seen.is_some() && lock.mode != 1 && s.taken && resource.len > 0 && finals::in_taken(resource.memory, resource.len)
    {
        if finals::taken_written(resource.memory) {
            add(TAKEN_UNLOCKS, 1);
        }
        return;
    }
    if !s.wcheap {
        return;
    }
    let (start, end) = (
        lock.ptr.max(resource.memory),
        lock.ptr.saturating_add(lock.size).min(resource.memory.saturating_add(resource.len)),
    );
    let why = match seen {
        None => Some(NotFinal::NoLock),
        Some(false) => Some(NotFinal::StillOpen),
        _ if lock.mode != 2 => Some(NotFinal::NotWrite),
        _ if resource.texture() => Some(NotFinal::Texture),
        _ if !resource.owned_here() || start >= end || !in_wc_heap(start, end - start) => Some(NotFinal::NotOwned),
        _ => None,
    };
    match why {
        Some(why) => add(NOT_FINAL + why as usize, 1),
        None => {
            finals::make(Class::WcHeap, start, end, resource.memory, "an unlock");
            add(UNLOCK_FINAL, 1);
            add(UNLOCK_FINAL_BYTES, (end - start) as u64);
        }
    }
}

/// The title's release of the parts at `parts` is about to give a buffer's memory back.
///
/// # Safety
/// `parts` is the live record the title passed.
pub unsafe fn parts_released(parts: usize) {
    // SAFETY: by the caller.
    let (memory, cpu_kind) = unsafe { (get::<u64>(parts + PARTS_MEMORY) as usize, get::<u8>(parts + PARTS_CPU_KIND)) };
    released(memory, cpu_kind);
}

/// The buffer memory at `memory` (cpu_kind `cpu_kind`) goes back to its heap: its object, its take and its final
/// ranges end.
fn released(memory: usize, cpu_kind: u8) {
    if memory == 0 {
        return;
    }
    // A buffer object (either heap): its entry goes; a readback object (either heap, build plan part A4) too.
    bufobj::released(memory);
    crate::copyback::released(memory);
    if cpu_kind > 1 {
        return;
    }
    if finals::untake(memory, Ended::Released) {
        add(TAKEN_RELEASED, 1);
    }
    finals::end_origin(Class::WcHeap, memory, Ended::Released);
    add(RELEASES, 1);
}

/// The title's release of the buffer object at `buf` is about to run: a buffer on borrowed memory (the release of
/// its parts is not told of it) lets its object go.
///
/// # Safety
/// `buf` is the live buffer object the title passed.
pub unsafe fn buffer_releasing(buf: usize) {
    // SAFETY: by the caller.
    let resource = unsafe { resource_at(buf) };
    if resource.memory == 0 || resource.mem_flags & 4 != 0 {
        return;
    }
    bufobj::released_borrowed(resource.memory);
}

// ----- Counts -----

const LOCKS: usize = 0;
const UNLOCK_FINAL: usize = 1;
const UNLOCK_FINAL_BYTES: usize = 2;
const NOT_FINAL: usize = 3;
const CREATE_FINAL: usize = NOT_FINAL + NOT_FINALS;
const CREATE_FINAL_BYTES: usize = CREATE_FINAL + 1;
const RELEASES: usize = CREATE_FINAL_BYTES + 1;
/// Taken buffers: buffers that are no ring member, ring members of the taken rings; then their bytes.
const TAKEN: usize = RELEASES + 1;
const TAKEN_BYTES: usize = TAKEN + 2;
/// Candidates left to title memory, by `Left`.
const LEFT: usize = TAKEN_BYTES + 2;
const FAILED: usize = LEFT + 3;
const TAKEN_UNLOCKS: usize = FAILED + 1;
const TAKEN_RELEASED: usize = TAKEN_UNLOCKS + 1;
const N: usize = TAKEN_RELEASED + 1;

static FRAME: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(what: usize, n: u64) {
    FRAME[what].fetch_add(n, Relaxed);
}

/// The heap's line from `c` (the counts over `frames` frames), the write locks open now and the counts since the
/// start.
fn line_of(c: &[u64; N], open: usize, read_locks_taken: u64, stale_takes: u64, frames: u64) -> String {
    let f = frames.max(1) as f64;
    let per = |i: usize| c[i] as f64 / f;
    let mb = |i: usize| c[i] as f64 / 1e6 / f;
    let not: Vec<String> =
        (0..NOT_FINALS).map(|i| format!("{} {:.1}", NOT_FINAL_WORDS[i], per(NOT_FINAL + i))).collect();
    format!(
        "write-combined heap events (VICTORY_FINALS, VICTORY_TAKEN_RINGS), per frame: write locks opened {:.1}, {} \
         open now; made final by an unlock {:.1} ({:.2} MB), by a creation with initial data {:.1} ({:.2} MB); unlocks \
         that made nothing final: {}; releases {:.1}; taken (the card's only): buffers with a GPU-write bind {:.2} \
         ({:.3} MB), members of the taken rings {:.2} ({:.3} MB); left to title memory: other ring members {:.2}, \
         readback rings {:.2}, over a taken range {:.2}; taken buffers sent up whole at a write lock's close {:.1}, \
         released {:.2}, creations that failed {:.2}; since the start {} read locks on taken buffers (expected 0), {} \
         creations over a taken buffer whose release was not seen (expected 0)",
        per(LOCKS),
        open,
        per(UNLOCK_FINAL),
        mb(UNLOCK_FINAL_BYTES),
        per(CREATE_FINAL),
        mb(CREATE_FINAL_BYTES),
        not.join(", "),
        per(RELEASES),
        per(TAKEN),
        mb(TAKEN_BYTES),
        per(TAKEN + 1),
        mb(TAKEN_BYTES + 1),
        per(LEFT + Left::Ring as usize),
        per(LEFT + Left::Readback as usize),
        per(LEFT + Left::Overlap as usize),
        per(TAKEN_UNLOCKS),
        per(TAKEN_RELEASED),
        per(FAILED),
        read_locks_taken,
        stale_takes,
    )
}

/// The heap's line, from the counts since the last (`crate::finals::presented`).
pub(crate) fn line(frames: u64) -> String {
    let c: [u64; N] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
    line_of(&c, open().len(), READ_LOCKS_TAKEN.load(Relaxed), STALE_TAKES.load(Relaxed), frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A heap of the tests' own (addresses no other test uses), noted as the title's call would note it.
    fn heap(base: usize, len: usize) {
        reserved(base, len, WC_HEAP.0, WC_HEAP.1, WC_HEAP.2);
    }

    fn put<T>(bytes: &mut [u8], at: usize, value: T) {
        assert!(at + size_of::<T>() <= bytes.len());
        // SAFETY: inside the test's buffer (checked above).
        unsafe { (bytes.as_mut_ptr().add(at) as *mut T).write_unaligned(value) };
    }

    #[test]
    fn the_title_structures_are_read_as_the_table_lays_them_out() {
        let mut buf = [0u8; 0x40];
        put(&mut buf, BUF_COUNT, 24_000u32);
        put(&mut buf, BUF_STRIDE, 0xF040u16);
        put(&mut buf, BUF_BIND, 0x108u16);
        put(&mut buf, BUF_MEM_FLAGS, 0x15u16);
        put(&mut buf, BUF_MEMORY, 0x2_3456_7000u64);
        // SAFETY: our buffer holds the header.
        let r = unsafe { resource_at(buf.as_ptr() as usize) };
        assert_eq!(r, Resource { mem_flags: 0x15, bind: 0x108, memory: 0x2_3456_7000, len: 24_000 * 0x40 });
        let mut lock = [0u8; 0x40];
        put(&mut lock, LOCK_PTR, 0x2_3456_7100u64);
        put(&mut lock, LOCK_SIZE, 0x1_0000_0200u64);
        put(&mut lock, LOCK_RESOURCE, buf.as_ptr() as u64);
        put(&mut lock, LOCK_MODE, 2u8);
        // SAFETY: our lock and buffer.
        let l = unsafe { lock_at(lock.as_ptr() as usize) };
        assert_eq!(l, Lock { ptr: 0x2_3456_7100, size: 0x200, mode: 2, resource: Some(r) }, "the size is four bytes");
        put(&mut lock, LOCK_RESOURCE, 0u64);
        // SAFETY: as above.
        assert_eq!(unsafe { lock_at(lock.as_ptr() as usize) }.resource, None);
        let mut init = [0u8; 0x18];
        // SAFETY: null, and our record.
        assert_eq!(unsafe { init_says(0) }, (true, false), "no record: allocated, no data");
        assert_eq!(unsafe { init_says(init.as_ptr() as usize) }, (true, false));
        put(&mut init, INIT_SOURCE, 0x1000u64);
        assert_eq!(unsafe { init_says(init.as_ptr() as usize) }, (true, true));
        put(&mut init, INIT_MEMORY, 0x2000u64);
        assert_eq!(unsafe { init_says(init.as_ptr() as usize) }, (false, true), "the caller's memory");
    }

    #[test]
    fn the_heaps_are_known_by_the_title_reservation_arguments() {
        assert_eq!(heap_kind(0x2000_3000, 0x283, 0x2404), (true, false));
        assert_eq!(heap_kind(0x2000_3000, 0x183, 0x2_2004), (false, true));
        assert_eq!(heap_kind(0x2040_2000, 0x23, 0x2404), (false, false), "the alias pool is neither");
        assert_eq!(heap_kind(0x2000_3000, 0x283, 0x2004), (false, false));
        let ranges = [(0x1000, 0x1000)];
        assert!(holds(&ranges, 0x1000, 0x1000) && holds(&ranges, 0x1fff, 0));
        assert!(!holds(&ranges, 0x1800, 0x1000) && meets(&ranges, 0x1800, 0x1000));
        assert!(!meets(&ranges, 0x2000, 0x10) && !meets(&ranges, 0x800, 0x800));
    }

    fn creation(bind: u16, mem_flags: u16, initial_data: bool) {
        creating(bind, mem_flags, true, initial_data);
    }

    fn resource(memory: usize, len: usize, bind: u16, mem_flags: u16) -> Resource {
        Resource { mem_flags: mem_flags | 4, bind, memory, len }
    }

    fn lock(ptr: usize, size: usize, mode: u8, r: Resource) -> Lock {
        Lock { ptr, size, mode, resource: Some(r) }
    }

    /// The write-combined heap's buffers: final at a creation with initial data and at the close of the last write
    /// lock seen open, ended by the next write lock and by the release; not final where the lock was not seen, or
    /// another is still open, or it was not a write lock (negative controls).
    #[test]
    fn a_heap_buffer_is_final_between_its_write_windows() {
        let base = 0x7b00_0000_0000usize;
        heap(base, 64 << 20);
        let s = Switches { wcheap: true, objects: false, taken: false };
        let at = base + 0x10_0000;
        let r = resource(at, 0x2000, 0x8, 0x8);
        creation(0x8, 0x8, true);
        created(r, s);
        create_ended(true);
        let first = finals::shared_generation_at(at).expect("final from its creation with initial data");
        locked_with(lock(at, 0x2000, 2, r), s);
        assert!(finals::shared_generation_at(at).is_none(), "a write lock ends it");
        locked_with(lock(at, 0x2000, 2, r), s);
        unlocking_with(lock(at, 0x2000, 2, r), s);
        assert!(finals::shared_generation_at(at).is_none(), "another lock is still open");
        unlocking_with(lock(at, 0x2000, 2, r), s);
        assert!(finals::shared_generation_at(at).is_some_and(|g| g != first), "final at the last close");
        locked_with(lock(at, 0x2000, 2, r), s);
        unlocking_with(lock(at, 0x2000, 4, r), s);
        assert!(finals::shared_generation_at(at).is_none(), "a discard is not a write lock");
        unlocking_with(lock(at, 0x2000, 2, r), s);
        assert!(finals::shared_generation_at(at).is_none(), "no lock seen open");
        // A read lock ends nothing.
        locked_with(lock(at, 0x2000, 2, r), s);
        unlocking_with(lock(at, 0x2000, 2, r), s);
        locked_with(lock(at, 0x2000, 1, r), s);
        assert!(finals::shared_generation_at(at).is_some());
        released(at, 0);
        assert!(finals::shared_generation_at(at).is_none(), "released");
        // Outside the heap nothing is final.
        let far = resource(0x7b80_0000_0000, 0x1000, 0x8, 0x8);
        locked_with(lock(far.memory, 0x1000, 2, far), s);
        unlocking_with(lock(far.memory, 0x1000, 2, far), s);
        assert!(finals::shared_generation_at(far.memory).is_none());
    }

    /// A buffer the GPU writes is taken at its registration inside the creation, sent up again at each write lock's
    /// close, and given back at its release; a ring member is taken only inside a taken-ring maker, and nothing is
    /// taken with the class off (negative controls).
    #[test]
    fn a_buffer_the_gpu_writes_is_taken_from_its_creation_to_its_release() {
        // (The build plan's copy-back off: a readback ring is not taken; with it on, `readback_objects_...` below.)
        crate::copyback::on_in_test(Some(false));
        let base = 0x7b10_0000_0000usize;
        heap(base, 64 << 20);
        let s = Switches { wcheap: true, objects: true, taken: true };
        let at = base + 0x20_0000;
        let r = resource(at, 0x4000, 0x88, 0x8);
        creation(0x88, 0x8, false);
        registering_with(at, 0x4000, s);
        created(r, s);
        create_ended(true);
        assert!(finals::taken_exact(at, 0x4000) && finals::in_taken(at + 8, 8));
        assert!(finals::shared_generation_at(at).is_none(), "neither final nor an object");
        let first = finals::taken_generation_at(at).unwrap();
        locked_with(lock(at, 0x4000, 2, r), s);
        assert_eq!(finals::taken_generation_at(at), Some(first), "a write lock does not end a take");
        unlocking_with(lock(at, 0x4000, 2, r), s);
        assert_ne!(finals::taken_generation_at(at), Some(first), "sent up whole at the close");
        released(at, 0);
        assert!(!finals::in_taken(at, 1));

        // A ring member outside the taken-ring makers stays with title memory; inside one it is taken.
        let member = base + 0x30_0000;
        ring_filling(true);
        creation(0x88, 0x8, false);
        registering_with(member, 0x1000, s);
        create_ended(true);
        assert!(!finals::in_taken(member, 1));
        taken_rings_making(true);
        creation(0x88, 0x8, false);
        registering_with(member, 0x1000, s);
        create_ended(true);
        taken_rings_making(false);
        ring_filling(false);
        assert!(finals::in_taken(member, 1));
        released(member, 1);
        // A readback ring, and the class off, take nothing; a creation that failed gives its take back.
        creation(0x88, 2 << 3, false);
        registering_with(member, 0x1000, s);
        create_ended(true);
        assert!(!finals::in_taken(member, 1), "a readback ring");
        creation(0x88, 0x8, false);
        registering_with(member, 0x1000, Switches { taken: false, ..s });
        create_ended(true);
        assert!(!finals::in_taken(member, 1), "the class off");
        creation(0x88, 0x8, false);
        registering_with(member, 0x1000, s);
        assert!(finals::in_taken(member, 1));
        create_ended(false);
        assert!(!finals::in_taken(member, 1), "the failed creation's take given back");
        crate::copyback::on_in_test(None);
    }

    /// Build plan part A4 (`VICTORY_COPYBACK`): a readback ring's member, in either heap, is the card's from its
    /// creation (taken whatever `VICTORY_TAKEN_RINGS` says) and goes at its release; its read lock is the copy-back's
    /// (nothing written yet: nothing to copy).
    #[test]
    fn readback_objects_are_the_cards_with_the_copy_back_on() {
        crate::copyback::on_in_test(Some(true));
        let base = 0x7b18_0000_0000usize;
        heap(base, 64 << 20);
        let coherent = 0x7b1c_0000_0000usize;
        reserved(coherent, 16 << 20, 0x2000_3000, 0x183, 0x2_2004);
        let s = Switches { wcheap: false, objects: false, taken: false };
        for (at, mem_flags) in [(base + 0x10_0000, 2 << 3), (coherent + 0x1000, 2 << 3 | 2)] {
            creation(0x88, mem_flags, false);
            registering_with(at, 0x1000, s);
            created(resource(at, 0x1000, 0x88, mem_flags), s);
            create_ended(true);
            assert!(finals::taken_exact(at, 0x1000), "{at:#x}: the card's");
            assert!(crate::copyback::read_locked(at, 0x1000), "{at:#x}: the read lock is the copy-back's");
            locked_with(lock(at, 0x1000, 1, resource(at, 0x1000, 0x88, mem_flags)), s);
            released(at, (mem_flags & 3) as u8);
            assert!(!finals::in_taken(at, 1), "{at:#x}: given back at its release");
            assert!(!crate::copyback::read_locked(at, 0x1000), "{at:#x}: no object any more");
        }
        // Negative control: a buffer without the readback mark is not one.
        let at = base + 0x20_0000;
        creation(0x88, 0x8, false);
        registering_with(at, 0x1000, s);
        create_ended(true);
        assert!(!finals::in_taken(at, 1));
        crate::copyback::on_in_test(None);
    }

    /// A buffer the CPU writes and the GPU reads, in the write-combined heap or a coherent one, is a buffer object
    /// whose bytes are final from its creation; the rec64 ring's members are, despite their copy-destination bind.
    #[test]
    fn cpu_written_buffers_are_buffer_objects() {
        let base = 0x7b20_0000_0000usize;
        heap(base, 64 << 20);
        let coherent = 0x7b28_0000_0000usize;
        reserved(coherent, 16 << 20, 0x2000_3000, 0x183, 0x2_2004);
        let s = Switches { wcheap: true, objects: true, taken: true };
        for (at, mem_flags) in [(base + 0x40_0000, 0x8), (coherent + 0x1000, 0xA)] {
            creation(0x8, mem_flags, false);
            registering_with(at, 0x100, s);
            created(resource(at, 0x100, 0x8, mem_flags), s);
            create_ended(true);
            assert!(finals::shared_generation_at(at).is_some(), "{at:#x}");
            assert!(bufobj::lock_object(Some(at), at).is_some());
            released(at, (mem_flags & 3) as u8);
            assert!(finals::shared_generation_at(at).is_none());
        }
        let member = base + 0x50_0000;
        ring_filling(true);
        object_rings_making(true);
        creation(0x108, 0x8, false);
        registering_with(member, 0x100, s);
        created(resource(member, 0x100, 0x108, 0x8), s);
        create_ended(true);
        object_rings_making(false);
        ring_filling(false);
        assert!(bufobj::lock_object(Some(member), member).is_some(), "a rec64 ring member is an object");
        assert!(!finals::in_taken(member, 1));
        released(member, 0);
        // Negative control: the same member outside the rec64 maker is a ring member left to title memory.
        ring_filling(true);
        creation(0x108, 0x8, false);
        registering_with(member, 0x100, s);
        created(resource(member, 0x100, 0x108, 0x8), s);
        create_ended(true);
        ring_filling(false);
        assert!(bufobj::lock_object(Some(member), member).is_none() && !finals::in_taken(member, 1));
    }

    #[test]
    fn the_line_says_the_heaps_events_per_frame() {
        let mut c = [0u64; N];
        c[UNLOCK_FINAL] = 3000;
        c[NOT_FINAL + NotFinal::NoLock as usize] = 300;
        c[TAKEN + 1] = 3;
        let text = line_of(&c, 2, 0, 0, 300);
        assert!(text.contains("2 open now; made final by an unlock 10.0"), "{text}");
        assert!(text.contains("no lock seen 1.0"), "{text}");
        assert!(text.contains("members of the taken rings 0.01"), "{text}");
    }
}
