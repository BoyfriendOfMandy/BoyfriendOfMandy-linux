//! The books of the hang report (`super`), without a device: what each list recorded ([`Record`]), the host buffers
//! alive and gone ([`Registry`]), the submissions sent ([`Ring`]), the check of raw root views ([`Checker`]), the
//! watchdog's decision ([`Watch`]) and the report's text ([`report`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use super::{Kind, Tag};

/// A pipeline set on a list: one of ours by its name, or one of the title's by its shaders' hashes, as the logs print
/// them (`crate::pipeline::host::HostPipeline::name`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pipe {
    Ours(&'static str),
    Title(Arc<str>),
}

impl fmt::Display for Pipe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Pipe::Ours(name) => write!(f, "ours: {name}"),
            Pipe::Title(name) => write!(f, "the title's {name}"),
        }
    }
}

/// No pipeline was set on the list before the view was bound.
const NO_PIPELINE: u32 = u32::MAX;

/// One raw root view bound on a list: what it is for, the pipeline set then (an index into [`Record::pipelines`]),
/// its GPU address, and how many bytes from there the shader may reach (0: not known).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bind {
    pub(crate) tag: Tag,
    pub(crate) pipeline: u32,
    pub(crate) address: u64,
    pub(crate) extent: u64,
}

impl Bind {
    /// The GPU range the shader may reach: `[address, address + extent)`, a byte where the extent is not known.
    pub(crate) fn range(&self) -> (u64, u64) {
        (self.address, self.address.saturating_add(self.extent.max(1)))
    }
}

/// The most raw root views and pipelines a record keeps: a list of tens of thousands of draws keeps its first ones
/// and counts the rest.
const MOST_BINDS: usize = 1 << 16;
const MOST_PIPELINES: usize = 1 << 15;

/// What one list recorded that the report tells: the pipelines set on it, in order (each change once), and every raw
/// root view bound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Record {
    pipelines: Vec<Pipe>,
    binds: Vec<Bind>,
    /// Views and pipelines past [`MOST_BINDS`] and [`MOST_PIPELINES`], not kept.
    dropped: u64,
}

impl Record {
    /// A pipeline of ours is set.
    pub(crate) fn ours(&mut self, name: &'static str) {
        if !matches!(self.pipelines.last(), Some(Pipe::Ours(last)) if std::ptr::eq(*last, name) || *last == name) {
            self.push_pipeline(Pipe::Ours(name));
        }
    }

    /// A pipeline of the title's is set.
    pub(crate) fn title(&mut self, name: &Arc<str>) {
        if !matches!(self.pipelines.last(), Some(Pipe::Title(last)) if Arc::ptr_eq(last, name) || **last == **name) {
            self.push_pipeline(Pipe::Title(name.clone()));
        }
    }

    fn push_pipeline(&mut self, pipe: Pipe) {
        if self.pipelines.len() < MOST_PIPELINES {
            self.pipelines.push(pipe);
        } else {
            self.dropped += 1;
        }
    }

    /// A raw root view of `tag` is bound at `address`, `extent` bytes of which the shader may reach (0: not known).
    pub(crate) fn bind(&mut self, tag: Tag, address: u64, extent: u64) {
        if self.binds.len() >= MOST_BINDS {
            self.dropped += 1;
            return;
        }
        let pipeline = self.pipelines.len().checked_sub(1).map_or(NO_PIPELINE, |last| last as u32);
        self.binds.push(Bind { tag, pipeline, address, extent });
    }

    /// The pipeline set last.
    pub(crate) fn current(&self) -> Option<&Pipe> {
        self.pipelines.last()
    }

    /// The pipeline `bind` was bound under.
    pub(crate) fn pipeline_of(&self, bind: &Bind) -> Option<&Pipe> {
        self.pipelines.get(bind.pipeline as usize)
    }

    /// The raw root views, in the order they were bound.
    pub(crate) fn binds(&self) -> &[Bind] {
        &self.binds
    }

    /// The pipelines set, each once, in the order they were first set.
    pub(crate) fn distinct_pipelines(&self) -> Vec<&Pipe> {
        let mut seen = HashSet::new();
        self.pipelines.iter().filter(|p| seen.insert(*p)).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pipelines.is_empty() && self.binds.is_empty() && self.dropped == 0
    }

    /// `more`, recorded after this, appended (its views keep their pipelines).
    pub(crate) fn append(&mut self, more: Record) {
        let base = self.pipelines.len() as u32;
        self.binds.extend(more.binds.into_iter().map(|b| Bind {
            pipeline: if b.pipeline == NO_PIPELINE { NO_PIPELINE } else { b.pipeline + base },
            ..b
        }));
        self.pipelines.extend(more.pipelines);
        self.dropped += more.dropped;
    }
}

/// A list of a submission: what kind it is, what it is of ours (empty for the title's), and what it recorded.
#[derive(Clone, Debug)]
pub(crate) struct Listed {
    pub(crate) kind: Kind,
    pub(crate) label: &'static str,
    pub(crate) record: Arc<Record>,
}

impl Listed {
    /// A list that binds no raw root view the report knows of (a copy, the timestamps).
    pub(crate) fn plain(kind: Kind, label: &'static str) -> Listed {
        Listed { kind, label, record: Arc::default() }
    }

    fn name(&self) -> String {
        if self.label.is_empty() { self.kind.name().to_owned() } else { format!("{} ({})", self.kind.name(), self.label) }
    }
}

/// A host buffer booked: its GPU range, what it is, and when it was made (milliseconds since the start).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Buffer {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) what: Box<str>,
    pub(crate) made: u64,
}

