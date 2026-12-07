//! Host textures cut from heaps that stay (build plan part A3, `VICTORY_TEXTURES`): larp's
//! `crates/larp-gpu/src/texheap.rs`, not ported yet. larp places the host textures of its mip handles in heaps of
//! D3D12 Memory Allocator's (a C++ library its build compiles), asking the card's budget before a heap is made
//! (`crate::cardmem::may_grow`); this tree has neither the library nor the handles. Until then host textures are made
//! as before.
