//! `VICTORY_ROOT_REACH=1` (diagnostics builds, off by default; a switch of the translator,
//! `victory_shader::emit::root_reach_on`): how far each program reads each root view, against
//! the window the layer refreshes for that view. Every load a translated program makes through a
//! root SRV or UAV records, once a host wave, the furthest byte past the view's start it read and
//! how far past the end of the view the host bound (`victory-shader`'s `emit/lower/reach.rs`), in
//! the program's block of a record of ours (`u<SLOT_REACH>`). Each draw notes here the window
//! the layer refreshed for each such view ([`bound`]). About once a second a thread of its own
//! reads the record and logs one line ([`line`]): for the heaviest (program, root parameter)
//! pairs, the reach, the windows, whether a read went past its view (a correctness finding:
//! reads there gave zeros), and how much of the window was never read.
//!
//! Why (the independent audit of 2026-12-05, section 4.2, and its open question 9): about 9.6
//! MiB a frame of texture bytes are copied into window copies that no view may read (M,
//! `notes/TRACKING-COSTS.md:95-109`), because a root view has no length and its refresh runs to
//! the end of its window, a 4 MiB cell and 2 MiB of reach (`shadow.rs:7652`, `unsized_window`;
//! `draw.rs:2066`, `root_view`). An end per draw was declined for want of a count or stride the
//! layer can see; this measures what such an end could be first.
//!
//! The record's layout: [`BLOCKS`] blocks of `REACH_BLOCK_BYTES` (512) bytes, one a program
//! (by its container's hash, [`block`]); in a block, title root parameter `p` (below 64) has dword
//! `2p`, the furthest byte past the view's start a load read (in the view's bytes as bound: a
//! root UAV's begins up to 15 bytes before the title's address), and dword `2p + 1`, the most a
//! read went past the end of the view the host bound (0: never). Both only grow, since the start
//! (atomic maximums; nothing here clears them, so no maximum is lost to a race). Block 0 takes
//! what the programs past [`BLOCKS`] write and is never read. The record lies in card memory
//! the processor maps where there is some: every wave of a program reads it, and a buffer of
//! that kind in PC memory once took card time from 3 ms to 200 ms a frame (`sampled.rs:62`).
//!
//! What it costs (D, from the code): in each translated load through a root view, about eight
//! instructions a lane, two wave maximums, a first-lane test and one read of the record by the
//! first lane, and an atomic only for a value above the recorded one (`lower/reach.rs`); here,
//! per draw and root view, a lookup of the view's copy (`crate::shadow::find`, the same as the
//! bind's) and four atomic adds or compares; once a second, one read across the bus for each
//! (program, root view) pair, on a thread of its own (about 0.6 us each, D from 512 KiB read in
//! 20 ms, M, `sampled.rs` `PARTS`: a few ms for thousands of pairs). The translation changes, so
//! the shader cache keys on the switch: turning it on translates every program again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use victory_shader::emit::{REACH_BLOCK_BYTES, REACH_SLOTS};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Programs the record has a block for, block 0 the sink: 1 MiB of card memory (D).
pub(crate) const BLOCKS: u32 = 2048;

/// Dwords of a block.
const BLOCK_DWORDS: usize = REACH_BLOCK_BYTES as usize / 4;

/// How often the record is read and a line is logged.
const EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// The (program, root parameter) pairs a line names.
const HEAVIEST: usize = 8;

struct Record {
    _buffer: ID3D12Resource,
    /// The buffer's mapping: [`BLOCKS`] blocks of `REACH_BLOCK_BYTES`.
    data: *mut u32,
    gpu: u64,
}

// SAFETY: the mapping lives as long as the buffer, which lives as long as the process; its
// dwords are only read here, by volatile reads, and written by the card.
unsafe impl Send for Record {}
// SAFETY: as above.
unsafe impl Sync for Record {}

static RECORD: OnceLock<Option<Record>> = OnceLock::new();

/// The record's bytes if it lies in card memory the processor maps, else 0: for the frame log
/// (`crate::host::mapped_card_bytes`). Kept for the run.
static IN_CARD: AtomicU64 = AtomicU64::new(0);

/// [`IN_CARD`].
pub(crate) fn mapped_bytes() -> u64 {
    IN_CARD.load(Relaxed)
}

