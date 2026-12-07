# Root view sizes (`VICTORY_ROOT_SIZE`): what was tried (2026-12-06)

Ledger, so no attempt is repeated. Branch `exp/root-size`, code
`crates/victory-gpu/src/rootsize.rs`, `crates/victory-loader/src/root_size_hook.rs`.
Idea from larp (gamingwithhomie/larp, `crates/larp-gpu/src/rootsize.rs`): the engine's
root SRV setters store each view's size; refresh only that many bytes instead of all
that is left of the buffer (notes: 236 MiB asked to move 7.2 MiB; our runs ask
~3.3–3.5 GB a frame and copy ~24 MB).

Hook sites are in a local file outside the repository (owner's choice), hashed
before the detour is placed.

## Attempt 1: carried per thread (larp's rule) — DROPPED, do not retry

Setter call keeps (address, size) for its thread; the next bind of that address on
that thread takes it.

- Runs rootsize-1, -2, -3 (RTX 5060 Ti, GE-Proton11-15, intro + outdoors): both
  setters detoured; 15–34k graphics setter calls a second; **0 binds sized**,
  every stored size stored over before a bind.
- Why: the engine's setter runs on one thread, our root view binds come later from
  other threads (list threads). Samples: setter on one thread, binds of the very
  address it stored on two others. Thread-local pairing cannot work in this layer.
- Read correctly: the stored address is the one bound (setter adds 0x4_0000_0000
  to what it is given); sizes seen 0x7e520–0xff200 (0.5–1 MB). 0 compute setter
  calls in the samples.
- Frame figures were the normal build's (12.9 / 13.6 fps, 77 / 73 ms); no change
  expected or seen. Intro cut in half in run 1 (owner), whole in run 2: not this
  change (it did nothing); intro skipping varies run to run.

## Attempt 2: looked up by address, graphics only — IN TEST

Each graphics setter call records address → largest size seen; any graphics root
view bind at that address takes it, on any thread, not used up. Compute binds
unsized. Log once a second: setter calls, binds sized/unsized, addresses stored
again larger/smaller, refreshed/spared MB.

Risk (why larp dropped a map): a bind the setters never made, or a buffer reused at
the address with a bigger view, gets refreshed short → stale geometry (meshes
without bodies, exploded triangles).

Outcome so far (runs rootsize-4, -5; not a protocol A/B):

- Sizes used: run 4 (intro) ~79 % of graphics root view binds sized, 50–53k a
  second; run 5 (intro to outdoors) ~13 % in some intro windows, ~40 % over the
  last 3 minutes. 0 compute setter calls seen. 4–5.3k addresses known.
- Addresses stored again with a larger size: 0 in run 4, 81 over all of run 5 (the
  reuse risk is real but rare).
- Picture: owner saw no broken meshes or textures in either run. Opening cutscenes
  still skipped in run 5, as in runs without it (not related).
- Report figures (median of last 60 frame lines; different scenes, so not
  comparable to runs 1–2): run 4 15.6 fps / 64.3 ms, preparing 54.7, refresh asked
  3505 MB, copied 20.7 MB; run 5 14.1 fps / 70.6 ms, preparing 55.2, refresh asked
  2539 MB, copied 28.3 MB. Runs 1–2 (sizes doing nothing): 12.9–13.6 fps, preparing
  59.9–61.4 ms, asked 3341–3529 MB.
- Owner: "not an improvement" by feel.
- Why the cut barely moves "refresh asked": refreshes of one buffer within a
  submission are joined into one range, lowest start to furthest end
  (`crates/victory-gpu/src/host.rs`, the pending refreshes by shadow), so one
  unsized bind or two sized views far apart in a buffer bring the joined range back
  near its old size. ~60 % of binds also stay unsized.

Status: **clean but no felt gain; 3+3 A/B not run.** Do not retry the per-thread
rule. The address lookup is safe enough to keep behind the switch; it only pays
if the join above is changed to keep separate ranges.

## Attempt 3: refreshes of one copy kept apart (`VICTORY_REFRESH_APART`) — DROPPED, do not retry

Commit 3cc4b52b (off by default). Up to 16 ranges per copy more than 64 KiB from
the joined range kept separate, so root view sizes would not be joined back.

- Run rootsize-6 (with `VICTORY_ROOT_SIZE`): first gameplay frame at 7.9 fps, then
  no frame for 15 minutes; one title thread at 100 % CPU, our submit/queue threads
  idle; no error, panic or device removal. Killed. Runs 4–5 (same exe and settings
  without this switch) did not freeze.
- Suspected (not proven, no debugger could attach): a range kept apart is not
  refreshed before the card reads it on some path (e.g. dropped when the batch is
  emptied), the title waits on a result that never comes.
- Not worth fixing: at best part of ~25 ms of copying, while the cost outdoors is the
  checking (guards, faults), not the copying (~20–28 MB a frame).

## Conclusion

Root view sizes do not pay off in this layer. Keep `VICTORY_ROOT_SIZE` off; do not
retry attempts 1 or 3. Next target: guard/fault cost on the title's streaming area.

## Build caveat (found afterwards)

Runs rootsize-1..6 used an exe built with plain `cargo xwin build --profile diag`,
without the `diagnostics` and `mimalloc` features `scripts/linux/build-xwin.sh --diag`
adds. They compare with each other, not with earlier baselines. The verdicts above
do not rest on that (0 binds matched; the freeze). Build test exes with
`build-xwin.sh --diag` only.
