//! Renderer port #1: the title's 32-bit graphics heap as the card's own
//! memory (`VICTORY_PORT_CONSTANTS`, off by default).
//!
//! What the title does (game.exe, the routine at image
//! +0x1e86440, reached at its start): one `XMemVirtualAlloc` of the five
//! sizes it is given together (kind 0x42000: a reservation of 64 KiB
//! pages, flags 7: graphics memory below 4 GiB, 185 MB at 0x34310000 in
//! every run so far), split into five placeholders (`VirtualFree` with
//! `MEM_PRESERVE_PLACEHOLDER`), each turned into graphics memory of its own
//! protection (`XMemVirtualAlloc`, kind 0x20406000, flags 0x27); then ONE
//! `XMemAllocatePhysicalPages` for all their pages and five
//! `XMemMapPhysicalPages`, in order, each from the next page of that one
//! array. `xmem` makes one section of all the pages, so the whole
//! reservation is one stretch of one section: views that follow one
//! another in memory and in the section alike. The title's 174 MB buffer at
//! 0x34e10000 (where its ring of constants lies, and what the skinning
//! passes write through one view of all of it) is in it; it is never
//! tile-mapped (`CopyPageMappings` maps the GPU heap's pages, not these).
//!
//! What the layer did with it: a host copy in the card's memory, the title's
//! writes found and sent up (17 MB a frame in ~600 pieces), what shaders
//! wrote fetched back and merged, and every constant buffer read out of it
//! (~6,000 fills a frame) either waited for flights or done on the card
//! from the copy.
//!
//! What is done here instead: the stretch is mapped once more, at an
//! address of ours (a view of the same section: the same physical pages),
//! and opened as a host heap there (`OpenExistingHeapFromAddress1`); title
//! buffers and windows of title memory in it are buffers placed in that
//! heap ([`crate::shadow::Shadow`]'s in-place form): the card reads and
//! writes the title's bytes where the title wrote them. Nothing is tracked,
//! sent up, fetched back or compared for it, and no compare or hash pass
//! of ours ever runs over it (they are for copies in the card's memory:
//! one such pass over memory shared with the PC removed the device on
//! another tree). No tile mapping is ever made into this heap (that removes
//! the device).
//!
//! Why our own view: a heap opened from an address holds the pages it was
//! opened on: the title could not unmap, decommit or protect them while it
//! stands. Opened on our view, the title's own views stay free to change.
//! When the title maps other pages at such an address, what is in place
//! there is let go (`crate::inplace::title_memory_freeing`) and the region
//! forgotten; the view of ours stays (shortcut: it is never unmapped, a
//! few hundred MB of address space at most).
//!
//! What it assumes: the CPU steps of ours that read this memory at
//! submission (fills of constant buffers, the title's buffer copies done on
//! the CPU) read what the title's CPU wrote, not what a submission still in
//! the air writes there: in place nothing tells the flights' writes, so
//! nothing waits for them. The title's constants are its CPU's; how many
//! such steps there are is on the frame-rate line ([`log`]).
//!
//! # The build plan's tier 2: the title's other page arrays (part A5)
//!
//! `VICTORY_IN_PLACE_PAGES` (a part of the build plan of 2026-12-06: its own
//! `1`, or `VICTORY_ARCH=new`; read once, `crate::tiers`) takes the same path
//! for the title's other arrays of physical pages: memory above the 32-bit
//! graphics memory that the title shows as views of a section
//! ([`pages_for`]). Every in-order stretch of one section, no more than
//! [`MOST`], is opened as a heap through a view of ours; an aliased array too,
//! since all its views show the section's pages. In the plan's order
//! ([`decide`]):
//!
//! 1. a heap on a second view of ours of the section, as for port 1;
//! 2. failing that, for an array no page of which the title has shown at two
//!    addresses at once (`crate::inplace::Array::aliased`), plain private
//!    memory at the title's address. That step is not built ([`PLAIN`]): it
//!    refuses, and says so;
//! 3. failing both, or for memory that is no in-order stretch of a section
//!    (pages mapped one view at a time in an order of their own), the array
//!    leaves tier 2 for the rest of the run, with the reason in the log
//!    (`crate::tiers::demote`): what it had in place is let go at the next
//!    sweep ([`tick`]), and all of its memory takes today's tracked path.
//!
//! What the card's memory takes stays there: a title buffer big enough for
//! the card's memory (`crate::shadow`'s card limits: read too often to stay in
//! the PC's memory) is never placed in a page array, and a window goes to card
//! memory the CPU maps first, to a page array only where that does not take
//! it (`crate::shadow`'s order of ways). Renderer port 1 takes its memory as
//! before, big or not, ahead of both.
//!
//! A page array's region is not kept for good as port 1's are: when the title
//! maps other pages over it ([`forget`], from
//! `crate::inplace::title_memory_freeing`), when its section goes
//! ([`section_gone`]) or when its array is demoted, it retires, and our view
//! of it is unmapped once nothing holds its heap or a buffer placed in it: the
//! last list that held one has run and been reset ([`Regions::sweep`]). Until
//! then our view keeps the section's pages, so that a flight still in the air
//! reads and writes what it was given. The copies made of the buffers placed
//! in a region (title buffers' and windows', in `crate::shadow`'s tables) hold
//! those buffers: when the title maps other pages, the caller lets go of the
//! copies over them at once, and of those over the rest of a page array's
//! region at the next sweep; when the section goes or the array is demoted,
//! every copy over the region is let go at the next sweep, before our views
//! are looked at ([`Regions::let_go`]). Memory that a class on tier 1 holds
//! (buffer objects, taken buffers) stays that class's ([`claimed`]).
//!
//! With the address map kept (`VICTORY_ADDR_MAP`, part B2), a copy
//! `crate::shadow` makes of a buffer placed in a page array's region is named
//! there on tier 2 ([`copy_made`]), so a bind finds the title's memory in
//! place without asking the copies' directory. Its span is kept with the
//! region, and taken out of the map when the region retires, whichever way
//! ([`pages_retired`]): from the next lookup on, today's path answers there.
//! (The map keys a demotion by a range's start, a page array's is by its
//! number, so the map would not see it by itself.)

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use windows::Win32::Graphics::Direct3D12::*;
use windows_sys::Win32::System::Memory as mem;

use crate::inplace::{Cover, Placed, cover, stretch};
use crate::tiers::Class;

const K64: u64 = 64 << 10;

/// The ported memory lies below this: the title's graphics memory for
/// 32-bit addresses, which only that heap is.
const LOW: u64 = 1 << 32;

/// The most bytes of one region: its pages are locked into the PC's memory
/// while the heap stands.
const MOST: u64 = 512 << 20;

/// `VICTORY_PORT_CONSTANTS`: `1` turns renderer port #1 on (title buffers
/// and windows of title memory in the title's 32-bit graphics memory, view
/// memory that is one stretch of a section, used in place); unset or
/// anything else: off, everything as before.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Read once, here: the switch of renderer port #1.
    *ON.get_or_init(|| std::env::var("VICTORY_PORT_CONSTANTS").is_ok_and(|v| v.trim() == "1"))
}

/// `VICTORY_IN_PLACE_PAGES` (the build plan's part A5): whether the title's
/// other page arrays are on tier 2 ([`pages_for`]). Read once
/// (`crate::tiers::tier`).
pub(crate) fn pages_on() -> bool {
    crate::tiers::tier(Class::PageArrays) == 2
}

/// A stretch of title memory opened as a heap through a view of ours.
struct Region<H, B> {
    start: u64,
    end: u64,
    heap: H,
    /// A page array's (the build plan's tier 2), with what its retirement
    /// needs; `None` for renderer port 1's, whose view stays mapped for good.
    array: Option<ArrayRegion<B>>,
}

/// What a page array's region keeps beside its heap.
struct ArrayRegion<B> {
    /// Our view of the stretch (its bytes are the region's).
    view: usize,
    /// The section it is a view of.
    section: usize,
    /// The array's number (`crate::inplace::Array::id`).
    array: u64,
    /// The buffers placed in it that anything else may still hold: a list or
    /// a descriptor slot can keep a buffer and not its heap.
    placed: Vec<B>,
    /// The spans (start, end) of the copies in it the address map names
    /// ([`copy_made`]): taken out of the map when the region retires.
    held: Vec<(u64, u64)>,
}

/// A page array's region taken out of use: its heap and the buffers placed in
/// it until nothing else holds them, then our view.
struct Retired<H, B> {
    heap: Option<H>,
    placed: Vec<B>,
    view: usize,
}

/// What [`Regions::take_out`] took out of use of the page arrays' regions:
/// their ranges, and the spans the address map names in them.
#[derive(Debug, Default, PartialEq, Eq)]
struct Taken {
    ranges: Vec<(u64, u64)>,
    held: Vec<(u64, u64)>,
}

/// The regions in use, and the page arrays' regions retired. Generic over
/// the heap and the buffer so that its rules can be tried without a device.
struct Regions<H, B> {
    open: Vec<Region<H, B>>,
    retired: Vec<Retired<H, B>>,
    /// The ranges of page arrays' regions retired because their section went
    /// ([`Regions::section_gone`]) or their array was demoted
    /// ([`Regions::demoted`]): every copy over them is let go at the next
    /// sweep ([`tick`]; not where they retire, since a demotion's caller holds
    /// the copies' tables), before our views are looked at. Until then those
    /// copies hold the buffers placed in the regions, and the views stay.
    let_go: Vec<(u64, u64)>,
}

impl<H, B> Regions<H, B> {
    const fn new() -> Self {
        Regions { open: Vec::new(), retired: Vec::new(), let_go: Vec::new() }
    }

    /// The region that holds `[at, end)`, if one does.
    fn holding(&self, at: u64, end: u64) -> Option<usize> {
        self.open.iter().position(|r| r.start <= at && end <= r.end)
    }

    /// The lowest start and highest end of every region (both 0: none).
    fn bounds(&self) -> (u64, u64) {
        let lo = self.open.iter().map(|r| r.start).min().unwrap_or(0);
        let hi = self.open.iter().map(|r| r.end).max().unwrap_or(0);
        (lo, hi)
    }

    /// Takes the regions `out` names out of use: renderer port 1's are
    /// dropped (their views stay, as before), a page array's retired. What
    /// of the page arrays' regions was taken out.
    fn take_out(&mut self, out: impl Fn(&Region<H, B>) -> bool) -> Taken {
        let mut taken = Taken::default();
        let mut i = 0;
        while i < self.open.len() {
            if !out(&self.open[i]) {
                i += 1;
                continue;
            }
            let region = self.open.remove(i);
            if let Some(array) = region.array {
                taken.ranges.push((region.start, region.end));
                taken.held.extend(array.held);
                self.retired.push(Retired { heap: Some(region.heap), placed: array.placed, view: array.view });
            }
        }
        taken
    }

