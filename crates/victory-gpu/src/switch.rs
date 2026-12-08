//! The `VICTORY_*` on/off switches (`VICTORY_D3D12_DEBUG=1` and its siblings).

use std::ffi::OsStr;

/// Whether a switch's value turns it on: it is set, and is not `0`.
///
/// A switch used to be on whenever its variable existed, so `VICTORY_D3D12_WARP=0` (typed to switch it off, or left
/// over from comparing two runs) still selected the software adapter. Any other value keeps the old meaning.
fn value_is_on(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v != "0")
}

/// Whether the environment variable `name` switches something on.
pub(crate) fn on(name: &str) -> bool {
    value_is_on(std::env::var_os(name).as_deref())
}

/// A switch that is on unless its variable is `0`, read once; with
/// `VICTORY_AB` naming it (diagnostics builds, `crate::ab`), on and off while
/// the title runs.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! toggled {
    ($name:literal) => {{
        #[cfg(feature = "diagnostics")]
        {
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match BIT.get_or_init(|| match $crate::ab::bit($name) {
                Some(bit) => Err(bit),
                None => Ok(std::env::var_os($name).is_none_or(|v| v != "0")),
            }) {
                Ok(on) => *on,
                Err(bit) => $crate::ab::on(*bit),
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| std::env::var_os($name).is_none_or(|v| v != "0"))
        }
    }};
}

/// A switch that is off unless its variable is `1`, read once; with
/// `VICTORY_AB` naming it (diagnostics builds), on and off while the title
/// runs.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! asked_for {
    ($name:literal) => {{
        static ASKED: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
        let asked = ASKED.get_or_init(|| {
            #[cfg(feature = "diagnostics")]
            if let Some(bit) = $crate::ab::bit($name) {
                return Err(bit);
            }
            Ok(std::env::var_os($name).is_some_and(|v| v == "1"))
        });
        match *asked {
            Ok(on) => on,
            #[cfg(feature = "diagnostics")]
            Err(bit) => $crate::ab::on(bit),
            #[cfg(not(feature = "diagnostics"))]
            Err(_) => false,
        }
    }};
}

/// Whether a part of the build plan is on ([`victory_core::arch::part`]): its own variable at `1` or `0` first, then
/// `VICTORY_LARP=1` for a part ported from the larp project, then `VICTORY_ARCH=new` for any part. Read each call.
pub fn part(name: &str) -> bool {
    victory_core::arch::part(name)
}

/// The value of a switch with a level or a list ([`victory_core::arch::level`]): its own, then its value under
/// `VICTORY_ARCH=new`, then `None` (the reader's default). Read each call.
pub fn level(name: &str) -> Option<String> {
    victory_core::arch::level(name)
}

/// The level a switch's value asks for, as a number: unset is 0, a value that is no number is `junk`, and a level
/// above `built` (the build plan's next level, not built yet) is read as `built`; with whether it was above.
pub fn level_number(value: Option<&str>, built: u8, junk: u8) -> (u8, bool) {
    let asked = match value.map(str::trim) {
        None => 0,
        Some(v) => v.parse::<u8>().unwrap_or(junk),
    };
    (asked.min(built), asked > built)
}

/// [`level_number`] of the switch `name` ([`level`]), saying once if a level above `built` was asked for.
pub fn built_level(name: &'static str, built: u8, junk: u8) -> u8 {
    let (level, above) = level_number(level(name).as_deref(), built, junk);
    if above {
        tracing::warn!("{name}: a level above {built} is not built yet; level {built}");
    }
    level
}

