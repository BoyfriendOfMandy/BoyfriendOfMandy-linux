//! The streaming pager's hand-outs from an arena of the layer's, and
//! streamed buffers as pieces of the layer's own buffers (`VICTORY_PAGER=1`,
//! or `VICTORY_LARP=1` for every part of the redesign; off without them:
//! the title as it is): the build's table, and the switch.
//!
//! What the hooks do is said where their handlers are (victory-hle
//! `pager_front`), and what the layer does with what they hand on in
//! victory-gpu `pager` and `pieces`. This module holds where they go: each
//! site an offset, a length and a BLAKE3 hash of the title's bytes there
//! (never the bytes), each patch's new bytes (our own instructions, the
//! same length as the title's), and the numbers the handlers read (offsets
//! of the title's globals and of the functions they call, offsets of fields
//! in the title's objects). Offsets, lengths and numbers from the larp
//! project's table of this build (`larp-game/src/hooks.rs`, `Pieces`,
//! `StreamPager`, `StreamedChunks`; GPL-3.0, as this program is); the hashes
//! are of the bytes that table names.
//!
//! The group goes in whole or not at all (`crate::detour::place_all`): a
//! pager half replaced would have two allocators hand out the same memory,
//! and half of the pieces' hooks would bind a piece's address where the
//! title reads memory. Its switch is read once, before the title runs, and
//! is not turned by `VICTORY_AB`: the memory's layout changes from the first
//! frame on, and cannot change back.

use crate::detour::{Patch, Site};

/// The build the table is for (1.0.2.1, by the first half of the BLAKE3 of
/// its executable).
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27b";

/// Four pushes (r15, r14, r13, r12).
const FOUR_PUSHES: &str = "e1eb1ca684404cc7b0f3385d7725c2675f6f0af8917f757a7fdd72b02d6777b5";
/// Three pushes (r15, r14, r13).
const THREE_PUSHES: &str = "3d55bbeaa91b99fa1f77dc3760e16341f2c05e8b8fa53ad4b9eae157f11b439a";
/// Four pushes (r14, rsi, rdi, rbx).
const FOUR_SHORT_PUSHES: &str = "5fd475451c47f0c5acf3fc5659256478e10ff502a00080a91812511445c5038a";
/// Three pushes (r15, r14, rsi).
const THREE_SHORT_PUSHES: &str = "d3054988057827112789262b7a10bc61c8c6ed72a3f6ef7ae7f4bfab90de3b1a";

/// `xmem_pager_init(window size, pool size) -> bool`, detoured: it runs as
/// it was (the windows, the pool of physical pages, the copy queue: the
/// title's mip streaming keeps them), then the arena and the pieces'
/// address range are reserved beside its windows.
pub const PAGER_INIT: Site = Site { at: 0x1E6_C110, len: 8, hash: FOUR_PUSHES, rip_relative: &[] };
/// `xmem_pager_alloc_resource_map(commands, map) -> bool`, replaced.
pub const ALLOC_MAP: Site = Site { at: 0x14_C640, len: 5, hash: FOUR_SHORT_PUSHES, rip_relative: &[] };
/// `xmem_pager_free_resource_map(commands, map)`, replaced.
pub const FREE_MAP: Site = Site { at: 0x4F8_ED40, len: 6, hash: THREE_PUSHES, rip_relative: &[] };
/// `xmem_pager_span_encode(address, size) -> span`, detoured: an address
/// of the arena or of a piece has no span of pool pages (0: the read names
/// its destination by address); others are the title's.
pub const SPAN_ENCODE: Site = Site { at: 0x4FF_D920, len: 5, hash: FOUR_SHORT_PUSHES, rip_relative: &[] };

