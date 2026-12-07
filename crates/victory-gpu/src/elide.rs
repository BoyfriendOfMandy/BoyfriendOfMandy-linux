//! Barriers left out between dispatches that cannot see each other's writes
//! (build plan of 2026-12-06, part D3, `VICTORY_BARRIER_ELIDE`, off by
//! default; `VICTORY_AB` can turn it within a run).
//!
//! The title orders its compute passes with barriers on buffers (and
//! barrier groups), and a buffer has a host copy, not a resource a host
//! barrier can name: each such barrier becomes a wait for every shader
//! write before it (`crate::list` `barrier`, `barrier_groups`). Many order
//! passes that write apart (a pass that fills one part of a buffer, then
//! one that fills another). With this part on, such a wait between two
//! dispatches is held back until the second is bound ([`Line`]), and left
//! out when the two dispatches' declared ranges ([`Footprint`]) do not meet
//! ([`decide`]):
//!
//! - neither writes where the other writes;
//! - neither reads where the other writes (a read of what the first wrote
//!   needs the wait as much as a second write does, and a write over what
//!   the first still reads too).
//!
//! It is kept when the ranges meet, and when either dispatch's ranges are
//! not all known: a view a shader picks from the heap by an index, title
//! memory read or written by address, a texture written through unordered
//! access (the wait orders textures too, which have no ranges here), the
//! structure builder, and a program `VICTORY_PAIRED_FOR` leaves out (its
//! other forms exchange lanes through memory of their own). Anything else
//! recorded between the two (a draw, a copy, our own passes, the list's
//! close) records the wait held back first, where it stood
//! (`crate::host::HostList::flush_indirect`).
//!
//! Each wait left out is counted (`crate::tiers::Count::BarriersElided`).

/// Whether waits are left out (`VICTORY_BARRIER_ELIDE`, a part of the build plan: its own `1`/`0`, else
/// `VICTORY_ARCH=new`; with `VICTORY_AB` naming it, on and off while the title runs).
pub(crate) fn on() -> bool {
    crate::larp_part!("VICTORY_BARRIER_ELIDE")
}

/// [`Line::wait`] where waits are left out (`on`, [`on`]); else the line
/// starts again and the wait is recorded as it always was.
pub(crate) fn hold(on: bool, line: &mut Line, other: u64) -> bool {
    if !on {
        line.forget();
        return false;
    }
    line.wait(other)
}

/// What a dispatch's binding declared it reads and writes: title address
/// ranges `[start, end)`, and whether that is all of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub(crate) reads: Vec<(u64, u64)>,
    pub(crate) writes: Vec<(u64, u64)>,
    /// It reads or writes something not in the ranges.
    pub(crate) unknown: bool,
}

impl Footprint {
    /// An unknown footprint.
    pub(crate) fn unknown() -> Footprint {
        Footprint { unknown: true, ..Footprint::default() }
    }

    /// `len` bytes at `at` read.
    pub(crate) fn read(&mut self, at: u64, len: u64) {
        add(&mut self.reads, at, len);
    }

    /// `len` bytes at `at` written (and read: a view that writes may read).
    pub(crate) fn write(&mut self, at: u64, len: u64) {
        add(&mut self.writes, at, len);
        add(&mut self.reads, at, len);
    }

    /// `other` too (dispatches with no wait between them).
    pub(crate) fn join(&mut self, other: &Footprint) {
        self.unknown |= other.unknown;
        for &(a, b) in &other.reads {
            add(&mut self.reads, a, b - a);
        }
        for &(a, b) in &other.writes {
            add(&mut self.writes, a, b - a);
        }
    }
}

/// Adds `[at, at + len)` to `ranges` (unless empty), joined with any it
/// touches, so that the list stays short.
fn add(ranges: &mut Vec<(u64, u64)>, at: u64, len: u64) {
    if len == 0 {
        return;
    }
    let (mut start, mut end) = (at, at.saturating_add(len));
    ranges.retain(|&(a, b)| {
        let touches = a <= end && start <= b;
        if touches {
            start = start.min(a);
            end = end.max(b);
        }
        !touches
    });
    ranges.push((start, end));
}

