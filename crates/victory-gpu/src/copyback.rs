//! Readback objects on tier 1, copied back at the title's read locks (build plan part A4, `VICTORY_COPYBACK`; off
//! unless the part is on: `crate::switch::part`, read once). Adapted from the larp project's
//! `crates/larp-gpu/src/copyback.rs` and `crates/larp-gpu/src/copyback/readbacks.rs` (GPL-3.0, as this program is).
//!
//! **The class.** The buffers the title creates with the readback mark (bit 2 of the GPU's kind, `(mem_flags >> 3)
//! & 2`) and a bind shaders or copies write through, in the write-combined heap or a coherent one: the members of
//! the readback rings the title's `gbuf_readback_create` makes. The card writes them (shaders through unordered-access
//! views, copies into the ring's write slot); the title marks the write at its recording, with a frame stamp and no
//! fence, and reads the member two or three frames later through a read lock (a lock of mode 1, which maps it for
//! reading). Larp's reading of this build (`copyback/readbacks.rs`).
//!
//! **Tier 1.** Each is the card's from its creation to its release: taken where the layer registers its resource
//! inside the title's creation (`crate::wcheap::registering`, `crate::finals::take`), so its host copy is the only
//! one: never brought up to date from title memory, never snapshotted, compared or landed (`crate::land` lands
//! nothing of it, [`crate::land::readback_lands`]). Without the part it is a plain buffer of the tracked path, as
//! before.
//!
//! **The copy-back.** Not behind each submission that writes it (larp's way: a copy in the writer's list, landed
//! when it has run), but at the title's read lock, where the bytes are read ([`read_locked`]):
//! 1. a read lock with no write since the last copy-back copies nothing (one copy-back per generation, [`Book`]);
//! 2. else it waits for every flight in the air that writes the object: the last submission whose lists declared a
//!    write into it, and every one before it, on either host queue (with part D5's compute queue the flights still
//!    land in the order they were sent, so the wait covers a writer on the compute queue too) (`crate::host::wait_finished`);
//! 3. the object's bytes are copied from its card copy into a readback buffer of ours on the layer's copy queue,
//!    never on the line, and the read lock waits on that queue's own fence (`crate::host::with_copy_queue_sync`);
//! 4. they go into title memory as a write of the layer's, and the title reads them.
//!
//! Such a copy-back is a submission of its own on the copy queue: it is not part of the writer's flight, which is
//! finished at its host fence without it (`crate::fence::ReadbackCopy`).
//!
//! **A write of the processor's.** One kind of readback object the title also writes on the processor, while it
//! holds the read lock (larp: the effects' triangle collection, whose records it copies in before the unlock); the
//! next card use reads them. So at a read lock's close title memory is compared with what the copy-back left there,
//! and where it differs the whole object goes up to the card at its next use, as a taken buffer's write lock's close
//! sends it (`crate::finals::taken_written`).
//!
//! **The address map.** An object's card copy is found by address as every buffer's is (`crate::shadow::peek`), and is
//! held in the address map (`crate::shadow::hold`, part B2) from its first write on the card to its release, on the
//! class's tier ([`recorded`]).
//!
//! **The texture half** ([`buffers`]): the textures the card writes and the title's processor reads (the ocean's
//! region maps, the water sets' targets and query items, the textures read through a read Map, the readback items
//! over such textures) have a readback buffer each that the title's readers read directly, brought up to date at the
//! title's reads on the copy queue in the same way; the front end replaces the water functions at their boundary
//! (victory-hle `copyback_front`). Left out of larp's: its diagnostics check of the read points (here the read points
//! copy).

pub mod buffers;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Whether the part is on for this run ([`crate::switch::part`], read once; `VICTORY_AB` does not turn it: an object
/// taken at its creation is the card's until its release).
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = ON_IN_TEST.get() {
        return on;
    }
    crate::larp_part_fixed!("VICTORY_COPYBACK")
}

#[cfg(test)]
thread_local! {
    /// [`on`] for this thread's tests, whatever the switches say; `None`: as they say.
    static ON_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For the tests of the title's events (`crate::wcheap`): [`on`] for this thread, whatever the switches say (a test
/// run under `VICTORY_ARCH=new` turns it on); `None`: as they say.
#[cfg(test)]
pub(crate) fn on_in_test(on: Option<bool>) {
    ON_IN_TEST.set(on);
}

/// Whether a buffer the title's creation makes is a readback object of the class (see the file): its creation
/// allocates its memory, its bind lets shaders or copies write it (`crate::bufobj::gpu_write_bind`), it carries the
/// readback mark, and it lies in the write-combined heap or a coherent one (`in_heaps`).
pub(crate) fn is_readback(allocates: bool, gpu_write_bind: bool, mem_flags: u16, in_heaps: bool) -> bool {
    allocates && gpu_write_bind && (mem_flags >> 3) & 2 != 0 && in_heaps
}

// ----- The book -----

/// A readback object as the book keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Object {
    len: usize,
    /// Moved by every submission whose lists declare a write into it.
    generation: u64,
    /// The generation the last copy-back left in title memory.
    copied: u64,
    /// The last submission (its number among those started) whose lists declared a write into it.
    writer: u64,
    /// The hash of title memory as the last copy-back left it; `None` before one.
    left: Option<[u8; 32]>,
}

