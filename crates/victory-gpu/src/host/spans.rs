//! Diagnostics: how long the card itself works on our submissions, by its own
//! timestamps (`VICTORY_CARD_SPANS=1`). The clock of the frame line
//! (`card_clock_line`) counts from the call that sends a submission to the
//! moment a thread of ours wakes behind its last signal: the time the system
//! takes to hand a submission to the card and to report it done is in it, 40
//! times a frame. Here two lists made once, of nothing but a timestamp, stand
//! around each submission. Per host queue: with the compute queue
//! (`VICTORY_ASYNC_QUEUE=on`) its submissions have stamps of their own, read
//! by its own clock, and a line of their own; a submission in parts on both
//! queues has none.
//!
//! `VICTORY_CARD_SPANS=lists` says where the card's time inside our
//! submissions goes (on the street the card worked 46.1 ms a frame inside
//! them, of which the title's commands timed one by one were 20.6 and our own
//! lists 0.9). On the direct queue, without the compute queue, a pair of stamp
//! lists stands around each list of a submission, so each list's time is read
//! with its kind ([`Kind`]: the title's, preludes, compares, the steps done on
//! the card, the present, the rest), and so is the time between one list's end
//! and the next one's start: within one ExecuteCommandLists call, and from one
//! call to the next of a submission sent in parts. Its first and last stamps
//! bracket the submission as `1` does, so the line of `1` is there too and
//! stays comparable. Ahead of a submission the sends to copies in the card's
//! memory are stamped, and the direct queue's wait for the upload copy queue
//! before them (a stamp before the wait, its pair's second after it). The
//! relay's fetches and the copy queues' submissions (the uploads, `super::upq`;
//! copy-backs and tile mappings, `super::with_copy_queue_sync`; the relay's
//! fetches over a copy queue) have rings of their own, read by their own
//! fences. A copy queue is stamped only where the device says copy queues can
//! stamp (D3D12 OPTIONS3, `CopyQueueTimestampQueriesSupported`: vkd3d-proton
//! says so when the card's transfer queue family has timestamp bits), which
//! the log says once.
//!
//! Every stamp list costs the card something, as a list boundary does: with
//! `lists` there are two for each list, so the brackets grow by what as many
//! boundaries cost (against a run of `1`). The time between two lists of one
//! call is that of two stamp lists back to back: the price of a boundary here.
//!
//! The rings are read as they come round: a pair's stamps are read when the
//! pair is taken again (its fence proves the card ran it), so what the lines
//! say is of some frames ago, as a steady scene's average.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::Host;

/// Query/list pairs kept in the ring of a queue's submissions; reuse is guarded by their actual fence.
const SPANS: usize = 512;
/// With `lists`, the direct queue's ring: a pair for each list, of which a frame has some hundreds, so it holds
/// some frames.
const LIST_SPANS: usize = 2048;
/// The rings of submissions that are waited for one at a time (the relay's fetches, the copy-backs).
const WAITED_SPANS: usize = 16;

/// What `VICTORY_CARD_SPANS` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    /// `1`: a pair of stamps around each submission.
    Submissions,
    /// `lists`: a pair around each list of a submission on the direct queue, and the copy queues stamped too.
    Lists,
}

/// [`Mode`] for a value of `VICTORY_CARD_SPANS`: `1` or `lists`; anything else is off.
fn mode_from(value: Option<&std::ffi::OsStr>) -> Mode {
    match value.and_then(std::ffi::OsStr::to_str) {
        Some("1") => Mode::Submissions,
        Some("lists") => Mode::Lists,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| mode_from(std::env::var_os("VICTORY_CARD_SPANS").as_deref()))
}

fn on() -> bool {
    mode() != Mode::Off
}

/// Whether each list is stamped (`VICTORY_CARD_SPANS=lists`).
pub(super) fn lists() -> bool {
    mode() == Mode::Lists
}

/// The rings of stamps, each of one queue's submissions and read by the fence that follows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// The direct queue's submissions (with `lists`, each of their lists).
    Direct = 0,
    /// The host compute queue's (`VICTORY_ASYNC_QUEUE=on`).
    Compute = 1,
    /// `lists`: the relay's fetches on the direct queue, by their own fence.
    Fetches = 2,
    /// `lists`: the upload copy queue (`super::upq`, `VICTORY_UPLOAD_QUEUE`).
    Uploads = 3,
    /// `lists`: the copy queue of copy-backs and tile mappings (`super::with_copy_queue_sync`).
    CopyBacks = 4,
    /// `lists`: the relay's fetches on a copy queue of their own (`VICTORY_RELAY_COPY=1`, as the launcher and
    /// play.sh set it).
    FetchesCopy = 5,
}

const LINES: usize = 6;

impl Line {
    fn of(engine: super::two_queues::Engine) -> Line {
        match engine {
            super::two_queues::Engine::Direct => Line::Direct,
            super::two_queues::Engine::Compute => Line::Compute,
        }
    }

    /// The size of its ring, in pairs (`lists`: whether each list is stamped).
    fn pairs(self, lists: bool) -> usize {
        match self {
            Line::Direct if lists => LIST_SPANS,
            Line::Direct | Line::Compute | Line::Uploads => SPANS,
            Line::Fetches | Line::CopyBacks | Line::FetchesCopy => WAITED_SPANS,
        }
    }

    /// The type of its queue's lists.
    fn list_type(self) -> D3D12_COMMAND_LIST_TYPE {
        match self {
            Line::Direct | Line::Fetches => D3D12_COMMAND_LIST_TYPE_DIRECT,
            Line::Compute => D3D12_COMMAND_LIST_TYPE_COMPUTE,
            Line::Uploads | Line::CopyBacks | Line::FetchesCopy => D3D12_COMMAND_LIST_TYPE_COPY,
        }
    }

    /// A copy queue's name on its line.
    fn copy_queue(self) -> Option<&'static str> {
        match self {
            Line::Uploads => Some("uploads"),
            Line::CopyBacks => Some("copy-backs"),
            Line::FetchesCopy => Some("relay fetches"),
            Line::Direct | Line::Compute | Line::Fetches => None,
        }
    }
}

/// The kinds of the lists stamped one by one (`lists`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A list of the title's, as the layer translated it (a part of one, where it was cut).
    Title = 0,
    /// A prelude: the textures brought to the states a list starts in.
    Prelude = 1,
    /// The sends to copies in the card's memory with their hash passes, ahead of the submission
    /// (`Host::card_before`'s first list).
    Sends = 2,
    /// The compare behind a submission's lists (`Host::card_before`'s second).
    Compare = 3,
    /// The steps the layer does on the card for the submission (`super::card_steps`).
    Own = 4,
    /// The relay's fetches on the direct queue (stamped on a ring of their own, [`Line::Fetches`]).
    Fetch = 5,
    /// The present's list.
    Present = 6,
    /// The direct queue waiting for the upload copy queue, ahead of the sends.
    CopyWait = 7,
    /// The rest: mip levels uploaded ahead of a submission's lists, the timeline's stamps.
    Other = 8,
}