/// Whether any range of `a` meets any of `b`.
pub(crate) fn meet(a: &[(u64, u64)], b: &[(u64, u64)]) -> bool {
    a.iter().any(|&(s, e)| b.iter().any(|&(t, f)| s < f && t < e))
}

/// What becomes of a wait between two dispatches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Left out: their ranges do not meet.
    Left,
    /// Kept: their ranges meet.
    Meet,
    /// Kept: the ranges of one of them are not all known.
    Unknown,
}

/// The wait between a dispatch (or dispatches with no wait between them)
/// of footprint `before` and the next, of footprint `after` ([`Decision`]).
pub(crate) fn decide(before: &Footprint, after: &Footprint) -> Decision {
    if before.unknown || after.unknown {
        Decision::Unknown
    } else if meet(&before.writes, &after.writes) || meet(&before.writes, &after.reads) || meet(&after.writes, &before.reads) {
        Decision::Meet
    } else {
        Decision::Left
    }
}

/// Whether the binding of a dispatch of `p` declares all the buffers it
/// reads and writes (its footprint then is all of it): not the structure
/// builder (`builder`), nor a program that stores by address, reads title
/// memory by address, picks buffers from the heap by an index, or may store
/// through a view it picks (until that is known not to be so,
/// `crate::picked`).
#[cfg(windows)]
pub(crate) fn complete(p: &crate::pipeline::host::HostPipeline, builder: bool) -> bool {
    use victory_shader::emit::{SLOT_MEMORY, SLOT_STRIDES};
    !builder
        && p.stages.iter().all(|stage| {
            let t = stage.translated();
            !t.stores_by_address
                && !t.host.root_srvs.iter().any(|&s| s == SLOT_MEMORY || s == SLOT_STRIDES)
                && (!t.stores || crate::picked::never(&t.picks))
        })
}

/// Whether `VICTORY_PAIRED_FOR` names every program of `p` ([`names`]): a
/// wait next to one it leaves out is kept.
#[cfg(windows)]
pub(crate) fn paired(p: &crate::pipeline::host::HostPipeline) -> bool {
    static VALUE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let value = VALUE.get_or_init(|| crate::switch::level("VICTORY_PAIRED_FOR"));
    p.stages.iter().all(|stage| names(value.as_deref(), &stage.shader.hash))
}

/// Whether the value of `VICTORY_PAIRED_FOR` names `program` (the 16 hex
/// digits run logs give a shader by), as the shader crate reads it for its
/// cache (`victory_shader::emit::paired_for`, anything but "no"): `all`
/// names every program but those a `-<hash>` leaves out, and a hash prefix
/// (8 to 16 hex digits) names the programs it begins; anything else names
/// nothing. Read here rather than asked of the shader crate, whose answer
/// changes type with the build plan's D4.
pub(crate) fn names(value: Option<&str>, program: &str) -> bool {
    let hash = |h: &str| (8..=16).contains(&h.len()) && h.bytes().all(|c| c.is_ascii_hexdigit());
    let starts = |h: &str| program.len() >= h.len() && program[..h.len()].eq_ignore_ascii_case(h);
    let (mut all, mut named, mut out) = (false, false, false);
    for h in value.unwrap_or("").split([',', '+']).map(str::trim) {
        if h.eq_ignore_ascii_case("all") {
            all = true;
        } else if let Some(left) = h.strip_prefix('-').filter(|left| hash(left)) {
            out |= starts(left);
        } else if hash(h) {
            named |= starts(h);
        }
    }
    !program.is_empty() && !out && (all || named)
}

