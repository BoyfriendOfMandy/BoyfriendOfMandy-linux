//! The front end of the layer's allocator in the streaming pager's place
//! (`VICTORY_PAGER=1`, or `VICTORY_LARP=1`; off without them): the handlers
//! the title's pager functions jump to, and their placing as one group.
//! Adapted from the larp project's `hooks.rs` (`stream_pager`, GPL-3.0, as
//! this program is).
//!
//! Where each hook goes and what it displaces is victory-loader `pager`'s
//! table (offsets, lengths and hashes of this build); what the layer does
//! with what they hand on is victory-gpu `pager`'s. The group is placed
//! whole where every byte of it matches, or not at all, before the title
//! runs ([`install`]); the log says which, and why not.
//!
//! - `xmem_pager_init` runs as it was (the windows, the pool of physical
//!   pages, the pager's copy queue: the title's mip streaming keeps using
//!   them), then the arena is reserved beside its windows, of their size
//!   ([`pager_init`]).
//! - `xmem_pager_alloc_resource_map` and `xmem_pager_free_resource_map` are
//!   the layer's allocator ([`alloc_map`], [`free_map`]). They queue no
//!   mapping command: nothing is mapped in the arena.
//! - `xmem_pager_span_encode` gives no span of pool pages for an address of
//!   the arena (the storage read then names its destination by address, and
//!   the layer writes it there); for any other it runs as it was.
//! - Beside the arena, by the same init, the pieces' address range is
//!   reserved, of the same size, never backed (victory-gpu `pieces`), and the
//!   pieces' hooks (`crate::pieces_front`) are part of the same group: the
//!   creation, lock, root view setters, geometry builder and alias slot
//!   replaced, the thirteen loads rewritten, the vertex-copy fills detoured.
//!   The root view setters are then the group's, which hand their sizes on as
//!   victory-loader `root_sizes`' detours would (those are not placed).
//!
//! **The full mode** (build plan part A3, `VICTORY_TEXTURES`; larp's whole
//! `stream_pager`, its `hooks.rs`): placed in one group with the title's
//! mip streaming replaced (victory-hle `mips_front::mip_hooks`), whole or
//! not at all (then the group's own mode is tried):
//! - `xmem_pager_init` replaced: the arena of the windows' size, published
//!   as both windows; the title's pool, its view and its copy queue are not
//!   made ([`pager_init_full`]);
//! - `xmem_pager_span_encode` replaced: no address has a span of pool
//!   pages ([`span_none`]);
//! - `xmem_readback_item_alloc_dest_q` replaced: the title's lines with its
//!   test of the two windows gone, and an item over a texture the card
//!   writes given a block of the layer's by the copy-back (part A4) when
//!   that is on ([`readback_dest`]).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use victory_loader::detour::Hook;
use victory_loader::pager as table;

/// The title's image, and its functions as they were (the detoured ones).
static BASE: AtomicUsize = AtomicUsize::new(0);
static INIT: AtomicUsize = AtomicUsize::new(0);
static SPAN: AtomicUsize = AtomicUsize::new(0);
/// The group is in place.
static PLACED: AtomicBool = AtomicBool::new(false);

/// A qword of the title's image at offset `at`.
fn global(at: usize) -> u64 {
    // SAFETY: a global of the title's mapped image, eight bytes, at an
    // offset of this build's table.
    unsafe { ((BASE.load(Ordering::Relaxed) + at) as *const u64).read_volatile() }
}

/// In place of `xmem_pager_init(window size, pool size) -> bool`: the
/// title's init as it was, then the arena of the windows' size (the
/// prereserved windows' size, which the title takes over the argument), in
/// the title's address range (XMem flags 0x21: from 4 GiB to 2^40).
extern "system" fn pager_init(window_size: u64, pool_size: u64) -> u64 {
    // SAFETY: placed with the detour before the first call can reach here;
    // the function's own signature.
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(INIT.load(Ordering::Acquire)) };
    let done = original(window_size, pool_size);
    if !victory_gpu::pager::open_now() {
        let size = match global(table::PAGER.window_size) {
            0 => window_size,
            size => size,
        } as usize;
        reserve(size);
    }
    done
}

