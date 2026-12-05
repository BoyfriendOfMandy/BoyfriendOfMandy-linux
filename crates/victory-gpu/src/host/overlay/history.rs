//! The last seconds of frame times, for the graphs and the 1 % low.

use std::collections::VecDeque;

/// Seconds of frames kept: the detailed layout's graph shows them all, the compact box's
/// sparkline the last [`super::look::SPARKLINE_SECONDS`].
pub(crate) const SECONDS: f64 = 10.0;
/// At most this many frames are kept (ten seconds at 400 frames a second); past it the
/// oldest go first.
const MOST: usize = 4096;

/// Frame times in ms, with when each frame ended (seconds on the history's own clock).
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    frames: VecDeque<(f64, f32)>,
}

impl History {
    /// A frame that took `ms` ended at `at`.
    pub(crate) fn push(&mut self, at: f64, ms: f32) {
        while self.frames.front().is_some_and(|f| f.0 < at - SECONDS) || self.frames.len() >= MOST {
            self.frames.pop_front();
        }
        self.frames.push_back((at, ms));
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
    }

    /// The frames that ended in the last `seconds` before `now`, oldest first.
    pub(crate) fn since(&self, now: f64, seconds: f64) -> impl Iterator<Item = (f64, f32)> + '_ {
        self.frames.iter().copied().filter(move |f| f.0 >= now - seconds)
    }

    /// The 1 % low of the last `seconds` before `now`: 1000 over the frame time that 99 % of
    /// those frames took no longer than (its 99th percentile, the nearest rank; as the other
    /// fork's overlay and most benchmarks give it). None for fewer than 2 frames.
    pub(crate) fn one_percent_low(&self, now: f64, seconds: f64) -> Option<f64> {
        let mut times: Vec<f32> = self.since(now, seconds).map(|f| f.1).collect();
        if times.len() < 2 {
            return None;
        }
        times.sort_by(f32::total_cmp);
        // The nearest rank: of 100 frames the 99th, of 300 the 297th.
        let rank = ((times.len() as f64 * 0.99).ceil() as usize).clamp(1, times.len());
        Some(1000.0 / f64::from(times[rank - 1]).max(0.001))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_frames_go() {
        let mut h = History::default();
        for i in 0..1200 {
            h.push(f64::from(i) / 60.0, 16.7);
        }
        // Twenty seconds at 60: the last ten are kept.
        let n = h.since(20.0, 100.0).count();
        assert!((600..=602).contains(&n), "{n}");
        for i in 0..10_000 {
            h.push(20.0 + f64::from(i) / 1e5, 0.01);
        }
        assert_eq!(h.since(30.0, 100.0).count(), MOST);
        h.clear();
        assert_eq!(h.since(30.0, 100.0).count(), 0);
    }

    #[test]
    fn the_one_percent_low_is_the_slowest_frames() {
        let mut h = History::default();
        assert_eq!(h.one_percent_low(0.0, 10.0), None);
        // 296 frames of 20 ms and 4 of 50: more than 1 % took 50 ms, so the 1 % low is 20 fps.
        let mut at = 0.0;
        for i in 0..300 {
            let ms = if i % 75 == 50 { 50.0 } else { 20.0 };
            at += f64::from(ms) / 1e3;
            h.push(at, ms);
        }
        assert_eq!(h.one_percent_low(at, 10.0), Some(20.0));
        // One slow frame in 300 is under 1 %: the 1 % low is the others'.
        let mut h = History::default();
        let mut at = 0.0;
        for i in 0..300 {
            let ms = if i == 10 { 80.0 } else { 25.0 };
            at += f64::from(ms) / 1e3;
            h.push(at, ms);
        }
        assert_eq!(h.one_percent_low(at, 10.0), Some(40.0));
    }
}
