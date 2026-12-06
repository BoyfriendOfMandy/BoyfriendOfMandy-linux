//! The title's functions that give a buffer object its card address or read
//! one, replaced whole, with a piece of the layer's buffers where the title
//! had the buffer's memory in the streaming arena (victory-gpu `pieces`,
//! whose comment says what a piece is, when it is made, filled and
//! released). Adapted from the larp project's `apps/larp/src/pieces.rs`
//! (GPL-3.0, as this program is): each replacement is the title's function
//! as larp transcribed it, line for line in the title's order, with the
//! lines that named memory changed. Placed with the pager's hooks as one
//! group (`crate::pager_front`), all or none.
//!
//! On the console a buffer's memory is the card's too, and the title gives
//! the card a buffer's memory address moved from its processor's window to
//! its card's window. Here a buffer whose memory lies in the arena is read
//! by the card in a piece, at the piece's address:
//! - `gbuf_create_resource` (the one writer of +0x18 and +0x38 for created
//!   and placed buffers): +0x38 is the piece's address for memory in the
//!   arena, the memory moved from window A to window B for memory in the
//!   title's window A (as the title's own), the memory itself otherwise;
//!   given a piece's address as the memory (the compute graph's constants),
//!   +0x18 is the piece's system copy. The resource object, a constant view
//!   record (bind & 4) and every view the title's callers make are made from
//!   +0x38.
//! - `gctx_set_root_srv`, `cctx_set_root_srv`: the address stored as given,
//!   and passed on with its size to the root sizes (victory-gpu `rootsize`;
//!   their detours in victory-loader `root_sizes` are then not placed).
//! - The thirteen loads of +0x18 that feed the two setters read +0x38.
//! - `xmem_bvh_title_geometry_from_drawable_q`: the vertex buffer, index
//!   buffer and packed index object taken from +0x38.
//! - `gbuf_uav_alias_slot_create_q`: the new buffer's memory is the source
//!   object's piece, in place of its +0x18.
//! - `tex_lock`: a buffer with no resource object is pointed at +0x18 (with
//!   the offset the title adds), not at +0x38 moved back. Its texture and
//!   format-44 paths keep the title's window tests.
//! - The three vertex-copy fills run as they were, then the copy's bytes go
//!   up into its piece again.
//!
//! Larp's replacements also tell its write-combined heap's events (a lock
//! that succeeded, a creation): that group is ported elsewhere, and its
//! detours of these two functions would meet these replacements, so its
//! port is to call in here ([`set_wcheap`]) and not place its own.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;

use victory_loader::pager as table;

/// The title's image.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The fills as they were.
pub(crate) static FILLS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// Where the write-combined heap's events of a creation and a lock go, if
/// its port asks for them (victory-gpu `wcheap`, the same handlers its own
/// detours call): `create(buffer, init, None)` before the creation and
/// `create(buffer, init, Some(ok))` after it, `locked(lock)` after a lock
/// that succeeded.
#[derive(Clone, Copy)]
pub struct WcheapEvents {
    pub create: unsafe fn(usize, usize, Option<bool>),
    pub locked: unsafe fn(usize),
}

static WCHEAP: OnceLock<WcheapEvents> = OnceLock::new();

/// The write-combined heap's port asks for the events of the replaced
/// creation and lock (INTEGRATION POINT for the write-combined heap's group,
/// larp's `wcheap_final`: it must not detour `gbuf_create_resource` or
/// `tex_lock` itself while this group is placed).
pub fn set_wcheap(events: WcheapEvents) {
    let _ = WCHEAP.set(events);
}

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

/// The address of the title function or global at offset `rva`.
fn f(rva: usize) -> usize {
    BASE.load(Ordering::Relaxed) + rva
}

/// A title global's qword.
fn global(rva: usize) -> u64 {
    // SAFETY: a global of the title's mapped image, eight bytes, at an
    // offset of this build's table.
    unsafe { get::<u64>(f(rva)) }
}

/// The title's windows: A's base, their size, B's base.
fn windows() -> (u64, u64, u64) {
    let p = table::PAGER;
    (global(p.window_a), global(p.window_size), global(p.window_b))
}