    /// The title maps other pages at `[at, end)`: the regions over it are
    /// taken out of use ([`Regions::take_out`]). How many, and what of the
    /// page arrays'. The caller lets go at once of the copies over `[at, end)`;
    /// what was placed in the rest of a page array's region is let go at the
    /// next sweep ([`Regions::let_go`]), as on a demotion, so that no copy reads
    /// through a region that is retired.
    fn forget(&mut self, at: u64, end: u64) -> (usize, Taken) {
        let before = self.open.len();
        let taken = self.take_out(|r| r.end > at && r.start < end);
        self.let_go.extend(taken.ranges.iter().copied());
        (before - self.open.len(), taken)
    }

    /// The runtime let go of `section`: the page arrays' regions on it retire,
    /// and what was placed in them is let go at the next sweep
    /// ([`Regions::let_go`]), as on a demotion.
    fn section_gone(&mut self, section: usize) -> Taken {
        let taken = self.take_out(|r| r.array.as_ref().is_some_and(|a| a.section == section));
        self.let_go.extend(taken.ranges.iter().copied());
        taken
    }

    /// The array `array` left tier 2: its regions retire, and what was placed
    /// in them is let go at the next sweep ([`Regions::let_go`]).
    fn demoted(&mut self, array: u64) -> Taken {
        let taken = self.take_out(|r| r.array.as_ref().is_some_and(|a| a.array == array));
        self.let_go.extend(taken.ranges.iter().copied());
        taken
    }

    /// A copy in place of `[start, start + len)` was made on a buffer (`ours`:
    /// whether a buffer is it). If that is a buffer placed in a page array's
    /// region, its span is kept with the region, to be taken out of the
    /// address map when the region retires, and `true`: the caller registers
    /// it. `false` for a copy in renderer port 1's region, outside every
    /// region (one retired since among them), or on another part's buffer.
    fn hold_span(&mut self, start: u64, len: u64, ours: impl Fn(&B) -> bool) -> bool {
        let Some(end) = start.checked_add(len.max(1)) else {
            return false;
        };
        let Some(i) = self.holding(start & !(K64 - 1), end.next_multiple_of(K64)) else {
            return false;
        };
        let Some(array) = &mut self.open[i].array else {
            return false;
        };
        if !array.placed.iter().any(ours) {
            return false;
        }
        // (A copy made again over the same span is named there once.)
        if !array.held.iter().any(|&(s, e)| s <= start && end <= e) {
            array.held.push((start, end));
        }
        true
    }

    /// The retired regions nothing holds any more: the buffers placed in
    /// them and their heaps are let go, then our views unmapped (`unmap`: a
    /// view the host would not unmap yet is tried again at the next sweep).
    /// `held`: whether anything but this record holds a heap or a buffer.
    /// How many views were unmapped.
    fn sweep(&mut self, held_heap: impl Fn(&H) -> bool, held_buffer: impl Fn(&B) -> bool, mut unmap: impl FnMut(usize) -> bool) -> u64 {
        let mut unmapped = 0;
        self.retired.retain_mut(|r| {
            // Buffers only this record holds go first: one may hold its heap.
            r.placed.retain(&held_buffer);
            if !r.placed.is_empty() || r.heap.as_ref().is_some_and(&held_heap) {
                return true;
            }
            // The heap goes before the view it was opened on.
            r.heap = None;
            if unmap(r.view) {
                unmapped += 1;
                return false;
            }
            true
        });
        unmapped
    }
}

/// The regions of a device: heaps and buffers of D3D12.
struct Heaps(Regions<ID3D12Heap, ID3D12Resource>);

// SAFETY: D3D12 heaps and resources are free-threaded.
unsafe impl Send for Heaps {}

impl std::ops::Deref for Heaps {
    type Target = Regions<ID3D12Heap, ID3D12Resource>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Heaps {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

static REGIONS: Mutex<Heaps> = Mutex::new(Heaps(Regions::new()));

fn regions() -> MutexGuard<'static, Heaps> {
    REGIONS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The lowest start and highest end of every region (both 0: none), for a
/// quick look on the paths that run thousands of times a frame.
static BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Since the start: regions opened, their bytes; title buffers and windows
/// placed; refused because the memory is not one stretch of a section,
/// not committed, refused by the host; regions forgotten because the title
/// mapped other pages there. Then, since the last line: fills read out of
/// ported memory on the CPU, their bytes, buffer copies on the CPU that
/// touch it, their bytes.
static STATS: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];

/// Which path title memory takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// Renderer port 1: the title's 32-bit graphics memory.
    Port1,
    /// The build plan's tier 2: a page array above it.
    Pages,
    /// Neither: what was done before.
    Neither,
}

/// The path of `[at, at + len)` with renderer port 1 on or off (`port1`) and
/// the page arrays on tier 2 or not (`pages`). Port 1 takes what it took
/// before; the page arrays only memory wholly above the 32-bit graphics
/// memory, which is the graphics heap's class, not theirs.
fn route(port1: bool, pages: bool, at: u64, len: u64) -> Route {
    match at.checked_add(len).filter(|_| len > 0) {
        Some(end) if port1 && end <= LOW => Route::Port1,
        Some(_) if pages && at >= LOW => Route::Pages,
        _ => Route::Neither,
    }
}

/// Whether `[at, at + len)` may be ported: in the title's 32-bit graphics
/// memory.
pub(crate) fn wanted(at: u64, len: u64) -> bool {
    on() && at.checked_add(len).is_some_and(|end| end <= LOW && len > 0)
}

/// Title memory `[start, start + len)` in place by renderer port 1, if it
/// wants it ([`wanted`]) and the memory is one stretch of a section: a buffer
/// placed in the region's heap. `None` leaves the caller to do what it did
/// before. The caller asks this ahead of everything else, big buffer or not
/// (`crate::shadow`'s order of ways).
pub(crate) fn port1_place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    match route(on(), pages_on(), start, len) {
        Route::Port1 => port1_for(start, len, window),
        Route::Pages | Route::Neither => None,
    }
}

/// Title memory `[start, start + len)` in place in a page array on tier 2
/// ([`pages_for`], the build plan's part A5), if the memory is one: a buffer
/// placed in the region's heap. `None` leaves the caller to do what it did
/// before. The caller asks this only for what the card's memory does not take:
/// a title buffer that is not big, a window that card memory the CPU maps did
/// not take (`crate::shadow`'s order of ways).
pub(crate) fn pages_place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    match route(on(), pages_on(), start, len) {
        Route::Pages => pages_for(start, len, window),
        Route::Port1 | Route::Neither => None,
    }
}

/// [`port1_place_for`]'s work, as it was.
fn port1_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    if !wanted(start, len) {
        return None;
    }
    let host = crate::host::host()?;
    match place_in(&host.device, start, len) {
        Ok(placed) => {
            crate::inplace::counted(window, len);
            let n = STATS[2].fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 32 || n.is_power_of_two() {
                tracing::info!(
                    start = format_args!("{start:#x}"),
                    len,
                    window,
                    "renderer port 1: title memory in place, read and written by the card where the title has it"
                );
            }
            Some(placed)
        }
        Err((at, why)) => {
            let n = STATS[at].fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 8 || n.is_power_of_two() {
                tracing::warn!(start = format_args!("{start:#x}"), len, window, why, "renderer port 1: title memory not in place, a copy as before");
            }
            None
        }
    }
}

/// [`port1_for`]'s work: the region holding the pages of `[start, start +
/// len)`, opened if none does, and a buffer placed in it. `Err` with the
/// statistic to count and why.
pub(crate) fn place_in(device: &ID3D12Device, start: u64, len: u64) -> Result<Placed, (usize, String)> {
    let at = start & !(K64 - 1);
    let end = (start + len.max(1)).next_multiple_of(K64);
    let mut regions = regions();
    let i = match regions.holding(at, end) {
        Some(i) => i,
        None => {
            let region = open_region(device, at, end)?;
            regions.open.push(region);
            let n = regions.open.len() - 1;
            let r = &regions.open[n];
            STATS[0].fetch_add(1, Ordering::Relaxed);
            STATS[1].fetch_add(r.end - r.start, Ordering::Relaxed);
            bounds(&regions);
            n
        }
    };
    let region = &regions.open[i];
    let buffer = crate::inplace::place(device, &region.heap, at - region.start, end - at).map_err(|e| (6, format!("no buffer placed in the region: {e}")))?;
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - at);
    Ok(Placed { buffer, heap: region.heap.clone(), gpu, bias: start - at })
}

/// Opens the stretch around `[at, end)` (64 KiB aligned) as a heap through
/// a view of ours of the same pages.
fn open_region(device: &ID3D12Device, at: u64, end: u64) -> Result<Region<ID3D12Heap, ID3D12Resource>, (usize, String)> {
    let Some((first, bytes, section, offset)) = stretch(at as usize, (end - at) as usize) else {
        return Err((3, format!("not one stretch of a section: {:?}", cover(at as usize, (end - at) as usize))));
    };
    // The whole stretch, kept to what may be ported: the next buffer in it
    // finds the region made.
    let (mut first, mut bytes, mut offset) = (first as u64, bytes as u64, offset);
    if first < LOW && first + bytes > LOW {
        bytes = LOW.saturating_sub(first);
    }
    if bytes > MOST {
        // Only what was asked for.
        offset += at - first;
        (first, bytes) = (at, end - at);
    }
    if bytes > MOST {
        return Err((3, format!("{bytes:#x} bytes, over the most of a region")));
    }
    if first > at || first + bytes < end || offset % K64 != 0 {
        return Err((3, format!("the stretch {first:#x}+{bytes:#x} does not hold it")));
    }
    match open_view(device, section, offset, bytes) {
        Ok((heap, view)) => {
            tracing::info!(
                start = format_args!("{first:#x}"),
                bytes,
                section = format_args!("{section:#x}"),
                offset = format_args!("{offset:#x}"),
                view = format_args!("{view:#x}"),
                "renderer port 1: a stretch of the title's graphics memory opened as a host heap through a view of ours"
            );
            // shortcut: the view stays mapped for good (the heap holds its
            // pages while anything names it).
            Ok(Region { start: first, end: first + bytes, heap, array: None })
        }
        Err(Unopened::NoView(e)) => Err((5, format!("no view of the stretch: {e}"))),
        Err(Unopened::NotCommitted) => Err((4, "pages of the stretch are not committed".to_owned())),
        Err(Unopened::Refused(e)) => Err((5, format!("refused by the host: {e}"))),
    }
}

/// Why [`open_view`] opened no heap.
enum Unopened {
    /// The host mapped no view of the section.
    NoView(std::io::Error),
    /// A page of the view is not committed.
    NotCommitted,
    /// The host would not open the view as a heap.
    Refused(windows::core::Error),
}

