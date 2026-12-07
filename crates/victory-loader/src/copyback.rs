//! The copy-back hook group for this build, offset, length and BLAKE3 (build plan part A4, `VICTORY_COPYBACK`): larp's
//! `CopyBack` set with its `CopyBackCalls` and `CopyBackGlobals`, from the larp project's table of this build
//! (`crates/larp-game/src/hooks.rs`, GPL-3.0, as this program is); the hashes are of the bytes that table names.
//!
//! The part has two halves:
//! - **Readback objects** (victory-gpu `copyback`): the buffers of the title's readback rings, the card's from their
//!   creation and copied back at the title's read lock. They need no hook of their own: their creation, lock, lock's
//!   close and release are the finals group's functions (`crate::finals`), and the copy-back hears of them through
//!   that group's handlers (victory-gpu `wcheap`). So with the part on, that group is placed for it when no part of
//!   its own wants it ([`needs_finals`]).
//! - **Textures the card writes and the processor reads** (the ocean's region maps, the water sets' targets and query
//!   items, the readback items over such textures): the functions below, replaced whole so that the title's readers
//!   read a readback buffer of the layer's where they took the texture's memory, the query step's one call aimed at
//!   the layer, and the water's three samplers detoured as the read points where a buffer is brought up to date
//!   (victory-hle `copyback_front`). Placed whole or not at all ([`texture_half`]), with the part on.

use crate::detour::Site;

/// `push rsi; push rdi; push rbx; sub rsp, 20h`.
const THREE_PUSHES_FRAME_20: &str = "b5f350944d522a7931d90ccf29586793029e98b63a69dbac975909953924a23d";
/// `push rsi; push rdi; push rbx; sub rsp, 30h`.
const THREE_PUSHES_FRAME_30: &str = "f48b142acdb1234e1c550077a016e853968d4467db77e305b1d67f9d336d5ef3";

/// `tex_rtgt_cpu_view_init_q(view, rtgt, _)`: a region map's view for the processor.
pub const VIEW_INIT: Site = Site { at: 0x1FE_2E30, len: 7, hash: THREE_PUSHES_FRAME_20, rip_relative: &[] };
/// `tex_water_query_cpu_views_setup_q(query, slots, f, f, f) -> byte`: six pushes.
pub const VIEWS_SETUP: Site = Site {
    at: 0x4F4_1850,
    len: 8,
    hash: "76d1e71ce9e45dedfb57764dcc4c5b9456790bbe482252c548f46052dfdee99a",
    rip_relative: &[],
};
/// `tex_water_uav_target_create_cpu_view_q(object, format, width, height, cpu)`: a water set's target with its
/// processor pointer (+0x10). Two pushes and the frame.
pub const TARGET_CREATE: Site = Site {
    at: 0x291_3410,
    len: 6,
    hash: "4fce39fc613bb9398a0ea8a646e1189f0e86ef578b3745fd216f42910f842820",
    rip_relative: &[],
};
/// `tex_water_targets_a_clear_cpu_q()`: set A's ten targets zeroed through their pointers. The frame and a
/// RIP-relative load (replaced, never run: its displacement needs no fixing).
pub const TARGETS_A_CLEAR: Site = Site {
    at: 0x5EB_EA10,
    len: 11,
    hash: "844b0371213c5efac038708bdf19e1b64a74d99f855d11cad3cc81fa7b47fe0b",
    rip_relative: &[],
};
/// `gctx_copy_from_texture_memory_q(context, item)`: a readback item's copy into its destination (+0x50).
pub const COPY_FROM_TEXTURE: Site = Site { at: 0x97_9650, len: 7, hash: THREE_PUSHES_FRAME_30, rip_relative: &[] };
/// `tex_readback_item_free_copy_dest_q(item)`: frees +0x50. A push and the frame.
pub const FREE_COPY_DEST: Site = Site {
    at: 0x1F7_9130,
    len: 5,
    hash: "688a4227070969424c75f0a25532a498f39eb0365a47f67325c97781706004ad",
    rip_relative: &[],
};
/// `tex_water_query_item_create(item, layout)`: one of the 32 water query items, with its target.
pub const QUERY_ITEM_CREATE: Site = Site { at: 0x292_60E0, len: 7, hash: THREE_PUSHES_FRAME_30, rip_relative: &[] };
/// The call of `tex_cpu_address_of_q(memory, resource)` in `tex_water_query_readback_step_q` (state 3): a query
/// target's address, read right after; larp aims the call elsewhere (five bytes, a relative call).
pub const QUERY_READ: Site = Site {
    at: 0x149_1356,
    len: 5,
    hash: "096075eae656f84df1c2839480fd348a08d7e761aec8036eb0d99c5381a4b243",
    rip_relative: &[],
};
/// The read points larp's check judges (diagnostics): `tex_water_region_map_sample_q(query, out, xy)` (four pushes),
/// `tex_water_set_b_sample_cpu(kind, cells, count, out)` (five pushes), `tex_water_query_sample_set_a_q(entry, xy,
/// out, out)` (three pushes).
pub const REGION_SAMPLE: Site = Site {
    at: 0x51D_CFF0,
    len: 8,
    hash: "e1eb1ca684404cc7b0f3385d7725c2675f6f0af8917f757a7fdd72b02d6777b5",
    rip_relative: &[],
};
pub const SET_B_SAMPLE: Site = Site {
    at: 0x4_7640,
    len: 6,
    hash: "d2da0c519aa527d9254247729a06ac4817f6499cc87858eb0f6e104823a78b68",
    rip_relative: &[],
};
pub const SET_A_SAMPLE: Site = Site {
    at: 0x124_E100,
    len: 6,
    hash: "3d55bbeaa91b99fa1f77dc3760e16341f2c05e8b8fa53ad4b9eae157f11b439a",
    rip_relative: &[],
};

