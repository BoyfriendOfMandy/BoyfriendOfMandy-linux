//! `VICTORY_PLACE_PROBE=1` (off without it): once, a few presents into a run, whether card memory the processor maps
//! (a buffer in the resizable BAR, [`Host::mapped_card_buffer`]) can be moved to an address Wine gave the process and
//! still be card memory there: the one question that blocks placing the title's card-read memory in card memory at
//! its own addresses (tracker row 64; `notes/PLACE-PLAN.md`, section 3).
//!
//! A collaborator's standalone probe answered it natively (no Wine, no vkd3d-proton): the kernel moves the NVIDIA
//! driver's mapping with `mremap`, and the card and the processor stay coherent through it, up to 4 GiB. Here it is
//! asked where the title would be: inside the game's own process, with the device vkd3d-proton made, Wine's books of
//! the address, and the move made through the host's C library (`set_mover`, which the Wine side registers).
//!
//! For each size, in order, each step said in the log with PASS or FAIL:
//! 1. a buffer in card memory the processor maps, and memory Wine commits for us (an address the title could be
//!    given); the driver's mapping moved onto it;
//! 2. the processor writes through the moved address, the card copies the buffer out: the card sees those bytes;
//! 3. the card writes the buffer's first part, the processor reads it through the moved address (sampled: reading
//!    card memory from the processor is uncached and slow);
//! 4. Wine's own calls on the address: what `VirtualQuery` says, and a protection made read-only and back (the title
//!    makes such calls on its memory), the card still seeing what is written after;
//! 5. the mapping moved back to the driver's address, the committed range given pages again, the card still seeing
//!    what is written through the driver's mapping; everything let go.
//!
//! The mapping is always moved back before the buffer goes: vkd3d-proton and the driver unmap their own address.
//! Nothing of the title's is touched. It runs on a thread of its own, so no present waits for it.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::host::Host;

/// The host's `mremap` to a fixed address: `(from, len, to)`, where the pages went or `errno`.
pub type Relocate = fn(usize, usize, usize) -> Result<usize, i32>;
/// Private zeroed pages at a fixed address: `(at, len)`.
pub type Fill = fn(usize, usize) -> Result<usize, i32>;

static MOVER: OnceLock<(Relocate, Fill)> = OnceLock::new();

/// The Wine side's way to move a mapping and to give a range pages again (`victory-hle`'s `wine_map`, through the
/// host's C library). Without it the probe says it cannot run.
pub fn set_mover(relocate: Relocate, fill: Fill) {
    let _ = MOVER.set((relocate, fill));
}

/// `VICTORY_PLACE_PROBE=1` asks for the probe; anything else leaves it off.
fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACE_PROBE").is_some_and(|v| v == "1"))
}

/// Presents counted before the probe starts (the device and its first lists are made by then).
const AFTER_PRESENTS: u64 = 60;
static PRESENTS: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

/// The title presented: the probe starts once, [`AFTER_PRESENTS`] in, on a thread of its own.
pub(crate) fn presented() {
    if !asked() || STARTED.load(Relaxed) || PRESENTS.fetch_add(1, Relaxed) + 1 < AFTER_PRESENTS {
        return;
    }
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("victory-place-probe".into()).spawn(run);
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "place probe: no thread for it");
    }
}

/// The sizes asked for, MiB: a small one, and one the size of a large title heap.
const SIZES_MIB: [usize; 2] = [64, 1024];
/// The part the card writes and the processor reads back (step 3) and the part steps 4 and 5 write.
const PART: usize = 64 << 20;

fn run() {
    let Some(&(relocate, fill)) = MOVER.get() else {
        tracing::warn!(
            "place probe: cannot run, there is no way to move a mapping here (it needs Wine and VICTORY_WINE_MAP=1, \
             which play.sh sets on Linux)"
        );
        return;
    };
    let Some(host) = crate::host::host() else {
        tracing::warn!("place probe: cannot run, no device");
        return;
    };
    if !host.mapped_card_memory() {
        tracing::warn!("place probe: cannot run, the device offers no card memory the processor maps (resizable BAR)");
        return;
    }
    let mut copier = match Copier::new(&host.device) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "place probe: cannot run, no copy queue");
            return;
        }
    };
    let mut all = true;
    for mib in SIZES_MIB {
        all &= one(host, &mut copier, mib << 20, relocate, fill);
    }
    tracing::info!(
        "place probe: RESULT: {}",
        if all {
            "card memory moved to an address Wine gave the process works here (every step of every size passed)"
        } else {
            "card memory moved to an address Wine gave the process does NOT work here (see the FAIL lines above)"
        }
    );
}

