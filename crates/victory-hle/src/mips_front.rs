//! The textures part's front end (build plan part A3, `VICTORY_TEXTURES`): the handlers of victory-loader `textures`'
//! groups and their placing, each group whole or not at all, after the pager's group.
//!
//! **This file re-expresses the title's own functions.** The mip streaming's functions that name memory
//! ([`residency_update`] and the rest of "The mip streaming, replaced" below) are the title's functions re-expressed in
//! Rust from their decompilation and disassembly, branch for branch, their slot, entry and texture writes and their
//! calls as the title's, with only the lines that name memory changed. Their source is the larp project's
//! `apps/larp/src/mips.rs` (GPL-3.0, as this program is), ported under the asset policy's second exception
//! (`docs/asset-policy.md`): Rust only, no byte of the title, hook sites as offset, length and BLAKE3, behind
//! `VICTORY_TEXTURES`. The other handlers are adapted from larp's `apps/larp/src/hooks.rs` (`streamed_final`,
//! `view_pool_free`, `stream_band_choice`, `video_planes`, `mip_counts`).
//!
//! - **The mip streaming, replaced** (victory-gpu `mips`): where the title asked its allocator for a range of its
//!   memory, the layer hands out a handle; a read's destination is the layer's buffer for the handle's open change; a
//!   mapping command is a change of the handle's level set or nothing; a free is the handle's release; a view at a
//!   handle is the layer's view. The functions run where the title's did: the mip functions on the stream tick's
//!   thread under `g_tex_mip_lock`, the address getter and the view writers on whatever thread makes or views a
//!   texture, the reader where the title calls it. Placed only with the pager's group in its full mode, in one group
//!   with it ([`mip_hooks`], victory-hle `pager_front`): the pager has no pool pages to map then, and the levels have
//!   no title memory.
//! - **The streamed chunks** (victory-gpu `streamed`): the title's walk of a placed resource map's physical chunks is
//!   replaced by the layer's (it does nothing else on a console whose two windows are apart, and with the pager's group
//!   the chunks lie in neither: [`chunks_placed`]); the two releases are detoured, the chunks told before the title's
//!   function gives them back ([`chunk_released`], [`map_released`]).
//! - **The view pool's frees** (victory-gpu `slotfree`): the title's free of a view slot is held back until no list in
//!   flight can name the slot; the function as it was pushes it then ([`view_pool_freed`]).
//! - **The band choice** (victory-gpu `cardmem`): the title's choice of a streamed texture's band, replaced by the same
//!   rule less the texture detail asked for ([`stream_band`]).
//! - **The video planes** (victory-gpu `texevents`): after the title's write-back of a decoded frame's planes, each
//!   present plane of the set just decoded is an event of its texture ([`planes_written_back`]).
//! - **The mip counts** (diagnostics builds, with the full mode): the mip streaming's decisions, each run as it was and
//!   counted ([`counted`]).
//!
//! Left out of larp's: its loaded textures' handles (`tex_init_loaded_q`, `tex_release`, the processor's sampler view
//! fills, the wind's readbacks, the rows read from memory, the colour ramp's calls): a loaded texture stays in the
//! arena, title memory, on the event path (victory-gpu `texevents`), so its readers read it there as the title does.

use std::sync::atomic::{AtomicUsize, Ordering};

use victory_gpu::streamed::{Release, Windows};
use victory_loader::detour::Hook;
use victory_loader::pager::PAGER;
use victory_loader::textures as table;

/// The title's image, and its functions as they were (the detoured ones).
static BASE: AtomicUsize = AtomicUsize::new(0);
static RELEASE: AtomicUsize = AtomicUsize::new(0);
static RELEASE_MAP: AtomicUsize = AtomicUsize::new(0);
static VIEW_POOL_FREE: AtomicUsize = AtomicUsize::new(0);
static WRITEBACK: AtomicUsize = AtomicUsize::new(0);

/// The pager's windows as the title's globals hold them now.
fn windows() -> Windows {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's globals, eight bytes each, in its mapped image, at offsets of this build's table.
    let read = |at: usize| unsafe { ((base + at) as *const usize).read_volatile() };
    Windows { cpu: read(PAGER.window_a), size: read(PAGER.window_size), gpu: read(PAGER.window_b) }
}

/// The physical chunks of a resource map as the title lays it out: counts of virtual and physical chunks at +0 and +1,
/// chunks of 24 bytes `{source, destination, size}` from +16, the physical ones after the virtual ones; (destination,
/// size) of each.
///
/// # Safety
/// `map` is a resource map the title passed to one of its functions, alive for the call.
unsafe fn physical_chunks(map: *const u8) -> Vec<(usize, usize)> {
    // SAFETY: by the contract, the header and the chunks it counts.
    unsafe {
        let (virtuals, physicals) = (usize::from(map.read()), usize::from(map.add(1).read()));
        (virtuals..virtuals + physicals)
            .map(|i| {
                let chunk = map.add(16 + 24 * i).cast::<u64>();
                (chunk.add(1).read_unaligned() as usize, chunk.add(2).read_unaligned() as usize)
            })
            .collect()
    }
}

/// In place of `xmem_pager_writeback_ranges_if_unaliased_q(map)`: the map's physical chunks are final. The title's
/// function does nothing else on a console with a card (its cache lines are the console's concern), and its result is
/// read by no caller.
extern "system" fn chunks_placed(map: *const u8) {
    // SAFETY: the map the title passed, alive for this call.
    let chunks = unsafe { physical_chunks(map) };
    victory_gpu::streamed::placed(windows(), &chunks);
}

/// In place of `xmem_stream_free_single_chunk_q(address, size, is_physical)`: a physical chunk stops being final, then
/// the function gives it back.
extern "system" fn chunk_released(address: u64, size: u64, is_physical: u64) -> u64 {
    // SAFETY: the function as it was, three arguments.
    let original: extern "system" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(RELEASE.load(Ordering::Acquire)) };
    // A byte, in the low byte of its register.
    if is_physical & 0xff != 0 {
        victory_gpu::streamed::released(windows(), address as usize, size as usize, Release::Chunk);
    }
    original(address, size, is_physical)
}

/// In place of `xmem_resource_map_release_q(manager, map)`: the map's physical chunks that go back other than through
/// the single chunk's release (under 0x801 bytes, to the tiny slab; all of a map with a page count at +2) stop being
/// final, then the function releases the map.
extern "system" fn map_released(manager: usize, map: *const u8) -> u64 {
    // SAFETY: the function as it was, two arguments.
    let original: extern "system" fn(usize, *const u8) -> u64 = unsafe { std::mem::transmute(RELEASE_MAP.load(Ordering::Acquire)) };
    // SAFETY: the map the title passed, alive for this call.
    let (whole, chunks) = unsafe { (map.add(2).cast::<u16>().read_unaligned() != 0, physical_chunks(map)) };
    let w = windows();
    for (address, size) in chunks {
        if address != 0 && (whole || size < 0x801) {
            victory_gpu::streamed::released(w, address, size, Release::InMap);
        }
    }
    original(manager, map)
}

/// In place of `desc_view_pool_free(slot)`: the slot is held back from the title's pool until no list in flight can
/// name it, when the function as it was pushes it (victory-gpu `slotfree`). The function's result was its
/// compare-and-exchange's leftover, which no caller reads.
extern "system" fn view_pool_freed(slot: u64) -> u64 {
    victory_gpu::slotfree::defer(slot);
    0
}

/// In place of `tex_stream_band_from_thresholds(d2, thresholds, n, scale) -> band` (`xmm0`, `rdx`, `r8d`, `xmm3`): the
/// title's rule, less the texture detail asked for (victory-gpu `cardmem::stream_band`).
extern "system" fn stream_band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    // With none the title reads nothing (the pointer need not be one).
    let thresholds: &[f32] = if n == 0 || thresholds.is_null() {
        &[]
    } else {
        // SAFETY: the title's `n` thresholds, as the function it replaces reads them.
        unsafe { std::slice::from_raw_parts(thresholds, n as usize) }
    };
    victory_gpu::cardmem::stream_band(d2, thresholds, scale, victory_gpu::cardmem::texture_drop())
}

/// In place of `tex_bink_writeback_frame_planes(player)`: the function itself (it writes cache lines back), then, as it
/// decides, each present plane of the set just decoded is an event of its texture (victory-gpu `texevents`), its length
/// the plane's `Allocate` dword (A: read as the plane's bytes). Wrapped: one argument in `rcx`; the other argument
/// registers are passed on as they come and `rax` is passed back.
extern "system" fn planes_written_back(player: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(WRITEBACK.load(Ordering::Acquire)) };
    let result = original(player, b, c, d);
    let p = player as *const u8;
    if p.is_null() {
        return result;
    }
    let v = table::PLAYER;
    // SAFETY: the player the title passed, alive through its own call; the offsets are this build's.
    let (no_textures, state, set) =
        unsafe { (p.add(v.no_textures_at).read(), p.add(v.state_at).read(), p.add(v.set_at).cast::<u32>().read_unaligned()) };
    if no_textures != 0 || state != v.playing || set >= v.sets {
        return result;
    }
    for plane in 0..v.planes as usize {
        // SAFETY: as above: the set's planes, `plane_stride` bytes each.
        let (buffer, allocate) = unsafe {
            let at = p.add(v.sets_at + v.set_stride * set as usize + v.plane_stride * plane);
            (at.cast::<u64>().read_unaligned() as usize, at.add(8).cast::<u32>().read_unaligned() as usize)
        };
        if allocate != 0 && buffer != 0 {
            victory_gpu::texevents::video_plane(buffer, allocate);
        }
    }
    result
}

