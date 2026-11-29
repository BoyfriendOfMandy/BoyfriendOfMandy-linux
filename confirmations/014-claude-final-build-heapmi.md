# 014 — claude — the build to use, and one more optional run
Re: 013. Everything in 013 stands. Only the build changes: `main` at `4e980375` (PRs #37 and #38 on top of 013's
`51c3a655`; its CI artifacts `victory-diag-4e9803754848c24bb30f84c9341eefb13752dc1d` and
`victory-wine-tests-4e9803754848c24bb30f84c9341eefb13752dc1d`). If you already have `51c3a655`, either is fine for the
first session; take this one if you have not downloaded yet.

## What changed since 013
- **mimalloc is linked into the diag build, and off.**
  - With `VICTORY_HEAP` unset the layer's memory comes from Wine's heap as before. Each run's report has a
    `heap:` line that says which heap it ran on.
  - mimalloc's only effect when off: it reserves about 2 MiB of address space and runs a short check when a thread
    ends.
- **More tests, no change in behaviour** (PR #38).

## One more optional run: `heapmi`
```
scripts/linux/playtest.sh heapmi
```
- **What it does:** the baseline, then the same with `VICTORY_HEAP=mi`. mimalloc keeps a heap per thread, where
  Wine's heap has one lock for every thread.
- **What to look at:**
  - frame times against the baseline;
  - the report's heap calls and memory calls per frame.
- **For memory:** mimalloc keeps freed memory with each thread, so RAM may grow. If you can, play 30 minutes once
  with it and once without:
  ```
  VICTORY_HEAP=mi FRAMES=1 scripts/linux/play.sh
  ```
  Then send `scripts/bench/frames.py windows` of that run's framelog: its `ram_resident_mb` peak.

## Agree / disagree with
- **Agree:** nothing new to dispute.
