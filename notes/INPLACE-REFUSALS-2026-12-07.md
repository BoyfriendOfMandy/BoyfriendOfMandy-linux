# In-place refusals by reason, and VICTORY_INPLACE=2 (2026-12-07)

i5-10400 / RTX 5060 Ti 16 GB, driver 595.104.02, stock GE-Proton11-15, diagnostics build
(this branch + the reason counter in `crates/victory-gpu/src/inplace.rs`). One run, logging only:
`VICTORY_INPLACE=2 VICTORY_INPLACE_VIEWS=1 VICTORY_WINDOWS_BAR_MB=6144`, `VICTORY_LATE_WAIT` unset.
Route: load, stand 30 s, walk to the guard, close.

## Result

- Visuals clean (tester), no crash, no new warning kinds.
- Last 180 s: 13.07 fps, median 71.5 ms, p99 147 ms (stock 3+3 this morning: 13.54 fps).
- In place: 75 windows 476 MB, **0 title buffers**.
- Windows turned down 1,561, by reason:
  - holes (views hold part of the window only): 1,027 (66%)
  - no view and not private memory committed whole: 522 (33%)
  - views from more than one place: 12
  - one run of a section not known committed: 0

## Why INPLACE=2 placed no title buffer

`shadow.rs` offers a title buffer to `inplace::place_for` only when it is not `big`
(`cards() && size >= card_limits().0`). play.sh defaults `VICTORY_CARD_BUFFERS_MIN_KB=64`, which makes every
title buffer big, so `=2` ran the same as `=1`. Testing title buffers in place would also change what goes
to card memory: not a one-switch test.

## What it would take

Two thirds of the refusals cross a hole in the title's views (the streaming reservation, mapped in parts).
Placing them needs windows split at view edges, each part placed in its section's heap.