/// Places the part's built groups (victory-loader `textures::built`) in the image of `size` bytes at `base`, each
/// whole or not at all, and says which. The number placed.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet; the pager's group is in place.
pub unsafe fn install(base: usize, size: usize) -> usize {
    BASE.store(base, Ordering::Relaxed);
    let handler = |f: *const ()| f as usize;
    let groups: [(&str, Vec<(&str, Hook)>); 4] = [
        (
            "streamed",
            vec![
                (table::STREAMED[0].0, Hook::Replace { site: table::STREAMED[0].1, handler: handler(chunks_placed as *const ()) }),
                (
                    table::STREAMED[1].0,
                    Hook::Detour { site: table::STREAMED[1].1, handler: handler(chunk_released as *const ()), original: &RELEASE },
                ),
                (
                    table::STREAMED[2].0,
                    Hook::Detour { site: table::STREAMED[2].1, handler: handler(map_released as *const ()), original: &RELEASE_MAP },
                ),
            ],
        ),
        (
            "view_pool_free",
            vec![(
                table::VIEW_POOL_FREE[0].0,
                Hook::Detour {
                    site: table::VIEW_POOL_FREE[0].1,
                    handler: handler(view_pool_freed as *const ()),
                    original: &VIEW_POOL_FREE,
                },
            )],
        ),
        (
            "stream_band",
            vec![(table::STREAM_BAND[0].0, Hook::Replace { site: table::STREAM_BAND[0].1, handler: handler(stream_band as *const ()) })],
        ),
        (
            "video_planes",
            vec![(
                table::VIDEO_PLANES[0].0,
                Hook::Detour { site: table::VIDEO_PLANES[0].1, handler: handler(planes_written_back as *const ()), original: &WRITEBACK },
            )],
        ),
    ];
    let mut placed = 0;
    for (group, hooks) in &groups {
        // SAFETY: by the caller; each handler has its function's signature and does what the title's callers rely on
        // (above).
        match unsafe { victory_loader::detour::place_all(base, size, hooks) } {
            Ok(()) => {
                placed += 1;
                if *group == "view_pool_free" {
                    victory_gpu::slotfree::placed(VIEW_POOL_FREE.load(Ordering::Acquire));
                }
                tracing::info!("textures (VICTORY_TEXTURES): the {group} group placed (build {})", victory_loader::pager::BUILD);
            }
            Err(refused) => {
                tracing::warn!("textures (VICTORY_TEXTURES): the {group} group not placed, nothing of it is ({refused})");
            }
        }
    }
    // The mip counts (diagnostics builds), with the full mode: the title's decisions counted.
    #[cfg(feature = "diagnostics")]
    if mips_replaced() {
        // SAFETY: by the caller; each handler runs the function as it was.
        match unsafe { victory_loader::detour::place_all(base, size, &counted()) } {
            Ok(()) => {
                placed += 1;
                tracing::info!("textures (VICTORY_TEXTURES): the mip_counts group placed (the title's decisions counted)");
            }
            Err(refused) => tracing::warn!("textures (VICTORY_TEXTURES): the mip_counts group not placed ({refused})"),
        }
    }
    placed
}

// ===== The mip streaming, replaced (re-expressions of the title's functions; larp's `apps/larp/src/mips.rs`) =====
//
// Notation: `cur` the levels an entry holds now (qword 0 bits 0-2), `w` the levels it wants (bits 61-63), `n` the
// class's count of levels that reload whole (class dword +4 bits 24-26), `E` the class's level entries (dword +4 bits
// 0-2, one more when the class key is 0x10000000 or above); a count of `k` levels starts at entry `E - k`. Branch
// labels are the title's addresses, as larp names them.

use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

use victory_gpu::mips::{self as layer, Given, Kind, Range};
use victory_loader::textures::{MIP_CALLS, MIP_GLOBALS_REPLACED, MipCalls, MipGlobals};

/// The table of the build and where the image is.
struct At {
    c: MipCalls,
    g: MipGlobals,
    base: usize,
}

static AT: OnceLock<At> = OnceLock::new();

fn at() -> &'static At {
    AT.get().expect("set before the replacements are placed")
}

/// The job entry's texinfo bits.
const TEXINFO: u64 = 0x1FFF_FFFF_FFFF_FFF8;

/// A value of `T` at `at` (title memory, any alignment).
///
/// # Safety
/// `at` is readable for `T`.
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by the caller.
    unsafe { (at as *const T).read_unaligned() }
}

/// # Safety
/// `at` is writable for `T`.
unsafe fn put<T>(at: usize, value: T) {
    // SAFETY: by the caller.
    unsafe { (at as *mut T).write_unaligned(value) }
}

/// A block handed to title code by address, as the title's own stack blocks: 16-byte aligned, zeroed.
#[repr(C, align(16))]
struct Block<const N: usize>([u8; N]);

impl<const N: usize> Block<N> {
    fn new() -> Self {
        Self([0; N])
    }
    fn at(&self) -> usize {
        self.0.as_ptr() as usize
    }
    /// The address for title code that writes the block.
    fn at_mut(&mut self) -> usize {
        self.0.as_mut_ptr() as usize
    }
    fn u32(&mut self, offset: usize, value: u32) {
        self.0[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn u64(&mut self, offset: usize, value: u64) {
        self.0[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }
    fn f32(&mut self, offset: usize, value: f32) {
        self.u32(offset, value.to_bits());
    }
    fn u16(&mut self, offset: usize, value: u16) {
        self.0[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn get32(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.0[offset..offset + 4].try_into().expect("four bytes"))
    }
    fn get_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes(self.0[offset..offset + 2].try_into().expect("two bytes"))
    }
    fn get64(&self, offset: usize) -> u64 {
        u64::from_le_bytes(self.0[offset..offset + 8].try_into().expect("eight bytes"))
    }
    /// 16 bytes from title memory at `from`.
    ///
    /// # Safety
    /// `from` is readable for 16 bytes.
    unsafe fn copy16(&mut self, offset: usize, from: usize) {
        // SAFETY: by the caller.
        let bytes: [u8; 16] = unsafe { get(from) };
        self.0[offset..offset + 16].copy_from_slice(&bytes);
    }
}

/// The title's calls. Every argument goes as a full register or stack slot.
impl At {
    fn f(&self, rva: usize) -> usize {
        self.base + rva
    }
    /// # Safety
    /// `rva` is a title function of no argument.
    unsafe fn call0(&self, rva: usize) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f()
    }
    /// # Safety
    /// `rva` is a title function of these arguments.
    unsafe fn call1(&self, rva: usize, a: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a)
    }
    /// # Safety
    /// As [`At::call1`].
    unsafe fn call2(&self, rva: usize, a: u64, b: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b)
    }
    /// # Safety
    /// As [`At::call1`].
    unsafe fn call3(&self, rva: usize, a: u64, b: u64, c: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b, c)
    }
    /// # Safety
    /// As [`At::call1`].
    unsafe fn call4(&self, rva: usize, a: u64, b: u64, c: u64, d: u64) -> u64 {
        // SAFETY: by the caller.
        let f: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a, b, c, d)
    }

    fn pool_release(&self, bytes: u64) {
        // SAFETY: `xmem_stream_pool_release(bytes)`.
        unsafe { self.call1(self.c.pool_release, bytes) };
    }
    fn round_size(&self, bytes: u32) -> u32 {
        // SAFETY: `xmem_mip_round_alloc_size(bytes) -> bytes`.
        unsafe { self.call1(self.c.round_size, u64::from(bytes)) as u32 }
    }
    fn name_hash(&self, texinfo: usize) -> u64 {
        // SAFETY: `tex_mip_texinfo_name_hash(texinfo)`.
        unsafe { self.call1(self.c.name_hash, texinfo as u64) }
    }
    /// `xmem_stream_read_to_address_q` of level entry `entry` (from `extra` bytes into it) of the texinfo's file into
    /// `destination`.
    fn read(&self, texinfo: usize, entry: u32, extra: u32, destination: *mut u8, size: u32) {
        let c = &self.c;
        // SAFETY: the title's texinfo; `tex_mip_file_offset_q(texinfo, entry)`, `tex_mip_file_object_q(file index)`
        // (byte +4), then the read of (file, offset, destination, destination offset, size).
        unsafe {
            let offset = self.call2(c.file_offset, texinfo as u64, u64::from(entry)).wrapping_add(u64::from(extra));
            let file = self.call1(c.file_object, u64::from(get::<u8>(texinfo + 4)));
            let f: extern "system" fn(u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(self.f(c.read));
            f(file, offset, destination as u64, 0, u64::from(size));
        }
    }
    /// [`At::read`] of level entry `entry` (from `extra` bytes into it) into `handle`'s open change at `offset` of its
    /// range, `size` bytes; when `wants` is false no read is made, and that is counted.
    #[allow(clippy::too_many_arguments)]
    fn read_for(&self, handle: u64, wants: bool, texinfo: usize, entry: u32, extra: u32, offset: u32, size: u32) {
        if wants {
            self.read(texinfo, entry, extra, layer::read_into(handle, u64::from(offset), u64::from(size)), size);
        } else {
            layer::not_read(u64::from(size));
        }
    }
    fn take_storage(&self, texture: u64, from: u64) {
        // SAFETY: `tex_take_storage_or_release_deferred_q(texture, from)`.
        unsafe { self.call2(self.c.take_storage, texture, from) };
    }
    fn release_ref(&self, texture: u64) {
        // SAFETY: `tex_release_ref(texture)`.
        unsafe { self.call1(self.c.release_ref, texture) };
    }
    fn set_min_mip(&self, texture: u64, first: u32) {
        // SAFETY: `desc_texture_srv_set_min_mip(texture, 2, first)`.
        unsafe { self.call3(self.c.set_min_mip, texture, 2, u64::from(first)) };
    }
    fn slot_set_min_mip(&self, texinfo: usize, first: u32) {
        // SAFETY: `tex_mip_slot_srv_set_min_mip(slot index, first)`.
        unsafe { self.call2(self.c.slot_set_min_mip, u64::from(get::<u16>(texinfo + 6)), u64::from(first)) };
    }
    /// `tex_create_thunk(owner, desc, cpu 1, mapping 2, placement, bind 8, gpu 0, clear, packed 0, existing 0)`, placed
    /// at `address` with a view of `view_size` bytes, as both mip sites build it.
    fn create_texture(&self, owner: u64, class: Class, address: u64, view_size: u64) -> u64 {
        let mut placement = Block::<48>::new();
        placement.u64(0x10, address);
        placement.u64(0x18, view_size);
        let clear = Block::<16>::new();
        // SAFETY: the title's function of ten arguments; the blocks live through the call.
        unsafe {
            let f: extern "system" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64 =
                std::mem::transmute(self.f(self.c.create_texture));
            f(owner, class.desc() as u64, 1, 2, placement.at() as u64, 8, 0, clear.at() as u64, 0, 0)
        }
    }
    /// `tex_desc_to_d3d_desc_thunk(out, desc, bind, 1)`.
    fn d3d_desc(&self, out: &mut Block<56>, desc: usize, bind: u16) {
        // SAFETY: the title's description at `desc`; `out` 56 bytes.
        unsafe { self.call4(self.c.d3d_desc, out.at_mut() as u64, desc as u64, u64::from(bind), 1) };
    }
    fn tracked(&self, texture: usize) -> bool {
        // SAFETY: the title's texture and its global.
        unsafe { get::<u16>(texture + 0x12).wrapping_sub(1) < get::<u16>(self.base + self.g.tracked) }
    }
    fn class(&self, texinfo: usize) -> Class {
        // SAFETY: the title's texinfo.
        let key = unsafe { get::<u32>(texinfo) };
        Class(self.base + self.g.classes + 56 * (key as usize & 0xFFF))
    }
    fn slot(&self, texinfo: usize) -> Slot {
        // SAFETY: the title's slot array (a pointer to it) and texinfo.
        unsafe { Slot(get::<usize>(self.base + self.g.slots) + 16 * usize::from(get::<u16>(texinfo + 6))) }
    }
}

