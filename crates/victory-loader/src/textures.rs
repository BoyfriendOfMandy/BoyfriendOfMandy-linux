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
//! - [`MIPS`]: the title's mip streaming's functions that name memory, replaced whole (larp's
//!   `crates/larp-game/src/mips.rs`; victory-hle `mips_front`): placed with the pager's group in its full mode, in one
//!   group with it ([`crate::pager::full_sites`]), never apart;
//! - [`MIP_COUNTS`]: the mip streaming's decisions, counted (diagnostics builds; victory-hle `mips_front`), placed
//!   with the full mode;
//! - [`CAPACITIES`]: the write-combined heap committed as it is used and the alias pool enlarged. These go with
//!   larp's regions (render targets and buffers of the alias pool in a section never committed) and its heap
//!   committed on demand, neither ported: enlarged without them, the title would commit some 6 GiB of the PC's memory
//!   for room it does not use. Their table is here for the test that no two groups write the same bytes, and they
//!   are not placed ([`built`]).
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

// ----- The mip streaming's functions, replaced whole (larp's `crates/larp-game/src/mips.rs`, `Mips`) -----

/// Four pushes (r15, r14, r13, r12).
const FOUR_PUSHES: &str = "e1eb1ca684404cc7b0f3385d7725c2675f6f0af8917f757a7fdd72b02d6777b5";
/// Five pushes (r14, rsi, rdi, rbp, rbx).
const FIVE_PUSHES: &str = "d2da0c519aa527d9254247729a06ac4817f6499cc87858eb0f6e104823a78b68";

/// `tex_mip_residency_update_q(job) -> issued seq`, with what only it calls.
pub const RESIDENCY_UPDATE: Site = Site { at: 0x12_2CE0, len: 8, hash: FOUR_PUSHES, rip_relative: &[] };
/// `tex_mip_release_levels_q(texinfo, entry)`: four pushes and the frame.
pub const RELEASE_LEVELS: Site = Site {
    at: 0x12_1C70,
    len: 9,
    hash: "41a222f6d70abc6d821d4c52a6e180d8614c49d58d480612e20e625edfab102e",
    rip_relative: &[],
};
/// `tex_mip_release_ready_q(class key, levels, old memory) -> bool`: a push, the frame, a move.
pub const RELEASE_READY: Site = Site {
    at: 0x4FD_2620,
    len: 8,
    hash: "210d51b120b7e007ee9153b91efb0dc157d5a6adcefeae44fb15e684e6df3c85",
    rip_relative: &[],
};
/// `tex_mip_drop_ready_q(texinfo, levels) -> bool`: six pushes.
pub const DROP_READY: Site = Site {
    at: 0x4FD_26E0,
    len: 8,
    hash: "76d1e71ce9e45dedfb57764dcc4c5b9456790bbe482252c548f46052dfdee99a",
    rip_relative: &[],
};
/// `tex_mip_swap_in_levels(texinfo, entry)`: four pushes and a load.
pub const SWAP_IN: Site = Site {
    at: 0x43C_4BF0,
    len: 8,
    hash: "e5456d3e4549934b4acac40ec5fd4fcb2c6a480d3167bbf025a6fa9739c9b336",
    rip_relative: &[],
};
/// `tex_mip_slot_free_memory_q(texinfo, &slot.texture) -> texture`, with `tex_mip_free_fresh_range_q`: five pushes.
pub const SLOT_FREE_MEMORY: Site = Site {
    at: 0x516_B5D0,
    len: 7,
    hash: "784017362c961645f282c159e5ca7b2656bce3f857e793ed22d4cb0186bc87b9",
    rip_relative: &[],
};
/// `tex_get_gpu_address(texture) -> address`: the frame and a move.
pub const GPU_ADDRESS: Site = Site {
    at: 0x4EC_C8F0,
    len: 7,
    hash: "1703a0e435a64dca75f89805e78835201c2224a9ea7eb10e0ad6d86fe2113745",
    rip_relative: &[],
};
/// `desc_write_texture_srv(view, texture, params) -> bool`.
pub const WRITE_VIEW: Site = Site { at: 0x501_F530, len: 6, hash: FIVE_PUSHES, rip_relative: &[] };
/// `desc_rewrite_texture_srv_mip_range(view, first level, mode)`.
pub const REWRITE_VIEW: Site = Site { at: 0x4EC_C510, len: 6, hash: FIVE_PUSHES, rip_relative: &[] };
/// `tex_hashed_texture_readback_once_q()`: seven pushes.
pub const READBACK_ONCE: Site = Site {
    at: 0x12_3730,
    len: 10,
    hash: "2eda8384672ff59f5668efba0ce5a8619df846d70f398bb23868409f17272657",
    rip_relative: &[],
};

