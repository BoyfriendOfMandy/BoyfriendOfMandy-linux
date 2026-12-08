//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

#[cfg(windows)]
mod ahead;
/// Counters many threads add to, a cache line apart by thread.
mod stripes;
#[cfg(windows)]
mod alias_rt;
mod ambient;
/// What each draw's binding repeats of the one before, and the host calls it makes, counted (diagnostics builds).
#[cfg(any(test, all(windows, feature = "diagnostics")))]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
mod bind_census;
#[cfg(all(windows, feature = "diagnostics"))]
mod capture;
#[cfg(windows)]
mod compose;
pub mod console;
#[cfg(all(windows, feature = "diagnostics"))]
mod copystat;
/// `VICTORY_BIG_DIRECT=1`: the process's big blocks outside the heap's lock (the release builds' allocator).
#[cfg_attr(feature = "diagnostics", allow(dead_code))]
mod bigalloc;
/// `VICTORY_HEAP=mi` (builds with the `mimalloc` feature): the heap under the process's allocator, chosen at its first allocation.
mod heap;
#[cfg(all(windows, feature = "diagnostics"))]
mod faultbook;
#[cfg(windows)]
mod cores;
pub mod descriptor;
pub mod device;
#[cfg(windows)]
mod draw;
#[cfg(windows)]
pub mod dxr;
pub mod dxgi;
/// `VICTORY_EVENT_CHECK` (diagnostics builds): what the write tracking finds written, against what the events the
/// layer sees would have named, per area and writer.
#[cfg(all(windows, feature = "diagnostics"))]
#[doc(hidden)]
pub mod event_check;
#[cfg(windows)]
mod external;
pub mod fence;
/// The fence path the title's busiest thread waits on, timed (diagnostics builds).
#[cfg(any(test, all(windows, feature = "diagnostics")))]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
mod fence_path;
/// `VICTORY_FLUSH_HOOK=1`: the title's cache-line flushes, drained once a frame and counted; with
/// `VICTORY_FLUSH_CHECK=1` in a diagnostics build, compared with what the write tracking finds changed.
#[cfg(windows)]
pub mod flush;
/// `VICTORY_PLACE_PROBE=1`: once, whether card memory the processor maps can be moved to an address Wine gave the
/// process and still be card memory there (tracker row 64).
#[cfg(windows)]
pub mod place_probe;
pub mod frame;
/// `VICTORY_FRAMETIME` and `VICTORY_FRAMELOG`: CSV logs for benchmarks (the meter in `host.rs` feeds them).
#[cfg_attr(not(windows), allow(dead_code))]
mod framelog;
mod gates;
/// `VICTORY_WINE_COUNT=1`: kernel calls on memory counted, in every build (for the frame log).
#[cfg(windows)]
pub mod wincount;
#[cfg(all(windows, feature = "diagnostics"))]
mod book;
#[cfg(windows)]
mod gpudetile;
/// `VICTORY_HEAP_FEED=1`: the title's graphics heap as one buffer in the card's memory, fed at the title's
/// statements that a range of it is written (victory-loader `heap_events`); nothing compared, fetched or guarded
/// for it.
pub mod heapfeed;
#[cfg(windows)]
mod heap_marks;
#[cfg(windows)]
mod host;
/// The F1 settings menu is shown (`host/menu.rs`): the title gets no keyboard meanwhile
/// (read by the input module).
/// The build's name: `VICTORY_BUILD_NAME`, the release tag with the commits since, or the commit (`build.rs`).
pub const BUILD: &str = env!("VICTORY_BUILD");
/// The commit this layer was built from (eight hex digits), or `unknown` outside a checkout.
pub const COMMIT: &str = env!("VICTORY_COMMIT");
/// Whether this is the diagnostics build: its counters and timers cost frame time, so a run says which it was.
pub const DIAGNOSTICS: bool = cfg!(feature = "diagnostics");

