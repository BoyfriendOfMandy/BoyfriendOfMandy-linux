//! The build plan of 2026-12-06 (event-fed memory, described binding, batched card work): one master switch,
//! `VICTORY_ARCH`, and the parts it turns on.
//!
//! - `VICTORY_ARCH=new`: every part of the plan, the larp ports among them, but those left out of it
//!   ([`OUT_OF_NEW`]: each on only when its own variable is `1`).
//! - `VICTORY_ARCH=old`, unset, or anything else: every part off, as before.
//!
//! A part's own variable set to `1` or `0` wins over `VICTORY_ARCH` and over `VICTORY_LARP` ([`part`]), so a run can
//! be "`new` without one part" or "`old` with one part". A switch with a level or a list ([`level`], [`VALUED`])
//! takes its own value first, then its value under `new`, then whatever its reader defaults to. A part that needs an
//! older switch ([`PREREQUISITES`]) stays off without it ([`missing`]).
//!
//! Every crate reads these through this module (the loader places hooks by them, `victory-gpu` and `victory-hle`
//! act by them), so the three cannot disagree.

use std::ffi::OsStr;
use std::sync::OnceLock;

/// What `VICTORY_ARCH` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// Every part off: the layer as it was before the plan.
    Old,
    /// Every part of the plan on.
    New,
}

/// `VICTORY_ARCH`, read once.
pub fn arch() -> Arch {
    static ARCH: OnceLock<Arch> = OnceLock::new();
    *ARCH.get_or_init(|| arch_from(std::env::var_os("VICTORY_ARCH").as_deref()))
}

/// [`arch`] for a value of `VICTORY_ARCH`: only `new` is [`Arch::New`].
pub fn arch_from(value: Option<&OsStr>) -> Arch {
    if value.is_some_and(|v| v == "new") { Arch::New } else { Arch::Old }
}

/// The parts ported from the larp project, which `VICTORY_LARP=1` also turns on.
pub const LARP_PARTS: [&str; 6] = [
    "VICTORY_ROOT_SIZES",
    "VICTORY_FINALS",
    "VICTORY_BUFOBJ",
    "VICTORY_TAKEN_RINGS",
    "VICTORY_HEAP_FEED",
    "VICTORY_PAGER",
];

/// The parts of the plan that are on or off (the larp ports, then the rest, by the plan's letters).
pub const PARTS: [&str; 21] = [
    "VICTORY_ROOT_SIZES",
    "VICTORY_FINALS",
    "VICTORY_BUFOBJ",
    "VICTORY_TAKEN_RINGS",
    "VICTORY_HEAP_FEED",
    "VICTORY_PAGER",
    // A. Memory.
    "VICTORY_FEED_NOTES",
    "VICTORY_COPY_SEND",
    "VICTORY_TEXTURES",
    "VICTORY_COPYBACK",
    "VICTORY_IN_PLACE_PAGES",
    // B. Binding.
    "VICTORY_TABLES",
    "VICTORY_ADDR_MAP",
    "VICTORY_PERMANENT",
    "VICTORY_VIEW_TABLE",
    "VICTORY_LIST_CUTS",
    // A released host heap's held resources behind the running submissions (after Session X4: lists in flight
    // keep the heap, not what its slots view; `victory-gpu` `descriptor::host`).
    "VICTORY_HEAP_RETIRE",
    // C. The line.
    "VICTORY_PLAN_SKIP",
    "VICTORY_RELAY_SHORT",
    "VICTORY_CHUNKED_SEND",
    // D. The card.
    "VICTORY_BARRIER_ELIDE",
];

/// The `VICTORY_LARP` variable, read once.
fn larp() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LARP").is_some_and(|v| v == "1"))
}