/// What a read lock is to do ([`Book::read_lock`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) start: usize,
    pub(crate) len: usize,
    /// Wait until this submission and every one before it have finished.
    pub(crate) wait_for: u64,
    /// The generation the copy-back will leave.
    pub(crate) generation: u64,
}

/// The readback objects by start (they never overlap), and the writes lists have declared into them, by list, until
/// the list is submitted.
#[derive(Default)]
pub(crate) struct Book {
    objects: BTreeMap<usize, Object>,
    lists: HashMap<usize, Vec<usize>>,
}

impl Book {
    /// `[start, start + len)` is a readback object from now on; false, and nothing changes, if it meets one.
    pub(crate) fn registered(&mut self, start: usize, len: usize) -> bool {
        if len == 0 || self.meeting(start, len).is_some() {
            return false;
        }
        self.objects.insert(start, Object { len, generation: 0, copied: 0, writer: 0, left: None });
        true
    }

    /// The object at `start` is released; false if there is none.
    pub(crate) fn released(&mut self, start: usize) -> bool {
        self.objects.remove(&start).is_some()
    }

    /// The start of an object sharing a byte with `[at, at + len)`.
    fn meeting(&self, at: usize, len: usize) -> Option<usize> {
        let end = at.saturating_add(len.max(1));
        self.objects.range(..end).next_back().filter(|(start, o)| *start + o.len > at).map(|(start, _)| *start)
    }

    /// Whether `[at, at + len)` lies in an object: its start.
    pub(crate) fn holding(&self, at: usize, len: usize) -> Option<usize> {
        let start = self.meeting(at, len)?;
        (start <= at && at.saturating_add(len) <= start + self.objects[&start].len).then_some(start)
    }

    /// A list (by its host list's identity) declares a write into `[at, at + len)`: noted for the submission that
    /// sends it. Nothing outside the objects.
    pub(crate) fn recorded(&mut self, list: usize, at: usize, len: usize) {
        let Some(start) = self.meeting(at, len) else { return };
        let noted = self.lists.entry(list).or_default();
        if !noted.contains(&start) {
            noted.push(start);
        }
    }

    /// Submission `number` sends `lists`: each object they declared a write into is written by it.
    pub(crate) fn submitting(&mut self, number: u64, lists: impl IntoIterator<Item = usize>) {
        if self.lists.is_empty() {
            return;
        }
        for list in lists {
            for start in self.lists.remove(&list).unwrap_or_default() {
                self.written(start, number);
            }
        }
    }

    /// The object at `start` is written by submission `number`: a new generation, once per submission.
    fn written(&mut self, start: usize, number: u64) {
        let Some(o) = self.objects.get_mut(&start) else { return };
        if o.writer != number || o.generation == 0 {
            o.generation += 1;
        }
        o.writer = o.writer.max(number);
    }

    /// The title read-locks `[at, at + len)`: what to copy back, if it lies in an object written since its last
    /// copy-back. `None`: no object there, or nothing new.
    pub(crate) fn read_lock(&self, at: usize, len: usize) -> Option<Plan> {
        let start = self.holding(at, len.max(1))?;
        let o = &self.objects[&start];
        (o.generation != o.copied).then_some(Plan { start, len: o.len, wait_for: o.writer, generation: o.generation })
    }

    /// A copy-back of the object at `start` left generation `generation` in title memory, whose hash is now `hash`.
    pub(crate) fn copied(&mut self, start: usize, generation: u64, hash: [u8; 32]) {
        if let Some(o) = self.objects.get_mut(&start) {
            o.copied = o.copied.max(generation);
            o.left = Some(hash);
        }
    }

    /// A read lock over the object at `start` closes, title memory there now hashing to `hash`: whether the processor
    /// wrote it since the last copy-back (then what is there now is what the copy-back is compared with next).
    pub(crate) fn closing(&mut self, start: usize, hash: [u8; 32]) -> bool {
        let Some(o) = self.objects.get_mut(&start) else { return false };
        let wrote = o.left.is_some_and(|left| left != hash);
        if wrote {
            o.left = Some(hash);
        }
        wrote
    }

