//! `VICTORY_PAIRED_FOR=all` (the build plan's part D4, the value under its `new`): the parser of
//! `all` and `-<hash>`, what a value asks for a program, the classifier ([`lower::paired_class`])
//! on synthetic programs of each class, checked against the form the lowering's first translation
//! gives each, and the forms under `all` through [`emit`] as the shader cache calls it: a program
//! the classifier names takes the paired form as a program named by its hash does, a program the
//! paired form refuses still translates by the next form, and every program `all` does not name
//! comes out byte for byte as with the switch unset. No card.

use super::lds_loop_tests::tile;
use super::paired_lower_tests::{
    NAMED, PROGRAM, after_loop_program, counted_in_threads, ds, emitted, fixtures, k, lane_read, lane_write,
    lds_between_halves, lds_pairs, program, returning_atomic, stores, thread_ids_8_by_8, v, vop1, vop2, vop3,
};
use super::*;
use lower::Paired::{All, Named, No};
use lower::PairedClass::{Counted, Elsewhere, Partial, Plain, Reaches, SeveralWaves, Skipped};
use victory_core::arch::{Arch, level_from};

/// `VICTORY_PAIRED_FOR=all`.
const ALL: Option<&[&str]> = Some(&["all"]);
/// `all` with [`PROGRAM`] left out (by its first 8 digits).
const ALL_BUT: Option<&[&str]> = Some(&["all", "-01234567"]);
/// `all` with another program left out.
const ALL_BUT_OTHER: Option<&[&str]> = Some(&["all", "-fedcba98"]);
/// A program on the wave-wide form's skip list that `play.sh` never named.
const SKIPPED: &str = "068786c4b7e04851";

/// `v_or_b32` of the thread index with a DPP8 row of it (lanes swapped in pairs): cross-lane code
/// that stays within the console wave's 32-lane halves, so a plain 32-lane program today.
fn dpp_rows() -> NativeProgram {
    let mut body = vec![
        vop1(0x01, 1, v(0)), // v_mov_b32 v1, v0
        0x3802_02E9,
        0xDE54_C101, // v_or_b32 v1, v1, v1 dpp8:[1,0,3,2,5,4,7,6]
    ];
    body.extend(stores([1, 0, 0, 0]));
    program(&body, 64, false)
}

/// `ds_wrxchg_rtn_b32`, an LDS operation the paired form does not take, and each lane's rank
/// (`v_mbcnt`, which crosses the halves): a program `all` names and the paired form refuses.
fn ranked_exchange() -> NativeProgram {
    let mut body = vec![
        vop1(0x01, 1, k(0)),    // v_mov_b32 v1, 0
        vop2(0x25, 2, k(1), 0), // v_add_nc_u32 v2, 1, v0
    ];
    body.extend(ds(0x2D, 4, 1, 2, 0, 0, 0)); // ds_wrxchg_rtn_b32 v4, v1, v2
    body.extend(vop3(0x365, 5, 193, k(0))); // v_mbcnt_lo_u32_b32 v5, -1, 0
    body.extend(vop3(0x366, 5, 193, v(5))); // v_mbcnt_hi_u32_b32 v5, -1, v5
    body.extend(stores([4, 2, 5, 0]));
    program(&body, 64, true)
}