/// Parts that `VICTORY_ARCH=new` leaves off: each is on only when its own variable is `1` (its own row).
///
/// - `VICTORY_IN_PLACE_PAGES` (A5), after Session X4 (2026-12-07): every run in which the card faulted had demoted a
///   page array and retired its regions first (as had the clean run with breadcrumbs, so it is not proven the cause),
///   and its letting go of what was placed in a retired region was not whole. It is measured and checked alone
///   (`archinplace`, with breadcrumbs) until its runs are clean.
/// - `VICTORY_TAKEN_RINGS` (larp port), after Session X5 (2026-12-08): its check (`VICTORY_FINALS_CHECK`) found 754
///   ranges of buffers it takes for the card's alone at their creation (class "taken", made final "a creation") whose
///   bytes the title changed with no event of its; their copies held old bytes, and the card drew them: the flashing
///   sign and lights of the new layer, which the old layer (these buffers write-watched) never shows. Its own row
///   (`archtakenrings`) until the writes it misses are known.
pub const OUT_OF_NEW: [&str; 2] = ["VICTORY_IN_PLACE_PAGES", "VICTORY_TAKEN_RINGS"];

/// The architecture the part `name` follows: [`Arch::Old`] for a part left out of `new` ([`OUT_OF_NEW`]), whatever
/// `VICTORY_ARCH` asks for; else `arch`.
pub fn arch_for(name: &str, arch: Arch) -> Arch {
    if OUT_OF_NEW.contains(&name) { Arch::Old } else { arch }
}

/// Whether the part `name` is on: its own variable at `1` or `0` first; then `VICTORY_LARP=1` for a larp part
/// ([`LARP_PARTS`]); then `VICTORY_ARCH=new` for any part not left out of it ([`OUT_OF_NEW`]). Read each call:
/// callers keep the answer.
pub fn part(name: &str) -> bool {
    part_from(std::env::var_os(name).as_deref(), larp(), arch_for(name, arch()), LARP_PARTS.contains(&name))
}

/// [`part`] for a value of the part's variable, of `VICTORY_LARP` (`larp`), of `VICTORY_ARCH`, and whether it is
/// a larp part. A value other than `1` or `0` is as if unset.
pub fn part_from(value: Option<&OsStr>, larp: bool, arch: Arch, larp_part: bool) -> bool {
    match value.and_then(OsStr::to_str) {
        Some("1") => true,
        Some("0") => false,
        _ => (larp_part && larp) || arch == Arch::New,
    }
}

/// Switches with a level or a list, and their value under `VICTORY_ARCH=new`. The first two are parts of the plan;
/// the rest are older switches the plan's parts need ([`PREREQUISITES`]), set to what they need under `new`.
///
/// D1 and D2, executions joined beyond today's rule (`VICTORY_INDIRECT_MERGE=2`) and one clamp after the pass that
/// wrote the arguments (`VICTORY_CLAMP_ONCE=2`), are left out of `new` after Session X5 (2026-12-08). Every card fault
/// of the new layer (Xid 13, an SM warp's MMU fault) stops at one instruction, the same in three builds and in loading
/// too: a pass made early and in a fixed order, as ours are. The clamp at level 2 is the first suspect (it clamps at the
/// title's wait, which can be on a later list than the scratch it writes), and the one row without it did not freeze.
/// Neither has a measured gain: level 2 joined 10 of about 5,500 executions a frame, and clamp-once was slower in its
/// A/B (Session S). Their rows (`archclamp2`, `archmerge2`) put each back.
///
/// D5, the title's compute queues on a host compute queue (`VICTORY_ASYNC_QUEUE=on`), is left out of `new` after
/// Session X4 (2026-12-07): its queue did 1.0 ms of the card's work a frame, against cross-queue waits on nearly
/// every submission (each has sends, and sends go to the direct queue behind every compute flight). It is its own
/// row (`archasync`) until its overlap is designed again.
pub const VALUED: [(&str, &str); 5] = [
    // D4: the paired form for the two programs `play.sh` names without the plan, as today. `all` (every program that
    // reaches the wave-wide or exchange forms) is its own row until it is measured (`archpairedall`): it names
    // programs today's forms translate exactly or drop, and its guarded loads run for every lane, so a loop the lanes
    // leave at different times issues the slowest lane's loads for all of them (Session X3, 2026-12-07: the card
    // 53 ms a frame against 30, one submission 31 ms).
    ("VICTORY_PAIRED_FOR", "71883e40620a567a,34992f2b65a789a5"),
    // B6: list threads.
    ("VICTORY_THIN_THREADS", "16"),
    // Prerequisites.
    ("VICTORY_THIN", "1"),
    ("VICTORY_RELAY_EACH", "1"),
    ("VICTORY_UPLOAD_QUEUE", "1"),
];

