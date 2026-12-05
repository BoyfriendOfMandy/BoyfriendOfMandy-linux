//! Title textures' staging states kept in each texture's own record
//! (`VICTORY_STAGING_IN_RECORD=1`, [`super::in_record`]) instead of one map by
//! the texture's address under one lock ([`super::STAGING`]).
//!
//! A texture's state is in a slot of its record, under the slot's own lock:
//! looking it up, making it and letting it go take that lock alone. Only the
//! sweep ([`super::let_go_staging`]), the memory line and a texture's release
//! need to know which textures have one: their addresses are kept apart
//! ([`InRecords::keys`]), taken by a texture's first staging state and let go
//! by the sweep once its slot is empty, or by the texture's release.
//!
//! The locks, in order: a texture's host side (`crate::resource`'s
//! `Hosted::made`, under which its staging state is let go), then
//! [`InRecords::keys`], then a slot. A slot's lock is never held while the
//! keys' is taken: the sweep looks at the slots under the keys' lock.
//!
//! What each question answers is what the map answered: the tests below run
//! both over random runs and compare every answer, the states let go, and how
//! many are kept.

use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, MutexGuard};

/// Where a texture's staging state is kept: in its record.
pub(crate) type Slot<S> = Mutex<Option<Arc<S>>>;

/// How the record of a live texture is found from its address.
pub(crate) trait Records<S> {
    /// The slot of the texture at `key`, if `key` can be one (not null).
    /// The texture must be alive while the slot is used: it is, for a
    /// texture the title uses, and for one in [`InRecords::keys`] while that
    /// is locked (a texture's release takes its key out under that lock).
    fn slot<'a>(key: usize) -> Option<&'a Slot<S>>;
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// The staging states kept in the textures' records, and which textures
/// have one.
pub(crate) struct InRecords<S, R> {
    /// The textures whose slot may hold a state: every texture whose slot
    /// holds one is in it (and some with an empty slot, until the sweep).
    keys: Mutex<BTreeSet<usize>>,
    records: PhantomData<fn() -> (S, R)>,
}

impl<S, R: Records<S>> InRecords<S, R> {
    pub(crate) const fn new() -> Self {
        InRecords { keys: Mutex::new(BTreeSet::new()), records: PhantomData }
    }

    /// `f` of the state of the texture at `key` (`None`: it has none), under
    /// its slot's lock.
    pub(crate) fn with<T>(&self, key: usize, f: impl FnOnce(Option<&Arc<S>>) -> T) -> T {
        match R::slot(key) {
            Some(slot) => f(held(slot).as_ref()),
            None => f(None),
        }
    }

    /// Takes the state of the texture at `key` out of its record.
    pub(crate) fn take(&self, key: usize) -> Option<Arc<S>> {
        R::slot(key).and_then(|slot| held(slot).take())
    }

    /// The texture at `key` is released: its key goes, and its state.
    pub(crate) fn forget(&self, key: usize) -> Option<Arc<S>> {
        let mut keys = held(&self.keys);
        keys.remove(&key);
        R::slot(key).and_then(|slot| held(slot).take())
    }

    /// The state of the texture at `key` if it `fits`; else one `make` makes,
    /// which takes its place (none made: the one there stays). As the map
    /// did it, but under the texture's slot's lock instead of the map's: a
    /// state is made once for a texture however many threads ask, and asking
    /// about other textures meanwhile waits for nothing.
    pub(crate) fn get_or_make(
        &self,
        key: usize,
        fits: impl Fn(&S) -> bool,
        make: impl FnOnce() -> Option<Arc<S>>,
    ) -> Option<Arc<S>> {
        let slot = R::slot(key)?;
        if let Some(s) = held(slot).as_ref().filter(|s| fits(s)) {
            return Some(s.clone());
        }
        // Known to the sweep before it may hold one (the keys' lock is not
        // taken with a slot's held).
        held(&self.keys).insert(key);
        let mut kept = held(slot);
        // Made meanwhile by another thread?
        if let Some(s) = kept.as_ref().filter(|s| fits(s)) {
            return Some(s.clone());
        }
        let s = make()?;
        *kept = Some(s.clone());
        drop(kept);
        // Again: the sweep takes out the keys of empty slots, and this one
        // was empty a moment ago.
        held(&self.keys).insert(key);
        Some(s)
    }