const KINDS: usize = 9;

/// Their names on the line, in [`Kind`]'s order.
const NAMES: [&str; KINDS] = [
    "title",
    "preludes",
    "sends",
    "compares",
    "own steps",
    "relay fetches",
    "present",
    "waits for the copy queue",
    "other",
];

/// What a pair of stamps stands around.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Around {
    /// A whole submission (`1`, the compute queue, the relay's fetches, the copy queues).
    Whole,
    /// One list (`lists`).
    List(Listed),
}

/// A list's place, for the pair around it (`lists`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listed {
    kind: Kind,
    /// Its place among its submission's lists (0: the first).
    at: u32,
    /// The ExecuteCommandLists call of its submission it went in.
    call: u32,
    /// Whether it is its submission's last.
    last: bool,
    /// Whether its submission is one `1` brackets (the title's, the present's), not a list sent ahead of one.
    bracketed: bool,
}

/// The pairs of a submission's lists, of `kinds` in order, sent in ExecuteCommandLists calls that begin at
/// `cuts` (places in `kinds`; the first call begins at 0).
fn listed(kinds: &[Kind], cuts: &[usize]) -> Vec<Around> {
    kinds
        .iter()
        .enumerate()
        .map(|(i, &kind)| {
            Around::List(Listed {
                kind,
                at: i as u32,
                call: cuts.iter().filter(|&&cut| cut <= i).count() as u32,
                last: i + 1 == kinds.len(),
                bracketed: true,
            })
        })
        .collect()
}

/// The stamps of one queue's submissions (or lists).
pub(super) struct Spans {
    _allocator: ID3D12CommandAllocator,
    _heap: ID3D12QueryHeap,
    _back: ID3D12Resource,
    /// The mapped results, two a pair.
    data: usize,
    lists: Vec<ID3D12CommandList>,
    ticks_per_ms: f64,
    /// The fence that follows the ring's lists (its address): a submission behind another fence is not stamped.
    fence: usize,
    next: usize,
    /// Last submission fence using each query/list/readback pair; 0 is unused.
    last_fence: Vec<u64>,
    /// What each pair stood around when it was last taken.
    around: Vec<Around>,
    read: Read,
}

// SAFETY: free-threaded objects and a mapping only read behind a lock.
unsafe impl Send for Spans {}

/// What the stamps read so far add up to.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Sums {
    /// Submissions, ticks the card worked on them, ticks between them.
    count: u64,
    busy: u64,
    between: u64,
    /// Ticks of the longest one, and the last one's end.
    longest: u64,
    last: u64,
    /// Sampling attempts skipped instead of waiting for a slot or lost device.
    skipped: u64,
}

/// What the pairs around lists read so far add up to (`lists`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct ByList {
    /// Per kind ([`Kind`]): lists, and ticks the card worked on them.
    kinds: [(u64, u64); KINDS],
    /// From one list's end to the next one's start in a submission: within one ExecuteCommandLists call, and
    /// from one call to the next. How many, and ticks.
    within: (u64, u64),
    across: (u64, u64),
    /// The submission whose pairs are being read.
    open: Option<Open>,
}

/// The submission whose pairs are being read, in the order they were taken.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    /// Its first list's start, and the end of the last read (0: none to count a gap from).
    first: u64,
    end: u64,
    /// The call of the last list read.
    call: u32,
    /// Whether every pair of it read so far was written: else it has no bracket.
    whole: bool,
}

/// What a ring's pairs read so far add up to.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Read {
    /// Whole submissions; with `lists` on the direct queue, their brackets.
    sums: Sums,
    by_list: ByList,
    /// Pairs read whose two stamps were not both written.
    unwritten: u64,
}

/// Whether a slot has an earlier result that must be read before reuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotRead {
    Unused,
    Completed,
}

/// Reserves a slot without waiting. The existing queue signal for `target`
/// must follow the lists using it. A failed reservation leaves its old fence
/// intact, so a later attempt cannot mistake pending results for an unused slot.
fn reserve_slot(last_fence: &mut u64, completed: u64, target: u64) -> Option<SlotRead> {
    if completed == u64::MAX || target == 0 || target == u64::MAX || (*last_fence != 0 && completed < *last_fence) {
        return None;
    }
    let read = if *last_fence == 0 { SlotRead::Unused } else { SlotRead::Completed };
    *last_fence = target;
    Some(read)
}

/// [`reserve_slot`] for `n` slots in turn from `next`, round the ring, all or none: when any of them is refused,
/// every fence stays as it was.
fn reserve_slots(last_fence: &mut [u64], next: usize, n: usize, completed: u64, target: u64) -> Option<Vec<(usize, SlotRead)>> {
    let len = last_fence.len();
    if n > len {
        return None;
    }
    let slots: Vec<usize> = (0..n).map(|k| (next + k) % len).collect();
    let free = |i: usize| {
        let mut trial = last_fence[i];
        reserve_slot(&mut trial, completed, target).is_some()
    };
    if !slots.iter().all(|&i| free(i)) {
        return None;
    }
    slots
        .into_iter()
        .map(|i| reserve_slot(&mut last_fence[i], completed, target).map(|read| (i, read)))
        .collect()
}

impl Sums {
    /// A submission that ran from `start` to `end` (card ticks), after those
    /// before it. The start's stamp may be of before the last one's end: the
    /// part before that end is the last one's.
    fn add(&mut self, start: u64, end: u64) {
        if start == 0 || end < start {
            return;
        }
        let start = start.max(self.last);
        let took = end.saturating_sub(start);
        if self.last != 0 {
            self.between += start - self.last;
        }
        self.count += 1;
        self.busy += took;
        self.longest = self.longest.max(took);
        self.last = end.max(self.last);
    }
}

impl ByList {
    /// A list that ran from `start` to `end` (card ticks), read in the order the pairs were taken. Once its
    /// submission's last list is read: the submission's bracket, from its first list's start to its last one's
    /// end, if every pair of it was written and `1` would have bracketed it. As in [`Sums::add`], a list's start
    /// before the last one's end counts from that end.
    fn add(&mut self, list: Listed, start: u64, end: u64) -> Option<(u64, u64)> {
        let written = start != 0 && end >= start;
        if list.at == 0 {
            self.open = Some(Open {
                first: start,
                end: 0,
                call: list.call,
                whole: written,
            });
        }
        // (None: a pair of a submission whose first pair was not read here.)
        let open = self.open.as_mut()?;
        let across = open.call != list.call;
        open.call = list.call;
        if written {
            let start = start.max(open.end);
            if open.end != 0 {
                let gaps = if across { &mut self.across } else { &mut self.within };
                gaps.0 += 1;
                gaps.1 += start - open.end;
            }
            let kind = &mut self.kinds[list.kind as usize];
            kind.0 += 1;
            kind.1 += end.saturating_sub(start);
            open.end = open.end.max(end);
        } else {
            // No gap is counted across it, and its submission has no bracket.
            open.whole = false;
            open.end = 0;
        }
        if !list.last {
            return None;
        }
        let open = self.open.take()?;
        (list.bracketed && open.whole).then_some((open.first, open.end))
    }
}

