# Agent handoff 2026-12-06: root view sizes (branch exp/root-size)

Linux/Proton, RTX 5060 Ti 16 GB, i5-10400, NVIDIA 595.104.02, GE-Proton11-15,
game build b99f876b74d4a77f. Read this before touching the branch.

## Where things stand

- **Bottleneck (measured, intro cutscene and outdoors):** CPU preparing a frame,
  30–70 ms of a ~78 ms frame, mostly memory bookkeeping: guarding/watching title
  memory, Wine `VirtualProtect`/faults/queries. Shader compiling is *not* it
  (0 pipelines being made while fps stays 11–14).
- **Same-PC comparison with larp** (gamingwithhomie/larp, a VIctory fork):
  larp prepared a frame in 3–9 ms and copied 0.2 MB per frame where we copy
  7–36 MB. larp itself does not run reliably here (5/5 launches crashed or hung;
  30–43 min pipeline compiles each launch; reported as larp issue #880), so the
  plan is to keep our build and port larp's ideas one at a time, each behind an
  off-by-default switch, checked first, then A/B by the 3+3 rule.
- **What was ruled out (runs on 2026-12-06):**
  - Title writeback hook (`VICTORY_FLUSH_HOOK=1` + `VICTORY_FLUSH_CHECK=1`):
    all writebacks land in the 174 MiB constants heap (area `58adc…`), covering
    ~60–70 % of its changes; the biggest changer (area `8552de…`, the title's
    8–16 GiB streaming reservation, = `645aab…` in TRACKING-COSTS.md) is 0 %
    covered. Writeback hook alone is not enough.
  - Event census (`VICTORY_EVENT_CHECK=all`): in `8552de…` 83 % of found
    changes are title CPU stores caught by guards, 5 % our DirectStorage/file/
    remap, ~0 % copy-backs. So larp's texture events do not help that area.
- **Why larp's cost is lower (code reading):** (1) `pieces.rs`: streamed
  buffers get a card-side copy at creation, so the reservation is not guarded
  for them (largest, weeks of work, replaces title functions); (2)
  `rootsize.rs`: the engine's root view setters give each root SRV's exact
  size, so only those bytes are refreshed (our layer refreshes all that is left
  of the buffer: notes record 236 MiB asked to move 7.2 MiB); (3) 20 ms
  `GUARD_HOT` under Wine (small).

## This branch: exp/root-size (port of larp's idea 2)

Off by default. `VICTORY_ROOT_SIZE=<sites file>` turns it on.

- `crates/victory-loader/src/detour.rs` — detour (jump at entry, relay, copy of
  displaced instructions), cut down from larp's `larp-loader/src/detour.rs`.
- `crates/victory-loader/src/root_size_hook.rs` — reads the sites file, checks
  each setter's displaced bytes against a BLAKE3 hash, places the detours.
  The file is **local, not in the repo** (owner's choice: addresses outside the
  repo first, byte-pattern search second, addresses in code last). Format in
  the module comment. Values come from larp's table (`crates/larp-game/src/
  hooks.rs`, `Pieces`), checked against our exe; hashes from
  `victory re title-hash <exe> --offset <o> --len <n>`.
- `crates/victory-gpu/src/rootsize.rs` — handlers run the setter as it was,
  then read the address and size it stored in the context; the next root view
  bind of that kind on that thread at that address takes the size (larp's
  "carried, not looked up" rule). `cut()` limits the refresh.
- `crates/victory-gpu/src/draw.rs` — `Root::View(address, size)`; `root_view`
  and `root_srv_table` refresh `min(left, size)` for SRVs. The view itself is
  unchanged (still runs to the copy's end). The bytes past the size are no
  longer refreshed: **if a shader reads past the engine's size, geometry goes
  stale** (larp's note: a 1 MiB cut once gave "meshes without bodies, exploded
  triangles"; engine sizes seen reach 0.58 MB).
- Log line once a second: `root sizes (VICTORY_ROOT_SIZE), this window: N
  setter calls, binds sized S unsized U, ... refreshed X MB, spared Y MB`.
- Tests: `root_size_hook::tests::parses_lines_and_refuses_bad_ones`,
  `rootsize::tests::a_stored_size_goes_to_the_next_bind_of_that_address_only`
  (pass under Wine). The detour itself has no unit test; the in-game log line
  `root size: setter detoured` and the counts are its check.

**Update:** larp's per-thread pairing never matched here (setter and binds on
different threads); replaced by an address lookup. Every attempt and its result is
in `notes/ROOT-SIZE-TRIED-2026-12-06.md` — read it before changing the rule.

### Next steps

1. One run with `VICTORY_ROOT_SIZE` set: confirm both setters detoured, how
   many binds get sizes, MB spared; watch the intro and outdoors for stale or
   exploded geometry.
2. If clean: A/B (`VICTORY_AB` can't flip a load-time hook; do 3+3 separate
   runs with and without the variable, same route).
3. Then consider larp's exact copy without guard asks (`Step::Exact`), and
   later `pieces.rs`.

## Other branches (all on both forks, none on main)

- `exp/pipeline-waits` (`0e07bf8e`): compute wait room fix, promote, dropped-once
  waits. One intro run, no visible change; not A/B measured.
- `exp/inplace-views-972b`: in-place views + Wine VirtualQuery vprot patch notes,
  STORE_BESIDE/COPY_BESIDE and REFUSED_KEEP A/B notes.

## House rules (from CLAUDE.md)

No commit/push to main without the owner; no decompiled code; 3+3 runs before
calling a win; confirm before multi-file changes; warn before closing the game;
tell the owner what to do in-game; console output to a file; no personal paths
in repo notes.