/// The title functions the replacements call, by offset in the image (larp's `CopyBackCalls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calls {
    /// `d3dx_format_bits_per_element_q(format) -> bits`.
    pub bits_per_element: usize,
    /// The current thread's id, which the title keeps in its TLS block.
    pub thread_id: usize,
    /// `tex_water_uav_target_create_q` and its square form.
    pub uav_target_create: usize,
    pub uav_target_create_square: usize,
    /// One of a query item's two plain processor buffers.
    pub query_item_buffer: usize,
    /// The three sampler view fills the query setup calls first.
    pub fills: [usize; 3],
    /// `tex_get_gpu_address(texture) -> address`.
    pub gpu_address: usize,
    /// `gctx_cmdlist_begin(context + begin)`.
    pub cmdlist_begin: usize,
    /// The title's free of any allocator's memory.
    pub free: usize,
}

pub const CALLS: Calls = Calls {
    bits_per_element: 0x4D9_F3C0,
    thread_id: 0x63F0,
    uav_target_create: 0x291_34E0,
    uav_target_create_square: 0x291_34B0,
    query_item_buffer: 0x1FB_66C0,
    fills: [0xB_4760, 0xB_46E0, 0xB_4670],
    gpu_address: 0x4EC_C8F0,
    cmdlist_begin: 0x18_8430,
    free: 0x4D9_C130,
};

/// The title's globals and the offsets the replacements read (larp's `CopyBackGlobals`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Globals {
    /// The region views' layout object.
    pub region_map_layout: usize,
    /// The three sampler views the query setup needs filled.
    pub views: [usize; 3],
    /// What the setup puts at query+0xD0, and the float it puts at query+0xD8.
    pub query_sampler: usize,
    pub query_scale: usize,
    /// In the graphics context: its command list and what `gctx_cmdlist_begin` takes.
    pub context_list: usize,
    pub context_begin: usize,
    /// In the calling thread's TLS block 0: the thread id cached and its flag.
    pub tls_thread_id: usize,
    pub tls_thread_id_set: usize,
}

pub const GLOBALS: Globals = Globals {
    region_map_layout: 0x7EC_8940,
    views: [0x7ED_03D0, 0x7EC_8950, 0x7ED_0410],
    query_sampler: 0x7EC_8678,
    query_scale: 0xA91_D740,
    context_list: 0x1_27C8,
    context_begin: 0x1_2780,
    tls_thread_id: 0x1438,
    tls_thread_id_set: 0x1440,
};