    /// The object at `start`'s bytes, if there is one.
    fn len_at(&self, start: usize) -> Option<usize> {
        self.objects.get(&start).map(|o| o.len)
    }
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);
/// Whether an object was ever registered: every call below is one relaxed load until then.
static ANY: AtomicBool = AtomicBool::new(false);

fn book() -> std::sync::MutexGuard<'static, Option<Book>> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

// ----- Counts -----

const REGISTERED: usize = 0;
const RELEASED: usize = 1;
const READ_LOCKS: usize = 2;
/// Read locks that found nothing new since the last copy-back.
const NOTHING_NEW: usize = 3;
const COPIED_BACK: usize = 4;
const COPIED_BYTES: usize = 5;
/// Copy-backs that could not be made (no card copy, or the host refused the copy): title memory as it was.
const NOT_COPIED: usize = 6;
/// Processor writes found at a read lock's close.
const CPU_WRITES: usize = 7;
/// Microseconds the read locks waited for writer flights, and for the copy.
const WAIT_US: usize = 8;
const COPY_US: usize = 9;
const COUNTS: usize = 10;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[cfg_attr(not(windows), allow(dead_code))]
fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

// ----- The title's events (through `crate::wcheap`'s handlers) -----

/// The layer registers the resource of a buffer the title's creation makes, `[start, start + len)`, which is of the
/// class or not (`readback`, [`is_readback`]): with the part on, an object of the class is the card's from now on
/// (`crate::finals::take`), and copied back at read locks. Whether it was taken so.
pub(crate) fn registering(start: usize, len: usize, readback: bool) -> bool {
    // (The class's tier, from the part as `crate::tiers::tier` derives it.)
    let tier = crate::tiers::tier_from(crate::tiers::Class::Readbacks, on(), false);
    if !readback || crate::land::readback_lands(tier) {
        // (Tier 3: a plain buffer of the tracked path, landed as before.)
        return false;
    }
    if !crate::finals::take(start, len) {
        return false;
    }
    let mut g = book();
    if !g.get_or_insert_with(Book::default).registered(start, len) {
        drop(g);
        crate::finals::untake(start, crate::finals::Ended::Replaced);
        return false;
    }
    ANY.store(true, Relaxed);
    add(REGISTERED, 1);
    crate::tiers::held(crate::tiers::Class::Readbacks, 1, len as i64);
    true
}

/// The buffer whose memory starts at `start` is released (or its creation failed): it is no readback object any
/// more.
pub(crate) fn released(start: usize) {
    if !ANY.load(Relaxed) {
        return;
    }
    let len = book().as_mut().and_then(|b| {
        let len = b.len_at(start)?;
        b.released(start).then_some(len)
    });
    if let Some(len) = len {
        // (Its take too, in either heap: the write-combined heap's release gives a take back, a coherent heap's does
        // not.)
        crate::finals::untake(start, crate::finals::Ended::Released);
        add(RELEASED, 1);
        crate::tiers::held(crate::tiers::Class::Readbacks, 1, -(len as i64));
    }
}

/// A host list (`list`: its command list's identity) declares a write into `[at, at + len)` of `copy`, a buffer's copy
/// that is the card's only (`crate::shadow::Shadow::gpu_writes`): noted for the submission that sends it, and the copy
/// of a readback object held in the address map from now to its release (`crate::shadow::hold`; once per copy).
#[cfg(windows)]
pub(crate) fn recorded(copy: &std::sync::Arc<crate::shadow::Shadow>, list: usize, at: usize, len: usize) {
    if !ANY.load(Relaxed) {
        return;
    }
    let object = book().as_mut().is_some_and(|b| {
        b.recorded(list, at, len);
        b.holding(at, len.max(1)).is_some()
    });
    if object {
        crate::shadow::hold(copy, crate::tiers::Class::Readbacks, false);
    }
}

/// Submission `number` begins with these host lists (their command lists' identities): the objects and the textures
/// with a buffer they write are written by it (`crate::host`, under the submission lock).
pub(crate) fn submitting(number: u64, lists: impl IntoIterator<Item = usize>) {
    let (objects, textures) = (ANY.load(Relaxed), buffers::any());
    if !objects && !textures {
        return;
    }
    let lists: Vec<usize> = lists.into_iter().collect();
    if objects && let Some(b) = book().as_mut() {
        b.submitting(number, lists.iter().copied());
    }
    buffers::submitting(number, &lists);
}

