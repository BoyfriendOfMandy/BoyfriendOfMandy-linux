//! The title's statements that a range of its graphics heap is written,
//! heard for the heap fed as one buffer in the card's memory
//! (`VICTORY_HEAP_FEED=1`, or `VICTORY_LARP=1` for every part of the
//! redesign; off without them, and read once: `VICTORY_AB` cannot turn it,
//! victory-gpu `heapfeed` says why).
//!
//! Adapted from the larp project's `heap_events.rs`, with its table of this
//! build (`larp-game/src/hooks.rs`, `HeapEvents`, and the constant
//! alignments of its `hooks.rs`; GPL-3.0, as this program is). Each detour
//! (`crate::detour`) runs its title function as it was and turns the
//! function's arguments, or what it left in the title's structures, into
//! byte ranges of title memory that are final now; those go to the layer
//! through [`Sinks`] (victory-gpu `heapfeed`), which feeds them to its card
//! buffer. What the layer does with a range is its own.
//!
//! **The cache write-back** (the title's main statement: a range it wrote is
//! final) is not detoured here. Our flush hook (`crate::flush_hook`)
//! replaces that function whole at the same offset, and with the feed its
//! handler hands each call to [`written_back`].
//!
//! **No bytes of the title.** Each site is an offset, a length and a BLAKE3
//! hash (`crate::detour::Site`), every hash checked before any site is
//! written; another build is refused whole. The constant alignments
//! ([`ALIGNMENTS`]) are patches of six bytes whose new bytes are ours.
//!
//! What is left out of larp's file: its view finish detour also leaves out of
//! the view's list the objects the frame's instance map does not hold (a
//! guard against a hang of the title's own probe), which is not part of the
//! feed; and the diagnostics hook of the hit records' builder (larp's
//! material tables' slots).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};

use crate::detour::{Patch, Site};
use victory_core::arch::{Arch, part_from};

/// The kinds of statement the layer is told (victory-gpu `heapfeed::Event`
/// has the same numbers, and one more of its own: writes of ours).
pub mod event {
    /// A cache write-back of a range (the flush hook).
    pub const WRITE_BACK: u8 = 0;
    /// The frame heaps' flip: what the write-back job did not write back.
    pub const FLIP: u8 = 1;
    /// A transient page released at an enqueue.
    pub const TRANSIENT_RELEASE: u8 = 2;
    /// A kept transient page at a kick, from its cursor up.
    pub const TRANSIENT_KICK: u8 = 3;
    /// A transient page its context retired and still holds, at an enqueue.
    pub const TRANSIENT_RETIRED: u8 = 4;
    /// A material's constants (its writers and its first bind).
    pub const MATERIAL: u8 = 5;
    /// A record of the record pool.
    pub const RECORD_POOL: u8 = 6;
    /// A draw packet's record.
    pub const DRAW_PACKET: u8 = 7;
    /// The instance lists a view's finish job fills.
    pub const INSTANCE_LISTS: u8 = 8;
    /// Their names, by number, as victory-gpu `heapfeed` names them.
    pub const NAMES: [&str; 9] = [
        "write-backs",
        "the flip",
        "transient releases",
        "transient kicks",
        "retired transient pages",
        "material constants",
        "the record pool",
        "draw packets",
        "views' instance lists",
    ];
}

/// Where what the detours hear goes (victory-gpu `heapfeed`).
#[derive(Clone, Copy)]
pub struct Sinks {
    /// Whether the layer takes statements now (the heap fed, or to be).
    pub on: fn() -> bool,
    /// `[address, address + len)` of title memory is final, a statement of
    /// the kind `event` names.
    pub written: fn(usize, usize, u8),
    /// The ranges `[from, to)` only the card writes are these now.
    pub cards_own: fn(&[(usize, usize)]),
    /// The heap's named parts are these now (for the check's report).
    pub regions: fn(&[(&'static str, usize, usize)]),
    /// The transient pool is `[from, to)`.
    pub transient_pool: fn(usize, usize),
    /// The frame heaps flipped (after the flip's own statements).
    pub flipped: fn(),
}

/// The frame heaps as the title's globals hold them (offsets in the image).
#[derive(Debug, Clone, Copy)]
pub struct FrameHeaps {
    /// Per heap (0 to 5) the current buffer's base, eight bytes each.
    pub base: usize,
    /// Per heap eight bytes: the low dword the bottom cursor, from the base.
    pub state: usize,
    /// Per heap `buffer_slots` buffers of eight bytes, `buffer_stride` apart.
    pub buffers: usize,
    pub buffer_stride: usize,
    pub buffer_slots: usize,
    /// Per heap its size in bytes and its count of buffers (u32 each).
    pub sizes: usize,
    pub counts: usize,
    /// The heaps the CPU writes bottom up and the write-back job writes back,
    /// and the one only the card writes.
    pub written_back: [usize; 3],
    pub cards: [usize; 1],
    /// The gpupool region: its address and size (u64 each).
    pub gpupool: usize,
    pub gpupool_size: usize,
}

/// The transient pool and what the enqueues read of its pages.
#[derive(Debug, Clone, Copy)]
pub struct TransientPages {
    /// Offsets in the image: page 0's address and the pool's bytes (u64
    /// each), its count of pages and their size (u32 each).
    pub pool_base: usize,
    pub pool_size: usize,
    pub page_count: usize,
    pub page_size: usize,
    /// In a submit batch: its first entry. In an entry: the next entry and
    /// the head of its freed page chain. In a page record: the next record
    /// and the page's memory.
    pub batch_entries_at: usize,
    pub entry_next_at: usize,
    pub entry_freed_at: usize,
    pub page_next_at: usize,
    pub page_memory_at: usize,
    /// In an entry: the head of the chain of pages first taken while it was
    /// its context's newest; in a page record: the next on that chain.
    pub entry_taken_at: usize,
    pub page_next_taken_at: usize,
    /// In a context's page state: the page record, the top-down cursor (a
    /// pointer) and the bytes left (u32).
    pub page_at: usize,
    pub cursor_at: usize,
    pub left_at: usize,
    /// The trim before a keep-enqueue: the cursor is lowered by
    /// `min(cursor % trim, bytes left)`.
    pub trim: usize,
    /// In a graphics context: its page state, and the byte the end of a
    /// phase acts on when it is `submit_flag`.
    pub context_cmdbuf_at: usize,
    pub submit_flag_at: usize,
    pub submit_flag: u8,
}

/// A material's constant instances. P = *material, S = *P; handles of 16
/// bytes `{ptr, stamp}` at `handles_at` in the material: block i at H[i],
/// the texture-index table at H[n] when the table has slots.
#[derive(Debug, Clone, Copy)]
pub struct MaterialInstances {
    pub handles_at: usize,
    pub handle: usize,
    pub stamp_at: usize,
    /// In S: n (a byte), the blocks' sizes (u16 each), the parameter table
    /// (`param_stride` apart, parameter p from 1; its block's index, u16).
    pub block_count_at: usize,
    pub block_sizes_at: usize,
    pub params_at: usize,
    pub param_stride: usize,
    pub param_block_at: usize,
    /// A parameter's kind (a byte); `param_constant` lies in a block.
    pub param_kind_at: usize,
    pub param_constant: u8,
    /// In P: the table's slots (a byte), 4 bytes each.
    pub table_slots_at: usize,
    pub table_slot: usize,
    /// In the bind descriptor (bytes): the table's root constant
    /// (`no_root_constant`: none), its view flag, then the count of texture
    /// indices and the indices, then the count of blocks and the blocks.
    pub bind_root_at: usize,
    pub bind_view_at: usize,
    pub bind_textures_at: usize,
    pub no_root_constant: u8,
}

/// The record pool.
#[derive(Debug, Clone, Copy)]
pub struct RecordPool {
    /// In the set: negative (i64) when a record is to be written.
    pub rebuild_at: usize,
    /// The bits of the return value that are the record's index.
    pub index_mask: u64,
    /// Offset in the image of the pool's descriptor; in it the records'
    /// base and their stride (u32); a record's bytes.
    pub pool: usize,
    pub records_at: usize,
    pub stride_at: usize,
    pub record: usize,
}

/// The instance lists a view's finish job fills on the CPU.
#[derive(Debug, Clone, Copy)]
pub struct ViewItems {
    /// In the view: its id (i32).
    pub view_at: usize,
    /// Offset in the image of the per-view lists, `list_stride` apart: a
    /// u32 count and the entries' address.
    pub lists: usize,
    pub list_stride: usize,
    pub count_at: usize,
    pub entries_at: usize,
    /// An entry's size and where it holds its entity.
    pub entry: usize,
    pub entry_entity_at: usize,
    /// An entity is passed over when the byte at `skip_at` has `skip_bit`.
    pub skip_at: usize,
    pub skip_bit: u8,
    /// An entity's draw packet items: a u32 count, their addresses, at most
    /// `items_most`.
    pub item_count_at: usize,
    pub items_at: usize,
    pub items_most: usize,
    /// The item's key: its view from `view_shift` up, its sub-item
    /// (`sub_mask` at `sub_shift`).
    pub item_key_at: usize,
    pub view_shift: u32,
    pub sub_shift: u32,
    pub sub_mask: u32,
    /// An item's per-LOD lists, each of as many `list_entry`-byte entries as
    /// the u32 at `record_count_at` of the item's draw record says.
    pub lod_lists_at: usize,
    pub lods: usize,
    pub list_entry: usize,
    pub record_count_at: usize,
}

/// Where the detoured functions are, and the title's structures they read.
#[derive(Debug, Clone, Copy)]
pub struct Table {
    /// The detours, by the indices below ([`FLIP`] ...).
    pub sites: [Site; HOOKS],
    pub frame_heaps: FrameHeaps,
    pub transient: TransientPages,
    pub materials: MaterialInstances,
    pub record_pool: RecordPool,
    pub view_items: ViewItems,
    /// In a draw packet item: the 92-byte record's address; the record's
    /// bytes.
    pub draw_record_at: usize,
    pub draw_record: usize,
}

/// The detours, by index into [`Table::sites`] and [`ORIGINALS`].
const FLIP: usize = 0;
const ENQUEUE_LISTS: usize = 1;
const ENQUEUE_BATCH: usize = 2;
const DISCARD_BATCH: usize = 3;
const KICK: usize = 4;
const KICK_ASYNC: usize = 5;
const END_PHASE_SUBMIT: usize = 6;
const MATERIAL_CREATE: usize = 7;
const MATERIAL_SET_PARAM: usize = 8;
const MATERIAL_COPY_PARAM: usize = 9;
const MATERIAL_SET_TEXTURE: usize = 10;
const MATERIAL_REBUILD_TEXTURES: usize = 11;
const MATERIAL_BIND: usize = 12;
const RECORD_REBUILD: usize = 13;
const DRAWPACKET_BUILD: usize = 14;
const VIEW_FINISH: usize = 15;
/// How many detours.
pub const HOOKS: usize = 16;
/// The write-back's calls are counted after the detours' ([`CALLS`]).
const WRITE_BACK: usize = HOOKS;

/// What each detour is, in the line of calls: by index.
const HOOK_NAMES: [&str; HOOKS + 1] = [
    "flips",
    "graphics enqueues",
    "compute enqueues",
    "discards",
    "kicks",
    "async kicks",
    "ends of phase",
    "material creates",
    "parameter sets",
    "parameter copies",
    "texture index sets",
    "texture index rebuilds",
    "material binds",
    "record rebuilds",
    "draw packets",
    "view finishes",
    "write-backs",
];

/// Push r15, r14, r13 (six bytes).
const PUSH_R15_R14_R13: &str = "3d55bbeaa91b99fa1f77dc3760e16341f2c05e8b8fa53ad4b9eae157f11b439a";
/// Push r15, r14, r12 (six bytes).
const PUSH_R15_R14_R12: &str = "63b37a95c5b17c7e2f2f46752825e4c239dfe56453201087e09a2e249c6d3219";
/// Push r15, r14, rsi (five bytes).
const PUSH_R15_R14_RSI: &str = "d3054988057827112789262b7a10bc61c8c6ed72a3f6ef7ae7f4bfab90de3b1a";

/// A site of six bytes of three pushes.
const fn pushes(at: usize, hash: &'static str) -> Site {
    Site { at, len: 6, hash, rip_relative: &[] }
}

/// The table of build b99f876b74d4a77f03af5f878223b27b (1.0.2.1), from
/// larp's (`larp-game/src/hooks.rs`): numbers only.
pub const TABLE: Table = Table {
    sites: [
        // A byte load, RIP-relative (a buffer index).
        Site {
            at: 0x267_84B0,
            len: 7,
            hash: "1871c97bb9a6e90bcc054f9454893b69c2d742f41689ee32cad329571698148c",
            rip_relative: &[3],
        },
        pushes(0x2A_42D0, PUSH_R15_R14_R13),
        pushes(0x60_7530, PUSH_R15_R14_R13),
        pushes(0x1F_6130, PUSH_R15_R14_R13),
        Site { at: 0x5_7300, len: 5, hash: PUSH_R15_R14_RSI, rip_relative: &[] },
        Site { at: 0x9_4460, len: 5, hash: PUSH_R15_R14_RSI, rip_relative: &[] },
        // Two pushes and the frame's allocation.
        Site {
            at: 0x6_0780,
            len: 6,
            hash: "63c15ab8a1f11581482abfd442c0e4bc4f40c9d1ed30cad5c1e1bd76ba2e6eae",
            rip_relative: &[],
        },
        pushes(0x4F9_66A0, PUSH_R15_R14_R13),
        pushes(0x4F9_6890, PUSH_R15_R14_R13),
        pushes(0x128_08C0, PUSH_R15_R14_R12),
        pushes(0x4F6_69B0, PUSH_R15_R14_R12),
        // Push rbp, r15, r14.
        Site {
            at: 0x249_A790,
            len: 5,
            hash: "d73088ff30d56904935891d3e77bf32cebf9461b18e49925c7f5df6df3f83104",
            rip_relative: &[],
        },
        pushes(0x4DA_8BD0, PUSH_R15_R14_R13),
        // Push r14, rsi, rdi, rbx.
        Site {
            at: 0x4F3_F640,
            len: 5,
            hash: "5fd475451c47f0c5acf3fc5659256478e10ff502a00080a91812511445c5038a",
            rip_relative: &[],
        },
        pushes(0x35A_3B80, PUSH_R15_R14_R13),
        pushes(0x3_1890, PUSH_R15_R14_R13),
    ],
    frame_heaps: FrameHeaps {
        base: 0x77A_E310,
        state: 0x77A_E340,
        buffers: 0x77A_E1D0,
        buffer_stride: 0x18,
        buffer_slots: 3,
        sizes: 0x77A_E260,
        counts: 0x77A_E280,
        written_back: [1, 2, 3],
        cards: [4],
        gpupool: 0x77A_E390,
        gpupool_size: 0x77A_E398,
    },
    transient: TransientPages {
        pool_base: 0x75D_F1B8,
        pool_size: 0x75D_F1D0,
        page_count: 0x75D_F1C8,
        page_size: 0x75D_F1CC,
        batch_entries_at: 0x58,
        entry_next_at: 0x70,
        entry_freed_at: 0x68,
        page_next_at: 0x38,
        page_memory_at: 0x10,
        entry_taken_at: 0x60,
        page_next_taken_at: 0x30,
        page_at: 0x88,
        cursor_at: 0x90,
        left_at: 0x98,
        trim: 0x80,
        context_cmdbuf_at: 0x1_2780,
        submit_flag_at: 0xC,
        submit_flag: 1,
    },
    materials: MaterialInstances {
        handles_at: 0x30,
        handle: 16,
        stamp_at: 8,
        block_count_at: 0,
        block_sizes_at: 24,
        params_at: 80,
        param_stride: 16,
        param_block_at: 8,
        param_kind_at: 12,
        param_constant: 3,
        table_slots_at: 3325,
        table_slot: 4,
        bind_root_at: 0,
        bind_view_at: 1,
        bind_textures_at: 2,
        no_root_constant: 0xFF,
    },
    record_pool: RecordPool {
        rebuild_at: 16,
        index_mask: 0x3F_FFFF,
        pool: 0x8F2_37C8,
        records_at: 16,
        stride_at: 32,
        record: 48,
    },
    view_items: ViewItems {
        view_at: 0x184,
        lists: 0x856_3F08,
        list_stride: 16,
        count_at: 4,
        entries_at: 8,
        entry: 24,
        entry_entity_at: 8,
        skip_at: 0x33C,
        skip_bit: 4,
        item_count_at: 0x2B0,
        items_at: 0x160,
        items_most: 23,
        item_key_at: 0xA0,
        view_shift: 25,
        sub_shift: 23,
        sub_mask: 3,
        lod_lists_at: 0x28,
        lods: 4,
        list_entry: 4,
        record_count_at: 32,
    },
    draw_record_at: 0x60,
    draw_record: 92,
};

/// `mov r8d, 10h` (six bytes): the alignment each function that uploads a
/// constant buffer passes to the transient pool's allocator.
const ALIGN_16: &str = "60bc6b0d2e26a83ec631e923b4c511d65671118572e42bf646d23904eb70c28f";
/// `mov r8d, 100h`, ours: the same allocations on 256 bytes, which a
/// constant buffer view on the PC must be.
const ALIGN_256: &[u8] = &[0x41, 0xB8, 0x00, 0x01, 0x00, 0x00];

/// The deferred, immediate and caller-filled constant buffer uploads, of
/// graphics and compute contexts (larp's `constant_alignments`): with them
/// a table's constants in the fed heap lie on 256 bytes of its card buffer
/// and are bound where they are. The allocator aligns from the pool's base
/// top down and nothing else reads the alignment.
pub const ALIGNMENTS: [Patch; 6] = [
    Patch { at: 0x4D9_F530, len: 6, hash: ALIGN_16, new: ALIGN_256 },
    Patch { at: 0x4EE_CCD0, len: 6, hash: ALIGN_16, new: ALIGN_256 },
    Patch { at: 0x3_78DD, len: 6, hash: ALIGN_16, new: ALIGN_256 },
    Patch { at: 0x4_C11D, len: 6, hash: ALIGN_16, new: ALIGN_256 },
    Patch { at: 0x248_D6ED, len: 6, hash: ALIGN_16, new: ALIGN_256 },
    Patch { at: 0x248_D79D, len: 6, hash: ALIGN_16, new: ALIGN_256 },
];

/// Whether the detours are to be placed, from `VICTORY_HEAP_FEED`, `VICTORY_LARP` and `VICTORY_ARCH`
/// (`victory_core::arch::part`: the part's own `1` or `0`, then `VICTORY_LARP=1`, then `VICTORY_ARCH=new`). Not
/// `VICTORY_AB`: the feed cannot be turned inside a run (victory-gpu `heapfeed`).
pub fn wanted_from(heap_feed: Option<&str>, larp: Option<&str>, arch: Arch) -> bool {
    part_from(heap_feed.map(OsStr::new), larp == Some("1"), arch, true)
}

/// Whether the detours are to be placed (the switches read once).
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        wanted_from(var("VICTORY_HEAP_FEED").as_deref(), var("VICTORY_LARP").as_deref(), victory_core::arch::arch())
    })
}

