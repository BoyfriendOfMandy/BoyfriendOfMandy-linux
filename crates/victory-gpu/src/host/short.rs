//! The relay's short path (build plan part C2, `VICTORY_RELAY_SHORT`): flights told straight from their host fence
//! ([`relay_short`]), on the thread that lands flights (`super::relay_worker`, `Host::relay_land`).

use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::INFINITE;

use super::{
    Host, LINE_LANDED, LINE_MOVED, Late, RELAY_STATS, fail, fence_reached, line, read_backs, relay, relay_each, two_queues,
};

/// The relay's short path (build plan part C2, `VICTORY_RELAY_SHORT`, a part
/// of [`crate::switch::part`] that `VICTORY_AB` can turn; it needs the relay,
/// `VICTORY_RELAY` not 0, and `VICTORY_RELAY_EACH=1`, checked once through
/// [`crate::switch::prerequisites`]).
///
/// The thread that lands flights lands them in the order they were sent, and
/// a flight's bottom-of-pipe writes and the signals behind it reach the title
/// only once it has landed. A flight with nothing to land but those (no
/// copy-back ranges, no card plan, no steps of ours, no texture read-back: a
/// buffer read-back counts as finished at its fence, `crate::fence`
/// `ReadbackCopy`) is told straight from its completed host fence instead,
/// once every earlier flight of its own title queue has been told: its
/// read-backs are done, and its writes and the signals of its queue behind
/// it reach the title ([`short_tells`]). It stays in the line, and lands in
/// its turn with nothing left to tell. A write or signal is never told while
/// an earlier one into the same fence value (or address) waits in the line
/// or is being landed: the title's value never passes a flight whose landing
/// is pending, and stays monotonic per fence. [`FINISHED`] still moves in the
/// order sent. A copy-back the title's read lock makes is a submission of its
/// own on the copy queue ([G14]): the short path does not tell a writer
/// early on its account, and the read lock waits on the copy's own fence as
/// before.
///
/// The short path runs on the thread that lands flights (only it tells): when
/// the first flight in the line has not run (a later one, on the other host
/// queue or another title queue's, may have), and while a landing waits for
/// a fetch of card copies' pieces or merges them.
pub(super) fn relay_short() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    crate::larp_part!("VICTORY_RELAY_SHORT")
        && relay_each()
        && *READY.get_or_init(|| relay() && crate::switch::prerequisites("VICTORY_RELAY_SHORT"))
}

/// A thing of the line as the short path sees it ([`short_tells`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    /// A flight: its title queue (0: ours), whether nothing is left of it but
    /// telling, whether the card has run it, whether it was told already.
    Flight { title: usize, short: bool, ran: bool, told: bool },
    /// A bottom-of-pipe write of the flight before it: the fence value it
    /// reaches into, else its address.
    Write(usize),
    /// A signal of title queue `title` (0: not known): its fence's value.
    Signal { title: usize, key: usize },
    /// Something being landed now: a flight of `title`, or a write or signal
    /// into `key`.
    Landing { title: Option<usize>, key: Option<usize> },
}