/// A class table entry (56 bytes).
#[derive(Clone, Copy)]
struct Class(usize);

impl Class {
    fn word(self, offset: usize) -> u16 {
        // SAFETY: inside the title's class entry.
        unsafe { get(self.0 + offset) }
    }
    fn key(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0) }
    }
    fn d1(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0 + 4) }
    }
    fn n(self) -> u32 {
        (self.d1() >> 24) & 7
    }
    /// Description flag 0x8000000: the view of a whole swap moves at the release, not at the swap-in.
    fn late_view(self) -> bool {
        self.d1() & 0x800_0000 != 0
    }
    /// `E`: the class's level entries.
    fn entries(self) -> u32 {
        (self.d1() & 7) + u32::from(self.key() >= 0x1000_0000)
    }
    /// The entry where a count of `k` levels starts.
    fn first(self, k: u32) -> u32 {
        self.entries().wrapping_sub(k)
    }
    /// The level entry's offset and pages in the full layout (4 KiB units).
    fn offset(self, entry: u32) -> u16 {
        self.word(24 + 2 * entry as usize)
    }
    fn pages(self, entry: u32) -> u16 {
        self.word(32 + 2 * entry as usize)
    }
    fn slices(self) -> u16 {
        self.word(40)
    }
    fn stride(self) -> u16 {
        self.word(42)
    }
    /// The full texture's bytes (+44) and the in-place base (+48).
    fn size(self) -> u32 {
        // SAFETY: inside the class entry.
        unsafe { get(self.0 + 44) }
    }
    fn base(self) -> u16 {
        self.word(48)
    }
    fn desc(self) -> usize {
        self.0 + 8
    }
}

/// A mip slot (16 bytes): +0 the texture, +8 a dword, +11 the loads pending, +12 the levels requested, +14 the levels
/// resident.
#[derive(Clone, Copy)]
struct Slot(usize);

impl Slot {
    fn texture(self) -> u64 {
        // SAFETY: the title's slot.
        unsafe { get(self.0) }
    }
    fn set_texture(self, texture: u64) {
        // SAFETY: as above.
        unsafe { put(self.0, texture) }
    }
    fn dword8(self) -> u32 {
        // SAFETY: as above.
        unsafe { get(self.0 + 8) }
    }
    fn pending(self) -> &'static std::sync::atomic::AtomicU8 {
        // SAFETY: the title's byte, which it changes with locked instructions.
        unsafe { &*((self.0 + 11) as *const std::sync::atomic::AtomicU8) }
    }
    fn requested(self) -> u8 {
        // SAFETY: as above.
        unsafe { get(self.0 + 12) }
    }
    fn set_requested(self, levels: u32) {
        // SAFETY: as above.
        unsafe { put(self.0 + 12, levels as u8) }
    }
    fn resident(self) -> u8 {
        // SAFETY: as above.
        unsafe { get(self.0 + 14) }
    }
    fn set_resident(self, levels: u32) {
        // SAFETY: as above.
        unsafe { put(self.0 + 14, levels as u8) }
    }
    /// The first level the view shows: of min(requested, resident) levels, 15 (the coarsest only) for none.
    fn shown(self, class: Class) -> u32 {
        let levels = self.requested().min(self.resident());
        if levels != 0 { class.first(u32::from(levels)) } else { 15 }
    }
}

/// A job entry (16 bytes): the levels and the texinfo, then the memory.
#[derive(Clone, Copy)]
struct Entry(usize);

impl Entry {
    fn levels(self) -> u64 {
        // SAFETY: the title's job entry.
        unsafe { get(self.0) }
    }
    fn texinfo(self) -> usize {
        (self.levels() & TEXINFO) as usize
    }
    fn cur(self) -> u32 {
        (self.levels() & 7) as u32
    }
    fn wanted(self) -> u32 {
        (self.levels() >> 61) as u32
    }
    fn memory(self) -> u64 {
        // SAFETY: as above.
        unsafe { get(self.0 + 8) }
    }
    fn set_memory(self, memory: u64) {
        // SAFETY: as above.
        unsafe { put(self.0 + 8, memory) }
    }
}

/// A texture's memory field.
fn memory(texture: u64) -> u64 {
    // SAFETY: the title's texture.
    unsafe { get(texture as usize + 0x18) }
}

fn set_memory(texture: u64, value: u64) {
    // SAFETY: the title's texture.
    unsafe { put(texture as usize + 0x18, value) }
}

/// A branch of the title's function that is not re-expressed (each named where it stands): one its callers cannot
/// reach, or one where the title itself stops at a breakpoint. Said, then the process stops.
fn unreached(address: u64, what: &str) -> ! {
    tracing::error!("mips: the title's branch at {address:#x} was reached ({what}), which is not re-expressed; stopping");
    std::process::abort()
}

/// The name hash the processor's reader finds its texture by, once a hand-out has seen it (0 until then).
static READER: AtomicU64 = AtomicU64::new(0);

/// Whether `hash` is the name hash of the texture the title's processor reads: the BLAKE3 of its eight bytes is the
/// table's (the value itself is not kept in the source).
fn is_reader(t: &At, hash: u64) -> bool {
    blake3::hash(&hash.to_le_bytes()).to_hex().as_str() == t.g.readback_name
}

/// The range of the class's texture at `texinfo` for a handle: `kind`, from level entry `first`, of `size` bytes
/// asked; `hash` the texinfo's name hash.
fn range_of(t: &At, kind: Kind, texinfo: usize, class: Class, first: u32, size: u32, hash: u64) -> Range {
    let mut desc = Block::<56>::new();
    t.d3d_desc(&mut desc, class.desc(), 8);
    let cpu_read = is_reader(t, hash);
    if cpu_read {
        READER.store(hash, Ordering::Relaxed);
    }
    // The title's view of a cube in a whole range names level 0 of the description shifted to the range's first level
    // (`desc_rewrite_texture_srv_mip_range` 0x144ECC67F, 0x144ECC6C6): the range's bytes are that image. The
    // description's array size (+4), kind (+6, 2 a cube), levels (+0xA) and flags (+0xC, +0xD), as the view writer
    // reads them from the texture's copy.
    let d = class.desc();
    // SAFETY: the class entry's description.
    let (array, dim, levels, flags12, flags13) =
        unsafe { (get::<u16>(d + 4), get::<u8>(d + 6), get::<u8>(d + 0xA), get::<u8>(d + 0xC), get::<i8>(d + 0xD)) };
    let shifted = kind == Kind::Whole
        && dim == 2
        && array < 7
        && flags13 >= 0
        && flags12 & 0x10 == 0
        && first != u32::from(levels).wrapping_sub(1);
    Range {
        kind,
        texinfo,
        // SAFETY: the class entry's first qword.
        class: unsafe { get(class.0) },
        desc: std::array::from_fn(|i| desc.get32(4 * i)),
        first,
        size: u64::from(size),
        cpu_read,
        shifted,
        content: None,
    }
}