/// Maps `bytes` of `section` from `offset` on at an address of ours and opens
/// that view as a host heap: the heap and our view. On a refusal the view is
/// unmapped again.
fn open_view(device: &ID3D12Device, section: usize, offset: u64, bytes: u64) -> Result<(ID3D12Heap, usize), Unopened> {
    // SAFETY: the section of a view the title has; the runtime keeps its
    // handle open while a view of it is there, and the range is inside it.
    let view = unsafe { mem::MapViewOfFile(section as _, mem::FILE_MAP_WRITE, (offset >> 32) as u32, offset as u32, bytes as usize) }.Value as usize;
    if view == 0 {
        return Err(Unopened::NoView(std::io::Error::last_os_error()));
    }
    let unmap = || {
        // SAFETY: our own view, nothing opened on it.
        unsafe { mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) };
    };
    if !committed(view, bytes as usize) {
        unmap();
        return Err(Unopened::NotCommitted);
    }
    match crate::inplace::open(device, crate::inplace::From::Part(view, bytes as usize)) {
        Ok(heap) => Ok((heap, view)),
        Err(e) => {
            unmap();
            Err(Unopened::Refused(e))
        }
    }
}

/// Whether every page of `[at, at + len)` is committed.
fn committed(at: usize, len: usize) -> bool {
    let mut here = at;
    while here < at + len {
        // SAFETY: plain data filled in by the query.
        let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { mem::VirtualQuery(here as *const _, &mut info, size_of_val(&info)) } == 0 || info.State != mem::MEM_COMMIT {
            return false;
        }
        here = (info.BaseAddress as usize).saturating_add(info.RegionSize);
    }
    true
}

fn bounds(regions: &Heaps) {
    let (lo, hi) = regions.bounds();
    BOUNDS[0].store(lo, Ordering::Relaxed);
    BOUNDS[1].store(hi, Ordering::Relaxed);
}

/// The title maps other pages at `[at, at + len)`: the regions over it are
/// forgotten (what is placed in them is let go by the caller); a page
/// array's retires, and our view of it is unmapped once nothing holds its
/// heap ([`tick`]).
pub(crate) fn forget(at: usize, len: usize) {
    let (at, end) = (at as u64, (at as u64).saturating_add(len as u64));
    if BOUNDS[1].load(Ordering::Relaxed) <= at || BOUNDS[0].load(Ordering::Relaxed) >= end {
        return;
    }
    let mut regions = regions();
    let (n, taken) = regions.forget(at, end);
    STATS[7].fetch_add(n as u64, Ordering::Relaxed);
    bounds(&regions);
    pages_retired(&taken);
}

/// Whether `[at, at + len)` touches ported memory (a quick look).
fn touches(at: usize, len: usize) -> bool {
    let hi = BOUNDS[1].load(Ordering::Relaxed);
    hi != 0 && (at as u64) < hi && (at as u64).saturating_add(len as u64) > BOUNDS[0].load(Ordering::Relaxed)
}

/// A fill of upload memory read `len` bytes at `src` on the CPU.
pub(crate) fn filled(src: usize, len: usize) {
    if touches(src, len) {
        STATS[9].fetch_add(1, Ordering::Relaxed);
        STATS[10].fetch_add(len as u64, Ordering::Relaxed);
    }
}

/// A title buffer copy was done on the CPU.
pub(crate) fn copied(dst: usize, src: usize, len: usize) {
    if touches(dst, len) || touches(src, len) {
        STATS[11].fetch_add(1, Ordering::Relaxed);
        STATS[12].fetch_add(len as u64, Ordering::Relaxed);
    }
}

// ----- The build plan's tier 2: the title's other page arrays (part A5) -----

/// Since the start, for page arrays: regions opened, their bytes; title
/// buffers and windows placed; refused because the memory is no in-order
/// stretch of a section, because the stretch is over [`MOST`], because pages
/// are not committed, because the host gave no view or would not open it,
/// because no buffer could be placed; of the host's refusals, those of arrays
/// no page of which is shown twice (what the plain fallback would have
/// taken); arrays demoted; ranges left to a class on tier 1 ([`claimed`]);
/// regions retired; our views of them unmapped; buffers left to a copy for
/// lying in a stretch's last 64 KiB ([`room_after`]).
static PAGES: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];

/// [`PAGES`]' places.
const P_OPENED: usize = 0;
const P_BYTES: usize = 1;
const P_PLACED: usize = 2;
const P_NOT_A_STRETCH: usize = 3;
const P_OVER_THE_MOST: usize = 4;
const P_NOT_COMMITTED: usize = 5;
const P_REFUSED: usize = 6;
const P_NO_BUFFER: usize = 7;
const P_PLAIN_WANTED: usize = 8;
const P_DEMOTED: usize = 9;
const P_CLAIMED: usize = 10;
const P_RETIRED: usize = 11;
const P_UNMAPPED: usize = 12;
const P_AT_THE_END: usize = 13;

/// Whether a buffer whose pages end at `end` (64 KiB aligned) has at least
/// 64 KiB of the region after it. Past a region our view of the section ends,
/// and the region is a heap of its own, so a read past the title's buffer (an
/// unsized root view, a constant view rounded up to 256 bytes) finds no
/// memory there and faults on the card; a copy (the tracked path) lies in the
/// host's own memory, where such a read finds the copy's neighbours. So a
/// buffer in a stretch's last 64 KiB goes the copy's way, and its array stays
/// on tier 2. (Session X3, 2026-12-07: an MMU fault on the card 67 s into a
/// run with page arrays in place, after two arrays whose stretches end at
/// holes were demoted; the cause not yet known, this a way to it closed.)
fn room_after(end: u64, region_end: u64) -> bool {
    end.checked_add(K64).is_some_and(|after| after <= region_end)
}

/// Why the plain fallback ([`decide`]'s second step) refuses: it is not built.
///
/// A heap opened on plain private memory at the title's address holds those
/// pages: the title's unmap, remap or free of them fails while it stands
/// (error 87, `crate::inplace`), so the heap would have to be gone before each
/// such call of the title's. It goes only when the last list that holds a
/// buffer in it has run and been reset, which the line does some submissions
/// later (`VICTORY_BURY_LAG`), not on demand; a wait for that inside the
/// title's mapping call (or inside the queue's page-mapping copy, which can
/// make an array aliased) could wait for work only that thread would send.
/// And the plain pages would not be the section's: the runtime's writes by
/// page number (DirectStorage's, through the section) would miss them, and
/// the guards of copies over them would be refused while the heap stands.
const PLAIN: &str = "the plain fallback is not built: a heap at the title's address cannot be closed before the title's next mapping call there";

/// How a page array's range was put in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// A heap on a second view of ours of the section.
    SecondView,
    /// Plain private memory at the title's address, opened there.
    Plain,
}

/// A stretch to open: its first address, its bytes, the section and the
/// offset of its first byte in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stretch {
    first: u64,
    bytes: u64,
    section: usize,
    offset: u64,
}

/// The stretch to open for a page array's range `[at, end)` (64 KiB aligned),
/// from how the views cover it and its stretch (`crate::inplace::page_array`):
/// the whole in-order stretch of one section around it if that is no more
/// than [`MOST`], else the range alone. `Err` with the place in [`PAGES`] and
/// why: the range is not one run of a section (pages mapped one view at a
/// time in an order of their own are not), or is over [`MOST`] itself.
fn pages_shape(cover: Cover, stretch: Option<(usize, usize, usize, u64)>, at: u64, end: u64) -> Result<Stretch, (usize, String)> {
    let Some((first, bytes, section, offset)) = stretch else {
        let what = match cover {
            Cover::Scattered => "scattered: its pages are views of more than one place, not one in-order stretch of a section",
            Cover::Holes => "views show only a part of it",
            Cover::None | Cover::Run(..) => "no view shows it",
        };
        return Err((P_NOT_A_STRETCH, what.to_owned()));
    };
    let (mut first, mut bytes, mut offset) = (first as u64, bytes as u64, offset);
    if bytes > MOST {
        // Only what was asked for.
        offset += at - first;
        (first, bytes) = (at, end - at);
    }
    if bytes > MOST {
        return Err((P_OVER_THE_MOST, format!("{bytes:#x} bytes, over the most of a region")));
    }
    if first > at || first + bytes < end || offset % K64 != 0 {
        return Err((P_NOT_A_STRETCH, format!("the stretch {first:#x}+{bytes:#x} does not hold it")));
    }
    Ok(Stretch { first, bytes, section, offset })
}

/// How a page array's range is put in place, in the build plan's order: a
/// heap on a second view of ours of the section ([`Way::SecondView`]);
/// failing that, for an array no page of which is shown at two addresses
/// (`aliased` false), plain private memory at the title's address
/// ([`Way::Plain`]); failing both, or for a range that is no stretch
/// (`shape`), nothing: `Err` with the place in [`PAGES`] and why, and the
/// array leaves tier 2.
fn decide<T>(
    shape: Result<Stretch, (usize, String)>,
    aliased: bool,
    second_view: impl FnOnce(&Stretch) -> Result<T, (usize, String)>,
    plain: impl FnOnce(&Stretch) -> Result<T, String>,
) -> Result<(T, Way), (usize, String)> {
    let stretch = shape?;
    let (at, second) = match second_view(&stretch) {
        Ok(opened) => return Ok((opened, Way::SecondView)),
        Err(refused) => refused,
    };
    if aliased {
        return Err((at, format!("{second}; a page of the array is shown at two addresses, so no plain fallback")));
    }
    match plain(&stretch) {
        Ok(opened) => Ok((opened, Way::Plain)),
        Err(e) => Err((at, format!("{second}; {e}"))),
    }
}

/// The class on tier 1 whose memory `[at, at + len)` is, if any: memory of a
/// page array that buffer objects or taken buffers hold stays theirs.
fn claimed(at: usize, len: usize) -> Option<Class> {
    if crate::tiers::tier(Class::BufferObjects) == 1 && crate::bufobj::meets(at, len) {
        return Some(Class::BufferObjects);
    }
    if crate::tiers::tier(Class::CardRings) == 1 && !crate::finals::taken_meeting(at, len).is_empty() {
        return Some(Class::CardRings);
    }
    None
}