impl Read {
    /// The stamps of a pair around `around`, as the card wrote them.
    fn add(&mut self, around: Around, start: u64, end: u64) {
        if start == 0 || end < start {
            self.unwritten += 1;
        }
        match around {
            Around::Whole => self.sums.add(start, end),
            Around::List(list) => {
                if let Some((start, end)) = self.by_list.add(list, start, end) {
                    self.sums.add(start, end);
                }
            }
        }
    }

    /// What was read since the last frame line; what later reads go on from (the last end, the submission being
    /// read) stays.
    fn take(&mut self) -> Read {
        let kept = Read {
            sums: Sums {
                last: self.sums.last,
                ..Sums::default()
            },
            by_list: ByList {
                open: self.by_list.open,
                ..ByList::default()
            },
            unwritten: 0,
        };
        std::mem::replace(self, kept)
    }
}

impl Spans {
    /// A pair for each of `around` in turn, for lists followed by the signal of `target` on the ring's fence
    /// (`completed`: its value now); all or none. What the pairs held before is read first.
    fn take(&mut self, around: &[Around], completed: u64, target: u64) -> Option<Vec<[ID3D12CommandList; 2]>> {
        let Some(slots) = reserve_slots(&mut self.last_fence, self.next, around.len(), completed, target) else {
            self.read.sums.skipped += 1;
            return None;
        };
        for (&(i, was), &now) in slots.iter().zip(around) {
            if was == SlotRead::Completed {
                // SAFETY: both results are inside the mapping, and the recorded
                // submission fence proves their resolves and earlier list use
                // completed. No new use can be enqueued until this call returns
                // under the ring's lock. An unused slot is never read, and
                // the CPU never writes the readback buffer.
                let (start, end) = unsafe {
                    let at = (self.data as *const u64).add(2 * i);
                    (at.read_volatile(), at.add(1).read_volatile())
                };
                self.read.add(self.around[i], start, end);
            }
            self.around[i] = now;
        }
        self.next = (self.next + around.len()) % self.last_fence.len();
        Some(slots.iter().map(|&(i, _)| [self.lists[2 * i].clone(), self.lists[2 * i + 1].clone()]).collect())
    }
}

/// By [`Line`]: each ring, made at its first use (`Some(None)`: it could not be made, or a copy queue cannot stamp).
static SPANS_MADE: [Mutex<Option<Option<Spans>>>; LINES] = [const { Mutex::new(None) }; LINES];

/// Since the last frame line (`lists`): host lists, ExecuteCommandLists calls and submissions sent to the direct
/// queue where each list is stamped.
static SENT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Since the last frame line (`lists`), by [`Line`]: what its submissions moved, where known (copies, bytes).
static MOVED: [[AtomicU64; 2]; LINES] = [const { [const { AtomicU64::new(0) }; 2] }; LINES];

thread_local! {
    /// Whether the lists this thread submits now are the present's ([`presenting`]).
    static PRESENTING: Cell<bool> = const { Cell::new(false) };
}

/// While it lives the lists its thread submits are the present's (`lists`).
pub(super) struct Presenting(bool);

/// The present's lists are about to be submitted on this thread (`lists`; `None` without the switch).
pub(super) fn presenting() -> Option<Presenting> {
    lists().then(|| Presenting(PRESENTING.replace(true)))
}

impl Drop for Presenting {
    fn drop(&mut self) {
        PRESENTING.set(self.0);
    }
}

/// The kind of a list a submission runs: the steps done on the card (`own`), else the present's while this thread
/// sends the present ([`presenting`]), else the title's.
pub(super) fn run_kind(own: bool) -> Kind {
    kind_of_run(own, PRESENTING.get())
}

fn kind_of_run(own: bool, presenting: bool) -> Kind {
    match (own, presenting) {
        (true, _) => Kind::Own,
        (false, true) => Kind::Present,
        (false, false) => Kind::Title,
    }
}

/// `lists`: `lists` host lists went to the direct queue in `calls` ExecuteCommandLists calls, as `submissions`
/// submissions of the title's (0 for lists sent ahead of one).
pub(super) fn sent(lists: u64, calls: u64, submissions: u64) {
    if self::lists() {
        for (n, by) in SENT.iter().zip([lists, calls, submissions]) {
            n.fetch_add(by, Ordering::Relaxed);
        }
    }
}

/// `lists`: a submission of `line`'s queue moved `bytes` in `copies` copies.
pub(super) fn moved(line: Line, copies: u64, bytes: u64) {
    if lists() {
        MOVED[line as usize][0].fetch_add(copies, Ordering::Relaxed);
        MOVED[line as usize][1].fetch_add(bytes, Ordering::Relaxed);
    }
}

/// A submission's lists, each between the pair of stamps taken for it ([`Host::span_each`]): list `i` is then at
/// `3 * i + 1`, so a call that began at list `i` begins at `3 * i`, its first stamp.
pub(super) fn interleave<T>(lists: Vec<Option<T>>, pairs: Vec<[T; 2]>) -> Vec<Option<T>> {
    lists
        .into_iter()
        .zip(pairs)
        .flat_map(|(list, [front, behind])| [Some(front), list, Some(behind)])
        .collect()
}

/// A list with the pair of stamps around it, if one, as the slice a queue takes ([`Host::spanned`]): the list
/// alone without the switch, with nothing made for it.
pub(super) struct Spanned<T>([Option<T>; 3], usize);

impl<T> std::ops::Deref for Spanned<T> {
    type Target = [Option<T>];

    fn deref(&self) -> &[Option<T>] {
        &self.0[..self.1]
    }
}

/// `list` between the stamps of `pair`, if there is one.
fn around<T>(pair: Option<[T; 2]>, list: T) -> Spanned<T> {
    match pair {
        Some([front, behind]) => Spanned([Some(front), Some(list), Some(behind)], 3),
        None => Spanned([Some(list), None, None], 1),
    }
}

/// Whether the device's copy queues can stamp (D3D12 OPTIONS3, `CopyQueueTimestampQueriesSupported`), asked once
/// and said in the log.
fn copy_stamps(device: &ID3D12Device) -> bool {
    static CAN: OnceLock<bool> = OnceLock::new();
    *CAN.get_or_init(|| {
        let mut o3 = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        // SAFETY: a feature structure of its size.
        let asked = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS3,
                (&raw mut o3).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS3>() as u32,
            )
        };
        let can = asked.is_ok() && o3.CopyQueueTimestampQueriesSupported.as_bool();
        tracing::info!("{}", support_text(can));
        can
    })
}

