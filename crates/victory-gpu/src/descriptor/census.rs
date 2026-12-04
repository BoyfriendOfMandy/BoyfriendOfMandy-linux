//! What the slots that show the grey stand-in hold now, once a window of the
//! frame log, in a diagnostics build: a look at each such slot's record in
//! the title's heap and at what the layer knows of the texture it views.
//!
//! The count by cause (`crate::standin::Cause`) says which place in the code
//! left a slot with the stand-in. It cannot say whether anything can still
//! take it away: a slot keeps its cause when the title releases the texture
//! its record views, and when its view leaves the queue of textures picked
//! by index. Session O's counts had thousands of slots "queued" for minutes
//! and thousands of an "object" for a whole run, and no way to tell slots
//! that wait for the layer from records that are dead. This tells them
//! apart ([`Holds`]), says of the views the host refused why and in which
//! formats ([`Refusal`]), and counts the texture objects that wait for a
//! first use with what their host copies would take.
//!
//! Nothing here makes, queues or uses anything: it reads.

use super::View;
use crate::object::This;
use crate::standin::{CAUSE_NAMES, Cause};

/// What a slot that shows the stand-in holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holds {
    /// No view record: never written with one, or the record's texture was
    /// released (its views are freed, and the slot's record names none).
    /// Nothing will take the stand-in away but a write of the slot.
    NoRecord,
    /// A view that gets no stand-in (a buffer's, a constant's, another
    /// dimension's): written since, and not made yet.
    Other,
    /// A view of a texture object that has its host copy: the slot is made
    /// before the next submission, or when an upload or lists have run.
    ObjectMade,
    /// A view of a texture object whose host copy the host refused.
    ObjectRefused,
    /// A view of a texture object that waits for its first use, by what the
    /// texture is: a depth texture, a render target, one written through
    /// unordered access alone, or one the title fills.
    ObjectDepth,
    ObjectTarget,
    ObjectUnordered,
    ObjectFilled,
    /// A view of a texture the title placed at address 0: of nothing.
    PlacedNothing,
    /// A placed texture's view none of whose memory is mapped now.
    PlacedUnmapped,
    /// A placed texture's view, memory there, in the queue and due.
    PlacedDue,
    /// The same, in the queue and due at a later frame.
    PlacedLater,
    /// The same, not in the queue: no pass will look at it.
    PlacedNotQueued,
}

/// Their names in the line, in the order of [`Holds`].
pub(crate) const HOLDS_NAMES: [&str; 13] = [
    "no view record",
    "another kind of view",
    "an object's, its host copy made",
    "an object's, its host copy refused",
    "a depth texture's that waits for a first use",
    "a target's that waits for a first use",
    "an unordered-access texture's that waits for a first use",
    "a texture object's the title fills, no host copy yet",
    "a placed view of nothing (address 0)",
    "a placed texture's, its memory not mapped",
    "a placed texture's, in the queue and due",
    "a placed texture's, in the queue for later",
    "a placed texture's, not in the queue",
];

/// What was found of a slot's record, for [`holds`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Record {
    None,
    Other,
    /// A texture object's view: whether its host copy is made, whether the
    /// host refused it, and the texture's flags (target 1, depth 2,
    /// unordered access 4).
    Object { made: bool, refused: bool, flags: u32 },
    /// A placed texture's view: its address, whether any of its memory is
    /// mapped, and whether the queue holds the slot (`Some(true)`: due now).
    Placed { address: u64, mapped: bool, queued: Option<bool> },
}

/// What a slot whose record is `record` holds.
pub(crate) fn holds(record: Record) -> Holds {
    const TARGET: u32 = 1;
    const DEPTH: u32 = 2;
    const UNORDERED: u32 = 4;
    match record {
        Record::None => Holds::NoRecord,
        Record::Other => Holds::Other,
        Record::Object { made: true, .. } => Holds::ObjectMade,
        Record::Object { refused: true, .. } => Holds::ObjectRefused,
        Record::Object { flags, .. } if flags & DEPTH != 0 => Holds::ObjectDepth,
        Record::Object { flags, .. } if flags & TARGET != 0 => Holds::ObjectTarget,
        Record::Object { flags, .. } if flags & UNORDERED != 0 => Holds::ObjectUnordered,
        Record::Object { .. } => Holds::ObjectFilled,
        Record::Placed { address: 0, .. } => Holds::PlacedNothing,
        Record::Placed { mapped: false, .. } => Holds::PlacedUnmapped,
        Record::Placed { queued: Some(true), .. } => Holds::PlacedDue,
        Record::Placed { queued: Some(false), .. } => Holds::PlacedLater,
        Record::Placed { queued: None, .. } => Holds::PlacedNotQueued,
    }
}