impl fmt::Display for Buffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:#x}..{:#x}, made at {:.1} s", self.what, self.start, self.end, self.made as f64 / 1e3)
    }
}

/// Buffers longer than this are looked through one by one ([`Registry::holding`]); a shorter one is found by its
/// start, no further than this below the address.
const LONG: u64 = 16 << 20;
/// The buffers gone that are kept, newest last.
const GONE: usize = 16_384;

/// The host buffers alive, by GPU range, and the last [`GONE`] that were destroyed.
#[derive(Default)]
pub(crate) struct Registry {
    next: u64,
    /// By start and id: buffers placed over the same memory may share a start.
    live: BTreeMap<(u64, u64), Buffer>,
    /// The start of each live buffer, by id.
    ids: HashMap<u64, u64>,
    /// The id of each live buffer, by its interface pointer.
    objects: HashMap<usize, u64>,
    /// The keys of the live buffers longer than [`LONG`].
    long: BTreeSet<(u64, u64)>,
    /// Buffers destroyed, with when.
    gone: VecDeque<(Buffer, u64)>,
}

/// Where a live buffer lies from an address ([`Registry::nearest`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// It holds the address, and ends this many bytes before the range does.
    Short(u64),
    /// It ends this many bytes below the address.
    Below(u64),
    /// It begins this many bytes above the address.
    Above(u64),
}

impl Registry {
    /// The buffer `object` (its interface pointer) over `[start, end)` was made, `what` it is, at `now`: its id, or
    /// `None` if the object is booked already (then `what` names it from now on) or the range is empty.
    pub(crate) fn made(&mut self, object: usize, (start, end): (u64, u64), what: &str, now: u64) -> Option<u64> {
        if let Some(&id) = self.objects.get(&object) {
            if let Some(buffer) = self.ids.get(&id).and_then(|&start| self.live.get_mut(&(start, id))) {
                buffer.what = what.into();
            }
            return None;
        }
        if end <= start {
            return None;
        }
        self.next += 1;
        let id = self.next;
        if end - start > LONG {
            self.long.insert((start, id));
        }
        self.live.insert((start, id), Buffer { start, end, what: what.into(), made: now });
        self.ids.insert(id, start);
        self.objects.insert(object, id);
        Some(id)
    }

    /// The buffer `id`, of `object`, was destroyed at `now`.
    pub(crate) fn gone(&mut self, id: u64, object: usize, now: u64) {
        if self.objects.get(&object) == Some(&id) {
            self.objects.remove(&object);
        }
        let Some(start) = self.ids.remove(&id) else {
            return;
        };
        self.long.remove(&(start, id));
        if let Some(buffer) = self.live.remove(&(start, id)) {
            if self.gone.len() >= GONE {
                self.gone.pop_front();
            }
            self.gone.push_back((buffer, now));
        }
    }

    /// A live buffer that holds all of `[start, end)`, if one does.
    pub(crate) fn holding(&self, start: u64, end: u64) -> Option<&Buffer> {
        let end = end.max(start.saturating_add(1));
        let holds = |b: &&Buffer| b.start <= start && end <= b.end;
        self.long
            .iter()
            .take_while(|key| key.0 <= start)
            .filter_map(|key| self.live.get(key))
            .find(holds)
            .or_else(|| {
                self.live.range((start.saturating_sub(LONG), 0)..=(start, u64::MAX)).rev().map(|(_, b)| b).find(holds)
            })
    }

    /// The live buffer nearest the range `[start, end)`, which none holds: one that holds its start and ends too soon,
    /// else the nearest below or above it.
    pub(crate) fn nearest(&self, start: u64, end: u64) -> Option<(&Buffer, Side)> {
        let end = end.max(start.saturating_add(1));
        let short = self
            .long
            .iter()
            .take_while(|key| key.0 <= start)
            .filter_map(|key| self.live.get(key))
            .chain(self.live.range((start.saturating_sub(LONG), 0)..=(start, u64::MAX)).rev().map(|(_, b)| b))
            .filter(|b| b.start <= start && start < b.end)
            .max_by_key(|b| b.end);
        if let Some(b) = short {
            return Some((b, Side::Short(end.saturating_sub(b.end))));
        }
        let below = self
            .live
            .range(..=(start, u64::MAX))
            .next_back()
            .map(|(_, b)| (b, Side::Below(start.saturating_sub(b.end))));
        let above = self.live.range((start.saturating_add(1), 0)..).next().map(|(_, b)| (b, Side::Above(b.start - start)));
        let far = |side: &Side| match *side {
            Side::Short(n) | Side::Below(n) | Side::Above(n) => n,
        };
        match (below, above) {
            (Some(b), Some(a)) => Some(if far(&b.1) <= far(&a.1) { b } else { a }),
            (b, a) => b.or(a),
        }
    }

    /// The newest buffer destroyed that held `at`, with when it went.
    pub(crate) fn gone_at(&self, at: u64) -> Option<&(Buffer, u64)> {
        self.gone.iter().rev().find(|(b, _)| b.start <= at && at < b.end)
    }

    /// Live buffers.
    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.live.len()
    }
}

/// Where a view lies ([`placed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lies {
    /// Inside a live buffer (made before its submission was sent, where that is known).
    Inside,
    /// Outside every live buffer.
    Outside,
    /// Inside a live buffer made after its submission was sent: the buffer it was given is gone, and its addresses
    /// were taken again.
    Reused,
}

