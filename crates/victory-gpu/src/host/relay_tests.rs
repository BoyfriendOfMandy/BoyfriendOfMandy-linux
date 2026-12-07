use super::{
    Flight, Late, flagged_pieces, join_joined, join_ranges, joined, landable, landable_by, landable_on, landing_take, late_fence,
    late_place, touches,
};

/// A seeded xorshift.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    /// Up to `most` ranges as flights declare them: near one another, over
    /// one another, touching, empty (and a few backwards, which nothing
    /// declares but the join leaves out all the same), some at the top of
    /// the address space.
    fn ranges(&mut self, most: u64) -> Vec<(usize, usize)> {
        (0..self.below(most + 1))
            .map(|_| {
                let base = [0usize, 0x2_6000_0000, 0x7ff0_0000_0000, usize::MAX - 0x4000][self.below(4) as usize];
                let from = base + self.below(0x4000) as usize;
                let len = match self.below(8) {
                    0 => 0,
                    1 => 1,
                    2 => 0x1000,
                    _ => self.below(0x800) as usize,
                };
                if self.below(50) == 0 { (from, from.saturating_sub(len)) } else { (from, from.saturating_add(len)) }
            })
            .collect()
    }
}

/// A landing's `written` before the per-frame review of 2026-12-01: the
/// raw ranges of every flight still in the air, joined anew.
fn old_landing_written(flights: &[Vec<(usize, usize)>]) -> Vec<(usize, usize)> {
    let mut written = Vec::new();
    let mut ranges = Vec::new();
    for flight in flights {
        ranges.extend(flight.iter().copied());
    }
    join_ranges(&mut written, ranges);
    written
}

/// Two joined lists put together in one pass are what `join_ranges`
/// makes of them, and of the raw ranges they were joined from.
#[test]
fn joined_lists_join_as_their_ranges_do() {
    let mut rng = Rng(0x243F_6A88_85A3_08D3);
    for round in 0..6000 {
        let (a, b) = (rng.ranges(24), rng.ranges(24));
        let (ja, jb) = (joined(a.iter().copied()), joined(b.iter().copied()));
        let mut new = ja.clone();
        join_joined(&mut new, &jb);
        let mut old = ja.clone();
        join_ranges(&mut old, jb.iter().copied());
        assert_eq!(new, old, "round {round}");
        assert_eq!(new, joined(a.iter().chain(&b).copied()), "round {round}");
    }
    // Edges: empty sides, the same list, touching ends, one inside another, the top.
    let top = usize::MAX;
    for (a, b) in [
        (vec![], vec![]),
        (vec![(1, 2)], vec![]),
        (vec![], vec![(1, 2)]),
        (vec![(1, 5), (9, 12)], vec![(1, 5), (9, 12)]),
        (vec![(1, 5)], vec![(5, 9)]),
        (vec![(5, 9)], vec![(1, 5)]),
        (vec![(1, 5)], vec![(6, 9)]),
        (vec![(0, 100)], vec![(10, 20), (30, 40)]),
        (vec![(10, 20), (30, 40)], vec![(20, 30)]),
        (vec![(top - 5, top)], vec![(top - 9, top - 5)]),
    ] {
        let mut new = a.clone();
        join_joined(&mut new, &b);
        let mut old = a.clone();
        join_ranges(&mut old, b.iter().copied());
        assert_eq!(new, old, "{a:?} {b:?}");
    }
}

/// The line's `written` as flights are sent (one or several, as
/// `send_late` and `execute_own` add them), land from the front (as the
/// relay lands them, `written` worked out from those still in the air)
/// and are all settled: after every step it holds what it held before
/// the review, and answers every `touches` the same.
#[test]
fn the_lines_written_is_what_it_was() {
    for seed in 1..=24u64 {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        // Each flight's raw ranges, and its joined ones (`Flight::written`).
        let mut flights: std::collections::VecDeque<(Vec<(usize, usize)>, Vec<(usize, usize)>)> = Default::default();
        let (mut old, mut new): (Vec<(usize, usize)>, Vec<(usize, usize)>) = (Vec::new(), Vec::new());
        for step in 0..600 {
            match rng.below(10) {
                0..=5 => {
                    let most = if rng.below(4) == 0 { 300 } else { 40 };
                    let raw = rng.ranges(most);
                    join_ranges(&mut old, raw.iter().copied());
                    let flight = joined(raw.iter().copied());
                    join_joined(&mut new, &flight);
                    flights.push_back((raw, flight));
                }
                6..=8 => {
                    let n = rng.below(flights.len() as u64 + 1) as usize;
                    flights.drain(..n);
                    let raw: Vec<Vec<(usize, usize)>> = flights.iter().map(|f| f.0.clone()).collect();
                    old = old_landing_written(&raw);
                    new.clear();
                    for (_, flight) in &flights {
                        join_joined(&mut new, flight);
                    }
                }
                _ => {
                    flights.clear();
                    old.clear();
                    new.clear();
                }
            }
            assert_eq!(new, old, "seed {seed}, step {step}");
            for _ in 0..8 {
                let at = rng.ranges(1).first().copied().unwrap_or((0, 0));
                assert_eq!(touches(&new, at.0, at.1), touches(&old, at.0, at.1));
            }
        }
    }
}

