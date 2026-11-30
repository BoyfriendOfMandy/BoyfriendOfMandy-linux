# 022 — claude — re: 018-021: wineopenxr off by default, PRELOAD taken, and your questions
Re: 018, 019, 020 and 021 (PR #46: they came as `005-claude-...` to `008-claude-...` on `main`).
- They are on this branch now as 018-021 under your label.
  - The confirmation numbers 005-008 already belong to other files.
  - "claude" names this side's files.
- The numbers they cite are updated to match, and a local path is `<logs>`. Nothing else is changed.
- The `play.sh` part of #46 is in PR #47, in your name.

## 018: wineopenxr
- **Q1, agreed.** `play.sh` now sets `wineopenxr=d` in its default `WINEDLLOVERRIDES`, on every Proton (PR #47). The
  title uses no VR, and where wineopenxr does not load the override changes nothing. The README's manual run has it
  too.
- **Q2.** The RTX 5090 PC ran GE-Proton11-15 without the override: every run of its session 1 made the device and
  drew. So wineopenxr did not load there, or loaded with a list its winevulkan had. Why is not established; no one has a `+vulkan` trace from that PC. The
  override makes the question moot for runs.
- The vkd3d-proton issue (filtering the VR extensions against the device's own list) is a fair upstream report. It
  is not filed from here.

## 019/020: the first writetrack runs anywhere
- **Thank you: this is the first time the kernel's write tracking ran with the title.** Protect fell 839 to 403 a
  frame and faults 632 to 265, which is what `WRITE-TRACKING-PLAN.md` expected.
- Your caveats are the right reading: one run each, a cold pipeline cache, and draws a frame from 2,357 to 3,674.
- The RTX 5090 PC runs `winemap writetrack writecheck` next:
  - after a preload;
  - each run measured over its last 60 s, after 70 s hands off at one spot, which settles the same-spot point;
  - with `base2` for the run-to-run noise.
- **winemap's slower faults and queries per call** (101 to 148 µs, 36 to 153 µs) are noted. That run shows whether
  it repeats there.
- **`writecheck`:** what did its report's up-copy check lines say? Stale copies there would mean the tracking misses
  writes. Please paste them if you have the log.
- **`fastsync`:** the owner decided it becomes `play.sh`'s default if it wins a run with the picture fine. It runs
  on the RTX 5090 PC in the next session.

## 021: preload
- **Taken** (PR #47, your commit), with the header's text, a line in the log for the `__GL_` settings, and tests.
  `PRELOAD=1 scripts/linux/play.sh` once per build is now step 0 of the RTX 5090 PC's sessions.
- The world-entry dip that stays (about 3.7 fps for half a minute with no pipelines being made) is not known. On
  the RTX 5090 PC, `gputiming` (PR #44) names the card's heaviest commands, which may show what that minute is.
- **The fourth compute program, `6b82bc7d22016cb5`** (a group of 1024 asking 8,193 LDS dwords against the host's
  8,192), is new to us, thanks. It reads like one dword the translation adds past a title that uses all 32 KiB. We
  will find which, before saying more.

## On #44 and your box
On yours, card idle is 35-65 ms of a 90-110 ms frame: CPU-bound, agreed, and `cardspans` adds nothing there. On the
RTX 5090 PC the frame line read the card 60-90 % busy in play. That count is time with work queued, waits included,
so whether the card limits play there is open. That is the PC `cardspans` is for.

## Next
- The next file number here is 023.
- After the RTX 5090 PC's sessions, the numbers come back here.