/// Whether the constant uploads are patched to 256 bytes with the feed:
/// unless `VICTORY_HEAP_FEED_FILLS=1`, which has the layer fill a table's
/// constants from title memory as before (victory-gpu `heapfeed`).
pub fn align_wanted_from(fills: Option<&str>) -> bool {
    fills != Some("1")
}

/// The functions as they were, one per detour.
static ORIGINALS: [AtomicUsize; HOOKS] = [const { AtomicUsize::new(0) }; HOOKS];
/// The image's base, once the detours are placed.
static IMAGE: AtomicUsize = AtomicUsize::new(0);
/// Where what is heard goes.
static SINKS: OnceLock<Sinks> = OnceLock::new();
/// Whether every detour is placed: until then each only calls its function.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Calls of each detour since the last line, by index; the write-back's
/// last.
static CALLS: [AtomicU64; HOOKS + 1] = [const { AtomicU64::new(0) }; HOOKS + 1];

fn called(row: usize) {
    CALLS[row].fetch_add(1, Ordering::Relaxed);
}

/// Where statements go now: every detour placed and the layer taking them.
fn feeding() -> Option<&'static Sinks> {
    if !HOOKED.load(Ordering::Acquire) {
        return None;
    }
    SINKS.get().filter(|s| (s.on)())
}

/// # Safety
/// Slot `row` of [`ORIGINALS`] holds the function as it was, of type `F`
/// (stored by the detour before the hook could be reached).
unsafe fn original<F: Copy>(row: usize) -> F {
    let at = ORIGINALS[row].load(Ordering::Acquire);
    // SAFETY: by the contract, a function pointer of type `F`.
    unsafe { std::mem::transmute_copy(&at) }
}

/// A field of a title structure.
///
/// # Safety
/// `address` is readable for a `T`.
unsafe fn load<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_unaligned() }
}

/// A title global, which other threads may store meanwhile (one aligned
/// load).
///
/// # Safety
/// `address` is a global of the title's image, aligned for a `T`.
unsafe fn global<T: Copy>(address: usize) -> T {
    // SAFETY: by the contract.
    unsafe { (address as *const T).read_volatile() }
}

/// What the detours saw that the reading of the title's code says does not
/// happen, since the start: a walk of a page chain longer than the pool has
/// pages (stopped there); a page or a kept cursor outside the transient pool
/// or its page; a page's mark below its cursor (of an earlier lifetime of
/// the page); the bytes by which a context's cursor at the nested enqueue of
/// a kick and of an end of phase stood below its cursor at the outer entry
/// less the trim; the transient bytes allocated inside an async kick. And
/// how often a material's bind ended while a setter of material instances
/// ran on another thread, and of those how often the bind waited for it.
static SEEN: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const WALK_STOPPED: usize = 0;
const OUTSIDE: usize = 1;
const STALE_MARK: usize = 2;
const KICK_BELOW_TRIM: usize = 3;
const END_PHASE_BELOW_TRIM: usize = 4;
const ASYNC_KICK_ALLOCATED: usize = 5;
const BIND_WHILE_SETTING: usize = 6;
const BIND_WAITED: usize = 7;

fn seen(what: usize, n: u64) {
    SEEN[what].fetch_add(n, Ordering::Relaxed);
}

/// The flips between two lines of the calls ([`calls_line`]).
const FLIPS_PER_LINE: u64 = 300;
static FLIPS: AtomicU64 = AtomicU64::new(0);

/// A walk's bound where the title gives none: a guard against a wrong
/// offset on a title thread, far above what a batch holds.
const WALK_GUARD: usize = 1 << 16;

/// The transient pool as the title made it, and per page the cursor its
/// holder had at its last kick (0: none since its last release).
struct Pool {
    base: usize,
    page: usize,
    marks: Box<[AtomicUsize]>,
}

impl Pool {
    /// The mark of the page at `memory`, if it is a page of the pool.
    fn mark(&self, memory: usize) -> Option<&AtomicUsize> {
        let offset = memory.wrapping_sub(self.base);
        if !offset.is_multiple_of(self.page) {
            return None;
        }
        self.marks.get(offset / self.page)
    }
}

/// The detours' own state: how far each frame heap's write-back job went
/// (per heap of `written_back`, the base it wrote back from and the end of
/// its range; none since the last flip: (0, 0)), the transient pages' marks,
/// and per context the page it kept at its last keep-enqueue with its
/// cursor there.
struct Marks {
    heaps: Mutex<[(usize, usize); 3]>,
    pool: OnceLock<Pool>,
    last_kept: Mutex<BTreeMap<usize, (usize, usize)>>,
}

static MARKS: Marks = Marks::new();

