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

/// `VICTORY_LARP=1`: every part of the memory redesign ported from the larp project on at once (each part also has
/// its own switch, [`larp_part!`]). Off by default: the layer works as before.
pub fn larp_all() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_all_from(std::env::var_os("VICTORY_LARP").as_deref()))
}

/// [`larp_all`] for a value of `VICTORY_LARP`.
pub fn larp_all_from(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

/// A part of the memory redesign ported from the larp project: off unless its variable is `1` or `VICTORY_LARP=1`
/// ([`larp_all`]), read once; with `VICTORY_AB` naming it (diagnostics builds), on and off while the title runs,
/// whatever `VICTORY_LARP` says.
#[macro_export]
#[doc(hidden)]
macro_rules! larp_part {
    ($name:literal) => {{
        #[cfg(all(windows, feature = "diagnostics"))]
        {
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match BIT.get_or_init(|| match $crate::ab::bit($name) {
                Some(bit) => Err(bit),
                None => Ok(std::env::var_os($name).is_some_and(|v| v == "1") || $crate::switch::larp_all()),
            }) {
                Ok(on) => *on,
                Err(bit) => $crate::ab::on(*bit),
            }
        }
        #[cfg(not(all(windows, feature = "diagnostics")))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| std::env::var_os($name).is_some_and(|v| v == "1") || $crate::switch::larp_all())
        }
    }};
}

/// [`larp_part_fixed!`] for a value of its variable and of `VICTORY_LARP` ([`larp_all`]).
pub fn larp_part_fixed_from(value: Option<&OsStr>, larp: bool) -> bool {
    value.is_some_and(|v| v == "1") || larp
}

/// A part of the memory redesign that cannot be turned on and off inside a run (what it makes when it is on is
/// not what the layer makes without it, and neither can take the other's place while the title runs): off unless
/// its variable is `1` or `VICTORY_LARP=1` ([`larp_all`]), read once. Unlike [`larp_part!`], `VICTORY_AB` naming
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
                    "VICTORY_AB names a part that cannot be turned inside a run: it goes by its own variable and \
                     VICTORY_LARP, the same in every phase"
                );
            }
            $crate::switch::larp_part_fixed_from(std::env::var_os($name).as_deref(), $crate::switch::larp_all())
        })
    }};
}

#[cfg(test)]
mod tests {
    use super::{larp_all_from, larp_part_fixed_from, value_is_on};

    #[test]
    fn a_fixed_part_is_on_only_with_1_or_every_part() {
        assert!(!larp_part_fixed_from(None, false), "off by default");
        for v in ["", "0", "yes", "2", " 1"] {
            assert!(!larp_part_fixed_from(Some(OsStr::new(v)), false), "{v:?}");
        }
        assert!(larp_part_fixed_from(Some(OsStr::new("1")), false));
        assert!(larp_part_fixed_from(None, true), "VICTORY_LARP=1: every part");
        assert!(larp_part_fixed_from(Some(OsStr::new("0")), true), "VICTORY_LARP=1 wins over its own 0, as larp_part");
    }
    use std::ffi::OsStr;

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

    #[test]
    fn the_larp_switch_is_on_only_with_1() {
        assert!(!larp_all_from(None));
        assert!(!larp_all_from(Some(OsStr::new("0"))));
        assert!(!larp_all_from(Some(OsStr::new("yes"))));
        assert!(larp_all_from(Some(OsStr::new("1"))));
    }
}
