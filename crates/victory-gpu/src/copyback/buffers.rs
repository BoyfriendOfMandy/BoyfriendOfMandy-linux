//! The textures the card writes and the title's processor reads: a readback buffer of the layer's per texture, which
//! the title's readers read directly (build plan part A4, `VICTORY_COPYBACK`, its texture half). Ported from the larp
//! project's `crates/larp-gpu/src/copyback/buffers.rs` (GPL-3.0, as this program is), with the copies made where the
//! plan has them: at the title's read, on the layer's copy queue, never on the line.
//!
//! **By address**: the water's processor reads go through the texture's memory on the console: the ocean region maps,
//! the water query targets and the water sets A and B. Every one of them is one level in the console's plain layout,
//! whose rows are aligned to 256 bytes as a copy's rows into a buffer are, so the title's readers find each texel in a
//! copy of the level into a buffer where they looked for it in the texture's memory. The front end (victory-hle
//! `copyback_front`, re-expressions of the title's functions) replaces those functions whole and retargets the query
//! step's one call; each asks here for the texture's buffer by its resource object ([`texture_buffer`]).
//!
//! **By a read Map** ([`Case::ReadMap`], [`mapped`]): a texture the title Maps with a read lock and reads on the
//! processor is answered with its buffer in place of its memory.
//!
//! **The buffer** ([`Kept`]): one per texture, in the readback heap, mapped for its life and zeros until its first
//! copy; its rows whole. It is filled at the title's read of it (a read point: a read Map, the query step's read, the
//! water's samplers, the query's view setup), when a submission wrote the texture since its last copy-back ([`Book`]):
//! 1. one copy-back per generation, none without a read;
//! 2. it waits for every flight in the air that uses the texture: the last submission whose lists used it, and every
//!    one before it, on either host queue (with part D5's compute queue flights still land in the order sent)
//!    (`crate::host::wait_finished`);
//! 3. the texture's level is copied into the buffer on the layer's copy queue, and the read waits on that queue's own
//!    fence (`crate::host::with_copy_queue_sync_naming`). While the copy runs the texture is named there: a submission
//!    that names it goes to the card behind the copy (`crate::host`'s `copy_backs_named`, part of D5's ordering), so a
//!    list using it sent meanwhile does not change it under the copy.
//!
//! A copy queue takes a texture only in the common state (from which a copy promotes it to the copy source, and to
//! which it decays after the copy): so every list that uses a texture with a buffer leaves it in the common state at
//! its close (`crate::host::HostList`'s close, [`closing`]), and the next list takes it from there. Its writes are
//! noted per list and counted for the submission that sends the list ([`Book::submitting`]).
//!
//! **An item's block** ([`item_block`]): the readback items the title makes over a texture the card writes read the
//! texture in place, two or three frames after their request, through the item's source (+0x18) and getter (+0x38).
//! Such an item gets a buffer of the item's size, rows in order at the item's row pitch (+0x58), as its copy
//! destination (+0x50) and source; its copy of the item's level is recorded in the title's list where the title
//! records its own copy ([`item_copy`]): the title's copy command, replaced, as the console's read found the texture's
//! content at that place in the list.
//!
//! **Released** with its texture (the title's release of the resource object, [`forget`]) or with its item
//! ([`item_free`]), once no submission in flight copies into it (`crate::host::retire`).
//!
//! Left out of larp's: the copies behind each submission that wrote a texture (here at the read instead), and the
//! diagnostics check of the read points (here the read points copy).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

/// What the title reads a buffer for: counts only, the mechanism is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Case {
    /// An ocean region map's processor view.
    RegionMap = 0,
    /// A water query target.
    QueryTarget = 1,
    /// A water set A or B target.
    WaterTarget = 2,
    /// A readback item's block.
    Item = 3,
    /// A texture the title Maps with a read lock.
    ReadMap = 4,
}

const CASES: usize = 5;

/// A texture's writes and uses as the book keeps them, and its copy-backs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Gen {
    /// Moved by every submission whose lists wrote it.
    pub(crate) generation: u64,
    /// The generation the last copy-back left in the buffer.
    pub(crate) copied: u64,
    /// The last submission (its number among those started) whose lists used it.
    pub(crate) user: u64,
    /// Whether a list has left it in the common state since its buffer was made: a copy queue can take it.
    pub(crate) common: bool,
}

/// What a read of a texture's buffer is to do ([`Book::read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Wait until this submission and every one before it have finished.
    pub(crate) wait_for: u64,
    /// The generation the copy-back will leave.
    pub(crate) generation: u64,
}