impl Marks {
    const fn new() -> Marks {
        Marks { heaps: Mutex::new([(0, 0); 3]), pool: OnceLock::new(), last_kept: Mutex::new(BTreeMap::new()) }
    }

    /// The write-back job wrote heap `i` back from its base to `end`.
    fn job_wrote(&self, i: usize, base: usize, end: usize) {
        self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i] = (base, end);
    }

    /// Where the job's range of heap `i` ended, if it was of the buffer at
    /// `base`; forgotten either way (the flip moves the heap on).
    fn job_end(&self, i: usize, base: usize) -> Option<usize> {
        let (of, end) = std::mem::take(&mut self.heaps.lock().unwrap_or_else(PoisonError::into_inner)[i]);
        (of == base && base != 0).then_some(end)
    }

    /// The transient pool, once the title has made it.
    fn pool(&self, t: &Table, image: usize) -> Option<&Pool> {
        if let Some(pool) = self.pool.get() {
            return Some(pool);
        }
        let tp = &t.transient;
        // SAFETY: the title's globals, aligned, in its mapped image; written
        // once before any page is handed out.
        let (base, page, count) = unsafe {
            (
                global::<usize>(image + tp.pool_base),
                global::<u32>(image + tp.page_size) as usize,
                global::<u32>(image + tp.page_count) as usize,
            )
        };
        if base == 0 || page == 0 || count == 0 {
            return None;
        }
        let marks = (0..count).map(|_| AtomicUsize::new(0)).collect();
        let _ = self.pool.set(Pool { base, page, marks });
        self.pool.get()
    }
}

/// The title's flush, through our flush hook's handler (`crate::flush_hook`,
/// victory-re `flush`): `[address, address + len)` is final; a range from
/// the current base of a heap the write-back job writes back is that job's
/// (no other writer starts there), and its end is that heap's mark for the
/// flip. A length of 0 names no byte.
pub fn written_back(address: usize, len: usize) {
    called(WRITE_BACK);
    let Some(s) = feeding() else {
        return;
    };
    // SAFETY: the table of the image at `IMAGE` (placed with the detours).
    unsafe { on_write_back(&TABLE, IMAGE.load(Ordering::Relaxed), &MARKS, s, address, len) };
}

/// [`written_back`]'s work.
///
/// # Safety
/// `t` is the table of the image at `image`.
unsafe fn on_write_back(t: &Table, image: usize, marks: &Marks, s: &Sinks, address: usize, len: usize) {
    if len > 0 {
        (s.written)(address, len, event::WRITE_BACK);
    }
    let f = &t.frame_heaps;
    for (i, &heap) in f.written_back.iter().enumerate() {
        // SAFETY: the title's global, eight bytes per heap.
        let base: usize = unsafe { global(image + f.base + size_of::<u64>() * heap) };
        if base != 0 && base == address {
            marks.job_wrote(i, base, address + len);
        }
    }
}

/// In place of the frame heaps' flip: before the function, the bottom-up
/// ranges of the written-back heaps that the job did not write back (from
/// its mark, or from the base without one, to the bottom cursor), the
/// card's own heap's buffers, the transient pool, and the flip.
extern "system" fn flipping() -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn() -> u64 = unsafe { original(FLIP) };
    called(FLIP);
    if let Some(s) = feeding() {
        // SAFETY: the table's globals of this image; the flip runs on the
        // update thread with the render thread idle, so each heap's base and
        // cursors are those of the ending frame.
        unsafe { flip_ranges(&TABLE, IMAGE.load(Ordering::Relaxed), &MARKS, s) };
        let flips = FLIPS.fetch_add(1, Ordering::Relaxed) + 1;
        if flips.is_multiple_of(FLIPS_PER_LINE) {
            tracing::info!("{}", calls_line(FLIPS_PER_LINE));
        }
    }
    original()
}

/// The names of the frame heaps' buffers, by heap and slot, for the check.
const FRAME_HEAP_BUFFERS: [[&str; 3]; 6] = [
    ["frame heap 0, buffer 0", "frame heap 0, buffer 1", "frame heap 0, buffer 2"],
    ["frame heap 1, buffer 0", "frame heap 1, buffer 1", "frame heap 1, buffer 2"],
    ["frame heap 2, buffer 0", "frame heap 2, buffer 1", "frame heap 2, buffer 2"],
    ["frame heap 3, buffer 0", "frame heap 3, buffer 1", "frame heap 3, buffer 2"],
    ["frame heap 4, buffer 0", "frame heap 4, buffer 1", "frame heap 4, buffer 2"],
    ["frame heap 5, buffer 0", "frame heap 5, buffer 1", "frame heap 5, buffer 2"],
];

