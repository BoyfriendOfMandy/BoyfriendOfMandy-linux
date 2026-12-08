//! What goes up to copies in the card's memory goes up as it was when its
//! submission was prepared (`VICTORY_SEND_OWN`, on by default; `0`: as
//! before).
//!
//! The sends were copies out of the copies' CPU sides, which the card makes
//! when it comes to the submission. By then later submissions are prepared
//! (two frames of them with `VICTORY_RELAY`), and their refreshes have
//! written the same CPU sides: the earlier submission's shaders then read a
//! later one's bytes. For what the title's CPU writes that is as on the
//! console (it does not write what the card still reads). But the title's
//! own buffer copies are commands in its lists, and those are done by us
//! when a submission is prepared: "a value to a buffer, a draw that reads
//! it" in one submission and the same with another value in the next is
//! ordinary, and both draws read the second value.
//!
//! So each submission's bytes are taken out of the CPU sides into memory of
//! the submission's own when they are taken from the dirty lists, and the
//! card copies them from there. Runs of a few words, which a refresh that
//! sends only what changed makes many of, go as pairs of offset and value,
//! stored by one dispatch per copy; the others as a copy each.
//!
//! With copy sends (`VICTORY_COPY_SEND`, build plan part A2, `super::upq`)
//! some runs of bytes a title event made final go from that memory straight
//! into their card buffers on the copy queue ([`Own::straight`]), in the
//! same numbered send; [`Own::record`] leaves them out.

use super::*;
use crate::shadow::Shadow;

pub(super) fn own() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_OWN").is_none_or(|v| v != "0"))
}

/// Runs up to this many bytes go as pairs.
const SHORT: usize = 256;

/// Whether a run of `len` bytes at offset `at` of a copy goes as pairs.
fn short(at: usize, len: usize) -> bool {
    len <= SHORT && at.is_multiple_of(4) && len.is_multiple_of(4)
}

/// Whether a run of `len` bytes at offset `at` of a copy in the card's memory
/// is no copy command of its own, but pairs of one dispatch.
pub(crate) fn goes_as_words(at: usize, len: usize) -> bool {
    own() && short(at, len)
}

/// Whether the title's bytes that go in under flights' writes
/// (`Shadow::merge_under_writes`) go in by whole words
/// (`VICTORY_UNDER_WORDS=0`: by the bytes that changed, as before).
///
/// By bytes nearly every run (a float's three low bytes) was a copy command
/// of its own, and a submission with more than 4,096 of them stood until the
/// flights had landed: 4 to 14 ms of a steady frame (session play-1125-0203:
/// "more changed runs than a submission sends up"), for some 20 KB. Whole
/// words are pairs of one dispatch, and are not counted.
///
/// A word is taken to be the title's or the shaders', not shared: where the
/// title changed a byte of a word of which a flight's shader writes another
/// byte, that byte is as it was before the flight. The landing rests on the
/// same ([`crate::shadow::exact_back`]).
pub(crate) fn words_under() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| own() && std::env::var_os("VICTORY_UNDER_WORDS").is_none_or(|v| v != "0"))
}

const SCATTER: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), SRV(t0), UAV(u0)"
cbuffer Part : register(b0) { uint at; uint count; };
ByteAddressBuffer pairs : register(t0);
RWByteAddressBuffer card : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    uint2 p = pairs.Load2(at + id.x * 8u);
    card.Store(p.x, p.y);
}
"#;

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

fn pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = compile(SCATTER, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: the code lives through the calls; the root signature is
        // inside it.
        unsafe {
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code).ok()?;
            let pso: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            name(&pso, || "victory: changed words sent to the card".into());
            Some(Pass { root, pso })
        }
    })
    .as_ref()
}

/// Memory a submission's sends come from, mapped.
pub(super) struct Memory {
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
    /// Whether it lies in card memory the CPU maps ([`on_card`]), counted in
    /// [`ON_CARD`].
    on_card: bool,
}

// SAFETY: a D3D12 object (free-threaded) and its mapping, with one owner.
unsafe impl Send for Memory {}

impl Drop for Memory {
    fn drop(&mut self) {
        if self.on_card {
            ON_CARD.fetch_sub(self.size, Ordering::Relaxed);
        }
    }
}

