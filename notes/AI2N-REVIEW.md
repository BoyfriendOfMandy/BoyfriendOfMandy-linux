# Review: ai2n-dev/VIctory-NVIDIA

**Verdict: a minor source.**
- Four small items enter the merge plan. Everything else is skipped.
- It has no Linux/Proton work, no DLSS/Reflex/FG, and no measured gameplay on NVIDIA.

The full deep dive is in `ai2n-VIctory-NVIDIA.md`. Key claims below were spot-checked against git as noted.

## What it is
| Branch | What it really is |
|---|---|
| `main` (751 commits, 11-25) | **Belobug/VIctory-Belobug-AMD's own history.** Author beloooo = (email redacted) (verified), and trustno1's `ambient.rs:12` credits Belobug commits that sit on this branch. A Windows RX 9070 XT fork at 5-8 fps; never run on NVIDIA. |
| `dev/nvidia-blackwell` (main + 232, 11-25..28) | The NVIDIA attempt: AI agents (ChatGPT, Codex, Antigravity, Claude) adapted commits from about 15 forks. Tested on WARP in Windows CI and on an RTX 5070 Ti Laptop. Its own checkpoint doc says "No validated gameplay FPS"; 48 commits say validation is pending; two full Windows freezes, cause unknown. |
| `dev/trustno1-foxhound` | blackwell + one workflow that copied trustno1 `8fc22547` into a ref that no longer exists. |
| `cto/shader-hash-perf` | An ancestor of blackwell; nothing unique. |

**Lineage:**
- It shares history with trustno1's VIctory-NVIDIA only up to Marvisak upstream `8e79c80` (11-24).
- Its renderer is the Belobug/upstream one that NV's foxhound tree replaced, so almost nothing ports cheaply.

**"Blackwell" amounts to three changes:**
- the constant-table VRAM fix (upstream `e04c078`, already in phase 1);
- a 4-byte mesh payload that only its own launcher needs;
- a 1M view-heap cap that NV already handles.

## The measurement package did NOT come from this fork (verified)
- None of the four branches contains the package's timer wording or switches ("nothing to land", "known to copy
  nothing", "waiting for flights", `VICTORY_SUBMIT_DEPTH`, `VICTORY_LIGHT_REFRESH`).
- trustno1's VIctory-NVIDIA has them, at both `d4b5d51` and `8fc22547` (the snapshot RTX3090 sits nearest).
- There is no soft-dirty, `PAGEMAP_SCAN`, `clear_refs` or helper code in any branch or its history.
- So the package measured the collaborator's RTX3090-based tree, as their feedback said; its `LINKS.md` is wrong.
- Good news: its cost ordering applies directly to our base line.

## What it gets right (worth taking)
| # | Item | Phase | Effort onto NV |
|---|---|---|---|
| 1 | `frametrace.rs`: per-frame CSV (`VICTORY_FRAMETIME`) | 0.4 profiling | trivial |
| 2 | `memstat.rs`: memory ledger that subtracts on D3D12 destroy, for RAM/VRAM by category | 0.4 profiling | rework |
| 3 | God489 `366615a7`: wave64 programs on 32-lane NVIDIA where the two halves of a console wave disagreed ("one half read 5, the other 7"); absent in NV and RDNA4 | 3 missing draws / correctness | rework |
| 4 | Tex/eIBart0 `0540ff1b` + `21340e72`: translate mesh + pixel shaders together so outputs fit D3D12's 32 KiB limit. NV refuses these pipelines today (`nv:lower.rs:5858`) | 3 missing draws | rework, about 800 lines, behind a switch |
| 5 | `2ccde7f6` shader ops (`s_wqm_b32/b64` value op, `v_cvt_pknorm_*_f16`) | 1 | small; only if the census shows them refused |
| 6 | Pointer: upstream `77053a0` (f16 rounding/denormals) and #2493 (`f3578e38`), missing in NV | 1 | port from upstream |

**Also useful as evidence:**
- **Readback.** Readback is one fence per submission (two if VRAM pieces are dirty); nothing coalesces across a
  frame. Its opt-in `VICTORY_CARD_PREFETCH_READBACK` is the only single-fence prototype, capped at 1 MiB.
- **RAM growth hypothesis.** It never frees its sparse copies of title memory by default: 3.8 GB after 15 min of
  driving. We test the same leak pattern in NV in phase 5.

## What's wrong with it
- **No measurements on NVIDIA.** Every NVIDIA claim is unmeasured; validation is pending on 48 commits.
- **Mass AI merging.** 189 "Claude" commits merged 129 upstream PRs in about two hours, and only 4 of those PRs ever
  landed upstream. Then came 13 bulk reverts, 3 reapplies and another revert of 26 merges. Tests ran; nothing was
  measured in the game.
- **Bugs:**
  - Its default mesh launcher still launches 0 groups for (X,0,0) records, the bug NV PR #996 fixes (`launch.hlsl:43`,
    `indirect.rs:79`).
  - `VICTORY_FPS=0` both uncaps pacing and hides the overlay.
  - The README is stale on the async-submit default.
- **CPU cost:** the DXIL validator runs on every pipeline in release builds, and every submission is checked in
  release builds. Both add stutter.
- **Attribution:** some commits carry original authors' names on code the agents adapted.

## Security
- Clean at runtime: no network, no downloads, no process spawning.
- Binaries in the tree:
  - a 4,384-byte compiled GPU shader (`launch_code.rs`), unverifiable without dxc;
  - `bcpack-tables.bin`, byte-identical to NV's and upstream's.
- Mild DLL-planting surface: optional `dxil.dll` and `dxcompiler.dll` are looked up in ancestor directories.

## Skip
Everything else, chiefly:
- runtime code on the replaced Belobug/upstream renderer;
- the avatarmanz port-6 guard (waxy skin on RDNA4);
- its ambient stand-in (NV supersedes it and credits it);
- dead DXR scaffolding;
- dozens of unmeasured micro-optimisations.