/// The mip streaming's functions that name memory, each replaced whole (victory-hle `mips_front`): placed only with the
/// pager's group in its full mode, in one group with it, so that no handle reaches title code that takes it for an
/// address and no pool page is asked of a pager that has none.
pub const MIPS: [(&str, &Site); 10] = [
    ("tex_mip_residency_update_q", &RESIDENCY_UPDATE),
    ("tex_mip_release_levels_q", &RELEASE_LEVELS),
    ("tex_mip_release_ready_q", &RELEASE_READY),
    ("tex_mip_drop_ready_q", &DROP_READY),
    ("tex_mip_swap_in_levels", &SWAP_IN),
    ("tex_mip_slot_free_memory_q", &SLOT_FREE_MEMORY),
    ("tex_get_gpu_address", &GPU_ADDRESS),
    ("desc_write_texture_srv", &WRITE_VIEW),
    ("desc_rewrite_texture_srv_mip_range", &REWRITE_VIEW),
    ("tex_hashed_texture_readback_once_q", &READBACK_ONCE),
];

/// Title functions the mip replacements call, by offset in the image; each signature as larp read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipCalls {
    /// `xmem_stream_pool_release(bytes)`: the stream pool's counter less the bytes, under the pager's lock.
    pub pool_release: usize,
    /// `xmem_mip_round_alloc_size(bytes) -> bytes`.
    pub round_size: usize,
    /// `tex_mip_file_offset_q(texinfo, level entry) -> file offset`.
    pub file_offset: usize,
    /// `tex_mip_file_object_q(file index) -> file`.
    pub file_object: usize,
    /// `xmem_stream_read_to_address_q(file, file offset, destination, destination offset, size)`.
    pub read: usize,
    /// `xmem_stream_issued_seq() -> seq`.
    pub issued_seq: usize,
    /// `tex_create_thunk(owner, desc, cpu, mapping, placement, bind, gpu, clear, packed, existing) -> texture`.
    pub create_texture: usize,
    /// `tex_mip_texinfo_name_hash(texinfo) -> u64`.
    pub name_hash: usize,
    /// `tex_take_storage_or_release_deferred_q(texture, from)`.
    pub take_storage: usize,
    /// `tex_release_ref(texture)`.
    pub release_ref: usize,
    /// `desc_texture_srv_set_min_mip(texture, mode, first level)`.
    pub set_min_mip: usize,
    /// `tex_mip_slot_srv_set_min_mip(slot index, first level)`.
    pub slot_set_min_mip: usize,
    /// `tex_mip_class_level_bytes(class key, level entry) -> bytes`.
    pub level_bytes: usize,
    /// `tex_mip_slot_requested_bytes_q(class key, slot index) -> bytes`.
    pub requested_bytes: usize,
    /// `tex_mip_slot_push_free_q(texinfo)`.
    pub push_free: usize,
    /// `tex_desc_to_d3d_desc_thunk(out, desc, bind, allow swizzle)`: the console's 56-byte resource description.
    pub d3d_desc: usize,
    /// `desc_view_pool_alloc_thunk(&slot)`.
    pub view_alloc: usize,
    /// `desc_create_srv(resource, view desc, slot)`.
    pub create_srv: usize,
    /// The view description (40 bytes) as the console's 16 dwords of device method 0x230.
    pub view_desc: usize,
    /// `desc_create_placed_srv(resource desc, view desc, slot)`.
    pub create_placed_srv: usize,
    /// `desc_publish_record(slot, to the sampler heap)`.
    pub publish_record: usize,
    /// Whether a dictionary is loaded.
    pub dict_ready: usize,
    /// `tex_mip_slot_texture_by_hash_in_dict_q(dictionary, hash) -> texture`.
    pub texture_by_hash: usize,
    /// `tex_readback_item_create_level0_q(texture) -> item`.
    pub readback_item: usize,
    /// An item's copy destination freed, and the item's destructor with delete.
    pub item_free_dest: usize,
    pub item_free: usize,
    /// `d3dx_format_bits_per_element_q(format) -> bits`.
    pub bits_per_element: usize,
    /// The layout object's linear offset entry, which a readback item's plain-image mode reads rows with.
    pub linear_offset: usize,
    /// The calling thread's static TLS block made (the title tests its byte +8 before it uses a readback item).
    pub tls_init: usize,
}