/// Bytes alive of the memory sends come from that lies in card memory the
/// CPU maps ([`on_card`]): in submissions in the air, and kept for later
/// ones ([`kept`]).
static ON_CARD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`ON_CARD`], for the frame log (`super::mapped_card_bytes`).
pub(super) fn mapped_bytes() -> u64 {
    ON_CARD.load(Ordering::Relaxed)
}

/// What submissions that have run gave back.
static SPARE: Mutex<Vec<Memory>> = Mutex::new(Vec::new());

/// At most this much is kept (of the card's memory, with [`on_card`]).
fn kept() -> u64 {
    if on_card() { 256 << 20 } else { 768 << 20 }
}

/// Whether the memory lies in the card's memory, written by the CPU through
/// the bus (`VICTORY_SEND_BAR=1`): the copies on the card's drawing queue, which
/// nothing overlaps, then cross no bus. In a captured frame they took 5.4 ms of
/// the card's 30 (342 copies), and take 0.4 this way; but filling it takes the
/// submitting thread 8-9 ms a frame instead of 3 (73-93 MB, run card-3 against
/// card-1), so it is a loss while the card waits for that thread: off by
/// default. (That was measured on 2026-11-25, when the pairs were made on the
/// submitting thread and only long runs of more than 4 MiB a submission were
/// copied on other threads; since 041d0ee6 the fill is spread over the
/// helpers whenever there are pairs or 256 KiB of runs, and not measured
/// with this since. [`fill_beside`] also takes it off that thread while it
/// records the list.)
fn on_card() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_BAR").is_some_and(|v| v == "1"))
}

/// Whether a submission's bytes go into the memory they are sent from on the
/// helpers (`crate::land::each_under_beside`) while the submitting thread
/// records the list that sends them, the thread joining the helpers only
/// before the first thing that reads that memory is sent: the copy queue's
/// upload (`VICTORY_UPLOAD_QUEUE`) or the list (`VICTORY_SEND_FILL_BESIDE=1`;
/// off by default; `VICTORY_AB` can name it).
///
/// Off, [`take`] fills the memory before it returns, the submitting thread
/// taking part, as before. On, every piece of the fill goes to the helpers at
/// once (also those that went on the submitting thread alone: fewer than
/// 256 KiB of runs and no pairs), and the list is recorded meanwhile; what
/// the list and the upload read is whole before either is sent, and nothing
/// writes the CPU sides meanwhile (the thread that would, records). The same
/// bytes go to the same places (`a_fill_beside_puts_the_same_bytes_first`).
///
/// Why: the audit's section 4.2, better structure 3 ("send through the BAR
/// with the fill on the helper pools", slice 02 section 3.8), on
/// `send.rs:147-157`: through card memory the processor maps, the card's
/// copies took 0.4 ms of its 30 in place of 5.4, but the fill took the
/// submitting thread 8-9 ms a frame in place of 3 (M, tree: 73-93 MB a frame,
/// run card-3 against card-1; see [`on_card`]). What this gives the
/// submitting thread back is at most, per submission, the fill or the time it
/// records the list, the smaller of the two (D); neither is measured on its
/// own (the frame line's "taking them out of the CPU sides" is the first,
/// with the switch on the thread's time laying it out and waiting for it).
pub(super) fn fill_beside() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_SEND_FILL_BESIDE") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_FILL_BESIDE").is_some_and(|v| v == "1"))
}

/// Whether submission send buffers use CPU write-back (`L0`) memory instead of
/// write-combined upload memory (`VICTORY_SEND_WB=1`; off by default). Large
/// send buffers (16–64 MiB) can evict hotter CPU working sets from L3 when
/// write-back cached, so write-combined upload memory remains the default.
fn writeback() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_WB").is_some_and(|v| v == "1"))
}

fn memory(host: &Host, size: u64) -> Option<Memory> {
    {
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        let fit = spare.iter().enumerate().filter(|(_, m)| m.size >= size).min_by_key(|(_, m)| m.size).map(|(i, _)| i);
        if let Some(i) = fit {
            return Some(spare.swap_remove(i));
        }
    }
    // By doubles, so that the next of about this size finds it: what
    // submissions send differs from frame to frame.
    let size = size.max(8 << 20).next_power_of_two();
    let mapped = if on_card() { host.mapped_card_buffer(size, false) } else { None };
    let on_card = mapped.is_some();
    let (buffer, data) = match mapped {
        Some(made) => made,
        None => {
            let (b, d, _) = host.upload_buffer_maybe_wb(size, writeback())?;
            (b, d)
        }
    };
    name(&buffer, || "bytes a submission sends up".into());
    if on_card {
        ON_CARD.fetch_add(size, Ordering::Relaxed);
    }
    Some(Memory {
        buffer,
        data: data as usize,
        size,
        on_card,
    })
}