/// The textures with a buffer (by their host copy's address), their writes and uses, and what lists have noted of
/// them until the lists are submitted.
#[derive(Default)]
pub(crate) struct Book {
    gens: HashMap<usize, Gen>,
    /// By list (its command list's identity): the textures it used, and whether it wrote each.
    lists: HashMap<usize, Vec<(usize, bool)>>,
}

impl Book {
    /// A texture of host copy `copy` has a buffer from now on; `written`: a write may have been sent before (its host
    /// copy existed before the ask), copied back at the first read once a list has left it in the common state.
    pub(crate) fn kept(&mut self, copy: usize, written: bool) {
        self.gens.insert(copy, Gen { generation: u64::from(written), ..Gen::default() });
    }

    /// The texture of host copy `copy` has no buffer any more.
    pub(crate) fn forget(&mut self, copy: usize) {
        self.gens.remove(&copy);
    }

    /// List `list`, closing, used the texture of host copy `copy` (`wrote`: wrote it) and leaves it in the common state.
    pub(crate) fn used(&mut self, list: usize, copy: usize, wrote: bool) {
        if !self.gens.contains_key(&copy) {
            return;
        }
        let noted = self.lists.entry(list).or_default();
        match noted.iter_mut().find(|(c, _)| *c == copy) {
            Some((_, w)) => *w |= wrote,
            None => noted.push((copy, wrote)),
        }
    }

    /// Submission `number` sends `lists`: the textures they used are used by it, and those they wrote written (a new
    /// generation, once per submission).
    pub(crate) fn submitting(&mut self, number: u64, lists: impl IntoIterator<Item = usize>) {
        if self.lists.is_empty() {
            return;
        }
        for list in lists {
            for (copy, wrote) in self.lists.remove(&list).unwrap_or_default() {
                let Some(g) = self.gens.get_mut(&copy) else { continue };
                if wrote && g.user != number {
                    g.generation += 1;
                }
                g.user = g.user.max(number);
                g.common = true;
            }
        }
    }

    /// The title reads the buffer of the texture of host copy `copy`: what to copy back, if it was written since its
    /// last copy-back and a list has left it in the common state. `None`: nothing new, or not yet copyable.
    pub(crate) fn read(&self, copy: usize) -> Option<Plan> {
        let g = self.gens.get(&copy)?;
        (g.generation != g.copied && g.common).then_some(Plan { wait_for: g.user, generation: g.generation })
    }

    /// A copy-back of the texture of host copy `copy` left generation `generation` in its buffer.
    pub(crate) fn copied(&mut self, copy: usize, generation: u64) {
        if let Some(g) = self.gens.get_mut(&copy) {
            g.copied = g.copied.max(generation);
        }
    }

    #[cfg(test)]
    pub(crate) fn gen_of(&self, copy: usize) -> Option<Gen> {
        self.gens.get(&copy).copied()
    }
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);
/// Whether any texture was ever given a buffer: every call from the lists is one relaxed load until then.
static ANY: AtomicBool = AtomicBool::new(false);
/// The host copies of the textures with a buffer (their addresses), for the lists' closes.
static COPIES: RwLock<Option<std::collections::HashSet<usize>>> = RwLock::new(None);

fn book() -> std::sync::MutexGuard<'static, Option<Book>> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether any texture has a buffer (one relaxed load).
pub(crate) fn any() -> bool {
    ANY.load(Relaxed)
}

/// Whether host copy `copy` (its address) is of a texture with a buffer.
pub(crate) fn kept_copy(copy: usize) -> bool {
    any() && COPIES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|c| c.contains(&copy))
}

/// List `list` (its command list's identity) closes having used the texture of host copy `copy`, which it leaves in
/// the common state (the caller settles it there); `wrote`: it wrote it.
pub(crate) fn closing(list: usize, copy: usize, wrote: bool) {
    if let Some(b) = book().as_mut() {
        b.used(list, copy, wrote);
    }
}

/// Submission `number` begins with these lists: the textures they used are used by it (`crate::copyback::submitting`).
pub(crate) fn submitting(number: u64, lists: &[usize]) {
    if !any() {
        return;
    }
    if let Some(b) = book().as_mut() {
        b.submitting(number, lists.iter().copied());
    }
}

/// Whether host state `state` writes the texture: render target, unordered access, depth write, copy or resolve
/// destination.
pub(crate) fn writes(state: u32) -> bool {
    const WRITE_STATES: u32 = 0x4 | 0x8 | 0x10 | 0x400 | 0x1000;
    state & WRITE_STATES != 0
}

// ----- Counts -----

