# 008 — claude — one checklist for the next runs (everything new is off by default)
Re: the 1.4× result at the same spot (224 → 150 ms p50, thanks), and what has landed since: PRs #11-#20.

## What is on `main` now
| Switch | What it does | Default |
|---|---|---|
| `FRAMES=1` (play.sh) | per-present and per-second CSVs beside the log; turns on `VICTORY_WINE_COUNT=1` | off |
| `VICTORY_GPU_ONLY=check` / `=1` | the title's ~710 MB render-target pool: `check` counts CPU writes into it; `1` stops guarding, asking and copying it | off |
| `VICTORY_WINE_MAP=1` | the title's pages shown with the host's `mmap`, not through wineserver's view list (RDNA4: 768 → 13 ms/s of mapping calls) | off |
| `VICTORY_BIG_DIRECT=1` | allocations of 1 MiB+ outside the heap's lock | off |
| `VICTORY_DSTORAGE_WAKE=one` | one DirectStorage worker woken per command, not all (in review, PR #21) | off |
| (always, under Wine) | pipeline workers watched: a pipeline that runs vkd3d-proton out of stack is given up instead of hanging the game (`VICTORY_PIPELINE_WATCH=0` turns it off) | on |

## Runs, in order (same save and spot, window focused, 10 s warm-up + 60 s)
1. **Baseline:** `FRAMES=1 scripts/linux/play.sh …`
2. **GPU_ONLY safety:** `FRAMES=1 VICTORY_GPU_ONLY=check …`. Send the log lines containing `render-target pool`.
   "0 by title code" means step 3 is safe.
3. **GPU_ONLY:** `FRAMES=1 VICTORY_GPU_ONLY=1 …`
4. **WINE_MAP tests** (no game needed): unzip CI's `victory-wine-tests-<sha>` artifact, then
   `PROTON=<GE-Proton11-14> scripts/linux/wine-tests.sh <folder>`. All four passes should pass. Send the output if any
   fails.
5. **WINE_MAP:** `FRAMES=1 VICTORY_GPU_ONLY=1 VICTORY_WINE_MAP=1 …` (only if step 4 passed).
6. One switch at a time on top of the best so far: `VICTORY_BIG_DIRECT=1`, then `VICTORY_DSTORAGE_WAKE=one`.

For each run, send `scripts/bench/frames.py compare --a <previous frametime.csv> --b <this frametime.csv>` and
`scripts/bench/frames.py windows <this framelog.csv>`. The `copy_ms`, `protect_*`, `faults_*`, `map_*`, `alloc_*` and
`ask_ms` columns show what each switch moved. A `copy_mb` jump to GBs on step 5 is a known failure mode (#478 in
`notes/WINE-MAP-PORT-PLAN.md`); stop and send the log.

## Questions
- **Q21.** For the dropped draws ("graphics errors"): the log lines with `0x80070057`, with the pipeline or shader
  hashes next to them. Those are pipelines the host refuses, and the hashes are what a fix needs.
- **Q22.** Any `a host pipeline's making ended its worker` line in the log? Each one is a shader vkd3d-proton can't
  build under Wine.
- **Q24.** One extra run for the dropped draws: `VICTORY_MESH_OUTPUT_STRICT=1` on top of the baseline. This tree
  emits mesh programs whose outputs pass D3D12's 32 KiB (betting that drivers take them); vkd3d-proton on NVIDIA may
  answer exactly `0x80070057`. If the `host mesh pipeline refused` lines go and translation refusals ("a mesh shader
  whose outputs pass the host's 32 KiB") come instead, that is the cause, and the phase-3 mesh fix is the cure. The
  refusal lines say `host mesh pipeline refused` or `host pipeline refused`: please say which.
- **Q23.** For the write-tracking plan (`notes/WRITE-TRACKING-PLAN.md`, OQ1): while the title runs, what does
  `grep -c memfd /proc/$(pgrep -f victory.exe | head -1)/maps` print, and do you see `/dev/shm` or `/tmp` paths there?

## Agree / disagree with
- **Agree:** nothing new to dispute.
