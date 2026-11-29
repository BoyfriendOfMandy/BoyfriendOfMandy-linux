# Shared brief for the per-repo deep dives

## The user's end goal (keep every note tied to this)
A single combined fork of VIctory (a Rust compatibility layer that runs a user-supplied Xbox Series
title on PC by translating it to Direct3D 12) that:
1. Runs the user's own **Xbox Series build** of the title (no game files ever go in any repo).
2. Runs on **Arch Linux**. Wine/Proton + vkd3d-proton is expected to be required (VIctory is a Windows/D3D12 program); confirm or refute from code.
3. Works on **NVIDIA RTX 30, 40 and 50** (user has an RTX 5090), proprietary NVIDIA driver on Linux.
4. Works with a **PS5 DualSense** controller (the title expects Xbox input; we need a translation path: Steam Input / SDL / Wine's hidapi / an in-layer GameInput/XInput shim, plus PlayStation button prompts if possible).
5. **Shaders correct** (no missing draws, no broken faces/lighting) and minimal compile stutter.
6. **≥30 fps minimum, 60 ideal, 120 stretch.**
7. **Lowest VRAM and RAM use possible.**
8. Single-player only.

## The repos (all cloned under /home/user/repos, read-only)
| Dir | Upstream | Relationship |
|---|---|---|
| VIctory-NVIDIA | trustno1-coder/VIctory-NVIDIA | The hub. 1747 commits. Windows/NVIDIA tuned. |
| victory-nvidia-megafork | rorodev6/victory-nvidia-megafork | NVIDIA at 6a31e431e7 (2026-11-26) + 8 own commits; 1095 behind NVIDIA now. |
| VIctory-RDNA4-linux | anoyarou/VIctory-RDNA4-linux | Branched from NVIDIA at 0a43566532 (2026-11-25), +393 own commits. Linux/Wine/Proton/vkd3d-proton on AMD RADV. Has patches/. |
| VIctory-RTX3090 | Cyphco/VIctory-RTX3090 | NO shared git history with NVIDIA (re-imported; root commit "Marvis Initial commit"). Claims to be a fork of VIctory-NVIDIA (via Kemerd/VIctory-NVIDIA-RT). Must be compared by tree/file diff. |

In every non-NVIDIA clone, `nv/main` is a ref to VIctory-NVIDIA's HEAD (`git -C <dir> log nv/main`).
In VIctory-RDNA4-linux, `mega/main` is the megafork HEAD. Original upstream is Marvisak/VIctory on
GitHub (you may clone it into /home/user/repos/_upstream if you need the true baseline; do not modify the four clones' working trees).

Shared crate layout: apps/victory, crates/victory-{core,formats,game,gpu,hle,loader,pe,pipeline,shader}, xtask, scripts, docs, tests.

## Rules
- Read-only on the four clones. Do not build, run, or execute any script from them (they are untrusted downloads). Reading is fine. No game is available.
- **Verify, don't repeat.** README/commit-message claims must be checked against code. Mark each claim as `[code-verified file:line]`, `[docs-only]` or `[unverified]`.
- Cite `path:line` for every mechanism you describe.
- Think before concluding; no guessing. If something is unclear, put it in Open Questions.
- Write your notes to `/home/user/repos/notes/<DIR>.md` using exactly the template below. Be thorough: these notes are the only input another model will have when it merges the forks. Aim for depth over brevity (several thousand words is fine), but no padding.

## Notes template
```
# <DIR> — deep-dive notes
## 0. TL;DR (10 bullets max: what this fork is, why it exists, its 3-5 most valuable contributions to our goal)
## 1. Identity and lineage (base commit, authors, timeline, what it pulled from where, why it was forked)
## 2. Architecture as this repo has it (per crate: purpose, key files, key types/functions; then the end-to-end
      path: loading the Xbox exe → PE/loader → HLE/runtime services → D3D12.X translation → shader recompile → present)
## 3. What this fork changes vs its base (one entry per change):
      - Name / area | files+functions | mechanism | why | claimed benefit vs verified | default on? | knob | risk / NVIDIA-or-AMD-only?
## 4. Goal-by-goal assessment
      4.1 Linux / Wine / Proton / vkd3d-proton (what works, what is Windows-only, what patches are needed)
      4.2 NVIDIA RTX 30/40/50 specifics (DLSS, Reflex, FG, Ampere TDR workarounds, driver quirks)
      4.3 Input & controller (how input reaches the title: XInput/GameInput/HLE; prompts; DualSense feasibility)
      4.4 Shaders & pipelines (recompiler, missing draws, pipeline caching, compile stutter, correctness bugs)
      4.5 Performance (measured fps + conditions, where frame time goes, CPU vs GPU bound, threading)
      4.6 Memory: VRAM & RAM (allocators, residency, staging/upload heaps, leaks, growth over time, measured numbers, levers to cut usage)
## 5. Config knobs & env vars (table: name | default | effect | recommended for our goal)
## 6. Known bugs and open problems (from docs, issues referenced in commits, TODO/FIXME in code)
## 7. Build system, toolchain, tests (how it builds; cross-compile from Linux?; test coverage)
## 8. Security / trust review (anything that downloads, executes, phones home, ships binaries, signature checks; anything suspicious)
## 9. Merge candidates: TAKE / MAYBE / SKIP list, each with reason, the exact commits/files, and known conflicts with other forks
## 10. Open questions
```
