//! Host textures cut from heaps that stay (build plan part A3, `VICTORY_TEXTURES`): what larp's
//! `crates/larp-gpu/src/texheap.rs` is (GPL-3.0, as this program is), served here by the blocks this tree has.
//!
//! A committed texture is an allocation of the graphics kernel's on Microsoft's runtime, and the title places textures
//! by the thousand a second while it streams; a texture placed in a heap that is there already asks the kernel for
//! nothing. larp cuts the host textures of its mip handles and loaded textures from heaps of D3D12 Memory Allocator's
//! (a C++ library its build compiles), asking the card's budget before a heap is made (`crate::cardmem::may_grow`).
//!
//! This tree has neither the library nor need of it: its pool (`crate::pool`) cuts the host copies of the textures the
//! title fills from blocks of 64 MiB made once, small textures at 4 KiB where the host allows it, a piece used again
//! only two seconds after it was given back and once no list names it, the blocks kept by the card's room
//! (`crate::pool::room`, the residency's pressure). A mip handle's texture (`crate::mips`) is made as the host copy of
//! the console object at the handle (`crate::resource::texture_at`), with the full description and no tiles or held
//! levels, so it takes the same route ([`cut_from_block`]): its every level the handle shows is uploaded before a list
//! reads it, so what a piece held before shows in no texel. No second allocator is added, and the budget is the pool's.

/// Whether the host copy of a texture described by `desc` (as words), with a clear value or not, is cut from a block
/// of the pool's: one the title fills (sampled, no target, depth or unordered access) or a mip handle's,
/// single-sampled, with no clear value, in a layout that is no XOR mode (`crate::resource::cut_from_block`).
#[cfg(windows)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn cut_from_block(desc: &[u32; 14], clear: bool) -> bool {
    crate::resource::cut_from_block(&crate::resource::desc_of_words(desc), clear)
}

#[cfg(test)]
mod tests {
    /// A description's words: 2D, `w` x `h`, `levels` levels, format, sample count, swizzle mode, flags.
    fn words(w: u32, h: u32, levels: u16, format: u32, samples: u32, mode: u32, flags: u32) -> [u32; 14] {
        [3, 0, 0, 0, w, 0, h, 1 | u32::from(levels) << 16, format, samples, 0, 0x100 | mode, flags, 0]
    }

    /// A mip handle's description (a sampled texture of the title's mip classes, block-compressed or not, in a plain
    /// swizzle mode) is cut from a block; negative controls: a render target, a clear value, several samples, an XOR
    /// mode each take memory of their own, as before.
    #[cfg(windows)]
    #[test]
    fn a_mip_handles_texture_is_cut_from_a_block_and_a_target_is_not() {
        use super::cut_from_block;
        assert!(cut_from_block(&words(256, 256, 9, 28, 1, 9, 0), false), "RGBA8, 64 KiB S");
        assert!(cut_from_block(&words(512, 512, 10, 71, 1, 9, 0), false), "BC1");
        assert!(!cut_from_block(&words(256, 256, 1, 28, 1, 9, 1), false), "a render target");
        assert!(!cut_from_block(&words(256, 256, 9, 28, 1, 9, 0), true), "a clear value");
        assert!(!cut_from_block(&words(256, 256, 1, 28, 4, 9, 0), false), "several samples");
        assert!(!cut_from_block(&words(256, 256, 9, 28, 1, 25, 0), false), "an XOR mode (64 KiB S X)");
    }
}
