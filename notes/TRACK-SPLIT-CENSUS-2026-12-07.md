# Track-split census (A.1), 2026-12-07

Question: do the blocks that guard-fault frame after frame lie in pages the
host's kernel could track (`VICTORY_WRITE_TRACK=scan`), so that splitting a
guarded range at its soft views' edges (`notes/TRACKING-COSTS.md` §6, first
"Not done" item) would move them from guards to the kernel?

Build: diag (diagnostics, mimalloc) 1b75d040, branch exp/track-split-census;
stock GE-Proton11-15; `VICTORY_INPLACE=1 VICTORY_INPLACE_VIEWS=1
VICTORY_WINDOWS_BAR_MB=6144` (run-re.sh sets `VICTORY_WINE_MAP=1`,
`VICTORY_WRITE_TRACK=scan`, `VICTORY_SOFT_VIEWS=copies`). Log
play-20261207-061316. Line: "guard faults by where they lie" (host.rs).

| Part | Frames | Faults/frame, kernel-trackable | of them by blocks faulting in ≥3 of 4 frames | Other-view re-protections/frame | Faults + re-protections anywhere else |
|---|---|---|---|---|---|
| Route to the guard | 11,685 | 58.9 | 36.4 | 78.3 | 0 |
| Waiting scene after it (from 12:27Z) | 1,998 | 290.7 | 204.0 | 394.2 | 0 |

100% of guard faults and other-view re-protections lie in blocks that our
books say are whole real views in a kernel-tracked view space. None in views
in the books alone, none in partly trackable view space, none outside.

Caveat: "trackable" is `spaces().only_views()` with a tracker present (the test
`wine_map::written` makes before asking the kernel), not a live kernel answer
for those pages. The range split's first test must check that.

Next (not started): the split itself, behind its own switch, off by default.
Before writing it: BoyfriendOfMandy main (8d0195bc) has VICTORY_ARCH=new (event-fed
memory, heap feed, plan skip); test that first, since it may replace this path.

## Follow-up the same morning

- Whiteout in the census run (tester running outdoors, 12:30:25Z): log
  `no free dynamic descriptor slots: a table is not made n=182`, then
  `a draw whose descriptor table found no free slots is dropped`.
- `VICTORY_DYNAMIC_SLOTS=393216` run (same exe, log play-20261207-065907): the
  host view heap is capped at 1,000,000 on this driver, so the title's share
  fell 737,855 → 606,783 slots. Not answered: the tester closed it before
  reaching the outdoor part (about 3 fps while walking). 0 slot warnings
  while standing/walking indoors.
- Standing still: 11–12 fps, 20–25 MB copied a frame; walking: 2–3 fps,
  50–78 MB a frame, preparing 97–193 ms. The same as the stock runs.
- `VICTORY_ARCH=new` (BoyfriendOfMandy main 8d0195bc), two runs: draws dropped without a host
  pipeline 188–2,964 a frame, 2.5–15 fps, closed early; reported in
  BoyfriendOfMandy/BoyfriendOfMandy-linux PR #171.