/// What the classifier finds `native` to be as the program `program` (16 hex digits), and the
/// form the lowering's first translation of it on 32-lane host waves takes: the wave size it asks
/// for (none: the host's) and whether its two host waves exchange.
fn class_of(native: &NativeProgram, program: &str) -> (lower::PairedClass, Option<(Option<u32>, bool)>) {
    let p = crate::spill::build(native).expect("build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, native).expect("io::raise");
    let class = lower::paired_class(native, &p, &st, &io, &res, program);
    let c = Container {
        version: (1, 0),
        parts: vec![],
        digest: [0; 16],
    };
    let host = lower::TEST_HOST_WAVE.replace(Some(32));
    lower::TEST_FIRST_FORM.set(None);
    lower::take_needs();
    let _ = lower::with_program(program, || super::emit_program_plain(&c, native, &p, &st, &io, &res));
    lower::take_needs();
    let form = lower::TEST_FIRST_FORM.take();
    lower::TEST_HOST_WAVE.set(host);
    (class, form)
}

/// Whether a first form is one the classifier names: the two host waves exchange, or the program
/// keeps 64-lane waves and goes on to the forms after the first (the wave-wide form among them).
fn reaches(form: Option<(Option<u32>, bool)>) -> bool {
    matches!(form, Some((Some(64), _) | (_, true)))
}

#[test]
fn all_and_what_it_leaves_out_are_read() {
    let read = lower::parse_paired_for(Some("all"));
    assert!(read.all);
    assert!(read.names.is_empty() && read.except.is_empty() && read.junk.is_empty());
    let read = lower::parse_paired_for(Some(" ALL , -71883E40620A567A+-34992f2b, 7168dd78 ,,"));
    assert!(read.all);
    assert_eq!(read.except, ["71883e40620a567a", "34992f2b"]);
    assert_eq!(read.names, ["7168dd78"]);
    assert!(read.junk.is_empty());
    // (an exception that is no hash, a dash alone, or a word like `all` is junk: said and left out)
    let read = lower::parse_paired_for(Some("all,-1,-not-a-hash,-,alll,al,all1,--71883e40,0"));
    assert!(read.all && read.except.is_empty() && read.names.is_empty());
    assert_eq!(read.junk, ["-1", "-not-a-hash", "-", "alll", "al", "all1", "--71883e40", "0"]);
    // Hashes as before, without `all`.
    let read = lower::parse_paired_for(Some("71883e40620a567a,34992f2b65a789a5"));
    assert!(!read.all && read.except.is_empty());
    assert_eq!(read.names, ["71883e40620a567a", "34992f2b65a789a5"]);
    // Through the build plan's reader: the switch's own value first, else the two programs of before
    // under `new` (since Session X3; `all` only by name), else nothing.
    let at = |value: Option<&str>, arch| {
        let value = level_from(value.map(std::ffi::OsStr::new), arch, "VICTORY_PAIRED_FOR");
        lower::parse_paired_for(value.as_deref())
    };
    assert_eq!(at(None, Arch::Old), lower::PairedFor::default());
    let under_new = at(None, Arch::New);
    assert!(!under_new.all, "all is asked for by name");
    assert_eq!(under_new.names, lower::NAMED_BEFORE);
    let own = at(Some("all"), Arch::New);
    assert!(own.all, "its own value wins");
    assert_eq!(at(Some("all,-71883e40"), Arch::Old).except, ["71883e40"]);
}

#[test]
fn what_a_value_asks_for_a_program() {
    let of = |value: &str, program: &str| lower::parse_paired_for(Some(value)).of(program);
    let other = "fedcba9876543210";
    assert_eq!(of("all", PROGRAM), All);
    assert_eq!(of("all", other), All);
    assert_eq!(of("all", ""), No, "a translation with no program named on its thread is no one's");
    assert_eq!(of("all,-01234567", PROGRAM), No, "left out");
    assert_eq!(of("all,-01234567", other), All);
    assert_eq!(of("all,01234567", PROGRAM), Named, "named by its hash beside all");
    assert_eq!(of("01234567", PROGRAM), Named);
    assert_eq!(of("01234567", other), No);
    assert_eq!(of("01234567,-0123456789abcdef", PROGRAM), No, "an exception wins over a name");
    assert_eq!(of("-01234567", other), No, "an exception alone names nothing");
    assert_eq!(of("", PROGRAM), No);
    assert_eq!(of("on", PROGRAM), No);
    // The two programs play.sh named before: `all` names them as their hash does, unless it
    // leaves them out.
    for before in lower::NAMED_BEFORE {
        assert_eq!(of("all", before), Named, "{before}");
        assert_eq!(of("", before), No, "{before}");
        assert_eq!(of(&format!("all,-{}", &before[..8]), before), No, "{before}");
    }
}

/// Plain 32-lane programs, programs that reach the exchange or wave-wide forms, and the classes
/// left out whatever their code: what the lowering's first translation does with each agrees with
/// the class (a plain program is translated in 32-lane waves without an exchange).
#[test]
fn the_classifier_names_the_programs_that_reach_the_exchange_or_wave_wide_forms() {
    let cases = [
        // No cross-lane code; DPP rows, inside the halves; LDS ordered by group barriers.
        ("the tile without LDS", tile(false), Plain),
        ("DPP rows", dpp_rows(), Plain),
        ("a returning atomic", returning_atomic(), Plain),
        ("LDS pairs", lds_pairs(), Plain),
        // Ranks, counts, first lanes, lane reads and writes: the halves exchange.
        ("LDS between halves", lds_between_halves(64), Reaches),
        ("after a loop", after_loop_program(64), Reaches),
        ("lane 37", lane_read(37), Reaches),
        ("lane write 37", lane_write(37), Reaches),
        ("8 x 8", thread_ids_8_by_8(), Reaches),
        ("ranked exchange", ranked_exchange(), Reaches),
        // LDS a lane loop shares between the halves: 64-lane waves, then the wave-wide form.
        ("shared LDS in a lane loop", tile(true), Reaches),
    ];
    for (label, native, class) in cases {
        let (found, form) = class_of(&native, PROGRAM);
        assert_eq!(found, class, "{label}");
        assert_eq!(reaches(form), class == Reaches, "{label}: the first form {form:?}");
    }
    // Left out though they reach those forms: groups of several console waves, a program counted
    // in threads, and the programs on the wave-wide form's skip list (the two play.sh named
    // before too, which `all` names by their hash instead).
    for (label, native, program, class) in [
        ("after a loop, two waves", after_loop_program(128), PROGRAM, SeveralWaves),
        ("LDS between halves, two waves", lds_between_halves(128), PROGRAM, SeveralWaves),
        ("counted in threads", counted_in_threads(), PROGRAM, Counted),
        ("on the skip list", lds_between_halves(64), SKIPPED, Skipped),
        ("named before", lds_between_halves(64), lower::NAMED_BEFORE[0], Skipped),
        ("named before", lds_between_halves(64), lower::NAMED_BEFORE[1], Skipped),
    ] {
        let (found, form) = class_of(&native, program);
        assert_eq!(found, class, "{label}");
        assert!(reaches(form), "{label}: the first form {form:?}");
    }
    // A group that does not fill its console wave (the paired form refuses it), and a program of
    // 32-lane console waves.
    assert_eq!(class_of(&after_loop_program(32), PROGRAM).0, Partial);
    let mut wave32 = lds_between_halves(64);
    wave32.wave64 = false;
    assert_eq!(class_of(&wave32, PROGRAM).0, Elsewhere);
}

/// Every fixture of the paired form's tests the classifier calls plain or named: the lowering's
/// first translation agrees (it asks the lowering's own question, [`lower::paired_class`]).
#[test]
fn the_classifier_agrees_with_the_lowering_on_every_fixture() {
    let mut named = 0;
    for (label, native) in fixtures() {
        let (class, form) = class_of(&native, PROGRAM);
        if matches!(class, Plain | Reaches) {
            assert_eq!(reaches(form), class == Reaches, "{label}: {class:?}, the first form {form:?}");
            named += usize::from(class == Reaches);
        }
    }
    assert!(named >= 8, "{named} fixtures named");
}

/// Under `all`, a program the classifier names takes the paired form as a program named by its
/// hash does; one it does not name is not asked, and comes out as with the switch unset (a hash
/// still names it); one `-<hash>` leaves out too.
#[test]
fn all_asks_the_paired_form_for_the_programs_the_classifier_names() {
    for (label, native) in [
        ("after a loop", after_loop_program(64)),
        ("LDS between halves", lds_between_halves(64)),
        ("lane 37", lane_read(37)),
        ("8 x 8", thread_ids_8_by_8()),
        ("shared LDS in a lane loop", tile(true)),
    ] {
        let (by_all, did) = emitted(&native, ALL);
        assert!(matches!(did, Some(Ok((Some(32), _)))), "{label}: {did:?}");
        let (by_hash, did_by_hash) = emitted(&native, NAMED);
        assert_eq!(did, did_by_hash, "{label}");
        assert_eq!(by_all, by_hash, "{label}");
        let (_, did) = emitted(&native, ALL_BUT_OTHER);
        assert_eq!(did, did_by_hash, "{label}: another program left out");
        let (left_out, did) = emitted(&native, ALL_BUT);
        assert_eq!(did, None, "{label}: left out");
        assert_eq!(left_out, emitted(&native, None).0, "{label}");
    }
    for (label, native) in [
        ("the tile without LDS", tile(false)),
        ("DPP rows", dpp_rows()),
        ("a returning atomic", returning_atomic()),
        ("after a loop, two waves", after_loop_program(128)),
        ("counted in threads", counted_in_threads()),
    ] {
        let (by_all, did) = emitted(&native, ALL);
        assert_eq!(did, None, "{label}: not asked");
        assert_eq!(by_all, emitted(&native, None).0, "{label}");
        assert!(emitted(&native, NAMED).1.is_some(), "{label}: a hash still asks");
    }
}

/// A program `all` names that the paired form refuses (an LDS operation it does not take) goes
/// through today's chain: the same translation as with the switch unset, and a translation.
#[test]
fn a_program_the_form_refuses_still_translates_by_the_next_form() {
    let native = ranked_exchange();
    let (by_all, did) = emitted(&native, ALL);
    assert_eq!(did, Some(Err("an LDS operation the paired form does not take")));
    let (plain, did) = emitted(&native, None);
    assert_eq!(did, None);
    assert_eq!(by_all, plain);
    by_all.expect("the next form translates it");
}

/// Every fixture under `all`: asked exactly when the classifier names it, and byte for byte as
/// with the switch unset when it is not, on hosts of 32-lane and of 64-lane waves.
#[test]
fn under_all_a_program_not_named_is_translated_as_before() {
    for (label, native) in fixtures() {
        let (class, _) = class_of(&native, PROGRAM);
        let (by_all, did) = emitted(&native, ALL);
        assert_eq!(did.is_some(), class == Reaches, "{label}: {class:?}, {did:?}");
        if did.is_none() {
            assert_eq!(by_all, emitted(&native, None).0, "{label}");
        }
        let (wide_all, did) = super::paired_lower_tests::emitted_on(&native, ALL, 64);
        assert_eq!(did, None, "{label}: no paired form on a host of 64-lane waves");
        assert_eq!(wide_all, super::paired_lower_tests::emitted_on(&native, None, 64).0, "{label}");
    }
}

/// Under `VICTORY_ARCH=new` the paired form goes to the programs `play.sh` named before the plan, the
/// same as without it (victory-core's `VALUED`); `all` is asked for by name only.
#[test]
fn under_the_arch_the_paired_list_is_the_one_of_before() {
    let under_new = victory_core::arch::VALUED.iter().find(|(name, _)| *name == "VICTORY_PAIRED_FOR").map(|(_, v)| *v);
    assert_eq!(under_new, Some(lower::NAMED_BEFORE.join(",").as_str()));
    assert_ne!(under_new, Some("all"));
}