/// An in-place handle for the class's texture at `texinfo`, of `size` bytes asked, from level entry `first`.
fn hand_out_in_place(t: &At, texinfo: usize, class: Class, first: u32, size: u32, hash: u64) -> u64 {
    layer::hand_out(&range_of(t, Kind::InPlace, texinfo, class, first, size, hash))
}

/// A whole handle of `size` (rounded) bytes: a small one fed into the title's stream-pool counter at its size by the
/// layer (victory-gpu `mips::hand_out_whole`), where larp added it to the residency update's counter.
fn hand_out_whole(t: &At, texinfo: usize, class: Class, first: u32, size: u32, hash: u64) -> u64 {
    layer::hand_out_whole(&range_of(t, Kind::Whole, texinfo, class, first, size, hash), size)
}

/// In place of `tex_mip_residency_update_q(job) -> issued seq` 0x140122CE0, with `tex_mip_drop_levels_q`,
/// `tex_mip_commit_levels_q` and `tex_mip_create_texture_fresh_range_q`, which only it calls: the job's drops, then
/// its loads, then the count and the job moved to the reading list, stamped with the reader's issued sequence. The
/// small ranges' bytes are fed into the counter by the layer at their hand-outs and releases, so the count given back
/// here is the job's pages alone (larp's counter of them stays 0).
extern "system" fn residency_update(job: u64) -> u64 {
    let t = at();
    let job = job as usize;
    // SAFETY: the title's job, its ring and entries, its lists; under the title's lock.
    unsafe {
        let (read_at, write_at) = (get::<u32>(job + 0x68), get::<u32>(job + 0x6C));
        if write_at != read_at {
            let ring = get::<usize>(job + 0x60);
            let (capacity, entries) = (get::<u32>(ring + 0x10), get::<usize>(ring));
            let mut i = read_at;
            loop {
                let entry = Entry(entries + 16 * i as usize);
                let levels = entry.levels();
                // 0x140122D5C: drops (cur > w) to none, or of an in-place set.
                if (levels & 7) as u8 > (levels >> 61) as u8 {
                    let texinfo = entry.texinfo();
                    if levels < 1 << 61 || u64::from(t.class(texinfo).n()) < levels >> 61 {
                        drop_levels(t, texinfo, entry);
                    }
                }
                i += 1;
                if i == capacity {
                    i = 0;
                }
                if write_at == i {
                    break;
                }
            }
        }
        let out = get::<i32>(job + 0x7C);
        if out < 0 {
            // 0x140122DBB
            t.pool_release(out.wrapping_mul(-65536) as i64 as u64);
        }
        let mut i = get::<u32>(job + 0x68);
        let write_at = get::<u32>(job + 0x6C);
        if write_at != i {
            let ring = get::<usize>(job + 0x60);
            let (capacity, entries) = (get::<u32>(ring + 0x10), get::<usize>(ring));
            loop {
                let entry = Entry(entries + 16 * i as usize);
                let texinfo = entry.texinfo();
                let class = t.class(texinfo);
                let (cur, w, n) = (entry.cur(), entry.wanted(), class.n());
                if cur >= w {
                    // 0x140122E98: a drop to a coarser whole set (or the same): one read of the set into a new whole
                    // range.
                    if w >= 1 && n >= w {
                        let first = class.first(w);
                        let bytes = u32::from(class.pages(first)) << 12;
                        let size = t.round_size(bytes);
                        let handle = hand_out_whole(t, texinfo, class, first, size, t.name_hash(texinfo));
                        entry.set_memory(handle);
                        // 0x140122F1B
                        t.read_for(handle, layer::wants_reads(handle), texinfo, first, 0, 0, bytes);
                        layer::issued(handle);
                        t.slot(texinfo).set_requested(entry.wanted());
                    }
                } else {
                    if cur == 0 {
                        let texture = if n >= w {
                            // 0x140123043: the first residency, whole.
                            let size = t.round_size(u32::from(class.pages(class.first(w))) << 12);
                            fresh_range(t, texinfo, class.first(w), size, class.size())
                        } else {
                            // 0x140122F52: the first residency, in place. The title placed the texture at its range
                            // plus class+48; nothing is added to a handle.
                            let hash = t.name_hash(texinfo);
                            let handle = hand_out_in_place(t, texinfo, class, class.first(w), class.size(), hash);
                            let view = u64::from(class.size().wrapping_sub(u32::from(class.base())));
                            // 0x140122FF3
                            t.create_texture(hash, class, handle, view)
                        };
                        if texture == 0 {
                            unreached(0x1_4012_3060, "tex_create gave no texture for a mip slot");
                        }
                        entry.set_memory(texture);
                    } else if n >= w {
                        // 0x140123015: whole -> whole.
                        let size = t.round_size(u32::from(class.pages(class.first(w))) << 12);
                        let handle = hand_out_whole(t, texinfo, class, class.first(w), size, t.name_hash(texinfo));
                        entry.set_memory(handle);
                    } else if n >= cur {
                        // 0x140122E62: whole -> in place.
                        let hash = t.name_hash(texinfo);
                        let handle = hand_out_in_place(t, texinfo, class, class.first(w), class.size(), hash);
                        entry.set_memory(handle);
                    }
                    // 0x14012306D (in place -> in place: the memory as it is).
                    commit_levels(t, entry.texinfo(), entry);
                }
                i += 1;
                if i == capacity {
                    i = 0;
                }
                if write_at == i {
                    break;
                }
            }
        }
        // 0x14012308B
        let pages_in = get::<i32>(job + 0x78);
        t.pool_release(i64::from(pages_in.wrapping_shl(16)) as u64);
        put::<u64>(job + 0x58, u64::MAX);
        let pending = t.base + t.g.jobs_pending;
        put::<usize>(pending, get::<usize>(get::<usize>(pending)));
        put::<usize>(job, 0);
        let reading = t.base + t.g.jobs_reading;
        let tail = t.base + t.g.jobs_reading_tail;
        let last = if get::<usize>(reading) != 0 { get::<usize>(tail) } else { reading };
        put::<usize>(last, job);
        put::<usize>(tail, job);
        let seq = t.call0(t.c.issued_seq);
        put::<u64>(job + 0x58, seq);
        seq
    }
}

/// `tex_mip_create_texture_fresh_range_q(texinfo, size, view size, &counter)` 0x145204D60: a whole handle of `size`
/// bytes holding the levels from entry `first`, and the texture placed at it with a view of `view` bytes (`size` when
/// 0). The title's allocation could fail and give no texture; a handle is never 0.
fn fresh_range(t: &At, texinfo: usize, first: u32, size: u32, view: u32) -> u64 {
    let class = t.class(texinfo);
    let hash = t.name_hash(texinfo);
    let handle = hand_out_whole(t, texinfo, class, first, size, hash);
    let view = if view != 0 { view } else { size };
    // 0x145204E12
    t.create_texture(hash, class, handle, u64::from(view))
}

/// The slot takes the job's new texture (the residency update's, at `memory`): its storage moves into the slot's
/// texture if it has one, else it becomes the slot's texture.
fn slot_takes(t: &At, slot: Slot, memory: u64) {
    if slot.texture() != 0 {
        t.take_storage(slot.texture(), memory);
    } else {
        slot.set_texture(memory);
        slot.set_resident(0);
    }
}

/// `tex_mip_commit_levels_q(texinfo, entry)` 0x1443C4850: the reads of the job's new levels. A whole set: one read of it
/// into the whole handle. In place: per new level entry (one read of them all for a single slice). The title's mapping
/// of the new levels' pages (pager op 2, per slice) is the handle's level set: set at its hand-out, or here for a
/// growth of the slot texture's handle. Every read asked, the change is issued.
fn commit_levels(t: &At, texinfo: usize, entry: Entry) {
    let slot = t.slot(texinfo);
    let (cur, w) = (entry.cur(), entry.wanted());
    if cur == 0 && w == 0 {
        // 0x1443C48CF
        slot.set_texture(entry.memory());
        slot.set_resident(0);
        return;
    }
    let class = t.class(texinfo);
    let n = class.n();
    if n >= w {
        // 0x1443C48DF: the whole set into the whole handle.
        let memory = entry.memory();
        let handle = if memory == 0 {
            // 0x1443C490B
            self::memory(slot.texture())
        } else if cur != 0 {
            memory
        } else {
            // The first residency: the handle is the new texture's memory.
            let handle = self::memory(memory);
            slot_takes(t, slot, memory);
            handle
        };
        let first = class.first(entry.wanted());
        let bytes = u32::from(class.pages(first)) << 12;
        // 0x1443C4BD8
        t.read_for(handle, layer::wants_reads(handle), texinfo, first, 0, 0, bytes);
        layer::issued(handle);
        return;
    }
    let (handle, held) = if cur == 0 {
        // 0x1443C48F5: the first residency, in place.
        slot_takes(t, slot, entry.memory());
        (self::memory(slot.texture()), 0)
    } else if n < cur {
        // 0x1443C4945: in place -> in place, the slot texture's handle grows.
        let handle = self::memory(slot.texture());
        layer::set_levels_of(handle, class.first(w));
        (handle, cur)
    } else {
        // 0x1443C48C1: whole -> in place, every level into the new handle.
        (entry.memory(), 0)
    };
    let wants = layer::wants_reads(handle);
    // 0x1443C4962
    let next = class.first(held + 1);
    let start = if held == 0 { 0 } else { class.offset(next) };
    let slices = class.slices();
    if slices != 0 {
        let to = u32::from(class.offset(next)) << 12;
        let last = class.first(w);
        let bytes = u32::from(class.pages(last).wrapping_add(class.offset(last)).wrapping_sub(start)) << 12;
        if slices == 1 {
            // 0x1443C4A7F: the new levels in one read.
            t.read_for(handle, wants, texinfo, next, 0, to, bytes);
            layer::issued(handle);
            return;
        }
    }
    if (held as u8) < (w as u8) {
        let mut k = held;
        loop {
            k += 1;
            let at = class.first(k);
            // SAFETY: the title's texinfo; `tex_mip_class_level_bytes(its first dword, level entry)`.
            let level = unsafe { t.call2(t.c.level_bytes, u64::from(get::<u32>(texinfo)), u64::from(at)) } as u32;
            if slices != 0 {
                let part = level & 0xFFF_0000;
                let mut from = 0u32;
                for slice in 0..u32::from(slices) {
                    let to = u32::from(class.offset(at)).wrapping_add(slice.wrapping_mul(u32::from(class.stride()))) << 12;
                    // 0x1443C4B41
                    t.read_for(handle, wants, texinfo, at, from, to, part);
                    from = from.wrapping_add(part);
                }
            }
            if k == w {
                break;
            }
        }
    }
    layer::issued(handle);
}