/// The places, in `line`'s order, of what the short path tells now
/// ([`relay_short`]): flights (their read-backs) and the writes after them,
/// and signals. A flight is told if the card has run it, nothing of it is
/// left but telling, it is the title's (not ours), no earlier flight of its
/// title queue waits, and no earlier write or signal into a value it writes
/// waits. A signal is told if no earlier flight of its title queue waits and
/// no earlier write or signal into its value waits.
pub(super) fn short_tells(line: &[Seen]) -> Vec<usize> {
    let mut waiting_titles: Vec<usize> = Vec::new();
    let mut waiting_keys: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            Seen::Flight { title, short, ran, told } => {
                let end = i + 1 + line[i + 1..].iter().take_while(|s| matches!(s, Seen::Write(_))).count();
                let keys = line[i + 1..end].iter().filter_map(|s| match s {
                    Seen::Write(k) => Some(*k),
                    _ => None,
                });
                let tell = !told
                    && ran
                    && short
                    && title != 0
                    && !waiting_titles.contains(&title)
                    && keys.clone().all(|k| !waiting_keys.contains(&k));
                if tell {
                    out.extend(i..end);
                } else {
                    if !told {
                        waiting_titles.push(title);
                    }
                    waiting_keys.extend(keys);
                }
                i = end;
            }
            Seen::Signal { title, key } => {
                if title != 0 && !waiting_titles.contains(&title) && !waiting_keys.contains(&key) {
                    out.push(i);
                } else {
                    waiting_keys.push(key);
                }
                i += 1;
            }
            Seen::Write(key) => {
                waiting_keys.push(key);
                i += 1;
            }
            Seen::Landing { title, key } => {
                waiting_titles.extend(title);
                waiting_keys.extend(key);
                i += 1;
            }
        }
    }
    out
}

/// What [`short_tells`] sees of a thing of the line, the card having run each
/// host queue to `completed`.
pub(super) fn seen(late: &Late, completed: [u64; 2]) -> Seen {
    match late {
        Late::Run(f) => Seen::Flight {
            title: f.title,
            short: f.back.is_empty() && f.card.is_none() && f.own.is_none() && f.written.is_empty() && f.textures.is_empty(),
            ran: fence_reached(completed[f.queue], f.fence),
            told: f.told,
        },
        Late::Write(at, _, bytes) => Seen::Write(crate::fence::value_at(*at, *bytes).unwrap_or(*at)),
        Late::Signal(fence, _, title) => Seen::Signal {
            title: *title,
            key: crate::fence::value_place(*fence as crate::object::This),
        },
    }
}

/// [`seen`] of a thing being landed: all of it waits.
pub(super) fn landing_seen(late: &Late) -> Seen {
    match seen(late, [0; 2]) {
        Seen::Flight { title, .. } => Seen::Landing { title: Some(title), key: None },
        Seen::Write(key) | Seen::Signal { key, .. } => Seen::Landing { title: None, key: Some(key) },
        landing => landing,
    }
}

/// The host queue of a flight's `queue` ([`Flight::queue`]).
pub(super) fn engine_at(queue: usize) -> two_queues::Engine {
    if queue == 1 { two_queues::Engine::Compute } else { two_queues::Engine::Direct }
}

/// Waits until `fence` reaches `target` or `other` reaches `value`, whichever
/// comes first, or less (the short path's wait, build plan C2: an event set
/// by an earlier such wait's other fence may end it at once; the caller looks
/// again either way).
///
/// # Safety
///
/// The events are the calling thread's own, used for nothing else.
pub(super) unsafe fn wait_either(fence: &ID3D12Fence, target: u64, other: &ID3D12Fence, value: u64, events: [HANDLE; 2]) {
    use windows::Win32::System::Threading::WaitForMultipleObjects;
    // SAFETY: the caller's fences and events.
    unsafe {
        if fence.SetEventOnCompletion(target, events[0]).is_err() || other.SetEventOnCompletion(value, events[1]).is_err() {
            fail(format_args!("relay, the short path: SetEventOnCompletion failed"));
        }
        WaitForMultipleObjects(&events, false, INFINITE);
    }
}

