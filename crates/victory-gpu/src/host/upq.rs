//! Opt-in buffer uploads: COPY queue -> private VRAM -> DIRECT queue at
//! the original position. Only DIRECT writes the title's card buffers.
//! Buffers promote from COMMON and decay after ExecuteCommandLists; the
//! copy fence orders the handoff. Slots return only after the drawing fence.
//!
//! **Copy sends** (`VICTORY_COPY_SEND`, part A2 of the build plan of
//! 2026-12-06; it needs this queue, `VICTORY_UPLOAD_QUEUE`): the sends of
//! bytes a title event made final (the fed graphics heap's,
//! `crate::heapfeed`; a buffer object's or a taken buffer's final ranges,
//! `crate::finals`) go on the copy queue straight into the card buffer,
//! but only where no list still to run reads or writes that range as it
//! was ([`Air`]; as larp's `queues.rs` has it): the copy queue runs beside
//! the direct queue, so a copy into bytes a flight in the air reads would
//! change what that flight reads. The rest keep the staging and its
//! handover on the direct queue at the submission's place, and so do runs
//! of a few words, which go as pairs stored by a dispatch (a copy queue
//! runs no shader), and every copy whose card side is compared after its
//! submissions (a fetch of its pieces is ordered among the sends on the
//! direct queue). The sends stay one numbered send of the submission's
//! (`super::send`, `QUEUE_ORDER`). The pieces' bytes (`crate::pieces`) are
//! written into memory the card maps when they are made: no send.
//!
//! What a flight reads is what its lists' binds asked for of the copy (the
//! refreshes, the fed heap's constants bound in place) and what they
//! declared written; a shader that reads through a view it picks from the
//! heap by an index it computes is not seen (A: the title's statements say
//! those bytes are final, and the title writes no bytes the card still
//! reads, as on the console).
use super::*;
use std::sync::atomic::AtomicU64;

/// The switch is a size gate, in MiB. Unset or `0` keeps every upload on the
/// original path; `1` sends every non-empty upload through the copy queue (the
/// behaviour of the first version); `N` above one only sends uploads of at least
/// `N` MiB, so small handoffs keep their original position and the queue is only
/// used where there is enough work to hide.
fn threshold() -> Option<u64> {
    static THRESHOLD: OnceLock<Option<u64>> = OnceLock::new();
    // (`crate::switch::level`: its own value, else `1` under `VICTORY_ARCH=new`.)
    *THRESHOLD.get_or_init(|| threshold_from(crate::switch::level("VICTORY_UPLOAD_QUEUE").as_deref()))
}

/// [`threshold`] for a value of the switch.
fn threshold_from(asked: Option<&str>) -> Option<u64> {
    match asked?.trim().parse::<u64>().ok()? {
        0 => None,
        1 => Some(0),
        // A MiB count too large to represent is a mistake in the setting, not a threshold: it
        // takes the same path as an unreadable one rather than wrapping into a small gate.
        mebibytes => mebibytes.checked_mul(1 << 20),
    }
}

pub(super) fn on() -> bool {
    threshold().is_some()
}

/// Whether an upload of `total` bytes belongs on the copy queue at this gate.
pub(super) fn wants(total: u64) -> bool {
    gate(threshold(), total)
}

fn gate(threshold: Option<u64>, total: u64) -> bool {
    match threshold {
        Some(threshold) => total != 0 && total <= 512 << 20 && total >= threshold,
        None => false,
    }
}

pub(super) struct Slot {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    bounce: Option<(ID3D12Resource, u64)>,
    /// Whether the bounce holds this send's staging (a send of copies
    /// straight in only stages nothing).
    staged: bool,
}

impl Slot {
    pub(super) fn bounce(&self) -> Option<&ID3D12Resource> {
        self.bounce.as_ref().filter(|_| self.staged).map(|b| &b.0)
    }
}