/// The submission has run.
pub(super) fn give_back(memory: Memory) {
    let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
    spare.push(memory);
    spare.sort_by_key(|m| std::cmp::Reverse(m.size));
    while spare.iter().map(|m| m.size).sum::<u64>() > kept() {
        spare.remove(0);
    }
}

/// Since the last frame-rate line: bytes copied, runs copied, words stored,
/// microseconds of taking them out of the CPU sides (with [`fill_beside`],
/// the submitting thread's: laying them out, and waiting for the helpers).
pub(super) static STATS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// One copy's sends: ranges copied (offset in the copy, in the memory,
/// bytes), and its pairs (where in the memory, how many).
struct Copy {
    runs: Vec<(usize, u64, usize)>,
    pairs: (u64, u32),
}

/// Where a submission's bytes are taken to.
pub(super) struct Own {
    memory: Memory,
    copies: Vec<Copy>,
    used: u64,
    /// Per copy, which of its runs went straight into its card buffer on the
    /// copy queue ([`Own::straight`]); empty: none did.
    straight: std::cell::RefCell<Vec<Vec<bool>>>,
}

/// Runs whose pairs are one piece of work.
const RUNS_AT_A_TIME: usize = 4096;

/// Target byte size per parallel copy task into upload memory.
const COPY_TASK_BYTES: usize = 128 << 10;
/// Minimum total long-run copy bytes to parallelize when there is no scatter work.
const PARALLEL_COPY_MIN_BYTES: u64 = 256 << 10;

/// Slices large copy runs into [`COPY_TASK_BYTES`] pieces and packs smaller runs
/// into contiguous task ranges `(piece_start, piece_end)` of ~[`COPY_TASK_BYTES`]
/// so parallel workers fill upload memory concurrently without fine-grained
/// claiming overhead.
fn pack_copy_tasks(moves: &[(usize, usize, usize)]) -> (Vec<(usize, usize, usize)>, Vec<(usize, usize)>) {
    let mut pieces = Vec::with_capacity(moves.len());
    let mut tasks = Vec::new();
    let mut task_start = 0usize;
    let mut task_bytes = 0usize;
    for &(mut from, mut to, mut len) in moves {
        while len > COPY_TASK_BYTES {
            if task_bytes > 0 {
                tasks.push((task_start, pieces.len()));
                task_start = pieces.len();
                task_bytes = 0;
            }
            pieces.push((from, to, COPY_TASK_BYTES));
            tasks.push((task_start, pieces.len()));
            task_start = pieces.len();
            from += COPY_TASK_BYTES;
            to += COPY_TASK_BYTES;
            len -= COPY_TASK_BYTES;
        }
        if len > 0 {
            if task_bytes > 0 && task_bytes + len > COPY_TASK_BYTES {
                tasks.push((task_start, pieces.len()));
                task_start = pieces.len();
                task_bytes = 0;
            }
            pieces.push((from, to, len));
            task_bytes += len;
        }
    }
    if task_start < pieces.len() {
        tasks.push((task_start, pieces.len()));
    }
    (pieces, tasks)
}

/// Where a submission's sends lie in the memory they are sent from: each
/// copy's runs and pairs (`ranges`: what each copy sends), the bytes in all,
/// the bytes of the runs and the words of the pairs.
fn place<'a>(ranges: impl Iterator<Item = &'a [(usize, usize)]>) -> (Vec<Copy>, u64, u64, u64) {
    // Runs of whole words of the copy: only those are pairs. (A byte beside
    // them in a word may be the card's.)
    let short = |&(a, b): &(usize, usize)| short(a, b - a);
    let mut at = 0u64;
    let mut copies = Vec::with_capacity(ranges.size_hint().0);
    let mut total_run_bytes = 0u64;
    let mut total_pair_words = 0u64;
    for ranges in ranges {
        let mut runs = Vec::new();
        for &(a, b) in ranges.iter().filter(|r| !short(r)) {
            runs.push((a, at, b - a));
            total_run_bytes += (b - a) as u64;
            at += ((b - a) as u64).next_multiple_of(16);
        }
        let words: usize = ranges.iter().filter(|r| short(r)).map(|r| (r.1 - r.0) / 4).sum();
        total_pair_words += words as u64;
        copies.push(Copy { runs, pairs: (at, words as u32) });
        at += (words as u64 * 8).next_multiple_of(16);
    }
    (copies, at, total_run_bytes, total_pair_words)
}