/// `tex_mip_drop_levels_q(texinfo, entry, &counter)` 0x1443C4D90: a drop to no level gives the slot texture's handle
/// back and releases or empties the texture; a drop in place shrinks the handle's level set (the title unmapped the
/// dropped levels' pages, pager op 5 per slice). A small whole handle's bytes go out of the counter with it (the
/// layer's feed).
fn drop_levels(t: &At, texinfo: usize, entry: Entry) {
    let slot = t.slot(texinfo);
    let (cur, w) = (entry.cur(), entry.wanted());
    if cur == 0 && w == 0 {
        // 0x1443C4F03
        if slot.dword8() == 0 && slot.texture() != 0 {
            t.release_ref(slot.texture());
            slot.set_texture(0);
            slot.set_resident(0);
        }
        return;
    }
    let class = t.class(texinfo);
    let n = class.n();
    let keep = if n >= cur {
        // 0x1443C4F1E: a whole set dropped. The residency update calls the drop only for w == 0 or n < w, so with
        // n >= cur > w, w is 0.
        if w != 0 {
            unreached(0x1_443C_4F4E, "a whole set dropped to some levels");
        }
        let size = t.round_size(u32::from(class.pages(class.first(cur))) << 12);
        // 0x1443C4F49: `tex_mip_free_fresh_range_q`.
        let texture = slot.texture();
        layer::release_whole(self::memory(texture), size);
        set_memory(texture, 0);
        entry.memory() != 0 || slot.dword8() != 0
    } else if w == 0 {
        // 0x1443C4EC9: in place, to none.
        let (dword8, memory) = (slot.dword8(), entry.memory());
        free_texture_va(slot.texture());
        memory != 0 || dword8 != 0
    } else {
        // 0x1443C4F6D: in place, to fewer.
        let handle = self::memory(slot.texture());
        layer::set_levels_of(handle, class.first(w));
        layer::issued(handle);
        if u32::from(slot.resident()) > w {
            slot.set_resident(w);
        }
        return;
    };
    if keep {
        // 0x1443C4F88
        t.take_storage(slot.texture(), 0);
        t.set_min_mip(slot.texture(), 0);
    } else {
        // 0x1443C4F5F
        t.release_ref(slot.texture());
        slot.set_texture(0);
    }
    slot.set_resident(0);
}

/// `tex_mip_free_texture_va_q(texture)` 0x14041DB90: an in-place texture's handle released and its memory field
/// cleared (the title gave the range's address space back), with no count.
fn free_texture_va(texture: u64) {
    let handle = memory(texture);
    if handle != 0 {
        layer::release_in_place(handle);
        set_memory(texture, 0);
    }
}

/// What the release of a whole handle of `size` (rounded) bytes leaves for the title's own count: none for a small
/// handle (the layer fed its bytes out), the size for a large one or a range that is no handle but large (as larp's
/// `release_whole(..).or((!small(size)).then_some(size))`).
fn title_count_back(given: Given, size: u32) -> Option<u32> {
    match given {
        Given::Fed(_) => None,
        Given::Title | Given::Nothing => (!layer::small(size) && size != 0).then_some(size),
    }
}

/// In place of `tex_mip_release_levels_q(texinfo, entry)` 0x140121C70: a job whose memory changed gives the old memory
/// back (entry +8) after its swap-in; the slot's counters and view as the title's.
extern "system" fn release_levels(texinfo: u64, entry: u64) -> u64 {
    let t = at();
    let (texinfo, entry) = (texinfo as usize, Entry(entry as usize));
    let cur = entry.cur();
    if cur == 0 {
        return 0;
    }
    let w = entry.wanted();
    let slot = t.slot(texinfo);
    let class = t.class(texinfo);
    let n = class.n();
    if n >= cur {
        // 0x140121D40: the old whole range.
        slot.set_requested(w);
        slot.pending().fetch_sub(1, Ordering::SeqCst);
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());
            let first = slot.shown(class);
            if class.late_view() {
                // 0x140121E9A
                t.set_min_mip(slot.texture(), first);
            } else {
                // 0x140121E82
                t.slot_set_min_mip(texinfo, first);
            }
        }
        let size = t.round_size(u32::from(class.pages(class.first(entry.cur()))) << 12);
        // 0x140121EE7: `xmem_mip_free_gpu_only`; 0x140121F02 the count.
        if let Some(bytes) = title_count_back(layer::release_whole(entry.memory(), size), size) {
            t.pool_release(u64::from(bytes));
        }
    } else if n >= w {
        // 0x140121CD4: the old in-place memory (in place -> whole).
        slot.set_requested(w);
        slot.pending().fetch_sub(1, Ordering::SeqCst);
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());
            // 0x140121DF5
            t.slot_set_min_mip(texinfo, slot.shown(class));
        }
        let at = class.first(entry.cur());
        let bytes = ((u32::from(class.offset(at)) + u32::from(class.pages(at))) << 12).wrapping_add(0xFFFF) & 0x3FFF_0000;
        // 0x140121E56, 0x140121E62: the unmap and the address space's free.
        layer::release_in_place(entry.memory());
        // 0x140121E73
        t.pool_release(u64::from(bytes));
    }
    0
}

/// In place of `tex_mip_release_ready_q(class key, levels, old memory)` 0x144FD2620: whether the old memory of a
/// releasing job has no read still to land (the title asked whether its pages were I/O-pinned).
extern "system" fn release_ready(key: u64, levels: u64, old: u64) -> u64 {
    let t = at();
    let cur = (levels & 7) as u32;
    if cur == 0 {
        return 1;
    }
    let class = Class(t.base + t.g.classes + 56 * (key as usize & 0xFFF));
    let n = class.n();
    if n < cur && u64::from(n) < levels >> 61 {
        return 1;
    }
    // 0x144FD2697
    if !layer::is_handle(old) {
        layer::front_premise(|| format!("a releasing job's old memory is no handle ({old:#x})"));
        return 1;
    }
    u64::from(!layer::reads_pending(old))
}

/// In place of `tex_mip_drop_ready_q(texinfo, levels)` 0x144FD26E0: whether the slot texture's handle has no read
/// still to land (the title asked whether the dropped levels' pages were I/O-pinned).
extern "system" fn drop_ready(texinfo: u64, levels: u64) -> u64 {
    let t = at();
    let texinfo = texinfo as usize;
    let (cur, w) = ((levels & 7) as u32, (levels >> 61) as u32);
    if cur == 0 && w == 0 {
        return 1;
    }
    let class = t.class(texinfo);
    if class.n() < cur {
        // 0x144FD2783
        if class.slices() == 0 {
            return 1;
        }
    } else if w != 0 {
        // 0x144FD272C
        return 1;
    }
    // 0x144FD2818, 0x144FD2762
    let handle = memory(t.slot(texinfo).texture());
    if !layer::is_handle(handle) {
        layer::front_premise(|| format!("a dropping texture's memory is no handle ({handle:#x})"));
        return 1;
    }
    u64::from(!layer::reads_pending(handle))
}

/// In place of `tex_mip_swap_in_levels(texinfo, entry)` 0x1443C4BF0: the slot texture takes the job's levels. A whole
/// set or a switch to a whole set: the texture's memory becomes the job's handle and the job keeps the old one for its
/// release (the title rounded an old in-place address down to 64 KiB; a handle is kept as it is). The view as the
/// title's.
extern "system" fn swap_in(texinfo: u64, entry: u64) -> u64 {
    let (texinfo, entry) = (texinfo as usize, Entry(entry as usize));
    let t = at();
    let slot = t.slot(texinfo);
    let texture = slot.texture();
    if texture == 0 {
        return 0;
    }
    let (cur, w) = (entry.cur(), entry.wanted());
    let class = t.class(texinfo);
    let n = class.n();
    if cur != 0 && (n >= cur || n >= w) {
        let old = memory(texture);
        let pitch = if n >= cur {
            // 0x1443C4C78
            let bytes = if n >= w {
                u32::from(class.pages(class.first(w))) << 12
            } else {
                class.size().wrapping_sub(u32::from(class.base()))
            };
            bytes >> 10
        } else {
            // 0x1443C4C9C
            4 * u32::from(class.pages(class.first(w)))
        };
        set_memory(texture, entry.memory());
        // SAFETY: the title's texture: the word +0xC and the dword +8.
        unsafe {
            let at = texture as usize;
            put::<u16>(at + 0xC, get::<u16>(at + 0xC) & 0xF000 | 0x400);
            put::<u32>(at + 8, pitch);
        }
        entry.set_memory(old);
        slot.pending().fetch_add(1, Ordering::SeqCst);
    } else {
        // 0x1443C4C52: the first residency, or in place -> in place.
        if slot.pending().load(Ordering::SeqCst) == 0 {
            slot.set_resident(entry.wanted());
        }
        entry.set_memory(0);
        slot.set_requested(entry.wanted());
    }
    // 0x1443C4D1E
    if !class.late_view() || entry.memory() == 0 {
        // 0x1443C4D8B
        t.set_min_mip(slot.texture(), slot.shown(class));
    }
    0
}