/// The log's word on [`copy_stamps`].
fn support_text(can: bool) -> &'static str {
    if can {
        "copy queue timestamps: supported (D3D12 OPTIONS3 CopyQueueTimestampQueriesSupported), the copy queues' \
         submissions are stamped (VICTORY_CARD_SPANS=lists)"
    } else {
        "copy queue timestamps: not supported (D3D12 OPTIONS3 CopyQueueTimestampQueriesSupported is false or not \
         answered), the copy queues' working time is not measured (VICTORY_CARD_SPANS=lists)"
    }
}

impl Host {
    /// The lists that go in front of and behind a submission about to be
    /// sent to `engine`'s queue, if stamps are asked for. The caller holds
    /// the submission lock and has reserved `target` on that queue's fence;
    /// its signal follows the returned lists in the existing submission.
    pub(super) fn span_lists(&self, engine: super::two_queues::Engine, target: u64) -> Option<[ID3D12CommandList; 2]> {
        if !on() {
            return None;
        }
        let pairs = self.span_pairs(Line::of(engine), self.queue_of(engine), self.fence_of(engine), &[Around::Whole], target)?;
        pairs.into_iter().next()
    }

    /// `lists`: a pair of stamps for each of a submission's lists about to go to the direct queue, whose kinds are
    /// `kinds` in order, sent in ExecuteCommandLists calls that begin at `cuts` (places in `kinds`); all or none
    /// ([`interleave`] puts them around the lists). The caller holds the submission lock, and the direct queue's
    /// signal of `target` follows the lists.
    pub(super) fn span_each(&self, kinds: &[Kind], cuts: &[usize], target: u64) -> Option<Vec<[ID3D12CommandList; 2]>> {
        if !lists() {
            return None;
        }
        self.span_pairs(Line::Direct, &self.queue, &self.fence, &listed(kinds, cuts), target)
    }

    /// `lists`: a pair around a list of `kind` sent to the direct queue ahead of the submission whose signal of
    /// `target` follows; under the submission lock.
    fn span_ahead(&self, kind: Kind, target: u64) -> Option<[ID3D12CommandList; 2]> {
        if !lists() {
            return None;
        }
        let ahead = Around::List(Listed {
            kind,
            at: 0,
            call: 0,
            last: true,
            bracketed: false,
        });
        self.span_pairs(Line::Direct, &self.queue, &self.fence, &[ahead], target)?.into_iter().next()
    }

    /// `lists`: before the direct queue is made to wait for the upload copy queue, ahead of the submission whose
    /// signal of `target` follows (the submission lock held): the first stamp of a pair goes to the queue now, on
    /// its own; its second is returned, to go first in the sends' call ([`Host::stamped_sends`]).
    pub(super) fn wait_begins(&self, target: u64) -> Option<ID3D12CommandList> {
        let [front, behind] = self.span_ahead(Kind::CopyWait, target)?;
        // SAFETY: a closed list of ours of the queue's type, whose query and result are its pair's own.
        unsafe { self.queue.ExecuteCommandLists(&[Some(front)]) };
        Some(behind)
    }

    /// `lists`: the sends' list, about to go to the direct queue ahead of the submission whose signal of `target`
    /// follows (the submission lock held), with a pair of stamps around it, and behind `waited`, the second stamp
    /// of the wait for the copy queue before it ([`Host::wait_begins`]), if there was one.
    pub(super) fn stamped_sends(&self, list: ID3D12CommandList, waited: Option<ID3D12CommandList>, target: u64) -> Vec<Option<ID3D12CommandList>> {
        sent(1, 1, 0);
        let mut all: Vec<Option<ID3D12CommandList>> = waited.into_iter().map(Some).collect();
        all.extend(around(self.span_ahead(Kind::Sends, target), list).iter().cloned());
        all
    }

    /// `lists`: `list`, about to go on its own to the queue of `line` (`queue`, whose `fence` the caller signals
    /// with `target` behind it, holding what orders that queue's submissions), with a pair of stamps around it if
    /// one is free. Without the switch, the list alone.
    pub(super) fn spanned(
        &self,
        line: Line,
        queue: &ID3D12CommandQueue,
        fence: &ID3D12Fence,
        target: u64,
        list: ID3D12CommandList,
    ) -> Spanned<ID3D12CommandList> {
        around(self.span_one(line, queue, fence, target), list)
    }

    /// `lists`: the pair of stamps around a submission the caller sends to the queue of `line` itself, as
    /// [`Host::spanned`].
    pub(super) fn span_one(&self, line: Line, queue: &ID3D12CommandQueue, fence: &ID3D12Fence, target: u64) -> Option<[ID3D12CommandList; 2]> {
        if !lists() {
            return None;
        }
        self.span_pairs(line, queue, fence, &[Around::Whole], target)?.into_iter().next()
    }

    /// A pair of `line`'s ring for each of `around`, for lists of `queue` that the signal of `target` on `fence`
    /// follows; all or none.
    fn span_pairs(
        &self,
        line: Line,
        queue: &ID3D12CommandQueue,
        fence: &ID3D12Fence,
        around: &[Around],
        target: u64,
    ) -> Option<Vec<[ID3D12CommandList; 2]>> {
        let mut made = SPANS_MADE[line as usize].lock().unwrap_or_else(|e| e.into_inner());
        let spans = made.get_or_insert_with(|| self.make_spans(line, queue, fence)).as_mut()?;
        if spans.fence != fence.as_raw() as usize {
            // Its slots are guarded by another fence's values.
            spans.read.sums.skipped += 1;
            return None;
        }
        // SAFETY: a plain query of the fence that follows this ring's lists.
        let completed = unsafe { fence.GetCompletedValue() };
        spans.take(around, completed, target)
    }

    /// `line`'s ring; `None` where a copy queue cannot stamp. (With `lists` the first ring made has the log say
    /// whether copy queues can, used or not.)
    fn make_spans(&self, line: Line, queue: &ID3D12CommandQueue, fence: &ID3D12Fence) -> Option<Spans> {
        let copies_stamp = lists() && copy_stamps(&self.device);
        if line.copy_queue().is_some() && !copies_stamp {
            return None;
        }
        self.make_ring(queue, line.list_type(), line.pairs(lists()), fence)
            .inspect_err(|e| tracing::warn!(error = %e, ?line, "no stamps around submissions"))
            .ok()
    }