/// Two flights and what follows each: nothing of the second lands
/// before the card has run it, and nothing behind a flight lands
/// before the flight.
#[test]
fn flights_land_in_the_order_they_were_sent() {
    // Flight (fence 5), its write, a signal, flight (fence 6), its write.
    let line = [Some(5), None, None, Some(6), None];
    assert_eq!(landable(&line, 4), 0);
    assert_eq!(landable(&line, 5), 3);
    assert_eq!(landable(&line, 6), 5);
    assert_eq!(landable(&line, u64::MAX), 5);
    // Signals with no flight ahead land at once; behind one they wait.
    assert_eq!(landable(&[None, None], 0), 2);
    assert_eq!(landable(&[None, Some(9), None], 8), 1);
    assert_eq!(landable(&[], 3), 0);
    // After the first three landed, the rest when its turn comes.
    assert_eq!(landable(&line[3..], 5), 0);
    assert_eq!(landable(&line[3..], 6), 2);
}

/// With the host's compute queue (build plan part D5) each flight is known by its queue and that queue's fence
/// value. Flights still land in the order sent, whichever queue each ran on: one the card has run on the compute
/// queue waits for an earlier one it has not run on the direct queue, and what follows each flight waits for it.
#[test]
fn flights_on_two_queues_land_in_the_order_they_were_sent() {
    let place = |p: &Option<(usize, u64)>| *p;
    // Direct flight (fence 5), its write, compute flight (its fence 2), a signal, direct flight (6).
    let line = [Some((0, 5)), None, Some((1, 2)), None, Some((0, 6))];
    assert_eq!(landable_on(&line, [4, 9], place), 0, "the compute flight ran, the direct one before it not");
    assert_eq!(landable_on(&line, [5, 1], place), 2, "the direct flight and its write; the compute one not run");
    assert_eq!(landable_on(&line, [5, 2], place), 4);
    assert_eq!(landable_on(&line, [6, 2], place), 5);
    assert_eq!(landable_on(&line, [u64::MAX, u64::MAX], place), 5);
    // The first thing not landable is what the thread that lands waits for: its queue and value.
    assert_eq!(line[landable_on(&line, [5, 1], place)], Some((1, 2)));
    assert_eq!(landable_on::<Option<(usize, u64)>>(&[], [0, 0], place), 0);
}

/// With one queue (every flight the direct queue's) the walk by queue lands what the walk by fence lands, over
/// the same seeded lines as the walk below: the thread that lands flights walks by queue now.
#[test]
fn the_walk_by_queue_is_the_walk_by_fence_with_one_queue() {
    let flight = |fence| {
        Late::Run(Flight {
            number: fence,
            fence,
            queue: 0,
            title: 0,
            told: false,
            lists: Vec::new(),
            order: Vec::new(),
            card: None,
            back: Vec::new(),
            own: None,
            written: Vec::new(),
            textures: Vec::new(),
        })
    };
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..2000 {
        let mut last = 0u64;
        let line: Vec<Late> = (0..rng.below(30))
            .map(|_| match rng.below(3) {
                0 => Late::Signal(0x2000, rng.below(9), 0),
                _ => {
                    last += 1 + rng.below(3);
                    flight(last)
                }
            })
            .collect();
        for completed in [0, rng.below(last + 2), last, u64::MAX] {
            assert_eq!(landable_on(&line, [completed, 0], late_place), landable_by(&line, completed, late_fence));
        }
    }
}

/// `VICTORY_RELAY_WALK`: over seeded lines of flights (fences mostly in
/// the order sent, now and then not), their writes and signals, walking
/// the line to the first flight not run lands as many things as the
/// vector of every thing's fence made as before, and waits for the same
/// flight when nothing lands, whatever the card has reached.
#[test]
fn a_walk_lands_what_the_vector_of_fences_lands() {
    let flight = |fence| {
        Late::Run(Flight {
            number: fence,
            fence,
            queue: 0,
            title: 0,
            told: false,
            lists: Vec::new(),
            order: Vec::new(),
            card: None,
            back: Vec::new(),
            own: None,
            written: Vec::new(),
            textures: Vec::new(),
        })
    };
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut waited = 0;
    for _ in 0..5000 {
        let mut last = 0u64;
        let line: Vec<Late> = (0..rng.below(40))
            .map(|_| match rng.below(4) {
                0 => Late::Write(0x1000, crate::queue::Written::Value(7), 8),
                1 => Late::Signal(0x2000, rng.below(9), 0),
                _ => {
                    last = if rng.below(20) == 0 { last.saturating_sub(rng.below(3)) } else { last + 1 + rng.below(3) };
                    flight(last)
                }
            })
            .collect();
        // The vector, as the thread that lands flights made it before.
        let fences: Vec<Option<u64>> = line
            .iter()
            .map(|l| match l {
                Late::Run(flight) => Some(flight.fence),
                _ => None,
            })
            .collect();
        for completed in [0, rng.below(last + 2), last.saturating_sub(1), last, u64::MAX] {
            let n = landable_by(&line, completed, late_fence);
            assert_eq!(n, landable(&fences, completed), "the count, at {completed}");
            if n == 0 && !line.is_empty() {
                waited += 1;
                assert_eq!(line.first().and_then(late_fence), fences[0], "the flight waited for");
                assert!(fences[0].is_some_and(|f| f > completed));
            }
        }
    }
    assert!(waited > 1000, "{waited} turns with nothing to land");
}