/// `x` moved from window B to window A where it lies in B, as the title's
/// texture paths of `tex_lock` move it.
fn b_to_a(x: u64) -> u64 {
    let (a, size, b) = windows();
    if x >= b && x < b.wrapping_add(size) { x - b + a } else { x }
}

/// `x` moved from window A to window B where it lies in A, as the title
/// gives the card a buffer's memory in its windows.
fn a_to_b(x: u64) -> u64 {
    let (a, size, b) = windows();
    if size != 0 && x >= a && x < a.wrapping_add(size) { x - a + b } else { x }
}

/// `rdev_check_hresult_fatal_q(hr)`.
fn check(hr: i32) {
    // SAFETY: the title's function of one argument.
    let check: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(f(table::PIECES.calls.check_hresult)) };
    check(u64::from(hr as u32));
}

/// In place of `gbuf_create_resource(buffer, init) -> byte`.
///
/// The buffer: +8 the count (dword), +0xC the stride (low 12 bits), +0xE
/// the bind, +0x10 the memory flags (processor kind bits 0-1, owned bit 2,
/// card kind bits 3-4), +0x18 the memory, +0x20 the resource object, +0x38
/// the card address or record. `init`: +0 a source, +8 its bytes, +0x10
/// memory to make the buffer at.
pub(crate) extern "system" fn create(buf: usize, init: usize) -> u64 {
    let wcheap = WCHEAP.get();
    if let Some(w) = wcheap {
        // SAFETY: the buffer the title passed and its initial data, alive for
        // this call, as the handler's own detour passes them.
        unsafe { (w.create)(buf, init, None) };
    }
    // SAFETY: the buffer the title passed and its initial data, alive for
    // this call.
    let ok = unsafe { create_buffer(buf, init) };
    if let Some(w) = wcheap {
        // SAFETY: as above.
        unsafe { (w.create)(buf, init, Some(ok)) };
    }
    u64::from(ok)
}

