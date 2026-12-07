//! Diagnostics: when each submission began and ended on the card, for the
//! timeline (`crate::timeline`). Lists made ahead, each a timestamp and its
//! way into memory the PC reads, go ahead of and behind every submission
//! while the timeline records. Per host queue: with the compute queue
//! (`VICTORY_ASYNC_QUEUE=on`) a submission's first list may be the compute
//! queue's and its last the direct queue's, or the other way round; each
//! stamp is a list of its queue's type, read by its queue's clock.

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use super::two_queues::Engine;

use windows::core::Interface;

use super::*;

/// Submissions stamped (three frames have some hundred and twenty).
const MOST: usize = 1024;

struct Stamps {
    /// The first half the lists that go ahead, then those that go behind.
    lists: Vec<ID3D12CommandList>,
    /// The mapping of what they write, a tick count each.
    back: usize,
    /// Keeps it all.
    _kept: (ID3D12CommandAllocator, ID3D12QueryHeap, ID3D12Resource),
    /// The card's ticks and the PC's counter at one moment.
    calibrated: (u64, u64),
}

// SAFETY: free-threaded objects, and a mapping only read.
unsafe impl Send for Stamps {}
// SAFETY: as above.
unsafe impl Sync for Stamps {}

/// By [`Engine`].
static STAMPS: [OnceLock<Option<Stamps>>; 2] = [const { OnceLock::new() }; 2];
static NEXT: AtomicUsize = AtomicUsize::new(0);
/// Per place, the queues of its two lists: the first's in bit 0, the
/// second's in bit 1 (set: the compute queue).
static QUEUES: [AtomicU8; MOST] = [const { AtomicU8::new(0) }; MOST];

/// Makes the lists, before the recording begins.
pub(crate) fn timeline_ready() {
    let Some(host) = host() else {
        return;
    };
    for engine in [Engine::Direct, Engine::Compute] {
        if engine == Engine::Compute && host.compute().is_none() {
            continue;
        }
        STAMPS[engine as usize].get_or_init(|| match host.make_stamps(engine) {
            Ok(stamps) => Some(stamps),
            Err(e) => {
                tracing::warn!(error = %e, queue = super::queues::name(engine), "the timeline is without the card's times");
                None
            }
        });
    }
}

/// The place of the next submission's stamps, if the timeline records.
pub(super) fn take() -> Option<usize> {
    if !crate::timeline::on() || STAMPS[0].get()?.is_none() {
        return None;
    }
    let at = NEXT.fetch_add(1, Ordering::Relaxed);
    (at < MOST).then_some(at)
}

/// The list that goes ahead of the submission at `at`, on `first`'s queue,
/// and the one behind, on `last`'s: each with its queue.
pub(super) fn lists(at: usize, first: Engine, last: Engine) -> Option<((Engine, ID3D12CommandList), (Engine, ID3D12CommandList))> {
    let ahead = STAMPS[first as usize].get()?.as_ref()?;
    let behind = STAMPS[last as usize].get()?.as_ref()?;
    QUEUES[at].store(u8::from(first == Engine::Compute) | (u8::from(last == Engine::Compute) << 1), Ordering::Relaxed);
    Some(((first, ahead.lists[at].clone()), (last, behind.lists[MOST + at].clone())))
}

/// By place, from when to when a submission ran on the card, in ticks of
/// the PC's counter. Once the card has run them.
pub(crate) fn timeline_stamps() -> Vec<(u64, u64)> {
    times(NEXT.load(Ordering::Relaxed).min(MOST))
}

/// The stamps are used from the first again, for the next timeline.
pub(crate) fn timeline_restart() {
    for stamps in STAMPS.iter().filter_map(|s| s.get()?.as_ref()) {
        // SAFETY: the mapping holds twice `MOST` tick counts; the card wrote
        // them some frames ago.
        unsafe { std::ptr::write_bytes(stamps.back as *mut u8, 0, 16 * MOST) };
    }
    for q in &QUEUES {
        q.store(0, Ordering::Relaxed);
    }
    NEXT.store(0, Ordering::Relaxed);
}