/// `size` bytes of the title's address range reserved (XMem flags 0x21:
/// from 4 GiB to 2^40), as the title's plain reservations are.
fn reserved(size: usize) -> Option<usize> {
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_READWRITE: u32 = 4;
    const FLAGS: u64 = 0x21;
    let at = crate::modules::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, FLAGS, PAGE_READWRITE);
    (!at.is_null()).then_some(at as usize)
}

/// The arena and the pieces' range, of `size` bytes each, reserved and
/// opened (said either way). Without the arena nothing is handed out (the
/// title is told its pool is full); without the range no buffer gets a
/// piece (each is served from title memory).
fn reserve(size: usize) {
    let Some(arena) = reserved(size) else {
        victory_gpu::pager::not_reserved(size);
        return;
    };
    victory_gpu::pager::open(arena, size);
    match reserved(size) {
        Some(pieces) => victory_gpu::pieces::open(pieces, size),
        None => victory_gpu::pieces::not_reserved(size),
    }
}

/// In place of `xmem_pager_alloc_resource_map(commands, map) -> bool`.
extern "system" fn alloc_map(_commands: usize, map: *mut u8) -> u64 {
    // SAFETY: the title's resource map, alive for the call.
    u64::from(unsafe { victory_gpu::pager::alloc_map(map) })
}

/// In place of `xmem_pager_free_resource_map(commands, map)`.
extern "system" fn free_map(_commands: usize, map: *mut u8) {
    // SAFETY: as above.
    unsafe { victory_gpu::pager::free_map(map) }
}

/// In place of `xmem_pager_span_encode(address, size) -> span`: none for
/// the arena's memory, the title's answer for any other.
extern "system" fn span_encode(address: u64, size: u64) -> u64 {
    if no_span(address) {
        return 0;
    }
    // SAFETY: as for `pager_init`.
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(SPAN.load(Ordering::Acquire)) };
    original(address, size)
}

/// Whether a read into `address` names its destination by address: memory
/// the layer hands out, and a piece's address, have no pool pages.
fn no_span(address: u64) -> bool {
    victory_gpu::pager::in_arena(address as usize, 1) || victory_gpu::pieces::holds(address)
}

/// In place of `xmem_pager_init(window size, pool size)` in the full mode
/// (larp's): the arena of the windows' size (the prereserved window's, which
/// overrides the argument as in the title's code), in the title's address
/// range (XMem flags 0x21: from 4 GiB to 2^40), published as both windows;
/// no pool, no pool view, no queue. Beside it, by the same call, the
/// pieces' range. 0 if the windows are set already, or the arena cannot be
/// reserved (said).
extern "system" fn pager_init_full(window_size: u64, _pool_size: u64) -> u64 {
    let p = table::PAGER;
    if global(p.window_a) != 0 {
        return 0;
    }
    let (pre, pre_size) = (global(p.prereserved), global(p.prereserved_size));
    let size = if pre != 0 && pre_size != 0 { pre_size } else { window_size } as usize;
    let Some(arena) = reserved(size) else {
        victory_gpu::pager::not_reserved(size);
        return 0;
    };
    victory_gpu::pager::open_full(arena, size);
    match reserved(size) {
        Some(pieces) => victory_gpu::pieces::open(pieces, size),
        None => victory_gpu::pieces::not_reserved(size),
    }
    let at = |offset: usize| (BASE.load(Ordering::Relaxed) + offset) as *mut u64;
    // SAFETY: the title's globals, eight bytes each, in its mapped image; no title thread reads them before the init
    // returns.
    unsafe {
        at(p.window_size).write_volatile(size as u64);
        at(p.window_b).write_volatile(arena as u64);
        at(p.window_a).write_volatile(arena as u64);
    }
    1
}

/// In place of `xmem_pager_span_encode(address, size)` in the full mode: no
/// span of pool pages, so every read names its destination by address.
extern "system" fn span_none(_address: u64, _size: u64) -> u64 {
    0
}