/// The water's set B as its sampler reads it (larp's `WaterSetB`): the slot global (the slot written last; the sampler
/// reads `(slot + 1) % 3`), per kind the first record's global, the stride between slots and the records a slot has,
/// a record's bytes, the offsets of the processor pointers in a record and of its written flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetB {
    pub slot: usize,
    pub kinds: [(usize, usize, usize); 3],
    pub record: usize,
    pub pointers: [usize; 2],
    pub written: usize,
}

pub const SET_B: SetB = SetB {
    slot: 0x7B9_9A38,
    kinds: [(0x7B9_96B0, 0x40, 1), (0x7B9_9770, 0x78, 2), (0x7B9_98D8, 0x40, 1)],
    record: 0x38,
    pointers: [0x10, 0x28],
    written: 0x30,
};

/// The offsets of the set A targets' processor pointers in a query entry (larp's `set_a_pointers`).
pub const SET_A_POINTERS: [usize; 6] = [0x20, 0x38, 0x60, 0x78, 0xA0, 0xB8];

/// The texture half's group as the front end places it, by name: the seven functions replaced, the query step's call
/// aimed elsewhere, the three samplers detoured.
pub fn texture_half() -> [(&'static str, &'static Site); 11] {
    [
        ("tex_water_query_item_create", &QUERY_ITEM_CREATE),
        ("tex_rtgt_cpu_view_init_q", &VIEW_INIT),
        ("tex_water_query_cpu_views_setup_q", &VIEWS_SETUP),
        ("tex_water_uav_target_create_cpu_view_q", &TARGET_CREATE),
        ("tex_water_targets_a_clear_cpu_q", &TARGETS_A_CLEAR),
        ("gctx_copy_from_texture_memory_q", &COPY_FROM_TEXTURE),
        ("tex_readback_item_free_copy_dest_q", &FREE_COPY_DEST),
        ("the query step's call of tex_cpu_address_of_q", &QUERY_READ),
        ("tex_water_region_map_sample_q", &REGION_SAMPLE),
        ("tex_water_set_b_sample_cpu", &SET_B_SAMPLE),
        ("tex_water_query_sample_set_a_q", &SET_A_SAMPLE),
    ]
}

/// The group's sites, by name, for the test that no two groups placed together write the same bytes
/// (`finals::tests::no_two_groups_placed_together_write_the_same_bytes`).
pub fn sites() -> &'static [(&'static str, Site)] {
    &[
        ("tex_rtgt_cpu_view_init_q", VIEW_INIT),
        ("tex_water_query_cpu_views_setup_q", VIEWS_SETUP),
        ("tex_water_uav_target_create_cpu_view_q", TARGET_CREATE),
        ("tex_water_targets_a_clear_cpu_q", TARGETS_A_CLEAR),
        ("gctx_copy_from_texture_memory_q", COPY_FROM_TEXTURE),
        ("tex_readback_item_free_copy_dest_q", FREE_COPY_DEST),
        ("tex_water_query_item_create", QUERY_ITEM_CREATE),
        ("the query step's call of tex_cpu_address_of_q", QUERY_READ),
        ("tex_water_region_map_sample_q", REGION_SAMPLE),
        ("tex_water_set_b_sample_cpu", SET_B_SAMPLE),
        ("tex_water_query_sample_set_a_q", SET_A_SAMPLE),
    ]
}

/// Whether the part is on, from the values of `VICTORY_COPYBACK` and `VICTORY_ARCH` (`victory_core::arch::part`: its
/// own `1` or `0`, then `VICTORY_ARCH=new`; not a larp part, so `VICTORY_LARP` does not turn it on). Read once; the
/// A/B cannot turn it (an object is the card's from its creation).
pub fn wanted_from(copyback: Option<&str>, arch: victory_core::arch::Arch) -> bool {
    let trimmed = copyback.map(str::trim).map(std::ffi::OsStr::new);
    victory_core::arch::part_from(trimmed, false, arch, false)
}