/// Title memory `[start, start + len)` of a page array on tier 2, in place
/// (the build plan's part A5): a buffer placed in a heap on a view of ours of
/// the array's section. `None`: not a page array's memory, another class's,
/// an array demoted already, or refused now (the array is then demoted, with
/// why): the caller does what it did before.
fn pages_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    let at = start & !(K64 - 1);
    let end = start.checked_add(len.max(1))?.next_multiple_of(K64);
    // A quick look first ([`pages_place_in`] looks again under the regions'
    // lock): memory of no page array, or of one demoted already.
    let (array, _, _) = crate::inplace::page_array(at as usize, (end - at) as usize)?;
    if crate::tiers::tier_of(Class::PageArrays, array.id) != 2 {
        return None;
    }
    if let Some(class) = claimed(start as usize, len as usize) {
        let n = PAGES[P_CLAIMED].fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::info!(start = format_args!("{start:#x}"), len, class = class.name(), "page arrays in place: memory a class on tier 1 holds stays that class's");
        }
        return None;
    }
    let host = crate::host::host()?;
    let placed = pages_place_in(&host.device, start, len, |array| crate::tiers::tier_of(Class::PageArrays, array) == 2).ok()?;
    crate::inplace::counted(window, len);
    let n = PAGES[P_PLACED].fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 32 || n.is_power_of_two() {
        tracing::info!(
            start = format_args!("{start:#x}"),
            len,
            window,
            array = array.id,
            "page arrays in place (VICTORY_IN_PLACE_PAGES): title memory read and written by the card where the title has it"
        );
    }
    Some(placed)
}

/// Why [`pages_place_in`] placed nothing.
#[derive(Debug)]
enum Unplaced {
    /// No view shows the memory, or its array is off tier 2 already.
    NotOurs,
    /// In the last 64 KiB of its stretch ([`room_after`]): a copy, the array
    /// as it is.
    AtTheEnd,
    /// Refused now: the array's number and section, the place in [`PAGES`],
    /// and why. The array was demoted.
    Refused { array: u64, section: usize, stat: usize, why: String },
}

/// [`pages_for`]'s work: the region holding the pages of `[start, start +
/// len)`, opened if none does ([`decide`]), and a buffer placed in it.
/// `on_tier_2`: whether an array (by its number) is on tier 2 now, asked under
/// the regions' lock. A refusal demotes the array there and then, under the
/// same lock, so that no region of it is opened after its demotion.
fn pages_place_in(device: &ID3D12Device, start: u64, len: u64, on_tier_2: impl Fn(u64) -> bool) -> Result<Placed, Unplaced> {
    let mut regions = regions();
    let placed = place_locked(&mut regions, device, start, len, on_tier_2);
    if let Err(Unplaced::Refused { array, section, stat, why }) = &placed {
        PAGES[*stat].fetch_add(1, Ordering::Relaxed);
        demote(&mut regions, *array, &format!("{start:#x}+{len:#x} of the array of section {section:#x}: {why}"));
    }
    placed
}

/// [`pages_place_in`] with the regions locked.
fn place_locked(regions: &mut Heaps, device: &ID3D12Device, start: u64, len: u64, on_tier_2: impl Fn(u64) -> bool) -> Result<Placed, Unplaced> {
    let at = start & !(K64 - 1);
    let end = (start + len.max(1)).next_multiple_of(K64);
    // The views are read under the regions' lock: the title's remap takes
    // what it shows out of the views first and then forgets the regions over
    // it, so a region opened on what the views say is forgotten with them.
    let i = match regions.holding(at, end) {
        Some(i) => i,
        None => {
            let (array, cover, stretch) = crate::inplace::page_array(at as usize, (end - at) as usize).ok_or(Unplaced::NotOurs)?;
            if !on_tier_2(array.id) {
                return Err(Unplaced::NotOurs);
            }
            let second_view = |s: &Stretch| match open_view(device, s.section, s.offset, s.bytes) {
                Ok((heap, view)) => Ok(Region {
                    start: s.first,
                    end: s.first + s.bytes,
                    heap,
                    array: Some(ArrayRegion { view, section: s.section, array: array.id, placed: Vec::new(), held: Vec::new() }),
                }),
                Err(Unopened::NoView(e)) => Err((P_REFUSED, format!("no view of the stretch: {e}"))),
                Err(Unopened::NotCommitted) => Err((P_NOT_COMMITTED, "pages of the stretch are not committed".to_owned())),
                Err(Unopened::Refused(e)) => Err((P_REFUSED, format!("the host would not open a view of the section as a heap: {e}"))),
            };
            let plain = |_: &Stretch| {
                PAGES[P_PLAIN_WANTED].fetch_add(1, Ordering::Relaxed);
                Err(PLAIN.to_owned())
            };
            let (region, way) = decide(pages_shape(cover, stretch, at, end), array.aliased, second_view, plain)
                .map_err(|(stat, why)| Unplaced::Refused { array: array.id, section: array.section, stat, why })?;
            let bytes = region.end - region.start;
            let n = PAGES[P_OPENED].fetch_add(1, Ordering::Relaxed) + 1;
            PAGES[P_BYTES].fetch_add(bytes, Ordering::Relaxed);
            crate::tiers::held(Class::PageArrays, 2, bytes as i64);
            if n <= 32 || n.is_power_of_two() {
                tracing::info!(
                    start = format_args!("{:#x}", region.start),
                    bytes,
                    array = array.id,
                    section = format_args!("{:#x}", array.section),
                    aliased = array.aliased,
                    ?way,
                    "page arrays in place: a stretch of a page array opened as a host heap through a view of ours"
                );
            }
            regions.open.push(region);
            bounds(regions);
            regions.open.len() - 1
        }
    };
    let region = &mut regions.open[i];
    // (A region of port 1's holds only memory below 4 GiB: never asked here.)
    let Some(array) = &mut region.array else {
        return Err(Unplaced::NotOurs);
    };
    if !room_after(end, region.end) {
        PAGES[P_AT_THE_END].fetch_add(1, Ordering::Relaxed);
        return Err(Unplaced::AtTheEnd);
    }
    let buffer = crate::inplace::place(device, &region.heap, at - region.start, end - at).map_err(|e| Unplaced::Refused {
        array: array.array,
        section: array.section,
        stat: P_NO_BUFFER,
        why: format!("no buffer placed in the region: {e}"),
    })?;
    // (Those nothing else holds any more go: the list stays as short as what
    // is in use.)
    array.placed.retain(held_placed);
    array.placed.push(buffer.clone());
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - at);
    Ok(Placed { buffer, heap: region.heap.clone(), gpu, bias: start - at })
}

/// Whether anything but a region's record holds `buffer`, placed in it
/// (`crate::host::references`): if not, the record lets it go, and it is
/// destroyed. The check of kept slots (`crate::check::slots`) is told of
/// that: one load without it.
fn held_placed(buffer: &ID3D12Resource) -> bool {
    let held = crate::host::references(buffer) > 1;
    if !held {
        crate::check::slots::gone(buffer, crate::check::slots::Gone::Destroyed);
    }
    held
}

/// Whether [`tick`] has anything to do: a range to let go, a region retired.
static WORK: AtomicBool = AtomicBool::new(false);

/// The array `array` leaves tier 2, saying why once (`crate::tiers::demote`):
/// its regions retire, and what was placed in them is let go at the next
/// sweep (not here: the caller holds the copies' tables; [`Regions::let_go`]).
/// With the regions locked, as their opening is.
fn demote(regions: &mut Heaps, array: u64, why: &str) {
    if !crate::tiers::demote(Class::PageArrays, array, why) {
        return;
    }
    PAGES[P_DEMOTED].fetch_add(1, Ordering::Relaxed);
    let taken = regions.demoted(array);
    bounds(regions);
    pages_retired(&taken);
}

/// A copy `crate::shadow` made of title memory in place (of what
/// [`port1_place_for`] or [`pages_place_for`] gave, or another part placed):
/// if it is on a buffer placed in a page array's region, the address map
/// names it on tier 2 (`crate::shadow::hold`, the build plan's part B2) until
/// the region retires ([`pages_retired`]). Under the regions' lock, so that a
/// region retired meanwhile registers nothing. Nothing unless the map is kept
/// and the page arrays are on tier 2.
pub(crate) fn copy_made(copy: &std::sync::Arc<crate::shadow::Shadow>) {
    if !pages_on() || !crate::addrmap::kept() {
        return;
    }
    let (start, len) = copy.span();
    if start < LOW || BOUNDS[1].load(Ordering::Relaxed) <= start || BOUNDS[0].load(Ordering::Relaxed) > start {
        return;
    }
    let mut regions = regions();
    if regions.hold_span(start, len, |buffer| *buffer == copy.buffer) {
        crate::shadow::hold(copy, Class::PageArrays, false);
    }
}

/// What of page arrays' regions was taken out of use: no longer held on tier
/// 2, and the address map names nothing of theirs any more (from the next
/// lookup on, today's path answers there); our views go at a later sweep.
/// With the regions locked, as copies are registered in them ([`copy_made`]).
fn pages_retired(taken: &Taken) {
    held_let_go(&taken.held, crate::addrmap::remove);
    if taken.ranges.is_empty() {
        return;
    }
    let bytes: u64 = taken.ranges.iter().map(|(start, end)| end - start).sum();
    crate::tiers::held(Class::PageArrays, 2, -(bytes as i64));
    PAGES[P_RETIRED].fetch_add(taken.ranges.len() as u64, Ordering::Relaxed);
    WORK.store(true, Ordering::SeqCst);
}

/// The spans `held` of retired regions are taken out of the address map
/// (`remove`: `crate::addrmap::remove`, which does nothing unless the map is
/// kept): each span a copy was registered at, not the whole region, since
/// another class's range may lie in it.
fn held_let_go(held: &[(u64, u64)], mut remove: impl FnMut(u64, u64)) {
    for &(at, end) in held {
        remove(at, end);
    }
}

/// The runtime let go of `section`: the page arrays' regions on it retire,
/// what was placed in them is let go at the next sweep, as on a demotion (the
/// copies over them would go on showing the section's pages through our view
/// after the title maps others there), and our views of them are unmapped once
/// nothing holds their heaps (our view keeps the section's pages for a flight
/// still in the air).
pub(crate) fn section_gone(section: usize) {
    if !pages_on() {
        return;
    }
    let mut regions = regions();
    let taken = regions.section_gone(section);
    bounds(&regions);
    pages_retired(&taken);
}

/// Before a submission, with nothing in the air (`crate::inplace::tick`):
/// what the regions retired because their section went or their array was
/// demoted had in place is let go ([`Regions::let_go`]), and then our views of
/// retired regions that nothing holds any more are unmapped. One load while
/// there is nothing to do.
pub(crate) fn tick() {
    if !WORK.load(Ordering::SeqCst) {
        return;
    }
    // Cleared first: what is noted after the take below is done next time.
    WORK.store(false, Ordering::SeqCst);
    // Taken out under the regions' lock and let go outside it: the copies'
    // tables are locked before the regions where both are.
    let let_go = std::mem::take(&mut regions().let_go);
    for (at, end) in let_go {
        crate::shadow::in_place_let_go(at, end - at);
    }
    let mut regions = regions();
    let unmapped = regions.sweep(
        |heap| crate::host::references(heap) > 1,
        held_placed,
        // SAFETY: our own view; nothing is opened on it any more.
        |view| unsafe { mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) } != 0,
    );
    PAGES[P_UNMAPPED].fetch_add(unmapped, Ordering::Relaxed);
    if !regions.retired.is_empty() {
        WORK.store(true, Ordering::SeqCst);
    }
}