/// What [`take`] moves into the memory, worked out before a byte moves.
struct Fill<'a> {
    /// The runs that are copies: from (in a CPU side), to (in the memory),
    /// bytes.
    moves: Vec<(usize, usize, usize)>,
    /// Pieces of pair work: a CPU side, its ranges (some of them), where
    /// their pairs go.
    work: Vec<(usize, &'a [(usize, usize)], usize)>,
    total_run_bytes: u64,
    total_pair_words: u64,
}

impl<'a> Fill<'a> {
    /// `sources`: each copy's CPU side (its mapping's address) and what it
    /// sends, in the order of `copies` ([`place`]); `data`: the memory's
    /// mapping.
    fn new(
        sources: impl Iterator<Item = (usize, &'a [(usize, usize)])>,
        copies: &[Copy],
        data: usize,
        total_run_bytes: u64,
        total_pair_words: u64,
    ) -> Fill<'a> {
        let short = |&(a, b): &(usize, usize)| short(a, b - a);
        let mut moves: Vec<(usize, usize, usize)> = Vec::new();
        let mut work: Vec<(usize, &[(usize, usize)], usize)> = Vec::new();
        for ((from, ranges), copy) in sources.zip(copies) {
            moves.extend(copy.runs.iter().map(|&(a, to, n)| (from + a, data + to as usize, n)));
            // (80,000 runs of some words a frame: in pieces of work.)
            let mut to = data + copy.pairs.0 as usize;
            for ranges in ranges.chunks(RUNS_AT_A_TIME) {
                let words: usize = ranges.iter().filter(|r| short(r)).map(|r| (r.1 - r.0) / 4).sum();
                if words > 0 {
                    work.push((from, ranges, to));
                    to += words * 8;
                }
            }
        }
        Fill { moves, work, total_run_bytes, total_pair_words }
    }

    /// The pairs of piece of work `i`.
    fn scatter(&self, i: usize) {
        let short = |&(a, b): &(usize, usize)| short(a, b - a);
        let (from, ranges, to) = self.work[i];
        let mut to = to as *mut [u32; 2];
        for &(a, b) in ranges.iter().filter(|r| short(r)) {
            for offset in (a..b).step_by(4) {
                // SAFETY: inside the copy's mapping (its CPU side, which
                // the thread that asked, and waits, alone writes in these
                // ranges) and inside the memory, which has room for every
                // pair, a piece of work's behind the last one's.
                unsafe {
                    let word = ((from + offset) as *const u32).read_unaligned();
                    to.write([offset as u32, word]);
                    to = to.add(1);
                }
            }
        }
    }