impl Host {
    /// The relay's short path (build plan C2, [`relay_short`]), on the thread
    /// that lands flights: what [`short_tells`] picks of the line now is told
    /// (flights' read-backs, then their writes and the signals, in the
    /// line's order); `hand`: what that thread is landing, which waits. The
    /// first flight on a host queue that would be told once it has run comes
    /// back (its queue and fence value), for that thread's wait.
    pub(super) fn tell_short(&self, hand: &[Seen]) -> Option<(usize, u64)> {
        if !relay_short() {
            return None;
        }
        let completed = self.completed_values();
        let (tells, told, from, next) = {
            let mut line = line();
            let all: Vec<Seen> = hand.iter().copied().chain(line.line.iter().map(|l| seen(l, completed))).collect();
            // A flight that is short and not run: what to wait for.
            let next = line.line.iter().find_map(|l| match l {
                Late::Run(f) if !f.told && f.title != 0 && !fence_reached(completed[f.queue], f.fence) => {
                    matches!(seen(l, completed), Seen::Flight { short: true, .. }).then_some((f.queue, f.fence))
                }
                _ => None,
            });
            let picks: Vec<usize> = short_tells(&all).into_iter().filter_map(|i| i.checked_sub(hand.len())).collect();
            if picks.is_empty() {
                return next;
            }
            let mut told = 0u64;
            for &i in &picks {
                if let Late::Run(f) = &mut line.line[i] {
                    f.told = true;
                    told += 1;
                    for &j in &f.order {
                        read_backs(f.lists[j].host());
                    }
                }
            }
            let mut tells: Vec<Late> = Vec::new();
            for &i in picks.iter().rev() {
                if !matches!(line.line[i], Late::Run(_)) {
                    tells.push(line.line.remove(i));
                }
            }
            tells.reverse();
            // Its writes are in hand until they are done (`late_met`).
            let from = line.in_hand.len();
            line.in_hand.extend(tells.iter().filter_map(|l| match l {
                Late::Write(at, what, bytes) => Some((*at, *what, *bytes)),
                _ => None,
            }));
            (tells, told, from, next)
        };
        for tell in tells {
            match tell {
                Late::Write(at, what, bytes) => what.write(at as *mut u8, bytes),
                Late::Signal(fence, value, _) => crate::fence::set(fence as crate::object::This, value),
                Late::Run(_) => {}
            }
        }
        {
            let mut line = line();
            line.in_hand.truncate(from);
            line.poke = true;
        }
        crate::tiers::count(crate::tiers::Count::RelayShort, told);
        RELAY_STATS[5].fetch_add(told, Ordering::Relaxed);
        LINE_MOVED.notify_all();
        LINE_LANDED.notify_all();
        next
    }

}

#[cfg(test)]
mod tests {
    use super::super::landable_on;
    use super::{Seen, short_tells};

    /// A seeded xorshift.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// Build plan C2: a flight with something to land (copy-back ranges, a card plan) holds back later tellings of
    /// its own title queue only; one of another title queue that has run is told with its writes. A flight not run,
    /// or of ours, is not told, and holds back its own queue.
    #[test]
    fn the_short_path_holds_back_only_its_own_title_queue() {
        let flight = |title, short, ran| Seen::Flight { title, short, ran, told: false };
        let (x, y) = (0x100, 0x200);
        let line = [
            flight(x, false, true),
            Seen::Write(1),
            flight(x, true, true),
            Seen::Write(2),
            flight(y, true, true),
            Seen::Write(3),
            Seen::Signal { title: y, key: 4 },
            Seen::Signal { title: x, key: 5 },
        ];
        assert_eq!(short_tells(&line), vec![4, 5, 6], "queue y's flight, its write and its signal");
        // Queue y's flight not run: it holds back its signal, and nothing of y is told.
        let mut not_run = line;
        not_run[4] = flight(y, true, false);
        assert_eq!(short_tells(&not_run), Vec::<usize>::new());
        // A flight of ours is never told early.
        let ours = [flight(0, true, true), Seen::Write(7)];
        assert_eq!(short_tells(&ours), Vec::<usize>::new());
        // Being landed counts as waiting: its title queue and its values.
        let landing = [Seen::Landing { title: Some(y), key: None }, flight(y, true, true), Seen::Write(8)];
        assert_eq!(short_tells(&landing), Vec::<usize>::new());
        let landing = [Seen::Landing { title: None, key: Some(9) }, flight(y, true, true), Seen::Write(9)];
        assert_eq!(short_tells(&landing), Vec::<usize>::new(), "a value being landed is not passed");
        // A flight told before does not hold its queue back.
        let told = [Seen::Flight { title: x, short: true, ran: true, told: true }, flight(x, true, true), Seen::Write(1)];
        assert_eq!(short_tells(&told), vec![1, 2]);
    }

