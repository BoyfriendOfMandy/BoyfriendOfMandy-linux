//! The title's compute queues on a host compute queue of their own
//! (`VICTORY_ASYNC_QUEUE=on`, build plan part D5), and the plan of it that
//! came first (`VICTORY_ASYNC_QUEUE=plan`): where each host submission goes
//! and what it has to wait for there.
//!
//! With `plan` everything still runs on the one direct queue, as before; the
//! frame line says how the plan came out. With `on` (or `1`) the queue is
//! real (`super::queues`): the host lists of the title's compute lists are
//! compute lists, and a submission's parts go to the queue of their lists'
//! type, each queue with a fence of its own.
//!
//! Why the list type matters: a list runs only on a queue of its own type
//! (D3D12 refuses a compute list on a direct queue and a direct list on a
//! compute queue), and the type is chosen when the list is made, before
//! anything is recorded into it. What the layer records into the title's
//! compute lists is not all something a compute list may hold: a texture a
//! shader reads is put in both read states (0x40 | 0x80, `crate::draw`), and
//! the pixel one is a drawing state; a depth texture with a colour twin is
//! copied through a drawn pass. So on a compute list the states are cut to
//! those a compute list may name (`super::queues::compute_state`), and what
//! it cannot hold at all is cut out into a direct part while it is recorded
//! (`crate::list`'s cuts): the depth twins' copies, draws and the state they
//! set, clears, resolves, copies of depth textures. A part's prelude that
//! moves a texture out of a drawing state, or copies a twin, is a direct list
//! too. A submission is then a run of parts on the two queues, each part
//! waiting for the one before it on the other queue.
//!
//! What the plan keeps between the queues ([`Plan::place`]), each as a wait of
//! one queue for a value the other signals behind a submission (a wait for a
//! value the queue waits behind already is left out, and so is one for a
//! submission that has finished):
//!
//! - copies in the card's memory: the sends of title bytes and the compares
//!   behind the lists are numbered in the order they are sent (`relay`'s
//!   merge leaves out bytes sent after a compare's number, and each compare
//!   flags what changed since the one before it); so a submission with them
//!   waits for the last one of the other queue that had them. With the queue
//!   real the sends go on the direct queue whichever queue the lists run on,
//!   behind everything the compute queue was given (`super::queues`), and
//!   every submission of the compute queue comes behind the last that had
//!   them, whether it has some or not: a list of the compute queue may read
//!   what a send of the direct queue's put there before it was submitted;
//! - steps done on the card behind the flights (`card_steps`): they read what
//!   every submission sent before wrote, so they wait for the other queue's
//!   last submission;
//! - textures: their states are moved for a whole texture, in the order of
//!   the submissions, and only one queue may write a resource at a time; a
//!   submission that names a texture the other queue's last one named waits
//!   for that one;
//! - a wait for a memory value passed because a flight in the air will write
//!   it (`late_met_known`): behind that flight, if it is on the other queue;
//! - tile mappings made while a submission is prepared (they go to the
//!   direct queue): behind the other queue's last submission;
//! - a texture the title's compute queue names that is in a drawing state
//!   now: its state is moved by a list on the direct queue first, and the
//!   compute queue waits for that (with the queue real: the list's prelude
//!   is that direct list, a part of the submission);
//! - submissions of ours (the present's copy): behind everything.
//!
//! What it does not keep: the title's own waits for fences and for memory
//! values that are in memory already need nothing, because what they wait
//! for has landed before the waiting part is sent at all (`crate::queue`'s
//! line). Two queues writing different bytes of one buffer (the title's heap
//! is one host copy) at the same time is outside D3D12's rules ("only one
//! queue can write to a resource at a time"), as it is on the console's
//! side; the plan does not order that.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// The list type of a title queue whose work would go to the compute queue.
pub(crate) const COMPUTE: u32 = 2;

/// A host queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Engine {
    Direct = 0,
    Compute = 1,
}

/// What a submission of the title's compute queue holds that a compute list
/// cannot hold, as the layer records it now (bits of [`Ask::holds`]).
/// A texture read in both read states (0x40 | 0x80): on a compute list it
/// would be the first alone. Counted; the plan takes it as done.
pub(crate) const READ: u8 = 1;
/// A list begins or ends with a texture in a drawing state (render target,
/// depth, resolve, index, the pixel shader's read, ...) other than that read.
/// The submission stays on the direct queue.
pub(crate) const STATE: u8 = 2;
/// A depth texture with a colour twin: copied through a drawn pass. The
/// submission stays on the direct queue.
pub(crate) const TWINS: u8 = 4;
/// A texture it names is in a drawing state now: the move out of it is
/// made on the direct queue first ([`Why::Handoff`]).
pub(crate) const NOW: u8 = 8;

/// The resource state bits a compute list may name: vertex and constant
/// buffer, unordered access, non-pixel shader resource, indirect argument,
/// copy destination and source, acceleration structure.
pub(crate) const COMPUTE_STATES: u32 = 0x1 | 0x8 | 0x40 | 0x200 | 0x400 | 0x800 | 0x40_0000;
/// The pixel shader's read state.
const PIXEL_READ: u32 = 0x80;