thread_local! {
    /// The footprint of the binding under way on this thread, while one is
    /// asked for ([`collect`]).
    static COLLECTING: std::cell::RefCell<Option<Footprint>> = const { std::cell::RefCell::new(None) };
    static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// From here on, what the binding on this thread reads and writes is noted
/// ([`noted`], [`collected`]), if `on`.
pub(crate) fn collect(on: bool) {
    ACTIVE.set(on);
    COLLECTING.with_borrow_mut(|f| *f = on.then(Footprint::default));
}

/// Whether a footprint is being collected on this thread ([`collect`]).
/// The caches that skip `crate::draw`'s `readable` for a binding brought up
/// to date earlier in the list (`VICTORY_READY_ONCE`, `VICTORY_LIST_VIEWS`,
/// `VICTORY_TABLE_SAME`) are not taken then: `readable` is where a binding's
/// reads are noted, and a read not noted lets a wait before it go (a
/// dispatch reading what the one before it still writes; the build plan
/// review of Session X3).
pub(crate) fn collecting() -> bool {
    ACTIVE.get()
}

/// Notes on the footprint being collected, if one is.
pub(crate) fn noted(note: impl FnOnce(&mut Footprint)) {
    if ACTIVE.get() {
        COLLECTING.with_borrow_mut(|f| {
            if let Some(f) = f {
                note(f);
            }
        });
    }
}

/// The footprint collected since [`collect`], which ends.
pub(crate) fn collected() -> Option<Footprint> {
    ACTIVE.set(false);
    COLLECTING.with_borrow_mut(Option::take)
}

/// The waits of one host list as the title's dispatches go: what the
/// dispatches since the last wait recorded declared, and a wait held back.
/// Both go by the list's count of other work
/// (`crate::host::HostList::other_work`): anything recorded but the title's
/// dispatches and barriers moves it.
#[derive(Default)]
pub(crate) struct Line {
    /// The dispatches since the last wait for every shader write recorded
    /// (none: other work came since, or none yet), and the other work then.
    last: Option<(Footprint, u64)>,
    /// A wait held back after them, and the other work then.
    held: Option<u64>,
}

/// What [`Line::dispatch`] found for the wait before a dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Before {
    /// There was none held back.
    None,
    /// Record it now.
    Record(Decision),
    /// Leave it out.
    Leave,
}

impl Line {
    /// The title waits for every shader write, with `other` other work so far:
    /// whether the wait may be held back (the work before it since the last
    /// such wait is dispatches whose ranges are all known, and nothing else
    /// was recorded since). Else the line starts again, as the wait is
    /// recorded.
    pub(crate) fn wait(&mut self, other: u64) -> bool {
        let holds = self.last.as_ref().is_some_and(|(f, then)| !f.unknown && *then == other)
            && self.held.is_none_or(|then| then == other);
        if holds {
            self.held = Some(other);
        } else {
            self.forget();
        }
        holds
    }

    /// A dispatch of footprint `f` is about to be recorded, with `other`
    /// other work so far; `pending`: the list still holds a wait back. What
    /// becomes of that wait; the line goes on with the dispatch.
    pub(crate) fn dispatch(&mut self, f: Footprint, other: u64, pending: bool) -> Before {
        let held = self.held.take().filter(|&then| pending && then == other);
        let out = match (held, self.last.take()) {
            (Some(_), Some((mut last, _))) => match decide(&last, &f) {
                Decision::Left => {
                    last.join(&f);
                    self.last = Some((last, other));
                    return Before::Leave;
                }
                kept => Before::Record(kept),
            },
            (None, Some((mut last, then))) if then == other && !pending => {
                // No wait between the two: what the next one orders is both.
                last.join(&f);
                self.last = Some((last, other));
                return Before::None;
            }
            _ if pending => Before::Record(Decision::Unknown),
            _ => Before::None,
        };
        self.last = Some((f, other));
        out
    }

    /// Anything else was recorded, or a wait for every shader write: the
    /// next wait orders only what comes after.
    pub(crate) fn forget(&mut self) {
        self.last = None;
        self.held = None;
    }
}

