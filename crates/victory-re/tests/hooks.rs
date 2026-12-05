//! Every allocation hook of `victory-gpu` keys by [`victory_re::hook_key`], none by a fixed skip of its own: two
//! hooks reached by the same call of the title must give the same key (the recorder's table and the placer's
//! lookups), and how many of our frames lie above that call depends on inlining. A fixed skip of 2 once kept the
//! placer's keys from ever meeting the table's (#137).

/// The hooks that key allocations, by their source.
const HOOKS: [(&str, &str); 2] = [
    ("re_mem.rs", include_str!("../../victory-gpu/src/re_mem.rs")),
    ("re_place.rs", include_str!("../../victory-gpu/src/re_place.rs")),
];

#[test]
fn every_allocation_hook_keys_by_hook_key_and_skips_nothing_of_its_own() {
    for (name, source) in HOOKS {
        assert!(source.contains("victory_re::hook_key("), "{name} does not key by victory_re::hook_key");
        assert!(!source.contains("context_key("), "{name} keys by context_key with a skip of its own");
        assert!(!source.contains("const SKIP"), "{name} has a fixed skip of its own");
    }
}