/// The title's `gbuf_create_resource`, with the card address taken from
/// where it is (a piece's for memory in the arena).
///
/// # Safety
/// `buf` is a live buffer object; `init` null or its initial data.
unsafe fn create_buffer(buf: usize, init: usize) -> bool {
    let c = table::PIECES.calls;
    // SAFETY: by the contract, throughout; the functions are the title's,
    // with their signatures as larp read them.
    unsafe {
        let bind = get::<u16>(buf + 0xE);
        let size = get::<u32>(buf + 8).wrapping_mul(u32::from(get::<u16>(buf + 0xC) & 0xFFF));
        let rounded = if bind & 4 != 0 || bind & 3 != 0 { size.wrapping_add(15) & !15 } else { size };
        // The description (64 bytes, as the title lays it out): a buffer of
        // `rounded` bytes, one high, deep and mip; the format, samples and
        // layout from the title's qword (twice); its flags from the bind
        // (0x80 unordered access, 0x10 the console's 0x20000).
        let mut desc = [0u8; 64];
        desc[0..4].copy_from_slice(&1u32.to_le_bytes());
        desc[16..24].copy_from_slice(&u64::from(rounded).to_le_bytes());
        desc[24..32].copy_from_slice(&0x1_0001_0000_0001u64.to_le_bytes());
        let shape = global(table::PIECES.buffer_desc);
        desc[32..40].copy_from_slice(&shape.to_le_bytes());
        desc[40..48].copy_from_slice(&shape.to_le_bytes());
        let flags = ((u32::from(bind) >> 5) | (u32::from(bind) << 13)) & 0x20004;
        desc[48..52].copy_from_slice(&flags.to_le_bytes());
        let memory = if init == 0 || get::<u64>(init + 0x10) == 0 {
            let mem_flags = get::<u8>(buf + 0x10);
            let alloc: extern "system" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(f(c.alloc_gpu_memory));
            let memory = alloc(u64::from(mem_flags >> 3 & 3), u64::from(mem_flags & 3), u64::from(size), 16);
            if memory == 0 {
                return false;
            }
            put::<u8>(buf + 0x10, get::<u8>(buf + 0x10) | 4);
            if init != 0 && get::<u64>(init) != 0 {
                std::ptr::copy_nonoverlapping(get::<u64>(init) as *const u8, memory as *mut u8, get::<u64>(init + 8) as usize);
            }
            memory
        } else {
            get::<u64>(init + 0x10)
        };
        // Where the card reads the bytes, and where the processor has them.
        let mut piece = None;
        let (gpu, system) = if victory_gpu::pieces::holds(memory) {
            (memory, victory_gpu::pieces::system(memory).unwrap_or(memory))
        } else {
            piece = victory_gpu::pieces::make(buf, get::<usize>(buf), memory as usize, size as usize);
            (piece.unwrap_or_else(|| a_to_b(memory)), memory)
        };
        let wants: extern "system" fn(usize) -> u64 = std::mem::transmute(f(c.wants_d3d_resource));
        if wants(buf) & 0xff != 0 {
            let device = global(table::PIECES.device) as usize;
            // The title's device object; its method +0x428 makes a resource
            // at an address (device, address, description, layout, clear
            // value, interface, out).
            let make: extern "system" fn(usize, u64, *const u8, u32, usize, usize, usize) -> i32 =
                std::mem::transmute(get::<usize>(get::<usize>(device) + 0x428));
            let hr = make(device, gpu, desc.as_ptr(), u32::MAX, 0, f(table::PIECES.resource_iid), buf + 0x20);
            check(hr);
            if hr < 0 {
                let mem_flags = get::<u16>(buf + 0x10);
                if mem_flags & 4 != 0 {
                    let free: extern "system" fn(u64, u64) -> u64 = std::mem::transmute(f(c.free_gpu_memory));
                    free(u64::from(mem_flags & 3), memory);
                }
                if let Some(piece) = piece {
                    victory_gpu::pieces::unmade(piece);
                }
                return false;
            }
        } else {
            put::<u64>(buf + 0x20, 0);
        }
        put::<u64>(buf + 0x18, system);
        put::<u64>(buf + 0x38, gpu);
        if bind & 4 != 0 {
            let mut slot = [0u64; 7];
            let alloc: extern "system" fn(*mut u64) -> u64 = std::mem::transmute(f(c.view_pool_alloc));
            alloc(slot.as_mut_ptr());
            let record = slot[0];
            put::<u64>(buf + 0x38, record);
            let main = global(table::PIECES.device_main) as usize;
            if get::<u8>(main + 0x18) != 0 {
                let view: [u64; 2] = [gpu, u64::from(rounded)];
                // The title's main device; its method +0x88 writes a
                // constant view of {address, size} into the record.
                let write: extern "system" fn(usize, *const u64, u64) -> u64 =
                    std::mem::transmute(get::<usize>(get::<usize>(main) + 0x88));
                write(main, view.as_ptr(), record);
            } else {
                put::<u64>(record as usize, gpu.wrapping_add(1 << 52));
                put::<u64>(record as usize + 8, ((u64::from(rounded) + 15) >> 4) | 0x2_403C_0000_0000);
            }
        }
        true
    }
}

/// In place of `gctx_set_root_srv(context, address, size) -> size`: the
/// context's transient page reference let go, then the address stored as
/// given and its size (a dword), the view marked dirty, and both handed to
/// the root sizes.
pub(crate) extern "system" fn graphics_root_view(context: usize, address: u64, size: u64) -> u64 {
    let p = table::PIECES;
    // SAFETY: the title's recording context, alive for this call.
    unsafe {
        let page = get::<u64>(context + p.graphics_page_at);
        put::<u64>(context + p.graphics_page_at, 0);
        if page != 0 {
            let release: extern "system" fn(usize, u64) -> u64 = std::mem::transmute(f(p.calls.transient_page_release));
            release(context, page);
        }
        let size = u64::from(size as u32);
        put::<u64>(context + p.graphics_address_at, address);
        put::<u64>(context + p.graphics_size_at, size);
        put::<u8>(context + p.graphics_dirty_at, get::<u8>(context + p.graphics_dirty_at) | 0x10);
        victory_gpu::rootsize::learned(false, address, size);
        size
    }
}