impl Lies {
    /// Whether the view points where its submission's buffer no longer is.
    fn suspect(self) -> bool {
        self != Lies::Inside
    }
}

/// Where the range `[start, end)` lies: whether outside every live buffer, and in which live buffer, or else which
/// buffer gone held it and where the live buffers are. `sent_at`: when the view's submission was sent (milliseconds
/// since the start), if it was: a live buffer made after it is not the one the view was given.
fn placed(registry: &Registry, (start, end): (u64, u64), sent_at: Option<u64>) -> (Lies, String) {
    if let Some(b) = registry.holding(start, end) {
        if sent_at.is_none_or(|at| b.made <= at) {
            return (Lies::Inside, format!("inside {b} (alive)"));
        }
        let mut text = format!("inside {b}, which was made after the submission was sent: the buffer the view was given is gone");
        if let Some((g, gone)) = registry.gone_at(start) {
            text.push_str(&format!("; it was taken from {g}, gone at {:.1} s", *gone as f64 / 1e3));
        }
        return (Lies::Reused, text);
    }
    let mut text = match registry.gone_at(start) {
        Some((b, gone)) => format!("it was taken from {b}, gone at {:.1} s", *gone as f64 / 1e3),
        None => "no buffer gone that the registry kept held it".to_owned(),
    };
    match registry.nearest(start, end) {
        Some((b, Side::Short(n))) => text.push_str(&format!("; it begins in {b} and runs {n:#x} bytes past its end")),
        Some((b, Side::Below(n))) => text.push_str(&format!("; the nearest live buffer is {b}, ending {n:#x} bytes below")),
        Some((b, Side::Above(n))) => text.push_str(&format!("; the nearest live buffer is {b}, {n:#x} bytes above")),
        None => text.push_str("; no buffer is alive"),
    }
    (Lies::Outside, text)
}

/// A view's place as the report says it ([`placed`]).
fn place_text(lies: Lies, place: &str) -> String {
    match lies {
        Lies::Inside => place.to_owned(),
        Lies::Outside => format!("OUTSIDE every live buffer; {place}"),
        Lies::Reused => format!("NOT IN THE BUFFER IT WAS GIVEN; {place}"),
    }
}

/// A view's extent as the logs say it.
fn extent_text(extent: u64) -> String {
    if extent == 0 { "extent not known".to_owned() } else { format!("{extent:#x} bytes") }
}

/// A pipeline as the logs say it.
fn pipe_text(pipe: Option<&Pipe>) -> String {
    pipe.map_or_else(|| "none set yet".to_owned(), ToString::to_string)
}

/// The check of raw root views (`VICTORY_ARCH_CHECK=1`): a view bound outside every live buffer is said once per tag
/// and pipeline.
#[derive(Default)]
pub(crate) struct Checker {
    /// The tags and pipelines said: one finding each.
    said: HashSet<(Tag, Option<Pipe>)>,
}

impl Checker {
    /// A raw root view of `tag` was bound under `pipe` at `address`, `extent` bytes of which the shader may reach (0:
    /// not known): the finding's text if no live buffer holds that range and none was said of the tag and pipeline.
    pub(crate) fn bound(&mut self, registry: &Registry, tag: Tag, pipe: Option<&Pipe>, address: u64, extent: u64) -> Option<String> {
        let range = (address, address.saturating_add(extent.max(1)));
        if registry.holding(range.0, range.1).is_some() || !self.said.insert((tag, pipe.cloned())) {
            return None;
        }
        let (_, place) = placed(registry, range, None);
        Some(format!(
            "check (VICTORY_ARCH_CHECK): raw root view outside every live buffer: {tag}, pipeline {}, at {address:#x}, {}; {place}",
            pipe_text(pipe),
            extent_text(extent),
        ))
    }

    /// Findings so far.
    #[cfg(test)]
    pub(crate) fn findings(&self) -> usize {
        self.said.len()
    }
}

/// A submission (or a fetch of the layer's) the report keeps: its number (`crate::host::submissions`; a fetch has
/// the number of the newest submission begun before it), the value signalled behind it on each host queue's fence
/// (direct, compute; 0: nothing there), when it was sent (milliseconds since the start), and its lists in the order
/// they run.
#[derive(Clone, Debug)]
pub(crate) struct Sent {
    pub(crate) number: u64,
    pub(crate) done_at: [u64; 2],
    pub(crate) at: u64,
    pub(crate) lists: Vec<Listed>,
}

impl Sent {
    /// Whether the card has not run all of it: a queue it signalled has not come so far.
    pub(crate) fn unfinished(&self, completed: [u64; 2]) -> bool {
        (0..2).any(|q| self.done_at[q] != 0 && self.done_at[q] > completed[q])
    }

    fn done_text(&self) -> String {
        match self.done_at {
            [0, 0] => "on a fence of its own".to_owned(),
            [d, 0] => format!("done at direct {d}"),
            [0, c] => format!("done at compute {c}"),
            [d, c] => format!("done at direct {d} and compute {c}"),
        }
    }
}

/// The submissions kept.
pub(crate) const RING: usize = 64;

/// The last [`RING`] submissions sent, oldest first.
pub(crate) struct Ring {
    sent: VecDeque<Sent>,
}

impl Ring {
    pub(crate) const fn new() -> Ring {
        Ring { sent: VecDeque::new() }
    }

    /// `sent` went to the card, after every one before it.
    pub(crate) fn push(&mut self, sent: Sent) {
        if self.sent.len() >= RING {
            self.sent.pop_front();
        }
        self.sent.push_back(sent);
    }