/// What [`READ`] and [`STATE`] say of a texture a list begins with `first`
/// and ends with `last`.
pub(crate) fn holds_of(first: u32, last: u32) -> u8 {
    let drawing = (first | last) & !COMPUTE_STATES;
    if drawing == 0 {
        0
    } else if drawing == PIXEL_READ {
        READ
    } else {
        STATE
    }
}

/// Why a submission waits for the other queue.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    Card = 0,
    Steps,
    Texture,
    Value,
    Tiles,
    Handoff,
    Ours,
    /// With the queue real: the layer's sends on the direct queue (copies in
    /// the card's memory, tile mappings) behind every flight of the compute
    /// queue (`super::queues`).
    Sends,
    /// With the queue real and the relay: the compute queue behind the
    /// relay's fetch of card copies' pieces on the direct queue.
    Fetch,
    /// With the queue real: a part of a submission behind its part before,
    /// on the other queue.
    Parts,
}
pub(crate) const WHYS: usize = 10;

/// What is known of a submission when it is sent.
pub(crate) struct Ask<'a> {
    /// Its number among the submissions started.
    pub(crate) number: u64,
    /// The list type of the title queue it was given to (`None`: ours).
    pub(crate) title: Option<u32>,
    /// [`READ`], [`STATE`], [`TWINS`], [`NOW`].
    pub(crate) holds: u8,
    /// It has sends to copies in the card's memory or a compare behind it.
    pub(crate) card: bool,
    /// Steps of it are done on the card behind the flights.
    pub(crate) steps: bool,
    /// Tiles were mapped while it was prepared.
    pub(crate) tiles: bool,
    /// The host textures its lists name.
    pub(crate) textures: &'a [usize],
    /// The number of the submission whose bottom-of-pipe write met a wait
    /// it passed (0: none).
    pub(crate) after: u64,
    /// With the queue real: the queue its first part goes to (`None`: the
    /// plan chooses, [`Plan::place`]).
    pub(crate) engine: Option<Engine>,
}

/// Where a submission would go: the queue, the value signalled behind it
/// there, and the wait put before it, if one is needed (the other queue's
/// value, and why).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Placed {
    pub(crate) engine: Engine,
    pub(crate) value: u64,
    pub(crate) wait: Option<(u64, Why)>,
}

/// A submission as the plan remembers it: number, queue, value.
type Sent = (u64, Engine, u64);

/// How many submissions are remembered for the waits for memory values
/// (a frame has about thirty).
const REMEMBERED: usize = 4096;

/// The two queues' order ([`Plan::place`]).
#[derive(Default)]
pub(crate) struct Plan {
    /// The value signalled behind the last submission on each queue.
    sent: [u64; 2],
    /// The other queue's value each queue waits behind already.
    waited: [u64; 2],
    /// Each queue's last submission, and its last with copies in the
    /// card's memory.
    last: [Option<Sent>; 2],
    card: [Option<Sent>; 2],
    /// The last submission that named each texture.
    textures: HashMap<usize, Sent>,
    /// The submissions lately, in order.
    recent: VecDeque<Sent>,
}

impl Plan {
    /// What `ask`, whose first part goes to `engine`, has to come behind on
    /// the other queue: the highest value, and why. `real`: the queue is real
    /// (with it, a submission with copies in the card's memory comes behind
    /// everything the other queue was given, and every submission behind the
    /// other queue's last that had them: see the file).
    fn behind_of(&self, ask: &Ask, engine: Engine, finished: u64, real: bool) -> Option<(u64, Why)> {
        let o = 1 - engine as usize;
        let mut need: Option<(u64, Why)> = None;
        let mut behind = |dep: Option<Sent>, why: Why| {
            if let Some((number, on, value)) = dep
                && on != engine
                && number > finished
                && need.is_none_or(|(v, _)| value > v)
            {
                need = Some((value, why));
            }
        };
        if ask.title.is_none() {
            behind(self.last[o], Why::Ours);
        }
        if ask.steps {
            behind(self.last[o], Why::Steps);
        }
        if ask.tiles {
            behind(self.last[o], Why::Tiles);
        }
        if ask.card {
            behind(if real { self.last[o] } else { self.card[o] }, Why::Card);
        }
        if real {
            behind(self.card[o], Why::Card);
        }
        for t in ask.textures {
            behind(self.textures.get(t).copied(), Why::Texture);
        }
        if ask.after > finished {
            let at = self.recent.partition_point(|s| s.0 < ask.after);
            behind(self.recent.get(at).copied().filter(|s| s.0 == ask.after), Why::Value);
        }
        need
    }

