//! `VICTORY_ROOT_CALLERS=1` (diagnostics builds; off without it): which of the title's functions bind root views, by
//! the offsets of their call chain in the title's image.
//!
//! The title binds a root view with an address and no size (`list.rs`, `compute_view` and `graphics_view`), so the
//! layer refreshes, asks about and guards a fixed window from that address: a 4 MiB cell and 2 MiB past it
//! (`shadow.rs`, `unsized_window`). Session T measured about 95 % of those windows never read
//! (`VICTORY_ROOT_REACH=1`). The title's own function that makes such a call knows the size it means. This names
//! those functions, so that the ones that bind most can be decompiled (the harness names them; the owner decompiles)
//! and one of them hooked under the rule the flush hook follows: offset, length and BLAKE3, never bytes of the title.
//!
//! One call in [`EVERY`] is sampled: the title's frames of its call chain ([`victory_re::hook_key`], the chain the
//! allocation hooks key on), counted by chain, root slot and kind. A line every [`LINE_PRESENTS`] presents names the
//! busiest chains. Nothing else changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// One call of the title's in this many is sampled.
pub const EVERY: u64 = 64;
/// Presents between lines.
const LINE_PRESENTS: u64 = 300;
/// Chains a line names.
const LINE_CHAINS: usize = 12;

/// `VICTORY_ROOT_CALLERS=1` asks for it.
pub(crate) fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_ROOT_CALLERS").is_some_and(|v| v == "1"))
}

/// What a sampled call was: compute or graphics, the root slot, and the title's frames from the innermost (`depth` of
/// them valid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Site {
    pub compute: bool,
    pub slot: u32,
    pub chain: [u32; 6],
    pub depth: u8,
}

#[derive(Default)]
pub struct Tally {
    calls: u64,
    sites: HashMap<Site, u64>,
}

impl Tally {
    /// A call of the title's; whether it is the one in [`EVERY`] to sample.
    pub fn call(&mut self) -> bool {
        self.calls += 1;
        (self.calls - 1).is_multiple_of(EVERY)
    }

    pub fn sampled(&mut self, site: Site) {
        *self.sites.entry(site).or_default() += 1;
    }

    /// The line: calls since the start, then the busiest chains, each with its sampled count and the calls it stands
    /// for.
    pub fn line(&self) -> String {
        let mut sites: Vec<(&Site, &u64)> = self.sites.iter().collect();
        sites.sort_by(|a, b| b.1.cmp(a.1).then(a.0.chain.cmp(&b.0.chain)).then(a.0.slot.cmp(&b.0.slot)));
        let mut line = format!(
            "root view callers (VICTORY_ROOT_CALLERS=1, one call in {EVERY} sampled): {} calls since the start, {} \
             chains; the busiest (kind slot: sampled, about calls; the title's frames from the innermost):",
            self.calls,
            sites.len()
        );
        if sites.is_empty() {
            line.push_str(" none");
        }
        for &(site, &n) in sites.iter().take(LINE_CHAINS) {
            let frames: Vec<String> = site.chain[..usize::from(site.depth).min(6)].iter().map(|o| format!("+{o:#x}")).collect();
            line.push_str(&format!(
                " {} {}: {n}, about {}: {};",
                if site.compute { "compute" } else { "graphics" },
                site.slot,
                n * EVERY,
                if frames.is_empty() { "(no title frame)".to_owned() } else { frames.join(" < ") }
            ));
        }
        line.trim_end_matches(';').to_owned()
    }
}

static TALLY: Mutex<Option<Tally>> = Mutex::new(None);
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// The title bound a root view (`list.rs`): sampled, its call chain taken and counted. One load without the switch.
#[inline]
pub(crate) fn bound(compute: bool, slot: u32) {
    if !asked() {
        return;
    }
    let sample = TALLY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Tally::default).call();
    if !sample {
        return;
    }
    // (The chain the allocation hooks key on: the title's frames only, whatever of ours lies above. The entry names
    // the kind of the key, which is not used here.)
    let (_, chain, depth) = victory_re::hook_key(victory_re::Entry::Reader);
    let site = Site { compute, slot, chain, depth };
    TALLY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Tally::default).sampled(site);
}

/// The title presented: a line every [`LINE_PRESENTS`] presents.
pub(crate) fn presented() {
    if !asked() || !(PRESENTS.fetch_add(1, Relaxed) + 1).is_multiple_of(LINE_PRESENTS) {
        return;
    }
    if let Some(line) = TALLY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Tally::line) {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(compute: bool, slot: u32, first: u32, depth: u8) -> Site {
        Site { compute, slot, chain: [first, first + 0x10, 0, 0, 0, 0], depth }
    }

    #[test]
    fn one_call_in_every_is_sampled_starting_with_the_first() {
        let mut t = Tally::default();
        let mut picked = Vec::new();
        for _ in 0..EVERY * 3 {
            if t.call() {
                picked.push(t.calls);
            }
        }
        assert_eq!(picked, vec![1, EVERY + 1, 2 * EVERY + 1]);
    }

    #[test]
    fn the_line_names_the_busiest_chains_first_with_their_frames() {
        let mut t = Tally::default();
        for _ in 0..3 * EVERY {
            t.call();
        }
        t.sampled(site(false, 2, 0x4a00, 2));
        t.sampled(site(false, 2, 0x4a00, 2));
        t.sampled(site(true, 0, 0x5b00, 1));
        let line = t.line();
        assert!(line.starts_with(&format!(
            "root view callers (VICTORY_ROOT_CALLERS=1, one call in {EVERY} sampled): {} calls since the start, 2 chains;",
            3 * EVERY
        )));
        let graphics = line.find(&format!(" graphics 2: 2, about {}: +0x4a00 < +0x4a10", 2 * EVERY)).expect("the busiest first");
        let compute = line.find(&format!(" compute 0: 1, about {EVERY}: +0x5b00")).expect("then the other");
        assert!(graphics < compute);
        assert!(!line.contains("+0x5b10"), "only the frames the depth says");
        assert!(!line.ends_with(';'));
    }

    #[test]
    fn an_empty_tally_says_none_and_a_chain_with_no_title_frame_says_so() {
        assert!(Tally::default().line().ends_with(" none"));
        let mut t = Tally::default();
        t.sampled(site(false, 1, 0, 0));
        assert!(t.line().contains("graphics 1: 1, about 64: (no title frame)"));
    }
}