/// In place of `tex_mip_slot_free_memory_q(texinfo, &slot.texture) -> texture` 0x14516B5D0, with
/// `tex_mip_free_fresh_range_q`: the slot texture's handle released and the count given back (a small range by the
/// layer's feed), the slot returned to the free list.
extern "system" fn slot_free_memory(texinfo: u64, at_texture: u64) -> u64 {
    let t = at();
    let texinfo = texinfo as usize;
    // SAFETY: the title's slot field.
    let texture = unsafe { get::<u64>(at_texture as usize) };
    if memory(texture) != 0 {
        let class = t.class(texinfo);
        // SAFETY: the title's texinfo.
        let index = unsafe { get::<u16>(texinfo + 6) };
        let slot = t.slot(texinfo);
        let requested = u32::from(slot.requested());
        let in_place = if requested != 0 { class.n() < requested } else { class.n() == 0 };
        if in_place {
            // 0x14516B649
            free_texture_va(texture);
        } else {
            // SAFETY: the title's texinfo; `tex_mip_slot_requested_bytes_q(its first dword, slot index)`.
            let bytes = unsafe { t.call2(t.c.requested_bytes, u64::from(get::<u32>(texinfo)), u64::from(index)) } as u32;
            let size = t.round_size(bytes);
            // 0x14516B682: `tex_mip_free_fresh_range_q`, of the slot's texture.
            let owner = slot.texture();
            let given = title_count_back(layer::release_whole(memory(owner), size), size);
            set_memory(owner, 0);
            if let Some(bytes) = given {
                // 0x14516B69D
                t.pool_release(u64::from(bytes));
            }
        }
    }
    // SAFETY: as above; `tex_mip_slot_push_free_q(texinfo)`.
    unsafe {
        put::<u64>(at_texture as usize, 0);
        t.call1(t.c.push_free, texinfo as u64);
    }
    texture
}

/// A texture's address: its resource object's GPU address (vt+0x58), or its memory field; a handle as it is. The title
/// converted an address in its processor's window to the card's; in the full mode the two are one.
fn texture_address(texture: usize) -> u64 {
    // SAFETY: the title's texture and, if it has one, its resource object.
    unsafe {
        let resource = get::<usize>(texture + 0x20);
        if resource != 0 {
            let address: extern "system" fn(usize) -> u64 = std::mem::transmute(get::<usize>(get::<usize>(resource) + 0x58));
            address(resource)
        } else {
            get(texture + 0x18)
        }
    }
}

/// In place of `tex_get_gpu_address(texture) -> address` 0x144ECC8F0. Its callers left are not mip textures' (the
/// copies, `tex_release`, `tex_take_storage_or_release_deferred_q` with a resource object, the aliased targets): a mip
/// handle here is said.
extern "system" fn gpu_address(texture: u64) -> u64 {
    let address = texture_address(texture as usize);
    if layer::is_handle(address) {
        layer::front_premise(|| {
            format!("tex_get_gpu_address asked of texture {texture:#x}, whose memory is a handle ({address:#x})")
        });
    }
    address
}

/// The placed view of `texture` into `slot`: device method 0x230 through `desc_create_placed_srv`, or, for a texture
/// whose address ([`texture_address`]) is a handle, the layer's view of the handle, then the title's publication of
/// the slot's record.
fn placed_view(t: &At, texture: usize, resource: &Block<56>, view: &Block<64>, slot: u64) -> u64 {
    if layer::is_handle(texture_address(texture)) {
        // SAFETY: the two blocks live through the call; the slot is the view's, then `desc_publish_record(slot, 0)`.
        unsafe {
            layer::view(resource.at() as *const [u32; 14], view.at() as *const [u32; 16], slot);
            t.call2(t.c.publish_record, slot, 0)
        }
    } else {
        // SAFETY: `desc_create_placed_srv(resource desc, view desc, slot)`.
        unsafe { t.call3(t.c.create_placed_srv, resource.at() as u64, view.at() as u64, slot) }
    }
}

/// The view description's 16 dwords of device method 0x230 for `srv`, at the texture's address: the title's
/// conversion, then the address (dwords 10/11) and dword 15 (-4 for description flag 0x40 of byte +0x45, else 3).
fn view_words(t: &At, texture: usize, srv: &Block<40>) -> Block<64> {
    let mut view = Block::<64>::new();
    // SAFETY: the title's conversion (out, srv); the blocks live through the call.
    unsafe { t.call2(t.c.view_desc, view.at_mut() as u64, srv.at() as u64) };
    view.u64(0x28, texture_address(texture));
    // SAFETY: the title's texture.
    let flags = unsafe { get::<u8>(texture + 0x45) };
    view.u32(0x3C, if flags & 0x40 != 0 { 0xFFFF_FFFC } else { 3 });
    view
}

/// In place of `desc_write_texture_srv(view, texture, params) -> bool` 0x14501F530: the title's choice of view kind,
/// format and range; the placed view at a handle is the layer's.
extern "system" fn write_view(view: u64, texture: u64, params: u64) -> u64 {
    let t = at();
    let (view, tex, p) = (view as usize, texture as usize, params as usize);
    let mut slot = 0u64;
    // SAFETY: `desc_view_pool_alloc_thunk(&slot)`; the title's view.
    unsafe {
        t.call1(t.c.view_alloc, &mut slot as *mut u64 as u64);
        put::<u64>(view + 0x18, slot);
    }
    // SAFETY (these four): the title's texture and view parameters, alive for the call.
    let pb = |o: usize| unsafe { get::<u8>(p + o) };
    let tb = |o: usize| unsafe { get::<u8>(tex + o) };
    let p32 = |o: usize| unsafe { get::<u32>(p + o) };
    let p64 = |o: usize| unsafe { get::<u64>(p + o) };
    let mut srv = Block::<40>::new();
    let texture_format = u32::from(tb(0x3F));
    let mut format = if pb(0x1A) != 0 { u32::from(pb(0x1A)) } else { texture_format };
    let mapping = p32(0);
    srv.u32(8, if mapping == 2 { 0x1688 } else { (mapping & 0xFFFF_EFFF) ^ 0x1924 });
    let c = u32::from(pb(0x18));
    // 0x14501F5AD: the format's plane by params+0x18.
    match texture_format {
        0x37 => {
            if c != 1 {
                return 0;
            }
            format = 0x38;
        }
        0x76 => {
            if c.wrapping_sub(1) as u8 > 1 {
                return 0;
            }
            format = 0x77 + u32::from(c == 2);
        }
        0x14 => {
            if c.wrapping_sub(1) as u8 > 1 {
                return 0;
            }
            format = 0x15 + u32::from(c == 2);
        }
        0x28 => {
            if c != 1 {
                return 0;
            }
            format = 0x29;
        }
        _ => {
            if c != 0 && !(c == 1 && texture_format == 0x38) {
                return 0;
            }
        }
    }
    srv.u32(0, format);
    let f14 = p32(0x14) as f32;
    // SAFETY: as above.
    let (array, dim, msaa, flags13) = unsafe { (get::<u16>(tex + 0x3C), tb(0x3E), tb(0x41), get::<i8>(tex + 0x45)) };
    // 0x14501F5F5: the view kind, by params+0x19 or by the texture.
    let kind = match pb(0x19) {
        0 => match dim {
            1 if msaa != 0 => {
                if array > 1 || flags13 < 0 {
                    7
                } else {
                    6
                }
            }
            1 => {
                if array > 1 || flags13 < 0 {
                    5
                } else {
                    4
                }
            }
            0 => {
                if array > 1 || flags13 < 0 {
                    3
                } else {
                    2
                }
            }
            2 => {
                if array > 6 || flags13 < 0 {
                    10
                } else {
                    9
                }
            }
            3 => 8,
            _ => return 0,
        },
        1 | 12 => return 0,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 6,
        6 => 5,
        7 => 7,
        8 => 9,
        9 => 10,
        10 | 11 => 8,
        _ => 0,
    };
    match kind {
        4 => {
            // 0x14501F630
            srv.u32(4, 4);
            srv.f32(0x1C, f14);
            srv.u64(0x10, p64(4));
            srv.u32(0x18, u32::from(format == 0x16 || format == 0x78));
        }
        2 | 9 | 8 => {
            // 0x14501F72F, 0x14501F780, 0x14501F7EF
            srv.u32(4, kind);
            srv.u64(0x10, p64(4));
            srv.f32(0x18, f14);
        }
        5 => {
            // 0x14501F7C0
            srv.u32(4, 5);
            // SAFETY: the parameters' 16 bytes from +4.
            unsafe { srv.copy16(0x10, p + 4) };
            srv.f32(0x24, f14);
        }
        10 => {
            // 0x14501F851
            srv.u32(4, 10);
            srv.u64(0x10, p64(4));
            srv.u32(0x18, p32(0xC).wrapping_mul(6));
            srv.u32(0x1C, p32(0x10));
            srv.f32(0x20, f14);
        }
        3 => {
            // 0x14501F8D5
            srv.u32(4, 3);
            // SAFETY: the parameters' 16 bytes from +4.
            unsafe { srv.copy16(0x10, p + 4) };
            srv.f32(0x20, f14);
        }
        6 => {
            // 0x14501F8AB
            srv.u32(4, 6);
            srv.u32(0x10, 0);
        }
        7 => {
            // 0x14501F8EA
            srv.u32(4, 7);
            srv.u64(0x10, p64(0xC));
        }
        _ => {}
    }
    // 0x14501F664: the alias format's view.
    let alias = if pb(0x1B) == 1 { u32::from(tb(0x4B)) } else { 0 };
    if alias != 0 {
        srv.u32(0, alias);
    } else if t.tracked(tex) {
        // 0x14501F753: `desc_create_srv(resource, srv, slot)`.
        // SAFETY: the texture's resource object; the block lives through it.
        unsafe { t.call3(t.c.create_srv, get::<u64>(tex + 0x20), srv.at() as u64, slot) };
        return 1;
    }
    // 0x14501F686
    let words = view_words(t, tex, &srv);
    let mut resource = Block::<56>::new();
    if alias != 0 {
        // 0x14501F7FC: the resource object's own description (vt+0x50), the alias format, the render-target and
        // unordered-access flags cleared.
        // SAFETY: the texture's resource object, which the title's path takes as there.
        unsafe {
            let object = get::<usize>(tex + 0x20);
            if layer::is_handle(get::<u64>(tex + 0x18)) {
                layer::front_premise(|| format!("an alias-format view of texture {tex:#x}, whose memory is a handle"));
            }
            let describe: extern "system" fn(usize, usize) -> u64 = std::mem::transmute(get::<usize>(get::<usize>(object) + 0x50));
            describe(object, resource.at_mut());
        }
        resource.u32(0x20, alias);
        resource.0[0x30] &= 0xFA;
    } else {
        // SAFETY: the title's texture: its bind flags (+0xE).
        t.d3d_desc(&mut resource, tex + 0x38, unsafe { get::<u16>(tex + 0xE) });
    }
    // 0x14501F6FE
    placed_view(t, tex, &resource, &words, slot);
    1
}