/// What the layer bound of one root view of one program in the current window ([`bound`]).
struct Bound {
    /// Binds, the windows' bytes summed, the least and the most.
    binds: AtomicU64,
    bytes: AtomicU64,
    least: AtomicU64,
    most: AtomicU64,
    /// Whether a read past its view was said (once a pair).
    said: AtomicBool,
}

impl Bound {
    fn new() -> Bound {
        Bound {
            binds: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            least: AtomicU64::new(u64::MAX),
            most: AtomicU64::new(0),
            said: AtomicBool::new(false),
        }
    }

    /// A bind of a window of `window` bytes.
    fn note(&self, window: u64) {
        self.binds.fetch_add(1, Relaxed);
        self.bytes.fetch_add(window, Relaxed);
        // (read first: most binds change neither)
        if self.least.load(Relaxed) > window {
            self.least.fetch_min(window, Relaxed);
        }
        if self.most.load(Relaxed) < window {
            self.most.fetch_max(window, Relaxed);
        }
    }

    /// The window's counts, which start again: binds, bytes, least, most.
    fn take(&self) -> [u64; 4] {
        [
            self.binds.swap(0, Relaxed),
            self.bytes.swap(0, Relaxed),
            self.least.swap(u64::MAX, Relaxed),
            self.most.swap(0, Relaxed),
        ]
    }
}

/// A program with a block of the record.
struct Program {
    /// Its stage and container hash, as the layer's other lines name it.
    stage: &'static str,
    hash: String,
    /// Its root views the record has places for: the title root parameter, and whether it is
    /// a UAV; with what was bound of each.
    views: Vec<(u8, bool)>,
    bound: Box<[Bound]>,
}

impl Program {
    fn new(stage: &'static str, hash: &str, srvs: &[u8], uavs: &[u8]) -> Program {
        use victory_shader::emit::{SLOT_FAULTS, SLOT_MEET, SLOT_MEMORY, SLOT_REACH, SLOT_SAMPLED, SLOT_STRIDES, SLOT_TABLE_STRIDES};
        let ours = [SLOT_STRIDES, SLOT_TABLE_STRIDES, SLOT_MEMORY, SLOT_FAULTS, SLOT_SAMPLED, SLOT_MEET, SLOT_REACH];
        let views: Vec<(u8, bool)> = srvs
            .iter()
            .map(|&s| (s, false))
            .chain(uavs.iter().map(|&s| (s, true)))
            .filter(|&(s, _)| s < REACH_SLOTS && !ours.contains(&s))
            .collect();
        Program { stage, hash: hash.to_owned(), bound: views.iter().map(|_| Bound::new()).collect(), views }
    }
}

/// The programs with a block, by block (0: none).
fn programs() -> &'static [OnceLock<Program>] {
    static ALL: OnceLock<Box<[OnceLock<Program>]>> = OnceLock::new();
    ALL.get_or_init(|| (0..BLOCKS).map(|_| OnceLock::new()).collect())
}

/// Blocks given, by program hash; and the next block.
static BLOCK_OF: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

/// The block of the record a program writes, for a pipeline stage whose translation has
/// `u<SLOT_REACH>`: its own (one per container hash; all stages of it share it), or 0 past
/// [`BLOCKS`] programs. `srvs` and `uavs` are its translation's root views.
pub(crate) fn block(stage: &'static str, hash: &str, srvs: &[u8], uavs: &[u8]) -> u32 {
    let mut by_hash = BLOCK_OF.lock().unwrap_or_else(|e| e.into_inner());
    let by_hash = by_hash.get_or_insert_with(HashMap::new);
    if let Some(&b) = by_hash.get(hash) {
        return b;
    }
    let b = NEXT.load(Relaxed);
    if b >= BLOCKS {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!("root-view reach (VICTORY_ROOT_REACH=1): more than {} programs; the others are not recorded", BLOCKS - 1)
        });
        return 0;
    }
    let _ = programs()[b as usize].set(Program::new(stage, hash, srvs, uavs));
    NEXT.store(b + 1, Relaxed);
    by_hash.insert(hash.to_owned(), b);
    b
}

