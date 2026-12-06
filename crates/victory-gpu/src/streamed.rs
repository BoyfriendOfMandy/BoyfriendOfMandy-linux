//! Streamed resources' physical chunks: written once by the loader, final from their placement to their release
//! (build plan part A3, `VICTORY_TEXTURES`; the class [`crate::finals::Class::Streamed`]). Adapted from the larp
//! project's `crates/larp-gpu/src/streamed.rs` (GPL-3.0, as this program is).
//!
//! **What the title says** (larp's reading of this build). Every streamed resource is placed by its store's place
//! function on the streaming thread, and every place function ends with `xmem_pager_writeback_ranges_if_unaliased_q(map)`:
//! the walk of the map's physical chunks that writes their cache lines back on the console when the pager's two windows
//! are one. No place function writes a physical chunk, and no code of the title's was found that writes one
//! afterwards. A chunk goes back to the pager through `xmem_stream_free_single_chunk_q(address, size, is_physical)`, or,
//! below 0x801 bytes (the tiny slab's chunks) and for a map with a page count, through `xmem_resource_map_release_q`,
//! which walks the map's chunks. A freed range can be handed out again at once.
//!
//! **What is done with it.** The front end (victory-hle `mips_front`) replaces the walk and detours the two releases,
//! and tells this module of each placed physical chunk ([`placed`]) and each released one ([`released`]): a placed
//! chunk's range is final with a new generation (a host copy takes it once and passes over it from then on, nothing
//! asked of the write watch), a placement over a final range replaces it, a release ends it, and so does a write of the
//! layer's own (`crate::finals::written`).
//!
//! **Where the card reads a chunk.** The map names a chunk by its address in the pager's processor window (window A);
//! the title's conversions move an address `x` with `A <= x < A + size` to `x - A + B` in the card's window (window B).
//! The registry keeps ranges at the addresses the card is given ([`Windows::bound`]). With the pager's group placed the
//! resource maps' chunks come from the layer's arena, which lies in neither window, so their addresses are their own;
//! in the pager's full mode (larp's: the arena published as both windows, `crate::pager`) the translation is the
//! identity on the arena.
//!
//! Left out of larp's: the loaded textures' pages given up at the placement (their bytes are on the card under
//! larp's mip handles, not ported) and the diagnostics' report and check of the class.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::finals::{Class, Ended};

/// The pager's windows, as the title's globals hold them at a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Windows {
    /// Window A's base (the processor's).
    pub cpu: usize,
    /// The bytes of each window.
    pub size: usize,
    /// Window B's base (the card's).
    pub gpu: usize,
}

impl Windows {
    /// The address the card is given for title address `at`: moved from window A to window B, as the title's root view
    /// setter does; else itself.
    pub fn bound(&self, at: usize) -> usize {
        if at >= self.cpu && at - self.cpu < self.size { at - self.cpu + self.gpu } else { at }
    }
}

/// The windows last told ([`placed`], [`released`]).
static WINDOWS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn note_windows(w: Windows) {
    if WINDOWS[1].load(Relaxed) == w.size && WINDOWS[0].load(Relaxed) == w.cpu && WINDOWS[2].load(Relaxed) == w.gpu {
        return;
    }
    WINDOWS[0].store(w.cpu, Relaxed);
    WINDOWS[2].store(w.gpu, Relaxed);
    WINDOWS[1].store(w.size, Relaxed);
    tracing::debug!(
        cpu = format_args!("{:#x}", w.cpu),
        gpu = format_args!("{:#x}", w.gpu),
        size = format_args!("{:#x}", w.size),
        "streamed chunks (VICTORY_TEXTURES): the pager's windows (a chunk's range is kept at the address the card is given)"
    );
}

/// Whether the class acts on what the title says: the part on ([`crate::texevents::on`]).
pub(crate) fn on() -> bool {
    crate::texevents::on()
}