/// In place of `cctx_set_root_srv(context, address, size) -> size`.
pub(crate) extern "system" fn compute_root_view(context: usize, address: u64, size: u64) -> u64 {
    let p = table::PIECES;
    // SAFETY: the title's recording context, alive for this call.
    unsafe {
        let size = u64::from(size as u32);
        put::<u64>(context + p.compute_address_at, address);
        put::<u64>(context + p.compute_size_at, size);
        put::<u8>(context + p.compute_dirty_at, get::<u8>(context + p.compute_dirty_at) | 0x10);
        victory_gpu::rootsize::learned(true, address, size);
        size
    }
}

/// In place of `xmem_bvh_title_geometry_from_drawable_q(out, geometry,
/// opaque, own_format)`: the 48-byte ray-tracing geometry `out` from the
/// drawable's `geometry` (+8 the vertex buffer, whose +0x40 is its format;
/// +0x10 the index buffer; +0x40 the packed index object, if any, whose +0
/// is a buffer and +0xA its dword index count in the low 23 bits, in
/// triangles), every buffer by its +0x38.
pub(crate) extern "system" fn bvh_geometry(out: usize, geometry: usize, opaque: u64, own_format: u64) -> u64 {
    // SAFETY: the title's objects, alive for this call.
    unsafe {
        let packed = get::<usize>(geometry + 0x40);
        let vb = get::<usize>(geometry + 8);
        let ib = get::<usize>(geometry + 0x10);
        let indices = if packed != 0 { (get::<u32>(packed + 0xA) & 0x7F_FFFF).wrapping_mul(3) } else { get::<u32>(ib + 8) };
        let format = get::<usize>(vb + 0x40);
        let flags = ((opaque as u8).wrapping_add(opaque as u8) | (get::<u8>(out) & 0xF8)).wrapping_add(1);
        put::<u8>(out, flags);
        put::<u64>(out + 8, get::<u64>(vb + 0x38));
        put::<u8>(out + 0x18, 6);
        put::<u16>(out + 0x1A, 12);
        put::<u32>(out + 0x24, get::<u32>(format));
        put::<u32>(out + 0x1C, get::<u32>(format + 0x138) >> 10);
        put::<u32>(out + 0x20, indices);
        if packed != 0 || ib == 0 {
            put::<u64>(out + 0x10, 0);
            put::<u8>(out + 0x19, 0x39);
        } else {
            put::<u64>(out + 0x10, get::<u64>(ib + 0x38));
            put::<u8>(out + 0x19, if get::<u16>(ib + 0xC) & 0xFFF == 2 { 0x39 } else { 0x2A });
        }
        put::<u64>(out + 0x28, 0);
        if own_format as u8 != 0 {
            put::<u8>(out + 0x18, get::<u8>(format + 0x104));
            put::<u16>(out + 0x1A, u16::from(get::<u8>(format + 0xD0)));
        }
        if packed != 0 {
            put::<u64>(out + 0x10, get::<u64>(get::<usize>(packed) + 0x38));
            put::<u8>(out + 0x19, 0x35);
        }
        put::<u64>(out + 0x28, 0);
    }
    0
}

