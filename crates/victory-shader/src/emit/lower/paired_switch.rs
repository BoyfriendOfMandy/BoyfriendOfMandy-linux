//! Which console wave64 compute programs the paired form ([`super::with_paired_lanes`],
//! `emit::paired`) is tried for on 32-lane host waves: `VICTORY_PAIRED_FOR` ([`paired_named`]),
//! and what the shader cache keys apart for it ([`paired_for`]).
//!
//! - Hash prefixes (`71883e40620a567a,34992f2b65a789a5`, as `play.sh` gives) name programs: each
//!   is tried in the paired form before every other form, the wave-wide last resort included.
//! - `all` (the value the build plan's `new` gives, part D4) names the programs that reach the
//!   exchange form or the wave-wide form today, as a pass over each program finds
//!   ([`paired_class`]), and the two `play.sh` named before ([`NAMED_BEFORE`]). The paired form
//!   takes every per-lane branch by the whole wave, so where a cheaper form already works it would
//!   only add work.
//! - `-<hash prefix>` leaves a program out, of `all` and of the names.
//!
//! Unset or empty: nothing, and every translation is as before.

use super::*;

/// The programs `play.sh` named before the build plan (`VICTORY_PAIRED_FOR=71883e40620a567a,
/// 34992f2b65a789a5`): the two reflection programs the wave-wide form breaks, which the paired form
/// gives +6.5 % fps with the picture right (M, `play.sh`). Both are on that form's skip list
/// ([`super::WIDE_SKIP_DEFAULT`]), which `all` leaves out: `all` names them as a hash does, so
/// that `play.sh` leaving its default out under `new` (where the value is `all`) takes neither of
/// them out of the paired form.
pub(in super::super) const NAMED_BEFORE: [&str; 2] = ["71883e40620a567a", "34992f2b65a789a5"];

/// `VICTORY_PAIRED_FOR`'s value, read ([`parse_paired_for`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in super::super) struct PairedFor {
    /// `all`: the programs [`paired_class`] finds, and [`NAMED_BEFORE`].
    pub all: bool,
    /// Hash prefixes, lower case: those programs, whatever [`paired_class`] says.
    pub names: Vec<String>,
    /// `-<hash prefix>`, lower case and without the `-`: those programs left out.
    pub except: Vec<String>,
    /// What the value holds that is none of these: left out, with a log line.
    pub junk: Vec<String>,
}

/// What `VICTORY_PAIRED_FOR` asks for one program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paired {
    /// Nothing (not named, or left out by `-<hash>`): translated as before, under the shader
    /// cache's key of before.
    No,
    /// Named by its hash (under `all`, also each of [`NAMED_BEFORE`]): the paired form first.
    Named,
    /// Named by `all`: the paired form first where [`paired_class`] finds
    /// [`PairedClass::Reaches`].
    All,
}

impl PairedFor {
    /// What the value asks for `program` (16 hex digits; empty when no program is named on the
    /// thread, which nothing names).
    pub(in super::super) fn of(&self, program: &str) -> Paired {
        if names_program(&self.except, program) || program.is_empty() {
            Paired::No
        } else if names_program(&self.names, program) || self.all && names_program(&NAMED_BEFORE, program) {
            Paired::Named
        } else if self.all {
            Paired::All
        } else {
            Paired::No
        }
    }
}

/// `VICTORY_PAIRED_FOR`'s value: `all`, hash prefixes (8 to 16 hex digits, the start of the 16
/// run logs give a shader by, `hash=`), and `-` before one to leave it out; separated by commas
/// or `+`. Anything else is junk, left out with a warning (a stray `1` would otherwise name a
/// sixteenth of the title's programs). Pure, for testing.
pub(in super::super) fn parse_paired_for(value: Option<&str>) -> PairedFor {
    let hash = |h: &str| (8..=16).contains(&h.len()) && h.bytes().all(|c| c.is_ascii_hexdigit());
    let mut read = PairedFor::default();
    for h in value.unwrap_or("").split([',', '+']).map(str::trim).filter(|h| !h.is_empty()) {
        if h.eq_ignore_ascii_case("all") {
            read.all = true;
        } else if let Some(left) = h.strip_prefix('-').filter(|left| hash(left)) {
            read.except.push(left.to_ascii_lowercase());
        } else if hash(h) {
            read.names.push(h.to_ascii_lowercase());
        } else {
            read.junk.push(h.to_owned());
        }
    }
    read
}

/// `VICTORY_PAIRED_FOR`, read once and said once.
fn paired_list() -> &'static PairedFor {
    static LIST: std::sync::OnceLock<PairedFor> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        // (`victory_core::arch::level`: its own value, else `all` under the build plan's `new`.)
        let read = parse_paired_for(victory_core::arch::level("VICTORY_PAIRED_FOR").as_deref());
        for name in &read.junk {
            eprintln!(
                "VICTORY_PAIRED_FOR: {name:?} is no shader hash (8 to 16 hex digits), `all`, or `-` \
                 and a hash: left out"
            );
        }
        if read.all {
            eprintln!(
                "VICTORY_PAIRED_FOR=all: the paired form first for each program that reaches the exchange or \
                 wave-wide forms, and for the {} play.sh named before; {} named, {} left out by name",
                NAMED_BEFORE.len(),
                read.names.len(),
                read.except.len()
            );
        } else if !read.except.is_empty() {
            eprintln!("VICTORY_PAIRED_FOR: a -<hash> leaves a program out of `all`, which the value does not hold");
        }
        read
    })
}