/// The record, made at its first use with its reader ([`read_each_second`]).
fn record() -> Option<&'static Record> {
    RECORD
        .get_or_init(|| {
            if !victory_shader::emit::root_reach_on() {
                return None;
            }
            let host = crate::host::host()?;
            let bytes = u64::from(BLOCKS) * u64::from(REACH_BLOCK_BYTES);
            // In the card's memory where the processor can map it: every wave of a program
            // reads it (`sampled.rs`, the same for its marks).
            let card = host.mapped_card_buffer(bytes, true);
            let in_card = card.is_some();
            let (buffer, data) = match card {
                Some(made) => made,
                None => host.shared_buffer(bytes)?,
            };
            if in_card {
                IN_CARD.store(bytes, Relaxed);
            }
            crate::host::name(&buffer, || "how far programs read their root views".into());
            // SAFETY: a fresh mapping of at least that many bytes; a live buffer.
            let gpu = unsafe {
                std::ptr::write_bytes(data, 0, bytes as usize);
                buffer.GetGPUVirtualAddress()
            };
            tracing::info!(
                in_card,
                "how far programs read their root views is recorded (VICTORY_ROOT_REACH=1), a line a second{}",
                if in_card { "" } else { "; no card memory the CPU maps here, so in the PC's: slow" }
            );
            let made = std::thread::Builder::new().name("victory-root-reach".into()).spawn(read_each_second);
            if let Err(e) = made {
                tracing::warn!(error = %e, "root-view reach: no thread to read it");
            }
            Some(Record { _buffer: buffer, data: data.cast(), gpu })
        })
        .as_ref()
}

/// The GPU address of `block` of the record, for a stage whose translation has `u<SLOT_REACH>`.
pub(crate) fn gpu(block: u32) -> Option<u64> {
    let r = record()?;
    Some(r.gpu + u64::from(block.min(BLOCKS - 1)) * u64::from(REACH_BLOCK_BYTES))
}

/// A draw of a stage writing `block` ([`block`]; 0: none) bound title root parameter `slot`
/// as a root SRV or UAV with the layer refreshing `window` bytes of it (from the view's
/// address; 0 for a view of nothing), which is computed only then.
pub(crate) fn bound(block: u32, slot: u8, window: impl FnOnce() -> u64) {
    if block == 0 {
        return;
    }
    let Some(p) = programs().get(block as usize).and_then(OnceLock::get) else {
        return;
    };
    if let Some(k) = p.views.iter().position(|v| v.0 == slot) {
        p.bound[k].note(window());
    }
}

/// The bytes the layer refreshes of a root view at `address`, `limit` at most: all that is
/// left of the copy holding it (`draw.rs` `root_view`, `root_srv_table`, `root_uav`).
pub(crate) fn window(address: u64, limit: u64) -> u64 {
    crate::shadow::find(address, 1).map_or(0, |s| s.left(address).min(limit))
}

/// One root view of one program, as read for a window ([`gather`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pair<'a> {
    /// Its program's block, and its place among the program's views.
    block: u32,
    view: usize,
    stage: &'a str,
    hash: &'a str,
    slot: u8,
    uav: bool,
    /// From the record, since the start: the furthest byte past the view's start a load read,
    /// and the most a read went past the view's end (0: never).
    reach: u32,
    past: u32,
    /// In the window ([`Bound::take`]): binds, the windows' bytes summed, the least, the most.
    binds: u64,
    bytes: u64,
    least: u64,
    most: u64,
}

/// The pairs of `blocks` (block, program), `read` giving a block's dwords `2p` and `2p + 1`
/// for title root parameter `p`; their window counts are taken.
fn gather<'a>(blocks: impl Iterator<Item = (u32, &'a Program)>, read: impl Fn(u32, u8) -> (u32, u32)) -> Vec<Pair<'a>> {
    let mut out = Vec::new();
    for (block, p) in blocks {
        for (view, (&(slot, uav), b)) in p.views.iter().zip(p.bound.iter()).enumerate() {
            let (reach, past) = read(block, slot);
            let [binds, bytes, least, most] = b.take();
            out.push(Pair { block, view, stage: p.stage, hash: &p.hash, slot, uav, reach, past, binds, bytes, least, most });
        }
    }
    out
}