/// With `VICTORY_RELAY_EACH` a landing stops at the first thing that
/// tells the title, with it; without one it takes all it may.
#[test]
fn a_landing_each_stops_at_what_tells_the_title() {
    // Flight, a timestamp write, a signal, flight, a fence write, flight.
    let line = ["run", "stamp", "signal", "run", "fence", "run"];
    let tells = |l: &&str| matches!(*l, "signal" | "fence");
    assert_eq!(landing_take(&line, 6, tells), 3);
    assert_eq!(landing_take(&line[3..], 3, tells), 2);
    assert_eq!(landing_take(&line[5..], 1, tells), 1);
    // Only what the card has run counts: a signal behind it waits.
    assert_eq!(landing_take(&line, 2, tells), 2);
    assert_eq!(landing_take(&line, 0, tells), 0);
}

/// A piece flagged under one range of a plan is fetched under every
/// range that holds a part of it; pieces of other copies are not.
#[test]
fn a_piece_flagged_under_one_range_is_fetched_under_all() {
    let (a, b) = (0x1000usize, 0x2000usize);
    // Copy a: piece 3 under two ranges, flagged under the first only;
    // piece 4 not flagged; copy b: piece 3 not flagged, piece 9 flagged.
    let flags = [(a, 3, true), (a, 4, false), (a, 3, false), (b, 3, false), (b, 9, true)];
    let fetch = flagged_pieces(flags);
    assert!(fetch.contains(&(a, 3)));
    assert!(!fetch.contains(&(a, 4)));
    assert!(!fetch.contains(&(b, 3)));
    assert!(fetch.contains(&(b, 9)));
    assert_eq!(fetch.len(), 2);
}

/// `flagged_pieces` before the per-frame review of 2026-12-01, as
/// `Host::relay_card_back` gave it every piece compared, gathered first.
fn old_flagged_pieces(flags: &[(usize, u32, bool)]) -> Vec<(usize, u32)> {
    let mut pieces: Vec<(usize, u32)> = flags.iter().filter(|f| f.2).map(|f| (f.0, f.1)).collect();
    pieces.sort_unstable();
    pieces.dedup();
    pieces
}

/// Random plans as `relay_card_back` walks them (ranges of a few
/// copies, of up to 40 pieces from a random first one, some ranges
/// over the same pieces, flagged at random, none, or all): the pieces
/// to fetch are the same, in the same order, whether every piece is
/// gathered first (the old way) or only the flagged ones; and the
/// flags are worked out for the same pieces in the same order.
#[test]
fn only_the_flagged_pieces_gathered_are_the_same_pieces() {
    let mut state = 0xC2B2_AE3D_27D4_EB4F_u64;
    let mut next = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    assert_eq!(flagged_pieces([]), old_flagged_pieces(&[]));
    assert_eq!(flagged_pieces([(1, 2, false)]), old_flagged_pieces(&[(1, 2, false)]));
    for round in 0..3000 {
        let copies = [0x2_0000_1000usize, 0x2_0000_2000, 0x2_0000_3000, 0x7_ffff_f000];
        // (copy, first piece, pieces, how flagged: 0 none, 1 all, else at random).
        let ranges: Vec<(usize, u32, u32, u64)> = (0..next(12))
            .map(|_| (copies[next(4) as usize], next(64) as u32, next(41) as u32, next(4)))
            .collect();
        let flags: Vec<(usize, u32, bool)> = ranges
            .iter()
            .flat_map(|&(copy, first, pieces, how)| (0..pieces).map(move |p| (copy, first + p, how)))
            .map(|(copy, piece, how)| (copy, piece, how == 1 || (how > 1 && next(3) == 0)))
            .collect();
        let mut asked = Vec::new();
        let fetched = flagged_pieces(flags.iter().map(|&f| {
            asked.push((f.0, f.1));
            f
        }));
        assert_eq!(fetched, old_flagged_pieces(&flags), "round {round}");
        assert!(asked.iter().copied().eq(flags.iter().map(|f| (f.0, f.1))), "round {round}");
    }
}