pub const MIP_CALLS: MipCalls = MipCalls {
    pool_release: 0x221_C130,
    round_size: 0x4FD_2840,
    file_offset: 0x4ED_31E0,
    file_object: 0x55C_4FE0,
    read: 0x19_41B0,
    issued_seq: 0x19_40C0,
    create_texture: 0x520_4E60,
    name_hash: 0x50E_2130,
    take_storage: 0x545_4CA0,
    release_ref: 0x4FB_0380,
    set_min_mip: 0x555_EB70,
    slot_set_min_mip: 0x4EC_C4F0,
    level_bytes: 0x3BD_D2C0,
    requested_bytes: 0x43C_5080,
    push_free: 0x516_B6B0,
    d3d_desc: 0x4EC_C7F0,
    view_alloc: 0x6_DE60,
    create_srv: 0x16_4EE0,
    view_desc: 0x4EC_C890,
    create_placed_srv: 0x4EC_C800,
    publish_record: 0x4EC_C830,
    dict_ready: 0x4E3_EE00,
    texture_by_hash: 0x2E_7220,
    readback_item: 0x5CA_C460,
    item_free_dest: 0x1F7_9130,
    item_free: 0x18E_F680,
    bits_per_element: 0x4D9_F3C0,
    linear_offset: 0x248_4B50,
    tls_init: 0x55D_B994,
};

/// The title's globals the mip replacements read, by offset in the image, and what they find the processor's reader
/// by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipGlobals {
    /// The class table (56-byte classes, the array itself) and a pointer to the 16-byte slots.
    pub classes: usize,
    pub slots: usize,
    /// The jobs pending, and the jobs reading with its tail.
    pub jobs_pending: usize,
    pub jobs_reading: usize,
    pub jobs_reading_tail: usize,
    /// A texture has a resource object of its own when its +0x12 minus 1 is below this u16.
    pub tracked: usize,
    /// The one mip texture the processor reads: the done flag (byte), the dictionary (u32), the texture and the item
    /// (pointers), the table of 16-byte texels.
    pub readback_done: usize,
    pub readback_dict: usize,
    pub readback_texture: usize,
    pub readback_item: usize,
    pub readback_table: usize,
    /// The BLAKE3 of the name hash (eight bytes, little-endian) the reader finds its texture by: the hand-out whose
    /// texinfo's name hash hashes so is the reader's, and the reader asks the dictionary for the hash it saw there.
    pub readback_name: &'static str,
    /// In the thread's TLS block: the context whose byte the reader sets before its reads (+0x12A8, then +0x121A4).
    pub tls_context: usize,
    pub tls_context_flag: usize,
}