    /// Piece `i` of all the work: the pieces of pair work, then the runs in
    /// pieces of about [`COPY_TASK_BYTES`] (`copy_pieces`, `copy_tasks`:
    /// [`pack_copy_tasks`]).
    fn piece(&self, copy_pieces: &[(usize, usize, usize)], copy_tasks: &[(usize, usize)], i: usize) {
        if i < self.work.len() {
            self.scatter(i);
        } else {
            let (lo, hi) = copy_tasks[i - self.work.len()];
            for &(from, to, len) in &copy_pieces[lo..hi] {
                // SAFETY: disjoint non-overlapping destination slices in
                // `memory.data` and read-only CPU-side source mappings.
                unsafe { std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, len) };
            }
        }
    }

    /// Moves it all, on this thread and the helpers, and returns when it is
    /// in the memory.
    fn run(&self) {
        let parallelize_copies =
            !self.moves.is_empty() && (!self.work.is_empty() || self.total_run_bytes >= PARALLEL_COPY_MIN_BYTES);
        if parallelize_copies {
            let (copy_pieces, copy_tasks) = pack_copy_tasks(&self.moves);
            let total_tasks = self.work.len() + copy_tasks.len();
            let one = |i: usize| self.piece(&copy_pieces, &copy_tasks, i);
            if total_tasks > 1 {
                crate::land::each_under(total_tasks, &one);
            } else if total_tasks == 1 {
                one(0);
            }
        } else {
            if !self.work.is_empty() {
                if self.work.len() > 1 {
                    crate::land::each_under(self.work.len(), &|i| self.scatter(i));
                } else {
                    self.scatter(0);
                }
            }
            for &(from, to, len) in &self.moves {
                // SAFETY: inside the CPU-side mapping and `memory.data`.
                unsafe { std::ptr::copy_nonoverlapping(from as *const u8, to as *mut u8, len) };
            }
        }
    }

    /// Moves it all on the helpers while `beside` runs on this thread
    /// ([`fill_beside`]). `beside` is handed a function that returns once it
    /// is all in the memory (this thread joins the helpers in it); it is
    /// called again when `beside` returns, so that it is all there when this
    /// returns too.
    fn run_beside<R>(&self, beside: impl FnOnce(&dyn Fn()) -> R) -> R {
        let (copy_pieces, copy_tasks) = pack_copy_tasks(&self.moves);
        let total_tasks = self.work.len() + copy_tasks.len();
        crate::land::each_under_beside(total_tasks, &|i| self.piece(&copy_pieces, &copy_tasks, i), beside)
    }

    /// Counted in [`STATS`]: `spent`, the submitting thread's time.
    fn count(&self, spent: std::time::Duration) {
        STATS[0].fetch_add(self.total_run_bytes, Ordering::Relaxed);
        STATS[1].fetch_add(self.moves.len() as u64, Ordering::Relaxed);
        STATS[2].fetch_add(self.total_pair_words, Ordering::Relaxed);
        STATS[3].fetch_add(spent.as_micros() as u64, Ordering::Relaxed);
    }
}

/// What [`take`] does before it moves a byte: where everything goes, and the
/// memory it goes to.
fn prepare<'a>(host: &Host, dirty: &'a [(std::sync::Arc<Shadow>, Vec<(usize, usize)>)]) -> Option<(Own, Fill<'a>)> {
    pass(host)?;
    let (copies, at, total_run_bytes, total_pair_words) = place(dirty.iter().map(|(_, ranges)| ranges.as_slice()));
    if at == 0 {
        return None;
    }
    let memory = memory(host, at)?;
    let sources = dirty.iter().map(|(shadow, ranges)| (shadow.card_data() as usize, ranges.as_slice()));
    let fill = Fill::new(sources, &copies, memory.data, total_run_bytes, total_pair_words);
    Some((Own { memory, copies, used: at, straight: Default::default() }, fill))
}

/// Takes what `dirty` sends up out of the CPU sides.
pub(super) fn take(host: &Host, dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)]) -> Option<Own> {
    let began = std::time::Instant::now();
    let (own, fill) = prepare(host, dirty)?;
    fill.run();
    fill.count(began.elapsed());
    #[cfg(feature = "diagnostics")]
    crate::re_mem::sent(dirty, began);
    Some(own)
}

/// [`take`], with the bytes moved on the helpers while `beside` runs on this
/// thread ([`fill_beside`]). `beside` is handed what `take` gives and a
/// function that returns once every byte is in the memory, to be called
/// before anything that reads the memory is sent. When this returns, every
/// byte is there, whether `beside` called it or not.
pub(super) fn take_beside<R>(
    host: &Host,
    dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
    beside: impl FnOnce(Option<&Own>, &dyn Fn()) -> R,
) -> (Option<Own>, R) {
    let began = std::time::Instant::now();
    let Some((own, fill)) = prepare(host, dirty) else {
        return (None, beside(None, &|| {}));
    };
    let laid_out = began.elapsed();
    let waited = std::cell::Cell::new(std::time::Duration::ZERO);
    let done = fill.run_beside(|join| {
        beside(Some(&own), &|| {
            let from = std::time::Instant::now();
            join();
            waited.set(waited.get() + from.elapsed());
        })
    });
    let spent = laid_out + waited.get();
    fill.count(spent);
    #[cfg(feature = "diagnostics")]
    crate::re_mem::sent(dirty, std::time::Instant::now().checked_sub(spent).unwrap_or(began));
    (Some(own), done)
}