/// The title placed a resource whose physical chunks are `chunks` (address in window A as its map names it, bytes):
/// each is final from now on, with a new generation, in place of any final range it overlaps. From the front end's
/// replacement of `xmem_pager_writeback_ranges_if_unaliased_q`, on the thread whose place functions ran.
pub fn placed(windows: Windows, chunks: &[(usize, usize)]) {
    if !on() {
        return;
    }
    note_windows(windows);
    for &(title, size) in chunks.iter().filter(|&&(title, size)| title != 0 && size != 0) {
        let start = windows.bound(title);
        let Some(end) = start.checked_add(size) else { continue };
        crate::finals::make(Class::Streamed, start, end, title, "a placement");
    }
}

/// Which of the title's releases a [`released`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// `xmem_stream_free_single_chunk_q` of a physical chunk.
    Chunk,
    /// A physical chunk of a map `xmem_resource_map_release_q` releases other than through that function.
    InMap,
}

/// The title gives the physical chunk at `title` (window A), `size` bytes, back to the pager: what is final there stops
/// being so. Before the title's function runs, so before the range can be handed out again.
pub fn released(windows: Windows, title: usize, size: usize, _how: Release) {
    if !on() {
        return;
    }
    note_windows(windows);
    let start = windows.bound(title);
    crate::finals::end(start, start.saturating_add(size.max(1)), Ended::Released);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pager's windows apart (the title's own, or the pager's group with its arena beside them): an address in
    /// window A moves to window B, any other stays.
    #[test]
    fn an_address_in_window_a_is_bound_in_window_b() {
        let w = Windows { cpu: 0x10_0000_0000, size: 0x1000_0000, gpu: 0x20_0000_0000 };
        assert_eq!(w.bound(0x10_0000_1000), 0x20_0000_1000);
        assert_eq!(w.bound(0x10_0FFF_FFFF), 0x20_0FFF_FFFF, "its last byte");
        assert_eq!(w.bound(0x11_0000_0000), 0x11_0000_0000, "just past it");
        assert_eq!(w.bound(0x0F_FFFF_FFFF), 0x0F_FFFF_FFFF, "just before it");
        assert_eq!(w.bound(0x20_0000_1000), 0x20_0000_1000, "already in window B");
    }

    /// The pager's full mode publishes its arena as both windows: the translation between window A and window B is
    /// the identity on the arena (the plan's row), and on every other address.
    #[test]
    fn with_the_arena_as_both_windows_the_translation_is_the_identity() {
        let arena = 0x30_0000_0000usize;
        let size = 0x4000_0000usize;
        let w = Windows { cpu: arena, size, gpu: arena };
        let mut at = arena;
        while at < arena + size {
            assert_eq!(w.bound(at), at);
            at += 0x10_0001;
        }
        assert_eq!(w.bound(arena + size - 1), arena + size - 1);
        assert_eq!(w.bound(arena - 1), arena - 1);
        // Negative control: windows apart do move an address of window A.
        let apart = Windows { cpu: arena, size, gpu: arena + size };
        assert_ne!(apart.bound(arena + 8), arena + 8);
    }

    /// The class decision: with the part on, a placement makes its chunks final at the addresses the card is given and
    /// a release ends them; with it off (negative control), nothing is made.
    #[test]
    fn chunks_are_final_from_their_placement_to_their_release_with_the_part_on() {
        let w = Windows { cpu: 0x40_0000_0000, size: 0x100_0000, gpu: 0x50_0000_0000 };
        let chunk = (0x40_0001_0000usize, 0x2000usize);
        crate::texevents::on_in_test(Some(false));
        placed(w, &[chunk]);
        assert!(crate::finals::shared_generation_at(0x50_0001_0000).is_none(), "the part off: nothing final");
        crate::texevents::on_in_test(Some(true));
        placed(w, &[chunk, (0, 0x100), (0x40_0002_0000, 0)]);
        let first = crate::finals::shared_generation_at(0x50_0001_0000).expect("final at its window-B address");
        assert!(crate::finals::shared_generation_at(chunk.0).is_none(), "not at its window-A address");
        placed(w, &[chunk]);
        assert_ne!(crate::finals::shared_generation_at(0x50_0001_0000), Some(first), "placed again: a new generation");
        released(w, chunk.0, chunk.1, Release::Chunk);
        assert!(crate::finals::shared_generation_at(0x50_0001_0000).is_none(), "released");
        crate::texevents::on_in_test(None);
    }
}