    /// Build plan C2: the title's value never passes a flight whose landing is pending. A write into a fence value an
    /// earlier write or signal still in the line sets is not told, whichever title queue each is of; nor a signal.
    #[test]
    fn the_short_path_keeps_each_fence_in_order() {
        let flight = |title, short, ran| Seen::Flight { title, short, ran, told: false };
        let (x, y) = (0x100, 0x200);
        let line = [flight(x, true, false), Seen::Write(10), flight(y, true, true), Seen::Write(10), Seen::Write(11)];
        assert_eq!(short_tells(&line), Vec::<usize>::new(), "the same fence: y's flight waits for x's");
        let line = [flight(x, true, false), Seen::Write(10), flight(y, true, true), Seen::Write(12)];
        assert_eq!(short_tells(&line), vec![2, 3], "another fence: told");
        let line = [flight(x, true, false), Seen::Signal { title: x, key: 13 }, Seen::Signal { title: y, key: 13 }];
        assert_eq!(short_tells(&line), Vec::<usize>::new(), "a signal of the same fence waits too");
    }

    /// Build plan C2, over seeded lines of flights on two title queues and two host queues, their writes and the
    /// title queues' signals, run by the card in a seeded order (each host queue in its own order): the relay with the
    /// short path tells each value once, and per fence value the same values in the same order as without it; and
    /// never later. Negative control: without the short path the order is the line's, as before.
    #[test]
    fn the_short_path_tells_the_same_values_in_the_same_order_per_fence() {
        #[derive(Clone, Copy, Debug)]
        enum Item {
            Flight { title: usize, short: bool, queue: usize, fence: u64, told: bool },
            Tell { title: usize, key: usize, value: u64, signal: bool },
        }
        let seen_of = |item: &Item, completed: [u64; 2]| match *item {
            Item::Flight { title, short, queue, fence, told } => {
                Seen::Flight { title, short, ran: completed[queue] >= fence, told }
            }
            Item::Tell { title, key, signal: true, .. } => Seen::Signal { title, key },
            Item::Tell { key, .. } => Seen::Write(key),
        };
        // One run: the values told, per key, and at which step each item was told.
        let run = |line: &[Item], steps: &[[u64; 2]], short: bool| {
            let mut line: Vec<(usize, Item)> = line.iter().copied().enumerate().collect();
            let mut told: Vec<(usize, u64)> = Vec::new();
            let mut when = vec![usize::MAX; line.len()];
            for (step, &completed) in steps.iter().enumerate() {
                if short {
                    let seen: Vec<Seen> = line.iter().map(|(_, item)| seen_of(item, completed)).collect();
                    let picks = short_tells(&seen);
                    for &i in &picks {
                        match &mut line[i].1 {
                            Item::Flight { told, .. } => *told = true,
                            Item::Tell { key, value, .. } => told.push((*key, *value)),
                        }
                        when[line[i].0] = when[line[i].0].min(step);
                    }
                    for &i in picks.iter().rev() {
                        if matches!(line[i].1, Item::Tell { .. }) {
                            line.remove(i);
                        }
                    }
                }
                // Landing: from the front, up to the first flight not run.
                let n = line
                    .iter()
                    .position(|(_, item)| matches!(item, Item::Flight { queue, fence, .. } if *fence > completed[*queue]))
                    .unwrap_or(line.len());
                for (at, item) in line.drain(..n) {
                    if let Item::Tell { key, value, .. } = item {
                        told.push((key, value));
                    }
                    when[at] = when[at].min(step);
                }
            }
            (told, when)
        };
        let mut rng = Rng(0x5851_f42d_4c95_7f2d);
        let mut early = 0;
        for _ in 0..3000 {
            let mut fences = [0u64; 2];
            let mut values = [0u64; 4];
            let mut line = Vec::new();
            for _ in 0..rng.below(24) {
                match rng.below(4) {
                    0 => {
                        let key = rng.below(4) as usize;
                        values[key] += 1;
                        line.push(Item::Tell { title: 1 + rng.below(2) as usize, key, value: values[key], signal: true });
                    }
                    _ => {
                        let queue = rng.below(2) as usize;
                        fences[queue] += 1;
                        line.push(Item::Flight {
                            title: rng.below(3) as usize,
                            short: rng.below(3) != 0,
                            queue,
                            fence: fences[queue],
                            told: false,
                        });
                        for _ in 0..rng.below(3) {
                            let key = rng.below(4) as usize;
                            values[key] += 1;
                            line.push(Item::Tell { title: 0, key, value: values[key], signal: false });
                        }
                    }
                }
            }
            // The card runs each host queue in its order, the two at their own pace.
            let mut steps = vec![[0u64; 2]];
            let mut done = [0u64; 2];
            while done != fences {
                let queue = rng.below(2) as usize;
                if done[queue] < fences[queue] {
                    done[queue] += 1;
                    steps.push(done);
                }
            }
            let (before, before_when) = run(&line, &steps, false);
            let (after, after_when) = run(&line, &steps, true);
            assert_eq!(before.len(), after.len(), "each value told once");
            for key in 0..4 {
                let of = |told: &[(usize, u64)]| told.iter().filter(|t| t.0 == key).map(|t| t.1).collect::<Vec<u64>>();
                assert_eq!(of(&before), of(&after), "the same values in the same order into fence {key}");
                assert!(of(&after).windows(2).all(|w| w[0] < w[1]), "monotonic");
            }
            for (b, a) in before_when.iter().zip(&after_when) {
                assert!(a <= b, "never later");
                early += usize::from(a < b);
            }
            // Negative control: without the short path, values come in the line's order.
            let in_line: Vec<(usize, u64)> = line
                .iter()
                .filter_map(|i| match i {
                    Item::Tell { key, value, .. } => Some((*key, *value)),
                    _ => None,
                })
                .collect();
            assert_eq!(before, in_line);
        }
        assert!(early > 1000, "{early} things told early");
    }

