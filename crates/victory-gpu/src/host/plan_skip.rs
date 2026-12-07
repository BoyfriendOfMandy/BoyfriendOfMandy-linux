//! Build plan part C1: no card plan where nothing is tracked (`VICTORY_PLAN_SKIP`, [`plan_skip`]). The decision is
//! taken in `Host::card_before`.

use std::sync::atomic::Ordering;

/// Build plan part C1, no per-submission plan where nothing is tracked
/// (`VICTORY_PLAN_SKIP`, a part of [`crate::switch::part`] that `VICTORY_AB`
/// can turn). A submission's card plan is for the ranges of copies in the
/// card's memory it may write (declared, or picked from a heap): their
/// pieces are hashed ahead of its lists the first time, compared behind them,
/// and what differs is fetched and merged into title memory. Memory on tier 1
/// is the card's (its part brings it back where the title reads it) and on
/// tier 2 the title's own, read in place: neither needs it. So a submission
/// whose ranges are all on tier 1 or 2 (by the address map,
/// `crate::addrmap::tier_now`) has none: [`plan_skipped`]. One range on tier
/// 3 keeps today's path for the whole submission. What the title changed is
/// sent up as before.
pub(super) fn plan_skip() -> bool {
    crate::larp_part!("VICTORY_PLAN_SKIP")
}

/// Whether a submission with these ranges (title address, bytes) of copies in
/// the card's memory skips its card plan ([`plan_skip`]): every one on tier 1
/// or 2 by `tier` (asked for each until one is on tier 3).
pub(super) fn plan_skipped(mut ranges: impl Iterator<Item = (u64, u64)>, tier: impl Fn(u64, u64) -> u8) -> bool {
    ranges.all(|(at, len)| tier(at, len) <= 2)
}

/// Since the last frame line: submissions whose card plan was skipped
/// ([`plan_skip`]), and those kept for a range on tier 3.
pub(super) static PLAN_SKIPS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// For the frame-rate line.
pub(super) fn line(frames: f64) {
    if plan_skip() {
        let [skipped, kept] = PLAN_SKIPS.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
        tracing::info!(
            "card plans per frame (VICTORY_PLAN_SKIP): {skipped:.1} skipped, every range on tier 1 or 2; {kept:.1} kept for a \
             range on tier 3"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::plan_skipped;

    /// Build plan C1: a submission whose ranges of copies in the card's memory are all on tier 1 or 2 has no card
    /// plan; one with none has nothing to plan either.
    #[test]
    fn ranges_on_tiers_one_and_two_skip_the_plan() {
        let tiers = |t: &'static [(u64, u8)]| move |at: u64, _len: u64| t.iter().find(|r| r.0 == at).map_or(3, |r| r.1);
        let held = tiers(&[(0x1000, 1), (0x2000, 2), (0x3000, 1)]);
        assert!(plan_skipped([(0x1000, 64), (0x2000, 64), (0x3000, 4096)].into_iter(), held));
        assert!(plan_skipped(std::iter::empty(), held));
    }

    /// Build plan C1, negative control [F25]: with one range on tier 3 in the submission its plan is kept whole (the
    /// first hashing, the compare and the fetch all run, as today's path); the fake that gives the tiers is asked
    /// until the tier 3 range, and a range the map does not hold is tier 3.
    #[test]
    fn one_range_on_tier_three_keeps_the_plan() {
        let asked = std::cell::Cell::new(0);
        let tier = |at: u64, _len: u64| {
            asked.set(asked.get() + 1);
            match at {
                0x1000 | 0x3000 => 1,
                0x2000 => 3,
                _ => 3,
            }
        };
        assert!(!plan_skipped([(0x1000, 64), (0x2000, 64), (0x3000, 64)].into_iter(), tier));
        assert_eq!(asked.get(), 2, "asked up to the range on tier 3");
        assert!(!plan_skipped([(0x9000, 64)].into_iter(), tier), "not held by the map: tier 3");
        // With the map off every range is tier 3 (`crate::addrmap::tier_now`): nothing is skipped.
        assert!(!plan_skipped([(0x1000, 64)].into_iter(), |_, _| 3));
    }
}