    fn make_ring(&self, queue: &ID3D12CommandQueue, kind: D3D12_COMMAND_LIST_TYPE, pairs: usize, fence: &ID3D12Fence) -> windows::core::Result<Spans> {
        let device = &self.device;
        // (A copy queue's stamps go in a heap of their own type.)
        let heap_type = if kind == D3D12_COMMAND_LIST_TYPE_COPY {
            D3D12_QUERY_HEAP_TYPE_COPY_QUEUE_TIMESTAMP
        } else {
            D3D12_QUERY_HEAP_TYPE_TIMESTAMP
        };
        // SAFETY: plain object creation; lists of one allocator recorded one
        // after the other.
        unsafe {
            let frequency = queue.GetTimestampFrequency()?;
            if frequency == 0 {
                return Err(windows::core::Error::empty());
            }
            let mut heap: Option<ID3D12QueryHeap> = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: heap_type,
                    Count: 2 * pairs as u32,
                    NodeMask: 0,
                },
                &mut heap,
            )?;
            let heap = heap.ok_or_else(windows::core::Error::empty)?;
            let back = self.read_back_buffer(16 * pairs as u64).ok_or_else(windows::core::Error::empty)?;
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data))?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
            let mut lists = Vec::with_capacity(2 * pairs);
            for i in 0..2 * pairs as u32 {
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None)?;
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, i);
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, i, 1, &back, u64::from(i) * 8);
                list.Close()?;
                lists.push(list.cast()?);
            }
            Ok(Spans {
                _allocator: allocator,
                _heap: heap,
                _back: back,
                data: data as usize,
                lists,
                ticks_per_ms: frequency as f64 / 1000.0,
                fence: fence.as_raw() as usize,
                next: 0,
                last_fence: vec![0; pairs],
                around: vec![Around::Whole; pairs],
                read: Read::default(),
            })
        }
    }
}

/// The GPU timestamps the title was given since the last frame-rate line:
/// how many, how often a later one was 1 ms or more after the one before
/// (written with another submission), and where the first few lie.
static STAMPED: Mutex<(u64, u64, u64, Vec<usize>)> = Mutex::new((0, 0, 0, Vec::new()));

/// The title's GPU timestamp at `at` was given the value `now` (ticks of 10
/// ns).
pub(crate) fn stamped(at: usize, now: u64) {
    if !on() {
        return;
    }
    let mut s = STAMPED.lock().unwrap_or_else(|e| e.into_inner());
    s.0 += 1;
    s.1 += u64::from(now.saturating_sub(s.2) > 100_000);
    s.2 = now;
    if s.3.len() < 64 && !s.3.contains(&at) {
        s.3.push(at);
        tracing::info!(address = format_args!("{at:#x}"), now, "a GPU timestamp of the title");
    }
}

/// The viewports' sizes seen (each said once): whether the title draws its
/// scene at sizes of its choice.
pub(crate) fn viewport(width: u32, height: u32) {
    if !on() || width < 1024 || height < 576 {
        return;
    }
    static SEEN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < 200 && !seen.contains(&(width, height)) {
        seen.push((width, height));
        tracing::info!(width, height, "a viewport of the title");
    }
}

/// For the frame-rate line: what the stamps read since the last one say, per
/// frame (they are of some [`SPANS`] submissions ago). This divides completed
/// older samples by the current meter's frame count: a steady-scene average,
/// not completed per-frame durations. Brackets include title lists, preludes,
/// comparisons and present copies. Upload/rehash and fetch lists outside the
/// brackets can run between samples, so that interval is not all GPU idle time.
/// With `lists`, the lines of the lists' kinds, of the time between lists, and
/// of each copy queue stamped follow.
pub(super) fn line(frames: f64) {
    {
        let mut s = STAMPED.lock().unwrap_or_else(|e| e.into_inner());
        if s.0 > 0 {
            tracing::info!(
                "GPU timestamps the title asked for per frame: {:.1}, in {:.1} groups written at one time",
                s.0 as f64 / frames,
                s.1 as f64 / frames
            );
        }
        (s.0, s.1) = (0, 0);
    }
    // What each ring read since the last line, with its clock.
    let taken: [Option<(Read, f64)>; LINES] = std::array::from_fn(|line| {
        let mut made = SPANS_MADE[line].lock().unwrap_or_else(|e| e.into_inner());
        let spans = made.as_mut()?.as_mut()?;
        Some((spans.read.take(), spans.ticks_per_ms))
    });
    for line in [Line::Direct, Line::Compute] {
        if let Some((read, ticks_per_ms)) = &taken[line as usize] {
            tracing::info!("{}", text(line as usize, &read.sums, *ticks_per_ms, frames));
        }
    }
    if !lists() {
        return;
    }
    let sent = SENT.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames);
    if let Some((read, ticks_per_ms)) = &taken[Line::Direct as usize] {
        let ms = |ticks: u64| ticks as f64 / ticks_per_ms / frames;
        let mut per_kind: [(f64, f64); KINDS] = std::array::from_fn(|k| {
            let (n, ticks) = read.by_list.kinds[k];
            (ms(ticks), n as f64 / frames)
        });
        if let Some((fetches, fetch_ticks_per_ms)) = &taken[Line::Fetches as usize] {
            per_kind[Kind::Fetch as usize] =
                (fetches.sums.busy as f64 / fetch_ticks_per_ms / frames, fetches.sums.count as f64 / frames);
        }
        tracing::info!("{}", kinds_text(&per_kind));
        let gaps = |(n, ticks): (u64, u64)| (ms(ticks), n as f64 / frames);
        tracing::info!(
            "{}",
            gaps_text(gaps(read.by_list.within), gaps(read.by_list.across), sent, read.unwritten as f64 / frames)
        );
    }
    for line in [Line::Uploads, Line::CopyBacks, Line::FetchesCopy] {
        let moved = MOVED[line as usize].each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames);
        if let (Some(name), Some((read, ticks_per_ms))) = (line.copy_queue(), &taken[line as usize]) {
            // (What a copy-back moves is not counted here.)
            let moved = (line != Line::CopyBacks).then_some((moved[0], moved[1]));
            tracing::info!("{}", copy_text(name, read, *ticks_per_ms, frames, moved));
        }
    }
}

/// The line of a queue's stamps ([`line`]): the direct queue's as it always
/// was, the compute queue's (`VICTORY_ASYNC_QUEUE=on`) with its name, both
/// as `scripts/bench/lanes.py` reads them.
fn text(queue: usize, s: &Sums, ticks_per_ms: f64, frames: f64) -> String {
    let ms = |ticks: u64| ticks as f64 / ticks_per_ms / frames;
    format!(
        "the card's own stamps{} per frame: {:.1} submissions, working inside their brackets {:.1} ms, \
         between brackets {:.1} ms (includes unmeasured helpers and idle), the longest {:.1} ms, {:.1} samples skipped",
        if queue == 1 { " on the compute queue" } else { "" },
        s.count as f64 / frames,
        ms(s.busy),
        ms(s.between),
        s.longest as f64 / ticks_per_ms,
        s.skipped as f64 / frames
    )
}