/// The mode of the title's lock a Map of texture `resource` serves, if `out` is that lock. `tex_lock` maps a texture
/// with Map (subresource 0, the subresource's range, out = the lock itself), so `out` is the title's lock whose +0x30 is
/// the title's texture, whose +0x20 is this resource, and whose +0x3C is the mode the caller set (1 read, 2 write, 3
/// read-write, 4 discard, 5 no-overwrite; larp's reading of this build). Anything else has no mode here.
#[cfg(windows)]
pub(crate) fn lock_mode(resource: crate::object::This, out: *mut *mut u8) -> Option<u8> {
    let mut lock = [0u8; 64];
    if out.is_null() || !crate::host::read_into(out.cast_const().cast(), &mut lock) {
        return None;
    }
    let object = usize::from_le_bytes(lock[0x30..0x38].try_into().ok()?);
    if object == 0 {
        return None;
    }
    let mut d3d = [0u8; 8];
    if !crate::host::read_into(object.wrapping_add(0x20) as *const u8, &mut d3d) || usize::from_le_bytes(d3d) != resource as usize {
        return None;
    }
    Some(lock[0x3C])
}

/// The title's read lock on the buffer `[memory, memory + len)` succeeded, and the title is about to read: if it is a
/// readback object written since its last copy-back, its bytes are copied back first (see the file). Whether it is a
/// readback object (then nothing else is to be done about the lock).
pub(crate) fn read_locked(memory: usize, len: usize) -> bool {
    if !ANY.load(Relaxed) || memory == 0 {
        return false;
    }
    let plan = {
        let g = book();
        let Some(b) = g.as_ref() else { return false };
        if b.holding(memory, len.max(1)).is_none() {
            return false;
        }
        b.read_lock(memory, len)
    };
    add(READ_LOCKS, 1);
    let Some(plan) = plan else {
        add(NOTHING_NEW, 1);
        return true;
    };
    #[cfg(windows)]
    {
        let waited = std::time::Instant::now();
        crate::host::wait_finished(plan.wait_for);
        let copying = std::time::Instant::now();
        add(WAIT_US, (copying - waited).as_micros() as u64);
        let bytes = card_bytes(plan.start, plan.len);
        add(COPY_US, copying.elapsed().as_micros() as u64);
        let Some(bytes) = bytes else {
            add(NOT_COPIED, 1);
            return true;
        };
        crate::host::copy_mapped(plan.start as *mut u8, bytes.as_ptr(), bytes.len(), true);
        add(COPIED_BACK, 1);
        add(COPIED_BYTES, bytes.len() as u64);
        if let Some(b) = book().as_mut() {
            b.copied(plan.start, plan.generation, *blake3::hash(&bytes).as_bytes());
        }
    }
    #[cfg(not(windows))]
    let _ = plan;
    true
}

/// The title's read lock on `[memory, memory + len)` is about to close: a write of the processor's into a readback
/// object since its copy-back sends the whole object up at its next use.
pub(crate) fn read_unlocking(memory: usize, len: usize) {
    if !ANY.load(Relaxed) || memory == 0 {
        return;
    }
    let Some((start, n)) = book().as_ref().and_then(|b| {
        let start = b.holding(memory, len.max(1))?;
        Some((start, b.len_at(start)?))
    }) else {
        return;
    };
    let mut now = vec![0u8; n];
    if !crate::host::read_into(start as *const u8, &mut now) {
        return;
    }
    let wrote = book().as_mut().is_some_and(|b| b.closing(start, *blake3::hash(&now).as_bytes()));
    if wrote {
        add(CPU_WRITES, 1);
        crate::finals::taken_written(start);
    }
}

// ----- The copy from the card -----

/// The bytes of the object `[start, start + len)` as its card copy holds them, copied on the layer's copy queue;
/// `None` if it has no card copy (nothing used it on the card) or the host refused.
#[cfg(windows)]
fn card_bytes(start: usize, len: usize) -> Option<Vec<u8>> {
    let host = crate::host::host()?;
    let shadow = crate::shadow::peek(start as u64, len as u64)?;
    if shadow.in_place() {
        // Title memory is the copy: the card wrote it there.
        return None;
    }
    // (Held in the address map, if a write on the card did not hold it already: `recorded`.)
    crate::shadow::hold(&shadow, crate::tiers::Class::Readbacks, false);
    static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);
    let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
    if recorder.is_none() {
        *recorder = Recorder::new(&host.device).ok();
    }
    let recorder = recorder.as_mut()?;
    let offset = shadow.offset(start as u64);
    recorder.copy(&host.device, &shadow.buffer, offset, len as u64, |list| {
        crate::host::with_copy_queue_sync(&host.device, |queue| {
            // SAFETY: a closed copy list of ours naming live buffers; the queue's fence is waited for after it.
            unsafe { queue.ExecuteCommandLists(&[Some(list.clone())]) }
        })
        .is_ok()
    })
}