/// In place of `gbuf_uav_alias_slot_create_q(slot, key, source) -> byte`:
/// an unordered-access buffer of `source+0x28` bytes (format 57, two bytes
/// an element, bind 0x88) over the source's buffer (`source+0x10`), at its
/// piece's address, or over a copy of `source+0x18`; its two views in the
/// slot (+0x18, +0x20), the slot keyed (+0) and counted (+8) on success.
pub(crate) extern "system" fn uav_alias(slot: usize, key: u64, source: usize) -> u64 {
    let c = table::PIECES.calls;
    // SAFETY: the title's slot and source, alive for this call; the
    // functions are the title's, with their arguments.
    unsafe {
        let size = get::<u32>(source + 0x28);
        let buffer = get::<usize>(source + 0x10);
        let mut init = [0u8; 0x28];
        if buffer != 0 {
            let memory = victory_gpu::pieces::alias_source(buffer, u64::from(size)).unwrap_or(get::<u64>(buffer + 0x18));
            init[0x10..0x18].copy_from_slice(&memory.to_le_bytes());
            init[0x18..0x20].copy_from_slice(&u64::from(size).to_le_bytes());
        } else {
            let from = get::<u64>(source + 0x18);
            if from == 0 {
                return 0;
            }
            init[0..8].copy_from_slice(&from.to_le_bytes());
            init[8..0x10].copy_from_slice(&u64::from(size).to_le_bytes());
        }
        let bits: extern "system" fn(u64) -> u64 = std::mem::transmute(f(c.bits_per_element));
        let stride = (bits(0x39) as u32) >> 3;
        let new_rw: extern "system" fn(u64, u64, u64, *const u8, u64, u64, u64, u64, u64) -> usize =
            std::mem::transmute(f(c.new_rw));
        let made = new_rw(u64::from(size >> 1), u64::from(stride), 0, init.as_ptr(), 0x88, 0, 0xFF, 0x39, 0);
        put::<usize>(slot + 0x10, made);
        let views_release: extern "system" fn(usize) -> u64 = std::mem::transmute(f(c.alias_views_release));
        let counted = &*((slot + 8) as *const AtomicU32);
        if made == 0 {
            put::<u64>(slot, 0);
            counted.swap(0, Ordering::SeqCst);
            views_release(slot + 0x18);
            put::<usize>(slot + 0x10, 0);
            return 0;
        }
        let make_views: extern "system" fn(usize, usize) -> u64 = std::mem::transmute(f(c.alias_make_views));
        make_views(slot + 0x18, made);
        if get::<u64>(slot + 0x18) == 0 || get::<u64>(slot + 0x20) == 0 {
            views_release(slot + 0x18);
            let release: extern "system" fn(usize) -> u64 = std::mem::transmute(f(c.buffer_release));
            release(get::<usize>(slot + 0x10));
            put::<u64>(slot, 0);
            counted.swap(0, Ordering::SeqCst);
            put::<usize>(slot + 0x10, 0);
            return 0;
        }
        put::<u64>(slot, key);
        counted.swap(1, Ordering::SeqCst);
        1
    }
}

/// In place of `tex_lock(lock) -> byte`: the title's four paths (a texture,
/// a format-44 buffer with memory, a buffer with no resource object, a
/// buffer with one), the third pointed at +0x18.
pub(crate) extern "system" fn lock(lock: usize) -> u64 {
    // SAFETY: the lock the title passed and its resource, alive for this
    // call.
    let ok = unsafe { lock_resource(lock) };
    if ok && let Some(w) = WCHEAP.get() {
        // SAFETY: the lock that just succeeded, as the handler's own detour
        // passes it.
        unsafe { (w.locked)(lock) };
    }
    u64::from(ok)
}