/// In place of `xmem_readback_item_alloc_dest_q(item)` in the full mode
/// (larp's re-expression of the title's function, `hooks.rs`
/// `readback_dest`; the asset policy's second exception): it sizes the item
/// and says where the processor reads the texture, as the title's does with
/// three differences. The copy into a block of the general heap is made
/// whenever the title's copy test says so (the title's test that window A
/// is not window B is gone: the card's memory is apart from the
/// processor's here, always); the texture's address is taken as it is (the
/// arena is both windows); and an item over a texture the card writes
/// reads a block of the layer's, with the copy-back on
/// (`crate::copyback_front::item_block`).
///
/// The item: +8 its descriptor (width +8, height +0xA, depth +0xC,
/// dimension +0xE, format +0xF), +0x18 the processor's source, +0x24 the
/// size, +0x30 the texture, +0x38 the getter, +0x40 the level (eight bytes
/// copied), +0x48 the kind, +0x50 the copy's destination, +0x58 the row
/// pitch. The texture: +8 the count, +0xC the stride (low 12 bits), +0xE the
/// bind flags, +0x10 the memory flags, +0x18 the memory, +0x20 the
/// resource, +0x30 the attribute list, +0x38 its descriptor, whose byte +0xC
/// (+0x44) holds the flags.
extern "system" fn readback_dest(item: *mut u8) -> u64 {
    let base = BASE.load(Ordering::Relaxed);
    let [substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size] =
        table::READBACK_CALLS.map(|rva| base + rva);
    // SAFETY: the title's functions at their offsets in this build, with the signatures larp read.
    let (substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(substitute),
            std::mem::transmute::<usize, extern "system" fn(u32, u32, u32) -> u32>(blocks),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(bits),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> usize>(getter),
            std::mem::transmute::<usize, extern "system" fn(*mut u8, usize)>(set_getter),
            std::mem::transmute::<usize, extern "system" fn(usize, u8) -> u64>(copy_wanted),
            std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(new16),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(plain_size),
        )
    };
    // SAFETY: the item the title passed and its texture, alive for the call, at the offsets above.
    unsafe {
        let mut format = u32::from(item.add(0xF).read());
        if (format <= 0x37 && (0x0080_0100_0010_0000u64 >> format) & 1 != 0) || format == 0x76 {
            format = substitute(format);
            item.add(0xF).write(format as u8);
        }
        let texture = item.add(0x30).cast::<*mut u8>().read_unaligned();
        // Block-compressed formats (BC1 to BC5, BC6H and BC7, and 121 to 124): a row of blocks is four rows of pixels.
        let bc = (format.wrapping_sub(0x46) as u8) < 0xF
            || (format.wrapping_sub(0x5E) as u8) < 6
            || (format.wrapping_sub(0x79) as u8) < 4;
        let shift = u32::from(bc) * 2;
        let width = blocks(u32::from(item.add(8).cast::<u16>().read_unaligned()), format, 0);
        let height = blocks(u32::from(item.add(0xA).cast::<u16>().read_unaligned()), format, 0);
        // Bits times width, in bytes (per row of blocks for a compressed format), on 256 bytes, at least 256.
        let row = (bits(format).wrapping_mul(width) >> ((shift ^ 3) & 31)).wrapping_add(0xFF) & 0xFFFF_FF00;
        let pitch = if row >= 0x101 { row } else { 0x100 };
        item.add(0x58).cast::<u32>().write_unaligned(pitch);
        let depth = if item.add(0xE).read() == 3 { u32::from(item.add(0xC).cast::<u16>().read_unaligned()) } else { 1 };
        item.add(0x24).cast::<u32>().write_unaligned(depth.wrapping_mul(height).wrapping_mul(pitch >> shift));
        item.add(0x50).cast::<u64>().write_unaligned(0);
        // A texture the card writes, with the copy-back on: the item reads a block of the layer's holding the item's
        // level, rows in order at the item's pitch, through the layout of the item's description (its level the
        // first) in the plain layout: swizzle mode (byte 8) 0 and flags byte 0xC without 0x10.
        let resource = texture.add(0x20).cast::<usize>().read_unaligned();
        if crate::copyback_front::card_written(resource) {
            let mut block = [0u64; 4];
            let b = block.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(item.add(8).cast_const(), b, 14);
            b.add(8).write(0);
            b.add(0xC).write(b.add(0xC).read() & !0x10);
            b.add(0xE).write(texture.add(0x10).read() & 3);
            b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
            b.add(0x1C).write(item.add(0x48).read());
            let layout = getter(b);
            set_getter(item, layout);
            return crate::copyback_front::item_block(item as usize, resource, layout);
        }
        // The getter's block: the texture's descriptor (its first 14 bytes), the memory flags' low two bits, the
        // item's level (eight bytes), the bind flags, the kind. The title leaves byte 15 and the last three as its
        // stack held them; here they are 0.
        let mut block = [0u64; 4];
        let b = block.as_mut_ptr().cast::<u8>();
        b.cast::<u64>().write_unaligned(texture.add(0x38).cast::<u64>().read_unaligned());
        b.add(6).cast::<u64>().write_unaligned(texture.add(0x3E).cast::<u64>().read_unaligned());
        b.add(0xE).write(texture.add(0x10).read() & 3);
        b.add(0x10).cast::<u64>().write_unaligned(item.add(0x40).cast::<u64>().read_unaligned());
        b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
        b.add(0x1C).write(item.add(0x48).read());
        set_getter(item, getter(b));
        let mut memory = texture.add(0x18).cast::<u64>().read_unaligned();
        if memory == 0 {
            // The resource's GPU address (its vtable's +88).
            let resource = texture.add(0x20).cast::<*mut usize>().read_unaligned();
            let vtable = resource.read() as *const usize;
            let gpu_address: extern "system" fn(*mut usize) -> u64 = std::mem::transmute(vtable.add(11).read());
            memory = gpu_address(resource);
        }
        let bytes = u32::from(texture.add(0xC).cast::<u16>().read_unaligned() & 0xFFF)
            .wrapping_mul(texture.add(8).cast::<u32>().read_unaligned());
        if copy_wanted(texture.add(0x30).cast::<usize>().read_unaligned(), texture.add(0x44).read()) != 0 {
            memory = new16(u64::from(bytes));
            item.add(0x50).cast::<u64>().write_unaligned(memory);
        }
        item.add(0x18).cast::<u64>().write_unaligned(memory);
        let size = if bytes != 0 { bytes } else { plain_size(item.add(8)) };
        item.add(0x24).cast::<u32>().write_unaligned(size);
        u64::from(size)
    }
}