/// A send straight into a copy's card buffer on the copy queue (part A2):
/// the buffer, where in it, where in the submission's memory, bytes.
pub(super) struct Straight {
    pub(super) to: ID3D12Resource,
    pub(super) at: u64,
    pub(super) from: u64,
    pub(super) len: u64,
}

struct Queue {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    sent: u64,
    free: Vec<Slot>,
}

// SAFETY: free-threaded D3D12 objects; each slot has one owning submission.
unsafe impl Send for Slot {}
// SAFETY: queue access and the free slots are serialized by QUEUE.
unsafe impl Send for Queue {}
static QUEUE: Mutex<Option<Option<Queue>>> = Mutex::new(None);
/// Since the last line: staged uploads, their bytes, fallbacks; sends
/// straight in (part A2), their bytes, and runs that could have gone so but
/// were kept staged for a flight in the air.
static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

fn make_queue(device: &ID3D12Device) -> Option<Queue> {
    // SAFETY: plain object creation.
    let made = unsafe {
        (|| -> windows::core::Result<Queue> {
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_COPY,
                ..Default::default()
            })?;
            let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            Ok(Queue {
                queue,
                fence,
                sent: 0,
                free: Vec::new(),
            })
        })()
    };
    match made {
        Ok(q) => {
            tracing::info!("VICTORY_UPLOAD_QUEUE=1: independent buffer copy queue ready");
            Some(q)
        }
        Err(e) => {
            tracing::warn!(error = %e, "upload copy queue unavailable; using original uploads");
            None
        }
    }
}

/// None means nothing was submitted; the caller must record its original uploads.
/// `straight`: copies out of the source straight into card buffers, in the
/// same list (part A2); `total` may then be 0, and nothing is staged.
/// # Safety
/// The source's first `total` bytes, and those `straight` reads, are initialized and immutable until drawing
/// finishes. The caller holds drawing submission order and retains the returned slot too, and the destinations of
/// `straight` until drawing finishes.
pub(super) unsafe fn send(
    host: &Host,
    drawing: &ID3D12CommandQueue,
    source: &ID3D12Resource,
    total: u64,
    straight: &[Straight],
) -> Option<Slot> {
    if (total == 0 && straight.is_empty()) || total > 512 << 20 {
        return None;
    }
    let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let q = guard.get_or_insert_with(|| make_queue(&host.device)).as_mut()?;
    // SAFETY: free slots have completed their drawing fence; caller retains sources.
    let made = unsafe {
        (|| -> windows::core::Result<Slot> {
            let mut slot = match q.free.pop() {
                Some(slot) => slot,
                None => {
                    let allocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
                    let list: ID3D12GraphicsCommandList =
                        host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
                    list.Close()?;
                    Slot {
                        allocator,
                        list,
                        bounce: None,
                        staged: false,
                    }
                }
            };
            slot.staged = total > 0;
            if slot.staged && slot.bounce.as_ref().is_none_or(|b| b.1 < total) {
                slot.bounce = None;
                let size = total.next_power_of_two().max(4 << 20);
                let buffer = host.uav_buffer(size).ok_or_else(windows::core::Error::empty)?;
                slot.bounce = Some((buffer, size));
            }
            slot.allocator.Reset()?;
            slot.list.Reset(&slot.allocator, None)?;
            for s in straight {
                slot.list.CopyBufferRegion(&s.to, s.at, source, s.from, s.len);
            }
            if let Some(bounce) = slot.bounce() {
                slot.list.CopyBufferRegion(bounce, 0, source, 0, total);
            }
            slot.list.Close()?;
            let list = slot.list.cast()?;
            // With `VICTORY_CARD_SPANS=lists`, between stamps read by the copy
            // queue's fence, and what the send moves counted.
            #[cfg(feature = "diagnostics")]
            let lists = {
                if super::spans::lists() {
                    let bytes = straight.iter().map(|s| s.len).sum::<u64>() + total;
                    super::spans::moved(super::spans::Line::Uploads, straight.len() as u64 + u64::from(total > 0), bytes);
                }
                host.spanned(super::spans::Line::Uploads, &q.queue, &q.fence, q.sent + 1, list)
            };
            #[cfg(not(feature = "diagnostics"))]
            let lists = [Some(list)];
            q.queue.ExecuteCommandLists(&lists);
            q.sent += 1;
            // After Execute, failure must never return a live slot to the pool.
            if let Err(e) = q.queue.Signal(&q.fence, q.sent) {
                fail(format_args!("upload copy queue signal failed ({e})"));
            }
            if let Err(e) = drawing.Wait(&q.fence, q.sent) {
                tracing::warn!(error = %e, "upload queue GPU wait failed; waiting on CPU");
                if let Err(e) = q.fence.SetEventOnCompletion(q.sent, HANDLE::default()) {
                    fail(format_args!("upload copy queue CPU wait failed ({e})"));
                }
            }
            // With the host's compute queue (build plan part D5) its later
            // lists may read what the copy brings too: it waits as well.
            if let Some(compute) = host.compute()
                && let Err(e) = compute.queue.Wait(&q.fence, q.sent)
            {
                tracing::warn!(error = %e, "upload queue GPU wait of the compute queue failed; waiting on CPU");
                if let Err(e) = q.fence.SetEventOnCompletion(q.sent, HANDLE::default()) {
                    fail(format_args!("upload copy queue CPU wait failed ({e})"));
                }
            }
            if total > 0 {
                STATS[0].fetch_add(1, Ordering::Relaxed);
                STATS[1].fetch_add(total, Ordering::Relaxed);
            }
            STATS[3].fetch_add(straight.len() as u64, Ordering::Relaxed);
            STATS[4].fetch_add(straight.iter().map(|s| s.len).sum::<u64>(), Ordering::Relaxed);
            Ok(slot)
        })()
    };
    match made {
        Ok(slot) => Some(slot),
        Err(e) => {
            tracing::warn!(error = %e, "upload queue preparation failed; using original uploads");
            None
        }
    }
}