/// The line of the lists' kinds (`lists`): per kind, milliseconds per frame, then lists read per frame, as
/// `scripts/bench/frames.py` and `lanes.py` read them.
fn kinds_text(per_kind: &[(f64, f64); KINDS]) -> String {
    let times: Vec<String> = NAMES.iter().zip(per_kind).map(|(name, (ms, _))| format!("{name} {ms:.2} ms")).collect();
    let lists: Vec<String> = NAMES.iter().zip(per_kind).map(|(name, (_, n))| format!("{name} {n:.1}")).collect();
    format!(
        "the card's own stamps by list per frame: {} (lists read per frame: {}; VICTORY_CARD_SPANS=lists)",
        times.join(", "),
        lists.join(", ")
    )
}

/// The line of the time between lists (`lists`): milliseconds and gaps per frame within one call and from one
/// call to the next, then what was sent per frame (lists, calls, submissions) and the pairs read unwritten.
fn gaps_text(within: (f64, f64), across: (f64, f64), sent: [f64; 3], unwritten: f64) -> String {
    format!(
        "the card's own stamps between lists per frame: {:.2} ms between the lists of one call in {:.1} gaps, {:.2} ms \
         between the calls of a submission in {:.1} gaps; sent {:.1} lists in {:.1} ExecuteCommandLists calls and \
         {:.1} submissions; {:.1} pairs unwritten (VICTORY_CARD_SPANS=lists)",
        within.0, within.1, across.0, across.1, sent[0], sent[1], sent[2], unwritten
    )
}

/// The line of a copy queue's stamps (`lists`), as the compute queue's with the copy queue's name, then the
/// pairs read unwritten and, where known, the copies and megabytes its submissions moved per frame.
fn copy_text(name: &str, read: &Read, ticks_per_ms: f64, frames: f64, moved: Option<(f64, f64)>) -> String {
    let s = &read.sums;
    let ms = |ticks: u64| ticks as f64 / ticks_per_ms / frames;
    format!(
        "the card's own stamps on the copy queue of {name} per frame: {:.1} submissions, working inside their brackets \
         {:.2} ms, between brackets {:.2} ms (idle, or another queue's turn), the longest {:.2} ms, {:.1} samples \
         skipped, {:.1} pairs unwritten{} (VICTORY_CARD_SPANS=lists)",
        s.count as f64 / frames,
        ms(s.busy),
        ms(s.between),
        s.longest as f64 / ticks_per_ms,
        s.skipped as f64 / frames,
        read.unwritten as f64 / frames,
        moved.map_or(String::new(), |(copies, bytes)| format!(", {copies:.1} copies, {:.2} MB", bytes / 1048576.0))
    )
}

#[cfg(test)]
mod tests {
    use super::{
        Around, ByList, KINDS, Kind, Line, Listed, Mode, Read, SlotRead, Sums, copy_text, gaps_text, interleave,
        kind_of_run, kinds_text, listed, mode_from, reserve_slot, reserve_slots, support_text, text,
    };

    /// The direct queue's line is as before; the compute queue's says so where `lanes.py` looks for it.
    #[test]
    fn each_queue_has_its_line() {
        let mut s = Sums::default();
        s.add(100, 150);
        let direct = text(0, &s, 10.0, 1.0);
        assert!(direct.starts_with("the card's own stamps per frame: 1.0 submissions, working inside their brackets 5.0 ms"), "{direct}");
        let compute = text(1, &s, 10.0, 1.0);
        assert!(compute.starts_with("the card's own stamps on the compute queue per frame: 1.0 submissions"), "{compute}");
    }

    #[test]
    fn unused_timestamp_slot_is_reserved_without_reading_a_result() {
        let mut last = 0;
        assert_eq!(reserve_slot(&mut last, 0, 10), Some(SlotRead::Unused));
        assert_eq!(last, 10);
    }

    #[test]
    fn pending_timestamp_slot_keeps_its_fence_until_completion() {
        let mut last = 10;
        for completed in [0, 8, 9] {
            assert_eq!(reserve_slot(&mut last, completed, 11), None);
            assert_eq!(last, 10);
        }
        // Exactly the old fence suffices; the new execution is pending again.
        assert_eq!(reserve_slot(&mut last, 10, 11), Some(SlotRead::Completed));
        assert_eq!(last, 11);
        assert_eq!(reserve_slot(&mut last, 10, 12), None);
        assert_eq!(last, 11);
        assert_eq!(reserve_slot(&mut last, 15, 16), Some(SlotRead::Completed));
        assert_eq!(last, 16);
    }

    #[test]
    fn device_loss_never_authorizes_timestamp_slot_access() {
        for mut last in [0, 10, u64::MAX] {
            let before = last;
            assert_eq!(reserve_slot(&mut last, u64::MAX, 11), None);
            assert_eq!(last, before);
        }
    }

    #[test]
    fn timestamp_slot_requires_a_real_reserved_target() {
        for mut last in [0, 10] {
            for target in [0, u64::MAX] {
                let before = last;
                assert_eq!(reserve_slot(&mut last, 10, target), None);
                assert_eq!(last, before);
            }
        }
    }

    #[test]
    fn submissions_add_up_without_counting_anything_twice() {
        let mut s = Sums::default();
        s.add(100, 150);
        s.add(140, 200); // began before the last one ended
        s.add(260, 270);
        assert_eq!((s.count, s.busy, s.between, s.longest, s.last), (3, 110, 60, 50, 270));
        // Never written, or nonsense: nothing.
        s.add(0, 0);
        s.add(300, 290);
        assert_eq!(s.count, 3);
        // Whole inside the last one.
        s.add(265, 268);
        assert_eq!((s.count, s.busy, s.between), (4, 110, 60));
    }

    /// `1` keeps its meaning, `lists` stamps each list; `0`, an empty value and anything else are off.
    #[test]
    fn the_switch_is_one_lists_or_off() {
        use std::ffi::OsStr;
        assert_eq!(mode_from(None), Mode::Off);
        assert_eq!(mode_from(Some(OsStr::new("1"))), Mode::Submissions);
        assert_eq!(mode_from(Some(OsStr::new("lists"))), Mode::Lists);
        for junk in ["0", "", "2", "list", "LISTS", " lists", "lists ", "yes", "on"] {
            assert_eq!(mode_from(Some(OsStr::new(junk))), Mode::Off, "{junk:?}");
        }
    }