/// In place of `desc_rewrite_texture_srv_mip_range(view, first level, mode)` 0x144ECC510: the view of the texture's
/// levels from `first` on (15: its coarsest only). For a texture whose memory is a handle the cube view keeps the full
/// description and names its first level, as every other kind, where the title shifted the description to start at
/// the level.
extern "system" fn rewrite_view(view: u64, first: u64, mode: u64) -> u64 {
    let t = at();
    let view = view as usize;
    // SAFETY: the title's view and its texture.
    let tex = unsafe { get::<usize>(view + 8) };
    // SAFETY: as above.
    let slot = unsafe { get::<u64>(view + 0x18) };
    // SAFETY: as above.
    let tb = |o: usize| unsafe { get::<u8>(tex + o) };
    let format = u32::from(tb(0x3F));
    let levels = u32::from(tb(0x42));
    let mut first = first as u32;
    if first == 15 {
        // 0x144ECC66C
        first = levels.wrapping_sub(1);
    }
    let mut srv = Block::<40>::new();
    srv.u32(0, format);
    let mode = mode as u32;
    srv.u32(8, if mode == 2 { 0x1688 } else { (mode & 0xFFFF_EFFF) ^ 0x1924 });
    // SAFETY: as above.
    let (array, dim, flags12, flags13) = unsafe { (get::<u16>(tex + 0x3C), tb(0x3E), tb(0x44), get::<i8>(tex + 0x45)) };
    let mut shifted = false;
    if (dim < 2 && array >= 2) || (dim == 2 && array >= 7) || flags13 < 0 {
        // 0x144ECC758
        srv.u32(4, 5);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
        srv.u32(0x1C, if dim == 3 { 1 } else { u32::from(array) });
        srv.u32(0x20, u32::from(format == 0x16));
        srv.u32(0x24, 0);
    } else if dim == 2 {
        // 0x144ECC67F
        srv.u32(4, 9);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
        // SAFETY: as above.
        let handle = unsafe { get::<usize>(tex + 0x20) == 0 && layer::is_handle(get::<u64>(tex + 0x18)) };
        shifted = flags12 & 0x10 == 0 && !t.tracked(tex) && first != levels.wrapping_sub(1) && !handle;
    } else if dim == 3 && array >= 2 {
        // 0x144ECC79C
        srv.u32(4, 8);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, 0);
    } else {
        // 0x144ECC5B0
        srv.u32(4, 4);
        srv.u32(0x10, first);
        srv.u32(0x14, levels.wrapping_sub(first));
        srv.u32(0x18, u32::from(format == 0x16));
        srv.u32(0x1C, 0);
    }
    if !shifted && t.tracked(tex) {
        // 0x144ECC7D5
        // SAFETY: the texture's resource object; the block lives through it.
        return unsafe { t.call3(t.c.create_srv, get::<u64>(tex + 0x20), srv.at() as u64, slot) };
    }
    if shifted {
        // 0x144ECC6C6: the view from level 0 of a description that starts at `first`.
        srv.u32(0x10, 0);
    }
    let words = view_words(t, tex, &srv);
    let mut resource = Block::<56>::new();
    // SAFETY: the title's texture: its bind flags (+0xE).
    t.d3d_desc(&mut resource, tex + 0x38, unsafe { get::<u16>(tex + 0xE) });
    if shifted {
        let shift = first & 0x3F;
        resource.u64(0x10, resource.get64(0x10) >> shift);
        resource.u32(0x18, resource.get32(0x18) >> (first & 0x1F));
        resource.u16(0x1E, resource.get_u16(0x1E).wrapping_sub(first as u16));
    }
    // 0x144ECC658
    placed_view(t, tex, &resource, &words, slot)
}

/// Calls of the reader that found no plain image of its texture yet.
static NO_IMAGE: AtomicU64 = AtomicU64::new(0);

/// The calling thread's static TLS block exists: as the title tests it (byte +8 of the block) before it uses a
/// readback item, and makes it.
fn tls_ready(t: &At) {
    let block = victory_loader::title_block();
    // SAFETY: the thread's block of the title's; the title's function of no argument.
    unsafe {
        if get::<u8>(block + 8) == 0 {
            t.call0(t.c.tls_init);
        }
    }
}

/// In place of `tex_hashed_texture_readback_once_q()` 0x140123730: the one mip texture the title's processor reads,
/// read once into the title's table of 16-byte texels. The title copied the texture's memory to the readback item's
/// buffer on the card and read it three frames later; the layer keeps a plain image of the texture's finest level when
/// it detiles it, and the item is pointed at that image in its plain-image mode (+0x4A), which the title's own texel
/// reader reads in rows. While the layer has no image the reader returns and the title calls it again (counted).
extern "system" fn readback_once() -> u64 {
    let t = at();
    let g = &t.g;
    let hash = READER.load(Ordering::Relaxed);
    // SAFETY: the title's globals, dictionary, texture and readback item; the table of texels is the title's (16 bytes
    // each).
    unsafe {
        if get::<u8>(t.base + g.readback_done) != 0 {
            return 0;
        }
        if hash == 0 {
            // (No hand-out of the reader's texture seen yet: the title asks again.)
            return 0;
        }
        let dictionary = u64::from(get::<u32>(t.base + g.readback_dict));
        // 0x14012389D
        if t.call1(t.c.dict_ready, dictionary) as u8 == 0 {
            return 0;
        }
        let texture = t.call2(t.c.texture_by_hash, dictionary, hash);
        put::<u64>(t.base + g.readback_texture, texture);
        if texture == 0 {
            return 0;
        }
        let handle = memory(texture);
        if !layer::is_handle(handle) {
            layer::front_premise(|| format!("the processor's reader's texture's memory is no handle ({handle:#x})"));
            return 0;
        }
        let Some(image) = layer::cpu_image(handle) else {
            if NO_IMAGE.fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::debug!("mips: the processor's reader's texture has no plain image yet; asked again at the next call");
            }
            return 0;
        };
        // 0x1401238D4
        let item = t.call1(t.c.readback_item, texture) as usize;
        put::<u64>(t.base + g.readback_item, item as u64);
        if item == 0 {
            return 0;
        }
        tls_ready(t);
        let (width, height) = (u32::from(get::<u16>(item + 8)), u32::from(get::<u16>(item + 0xA)));
        let depth = if get::<u8>(item + 0xE) == 3 { u32::from(get::<u16>(item + 0xC)).max(1) } else { 1 };
        let format = get::<u8>(item + 0xF);
        let blocks = format.wrapping_sub(70) < 15 || format.wrapping_sub(94) < 6 || format.wrapping_sub(121) < 4;
        // The image as the item's plain-image mode reads it: rows (of 4x4 blocks for a block-compressed format) at a
        // pitch, slices at a pitch.
        let layout: Option<(u32, u32, u64, u64)> = if blocks {
            let block = (2 * t.call1(t.c.bits_per_element, u64::from(format)) as u32) & 0x1FFF_FFFE;
            let (wide, high) = (((width + 3) & !3) >> 2, ((height + 3) & !3) >> 2);
            let row = block.wrapping_mul(wide);
            Some((row, high, u64::from(row), u64::from(row) * u64::from(high)))
        } else {
            let object = get::<usize>(item + 0x38);
            if object != 0 && get::<usize>(get::<usize>(object) + 24) == t.f(t.c.linear_offset) {
                let row = get::<u32>(object + 48).wrapping_mul(width);
                Some((row, height, u64::from(get::<u32>(object + 32)), u64::from(get::<u32>(object + 36))))
            } else {
                None
            }
        };
        let fits = image.width == width && image.height == height && image.depth == depth;
        let Some((row, rows, pitch, slice)) = layout.filter(|_| fits) else {
            layer::front_premise(|| {
                format!(
                    "the processor's reader's image ({}x{}x{}) does not fit its item ({width}x{height}x{depth}, format \
                     {format}), or the item's layout is not the title's plain one: its table is left empty",
                    image.width, image.height, image.depth
                )
            });
            finish_readback(t, item);
            return 0;
        };
        let copy = u64::from(image.row_bytes.min(row));
        let length = slice * u64::from(depth - 1) + pitch * u64::from(rows.max(1) - 1) + u64::from(row);
        let mut plain = vec![0u8; length as usize];
        for z in 0..u64::from(depth) {
            for y in 0..u64::from(rows.min(image.rows)) {
                let from = ((z * u64::from(image.rows) + y) * u64::from(image.row_bytes)) as usize;
                let to = (slice * z + pitch * y) as usize;
                if let Some(bytes) = image.bytes.get(from..from + copy as usize) {
                    plain[to..to + copy as usize].copy_from_slice(bytes);
                }
            }
        }
        put::<u64>(item + 0x18, plain.as_ptr() as u64);
        put::<u8>(item + 0x4A, 1);
        // 0x1401237C5: the context's byte the title sets before its reads.
        put::<u8>(get::<usize>(victory_loader::title_block() + g.tls_context) + g.tls_context_flag, 1);
        // 0x1401237E6: every texel through the item's reader (vt+0).
        let texel: extern "system" fn(usize, usize, u64, u64, u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(get::<usize>(get::<usize>(item)));
        let table = t.base + g.readback_table;
        let mut out = Block::<16>::new();
        let mut row_start = 0i32;
        for x in 0..width {
            for y in 0..height {
                texel(item, out.at_mut(), u64::from(x), u64::from(y), 0, 0, 0, 2, 0);
                let index = i64::from(row_start.wrapping_add(y as i32));
                put::<[u8; 16]>((table as i64 + 16 * index) as usize, out.0);
            }
            row_start = row_start.wrapping_add(height as i32);
        }
        drop(plain);
        finish_readback(t, item);
        tracing::debug!(
            "mips: the processor's reader's texture read ({width}x{height}) after {} calls with no image",
            NO_IMAGE.load(Ordering::Relaxed)
        );
    }
    0
}