/// A copy list and a readback buffer of ours, reused copy-back after copy-back (one at a time: the lock that holds
/// it).
#[cfg(windows)]
pub(crate) struct Recorder {
    allocator: windows::Win32::Graphics::Direct3D12::ID3D12CommandAllocator,
    list: windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    /// The readback buffer and its bytes.
    back: Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, u64)>,
}

// SAFETY: D3D12 objects are free-threaded; the recorder is used by one thread at a time (its lock).
#[cfg(windows)]
unsafe impl Send for Recorder {}

#[cfg(windows)]
impl Recorder {
    pub(crate) fn new(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> windows::core::Result<Recorder> {
        use windows::Win32::Graphics::Direct3D12::*;
        // SAFETY: plain object creation; the list is closed at once, to be reset at its first copy.
        unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
            list.Close()?;
            Ok(Recorder { allocator, list, back: None })
        }
    }

    /// Copies `len` bytes at `offset` of `source` into the readback buffer, has `run` send the list and wait for it
    /// (false: it was not sent), and gives the bytes.
    pub(crate) fn copy(
        &mut self,
        device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
        source: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
        offset: u64,
        len: u64,
        run: impl FnOnce(&windows::Win32::Graphics::Direct3D12::ID3D12CommandList) -> bool,
    ) -> Option<Vec<u8>> {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::core::Interface;
        if len == 0 {
            return Some(Vec::new());
        }
        if self.back.as_ref().is_none_or(|(_, n)| *n < len) {
            let n = len.next_power_of_two().max(256);
            self.back = Some((readback_buffer(device, n)?, n));
        }
        let (back, _) = self.back.as_ref()?;
        // SAFETY: the list's last copy has run (`run` waited for it); the buffers are live.
        unsafe {
            self.allocator.Reset().ok()?;
            self.list.Reset(&self.allocator, None).ok()?;
            self.list.CopyBufferRegion(back, 0, source, offset, len);
            self.list.Close().ok()?;
        }
        if !run(&self.list.cast().ok()?) {
            return None;
        }
        let mut data = std::ptr::null_mut();
        // SAFETY: our readback buffer, written by the copy that has run.
        unsafe {
            back.Map(0, Some(&D3D12_RANGE { Begin: 0, End: len as usize }), Some(&mut data)).ok()?;
            if data.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec();
            back.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            Some(bytes)
        }
    }
}

/// A buffer of `len` bytes in the readback heap, in the copy destination state.
#[cfg(windows)]
fn readback_buffer(
    device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
    len: u64,
) -> Option<windows::Win32::Graphics::Direct3D12::ID3D12Resource> {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain object creation.
    unsafe {
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: len,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut made,
            )
            .ok()?;
    }
    if let Some(made) = &made {
        crate::hang::made(made, "a copy-back's read-back buffer");
    }
    made
}

/// The line every 300 presents while any object was registered: objects, read locks and what they found, copy-backs
/// and their waits.
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    buffers::presented();
    if !ANY.load(Relaxed) || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        return;
    }
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let now = book().as_ref().map_or(0, |b| b.objects.len());
    tracing::info!("{}", line(&c, now));
}

