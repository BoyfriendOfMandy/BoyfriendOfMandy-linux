//! The texture and mip hook groups for this build, offset, length and BLAKE3 (build plan part A3, `VICTORY_TEXTURES`):
//! from the larp project's table of this build (`crates/larp-game/src/hooks.rs`, `StreamedChunks`, `VideoPlanes`,
//! `MipCounts`, `Capacities`, `view_pool_free`, `stream_band`; GPL-3.0, as this program is); the hashes are of the
//! bytes that table names. What the handlers do is said where they are (victory-hle `mips_front`).
//!
//! Each group goes in whole or not at all, after the pager's group, which the part needs (`crate::pager`):
//! - [`STREAMED`]: the place of a streamed resource's chunks and their two releases (victory-gpu `streamed`);
//! - [`VIEW_POOL_FREE`]: the title's frees of its view slots, held back until no list in flight names them
//!   (victory-gpu `slotfree`);
//! - [`STREAM_BAND`]: the title's band choice of streamed textures, with the texture detail asked for
//!   (victory-gpu `cardmem`);
//! - [`VIDEO_PLANES`]: the video player's write-back of a decoded frame's planes, an event of their textures
//!   (victory-gpu `texevents`);
//! - [`MIP_COUNTS`]: the mip streaming's decisions, which larp counts per mip slot of its registry; and
//!   [`CAPACITIES`]: the write-combined heap committed as it is used and the alias pool enlarged. Both go with larp's
//!   mip handles and its regions, not ported: their tables are here for the test that no two groups write the same
//!   bytes, and they are not placed ([`built`]).
//!
//! larp's diagnostics groups of the same part (`texlevels`, `writers`, `hostmem`) are stubbed: [`DIAGNOSTICS`] names
//! them, and they have no site.

use crate::detour::Site;

/// `push rsi; push rdi; push rbx; sub rsp, 20h`.
const THREE_PUSHES_FRAME_20: &str = "b5f350944d522a7931d90ccf29586793029e98b63a69dbac975909953924a23d";
/// Three pushes (r15, r14, r13).
const THREE_PUSHES: &str = "3d55bbeaa91b99fa1f77dc3760e16341f2c05e8b8fa53ad4b9eae157f11b439a";
/// `push rsi; sub rsp, 20h`.
const PUSH_FRAME_20: &str = "688a4227070969424c75f0a25532a498f39eb0365a47f67325c97781706004ad";

/// `xmem_pager_writeback_ranges_if_unaliased_q(map)`, replaced: every store's place function ends with it on the
/// resource's map; the title's walk of the map's physical chunks (it writes their cache lines back on the console only
/// when the pager's windows are one). The RIP-relative load of window A's base (a replacement does not run it).
pub const PLACE: Site = Site {
    at: 0x50F_75C0,
    len: 7,
    hash: "817b32907a88e849dbab4c58e741f79796d957d7060f8575d79ebbeef69dbdaf",
    rip_relative: &[3],
};
/// `xmem_stream_free_single_chunk_q(address, size, is_physical)`, detoured: one chunk's range back to the pager. The
/// frame's allocation.
pub const RELEASE: Site = Site {
    at: 0x4F8_EB60,
    len: 7,
    hash: "41098bf21fc1286a8eba6ffe0de39236e2a0359c2b3f5b3df87d18865244886b",
    rip_relative: &[],
};
/// `xmem_resource_map_release_q(manager, map)`, detoured: a resource's chunks back, the tiny ones and a map with a page
/// count other than through [`RELEASE`]. Five pushes.
pub const RELEASE_MAP: Site = Site {
    at: 0x4F8_EA40,
    len: 7,
    hash: "784017362c961645f282c159e5ca7b2656bce3f857e793ed22d4cb0186bc87b9",
    rip_relative: &[],
};
/// The streamed chunks' group.
pub const STREAMED: [(&str, &Site); 3] = [
    ("xmem_pager_writeback_ranges_if_unaliased_q", &PLACE),
    ("xmem_stream_free_single_chunk_q", &RELEASE),
    ("xmem_resource_map_release_q", &RELEASE_MAP),
];