impl Own {
    /// Used extent, including the packed scatter pairs, for the copy queue.
    pub(super) fn source(&self) -> (&ID3D12Resource, u64) {
        (&self.memory.buffer, self.used)
    }

    /// Copy sends (part A2): the runs `go` lets go straight into their
    /// copies' card buffers on the copy queue (`go` is asked with the copy
    /// and the run's offsets in it), as copies for `upq::send`;
    /// [`Own::record`] leaves them out. Pairs never go so: a copy queue runs
    /// no shader. `dirty` is what the memory was taken for ([`take`]).
    pub(super) fn straight(
        &self,
        dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
        go: impl Fn(&Shadow, usize, usize) -> bool,
    ) -> Vec<upq::Straight> {
        let mut out = Vec::new();
        let marks = dirty
            .iter()
            .zip(&self.copies)
            .map(|((shadow, _), copy)| {
                copy.runs
                    .iter()
                    .map(|&(a, from, n)| {
                        let straight = go(shadow, a, a + n);
                        if straight {
                            out.push(upq::Straight { to: shadow.buffer.clone(), at: a as u64, from, len: n as u64 });
                        }
                        straight
                    })
                    .collect()
            })
            .collect();
        *self.straight.borrow_mut() = marks;
        out
    }

    /// Whether run `run` of copy `copy` went straight in ([`Own::straight`]).
    fn went_straight(&self, copy: usize, run: usize) -> bool {
        self.straight.borrow().get(copy).and_then(|c| c.get(run)).copied().unwrap_or(false)
    }

    /// Whether anything is left for the direct queue: a run that did not go
    /// straight in, or pairs.
    pub(super) fn staged_left(&self) -> bool {
        let left = |(i, c): (usize, &Copy)| c.pairs.1 > 0 || (0..c.runs.len()).any(|j| !self.went_straight(i, j));
        self.copies.iter().enumerate().any(left)
    }

    /// The copy queue did not take the runs that were to go straight in:
    /// they are recorded with the rest.
    pub(super) fn unstraight(&self) {
        self.straight.borrow_mut().clear();
    }

    /// What the sends write at the submission's place on the direct queue,
    /// all but what went straight in ([`Own::straight`]): as (the copy's
    /// address, title from, title to), for the copy sends' rule.
    pub(super) fn staged(&self, dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)]) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for (i, (shadow, ranges)) in dirty.iter().enumerate() {
            let (key, start) = (std::sync::Arc::as_ptr(shadow) as usize, shadow.span().0 as usize);
            // (The runs are the ranges that are no pairs, in order: [`place`].)
            let mut run = 0;
            for &(a, b) in ranges {
                if !short(a, b - a) {
                    run += 1;
                    if self.went_straight(i, run - 1) {
                        continue;
                    }
                }
                out.push((key, start + a, start + b));
            }
        }
        out
    }

    /// Records the sends into `list`; the copies that `looked` says are in
    /// `COPY_DEST`, the others in the common state. Those with a "before" are
    /// left readable by compute shaders. The pass's pipeline and raw root
    /// views are noted in `binds` (the hang report, `crate::hang`).
    ///
    /// # Safety
    /// An open list of ours, whose compute state is set anew behind this.
    pub(super) unsafe fn record(
        &self,
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
        looked: impl Fn(&Shadow) -> bool,
        from: Option<&ID3D12Resource>,
        binds: &crate::hang::Binds,
    ) {
        let source = from.unwrap_or(&self.memory.buffer);
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let dest = D3D12_RESOURCE_STATE_COPY_DEST;
        let (mut first, mut last) = (Vec::new(), Vec::new());
        for (i, ((shadow, _), copy)) in dirty.iter().zip(&self.copies).enumerate() {
            // (Those that went straight in are on the card already.)
            let mut runs = 0;
            for (j, &(a, from, n)) in copy.runs.iter().enumerate() {
                if self.went_straight(i, j) {
                    continue;
                }
                runs += 1;
                // SAFETY: the caller's; live buffers, ranges inside them.
                unsafe { list.CopyBufferRegion(&shadow.buffer, a as u64, source, from, n as u64) };
            }
            let mut state = (looked(shadow) || runs > 0).then_some(dest);
            if copy.pairs.1 > 0 {
                if let Some(was) = state {
                    first.push(transition(&shadow.buffer, was, write));
                }
                state = Some(write);
            }
            let hashed = shadow.card_has_before();
            if let Some(was) = state
                && hashed
                && (runs > 0 || copy.pairs.1 > 0)
            {
                last.push(transition(&shadow.buffer, was, read));
            }
        }
        // SAFETY: the caller's; live objects.
        unsafe {
            if !first.is_empty() {
                list.ResourceBarrier(&first);
            }
            if let Some(pass) = pass(host)
                && self.copies.iter().any(|c| c.pairs.1 > 0)
            {
                list.SetComputeRootSignature(&pass.root);
                list.SetPipelineState(&pass.pso);
                let source_gpu = source.GetGPUVirtualAddress();
                list.SetComputeRootShaderResourceView(1, source_gpu);
                binds.ours("changed words sent");
                binds.raw(crate::hang::Tag::of("changed words"), source_gpu, 0);
                for ((shadow, _), copy) in dirty.iter().zip(&self.copies).filter(|(_, c)| c.pairs.1 > 0) {
                    let copy_gpu = shadow.buffer_gpu();
                    list.SetComputeRootUnorderedAccessView(2, copy_gpu);
                    binds.raw(crate::hang::Tag::of("changed words' copy"), copy_gpu, 0);
                    const MOST: u32 = 64 * D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
                    let (at, words) = copy.pairs;
                    let mut done = 0;
                    while done < words {
                        let n = (words - done).min(MOST);
                        let constants = [at as u32 + done * 8, n];
                        list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                        list.Dispatch(n.div_ceil(64), 1, 1);
                        done += n;
                    }
                }
            }
            if !last.is_empty() {
                list.ResourceBarrier(&last);
            }
        }
    }

    /// The memory, to be kept until the submission has run.
    pub(super) fn memory(self) -> Memory {
        self.memory
    }
}