/// Why the host made no view of a record ([`Cause::Refused`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Refusal {
    /// A placed texture's view at address 0: there is no texture.
    Nothing = 1,
    /// A placed texture's view for whose memory no texture could be made
    /// (the layer could make no title texture there).
    NoTexture,
    /// The host refused the texture's host copy for want of memory (it is
    /// tried again when asked for).
    HostMemory,
    /// The host refused the texture's host copy for good: its format, kind
    /// or size is one the host makes no texture of.
    HostForGood,
    /// No host copy, and no refusal noted (no device, or made elsewhere).
    NoHostCopy,
    /// The host allows no shader view of the host copy (made without shader
    /// access, or a typed depth format).
    NotAllowed,
    /// A view without a format of a typeless host copy.
    Typeless,
    /// A view in a format of another family than the host copy's.
    OtherFamily,
}

/// Their names in the line, in the order of [`Refusal`]; the first is of a
/// refusal no place noted.
pub(crate) const REFUSAL_NAMES: [&str; 9] = [
    "not noted",
    "of nothing (address 0)",
    "no texture for its memory",
    "the host copy refused for want of memory",
    "the host copy refused for good",
    "no host copy",
    "a view the host does not allow",
    "no view format of a typeless texture",
    "a view format of another family",
];

thread_local! {
    /// Why the last view this thread asked the host for was refused
    /// ([`refused`]; 0: it was not, or no place said).
    static REFUSED: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// The host makes no view of the record being made on this thread, by
/// `why`.
pub(crate) fn refused(why: Refusal) {
    REFUSED.set(why as u8);
}

/// A view is about to be made on this thread: nothing is refused yet.
pub(crate) fn making() {
    REFUSED.set(0);
}

/// The note of a slot the host made no view for (`crate::standin::Slots::note`):
/// why ([`refused`], taken), the view's format and the texture's, a byte each
/// (255: a larger number).
pub(crate) fn refusal_note(view_format: u32, texture_format: u32) -> u32 {
    note(REFUSED.replace(0), view_format, texture_format)
}

fn note(why: u8, view_format: u32, texture_format: u32) -> u32 {
    // (Bit 24: a note, also of no reason and formats 0.)
    1 << 24 | u32::from(why) | view_format.min(255) << 8 | texture_format.min(255) << 16
}

/// A note's refusal (its place in [`REFUSAL_NAMES`]), view format and
/// texture format; of no note (0), "not noted" and no formats.
pub(crate) fn noted(note: u32) -> (usize, u32, u32) {
    let why = (note & 0xff) as usize;
    (if why < REFUSAL_NAMES.len() { why } else { 0 }, note >> 8 & 0xff, note >> 16 & 0xff)
}

/// The formats a view names, for [`refusal_note`]: its own (0: none, the
/// texture's), and the texture's as the title described it.
pub(crate) fn formats(view: &View) -> (u32, u32) {
    match view {
        View::Shader(resource, desc) => (
            desc.map_or(0, |d| d[0]),
            crate::resource::texture_facts(*resource as This).map_or(0, |t| t.format),
        ),
        View::Placed(_, resource, desc) => (desc[0], crate::resource::placed_format(resource)),
        _ => (0, 0),
    }
}

/// Since the last [`take_read`]: stand-ins of views the host refused that
/// draws read through tables, by where (false: the title's slot, counted in
/// the frame log's `standin_read_refused_n`; true: the draw's own copy of the
/// table, which no count has) and by note.
static READ: std::sync::Mutex<std::collections::BTreeMap<(bool, u32), u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// A draw read, through a table, the stand-in of a view the host refused
/// with `note`; `own`: in the draw's own copy of the table.
pub(crate) fn read_refused(own: bool, note: u32) {
    *READ.lock().unwrap_or_else(|e| e.into_inner()).entry((own, note)).or_insert(0) += 1;
}

/// What [`read_refused`] counted since the last take.
pub(crate) fn take_read() -> std::collections::BTreeMap<(bool, u32), u64> {
    std::mem::take(&mut *READ.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The line of [`take_read`]'s counts over `frames` frames: the twelve with
/// the most reads, each with where, why and the formats. None without reads.
pub(crate) fn read_text(read: &std::collections::BTreeMap<(bool, u32), u64>, frames: f64) -> Option<String> {
    if read.is_empty() {
        return None;
    }
    let frames = frames.max(1.0);
    let mut by: Vec<(u64, bool, u32)> = read.iter().map(|(&(own, note), &n)| (n, own, note)).collect();
    by.sort_unstable_by_key(|&(n, own, note)| (std::cmp::Reverse(n), own, note));
    let more = by.len().saturating_sub(12);
    let said: Vec<String> = by
        .iter()
        .take(12)
        .map(|&(n, own, note)| {
            let (why, view, texture) = noted(note);
            format!(
                "{} view f{view} texture f{texture}, in {}: {:.1}",
                REFUSAL_NAMES[why],
                if own { "the draw's own table" } else { "the title's slot" },
                n as f64 / frames
            )
        })
        .collect();
    Some(format!(
        "stand-ins of views the host refused that draws read through tables, a frame, by reason and format: {}{}",
        said.join("; "),
        if more > 0 { format!("; and {more} more") } else { String::new() }
    ))
}

/// [`read_text`] in the log, of the window of `frames` frames that ends.
pub(crate) fn read_line(frames: f64) {
    if let Some(line) = read_text(&take_read(), frames) {
        tracing::info!("{line}");
    }
}

/// The census: slots that show the stand-in by cause and by what they hold,
/// with the age of the oldest of each; those the host refused by their
/// note; and the texture objects that wait for a first use with a slot
/// among them, by kind ([`Holds::ObjectDepth`] to [`Holds::ObjectFilled`]):
/// how many, and the bytes their title memory takes (about what their host
/// copies would).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    pub(crate) slots: std::collections::BTreeMap<(usize, Holds), (u64, u64)>,
    pub(crate) refused: std::collections::BTreeMap<u32, u64>,
    pub(crate) waiting: [(u64, u64); 4],
    /// The textures counted in `waiting` (each once).
    seen: std::collections::BTreeSet<usize>,
}

impl Census {
    /// A slot that shows the stand-in by the cause at `cause` in
    /// [`CAUSE_NAMES`] for `ms`, with `note`, holds `record`; `texture`:
    /// the texture object its record views and that texture's bytes.
    pub(crate) fn add(&mut self, cause: usize, ms: u64, note: u32, record: Record, texture: Option<(usize, u64)>) {
        let holds = holds(record);
        let at = self.slots.entry((cause, holds)).or_insert((0, 0));
        at.0 += 1;
        at.1 = at.1.max(ms);
        if cause == Cause::Refused as usize - 1 {
            *self.refused.entry(note).or_insert(0) += 1;
        }
        let kind = match holds {
            Holds::ObjectDepth => 0,
            Holds::ObjectTarget => 1,
            Holds::ObjectUnordered => 2,
            Holds::ObjectFilled => 3,
            _ => return,
        };
        if let Some((texture, bytes)) = texture
            && self.seen.insert(texture)
        {
            self.waiting[kind].0 += 1;
            self.waiting[kind].1 += bytes;
        }
    }

    /// The lines: by cause what the slots hold; the refused by reason and
    /// formats (the 12 with the most slots); the waiting texture objects.
    /// None of a census without slots.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.slots.is_empty() {
            return out;
        }
        let mut by_cause = Vec::new();
        for (cause, name) in CAUSE_NAMES.iter().enumerate() {
            let of: Vec<String> = self
                .slots
                .iter()
                .filter(|((c, _), _)| *c == cause)
                .map(|((_, holds), (slots, ms))| format!("{} {slots} (the oldest {ms} ms)", HOLDS_NAMES[*holds as usize]))
                .collect();
            if !of.is_empty() {
                by_cause.push(format!("{name}: {}", of.join(", ")));
            }
        }
        out.push(format!("stand-ins by what their slots hold now: {}", by_cause.join("; ")));
        if !self.refused.is_empty() {
            let mut refused: Vec<(u64, u32)> = self.refused.iter().map(|(&note, &slots)| (slots, note)).collect();
            refused.sort_unstable_by_key(|&(slots, note)| (std::cmp::Reverse(slots), note));
            let more = refused.len().saturating_sub(12);
            let said: Vec<String> = refused
                .iter()
                .take(12)
                .map(|&(slots, note)| {
                    let (why, view, texture) = noted(note);
                    format!("{} view f{view} texture f{texture}: {slots}", REFUSAL_NAMES[why])
                })
                .collect();
            out.push(format!(
                "stand-ins of views the host refused, slots by reason and format (0: none named): {}{}",
                said.join("; "),
                if more > 0 { format!("; and {more} more") } else { String::new() }
            ));
        }
        if self.waiting.iter().any(|w| w.0 != 0) {
            let [depth, target, unordered, filled] = self.waiting.map(|(n, bytes)| format!("{n} ({} MiB)", bytes >> 20));
            out.push(format!(
                "texture objects that wait for a first use with a slot that shows the stand-in, and what their memory takes: \
                 depth {depth}, targets {target}, unordered access alone {unordered}, filled by the title {filled} \
                 (VICTORY_OBJECT_TEXTURES makes them)"
            ));
        }
        out
    }
}