/// What `VICTORY_PAIRED_FOR` asks for the program being translated ([`with_program`]), for
/// `emit`: a console wave64 compute program on a host of 32-lane waves it names is tried in the
/// paired form before any other form; under `all`, one the classifier names ([`paired_class`]).
/// Unset or empty: none, and every translation is as before. (Tests: their own value,
/// [`TEST_PAIRED_FOR`], and none without one, whatever the environment holds.)
pub(in super::super) fn paired_named() -> Paired {
    #[cfg(test)]
    let read = &TEST_PAIRED_FOR.get().map(|list| parse_paired_for(Some(&list.join(",")))).unwrap_or_default();
    #[cfg(not(test))]
    let read = paired_list();
    super::PROGRAM.with(|p| read.of(&p.borrow()))
}

/// What `VICTORY_PAIRED_FOR` asks for the program `program` gives the name of (the 16 hex
/// digits run logs give a shader by, asked for only while the switch names any): the shader
/// cache keys the translations of a program it names apart, by hash and by `all` each their own
/// way, and only of such a program, so that a change to a list of hashes translates again the
/// programs it names or named, not every program. (ProjectLeonida/mandy 804280d80, `forms_for`
/// and `key_for` in its shader cache.)
pub fn paired_for(program: impl FnOnce() -> String) -> Paired {
    let read = paired_list();
    if read.all || !read.names.is_empty() { read.of(&program()) } else { Paired::No }
}

/// Whether one of `list` (hash prefixes) is the start of `program` (a container's 16 hex
/// digits; empty when no program is named on this thread).
pub(in super::super) fn names_program<S: AsRef<str>>(list: &[S], program: &str) -> bool {
    !program.is_empty() && list.iter().any(|h| program.starts_with(h.as_ref()))
}

#[cfg(test)]
thread_local! {
    /// A test's `VICTORY_PAIRED_FOR` ([`paired_named`]), for its thread only: its entries as the
    /// value's, joined by commas.
    pub(in super::super) static TEST_PAIRED_FOR: std::cell::Cell<Option<&'static [&'static str]>> =
        const { std::cell::Cell::new(None) };
}

/// What `all` finds a program to be ([`paired_class`]): the first that holds, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum PairedClass {
    /// Not a console wave64 compute program: no paired form.
    Elsewhere,
    /// On the wave-wide form's skip list ([`super::WIDE_SKIP_DEFAULT`]): the reflection programs
    /// whose glossy surfaces that form broke, left out by caution.
    Skipped,
    /// A group of several console waves: the paired form fences their LDS accesses
    /// (`lower/paired.rs`), and group barriers inside branches lost the card in earlier runs
    /// (`emit`).
    SeveralWaves,
    /// A group that does not fill its one console wave: the paired form refuses it.
    Partial,
    /// Dispatched by a count of threads ([`super::counted_in_threads`]): left out by caution only
    /// (A).
    Counted,
    /// A plain 32-lane program today: its cross-lane code stays within the console wave's 32-lane
    /// halves, or it has none, and group barriers order its LDS accesses between the two host
    /// waves, if it has any.
    Plain,
    /// Its cross-lane code crosses the halves, so its two host waves exchange through LDS (the
    /// exchange form), or its LDS accesses cannot be ordered so and it keeps 64-lane waves for the
    /// forms after the first, the wave-wide form among them: named.
    Reaches,
}

/// What `all` finds `native` to be (its IR `p`, structured as `st`, with its inputs `io` and
/// resources `res`), `program` its 16 hex digits: the form [`Lower::new`] gives its first
/// translation on 32-lane host waves, found without translating ([`super::crosses_halves`], then
/// where its LDS accesses are, [`super::lds_analyze`]). Only a [`PairedClass::Reaches`] is named.
pub(in super::super) fn paired_class(
    native: &NativeProgram,
    p: &Program,
    st: &Structured,
    io: &Io,
    res: &Resources,
    program: &str,
) -> PairedClass {
    let StageIo::Cs(cs) = native.io else {
        return PairedClass::Elsewhere;
    };
    let threads = cs.threads.iter().product::<u32>();
    if native.stage != HwStage::Cs || !native.wave64 {
        PairedClass::Elsewhere
    } else if names_program(&WIDE_SKIP_DEFAULT, program) {
        PairedClass::Skipped
    } else if threads > 64 {
        PairedClass::SeveralWaves
    } else if threads != 64 {
        PairedClass::Partial
    } else if counted_in_threads(native) {
        PairedClass::Counted
    } else if crosses_halves(p, st) {
        PairedClass::Reaches
    } else if cs.lds_bytes() / 4 == 0 {
        PairedClass::Plain
    } else {
        // LDS shared within the console wave: a group barrier before each access where every
        // lane gets there, or the host waves meeting around the branches where not every lane
        // does; else 64-lane waves.
        let Some(all) = all_lane_blocks(st) else {
            return PairedClass::Reaches;
        };
        let ordered = p
            .blocks
            .iter()
            .enumerate()
            .all(|(b, block)| all.get(b).copied().unwrap_or(false) || !block.insts.iter().any(accesses_lds));
        if ordered || lds_analyze(p, st, io, res, cs, &all, &HashSet::new()).is_ok() {
            PairedClass::Plain
        } else {
            PairedClass::Reaches
        }
    }
}