/// `gbuf_create_resource(buffer, init) -> byte`, replaced.
pub const CREATE: Site = Site { at: 0x6_DC20, len: 5, hash: THREE_SHORT_PUSHES, rip_relative: &[] };
/// `tex_lock(lock) -> byte`, replaced.
pub const LOCK: Site = Site { at: 0x512_1690, len: 6, hash: THREE_PUSHES, rip_relative: &[] };
/// The graphics and compute root view setters, replaced (the same sites
/// `crate::root_sizes` detours otherwise: never both).
pub const GRAPHICS_ROOT_VIEW: Site = crate::root_sizes::GRAPHICS.site;
pub const COMPUTE_ROOT_VIEW: Site = crate::root_sizes::COMPUTE.site;
/// `xmem_bvh_title_geometry_from_drawable_q(out, geometry, opaque, own
/// format)`, replaced.
pub const BVH_GEOMETRY: Site = Site { at: 0x4EE_0430, len: 5, hash: THREE_SHORT_PUSHES, rip_relative: &[] };
/// `gbuf_uav_alias_slot_create_q(slot, key, source) -> byte`, replaced.
pub const UAV_ALIAS: Site = Site { at: 0x6E_B570, len: 5, hash: FOUR_SHORT_PUSHES, rip_relative: &[] };
/// The three functions that write a vertex-buffer editor copy's vertices
/// (`gbuf_vertex_copy_fill_q`, `gbuf_vertex_copy_fill_from_editor_q`,
/// `gbuf_vertex_copy_fill_b_q`), detoured: after each, the copy's bytes go
/// up into its piece again.
pub const FILLS: [Site; 3] = [
    Site { at: 0x9B_1CC0, len: 8, hash: FOUR_PUSHES, rip_relative: &[] },
    Site { at: 0xF8_33E0, len: 8, hash: FOUR_PUSHES, rip_relative: &[] },
    Site { at: 0x336_1680, len: 8, hash: FOUR_PUSHES, rip_relative: &[] },
];

/// `mov rdx, [rax+18h]`, read as `[rax+38h]`.
const RAX: &str = "68be128b835f298ec8e661cac49819fed4eeaddd1f23fd5608b10301aa6024c4";
/// `mov rdx, [r9+18h]`.
const R9: &str = "336f504d4d63f32711cd4f280759bbdb4708bf58055cbd4664700d6a42f047bc";
/// `mov rdx, [rsi+18h]`.
const RSI: &str = "e80021e4866f6dc0d10d8bba4930bf47227330fcfb7e0d6cb130a6c3af67c93d";
/// `mov rdx, [r15+18h]`.
const R15: &str = "65df3699478d059e36a147aa2c01424fbabbecb0b66d00c4ded0a2f8f83e0d8a";
/// `mov rdx, [rdi+18h]`.
const RDI: &str = "e20b58dc3cb9404f857f2c219904a94b45e9b23370273d37a52d52eb200b7c74";
/// `mov rdx, [r12+18h]` (a SIB byte: the displacement at +4).
const R12: &str = "a1462f2d03f8b8b347202740110649dea58cdf7aea940c9c2ffa05a126582437";

/// The thirteen loads of a buffer object's memory (+0x18) as the address
/// handed to a root view setter, each made to load its GPU address (+0x38)
/// instead: the same instruction with the displacement 0x38.
pub const LOADS: [Patch; 13] = [
    Patch { at: 0x3_3EF9, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0x3_433E, len: 4, hash: R9, new: &[0x49, 0x8B, 0x51, 0x38] },
    Patch { at: 0x9D_3995, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0xEF_5F6F, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0x142_01C5, len: 4, hash: RSI, new: &[0x48, 0x8B, 0x56, 0x38] },
    Patch { at: 0x39D_B069, len: 4, hash: R15, new: &[0x49, 0x8B, 0x57, 0x38] },
    Patch { at: 0x39D_B2F6, len: 4, hash: RDI, new: &[0x48, 0x8B, 0x57, 0x38] },
    Patch { at: 0x3A0_0EFC, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0x43C_5937, len: 5, hash: R12, new: &[0x49, 0x8B, 0x54, 0x24, 0x38] },
    Patch { at: 0x4B9_5C27, len: 4, hash: RDI, new: &[0x48, 0x8B, 0x57, 0x38] },
    Patch { at: 0x4E9_6CBB, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0x4F8_01C6, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
    Patch { at: 0x325_A33B, len: 4, hash: RAX, new: &[0x48, 0x8B, 0x50, 0x38] },
];

/// Where the title keeps the pager's lock and counters and its windows,
/// by offset in the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pager {
    /// `g_xmem_pager_lock` and the functions that take and give it
    /// (`fn(&lock)`).
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    /// `g_mem_stream_pool_used`, `g_mem_stream_pool_budget` (eight bytes
    /// each), `g_mem_stream_starved` (a byte), the used count's peak (eight
    /// bytes).
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    /// The windows the boot reserved and their size (`xmem_init_memtype_heaps`).
    pub prereserved: usize,
    pub prereserved_size: usize,
    /// Window A's base (the processor's), the windows' size, window B's
    /// base (the card's).
    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,
}