    /// Places the submission `ask` sent now; `finished`: the submissions up to
    /// this number have finished (nothing waits for them).
    pub(crate) fn place(&mut self, ask: &Ask, finished: u64) -> Placed {
        let engine = ask.engine.unwrap_or(match ask.title {
            Some(COMPUTE) if ask.holds & (STATE | TWINS) == 0 => Engine::Compute,
            _ => Engine::Direct,
        });
        let q = engine as usize;
        // What it has to come behind, on the other queue: the highest value.
        let mut need = self.behind_of(ask, engine, finished, false);
        let mut behind = |dep: Option<Sent>, why: Why| {
            if let Some((number, on, value)) = dep
                && on != engine
                && number > finished
                && need.is_none_or(|(v, _)| value > v)
            {
                need = Some((value, why));
            }
        };
        if engine == Engine::Compute && ask.holds & NOW != 0 {
            // A list of the direct queue's, after everything sent there,
            // with a signal of its own.
            self.sent[Engine::Direct as usize] += 1;
            let handoff = (u64::MAX, Engine::Direct, self.sent[Engine::Direct as usize]);
            self.last[Engine::Direct as usize] = Some(handoff);
            behind(Some(handoff), Why::Handoff);
        }
        let wait = need.filter(|&(value, _)| value > self.waited[q]);
        if let Some((value, _)) = wait {
            self.waited[q] = value;
        }
        self.sent[q] += 1;
        let sent = (ask.number, engine, self.sent[q]);
        self.last[q] = Some(sent);
        if ask.card {
            self.card[q] = Some(sent);
        }
        for &t in ask.textures {
            self.textures.insert(t, sent);
        }
        if self.textures.len() > 4 * REMEMBERED {
            self.textures.retain(|_, s| s.0 > finished);
        }
        self.recent.push_back(sent);
        if self.recent.len() > REMEMBERED {
            self.recent.pop_front();
        }
        Placed {
            engine,
            value: self.sent[q],
            wait,
        }
    }

    /// With the queue real: what `ask`, whose first part goes to `engine`,
    /// waits for on the other queue's fence ([`Plan::place`]'s reasons), if
    /// it is above `waited`, the value that queue waits behind already.
    pub(crate) fn needs(&self, ask: &Ask, engine: Engine, finished: u64, waited: u64) -> Option<(u64, Why)> {
        self.behind_of(ask, engine, finished, true).filter(|&(value, _)| value > waited)
    }

    /// With the queue real: `ask` went. `signalled`: the value signalled
    /// behind its last part on each queue it used, `end` the queue and value
    /// behind its last part (behind everything of it: its parts wait each for
    /// the one before). What it named is remembered by `end`; its copies in
    /// the card's memory by the direct queue's value (where they go).
    pub(crate) fn went(&mut self, ask: &Ask, finished: u64, signalled: [Option<u64>; 2], end: (Engine, u64)) {
        for (q, value) in signalled.iter().enumerate() {
            if let Some(&value) = value.as_ref() {
                let engine = if q == 0 { Engine::Direct } else { Engine::Compute };
                self.last[q] = Some((ask.number, engine, value));
                self.sent[q] = self.sent[q].max(value);
            }
        }
        let sent = (ask.number, end.0, end.1);
        if ask.card {
            let direct = signalled[Engine::Direct as usize].map(|v| (ask.number, Engine::Direct, v));
            self.card[Engine::Direct as usize] = direct.or(Some(sent));
        }
        for &t in ask.textures {
            self.textures.insert(t, sent);
        }
        if self.textures.len() > 4 * REMEMBERED {
            self.textures.retain(|_, s| s.0 > finished);
        }
        self.recent.push_back(sent);
        if self.recent.len() > REMEMBERED {
            self.recent.pop_front();
        }
    }
}

/// What `VICTORY_ASYNC_QUEUE` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// Unset, `0` or anything else: one host queue, as before.
    Off,
    /// `plan`: planned for two queues and counted; everything runs on the
    /// direct queue.
    Plan,
    /// `on` or `1` (and `on` under `VICTORY_ARCH=new`): the title's compute
    /// queues on a host compute queue (build plan part D5).
    Queue,
}

/// [`Mode`] for a value of the switch.
pub(crate) fn mode_from(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("plan") => Mode::Plan,
        Some("1" | "on") => Mode::Queue,
        _ => Mode::Off,
    }
}

/// The switch's [`Mode`], read once ([`crate::switch::level`]: its own
/// value, else `on` under `VICTORY_ARCH=new`).
///
/// The gameplay frame is about 45 ms, and the card is busy for most of it
/// running about 11,000 small commands at 130-140 W of its 220: it waits on
/// itself more than it works. A frame timeline (tl.190) had the submission
/// the title waited for stand 7.2 ms sent and not begun, behind other work
/// on the one queue. The title runs part of its work on compute queues of
/// its own, beside its drawing, and on the console that work overlaps. A
/// standing frame's compute queue had about 1.6 ms of the card's work (M,
/// run d239 against timing run d183), so the queue is for that overlap, not
/// for the card's time as a whole. `plan` says how many submissions would
/// go there, how many would stay for what they hold, and how many waits
/// between the queues it takes; `on` sends them.
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let asked = crate::switch::level("VICTORY_ASYNC_QUEUE");
        let mode = mode_from(asked.as_deref());
        match mode {
            Mode::Plan => tracing::info!(
                "submissions are planned for a compute queue beside the direct queue (VICTORY_ASYNC_QUEUE=plan); everything runs as before"
            ),
            Mode::Queue => tracing::info!(
                "the title's compute queues run on a host compute queue beside the direct queue (VICTORY_ASYNC_QUEUE={})",
                asked.as_deref().unwrap_or("on")
            ),
            Mode::Off => {}
        }
        mode
    })
}