/// # Safety
/// `t` is the table of the image at `image`, whose frame heaps and pool are
/// laid out.
unsafe fn flip_ranges(t: &Table, image: usize, marks: &Marks, s: &Sinks) {
    let f = &t.frame_heaps;
    for (i, &heap) in f.written_back.iter().enumerate() {
        // SAFETY: by the contract, eight bytes per heap each; the state's
        // low dword is the bottom cursor.
        let (base, state) = unsafe {
            (
                global::<usize>(image + f.base + size_of::<u64>() * heap),
                global::<u64>(image + f.state + size_of::<u64>() * heap),
            )
        };
        let start = marks.job_end(i, base).unwrap_or(base);
        let end = base + (state as u32) as usize;
        if base != 0 && end > start {
            (s.written)(start, end - start, event::FLIP);
        }
    }
    let buffers = |heap: usize| -> Vec<(usize, usize, usize)> {
        // SAFETY: by the contract, a u32 per heap each and the heap's
        // buffer slots.
        unsafe {
            let count = (global::<u32>(image + f.counts + size_of::<u32>() * heap) as usize).min(f.buffer_slots);
            let size = global::<u32>(image + f.sizes + size_of::<u32>() * heap) as usize;
            (0..count)
                .filter_map(|slot| {
                    let buffer: usize = global(image + f.buffers + f.buffer_stride * heap + size_of::<u64>() * slot);
                    (buffer != 0 && size != 0).then_some((slot, buffer, buffer + size))
                })
                .collect()
        }
    };
    let cards: Vec<(usize, usize)> = f.cards.iter().flat_map(|&heap| buffers(heap)).map(|(_, a, b)| (a, b)).collect();
    (s.cards_own)(&cards);
    // The heap's parts by name, for the check's report: every buffer of
    // frame heaps 1 to 5 and the gpupool region.
    let mut parts: Vec<(&'static str, usize, usize)> = Vec::new();
    for (heap, names) in FRAME_HEAP_BUFFERS.iter().enumerate().skip(1) {
        parts.extend(buffers(heap).into_iter().map(|(slot, a, b)| (names[slot], a, b)));
    }
    // SAFETY: by the contract: the gpupool region's address and size.
    let (pool, bytes) = unsafe { (global::<usize>(image + f.gpupool), global::<u64>(image + f.gpupool_size) as usize) };
    if pool != 0 && bytes != 0 {
        parts.push(("the gpupool region", pool, pool + bytes));
    }
    (s.regions)(&parts);
    let tp = &t.transient;
    // SAFETY: by the contract.
    let (pool, bytes) = unsafe { (global::<usize>(image + tp.pool_base), global::<u64>(image + tp.pool_size) as usize) };
    (s.transient_pool)(pool, pool + bytes);
    (s.flipped)();
}

/// The line of the detours' calls per frame over `flips` flips, and of what
/// they saw since the start ([`SEEN`]).
fn calls_line(flips: u64) -> String {
    let calls: Vec<String> = HOOK_NAMES
        .iter()
        .zip(&CALLS)
        .map(|(name, n)| format!("{name} {:.1}", n.swap(0, Ordering::Relaxed) as f64 / flips.max(1) as f64))
        .collect();
    let n = |i: usize| SEEN[i].load(Ordering::Relaxed);
    format!(
        "heap events (VICTORY_HEAP_FEED), calls per frame: {}; since the start: page walks stopped at the pool's \
         length {}, pages or cursors outside the pool {}, marks of a page's earlier lifetime {}; bytes below the \
         trimmed cursor at the nested enqueue: kicks {}, ends of phase {}; transient bytes allocated inside an async \
         kick {}; material binds ended while a material setter ran {}, waiting for a setter of the bound material {}",
        calls.join(", "),
        n(WALK_STOPPED),
        n(OUTSIDE),
        n(STALE_MARK),
        n(KICK_BELOW_TRIM),
        n(END_PHASE_BELOW_TRIM),
        n(ASYNC_KICK_ALLOCATED),
        n(BIND_WHILE_SETTING),
        n(BIND_WAITED),
    )
}

/// Each page on the freed chains of a batch's entries, the pages the title
/// releases with the batch: `each(pool, memory, page size)`.
///
/// # Safety
/// `batch` is a submit batch the title passed to an enqueue or a discard,
/// alive for the call, laid out as the table says; `t` is the table of the
/// image at `image`.
unsafe fn walk_freed(t: &Table, image: usize, marks: &Marks, batch: usize, each: impl FnMut(Option<&Pool>, usize, usize)) {
    let tp = &t.transient;
    // SAFETY: by the contract.
    unsafe { walk_pages(t, image, marks, batch, tp.entry_freed_at, tp.page_next_at, each) };
}

/// Each page on one chain of a batch's entries: the chain whose head is at
/// `head_at` of an entry and whose link is at `next_at` of a page record.
///
/// # Safety
/// As [`walk_freed`]; the two offsets are those of one of an entry's page
/// chains.
unsafe fn walk_pages(
    t: &Table,
    image: usize,
    marks: &Marks,
    batch: usize,
    head_at: usize,
    next_at: usize,
    mut each: impl FnMut(Option<&Pool>, usize, usize),
) {
    let tp = &t.transient;
    let pool = marks.pool(t, image);
    // SAFETY: by the contract, the title's global.
    let page = pool.map_or_else(|| unsafe { global::<u32>(image + tp.page_size) } as usize, |p| p.page);
    if batch == 0 || page == 0 {
        return;
    }
    // A page is on one chain at a time.
    let most = pool.map_or(WALK_GUARD, |p| p.marks.len());
    let (mut entries, mut pages) = (0, 0);
    // SAFETY: by the contract: the batch's entries and their page chains,
    // each ending at 0, every link read only when not 0.
    unsafe {
        let mut entry: usize = load(batch + tp.batch_entries_at);
        while entry != 0 {
            entries += 1;
            if entries > WALK_GUARD {
                seen(WALK_STOPPED, 1);
                return;
            }
            let mut record: usize = load(entry + head_at);
            while record != 0 {
                pages += 1;
                if pages > most {
                    seen(WALK_STOPPED, 1);
                    return;
                }
                each(pool, load(record + tp.page_memory_at), page);
                record = load(record + next_at);
            }
            entry = load(entry + tp.entry_next_at);
        }
    }
}

/// One released page at `memory`, `page` bytes: final whole, or below its
/// mark if it was kicked (the bytes above went up at the kicks); the mark
/// is forgotten.
fn release_page(s: &Sinks, pool: Option<&Pool>, memory: usize, page: usize) {
    if memory == 0 {
        seen(OUTSIDE, 1);
        return;
    }
    let end = memory + page;
    let mark = match pool.and_then(|p| p.mark(memory)) {
        Some(mark) => mark.swap(0, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match mark {
        0 => end,
        m if (memory..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > memory {
        (s.written)(memory, top - memory, event::TRANSIENT_RELEASE);
    }
}

/// What a keep-enqueue's context holds at its nested enqueue: its kept
/// page's memory (0: none), and the page it kept at its keep-enqueue before
/// with the cursor it had there, if it has left that page since.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Held {
    kept: usize,
    left: Option<(usize, usize)>,
}

/// The pages a batch of the graphics queue names, at its enqueue. Its freed
/// pages are final. So are the pages its context retired and still holds:
/// a context changes page when the current one is full and drops only its
/// own reference to the old one, while every constants block bound from it
/// keeps one until its slot is bound again or the context closes. Such a
/// page is on no freed chain and is not the kept page, and the lists the
/// batch enqueues read it (larp: the map's post-processing constants, read
/// as the page's earlier lifetime had left them in 174 of 299 frames before
/// this). Every page first taken since the context's enqueue before is on a
/// taken chain of the batch's entries, and the one other page written since
/// then is the page kept there, known by its mark. Each that is neither
/// freed nor kept goes up whole; the page kept before and left since, below
/// its mark.
///
/// # Safety
/// As [`walk_freed`].
unsafe fn enqueue_pages(t: &Table, image: usize, marks: &Marks, s: &Sinks, batch: usize, held: Held) {
    let tp = &t.transient;
    let mut freed = Vec::new();
    // SAFETY: by the contract.
    unsafe {
        walk_freed(t, image, marks, batch, |pool, memory, page| {
            freed.push(memory);
            release_page(s, pool, memory, page);
        });
        walk_pages(t, image, marks, batch, tp.entry_taken_at, tp.page_next_taken_at, |_, memory, page| {
            if memory != 0 && memory != held.kept && !freed.contains(&memory) {
                (s.written)(memory, page, event::TRANSIENT_RETIRED);
            }
        });
    }
    if let Some((memory, cursor)) = held.left
        && cursor > memory
        && let Some(mark) = marks.pool(t, image).and_then(|p| p.mark(memory))
        && mark.load(Ordering::Acquire) == cursor
    {
        (s.written)(memory, cursor - memory, event::TRANSIENT_RETIRED);
    }
}

/// A context's page state as it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageState {
    /// The page record (0: no page), the page's memory and the cursor.
    record: usize,
    memory: usize,
    cursor: usize,
    /// The bytes left below the cursor.
    left: usize,
}

/// # Safety
/// `cmdbuf` is a context's page state, laid out as `t` says.
unsafe fn page_state(t: &Table, cmdbuf: usize) -> PageState {
    let tp = &t.transient;
    // SAFETY: by the contract; the record's memory read only when there is
    // a record.
    unsafe {
        let record: usize = load(cmdbuf + tp.page_at);
        PageState {
            record,
            memory: if record == 0 { 0 } else { load(record + tp.page_memory_at) },
            cursor: load(cmdbuf + tp.cursor_at),
            left: load::<u32>(cmdbuf + tp.left_at) as usize,
        }
    }
}

/// Where a cursor stands after the trim before a keep-enqueue.
fn trimmed(t: &Table, state: PageState) -> usize {
    state.cursor - (state.cursor % t.transient.trim).min(state.left)
}

/// The kept page of `cmdbuf` as it stands: from its cursor up to its mark,
/// or to its end without one, is final, and the mark moves to the cursor.
/// The state read, if the context has a page in the pool.
///
/// # Safety
/// As [`page_state`]; `t` is the table of the image at `image`.
unsafe fn kept(t: &Table, image: usize, marks: &Marks, s: &Sinks, cmdbuf: usize) -> Option<PageState> {
    // SAFETY: by the contract.
    let state = unsafe { page_state(t, cmdbuf) };
    if state.record == 0 {
        return None;
    }
    let pool = marks.pool(t, image)?;
    let end = state.memory + pool.page;
    if state.memory == 0 || !(state.memory..=end).contains(&state.cursor) {
        seen(OUTSIDE, 1);
        return None;
    }
    // A page outside the pool has no mark: its kicks and its release each
    // tell it whole.
    let previous = match pool.mark(state.memory) {
        Some(mark) => mark.swap(state.cursor, Ordering::AcqRel),
        None => {
            seen(OUTSIDE, 1);
            0
        }
    };
    let top = match previous {
        0 => end,
        m if (state.cursor..=end).contains(&m) => m,
        _ => {
            seen(STALE_MARK, 1);
            end
        }
    };
    if top > state.cursor {
        (s.written)(state.cursor, top - state.cursor, event::TRANSIENT_KICK);
    }
    Some(state)
}

/// A keep-enqueue of the graphics queue running on this thread: its
/// context's page state, that state at the outer function's entry, and the
/// count of [`SEEN`] for the cursor's fall beyond the trim.
#[derive(Clone, Copy)]
struct Keeping {
    cmdbuf: usize,
    entry: PageState,
    below_trim: usize,
}

thread_local! {
    /// The keep-enqueue this thread is in, until the nested enqueue takes
    /// it or the outer function returns.
    static KEEPING: Cell<Option<Keeping>> = const { Cell::new(None) };
}

/// The note of a keep-enqueue, cleared when the outer function returns.
struct KeepNote(Option<Keeping>);

impl KeepNote {
    fn new(keeping: Keeping) -> Self {
        KeepNote(KEEPING.replace(Some(keeping)))
    }
}

impl Drop for KeepNote {
    fn drop(&mut self) {
        KEEPING.set(self.0);
    }
}

/// The note for a keep-enqueue of `cmdbuf` at the outer function's entry.
///
/// # Safety
/// As [`page_state`].
unsafe fn keep_note(t: &Table, cmdbuf: usize, below_trim: usize) -> KeepNote {
    // SAFETY: by the contract.
    KeepNote::new(Keeping { cmdbuf, entry: unsafe { page_state(t, cmdbuf) }, below_trim })
}

/// At the nested enqueue of a keep-enqueue on this thread (after the list
/// close and the trim, before anything is posted): the kept page from the
/// cursor as it stands now, and how far the cursor fell beyond the trim
/// since the outer entry, on the same page. What the context holds, for
/// [`enqueue_pages`].
///
/// # Safety
/// As [`kept`]; the note's page state is the title's, alive while the outer
/// function runs.
unsafe fn kept_at_enqueue(t: &Table, image: usize, marks: &Marks, s: &Sinks, keeping: Keeping) -> Held {
    // SAFETY: by the contract.
    let now = unsafe { kept(t, image, marks, s, keeping.cmdbuf) };
    let mut last = marks.last_kept.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(now) = now else {
        last.remove(&keeping.cmdbuf);
        return Held::default();
    };
    let before = last.insert(keeping.cmdbuf, (now.memory, now.cursor));
    drop(last);
    if now.record == keeping.entry.record {
        let expected = trimmed(t, keeping.entry);
        if now.cursor < expected {
            seen(keeping.below_trim, (expected - now.cursor) as u64);
        }
    }
    Held { kept: now.memory, left: before.filter(|b| b.0 != now.memory) }
}

/// In place of the graphics queue's enqueue `(batch, ...)`: a keep-enqueue
/// this thread is in reports its context's kept page; the batch's freed
/// pages are final, and the pages its context retired and still holds; then
/// the function.
extern "system" fn enqueueing_lists(batch: usize, b: usize, c: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(ENQUEUE_LISTS) };
    called(ENQUEUE_LISTS);
    let Some(s) = feeding() else {
        return original(batch, b, c);
    };
    let image = IMAGE.load(Ordering::Relaxed);
    // SAFETY: the context of the keep-enqueue this call is nested in, on
    // this thread.
    let held = KEEPING.take().map_or_else(Held::default, |keeping| unsafe { kept_at_enqueue(&TABLE, image, &MARKS, s, keeping) });
    // SAFETY: the batch the title passed, alive for this call.
    unsafe { enqueue_pages(&TABLE, image, &MARKS, s, batch, held) };
    original(batch, b, c)
}

/// In place of a compute queue's enqueue `(queue, batch, ...)`: the batch's
/// freed pages are final; then the function.
extern "system" fn enqueueing_batch(queue: usize, batch: usize, c: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(ENQUEUE_BATCH) };
    called(ENQUEUE_BATCH);
    if let Some(s) = feeding() {
        // SAFETY: the batch the title passed, alive for this call.
        unsafe { walk_freed(&TABLE, IMAGE.load(Ordering::Relaxed), &MARKS, batch, |pool, memory, page| release_page(s, pool, memory, page)) };
    }
    original(queue, batch, c)
}

/// In place of the discard of a batch `(queue, batch)`: its freed pages go
/// back to the free list unexecuted; nothing goes up (no list reads them),
/// and their marks are forgotten. Then the function.
extern "system" fn discarding(queue: usize, batch: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(DISCARD_BATCH) };
    called(DISCARD_BATCH);
    if feeding().is_some() {
        // SAFETY: the batch the title passed, alive for this call.
        unsafe { forget_marks(&TABLE, IMAGE.load(Ordering::Relaxed), &MARKS, batch) };
    }
    original(queue, batch)
}

/// The marks of the pages on a batch's freed chains are forgotten.
///
/// # Safety
/// As [`walk_freed`].
unsafe fn forget_marks(t: &Table, image: usize, marks: &Marks, batch: usize) {
    // SAFETY: by the contract.
    unsafe {
        walk_freed(t, image, marks, batch, |pool, memory, _| {
            if let Some(mark) = pool.and_then(|p| p.mark(memory)) {
                mark.store(0, Ordering::Release);
            }
        })
    };
}

/// In place of a graphics context's kick `(cmdbuf, &token, ctx)`: noted on
/// this thread for the nested enqueue, which reports the kept page after the
/// close and the trim; then the function.
extern "system" fn kicking(cmdbuf: usize, token: usize, ctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(KICK) };
    called(KICK);
    // SAFETY: the context's page state the title passed, alive for this
    // call.
    let _note = feeding().map(|_| unsafe { keep_note(&TABLE, cmdbuf, KICK_BELOW_TRIM) });
    original(cmdbuf, token, ctx)
}

/// In place of the end of a phase `(ctx)`: when the context's flag says it
/// enqueues, as [`kicking`] for its page state; then the function.
extern "system" fn phase_submitting(ctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(END_PHASE_SUBMIT) };
    called(END_PHASE_SUBMIT);
    // SAFETY: the context the title passed, alive for this call: its flag
    // byte and its page state.
    let _note = feeding().and_then(|_| unsafe { end_phase_note(&TABLE, ctx) });
    original(ctx)
}

/// The note of an end of phase of `ctx`, if its flag says it enqueues.
///
/// # Safety
/// `ctx` is a graphics context laid out as `t` says.
unsafe fn end_phase_note(t: &Table, ctx: usize) -> Option<KeepNote> {
    let tp = &t.transient;
    // SAFETY: by the contract.
    unsafe {
        (load::<u8>(ctx + tp.submit_flag_at) == tp.submit_flag)
            .then(|| keep_note(t, ctx + tp.context_cmdbuf_at, END_PHASE_BELOW_TRIM))
    }
}

/// In place of an async compute context's kick `(cmdbuf, &token, cctx)`: the
/// kept page from its cursor at entry is final (the batch may be enqueued
/// on another thread before the function returns); then the function, and
/// if the cursor fell beyond the trim meanwhile on the same page, those
/// bytes too, counted, with the mark lowered to the cursor.
extern "system" fn kicking_async(cmdbuf: usize, token: usize, cctx: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(KICK_ASYNC) };
    called(KICK_ASYNC);
    let Some(s) = feeding() else {
        return original(cmdbuf, token, cctx);
    };
    let image = IMAGE.load(Ordering::Relaxed);
    // SAFETY: the context's page state the title passed, alive for this
    // call and after it.
    let entry = unsafe { kept(&TABLE, image, &MARKS, s, cmdbuf) };
    let result = original(cmdbuf, token, cctx);
    if let Some(entry) = entry {
        // SAFETY: as above.
        unsafe { kicked_async(&TABLE, image, &MARKS, s, cmdbuf, entry) };
    }
    result
}

/// After an async kick whose page state was `entry` at its entry.
///
/// # Safety
/// As [`kept`].
unsafe fn kicked_async(t: &Table, image: usize, marks: &Marks, s: &Sinks, cmdbuf: usize, entry: PageState) {
    // SAFETY: by the contract.
    let now = unsafe { page_state(t, cmdbuf) };
    let expected = trimmed(t, entry);
    if now.record == entry.record && now.cursor < expected {
        (s.written)(now.cursor, entry.cursor - now.cursor, event::TRANSIENT_KICK);
        if let Some(mark) = marks.pool(t, image).and_then(|p| p.mark(entry.memory)) {
            mark.store(now.cursor, Ordering::Release);
        }
        seen(ASYNC_KICK_ALLOCATED, (expected - now.cursor) as u64);
    }
}