pub const PAGER: Pager = Pager {
    lock: 0x71B_FAD8,
    lock_fn: 0x4B40,
    unlock_fn: 0x4D9_DAB0,
    used: 0x98D_26D8,
    budget: 0x9C3_E060,
    starved: 0x98D_26D0,
    peak: 0x75D_DB98,
    prereserved: 0x71B_F970,
    prereserved_size: 0x71B_F980,
    window_a: 0x9E1_DAC0,
    window_size: 0x9E1_DAC8,
    window_b: 0x9E1_DAD0,
};

/// The title functions the pieces' replacements call, by offset in the
/// image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calls {
    /// `xmem_alloc_gpu_memory(gpu kind, cpu kind, size, align) -> memory`.
    pub alloc_gpu_memory: usize,
    /// `xmem_free_gpu_memory(cpu kind, memory)`.
    pub free_gpu_memory: usize,
    /// `gbuf_wants_d3d_resource(buffer) -> byte`.
    pub wants_d3d_resource: usize,
    /// `rdev_check_hresult_fatal_q(hr)`.
    pub check_hresult: usize,
    /// `desc_view_pool_alloc_thunk(out)`: a slot of the view pool.
    pub view_pool_alloc: usize,
    /// `gctx_transient_page_release_ref(context, page) -> byte`.
    pub transient_page_release: usize,
    /// `tex_get_plane_layout_cached(out, desc, bind, swizzle, plane)`.
    pub plane_layout: usize,
    /// `d3dx_format_bits_per_element_q(format) -> bits`.
    pub bits_per_element: usize,
    /// `gbuf_new_rw(count, stride, cpu kind, init, bind, gpu kind, format,
    /// format2, owner) -> buffer`.
    pub new_rw: usize,
    /// `gbuf_uav_alias_slot_make_views_q(views, buffer)`, the views'
    /// release, `gbuf_release_q(buffer)`.
    pub alias_make_views: usize,
    pub alias_views_release: usize,
    pub buffer_release: usize,
}

/// The pieces' numbers: the calls, the globals and the recording contexts'
/// fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pieces {
    pub calls: Calls,
    /// `g_rdev_device` (its method +0x428 makes a resource at an address),
    /// `g_rdev_device_main` (byte +0x18: its method +0x88 writes a constant
    /// view record), the resource interface's identifier, the buffer
    /// description's shape qword.
    pub device: usize,
    pub device_main: usize,
    pub resource_iid: usize,
    pub buffer_desc: usize,
    /// The vtables of a buffer placed in a streamed resource and of a
    /// vertex buffer (for the counts by kind).
    pub placed_vtable: usize,
    pub vertex_vtable: usize,
    /// In the graphics context: the root view's address and size, the dirty
    /// byte (bit 0x10), the transient page whose reference the setter lets
    /// go. In the compute context: the address, the size, the dirty byte.
    pub graphics_address_at: usize,
    pub graphics_size_at: usize,
    pub graphics_dirty_at: usize,
    pub graphics_page_at: usize,
    pub compute_address_at: usize,
    pub compute_size_at: usize,
    pub compute_dirty_at: usize,
}

pub const PIECES: Pieces = Pieces {
    calls: Calls {
        alloc_gpu_memory: 0x247_4690,
        free_gpu_memory: 0x10_86B0,
        wants_d3d_resource: 0x55A_C2B0,
        check_hresult: 0x4E9_B660,
        view_pool_alloc: 0x6_DE60,
        transient_page_release: 0x4DA_9F50,
        plane_layout: 0x512_1980,
        bits_per_element: 0x4D9_F3C0,
        new_rw: 0x6E_BAA0,
        alias_make_views: 0x6E_B6B0,
        alias_views_release: 0x119_0230,
        buffer_release: 0x4FA_F600,
    },
    device: 0x75D_F048,
    device_main: 0x875_9D00,
    resource_iid: 0x63F_A690,
    buffer_desc: 0x615_C080,
    placed_vtable: 0x61E_0350,
    vertex_vtable: 0x65F_6FB0,
    graphics_address_at: crate::root_sizes::GRAPHICS.address_at,
    graphics_size_at: crate::root_sizes::GRAPHICS.size_at,
    graphics_dirty_at: 0x24,
    graphics_page_at: 0x4_7A00,
    compute_address_at: crate::root_sizes::COMPUTE.address_at,
    compute_size_at: crate::root_sizes::COMPUTE.size_at,
    compute_dirty_at: 0x1_252C,
};