/// What the record `view` of a slot is ([`Record`]) and, of a texture
/// object's, the texture and its bytes. `queued`: whether the queue of
/// textures picked by index holds the slot, and due now.
fn record(view: Option<View>, queued: Option<bool>) -> (Record, Option<(usize, u64)>) {
    match view {
        None => (Record::None, None),
        Some(View::Shader(resource, _)) => match crate::resource::texture_facts(resource as This) {
            Some(t) => (
                Record::Object { made: t.made, refused: t.refused, flags: t.flags },
                Some((resource, t.bytes)),
            ),
            None => (Record::Other, None),
        },
        Some(View::Placed(false, resource, desc)) if resource[0] != 1 => {
            let address = u64::from(desc[10]) | u64::from(desc[11]) << 32;
            let len = crate::resource::placed_bytes_from(&resource, crate::resource::first_mip(&desc)).unwrap_or(1);
            let mapped = address != 0 && crate::texture::mapped_bytes(address as *const u8, len as usize) != 0;
            (Record::Placed { address, mapped, queued }, None)
        }
        Some(_) => (Record::Other, None),
    }
}

/// The census of every view heap's title slots at `now` (ms,
/// `crate::host::coarse_ms`).
pub(crate) fn take(now: u64) -> Census {
    let mut census = Census::default();
    let frame = crate::frame::current();
    // (The heaps stay while the lock is held: `mirror`.)
    let heaps = super::SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    for &(_, _, at) in heaps.iter() {
        // SAFETY: a registered heap, live while the lock is held.
        let heap = unsafe { &*(at as *const super::Heap) };
        let Some(Some(host)) = heap.host.get() else {
            continue;
        };
        for (shown, queued) in host.standin_showing(now, frame) {
            let view = heap.handle(shown.index).and_then(super::view);
            let (record, texture) = record(view, queued);
            census.add(shown.cause, shown.ms, shown.note, record, texture);
        }
    }
    census
}

