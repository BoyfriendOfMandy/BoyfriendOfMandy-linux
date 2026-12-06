//! The textures part's front end (build plan part A3, `VICTORY_TEXTURES`): the handlers of victory-loader `textures`'
//! groups and their placing, each group whole or not at all, after the pager's group. Adapted from the larp project's
//! `apps/larp/src/hooks.rs` (`streamed_final`, `view_pool_free`, `stream_band_choice`, `video_planes`; GPL-3.0, as
//! this program is).
//!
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
//!
//! larp's replacement of the title's mip streaming (larp's `mips.rs`, its functions transcribed whole), with which the
//! pager's group goes in its full mode, is not ported: the title's mip streaming stays the title's.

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
    placed
}