/// Whether `part`'s older switches are what it needs ([`victory_core::arch::missing`]); if not, says once which is
/// missing and is false.
pub fn prerequisites(part: &str) -> bool {
    match victory_core::arch::missing(part) {
        None => true,
        Some((needs, what)) => {
            static SAID: std::sync::Mutex<Vec<(String, &'static str)>> = std::sync::Mutex::new(Vec::new());
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            if !said.iter().any(|(p, n)| p == part && *n == needs) {
                said.push((part.to_owned(), needs));
                tracing::warn!("{part} needs {needs} {what}: it stays off");
            }
            false
        }
    }
}

/// A part of the build plan (the memory redesign ported from the larp project among them): off unless its variable
/// is `1`, or `VICTORY_LARP=1` for a larp part, or `VICTORY_ARCH=new` ([`part`]; its own `0` wins over both), read
/// once; with `VICTORY_AB` naming it (diagnostics builds), on and off while the title runs.
#[macro_export]
#[doc(hidden)]
macro_rules! larp_part {
    ($name:literal) => {{
        #[cfg(all(windows, feature = "diagnostics"))]
        {
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match BIT.get_or_init(|| match $crate::ab::bit($name) {
                Some(bit) => Err(bit),
                None => Ok($crate::switch::part($name)),
            }) {
                Ok(on) => *on,
                Err(bit) => $crate::ab::on(*bit),
            }
        }
        #[cfg(not(all(windows, feature = "diagnostics")))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| $crate::switch::part($name))
        }
    }};
}

/// A part of the build plan that cannot be turned on and off inside a run (what it makes when it is on is not what
/// the layer makes without it, and neither can take the other's place while the title runs): on as [`part`] says,
/// read once. Unlike [`larp_part!`], `VICTORY_AB` naming
/// it does not turn it (diagnostics builds say so once in the log): the A/B's phases would differ by nothing.
#[macro_export]
#[doc(hidden)]
macro_rules! larp_part_fixed {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| {
            #[cfg(all(windows, feature = "diagnostics"))]
            if $crate::ab::bit($name).is_some() {
                tracing::warn!(
                    switch = $name,
                    "VICTORY_AB names a part that cannot be turned inside a run: it goes by its own variable, \
                     VICTORY_LARP and VICTORY_ARCH, the same in every phase"
                );
            }
            $crate::switch::part($name)
        })
    }};
}

#[cfg(test)]
mod tests {
    use super::value_is_on;
    use std::ffi::OsStr;
    use victory_core::arch::{Arch, part_from};


    /// The rule the two macros keep (`victory_core::arch::part`), for a larp part: since the build plan of
    /// 2026-12-06 a part's own `0` wins over `VICTORY_LARP=1` (it lost before), so "everything but one part" can run.
    #[test]
    fn a_larp_part_is_on_with_1_every_part_or_new_and_off_with_its_own_0() {
        assert!(!part_from(None, false, Arch::Old, true), "off by default");
        for v in ["", "yes", "2", " 1"] {
            assert!(!part_from(Some(OsStr::new(v)), false, Arch::Old, true), "{v:?}");
        }
        assert!(part_from(Some(OsStr::new("1")), false, Arch::Old, true));
        assert!(part_from(None, true, Arch::Old, true), "VICTORY_LARP=1: every larp part");
        assert!(part_from(None, false, Arch::New, true), "VICTORY_ARCH=new: every part");
        assert!(!part_from(Some(OsStr::new("0")), true, Arch::Old, true), "its own 0 wins over VICTORY_LARP=1");
        assert!(!part_from(Some(OsStr::new("0")), false, Arch::New, true), "and over VICTORY_ARCH=new");
    }

    #[test]
    fn a_level_above_what_is_built_is_read_as_the_built_one() {
        use super::level_number;
        assert_eq!(level_number(None, 1, 0), (0, false), "unset");
        assert_eq!(level_number(Some("0"), 1, 0), (0, false));
        assert_eq!(level_number(Some("1"), 1, 0), (1, false));
        assert_eq!(level_number(Some(" 2 "), 1, 0), (1, true), "asked above what is built");
        assert_eq!(level_number(Some("2"), 2, 0), (2, false), "once it is built");
        assert_eq!(level_number(Some("yes"), 1, 0), (0, false), "junk as the reader had it: off");
        assert_eq!(level_number(Some("yes"), 1, 1), (1, false), "junk as the reader had it: on");
    }