/// The census's lines in the log, if `taken` says a slot shows the stand-in
/// (else no walk).
pub(crate) fn line(taken: &crate::standin::Taken, now: impl FnOnce() -> u64) {
    if taken.showing.iter().all(|&n| n == 0) {
        return;
    }
    for line in take(now()).lines() {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLDS: [Holds; 13] = [
        Holds::NoRecord,
        Holds::Other,
        Holds::ObjectMade,
        Holds::ObjectRefused,
        Holds::ObjectDepth,
        Holds::ObjectTarget,
        Holds::ObjectUnordered,
        Holds::ObjectFilled,
        Holds::PlacedNothing,
        Holds::PlacedUnmapped,
        Holds::PlacedDue,
        Holds::PlacedLater,
        Holds::PlacedNotQueued,
    ];

    /// The names are in the order of what they name.
    #[test]
    fn the_names_are_in_order() {
        for (i, holds) in HOLDS.iter().enumerate() {
            assert_eq!(*holds as usize, i);
        }
        assert_eq!(HOLDS.len(), HOLDS_NAMES.len());
        for (i, why) in [
            Refusal::Nothing,
            Refusal::NoTexture,
            Refusal::HostMemory,
            Refusal::HostForGood,
            Refusal::NoHostCopy,
            Refusal::NotAllowed,
            Refusal::Typeless,
            Refusal::OtherFamily,
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(*why as usize, i + 1);
        }
        assert_eq!(REFUSAL_NAMES.len(), Refusal::OtherFamily as usize + 1);
    }

    /// Every record is one thing, by the first rule that fits: a host copy
    /// made before a refusal, a refusal before the kind, depth before
    /// target before unordered access; address 0 before the memory, the
    /// memory before the queue.
    #[test]
    fn a_record_holds_one_thing() {
        let object = |made, refused, flags| holds(Record::Object { made, refused, flags });
        assert_eq!(holds(Record::None), Holds::NoRecord);
        assert_eq!(holds(Record::Other), Holds::Other);
        for flags in 0..16 {
            assert_eq!(object(true, false, flags), Holds::ObjectMade);
            assert_eq!(object(true, true, flags), Holds::ObjectMade);
            assert_eq!(object(false, true, flags), Holds::ObjectRefused);
            let want = match flags & 7 {
                f if f & 2 != 0 => Holds::ObjectDepth,
                f if f & 1 != 0 => Holds::ObjectTarget,
                4 => Holds::ObjectUnordered,
                _ => Holds::ObjectFilled,
            };
            assert_eq!(object(false, false, flags), want, "flags {flags}");
        }
        let placed = |address, mapped, queued| holds(Record::Placed { address, mapped, queued });
        for queued in [None, Some(false), Some(true)] {
            assert_eq!(placed(0, false, queued), Holds::PlacedNothing);
            assert_eq!(placed(0, true, queued), Holds::PlacedNothing);
            assert_eq!(placed(0x1000, false, queued), Holds::PlacedUnmapped);
        }
        assert_eq!(placed(0x1000, true, Some(true)), Holds::PlacedDue);
        assert_eq!(placed(0x1000, true, Some(false)), Holds::PlacedLater);
        assert_eq!(placed(0x1000, true, None), Holds::PlacedNotQueued);
    }

    /// A note holds what it was made of; formats past a byte are 255; no
    /// note is "not noted"; a refusal is taken once.
    #[test]
    fn a_note_holds_its_reason_and_formats() {
        for why in 0..9u8 {
            for (view, texture) in [(0, 0), (71, 71), (28, 98), (255, 1), (4_000, 300)] {
                let n = note(why, view, texture);
                assert_ne!(n, 0);
                assert_eq!(noted(n), (usize::from(why), view.min(255), texture.min(255)));
            }
        }
        assert_eq!(noted(0), (0, 0, 0));
        assert_eq!(noted(note(200, 3, 4)).0, 0, "no such reason");
        making();
        assert_eq!(noted(refusal_note(1, 2)), (0, 1, 2));
        refused(Refusal::Typeless);
        refused(Refusal::OtherFamily);
        assert_eq!(noted(refusal_note(10, 28)), (Refusal::OtherFamily as usize, 10, 28));
        assert_eq!(noted(refusal_note(10, 28)).0, 0, "taken");
        refused(Refusal::Nothing);
        making();
        assert_eq!(noted(refusal_note(0, 0)).0, 0, "a new view");
    }

    /// The reads' line: per frame, the most read first, with where and why;
    /// none without reads.
    #[test]
    fn the_reads_line() {
        assert_eq!(read_text(&Default::default(), 10.0), None);
        let mut read = std::collections::BTreeMap::new();
        read.insert((false, note(Refusal::Nothing as u8, 71, 71)), 37);
        read.insert((true, note(Refusal::OtherFamily as u8, 28, 10)), 5);
        read.insert((true, 0), 370);
        assert_eq!(
            read_text(&read, 10.0).unwrap(),
            "stand-ins of views the host refused that draws read through tables, a frame, by reason and format: not noted \
             view f0 texture f0, in the draw's own table: 37.0; of nothing (address 0) view f71 texture f71, in the title's \
             slot: 3.7; a view format of another family view f28 texture f10, in the draw's own table: 0.5"
        );
        // Counted and taken.
        let _ = take_read();
        read_refused(false, 9);
        read_refused(false, 9);
        read_refused(true, 9);
        let taken = take_read();
        assert_eq!((taken.get(&(false, 9)), taken.get(&(true, 9)), taken.len()), (Some(&2), Some(&1), 2));
        assert!(take_read().is_empty());
    }

    /// The census adds up: every slot once by cause and what it holds, the
    /// oldest of each; refused slots by note; a waiting texture once however
    /// many slots view it. Against a count made another way, over seeded
    /// slots.
    #[test]
    fn the_census_adds_up() {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        let mut census = Census::default();
        let mut all = Vec::new();
        for _ in 0..5_000 {
            let cause = next(14) as usize;
            let ms = next(400_000);
            let note = note(next(9) as u8, next(4) as u32 * 30, next(3) as u32 * 40);
            let texture = next(40) as usize + 1;
            let (record, of) = match next(4) {
                0 => (Record::None, None),
                1 => (Record::Other, None),
                2 => (
                    // (A texture is one kind: its flags by its number.)
                    Record::Object { made: next(5) == 0, refused: next(5) == 0, flags: texture as u32 % 8 },
                    Some((texture, texture as u64 * (1 << 20))),
                ),
                _ => (
                    Record::Placed { address: next(3) * 0x10000, mapped: next(2) == 0, queued: [None, Some(false), Some(true)][next(3) as usize] },
                    None,
                ),
            };
            census.add(cause, ms, note, record, of);
            all.push((cause, ms, note, record, of));
        }
        let slots: u64 = census.slots.values().map(|v| v.0).sum();
        assert_eq!(slots, 5_000);
        for (&(cause, what), &(n, oldest)) in &census.slots {
            let of: Vec<_> = all.iter().filter(|a| a.0 == cause && holds(a.3) == what).collect();
            assert_eq!((n, oldest), (of.len() as u64, of.iter().map(|a| a.1).max().unwrap()));
        }
        let refused = all.iter().filter(|a| a.0 == Cause::Refused as usize - 1).count() as u64;
        assert!(refused > 100);
        assert_eq!(census.refused.values().sum::<u64>(), refused);
        for (kind, what) in [Holds::ObjectDepth, Holds::ObjectTarget, Holds::ObjectUnordered, Holds::ObjectFilled].iter().enumerate() {
            let textures: std::collections::BTreeMap<usize, u64> =
                all.iter().filter(|a| holds(a.3) == *what).filter_map(|a| a.4).collect();
            assert!(!textures.is_empty());
            assert_eq!(census.waiting[kind], (textures.len() as u64, textures.values().sum()));
        }
    }

    /// The lines as they are read: causes in their order with what their
    /// slots hold, the refused by slots, the waiting textures in MiB; none
    /// without slots.
    #[test]
    fn the_lines() {
        assert_eq!(Census::default().lines(), Vec::<String>::new());
        let mut census = Census::default();
        let queued = Cause::Queued as usize - 1;
        let object = Cause::Object as usize - 1;
        let refused = Cause::Refused as usize - 1;
        census.add(queued, 5, 0, Record::Placed { address: 0x1000, mapped: true, queued: None }, None);
        census.add(queued, 9, 0, Record::Placed { address: 0x2000, mapped: true, queued: None }, None);
        census.add(queued, 2, 0, Record::None, None);
        census.add(object, 70, 0, Record::Object { made: false, refused: false, flags: 1 }, Some((8, 3 << 20)));
        census.add(object, 60, 0, Record::Object { made: false, refused: false, flags: 1 }, Some((8, 3 << 20)));
        census.add(object, 50, 0, Record::Object { made: false, refused: false, flags: 4 }, Some((9, 5 << 19)));
        for _ in 0..3 {
            census.add(refused, 1, note(Refusal::Nothing as u8, 71, 71), Record::Placed { address: 0, mapped: false, queued: None }, None);
        }
        census.add(refused, 4, note(Refusal::OtherFamily as u8, 28, 10), Record::Object { made: true, refused: false, flags: 0 }, None);
        assert_eq!(
            census.lines(),
            [
                "stand-ins by what their slots hold now: queued: no view record 1 (the oldest 2 ms), a placed texture's, not in \
                 the queue 2 (the oldest 9 ms); object: a target's that waits for a first use 2 (the oldest 70 ms), an \
                 unordered-access texture's that waits for a first use 1 (the oldest 50 ms); refused: an object's, its host \
                 copy made 1 (the oldest 4 ms), a placed view of nothing (address 0) 3 (the oldest 1 ms)",
                "stand-ins of views the host refused, slots by reason and format (0: none named): of nothing (address 0) view \
                 f71 texture f71: 3; a view format of another family view f28 texture f10: 1",
                "texture objects that wait for a first use with a slot that shows the stand-in, and what their memory takes: \
                 depth 0 (0 MiB), targets 1 (3 MiB), unordered access alone 1 (2 MiB), filled by the title 0 (0 MiB) \
                 (VICTORY_OBJECT_TEXTURES makes them)",
            ]
        );
        // More than twelve kinds of refusal: the twelve with the most slots.
        let mut census = Census::default();
        for view in 0..15u32 {
            for _ in 0..=view {
                census.add(refused, 0, note(Refusal::Typeless as u8, view, 0), Record::Other, None);
            }
        }
        let line = &census.lines()[1];
        assert!(line.contains("view f14 texture f0: 15; ") && line.ends_with("view f3 texture f0: 4; and 3 more"), "{line}");
    }
}
