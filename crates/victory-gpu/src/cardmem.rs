//! The card's memory as one budget (build plan part A3, `VICTORY_TEXTURES`): what the system allows, what the layer
//! aims to stay under, and the texture detail the player asks for. Adapted from the larp project's
//! `crates/larp-gpu/src/cardmem.rs` (GPL-3.0, as this program is).
//!
//! The system accounts a budget of the card's own memory to the process and does not refuse what goes past it: it
//! moves the excess to the PC's memory, the card then reads it from there, and frames take seconds (larp's release runs
//! on a card with a budget of 7.1 GB, M). Nothing of the title's sizes itself by the host's card (its budgets are
//! constants by console), so the bound is the layer's to keep.
//!
//! **The figures** ([`figures`]) are asked of the system once a frame and held: every reader in a frame goes by the
//! same figures. The launch may name a lower budget (`VICTORY_CARD_BUDGET`, in MiB): for a card other programs share,
//! and for a run on a large card that is to behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the system's budget moves by hundreds of MB while
//! a title runs, and what no pool names (the runtime's and the driver's own) grows with it. A pool of the layer's that
//! may grow asks first ([`may_grow`]); one that may be placed in the PC's memory instead asks [`may_place`].
//!
//! **The texture detail.** The title asks for a streamed texture's levels by band, one level a band, from its distance
//! against thresholds; the replacement of its band choice (victory-hle `mips_front`, the `stream_band` group) takes
//! [`texture_drop`] bands off every answer, so the title streams that many levels coarser and drops them through its
//! own jobs (`VICTORY_TEXTURE_DROP`, 0 to 2; 0, the default, is the title's own choice).
//!
//! Left out of larp's: the account by pool (larp's `hostmem.rs`, a diagnostics group here) and the line by class, the
//! kept textures' cache and the alias pool's sharing (with larp's mip handles, not ported).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

impl Figures {
    /// The figures from the system's budget and use, and the budget the launch asked for (0: the system's).
    pub(crate) fn from(system: u64, used: u64, asked: u64) -> Figures {
        Figures { budget: if asked == 0 { system } else { system.min(asked) }, system, used }
    }

    /// What the layer aims to stay under: the budget less a sixteenth of it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space a growing pool is held at while the use is near the target: a sixteenth of the budget, between
    /// [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }

    /// Whether a pool may grow by `bytes`, with `grown` what it grew by since the figures were taken: the use stays at
    /// or under the target.
    pub(crate) fn may_grow(&self, grown: u64, bytes: u64) -> bool {
        self.used.saturating_add(grown).saturating_add(bytes) <= self.target()
    }

    /// Whether a copy of `bytes` may be made in the card's memory instead of the PC's, with `placed` what was allowed
    /// since the figures were taken: the use stays under four fifths of the budget (the fifth is for the textures and
    /// targets made after the copies, as the world loads).
    pub(crate) fn may_place(&self, placed: u64, bytes: u64) -> bool {
        self.used.saturating_add(placed).saturating_add(bytes) <= self.budget / 10 * 8
    }
}

/// The budget the launch asked for (`VICTORY_CARD_BUDGET`, MiB), in bytes; 0: the system's. Read once.
fn asked() -> u64 {
    static ASKED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let mib = std::env::var("VICTORY_CARD_BUDGET").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        if mib != 0 {
            tracing::info!("card memory: a budget of {mib} MB asked for (VICTORY_CARD_BUDGET); the lower of it and the system's holds");
        }
        mib.saturating_mul(1 << 20)
    })
}

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: its frame and time, and what it gave.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None });
/// Bytes a pool grew by, and bytes [`may_place`] allowed, since the last look.
static GROWN_SINCE: AtomicU64 = AtomicU64::new(0);
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

/// The card's memory as the layer goes by it this frame; asked of the system at the first call of a frame (and after
/// [`HELD`] where none begins). `None`: the system reports none.
#[cfg(windows)]
pub(crate) fn figures() -> Option<Figures> {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(|e| e.into_inner());
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return l.figures;
    }
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures::from(system, used, asked()));
    GROWN_SINCE.store(0, Relaxed);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    l.figures
}