    /// The readers stage 0 of the build plan moved onto `level`: unset each reads as before, under
    /// `VICTORY_ARCH=new` as the plan asks (or, for a level not built yet, as the level below), and the switch's own
    /// value wins. (The thread count, the upload queue and the paired list have tests beside their readers.)
    #[test]
    fn the_readers_read_today_unset_and_the_plan_under_new() {
        use super::level_number;
        use victory_core::arch::level_from;
        let level = |name: &str, v: Option<&str>, arch| level_from(v.map(OsStr::new), arch, name);
        // `VICTORY_RELAY_EACH` (on unless 0).
        let each = |v, arch| level("VICTORY_RELAY_EACH", v, arch).is_some_and(|v| v != "0");
        assert!(!each(None, Arch::Old));
        assert!(each(None, Arch::New));
        assert!(!each(Some("0"), Arch::New));
        // `VICTORY_INDIRECT_MERGE` (1 joins by today's rule, 2 beyond it, build plan D1; above 2 read as 2; junk
        // off).
        let merge = |v, arch| level_number(level("VICTORY_INDIRECT_MERGE", v, arch).as_deref(), 2, 0);
        assert_eq!(merge(None, Arch::Old), (0, false));
        assert_eq!(merge(Some("1"), Arch::Old), (1, false));
        assert_eq!(merge(None, Arch::New), (0, false), "out of new since Session X5: today's 0");
        assert_eq!(merge(Some("2"), Arch::New), (2, false), "2 by its own row");
        assert_eq!(merge(Some("1"), Arch::New), (1, false), "its own value wins");
        assert_eq!(merge(Some("3"), Arch::Old), (2, true), "a level not built yet: the one below");
        assert_eq!(merge(Some("0"), Arch::New), (0, false));
        assert_eq!(merge(Some("yes"), Arch::Old), (0, false), "off, as before");
        // `VICTORY_CLAMP_ONCE` (any value but 0 on, as before; 2 the clamp after the writing pass, build plan D2).
        let clamp = |v, arch| level_number(level("VICTORY_CLAMP_ONCE", v, arch).as_deref(), 2, 1);
        assert_eq!(clamp(None, Arch::Old), (0, false));
        assert_eq!(clamp(Some("yes"), Arch::Old), (1, false), "on, as before");
        assert_eq!(clamp(Some("1"), Arch::Old), (1, false), "level 1, as before");
        assert_eq!(clamp(None, Arch::New), (0, false), "out of new since Session X5: today's 0");
        assert_eq!(clamp(Some("2"), Arch::New), (2, false), "2 by its own row");
        assert_eq!(clamp(Some("0"), Arch::New), (0, false));
        // `VICTORY_ASYNC_QUEUE` (`plan` plans; `on` is the compute queue, build plan D5:
        // `crate::host::two_queues::mode_from`). Left out of `new` after Session X4: unset there too, on by its row.
        assert_eq!(level("VICTORY_ASYNC_QUEUE", None, Arch::Old), None);
        assert_eq!(level("VICTORY_ASYNC_QUEUE", None, Arch::New), None);
        assert_eq!(level("VICTORY_ASYNC_QUEUE", Some("on"), Arch::New).as_deref(), Some("on"));
        assert_eq!(level("VICTORY_ASYNC_QUEUE", Some("plan"), Arch::New).as_deref(), Some("plan"));
        // `VICTORY_RELAY` (not one the plan sets: unset under new too).
        assert_eq!(level("VICTORY_RELAY", None, Arch::New), None);
    }

    #[test]
    fn unset_is_off() {
        assert!(!value_is_on(None));
    }

    #[test]
    fn zero_is_off() {
        assert!(!value_is_on(Some(OsStr::new("0"))));
    }

    #[test]
    fn one_is_on() {
        assert!(value_is_on(Some(OsStr::new("1"))));
    }

    #[test]
    fn other_values_keep_their_old_meaning() {
        // Documented as `=1`; anything else that was on before stays on: only `0` is new.
        for value in ["", "true", "yes", "2", "00", " 0", "0 "] {
            assert!(value_is_on(Some(OsStr::new(value))), "{value:?}");
        }
    }

}