/// Called only after the plan's DIRECT fence, which follows the COPY fence.
pub(super) fn give_back(slot: Slot) {
    let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(Some(q)) = guard.as_mut() {
        q.free.push(slot);
        while q.free.iter().map(|s| s.bounce.as_ref().map_or(0, |b| b.1)).sum::<u64>() > 256 << 20 {
            q.free.pop();
        }
    }
}

pub(super) fn fallback() {
    STATS[2].fetch_add(1, Ordering::Relaxed);
}

/// `runs` that could have gone straight in were kept staged for a flight in
/// the air (part A2).
pub(super) fn kept_for_air(runs: u64) {
    STATS[5].fetch_add(runs, Ordering::Relaxed);
}

pub(super) fn line(frames: f64) {
    if copy_sends_tracked() {
        let [straight, bytes, kept] = [3, 4, 5].map(|i| STATS[i].swap(0, Ordering::Relaxed) as f64 / frames);
        tracing::info!(
            "copy sends (VICTORY_COPY_SEND{}): {straight:.1} copies/frame straight into card buffers on the copy \
             queue, {:.2} MB/frame; {kept:.1} runs/frame kept staged for a flight in the air",
            if copy_send() { "" } else { ", off now" },
            bytes / 1048576.0
        );
    }
    if let Some(threshold) = threshold() {
        let [sent, bytes, fallback] = [0, 1, 2].map(|i| STATS[i].swap(0, Ordering::Relaxed) as f64 / frames);
        if threshold == 0 {
            tracing::info!(
                "VICTORY_UPLOAD_QUEUE: {sent:.1} uploads/frame, {:.1} MB/frame, {fallback:.1} fallbacks/frame",
                bytes / 1048576.0
            );
        } else {
            tracing::info!(
                "VICTORY_UPLOAD_QUEUE at {} MiB: {sent:.1} uploads/frame, {:.1} MB/frame, {fallback:.1} fallbacks/frame",
                threshold >> 20,
                bytes / 1048576.0
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Copy sends (part A2): the switch and the rule.

/// Whether sends of bytes a title event made final go straight into the
/// card buffer where the rule lets them (`VICTORY_COPY_SEND`; see the file):
/// as [`crate::switch::part`] says, with `VICTORY_AB` turning it, and only
/// with its prerequisite ([`copy_sends_tracked`]).
pub(super) fn copy_send() -> bool {
    copy_sends_tracked() && crate::larp_part!("VICTORY_COPY_SEND")
}

/// Whether what submissions touch is noted for the rule ([`Air`];
/// `crate::heapfeed` notes what lists touch of the fed copy): the switch
/// may be on in this run (on, or named by `VICTORY_AB`) and the upload
/// queue it needs is (`crate::switch::prerequisites`, which says once if
/// not). Read once.
pub(crate) fn copy_sends_tracked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        #[cfg(feature = "diagnostics")]
        let turned = crate::ab::bit("VICTORY_COPY_SEND").is_some();
        #[cfg(not(feature = "diagnostics"))]
        let turned = false;
        (turned || crate::switch::part("VICTORY_COPY_SEND")) && crate::switch::prerequisites("VICTORY_COPY_SEND")
    })
}

/// What one submission touches of the copies a send may go straight into:
/// what its lists read or write, and what its own sends write at its place
/// on the direct queue; as (the copy's address, title from, title to),
/// sorted and joined per copy.
#[derive(Default, Debug)]
pub(super) struct Touches(Vec<(usize, usize, usize)>);

impl Touches {
    pub(super) fn new(mut touches: Vec<(usize, usize, usize)>) -> Touches {
        touches.retain(|t| t.1 < t.2);
        touches.sort_unstable();
        let mut out: Vec<(usize, usize, usize)> = Vec::with_capacity(touches.len());
        for (copy, from, to) in touches {
            match out.last_mut() {
                Some(last) if last.0 == copy && from <= last.2 => last.2 = last.2.max(to),
                _ => out.push((copy, from, to)),
            }
        }
        Touches(out)
    }

    /// Whether `[from, to)` of `copy` shares a byte with them.
    fn meets(&self, copy: usize, from: usize, to: usize) -> bool {
        // (Sorted by copy, then apart and in order within one: the ends rise
        // with the starts.)
        let i = self.0.partition_point(|&(c, _, end)| (c, end) <= (copy, from));
        self.0.get(i).is_some_and(|&(c, start, _)| c == copy && start < to)
    }
}

/// The submissions in the air (sent, not landed: `crate::host`'s
/// `FINISHED` is behind them), each with what it touches.
#[derive(Default)]
pub(super) struct Air(std::collections::VecDeque<(u64, Touches)>);

impl Air {
    /// Every submission up to `finished` has landed: it leaves the air.
    pub(super) fn landed(&mut self, finished: u64) {
        while self.0.front().is_some_and(|(n, _)| *n <= finished) {
            self.0.pop_front();
        }
    }

    /// Submission `number` goes to the card touching `touches`.
    pub(super) fn flew(&mut self, number: u64, touches: Touches) {
        if !touches.0.is_empty() {
            self.0.push_back((number, touches));
        }
    }

    /// The rule: whether no submission in the air touches `[from, to)` of
    /// `copy`, so a send into it may go straight in.
    pub(super) fn clear(&self, copy: usize, from: usize, to: usize) -> bool {
        !self.0.iter().any(|(_, t)| t.meets(copy, from, to))
    }
}

static AIR: Mutex<Air> = Mutex::new(Air(std::collections::VecDeque::new()));

/// The submissions in the air, those up to `finished` gone. Taken under the
/// submission lock (`Host::card_before`), so uncontended.
pub(super) fn air(finished: u64) -> std::sync::MutexGuard<'static, Air> {
    let mut air = AIR.lock().unwrap_or_else(|e| e.into_inner());
    air.landed(finished);
    air
}