/// For the frame-rate line: what is in place, and what of ours read or
/// wrote it on the CPU per frame.
pub(crate) fn log(frames: f64) {
    if pages_on() {
        let p: Vec<u64> = PAGES.iter().map(|s| s.load(Ordering::Relaxed)).collect();
        tracing::info!(
            "page arrays in place (VICTORY_IN_PLACE_PAGES, tier 2): {} regions opened ({} MB), {} title buffers and windows placed in them; refused: {} not \
             one in-order stretch of a section, {} over the most of a region, {} not committed, {} by the host ({} of arrays shown nowhere twice, which the \
             plain fallback would take), {} no buffer, {} in a stretch's last 64 KiB (a copy); {} arrays demoted to tier 3; {} left to a class on tier 1; {} regions \
             retired, {} of our views unmapped",
            p[P_OPENED],
            p[P_BYTES] >> 20,
            p[P_PLACED],
            p[P_NOT_A_STRETCH],
            p[P_OVER_THE_MOST],
            p[P_NOT_COMMITTED],
            p[P_REFUSED],
            p[P_PLAIN_WANTED],
            p[P_NO_BUFFER],
            p[P_AT_THE_END],
            p[P_DEMOTED],
            p[P_CLAIMED],
            p[P_RETIRED],
            p[P_UNMAPPED],
        );
    }
    if !on() {
        return;
    }
    let s: Vec<u64> = STATS.iter().map(|s| s.load(Ordering::Relaxed)).collect();
    let per: Vec<f64> = STATS[9..].iter().map(|s| s.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        "renderer port 1 (VICTORY_PORT_CONSTANTS=1): {} regions of the title's graphics memory in place ({} MB), {} title buffers and windows placed in them \
         (no host copy, nothing sent up or fetched back for them); per frame on the CPU: {:.0} fills read out of them ({:.1} KB), {:.1} buffer copies \
         touching them ({:.1} KB); since the start refused: {} not one stretch of a section, {} not committed, {} by the host, {} no buffer; {} regions \
         forgotten (other pages mapped there)",
        s[0],
        s[1] >> 20,
        s[2],
        per[0],
        per[1] / 1024.0,
        per[2],
        per[3] / 1024.0,
        s[3],
        s[4],
        s[5],
        s[6],
        s[7],
    );
}

#[cfg(test)]
mod tests {
    /// A buffer goes in place only with 64 KiB of its region after its last page block; one in the stretch's last
    /// 64 KiB is left to a copy (negative control: one block further in, it goes in place).
    #[test]
    fn a_buffer_at_a_stretchs_end_is_left_to_a_copy() {
        use super::{K64, room_after};
        let (start, end) = (0x1_0000_0000u64, 0x1_0040_0000u64);
        assert!(!room_after(end, end), "its last block is the stretch's last");
        assert!(room_after(end - K64, end), "one block before the end");
        assert!(room_after(start + K64, end));
        assert!(!room_after(u64::MAX - 1, u64::MAX), "no overflow");
    }

    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Only the title's 32-bit memory is asked for.
    #[test]
    fn only_memory_below_4_gib_is_wanted_with_the_switch() {
        // The switch is read once from the environment; tests do not set
        // it, so nothing is wanted.
        if !on() {
            assert!(!wanted(0x3431_0000, 0x1000));
        }
        let low = |at: u64, len: u64| at.checked_add(len).is_some_and(|end| end <= LOW && len > 0);
        assert!(low(0x34e1_0000, 0xae0_0000));
        assert!(!low(0xffff_0000, 0x2_0000));
        assert!(!low(0x000e_1c80_0000, 0x1000));
        assert!(!low(u64::MAX, 2));
    }

    /// The decision of the build plan's part A5: with `VICTORY_IN_PLACE_PAGES`
    /// off the path is renderer port 1's for what it wanted before and
    /// nothing for the rest, as before; on, the page arrays take only memory
    /// wholly above the 32-bit graphics memory, and port 1 keeps all of its.
    #[test]
    fn the_page_arrays_take_only_memory_port_1_does_not_and_nothing_with_their_switch_off() {
        // What port 1 asked before the page arrays: `wanted` with port 1 on or off.
        let before = |port1: bool, at: u64, len: u64| port1 && at.checked_add(len).is_some_and(|end| end <= LOW && len > 0);
        let cases = [
            (0x3431_0000, 0x1000),
            (0x34e1_0000, 0xae0_0000),
            (0xffff_0000, 0x1_0000),
            (0xffff_0000, 0x2_0000),
            (LOW, 0x1000),
            (0x000e_1c80_0000, 0x1000),
            (0x000e_1c80_0000, 0),
            (u64::MAX, 2),
        ];
        for (at, len) in cases {
            for port1 in [false, true] {
                let old = if before(port1, at, len) { Route::Port1 } else { Route::Neither };
                assert_eq!(route(port1, false, at, len), old, "switch off: as before ({at:#x}+{len:#x}, port 1 {port1})");
                let new = route(port1, true, at, len);
                if old == Route::Port1 {
                    assert_eq!(new, Route::Port1, "port 1 keeps its memory");
                } else {
                    let above = len > 0 && at >= LOW && at.checked_add(len).is_some();
                    assert_eq!(new, if above { Route::Pages } else { Route::Neither }, "{at:#x}+{len:#x}");
                }
            }
        }
        // Across the line: neither.
        assert_eq!(route(true, true, LOW - 0x1000, 0x2000), Route::Neither);
        // The switch is read once from the environment; tests do not set it.
        if !pages_on() {
            assert_eq!(route(on(), pages_on(), 0x000e_1c80_0000, 0x1000), Route::Neither);
        }
    }

    fn stretch_of(first: u64, bytes: u64) -> Stretch {
        Stretch { first, bytes, section: 7, offset: 0 }
    }

    /// The plan's order: a second view of the section first; then, only for
    /// an array no page of which is shown twice, plain memory at the title's
    /// address; then nothing (tier 3), with both reasons.
    #[test]
    fn the_decision_goes_second_view_then_plain_then_tier_3() {
        let calls = RefCell::new(Vec::new());
        let second = |ok: bool| {
            let calls = &calls;
            move |_: &Stretch| {
                calls.borrow_mut().push("second view");
                if ok { Ok("on our view") } else { Err((P_REFUSED, "the host refused the view".to_owned())) }
            }
        };
        let plain = |ok: bool| {
            let calls = &calls;
            move |_: &Stretch| {
                calls.borrow_mut().push("plain");
                if ok { Ok("at the title's address") } else { Err("plain refused".to_owned()) }
            }
        };
        let shape = || Ok(stretch_of(0x10_0000_0000, 4 * K64));
        let run = |shape: Result<Stretch, (usize, String)>, aliased, s, p| {
            calls.borrow_mut().clear();
            let got = decide(shape, aliased, second(s), plain(p));
            (got, calls.borrow().clone())
        };
        // The second view opens: nothing else is tried.
        let (got, called) = run(shape(), false, true, true);
        assert_eq!(got, Ok(("on our view", Way::SecondView)));
        assert_eq!(called, ["second view"]);
        // Aliased arrays take the second view too.
        assert_eq!(run(shape(), true, true, true).0, Ok(("on our view", Way::SecondView)));
        // Refused, unaliased: plain next.
        let (got, called) = run(shape(), false, false, true);
        assert_eq!(got, Ok(("at the title's address", Way::Plain)));
        assert_eq!(called, ["second view", "plain"]);
        // Refused, aliased: plain memory cannot show a page at two addresses.
        let (got, called) = run(shape(), true, false, true);
        let (stat, why) = got.unwrap_err();
        assert_eq!(called, ["second view"]);
        assert_eq!(stat, P_REFUSED);
        assert!(why.contains("the host refused the view") && why.contains("shown at two addresses"), "{why}");
        // Both refused: tier 3, with both reasons.
        let (got, called) = run(shape(), false, false, false);
        let (stat, why) = got.unwrap_err();
        assert_eq!(called, ["second view", "plain"]);
        assert_eq!(stat, P_REFUSED);
        assert!(why.contains("the host refused the view") && why.contains("plain refused"), "{why}");
        // No stretch: neither is tried.
        let (got, called) = run(Err((P_NOT_A_STRETCH, "scattered".to_owned())), false, true, true);
        assert_eq!(got, Err((P_NOT_A_STRETCH, "scattered".to_owned())));
        assert!(called.is_empty());
        // What runs today: the plain step refuses, saying why.
        let today = decide(shape(), false, |_: &Stretch| Err::<(), _>((P_REFUSED, "refused".to_owned())), |_| Err(PLAIN.to_owned()));
        assert!(today.unwrap_err().1.contains("not built"));
    }

    /// The stretch to open: the whole in-order stretch where it is no more
    /// than the most of a region, else the range alone; refused where even
    /// that is over, or where the range is no run of a section.
    #[test]
    fn the_shape_is_the_whole_stretch_or_the_range_under_the_most() {
        let at = 0x10_0000_0000u64;
        let run = Cover::Run(7, 0);
        // The whole stretch around it.
        let whole = Some((at as usize - 2 * K64 as usize, 8 * K64 as usize, 7, 0x40_0000));
        assert_eq!(pages_shape(run, whole, at, at + K64), Ok(Stretch { first: at - 2 * K64, bytes: 8 * K64, section: 7, offset: 0x40_0000 }));
        // A stretch over the most: the range alone, at its own offset.
        let big = Some((at as usize - 2 * K64 as usize, (MOST + 4 * K64) as usize, 7, 0x40_0000));
        assert_eq!(pages_shape(run, big, at, at + K64), Ok(Stretch { first: at, bytes: K64, section: 7, offset: 0x40_0000 + 2 * K64 }));
        // The range itself over the most.
        let (stat, _) = pages_shape(run, Some((at as usize, (MOST + K64) as usize, 7, 0)), at, at + MOST + K64).unwrap_err();
        assert_eq!(stat, P_OVER_THE_MOST);
        // No run of a section.
        for (cover, what) in [(Cover::Scattered, "scattered"), (Cover::Holes, "only a part"), (Cover::None, "no view")] {
            let (stat, why) = pages_shape(cover, None, at, at + K64).unwrap_err();
            assert_eq!(stat, P_NOT_A_STRETCH);
            assert!(why.contains(what), "{why}");
        }
    }