    /// Build plan C2 with A4 ([G14]): a copy-back made at the title's read lock is a submission of its own on the copy
    /// queue, never part of the writer's flight. The short path tells a writer with nothing left to land; it stays in
    /// the line, so the submissions finished ([`super::FINISHED`], which the read lock waits for) do not pass it until
    /// it lands, and the read lock then waits on the copy's own fence: a copy-back at a read lock is not finished at
    /// the writer's fence. A copy recorded in the writer's own submission is.
    #[test]
    fn a_read_locks_copy_back_is_not_told_with_its_writer() {
        use crate::fence::ReadbackCopy;
        assert!(!ReadbackCopy::AtReadLock.finished_at_writers_fence());
        assert!(ReadbackCopy::Behind.finished_at_writers_fence());
        let writer = Seen::Flight { title: 0x100, short: true, ran: true, told: false };
        let line = [writer, Seen::Write(1)];
        assert_eq!(short_tells(&line), vec![0, 1], "the writer is told");
        // Told, it stays in the line: landing (and `FINISHED`) still comes in its turn, behind a flight not run.
        let behind = [Seen::Flight { title: 0x200, short: true, ran: false, told: false }, writer];
        assert_eq!(short_tells(&behind), vec![1]);
        let flights = [Some((0, 2)), Some((0, 1))];
        assert_eq!(landable_on(&flights, [1, 0], |p: &Option<(usize, u64)>| *p), 0, "nothing lands past the first flight");
    }
}