/// Every function site of the group, named (the patches are [`LOADS`]).
pub fn sites() -> [(&'static str, &'static Site); 13] {
    [
        ("xmem_pager_init", &PAGER_INIT),
        ("xmem_pager_alloc_resource_map", &ALLOC_MAP),
        ("xmem_pager_free_resource_map", &FREE_MAP),
        ("xmem_pager_span_encode", &SPAN_ENCODE),
        ("gbuf_create_resource", &CREATE),
        ("tex_lock", &LOCK),
        ("gctx_set_root_srv", &GRAPHICS_ROOT_VIEW),
        ("cctx_set_root_srv", &COMPUTE_ROOT_VIEW),
        ("xmem_bvh_title_geometry_from_drawable_q", &BVH_GEOMETRY),
        ("gbuf_uav_alias_slot_create_q", &UAV_ALIAS),
        ("gbuf_vertex_copy_fill_q", &FILLS[0]),
        ("gbuf_vertex_copy_fill_from_editor_q", &FILLS[1]),
        ("gbuf_vertex_copy_fill_b_q", &FILLS[2]),
    ]
}

// ----- The full mode (build plan part A3, `VICTORY_TEXTURES`) -----

/// `xmem_readback_item_alloc_dest_q(item) -> size`: sizes a readback item and says where the processor reads its
/// texture, deciding between a copy and a read in place by the pager's windows; replaced in the full mode (the arena is
/// both windows, and the card's memory is apart from the processor's always). Six pushes.
pub const READBACK_DEST: Site = Site {
    at: 0x97_99E0,
    len: 8,
    hash: "76d1e71ce9e45dedfb57764dcc4c5b9456790bbe482252c548f46052dfdee99a",
    rip_relative: &[],
};

/// The title functions the readback's destination calls, by offset in the image: the format substitution, the blocks
/// of a dimension, the bits per element, the getter's make and set, whether a copy is wanted, `xmem_new16`, the size of
/// a plain texture.
pub const READBACK_CALLS: [usize; 8] =
    [0x248_4B20, 0x515_1F10, 0x4D9_F3C0, 0x97_9BC0, 0x19_C380, 0x4F6_68F0, 0x4F9_7130, 0x97_9820];

/// `g_mem_stream_category_budgets`: ten budgets of eight bytes, set with the pool's.
pub const CATEGORIES: usize = 0x98D_26E0;

/// The second site table: the full mode of the group, larp's whole `stream_pager` (the larp project's front end,
/// `apps/larp/src/hooks.rs`, GPL-3.0). `xmem_pager_init` is replaced, not detoured: the arena is published as both of
/// the pager's windows, and the title's pool of physical pages, its view and its copy queue are not made;
/// `xmem_pager_span_encode` is replaced (no address has a span of pool pages); the readback's destination is replaced
/// ([`READBACK_DEST`]); the rest is the group's own mode. The title's mip streaming maps pool pages into its windows,
/// so the full mode goes in one group with its replacement ([`full_group`]: these and `crate::textures::MIPS`).
pub fn full_sites() -> [(&'static str, &'static Site); 14] {
    [
        ("xmem_pager_init", &PAGER_INIT),
        ("xmem_pager_alloc_resource_map", &ALLOC_MAP),
        ("xmem_pager_free_resource_map", &FREE_MAP),
        ("xmem_pager_span_encode", &SPAN_ENCODE),
        ("xmem_readback_item_alloc_dest_q", &READBACK_DEST),
        ("gbuf_create_resource", &CREATE),
        ("tex_lock", &LOCK),
        ("gctx_set_root_srv", &GRAPHICS_ROOT_VIEW),
        ("cctx_set_root_srv", &COMPUTE_ROOT_VIEW),
        ("xmem_bvh_title_geometry_from_drawable_q", &BVH_GEOMETRY),
        ("gbuf_uav_alias_slot_create_q", &UAV_ALIAS),
        ("gbuf_vertex_copy_fill_q", &FILLS[0]),
        ("gbuf_vertex_copy_fill_from_editor_q", &FILLS[1]),
        ("gbuf_vertex_copy_fill_b_q", &FILLS[2]),
    ]
}