    /// The submissions, oldest first.
    pub(crate) fn sent(&self) -> &VecDeque<Sent> {
        &self.sent
    }
}

/// The oldest of `sent` the card has not finished, by the values each queue's fence `completed`.
pub(crate) fn oldest_unfinished(sent: &[Sent], completed: [u64; 2]) -> Option<usize> {
    sent.iter().position(|s| s.unfinished(completed))
}

/// How long the card may finish nothing, with work outstanding, before the report is made.
pub(crate) const STUCK_MS: u64 = 2_000;
/// The most reports made in a process: one for each stall, until then.
pub(crate) const REPORTS_MOST: u32 = 4;

/// The watchdog's decision: fed what each queue's fence completed and what was sent to it at each look, it says when
/// to report, once per stall.
pub(crate) struct Watch {
    completed: [u64; 2],
    /// When the card last finished something, or had nothing to do.
    since: u64,
    reported: bool,
    reports: u32,
}

impl Watch {
    pub(crate) fn new(now: u64) -> Watch {
        Watch { completed: [0; 2], since: now, reported: false, reports: 0 }
    }

    /// A look at `now`: each queue's fence `completed` and the last value `sent` to it. Some (how long nothing has
    /// completed) when the report is to be made: the first look at which nothing has completed for [`STUCK_MS`] while
    /// work is outstanding. A fence that reads all ones (a lost device) has completed nothing.
    pub(crate) fn look(&mut self, now: u64, completed: [u64; 2], sent: [u64; 2]) -> Option<u64> {
        let completed = [0usize, 1].map(|q| if completed[q] == u64::MAX { self.completed[q] } else { completed[q] });
        let outstanding = (0..2).any(|q| sent[q] > completed[q]);
        if completed != self.completed || !outstanding {
            // Progress (or nothing to do): a stall from here on is another.
            self.completed = completed;
            self.since = now;
            self.reported = false;
            return None;
        }
        let stuck = now.saturating_sub(self.since);
        if self.reported || stuck < STUCK_MS || self.reports >= REPORTS_MOST {
            return None;
        }
        self.reported = true;
        self.reports += 1;
        Some(stuck)
    }

    /// What the fences completed at the last look, a lost device's left as they were before.
    pub(crate) fn completed(&self) -> [u64; 2] {
        self.completed
    }
}

/// A stall as the report tells it: when, for how long nothing completed, what each queue completed and was sent, and
/// whether a fence read all ones (the device is lost).
pub(crate) struct Stall {
    /// A host GPU call that failed (`crate::host::fail`, or the device found removed), told at once: then `stuck` is
    /// not known.
    pub(crate) failed: Option<String>,
    pub(crate) now: u64,
    pub(crate) stuck: u64,
    pub(crate) completed: [u64; 2],
    pub(crate) sent: [u64; 2],
    pub(crate) lost: bool,
}

/// The most distinct views said of a list: those outside every live buffer, then those inside one.
const SAID_OUTSIDE: usize = 64;
const SAID_INSIDE: usize = 24;
/// The most pipelines named for a list.
const SAID_PIPELINES: usize = 32;
/// The submissions after the oldest unfinished told in brief.
const NEXT: usize = 2;

