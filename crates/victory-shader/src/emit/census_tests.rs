//! Tests of the census's form and wave size (`bitcode/census.rs`, `VICTORY_SHADER_CENSUS`):
//! each try of the translator at a program names its form for the modules it writes, the kept
//! module's census says which try made it, and the translation is the same with the census on
//! and off.

use super::census;
use super::lds_loop_tests::tile;
use super::paired_lower_tests::{NAMED, emitted_on, lds_halves_in_execz, lds_subtracts};
use crate::native::NativeProgram;

/// Runs `f` with the census `on`, on this thread only.
fn with_census<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = census::TEST_CENSUS.replace(Some(on));
    let r = f();
    census::TEST_CENSUS.set(was);
    r
}

/// `native` translated as the shader cache asks on a host of `host` lanes, named for the paired
/// form or not, with the census on: its DXIL and the census of the module kept.
fn counted(native: &NativeProgram, host: u32, named: bool) -> (Vec<u8>, Option<census::Census>) {
    with_census(true, || {
        let (shader, _) = emitted_on(native, if named { NAMED } else { None }, host);
        let dxil = shader.expect("translated").dxil;
        let c = census::take(&dxil);
        (dxil, c)
    })
}

/// Programs, their host and naming, and the form and wave size their kept module was made in.
fn cases() -> Vec<(&'static str, NativeProgram, u32, bool, &'static str, u32)> {
    vec![
        (
            "a subtract, 64 lanes",
            lds_subtracts(false),
            64,
            false,
            "plain",
            64,
        ),
        (
            "a subtract, 32 lanes",
            lds_subtracts(false),
            32,
            false,
            "plain",
            32,
        ),
        (
            "a subtract, named",
            lds_subtracts(false),
            32,
            true,
            "paired",
            32,
        ),
        (
            "LDS in an execz branch",
            lds_halves_in_execz(64),
            32,
            false,
            "without skips",
            32,
        ),
        (
            "a shared LDS write in a lane loop",
            tile(true),
            32,
            false,
            "wide fallback+wave-wide branches",
            32,
        ),
        ("the tile without LDS", tile(false), 64, false, "plain", 0),
    ]
}

/// The census names the try that made the module kept, and the wave size it asks for.
#[test]
fn the_form_and_wave_of_the_module_kept() {
    for (name, native, host, named, form, wave) in cases() {
        let (_, c) = counted(&native, host, named);
        let c = c.unwrap_or_else(|| panic!("{name}: no census"));
        assert_eq!((c.form.as_str(), c.wave), (form, wave), "{name}");
        assert!(c.counts[0] > 0, "{name}");
    }
}

/// The census changes nothing of the translation: the same DXIL, byte for byte, with it on and
/// off; off, nothing is counted.
#[test]
fn the_translation_is_the_same_with_the_census_on_and_off() {
    for (name, native, host, named, _, _) in cases() {
        let (on, _) = counted(&native, host, named);
        let off = with_census(false, || {
            let (shader, _) = emitted_on(&native, if named { NAMED } else { None }, host);
            let dxil = shader.expect("translated").dxil;
            assert!(
                census::take(&dxil).is_none(),
                "{name}: counted with the census off"
            );
            dxil
        });
        assert_eq!(on, off, "{name}");
    }
}

/// A form names the modules written inside it, inside the forms that live already, and is
/// dropped when its try panics: the next program's first try is `plain` again.
#[test]
fn forms_nest_and_are_dropped_when_a_try_panics() {
    let native = lds_subtracts(false);
    let c = with_census(true, || {
        let _outer = census::form("outer");
        let _inner = census::form("inner");
        let (shader, _) = emitted_on(&native, None, 64);
        census::take(&shader.expect("translated").dxil)
    });
    assert_eq!(c.expect("a census").form, "outer+inner");
    let panicked = std::panic::catch_unwind(|| {
        with_census(true, || {
            let _form = census::form("a try that panics");
            panic!("a pipeline's build");
        })
    });
    assert!(panicked.is_err());
    census::TEST_CENSUS.set(None);
    let (_, c) = counted(&native, 64, false);
    assert_eq!(c.expect("a census").form, "plain");
}