/// Every function site the full mode places in one group (the patches are [`LOADS`]): the group's full table and the
/// title's mip streaming's functions replaced (`crate::textures::MIPS`). Whole or not at all: a pager with no pool
/// under mip functions that map pool pages, or handles under title code that takes them for addresses, would fault.
pub fn full_group() -> Vec<(&'static str, &'static Site)> {
    full_sites().into_iter().chain(crate::textures::MIPS).collect()
}

/// Whether the group goes in its full mode: the textures part on (with the group itself) and the title's mip streaming
/// replaced by the layer's (`mips_replaced`), without which the title would map pool pages that are not there.
pub fn full_wanted_from(textures: bool, group: bool, mips_replaced: bool) -> bool {
    textures && group && mips_replaced
}

/// Whether the layer's replacement of the title's mip streaming is built (victory-hle `mips_front`, victory-gpu
/// `mips`): it is, so the full mode goes in with the textures part.
pub const MIPS_REPLACED: bool = true;

/// Whether the group goes in its full mode (the switches read once): `VICTORY_TEXTURES` with the group's own switch.
pub fn full_wanted() -> bool {
    full_wanted_from(crate::textures::wanted(), wanted(), MIPS_REPLACED)
}

/// Whether the group is to be placed, from the values of `VICTORY_PAGER`, `VICTORY_LARP` and `VICTORY_ARCH`
/// (`victory_core::arch::part`: the part's own `1` or `0`, then `VICTORY_LARP=1`, then `VICTORY_ARCH=new`).
/// Nothing else turns it on (`VICTORY_AB` cannot: the memory's layout is set from the first frame).
pub fn wanted_from(pager: Option<&str>, larp: Option<&str>, arch: victory_core::arch::Arch) -> bool {
    let trimmed = pager.map(str::trim).map(std::ffi::OsStr::new);
    victory_core::arch::part_from(trimmed, larp.map(str::trim) == Some("1"), arch, true)
}

/// How the group goes in ([`mode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Not placed: the title's own pager.
    Off,
    /// On only through `VICTORY_ARCH=new`, and the textures part off: not placed either (the title's own pager).
    OffWithoutTextures,
    /// On only through `VICTORY_ARCH=new`, with the textures part: its full mode, or nothing if that is refused.
    FullOnly,
    /// Named (`VICTORY_PAGER=1` or `VICTORY_LARP=1`): its full mode with the textures part, its own mode without it or
    /// if the full mode is refused.
    FullOrOwn,
}

/// How the group goes in, from its switches and whether the textures part is on (`textures`:
/// `crate::textures::part_from`, the pager aside).
///
/// The group's own mode (the title's pool, windows and mip streaming kept, its resource maps from the layer's arena)
/// is this program's: the larp project places its pager with its mip replacement always (its `apps/larp/src/run.rs`
/// installs `stream_pager`, then `mips`), so the full mode is the one it has run. Under `VICTORY_ARCH=new` alone the
/// group goes in only that way: with the textures part off (the `archnotextures` row), it stays out and the title's
/// pager and mip streaming are as before. (Session X, 2026-12-07: of the `VICTORY_ARCH=new` runs, only the one with
/// `VICTORY_TEXTURES=0`, the own mode, stopped on a check of the title's own, 25 s in.) The own mode stays for a
/// named `VICTORY_PAGER=1` or `VICTORY_LARP=1`, as it was.
pub fn mode_from(pager: Option<&str>, larp: Option<&str>, arch: victory_core::arch::Arch, textures: bool) -> Mode {
    if !wanted_from(pager, larp, arch) {
        return Mode::Off;
    }
    let named = pager.map(str::trim) == Some("1") || larp.map(str::trim) == Some("1");
    match (named, textures) {
        (true, _) => Mode::FullOrOwn,
        (false, true) => Mode::FullOnly,
        (false, false) => Mode::OffWithoutTextures,
    }
}

/// [`mode_from`] with the switches read once.
pub fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        mode_from(
            var("VICTORY_PAGER").as_deref(),
            var("VICTORY_LARP").as_deref(),
            victory_core::arch::arch(),
            crate::textures::part(),
        )
    })
}