/// The handlers' hooks of the group's own mode: the init and the span
/// detoured.
fn own_mode() -> [(&'static str, Hook<'static>); 2] {
    let handler = |f: *const ()| f as usize;
    [
        (
            "xmem_pager_init",
            Hook::Detour { site: &table::PAGER_INIT, handler: handler(pager_init as *const ()), original: &INIT },
        ),
        (
            "xmem_pager_span_encode",
            Hook::Detour { site: &table::SPAN_ENCODE, handler: handler(span_encode as *const ()), original: &SPAN },
        ),
    ]
}

/// The handlers' hooks of the full mode: the init and the span replaced,
/// the readback's destination replaced.
fn full_mode() -> [(&'static str, Hook<'static>); 3] {
    let handler = |f: *const ()| f as usize;
    [
        ("xmem_pager_init", Hook::Replace { site: &table::PAGER_INIT, handler: handler(pager_init_full as *const ()) }),
        ("xmem_pager_span_encode", Hook::Replace { site: &table::SPAN_ENCODE, handler: handler(span_none as *const ()) }),
        (
            "xmem_readback_item_alloc_dest_q",
            Hook::Replace { site: &table::READBACK_DEST, handler: handler(readback_dest as *const ()) },
        ),
    ]
}

/// Places the group in the image of `size` bytes at `base`, whole or not at
/// all, and says which; `full`: in its full mode, in one group with the
/// title's mip streaming replaced (build plan part A3); `own`: its own mode
/// may go in, without `full` or if that is refused (the group named,
/// `victory_loader::pager::Mode::FullOrOwn`; under `VICTORY_ARCH=new` alone
/// it may not). True if placed (in either mode).
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize, full: bool, own: bool) -> bool {
    if full {
        // SAFETY: by the caller.
        if unsafe { install_as(base, size, true) } {
            crate::mips_front::mips_placed();
            return true;
        }
        if !own {
            tracing::warn!(
                "pager (VICTORY_ARCH=new): the full mode was not placed; nothing of the group is (its own mode goes in \
                 only with VICTORY_PAGER=1 named): the title's pager and mip streaming as before"
            );
            return false;
        }
        tracing::warn!(
            "pager (VICTORY_TEXTURES): the full mode was not placed; the group's own mode is tried, and the title's mip \
             streaming stays the title's"
        );
    }
    if !own {
        return false;
    }
    // SAFETY: by the caller.
    unsafe { install_as(base, size, false) }
}