pub static SETTINGS_MENU_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Counts the times F1's KEY BINDINGS wrote the mouse and keyboard bindings file: the input
/// module reads the file again when it changes.
pub static MNK_BINDINGS_CHANGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(windows)]
mod indirect;
#[cfg(windows)]
mod hlsl;
mod mesh_rest;
#[cfg(windows)]
mod inplace;
#[cfg(windows)]
mod port;
#[cfg(windows)]
mod land;
pub mod list;
pub mod object;
pub mod pipeline;
#[cfg(windows)]
mod picked;
#[cfg(windows)]
mod pool;
#[cfg(all(windows, feature = "diagnostics"))]
mod popwatch;
#[cfg(windows)]
mod primitive;
pub mod query;
pub mod queue;
#[cfg(all(windows, feature = "diagnostics"))]
pub mod replay;
// The reverse-engineering harness's hooks (VICTORY_RE, diagnostics builds; docs/reverse-engineering.md): memory
// (B), the read watch (C), frame structure (D), check mode (E).
#[cfg(all(windows, feature = "diagnostics"))]
#[doc(hidden)]
pub mod re_check;
#[cfg(all(windows, feature = "diagnostics"))]
mod re_frame;
#[cfg(all(windows, feature = "diagnostics"))]
#[doc(hidden)]
pub mod re_mem;
#[cfg(all(windows, feature = "diagnostics"))]
mod re_read;
// Placement by table (VICTORY_PLACE, diagnostics builds, off by default): the switch, the check and the hooks
// at the allocation calls. It decides and logs; it hands the title no card memory yet (notes/PLACE-PLAN.md).
#[cfg(all(windows, feature = "diagnostics"))]
#[doc(hidden)]
pub mod re_place;
#[cfg(windows)]
mod residency;
pub mod resource;
pub mod save_share;
pub mod root;
#[cfg(windows)]
mod safecopy;
#[cfg(windows)]
mod sampler;
#[cfg(windows)]
mod sampled;
/// How far each program reads each root view (`VICTORY_ROOT_REACH=1`, diagnostics builds).
#[cfg(windows)]
mod reach;
/// The sizes of root views from the engine's own setters (victory-loader `root_sizes`; `VICTORY_ROOT_SIZES=1` or
/// `VICTORY_LARP=1`).
pub mod rootsize;
/// Final ranges of title memory: copied once per generation, never asked about (larp port; `VICTORY_FINALS=1`,
/// `VICTORY_BUFOBJ=1`, `VICTORY_TAKEN_RINGS=1` or `VICTORY_LARP=1`).
#[cfg(windows)]
mod finals;
/// Buffer objects the CPU writes and the GPU only reads (larp port, `VICTORY_BUFOBJ=1`).
#[cfg(windows)]
mod bufobj;
/// The title's write-combined heap and its buffers' write windows, from the loader's hooks (victory-loader `finals`).
#[cfg(windows)]
pub mod wcheap;
/// The streaming pager's resource maps from an arena of the layer's (victory-loader `pager`; `VICTORY_PAGER=1` or
/// `VICTORY_LARP=1`).
pub mod pager;
/// Streamed buffers on the card as pieces of the layer's own buffers (`VICTORY_PAGER=1`, with `pager`).
pub mod pieces;
/// `VICTORY_ROOT_CALLERS=1`: which of the title's functions bind root views (diagnostics builds).
#[cfg(all(windows, feature = "diagnostics"))]
mod root_callers;
#[cfg(windows)]
pub mod shader_cache;
#[cfg(windows)]
mod memory;
#[cfg(windows)]
mod shadow;
/// One pool of helpers for every spread of work (`VICTORY_ONE_POOL=1`).
#[cfg(windows)]
mod spread;
#[cfg(windows)]
mod tiles;
pub mod signature;
#[cfg_attr(not(windows), allow(dead_code))]
mod standin;
#[cfg(windows)]
pub mod streamline;
mod switch;
// ----- The build plan of 2026-12-06 (event-fed memory, described binding, batched card work) -----
// Its seams: the parts use these as they land, so some calls have no caller yet.
/// The tiers of the title's card-visible memory, by class (part A).
#[allow(dead_code)]
mod tiers;
/// The check of every tier 1 class (`VICTORY_ARCH_CHECK=1`, diagnostics builds).
#[allow(dead_code)]
mod check;
/// The hang report and the check of raw root views (diagnostics builds; `VICTORY_HANG_REPORT`).
mod hang;
/// Title addresses to the copies that live as long as the process (part B2, `VICTORY_ADDR_MAP`).
#[allow(dead_code)]
mod addrmap;
/// The streamed finals class (part A3, `VICTORY_TEXTURES`; larp port): where the front end tells the pager's chunks.
pub mod streamed;
/// The texture heap (part A3; larp port).
mod texheap;
/// Frees of the title's view pool (part A3; larp port): where the front end tells them.
pub mod slotfree;
/// The budget of the card's memory (part A3; larp port): the texture detail the front end's band choice applies.
pub mod cardmem;
/// Textures' state from the title's events only (part A3; larp port): where the front end tells the events it hears.
pub mod texevents;
/// Mip levels on the card under handles (part A3; larp port).
pub mod mips;
/// Readback objects and copy-backs at the title's read locks (part A4, `VICTORY_COPYBACK`; larp port): where the front
/// end asks for the textures' readback buffers (`copyback::buffers`).
pub mod copyback;
/// Tables described at the title's fill (part B1, `VICTORY_TABLES`; larp port): the front end tells the fills and
/// where the persistent tables are (victory-hle `tables_front`).
pub mod tablefill;
/// The described tables' end at the title's list begin and kick (part B1).
#[cfg_attr(not(windows), allow(dead_code))]
mod fillclose;
/// Waits left out between dispatches whose ranges do not meet (part D3, `VICTORY_BARRIER_ELIDE`).
#[cfg_attr(not(windows), allow(dead_code))]
mod elide;
#[cfg(all(windows, feature = "diagnostics"))]
mod ab;
#[cfg(windows)]
mod tdr;
#[cfg(windows)]
mod texture;
pub mod timeline;
#[cfg(windows)]
pub mod titlewrite;
#[cfg(windows)]
mod upload;
/// What a change of the title's views costs: host calls, locks, pages shown again, waits for the guards'
/// lock by holder and waiter (diagnostics builds count; design 4, stage 0).
#[cfg(windows)]
pub mod view_census;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod texback;