/// Whether the group is to be placed (the switches read once; [`mode`]).
pub fn wanted() -> bool {
    matches!(mode(), Mode::FullOnly | Mode::FullOrOwn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detour::{patch_well_formed, replaceable, well_formed};

    #[test]
    fn the_group_goes_in_only_with_its_switch_or_every_part_and_never_by_the_ab() {
        use victory_core::arch::Arch;
        assert!(!wanted_from(None, None, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2", "10,VICTORY_PAGER"] {
            assert!(!wanted_from(Some(v), Some(v), Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), None, Arch::Old));
        assert!(wanted_from(Some(" 1 "), None, Arch::Old));
        assert!(wanted_from(None, Some("1"), Arch::Old), "VICTORY_LARP=1: every part");
        assert!(wanted_from(None, None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Some("1"), Arch::New), "its own 0 wins over both");
        // `wanted` reads no other variable: an A/B naming the switch is no
        // value of it (the test above passes it as one and is refused).
    }

    /// Under `VICTORY_ARCH=new` alone the group goes in only in its full mode, with the textures part (the larp
    /// project's only way); without the part it stays out. Named, it goes in as before (negative control: the same
    /// switches with `VICTORY_PAGER=1` or `VICTORY_LARP=1` keep the own mode). Its own `0`, or the switches unset,
    /// keep it out.
    #[test]
    fn under_the_arch_alone_the_group_goes_in_only_in_its_full_mode() {
        use victory_core::arch::Arch;
        assert_eq!(mode_from(None, None, Arch::New, true), Mode::FullOnly);
        assert_eq!(mode_from(None, None, Arch::New, false), Mode::OffWithoutTextures, "archnotextures");
        assert_eq!(mode_from(Some(""), Some("0"), Arch::New, false), Mode::OffWithoutTextures);
        assert_eq!(mode_from(Some("1"), None, Arch::New, false), Mode::FullOrOwn, "named: its own mode as before");
        assert_eq!(mode_from(Some(" 1 "), None, Arch::Old, false), Mode::FullOrOwn);
        assert_eq!(mode_from(None, Some("1"), Arch::New, false), Mode::FullOrOwn, "VICTORY_LARP=1: as before");
        assert_eq!(mode_from(Some("1"), None, Arch::New, true), Mode::FullOrOwn);
        assert_eq!(mode_from(Some("0"), Some("1"), Arch::New, true), Mode::Off, "its own 0");
        assert_eq!(mode_from(None, None, Arch::Old, true), Mode::Off, "off by default");
        // `wanted` is the two placed modes; the textures part rides on it as before.
        for (pager, larp, arch, textures) in [
            (None, None, Arch::New, true),
            (None, None, Arch::New, false),
            (Some("1"), None, Arch::Old, false),
            (Some("0"), None, Arch::New, true),
        ] {
            let placed = matches!(mode_from(pager, larp, arch, textures), Mode::FullOnly | Mode::FullOrOwn);
            assert_eq!(placed, wanted_from(pager, larp, arch) && (textures || pager == Some("1")), "{pager:?} {arch:?}");
        }
    }

    /// The detoured sites can be detoured, the replaced ones replaced, the
    /// patches placed: each as it is written, with a hash and no bytes.
    #[test]
    fn every_site_and_patch_is_well_formed() {
        for site in [&PAGER_INIT, &SPAN_ENCODE, &FILLS[0], &FILLS[1], &FILLS[2]] {
            assert_eq!(well_formed(site), Ok(()), "{site:?}");
        }
        for (name, site) in sites() {
            assert_eq!(replaceable(site), Ok(()), "{name}");
        }
        for patch in &LOADS {
            assert_eq!(patch_well_formed(patch), Ok(()), "{patch:?}");
        }
    }

    /// The full mode's table: every site can be replaced as written (the init and the span too, which the group's own
    /// mode detours), with a hash and no bytes; none meets another or a load; it holds the group's own sites at the
    /// same places, and the readback's destination besides.
    #[test]
    fn the_full_modes_site_table_is_well_formed() {
        for (name, site) in full_sites() {
            assert_eq!(replaceable(site), Ok(()), "{name}");
        }
        let mut spans: Vec<(usize, usize)> = full_sites().iter().map(|(_, s)| (s.at, s.len)).collect();
        spans.extend(LOADS.iter().map(|p| (p.at, p.len)));
        spans.sort_unstable();
        for pair in spans.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{:#x} meets {:#x}", pair[0].0, pair[1].0);
        }
        for (name, site) in sites() {
            assert!(full_sites().iter().any(|(n, s)| *n == name && *s == site), "{name}");
        }
        assert_eq!(full_sites().iter().filter(|(_, s)| !sites().iter().any(|(_, o)| o == s)).count(), 1);
        let mut calls = READBACK_CALLS.to_vec();
        calls.sort_unstable();
        calls.dedup();
        assert_eq!(calls.len(), READBACK_CALLS.len());
        assert!(full_sites().iter().all(|(_, s)| !READBACK_CALLS.contains(&s.at)), "no call is a site");
    }

    /// The full mode goes in whole or not at all: checked as a group before anything is written, it is refused if any
    /// one site's bytes differ (an image of zeros, every site's hash the zeros' but one).
    #[test]
    fn the_full_mode_refuses_to_place_if_any_site_differs() {
        use crate::detour::{Hook, check_all};
        let size = full_sites().iter().map(|(_, s)| s.at + s.len).max().unwrap();
        let image = vec![0u8; size];
        let zeros: Vec<Site> = full_sites()
            .iter()
            .map(|(_, s)| {
                let hash: &'static str = Box::leak(blake3::hash(&vec![0u8; s.len]).to_hex().to_string().into_boxed_str());
                Site { hash, ..**s }
            })
            .collect();
        let named = |sites: &[Site]| -> Vec<(&'static str, Site)> {
            full_sites().iter().zip(sites).map(|((name, _), s)| (*name, *s)).collect()
        };
        let all = named(&zeros);
        let group: Vec<(&str, Hook)> = all.iter().map(|(n, s)| (*n, Hook::Replace { site: s, handler: 1 })).collect();
        // SAFETY: `size` bytes of ours.
        assert!(unsafe { check_all(image.as_ptr() as usize, size, &group) }.is_ok(), "every site as expected");
        for (i, (name, _)) in full_sites().iter().enumerate() {
            let mut one = zeros.clone();
            one[i].hash = full_sites()[i].1.hash;
            let all = named(&one);
            let group: Vec<(&str, Hook)> = all.iter().map(|(n, s)| (*n, Hook::Replace { site: s, handler: 1 })).collect();
            // SAFETY: as above.
            let refused = unsafe { check_all(image.as_ptr() as usize, size, &group) }.expect_err("one site differs");
            assert_eq!(refused.name, *name, "named");
        }
    }

    /// The full mode is wanted only with the textures part, the group itself, and the mip replacement, which is built
    /// (negative controls: the part off, or the group off, gives the group's own mode or nothing, as before).
    #[test]
    fn the_full_mode_goes_in_only_with_the_part_the_group_and_the_mip_replacement() {
        assert!(full_wanted_from(true, true, true));
        assert!(!full_wanted_from(true, true, false), "the title's mip streaming would map pool pages not made");
        assert!(!full_wanted_from(true, false, true), "the group off");
        assert!(!full_wanted_from(false, true, true), "the part off: the group's own mode");
        assert!(full_wanted_from(true, true, MIPS_REPLACED), "built");
    }

    /// The full mode's group whole: the full table and the mip functions, none meeting another or a load, every site
    /// replaceable, and refused as a whole if any one site's bytes differ (an image of zeros, every site's hash the
    /// zeros' but one): the pager's table and the mip replacement go in together or not at all.
    #[test]
    fn the_full_group_with_the_mip_functions_refuses_to_place_if_any_site_differs() {
        use crate::detour::{Hook, check_all};
        let group = full_group();
        assert_eq!(group.len(), 14 + crate::textures::MIPS.len());
        let mut spans: Vec<(usize, usize)> = group.iter().map(|(_, s)| (s.at, s.len)).collect();
        spans.extend(LOADS.iter().map(|p| (p.at, p.len)));
        spans.sort_unstable();
        for pair in spans.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{:#x} meets {:#x}", pair[0].0, pair[1].0);
        }
        let size = group.iter().map(|(_, s)| s.at + s.len).max().unwrap();
        let image = vec![0u8; size];
        let zeros: Vec<Site> = group
            .iter()
            .map(|(_, s)| {
                let hash: &'static str = Box::leak(blake3::hash(&vec![0u8; s.len]).to_hex().to_string().into_boxed_str());
                Site { hash, ..**s }
            })
            .collect();
        let hooks = |sites: &[Site]| -> Vec<(&'static str, Site)> { group.iter().zip(sites).map(|((n, _), s)| (*n, *s)).collect() };
        let all = hooks(&zeros);
        let placed: Vec<(&str, Hook)> = all.iter().map(|(n, s)| (*n, Hook::Replace { site: s, handler: 1 })).collect();
        // SAFETY: `size` bytes of ours.
        assert!(unsafe { check_all(image.as_ptr() as usize, size, &placed) }.is_ok(), "every site as expected");
        for (i, (name, site)) in group.iter().enumerate() {
            let mut one = zeros.clone();
            one[i].hash = site.hash;
            let all = hooks(&one);
            let placed: Vec<(&str, Hook)> = all.iter().map(|(n, s)| (*n, Hook::Replace { site: s, handler: 1 })).collect();
            // SAFETY: as above.
            let refused = unsafe { check_all(image.as_ptr() as usize, size, &placed) }.expect_err("one site differs");
            assert_eq!(refused.name, *name, "named");
        }
    }

    /// No two hooks write the same bytes: the group is checked as a whole
    /// before anything is written (`crate::detour::check_all` refuses an
    /// overlap), and this table must never be refused for that.
    #[test]
    fn no_two_hooks_of_the_group_meet() {
        let mut spans: Vec<(usize, usize)> = sites().iter().map(|(_, s)| (s.at, s.len)).collect();
        spans.extend(LOADS.iter().map(|p| (p.at, p.len)));
        spans.sort_unstable();
        assert_eq!(spans.len(), 26);
        for pair in spans.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{:#x} meets {:#x}", pair[0].0, pair[1].0);
        }
    }

    /// Each load is rewritten to the same instruction with the displacement
    /// 0x38 for 0x18, its last byte: the new bytes differ from the title's
    /// in that byte alone, so their hash is not the site's (negative
    /// control: a patch that wrote the title's own bytes would hash the
    /// same).
    #[test]
    fn each_load_becomes_the_same_load_of_the_gpu_address() {
        for patch in &LOADS {
            let mut old = patch.new.to_vec();
            assert_eq!(old.last(), Some(&0x38), "{patch:?}");
            *old.last_mut().unwrap() = 0x18;
            assert_eq!(blake3::hash(&old).to_hex().as_str(), patch.hash, "the title's bytes are the new ones with 0x18");
            assert_ne!(blake3::hash(patch.new).to_hex().as_str(), patch.hash);
            assert_eq!(patch.new[1], 0x8B, "a load");
        }
    }

    /// The root view setters are the ones `crate::root_sizes` would detour,
    /// so the two can be told apart at install (never both).
    #[test]
    fn the_root_view_setters_are_the_root_sizes_sites() {
        assert_eq!(GRAPHICS_ROOT_VIEW, crate::root_sizes::GRAPHICS.site);
        assert_eq!(COMPUTE_ROOT_VIEW, crate::root_sizes::COMPUTE.site);
        assert_eq!(PIECES.graphics_address_at, 0xDA40);
        assert_eq!(PIECES.compute_size_at, 0xDAE0);
    }

    /// The windows' globals are three qwords side by side (A, size, B), and
    /// no two of the numbers the handlers read name the same global.
    #[test]
    fn the_numbers_are_apart() {
        assert_eq!((PAGER.window_size, PAGER.window_b), (PAGER.window_a + 8, PAGER.window_a + 16));
        let mut globals = vec![
            PAGER.lock,
            PAGER.used,
            PAGER.budget,
            PAGER.starved,
            PAGER.peak,
            PAGER.prereserved,
            PAGER.prereserved_size,
            PAGER.window_a,
            PAGER.window_size,
            PAGER.window_b,
            PIECES.device,
            PIECES.device_main,
            PIECES.resource_iid,
            PIECES.buffer_desc,
            PIECES.placed_vtable,
            PIECES.vertex_vtable,
        ];
        let n = globals.len();
        globals.sort_unstable();
        globals.dedup();
        assert_eq!(globals.len(), n);
        let c = PIECES.calls;
        let mut calls = vec![
            PAGER.lock_fn,
            PAGER.unlock_fn,
            c.alloc_gpu_memory,
            c.free_gpu_memory,
            c.wants_d3d_resource,
            c.check_hresult,
            c.view_pool_alloc,
            c.transient_page_release,
            c.plane_layout,
            c.bits_per_element,
            c.new_rw,
            c.alias_make_views,
            c.alias_views_release,
            c.buffer_release,
        ];
        let n = calls.len();
        calls.sort_unstable();
        calls.dedup();
        assert_eq!(calls.len(), n);
        // No function the handlers call is one the group hooks.
        for (name, site) in sites() {
            assert!(!calls.contains(&site.at), "{name}");
        }
    }
}