fn verdict(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}

/// The patterns written and read, a 32-bit word at a time.
fn pattern(seed: u32, i: usize) -> u32 {
    (i as u32).wrapping_mul(2_654_435_761) ^ seed
}

/// One size through every step; whether all passed.
fn one(host: &Host, copier: &mut Copier, size: usize, relocate: Relocate, fill: Fill) -> bool {
    let mib = size >> 20;
    let Some((card, driver)) = host.mapped_card_buffer(size as u64, true) else {
        tracing::warn!(mib, "place probe: FAIL: no buffer in card memory the processor maps of this size");
        return false;
    };
    let driver = driver as usize;
    let Some(back) = host.read_back_buffer(size as u64) else {
        tracing::warn!(mib, "place probe: FAIL: no read-back buffer of this size");
        return false;
    };
    // An address the title could be given: memory Wine commits, readable and writable.
    let target = {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: a plain allocation, let go below.
        unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as usize }
    };
    if target == 0 {
        tracing::warn!(mib, "place probe: FAIL: Wine committed no memory of this size");
        return false;
    }
    tracing::info!(
        mib,
        driver = format_args!("{driver:#x}"),
        target = format_args!("{target:#x}"),
        "place probe: the driver mapped the card buffer; Wine gave the target"
    );
    let release = || {
        use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
        // SAFETY: our allocation, which has pages again (or never lost them).
        unsafe { VirtualFree(target as *mut _, 0, MEM_RELEASE) };
    };

    // 1. The move.
    let moved = relocate(driver, size, target);
    tracing::info!(mib, "place probe: 1. the driver's mapping moved onto the target: {}{}", verdict(moved == Ok(target)), match moved {
        Err(errno) => format!(" (the kernel refused, errno {errno})"),
        Ok(at) if at != target => format!(" (it went to {at:#x})"),
        Ok(_) => String::new(),
    });
    if moved != Ok(target) {
        release();
        return false;
    }

    // 2. The processor writes through the moved address; the card copies the buffer out.
    write_words(target, size, 0xa5a5_a5a5);
    let two = copier.copy(&back, &card, size as u64).is_ok() && read_back_is(&back, size, 0xa5a5_a5a5);
    tracing::info!(mib, "place probe: 2. the card sees what the processor wrote through the moved address: {}", verdict(two));

    // 3. The card writes the first part; the processor reads it through the moved address.
    let part = size.min(PART);
    let three = match host.upload_buffer_own(part as u64) {
        Some((up, at)) => {
            write_words(at as usize, part, 0x5eed_c0de);
            copier.copy(&card, &up, part as u64).is_ok() && sampled_is(target, part, 0x5eed_c0de)
        }
        None => false,
    };
    tracing::info!(mib, "place probe: 3. the processor reads what the card wrote, through the moved address: {}", verdict(three));

    // 4. Wine's own calls on the address.
    let four = wine_calls(target, size, mib) && {
        write_words(target, part, 0x0bad_f00d);
        copier.copy(&back, &card, part as u64).is_ok() && read_back_is(&back, part, 0x0bad_f00d)
    };
    tracing::info!(mib, "place probe: 4. Wine's calls on the address, and the card sees what is written after: {}", verdict(four));

    // 5. Back where the driver put it, the target given pages again, the card still reading the driver's mapping.
    let returned = relocate(target, size, driver);
    let refilled = returned == Ok(driver) && fill(target, size) == Ok(target);
    let five = refilled && {
        write_words(driver, part, 0x1234_5678);
        copier.copy(&back, &card, part as u64).is_ok() && read_back_is(&back, part, 0x1234_5678)
    };
    tracing::info!(mib, "place probe: 5. moved back to the driver's address, and the card still sees what is written there: {}{}", verdict(five), match returned {
        Err(errno) => format!(" (the move back was refused, errno {errno}: the buffer is kept, never let go)"),
        _ => String::new(),
    });
    if returned != Ok(driver) {
        // The driver's address is a hole: letting the buffer go would unmap nothing and leave the card memory mapped at
        // the target. Keep both for the rest of the run.
        std::mem::forget(card);
        return false;
    }
    release();
    drop(card);
    two && three && four && five
}