#[cfg(windows)]
pub use host::on_failure;
pub use host::log_defrag_counters;
/// Reserves the address space for memory shaders read by address; call it
/// first thing, before the process's other allocations can fill [4 GiB, 2^37).
#[cfg(windows)]
pub use upload::reserve_space as reserve_upload_space;

/// Whether `switch` is on now, if it is one of those `VICTORY_AB` turns on and
/// off while the title runs (`ab`).
#[cfg(all(windows, feature = "diagnostics"))]
pub fn switched(switch: &str) -> Option<bool> {
    ab::pick(switch)
}

/// What the frame is at (`copystat::phase`), for the sampling profiler.
#[cfg(all(windows, feature = "diagnostics"))]
pub fn frame_phase() -> u32 {
    copystat::phase()
}

/// For a run of the title, not for the tools: the process on the cores with the larger
/// last-level cache, where a processor has them on one half (`VICTORY_CACHE_CORES`).
#[cfg(windows)]
pub fn place_process() {
    cores::place_process();
}

/// For a thread of another crate below the frame's in priority (DirectStorage's): on the
/// half the process was not placed on ([`place_process`]); nothing where it was not.
#[cfg(windows)]
pub fn keep_off_the_frames_cores(what: &str) {
    cores::keep_off_the_frames_cores(what);
}

/// The logical processors [`keep_off_the_frames_cores`] leaves a thread on.
pub fn off_the_frames_cores() -> usize {
    #[cfg(windows)]
    {
        cores::off_the_frames_cores()
    }
    #[cfg(not(windows))]
    {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    }
}

/// Frames the title has begun (its frame waits that ended), for logs.
pub fn frames_begun() -> u64 {
    frame::current()
}
#[cfg(windows)]
pub use inplace::{title_memory_freeing, title_memory_section, title_memory_section_gone, title_memory_told, title_memory_view};
#[cfg(windows)]
pub use shadow::{title_memory_gpu_readonly, title_memory_gpu_writable, title_memory_write_combined};
#[cfg(windows)]
pub use watch::{
    SoftViews, kernel_writing, soft_view_guards, title_memory_allocated, title_memory_freed, title_memory_made_real,
    title_memory_reading, title_memory_remapped, title_memory_remapping, title_memory_splitting, title_memory_unmapping,
    title_memory_written, title_memory_gpu_only, title_view_space, use_lazy_views, use_soft_views,
    writing as kernel_will_write, WriteTrack, use_write_track,
};