    /// The pair of each list says its kind, its place, its call (a new one at each cut) and whether it is the
    /// last.
    #[test]
    fn each_list_knows_its_place_and_call() {
        let kinds = [Kind::Prelude, Kind::Title, Kind::Prelude, Kind::Title, Kind::Compare];
        let pairs = listed(&kinds, &[2]);
        let got: Vec<(Kind, u32, u32, bool)> = pairs
            .iter()
            .map(|p| match p {
                Around::List(l) => {
                    assert!(l.bracketed);
                    (l.kind, l.at, l.call, l.last)
                }
                Around::Whole => panic!("a list's pair"),
            })
            .collect();
        assert_eq!(
            got,
            [
                (Kind::Prelude, 0, 0, false),
                (Kind::Title, 1, 0, false),
                (Kind::Prelude, 2, 1, false),
                (Kind::Title, 3, 1, false),
                (Kind::Compare, 4, 1, true),
            ]
        );
        assert!(listed(&[], &[]).is_empty());
    }

    fn list(kind: Kind, at: u32, call: u32, last: bool) -> Listed {
        Listed { kind, at, call, last, bracketed: true }
    }

    /// Per kind the card's time on each list; between them the gaps, within a call and from one call to the
    /// next; the submission's bracket from its first stamp to its last.
    #[test]
    fn lists_add_up_by_kind_with_the_gaps_between_them() {
        let mut b = ByList::default();
        // Call 0: a prelude 100-110, the title's list 112-150; call 1: the title's 160-200, the compare 201-205.
        assert_eq!(b.add(list(Kind::Prelude, 0, 0, false), 100, 110), None);
        assert_eq!(b.add(list(Kind::Title, 1, 0, false), 112, 150), None);
        assert_eq!(b.add(list(Kind::Title, 2, 1, false), 160, 200), None);
        assert_eq!(b.add(list(Kind::Compare, 3, 1, true), 201, 205), Some((100, 205)));
        assert_eq!(b.kinds[Kind::Prelude as usize], (1, 10));
        assert_eq!(b.kinds[Kind::Title as usize], (2, 78));
        assert_eq!(b.kinds[Kind::Compare as usize], (1, 4));
        assert_eq!(b.within, (2, 3), "112 - 110, 201 - 200");
        assert_eq!(b.across, (1, 10), "160 - 150");
        assert_eq!(b.open, None);
        // The kinds' times and the gaps make up the bracket.
        let worked: u64 = b.kinds.iter().map(|k| k.1).sum();
        assert_eq!(worked + b.within.1 + b.across.1, 205 - 100);
        // The next submission's first list counts no gap from this one's last.
        assert_eq!(b.add(list(Kind::Title, 0, 0, true), 300, 310), Some((300, 310)));
        assert_eq!((b.within, b.across), ((2, 3), (1, 10)));
    }

    /// A list begun before the one ahead of it ended counts from that end, as `Sums::add` does; no gap is
    /// negative.
    #[test]
    fn an_early_start_counts_from_the_last_end() {
        let mut b = ByList::default();
        b.add(list(Kind::Title, 0, 0, false), 100, 150);
        assert_eq!(b.add(list(Kind::Title, 1, 0, true), 140, 170), Some((100, 170)));
        assert_eq!(b.kinds[Kind::Title as usize], (2, 70));
        assert_eq!(b.within, (1, 0));
    }

    /// A pair the card did not write counts nothing, no gap is counted across it, and its submission has no
    /// bracket; the next submission is read as before (negative control).
    #[test]
    fn an_unwritten_pair_breaks_its_submission_only() {
        let mut b = ByList::default();
        b.add(list(Kind::Prelude, 0, 0, false), 100, 110);
        b.add(list(Kind::Title, 1, 0, false), 0, 0);
        assert_eq!(b.add(list(Kind::Compare, 2, 0, true), 130, 140), None, "no bracket");
        assert_eq!(b.kinds[Kind::Title as usize], (0, 0));
        assert_eq!(b.kinds[Kind::Compare as usize], (1, 10));
        assert_eq!(b.within, (0, 0), "no gap across the unwritten pair");
        b.add(list(Kind::Prelude, 0, 0, false), 200, 210);
        assert_eq!(b.add(list(Kind::Title, 1, 0, true), 211, 220), Some((200, 220)));
        assert_eq!(b.within, (1, 1));
        // An unwritten first pair: no bracket either.
        b.add(list(Kind::Prelude, 0, 0, false), 0, 0);
        assert_eq!(b.add(list(Kind::Title, 1, 0, true), 311, 320), None);
    }

    /// A list sent ahead of a submission (the sends, the wait for the copy queue) is counted by its kind but has
    /// no bracket of its own.
    #[test]
    fn a_list_sent_ahead_has_no_bracket() {
        let mut read = Read::default();
        let ahead = |kind| Around::List(Listed { kind, at: 0, call: 0, last: true, bracketed: false });
        read.add(ahead(Kind::CopyWait), 90, 95);
        read.add(ahead(Kind::Sends), 96, 99);
        assert_eq!(read.by_list.kinds[Kind::CopyWait as usize], (1, 5));
        assert_eq!(read.by_list.kinds[Kind::Sends as usize], (1, 3));
        assert_eq!(read.sums, Sums::default());
        assert_eq!((read.by_list.within, read.by_list.across), ((0, 0), (0, 0)));
    }

    /// With `lists` the brackets read from the lists' pairs add up as `1`'s pairs around the same submissions
    /// would: the line of `1` stays comparable.
    #[test]
    fn brackets_from_the_lists_are_the_submissions_of_one() {
        let mut lists = Read::default();
        let mut whole = Read::default();
        for (pairs, call_of) in [(vec![(100, 110), (111, 150)], [0, 0]), (vec![(170, 180), (185, 240)], [0, 1])] {
            let n = pairs.len() as u32;
            for (at, &(start, end)) in pairs.iter().enumerate() {
                let at = at as u32;
                lists.add(Around::List(list(Kind::Title, at, call_of[at as usize], at + 1 == n)), start, end);
            }
            whole.add(Around::Whole, pairs[0].0, pairs[pairs.len() - 1].1);
        }
        assert_eq!(lists.sums, whole.sums);
        assert_eq!((lists.sums.count, lists.sums.busy, lists.sums.between), (2, 120, 20));
        assert_eq!(lists.unwritten, 0);
    }

    /// The copy queues' submissions add up as the direct queue's do, unwritten pairs counted; their line names
    /// the queue, and what it moved where that is known.
    #[test]
    fn a_copy_queue_adds_up_and_has_its_line() {
        let mut read = Read::default();
        read.add(Around::Whole, 1000, 1500);
        read.add(Around::Whole, 2000, 2200);
        read.add(Around::Whole, 0, 0);
        assert_eq!((read.sums.count, read.sums.busy, read.sums.between, read.sums.longest), (2, 700, 500, 500));
        assert_eq!(read.unwritten, 1);
        let line = copy_text("uploads", &read, 100.0, 2.0, Some((3900.0, 12.0 * 1048576.0)));
        assert_eq!(
            line,
            "the card's own stamps on the copy queue of uploads per frame: 1.0 submissions, working inside their \
             brackets 3.50 ms, between brackets 2.50 ms (idle, or another queue's turn), the longest 5.00 ms, 0.0 \
             samples skipped, 0.5 pairs unwritten, 3900.0 copies, 12.00 MB (VICTORY_CARD_SPANS=lists)"
        );
        let line = copy_text("copy-backs", &read, 100.0, 2.0, None);
        assert!(line.contains("0.5 pairs unwritten (VICTORY_CARD_SPANS=lists)"), "{line}");
        assert!(!line.contains("copies,"), "{line}");
    }