/// The title's `tex_lock`. The lock (64 bytes): +0 the pointer, +8 and +0xC
/// the pitches, +0x10 the resource to unmap, +0x18 the size, +0x30 the
/// resource, +0x38 the subresource.
///
/// # Safety
/// `lock` is a live lock whose resource (+0x30) is live.
unsafe fn lock_resource(lock: usize) -> bool {
    let c = table::PIECES.calls;
    // SAFETY: by the contract, throughout; the functions are the title's.
    unsafe {
        let r = get::<usize>(lock + 0x30);
        let mem_flags = get::<u16>(r + 0x10);
        let kind = mem_flags & 0x1F80;
        let bytes = get::<u32>(r + 8).wrapping_mul(u32::from(get::<u16>(r + 0xC) & 0xFFF));
        let added = if mem_flags & 0x2040 != 0 { u64::from(get::<u32>(r + 0x14)) } else { 0 };
        // A texture: the subresource's range of its plane's layout, mapped.
        if kind == 0x980 {
            let sub = get::<u32>(lock + 0x38);
            let mips = u32::from(get::<u8>(r + 0x42));
            let resource = get::<usize>(r + 0x20);
            let mip = sub % mips;
            let format = get::<u8>(r + 0x3F);
            let planes = if format == 0x14 || format == 0x76 { 2 } else { 1 };
            let slice = sub / mips / planes;
            let arrays = if get::<u8>(r + 0x3E) != 3 { u32::from(get::<u16>(r + 0x3C)) } else { 1 };
            let plane = sub / arrays.wrapping_mul(mips);
            let swizzle = (mem_flags & 0xFF00) | ((mem_flags & 0xFF) >> 3 & 3);
            let mut layout = [0u64; 0x6D0 / 8];
            let plane_layout: extern "system" fn(*mut u64, usize, u64, u64, u64) -> u64 =
                std::mem::transmute(f(c.plane_layout));
            plane_layout(layout.as_mut_ptr(), r + 0x38, u64::from(get::<u16>(r + 0xE)), u64::from(swizzle), u64::from(plane));
            let bytes_of = |at: usize| get::<u64>(layout.as_ptr() as usize + at);
            let level = 0x38 + 0x70 * mip as usize;
            let offset = u64::from(slice).wrapping_mul(bytes_of(0x10)).wrapping_add(bytes_of(level + 8));
            let size = bytes_of(level);
            let pitch = get::<u32>(layout.as_ptr() as usize + level + 0x1C);
            let slice_pitch = bytes_of(level + 0x10) as u32;
            let range: [u64; 2] = [u64::from(offset as u32), u64::from((size as u32).wrapping_add(offset as u32))];
            let map: extern "system" fn(usize, u32, *const u64, usize) -> i32 =
                std::mem::transmute(get::<usize>(get::<usize>(resource) + 0x40));
            let hr = map(resource, 0, range.as_ptr(), lock);
            check(hr);
            if hr < 0 {
                return false;
            }
            put::<u32>(lock + 8, pitch);
            put::<u32>(lock + 0xC, slice_pitch);
            put::<u32>(lock + 0x18, size as u32);
            put::<usize>(lock + 0x10, resource);
            put::<u64>(lock, b_to_a(u64::from(offset as u32).wrapping_add(get::<u64>(lock))));
            return true;
        }
        // Format 44 with memory: its memory and the subresource's offset.
        if kind == 0x1600 && get::<u64>(r + 0x18) != 0 {
            let memory = b_to_a(get::<u64>(r + 0x18));
            put::<u64>(lock, memory.wrapping_add(u64::from(get::<u32>(lock + 0x38))));
            put::<u64>(lock + 8, 0);
            put::<u32>(lock + 0x18, bytes);
            put::<u64>(lock + 0x10, 0);
            return true;
        }
        let resource = get::<usize>(r + 0x20);
        // No resource object: its memory, where the processor has the bytes.
        if resource == 0 {
            put::<u64>(lock, get::<u64>(r + 0x18).wrapping_add(added));
            put::<u64>(lock + 8, 0);
            put::<u32>(lock + 0x18, bytes);
            put::<u64>(lock + 0x10, 0);
            return true;
        }
        // A resource object: the whole buffer mapped (a piece's at its
        // system copy: victory-gpu `resource` `map`).
        let range: [u64; 2] = [0, u64::from(bytes)];
        let map: extern "system" fn(usize, u32, *const u64, usize) -> i32 =
            std::mem::transmute(get::<usize>(get::<usize>(resource) + 0x40));
        let hr = map(resource, get::<u32>(lock + 0x38), range.as_ptr(), lock);
        check(hr);
        if hr < 0 {
            return false;
        }
        put::<u64>(lock + 8, 0);
        put::<u32>(lock + 0x18, bytes);
        put::<usize>(lock + 0x10, resource);
        put::<u64>(lock, get::<u64>(lock).wrapping_add(added));
        true
    }
}