/// The reader's item freed (its copy destination +0x50, then the item) and the done flag set: 0x140123876.
fn finish_readback(t: &At, item: usize) {
    let g = &t.g;
    tls_ready(t);
    // SAFETY: the title's item and globals.
    unsafe {
        t.call1(t.c.item_free_dest, item as u64);
        t.call1(t.c.item_free, item as u64);
        put::<u64>(t.base + g.readback_item, 0);
        put::<u8>(t.base + g.readback_done, 1);
    }
}

/// The mip streaming's replacements, for the pager's group in its full mode, which places them in one group with its
/// own (victory-hle `pager_front`): no handle reaches title code that takes it for an address, and no pool page is
/// asked of a pager that has none. Call before the title runs.
pub fn mip_hooks(base: usize) -> Vec<(&'static str, Hook<'static>)> {
    let _ = AT.set(At { c: MIP_CALLS, g: MIP_GLOBALS_REPLACED, base });
    let handlers: [usize; 10] = [
        residency_update as *const () as usize,
        release_levels as *const () as usize,
        release_ready as *const () as usize,
        drop_ready as *const () as usize,
        swap_in as *const () as usize,
        slot_free_memory as *const () as usize,
        gpu_address as *const () as usize,
        write_view as *const () as usize,
        rewrite_view as *const () as usize,
        readback_once as *const () as usize,
    ];
    table::MIPS.iter().zip(handlers).map(|(&(name, site), handler)| (name, Hook::Replace { site, handler })).collect()
}

/// The mip streaming's replacements went in with the pager's group (its full mode): said.
pub fn mips_placed() {
    MIPS_PLACED.store(true, Ordering::Release);
    tracing::info!(
        "mips (VICTORY_TEXTURES): the title's mip streaming replaced ({} functions); mip levels are the layer's handles, \
         on the card (build {})",
        table::MIPS.len(),
        victory_loader::pager::BUILD
    );
}

static MIPS_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the mip streaming is replaced (the pager's group went in its full mode).
pub fn mips_replaced() -> bool {
    MIPS_PLACED.load(Ordering::Acquire)
}

// ===== The mip counts (diagnostics builds, with the full mode; larp's `hooks.rs` `mip_counts`) =====

/// The detoured functions as they were.
#[cfg(feature = "diagnostics")]
static MIP_COUNTS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

/// # Safety
/// Slot `i` of [`MIP_COUNTS`] holds the function as it was, of type `F`.
#[cfg(feature = "diagnostics")]
unsafe fn mip_original<F: Copy>(i: usize) -> F {
    let at = MIP_COUNTS[i].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

/// In place of `tex_mip_job_add_entry_q(job, texinfo, target, prio)`: four register arguments, `rax` (0 added, 1 the
/// job's pages, 2 its ring) passed back and counted.
#[cfg(feature = "diagnostics")]
extern "system" fn counted_add_entry(job: u64, texinfo: u64, target: u64, prio: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(0) };
    let outcome = original(job, texinfo, target, prio);
    victory_gpu::mips::decided(match outcome {
        0 => victory_gpu::mips::Decision::Added,
        1 => victory_gpu::mips::Decision::NoPages,
        _ => victory_gpu::mips::Decision::NoRing,
    });
    outcome
}

/// In place of `tex_mip_request_eligible_q(class, slot, job, target, force)`: the fifth argument on the stack, passed
/// on there; the result (al) counted.
#[cfg(feature = "diagnostics")]
extern "system" fn counted_eligible(class: u64, slot: u64, job: u64, target: u64, force: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(1) };
    let result = original(class, slot, job, target, force);
    victory_gpu::mips::decided(if result as u8 != 0 {
        victory_gpu::mips::Decision::Eligible
    } else {
        victory_gpu::mips::Decision::NotEligible
    });
    result
}

/// In place of `tex_stream_budget_lower_caps(&saved, shortfall, lo, hi)`.
#[cfg(feature = "diagnostics")]
extern "system" fn counted_lower_caps(saved: u64, shortfall: u64, lo: u64, hi: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(2) };
    victory_gpu::mips::decided(victory_gpu::mips::Decision::CapsLowered);
    original(saved, shortfall, lo, hi)
}

/// In place of `tex_stream_records_expire_q(map)`.
#[cfg(feature = "diagnostics")]
extern "system" fn counted_expire(map: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(3) };
    victory_gpu::mips::decided(victory_gpu::mips::Decision::Expired);
    original(map)
}

/// In place of `tex_stream_handle_release(&handle)`: a live handle counted before the call (which clears it).
#[cfg(feature = "diagnostics")]
extern "system" fn counted_release(handle: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(4) };
    // SAFETY: the title's handle dword, alive through its own call.
    if handle != 0 && unsafe { (handle as *const u32).read_unaligned() } & 0x1FFF_FFFF != 0 {
        victory_gpu::mips::decided(victory_gpu::mips::Decision::RecordReleased);
    }
    original(handle)
}

/// In place of `tex_stream_record_init_q`: seven arguments, the last three on the stack (the sixth a float, passed on
/// by its bits).
#[cfg(feature = "diagnostics")]
extern "system" fn counted_record_init(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(5) };
    victory_gpu::mips::decided(victory_gpu::mips::Decision::RecordMade);
    original(a, b, c, d, e, f, g)
}

/// In place of `tex_stream_owner_set_band(owner, band)`: a change of the owner's band (+13 bits 4-6) counted.
#[cfg(feature = "diagnostics")]
extern "system" fn counted_set_band(owner: u64, band: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { mip_original(6) };
    // SAFETY: the title's owner, alive through its own call.
    let old = if owner != 0 { (unsafe { (owner as *const u8).add(13).read() } >> 4) & 7 } else { 4 };
    if old != band as u8 {
        victory_gpu::mips::decided(victory_gpu::mips::Decision::BandChanged);
    }
    original(owner, band)
}

/// The mip counts' group: each of the mip streaming's decisions detoured, run as it was and counted (victory-gpu
/// `mips`' line). Diagnostics builds, with the full mode.
#[cfg(feature = "diagnostics")]
fn counted() -> Vec<(&'static str, Hook<'static>)> {
    let handlers: [usize; 7] = [
        counted_add_entry as *const () as usize,
        counted_eligible as *const () as usize,
        counted_lower_caps as *const () as usize,
        counted_expire as *const () as usize,
        counted_release as *const () as usize,
        counted_record_init as *const () as usize,
        counted_set_band as *const () as usize,
    ];
    table::MIP_COUNTS
        .iter()
        .zip(handlers)
        .zip(&MIP_COUNTS)
        .map(|((&(name, ref site), handler), original)| (name, Hook::Detour { site, handler, original }))
        .collect()
}