/// A material's instances as its structures hold them now.
struct Instances {
    /// S, the handles H (0: none), the blocks n and the table's slots t.
    shader: usize,
    handles: usize,
    blocks: usize,
    slots: usize,
}

/// # Safety
/// `material` is 0 or a material the title passed, alive for the call, laid
/// out as `t` says.
unsafe fn instances(t: &Table, material: usize) -> Option<Instances> {
    let m = &t.materials;
    if material == 0 {
        return None;
    }
    // SAFETY: by the contract: P at +0, S at P+0, each read only when not 0.
    unsafe {
        let p: usize = load(material);
        if p == 0 {
            return None;
        }
        let shader: usize = load(p);
        if shader == 0 {
            return None;
        }
        Some(Instances {
            shader,
            handles: load(material + m.handles_at),
            blocks: usize::from(load::<u8>(shader + m.block_count_at)),
            slots: usize::from(load::<u8>(p + m.table_slots_at)),
        })
    }
}

/// Handle `i` of the instances (its pointer at +0).
fn handle(t: &Table, of: &Instances, i: usize) -> usize {
    of.handles + t.materials.handle * i
}

/// # Safety
/// `of` was read by [`instances`] with handles; handle `i` exists.
unsafe fn stamp(t: &Table, of: &Instances, i: usize) -> u64 {
    // SAFETY: by the contract.
    unsafe { load(handle(t, of, i) + t.materials.stamp_at) }
}

/// Block `k`'s instance is final.
///
/// # Safety
/// `of` was read by [`instances`] with handles.
unsafe fn block_written(t: &Table, s: &Sinks, of: &Instances, k: usize) {
    if k >= of.blocks {
        return;
    }
    // SAFETY: by the contract: handle k of n, and the shader's sizes (u16
    // each), read only when not 0.
    unsafe {
        let sizes: usize = load(of.shader + t.materials.block_sizes_at);
        if sizes == 0 {
            return;
        }
        let size = usize::from(load::<u16>(sizes + size_of::<u16>() * k));
        let ptr: usize = load(handle(t, of, k));
        if ptr != 0 && size != 0 {
            (s.written)(ptr, size, event::MATERIAL);
        }
    }
}

/// The texture-index table's instance is final.
///
/// # Safety
/// `of` was read by [`instances`] with handles.
unsafe fn table_written(t: &Table, s: &Sinks, of: &Instances) {
    if of.slots == 0 {
        return;
    }
    // SAFETY: by the contract: with slots, the handles are n + 1 and the
    // table's is H[n].
    let ptr: usize = unsafe { load(handle(t, of, of.blocks)) };
    if ptr != 0 {
        (s.written)(ptr, t.materials.table_slot * of.slots, event::MATERIAL);
    }
}

/// The setters of a material's instances in flight (a parameter's, a
/// texture index's, the rebuild of the indices), by the material each was
/// passed, one entry per setter. A setter that replaces a stamped instance
/// stores the new handle before it fills the new instance, and one that
/// finds the instance unstamped writes it in place; neither holds anything
/// against a bind. A bind in between binds and stamps the handle as it then
/// stands, and the bytes its detour took are of an instance still being
/// written; the card reads them when the list runs, which can come before
/// the setter's own statement at its return (on the console the card reads
/// memory at that moment, long after). So a bind whose material has a
/// setter in flight ends only when that setter's statement is made
/// ([`setters_done`]). The setters take no lock a waiting bind holds, and
/// none of them calls a bind, so the wait cannot hold up what it waits for
/// (larp's reading of the title's code).
struct Setters {
    materials: Mutex<Vec<usize>>,
    done: Condvar,
}

static SETTERS: Setters = Setters { materials: Mutex::new(Vec::new()), done: Condvar::new() };

/// How many entries [`SETTERS`] holds: read by every bind with no lock.
static SETTING: AtomicUsize = AtomicUsize::new(0);

/// A setter of the material's instances in flight on this thread, from
/// before its function to after its statement.
struct Setting(usize);

impl Setting {
    /// Entered before the title's function: the count's increment is a
    /// locked instruction, visible before any store or load of the function.
    fn new(material: usize) -> Self {
        let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        materials.push(material);
        SETTING.fetch_add(1, Ordering::SeqCst);
        Setting(material)
    }
}

impl Drop for Setting {
    /// Left after the setter's statement is made.
    fn drop(&mut self) {
        let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = materials.iter().position(|&m| m == self.0) {
            materials.swap_remove(i);
        }
        SETTING.fetch_sub(1, Ordering::SeqCst);
        drop(materials);
        SETTERS.done.notify_all();
    }
}

/// At the end of a bind of `material`, with a setter in flight somewhere:
/// waits until no setter of `material` is.
fn setters_done(material: usize) {
    seen(BIND_WHILE_SETTING, 1);
    let mut materials = SETTERS.materials.lock().unwrap_or_else(PoisonError::into_inner);
    if !materials.contains(&material) {
        return;
    }
    seen(BIND_WAITED, 1);
    while materials.contains(&material) {
        materials = SETTERS.done.wait(materials).unwrap_or_else(PoisonError::into_inner);
    }
}

/// The instances of the material at `material`, as its writer left them:
/// every block (`blocks`), the table (`table`).
///
/// # Safety
/// `material` is 0 or a material the title passed to a writer, alive at its
/// return.
unsafe fn material_written(t: &Table, s: &Sinks, material: usize, blocks: bool, table: bool) {
    // SAFETY: by the contract; the handles read only when not 0.
    unsafe {
        let Some(of) = instances(t, material).filter(|of| of.handles != 0) else {
            return;
        };
        if blocks {
            for k in 0..of.blocks {
                block_written(t, s, &of, k);
            }
        }
        if table {
            table_written(t, s, &of);
        }
    }
}

/// In place of the creation of a material's instances `(material)`: the
/// function, then every block and the table.
extern "system" fn material_created(material: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(MATERIAL_CREATE) };
    called(MATERIAL_CREATE);
    let result = original(material);
    if let Some(s) = feeding() {
        // SAFETY: the material the title passed, alive at the return.
        unsafe { material_written(&TABLE, s, material, true, true) };
    }
    result
}

/// The block parameter `param` (a byte, from 1; 0 writes nothing) of
/// `material` names, if it is a constant parameter or `any`.
///
/// # Safety
/// `material` is a material the title passed, alive at the return.
unsafe fn param_written(t: &Table, s: &Sinks, material: usize, param: usize, any: bool) {
    let param = param & 0xff;
    if param == 0 {
        return;
    }
    let m = &t.materials;
    // SAFETY: by the contract: the shader's parameter table (read only when
    // not 0), the parameter's kind and the block it names.
    unsafe {
        if let Some(of) = instances(t, material).filter(|of| of.handles != 0) {
            let params: usize = load(of.shader + m.params_at);
            if params != 0 {
                let record = params + m.param_stride * (param - 1);
                if any || load::<u8>(record + m.param_kind_at) == m.param_constant {
                    block_written(t, s, &of, usize::from(load::<u16>(record + m.param_block_at)));
                }
            }
        }
    }
}

/// In place of the setter of a parameter `(material, param, source, size)`:
/// the function, then the parameter's block (its handle read after the
/// function, which may have replaced it). A setter in flight from before
/// the function to after the block.
extern "system" fn material_param_set(material: usize, param: usize, source: usize, size: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { original(MATERIAL_SET_PARAM) };
    called(MATERIAL_SET_PARAM);
    if feeding().is_none() {
        return original(material, param, source, size);
    }
    let _setting = Setting::new(material);
    let result = original(material, param, source, size);
    if let Some(s) = feeding() {
        // SAFETY: the material the title passed, alive at the return.
        unsafe { param_written(&TABLE, s, material, param, true) };
    }
    result
}

/// In place of the copy of a parameter `(material, param, source, source
/// param)`: the function, then, for a constant parameter, its block, which
/// the function wrote whole in place whatever the instance's stamp.
extern "system" fn material_param_copied(material: usize, param: usize, source: usize, source_param: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { original(MATERIAL_COPY_PARAM) };
    called(MATERIAL_COPY_PARAM);
    let result = original(material, param, source, source_param);
    if let Some(s) = feeding() {
        // SAFETY: the material the title passed, alive at the return.
        unsafe { param_written(&TABLE, s, material, param, false) };
    }
    result
}

/// In place of the setter of a texture index `(material, slot)`: the
/// function, then the table; its value passed back. A setter in flight.
extern "system" fn material_texture_set(material: usize, slot: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { original(MATERIAL_SET_TEXTURE) };
    called(MATERIAL_SET_TEXTURE);
    if feeding().is_none() {
        return original(material, slot);
    }
    let setting = Setting::new(material);
    let result = original(material, slot);
    if let Some(s) = feeding() {
        // SAFETY: the material the title passed, alive at the return.
        unsafe { material_written(&TABLE, s, material, false, true) };
    }
    drop(setting);
    result
}

/// In place of the rebuild of the texture indices `(material)`: the
/// function, then the table. A setter in flight.
extern "system" fn material_textures_rebuilt(material: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(MATERIAL_REBUILD_TEXTURES) };
    called(MATERIAL_REBUILD_TEXTURES);
    if feeding().is_none() {
        return original(material);
    }
    let setting = Setting::new(material);
    let result = original(material);
    if let Some(s) = feeding() {
        // SAFETY: the material the title passed, alive at the return.
        unsafe { material_written(&TABLE, s, material, false, true) };
    }
    drop(setting);
    result
}

/// What a bind of `material` with `descriptor` finds final before the
/// function: each handle the descriptor names whose stamp is 0 (bound for
/// the first time since it was written; a later writer of a stamped handle
/// replaces it).
///
/// # Safety
/// The material and the descriptor the title passed, alive for the call,
/// laid out as `t` says.
unsafe fn bind_named(t: &Table, s: &Sinks, material: usize, descriptor: usize) {
    let m = &t.materials;
    // SAFETY: by the contract: the descriptor's bytes as the table lays them
    // out, the handles it names.
    unsafe {
        let Some(of) = instances(t, material).filter(|of| of.handles != 0) else {
            return;
        };
        let root: u8 = load(descriptor + m.bind_root_at);
        let view: u8 = load(descriptor + m.bind_view_at);
        if (root != m.no_root_constant || view != 0) && of.slots != 0 && stamp(t, &of, of.blocks) == 0 {
            table_written(t, s, &of);
        }
        let textures = usize::from(load::<u8>(descriptor + m.bind_textures_at));
        let blocks_at = descriptor + m.bind_textures_at + 1 + textures;
        let named = usize::from(load::<u8>(blocks_at));
        for j in 0..named {
            let k = usize::from(load::<u8>(blocks_at + 1 + j));
            if k < of.blocks && stamp(t, &of, k) == 0 {
                block_written(t, s, &of, k);
            }
        }
    }
}

/// In place of the bind of a material's instances `(material, ctx,
/// descriptor)`: [`bind_named`]; then the function, which reads the handles
/// again, binds and stamps them all; then, while a setter of the material
/// is in flight, the wait for its statement ([`setters_done`]). The
/// function's stamps and the load of [`SETTING`] are kept in order by a
/// full fence: a setter that the load does not see had not entered when the
/// stamps were stored, so its stamp test finds them and it writes a new
/// instance this bind did not name. Once per draw.
extern "system" fn material_binding(material: usize, ctx: usize, descriptor: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { original(MATERIAL_BIND) };
    called(MATERIAL_BIND);
    let Some(s) = feeding().filter(|_| descriptor != 0) else {
        return original(material, ctx, descriptor);
    };
    // SAFETY: the material and the descriptor the title passed.
    unsafe { bind_named(&TABLE, s, material, descriptor) };
    let result = original(material, ctx, descriptor);
    fence(Ordering::SeqCst);
    if SETTING.load(Ordering::Relaxed) != 0 {
        setters_done(material);
    }
    result
}

