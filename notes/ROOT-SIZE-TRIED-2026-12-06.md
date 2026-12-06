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

Outcome: _to be filled in after the run: sized share, MB spared, any broken
geometry, then 3+3 A/B if clean. If geometry breaks or the A/B is null, mark this
attempt DROPPED here and do not retry it._