/// Whether one run of a send goes straight in: with the switch on (`on`),
/// bytes a title event made final (`title_final`), of a copy whose card side
/// is not compared after its submissions (`compared`), where no submission
/// in the air touches them (`clear`, [`Air::clear`]). Without the switch,
/// never: the staging, as before.
pub(super) fn straight(on: bool, title_final: bool, compared: bool, clear: bool) -> bool {
    on && title_final && !compared && clear
}

/// For the tests: returns once the copy queue has run everything sent to it.
#[cfg(test)]
fn copies_done() {
    let guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(Some(q)) = guard.as_ref() {
        // SAFETY: our fence; a null event waits here.
        unsafe { q.fence.SetEventOnCompletion(q.sent, HANDLE::default()) }.unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reader goes through `crate::switch::level` (build plan stage 0): unset it is off as before, under
    /// `VICTORY_ARCH=new` every upload goes through the copy queue, and the switch's own value wins.
    #[test]
    fn the_switch_is_read_as_the_build_plan_reads_it() {
        use victory_core::arch::{Arch, level_from};
        use std::ffi::OsStr;
        let read = |v: Option<&str>, arch| threshold_from(level_from(v.map(OsStr::new), arch, "VICTORY_UPLOAD_QUEUE").as_deref());
        assert_eq!(read(None, Arch::Old), None, "today: off");
        assert_eq!(read(None, Arch::New), Some(0), "new: every upload");
        assert_eq!(read(Some("0"), Arch::New), None, "its own 0 wins");
        assert_eq!(read(Some("4"), Arch::Old), Some(4 << 20));
        assert_eq!(read(Some("junk"), Arch::New), None);
    }

    #[test]
    fn the_gate_sends_only_what_clears_it() {
        // Unset and 0 keep every upload on the original path.
        assert!(!gate(None, 4096));
        // 1 means every non-empty upload, which is what the first version did.
        assert!(!gate(Some(0), 0));
        assert!(gate(Some(0), 1));
        assert!(gate(Some(0), 4096));
        // A size gate sends only the large handoffs, and still refuses absurd ones.
        assert!(!gate(Some(4 << 20), 4096));
        assert!(gate(Some(4 << 20), 4 << 20));
        assert!(gate(Some(4 << 20), 8 << 20));
        assert!(!gate(Some(4 << 20), (512 << 20) + 1));
    }

    #[test]
    fn a_threshold_too_large_to_hold_is_not_a_threshold() {
        // What `threshold` does with its MiB count, without reading the environment (which a test
        // cannot change once the switch has been read).
        let from_mib = |mib: u64| match mib {
            0 => None,
            1 => Some(0),
            mib => mib.checked_mul(1 << 20),
        };
        assert_eq!(from_mib(0), None);
        assert_eq!(from_mib(1), Some(0));
        assert_eq!(from_mib(4), Some(4 << 20));
        // A count that would wrap must not turn into a small gate.
        assert_eq!(from_mib(u64::MAX), None);
        assert_eq!(from_mib(u64::MAX / (1 << 20) + 1), None);
    }

    #[test]
    fn uploads_preserve_bytes_and_reuse_only_after_drawing() {
        let host = host().expect("D3D12 device required for upload queue test");
        // SAFETY: test-owned buffers; all commands finish before resources are reused.
        unsafe {
            let (source, data) = host.upload_buffer(1024).unwrap();
            let (readback, result) = host.shared_buffer(1024).unwrap();
            let card = host.uav_buffer(1024).unwrap();
            let (allocator, list) = host.make_prelude().unwrap();
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            assert!(send(host, &host.queue, &source, 0, &[]).is_none());
            assert!(send(host, &host.queue, &source, (512 << 20) + 1, &[]).is_none());
            for round in 1..=3u64 {
                let expected: Vec<u8> = (0..1024).map(|i| (i as u8).wrapping_mul(37).wrapping_add(round as u8)).collect();
                std::ptr::copy_nonoverlapping(expected.as_ptr(), data, 1024);
                allocator.Reset().unwrap();
                list.Reset(&allocator, None).unwrap();
                // Unaligned sizes/offsets, separated ranges, and a repeated source span.
                let slot = send(host, &host.queue, &source, 1024, &[]).expect("copy queue must upload");
                let bounce = slot.bounce().unwrap();
                for (dst, src, len) in [(0, 3, 13), (300, 311, 257), (600, 3, 13)] {
                    list.CopyBufferRegion(&card, dst, bounce, src, len);
                }
                list.ResourceBarrier(&[transition(&card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&readback, 0, &card, 0, 1024);
                list.Close().unwrap();
                host.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                host.queue.Signal(&fence, round).unwrap();
                fence.SetEventOnCompletion(round, HANDLE::default()).unwrap();
                let bytes = std::slice::from_raw_parts(result, 1024);
                assert_eq!(&bytes[..13], &expected[3..16]);
                assert_eq!(&bytes[300..557], &expected[311..568]);
                assert_eq!(&bytes[600..613], &expected[3..16]);
                give_back(slot);
            }
        }
    }

    /// Part A2's decision: off, every send keeps the staging (today's path),
    /// whatever else holds; on, only bytes a title event made final, of a
    /// copy not compared, clear of the air.
    #[test]
    fn without_the_switch_every_send_keeps_the_staging() {
        for title_final in [false, true] {
            for compared in [false, true] {
                for clear in [false, true] {
                    assert!(!straight(false, title_final, compared, clear), "off: {title_final} {compared} {clear}");
                    assert_eq!(straight(true, title_final, compared, clear), title_final && !compared && clear);
                }
            }
        }
    }

    /// The in-flight reader rule: a range a submission in the air touches
    /// keeps the staging; none, or once that submission has landed, goes
    /// straight in.
    #[test]
    fn a_range_a_flight_in_the_air_reads_keeps_the_staging() {
        const FED: usize = 0x1000;
        const OTHER: usize = 0x2000;
        let mut air = Air::default();
        assert!(air.clear(FED, 0x10_0000, 0x10_1000), "nothing in the air");
        // Submission 5 reads two ranges of the fed copy and one of another.
        air.flew(
            5,
            Touches::new(vec![
                (FED, 0x10_0000, 0x10_1000),
                (FED, 0x10_0800, 0x10_2000),
                (OTHER, 0x40, 0x80),
                (FED, 0x30_0000, 0x30_0010),
            ]),
        );
        // Submission 6 touches nothing: it is not kept.
        air.flew(6, Touches::default());
        assert!(!air.clear(FED, 0x10_1fff, 0x10_3000), "the joined range's end");
        assert!(!air.clear(FED, 0x0f_ffff, 0x10_0001), "its start");
        assert!(air.clear(FED, 0x10_2000, 0x30_0000), "between");
        assert!(!air.clear(FED, 0x30_000f, 0x30_0100));
        assert!(air.clear(FED, 0x30_0010, 0x40_0000), "past the last");
        assert!(air.clear(FED, 0x0, 0x10_0000), "up to the first");
        assert!(!air.clear(OTHER, 0x7f, 0x100));
        assert!(air.clear(OTHER, 0x80, 0x100));
        assert!(air.clear(0x3000, 0x10_0000, 0x10_1000), "another copy, the same addresses");
        // Submission 7 reads the fed copy elsewhere.
        air.flew(7, Touches::new(vec![(FED, 0x50_0000, 0x50_1000)]));
        assert!(!air.clear(FED, 0x50_0000, 0x50_0001));
        // Up to 5 landed: its ranges go straight in; 7's still not.
        air.landed(5);
        assert!(air.clear(FED, 0x10_0000, 0x10_1000));
        assert!(!air.clear(FED, 0x50_0000, 0x50_0001));
        air.landed(7);
        assert!(air.clear(FED, 0x50_0000, 0x50_0001));
    }

    /// Part A2's negative control on the card: with a flight in the air
    /// that reads a card buffer, a send forced straight into it on the copy
    /// queue changes what the flight reads; the staging the rule picks (the
    /// handover at the submission's place on the direct queue) does not.
    #[test]
    fn a_straight_send_under_a_reading_flight_changes_what_it_reads_and_the_staging_does_not() {
        const N: u64 = 4096;
        let host = host().expect("D3D12 device required for the copy sends' test");
        let old: Vec<u8> = (0..N).map(|i| (i as u8).wrapping_mul(7)).collect();
        let new: Vec<u8> = (0..N).map(|i| (i as u8).wrapping_mul(13).wrapping_add(1)).collect();
        // SAFETY: test-owned objects; every list has run before it is reset,
        // and before what it reads or writes is let go.
        unsafe {
            // A direct queue of the test's own: its flight waits at a gate the
            // CPU opens, and holds no other test's work.
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
            let direct: ID3D12CommandQueue = host.device.CreateCommandQueue(&desc).unwrap();
            let done: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let mut done_at = 0u64;
            let mut finish = |queue: &ID3D12CommandQueue| {
                done_at += 1;
                queue.Signal(&done, done_at).unwrap();
                done.SetEventOnCompletion(done_at, HANDLE::default()).unwrap();
            };
            let (old_source, data) = host.upload_buffer(N).unwrap();
            std::ptr::copy_nonoverlapping(old.as_ptr(), data, N as usize);
            let (new_source, data) = host.upload_buffer(N).unwrap();
            std::ptr::copy_nonoverlapping(new.as_ptr(), data, N as usize);
            let lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> =
                (0..4).map(|_| host.make_prelude().unwrap()).collect();
            let record = |i: usize, f: &dyn Fn(&ID3D12GraphicsCommandList)| {
                let (allocator, list) = &lists[i];
                allocator.Reset().unwrap();
                list.Reset(allocator, None).unwrap();
                f(list);
                list.Close().unwrap();
                direct.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            };
            for (round, forced) in [(1u64, true), (2, false)] {
                let card = host.uav_buffer(N).unwrap();
                let (seen, seen_at) = host.shared_buffer(N).unwrap();
                let (after, after_at) = host.shared_buffer(N).unwrap();
                // The card buffer holds the old bytes.
                record(0, &|list| list.CopyBufferRegion(&card, 0, &old_source, 0, N));
                finish(&direct);
                // The reading flight: in the air, held at the gate.
                let gate: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                direct.Wait(&gate, 1).unwrap();
                record(1, &|list| list.CopyBufferRegion(&seen, 0, &card, 0, N));
                // What the rule says of a send into the buffer now.
                let key = card.as_raw() as usize;
                let mut air = Air::default();
                air.flew(round, Touches::new(vec![(key, 0, N as usize)]));
                let clear = air.clear(key, 0, N as usize);
                assert!(!straight(true, true, false, clear), "a flight in the air reads it: staged");
                let slot = if forced {
                    let straight = [Straight { to: card.clone(), at: 0, from: 0, len: N }];
                    send(host, &direct, &new_source, 0, &straight).expect("the copy queue must take it")
                } else {
                    let slot = send(host, &direct, &new_source, N, &[]).expect("the copy queue must take it");
                    let bounce = slot.bounce().unwrap().clone();
                    // The handover at the submission's place: behind the flight.
                    record(2, &|list| list.CopyBufferRegion(&card, 0, &bounce, 0, N));
                    slot
                };
                // The copy queue has run its part; then the flight goes.
                copies_done();
                gate.Signal(1).unwrap();
                record(3, &|list| list.CopyBufferRegion(&after, 0, &card, 0, N));
                finish(&direct);
                give_back(slot);
                let seen = std::slice::from_raw_parts(seen_at, N as usize);
                let after = std::slice::from_raw_parts(after_at, N as usize);
                assert_eq!(after, &new[..], "round {round}: the new bytes arrive either way");
                if forced {
                    assert_eq!(seen, &new[..], "forced straight: the flight in the air read the new bytes");
                } else {
                    assert_eq!(seen, &old[..], "staged: the flight in the air read the bytes it was sent with");
                }
            }
        }
    }
}