/// The record a rebuild returning `result` wrote.
///
/// # Safety
/// `t` is the table of the image at `image`.
unsafe fn record_written(t: &Table, image: usize, s: &Sinks, result: u64) {
    let r = &t.record_pool;
    // SAFETY: the title's global, the pool's descriptor (read only when not
    // 0): its records' base and stride.
    unsafe {
        let pool: usize = global(image + r.pool);
        if pool != 0 {
            let records: usize = load(pool + r.records_at);
            let stride = load::<u32>(pool + r.stride_at) as usize;
            let index = (result & r.index_mask) as usize;
            if records != 0 {
                (s.written)(records + index * stride, r.record, event::RECORD_POOL);
            }
        }
    }
}

/// In place of the record pool's rebuild `(set)`: whether it writes a
/// record is read at entry; then the function, and the record it wrote, by
/// the index it returns (passed back).
extern "system" fn record_rebuilt(set: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(RECORD_REBUILD) };
    called(RECORD_REBUILD);
    if feeding().is_none() {
        return original(set);
    }
    // SAFETY: the set the title passed, alive for this call.
    let writes = set != 0 && unsafe { load::<i64>(set + TABLE.record_pool.rebuild_at) } < 0;
    let result = original(set);
    if writes && let Some(s) = feeding() {
        // SAFETY: the table of this image.
        unsafe { record_written(&TABLE, IMAGE.load(Ordering::Relaxed), s, result) };
    }
    result
}

/// The draw record of the draw packet item at `item`, which its build
/// writes on every path after its write-backs.
///
/// # Safety
/// `item` is 0 or an item the title passed, alive at the return.
unsafe fn draw_record_written(t: &Table, s: &Sinks, item: usize) {
    if item == 0 {
        return;
    }
    // SAFETY: by the contract.
    let record: usize = unsafe { load(item + t.draw_record_at) };
    if record != 0 {
        (s.written)(record, t.draw_record, event::DRAW_PACKET);
    }
}

/// In place of a draw packet's build `(item, model, a, b, e)` (the fifth on
/// the stack, passed on there): the function, then the item's draw record.
extern "system" fn drawpacket_built(item: usize, model: usize, a: u64, b: u64, e: u64) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize, usize, u64, u64, u64) -> u64 = unsafe { original(DRAWPACKET_BUILD) };
    called(DRAWPACKET_BUILD);
    let result = original(item, model, a, b, e);
    if let Some(s) = feeding() {
        // SAFETY: the item the title passed; its caller uses it after the
        // call, so it is alive at the return.
        unsafe { draw_record_written(&TABLE, s, item) };
    }
    result
}

/// The draw packet item of `entity` for `view` with sub-item 0, as the
/// finish job finds it; 0 if it has none.
///
/// # Safety
/// `entity` is an entity the title's list for the view names, alive while
/// the view's finish job runs, laid out as `t` says.
unsafe fn view_item(t: &Table, entity: usize, view: u32) -> usize {
    let v = &t.view_items;
    // SAFETY: by the contract: the entity's count of items and their
    // addresses, each item's key read only when the address is not 0.
    unsafe {
        let count = (load::<u32>(entity + v.item_count_at) as usize).min(v.items_most);
        for i in 0..count {
            let item: usize = load(entity + v.items_at + size_of::<u64>() * i);
            if item == 0 {
                continue;
            }
            let key: u32 = load(item + v.item_key_at);
            if key >> v.view_shift == view && (key >> v.sub_shift) & v.sub_mask == 0 {
                return item;
            }
        }
    }
    0
}

/// After a view's finish job filled its items' instance lists: each list of
/// the items of the view's CPU-path entities, whole (as many entries as the
/// item's draw record says; the function fills a part).
///
/// # Safety
/// `vis` is the view the title passed, alive at the return; `t` is the table
/// of the image at `image`.
unsafe fn view_lists_written(t: &Table, image: usize, s: &Sinks, vis: usize) {
    let v = &t.view_items;
    if vis == 0 {
        return;
    }
    // SAFETY: by the contract: the view's list of CPU-path instances, which
    // the function has just walked and no other thread changes while the
    // view's job runs; each entity and item as the function read them.
    unsafe {
        let view = load::<i32>(vis + v.view_at);
        if view < 0 {
            return;
        }
        let list = image + v.lists + v.list_stride * view as usize;
        let count = global::<u32>(list + v.count_at) as usize;
        let entries: usize = global(list + v.entries_at);
        if entries == 0 {
            return;
        }
        // Consecutive entries of one entity are the rule: its item is told
        // once.
        let (mut last, mut told) = (0, 0);
        for i in 0..count.min(WALK_GUARD) {
            let entity: usize = load(entries + v.entry * i + v.entry_entity_at);
            if entity == 0 || entity == last || load::<u8>(entity + v.skip_at) & v.skip_bit != 0 {
                continue;
            }
            last = entity;
            let item = view_item(t, entity, view as u32);
            if item == 0 || item == told {
                continue;
            }
            told = item;
            let record: usize = load(item + t.draw_record_at);
            if record == 0 {
                continue;
            }
            let bytes = load::<u32>(record + v.record_count_at) as usize * v.list_entry;
            for lod in 0..v.lods {
                let lod_list: usize = load(item + v.lod_lists_at + size_of::<u64>() * lod);
                if lod_list != 0 && bytes != 0 {
                    (s.written)(lod_list, bytes, event::INSTANCE_LISTS);
                }
            }
        }
        if count > WALK_GUARD {
            seen(WALK_STOPPED, 1);
        }
    }
}

/// In place of a view finish job's first function `(vis)`: the function,
/// then the instance lists it filled, final now (the view's phases are
/// recorded only after the job that follows releases the view's waiters).
extern "system" fn view_finished(vis: usize) -> u64 {
    // SAFETY: the function as it was.
    let original: extern "system" fn(usize) -> u64 = unsafe { original(VIEW_FINISH) };
    called(VIEW_FINISH);
    let result = original(vis);
    if let Some(s) = feeding() {
        // SAFETY: the view the title passed, alive at the return (its finish
        // job goes on with it).
        unsafe { view_lists_written(&TABLE, IMAGE.load(Ordering::Relaxed), s, vis) };
    }
    result
}

/// The handlers, by index into [`Table::sites`].
fn handlers() -> [usize; HOOKS] {
    let mut h = [0usize; HOOKS];
    h[FLIP] = flipping as *const () as usize;
    h[ENQUEUE_LISTS] = enqueueing_lists as *const () as usize;
    h[ENQUEUE_BATCH] = enqueueing_batch as *const () as usize;
    h[DISCARD_BATCH] = discarding as *const () as usize;
    h[KICK] = kicking as *const () as usize;
    h[KICK_ASYNC] = kicking_async as *const () as usize;
    h[END_PHASE_SUBMIT] = phase_submitting as *const () as usize;
    h[MATERIAL_CREATE] = material_created as *const () as usize;
    h[MATERIAL_SET_PARAM] = material_param_set as *const () as usize;
    h[MATERIAL_COPY_PARAM] = material_param_copied as *const () as usize;
    h[MATERIAL_SET_TEXTURE] = material_texture_set as *const () as usize;
    h[MATERIAL_REBUILD_TEXTURES] = material_textures_rebuilt as *const () as usize;
    h[MATERIAL_BIND] = material_binding as *const () as usize;
    h[RECORD_REBUILD] = record_rebuilt as *const () as usize;
    h[DRAWPACKET_BUILD] = drawpacket_built as *const () as usize;
    h[VIEW_FINISH] = view_finished as *const () as usize;
    h
}

/// Places every detour in the image of `size` bytes at `base`, each through
/// the bytes its hash names, all checked before any is written, and sends
/// what they hear to `sinks`. Says in the log what became of them. Until
/// every one is placed (and if one is not), each placed one only calls its
/// function. The cache write-back comes through [`written_back`], which the
/// caller hands to the flush hook's handler.
///
/// # Safety
/// The image is mapped at `base` and no title thread runs yet.
pub unsafe fn install(base: usize, size: usize, sinks: Sinks) -> Result<(), crate::detour::Error> {
    let done = (|| {
        for site in &TABLE.sites {
            // SAFETY: by the caller.
            unsafe { crate::detour::displaced(base, size, site) }?;
        }
        IMAGE.store(base, Ordering::Release);
        let _ = SINKS.set(sinks);
        let hooks = handlers();
        for (row, site) in TABLE.sites.iter().enumerate() {
            // SAFETY: by the caller; the site's bytes were checked above and
            // each handler takes its function's arguments.
            unsafe { crate::detour::detour(base, size, site, hooks[row], &ORIGINALS[row]) }?;
        }
        HOOKED.store(true, Ordering::Release);
        Ok(())
    })();
    match &done {
        Ok(()) => tracing::info!(
            "heap events: the {HOOKS} functions whose calls state that a range of the title's graphics heap is written \
             detoured; its cache write-backs come through the flush hook (VICTORY_HEAP_FEED)"
        ),
        Err(why) => tracing::warn!(%why, "heap events: not hooked; the graphics heap is not fed, its buffers are copied as before"),
    }
    done
}