    /// What a frame line takes leaves the last end and the submission being read for the next reads.
    #[test]
    fn a_frame_line_keeps_what_the_next_reads_go_on_from() {
        let mut read = Read::default();
        read.add(Around::List(list(Kind::Title, 0, 0, false)), 100, 150);
        read.add(Around::Whole, 10, 20);
        let taken = read.take();
        assert_eq!(taken.by_list.kinds[Kind::Title as usize], (1, 50));
        assert_eq!(read.by_list.kinds, [(0, 0); KINDS]);
        assert_eq!(read.sums.count, 0);
        assert_eq!(read.sums.last, 20);
        // The submission goes on across the line: its gap and bracket are whole.
        read.add(Around::List(list(Kind::Title, 1, 0, true)), 155, 160);
        assert_eq!(read.by_list.within, (1, 5));
        assert_eq!(read.sums.count, 1);
    }

    /// A submission's pairs are reserved all or none: one slot still in flight refuses them all and changes no
    /// fence; round the ring the slots follow on from the end.
    #[test]
    fn a_submissions_pairs_are_all_or_none() {
        let mut fences = [0u64, 0, 7, 0];
        assert_eq!(reserve_slots(&mut fences, 1, 3, 6, 9), None, "slot 2 waits for 7");
        assert_eq!(fences, [0, 0, 7, 0]);
        let got = reserve_slots(&mut fences, 1, 3, 7, 9).unwrap();
        assert_eq!(got, [(1, SlotRead::Unused), (2, SlotRead::Completed), (3, SlotRead::Unused)]);
        assert_eq!(fences, [0, 9, 9, 9]);
        // Round the ring.
        let got = reserve_slots(&mut fences, 3, 2, 9, 10).unwrap();
        assert_eq!(got, [(3, SlotRead::Completed), (0, SlotRead::Unused)]);
        assert_eq!(fences, [10, 9, 9, 10]);
        // More than the ring holds, or a lost device: none.
        assert_eq!(reserve_slots(&mut fences, 0, 5, 10, 11), None);
        assert_eq!(reserve_slots(&mut fences, 0, 1, u64::MAX, 11), None);
        assert_eq!(fences, [10, 9, 9, 10]);
        assert_eq!(reserve_slots(&mut fences, 0, 0, 10, 11), Some(Vec::new()));
    }

    /// Each list between its pair; a call that began at list `i` begins at `3 * i`, its first stamp.
    #[test]
    fn each_list_goes_between_its_pair() {
        let lists = vec![Some(10), None, Some(30)];
        let pairs = vec![[1, 2], [3, 4], [5, 6]];
        let all = interleave(lists, pairs);
        assert_eq!(all, [Some(1), Some(10), Some(2), Some(3), None, Some(4), Some(5), Some(30), Some(6)]);
        let cut = 2;
        assert_eq!(all[3 * cut], Some(5));
        assert_eq!(all[3 * cut + 1], Some(30));
        assert_eq!(*super::around(Some([1, 2]), 7), [Some(1), Some(7), Some(2)]);
        assert_eq!(*super::around(None, 7), [Some(7)]);
    }

    /// The kinds' line, as the reports read it: each kind with its milliseconds, then the lists read.
    #[test]
    fn the_kinds_line_names_each_kind() {
        let mut per_kind = [(0.0, 0.0); KINDS];
        per_kind[Kind::Title as usize] = (20.6, 120.0);
        per_kind[Kind::CopyWait as usize] = (2.0, 30.0);
        let line = kinds_text(&per_kind);
        assert!(
            line.starts_with(
                "the card's own stamps by list per frame: title 20.60 ms, preludes 0.00 ms, sends 0.00 ms, compares \
                 0.00 ms, own steps 0.00 ms, relay fetches 0.00 ms, present 0.00 ms, waits for the copy queue 2.00 ms, \
                 other 0.00 ms (lists read per frame: title 120.0, "
            ),
            "{line}"
        );
        assert!(line.ends_with("waits for the copy queue 30.0, other 0.0; VICTORY_CARD_SPANS=lists)"), "{line}");
        let line = gaps_text((1.5, 200.0), (3.25, 20.0), [240.0, 60.0, 40.0], 0.0);
        assert_eq!(
            line,
            "the card's own stamps between lists per frame: 1.50 ms between the lists of one call in 200.0 gaps, 3.25 \
             ms between the calls of a submission in 20.0 gaps; sent 240.0 lists in 60.0 ExecuteCommandLists calls \
             and 40.0 submissions; 0.0 pairs unwritten (VICTORY_CARD_SPANS=lists)"
        );
    }

    /// The log says once whether the copy queues are stamped.
    #[test]
    fn the_log_says_whether_copy_queues_stamp() {
        assert!(support_text(true).starts_with("copy queue timestamps: supported"));
        assert!(support_text(false).starts_with("copy queue timestamps: not supported"));
        assert!(support_text(false).contains("CopyQueueTimestampQueriesSupported"));
    }

    /// The steps on the card are ours whatever is sent; the rest is the present's while the present is sent,
    /// else the title's.
    #[test]
    fn a_run_is_the_titles_ours_or_the_presents() {
        assert_eq!(kind_of_run(true, false), Kind::Own);
        assert_eq!(kind_of_run(true, true), Kind::Own);
        assert_eq!(kind_of_run(false, true), Kind::Present);
        assert_eq!(kind_of_run(false, false), Kind::Title);
    }

    /// The direct queue's ring holds a pair for each list with `lists`; the rings of what is waited for one at a
    /// time are small; each copy queue has its name.
    #[test]
    fn each_ring_has_its_size_and_name() {
        assert_eq!(Line::Direct.pairs(false), 512);
        assert_eq!(Line::Direct.pairs(true), 2048);
        assert_eq!(Line::Uploads.pairs(true), 512);
        assert_eq!(Line::CopyBacks.pairs(true), 16);
        assert_eq!(Line::Uploads.copy_queue(), Some("uploads"));
        assert_eq!(Line::FetchesCopy.copy_queue(), Some("relay fetches"));
        assert_eq!(Line::Fetches.copy_queue(), None);
        assert_eq!(Line::Direct.copy_queue(), None);
    }
}