const ASKED: usize = 0; // + Case
const MADE: usize = ASKED + CASES; // + Case
const MADE_BYTES: usize = MADE + CASES;
const RELEASED: usize = MADE_BYTES + 1;
const REFUSED: usize = MADE_BYTES + 2;
const PITCH_DIFFERS: usize = MADE_BYTES + 3;
const MORE_PARTS: usize = MADE_BYTES + 4;
const READS: usize = MADE_BYTES + 5;
const NOTHING_NEW: usize = MADE_BYTES + 6;
const COPIED_BACK: usize = MADE_BYTES + 7;
const COPIED_BYTES: usize = MADE_BYTES + 8;
const NOT_COPIED: usize = MADE_BYTES + 9;
const WAIT_US: usize = MADE_BYTES + 10;
const COPY_US: usize = MADE_BYTES + 11;
const ITEMS: usize = MADE_BYTES + 12;
const ITEM_COPIES: usize = MADE_BYTES + 13;
const ITEM_NOT_COPIED: usize = MADE_BYTES + 14;
const ITEMS_FREED: usize = MADE_BYTES + 15;
const MAP_OFFSET: usize = MADE_BYTES + 16;
const N: usize = MADE_BYTES + 17;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

#[cfg_attr(not(windows), allow(dead_code))]
fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

/// The line every 300 presents while any texture has a buffer.
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    if !any() || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        return;
    }
    let c: [u64; N] = std::array::from_fn(|i| EVER[i].load(Relaxed));
    tracing::info!("{}", line(&c));
}

fn line(c: &[u64; N]) -> String {
    format!(
        "copy-back of textures (VICTORY_COPYBACK) since the start: buffers made {} ({:.2} MB): region maps {}, query \
         targets {}, water targets {}, item blocks {}, read Maps {}; refused {}, released {}; reads {}, {} with nothing \
         new, {} copied back ({:.2} MB) on the copy queue, {} not copied, waits {:.1} ms, copies {:.1} ms; items' \
         copies in the title's lists {} ({} not recorded), items freed {}; premises: rows at another pitch than the \
         console's {}, more than one subresource {}, a read Map with an offset {}",
        (0..CASES).map(|i| c[MADE + i]).sum::<u64>(),
        c[MADE_BYTES] as f64 / 1e6,
        c[MADE],
        c[MADE + 1],
        c[MADE + 2],
        c[MADE + 3],
        c[MADE + 4],
        c[REFUSED],
        c[RELEASED],
        c[READS],
        c[NOTHING_NEW],
        c[COPIED_BACK],
        c[COPIED_BYTES] as f64 / 1e6,
        c[NOT_COPIED],
        c[WAIT_US] as f64 / 1e3,
        c[COPY_US] as f64 / 1e3,
        c[ITEM_COPIES],
        c[ITEM_NOT_COPIED],
        c[ITEMS_FREED],
        c[PITCH_DIFFERS],
        c[MORE_PARTS],
        c[MAP_OFFSET],
    )
}

// ----- The buffers (Windows) -----

#[cfg(windows)]
pub use host::*;

#[cfg(windows)]
mod host {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;

    use crate::resource::HostTexture;

