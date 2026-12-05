//! How long a fence value takes from the title asking for it to the title
//! being told (diagnostics builds): the path the title's busiest thread
//! waits on.
//!
//! The title's busiest thread spends most of each frame in a loop that
//! reads a fence's value at the address our fence hands out (slot 0x60),
//! until the value reaches a target. Our layer writes that value only when
//! the flight ahead of it has landed. Each value is stamped at up to four
//! points:
//! - **asked**: the title's queue `Signal` call;
//! - **sent**: put behind flights already sent to the card (a signal in the
//!   relay's line, or a list's bottom-of-pipe write into a fence's value);
//! - **taken**: the card has run the flights ahead of it and the relay
//!   takes it for landing;
//! - **told**: the value is written where the title reads it.
//!
//! A value set at once (nothing in the air) is asked and told only. The
//! frame-rate line gets each stretch's mean, asked-to-told's median and
//! nine tenths, and how many later values of the same fence the title had
//! already asked for when one was told: how many frames it runs ahead.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// Stamps of one value of one fence.
#[derive(Clone, Copy, Default)]
struct Stamps {
    asked: Option<Instant>,
    sent: Option<Instant>,
    taken: Option<Instant>,
}

/// Values not told yet, by (address of the fence's value, value). Values
/// older than [`STALE`] are dropped at each log (a fence let go untold).
#[derive(Default)]
struct Book {
    open: HashMap<(usize, u64), Stamps>,
    sums: Sums,
}

/// Since the last log.
#[derive(Default, Clone)]
struct Sums {
    told: u64,
    /// Told with an asked stamp, and the asked-to-told times (ms).
    asked_told: Vec<f32>,
    asked_sent: (f64, u64),
    sent_taken: (f64, u64),
    taken_told: (f64, u64),
    /// Later values of the same fence already asked for when one with an
    /// asked stamp was told.
    ahead: (f64, u64),
}

const STALE: std::time::Duration = std::time::Duration::from_secs(2);

fn ms(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1000.0
}

impl Book {
    fn asked(&mut self, at: usize, value: u64, now: Instant) {
        self.open.entry((at, value)).or_default().asked = Some(now);
    }

    fn sent(&mut self, at: usize, value: u64, now: Instant) {
        self.open.entry((at, value)).or_default().sent.get_or_insert(now);
    }

    /// Only a value already sent is taken: the relay takes it behind
    /// flights the card has run.
    fn taken(&mut self, at: usize, value: u64, now: Instant) {
        if let Some(stamps) = self.open.get_mut(&(at, value)) {
            stamps.taken.get_or_insert(now);
        }
    }

    /// `value` is written where the title reads it. Values of the same fence
    /// up to it are told with it (a later value meets every wait for an
    /// earlier one); those after it the title has asked for already are its
    /// lead.
    fn told(&mut self, at: usize, value: u64, now: Instant) {
        let mut done: Vec<(u64, Stamps)> = self
            .open
            .iter()
            .filter(|&(&(a, v), _)| a == at && v <= value)
            .map(|(&(_, v), &s)| (v, s))
            .collect();
        done.sort_by_key(|&(v, _)| v);
        for &(v, _) in &done {
            self.open.remove(&(at, v));
        }
        let ahead = self
            .open
            .iter()
            .filter(|&(&(a, v), s)| a == at && v > value && s.asked.is_some())
            .count();
        let s = &mut self.sums;
        s.told += 1;
        for (_, stamps) in done {
            if let Some(asked) = stamps.asked {
                s.asked_told.push(ms(asked, now) as f32);
                s.ahead.0 += ahead as f64;
                s.ahead.1 += 1;
                if let Some(sent) = stamps.sent {
                    s.asked_sent.0 += ms(asked, sent);
                    s.asked_sent.1 += 1;
                }
            }
            if let (Some(sent), Some(taken)) = (stamps.sent, stamps.taken) {
                s.sent_taken.0 += ms(sent, taken);
                s.sent_taken.1 += 1;
            }
            if let Some(taken) = stamps.taken {
                s.taken_told.0 += ms(taken, now);
                s.taken_told.1 += 1;
            }
        }
    }

    /// The sums since the last call, and values older than [`STALE`]
    /// dropped.
    fn take(&mut self, now: Instant) -> Sums {
        self.open.retain(|_, s| {
            let first = [s.asked, s.sent, s.taken].into_iter().flatten().min();
            first.is_none_or(|t| now.saturating_duration_since(t) < STALE)
        });
        std::mem::take(&mut self.sums)
    }
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);

fn with(f: impl FnOnce(&mut Book)) {
    let mut book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    f(book.get_or_insert_with(Book::default));
}

/// The title asked queue `Signal` for `value` of the fence whose value is
/// at `at`.
pub(crate) fn asked(at: usize, value: u64) {
    let now = Instant::now();
    with(|b| b.asked(at, value, now));
}

/// `value` is put behind flights already sent to the card.
pub(crate) fn sent(at: usize, value: u64) {
    let now = Instant::now();
    with(|b| b.sent(at, value, now));
}

/// The relay takes `value` for landing: the card has run what is ahead.
pub(crate) fn taken(at: usize, value: u64) {
    let now = Instant::now();
    with(|b| b.taken(at, value, now));
}