/// What `VirtualQuery` says of the target, and a protection made read-only and back.
fn wine_calls(target: usize, size: usize, mib: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE, VirtualProtect, VirtualQuery,
    };
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own allocation into a structure of its size.
    let got = unsafe { VirtualQuery(target as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    let query = got != 0 && info.State == MEM_COMMIT && info.Protect == PAGE_READWRITE && info.RegionSize >= size;
    let mut old = 0;
    // SAFETY: our own allocation; nothing writes it while it is read-only.
    let protect = unsafe {
        VirtualProtect(target as *const _, size, PAGE_READONLY, &mut old) != 0
            && VirtualProtect(target as *const _, size, PAGE_READWRITE, &mut old) != 0
    };
    tracing::info!(
        mib,
        state = info.State,
        protect = info.Protect,
        region_mib = info.RegionSize >> 20,
        "place probe: 4. VirtualQuery says committed and read-write: {}; made read-only and back: {}",
        verdict(query),
        verdict(protect)
    );
    query && protect
}

/// Writes the pattern of `seed` over `[at, at + len)`, a word at a time.
fn write_words(at: usize, len: usize, seed: u32) {
    for i in 0..len / 4 {
        // SAFETY: the callers' ranges are mapped and writable for `len` bytes.
        unsafe { (at as *mut u32).add(i).write_volatile(pattern(seed, i)) };
    }
}

/// Whether the read-back buffer's first `len` bytes hold the pattern of `seed`.
fn read_back_is(back: &ID3D12Resource, len: usize, seed: u32) -> bool {
    let mut data = std::ptr::null_mut();
    // SAFETY: a read-back buffer of at least `len` bytes, mapped for reading and unmapped after.
    unsafe {
        if back.Map(0, None, Some(&mut data)).is_err() || data.is_null() {
            return false;
        }
        let words = std::slice::from_raw_parts(data as *const u32, len / 4);
        let first = words.iter().enumerate().position(|(i, &w)| w != pattern(seed, i));
        back.Unmap(0, None);
        if let Some(i) = first {
            tracing::info!(word = i, "place probe: the first word that differs");
        }
        first.is_none()
    }
}

/// Whether every 1,021st word of `[at, at + len)` holds the pattern of `seed` (card memory read by the processor).
fn sampled_is(at: usize, len: usize, seed: u32) -> bool {
    (0..len / 4).step_by(1021).all(|i| {
        // SAFETY: mapped and readable for `len` bytes.
        let w = unsafe { (at as *const u32).add(i).read_volatile() };
        w == pattern(seed, i)
    })
}

/// A copy queue of the probe's own, one list at a time, waited for.
struct Copier {
    queue: ID3D12CommandQueue,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence: ID3D12Fence,
    /// Set when the fence reaches the value waited for; one, for the run.
    event: windows::Win32::Foundation::HANDLE,
    value: u64,
}

impl Copier {
    fn new(device: &ID3D12Device) -> windows::core::Result<Copier> {
        // SAFETY: plain creation of a queue, an allocator, a closed list and a fence.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
            list.Close()?;
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let event = windows::Win32::System::Threading::CreateEventW(None, false, false, None)?;
            Ok(Copier { queue, allocator, list, fence, event, value: 0 })
        }
    }

    /// The first `len` bytes of `from` copied into `to` on the card, waited for (10 s at most).
    fn copy(&mut self, to: &ID3D12Resource, from: &ID3D12Resource, len: u64) -> windows::core::Result<()> {
        use windows::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: the list is closed and its last work done (waited for below), so both may be reset; the buffers
        // live for the call and hold at least `len` bytes.
        unsafe {
            self.allocator.Reset()?;
            self.list.Reset(&self.allocator, None)?;
            self.list.CopyBufferRegion(to, 0, from, 0, len);
            self.list.Close()?;
            self.queue.ExecuteCommandLists(&[Some(self.list.cast::<ID3D12CommandList>()?)]);
            self.value += 1;
            self.queue.Signal(&self.fence, self.value)?;
            if self.fence.GetCompletedValue() < self.value {
                self.fence.SetEventOnCompletion(self.value, self.event)?;
                WaitForSingleObject(self.event, 10_000);
            }
            if self.fence.GetCompletedValue() < self.value {
                return Err(windows::core::Error::empty());
            }
        }
        Ok(())
    }
}