#[cfg(test)]
mod tests {
    /// `collecting` is on from `collect(true)` to `collected`, and only then: the read caches of `crate::draw`
    /// are skipped exactly while a dispatch's footprint is noted (negative control: `collect(false)` leaves it
    /// off, and a draw, which collects none, keeps the caches).
    #[test]
    fn the_read_caches_are_left_while_a_footprint_is_collected() {
        assert!(!super::collecting(), "none asked for");
        super::collect(false);
        assert!(!super::collecting());
        super::collect(true);
        assert!(super::collecting());
        super::noted(|f| f.read(0x1000, 0x100));
        assert!(super::collected().is_some());
        assert!(!super::collecting(), "ended with what was collected");
    }

    use super::*;

    fn writes(ranges: &[(u64, u64)]) -> Footprint {
        let mut f = Footprint::default();
        for &(a, b) in ranges {
            f.write(a, b - a);
        }
        f
    }

    fn reads(ranges: &[(u64, u64)]) -> Footprint {
        let mut f = Footprint::default();
        for &(a, b) in ranges {
            f.read(a, b - a);
        }
        f
    }

    #[test]
    fn ranges_join_where_they_touch() {
        let mut r = Vec::new();
        add(&mut r, 0x100, 0x10);
        add(&mut r, 0x200, 0x10);
        add(&mut r, 0x110, 0x10);
        assert_eq!(r, [(0x200, 0x210), (0x100, 0x120)]);
        add(&mut r, 0x118, 0xf0);
        assert_eq!(r, [(0x100, 0x210)]);
        add(&mut r, 0x5000, 0);
        assert_eq!(r, [(0x100, 0x210)], "nothing");
    }

    /// Writes into one buffer that do not meet: left out; that meet, or
    /// where one reads what the other writes: kept.
    #[test]
    fn the_wait_is_left_out_only_where_the_ranges_do_not_meet() {
        let first_half = writes(&[(0x1000, 0x1800)]);
        let second_half = writes(&[(0x1800, 0x2000)]);
        assert_eq!(decide(&first_half, &second_half), Decision::Left);
        assert_eq!(decide(&second_half, &first_half), Decision::Left);
        // One byte in common.
        let over = writes(&[(0x17ff, 0x1900)]);
        assert_eq!(decide(&first_half, &over), Decision::Meet);
        // The second reads what the first wrote.
        let mut reader = writes(&[(0x3000, 0x3100)]);
        reader.read(0x1400, 0x10);
        assert_eq!(decide(&first_half, &reader), Decision::Meet);
        // The second writes what the first read.
        let mut first = writes(&[(0x1000, 0x1100)]);
        first.read(0x5000, 0x100);
        assert_eq!(decide(&first, &writes(&[(0x5080, 0x5090)])), Decision::Meet);
        // Reads of the same bytes alone need no wait.
        assert_eq!(decide(&reads(&[(0x9000, 0x9100)]), &reads(&[(0x9000, 0x9100)])), Decision::Left);
    }

    #[test]
    fn unknown_ranges_keep_the_wait() {
        let known = writes(&[(0x1000, 0x1800)]);
        assert_eq!(decide(&Footprint::unknown(), &known), Decision::Unknown);
        assert_eq!(decide(&known, &Footprint::unknown()), Decision::Unknown);
        // Unknown wins over ranges that meet.
        let mut both = known.clone();
        both.unknown = true;
        assert_eq!(decide(&known, &both), Decision::Unknown);
    }