/// Whether submissions are planned for two queues, or sent to them
/// (`plan` or `on`; off by default).
pub(crate) fn on() -> bool {
    mode() != Mode::Off
}

/// Whether the title's compute queues run on a host compute queue
/// (`VICTORY_ASYNC_QUEUE=on`; the host makes it then, `super::queues`).
pub(crate) fn real() -> bool {
    mode() == Mode::Queue
}

thread_local! {
    /// The title queue whose submission this thread sends now: its list
    /// type, the submission a wait it passed relies on, and the queue (its
    /// address) ([`for_title`]).
    static TITLE: std::cell::Cell<Option<(u32, u64, usize)>> = const { std::cell::Cell::new(None) };
    /// The title queue (its address) whose submission this thread sends,
    /// whatever its type is known as (0: none, ours).
    static QUEUE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Runs `send`, which sends a submission of title queue `queue` (its
/// address) whose lists are of type `kind`; `after` as in [`Ask::after`].
pub(crate) fn for_title<R>(queue: usize, kind: Option<u32>, after: u64, send: impl FnOnce() -> R) -> R {
    let was = TITLE.replace(kind.map(|k| (k, after, queue)));
    let was_queue = QUEUE.replace(queue);
    let sent = send();
    TITLE.set(was);
    QUEUE.set(was_queue);
    sent
}

/// The title queue (its address) whose submission this thread sends; 0 for
/// a submission of ours (build plan C2 tells flights by it, `crate::host`).
pub(crate) fn title_queue() -> usize {
    QUEUE.get()
}

/// The list type of the title queue whose submission this thread sends.
#[cfg(feature = "diagnostics")]
pub(crate) fn title_kind() -> Option<u32> {
    TITLE.get().map(|t| t.0)
}

/// Waits for memory values passed because a flight will write them, by the
/// title queue that passed them (its address) and the flight's number.
static AFTER: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

/// Queue `queue` passed `wait`: if a flight in the air meets it, its next
/// submission comes behind that flight.
pub(crate) fn value_passed(queue: usize, wait: &crate::list::ValueWait) {
    if !on() {
        return;
    }
    let Some(by) = super::late_met_by(wait) else {
        return;
    };
    let mut after = AFTER.lock().unwrap_or_else(|e| e.into_inner());
    match after.iter_mut().find(|a| a.0 == queue) {
        Some(a) => a.1 = a.1.max(by),
        None => after.push((queue, by)),
    }
}

/// What queue `queue`'s next submission comes behind ([`value_passed`]; 0:
/// nothing), taken.
pub(crate) fn take_after(queue: usize) -> u64 {
    if !on() {
        return 0;
    }
    let mut after = AFTER.lock().unwrap_or_else(|e| e.into_inner());
    match after.iter().position(|a| a.0 == queue) {
        Some(i) => after.swap_remove(i).1,
        None => 0,
    }
}

/// Tile mappings put on the direct queue so far ([`Ask::tiles`]).
static TILES: AtomicU64 = AtomicU64::new(0);

/// Tiles were mapped on the direct queue.
pub(crate) fn tiles_mapped() {
    TILES.fetch_add(1, Relaxed);
}

/// What [`Host::submit`](super::Host) finds out about a submission before
/// its lists' preludes move the textures' states.
pub(crate) struct Probe {
    title: Option<(u32, u64)>,
    holds: u8,
    textures: Vec<usize>,
    tiles: u64,
}

/// Looks at the lists of a submission about to be prepared.
pub(crate) fn probe(runs: &[&super::HostList]) -> Probe {
    let mut holds = 0;
    let mut textures = Vec::new();
    for list in runs {
        let states = list.states.lock().unwrap_or_else(|e| e.into_inner());
        for (key, (first, last, copy)) in states.iter() {
            textures.push(*key);
            holds |= holds_of(*first, *last);
            if copy.state.load(Relaxed) & !COMPUTE_STATES != 0 {
                holds |= NOW;
            }
        }
        drop(states);
        if !list.twins.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            holds |= TWINS;
        }
    }
    textures.sort_unstable();
    textures.dedup();
    Probe {
        title: TITLE.get().map(|t| (t.0, t.1)),
        holds,
        textures,
        tiles: TILES.load(Relaxed),
    }
}

static PLAN: Mutex<Option<Plan>> = Mutex::new(None);

/// Since the last frame line: submissions by the title queue's type (direct,
/// compute, copy, ours or not known); lists of the compute queues'; of
/// those submissions, the ones with [`READ`], [`STATE`], [`TWINS`], [`NOW`],
/// the ones placed on the compute queue, and those of them without a wait;
/// waits of the compute queue for the direct one; with the queue real, the
/// submissions in parts on both queues; waits by [`Why`].
static STATS: [AtomicU64; 13 + WHYS] = [const { AtomicU64::new(0) }; 13 + WHYS];
const LISTS: usize = 4;
const HELD: usize = 5;
const PLACED: usize = 9;
const FREE: usize = 10;
const COMPUTE_WAITS: usize = 11;
const BOTH: usize = 12;
const WAITS: usize = 13;

impl Probe {
    /// The submission as the plan asks about it.
    fn ask(&self, number: u64, card: bool, steps: bool, engine: Option<Engine>) -> Ask<'_> {
        Ask {
            number,
            title: self.title.map(|t| t.0),
            holds: self.holds,
            card,
            steps,
            tiles: TILES.load(Relaxed) != self.tiles,
            textures: &self.textures,
            after: self.title.map_or(0, |t| t.1),
            engine,
        }
    }
}