#[cfg(test)]
mod tests {
    use super::{COPY_TASK_BYTES, Fill, pack_copy_tasks, place};

    struct Random(u64);

    impl Random {
        fn next(&mut self) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 8) as usize
        }
    }

    /// What a refresh finds a copy sends: ranges in order, apart, of every
    /// kind `place` tells apart (whole words of up to 256 bytes go as pairs;
    /// the others, and longer ones, as runs; some of several pieces).
    fn ranges(random: &mut Random, len: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut at = random.next() % 64;
        while at < len {
            let bytes = match random.next() % 6 {
                0 => 4 * (1 + random.next() % 64),
                1 => 4 * (1 + random.next() % 8),
                2 => 1 + random.next() % 300,
                3 => 257 + random.next() % 4096,
                4 => (128 << 10) + random.next() % (200 << 10),
                _ => 4,
            };
            let start = if random.next().is_multiple_of(3) { at } else { at.next_multiple_of(4) };
            let end = (start + bytes).min(len);
            if start < end {
                out.push((start, end));
            }
            at = end + 1 + random.next() % 2048;
        }
        out
    }

    /// The bytes at `data`, `len` of them.
    fn bytes(data: usize, len: usize) -> Vec<u8> {
        // SAFETY: the caller's memory, written by nothing now.
        unsafe { std::slice::from_raw_parts(data as *const u8, len) }.to_vec()
    }

    /// With the fill beside the list, the memory holds the same bytes as
    /// with the fill before it, and holds them when the list is sent (the
    /// function `beside` is handed has returned), or when `beside` returns if
    /// it did not call that; and they are what the list copies from: each
    /// run's bytes where its copy command reads them, each pair the offset and
    /// the word there.
    #[test]
    fn a_fill_beside_puts_the_same_bytes_first() {
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        for round in 0..24usize {
            let sides: Vec<Vec<u8>> = (0..1 + round % 5)
                .map(|c| (0..(1usize << 20) + c * 4099).map(|i| (i.wrapping_mul(31) ^ (c * 77 + round)) as u8).collect())
                .collect();
            let sent: Vec<Vec<(usize, usize)>> = sides.iter().map(|side| ranges(&mut random, side.len())).collect();
            let (copies, at, run_bytes, pair_words) = place(sent.iter().map(Vec::as_slice));
            let words = (at as usize).div_ceil(8);
            // (Pairs are stored as two words: the memory is aligned as its mapping is.)
            let mut before = vec![0u64; words];
            let mut beside = vec![0u64; words];
            let (before_at, beside_at) = (before.as_mut_ptr() as usize, beside.as_mut_ptr() as usize);
            let sources = || sides.iter().zip(&sent).map(|(side, ranges)| (side.as_ptr() as usize, ranges.as_slice()));
            Fill::new(sources(), &copies, before_at, run_bytes, pair_words).run();
            let fill = Fill::new(sources(), &copies, beside_at, run_bytes, pair_words);
            let joined = round % 2 == 0;
            let at_send = fill.run_beside(|filled| {
                // (The list is recorded here; it does not read the memory.)
                joined.then(|| {
                    filled();
                    bytes(beside_at, at as usize)
                })
            });
            let whole = bytes(before_at, at as usize);
            assert_eq!(bytes(beside_at, at as usize), whole, "round {round}");
            if let Some(at_send) = at_send {
                assert_eq!(at_send, whole, "round {round}: not whole when the list was sent");
            }
            // What the list's copy commands and the pass read.
            for ((side, ranges), copy) in sides.iter().zip(&sent).zip(&copies) {
                for &(a, to, n) in &copy.runs {
                    assert_eq!(&whole[to as usize..to as usize + n], &side[a..a + n]);
                }
                let pairs: Vec<u8> = ranges
                    .iter()
                    .filter(|&&(a, b)| super::short(a, b - a))
                    .flat_map(|&(a, b)| (a..b).step_by(4))
                    .flat_map(|offset| {
                        let word = u32::from_le_bytes(side[offset..offset + 4].try_into().unwrap());
                        [(offset as u32).to_le_bytes(), word.to_le_bytes()].concat()
                    })
                    .collect();
                let from = copy.pairs.0 as usize;
                assert_eq!(&whole[from..from + pairs.len()], &pairs[..]);
                assert_eq!(pairs.len(), copy.pairs.1 as usize * 8);
            }
            drop((before, beside));
        }
    }

    #[test]
    fn pack_copy_tasks_splits_large_and_groups_small() {
        let moves = vec![
            (0x1000, 0x2000, 4096),
            (0x3000, 0x4000, 8192),
            (0x10_0000, 0x20_0000, COPY_TASK_BYTES * 2 + 5000),
            (0x90_0000, 0xa0_0000, 1024),
        ];
        let (pieces, tasks) = pack_copy_tasks(&moves);
        assert!(tasks.len() >= 3);
        let mut covered = 0usize;
        let mut reconstructed = Vec::new();
        for &(lo, hi) in &tasks {
            assert!(lo < hi);
            assert_eq!(lo, covered);
            covered = hi;
            for &p in &pieces[lo..hi] {
                reconstructed.push(p);
            }
        }
        assert_eq!(covered, pieces.len());
        let expected_bytes: usize = moves.iter().map(|m| m.2).sum();
        let actual_bytes: usize = reconstructed.iter().map(|m| m.2).sum();
        assert_eq!(actual_bytes, expected_bytes);
        // Verify contiguous reconstruction of the large split move
        assert_eq!(reconstructed[2], (0x10_0000, 0x20_0000, COPY_TASK_BYTES));
        assert_eq!(reconstructed[3], (0x10_0000 + COPY_TASK_BYTES, 0x20_0000 + COPY_TASK_BYTES, COPY_TASK_BYTES));
        assert_eq!(reconstructed[4], (0x10_0000 + COPY_TASK_BYTES * 2, 0x20_0000 + COPY_TASK_BYTES * 2, 5000));
    }

    #[test]
    fn pack_copy_tasks_handles_empty_exact_and_zero_length() {
        let (pieces, tasks) = pack_copy_tasks(&[]);
        assert!(pieces.is_empty());
        assert!(tasks.is_empty());

        let (pieces, tasks) = pack_copy_tasks(&[(0x1000, 0x2000, 0), (0x3000, 0x4000, 0)]);
        assert!(pieces.is_empty());
        assert!(tasks.is_empty());

        let (pieces, tasks) = pack_copy_tasks(&[
            (0x1000, 0x2000, 0),
            (0x10_0000, 0x20_0000, COPY_TASK_BYTES),
            (0x30_0000, 0x40_0000, 0),
        ]);
        assert_eq!(pieces, vec![(0x10_0000, 0x20_0000, COPY_TASK_BYTES)]);
        assert_eq!(tasks, vec![(0, 1)]);
    }
}