/// Whether a pool of the layer's may grow by `bytes` this frame ([`Figures::may_grow`]); what it grew by since the
/// frame's look counts with the use. With no figures, it may. (Asked by larp's texture heap, `texheap.rs`, which comes
/// with its mip handles: not ported.)
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn may_grow(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.may_grow(GROWN_SINCE.load(Relaxed), bytes);
    if may {
        GROWN_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// Whether a copy of `bytes` may be made in the card's memory instead of the PC's ([`Figures::may_place`]). With no
/// figures, it may. (Asked by larp's copies of title memory, part of the address map's row: not ported here.)
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.may_place(PLACED_SINCE.load(Relaxed), bytes);
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// The line every 300 presents while the part is on: the budget, the target and the use against it.
#[cfg(windows)]
pub(crate) fn presented() {
    static PRESENTS: AtomicU64 = AtomicU64::new(0);
    if !crate::texevents::on() || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(300) {
        return;
    }
    tracing::info!("{}", line(figures(), texture_drop()));
}

fn line(f: Option<Figures>, drop: u32) -> String {
    let Some(f) = f else {
        return "card memory (VICTORY_TEXTURES): the system reports no figures".to_owned();
    };
    let mb = |b: u64| b >> 20;
    format!(
        "card memory (VICTORY_TEXTURES): target {} MB of a budget of {} MB{}, the use {} it by {} MB; streamed textures \
         {drop} levels below the title's choice",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (VICTORY_CARD_BUDGET)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
    )
}

/// The most levels [`texture_drop`] takes: the bands are four, and the coarsest stays.
pub(crate) const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice every streamed texture is asked for (`VICTORY_TEXTURE_DROP`, 0 to
/// [`MOST_TEXTURE_DROP`]; 0 when unset), read once.
pub fn texture_drop() -> u32 {
    static DROP: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *DROP.get_or_init(|| {
        texture_drop_from(std::env::var("VICTORY_TEXTURE_DROP").ok().as_deref())
    })
}

/// [`texture_drop`] for a value of its variable: a number, at most [`MOST_TEXTURE_DROP`]; anything else 0.
pub(crate) fn texture_drop_from(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(MOST_TEXTURE_DROP)
}

/// The band the title's choice gives a streamed texture at squared distance `d2` with `thresholds` and `scale` (larp's
/// reading of this build: the first `i` with `thresholds[i] > d2 * scale`, an unordered compare not above, else their
/// count; the band 3 less it, at least 0), less `drop` bands.
pub fn stream_band(d2: f32, thresholds: &[f32], scale: f32, drop: u32) -> u32 {
    let x = d2 * scale;
    let i = thresholds.iter().position(|&t| t > x).unwrap_or(thresholds.len());
    3u32.saturating_sub(i as u32).saturating_sub(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn the_target_is_the_budget_less_a_margin_and_the_launch_may_lower_the_budget() {
        let f = Figures::from(8 * GB, 0, 0);
        assert_eq!(f.budget, 8 * GB);
        assert_eq!(f.target(), 8 * GB - GB / 2, "a sixteenth");
        assert_eq!(f.reserve(), GB / 2);
        let small = Figures::from(2 * GB, 0, 0);
        assert_eq!(small.target(), 2 * GB - (256 << 20), "at least 256 MB");
        assert_eq!(small.reserve(), 256 << 20);
        assert_eq!(Figures::from(8 * GB, 0, 6 * GB).budget, 6 * GB, "the launch's, lower");
        assert_eq!(Figures::from(8 * GB, 0, 12 * GB).budget, 8 * GB, "never above the system's");
        assert_eq!(Figures::from(64 * GB, 0, 0).reserve(), GB, "at most 1 GB");
    }

    /// The plan's row: the budget refuses past its limit (the target), counting what grew since the figures.
    #[test]
    fn the_budget_refuses_past_its_limit() {
        let f = Figures::from(8 * GB, 7 * GB, 0);
        let room = f.target() - f.used;
        assert!(f.may_grow(0, room), "up to the target");
        assert!(!f.may_grow(0, room + 1), "past it");
        assert!(!f.may_grow(room, 1), "what grew since the look counts");
        assert!(Figures::from(8 * GB, 0, 0).may_grow(0, 64 << 20), "negative control: an empty card has room");
        // A copy on the card: under four fifths of the budget.
        let f = Figures::from(10 * GB, 7 * GB, 0);
        assert!(f.may_place(0, GB));
        assert!(!f.may_place(GB, 1));
    }

    #[test]
    fn the_band_is_the_titles_less_the_detail_asked_for() {
        let thresholds = [4.0, 16.0, 64.0];
        assert_eq!(stream_band(1.0, &thresholds, 1.0, 0), 3, "nearest: the finest band");
        assert_eq!(stream_band(10.0, &thresholds, 1.0, 0), 2);
        assert_eq!(stream_band(10.0, &thresholds, 0.1, 0), 3, "the scale is applied to the distance");
        assert_eq!(stream_band(100.0, &thresholds, 1.0, 0), 0, "past every threshold");
        assert_eq!(stream_band(f32::NAN, &thresholds, 1.0, 0), 0, "an unordered compare is not above");
        assert_eq!(stream_band(1.0, &[], 1.0, 0), 3, "no thresholds: the first band");
        assert_eq!(stream_band(1.0, &thresholds, 1.0, 2), 1, "two levels coarser");
        assert_eq!(stream_band(10.0, &thresholds, 1.0, 2), 0, "at least 0");
        assert_eq!(texture_drop_from(None), 0);
        assert_eq!(texture_drop_from(Some("1")), 1);
        assert_eq!(texture_drop_from(Some("5")), MOST_TEXTURE_DROP);
        assert_eq!(texture_drop_from(Some("junk")), 0);
    }

    #[test]
    fn the_line_says_over_or_under_the_target() {
        let text = line(Some(Figures::from(8 * GB, 8 * GB, 6 * GB)), 1);
        assert!(text.contains("of a budget of 6144 MB (VICTORY_CARD_BUDGET), the use over it by 2432 MB"), "{text}");
        assert!(text.ends_with("1 levels below the title's choice"), "{text}");
        assert!(line(None, 0).contains("no figures"));
    }
}