/// Counts a submission of the title queue of type `title`, with `lists`
/// host lists and what it holds.
fn counted(title: Option<u32>, holds: u8, lists: usize) {
    let by = match title {
        Some(0) => 0,
        Some(COMPUTE) => 1,
        Some(3) => 2,
        _ => 3,
    };
    STATS[by].fetch_add(1, Relaxed);
    if title == Some(COMPUTE) {
        STATS[LISTS].fetch_add(lists as u64, Relaxed);
        for (i, bit) in [READ, STATE, TWINS, NOW].into_iter().enumerate() {
            if holds & bit != 0 {
                STATS[HELD + i].fetch_add(1, Relaxed);
            }
        }
    }
}

/// A wait of `engine`'s queue for the other one, for `why`.
pub(crate) fn waited(engine: Engine, why: Why) {
    STATS[WAITS + why as usize].fetch_add(1, Relaxed);
    if engine == Engine::Compute {
        STATS[COMPUTE_WAITS].fetch_add(1, Relaxed);
    }
}

/// Places a submission ([`Plan::place`]): `number` as in [`Ask::number`],
/// `card` and `steps` as there, `lists` its host lists, `finished` as there.
pub(crate) fn place(probe: Probe, number: u64, card: bool, steps: bool, lists: usize, finished: u64) {
    let ask = probe.ask(number, card, steps, None);
    let placed = {
        let mut plan = PLAN.lock().unwrap_or_else(|e| e.into_inner());
        plan.get_or_insert_with(Plan::default).place(&ask, finished)
    };
    counted(ask.title, ask.holds, lists);
    if placed.engine == Engine::Compute {
        STATS[PLACED].fetch_add(1, Relaxed);
        if placed.wait.is_none() {
            STATS[FREE].fetch_add(1, Relaxed);
        }
    }
    if let Some((_, why)) = placed.wait {
        waited(placed.engine, why);
    }
}

/// With the queue real ([`Plan::needs`]): what a submission whose first part
/// goes to `engine` waits for on the other queue's fence, above `waited`.
pub(crate) fn needs(probe: &Probe, number: u64, card: bool, steps: bool, engine: Engine, finished: u64, waited: u64) -> Option<(u64, Why)> {
    let ask = probe.ask(number, card, steps, Some(engine));
    let plan = PLAN.lock().unwrap_or_else(|e| e.into_inner());
    plan.as_ref().and_then(|plan| plan.needs(&ask, engine, finished, waited))
}