/// [`install`] in one mode.
///
/// # Safety
/// As [`install`].
unsafe fn install_as(base: usize, size: usize, full: bool) -> bool {
    use crate::pieces_front as pieces;
    BASE.store(base, Ordering::Relaxed);
    pieces::prepare(base);
    let p = table::PAGER;
    victory_gpu::pager::install(
        victory_gpu::pager::Title {
            lock: base + p.lock,
            lock_fn: base + p.lock_fn,
            unlock_fn: base + p.unlock_fn,
            used: base + p.used,
            budget: base + p.budget,
            starved: base + p.starved,
            peak: base + p.peak,
        },
        crate::stream_dest::in_flight,
    );
    let handler = |f: *const ()| f as usize;
    let mut hooks: Vec<(&str, Hook)> = if full { full_mode().into() } else { own_mode().into() };
    hooks.extend([
        ("xmem_pager_alloc_resource_map", Hook::Replace { site: &table::ALLOC_MAP, handler: handler(alloc_map as *const ()) }),
        ("xmem_pager_free_resource_map", Hook::Replace { site: &table::FREE_MAP, handler: handler(free_map as *const ()) }),
        ("gbuf_create_resource", Hook::Replace { site: &table::CREATE, handler: handler(pieces::create as *const ()) }),
        ("tex_lock", Hook::Replace { site: &table::LOCK, handler: handler(pieces::lock as *const ()) }),
        (
            "gctx_set_root_srv",
            Hook::Replace { site: &table::GRAPHICS_ROOT_VIEW, handler: handler(pieces::graphics_root_view as *const ()) },
        ),
        (
            "cctx_set_root_srv",
            Hook::Replace { site: &table::COMPUTE_ROOT_VIEW, handler: handler(pieces::compute_root_view as *const ()) },
        ),
        (
            "xmem_bvh_title_geometry_from_drawable_q",
            Hook::Replace { site: &table::BVH_GEOMETRY, handler: handler(pieces::bvh_geometry as *const ()) },
        ),
        ("gbuf_uav_alias_slot_create_q", Hook::Replace { site: &table::UAV_ALIAS, handler: handler(pieces::uav_alias as *const ()) }),
        (
            "gbuf_vertex_copy_fill_q",
            Hook::Detour {
                site: &table::FILLS[0],
                handler: handler(pieces::vertex_copy_filled_0 as *const ()),
                original: &pieces::FILLS[0],
            },
        ),
        (
            "gbuf_vertex_copy_fill_from_editor_q",
            Hook::Detour {
                site: &table::FILLS[1],
                handler: handler(pieces::vertex_copy_filled_1 as *const ()),
                original: &pieces::FILLS[1],
            },
        ),
        (
            "gbuf_vertex_copy_fill_b_q",
            Hook::Detour {
                site: &table::FILLS[2],
                handler: handler(pieces::vertex_copy_filled_2 as *const ()),
                original: &pieces::FILLS[2],
            },
        ),
    ]);
    hooks.extend(table::LOADS.iter().map(|load| ("a load of a buffer's memory for a root view", Hook::Patch(load))));
    // The full mode: the title's mip streaming replaced in the same group (whole or not at all with it).
    if full {
        hooks.extend(crate::mips_front::mip_hooks(base));
    }
    // SAFETY: by the caller; each handler has its function's signature and
    // does what the title's callers rely on (above).
    match unsafe { victory_loader::detour::place_all(base, size, &hooks) } {
        Ok(()) => {
            crate::stream_dest::track();
            // The setters hand their sizes on from now on.
            victory_gpu::rootsize::hooked();
            PLACED.store(true, Ordering::Release);
            tracing::info!(
                hooks = hooks.len(),
                full,
                "pager (VICTORY_PAGER): the streaming pager's resource maps come from the layer's arena, and streamed \
                 buffers are pieces of the layer's buffers on the card (build {})",
                table::BUILD
            );
            true
        }
        Err(refused) => {
            tracing::warn!(
                full,
                "pager (VICTORY_PAGER): not placed, nothing of the group is ({refused}); streamed memory as before"
            );
            false
        }
    }
}

/// Whether the group is in place, the root view setters with it (then
/// victory-loader `root_sizes` must not detour them too).
pub fn placed() -> bool {
    PLACED.load(Ordering::Acquire)
}