fn line(c: &[u64; COUNTS], now: usize) -> String {
    format!(
        "readback objects (VICTORY_COPYBACK), last 300 presents: {now} now ({} registered, {} released); {} read locks, \
         {} with nothing new; {} copied back ({:.2} MB), {} not copied; {} processor writes at a close; waited {:.2} ms \
         for writer flights, {:.2} ms for the copies",
        c[REGISTERED],
        c[RELEASED],
        c[READ_LOCKS],
        c[NOTHING_NEW],
        c[COPIED_BACK],
        c[COPIED_BYTES] as f64 / 1e6,
        c[NOT_COPIED],
        c[CPU_WRITES],
        c[WAIT_US] as f64 / 1e3,
        c[COPY_US] as f64 / 1e3,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST_A: usize = 0xA0;
    const LIST_B: usize = 0xB0;

    fn book_with(objects: &[(usize, usize)]) -> Book {
        let mut b = Book::default();
        for &(start, len) in objects {
            assert!(b.registered(start, len));
        }
        b
    }

    #[test]
    fn the_class_is_the_readback_mark_with_a_write_bind_in_the_heaps() {
        assert!(is_readback(true, true, 2 << 3, true));
        assert!(!is_readback(false, true, 2 << 3, true), "memory the creation did not allocate");
        assert!(!is_readback(true, false, 2 << 3, true), "no bind the card writes through");
        assert!(!is_readback(true, true, 1 << 3, true), "no readback mark");
        assert!(!is_readback(true, true, 2 << 3, false), "outside the heaps");
    }

    #[test]
    fn objects_never_overlap_and_go_at_their_release() {
        let mut b = book_with(&[(0x1000, 0x100)]);
        assert!(!b.registered(0x10F0, 0x20), "meets the first");
        assert!(b.registered(0x1100, 0x20), "just after it");
        assert_eq!(b.holding(0x1010, 0x10), Some(0x1000));
        assert_eq!(b.holding(0x10F0, 0x20), None, "runs past it");
        assert!(b.released(0x1000));
        assert!(!b.released(0x1000));
        assert_eq!(b.holding(0x1010, 0x10), None);
    }

    /// The part's rule: one copy-back per generation, and none without a read lock.
    #[test]
    fn one_copy_back_per_generation_and_none_without_a_read_lock() {
        let mut b = book_with(&[(0x1000, 0x100)]);
        assert_eq!(b.read_lock(0x1000, 0x100), None, "never written: title memory is what the card has");
        b.recorded(LIST_A, 0x1010, 0x10);
        b.submitting(7, [LIST_A]);
        // No read lock: nothing is planned, and the generation waits for one.
        let plan = b.read_lock(0x1000, 0x100).expect("written since");
        assert_eq!(plan, Plan { start: 0x1000, len: 0x100, wait_for: 7, generation: 1 });
        b.copied(plan.start, plan.generation, [1; 32]);
        assert_eq!(b.read_lock(0x1000, 0x100), None, "the same generation: nothing new");
        assert_eq!(b.read_lock(0x1040, 0x8), None, "a read lock of part of it: nothing new either");
        // A second write, in two lists of one submission: one generation more.
        b.recorded(LIST_A, 0x1000, 4);
        b.recorded(LIST_B, 0x1080, 4);
        b.submitting(9, [LIST_A, LIST_B]);
        let plan = b.read_lock(0x1000, 0x100).expect("a new generation");
        assert_eq!((plan.generation, plan.wait_for), (2, 9));
    }

    /// The read lock waits for the last submission that wrote the object, whatever wrote other objects since.
    #[test]
    fn a_read_lock_waits_for_the_last_writer_only() {
        let mut b = book_with(&[(0x1000, 0x100), (0x2000, 0x100)]);
        b.recorded(LIST_A, 0x1000, 4);
        b.submitting(3, [LIST_A]);
        b.recorded(LIST_B, 0x2000, 4);
        b.submitting(5, [LIST_B]);
        assert_eq!(b.read_lock(0x1000, 4).map(|p| p.wait_for), Some(3));
        assert_eq!(b.read_lock(0x2000, 4).map(|p| p.wait_for), Some(5));
        // A list that names no object, or is sent twice, changes nothing.
        b.recorded(LIST_A, 0x3000, 4);
        b.submitting(6, [LIST_A, LIST_A]);
        assert_eq!(b.read_lock(0x1000, 4).map(|p| p.generation), Some(1));
    }

    /// A write noted for a list that is sent later counts for the submission that sends it, not before.
    #[test]
    fn a_write_counts_from_the_submission_that_sends_its_list() {
        let mut b = book_with(&[(0x1000, 0x100)]);
        b.recorded(LIST_A, 0x1000, 4);
        b.submitting(4, [LIST_B]);
        assert_eq!(b.read_lock(0x1000, 4), None, "its list is not sent yet");
        b.submitting(5, [LIST_A]);
        assert_eq!(b.read_lock(0x1000, 4).map(|p| p.wait_for), Some(5));
    }

    /// A copy-back planned before a write that lands meanwhile leaves the older generation: the next read lock copies
    /// again.
    #[test]
    fn a_write_during_a_copy_back_is_copied_at_the_next_read_lock() {
        let mut b = book_with(&[(0x1000, 0x100)]);
        b.recorded(LIST_A, 0x1000, 4);
        b.submitting(1, [LIST_A]);
        let plan = b.read_lock(0x1000, 4).unwrap();
        b.recorded(LIST_A, 0x1000, 4);
        b.submitting(2, [LIST_A]);
        b.copied(plan.start, plan.generation, [0; 32]);
        assert_eq!(b.read_lock(0x1000, 4).map(|p| p.generation), Some(2));
    }

    /// A processor write between the copy-back and the read lock's close is found once.
    #[test]
    fn a_processor_write_under_the_read_lock_is_found_at_its_close() {
        let mut b = book_with(&[(0x1000, 0x100)]);
        assert!(!b.closing(0x1000, [5; 32]), "no copy-back yet: nothing to compare with");
        b.copied(0x1000, 1, [5; 32]);
        assert!(!b.closing(0x1000, [5; 32]), "as the copy-back left it");
        assert!(b.closing(0x1000, [6; 32]), "the processor wrote it");
        assert!(!b.closing(0x1000, [6; 32]), "found once");
    }

    /// Negative control: with the part off nothing is registered and a read lock does nothing.
    #[test]
    fn off_nothing_is_a_readback_object() {
        ON_IN_TEST.set(Some(false));
        assert!(!registering(0x7000_0000, 0x100, true));
        assert!(!read_locked(0x7000_0000, 0x100), "no object there: the lock is left as it was");
        ON_IN_TEST.set(None);
    }

    #[test]
    fn the_line_says_what_the_read_locks_found() {
        let mut c = [0u64; COUNTS];
        c[READ_LOCKS] = 9;
        c[NOTHING_NEW] = 6;
        c[COPIED_BACK] = 3;
        c[COPIED_BYTES] = 3 << 20;
        let text = line(&c, 4);
        assert!(text.contains("4 now"), "{text}");
        assert!(text.contains("9 read locks, 6 with nothing new; 3 copied back (3.15 MB)"), "{text}");
    }

    /// The software device for the copy tests.
    #[cfg(windows)]
    fn warp() -> Option<windows::Win32::Graphics::Direct3D12::ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::*;
        use windows::core::Interface;
        // SAFETY: plain DXGI queries and device creation on the software adapter.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter = factory.EnumWarpAdapter().ok()?;
            let desc = adapter.cast::<IDXGIAdapter1>().ok()?.GetDesc1().ok()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                return None;
            }
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).ok()?;
            device
        }
    }

    /// A read lock while a writer flight is still in the air (WARP): the writer, on the direct queue, is held back
    /// behind a fence of the test's until a helper thread lets it go. With the wait for the writer, the copy-back on
    /// a copy queue of its own returns the writer's bytes; without it (negative control), the bytes from before.
    #[cfg(windows)]
    #[test]
    fn a_read_lock_with_a_writer_in_the_air_returns_the_writers_bytes() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::Interface;
        let Some(device) = warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        const LEN: u64 = 256;
        let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe {
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: LEN,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            ..Default::default()
                        },
                        state,
                        None,
                        &mut made,
                    )
                    .unwrap();
            }
            made.unwrap()
        };
        let fill = |b: &ID3D12Resource, byte: u8| {
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of ours, `LEN` bytes.
            unsafe {
                b.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::write_bytes(data.cast::<u8>(), byte, LEN as usize);
                b.Unmap(0, None);
            }
        };
        let upload = || buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
        unsafe {
            let queue = |kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() });
            let direct = queue(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let copy = queue(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let copy_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            let wait_for = |fence: &ID3D12Fence, value: u64| {
                fence.SetEventOnCompletion(value, event).unwrap();
                WaitForSingleObject(event, INFINITE);
            };
            let mut copies = 0u64;
            for wait in [true, false] {
                // The object's card copy holds the old bytes (1); the writer copies the new ones (2) over them.
                let object = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let (old, new) = (upload(), upload());
                fill(&old, 1);
                fill(&new, 2);
                let list = |from: &ID3D12Resource| -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let list: ID3D12GraphicsCommandList =
                        device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    list.CopyBufferRegion(&object, 0, from, 0, LEN);
                    list.Close().unwrap();
                    (allocator, list)
                };
                let flights: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let first = list(&old);
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                direct.Signal(&flights, 1).unwrap();
                wait_for(&flights, 1);
                // The writer flight, held behind the gate.
                let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let writer = list(&new);
                direct.Wait(&gate, 1).unwrap();
                direct.ExecuteCommandLists(&[Some(writer.1.cast().unwrap())]);
                direct.Signal(&flights, 2).unwrap();
                assert!(flights.GetCompletedValue() < 2, "the writer is in the air");
                let opener = wait.then(|| {
                    let gate = gate.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        gate.Signal(1).unwrap();
                    })
                });
                // The read lock: the wait for every flight in the air that writes the object, then the copy-back on
                // the copy queue, waited for on its own fence.
                if wait {
                    let waiter = CreateEventW(None, false, false, None).unwrap();
                    flights.SetEventOnCompletion(2, waiter).unwrap();
                    WaitForSingleObject(waiter, INFINITE);
                }
                let mut recorder = Recorder::new(&device).unwrap();
                let bytes = recorder
                    .copy(&device, &object, 0, LEN, |list| {
                        copy.ExecuteCommandLists(&[Some(list.clone())]);
                        copies += 1;
                        copy.Signal(&copy_fence, copies).unwrap();
                        wait_for(&copy_fence, copies);
                        true
                    })
                    .expect("copied");
                if wait {
                    assert!(bytes.iter().all(|&b| b == 2), "the writer's bytes");
                } else {
                    assert!(bytes.iter().all(|&b| b == 1), "negative control: without the wait, the bytes from before");
                    gate.Signal(1).unwrap();
                }
                if let Some(opener) = opener {
                    opener.join().unwrap();
                }
                // The writer has run before its objects go.
                wait_for(&flights, 2);
                drop((first, writer));
            }
        }
    }

    /// Build plan stage S, part D5 with A4 ([G10]): a read lock while a writer flight is in the air on the host's
    /// compute queue (WARP). The writer, a compute list, is held back behind a fence of the test's until a helper
    /// thread lets it go. The read lock's wait is for every flight that writes the object, on either queue
    /// (`crate::host::wait_finished`: flights land in the order sent, whichever queue each ran on): here the writer's
    /// value on the compute queue's fence. With it the copy-back returns the writer's bytes; without it (negative
    /// control), the bytes from before.
    #[cfg(windows)]
    #[test]
    fn a_read_lock_with_a_writer_on_the_compute_queue_returns_its_bytes() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::Interface;
        let Some(device) = warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        const LEN: u64 = 256;
        let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain object creation.
            unsafe {
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: LEN,
                            Height: 1,
                            DepthOrArraySize: 1,
                            MipLevels: 1,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                            ..Default::default()
                        },
                        state,
                        None,
                        &mut made,
                    )
                    .unwrap();
            }
            made.unwrap()
        };
        let upload = |byte: u8| {
            let b = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut data = std::ptr::null_mut();
            // SAFETY: an upload buffer of ours, `LEN` bytes.
            unsafe {
                b.Map(0, None, Some(&mut data)).unwrap();
                std::ptr::write_bytes(data.cast::<u8>(), byte, LEN as usize);
                b.Unmap(0, None);
            }
            b
        };
        // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
        unsafe {
            let queue = |kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() });
            let direct = queue(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let compute = queue(D3D12_COMMAND_LIST_TYPE_COMPUTE).unwrap();
            let copy = queue(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let copy_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            let wait_for = |fence: &ID3D12Fence, value: u64| {
                fence.SetEventOnCompletion(value, event).unwrap();
                WaitForSingleObject(event, INFINITE);
            };
            let list = |kind, to: &ID3D12Resource, from: &ID3D12Resource| -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).unwrap();
                list.CopyBufferRegion(to, 0, from, 0, LEN);
                list.Close().unwrap();
                (allocator, list)
            };
            let mut copies = 0u64;
            for wait in [true, false] {
                // The object's card copy holds the old bytes (1), from the direct queue; the writer, on the compute
                // queue, copies the new ones (2) over them.
                let object = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let (old, new) = (upload(1), upload(2));
                let (direct_fence, compute_fence): (ID3D12Fence, ID3D12Fence) =
                    (device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap(), device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap());
                let first = list(D3D12_COMMAND_LIST_TYPE_DIRECT, &object, &old);
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                direct.Signal(&direct_fence, 1).unwrap();
                wait_for(&direct_fence, 1);
                // The writer flight, held behind the gate, on the compute queue.
                let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let writer = list(D3D12_COMMAND_LIST_TYPE_COMPUTE, &object, &new);
                compute.Wait(&gate, 1).unwrap();
                compute.ExecuteCommandLists(&[Some(writer.1.cast().unwrap())]);
                compute.Signal(&compute_fence, 1).unwrap();
                assert!(compute_fence.GetCompletedValue() < 1, "the writer is in the air");
                let opener = wait.then(|| {
                    let gate = gate.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        gate.Signal(1).unwrap();
                    })
                });
                // The read lock: the wait for every flight that writes the object, here on the compute queue's fence,
                // then the copy-back on the copy queue, waited for on its own fence.
                if wait {
                    let waiter = CreateEventW(None, false, false, None).unwrap();
                    compute_fence.SetEventOnCompletion(1, waiter).unwrap();
                    WaitForSingleObject(waiter, INFINITE);
                }
                let mut recorder = Recorder::new(&device).unwrap();
                let bytes = recorder
                    .copy(&device, &object, 0, LEN, |list| {
                        copy.ExecuteCommandLists(&[Some(list.clone())]);
                        copies += 1;
                        copy.Signal(&copy_fence, copies).unwrap();
                        wait_for(&copy_fence, copies);
                        true
                    })
                    .expect("copied");
                if wait {
                    assert!(bytes.iter().all(|&b| b == 2), "the writer's bytes");
                } else {
                    assert!(bytes.iter().all(|&b| b == 1), "negative control: without the wait, the bytes from before");
                    gate.Signal(1).unwrap();
                }
                if let Some(opener) = opener {
                    opener.join().unwrap();
                }
                // The writer has run before its objects go.
                wait_for(&compute_fence, 1);
                drop((first, writer));
            }
        }
    }
}