/// A queue's stamps as the PC's counter tells time: what it wrote, and the
/// card's ticks to the counter's (by its two calibrations, its clock as it
/// ran between them).
fn clock(host: &Host, engine: Engine) -> Option<(&'static [u64], impl Fn(u64) -> u64)> {
    let stamps = STAMPS[engine as usize].get()?.as_ref()?;
    let queue = host.queue_of(engine);
    let (mut card, mut pc) = (0, 0);
    // SAFETY: plain queries; the mapping holds twice `MOST` tick counts.
    let (frequency, back) = unsafe {
        queue.GetClockCalibration(&mut card, &mut pc).ok()?;
        let frequency = queue.GetTimestampFrequency().unwrap_or(0);
        (frequency, std::slice::from_raw_parts(stamps.back as *const u64, 2 * MOST))
    };
    if frequency == 0 {
        return None;
    }
    let (card0, pc0) = stamps.calibrated;
    let rate = match card.saturating_sub(card0) {
        0 => 1e7 / frequency as f64,
        passed => pc.saturating_sub(pc0) as f64 / passed as f64,
    };
    Some((back, move |ticks: u64| (pc0 as f64 + (ticks as f64 - card0 as f64) * rate) as u64))
}

/// The first `taken` of them.
fn times(taken: usize) -> Vec<(u64, u64)> {
    let Some(host) = host() else {
        return Vec::new();
    };
    let Some(direct) = clock(host, Engine::Direct) else {
        return Vec::new();
    };
    let compute = clock(host, Engine::Compute);
    (0..taken)
        .map(|at| {
            let queues = QUEUES[at].load(Ordering::Relaxed);
            let side = |bit: u8, place: usize| match (queues & bit != 0, &compute) {
                (true, Some((back, put))) => (back[place], put(back[place])),
                (true, None) => (0, 0),
                (false, _) => (direct.0[place], (direct.1)(direct.0[place])),
            };
            match (side(1, at), side(2, MOST + at)) {
                ((0, _), _) | (_, (0, _)) => (0, 0),
                ((_, from), (_, to)) => (from, to),
            }
        })
        .collect()
}

impl Host {
    fn make_stamps(&self, engine: Engine) -> windows::core::Result<Stamps> {
        let kind = super::queues::list_type(engine);
        let Some((buffer, back)) = self.shared_buffer(16 * MOST as u64) else {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
        };
        // SAFETY: plain object creation; a fresh mapping of that size.
        unsafe {
            std::ptr::write_bytes(back, 0, 16 * MOST);
            let mut heap: Option<ID3D12QueryHeap> = None;
            self.device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: 2 * MOST as u32,
                    NodeMask: 0,
                },
                &mut heap,
            )?;
            let heap = heap.ok_or_else(windows::core::Error::empty)?;
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind)?;
            let mut lists = Vec::with_capacity(2 * MOST);
            for at in 0..2 * MOST as u32 {
                let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind, &allocator, None)?;
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at, 1, &buffer, u64::from(at) * 8);
                list.Close()?;
                lists.push(list.cast()?);
            }
            let (mut card, mut pc) = (0, 0);
            self.queue_of(engine).GetClockCalibration(&mut card, &mut pc)?;
            Ok(Stamps {
                lists,
                back: back as usize,
                _kept: (allocator, heap, buffer),
                calibrated: (card, pc),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What goes ahead of and behind a submission says when it ran, by the
    /// PC's own counter.
    #[test]
    fn a_submissions_times_are_the_pcs() {
        let Some(host) = host() else {
            return;
        };
        timeline_ready();
        let Some(((_, ahead), (_, behind))) = lists(5, Engine::Direct, Engine::Direct) else {
            return;
        };
        let sent = crate::timeline::ticks();
        {
            let mut submitted = host.submitted.lock().unwrap_or_else(|e| e.into_inner());
            *submitted += 1;
            // SAFETY: closed lists; the fence and event are the host's, under
            // its lock.
            unsafe {
                host.queue.ExecuteCommandLists(&[Some(ahead), Some(behind)]);
                host.queue.Signal(&host.fence, *submitted).unwrap();
                host.fence.SetEventOnCompletion(*submitted, host.event).unwrap();
                WaitForSingleObject(host.event, INFINITE);
            }
        }
        let done = crate::timeline::ticks();
        let times = times(6);
        assert_eq!(times[4], (0, 0), "not run");
        let (from, to) = times[5];
        // (The two clocks agree to some tens of microseconds.)
        let near = 2_000;
        assert!(from <= to && from + near >= sent && to <= done + near, "{sent} {from} {to} {done}");
    }
}