    /// Pages mapped one view at a time in an order of their own are no
    /// stretch: the decision refuses them before any view is opened, says
    /// why, and the array leaves tier 2 for good (`crate::tiers`'s book, by
    /// the array's number); an array mapped in order is one stretch.
    #[test]
    fn a_scattered_mapping_demotes_with_its_reason() {
        let k = K64 as usize;
        let (scattered, in_order) = (0x7_b000_0000usize, 0x7_c000_0000usize);
        let (a, b) = (0x5ca7_0001usize, 0x5ca7_0002usize);
        crate::inplace::title_memory_section(a, 16 * K64, false);
        crate::inplace::title_memory_section(b, 16 * K64, false);
        // One page at a time, in an order of their own.
        for (i, page) in [(0, 5), (1, 2), (2, 9)] {
            crate::inplace::title_memory_view(scattered + i * k, k, a, (page * k) as u64);
        }
        // Another array, mapped in order in two calls.
        crate::inplace::title_memory_view(in_order, 2 * k, b, 0);
        crate::inplace::title_memory_view(in_order + 2 * k, 2 * k, b, 2 * K64);

        let (array, cover, stretch) = crate::inplace::page_array(scattered, 3 * k).unwrap();
        assert_eq!(cover, Cover::Scattered);
        let mut opened = false;
        let got = decide(pages_shape(cover, stretch, scattered as u64, (scattered + 3 * k) as u64), array.aliased, |_| {
            opened = true;
            Ok(())
        }, |_| Ok(()));
        let (stat, why) = got.unwrap_err();
        assert_eq!(stat, P_NOT_A_STRETCH);
        assert!(why.contains("scattered"), "{why}");
        assert!(!opened, "no view is opened for it");
        // The demotion: once, only that array, only down.
        let (other, cover, stretch) = crate::inplace::page_array(in_order + k, 2 * k).unwrap();
        assert_ne!(other.id, array.id);
        let mut book = crate::tiers::Book::default();
        assert!(book.demote(Class::PageArrays, 2, array.id));
        assert!(!book.demote(Class::PageArrays, 2, array.id), "once");
        assert_eq!(book.tier_of(Class::PageArrays, 2, array.id), 3);
        assert_eq!(book.tier_of(Class::PageArrays, 2, other.id), 2, "another array stays");
        // The array mapped in order is one stretch, both views of it.
        assert_eq!(cover, Cover::Run(b, K64));
        let at = (in_order + k) as u64;
        assert_eq!(pages_shape(cover, stretch, at, at + 2 * K64), Ok(Stretch { first: in_order as u64, bytes: 4 * K64, section: b, offset: 0 }));
        crate::inplace::views_gone(scattered, 3 * k);
        crate::inplace::views_gone(in_order, 4 * k);
        crate::inplace::title_memory_section_gone(a);
        crate::inplace::title_memory_section_gone(b);
    }