/// In place of one of the three functions that write the vertices of a
/// vertex-buffer editor copy (`fn(owner, ...)`, at most four integer
/// arguments): the function itself, then the bytes of the vertex buffer of
/// the copy the owner now shows go up into its pieces again. The owner's
/// current copy at +32 (null if none was made), the copy's vertex buffer
/// object at +32 (null if its creation failed).
fn vertex_copy_filled<const N: usize>(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    // SAFETY: the function as it was; `rax` passed back as it comes.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(FILLS[N].load(Ordering::Acquire)) };
    let result = original(owner, b, c, d);
    // SAFETY: the owner the title passed, alive for this call, and the copy
    // and buffer it holds.
    let (memory, len) = unsafe {
        let copy = get::<usize>(owner as usize + 32);
        let buffer = if copy == 0 { 0 } else { get::<usize>(copy + 32) };
        if buffer == 0 {
            (0, 0)
        } else {
            let count = get::<u32>(buffer + 8) as usize;
            let stride = (get::<u16>(buffer + 0xC) & 0xFFF) as usize;
            (get::<u64>(buffer + 0x18) as usize, count * stride)
        }
    };
    if memory != 0 {
        victory_gpu::pieces::filled(memory, len);
        // INTEGRATION POINT (streamed finals, build/finals): larp's
        // `streamed::filled(windows, memory, len)` also makes these bytes
        // final for the host copies; its port calls it here.
    }
    result
}

pub(crate) extern "system" fn vertex_copy_filled_0(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<0>(owner, b, c, d)
}

pub(crate) extern "system" fn vertex_copy_filled_1(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<1>(owner, b, c, d)
}

pub(crate) extern "system" fn vertex_copy_filled_2(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<2>(owner, b, c, d)
}

/// Before the group is placed: where the image is, and the classes of
/// buffer objects for the counts.
pub(crate) fn prepare(base: usize) {
    BASE.store(base, Ordering::Relaxed);
    let p = table::PIECES;
    victory_gpu::pieces::classes(base + p.placed_vtable, base + p.vertex_vtable);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window moves the replacements make: only an address in the window
    /// moves, to the same offset in the other; the arena's and a piece's
    /// stay (negative control: an address one past the window).
    #[test]
    fn only_window_addresses_move_between_windows() {
        // A stand-in image: the three window globals at the table's offsets.
        let p = table::PAGER;
        let mut image = vec![0u8; p.window_b + 8];
        let (a, size, b) = (0x10_0000_0000u64, 0x4000_0000u64, 0x20_0000_0000u64);
        image[p.window_a..p.window_a + 8].copy_from_slice(&a.to_le_bytes());
        image[p.window_size..p.window_size + 8].copy_from_slice(&size.to_le_bytes());
        image[p.window_b..p.window_b + 8].copy_from_slice(&b.to_le_bytes());
        BASE.store(image.as_ptr() as usize, Ordering::Relaxed);
        assert_eq!(a_to_b(a + 0x1234), b + 0x1234);
        assert_eq!(b_to_a(b + 0x1234), a + 0x1234);
        assert_eq!(a_to_b(a + size), a + size, "one past the window");
        assert_eq!(b_to_a(b + size), b + size);
        assert_eq!(a_to_b(0x30_0000_0000), 0x30_0000_0000, "the arena's memory stays");
        assert_eq!(b_to_a(a + 5), a + 5, "window A is not B");
        // No windows set: nothing moves.
        image[p.window_size..p.window_size + 8].copy_from_slice(&0u64.to_le_bytes());
        assert_eq!(a_to_b(a + 1), a + 1);
        BASE.store(0, Ordering::Relaxed);
        drop(image);
    }

    /// A stand-in recording context: what each setter stores where, the
    /// dirty bit set and the size cut to a dword.
    #[test]
    fn the_setters_store_the_address_as_given_and_its_size() {
        let p = table::PIECES;
        let mut context = vec![0u8; p.compute_dirty_at + 1];
        context[p.compute_dirty_at] = 0x01;
        let at = context.as_mut_ptr() as usize;
        assert_eq!(compute_root_view(at, 0x30_0000_1100, 0xdead_0000_0400), 0x400);
        // SAFETY: our buffer holds the fields.
        unsafe {
            assert_eq!(get::<u64>(at + p.compute_address_at), 0x30_0000_1100);
            assert_eq!(get::<u64>(at + p.compute_size_at), 0x400);
        }
        assert_eq!(context[p.compute_dirty_at], 0x11, "the dirty bit with what was there");
    }
}