/// Whether the part is on (the switches read once).
pub fn wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| wanted_from(std::env::var("VICTORY_COPYBACK").ok().as_deref(), victory_core::arch::arch()))
}

/// Whether the finals group is placed for the copy-back's readback objects: the part on and that group not wanted by
/// its own parts (`finals_wanted`); it then tells only what the copy-back needs.
pub fn needs_finals(copyback: bool, finals_wanted: bool) -> bool {
    copyback && !finals_wanted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detour::{hash_ok, replaceable};

    #[test]
    fn the_part_is_on_with_its_switch_or_new_only() {
        use victory_core::arch::Arch;
        assert!(!wanted_from(None, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2"] {
            assert!(!wanted_from(Some(v), Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), Arch::Old));
        assert!(wanted_from(Some(" 1 "), Arch::Old));
        assert!(wanted_from(None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Arch::New), "its own 0 wins");
    }

    /// The readback objects hear the finals group's events: that group is placed for them when nothing else wants
    /// it, and not twice (negative control: the part off asks for nothing).
    #[test]
    fn the_finals_group_is_placed_for_the_copy_back_when_nothing_else_wants_it() {
        assert!(needs_finals(true, false));
        assert!(!needs_finals(true, true), "placed already, for its own parts");
        assert!(!needs_finals(false, false));
        assert!(!needs_finals(false, true));
    }

    /// The group the front end places is every site of the table, once; the samplers can be detoured and the query
    /// step's site is a call (five bytes).
    #[test]
    fn the_texture_half_is_the_table_and_its_detours_and_call_are_well_formed() {
        use crate::detour::{call_well_formed, well_formed};
        let half: Vec<(&str, Site)> = texture_half().iter().map(|(n, s)| (*n, **s)).collect();
        assert_eq!(half.len(), sites().len());
        for (name, site) in sites() {
            assert!(half.contains(&(*name, *site)), "{name}");
        }
        for site in [&REGION_SAMPLE, &SET_B_SAMPLE, &SET_A_SAMPLE] {
            assert_eq!(well_formed(site), Ok(()), "{site:?}");
        }
        assert_eq!(call_well_formed(&QUERY_READ), Ok(()));
        let b = SET_B;
        for (_, stride, records) in b.kinds {
            assert!(records * b.record <= stride, "a slot's records lie in its stride");
        }
        assert!(b.pointers.iter().all(|&p| p + 8 <= b.record) && b.written + 4 <= b.record);
        assert!(SET_A_POINTERS.windows(2).all(|w| w[0] + 8 <= w[1]));
    }

    /// Every site can be replaced as written, holds a hash only (no title byte), and lies apart from the others.
    #[test]
    fn the_sites_are_well_formed_and_apart() {
        let sites = sites();
        assert_eq!(sites.len(), 11);
        for (name, site) in sites {
            assert_eq!(replaceable(site), Ok(()), "{name}");
            assert!(hash_ok(site.hash), "{name}");
        }
        let mut spans: Vec<(usize, usize)> = sites.iter().map(|(_, s)| (s.at, s.at + s.len)).collect();
        spans.sort_unstable();
        for pair in spans.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "{:#x} meets {:#x}", pair[0].0, pair[1].0);
        }
    }

    /// No function the replacements call is one the group writes, and no two numbers name the same global.
    #[test]
    fn the_numbers_are_apart() {
        let c = CALLS;
        let mut calls = vec![
            c.bits_per_element,
            c.thread_id,
            c.uav_target_create,
            c.uav_target_create_square,
            c.query_item_buffer,
            c.gpu_address,
            c.cmdlist_begin,
            c.free,
        ];
        calls.extend(c.fills);
        let n = calls.len();
        calls.sort_unstable();
        calls.dedup();
        assert_eq!(calls.len(), n);
        for (name, site) in sites() {
            assert!(!calls.contains(&site.at), "{name}");
        }
        let g = GLOBALS;
        let mut globals = vec![g.region_map_layout, g.query_sampler, g.query_scale];
        globals.extend(g.views);
        let n = globals.len();
        globals.sort_unstable();
        globals.dedup();
        assert_eq!(globals.len(), n);
    }
}
