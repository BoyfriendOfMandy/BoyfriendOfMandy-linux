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

/// Places the group in the image of `size` bytes at `base`, whole or not at
/// all, and says which. True if placed.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize) -> bool {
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
    let mut hooks = vec![
        (
            "xmem_pager_init",
            Hook::Detour { site: &table::PAGER_INIT, handler: handler(pager_init as *const ()), original: &INIT },
        ),
        ("xmem_pager_alloc_resource_map", Hook::Replace { site: &table::ALLOC_MAP, handler: handler(alloc_map as *const ()) }),
        ("xmem_pager_free_resource_map", Hook::Replace { site: &table::FREE_MAP, handler: handler(free_map as *const ()) }),
        (
            "xmem_pager_span_encode",
            Hook::Detour { site: &table::SPAN_ENCODE, handler: handler(span_encode as *const ()), original: &SPAN },
        ),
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
    ];
    hooks.extend(table::LOADS.iter().map(|load| ("a load of a buffer's memory for a root view", Hook::Patch(load))));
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
                "pager (VICTORY_PAGER): the streaming pager's resource maps come from the layer's arena, and streamed \
                 buffers are pieces of the layer's buffers on the card (build {})",
                table::BUILD
            );
            true
        }
        Err(refused) => {
            tracing::warn!(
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