/// The report's lines: the stall, the oldest submission not finished with each of its lists, their pipelines and raw
/// root views and where each view lies now; then the next [`NEXT`] submissions in brief. `ring`: the submissions
/// kept, oldest first; `registry`: `None` if it could not be had (its lock was busy).
pub(crate) fn report(stall: &Stall, ring: &[Sent], registry: Option<&Registry>) -> Vec<String> {
    const P: &str = "hang report (VICTORY_HANG_REPORT):";
    let mut lines = vec![format!(
        "{P} {}: the direct queue completed {} of {} sent, the compute queue {} of {}{}",
        match &stall.failed {
            Some(what) => format!("a call to the card failed ({what})"),
            None => format!("the card has completed nothing for {:.1} s with work outstanding", stall.stuck as f64 / 1e3),
        },
        stall.completed[0],
        stall.sent[0],
        stall.completed[1],
        stall.sent[1],
        if stall.lost { "; a fence reads all ones: the device is lost (values before that)" } else { "" },
    )];
    if registry.is_none() {
        lines.push(format!("{P} the registry of live buffers was busy: where the views lie is not told"));
    }
    let Some(first) = oldest_unfinished(ring, stall.completed) else {
        let numbers = ring.first().zip(ring.last()).map_or_else(String::new, |(a, b)| format!(", numbers {}..{},", a.number, b.number));
        lines.push(format!(
            "{P} none of the {} submissions kept{numbers} is unfinished: what is outstanding was sent before them, or by a \
             path the report does not see",
            ring.len()
        ));
        return lines;
    };
    let oldest = &ring[first];
    lines.push(format!(
        "{P} the oldest unfinished is submission {}, sent {:.1} s ago, {}; its {} lists, in the order they run:",
        oldest.number,
        stall.now.saturating_sub(oldest.at) as f64 / 1e3,
        oldest.done_text(),
        oldest.lists.len()
    ));
    for (i, listed) in oldest.lists.iter().enumerate() {
        let record = &*listed.record;
        let views = distinct(record);
        let looked: Vec<(Lies, String)> = views
            .iter()
            .map(|(bind, _)| match registry.map(|r| placed(r, bind.range(), Some(oldest.at))) {
                Some((lies, place)) => (lies, place_text(lies, &place)),
                None => (Lies::Inside, "where it lies is not told".to_owned()),
            })
            .collect();
        let outside = looked.iter().filter(|l| l.0 == Lies::Outside).count();
        let reused = looked.iter().filter(|l| l.0 == Lies::Reused).count();
        let pipelines = record.distinct_pipelines();
        let mut names: Vec<String> = pipelines.iter().take(SAID_PIPELINES).map(|p| p.to_string()).collect();
        if pipelines.len() > SAID_PIPELINES {
            names.push(format!("and {} more", pipelines.len() - SAID_PIPELINES));
        }
        lines.push(format!(
            "{P} submission {}, list {} of {}: {}; pipelines [{}]; {} raw root views ({} distinct), {outside} outside every \
             live buffer{}{}",
            oldest.number,
            i + 1,
            oldest.lists.len(),
            listed.name(),
            names.join(", "),
            record.binds().len(),
            views.len(),
            if reused > 0 { format!(", {reused} in a buffer made after it was sent") } else { String::new() },
            if record.dropped > 0 { format!("; {} more views and pipelines not kept", record.dropped) } else { String::new() },
        ));
        let mut said = [0usize; 2];
        let mut left = [0usize; 2];
        for want_outside in [true, false] {
            for ((bind, count), (lies, place)) in views.iter().zip(&looked) {
                let out = lies.suspect();
                if out != want_outside {
                    continue;
                }
                let k = usize::from(!out);
                if said[k] >= [SAID_OUTSIDE, SAID_INSIDE][k] {
                    left[k] += 1;
                    continue;
                }
                said[k] += 1;
                lines.push(format!("{P}   {}: {place}", bind_text(record, bind, *count)));
            }
        }
        if left != [0, 0] {
            lines.push(format!("{P}   and {} more outside, {} more inside, not said", left[0], left[1]));
        }
    }
    for next in ring[first + 1..].iter().take(NEXT) {
        let kinds: Vec<String> = next.lists.iter().map(Listed::name).collect();
        let mut outside = Vec::new();
        let mut binds = 0;
        let mut pipelines = HashSet::new();
        for listed in &next.lists {
            binds += listed.record.binds().len();
            pipelines.extend(listed.record.distinct_pipelines().into_iter().cloned());
            for (bind, count) in distinct(&listed.record) {
                if let Some(r) = registry
                    && let (lies, place) = placed(r, bind.range(), Some(next.at))
                    && lies.suspect()
                {
                    outside.push(format!("{}: {}", bind_text(&listed.record, &bind, count), place_text(lies, &place)));
                }
            }
        }
        lines.push(format!(
            "{P} next, submission {} ({}{}): lists [{}]; {} pipelines; {binds} raw root views, {} outside every live buffer \
             or in one made after it was sent",
            next.number,
            next.done_text(),
            if next.unfinished(stall.completed) { ", unfinished" } else { ", finished" },
            kinds.join(", "),
            pipelines.len(),
            outside.len(),
        ));
        for text in outside.iter().take(8) {
            lines.push(format!("{P}   {text}"));
        }
    }
    lines
}

/// A record's raw root views, each distinct one once (by tag, pipeline, address and extent), in the order first bound,
/// with how many times it was bound.
fn distinct(record: &Record) -> Vec<(Bind, usize)> {
    let mut at: HashMap<(Tag, u32, u64, u64), usize> = HashMap::new();
    let mut out: Vec<(Bind, usize)> = Vec::new();
    for bind in record.binds() {
        match at.get(&(bind.tag, bind.pipeline, bind.address, bind.extent)) {
            Some(&i) => out[i].1 += 1,
            None => {
                at.insert((bind.tag, bind.pipeline, bind.address, bind.extent), out.len());
                out.push((*bind, 1));
            }
        }
    }
    out
}