pub const MIP_GLOBALS_REPLACED: MipGlobals = MipGlobals {
    classes: 0x9C3_E1D0,
    slots: 0x9C3_E108,
    jobs_pending: 0x9C3_D808,
    jobs_reading: 0x9C3_D818,
    jobs_reading_tail: 0x9C3_D820,
    tracked: 0xA94_3AB8,
    readback_done: 0x8D4_2B44,
    readback_dict: 0x8D4_2B40,
    readback_texture: 0x8D4_2B48,
    readback_item: 0x8D4_2B50,
    readback_table: 0x8D4_2B60,
    readback_name: "d91fa03b2cd64b23af18b53a620a2a1e33a3e045e83be555524ae08161d63693",
    tls_context: 0x12A8,
    tls_context_flag: 0x1_21A4,
};

/// larp's diagnostics groups of the part, stubbed: no site.
pub const DIAGNOSTICS: [&str; 3] = ["texlevels", "writers", "hostmem"];

/// The groups whose handlers are built, which the launcher places after the pager's group (each whole or not at all),
/// by name. [`MIPS`] goes in with the pager's group itself; [`MIP_COUNTS`] after these, with the full mode
/// (diagnostics builds).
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
        all.extend(MIPS.iter().map(|(name, site)| (*name, **site)));
        all.extend(MIP_COUNTS);
        all.extend(CAPACITIES);
        all
    })
}

/// Whether the groups are to be placed, from the values of `VICTORY_TEXTURES` and `VICTORY_ARCH`
/// (`victory_core::arch::part`: its own `1` or `0`, then `VICTORY_ARCH=new`; not a larp part) and whether the pager's
/// group is (`pager`, which the part needs). Read once; the A/B cannot turn it.
pub fn wanted_from(textures: Option<&str>, pager: bool, arch: victory_core::arch::Arch) -> bool {
    part_from(textures, arch) && pager
}

/// Whether the part itself is on, the pager's group aside: its own `1` or `0`, then `VICTORY_ARCH=new`. The pager reads
/// it (`crate::pager::mode`): under `VICTORY_ARCH=new` alone the pager goes in only with the part.
pub fn part_from(textures: Option<&str>, arch: victory_core::arch::Arch) -> bool {
    let trimmed = textures.map(str::trim).map(std::ffi::OsStr::new);
    victory_core::arch::part_from(trimmed, false, arch, false)
}

/// [`part_from`] with the switches read once.
pub fn part() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| part_from(std::env::var("VICTORY_TEXTURES").ok().as_deref(), victory_core::arch::arch()))
}

/// Whether the groups are to be placed (the switches read once).
pub fn wanted() -> bool {
    part() && crate::pager::wanted()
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
        // The mip functions are replaced whole; the calls and globals they read are none of the sites.
        let c = MIP_CALLS;
        let calls = [
            c.pool_release, c.round_size, c.file_offset, c.file_object, c.read, c.issued_seq, c.create_texture, c.name_hash,
            c.take_storage, c.release_ref, c.set_min_mip, c.slot_set_min_mip, c.level_bytes, c.requested_bytes, c.push_free,
            c.d3d_desc, c.view_alloc, c.create_srv, c.view_desc, c.create_placed_srv, c.publish_record, c.dict_ready,
            c.texture_by_hash, c.readback_item, c.item_free_dest, c.item_free, c.bits_per_element, c.linear_offset, c.tls_init,
        ];
        let mut sorted = calls.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), calls.len(), "no two calls the same");
        for (name, site) in &MIPS {
            assert!(!calls.contains(&site.at), "{name} is a site and a call");
        }
        assert!(hash_ok(MIP_GLOBALS_REPLACED.readback_name), "the reader's name hash is a BLAKE3 only");
        assert_eq!(sites().len(), 3 + 1 + 1 + 1 + 10 + 7 + 10);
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
        // The mip functions go in with the pager's group (its full mode), not here; their sites are in the overlap test.
        for (name, site) in &MIPS {
            assert!(!built().iter().any(|(_, g)| g.iter().any(|(n, _)| n == name)), "{name}");
            assert!(sites().iter().any(|(n, s)| n == name && s == *site), "{name}");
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