/// `desc_view_pool_free(slot)`, detoured: a slot of the view heap's pool of single views back, by storing the free
/// list's link into the first dword of the slot's 32-byte record. `mov rax, rcx` and a RIP-relative `sub rax, [the
/// pool's base]` (its displacement fixed in the detour's copy).
pub const VIEW_POOL_FREE_SITE: Site = Site {
    at: 0x4FB_0580,
    len: 10,
    hash: "fab552427460941222d42e6d42c397c490927be293f2d671874868678520b9f3",
    rip_relative: &[6],
};
pub const VIEW_POOL_FREE: [(&str, &Site); 1] = [("desc_view_pool_free", &VIEW_POOL_FREE_SITE)];

/// `tex_stream_band_from_thresholds(d2, thresholds, n, scale) -> band`, replaced: a leaf, and the one place every
/// streamed texture's band is chosen. `test r8d, r8d; jz short` (compared only: replaced, not run).
pub const STREAM_BAND_SITE: Site = Site {
    at: 0x4F5_0520,
    len: 5,
    hash: "7776916815e23b5f2f60a9aeb214342269bd203e3fcd64a5b1a7c6e3a4f7a7f0",
    rip_relative: &[],
};
pub const STREAM_BAND: [(&str, &Site); 1] = [("tex_stream_band_from_thresholds", &STREAM_BAND_SITE)];

/// `tex_bink_writeback_frame_planes(player)`, detoured: called at the end of the decode of a frame after the decode was
/// waited for; it covers every present plane of the set just decoded, and does nothing unless the player has plane
/// textures of its own and plays.
pub const WRITEBACK: Site = Site { at: 0x532_F140, len: 7, hash: THREE_PUSHES_FRAME_20, rip_relative: &[] };
pub const VIDEO_PLANES: [(&str, &Site); 1] = [("tex_bink_writeback_frame_planes", &WRITEBACK)];

/// Offsets in the video player (larp's `VideoPlanes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    /// A byte that is 0 when the player has plane textures of its own.
    pub no_textures_at: usize,
    /// The state byte, and its value while playing (the only state frames are decoded in).
    pub state_at: usize,
    pub playing: u8,
    /// The set just decoded (a dword).
    pub set_at: usize,
    /// Plane `p` of set `i` at `sets_at + set_stride * i + plane_stride * p`: its pointer at +0 and, present when not
    /// 0, its `Allocate` dword at +8.
    pub sets_at: usize,
    pub set_stride: usize,
    pub plane_stride: usize,
    /// Sets and planes a player has at most.
    pub sets: u32,
    pub planes: u32,
}

pub const PLAYER: Player = Player {
    no_textures_at: 408,
    state_at: 452,
    playing: 9,
    set_at: 108,
    sets_at: 112,
    set_stride: 80,
    plane_stride: 16,
    sets: 3,
    planes: 5,
};

/// The mip streaming's decisions larp counts per mip slot of its registry: `tex_mip_job_add_entry_q`,
/// `tex_mip_request_eligible_q`, `tex_stream_budget_lower_caps`, `tex_stream_records_expire_q`,
/// `tex_stream_handle_release`, `tex_stream_record_init_q`, `tex_stream_owner_set_band`.
pub const MIP_COUNTS: [(&str, Site); 7] = [
    ("tex_mip_job_add_entry_q", Site { at: 0xF_CFB0, len: 6, hash: THREE_PUSHES, rip_relative: &[] }),
    (
        "tex_mip_request_eligible_q",
        Site { at: 0xF_CF00, len: 8, hash: "152e4846921bc923a65ec17b1c604ea883caafaae8dcbc046f0e89ce09a027b1", rip_relative: &[] },
    ),
    ("tex_stream_budget_lower_caps", Site { at: 0x3E4_5000, len: 6, hash: THREE_PUSHES, rip_relative: &[] }),
    ("tex_stream_records_expire_q", Site { at: 0x4E4_63F0, len: 6, hash: THREE_PUSHES, rip_relative: &[] }),
    ("tex_stream_handle_release", Site { at: 0x4E3_AF50, len: 5, hash: PUSH_FRAME_20, rip_relative: &[] }),
    (
        "tex_stream_record_init_q",
        Site { at: 0x51A_C1F0, len: 5, hash: "bdcdfc16a76204a31cb3d1ea7cad53c488df1b6358b2a7942a5b55172120e953", rip_relative: &[] },
    ),
    (
        "tex_stream_owner_set_band",
        Site { at: 0x4DA_C230, len: 6, hash: "cb9ca5f504cb89165038de523088449cb4a5b7db582be8ab8ce6118fb4c9ab92", rip_relative: &[] },
    ),
];