/// A view as the report says it.
fn bind_text(record: &Record, bind: &Bind, count: usize) -> String {
    format!(
        "{}, pipeline {}, at {:#x}, {}{}",
        bind.tag,
        pipe_text(record.pipeline_of(bind)),
        bind.address,
        extent_text(bind.extent),
        if count > 1 { format!(" (bound {count} times)") } else { String::new() }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn registry_with(buffers: &[(usize, u64, u64, &str)]) -> (Registry, Vec<u64>) {
        let mut r = Registry::default();
        let ids = buffers.iter().map(|&(object, start, end, what)| r.made(object, (start, end), what, 1_000).unwrap()).collect();
        (r, ids)
    }

    /// A buffer is found by any range inside it, not by one that runs past either end; once destroyed it is found
    /// among those gone, with when it went.
    #[test]
    fn the_registry_finds_live_buffers_by_range_and_keeps_those_gone() {
        let (mut r, ids) = registry_with(&[(0xa0, 0x10_0000, 0x10_0000 + 4 * MIB, "list scratch"), (0xb0, 0x40_0000_0000, 0x40_8000_0000, "the fed graphics heap")]);
        assert_eq!(r.live(), 2);
        assert_eq!(r.holding(0x10_0000, 0x10_0001).map(|b| &*b.what), Some("list scratch"));
        assert_eq!(r.holding(0x10_0000 + 4 * MIB - 4, 0x10_0000 + 4 * MIB).map(|b| &*b.what), Some("list scratch"), "up to its end");
        assert!(r.holding(0x10_0000 + 4 * MIB - 4, 0x10_0000 + 4 * MIB + 4).is_none(), "past its end");
        assert!(r.holding(0xf_fff0, 0x10_0010).is_none(), "from below its start");
        // A long buffer (past `LONG`) is found from deep inside it.
        assert_eq!(r.holding(0x40_7000_0000, 0x40_7000_0100).map(|b| &*b.what), Some("the fed graphics heap"));
        // Made again (named): no second entry, the new name.
        assert_eq!(r.made(0xa0, (0x10_0000, 0x10_0000 + 4 * MIB), "list scratch 0x400000", 2_000), None);
        assert_eq!(r.live(), 2);
        assert_eq!(r.holding(0x10_0100, 0x10_0200).map(|b| &*b.what), Some("list scratch 0x400000"));
        // Destroyed: gone, and found among those gone.
        r.gone(ids[0], 0xa0, 5_000);
        assert_eq!(r.live(), 1);
        assert!(r.holding(0x10_0100, 0x10_0200).is_none());
        let (b, at) = r.gone_at(0x10_0100).unwrap();
        assert_eq!((&*b.what, *at), ("list scratch 0x400000", 5_000));
        // Its interface pointer, made again, is a new buffer.
        assert!(r.made(0xa0, (0x20_0000, 0x20_1000), "list upload", 6_000).is_some());
        // A destroyed id not booked (gone twice) changes nothing.
        r.gone(ids[0], 0xa0, 7_000);
        assert_eq!(r.live(), 2);
    }

    /// Buffers placed over the same memory share a start: each is its own, and one going leaves the other.
    #[test]
    fn buffers_over_the_same_memory_are_each_booked() {
        let (mut r, ids) = registry_with(&[(0xc0, 0x5000_0000, 0x5001_0000, "a shared buffer in a block"), (0xc1, 0x5000_0000, 0x5000_8000, "title memory in place")]);
        r.gone(ids[0], 0xc0, 2_000);
        assert_eq!(r.holding(0x5000_0000, 0x5000_0010).map(|b| &*b.what), Some("title memory in place"));
        assert!(r.holding(0x5000_8000, 0x5000_8010).is_none(), "only the shorter one is left");
    }

    /// The nearest buffer of a range none holds: the one it begins in and runs past, else the closer of those below
    /// and above.
    #[test]
    fn the_nearest_buffer_is_told_with_its_side() {
        let (r, _) = registry_with(&[(1, 0x1000, 0x2000, "a"), (2, 0x8000, 0x9000, "b")]);
        let (b, side) = r.nearest(0x1f00, 0x2100).unwrap();
        assert_eq!((&*b.what, side), ("a", Side::Short(0x100)));
        let (b, side) = r.nearest(0x2400, 0x2401).unwrap();
        assert_eq!((&*b.what, side), ("a", Side::Below(0x400)));
        let (b, side) = r.nearest(0x7f00, 0x7f01).unwrap();
        assert_eq!((&*b.what, side), ("b", Side::Above(0x100)));
        assert!(Registry::default().nearest(0x1000, 0x1001).is_none());
    }

    /// A bound view inside a live buffer is no finding; one outside every live buffer is, said once for its tag and
    /// pipeline, with the buffer it was taken from and the nearest; under another pipeline it is said again.
    #[test]
    fn a_raw_view_outside_every_live_buffer_is_said_once_per_tag_and_pipeline() {
        let (mut r, ids) = registry_with(&[(0xa0, 0x10_0000, 0x50_0000, "list scratch"), (0xa1, 0x80_0000, 0x80_0100, "indirect budgets")]);
        let mut c = Checker::default();
        let clamp = Pipe::Ours("indirect clamp");
        let dst = Tag::of("indirect clamp dst");
        // Negative control: inside, and inside to its end.
        assert_eq!(c.bound(&r, dst, Some(&clamp), 0x10_0040, 0x100), None);
        assert_eq!(c.bound(&r, Tag::of("clamp budget"), Some(&clamp), 0x80_0000, 20), None);
        assert_eq!(c.bound(&r, dst, Some(&clamp), 0x4f_ff00, 0x100), None, "to the buffer's last byte");
        assert_eq!(c.findings(), 0);
        // The chunk is destroyed: the same view is a finding now.
        r.gone(ids[0], 0xa0, 9_500);
        let text = c.bound(&r, dst, Some(&clamp), 0x10_0040, 0x100).expect("a finding");
        assert_eq!(
            text,
            "check (VICTORY_ARCH_CHECK): raw root view outside every live buffer: indirect clamp dst, pipeline ours: \
             indirect clamp, at 0x100040, 0x100 bytes; it was taken from list scratch 0x100000..0x500000, made at 1.0 s, \
             gone at 9.5 s; the nearest live buffer is indirect budgets 0x800000..0x800100, made at 1.0 s, 0x6fffc0 \
             bytes above"
        );
        assert_eq!(c.bound(&r, dst, Some(&clamp), 0x10_0080, 0x40), None, "said once for the tag and pipeline");
        assert!(c.bound(&r, dst, Some(&Pipe::Title("[compute 1234abcd]".into())), 0x10_0080, 0x40).is_some(), "another pipeline");
        assert!(c.bound(&r, Tag::slot("title root UAV", 3), None, 0x10_0080, 0).is_some(), "another tag, no pipeline");
        assert_eq!(c.findings(), 3);
        // A view that runs past its buffer's end.
        let text = c.bound(&r, Tag::of("clamp budget"), Some(&clamp), 0x80_00f0, 0x20).unwrap();
        assert!(text.ends_with("it begins in indirect budgets 0x800000..0x800100, made at 1.0 s and runs 0x10 bytes past its end"), "{text}");
    }

    /// The record notes each pipeline change once and the pipeline each view was bound under; appended records keep
    /// theirs.
    #[test]
    fn a_record_keeps_each_view_s_pipeline() {
        let mut a = Record::default();
        a.bind(Tag::of("before any pipeline"), 0x10, 0);
        a.ours("indirect clamp");
        a.ours("indirect clamp");
        a.bind(Tag::of("indirect clamp dst"), 0x100, 0x40);
        let title: Arc<str> = "[compute 1234abcd]".into();
        a.title(&title);
        a.title(&title.clone());
        a.bind(Tag::slot("title root UAV", 2), 0x200, 0);
        a.ours("indirect clamp");
        assert_eq!(a.pipelines.len(), 3, "each change once");
        assert_eq!(a.distinct_pipelines().len(), 2);
        assert_eq!(a.pipeline_of(&a.binds()[0]), None);
        assert_eq!(a.pipeline_of(&a.binds()[1]), Some(&Pipe::Ours("indirect clamp")));
        assert_eq!(a.pipeline_of(&a.binds()[2]), Some(&Pipe::Title(title.clone())));
        let mut b = Record::default();
        b.ours("batched clamp");
        b.bind(Tag::of("batched clamp jobs"), 0x300, 0x1010);
        a.append(b);
        assert_eq!(a.pipeline_of(&a.binds()[3]), Some(&Pipe::Ours("batched clamp")));
    }

    fn sent(number: u64, done_at: [u64; 2], lists: Vec<Listed>) -> Sent {
        Sent { number, done_at, at: 1_000 * number, lists }
    }

    /// The oldest unfinished submission is the first one a queue has not run up to, whichever queue; one on a fence
    /// of its own (a fetch) is never it; the ring keeps the last 64.
    #[test]
    fn the_oldest_unfinished_is_found_by_the_fences() {
        let mut ring = Ring::new();
        for n in 1..=100 {
            ring.push(sent(n, [n, if n % 10 == 0 { n / 10 } else { 0 }], Vec::new()));
        }
        ring.push(sent(100, [0, 0], vec![Listed::plain(Kind::RelayFetch, "")]));
        let all: Vec<Sent> = ring.sent().iter().cloned().collect();
        assert_eq!(all.len(), RING);
        assert_eq!(all[0].number, 38, "the last 64");
        assert_eq!(oldest_unfinished(&all, [60, 10]).map(|i| all[i].number), Some(61));
        // The direct queue ran it all; the compute queue is behind at 7 (submission 70's 7 was not run).
        assert_eq!(oldest_unfinished(&all, [100, 6]).map(|i| all[i].number), Some(70));
        assert_eq!(oldest_unfinished(&all, [100, 10]), None, "all run; the fetch has no host fence");
    }

    /// The watchdog reports once a stall has lasted two seconds with work outstanding, once per stall; progress
    /// starts another; with nothing outstanding, or progress at each look, it never does.
    #[test]
    fn the_watchdog_reports_a_stall_once() {
        let mut w = Watch::new(0);
        // Progress every look: nothing.
        for t in 1..40 {
            assert_eq!(w.look(250 * t, [t, 0], [t + 3, 0]), None);
        }
        let t0 = 250 * 39;
        // Stuck at 39 of 42.
        assert_eq!(w.look(t0 + 1_750, [39, 0], [42, 0]), None, "not yet two seconds");
        assert_eq!(w.look(t0 + 2_000, [39, 0], [42, 0]), Some(2_000));
        assert_eq!(w.look(t0 + 4_000, [39, 0], [43, 0]), None, "once per stall");
        // It moves on, then sticks again: another report.
        assert_eq!(w.look(t0 + 4_250, [40, 0], [43, 0]), None);
        assert_eq!(w.look(t0 + 6_500, [40, 0], [43, 0]), Some(2_250));
        // A lost device's fence (all ones) is no progress.
        let mut w = Watch::new(0);
        assert_eq!(w.look(100, [5, 0], [6, 0]), None);
        assert_eq!(w.look(2_200, [u64::MAX, 0], [6, 0]), Some(2_100));
        assert_eq!(w.completed(), [5, 0], "the values from before");
        // Negative controls: idle (all sent was run) for a minute, and the compute queue running alone.
        let mut w = Watch::new(0);
        for t in 1..240 {
            assert_eq!(w.look(250 * t, [9, 4], [9, 4]), None, "idle");
        }
        let mut w = Watch::new(0);
        for t in 1..40 {
            assert_eq!(w.look(250 * t, [9, t], [10, t + 1]), None, "the compute queue moves: progress");
        }
        // At most `REPORTS_MOST` in a process.
        let mut w = Watch::new(0);
        let mut reports = 0;
        for stall in 0..10 {
            let t = 10_000 * stall;
            w.look(t, [stall, 0], [stall + 1, 0]);
            reports += usize::from(w.look(t + 3_000, [stall, 0], [stall + 1, 0]).is_some());
        }
        assert_eq!(reports, REPORTS_MOST as usize);
    }

    /// The report names the oldest unfinished submission, its lists in order with their kinds, pipelines and views,
    /// where each view lies (the gone buffer one was taken from), and the next two in brief.
    #[test]
    fn the_report_names_the_work_and_the_address() {
        let (mut r, ids) = registry_with(&[(0xa0, 0x10_0000, 0x50_0000, "list scratch"), (0xa1, 0x80_0000, 0x80_0100, "indirect budgets")]);
        r.gone(ids[0], 0xa0, 8_000);
        let mut title = Record::default();
        title.title(&"[compute 1234abcd]".into());
        title.ours("indirect clamp");
        title.bind(Tag::of("indirect clamp dst"), 0x10_0040, 0x100);
        title.bind(Tag::of("indirect clamp dst"), 0x10_0040, 0x100);
        title.bind(Tag::of("clamp budget"), 0x80_0000, 20);
        let lists = vec![
            Listed::plain(Kind::Sends, "copies in the card's memory brought up to date"),
            Listed::plain(Kind::Prelude, ""),
            Listed { kind: Kind::Title, label: "", record: Arc::new(title) },
        ];
        let ring = vec![sent(6, [6, 0], Vec::new()), sent(7, [7, 0], lists), sent(8, [8, 0], vec![Listed::plain(Kind::Present, "")]), sent(9, [9, 0], Vec::new()), sent(10, [10, 0], Vec::new())];
        let stall = Stall { failed: None, now: 9_000, stuck: 2_300, completed: [6, 0], sent: [10, 0], lost: false };
        let lines = report(&stall, &ring, Some(&r));
        let expected = [
            "hang report (VICTORY_HANG_REPORT): the card has completed nothing for 2.3 s with work outstanding: the \
             direct queue completed 6 of 10 sent, the compute queue 0 of 0",
            "hang report (VICTORY_HANG_REPORT): the oldest unfinished is submission 7, sent 2.0 s ago, done at direct 7; \
             its 3 lists, in the order they run:",
            "hang report (VICTORY_HANG_REPORT): submission 7, list 1 of 3: sends (copies in the card's memory brought up \
             to date); pipelines []; 0 raw root views (0 distinct), 0 outside every live buffer",
            "hang report (VICTORY_HANG_REPORT): submission 7, list 2 of 3: prelude; pipelines []; 0 raw root views (0 \
             distinct), 0 outside every live buffer",
            "hang report (VICTORY_HANG_REPORT): submission 7, list 3 of 3: title part; pipelines [the title's [compute \
             1234abcd], ours: indirect clamp]; 3 raw root views (2 distinct), 1 outside every live buffer",
            "hang report (VICTORY_HANG_REPORT):   indirect clamp dst, pipeline ours: indirect clamp, at 0x100040, 0x100 \
             bytes (bound 2 times): OUTSIDE every live buffer; it was taken from list scratch 0x100000..0x500000, made \
             at 1.0 s, gone at 8.0 s; the nearest live buffer is indirect budgets 0x800000..0x800100, made at 1.0 s, \
             0x6fffc0 bytes above",
            "hang report (VICTORY_HANG_REPORT):   clamp budget, pipeline ours: indirect clamp, at 0x800000, 0x14 bytes: \
             inside indirect budgets 0x800000..0x800100, made at 1.0 s (alive)",
            "hang report (VICTORY_HANG_REPORT): next, submission 8 (done at direct 8, unfinished): lists [present]; 0 \
             pipelines; 0 raw root views, 0 outside every live buffer or in one made after it was sent",
            "hang report (VICTORY_HANG_REPORT): next, submission 9 (done at direct 9, unfinished): lists []; 0 \
             pipelines; 0 raw root views, 0 outside every live buffer or in one made after it was sent",
        ];
        assert_eq!(lines, expected);
        // Negative control: everything kept has run.
        let stall = Stall { failed: None, completed: [10, 0], ..stall };
        let lines = report(&stall, &ring, Some(&r));
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("none of the 5 submissions kept, numbers 6..10, is unfinished"), "{}", lines[1]);
        // Without the registry: the work is still named.
        let stall = Stall { failed: None, completed: [6, 0], ..stall };
        let lines = report(&stall, &ring, None);
        assert!(lines[1].contains("busy"));
        assert!(lines.iter().any(|l| l.contains("indirect clamp dst, pipeline ours: indirect clamp, at 0x100040")));
        // A buffer made after the submission was sent, over the addresses of the one its view was given: the view is
        // not cleared by it.
        r.made(0xb0, (0x10_0000, 0x20_0000), "staging", 8_500);
        let lines = report(&stall, &ring, Some(&r));
        let clamp = lines.iter().find(|l| l.contains("indirect clamp dst")).expect("the view is said");
        assert!(
            clamp.ends_with(
                "NOT IN THE BUFFER IT WAS GIVEN; inside staging 0x100000..0x200000, made at 8.5 s, which was made after \
                 the submission was sent: the buffer the view was given is gone; it was taken from list scratch \
                 0x100000..0x500000, made at 1.0 s, gone at 8.0 s"
            ),
            "{clamp}"
        );
        assert!(lines[4].ends_with("0 outside every live buffer, 1 in a buffer made after it was sent"), "{}", lines[4]);
        // Negative control: the budget, made before the submission was sent, still clears its view.
        assert!(lines.iter().any(|l| l.ends_with("inside indirect budgets 0x800000..0x800100, made at 1.0 s (alive)")));
        // Checked as it is bound (no send time), the new buffer holds it: no finding.
        let mut checker = Checker::default();
        assert_eq!(checker.bound(&r, Tag::of("indirect clamp dst"), None, 0x10_0040, 0x100), None);
        // A failed call is told as such, with the same work.
        let failed = Stall { failed: Some("a signal after a submission; device removed".into()), ..stall };
        let lines = report(&failed, &ring, Some(&r));
        assert_eq!(
            lines[0],
            "hang report (VICTORY_HANG_REPORT): a call to the card failed (a signal after a submission; device removed): \
             the direct queue completed 6 of 10 sent, the compute queue 0 of 0"
        );
        assert!(lines[1].contains("the oldest unfinished is submission 7"), "{}", lines[1]);
    }
}