    /// A stand-in for a heap or a buffer: says when it goes.
    struct Probe {
        name: &'static str,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.log.borrow_mut().push(format!("{} let go", self.name));
        }
    }

    type Fake = Regions<Rc<Probe>, Rc<Probe>>;

    fn region(log: &Rc<RefCell<Vec<String>>>, name: &'static str, start: u64, view: usize, section: usize, array: u64) -> (Region<Rc<Probe>, Rc<Probe>>, Rc<Probe>, Rc<Probe>) {
        let heap = Rc::new(Probe { name, log: log.clone() });
        let buffer = Rc::new(Probe { name: "buffer", log: log.clone() });
        let region = Region {
            start,
            end: start + 4 * K64,
            heap: heap.clone(),
            array: Some(ArrayRegion { view, section, array, placed: vec![buffer.clone()], held: Vec::new() }),
        };
        (region, heap, buffer)
    }

    fn held(p: &Rc<Probe>) -> bool {
        Rc::strong_count(p) > 1
    }

    /// Section gone while a flight in the air still reads a buffer placed in
    /// its region (the list holds the buffer and the heap, as a copy in place
    /// does): the heap and our view stay until the flight has landed and its
    /// list let go; then the buffer and the heap go, and only then the view.
    /// Unmapped at once, the flight would read pages no view keeps.
    #[test]
    fn section_gone_with_a_flight_in_the_air_keeps_the_heap_until_the_flight_lands() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let unmap = |view: usize| {
            log.borrow_mut().push(format!("view {view:#x} unmapped"));
            true
        };
        let mut regions = Fake::new();
        let (gone, heap, buffer) = region(&log, "heap", 0x10_0000_0000, 0xa000_0000, 7, 1);
        let (stays, ..) = region(&log, "other heap", 0x10_1000_0000, 0xb000_0000, 8, 2);
        regions.open.push(gone);
        regions.open.push(stays);
        // A flight in the air holds the copy in place over it.
        let flight = (heap, buffer);
        assert_eq!(regions.section_gone(7).ranges, [(0x10_0000_0000, 0x10_0000_0000 + 4 * K64)]);
        assert_eq!(regions.open.len(), 1, "the other section's region stays");
        assert_eq!(regions.sweep(held, held, unmap), 0);
        assert_eq!(regions.sweep(held, held, unmap), 0, "however often it is asked");
        assert!(log.borrow().is_empty(), "nothing goes while the flight holds it: {:?}", log.borrow());
        // The flight lands and its list is reset.
        drop(flight);
        assert_eq!(regions.sweep(held, held, unmap), 1);
        assert_eq!(*log.borrow(), ["buffer let go", "heap let go", "view 0xa0000000 unmapped"]);
        assert!(regions.retired.is_empty());
    }

    /// The copies the tables keep of title buffers and windows in place hold a
    /// buffer placed in the region and its heap (as `crate::shadow`'s copies
    /// in place do). When the region's section goes, every copy over it is let
    /// go at the next sweep, as on a demotion, and only then are the views
    /// unmapped. A region forgotten because the title mapped other pages over
    /// part of it lets go of the copies over the rest of it the same way (its
    /// caller lets go of those over the pages mapped at once); a region of
    /// another section leaves nothing to let go. Left in the tables, the copies would
    /// show the gone section's pages through our view for good, and the view
    /// would never be unmapped.
    #[test]
    fn section_gone_lets_go_of_what_was_placed_in_its_regions_as_a_demotion_does() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut regions = Fake::new();
        let (gone, heap, buffer) = region(&log, "heap", 0x10_0000_0000, 0xa000_0000, 7, 1);
        let (demoted, demoted_heap, demoted_buffer) = region(&log, "demoted heap", 0x10_1000_0000, 0xb000_0000, 8, 2);
        let (stays, stays_heap, stays_buffer) = region(&log, "other heap", 0x10_2000_0000, 0xc000_0000, 9, 3);
        let (forgotten, forgotten_heap, forgotten_buffer) = region(&log, "forgotten heap", 0x10_3000_0000, 0xd000_0000, 10, 4);
        regions.open.extend([gone, demoted, stays, forgotten]);
        // The tables: copies in place of a title buffer and of a window in the
        // region whose section goes, of a title buffer in the demoted array's
        // region and in the region that stays, and of one in the forgotten
        // region past the pages the title mapped over it (its caller let go of
        // the copies over those).
        let mut tables = vec![
            (0x10_0000_0000 + 0x80, (heap.clone(), buffer.clone())),
            (0x10_0000_0000 + 2 * K64, (heap, buffer)),
            (0x10_1000_0000 + K64, (demoted_heap, demoted_buffer)),
            (0x10_2000_0000, (stays_heap, stays_buffer)),
            (0x10_3000_0000 + 2 * K64, (forgotten_heap, forgotten_buffer)),
        ];
        assert_eq!(regions.section_gone(7).ranges, [(0x10_0000_0000, 0x10_0000_0000 + 4 * K64)]);
        assert_eq!(regions.demoted(2).ranges.len(), 1);
        assert_eq!(regions.forget(0x10_3000_0000, 0x10_3000_0000 + K64).0, 1);
        // The next sweep (`tick`): the copies over what is to be let go first
        // (`crate::shadow::in_place_let_go`), then the views.
        let let_go = std::mem::take(&mut regions.let_go);
        tables.retain(|(at, _)| !let_go.iter().any(|&(start, end)| (start..end).contains(at)));
        assert_eq!(
            tables.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [0x10_2000_0000],
            "every copy over the regions of the gone section, of the demoted array and of the forgotten region is let go: {let_go:x?}"
        );
        let mut views = Vec::new();
        assert_eq!(regions.sweep(held, held, |view| {
            views.push(view);
            true
        }), 3);
        assert_eq!(views, [0xa000_0000, 0xb000_0000, 0xd000_0000], "the gone section's view is unmapped too");
        assert_eq!(regions.open.len(), 1, "the other section's region stays");
        assert!(regions.let_go.is_empty());
    }

    /// A list or a descriptor slot can keep a buffer and not its heap: the
    /// view stays while the buffer is held, too; and a view the host will not
    /// unmap yet is tried again.
    #[test]
    fn a_retired_region_waits_for_its_buffers_and_for_the_host() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut regions = Fake::new();
        let (r, heap, buffer) = region(&log, "heap", 0x10_0000_0000, 0xa000_0000, 7, 1);
        regions.open.push(r);
        drop(heap);
        let slot = buffer;
        assert_eq!(regions.demoted(1).ranges.len(), 1);
        assert_eq!(regions.sweep(held, held, |_| true), 0, "the buffer is held");
        drop(slot);
        let refused = std::cell::Cell::new(0);
        let unmap = |_: usize| {
            refused.set(refused.get() + 1);
            refused.get() > 1
        };
        assert_eq!(regions.sweep(held, held, unmap), 0, "the host would not unmap it yet");
        assert_eq!(*log.borrow(), ["buffer let go", "heap let go"], "the heap went all the same");
        assert_eq!(regions.sweep(held, held, unmap), 1, "tried again");
        assert!(regions.retired.is_empty());
    }

    /// Port 1's regions are forgotten as before (taken out, their heap let
    /// go, their view never unmapped); a page array's over the same range
    /// retires; a demotion takes only its array's regions.
    #[test]
    fn port_1_regions_are_forgotten_as_before_and_page_arrays_retire() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut regions = Fake::new();
        let port1 = Rc::new(Probe { name: "port 1 heap", log: log.clone() });
        regions.open.push(Region { start: 0x3431_0000, end: 0x3431_0000 + 8 * K64, heap: port1, array: None });
        let (a, ..) = region(&log, "array 1 heap", 0x10_0000_0000, 0xa000_0000, 7, 1);
        let (b, ..) = region(&log, "array 2 heap", 0x10_1000_0000, 0xb000_0000, 8, 2);
        let (c, ..) = region(&log, "array 1 second heap", 0x10_2000_0000, 0xc000_0000, 7, 1);
        regions.open.extend([a, b, c]);
        assert_eq!(regions.bounds(), (0x3431_0000, 0x10_2000_0000 + 4 * K64));
        // Nothing over the range: nothing taken.
        assert_eq!(regions.forget(0x3000_0000, 0x3431_0000), (0, Taken::default()));
        // Over port 1's and array 1's first region.
        let (n, retired) = regions.forget(0x3431_0000 + K64, 0x10_0000_0000 + K64);
        assert_eq!((n, retired.ranges), (2, vec![(0x10_0000_0000, 0x10_0000_0000 + 4 * K64)]));
        assert_eq!(*log.borrow(), ["port 1 heap let go"], "port 1's heap goes at once, as before");
        assert_eq!(regions.retired.len(), 1, "port 1's view is not retired: it stays mapped for good");
        // A demotion: array 1's other region, not array 2's.
        assert_eq!(regions.demoted(1).ranges, [(0x10_2000_0000, 0x10_2000_0000 + 4 * K64)]);
        assert_eq!(regions.open.len(), 1);
        assert_eq!(regions.open[0].array.as_ref().map(|a| a.array), Some(2));
        let mut views = Vec::new();
        assert_eq!(regions.sweep(held, held, |view| {
            views.push(view);
            true
        }), 2);
        assert_eq!(views, [0xa000_0000, 0xc000_0000]);
    }

    /// The build plan's part B2 over the page arrays (`VICTORY_ADDR_MAP`, page
    /// arrays on tier 2), without a device: a copy in place on a buffer placed
    /// in a page array's region is registered (as [`copy_made`] does, into a
    /// map of the test's own) and kept with its region; the map's answer for
    /// its range, taken as `crate::shadow`'s lookup takes it (by the tier now:
    /// `crate::shadow::answer_by`), is the copy in place. Once its region
    /// retires, by a demotion, by its section going or by the title mapping
    /// other pages there, the map names nothing there ([`pages_retired`]) and
    /// today's path answers. A range nothing registered, a copy on another
    /// part's buffer, one in port 1's region and one made after its region
    /// retired are never answered by the map.
    #[test]
    fn the_address_map_answers_a_page_array_s_copy_in_place_until_its_region_retires() {
        use crate::addrmap::{Entry, Pages};
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut regions = Fake::new();
        let (r1, _, b1) = region(&log, "array 1 heap", 0x10_0000_0000, 0xa000_0000, 7, 1);
        let (r2, _, b2) = region(&log, "array 2 heap", 0x10_1000_0000, 0xb000_0000, 8, 2);
        let (r3, _, b3) = region(&log, "array 3 heap", 0x10_2000_0000, 0xc000_0000, 9, 3);
        let port1 = Rc::new(Probe { name: "port 1 heap", log: log.clone() });
        regions.open.push(Region { start: 0x3431_0000, end: 0x3431_0000 + 8 * K64, heap: port1.clone(), array: None });
        regions.open.extend([r1, r2, r3]);
        let map = Pages::new();
        let mut book = crate::tiers::Book::default();
        // As `copy_made` and `crate::shadow::hold`: kept with its region, then
        // named in the map on tier 2 by its number.
        let made = |regions: &mut Fake, copy: u64, start: u64, len: u64, buffer: &Rc<Probe>| {
            let ours = regions.hold_span(start, len, |b| Rc::ptr_eq(b, buffer));
            if ours {
                map.insert(start, Entry { end: start + len, host: copy, offset: 0, class: Class::PageArrays, tier: 2 });
            }
            ours
        };
        // As `crate::shadow`'s lookup asks the map: the copy (every one here is
        // in place), or nothing (today's path).
        let answer = |book: &crate::tiers::Book, at: u64, len: u64| {
            crate::shadow::answer_by(map.find(at, len), |c, k| book.tier_of(c, 2, k), Some, |_: &u64| true)
        };
        let c1 = (0x10_0000_0000 + 0x80, 2 * K64);
        let c2 = (0x10_1000_0000 + K64, K64);
        let c3 = (0x10_2000_0000, 4 * K64);
        assert!(made(&mut regions, 1, c1.0, c1.1, &b1));
        assert!(made(&mut regions, 11, c1.0, c1.1, &b1), "made again over the same span");
        assert!(made(&mut regions, 2, c2.0, c2.1, &b2));
        assert!(made(&mut regions, 3, c3.0, c3.1, &b3));
        let other = Rc::new(Probe { name: "another part's buffer", log: log.clone() });
        assert!(!made(&mut regions, 4, 0x10_0000_0000 + 3 * K64, 0x100, &other), "another part's buffer");
        assert!(!made(&mut regions, 5, 0x3431_0000, 0x100, &port1), "port 1's region");
        assert!(!made(&mut regions, 6, 0x20_0000_0000, 0x100, &b1), "outside every region");
        assert_eq!(answer(&book, c1.0 + 0x100, 0x100), Some(11), "registered: the copy in place");
        assert_eq!(answer(&book, c2.0, c2.1), Some(2));
        assert_eq!(answer(&book, c3.0, 0x10), Some(3));
        assert_eq!(answer(&book, 0x10_0000_0000 + 3 * K64, 0x100), None, "not registered: today's path");
        assert_eq!(answer(&book, 0x3431_0000, 0x100), None);
        // A demotion: the map keys a demotion by a range's start, a page
        // array's is by its number: by itself the map would still answer.
        assert!(book.demote(Class::PageArrays, 2, 1));
        assert_eq!(answer(&book, c1.0, 0x100), Some(11), "what removing the spans is for");
        let taken = regions.demoted(1);
        assert_eq!(taken.held, [(c1.0, c1.0 + c1.1)], "its span, once");
        held_let_go(&taken.held, |at, end| map.remove(at, end));
        assert_eq!(answer(&book, c1.0, 0x100), None, "demoted: today's path");
        assert_eq!(answer(&book, c2.0, c2.1), Some(2), "another array's copy stays");
        // Its section goes.
        let taken = regions.section_gone(8);
        held_let_go(&taken.held, |at, end| map.remove(at, end));
        assert_eq!(answer(&book, c2.0, c2.1), None, "section gone: today's path");
        assert_eq!(answer(&book, c3.0, 0x10), Some(3));
        // The title maps other pages over part of it.
        let (n, taken) = regions.forget(c3.0 + 3 * K64, c3.0 + 4 * K64);
        assert_eq!((n, taken.held.as_slice()), (1, [(c3.0, c3.0 + c3.1)].as_slice()));
        held_let_go(&taken.held, |at, end| map.remove(at, end));
        assert_eq!(answer(&book, c3.0, 0x10), None, "retired: today's path");
        // A copy made over a retired region's memory is not registered.
        assert!(!made(&mut regions, 7, c1.0, c1.1, &b1));
        assert_eq!(answer(&book, c1.0, 0x100), None);
    }

    /// The default adapter under Wine (the card, through vkd3d:
    /// `scripts/linux/wine-tests.sh` runs these), else the software one; and
    /// whether it is Wine.
    fn test_device() -> Option<(ID3D12Device, bool)> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        use windows::core::s;
        // SAFETY: plain lookups in ntdll, always loaded.
        let wine = unsafe { GetModuleHandleA(s!("ntdll.dll")).is_ok_and(|ntdll| GetProcAddress(ntdll, s!("wine_get_version")).is_some()) };
        if !wine {
            return crate::inplace::tests::warp().map(|device| (device, false));
        }
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation on the default adapter.
        unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.ok()?;
        device.map(|device| (device, true))
    }

    /// The build plan's tier 2 on a device: a page array mapped as `xmem`
    /// maps it (views of the section's pages in turn, committed; a section
    /// made committed as under Wine, reserved as on Windows) is opened on a
    /// second view of ours of its section; a write through the title's view
    /// is seen by a copy from the heap, and the card's write shows in the
    /// title's view. The title can then unmap its views; the region retires
    /// and our view is unmapped once nothing holds the heap.
    #[test]
    fn warp_a_page_array_is_used_in_place_through_a_second_view_of_its_section() {
        let _turn = crate::indirect::tests::warp_turn();
        let Some((device, wine)) = test_device() else {
            eprintln!("no device (the software adapter, or the card under Wine): not run");
            return;
        };
        if windows::core::Interface::cast::<ID3D12Device13>(&device).is_err() {
            eprintln!("no ID3D12Device13 on this adapter: a view of a section cannot be opened as a heap; not run");
            return;
        }
        const K: usize = 64 << 10;
        // SAFETY (the whole test): the section, placeholder and views made
        // here.
        unsafe {
            let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
            let kind = if wine { mem::SEC_COMMIT } else { mem::SEC_RESERVE };
            let section = mem::CreateFileMappingW(windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE, std::ptr::null(), mem::PAGE_READWRITE | kind, 0, 8 * K as u32, std::ptr::null());
            assert!(!section.is_null());
            crate::inplace::title_memory_section(section as usize, 8 * K as u64, wine);
            let hole = mem::VirtualAlloc2(process, std::ptr::null(), 8 * K, mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER, mem::PAGE_NOACCESS, std::ptr::null_mut(), 0)
                .cast::<u8>();
            assert!(!hole.is_null());
            // Two views, pages 0..4 and 4..8 of the section, in turn.
            mem::VirtualFree(hole.cast(), 4 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER);
            let mut views = Vec::new();
            for (page, n) in [(0usize, 4usize), (4, 4)] {
                let view = mem::MapViewOfFile3(section, process, hole.add(page * K).cast(), (page * K) as u64, n * K, mem::MEM_REPLACE_PLACEHOLDER, mem::PAGE_READWRITE, std::ptr::null_mut(), 0);
                assert!(!view.Value.is_null(), "{}", std::io::Error::last_os_error());
                assert!(!mem::VirtualAlloc(view.Value, n * K, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null());
                crate::inplace::title_memory_view(view.Value as usize, n * K, section as usize, (page * K) as u64);
                views.push(view);
            }
            let base = hole as u64;
            // (Across both views, and with a page block of the stretch after its last: `room_after`.)
            let (start, len) = (base + K as u64 + 0x80, 5 * K as u64);
            // (On tier 2 whatever the switch: the test is of the path, not of the run's tiers.)
            let placed = pages_place_in(&device, start, len, |_| true).unwrap_or_else(|e| panic!("not placed: {e:?}"));
            assert_eq!(placed.bias, 0x80);
            {
                let r = regions();
                let i = r.holding(base, base + 8 * K as u64).expect("one region for the whole stretch");
                assert!(r.open[i].array.as_ref().is_some_and(|a| a.section == section as usize && a.placed.len() == 1));
            }
            // A buffer in the stretch's last page block is left to a copy, the array as it is (`room_after`).
            let last = pages_place_in(&device, base + 7 * K as u64 + 0x80, 0x100, |_| true);
            assert!(matches!(last, Err(Unplaced::AtTheEnd)), "{:?}", last.as_ref().err());
            {
                let r = regions();
                let i = r.holding(base, base + 8 * K as u64).expect("the region stays");
                assert!(r.open[i].array.as_ref().is_some_and(|a| a.placed.len() == 1), "nothing more placed");
            }
            // The title writes through its own view: a copy from the heap sees it.
            let mut rig = crate::inplace::Rig::new(&device).unwrap();
            for (i, b) in std::slice::from_raw_parts_mut(start as *mut u8, len as usize).iter_mut().enumerate() {
                *b = (i * 13 + 5) as u8;
            }
            let got = rig.fetch(&placed.buffer, placed.bias, len as usize).unwrap();
            assert!(got == std::slice::from_raw_parts(start as *const u8, len as usize), "a copy from the heap sees the title's writes, across both views");
            rig.store(&placed.buffer, placed.bias + 4 * K as u64, &[0xc3; 512]).unwrap();
            assert!(std::slice::from_raw_parts((start + 4 * K as u64) as *const u8, 512).iter().all(|&b| b == 0xc3), "the card's write shows in the title's view");
            drop(rig);
            // The title maps other pages there: its views are free to go, the region retires.
            drop(placed);
            forget(base as usize, 8 * K);
            for view in views {
                assert!(mem::UnmapViewOfFile2(process, view, mem::MEM_PRESERVE_PLACEHOLDER) != 0, "the title's own view can be unmapped");
            }
            crate::inplace::views_gone(base as usize, 8 * K);
            // Our view goes once nothing holds the heap (the adapter may let
            // go of it a moment after its last reference).
            let unmapped = (0..500).any(|_| {
                let n = regions().sweep(
                    |heap| crate::host::references(heap) > 1,
                    |buffer| crate::host::references(buffer) > 1,
                    |view| mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) != 0,
                );
                if n == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                n > 0
            });
            assert!(unmapped, "our view of the retired region is unmapped");
            assert!(regions().retired.is_empty());
            mem::VirtualFree(hole.cast(), 0, mem::MEM_RELEASE);
            mem::VirtualFree(hole.add(4 * K).cast(), 0, mem::MEM_RELEASE);
            crate::inplace::title_memory_section_gone(section as usize);
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }

    /// The address map on a device, through `crate::shadow` itself, where the
    /// map is kept and on and the page arrays are on tier 2 (CI's run under
    /// `VICTORY_ARCH=new`): a copy in place of a page array, made as
    /// `crate::shadow` makes a window's and registered ([`copy_made`]), is
    /// what the lookup (`crate::shadow::peek`) answers for its range, by the
    /// map: today's path has nothing there (no title buffer). A range of the
    /// region nothing registered is not answered. Once the array is demoted,
    /// or its region retires as the title maps other pages there, the lookup
    /// takes today's path.
    #[test]
    fn warp_the_address_map_answers_a_page_array_s_copy_in_place_until_it_leaves_tier_2() {
        let _turn = crate::indirect::tests::warp_turn();
        if !(crate::addrmap::kept() && crate::addrmap::on() && pages_on()) {
            eprintln!("the address map or the page arrays' tier 2 is off (VICTORY_ARCH=new turns both on): not run");
            return;
        }
        let Some((device, wine)) = test_device() else {
            eprintln!("no device (the software adapter, or the card under Wine): not run");
            return;
        };
        if windows::core::Interface::cast::<ID3D12Device13>(&device).is_err() {
            eprintln!("no ID3D12Device13 on this adapter: a view of a section cannot be opened as a heap; not run");
            return;
        }
        const K: usize = 64 << 10;
        for demoted in [true, false] {
            // SAFETY (the whole round): the section, placeholder and views
            // made here.
            unsafe {
                let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
                let kind = if wine { mem::SEC_COMMIT } else { mem::SEC_RESERVE };
                let section = mem::CreateFileMappingW(windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE, std::ptr::null(), mem::PAGE_READWRITE | kind, 0, 4 * K as u32, std::ptr::null());
                assert!(!section.is_null());
                crate::inplace::title_memory_section(section as usize, 4 * K as u64, wine);
                // Above 4 GiB, as a page array is (below is port 1's memory).
                let hole = (0..256u64)
                    .map(|i| mem::VirtualAlloc2(process, (0x7_0000_0000 + i * 0x1000_0000) as *const _, 4 * K, mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER, mem::PAGE_NOACCESS, std::ptr::null_mut(), 0))
                    .find(|hole| !hole.is_null())
                    .expect("a placeholder above 4 GiB");
                let view = mem::MapViewOfFile3(section, process, hole, 0, 4 * K, mem::MEM_REPLACE_PLACEHOLDER, mem::PAGE_READWRITE, std::ptr::null_mut(), 0);
                assert!(!view.Value.is_null(), "{}", std::io::Error::last_os_error());
                assert!(!mem::VirtualAlloc(view.Value, 4 * K, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null());
                let base = view.Value as u64;
                assert!(base >= LOW);
                crate::inplace::title_memory_view(base as usize, 4 * K, section as usize, 0);
                let (start, len) = (base + K as u64 + 0x80, 2 * K as u64);
                let placed = pages_place_in(&device, start, len, |array| crate::tiers::tier_of(Class::PageArrays, array) == 2).unwrap_or_else(|e| panic!("not placed: {e:?}"));
                crate::inplace::counted(true, len);
                let copy = crate::shadow::placed_copy(placed, start, len);
                copy_made(&copy);
                let found = crate::shadow::peek(start + 0x100, 0x100).expect("the map answers for a registered range");
                assert!(std::sync::Arc::ptr_eq(&found, &copy), "the copy in place");
                let (at, entry) = crate::addrmap::find(start, len).expect("named in the map");
                assert_eq!((at, entry.end, entry.class, entry.tier), (start, start + len, Class::PageArrays, 2));
                assert!(crate::shadow::peek(base, 0x40).is_none(), "nothing registered: today's path, which has nothing there");
                if demoted {
                    let array = regions().open.iter().find_map(|r| r.array.as_ref().filter(|a| a.section == section as usize).map(|a| a.array)).expect("its region");
                    demote(&mut regions(), array, "a test of the address map");
                } else {
                    forget(base as usize, K);
                }
                let how = if demoted { "demoted" } else { "retired" };
                assert!(crate::shadow::peek(start + 0x100, 0x100).is_none(), "{how}: today's path");
                assert!(crate::addrmap::find(start, len).is_none(), "{how}: named in the map no more");
                drop((found, copy));
                forget(base as usize, 4 * K);
                assert!(mem::UnmapViewOfFile(view) != 0);
                crate::inplace::views_gone(base as usize, 4 * K);
                let unmapped = (0..500).any(|_| {
                    let n = regions().sweep(
                        |heap| crate::host::references(heap) > 1,
                        |buffer| crate::host::references(buffer) > 1,
                        |view| mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) != 0,
                    );
                    if n == 0 {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    n > 0
                });
                assert!(unmapped, "our view of the retired region is unmapped");
                assert!(regions().retired.is_empty());
                crate::inplace::title_memory_section_gone(section as usize);
                windows_sys::Win32::Foundation::CloseHandle(section);
            }
        }
    }

    /// A stretch of a reserved section, mapped as `xmem` maps physical
    /// pages (views of consecutive pages in turn, committed), is opened
    /// through a view of ours: the card reads the bytes the title's views
    /// show, at the buffer's offset, and its writes show in them; a second
    /// buffer in the stretch is placed in the same region.
    #[test]
    fn warp_a_stretch_of_a_reserved_section_is_used_in_place_through_a_view_of_ours() {
        let _turn = crate::indirect::tests::warp_turn();
        let Some(device) = crate::inplace::tests::warp() else { return };
        if windows::core::Interface::cast::<ID3D12Device13>(&device).is_err() {
            return;
        }
        const K: usize = 64 << 10;
        // SAFETY (the whole test): the section, placeholder and views made
        // here.
        unsafe {
            let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
            let section = mem::CreateFileMappingW(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE,
                std::ptr::null(),
                mem::PAGE_READWRITE | mem::SEC_RESERVE,
                0,
                8 * K as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let hole = mem::VirtualAlloc2(process, std::ptr::null(), 8 * K, mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER, mem::PAGE_NOACCESS, std::ptr::null_mut(), 0)
                .cast::<u8>();
            assert!(!hole.is_null());
            // Two views, pages 0..3 and 3..8 of the section, in turn.
            mem::VirtualFree(hole.cast(), 3 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER);
            let mut views = Vec::new();
            for (page, n) in [(0usize, 3usize), (3, 5)] {
                let view = mem::MapViewOfFile3(section, process, hole.add(page * K).cast(), (page * K) as u64, n * K, mem::MEM_REPLACE_PLACEHOLDER, mem::PAGE_READWRITE, std::ptr::null_mut(), 0);
                assert!(!view.Value.is_null(), "{}", std::io::Error::last_os_error());
                assert!(!mem::VirtualAlloc(view.Value, n * K, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null());
                crate::inplace::title_memory_view(view.Value as usize, n * K, section as usize, (page * K) as u64);
                views.push(view);
            }
            let base = hole as u64;
            let (start, len) = (base + K as u64 + 0x40, 5 * K as u64);
            let placed = place_in(&device, start, len).unwrap_or_else(|e| panic!("not placed: {e:?}"));
            assert_eq!(placed.bias, 0x40);
            let mut rig = crate::inplace::Rig::new(&device).unwrap();
            for (i, b) in std::slice::from_raw_parts_mut(start as *mut u8, len as usize).iter_mut().enumerate() {
                *b = (i * 7 + 3) as u8;
            }
            let got = rig.fetch(&placed.buffer, placed.bias, len as usize).unwrap();
            assert!(got == std::slice::from_raw_parts(start as *const u8, len as usize), "the card reads the title's bytes, across both views");
            rig.store(&placed.buffer, placed.bias + 3 * K as u64, &[0x5a; 256]).unwrap();
            assert!(std::slice::from_raw_parts((start + 3 * K as u64) as *const u8, 256).iter().all(|&b| b == 0x5a), "the card's write shows in the title's view");
            // Another buffer in the same stretch: the same region.
            let before = regions().open.len();
            let second = place_in(&device, base + 6 * K as u64, 100).unwrap_or_else(|e| panic!("not placed: {e:?}"));
            assert_eq!(regions().open.len(), before, "one region for the stretch");
            assert_eq!(second.bias, 0);
            // The title's views may change under the heap.
            drop((placed, second));
            forget(base as usize, 8 * K);
            for view in views {
                assert!(mem::UnmapViewOfFile2(process, view, mem::MEM_PRESERVE_PLACEHOLDER) != 0, "the title's own view can be unmapped");
            }
            crate::inplace::views_gone(base as usize, 8 * K);
            mem::VirtualFree(hole.cast(), 0, mem::MEM_RELEASE);
            mem::VirtualFree(hole.add(3 * K).cast(), 0, mem::MEM_RELEASE);
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }
}