/// The value of the switch `name`: its own, if set and not empty; else, under `VICTORY_ARCH=new`, its value in
/// [`VALUED`]; else `None` (its reader's default). Read each call: callers keep the answer.
pub fn level(name: &str) -> Option<String> {
    level_from(std::env::var_os(name).as_deref(), arch(), name)
}

/// [`level`] for a value of the switch's variable and of `VICTORY_ARCH`.
pub fn level_from(value: Option<&OsStr>, arch: Arch, name: &str) -> Option<String> {
    if let Some(v) = value.and_then(OsStr::to_str).filter(|v| !v.is_empty()) {
        return Some(v.to_owned());
    }
    if arch == Arch::New {
        return VALUED.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
    }
    None
}

/// What a part needs of an older switch: the part, the switch, and whether a value of it ([`level`]; `None` if
/// unset) is enough.
pub struct Prerequisite {
    pub part: &'static str,
    pub needs: &'static str,
    pub met: fn(Option<&str>) -> bool,
    /// What it needs, for the log.
    pub what: &'static str,
}

/// The prerequisites ([`missing`]). Under `VICTORY_ARCH=new` each is set ([`VALUED`]) or is already the default.
pub const PREREQUISITES: [Prerequisite; 7] = [
    // The list threads (the launcher sets `VICTORY_THIN=1`).
    Prerequisite { part: "VICTORY_LIST_CUTS", needs: "VICTORY_THIN", met: |v| v == Some("1"), what: "1" },
    Prerequisite { part: "VICTORY_CHUNKED_SEND", needs: "VICTORY_THIN", met: |v| v == Some("1"), what: "1" },
    // The relay (on by default; `0` turns it off), and its landing up to each telling.
    Prerequisite { part: "VICTORY_RELAY_SHORT", needs: "VICTORY_RELAY", met: |v| v != Some("0"), what: "not 0" },
    Prerequisite { part: "VICTORY_RELAY_SHORT", needs: "VICTORY_RELAY_EACH", met: |v| v == Some("1"), what: "1" },
    // The copy queue's uploads (a size gate in MiB; unset or `0` is off).
    Prerequisite {
        part: "VICTORY_COPY_SEND",
        needs: "VICTORY_UPLOAD_QUEUE",
        met: |v| v.and_then(|v| v.trim().parse::<u64>().ok()).is_some_and(|n| n > 0),
        what: "a size gate of 1 or more",
    },
    // Batches of clamped arguments (`1` when unset; `0` is none).
    Prerequisite { part: "VICTORY_INDIRECT_MERGE", needs: "VICTORY_INDIRECT_BATCH", met: |v| v != Some("0"), what: "1 or 2" },
    Prerequisite { part: "VICTORY_CLAMP_ONCE", needs: "VICTORY_INDIRECT_BATCH", met: |v| v != Some("0"), what: "1 or 2" },
];

/// The first prerequisite of `part` that is not met, with what it needs, read now ([`level`] for its switch).
pub fn missing(part: &str) -> Option<(&'static str, &'static str)> {
    missing_from(part, level)
}