/// The globals the mip streaming's decisions read (larp's `MipCounts`): the slots, the classes, the job limits, the
/// starved flag, the pressure and its reserve, the pool's used count and budget, the frame step, the streaming tick's
/// view, its scales, the samplers' mip bias, the motion state.
pub const MIP_GLOBALS: [usize; 13] = [
    0x9C3_E108, 0x9C3_E1D0, 0x9C3_E1C0, 0x98D_26D0, 0x98C_C2A6, 0x98C_C298, 0x98D_26D8, 0x9C3_E060, 0xAB5_D020,
    0x712_8818, 0x712_8834, 0x75B_3120, 0x98D_7800,
];

/// The title's two stores of render-target memory sized for the console it sees (larp's `Capacities`): the
/// write-combined heap's allocation and free (four pushes and the frame; three pushes and the frame), its size in the
/// two rows of the title's size table (eight bytes each), the alias pool's page count in two instructions (`mov reg,
/// imm32`), and the four instructions that address the pool's page table (`lea reg, [rip + disp32]`).
pub const CAPACITIES: [(&str, Site); 10] = [
    (
        "xmem_extheap_alloc_vfn",
        Site { at: 0x221_A620, len: 9, hash: "41a222f6d70abc6d821d4c52a6e180d8614c49d58d480612e20e625edfab102e", rip_relative: &[] },
    ),
    ("xmem_extheap_free_vfn", Site { at: 0x53E_A000, len: 7, hash: THREE_PUSHES_FRAME_20, rip_relative: &[] }),
    (
        "the write-combined heap's size, one console",
        Site { at: 0x618_6268, len: 8, hash: "cd6c6ca0fbe9e7f88fd2a5d5f2131ba0cfb0b8349ab9d45fc6d40b207338c8c0", rip_relative: &[] },
    ),
    (
        "the write-combined heap's size, the other",
        Site { at: 0x618_62B8, len: 8, hash: "6354dd293bd36e35215b9ff8c4ad61f0d37d0254e9185419c4e9ee8458a3d6ae", rip_relative: &[] },
    ),
    (
        "the alias pool's pages, one console",
        Site { at: 0x1D4_88AC, len: 5, hash: "5c0e42b2b8384115308796b9a5ea188317ef4e2b85e5c1d97ed1b49b2d12beca", rip_relative: &[] },
    ),
    (
        "the alias pool's pages, the other",
        Site { at: 0x1D4_88B1, len: 5, hash: "8f36c9bf87669dca017b5548f2efaab7bd12d0cd6e2d63f9bc76cbd922889c5c", rip_relative: &[] },
    ),
    (
        "the alias pool's page table, first use",
        Site { at: 0x247_3FA1, len: 7, hash: "b7518a48bc0007deaa9966263959502315c9561f0fbc5ef8bb2623f6f104ab2a", rip_relative: &[] },
    ),
    (
        "the alias pool's page table, second use",
        Site { at: 0x247_4079, len: 7, hash: "16882fd85dc4b9c44488bb550045230deb00eadcb0221819e2a1b67b845321bb", rip_relative: &[] },
    ),
    (
        "the alias pool's page table, third use",
        Site { at: 0x247_40EC, len: 7, hash: "4a927d3bf20744b6f3eb7094de6a6ac4fb05b379da6857c8e201b614de915c4a", rip_relative: &[] },
    ),
    (
        "the alias pool's page table, fourth use",
        Site { at: 0x5EB_278D, len: 7, hash: "91f9b4974217482cdbfa4505b428080afa2e8b1fb49d5e8b22983da0ef30bdf8", rip_relative: &[] },
    ),
];

/// larp's diagnostics groups of the part, stubbed: no site.
pub const DIAGNOSTICS: [&str; 3] = ["texlevels", "writers", "hostmem"];

/// The groups whose handlers are built, which the launcher places (each whole or not at all), by name.
pub fn built() -> [(&'static str, &'static [(&'static str, &'static Site)]); 4] {
    [("streamed", &STREAMED), ("view_pool_free", &VIEW_POOL_FREE), ("stream_band", &STREAM_BAND), ("video_planes", &VIDEO_PLANES)]
}