    macro_rules! once {
        ($($arg:tt)*) => {{
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!($($arg)*));
        }};
    }

    /// A readback buffer of the layer's, mapped from its making to its release.
    struct Block {
        buffer: ID3D12Resource,
        /// Where it is mapped.
        data: usize,
        size: u64,
    }

    impl Block {
        /// A buffer of `size` bytes in the readback heap, mapped, zeroed: a committed buffer of its own, so a reader of
        /// a released one finds no memory.
        fn make(size: u64) -> Option<Block> {
            let host = crate::host::host()?;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size.max(1),
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut buffer: Option<ID3D12Resource> = None;
            // SAFETY: plain creation of a read-back buffer.
            let made = unsafe {
                host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)
            };
            if let Err(e) = made {
                once!(error = %e, size, "copy-back of textures: no readback buffer could be made (said once)");
                return None;
            }
            let buffer = buffer?;
            crate::hang::made(&buffer, "a texture copy-back's read-back block");
            let mut data = std::ptr::null_mut();
            // SAFETY: our read-back buffer; mapped for its life, so the whole range may be read at any time.
            unsafe {
                if buffer.Map(0, None, Some(&mut data)).is_err() || data.is_null() {
                    return None;
                }
                std::ptr::write_bytes(data.cast::<u8>(), 0, size as usize);
            }
            Some(Block { buffer, data: data as usize, size })
        }
    }

    /// The one place a buffer goes: released once no submission in flight copies into it.
    fn release(block: Block) {
        add(RELEASED, 1);
        crate::host::retire(block.buffer);
    }

    /// A texture's buffer.
    pub(crate) struct Kept {
        /// The texture's host copy, held while the buffer is (its address is the book's key).
        copy: Arc<HostTexture>,
        buffer: ID3D12Resource,
        data: usize,
        size: u64,
        /// The host texture's subresource 0 in the buffer, at offset 0.
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    }

    /// An item's block.
    struct ItemBlock {
        block: Block,
        resource: usize,
        subresource: u32,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    }

    #[derive(Default)]
    struct Kepts {
        by_resource: HashMap<usize, Arc<Kept>>,
        /// By the buffer's mapped address: what a read point's pointer is found in.
        by_data: HashMap<usize, Arc<Kept>>,
        /// The blocks of live items, by address.
        items: HashMap<usize, ItemBlock>,
    }

    static KEPT: RwLock<Option<Kepts>> = RwLock::new(None);

    fn with_kept<R>(f: impl FnOnce(&Kepts) -> R) -> Option<R> {
        KEPT.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(f)
    }

    fn with_kept_mut<R>(f: impl FnOnce(&mut Kepts) -> R) -> R {
        f(KEPT.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Kepts::default))
    }

    /// The texture `resource` (a resource object of ours) is read by the title's processor for `case`: the address of
    /// its buffer, made at the first ask (the row pitch and rows of the host texture's one level in a copy). `Err`
    /// says why there is none: the texture is no resource of ours, depth or multisampled, at a handle, or has no host
    /// copy or buffer.
    pub fn texture_buffer(resource: usize, case: Case) -> Result<usize, &'static str> {
        add(ASKED + case as usize, 1);
        if let Some(Some(data)) = with_kept(|k| k.by_resource.get(&resource).map(|k| k.data)) {
            return Ok(data);
        }
        let made = make_kept(resource, case);
        if made.is_err() {
            add(REFUSED, 1);
        }
        made
    }

    fn make_kept(resource: usize, case: Case) -> Result<usize, &'static str> {
        let this = resource as crate::object::This;
        if !crate::resource::is_resource(this) {
            return Err("the texture's resource object is not one of the layer's");
        }
        let Some((_, desc)) = crate::resource::texture_memory(this) else {
            return Err("the resource object is no texture, or one at a handle");
        };
        const DEPTH: u32 = 0x2;
        if desc.flags() & DEPTH != 0 || desc.samples() > 1 {
            return Err("a depth or multisampled texture");
        }
        // A host copy made before the ask may hold a write sent before it.
        let before = crate::resource::made_copy(this);
        let Some(copy) = before.clone().or_else(|| crate::resource::host_copy(this)) else {
            return Err("no host copy of the texture");
        };
        let host = crate::host::host().ok_or("no host")?;
        // SAFETY: a live texture.
        let d = unsafe { copy.texture.GetDesc() };
        let parts = u32::from(d.MipLevels).max(1)
            * if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize).max(1) };
        if parts > 1 {
            add(MORE_PARTS, 1);
            once!(?case, parts, "copy-back of textures: a texture with more than one subresource: its first alone is copied");
        }
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let (mut rows, mut total) = (0u32, 0u64);
        // SAFETY: outputs for one subresource.
        unsafe {
            host.device.GetCopyableFootprints(&d, 0, 1, 0, Some(&raw mut footprint), Some(&raw mut rows), None, Some(&raw mut total))
        };
        if total == 0 || total == u64::MAX {
            return Err("no copyable footprint");
        }
        // Every row whole, the last's padding included: a reader may read the last row at the row pitch.
        let total = total.max(u64::from(footprint.Footprint.RowPitch) * u64::from(rows) * u64::from(footprint.Footprint.Depth.max(1)));
        // The readers find texels in the console's plain layout, rows at its pitch of level 0: the buffer's rows must
        // be at the same.
        let console = crate::resource::texture_layout(&desc).and_then(|texture| {
            let plane = texture.planes.first()?;
            let mip = plane.layout.mips.first()?;
            Some((plane.layout.desc.swizzle.0 == 0, u64::from(mip.pitch) * u64::from(plane.layout.desc.element_bytes)))
        });
        if console != Some((true, u64::from(footprint.Footprint.RowPitch))) {
            add(PITCH_DIFFERS, 1);
            once!(?case, ?console, buffer = footprint.Footprint.RowPitch, "copy-back of textures: a texture not in the plain layout with rows at its buffer's pitch: its readers find texels elsewhere than the console's");
        }
        let block = Block::make(total).ok_or("no read-back buffer")?;
        let k = Arc::new(Kept { copy, buffer: block.buffer, data: block.data, size: block.size, footprint });
        let data = k.data;
        let key = Arc::as_ptr(&k.copy) as usize;
        let other = with_kept_mut(|kepts| {
            if let Some(other) = kepts.by_resource.get(&resource) {
                // Asked for on two threads at once: the first made stands.
                return Some(other.data);
            }
            kepts.by_resource.insert(resource, k.clone());
            kepts.by_data.insert(data, k.clone());
            None
        });
        if let Some(data) = other {
            release(Block { buffer: k.buffer.clone(), data: k.data, size: k.size });
            return Ok(data);
        }
        book().get_or_insert_with(Book::default).kept(key, before.is_some());
        COPIES.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(key);
        ANY.store(true, Relaxed);
        add(MADE + case as usize, 1);
        add(MADE_BYTES, total);
        tracing::debug!(resource, ?case, bytes = total, row_pitch = footprint.Footprint.RowPitch, "copy-back of textures: a buffer made");
        Ok(data)
    }

    /// The title released `resource`: its buffer goes.
    pub(crate) fn forget(resource: usize) {
        if !any() {
            return;
        }
        let Some(k) = with_kept_mut(|kepts| {
            let k = kepts.by_resource.remove(&resource)?;
            kepts.by_data.remove(&k.data);
            Some(k)
        }) else {
            return;
        };
        let key = Arc::as_ptr(&k.copy) as usize;
        if let Some(b) = book().as_mut() {
            b.forget(key);
        }
        if let Some(c) = COPIES.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
            c.remove(&key);
        }
        release(Block { buffer: k.buffer.clone(), data: k.data, size: k.size });
    }

    /// The title reads the buffer at `address` (a reader's pointer: a buffer's start), a read point: the buffer is
    /// brought up to date first ([`copy_back`]). Nothing for an address of no buffer.
    pub fn read_buffer(address: usize) {
        if !any() || address == 0 {
            return;
        }
        if let Some(Some(k)) = with_kept(|k| k.by_data.get(&address).cloned()) {
            copy_back(&k);
        }
    }

    /// The title reads the buffer of `resource`'s texture: brought up to date first ([`copy_back`]).
    pub fn read_texture(resource: usize) {
        if !any() {
            return;
        }
        if let Some(Some(k)) = with_kept(|k| k.by_resource.get(&resource).cloned()) {
            copy_back(&k);
        }
    }

    /// A read of `k`'s buffer: if a submission wrote the texture since its last copy-back, the wait for every flight
    /// in the air that uses it, then the copy of its level into the buffer on the copy queue, waited for on its own
    /// fence (see the file).
    fn copy_back(k: &Kept) {
        let key = Arc::as_ptr(&k.copy) as usize;
        add(READS, 1);
        let Some(plan) = book().as_ref().and_then(|b| b.read(key)) else {
            add(NOTHING_NEW, 1);
            return;
        };
        let waited = std::time::Instant::now();
        crate::host::wait_finished(plan.wait_for);
        let copying = std::time::Instant::now();
        add(WAIT_US, (copying - waited).as_micros() as u64);
        let copied = copy_on_queue(k);
        add(COPY_US, copying.elapsed().as_micros() as u64);
        if !copied {
            add(NOT_COPIED, 1);
            return;
        }
        add(COPIED_BACK, 1);
        add(COPIED_BYTES, k.size);
        if let Some(b) = book().as_mut() {
            b.copied(key, plan.generation);
        }
    }

    /// A copy list of ours, reused copy-back after copy-back (one at a time: the lock that holds it).
    struct Recorder {
        allocator: ID3D12CommandAllocator,
        list: ID3D12GraphicsCommandList,
    }

    // SAFETY: D3D12 objects are free-threaded; the recorder is used by one thread at a time (its lock).
    unsafe impl Send for Recorder {}

    impl Recorder {
        fn new(device: &ID3D12Device) -> windows::core::Result<Recorder> {
            // SAFETY: plain object creation; the list is closed at once, to be reset at its first copy.
            unsafe {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
                list.Close()?;
                Ok(Recorder { allocator, list })
            }
        }
    }

    /// Records into `list` the copy of subresource 0 of `texture` (in the common state, which a copy list promotes to
    /// the copy source) into `buffer` at `footprint`.
    pub(crate) fn record_copy(
        list: &ID3D12GraphicsCommandList,
        texture: &ID3D12Resource,
        buffer: &ID3D12Resource,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    ) {
        // SAFETY: an open list; both resources are live for it.
        unsafe {
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        }
    }

    /// `k`'s texture copied into its buffer on the layer's copy queue, waited for on that queue's own fence. False if
    /// the host refused.
    fn copy_on_queue(k: &Kept) -> bool {
        let Some(host) = crate::host::host() else { return false };
        static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);
        let mut recorder = RECORDER.lock().unwrap_or_else(|e| e.into_inner());
        if recorder.is_none() {
            *recorder = Recorder::new(&host.device).ok();
        }
        let Some(r) = recorder.as_mut() else { return false };
        // SAFETY: the list's last copy has run (each is waited for below); the resources are live.
        let recorded = unsafe {
            r.allocator.Reset().is_ok() && r.list.Reset(&r.allocator, None).is_ok() && {
                record_copy(&r.list, &k.copy.texture, &k.buffer, k.footprint);
                r.list.Close().is_ok()
            }
        };
        let Some(list) = recorded.then(|| r.list.cast::<ID3D12CommandList>().ok()).flatten() else { return false };
        // (Named while it runs: a submission that names the texture goes to the card behind it, build plan D5's
        // ordering.)
        crate::host::with_copy_queue_sync_naming(&host.device, &[Arc::as_ptr(&k.copy) as usize], |queue| {
            // SAFETY: a closed copy list of ours naming live resources; the queue's fence is waited for after it.
            unsafe { queue.ExecuteCommandLists(&[Some(list.clone())]) }
        })
        .is_ok()
    }

    /// A Map of texture `resource` with read range `read` and out pointer `out` (`crate::resource` `map`): the address
    /// to hand the title in place of the texture's memory, if any. A read lock (mode 1, `crate::copyback::lock_mode`)
    /// of a texture the host writes or wrote is answered with its buffer, brought up to date first; a Map with an
    /// offset keeps title memory (counted, said once); any other Map is the texture's memory.
    pub(crate) fn mapped(resource: crate::object::This, read: *const std::ffi::c_void, out: *mut *mut u8) -> Option<*mut u8> {
        const READ: u8 = 1;
        if super::super::lock_mode(resource, out) != Some(READ) {
            return None;
        }
        if crate::resource::title_fills(resource) && !crate::texture::host_wrote(resource as usize) {
            return None;
        }
        let mut begin = [0u8; 8];
        let offset = if read.is_null() || !crate::host::read_into(read.cast(), &mut begin) { 0 } else { usize::from_le_bytes(begin) };
        if offset != 0 {
            add(MAP_OFFSET, 1);
            once!(offset, "copy-back of textures: a read Map of a texture the card writes adds an offset: answered with title memory");
            return None;
        }
        let address = texture_buffer(resource as usize, Case::ReadMap).ok()?;
        read_buffer(address);
        Some(address as *mut u8)
    }

    // ----- An item's block -----

    /// Whether texture `resource` is one the card writes, as an item's block needs it: a resource object of ours with
    /// console memory (not at a handle), neither depth nor multisampled, that the host renders to or writes, or wrote
    /// by a copy or resolve, and has a host copy.
    pub fn card_written(resource: usize) -> bool {
        let this = resource as crate::object::This;
        if !crate::resource::is_resource(this) {
            return false;
        }
        let Some((_, desc)) = crate::resource::texture_memory(this) else {
            return false;
        };
        const DEPTH: u32 = 0x2;
        desc.flags() & DEPTH == 0
            && desc.samples() <= 1
            && (!crate::resource::title_fills(this) || crate::texture::host_wrote(resource))
            && crate::resource::host_copy(this).is_some()
    }

    /// A block for an item over card-written texture `resource` ([`card_written`]) of the title's level `level` and
    /// slice `slice`, rows at the item's pitch `pitch`, at least `size` bytes: its address.
    pub fn item_block(resource: usize, level: u32, slice: u32, pitch: u32, size: u32) -> Result<usize, &'static str> {
        let this = resource as crate::object::This;
        let copy = crate::resource::host_copy(this).ok_or("no host copy of the texture")?;
        let host = crate::host::host().ok_or("no host")?;
        // SAFETY: a live texture.
        let d = unsafe { copy.texture.GetDesc() };
        let mips = u32::from(d.MipLevels).max(1);
        let subresource = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { level } else { level + slice * mips };
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut rows = 0u32;
        // SAFETY: outputs for one subresource.
        unsafe { host.device.GetCopyableFootprints(&d, subresource, 1, 0, Some(&raw mut footprint), Some(&raw mut rows), None, None) };
        if footprint.Footprint.RowPitch == 0 || rows == 0 {
            return Err("no copyable footprint of the item's level");
        }
        // Rows in order at the item's pitch, which its getter reads with; a pitch the host's copy cannot write is said,
        // and the host's taken.
        if pitch >= footprint.Footprint.RowPitch && pitch.is_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT) {
            footprint.Footprint.RowPitch = pitch;
        } else {
            add(PITCH_DIFFERS, 1);
            once!(pitch, host = footprint.Footprint.RowPitch, "copy-back of textures: a readback item's row pitch is not one the host's copy can write: its block's rows are at the host's");
        }
        let bytes = u64::from(footprint.Footprint.RowPitch) * u64::from(rows) * u64::from(footprint.Footprint.Depth.max(1));
        let block = Block::make(bytes.max(u64::from(size))).ok_or("no read-back buffer")?;
        let data = block.data;
        add(MADE + Case::Item as usize, 1);
        add(MADE_BYTES, block.size);
        add(ITEMS, 1);
        with_kept_mut(|k| k.items.insert(data, ItemBlock { block, resource, subresource, footprint }));
        ANY.store(true, Relaxed);
        Ok(data)
    }

    /// The title records its copy of an item's level at the item's destination `block`, in title list `list`: the copy
    /// of the texture's level into the block, recorded there. False if `block` is no block of ours.
    pub fn item_copy(list: usize, block: usize) -> bool {
        let found = with_kept(|k| {
            k.items.get(&block).map(|b| (b.block.buffer.clone(), b.resource, b.subresource, b.footprint))
        })
        .flatten();
        let Some((buffer, resource, subresource, footprint)) = found else {
            return false;
        };
        if crate::list::copy_into_block(list as crate::object::This, resource as crate::object::This, subresource, &buffer, footprint) {
            add(ITEM_COPIES, 1);
        } else {
            add(ITEM_NOT_COPIED, 1);
            once!(resource, "copy-back of textures: a readback item's copy into its block was not recorded");
        }
        true
    }

    /// The title frees an item's copy destination `block`: the block goes. False if `block` is no block of ours.
    pub fn item_free(block: usize) -> bool {
        let Some(b) = with_kept_mut(|k| k.items.remove(&block)) else {
            return false;
        };
        add(ITEMS_FREED, 1);
        release(b.block);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: usize = 0x10;
    const OTHER: usize = 0x20;
    const COPY: usize = 0x1000;

    /// One copy-back per generation, and none without a read: a texture written by a submission is copied at its next
    /// read, after waiting for the last submission that used it; a read with nothing new copies nothing.
    #[test]
    fn a_texture_written_is_copied_back_once_at_its_next_read() {
        let mut b = Book::default();
        b.kept(COPY, false);
        assert_eq!(b.read(COPY), None, "nothing written");
        b.used(LIST, COPY, true);
        assert_eq!(b.read(COPY), None, "noted, not yet submitted");
        b.submitting(7, [LIST]);
        let plan = b.read(COPY).expect("written");
        assert_eq!(plan, Plan { wait_for: 7, generation: 1 });
        b.copied(COPY, plan.generation);
        assert_eq!(b.read(COPY), None, "one copy-back per generation");
        // A later submission that only reads it: no new generation, but the wait is for it.
        b.used(OTHER, COPY, false);
        b.submitting(8, [OTHER]);
        assert_eq!(b.read(COPY), None);
        b.used(LIST, COPY, true);
        b.used(OTHER, COPY, true);
        b.submitting(9, [LIST, OTHER]);
        assert_eq!(b.read(COPY), Some(Plan { wait_for: 9, generation: 2 }), "one generation per submission");
    }

    /// A texture whose host copy existed before its buffer may hold a write sent before: copied at the first read once a
    /// list has left it in the common state (a copy queue takes it only there), not before.
    #[test]
    fn a_write_before_the_buffer_is_copied_once_a_list_left_the_texture_common() {
        let mut b = Book::default();
        b.kept(COPY, true);
        assert_eq!(b.read(COPY), None, "its state is not known to be the common one");
        b.used(LIST, COPY, false);
        b.submitting(3, [LIST]);
        assert_eq!(b.read(COPY), Some(Plan { wait_for: 3, generation: 1 }));
        assert!(b.gen_of(COPY).unwrap().common);
    }

    /// Lists that never used a texture with a buffer, and textures with none, are not noted; a forgotten texture is
    /// read as none.
    #[test]
    fn only_textures_with_a_buffer_are_noted() {
        let mut b = Book::default();
        b.used(LIST, COPY, true);
        assert!(b.lists.is_empty(), "no buffer: nothing noted");
        b.kept(COPY, false);
        b.used(LIST, COPY, true);
        b.forget(COPY);
        b.submitting(1, [LIST]);
        assert_eq!(b.read(COPY), None);
    }

    #[test]
    fn the_write_states_are_the_hosts() {
        assert!(writes(0x8), "unordered access");
        assert!(writes(0x4), "render target");
        assert!(writes(0x400), "copy destination");
        assert!(!writes(0x40 | 0x80), "shader reads");
        assert!(!writes(0x800), "copy source");
        assert!(!writes(0), "common");
    }

    /// WARP, the plan's row: a read of a texture's buffer while a writer flight is still in the air. The writer, on the
    /// direct queue, copies new texels (2) into the texture and leaves it in the common state, held back behind a fence
    /// of the test's until a helper thread lets it go. With the wait for the writer, the copy-back on a copy queue of its
    /// own (the texture promoted from the common state, `record_copy`), waited for on its own fence, returns the
    /// writer's texels; without it (negative control), the texels from before (1).
    #[cfg(windows)]
    #[test]
    fn warp_a_read_while_a_writer_is_in_the_air_returns_the_writers_texels() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_FLOAT, DXGI_SAMPLE_DESC};
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::Interface;
        let Some(device) = crate::inplace::tests::warp() else {
            eprintln!("no software device: skipped");
            return;
        };
        const SIDE: u32 = 64;
        // SAFETY (the rest): D3D12 calls on objects of this test, each waited for before its objects go.
        unsafe {
            let texture_desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(SIDE),
                Height: SIDE,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let (mut rows, mut total) = (0u32, 0u64);
            device.GetCopyableFootprints(&texture_desc, 0, 1, 0, Some(&mut footprint), Some(&mut rows), None, Some(&mut total));
            let buffer = |heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> ID3D12Resource {
                let mut made: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &D3D12_RESOURCE_DESC {
                            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                            Width: total,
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
                made.unwrap()
            };
            let upload = |value: f32| {
                let b = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut data = std::ptr::null_mut();
                b.Map(0, None, Some(&mut data)).unwrap();
                let floats = std::slice::from_raw_parts_mut(data.cast::<f32>(), total as usize / 4);
                floats.fill(value);
                b.Unmap(0, None);
                b
            };
            let queue = |kind| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() });
            let direct = queue(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let copy = queue(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            let wait_for = |fence: &ID3D12Fence, value: u64| {
                fence.SetEventOnCompletion(value, event).unwrap();
                WaitForSingleObject(event, INFINITE);
            };
            for wait in [true, false] {
                let mut texture: Option<ID3D12Resource> = None;
                device
                    .CreateCommittedResource(
                        &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                        D3D12_HEAP_FLAG_NONE,
                        &texture_desc,
                        D3D12_RESOURCE_STATE_COMMON,
                        None,
                        &mut texture,
                    )
                    .unwrap();
                let texture = texture.unwrap();
                // A writer list: the texels from `from`, the texture left in the common state.
                let writer = |from: &ID3D12Resource| -> (ID3D12CommandAllocator, ID3D12GraphicsCommandList) {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    list.ResourceBarrier(&[crate::host::transition(&texture, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&texture),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                    };
                    let source = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(from),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                    };
                    list.CopyTextureRegion(&to, 0, 0, 0, &source, None);
                    list.ResourceBarrier(&[crate::host::transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
                    list.Close().unwrap();
                    (allocator, list)
                };
                let (old, new) = (upload(1.0), upload(2.0));
                let flights: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let first = writer(&old);
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                direct.Signal(&flights, 1).unwrap();
                wait_for(&flights, 1);
                // The writer flight, held behind the gate.
                let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                let second = writer(&new);
                direct.Wait(&gate, 1).unwrap();
                direct.ExecuteCommandLists(&[Some(second.1.cast().unwrap())]);
                direct.Signal(&flights, 2).unwrap();
                assert!(flights.GetCompletedValue() < 2, "the writer is in the air");
                let opener = wait.then(|| {
                    let gate = gate.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        gate.Signal(1).unwrap();
                    })
                });
                // The read: the wait for every flight in the air that uses the texture, then the copy-back on the copy
                // queue, waited for on its own fence.
                if wait {
                    wait_for(&flights, 2);
                }
                let back = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None).unwrap();
                record_copy(&list, &texture, &back, footprint);
                list.Close().unwrap();
                copy.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                let copied: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                copy.Signal(&copied, 1).unwrap();
                wait_for(&copied, 1);
                let mut data = std::ptr::null_mut();
                back.Map(0, None, Some(&mut data)).unwrap();
                let texel = data.cast::<f32>().read();
                back.Unmap(0, None);
                if wait {
                    assert_eq!(texel, 2.0, "the writer's texels");
                } else {
                    assert_eq!(texel, 1.0, "negative control: without the wait, the texels from before");
                    gate.Signal(1).unwrap();
                }
                if let Some(opener) = opener {
                    opener.join().unwrap();
                }
                // The writer has run before its objects go.
                wait_for(&flights, 2);
                drop((first, second, allocator, list));
            }
        }
    }

    #[test]
    fn the_line_says_what_was_made_and_copied() {
        let mut c = [0u64; N];
        c[MADE + Case::WaterTarget as usize] = 2;
        c[MADE + Case::ReadMap as usize] = 1;
        c[READS] = 10;
        c[NOTHING_NEW] = 7;
        c[COPIED_BACK] = 3;
        let text = line(&c);
        assert!(text.contains("buffers made 3"), "{text}");
        assert!(text.contains("water targets 2"), "{text}");
        assert!(text.contains("reads 10, 7 with nothing new, 3 copied back"), "{text}");
    }
}