/// `bytes` for a reader: in bytes, KiB or MiB.
fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.2} MiB", b as f64 / f64::from(1 << 20)),
        b if b >= 1 << 10 => format!("{:.1} KiB", b as f64 / f64::from(1 << 10)),
        b => format!("{b} B"),
    }
}

/// The line of a window of `seconds` over `pairs` ([`gather`]), the [`HEAVIEST`] of them by the
/// bytes of window bound named; `sized`: the views the host binds have a size (one-view
/// tables), so reads past their end are recorded. None if nothing was bound.
fn line(pairs: &[Pair], seconds: f64, sized: bool) -> Option<String> {
    let mut bound: Vec<&Pair> = pairs.iter().filter(|p| p.binds > 0).collect();
    if bound.is_empty() {
        return None;
    }
    bound.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.hash.cmp(b.hash)).then(a.slot.cmp(&b.slot)));
    let programs = {
        let mut names: Vec<(&str, &str)> = bound.iter().map(|p| (p.stage, p.hash)).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    };
    let binds: u64 = bound.iter().map(|p| p.binds).sum();
    let bytes: u64 = bound.iter().map(|p| p.bytes).sum();
    // At least: no bind read past the reach, which is the most any did.
    let unread = |p: &Pair| p.bytes.saturating_sub(p.binds * u64::from(p.reach));
    let unread_all: u64 = bound.iter().map(|p| unread(p)).sum();
    let percent = |part: u64, whole: u64| if whole == 0 { 0.0 } else { part as f64 * 100.0 / whole as f64 };
    let past = if sized {
        let n = pairs.iter().filter(|p| p.past > 0).count();
        format!(
            "{n} views read past their end since the start{}",
            if n > 0 { " (a correctness finding: those reads gave zeros)" } else { "" }
        )
    } else {
        "reads past a view's end not known (root descriptors, VICTORY_ROOT_SRV_DIRECT=1)".to_owned()
    };
    let mut text = format!(
        "root-view reach (VICTORY_ROOT_REACH=1), the last {seconds:.1} s: {} root views of {programs} programs bound {binds} \
         times, {} of windows; at least {} ({:.0} %) never read; {past}. Heaviest by window bytes:",
        bound.len(),
        size(bytes),
        size(unread_all),
        percent(unread_all, bytes)
    );
    for p in bound.iter().take(HEAVIEST) {
        let mean = p.bytes / p.binds;
        let verdict = match (sized, p.past) {
            (false, _) => "not known".to_owned(),
            (true, 0) => "none".to_owned(),
            (true, by) => format!("up to {by} bytes past"),
        };
        let never = unread(p) / p.binds;
        text.push_str(&format!(
            " {} {} {} {}: {} binds, window {} to {} (mean {}), reach {}, past the view {verdict}, never read at least {} a bind ({:.0} %);",
            p.stage,
            p.hash,
            if p.uav { "uav" } else { "srv" },
            p.slot,
            p.binds,
            size(p.least),
            size(p.most),
            size(mean),
            size(u64::from(p.reach)),
            size(never),
            percent(never, mean)
        ));
    }
    text.pop();
    Some(text)
}

/// The pairs that read past their view for the first time ([`Bound::said`]), to be said once.
fn first_past<'a>(pairs: &[Pair<'a>], said: impl Fn(&Pair<'a>) -> bool) -> Vec<String> {
    pairs
        .iter()
        .filter(|p| p.past > 0 && !said(p))
        .map(|p| {
            format!(
                "root-view reach (VICTORY_ROOT_REACH=1): {} {} read up to {} bytes past the end of the {} of root parameter {} \
                 the layer bound (reach {}): those reads gave zeros",
                p.stage,
                p.hash,
                p.past,
                if p.uav { "UAV" } else { "SRV" },
                p.slot,
                size(u64::from(p.reach))
            )
        })
        .collect()
}