/// With the queue real ([`Plan::went`]): the submission went, in parts on
/// the queues `signalled` names, ending at `end`; `waited`: its first part
/// waited for the other queue (counted by the sender).
#[allow(clippy::too_many_arguments)]
pub(crate) fn went(
    probe: Probe,
    number: u64,
    card: bool,
    steps: bool,
    lists: usize,
    finished: u64,
    signalled: [Option<u64>; 2],
    end: (Engine, u64),
    waited: bool,
) {
    let ask = probe.ask(number, card, steps, Some(end.0));
    {
        let mut plan = PLAN.lock().unwrap_or_else(|e| e.into_inner());
        plan.get_or_insert_with(Plan::default).went(&ask, finished, signalled, end);
    }
    counted(ask.title, ask.holds, lists);
    if signalled[Engine::Compute as usize].is_some() {
        STATS[PLACED].fetch_add(1, Relaxed);
        if !waited {
            STATS[FREE].fetch_add(1, Relaxed);
        }
        if signalled[Engine::Direct as usize].is_some() {
            STATS[BOTH].fetch_add(1, Relaxed);
        }
        crate::tiers::count(crate::tiers::Count::ComputeSubmits, 1);
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let s: Vec<f64> = STATS.iter().map(|s| s.swap(0, Relaxed) as f64 / frames).collect();
    let waits: f64 = s[WAITS..].iter().sum();
    let (how, went) = if real() {
        ("VICTORY_ASYNC_QUEUE=on; the compute queue's lists run on the host's compute queue", "went to the compute queue")
    } else {
        ("VICTORY_ASYNC_QUEUE; everything runs on the direct queue", "would go to a compute queue")
    };
    tracing::info!(
        "two host queues per frame ({how}): submissions of the \
         title's direct queue {:.1}, of its compute queues {:.1} ({:.1} lists), of its copy queues {:.1}, ours or not known {:.1}; \
         of the compute queues' submissions, {:.1} read a texture in both read states (a compute list names the first \
         alone), {:.1} begin or end a texture in a drawing state and {:.1} copy depth twins (both stay on the direct queue), \
         {:.1} name a texture in a drawing state now (moved on the direct queue first); {:.1} {went}, \
         {:.1} of them without a wait, {:.1} in parts on both queues; waits between the queues {waits:.1}, {:.1} of them by \
         the compute queue: for copies in the card's memory {:.1}, steps on the card {:.1}, textures {:.1}, memory values a \
         flight of the other queue writes {:.1}, tile mappings {:.1}, a texture's state moved first {:.1}, ours {:.1}, the \
         direct queue's sends behind the compute queue {:.1}, the relay's fetch {:.1}, a submission's parts {:.1}",
        s[0],
        s[1],
        s[LISTS],
        s[2],
        s[3],
        s[HELD],
        s[HELD + 1],
        s[HELD + 2],
        s[HELD + 3],
        s[PLACED],
        s[FREE],
        s[BOTH],
        s[COMPUTE_WAITS],
        s[WAITS + Why::Card as usize],
        s[WAITS + Why::Steps as usize],
        s[WAITS + Why::Texture as usize],
        s[WAITS + Why::Value as usize],
        s[WAITS + Why::Tiles as usize],
        s[WAITS + Why::Handoff as usize],
        s[WAITS + Why::Ours as usize],
        s[WAITS + Why::Sends as usize],
        s[WAITS + Why::Fetch as usize],
        s[WAITS + Why::Parts as usize],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(number: u64, title: Option<u32>) -> Ask<'static> {
        Ask {
            number,
            title,
            holds: 0,
            card: false,
            steps: false,
            tiles: false,
            textures: &[],
            after: 0,
            engine: None,
        }
    }

    const DIRECT: Option<u32> = Some(0);
    const COMPUTE_QUEUE: Option<u32> = Some(COMPUTE);

    /// The title's direct and copy queues stay on the direct queue, its
    /// compute queues go to the compute queue; each queue counts its own
    /// values, and nothing waits where nothing is shared.
    #[test]
    fn queues_are_kept_apart_and_count_their_own_values() {
        let mut plan = Plan::default();
        let a = plan.place(&ask(1, DIRECT), 0);
        let b = plan.place(&ask(2, COMPUTE_QUEUE), 0);
        let c = plan.place(&ask(3, Some(3)), 0);
        let d = plan.place(&ask(4, COMPUTE_QUEUE), 0);
        assert_eq!((a.engine, a.value, a.wait), (Engine::Direct, 1, None));
        assert_eq!((b.engine, b.value, b.wait), (Engine::Compute, 1, None));
        assert_eq!((c.engine, c.value), (Engine::Direct, 2));
        assert_eq!((d.engine, d.value, d.wait), (Engine::Compute, 2, None));
    }

    /// A texture named on both queues: the second comes behind the first,
    /// on the other queue; on the same queue the order is the queue's.
    #[test]
    fn a_texture_shared_between_the_queues_is_waited_for() {
        let mut plan = Plan::default();
        let t = [0x1000usize];
        plan.place(&Ask { textures: &t, ..ask(1, DIRECT) }, 0);
        plan.place(&Ask { textures: &t, ..ask(2, DIRECT) }, 0);
        let c = plan.place(&Ask { textures: &t, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((2, Why::Texture)));
        let d = plan.place(&Ask { textures: &t, ..ask(4, DIRECT) }, 0);
        assert_eq!((d.engine, d.wait), (Engine::Direct, Some((1, Why::Texture))));
        let e = plan.place(&Ask { textures: &t, ..ask(5, DIRECT) }, 0);
        assert_eq!(e.wait, None, "named last on the same queue");
    }

    /// A wait for a value the queue waits behind already is left out, and so
    /// is one for a submission that has finished.
    #[test]
    fn waits_are_only_put_where_they_are_new() {
        let mut plan = Plan::default();
        let (t, u) = ([1usize], [2usize]);
        plan.place(&Ask { textures: &t, ..ask(1, DIRECT) }, 0);
        plan.place(&Ask { textures: &u, ..ask(2, DIRECT) }, 0);
        let c = plan.place(&Ask { textures: &u, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((2, Why::Texture)));
        // Texture 1 was last named by the direct queue's 1: behind it already.
        let d = plan.place(&Ask { textures: &t, ..ask(4, COMPUTE_QUEUE) }, 0);
        assert_eq!(d.wait, None);
        plan.place(&Ask { textures: &t, ..ask(5, DIRECT) }, 0);
        // Submission 5 has finished: nothing to wait for.
        let f = plan.place(&Ask { textures: &t, ..ask(6, COMPUTE_QUEUE) }, 5);
        assert_eq!(f.wait, None);
    }

    /// Copies in the card's memory chain the queues: a submission with them
    /// comes behind the other queue's last one with them, not behind the rest.
    #[test]
    fn copies_in_the_cards_memory_are_sent_in_one_order() {
        let mut plan = Plan::default();
        plan.place(&Ask { card: true, ..ask(1, DIRECT) }, 0);
        plan.place(&ask(2, DIRECT), 0);
        let c = plan.place(&Ask { card: true, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!(c.wait, Some((1, Why::Card)));
        let d = plan.place(&ask(4, COMPUTE_QUEUE), 0);
        assert_eq!(d.wait, None);
        let e = plan.place(&Ask { card: true, ..ask(5, DIRECT) }, 0);
        assert_eq!(e.wait, Some((1, Why::Card)), "behind the compute queue's first, its only one with copies");
    }

    /// Steps on the card, tile mappings and submissions of ours come behind
    /// everything the other queue was given.
    #[test]
    fn steps_tiles_and_ours_wait_for_everything_before() {
        let mut plan = Plan::default();
        plan.place(&ask(1, COMPUTE_QUEUE), 0);
        plan.place(&ask(2, COMPUTE_QUEUE), 0);
        let s = plan.place(&Ask { steps: true, ..ask(3, DIRECT) }, 0);
        assert_eq!(s.wait, Some((2, Why::Steps)));
        plan.place(&ask(4, COMPUTE_QUEUE), 0);
        let o = plan.place(&ask(5, None), 0);
        assert_eq!((o.engine, o.wait), (Engine::Direct, Some((3, Why::Ours))));
        plan.place(&ask(6, DIRECT), 0);
        let t = plan.place(&Ask { tiles: true, ..ask(7, COMPUTE_QUEUE) }, 0);
        assert_eq!(t.wait, Some((3, Why::Tiles)));
    }

    /// A wait for a memory value passed because a flight will write it: behind
    /// that flight if it is on the other queue, nothing if it is on the same
    /// one or has finished.
    #[test]
    fn a_value_a_flight_writes_is_waited_for_on_the_other_queue() {
        let mut plan = Plan::default();
        plan.place(&ask(1, DIRECT), 0);
        plan.place(&ask(2, COMPUTE_QUEUE), 0);
        plan.place(&ask(3, DIRECT), 0);
        let a = plan.place(&Ask { after: 1, ..ask(4, COMPUTE_QUEUE) }, 0);
        assert_eq!(a.wait, Some((1, Why::Value)));
        let b = plan.place(&Ask { after: 2, ..ask(5, COMPUTE_QUEUE) }, 0);
        assert_eq!(b.wait, None, "the same queue");
        let c = plan.place(&Ask { after: 4, ..ask(6, DIRECT) }, 4);
        assert_eq!(c.wait, None, "finished");
        let d = plan.place(&Ask { after: 5, ..ask(7, DIRECT) }, 4);
        assert_eq!(d.wait, Some((3, Why::Value)));
    }

    /// A compute submission whose lists hold what a compute list cannot stays
    /// on the direct queue; one that names a texture in a drawing state has
    /// that state moved on the direct queue first, behind everything there.
    #[test]
    fn what_a_compute_list_cannot_hold_keeps_it_on_the_direct_queue() {
        let mut plan = Plan::default();
        plan.place(&ask(1, DIRECT), 0);
        for holds in [STATE, TWINS, STATE | READ] {
            let p = plan.place(&Ask { holds, ..ask(2, COMPUTE_QUEUE) }, 0);
            assert_eq!(p.engine, Engine::Direct);
        }
        let r = plan.place(&Ask { holds: READ, ..ask(3, COMPUTE_QUEUE) }, 0);
        assert_eq!((r.engine, r.wait), (Engine::Compute, None));
        let n = plan.place(&Ask { holds: NOW, ..ask(4, COMPUTE_QUEUE) }, 0);
        // Direct: 1, then the three kept, then the handoff's own signal.
        assert_eq!((n.engine, n.wait), (Engine::Compute, Some((5, Why::Handoff))));
        let after = plan.place(&ask(5, DIRECT), 0);
        assert_eq!(after.value, 6);
    }

    /// `VICTORY_ASYNC_QUEUE`: `plan` plans, `on` and `1` are the queue (built now; stage 0 read `on` as `plan`),
    /// anything else is off.
    #[test]
    fn the_switch_reads_plan_and_the_queue() {
        assert_eq!(mode_from(None), Mode::Off);
        assert_eq!(mode_from(Some("plan")), Mode::Plan);
        assert_eq!(mode_from(Some("on")), Mode::Queue);
        assert_eq!(mode_from(Some("1")), Mode::Queue);
        assert_eq!(mode_from(Some(" on ")), Mode::Queue);
        for junk in ["0", "", "yes", "2", "off"] {
            assert_eq!(mode_from(Some(junk)), Mode::Off, "{junk:?}");
        }
        // Under `VICTORY_ARCH=new` the value is unset since Session X4 (`crate::switch`'s test): off, as under old;
        // its own row names it.
        let level = victory_core::arch::level_from(None, victory_core::arch::Arch::New, "VICTORY_ASYNC_QUEUE");
        assert_eq!(mode_from(level.as_deref()), Mode::Off);
        let on = Some(std::ffi::OsStr::new("on"));
        let level = victory_core::arch::level_from(on, victory_core::arch::Arch::New, "VICTORY_ASYNC_QUEUE");
        assert_eq!(mode_from(level.as_deref()), Mode::Queue);
        let level = victory_core::arch::level_from(None, victory_core::arch::Arch::Old, "VICTORY_ASYNC_QUEUE");
        assert_eq!(mode_from(level.as_deref()), Mode::Off);
    }

    /// With the queue real, a submission is remembered by the values its parts were signalled at.
    fn went(plan: &mut Plan, ask: &Ask, signalled: [Option<u64>; 2], end: (Engine, u64)) {
        plan.went(ask, 0, signalled, end);
    }

    /// The queue real: the plan's waits are the actual fences' values. A compute submission comes behind the last
    /// direct one with copies in the card's memory, whether it has some or not; one with them comes behind
    /// everything the compute queue was given; what the other queue waits behind already is left out.
    #[test]
    fn with_the_queue_real_the_waits_are_the_fences_values() {
        use Engine::{Compute as C, Direct as D};
        let mut plan = Plan::default();
        // Direct 1 at value 7, with sends; then compute 2 at its value 3.
        let one = Ask { card: true, ..ask(1, DIRECT) };
        assert_eq!(plan.needs(&one, D, 0, 0), None);
        went(&mut plan, &one, [Some(7), None], (D, 7));
        let two = ask(2, COMPUTE_QUEUE);
        assert_eq!(plan.needs(&two, C, 0, 0), Some((7, Why::Card)), "behind the sends of the direct queue");
        assert_eq!(plan.needs(&two, C, 0, 7), None, "waited behind already");
        assert_eq!(plan.needs(&two, C, 1, 0), None, "finished");
        went(&mut plan, &two, [None, Some(3)], (C, 3));
        // Direct 3 with a compare: behind all the compute queue was given.
        let three = Ask { card: true, ..ask(3, DIRECT) };
        assert_eq!(plan.needs(&three, D, 0, 0), Some((3, Why::Card)));
        // Direct 4, nothing shared: free.
        assert_eq!(plan.needs(&ask(4, DIRECT), D, 0, 0), None);
        // Ours: behind all of the compute queue.
        assert_eq!(plan.needs(&ask(5, None), D, 0, 0), Some((3, Why::Ours)));
    }

    /// The queue real: a submission in parts on both queues is behind all its parts at its end; what it named is
    /// waited for there, its copies in the card's memory at the direct queue's value; a memory value a flight writes
    /// at that flight's end.
    #[test]
    fn with_the_queue_real_a_submission_in_parts_is_waited_for_at_its_end() {
        use Engine::{Compute as C, Direct as D};
        let mut plan = Plan::default();
        let t = [0x2000usize];
        // Compute 1: a direct prelude (value 4), then its lists on the compute queue (value 9), and sends ahead.
        let one = Ask { textures: &t, card: true, ..ask(1, COMPUTE_QUEUE) };
        went(&mut plan, &one, [Some(4), Some(9)], (C, 9));
        // A direct submission naming the texture: behind the compute part, where the texture was named last.
        let two = Ask { textures: &t, ..ask(2, DIRECT) };
        assert_eq!(plan.needs(&two, D, 0, 0), Some((9, Why::Texture)));
        // A later compute submission: behind the direct part with the sends (the queue's own order does the rest).
        assert_eq!(plan.needs(&ask(3, COMPUTE_QUEUE), C, 0, 0), Some((4, Why::Card)));
        // A direct one whose queue passed a value the first one's flight writes: behind its end.
        let four = Ask { after: 1, ..ask(4, DIRECT) };
        assert_eq!(plan.needs(&four, D, 0, 0), Some((9, Why::Value)));
        // Steps on the card, tiles: behind the other queue's last value.
        assert_eq!(plan.needs(&Ask { steps: true, ..ask(5, DIRECT) }, D, 0, 0), Some((9, Why::Steps)));
        assert_eq!(plan.needs(&Ask { tiles: true, ..ask(5, DIRECT) }, D, 0, 0), Some((9, Why::Tiles)));
    }

    /// Negative control: the plan as it planned (not real) keeps its own order: a compute submission without copies
    /// in the card's memory does not wait for the direct queue's sends. With the queue real it does: the rule that
    /// was added is what orders it.
    #[test]
    fn without_the_real_rule_a_compute_submission_passes_the_sends() {
        let mut plan = Plan::default();
        plan.place(&Ask { card: true, ..ask(1, DIRECT) }, 0);
        let p = plan.place(&ask(2, COMPUTE_QUEUE), 0);
        assert_eq!((p.engine, p.wait), (Engine::Compute, None));
        let mut real = Plan::default();
        went(&mut real, &Ask { card: true, ..ask(1, DIRECT) }, [Some(1), None], (Engine::Direct, 1));
        assert!(real.needs(&ask(2, COMPUTE_QUEUE), Engine::Compute, 0, 0).is_some());
    }

    /// The states a list begins and ends a texture with: the compute ones
    /// pass, the pixel shader's read alone is a read, anything else drawing.
    #[test]
    fn states_are_sorted_into_what_a_compute_list_may_name() {
        assert_eq!(holds_of(0x8, 0x40), 0);
        assert_eq!(holds_of(0x40 | 0x80, 0x8), READ);
        assert_eq!(holds_of(0x4, 0x40), STATE);
        assert_eq!(holds_of(0x20 | 0x40 | 0x80, 0x40), STATE);
        assert_eq!(holds_of(0x0, 0x800), 0);
    }
}