/// With the feed's detours placed: the constant uploads patched to allocate
/// on 256 bytes ([`ALIGNMENTS`]), all checked before any is written. How
/// many were patched; said in the log.
///
/// # Safety
/// As [`install`].
pub unsafe fn align_constants(base: usize, size: usize) -> usize {
    // SAFETY: by the caller.
    if let Some(why) = ALIGNMENTS.iter().find_map(|p| unsafe { crate::detour::patched(base, size, p) }.err()) {
        tracing::warn!(%why, "heap events: the constant uploads not patched to 256 bytes; tables' constants of the heap are filled as before");
        return 0;
    }
    let mut done = 0;
    for patch in &ALIGNMENTS {
        // SAFETY: by the caller; checked above.
        match unsafe { crate::detour::patch(base, size, patch) } {
            Ok(()) => done += 1,
            Err(why) => tracing::warn!(%why, at = format_args!("{:#x}", patch.at), "heap events: a constant upload not patched"),
        }
    }
    tracing::info!(
        "heap events: {done} of {} constant uploads allocate on 256 bytes (a table's constants in the fed heap are bound where they are)",
        ALIGNMENTS.len()
    );
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_detours_go_in_only_when_a_switch_asks_and_never_by_the_ab() {
        assert!(!wanted_from(None, None, Arch::Old), "off by default: the title as it is");
        for v in ["", "0", "yes", "2", " 1"] {
            assert!(!wanted_from(Some(v), Some(v), Arch::Old), "{v:?}");
        }
        assert!(wanted_from(Some("1"), None, Arch::Old));
        assert!(wanted_from(None, Some("1"), Arch::Old), "VICTORY_LARP=1: every part");
        assert!(wanted_from(None, None, Arch::New), "VICTORY_ARCH=new: every part");
        assert!(!wanted_from(Some("0"), Some("1"), Arch::New), "its own 0 wins over both");
        assert!(align_wanted_from(None));
        assert!(align_wanted_from(Some("0")));
        assert!(!align_wanted_from(Some("1")), "VICTORY_HEAP_FEED_FILLS=1: the constants as before");
    }

    /// Every site can be detoured as written, holds a hash only, and lies at
    /// its own offset; the flip's RIP-relative load is re-aimed. The patches
    /// put six bytes of ours over six.
    #[test]
    fn the_sites_are_well_formed_and_apart() {
        for site in &TABLE.sites {
            assert_eq!(crate::detour::well_formed(site), Ok(()), "{site:?}");
        }
        let mut at: Vec<usize> = TABLE.sites.iter().map(|s| s.at).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), HOOKS, "one function per detour");
        assert_eq!(TABLE.sites[FLIP].rip_relative, &[3]);
        // None of them is the flush hook's (the write-back is that hook's).
        assert!(TABLE.sites.iter().all(|s| s.at != crate::flush_hook::SITES[0].at));
        for p in &ALIGNMENTS {
            assert_eq!(crate::detour::patch_well_formed(p), Ok(()), "{p:?}");
        }
        assert_eq!(event::NAMES.len(), usize::from(event::INSTANCE_LISTS) + 1);
        assert_eq!(HOOK_NAMES.len(), HOOKS + 1);
    }

    thread_local! {
        static TOLD: RefCell<Vec<(usize, usize, u8)>> = const { RefCell::new(Vec::new()) };
        static OWN: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
        static PARTS: RefCell<Vec<(&'static str, usize, usize)>> = const { RefCell::new(Vec::new()) };
        static POOL: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        static FLIPPED: Cell<u32> = const { Cell::new(0) };
    }

    fn told() -> Vec<(usize, usize, u8)> {
        TOLD.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }

    const TEST_SINKS: Sinks = Sinks {
        on: || true,
        written: |a, n, e| TOLD.with(|t| t.borrow_mut().push((a, n, e))),
        cards_own: |r| OWN.with(|o| *o.borrow_mut() = r.to_vec()),
        regions: |r| PARTS.with(|p| *p.borrow_mut() = r.to_vec()),
        transient_pool: |a, b| POOL.with(|p| p.set((a, b))),
        flipped: || FLIPPED.with(|f| f.set(f.get() + 1)),
    };

    /// Memory of ours laid out as the title's: eight-byte words, written and
    /// read by byte offset.
    struct Memory(Vec<u64>);

    impl Memory {
        fn new(bytes: usize) -> Memory {
            Memory(vec![0; bytes.div_ceil(8)])
        }
        fn at(&self, offset: usize) -> usize {
            self.0.as_ptr() as usize + offset
        }
        fn put<T: Copy>(&mut self, offset: usize, value: T) {
            assert!(offset + size_of::<T>() <= self.0.len() * 8);
            // SAFETY: inside our words.
            unsafe { ((self.0.as_mut_ptr() as usize + offset) as *mut T).write_unaligned(value) };
        }
    }

    /// A small table for synthetic memory: the build's structure offsets,
    /// the globals at offsets of a small image.
    fn small_table() -> Table {
        let mut t = TABLE;
        t.frame_heaps = FrameHeaps {
            base: 0x100,
            state: 0x140,
            buffers: 0x200,
            buffer_stride: 0x18,
            buffer_slots: 3,
            sizes: 0x300,
            counts: 0x340,
            written_back: [1, 2, 3],
            cards: [4],
            gpupool: 0x380,
            gpupool_size: 0x388,
        };
        t.transient.pool_base = 0x400;
        t.transient.pool_size = 0x408;
        t.transient.page_count = 0x410;
        t.transient.page_size = 0x414;
        t.record_pool.pool = 0x420;
        t.view_items.lists = 0x500;
        t
    }

    #[test]
    fn the_flip_states_what_the_job_did_not_write_back_and_the_cards_own() {
        let t = small_table();
        let mut image = Memory::new(0x1000);
        let f = t.frame_heaps;
        // Heaps 1 to 3 with bases and bottom cursors; heap 2's job wrote back
        // up to +0x300 of its 0x500; heap 3's job wrote another buffer.
        for (heap, base, cursor) in [(1usize, 0x1_0000usize, 0x200u32), (2, 0x2_0000, 0x500), (3, 0x3_0000, 0x80)] {
            image.put(f.base + 8 * heap, base);
            image.put(f.state + 8 * heap, u64::from(cursor) | 0xdead_0000_0000_0000);
        }
        // Heap 4 (the card's) with two buffers of 0x1000, slot 2 empty.
        image.put(f.counts + 4 * 4, 3u32);
        image.put(f.sizes + 4 * 4, 0x1000u32);
        image.put(f.buffers + f.buffer_stride * 4, 0x4_0000usize);
        image.put(f.buffers + f.buffer_stride * 4 + 8, 0x4_8000usize);
        image.put(f.gpupool, 0x9_0000usize);
        image.put(f.gpupool_size, 0x4000u64);
        image.put(t.transient.pool_base, 0x10_0000usize);
        image.put(t.transient.pool_size, 0x8_0000u64);
        let marks = Marks::new();
        let base = image.at(0);
        // SAFETY: the synthetic image holds the table's globals.
        unsafe {
            on_write_back(&t, base, &marks, &TEST_SINKS, 0x2_0000, 0x300);
            on_write_back(&t, base, &marks, &TEST_SINKS, 0x7_0000, 0x40);
            on_write_back(&t, base, &marks, &TEST_SINKS, 0x2_0000, 0);
            on_write_back(&t, base, &marks, &TEST_SINKS, 0x2_0000, 0x300);
        }
        assert_eq!(told(), vec![(0x2_0000, 0x300, 0), (0x7_0000, 0x40, 0), (0x2_0000, 0x300, 0)], "a length of 0 names no byte");
        marks.job_wrote(2, 0x3_8000, 0x3_8040);
        // SAFETY: as above.
        unsafe { flip_ranges(&t, base, &marks, &TEST_SINKS) };
        assert_eq!(
            told(),
            vec![(0x1_0000, 0x200, event::FLIP), (0x2_0300, 0x200, event::FLIP), (0x3_0000, 0x80, event::FLIP)],
            "heap 1 whole, heap 2 from the job's mark, heap 3 whole (the job's mark was of another buffer)"
        );
        assert_eq!(OWN.with(|o| o.borrow().clone()), vec![(0x4_0000, 0x4_1000), (0x4_8000, 0x4_9000)]);
        assert!(PARTS.with(|p| p.borrow().contains(&("the gpupool region", 0x9_0000, 0x9_4000))));
        assert!(PARTS.with(|p| p.borrow().contains(&("frame heap 4, buffer 1", 0x4_8000, 0x4_9000))));
        assert_eq!(POOL.with(Cell::get), (0x10_0000, 0x18_0000));
        assert_eq!(FLIPPED.with(Cell::get), 1);
        // The marks are forgotten at the flip: the next takes the bases.
        // SAFETY: as above.
        unsafe { flip_ranges(&t, base, &marks, &TEST_SINKS) };
        assert_eq!(told()[1], (0x2_0000, 0x500, event::FLIP));
    }

    /// A transient pool of four pages of 0x1000 in our memory, its globals
    /// in a small image.
    struct Transient {
        t: Table,
        image: Memory,
        pages: Memory,
        records: Memory,
    }

    impl Transient {
        fn new() -> Transient {
            let t = small_table();
            let mut image = Memory::new(0x1000);
            let pages = Memory::new(4 * 0x1000);
            image.put(t.transient.pool_base, pages.at(0));
            image.put(t.transient.pool_size, 4 * 0x1000u64);
            image.put(t.transient.page_count, 4u32);
            image.put(t.transient.page_size, 0x1000u32);
            Transient { t, image, pages, records: Memory::new(0x2000) }
        }
        fn page(&self, i: usize) -> usize {
            self.pages.at(i * 0x1000)
        }
        /// A page record at `at` of `records` for page `memory`, linked on
        /// the freed chain to `next` and on the taken chain to `taken`.
        fn record(&mut self, at: usize, memory: usize, next: usize, taken: usize) -> usize {
            let tp = self.t.transient;
            self.records.put(at + tp.page_memory_at, memory);
            self.records.put(at + tp.page_next_at, next);
            self.records.put(at + tp.page_next_taken_at, taken);
            self.records.at(at)
        }
    }

    #[test]
    fn an_enqueue_states_freed_pages_below_their_marks_and_retired_ones_whole() {
        let mut p = Transient::new();
        let tp = p.t.transient;
        let marks = Marks::new();
        let image = p.image.at(0);
        let pool = marks.pool(&p.t, image).expect("the pool is made");
        // Page 1 was kicked with its cursor at +0x800: its bytes above went
        // up then.
        pool.mark(p.page(1)).unwrap().store(p.page(1) + 0x800, Ordering::Relaxed);
        // Freed chain: pages 0 and 1. Taken chain: pages 1, 2, 3; 3 is kept.
        let (r0, r1) = (p.page(0), p.page(1));
        let freed1 = p.record(0x100, r1, 0, 0);
        let freed0 = p.record(0x000, r0, freed1, 0);
        let taken3 = p.record(0x300, p.page(3), 0, 0);
        let taken2 = p.record(0x200, p.page(2), 0, taken3);
        let taken1 = p.record(0x400, p.page(1), 0, taken2);
        let entry = 0x800;
        p.records.put(entry + tp.entry_freed_at, freed0);
        p.records.put(entry + tp.entry_taken_at, taken1);
        p.records.put(entry + tp.entry_next_at, 0usize);
        let batch = 0x900;
        p.records.put(batch + tp.batch_entries_at, p.records.at(entry));
        let held = Held { kept: p.page(3), left: None };
        // SAFETY: the synthetic batch and pool.
        unsafe { enqueue_pages(&p.t, image, &marks, &TEST_SINKS, p.records.at(batch), held) };
        assert_eq!(
            told(),
            vec![
                (p.page(0), 0x1000, event::TRANSIENT_RELEASE),
                (p.page(1), 0x800, event::TRANSIENT_RELEASE),
                (p.page(2), 0x1000, event::TRANSIENT_RETIRED),
            ],
            "freed pages whole or below their mark; the retired page whole; the freed and the kept ones not again"
        );
        assert_eq!(pool.mark(p.page(1)).unwrap().load(Ordering::Relaxed), 0, "the mark is forgotten at the release");
        // The negative control: a batch with no entries states nothing.
        p.records.put(batch + tp.batch_entries_at, 0usize);
        // SAFETY: as above.
        unsafe { enqueue_pages(&p.t, image, &marks, &TEST_SINKS, p.records.at(batch), Held::default()) };
        assert!(told().is_empty());
    }

    #[test]
    fn a_kick_states_its_page_from_the_cursor_to_the_mark_and_moves_the_mark() {
        let mut p = Transient::new();
        let tp = p.t.transient;
        let marks = Marks::new();
        let image = p.image.at(0);
        // A context on page 2, its record at 0x100, its cursor at +0xC00.
        let record = p.record(0x100, p.page(2), 0, 0);
        let cmdbuf = 0x1000;
        p.records.put(cmdbuf + tp.page_at, record);
        p.records.put(cmdbuf + tp.cursor_at, p.page(2) + 0xC00);
        p.records.put(cmdbuf + tp.left_at, 0xC00u32);
        let cmdbuf = p.records.at(cmdbuf);
        // SAFETY: the synthetic context and pool.
        let state = unsafe { kept(&p.t, image, &marks, &TEST_SINKS, cmdbuf) }.expect("a page in the pool");
        assert_eq!(told(), vec![(p.page(2) + 0xC00, 0x400, event::TRANSIENT_KICK)], "no mark yet: to the page's end");
        assert_eq!(state.cursor, p.page(2) + 0xC00);
        // The context allocates down to +0x900 and kicks again: only the new
        // bytes.
        p.records.put(0x1000 + tp.cursor_at, p.page(2) + 0x900);
        // SAFETY: as above.
        unsafe { kept(&p.t, image, &marks, &TEST_SINKS, cmdbuf) };
        assert_eq!(told(), vec![(p.page(2) + 0x900, 0x300, event::TRANSIENT_KICK)]);
        // Released at an enqueue: below the mark only.
        let pool = marks.pool(&p.t, image).unwrap();
        release_page(&TEST_SINKS, Some(pool), p.page(2), 0x1000);
        assert_eq!(told(), vec![(p.page(2), 0x900, event::TRANSIENT_RELEASE)]);
        // A mark below the page (another lifetime's) is not trusted: whole.
        pool.mark(p.page(2)).unwrap().store(p.page(1), Ordering::Relaxed);
        release_page(&TEST_SINKS, Some(pool), p.page(2), 0x1000);
        assert_eq!(told(), vec![(p.page(2), 0x1000, event::TRANSIENT_RELEASE)]);
        // A trimmed cursor: down by the cursor's remainder, at most what is
        // left.
        let state = PageState { record: 1, memory: 0x1000, cursor: 0x1_0C7F, left: 0x40 };
        assert_eq!(trimmed(&p.t, state), 0x1_0C3F);
        assert_eq!(trimmed(&p.t, PageState { left: 0x1000, ..state }), 0x1_0C00);
    }

    #[test]
    fn an_async_kick_states_what_was_allocated_meanwhile_and_lowers_the_mark() {
        let mut p = Transient::new();
        let tp = p.t.transient;
        let marks = Marks::new();
        let image = p.image.at(0);
        let record = p.record(0x100, p.page(0), 0, 0);
        let at = 0x1000;
        p.records.put(at + tp.page_at, record);
        p.records.put(at + tp.cursor_at, p.page(0) + 0x800);
        p.records.put(at + tp.left_at, 0x800u32);
        let cmdbuf = p.records.at(at);
        // SAFETY: the synthetic context and pool.
        let entry = unsafe { kept(&p.t, image, &marks, &TEST_SINKS, cmdbuf) }.unwrap();
        told();
        // The kick allocates 0x100 below the trimmed cursor before it returns.
        p.records.put(at + tp.cursor_at, p.page(0) + 0x700);
        // SAFETY: as above.
        unsafe { kicked_async(&p.t, image, &marks, &TEST_SINKS, cmdbuf, entry) };
        assert_eq!(told(), vec![(p.page(0) + 0x700, 0x100, event::TRANSIENT_KICK)]);
        let pool = marks.pool(&p.t, image).unwrap();
        assert_eq!(pool.mark(p.page(0)).unwrap().load(Ordering::Relaxed), p.page(0) + 0x700);
        // No fall (the negative control): nothing more.
        // SAFETY: as above.
        unsafe { kicked_async(&p.t, image, &marks, &TEST_SINKS, cmdbuf, PageState { cursor: p.page(0) + 0x700, ..entry }) };
        assert!(told().is_empty());
    }

    /// A material of two blocks (sizes 0x40 and 0x80) and a table of three
    /// slots, its handles in our memory.
    struct Material {
        memory: Memory,
    }

    impl Material {
        const P: usize = 0x100;
        const S: usize = 0x200;
        const HANDLES: usize = 0x300;
        const SIZES: usize = 0x400;
        const PARAMS: usize = 0x500;
        const DESCRIPTOR: usize = 0x600;

        fn new(t: &Table) -> Material {
            let m = t.materials;
            let mut memory = Memory::new(0x1000);
            let (p, s, handles, sizes, params) =
                (memory.at(Self::P), memory.at(Self::S), memory.at(Self::HANDLES), memory.at(Self::SIZES), memory.at(Self::PARAMS));
            memory.put(0, p);
            memory.put(m.handles_at, handles);
            memory.put(Self::P, s);
            memory.put(Self::P + m.table_slots_at, 3u8);
            memory.put(Self::S + m.block_count_at, 2u8);
            memory.put(Self::S + m.block_sizes_at, sizes);
            memory.put(Self::S + m.params_at, params);
            memory.put(Self::SIZES, 0x40u16);
            memory.put(Self::SIZES + 2, 0x80u16);
            for (i, ptr) in [0x7000_0000usize, 0x7000_1000, 0x7000_2000].into_iter().enumerate() {
                memory.put(Self::HANDLES + m.handle * i, ptr);
            }
            // Parameter 1: block 1, constant; parameter 2: block 0, a texture.
            memory.put(Self::PARAMS + m.param_block_at, 1u16);
            memory.put(Self::PARAMS + m.param_kind_at, m.param_constant);
            memory.put(Self::PARAMS + m.param_stride + m.param_block_at, 0u16);
            memory.put(Self::PARAMS + m.param_stride + m.param_kind_at, 7u8);
            Material { memory }
        }
        fn at(&self) -> usize {
            self.memory.at(0)
        }
    }

    #[test]
    fn a_materials_writers_state_its_blocks_and_its_table() {
        let t = TABLE;
        let mut m = Material::new(&t);
        // SAFETY: the synthetic material.
        unsafe {
            material_written(&t, &TEST_SINKS, m.at(), true, true);
            assert_eq!(
                told(),
                vec![(0x7000_0000, 0x40, event::MATERIAL), (0x7000_1000, 0x80, event::MATERIAL), (0x7000_2000, 12, event::MATERIAL)]
            );
            param_written(&t, &TEST_SINKS, m.at(), 0x101, true);
            assert_eq!(told(), vec![(0x7000_1000, 0x80, event::MATERIAL)], "the parameter is a byte");
            param_written(&t, &TEST_SINKS, m.at(), 2, false);
            assert!(told().is_empty(), "a copy of a texture parameter writes no block");
            param_written(&t, &TEST_SINKS, m.at(), 0, true);
            assert!(told().is_empty(), "parameter 0 writes nothing");
            material_written(&t, &TEST_SINKS, 0, true, true);
            assert!(told().is_empty(), "no material");
        }
        // A bind names the table (by its view flag) and block 1; block 1 is
        // stamped (bound before), the table not.
        let mt = t.materials;
        m.memory.put(Material::HANDLES + mt.handle + mt.stamp_at, 99u64);
        let d = Material::DESCRIPTOR;
        m.memory.put(d + mt.bind_root_at, mt.no_root_constant);
        m.memory.put(d + mt.bind_view_at, 1u8);
        m.memory.put(d + mt.bind_textures_at, 1u8);
        m.memory.put(d + mt.bind_textures_at + 2, 2u8);
        m.memory.put(d + mt.bind_textures_at + 3, 1u8);
        m.memory.put(d + mt.bind_textures_at + 4, 0u8);
        // SAFETY: as above.
        unsafe { bind_named(&t, &TEST_SINKS, m.at(), m.memory.at(d)) };
        assert_eq!(told(), vec![(0x7000_2000, 12, event::MATERIAL), (0x7000_0000, 0x40, event::MATERIAL)]);
        // Neither root constant nor view: the table is not named.
        m.memory.put(d + mt.bind_view_at, 0u8);
        // SAFETY: as above.
        unsafe { bind_named(&t, &TEST_SINKS, m.at(), m.memory.at(d)) };
        assert_eq!(told(), vec![(0x7000_0000, 0x40, event::MATERIAL)]);
    }

    #[test]
    fn a_bind_waits_for_a_setter_of_its_material_and_not_of_another() {
        let material = 0x5151_0000;
        let setting = Setting::new(material);
        assert!(SETTING.load(Ordering::Relaxed) >= 1);
        // Another material's bind does not wait.
        setters_done(material + 8);
        let waiter = std::thread::spawn(move || {
            setters_done(material);
        });
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!waiter.is_finished(), "the bind waits while the setter is in flight");
        drop(setting);
        waiter.join().unwrap();
    }

    #[test]
    fn a_record_rebuild_and_a_draw_packet_state_their_records() {
        let t = small_table();
        let mut image = Memory::new(0x1000);
        let mut pool = Memory::new(0x100);
        pool.put(t.record_pool.records_at, 0x6000_0000usize);
        pool.put(t.record_pool.stride_at, 48u32);
        image.put(t.record_pool.pool, pool.at(0));
        // SAFETY: the synthetic image and pool.
        unsafe { record_written(&t, image.at(0), &TEST_SINKS, 0xFF00_0000_0000_0005) };
        assert_eq!(told(), vec![(0x6000_0000 + 5 * 48, 48, event::RECORD_POOL)], "the index from the masked return");
        let mut item = Memory::new(0x100);
        item.put(t.draw_record_at, 0x6100_0000usize);
        // SAFETY: the synthetic item.
        unsafe {
            draw_record_written(&t, &TEST_SINKS, item.at(0));
            draw_record_written(&t, &TEST_SINKS, 0);
        }
        assert_eq!(told(), vec![(0x6100_0000, 92, event::DRAW_PACKET)]);
    }

    #[test]
    fn a_views_finish_states_each_items_lists_once() {
        let t = small_table();
        let v = t.view_items;
        let mut image = Memory::new(0x1000);
        let mut world = Memory::new(0x8000);
        // View 1's list: three entries, the first two of one entity, the third
        // of a skipped entity.
        let (entries, entity, skipped, item, record) = (0x100, 0x1000, 0x2000, 0x3000, 0x4000);
        for (i, e) in [entity, entity, skipped].into_iter().enumerate() {
            world.put(entries + v.entry * i + v.entry_entity_at, world.at(e));
        }
        world.put(skipped + v.skip_at, v.skip_bit);
        world.put(entity + v.item_count_at, 2u32);
        // Its first item is of view 0, its second of view 1, sub-item 0.
        let other = 0x3800;
        world.put(entity + v.items_at, world.at(other));
        world.put(entity + v.items_at + 8, world.at(item));
        world.put(other + v.item_key_at, 0u32);
        world.put(item + v.item_key_at, 1u32 << v.view_shift);
        world.put(item + t.draw_record_at, world.at(record));
        world.put(record + v.record_count_at, 10u32);
        world.put(item + v.lod_lists_at, 0x6200_0000usize);
        world.put(item + v.lod_lists_at + 16, 0x6200_1000usize);
        let list = v.lists + v.list_stride;
        image.put(list + v.count_at, 3u32);
        image.put(list + v.entries_at, world.at(entries));
        let mut vis = Memory::new(0x200);
        vis.put(v.view_at, 1i32);
        // SAFETY: the synthetic view, its list and its entities.
        unsafe { view_lists_written(&t, image.at(0), &TEST_SINKS, vis.at(0)) };
        assert_eq!(told(), vec![(0x6200_0000, 40, event::INSTANCE_LISTS), (0x6200_1000, 40, event::INSTANCE_LISTS)]);
        // A view without a list of its own (negative id): nothing.
        vis.put(v.view_at, -1i32);
        // SAFETY: as above.
        unsafe { view_lists_written(&t, image.at(0), &TEST_SINKS, vis.at(0)) };
        assert!(told().is_empty());
    }

    /// The detours run their function as it was, and pass its result back,
    /// with nothing heard before every detour is placed.
    #[test]
    fn a_detour_runs_its_function_and_passes_its_result_back() {
        extern "system" fn two(a: usize, b: usize) -> u64 {
            (a + 2 * b) as u64
        }
        extern "system" fn three(a: usize, b: usize, c: usize) -> u64 {
            (a + 2 * b + 3 * c) as u64
        }
        ORIGINALS[DISCARD_BATCH].store(two as *const () as usize, Ordering::Release);
        ORIGINALS[KICK].store(three as *const () as usize, Ordering::Release);
        ORIGINALS[ENQUEUE_LISTS].store(three as *const () as usize, Ordering::Release);
        assert_eq!(discarding(5, 7), 19);
        assert_eq!(kicking(1, 2, 3), 14);
        assert_eq!(enqueueing_lists(0, 1, 1), 5, "a null batch, nothing walked");
        assert!(told().is_empty());
        assert!(KEEPING.get().is_none());
    }

    /// A keep-enqueue's note stands until its outer function returns, and
    /// puts back what stood before (a kick inside an end of phase).
    #[test]
    fn a_keep_note_is_the_threads_until_its_function_returns() {
        let state = PageState { record: 1, memory: 2, cursor: 3, left: 4 };
        let outer = KeepNote::new(Keeping { cmdbuf: 10, entry: state, below_trim: END_PHASE_BELOW_TRIM });
        {
            let _inner = KeepNote::new(Keeping { cmdbuf: 20, entry: state, below_trim: KICK_BELOW_TRIM });
            assert_eq!(KEEPING.get().map(|k| k.cmdbuf), Some(20));
        }
        assert_eq!(KEEPING.get().map(|k| k.cmdbuf), Some(10));
        drop(outer);
        assert!(KEEPING.get().is_none());
        let other = std::thread::spawn(|| KEEPING.get().is_none()).join().unwrap();
        assert!(other, "another thread's");
    }
}