/// The reader's loop: once a second, the record's pairs and their window counts, in a line.
fn read_each_second() {
    let sized = crate::pipeline::host::bounded_root_srvs();
    let mut last = std::time::Instant::now();
    loop {
        std::thread::sleep(EVERY);
        // (the record is there once the thread that started this one has made it)
        let Some(r) = RECORD.get().and_then(Option::as_ref) else {
            continue;
        };
        let blocks = programs()
            .iter()
            .enumerate()
            .take(NEXT.load(Relaxed) as usize)
            .skip(1)
            .filter_map(|(b, p)| Some((b as u32, p.get()?)));
        let pairs = gather(blocks, |block, slot| {
            let at = block as usize * BLOCK_DWORDS + 2 * usize::from(slot);
            // SAFETY: inside the mapping (a block below `BLOCKS`, a slot below
            // `REACH_SLOTS`), 8-byte aligned (a buffer starts on 64 KiB); the card may be
            // writing it.
            let both = unsafe { r.data.add(at).cast::<u64>().read_volatile() };
            (both as u32, (both >> 32) as u32)
        });
        if sized {
            let said = |p: &Pair| {
                let program = programs().get(p.block as usize).and_then(OnceLock::get);
                program.and_then(|b| b.bound.get(p.view)).is_none_or(|b| b.said.swap(true, Relaxed))
            };
            for text in first_past(&pairs, said) {
                tracing::warn!("{text}");
            }
        }
        let now = std::time::Instant::now();
        if let Some(text) = line(&pairs, now.duration_since(last).as_secs_f64(), sized) {
            tracing::info!("{text}");
        }
        last = now;
    }
}

#[cfg(test)]
mod tests {
    use super::{BLOCK_DWORDS, Pair, Program, first_past, gather, line, size};
    use victory_shader::emit::{SLOT_REACH, SLOT_STRIDES};

    /// A record of `blocks` blocks as the programs write it: for (block, parameter, reach, past),
    /// dwords `2p` and `2p + 1` of the block.
    fn record(blocks: usize, written: &[(u32, u8, u32, u32)]) -> Vec<u32> {
        let mut words = vec![0u32; blocks * BLOCK_DWORDS];
        for &(block, slot, reach, past) in written {
            let at = block as usize * BLOCK_DWORDS + 2 * usize::from(slot);
            words[at] = reach;
            words[at + 1] = past;
        }
        words
    }