    /// A line of dispatches and waits as `crate::list` and `crate::draw` go
    /// through it, `other` the list's other work.
    #[test]
    fn a_wait_is_held_back_only_right_after_known_dispatches() {
        let a = writes(&[(0x1000, 0x1800)]);
        let b = writes(&[(0x1800, 0x2000)]);
        let c = writes(&[(0x1000, 0x1010)]);
        let mut line = Line::default();
        // A, wait, B: left out.
        assert_eq!(line.dispatch(a.clone(), 0, false), Before::None);
        assert!(line.wait(0));
        assert_eq!(line.dispatch(b.clone(), 0, true), Before::Leave);
        // Wait, C: C meets A, which the wait left out did not order before
        // it: kept.
        assert!(line.wait(0));
        assert_eq!(line.dispatch(c.clone(), 0, true), Before::Record(Decision::Meet));
        // Other work between a dispatch and a wait: kept.
        assert!(!line.wait(1));
        // A wait after an unknown dispatch: kept, not held back.
        assert_eq!(line.dispatch(Footprint::unknown(), 1, false), Before::None);
        assert!(!line.wait(1));
        // Other work after a wait held back records it: by the time the
        // dispatch comes the list holds nothing.
        assert_eq!(line.dispatch(a.clone(), 1, false), Before::None);
        assert!(line.wait(1));
        assert_eq!(line.dispatch(b.clone(), 2, false), Before::None);
        // Two waits in a row: held as one.
        assert!(line.wait(2));
        assert!(line.wait(2));
        assert_eq!(line.dispatch(c.clone(), 2, true), Before::Leave);
        // Two dispatches with no wait between (or one for textures only),
        // then a wait: it orders both.
        let mut line = Line::default();
        line.dispatch(a.clone(), 5, false);
        line.dispatch(b.clone(), 5, false);
        assert!(line.wait(5));
        assert_eq!(line.dispatch(writes(&[(0x1900, 0x1910)]), 5, true), Before::Record(Decision::Meet));
        // A wait held by the list that the line does not know of: recorded.
        let mut line = Line::default();
        assert_eq!(line.dispatch(a.clone(), 0, true), Before::Record(Decision::Unknown));
    }

    /// `VICTORY_PAIRED_FOR` as the shader crate reads it: hashes, `all`, and
    /// `-<hash>` leaving one out of `all`.
    #[test]
    fn the_paired_list_names_as_the_shader_crate_reads_it() {
        let a = "71883e40620a567a";
        let b = "34992f2b65a789a5";
        assert!(!names(None, a), "unset: none");
        assert!(!names(Some(""), a));
        assert!(names(Some("71883e40620a567a,34992f2b65a789a5"), a));
        assert!(names(Some("71883e40620a567a,34992f2b65a789a5"), b));
        assert!(names(Some("71883E40"), a), "a prefix, any case");
        assert!(!names(Some("71883e4"), a), "fewer than 8 digits: junk");
        assert!(!names(Some("1"), a), "junk names nothing");
        assert!(names(Some("all"), a) && names(Some("all"), b));
        assert!(!names(Some("all,-71883e40"), a), "left out of all");
        assert!(names(Some("all,-71883e40"), b));
        assert!(!names(Some("all"), ""), "no program");
    }

    /// With the part off no wait is held back, whatever came before it.
    #[test]
    fn off_every_wait_is_recorded() {
        let mut line = Line::default();
        line.dispatch(writes(&[(0x1000, 0x1800)]), 0, false);
        assert!(!hold(false, &mut line, 0));
        line.dispatch(writes(&[(0x1000, 0x1800)]), 0, false);
        assert!(hold(true, &mut line, 0), "the same line, on");
    }

    #[test]
    fn the_collector_notes_only_while_asked() {
        noted(|f| f.write(0, 16));
        assert_eq!(collected(), None);
        collect(true);
        noted(|f| f.write(0x100, 16));
        noted(|f| f.read(0x400, 4));
        let f = collected().unwrap();
        assert_eq!((f.writes, f.reads.len()), (vec![(0x100, 0x110)], 2));
        noted(|f| f.unknown = true);
        assert_eq!(collected(), None);
        collect(false);
        assert_eq!(collected(), None);
    }