    /// Takes out of their records the states `let_go` says, in the order of
    /// the textures' addresses, and forgets the textures whose slots are
    /// empty: what was let go, to be dropped without a lock held.
    pub(crate) fn sweep(&self, mut let_go: impl FnMut(&Arc<S>) -> bool) -> Vec<Arc<S>> {
        let mut gone = Vec::new();
        held(&self.keys).retain(|&key| {
            let Some(slot) = R::slot(key) else {
                return false;
            };
            let mut kept = held(slot);
            if kept.as_ref().is_some_and(&mut let_go) {
                gone.extend(kept.take());
            }
            kept.is_some()
        });
        gone
    }

    /// How many textures have a state (for the memory line).
    #[cfg(any(test, feature = "diagnostics"))]
    pub(crate) fn count(&self) -> usize {
        let keys = held(&self.keys);
        keys.iter().filter(|&&key| R::slot(key).is_some_and(|slot| held(slot).is_some())).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// A staging state of the tests: which one it is, the first level it
    /// holds, the copy it was made for, when it was last used.
    struct State {
        id: u64,
        first: u32,
        serial: u64,
        used: AtomicU64,
    }

    /// The records of the tests: a slot for each address asked about, made
    /// anew when the texture there is released (a new texture at the same
    /// address has a new record).
    struct Test;

    static SLOTS: Mutex<Option<HashMap<usize, &'static Slot<State>>>> = Mutex::new(None);

    impl Records<State> for Test {
        fn slot<'a>(key: usize) -> Option<&'a Slot<State>> {
            if key == 0 {
                return None;
            }
            let mut slots = held(&SLOTS);
            Some(*slots.get_or_insert_with(HashMap::new).entry(key).or_insert_with(|| Box::leak(Box::default())))
        }
    }

    /// A released texture's record goes; one made at its address is new.
    fn released(key: usize) {
        if let Some(slots) = held(&SLOTS).as_mut() {
            slots.remove(&key);
        }
    }

    /// The map as `crate::texture` keeps it without the switch, each
    /// question asked as there.
    #[derive(Default)]
    struct Map(Mutex<Option<HashMap<usize, Arc<State>>>>);

    impl Map {
        fn with<T>(&self, key: usize, f: impl FnOnce(Option<&Arc<State>>) -> T) -> T {
            let map = held(&self.0);
            f(map.as_ref().and_then(|map| map.get(&key)))
        }

        fn take(&self, key: usize) -> Option<Arc<State>> {
            held(&self.0).as_mut().and_then(|map| map.remove(&key))
        }

        fn get_or_make(&self, key: usize, fits: impl Fn(&State) -> bool, make: impl FnOnce() -> Option<Arc<State>>) -> Option<Arc<State>> {
            let mut map = held(&self.0);
            let map = map.get_or_insert_with(HashMap::new);
            if let Some(s) = map.get(&key)
                && fits(s)
            {
                return Some(s.clone());
            }
            let s = make()?;
            map.insert(key, s.clone());
            Some(s)
        }

        fn sweep(&self, mut let_go: impl FnMut(&Arc<State>) -> bool) -> Vec<u64> {
            let mut map = held(&self.0);
            let Some(map) = map.as_mut() else {
                return Vec::new();
            };
            let mut gone = Vec::new();
            map.retain(|_, s| {
                let go = let_go(s);
                if go {
                    gone.push(s.id);
                }
                !go
            });
            gone.sort_unstable();
            gone
        }

        fn count(&self) -> usize {
            held(&self.0).as_ref().map_or(0, HashMap::len)
        }
    }

    /// A small generator of numbers (xorshift).
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// Over random runs on a few textures (states asked for, with the level
    /// and the copy that fit or do not, made or refused; held by lists and let
    /// go by them; let go by the texture's draws and by its release; swept as
    /// idle), each way gives the same state for every upload, the same
    /// answer to every question, lets the same states go, and keeps as many.
    #[test]
    fn states_in_records_answer_as_the_map() {
        for seed in 1..=64u64 {
            let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            // (Addresses of this seed's own: the records are the process's.)
            let keys: Vec<usize> = (0..6).map(|i| ((seed as usize) << 16) + 0x40 * i).collect();
            let map = Map::default();
            let records: InRecords<State, Test> = InRecords::new();
            let mut made = 0u64;
            // What lists hold of each way, by the same steps.
            let (mut held_map, mut held_records): (Vec<Arc<State>>, Vec<Arc<State>>) = (Vec::new(), Vec::new());
            let mut now = 0u64;
            for step in 0..2000 {
                now += 1;
                let key = keys[dice.below(keys.len() as u64) as usize];
                let at = format!("seed {seed} step {step}");
                match dice.below(12) {
                    0..=3 => {
                        // An upload: the state that fits the level and copy, or a new one.
                        let (first, serial) = (dice.below(3) as u32, dice.below(2));
                        let refused = dice.below(8) == 0;
                        let fits = |s: &State| s.first <= first && s.serial == serial;
                        let make = |made: &mut u64| {
                            (!refused).then(|| {
                                *made += 1;
                                Arc::new(State { id: *made, first, serial, used: AtomicU64::new(now) })
                            })
                        };
                        let hold = dice.below(2) == 0;
                        let before = made;
                        let a = map.get_or_make(key, fits, || make(&mut made));
                        let after_map = made;
                        made = before;
                        let b = records.get_or_make(key, fits, || make(&mut made));
                        assert_eq!(made, after_map, "{at}: made as many");
                        assert_eq!(a.as_ref().map(|s| s.id), b.as_ref().map(|s| s.id), "{at}: the same state");
                        for (s, holders) in [(a, &mut held_map), (b, &mut held_records)] {
                            if let Some(s) = s {
                                s.used.store(now, Relaxed);
                                if hold {
                                    holders.push(s);
                                }
                            }
                        }
                    }
                    4..=5 => {
                        // Questions: whether there is one, its first level, whether it covers.
                        let first = dice.below(3) as u32;
                        let ask = |s: Option<&Arc<State>>| (s.is_some(), s.map_or(u32::MAX, |s| s.first), s.is_some_and(|s| s.first <= first));
                        assert_eq!(map.with(key, ask), records.with(key, ask), "{at}: the answers");
                    }
                    6 => {
                        // A draw lets it go (`unstage`).
                        let (a, b) = (map.take(key), records.take(key));
                        assert_eq!(a.map(|s| s.id), b.map(|s| s.id), "{at}: taken");
                    }
                    7 => {
                        // The texture is released (`forget`); another may come at its address.
                        let (a, b) = (map.take(key), records.forget(key));
                        released(key);
                        assert_eq!(a.map(|s| s.id), b.map(|s| s.id), "{at}: released");
                    }
                    8 => {
                        // Lists that have run let theirs go.
                        let n = dice.below(held_map.len() as u64 + 1) as usize;
                        for _ in 0..n {
                            let i = dice.below(held_map.len() as u64) as usize;
                            held_map.swap_remove(i);
                            held_records.swap_remove(i);
                        }
                    }
                    9 => {
                        // The sweep: held by nothing but the texture, and idle.
                        let idle = dice.below(40);
                        let let_go = |s: &Arc<State>| Arc::strong_count(s) == 1 && s.used.load(Relaxed) + idle < now;
                        let a = map.sweep(let_go);
                        let mut b: Vec<u64> = records.sweep(let_go).iter().map(|s| s.id).collect();
                        b.sort_unstable();
                        assert_eq!(a, b, "{at}: let go");
                    }
                    _ => {
                        // The memory line.
                        assert_eq!(map.count(), records.count(), "{at}: kept");
                    }
                }
            }
            assert_eq!(map.count(), records.count(), "seed {seed}: kept at the end");
        }
    }

    /// Two threads that ask for the same texture's state make it once; a
    /// thread that asks about another texture meanwhile is not held up.
    #[test]
    fn a_state_is_made_once_and_others_wait_for_nothing() {
        static RECORDS: InRecords<State, Test> = InRecords::new();
        let (key, other) = (0x7f_0000_0040, 0x7f_0000_0080);
        let made = Arc::new(AtomicU64::new(0));
        let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let (made, entered, gate) = (made.clone(), entered.clone(), gate.clone());
                std::thread::spawn(move || {
                    let make = || {
                        entered.store(true, Relaxed);
                        let mut open = held(&gate.0);
                        while !*open {
                            open = gate.1.wait(open).unwrap();
                        }
                        let id = made.fetch_add(1, Relaxed) + 1;
                        Some(Arc::new(State { id, first: 0, serial: 0, used: AtomicU64::new(0) }))
                    };
                    RECORDS.get_or_make(key, |_| true, make).map(|s| s.id)
                })
            })
            .collect();
        // While one of them makes it (held at the gate, its slot locked),
        // another texture is asked about, and answered at once.
        while !entered.load(Relaxed) {
            std::thread::yield_now();
        }
        assert!(!RECORDS.with(other, |s| s.is_some()));
        *held(&gate.0) = true;
        gate.1.notify_all();
        let ids: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(ids, [Some(1), Some(1)]);
        assert_eq!(made.load(Relaxed), 1);
        assert_eq!(RECORDS.count(), 1);
        assert_eq!(RECORDS.forget(key).map(|s| s.id), Some(1));
        assert_eq!(RECORDS.count(), 0);
        released(key);
    }
}