/// Every group's sites, by name, for the test that no two groups placed together write the same bytes
/// (`finals::tests::no_two_groups_placed_together_write_the_same_bytes`).
pub fn sites() -> &'static [(&'static str, Site)] {
    static ALL: std::sync::OnceLock<Vec<(&'static str, Site)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<(&'static str, Site)> =
            built().iter().flat_map(|(_, group)| group.iter().map(|(name, site)| (*name, **site))).collect();
        all.extend(MIP_COUNTS);
        all.extend(CAPACITIES);
        all
    })
}

/// Whether the groups are to be placed, from the values of `VICTORY_TEXTURES` and `VICTORY_ARCH`
/// (`victory_core::arch::part`: its own `1` or `0`, then `VICTORY_ARCH=new`; not a larp part) and whether the pager's
/// group is (`pager`, which the part needs). Read once; the A/B cannot turn it.
pub fn wanted_from(textures: Option<&str>, pager: bool, arch: victory_core::arch::Arch) -> bool {
    let trimmed = textures.map(str::trim).map(std::ffi::OsStr::new);
    victory_core::arch::part_from(trimmed, false, arch, false) && pager
}

/// Whether the groups are to be placed (the switches read once).
pub fn wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        wanted_from(std::env::var("VICTORY_TEXTURES").ok().as_deref(), crate::pager::wanted(), victory_core::arch::arch())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detour::{hash_ok, replaceable, well_formed};

    #[test]
    fn the_groups_go_in_with_the_part_and_the_pager_only() {
        use victory_core::arch::Arch;
        assert!(!wanted_from(None, true, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2"] {
            assert!(!wanted_from(Some(v), true, Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), true, Arch::Old));
        assert!(wanted_from(None, true, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("1"), false, Arch::Old), "the pager's group off: nothing");
        assert!(!wanted_from(Some("0"), true, Arch::New), "its own 0 wins");
    }

    /// Every site holds a hash only (no title byte); a detoured one can be detoured as written, a replaced one
    /// replaced; the data and instruction sites are of their own lengths.
    #[test]
    fn the_sites_are_well_formed() {
        for (name, site) in sites() {
            assert!(hash_ok(site.hash), "{name}");
            assert_eq!(replaceable(site), Ok(()), "{name}");
        }
        for site in [&RELEASE, &RELEASE_MAP, &VIEW_POOL_FREE_SITE, &WRITEBACK] {
            assert_eq!(well_formed(site), Ok(()), "{site:?}");
        }
        for (name, site) in &MIP_COUNTS {
            assert_eq!(well_formed(site), Ok(()), "{name}");
        }
        assert_eq!(sites().len(), 3 + 1 + 1 + 1 + 7 + 10);
    }

    /// No two sites of the part meet, in a group or across groups.
    #[test]
    fn no_two_sites_meet() {
        let mut spans: Vec<(usize, usize, &str)> = sites().iter().map(|(n, s)| (s.at, s.at + s.len, *n)).collect();
        spans.sort_unstable();
        for pair in spans.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "{} meets {}", pair[0].2, pair[1].2);
        }
    }

    /// The groups placed are the built ones; the two left out are not among them, and the diagnostics groups have no
    /// site.
    #[test]
    fn only_the_built_groups_are_placed() {
        let placed: Vec<&str> = built().iter().map(|(name, _)| *name).collect();
        assert_eq!(placed, ["streamed", "view_pool_free", "stream_band", "video_planes"]);
        for (name, _) in MIP_COUNTS.iter().chain(&CAPACITIES) {
            assert!(!built().iter().any(|(_, g)| g.iter().any(|(n, _)| n == name)), "{name}");
        }
        for name in DIAGNOSTICS {
            assert!(!sites().iter().any(|(n, _)| n.contains(name)), "{name}");
        }
        let mut globals = MIP_GLOBALS.to_vec();
        globals.sort_unstable();
        globals.dedup();
        assert_eq!(globals.len(), MIP_GLOBALS.len());
    }

    /// The video player's offsets: a set's planes lie inside its stride, the sets after the set index.
    #[test]
    fn the_players_planes_lie_in_its_sets() {
        let p = PLAYER;
        assert!(p.plane_stride * p.planes as usize <= p.set_stride);
        assert!(p.set_at + 4 <= p.sets_at);
        assert!(p.sets_at + p.set_stride * p.sets as usize <= p.no_textures_at);
    }
}