    /// A compute pipeline of `source` (its root signature inside) on `device`.
    #[cfg(windows)]
    fn pipeline(
        device: &windows::Win32::Graphics::Direct3D12::ID3D12Device,
        source: &str,
    ) -> (windows::Win32::Graphics::Direct3D12::ID3D12RootSignature, windows::Win32::Graphics::Direct3D12::ID3D12PipelineState)
    {
        use windows::Win32::Graphics::Direct3D12::*;
        let code = crate::hlsl::compile_compute("elide test", source).expect("the test's program must compile");
        // SAFETY: the code's own bytes; the root signature is inside it.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &code).unwrap();
            let pso = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap();
            (root, pso)
        }
    }

    /// The WARP negative control: a dispatch that reads what the one before
    /// wrote keeps the wait between them ([`decide`]), and reads it; two that
    /// write apart run with none between them, and each leaves what it
    /// wrote.
    #[cfg(windows)]
    #[test]
    fn warp_dispatches_whose_ranges_meet_keep_their_wait() {
        let Some(mut warp) = crate::indirect::tests::WarpHarness::new() else {
            return;
        };
        const FILL: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), UAV(u0)"
cbuffer C : register(b0) { uint base; uint value; };
RWByteAddressBuffer words : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    words.Store((base + id.x) * 4, value + id.x);
}
"#;
        const DOUBLE: &str = r#"
#define RS "UAV(u0), UAV(u1)"
RWByteAddressBuffer from : register(u0);
RWByteAddressBuffer to : register(u1);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    to.Store(id.x * 4, from.Load(id.x * 4) * 2);
}
"#;
        let (fill_root, fill) = pipeline(&warp.device, FILL);
        let (double_root, double) = pipeline(&warp.device, DOUBLE);
        let (_words, words_ptr, words_gpu) = warp.shared_buffer(1024);
        let (_out, out_ptr, out_gpu) = warp.shared_buffer(256);
        // What the bindings declare: the fills write 64 words from `base`;
        // the double reads the first 64 and writes `out`.
        let fill_at = |base: u64| writes(&[(words_gpu + base * 4, words_gpu + (base + 64) * 4)]);
        let mut doubled = writes(&[(out_gpu, out_gpu + 256)]);
        doubled.read(words_gpu, 256);
        let steps = [
            (fill_at(0), Some((0u32, 1u32))),
            (doubled, None),
            (fill_at(64), Some((64, 100))),
            (fill_at(128), Some((128, 200))),
        ];
        let mut kept = Vec::new();
        for (i, (f, fills)) in steps.iter().enumerate() {
            // The title's wait before each but the first: kept where the ranges meet.
            if i > 0 {
                let decision = decide(&steps[i - 1].0, f);
                kept.push(decision != Decision::Left);
                if decision != Decision::Left {
                    // SAFETY: an open list.
                    unsafe { warp.list.ResourceBarrier(&[crate::host::uav_wait()]) };
                }
            }
            // SAFETY: an open list; the programs' own root signatures; live buffers.
            unsafe {
                match fills {
                    Some((base, value)) => {
                        warp.list.SetComputeRootSignature(&fill_root);
                        warp.list.SetPipelineState(&fill);
                        warp.list.SetComputeRoot32BitConstants(0, 2, [*base, *value].as_ptr().cast(), 0);
                        warp.list.SetComputeRootUnorderedAccessView(1, words_gpu);
                    }
                    None => {
                        warp.list.SetComputeRootSignature(&double_root);
                        warp.list.SetPipelineState(&double);
                        warp.list.SetComputeRootUnorderedAccessView(0, words_gpu);
                        warp.list.SetComputeRootUnorderedAccessView(1, out_gpu);
                    }
                }
                warp.list.Dispatch(1, 1, 1);
            }
        }
        assert_eq!(kept, [true, false, false], "kept where the second reads what the first wrote, else left out");
        warp.submit_and_wait();
        // SAFETY: the list has run; mapped words.
        let word = |ptr: *mut u8, i: usize| unsafe { ptr.cast::<u32>().add(i).read_volatile() };
        for i in 0..64 {
            assert_eq!(word(out_ptr, i), 2 * (1 + i as u32), "the double read what the fill before it wrote");
            assert_eq!(word(words_ptr, i), 1 + i as u32);
            assert_eq!(word(words_ptr, 64 + i), 100 + i as u32);
            assert_eq!(word(words_ptr, 128 + i), 200 + i as u32);
        }
    }
}