    /// The reader of a synthetic record, as the reader's loop reads the card's: two dwords at
    /// once, little-endian.
    fn reader(words: &[u32]) -> impl Fn(u32, u8) -> (u32, u32) + '_ {
        move |block, slot| {
            let at = block as usize * BLOCK_DWORDS + 2 * usize::from(slot);
            let both = u64::from(words[at]) | u64::from(words[at + 1]) << 32;
            (both as u32, (both >> 32) as u32)
        }
    }

    /// A program's views leave out the layer's own root views and parameters past the record's.
    #[test]
    fn a_programs_views_are_the_titles_below_64() {
        let p = Program::new("vertex", "0123456789abcdef", &[3, SLOT_STRIDES, 70], &[5, SLOT_REACH]);
        assert_eq!(p.views, [(3, false), (5, true)]);
        assert_eq!(p.bound.len(), 2);
    }

    /// The reader takes each pair's dwords from its program's block, and the window's counts,
    /// which start again.
    #[test]
    fn the_reader_takes_each_pairs_dwords_and_the_windows_counts() {
        let a = Program::new("vertex", "00000000000000aa", &[3, 7], &[]);
        let b = Program::new("pixel", "00000000000000bb", &[], &[2]);
        a.bound[0].note(4 << 20);
        a.bound[0].note(2 << 20);
        b.bound[0].note(100);
        let words = record(4, &[(1, 3, 1000, 0), (1, 7, 64, 0), (3, 2, 300, 200), (2, 3, 999, 999)]);
        let pairs = gather([(1, &a), (3, &b)].into_iter(), reader(&words));
        let got: Vec<_> = pairs.iter().map(|p| (p.hash, p.slot, p.uav, p.reach, p.past, p.binds, p.bytes, p.least, p.most)).collect();
        assert_eq!(
            got,
            [
                ("00000000000000aa", 3, false, 1000, 0, 2, 6 << 20, 2 << 20, 4 << 20),
                ("00000000000000aa", 7, false, 64, 0, 0, 0, u64::MAX, 0),
                ("00000000000000bb", 2, true, 300, 200, 1, 100, 100, 100),
            ]
        );
        // (taken: the next window starts from nothing)
        assert_eq!(a.bound[0].take(), [0, 0, u64::MAX, 0]);
    }

    fn pair<'a>(hash: &'a str, slot: u8, reach: u32, past: u32, windows: &[u64]) -> Pair<'a> {
        Pair {
            block: 1,
            view: 0,
            stage: "vertex",
            hash,
            slot,
            uav: false,
            reach,
            past,
            binds: windows.len() as u64,
            bytes: windows.iter().sum(),
            least: windows.iter().copied().min().unwrap_or(u64::MAX),
            most: windows.iter().copied().max().unwrap_or(0),
        }
    }

    #[test]
    fn sizes_read_in_bytes_kib_and_mib() {
        assert_eq!(size(512), "512 B");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(3 << 20), "3.00 MiB");
    }

    /// The line: totals over the views bound in the window, the least never read (the windows
    /// less the reach at each bind), the views read past their end, and the heaviest pairs by
    /// window bytes, each with its windows, reach, verdict and what it never read.
    #[test]
    fn the_line_names_the_heaviest_pairs_with_their_reach_window_and_verdict() {
        let pairs = [
            pair("00000000000000aa", 3, 1 << 20, 0, &[4 << 20, 2 << 20]),
            pair("00000000000000bb", 1, 4096, 512, &[1024]),
            // (not bound in the window: counted only for reads past the end)
            pair("00000000000000cc", 2, 10, 4, &[]),
        ];
        let text = line(&pairs, 1.0, true).expect("a line");
        assert_eq!(
            text,
            "root-view reach (VICTORY_ROOT_REACH=1), the last 1.0 s: 2 root views of 2 programs bound 3 times, 6.00 MiB of \
             windows; at least 4.00 MiB (67 %) never read; 2 views read past their end since the start (a correctness \
             finding: those reads gave zeros). Heaviest by window bytes: vertex 00000000000000aa srv 3: 2 binds, window \
             2.00 MiB to 4.00 MiB (mean 3.00 MiB), reach 1.00 MiB, past the view none, never read at least 2.00 MiB a bind \
             (67 %); vertex 00000000000000bb srv 1: 1 binds, window 1.0 KiB to 1.0 KiB (mean 1.0 KiB), reach 4.0 KiB, past \
             the view up to 512 bytes past, never read at least 0 B a bind (0 %)"
        );
        // With root descriptors the views have no size: nothing is said of reads past them.
        let text = line(&pairs, 1.0, false).expect("a line");
        assert!(text.contains("reads past a view's end not known"), "{text}");
        assert!(text.contains("past the view not known"), "{text}");
        // Nothing bound: no line.
        assert_eq!(line(&pairs[2..], 1.0, true), None);
    }

    /// Only the heaviest pairs are named, the heaviest first.
    #[test]
    fn the_line_names_the_eight_heaviest() {
        let hashes: Vec<String> = (0..12).map(|n| format!("{n:016x}")).collect();
        let pairs: Vec<Pair> = hashes.iter().enumerate().map(|(n, h)| pair(h, 0, 0, 0, &[(n as u64 + 1) << 20])).collect();
        let text = line(&pairs, 1.0, true).expect("a line");
        assert!(text.contains("12 root views of 12 programs"), "{text}");
        let named: Vec<&str> = text.match_indices("vertex ").map(|(at, _)| &text[at + 7..at + 23]).collect();
        let want: Vec<&str> = hashes.iter().rev().take(super::HEAVIEST).map(String::as_str).collect();
        assert_eq!(named, want);
    }

    /// A read past a view is said once a pair.
    #[test]
    fn a_read_past_a_view_is_said_once() {
        let pairs = [pair("00000000000000aa", 3, 100, 0, &[64]), pair("00000000000000bb", 1, 4096, 512, &[1024])];
        let said = std::cell::RefCell::new(Vec::new());
        let say = || {
            first_past(&pairs, |p| {
                let mut s = said.borrow_mut();
                let was = s.contains(&p.hash);
                s.push(p.hash);
                was
            })
        };
        let first = say();
        assert_eq!(first.len(), 1);
        assert!(first[0].contains("00000000000000bb read up to 512 bytes past the end of the SRV of root parameter 1"), "{}", first[0]);
        assert!(say().is_empty());
    }
}