/// `value` is written where the title reads it.
pub(crate) fn told(at: usize, value: u64) {
    let now = Instant::now();
    with(|b| b.told(at, value, now));
}

/// The mean of a sum and count, 0 without any.
fn mean((sum, n): (f64, u64)) -> f64 {
    if n == 0 { 0.0 } else { sum / n as f64 }
}

/// The value at `share` (0 to 1) of `sorted`, 0 if empty.
fn at_share(sorted: &[f32], share: f64) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

/// The line for the frame-rate log, `frames` frames since the last one.
fn line(mut s: Sums, frames: f64) -> Option<String> {
    if s.told == 0 {
        return None;
    }
    s.asked_told.sort_by(f32::total_cmp);
    Some(format!(
        "the fence path the title waits on, per frame (diagnostics): {:.1} values told, {:.1} of them asked by a queue \
         Signal; asked to sent behind flights {:.2} ms, sent to taken for landing (the card and the relay's wait) \
         {:.2} ms, taken to told (landing) {:.2} ms; asked to told median {:.2} ms, nine tenths {:.2} ms; later values \
         of the same fence already asked when one was told {:.2}",
        s.told as f64 / frames,
        s.asked_told.len() as f64 / frames,
        mean(s.asked_sent),
        mean(s.sent_taken),
        mean(s.taken_told),
        at_share(&s.asked_told, 0.5),
        at_share(&s.asked_told, 0.9),
        mean(s.ahead),
    ))
}

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    let now = Instant::now();
    let mut sums = Sums::default();
    with(|b| sums = b.take(now));
    if frames > 0.0
        && let Some(line) = line(sums, frames)
    {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// A value through all four points: each stretch is measured once.
    #[test]
    fn a_value_through_the_whole_path() {
        let t = Instant::now();
        let mut b = Book::default();
        b.asked(0x100, 7, t);
        b.sent(0x100, 7, at(t, 3));
        b.taken(0x100, 7, at(t, 25));
        b.told(0x100, 7, at(t, 34));
        let s = b.take(at(t, 40));
        assert_eq!(s.told, 1);
        assert_eq!(s.asked_told, vec![34.0]);
        assert_eq!((mean(s.asked_sent), mean(s.sent_taken), mean(s.taken_told)), (3.0, 22.0, 9.0));
        assert!(b.open.is_empty());
        let line = line(s, 1.0).unwrap();
        assert!(line.contains("asked to told median 34.00 ms"), "{line}");
        assert!(line.contains("taken to told (landing) 9.00 ms"), "{line}");
    }

    /// The title two values ahead: when value 1 is told, 2 and 3 are asked
    /// already. A later value tells the earlier ones of the same fence with
    /// it; another fence's values are left alone.
    #[test]
    fn the_lead_and_values_told_together() {
        let t = Instant::now();
        let mut b = Book::default();
        for v in 1..=3 {
            b.asked(0x100, v, at(t, v));
        }
        b.asked(0x200, 1, t);
        b.told(0x100, 1, at(t, 10));
        b.told(0x100, 3, at(t, 20));
        let s = b.take(at(t, 30));
        assert_eq!(s.told, 2);
        // 1 told with 2 and 3 ahead; then 2 and 3 together with none ahead.
        assert_eq!(s.ahead, (2.0, 3));
        assert_eq!(s.asked_told, vec![9.0, 18.0, 17.0]);
        assert_eq!(b.open.keys().copied().collect::<Vec<_>>(), vec![(0x200, 1)]);
    }

    /// A list's write into a fence's value has no asked stamp: it counts as
    /// told, and in the sent-to-taken and landing stretches only. A value
    /// taken that was never sent is not opened.
    #[test]
    fn a_written_value_and_one_never_sent() {
        let t = Instant::now();
        let mut b = Book::default();
        b.sent(0x300, 5, t);
        b.taken(0x300, 5, at(t, 12));
        b.taken(0x400, 1, at(t, 12));
        assert!(!b.open.contains_key(&(0x400, 1)));
        b.told(0x300, 5, at(t, 15));
        let s = b.take(at(t, 20));
        assert_eq!(s.told, 1);
        assert!(s.asked_told.is_empty());
        assert_eq!((mean(s.sent_taken), mean(s.taken_told)), (12.0, 3.0));
        let line = line(s, 1.0).unwrap();
        assert!(line.contains("1.0 values told, 0.0 of them asked"), "{line}");
    }

    /// A value never told is dropped once it is two seconds old; nothing
    /// told gives no line.
    #[test]
    fn untold_values_are_dropped_late() {
        let t = Instant::now();
        let mut b = Book::default();
        b.asked(0x100, 1, t);
        assert!(line(b.take(at(t, 1_000)), 1.0).is_none());
        assert_eq!(b.open.len(), 1);
        b.take(at(t, 2_500));
        assert!(b.open.is_empty());
    }

    #[test]
    fn shares_of_sorted_times() {
        assert_eq!(at_share(&[], 0.5), 0.0);
        let v = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        assert_eq!((at_share(&v, 0.5), at_share(&v, 0.9)), (6.0, 9.0));
    }
}