/// [`missing`] with the switches' values from `value`.
pub fn missing_from(part: &str, value: impl Fn(&str) -> Option<String>) -> Option<(&'static str, &'static str)> {
    PREREQUISITES
        .iter()
        .filter(|p| p.part == part)
        .find(|p| !(p.met)(value(p.needs).as_deref()))
        .map(|p| (p.needs, p.what))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &str) -> Option<&OsStr> {
        Some(OsStr::new(v))
    }

    #[test]
    fn only_new_is_new() {
        assert_eq!(arch_from(None), Arch::Old);
        for v in ["", "old", "NEW", " new", "1", "junk"] {
            assert_eq!(arch_from(os(v)), Arch::Old, "{v:?}");
        }
        assert_eq!(arch_from(os("new")), Arch::New);
    }

    #[test]
    fn a_part_goes_by_its_own_value_first() {
        for larp in [false, true] {
            for arch in [Arch::Old, Arch::New] {
                for larp_part in [false, true] {
                    assert!(part_from(os("1"), larp, arch, larp_part), "1 wins");
                    assert!(!part_from(os("0"), larp, arch, larp_part), "0 wins");
                }
            }
        }
    }

    #[test]
    fn unset_a_part_follows_larp_then_arch() {
        // Off by default, whatever the part.
        assert!(!part_from(None, false, Arch::Old, true));
        assert!(!part_from(None, false, Arch::Old, false));
        // `VICTORY_LARP=1` turns on the larp parts only.
        assert!(part_from(None, true, Arch::Old, true));
        assert!(!part_from(None, true, Arch::Old, false));
        // `VICTORY_ARCH=new` turns on every part.
        assert!(part_from(None, false, Arch::New, true));
        assert!(part_from(None, false, Arch::New, false));
        // Junk is as if unset.
        for v in ["", "yes", "2", " 1"] {
            assert!(!part_from(os(v), false, Arch::Old, true), "{v:?}");
            assert!(part_from(os(v), false, Arch::New, false), "{v:?}");
        }
    }

    /// A part left out of `new` ([`OUT_OF_NEW`]) is off under `new` unless its own variable is `1`; every other part
    /// follows `new` as before. And `new` sets no level for the compute queue (D5, out of `new` too).
    #[test]
    fn a_part_left_out_of_new_is_on_only_when_named() {
        let in_place = "VICTORY_IN_PLACE_PAGES";
        assert_eq!(arch_for(in_place, Arch::New), Arch::Old);
        assert!(!part_from(None, false, arch_for(in_place, Arch::New), false), "off under new");
        assert!(!part_from(None, true, arch_for(in_place, Arch::New), false), "and under larp");
        assert!(part_from(os("1"), false, arch_for(in_place, Arch::New), false), "on when named");
        assert!(!part_from(os("0"), false, arch_for(in_place, Arch::New), false));
        assert!(part_from(os("1"), false, arch_for(in_place, Arch::Old), false), "on when named under old too");
        for name in PARTS.iter().filter(|n| !OUT_OF_NEW.contains(n)) {
            assert_eq!(arch_for(name, Arch::New), Arch::New, "{name}");
            assert!(part_from(None, false, arch_for(name, Arch::New), LARP_PARTS.contains(name)), "{name}: on under new");
        }
        for name in OUT_OF_NEW {
            assert!(PARTS.contains(&name), "{name} is a part");
        }
        assert_eq!(level_from(None, Arch::New, "VICTORY_ASYNC_QUEUE"), None, "the compute queue: its reader's default");
        assert_eq!(level_from(os("on"), Arch::New, "VICTORY_ASYNC_QUEUE").as_deref(), Some("on"), "its own row");
        // The buffers taken for the card at creation (a larp part): off under new since Session X5, on by name, and
        // still on with `VICTORY_LARP=1` (the larp port as it was).
        let taken = "VICTORY_TAKEN_RINGS";
        assert!(!part_from(None, false, arch_for(taken, Arch::New), true), "taken rings: off under new");
        assert!(part_from(os("1"), false, arch_for(taken, Arch::New), true), "on when named");
        assert!(part_from(None, true, arch_for(taken, Arch::New), true), "on with larp, as the port was");
        // Levels 2 of joining and of the clamp after the writing pass: unset under new since Session X5 (today's 0),
        // and their own values win.
        for name in ["VICTORY_INDIRECT_MERGE", "VICTORY_CLAMP_ONCE"] {
            assert_eq!(level_from(None, Arch::New, name), None, "{name}: its reader's default under new");
            assert_eq!(level_from(os("2"), Arch::New, name).as_deref(), Some("2"), "{name}: its own row");
        }
    }

    #[test]
    fn the_larp_parts_are_parts() {
        for name in LARP_PARTS {
            assert!(PARTS.contains(&name), "{name}");
        }
        let mut all: Vec<&str> = PARTS.iter().chain(VALUED.iter().map(|(n, _)| n)).copied().collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n, "each switch once");
    }

    #[test]
    fn a_level_goes_by_its_own_value_then_new() {
        for (name, under_new) in VALUED {
            assert_eq!(level_from(None, Arch::Old, name), None, "{name}: today's default");
            assert_eq!(level_from(os(""), Arch::Old, name), None, "{name}: empty is unset");
            assert_eq!(level_from(None, Arch::New, name).as_deref(), Some(under_new), "{name}");
            assert_eq!(level_from(os("0"), Arch::New, name).as_deref(), Some("0"), "{name}: its own value wins");
            assert_eq!(level_from(os("7"), Arch::Old, name).as_deref(), Some("7"), "{name}");
        }
        assert_eq!(level_from(None, Arch::New, "VICTORY_NOT_VALUED"), None);
    }

    #[test]
    fn each_prerequisite_is_met_under_new_or_by_default() {
        // Under `new`, with nothing else set: what `new` sets, and the defaults of the rest.
        let under_new = |name: &str| level_from(None, Arch::New, name);
        for p in &PREREQUISITES {
            assert_eq!(missing_from(p.part, under_new), None, "{} needs {}", p.part, p.needs);
        }
    }

    #[test]
    fn a_part_asked_for_alone_says_what_it_lacks() {
        let unset = |_: &str| None;
        assert_eq!(missing_from("VICTORY_LIST_CUTS", unset), Some(("VICTORY_THIN", "1")));
        assert_eq!(missing_from("VICTORY_CHUNKED_SEND", unset), Some(("VICTORY_THIN", "1")));
        assert_eq!(missing_from("VICTORY_RELAY_SHORT", unset), Some(("VICTORY_RELAY_EACH", "1")));
        assert_eq!(missing_from("VICTORY_COPY_SEND", unset), Some(("VICTORY_UPLOAD_QUEUE", "a size gate of 1 or more")));
        // Batches are on by default.
        assert_eq!(missing_from("VICTORY_INDIRECT_MERGE", unset), None);
        assert_eq!(missing_from("VICTORY_CLAMP_ONCE", unset), None);
        // Turned off by their own switches.
        let off = |name: &str| (name == "VICTORY_RELAY" || name == "VICTORY_INDIRECT_BATCH").then(|| "0".to_owned());
        assert_eq!(missing_from("VICTORY_RELAY_SHORT", off), Some(("VICTORY_RELAY", "not 0")));
        assert_eq!(missing_from("VICTORY_INDIRECT_MERGE", off), Some(("VICTORY_INDIRECT_BATCH", "1 or 2")));
        // A gate of 0 is off.
        let zero = |name: &str| (name == "VICTORY_UPLOAD_QUEUE").then(|| "0".to_owned());
        assert!(missing_from("VICTORY_COPY_SEND", zero).is_some());
        // A part with no prerequisite.
        assert_eq!(missing_from("VICTORY_TABLES", unset), None);
    }
}
