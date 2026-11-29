# VIctory-RDNA4-linux — deep-dive notes

Repo: `/home/user/repos/VIctory-RDNA4-linux` (upstream anoyarou/VIctory-RDNA4-linux), branch `rx9070xt-wine`,
HEAD `f7d19879` (2026-11-29 01:26 +0200). Base `0a43566532`. `git log 0a43566532..HEAD` = 393 commits
(305 non-merge, 88 merges, 123 on the first-parent line). `git diff --stat 0a43566532..HEAD`: 189 files,
+40,378 / −2,338.

Citation convention: `path:line` is in this repo at HEAD unless prefixed `nv:` (nv/main). Claim tags:
`[code-verified file:line]`, `[docs-only]` (README/docs/commit message, not checked against a run), `[unverified]`
(my inference or general knowledge about Wine/vkd3d-proton/NVIDIA, not checked in code or by a run).

---

## 0. TL;DR

- **It is the only fork that runs the title on Linux.** It runs Windows `victory.exe`, cross-built with cargo-xwin,
  under Proton's Wine, with vkd3d-proton as the D3D12 implementation and DXVK's `dxgi` [code-verified
  scripts/linux/run.sh:41-77, scripts/play.sh:90-107]. Nothing native to Linux was written. **So Wine/Proton +
  vkd3d-proton is required. This is confirmed.** It was tested only on AMD: RX 9070 XT with RADV (maintainer) and
  RX 7900 GRE with RADV (borntofrag34, PR avatarmanz/VIctory-7900XTX#440). No NVIDIA run is documented here. One
  secondhand note says #438 was "slower on an RTX 5090 under Proton" [docs-only, git show cfab69cb:docs/linux-wine.md].
- **Lineage.** `0a43566532` is the HEAD that avatarmanz/VIctory-7900XTX had on 2026-11-25. VIctory-NVIDIA's old line
  (35 commits, megafork base `6a31e431` among them) sits directly on top of it. But **current nv/main code is the
  "foxhound" tree**: merge `nv:4db42779` (2026-11-26) kept only its first parent's tree, `f83f2a38`. The foxhound line
  starts from `aebe5a06`, a re-hashed copy of this base: tree `e23ba0d9`, identical, with a different history. It then
  adds codec_d's `f5847e62` and about 480 more commits. So both nv lines start from the same snapshot as this fork,
  but only the old line descends from it in git. Details in section 1.
- **How much is unique.** This fork is really avatarmanz-7900XTX plus Belobug/VIctory-Belobug-AMD plus Linux work. Of
  its 305 non-merge commits only 2 are in nv/main by patch-id. 102 of the 121 `VICTORY_*` switches it adds are absent
  from nv/main.
- **Most valuable for our goal (Linux-generic, so they should help NVIDIA under Proton too):**
  1. `VICTORY_WINE_MAP` (`crates/victory-hle/src/modules/wine_map.rs`). It maps the title's physical pages with the
     host libc `mmap`, which skips wineserver's O(n) view list. That cost 768 ms of every second; after the change it
     is 13 ms.
  2. `VICTORY_PIPELINE_WATCH`. Under Wine, a pipeline worker whose stack overflows dies silently. The watch replaces
     it and drops that pipeline.
  3. `VICTORY_SINGLE_LATCH`. Works around a dxil-spirv infinite recursion; the dxil-spirv fix is upstream `694cc674`.
  4. `VICTORY_LIBRARY_NULL`. Without it, vkd3d-proton never kept a pipeline library.
  5. `VICTORY_COMPUTE_WAIT_MS`. On a cold cache, one-shot compute passes were dropped, which left people without heads.
  6. `VICTORY_CLAMP_SYNC`. Narrow enhanced barriers around indirect clamps.
  7. Its own `rep movsb` memcpy. Wine's ntdll memcpy is a byte loop.
  8. Wine's class-7 placeholder query.
  9. Wine-safe stack walks and frame recorder.
  Together on a 7900 GRE: 441 → 27 ms per frame at 1080p in the first scene [docs-only, docs/linux-wine-pr440.md:20-36].
- **Shader correctness fixes that are vendor-neutral:**
  - Faces and mouths: half views and raw typed loads, `9274523f`.
  - Plants popping: `VICTORY_TWIN_EXACT`.
  - Black or noisy textures: MTrv0 ports `7b9bd6fc`, `72ad3345`, `469403d4`.
  - Terrain mesh dispatches (X,0,0) → (X,1,1): from VIctory-NVIDIA #996.
  - A dxil-spirv-safe CFG.
  - Five wave32 (NVIDIA) lowering fixes from avatarmanz PRs, tested by their authors on an RTX 5070 Ti under
    Wine + vkd3d-proton [docs-only, commit messages of 06fe22a7 and 431cab5d]. nv/main lacks these function names.
- **PlayStation prompts (cosmetic, any GPU or OS).** `victory glyphs` rebuilds the title's Scaleform prompt movie from
  the user's own `data.rpf`, using Kenney CC0 symbols. `VICTORY_FILE_PATCH` then serves the rebuilt bytes at read
  time. Nothing on disk changes [code-verified apps/victory/src/glyphs.rs:20-98, crates/victory-hle/src/modules/dstorage.rs:378-500].
- **DualSense input** goes through Proton's XInput via SDL: `SDL_JOYSTICK_HIDAPI=1 PROTON_DISABLE_HIDRAW=1`
  (scripts/linux/run.sh:50). The HLE `gameinput` reads only `XInputGetState`/`XInputSetState`
  (crates/victory-hle/src/modules/gameinput.rs:1414,1469). There is no gyro, touchpad, adaptive triggers or lightbar,
  and trigger rumble is dropped (gameinput.rs:1131-1135).
- **AMD-only parts, which do not apply to NVIDIA or are harmful there:**
  - `patches/wine` and `patches/vkd3d-proton` (section → udmabuf dma-buf import). The reason for them is amdgpu's
    per-submission walk of userptr pages.
  - `VICTORY_PORT_HOME` and `whole_home` (amdgpu needs exactly one anonymous VMA).
  - `RADV_EXPERIMENTAL=transfer_queue`, `DXIL_SPIRV_CONFIG=wmma_rdna3_workaround`.
  - FSR 4.1.2: needs AMD's `amdxcffx64.dll` and RDNA4.
  - VRAM keep thresholds and the default 1024-px texture cap `VICTORY_TEXTURE_MAX`, both tuned for 16 GB cards.
  - The getDimensions-reuse workaround for AMD's Windows compiler. It is harmless elsewhere.
- **Performance.** The README gives 48-66 ms per frame (15-21 fps) walking in the house, and 80-86 ms in busy outdoor
  scenes. That is a 9070 XT with a Ryzen 9 5950X, FSR 4.1.2 at 1080p internal → 4K [docs-only, README.md:29-36]. The
  frame is set by **one CPU submitting thread**: preparing takes about 43 of 52 ms. About 40 ms of guard waits and
  17 ms of protection changes per frame are Wine's cost of noticing title writes [docs-only, historical
  docs/linux-wine.md at cfab69cb, "Where it stands"]. On a 9900X + 7900 GRE in a different scene the card is the wall
  at about 25-27 ms.
- **Memory.** 14-16 GB resident and rising with play time; this is not root-caused anywhere. VRAM is about 14 of 16 GiB
  with `VICTORY_CARD_BUFFERS_MIN_KB=64`. The Windows base reported 40-46 GB private, but that is a different metric.
- **For an NVIDIA merge, watch these:**
  - This fork has no DLSS, NVAPI or Reflex code.
  - The launcher calls Proton's `wine` directly, so PROTON_* script options (e.g. `PROTON_ENABLE_NVAPI`) do nothing.
  - Under Proton, DXVK's dxgi reports NVIDIA GPUs as AMD unless NVAPI is enabled through Proton. This is
    `dxgi.hideNvidiaGpu = Auto` [verified in DXVK's dxvk.conf, fetched 2026-11-29]. It flips the `indirect::amd()`
    check in both this fork (crates/victory-gpu/src/indirect.rs:279-288) and nv/main (nv:indirect.rs:286). See 4.2.

---

## 1. Identity and lineage

**Base.** `0a43566532` "README: where it is cloned from" (2026-11-25 16:14 −0600, author `local <local@localhost>`).
It is avatarmanz/VIctory-7900XTX's HEAD, 621 commits deep from the Marvisak root `f4504f64 Marvis Initial commit`.
`merge-base HEAD nv/main = 0a43566532`. All of the following is verified with git in this clone (nv/main =
`d4b5d517`).

**How VIctory-NVIDIA relates to it.** Two lines, and only one is in today's code:

- **Old line.** VIctory-NVIDIA's own commits on top of this base, in git ancestry:
  `0a43566532 → 7997a203 "NVIDIA: more dynamic descriptor slots…" → a9632bc8 → afd84de1 → … → megafork base 6a31e431
  (2026-11-26 10:50) → b190242f`. That is 35 commits (`git diff --stat 0a43566532 b190242f`: 84 files,
  +10,837/−615). The megafork base `6a31e431` is the base plus 31 commits (51 files, +3,683/−204).
- **Foxhound line** (readmet3xt-lab, codec_d, trustno1). It starts from `aebe5a06`, which carries the same subject and
  date as `0a43566532` and the **same tree** (`e23ba0d9…`). It is a re-hashed copy of the 7900XTX history: 611
  commits each side, none shared. On it:
  - codec_d's `f5847e62` "Merge VIctory-7900XTX (0a43566) with RTX 5090 fidelity & 32 GB RAM optimizations…" — a
    single-parent commit on `aebe5a06`, not a git merge — then `3bcc96f9` and other codec_d commits ("Port NVIDIA
    Wave32 lowering…").
  - 103 commits to `22c6be2e`.
- **The merge.** `nv:4db42779` (2026-11-26 19:41, trustno1-coder) has parents `22c6be2e` (foxhound) and `b190242f`
  (old line). Its tree `f83f2a38` equals the first parent's tree exactly. `git diff 4db42779^2 4db42779` = 112 files,
  +18,106/−7,705: the old line's own work was dropped from the files ("its tree is kept in history, not in the files").
  376 more commits have followed, up to nv/main HEAD.
- **Consequence.** This fork and both nv lines start from one identical snapshot. Only the old line descends from it
  in git. Current nv/main code descends in content from the copy `aebe5a06`, plus about 480 foxhound and later
  commits (`git diff --stat 0a43566532 nv/main`: 189 files, +63,946/−2,869). Code the old line added after the base,
  such as `halves.rs` (`nv:77e13a97` "Faces move" sits on the old line), is **not** in nv/main. Section 9 rates
  portability onto both.

**What the fork says about itself.** README.md:3-9: "a fork of Marvisak/VIctory… runs it on Linux under Wine/Proton,
on an AMD RDNA 4 card… The tree started from Belobug/VIctory-Belobug-AMD with avatarmanz/VIctory-7900XTX's fixes."
The historical docs/linux-wine.md (`git show cfab69cb:docs/linux-wine.md`, lines 8-12) is more precise. The branch
`rx9070xt-wine` is Belobug's `rx9070xt` branch, which is avatarmanz-7900XTX plus Belobug `81ebb7b`. On top of that, it
carries what was ported from the maintainer's earlier branch `speed-trial` (tag `archive/speed-trial`, 592 commits
not in HEAD). As of 2026-11-27, both avatarmanz/VIctory-7900XTX and Belobug/VIctory-Belobug-AMD are gone from GitHub
(`18a748f8`).

**Authors** (`git log 0a43566532..HEAD`):

| Count | Identity | Where it comes from |
|---|---|---|
| 135 | `local` | avatarmanz-7900XTX's own maintainer identity (renderer ports 1-7, coolfox eval, fps unlock, resolution, light probes) |
| 97 | Anoyarou | this fork's maintainer: docs, glyphs, Wine work, dma-buf patches, MTrv0/SlaktarnVI/VIctory-Fast/trustno1 ports |
| 25 | beloooo | Belobug |
| 21 | borntofrag | the Wine branch of avatarmanz#440 |
| 12 | gomeaw | wave32/test PRs |
| 9 | feanorsun | launcher/test PRs |
| 7 | UwUCammie | |
| 7 | icecreammule277-dot | `WC_NO_BACK`, Belobug#477 |
| ~50 others | one to four commits each | community PRs |

Most commits are tagged `Co-Authored-By: Claude …`.

**Timeline.**

- 2026-11-25: base, and Belobug's RX 9070 XT fixes.
- 2026-11-26: avatarmanz main merged (`aad5ed56`, a9400a6, 161 commits). Belobug rx9070xt merged (`ba3cc521`,
  cd8dfc0 on avatarmanz c9c932c).
- 2026-11-27:
  - Belobug a-publier, 49 commits (`cacc8250`).
  - avatarmanz#440, the Linux Wine branch that carries avatarmanz main 014d52de (`53327b0a`).
  - Belobug#477 `WC_NO_BACK` (up to `d81130d6`).
  - A third round of PR merges at 18:20. Belobug#478 was reverted (`f9eae87d`).
  - VIctory-Fast ports.
- 2026-11-28: wine/vkd3d dma-buf patches (`518c1724`, `ee279219`), FSR frame generation from SlaktarnVI (`cfab69cb`),
  MTrv0 ports.
- 2026-11-29: two trustno1-coder/VIctory-NVIDIA PR ports.
- Tags `v2026.11.26` … `v2026.11.27.10`.

**What it pulled, and from where.**

| Source | Commits here | What |
|---|---|---|
| avatarmanz/VIctory-7900XTX main | `aad5ed56` (merge of a9400a6), `1e728610`, and through #440 `014d52de` | Renderer ports 1, 2, 5, 6, 7 and RT (`VICTORY_PORT_*`); coolfox parts (two-plane compose `VICTORY_PLANES`, TablePlan, residency, fallback heaps, XMA refill); frame-rate unlock (`VICTORY_FRAME_INTERVAL_MS`, title patch); `VICTORY_OUTPUT`/`RENDER_SCALE`; light stand-in settle; texture store; `PORT_CONSTANTS_ORDER` (palm/tree flicker); `AMBIENT_RT`; critical path; heap-sync switches (`SYNC_IN_PLACE`, `SPANS_QUICK`, `SYNC_FINE`) |
| avatarmanz PRs | 33 PRs (`79fac1ac`, "reports/TRIAGE-PRS-ISSUES.md", not in repo) | #4/#66/#82/#142 wave32 shader fixes; #7 shared adapter selection; #17 present counting; #23/#24 descriptor scans; #39 DRED; #63 pipeline book; #69 memory category log; #77 idle-window RAM budget; #104 BGR captures; #106 GPU timing by list kind; #120/#121 heap sizes; #117/#128/#130/#132/#137/#139/#140/#144/#147 tooling and CI |
| avatarmanz later PRs | `53327b0a` #440 (borntofrag34), `240374a6` #438, `7b122348` #457, `df22085a` #450, `70581641` #97, `e5efd8c0` #437, `f92ad0e5` #429, `fa54da36` #200, `9274523f` (#114 + #129) | Wine branch; batched clamps; list pool; early screen pipelines; placed UAV writes; plant fix; critical path; Wine holes; faces |
| Belobug/VIctory-Belobug-AMD | `81ebb7bd`, `e9428969`, `5d6bd841`, `cd8dfc06`, `ba3cc521`, `cacc8250` (a-publier 4eb6cfd), `6fe8b1f4`/`7d7800a9` #636, `2d82a1ca` #569, `45497e96` #625, `74137326` #478 (reverted by `f9eae87d`), `d81130d6` #477, `bf473523` #546 settings | RX 9070 XT fixes (magenta filter, VRAM eviction thresholds, keep_shown guard, compiler VEH guard), HUD, prelude texture uploads, FSR 4.1.2 bridge (from DexNom ab34a8b2), `WC_NO_BACK` |
| MTrv0/VIctory-AMD-UM | `7b9bd6fc` (0074263a), `72ad3345` (0074263a), `469403d4` (acf59525), `ad1aad3e` (#1, 84d627cc), `c59a616e` (d694e3f9, itself from VIctory-NVIDIA 64d4931) | Stale texture slots refreshed, not nulled (`VICTORY_STALE_TEXTURES`); tabled levels (`VICTORY_TABLED_LEVELS`); root reach past 4 MiB (`VICTORY_ROOT_REACH_KB`); descriptor slabs of 128; prelude pool. Each commit message says "Untested" |
| trustno1-coder/VIctory-NVIDIA | `9c9a05de` (#996), `f7d19879` (#1183) | Indirect mesh (X,0,0) → (X,1,1); small UAV textures get host copies (`VICTORY_UNORDERED_NOW_KB`). `f7d19879` matches `nv:cfa18bfb` by patch-id |
| Marvisak/VIctory | `5a08439c` (#2644 `VICTORY_STEP_OVER`), `7a0ccf2c` (#3332 DSP convolution), `422b924c` (after #2427 `VICTORY_FILE_CACHE`), `3780e16a` (watchdog patch, after #630) | |
| Slaktarn700/SlaktarnVI | `cfab69cb`, `91614a7e`, `0fc35064`, `8503a09c` | FSR frame generation with a UI-layer split. Diagnostics builds only |
| maren-halv/VIctory-Fast | `b109dc24` (79a92c7, 7da8eb5) | Clean watch shards skipped; heap-pass self-requeues |
| LeanWasTaken/VIctory-bc250 | patches/vkd3d-proton (e691b2d, unchanged); patches/wine adapted from a25f6ad and 9b6b938 | |
| fxceless/victory-fork, bordersky/victory-linux, zocram4cc/victory-linux-perf, crossducking/RAZDA4A-XEN | `9274523f`, `4fd34fdd`, `33ca7a18` (the idea), `1e949081` (lighting values) | |

**Why it was forked.** To get the title playable on Linux with AMD RDNA4 under Proton (README.md:1-5). The goal
statements changed over time: "30 fps or more without ray tracing… porting, not emulating" (`39031cb4`), then
"Series X at 4K with ray tracing, picture first" (`2de99801`) [docs-only].

**Other refs.** `self/main` and `self/playstation-prompts` are older Marvisak-based branches (merge-base `8e79c80e`,
2026-11-24). `self/rx9070xt-wine-am` is an ancestor of HEAD. `mega/main` shares none of this fork's commits.

---

## 2. Architecture as this repo has it

The crate roles are the base's (docs/architecture.md:28-43). The parts this fork leans on or changes:

| Crate | Purpose | Key files / types this fork touches |
|---|---|---|
| `apps/victory` | CLI: `run`, `translate` (`--warm`, `--pipelines`), `warm`, `replay` (diag), `shaders`, `census`, **`glyphs`** (new) | `src/run.rs:43` `run()`; `src/glyphs.rs` (new); `src/memcpy.rs` (new: our memcpy/memmove under Wine); `src/fsr_4k.rs` (new); `src/translate/host_wave.rs` (`VICTORY_HOST_WAVE` override for warming a cache for a 32-lane host) |
| `victory-core` | config, asset policy, logging | `logging.rs:13-33`: tracing to stderr, `VICTORY_LOG`; release builds are capped at INFO |
| `victory-loader` | prepare, map, bind and start the title image; byte-checked title patches | `prepare.rs:44`; `frame_rate.rs` (new, fps unlock); `resolution.rs` (new, `VICTORY_OUTPUT`); `descriptor_sites.rs` (new, renderer port 2 hooks); `crash.rs` (step-over); `profile.rs`/`stacks.rs` (Wine-safe sampling, `stacks.rs:176-196`) |
| `victory-hle` | console APIs | `modules/xmem.rs` (physical pages as pagefile sections; `on_wine()` at `:38-49`; SEC_COMMIT under Wine at `:1111` (base); home path `:711-840`); **`modules/wine_map.rs`** (new); `modules/gameinput.rs` (XInput → GameInput, KBM); `modules/dstorage.rs` (DirectStorage, `file_patch` at `:378`); `modules/files.rs` (`VICTORY_FILE_CACHE` at `:290`); `modules/dsp_convolve.rs` (new); `modules/fidelityfx.rs` (new, FSR bridge); `modules/lifecycle.rs` (`VICTORY_FULLSCREEN_AT` at `:155-177`, cursor hide) |
| `victory-gpu` | D3D12.X → host D3D12 | `host.rs` (11,741 lines: `create()` `:980`, device and wave detection `:1066-1077`, adapter log `:1101-1112`, `vram_keep` `:168-183`, meter `:9466+`, `present` `:9888`); `draw.rs`; `descriptor/host.rs` (heap sizing `probe_view_limit` `:1756`); `shadow.rs` (host copies of title memory, card limits `:219-255`); `watch.rs` (write watch and guards; class 7 `:2343-2393`; section watch `:730`); `pipeline/make.rs` (workers, compute budget `:517`, compiler guard `:312`, Wine watch `:991`, `:1061`); `pipeline/library.rs` (`:462-480` null library); `indirect.rs` (clamps; `narrow()` `:450`; `amd()` `:279`); `inplace.rs`, `port.rs`, `port_cbv.rs`, `port_descriptors.rs`, `port_journal.rs`, `port_rt.rs` (renderer ports); `wc.rs` (`WC_NO_BACK`); `framegen.rs` (diag); `residency.rs`; `texstore.rs`; `compose.rs` (planes); `critical.rs`; `copystat.rs` (diag); `host/panel.rs` (HUD) |
| `victory-shader` | console GFX10 shader → DXIL | `ir.rs:132 build`; `structure.rs`; `emit/mod.rs:475 translate`; `emit/lower.rs` (wave decisions `:1903-2015`, host settings that key the cache `:1539`); `emit/bitcode.rs:522 single_latches` (new); `emit/halves.rs` (new, face fix) |
| `victory-formats` | texture formats, codecs | new: `swf.rs`, `zlib_exact.rs`, `bc7.rs` (all for glyphs) |
| `victory-game` | title-specific | new: `prompt_glyphs.rs`, `settings_diagram.rs` |
| `tests/fixtures/wine-bench` | new: a micro-benchmark of Win32 memory calls under Wine | |

**End to end, under Wine** (scripts/linux/run.sh:76-77):

1. `gamescope … -- $PROTON_DIR/files/bin/wine ./victory.exe run "$TITLE_EXE" --execute --console series-x`.
2. **Load.** `victory-loader` maps the title's PE (`prepare.rs:44`) and resolves imports: our `victory-hle` modules
   first, then host DLLs allowed by `HostPolicy`, then stubs (docs/architecture.md:48-58). For the known build it
   applies byte-checked code patches: the watchdog (`3780e16a`), the frame-rate target (`frame_rate.rs`), the output
   size (`resolution.rs`), and port-2 descriptor sites (`descriptor_sites.rs`).
3. **HLE.** The title runs natively as x86-64. Memory goes through `xmem`: physical pages become pagefile-backed
   sections. Under Wine those are wineserver memfds, committed whole (`xmem.rs:1104-1113`). Pages are shown per 64 KiB
   view, by `wine_map`'s direct `mmap` when available (`wine_map.rs:405-427`). Files go through `files`/`dstorage`;
   input through `gameinput` → XInput; audio through XMA/DSP.
4. **D3D12.X.** `D3D12XboxCreateDevice` (`victory-hle/src/modules/d3d12x.rs:14,106`) creates the `victory-gpu`
   device. The title's lists are written down and translated by 8 threads (`VICTORY_THIN`, `list/thin.rs:58`). One
   submitting thread (the "lane") prepares each submission. It:
   - asks the write watch and the guards what the CPU wrote (`watch.rs`);
   - refreshes host copies (`shadow.rs`), in the PC's memory or in the card's;
   - mirrors descriptor records into host heaps (`descriptor/host.rs`);
   - clamps indirect arguments (`indirect.rs`);
   - uploads and detiles textures (`texture.rs`);
   - submits to vkd3d-proton's queue (`queue.rs:572`).
   After the GPU runs, what shaders wrote is compared and copied back into title memory (`land.rs`, `shadow.rs`).
5. **Shaders.** When the title creates a pipeline, `victory_shader::emit::translate` turns GFX10 code into DXIL. The
   result is cached under `TRANSLATOR_VERSION` plus `host_settings()` (`lower.rs:1539-1547`: max wave, view heap
   limit, raw-twin start, RDNA float bits, raw typed loads). Pipeline workers make host PSOs (`pipeline/make.rs`).
   Under Wine that means vkd3d-proton's dxil-spirv → SPIR-V → the driver compiler. A D3D12 pipeline library is kept
   across runs (`pipeline/library.rs`).
6. **Present.** Host swap chain (`host.rs:9888`). The DXGI is DXVK's, with vkd3d-proton's swapchain. Optional extras:
   two-plane compose, FSR 4K, FSR FG (diag), and the panel overlay. gamescope composites.

---

## 3. What this fork changes vs its base

Grouped by feature. "Default" is the code default; settings.sh may override it.

### 3.1 Linux / Wine / Proton (generic)

1. **Direct host mmap of title pages (`VICTORY_WINE_MAP`).**
   - Files: `crates/victory-hle/src/modules/wine_map.rs` (new, 653 lines); `xmem.rs` (`hide`/`show`); `victory_gpu::title_view_space`. Commit `94530f03` (borntofrag).
   - Mechanism: under Wine the title's per-64 KiB `MapViewOfFile3`/`UnmapViewOfFile2` calls are replaced. Over a plain
     reservation, the section's memfd (fd from `wine_server_handle_to_fd`) is mapped with libc's `mmap`
     (`MAP_SHARED|MAP_FIXED`), then committed through Wine to fix its bookkeeping (`wine_map.rs:405-427`). Removal is
     `MEM_DECOMMIT` (`:487-492`).
   - How libc's `mmap` is found: Wine's syscall user dispatch rejects raw syscalls from our code, so libc's `mmap` and
     `close` are located by parsing `/proc/<pid>/maps` and the ELF dynsym table (`:275-322`). The pid is found via a
     marker file mapping, because `/proc/self` is wineserver (`:124-189`).
   - A probe checks read, write, protect and unmap at start (`:327-397`), with fallback to views.
   - Why: wineserver walks its linked list of views on every map/unmap while ntdll's `virtual_mutex` is held. That
     lock also serialises every fault, `VirtualProtect`, `VirtualQuery` and `GetWriteWatch`.
   - Claimed: 768 → 13 ms per second in mapping calls; 441 → 287 ms per frame alone; 47.9 ms together with #2
     [docs-only, linux-wine-pr440.md:40-112].
   - Default: on under Wine. Knob: `VICTORY_WINE_MAP=0`.
   - Risk: a fragile, clever hack (it calls libc from PE code). It is GPU-neutral, so it helps NVIDIA equally. It is
     incompatible with Belobug#478, which was reverted for that reason (see 6).
2. **Pipeline worker watch (`VICTORY_PIPELINE_WATCH`, `VICTORY_PIPELINE_STACK_MB`).**
   - Files: `pipeline/make.rs:911-915`, `:991` `watch_ended`, `:1061`. Commit `17061a2c`.
   - Mechanism: Wine silently ends a thread whose stack overflowed. The watch thread sees a worker die, gives up its
     pipeline (its draws are dropped) and starts a replacement.
   - Why: six shadow-ray compute programs overflowed dxil-spirv's stack, and every frame waited 500 ms for them.
   - Claimed: 287 → 47.9 ms [docs-only, pr440.md:114-147].
   - Default: on under Wine.
   - Risk: low. GPU-neutral.
3. **Single loop latch (`VICTORY_SINGLE_LATCH`).**
   - Files: `victory-shader/src/emit/bitcode.rs:522` `single_latches`; `emit/mod.rs:204-231`. Commit `43e29081`.
   - Mechanism: in programs that read lanes (`WaveReadLaneAt`/`QuadReadLaneAt`), loops with several back edges get
     one latch before the DXIL is written.
   - Why: dxil-spirv `114e664e` recursed forever in `find_common_dominator` from `flatten_subgroup_shuffles`. That hit
     41 compute programs, the title's traced shadows among them. Another 583 pixel programs came out with different
     SPIR-V. dxil-spirv `694cc674` and later (master `b540c8a2`) fix it.
   - Claimed: lamps' light back; brightness 17.7 → 26.8 [docs-only, pr440.md:149-189].
   - Default: on under Wine (bits 3), off on Windows. Knob: `VICTORY_SINGLE_LATCH=0|1|2|3`.
   - The shader cache keys on it, so the first Wine run re-translates everything (about 89 s with
     `translate --warm all --jobs 20`). GPU-neutral: dxil-spirv runs on the CPU. Redundant with a new enough
     vkd3d-proton.
4. **Pipeline library under vkd3d-proton (`VICTORY_LIBRARY_NULL`).**
   - Files: `pipeline/library.rs:462-480`. Commits `7de928a6` (sil-kong) and `efe2fe1f`.
   - Mechanism: an empty library is created with a null pointer, because vkd3d-proton refuses a zero-length blob at a
     non-null address.
   - Claimed: the second run loads the library, starts 1,776 pipelines during loading and drops 7 first uses instead
     of 400-630 [docs-only, pr440.md:339-349].
   - Default: on under Wine.
   - nv/main has an equivalent, `nv:d9377769` (Gilles). Pick one.
5. **Compute first-use budget (`VICTORY_COMPUTE_WAIT_MS`).**
   - Files: `pipeline/make.rs:496-527`. Commits `d9ee5f2f`, `1bf01b56`.
   - Mechanism: the first use of a compute pass waits up to 500 ms under Wine for its pipeline, outside the frame's
     shared budget, and its pipeline is made first.
   - Why: one-shot passes such as the face-deformer table fill were dropped on a cold cache, so people other than the
     heroine had no head (root cause in pr440.md:289-338).
   - Default: 500 under Wine, 0 on Windows. A 10 s value froze cold starts.
   - GPU-neutral.
6. **Belobug#478 reverted (`f9eae87d`).** The "write guard makes only view memory read-only" change breaks with
   `WINE_MAP`: pages look private, are never guarded, and are copied every frame (8-10 GB, 1.2-1.6 s per frame)
   [docs-only, historical linux-wine.md]. **Merge hazard:** if another fork carries #478, it conflicts with `WINE_MAP`.
7. **Class-7 placeholder detection.**
   - Files: `watch.rs:2343-2393`. Commit `fa54da36` (from avatarmanz#200).
   - Mechanism: Wine returns `STATUS_INVALID_INFO_CLASS` for `NtQueryVirtualMemory` class 7. A private, reserved,
     `PAGE_NOACCESS` block is then taken as a placeholder.
   - Claimed: 13-23k `VirtualQuery` calls per frame are avoided; preparing 38-42 → 24-28 ms (reported on a 9070 XT)
     [docs-only].
   - Default: automatic.
8. **Our own memcpy/memmove.**
   - Files: `apps/victory/src/memcpy.rs`. Commit `33ca7a18`.
   - Mechanism: `#[no_mangle]` `memcpy`/`memmove` in the exe. Under Wine they are `rep movsb`; otherwise they forward
     to vcruntime140's.
   - Why: the claim is that Wine's ntdll memcpy is a byte loop, measured at 8 % of the submitting thread [docs-only].
   - Default: on under Wine. Knob: `VICTORY_OWN_MEMCPY=0`.
   - Risk: low. It has unit tests (`memcpy.rs:146-180`).
9. **Clamp waits as enhanced barriers (`VICTORY_CLAMP_SYNC`).**
   - Files: `indirect.rs:421-471`. Commit `ad0846c0`.
   - Mechanism: under Wine, the clamp's two "all prior UAV" barriers become `ID3D12GraphicsCommandList7::Barrier`
     calls that name COMPUTE → EXECUTE_INDIRECT.
   - Why: vkd3d-proton turns a resource-less UAV barrier into an all-stages barrier, and RADV drains the GPU twice per
     clamp.
   - Claimed: 56.4 → 34.0 ms with 1,360 lone clamps per frame; no change at 170 clamps [docs-only, pr440.md:530-560].
   - Default: on under Wine.
   - NVIDIA: vkd3d-proton emits the same wide barrier on NVIDIA, so a gain is plausible but not measured [unverified].
     The replay records these barriers as global barriers (docs/replay.md).
10. **Frame recorder under Wine.** `replay/record.rs:1931`, commit `f4bfa5b9`. vkd3d-proton recognises its own lists
    by vtable, so the lists are submitted with their own vtables and the shims are restored afterwards. Diagnostics
    only. GPU-neutral.
11. **Stack walks and profiler under Wine.** `victory-loader/src/stacks.rs:176-196` `scan_into`, commit `6e49fd63`,
    and `acbeb30b` (memory checked before read). `RtlVirtualUnwind` on another thread faults in Wine, so a heuristic
    scan of stack words is used instead. Diagnostics only.
12. **Kernel write-watch for section views (`VICTORY_SECTION_WATCH`).**
    - Files: `watch.rs:714-800`. Commits `afdcfc2b`, `8d40b38d`.
    - Mechanism: a probe checks whether `GetWriteWatch` answers for section views. That needs an ntdll patch
      (`WINE_SECTION_WRITEWATCH=1`, "branch section-writewatch of our Proton Wine worktree").
    - **The patch is not in `patches/`.** Without it the probe fails and the guards are used as before.
    - Aimed at 40.7 ms of guard waits plus 17.3 ms of protection changes per frame (run 94). Gain not reported.
    - Knob: `=0` off.
13. **Host file cache for read-only opens (`VICTORY_FILE_CACHE`).** `files.rs:290-300`, commit `422b924c`.
    `FILE_FLAG_NO_BUFFERING` is stripped for plain `GENERIC_READ` opens. Claimed: launch to logo 34-37 → 21-23 s on an
    RTX 2070S on Windows [docs-only]. Default on. The effect under Wine is unknown. It raises OS page-cache use, not
    process RSS.
14. **Launch and window helpers.**
    - Linux launchers: `scripts/play.sh` (Proton's wine without gamescope; copies Proton's vkd3d-proton and DXVK DLLs
      into the prefix) and `scripts/play-1080p.sh` (borntofrag); `scripts/linux/{build-xwin,run,run-logged,settings,memwatch}.sh`
      (Anoyarou, `77550a5c`, `1e949081`).
    - `VICTORY_FULLSCREEN_AT` (`lifecycle.rs:155-177`) places a borderless window on a chosen monitor (play.sh maps
      `VICTORY_SCREEN` to it via xrandr).
15. **Frame pacing helpers.**
    - `VICTORY_FRAME_INTERVAL_DRAWS` (`frame.rs:56-70`, `8778b550`): the 60 fps interval applies only after frames of
      ≥ n draws, so intro videos made for 30 fps do not double frames.
    - `VICTORY_JOIN_PARTS_DRAWS` (`host.rs:3350-3365`, `25d81d06`): join submissions only in world frames, which stops
      intro video frames going back and forth.
    - Both are generic.
16. **`tests/fixtures/wine-bench`.** A micro-benchmark of Wine memory calls (pr440.md:880-905 table).

### 3.2 vkd3d-proton / dxil-spirv / host-memory-import specific

17. **Renderer port 1 under Wine.**
    - Files: `port.rs:139-344`, `inplace.rs:703-900`, `xmem.rs:695-840`. Commits `1be9bdaa`, `50fb83f5`, `ee279219`.
    - What port 1 is: the title's 185 MB 32-bit graphics heap is opened as a host heap
      (`OpenExistingHeapFromAddress`) and used in place (`port.rs:1-49`).
    - What goes wrong: vkd3d-proton imports via `VK_EXT_external_memory_host`. On RADV the import of a section view
      fails, vkd3d-proton silently allocates its own memory, and the picture is black (pr440.md:193-236).
    - Three paths:
      - **(a) Home** (`VICTORY_PORT_HOME`, default on under Wine when port 1 is on and `PORT_SECTION` is not set). The
        pages are shown as private anonymous memory, made one VMA by `whole_home` (`xmem.rs:772`), because amdgpu
        userptr needs a single anonymous mapping. A probe asks the card what it reads; after 4 tries the stretch is
        given up (`port.rs:304-343`).
      - **(b) View** (Windows path): used if `view_is_shared` (`inplace.rs:786-830`) finds the card reads a view's bytes.
      - **(c) Section** (`VICTORY_PORT_SECTION=1`): `OpenExistingHeapFromFileMapping` on the section itself, which
        needs `patches/wine` + `patches/vkd3d-proton` (dma-buf via udmabuf). There is a probe
        (`inplace.rs:834` `section_import_shared`).
    - Claimed on the 9070 XT, clothes shop: port 1 off 58.0 ms; home/userptr 150+ ms; dma-buf 66 ms; dma-buf plus
      `ORDER_BATCH` 50.6 ms. The cause of the slowness: amdgpu walks userptr pages at every CS, 1.6 ms × 700 per
      second, holding `mmap_lock` [docs-only, historical linux-wine.md "Port 1 as a dma-buf"].
    - Default: port 1 off in code; on in settings.sh (`:39`).
    - **NVIDIA:** the per-CS userptr walk is an amdgpu behaviour. I believe NVIDIA pins imported host memory once
      [unverified]. Path (b) or (a) may simply work on NVIDIA without patches. The log line "a host heap opened on a
      view of a section: whether the card reads the view's bytes there shared=…" (`inplace.rs:817`) answers it.
      Whether NVIDIA's `VK_EXT_external_memory_dma_buf` accepts a udmabuf for path (c) is unknown.
18. **Wine and vkd3d-proton patches** (`patches/`, commit `518c1724`, 2026-11-28). They are read in full in 4.1.
19. **The getDimensions value is not reused** (`victory-shader/src/emit/bitcode/opt.rs`, `f9623872`).
    - Why: AMD's Windows compiler (amdxc64 32.0.32029.2010, RDNA4) crashed on 29 `CS_RaytracingResolve` pipelines.
    - It is global and ungated, and changes 312 translations (`TRANSLATOR_VERSION` bump). Neutral for NVIDIA.
20. **Compiler crash guard (`VICTORY_COMPILER_GUARD`).**
    - Files: `pipeline/make.rs:243-345`, `81ebb7bd`.
    - Mechanism: a vectored exception handler catches access violations at addresses below 0x10000 inside a worker's
      compile. The worker is parked forever, and the key goes to warm-bad.txt so it is skipped next time.
    - Default on. Vendor-neutral safety net. Motivated by AMD's Windows driver. On NVIDIA under Proton an illegal
      instruction in `libnvidia-gpucomp` was seen in nv's doc (`nv:docs/linux-proton.md`). That is code 0xc000001d, so
      this guard (AV only) would **not** catch it [code-verified make.rs:347-350].

### 3.3 Shader correctness (vendor-neutral unless noted)

21. **Faces move.**
    - Commit `9274523f` (+ `crates/victory-shader/src/emit/halves.rs`, `lower.rs:1546-1565`).
    - Three parts: avatarmanz#114 (d16 accesses look at the view kind); fxceless#927 half views (an unsigned twin view
      for 16-bit buffers); Beqren's `VICTORY_RAW_TYPED_LOADS` (on).
    - Why: mouths stayed shut and eyes were flat patches. On RADV, a typed load after a barrier saw stale data.
    - Claimed: mouths move, no frame cost [docs-only, user-verified run 46].
    - Default on. Translator and cache format change.
    - Where the pieces are elsewhere: the old line (megafork `6a31e431`) already has the fxceless#927 part, with a
      byte-identical `halves.rs` from `nv:77e13a97` and 57 `half_views` hits. It has neither #114's part nor
      `raw_typed_loads`. nv/main (foxhound) has none of it (0 hits); it has its own face work instead (`nv:d4d71935`
      face-relocation wave32 port, `nv:9eb44fa6` "face programs keep shared memory past their header size").
22. **Early depth from DB_SHADER_CONTROL (`79c51e05`, on by default here, translator version 2).** nv/main has its own
    version, **off by default**: `VICTORY_EARLY_DEPTH=1`, `nv:41b4a056`, nv:emit/mod.rs:167-221. Not on the old line.
23. **Killed lanes continue with their live quad / s_wqm (`d8d7473e`, `2c5625dc`, `d7bab7e2`).** **Not in nv/main.**
    `Atom::Quad` exists in the base; this fix adds to it. `d8d7473e` cherry-picks cleanly onto nv/main and onto the old
    line, with a real +69/−4 diff [verified by git merge-tree in a scratch mirror].
24. **`VICTORY_TWIN_EXACT`** (`descriptor/host.rs:4253-4268`, `e5efd8c0`). The raw twin of a buffer view that is not
    16-byte aligned now starts at the view's own dword instead of being a null view. Claimed: plant pop-in fixed
    [docs-only, run 59]. Only relevant when raw twins exist (heap ≥ 2^22, see 4.2). nv has its own version, "Raw twins
    of views off dwords are moved there too, not null", on both lines: `nv:2eb7d0c0` on the old line and `nv:6fa0bbe0`
    on foxhound (nv:descriptor/host.rs:5084).
25. **MTrv0 ports:**
    - `VICTORY_STALE_TEXTURES` (`7b9bd6fc`): black flags, walls and clothes.
    - `VICTORY_TABLED_LEVELS` (`72ad3345`): noise on faces and arms.
    - `VICTORY_ROOT_REACH_KB` (`469403d4`): black vehicle paint.
    - Descriptor slabs (`ad1aad3e`).
    - All default on. Each commit says "Untested", but docs/linux-wine.md:62-64 tells users to leave them unset
      (i.e. on) [docs-only].
26. **From VIctory-NVIDIA:** #996 mesh (X,1,1) (`9c9a05de`; terrain black squares) and #1183 small UAV textures
    (`f7d19879`, `VICTORY_UNORDERED_NOW_KB`).
27. **Other fixes:**
    - Live textures (`dfb6e021`, TV and phone video).
    - Null CBV replaces stale descriptors (`04f30e8d`).
    - Placed-texture UAV writes land on the title's resource (`70581641`, #97).
    - DSP convolution (`7a0ccf2c`): phone, TV and radio audio.
    - Saves (`558f3ef6`).
28. **Wave32 (NVIDIA) lowering fixes.**
    - Commits:
      - `ad0f9dda` (LDS flag regions, `lower.rs:1192` `lds_flag_region`, `VICTORY_LDS_FLAGS`);
      - `06fe22a7` (builder programs' partial groups on 32-lane hosts);
      - `4fd34fdd` (tiled cascade shadows; `ir.rs` `far_jump_to_end`, `early_out_continuation`);
      - `431cab5d` + `7bf91de4` + `7348b80a` + `abbbd6b0` + `368293ec` (`lane_uniform`/`wave_tid` proof for
        `v_readfirstlane` across two host waves);
      - `25025d2f`, `06d64659` (tests);
      - `b68e65e0` (structured views without twins: "native NVIDIA descriptor heaps").
    - The claim from 431cab5d: the RT structure builder "could not run on NVIDIA at all (issue #4)". With the fix,
      compute 2,718 → 2,721 of 2,734 translate on `VICTORY_HOST_WAVE=32`, checked on an RTX 5070 Ti, driver 621.40
      [docs-only].
    - **Not exercised by this fork's own runs** (RDNA reports WaveLaneCountMax 64).
    - nv/main lacks `lds_flag_region`, `wave_tid`, `far_jump_to_end` and `memory_guard`, but has an older
      `lane_uniform` [code-verified git grep]. **TAKE for NVIDIA** after checking overlap with nv's own wave32 work
      (`nv:4f497097`, `nv:075785eb`, `nv:2b028ead`, …).

### 3.4 Performance features (mostly from avatarmanz and Belobug; GPU-neutral)

29. **`VICTORY_WC_NO_BACK`** (`wc.rs:44-70`, Belobug#477, 7 commits `56a42622`..`d81130d6`). Shader writes into title
    memory marked write-combined (console bit 0x400) are not snapshotted, compared or copied back. Claimed: copy-back
    27 → 13 ms; 67 → 59-61 ms standing [docs-only]. Code default off; settings.sh on. nv/main has it.
30. **`VICTORY_CARD_BUFFERS_MIN_KB=64`, `_MB=4096`** (`shadow.rs:219-255`; Belobug#546 settings `bf473523`). Every
    title buffer from 64 KiB up keeps its host copy in VRAM. Code defaults scale with the VRAM budget: ≤12 GiB → 16 MiB
    min and 512 MiB max; 16 GB → 4 MiB and 2 GiB; ≥20 GiB → 1 MiB and up to 8 GiB (`shadow.rs:213-218`). Claimed: 59-60
    → 57-59 ms on the 9070 XT, about 14/16 GiB VRAM; 31.2 → 27.4 ms on the 7900 GRE [docs-only]. **This is a RAM ↔ VRAM
    trade**, and an RTX 5090 (32 GB) has room for it.
31. **Renderer port 1 ordering:** `VICTORY_PORT_CONSTANTS_ORDER` (on), `_ALONE`, `_BATCH`
    (`draw.rs:326-381`, `7ab13ed4`, `240374a6` #438). Indirect executions whose arguments live in port-1 memory are
    clamped right before they run; `_BATCH` clamps a run of them in one pass. Claimed: #438 68 → 40 ms on a 7900 XTX
    under Windows, but "slower on an RTX 5090 under Proton" [docs-only]. On the 9070 XT with dma-buf: GPU wait
    11-12 → 0 ms. **For NVIDIA, A/B it.**
32. **Renderer ports 2, 5, 6, 7, RT** (`port_descriptors.rs`, `port_cbv.rs`, `port_journal.rs`, `port_rt.rs`;
    `VICTORY_PORT_*`, all off). Under Wine on RADV: 6 and 7 gave plastic or waxy skin; 2 and 5 gave no gain on the
    9070 XT (settings.sh:41-45). On the 7900 GRE, `play-1080p.sh` uses 1, 2 and 5 (27-28 ms).
33. **Frame-rate unlock** (`VICTORY_FRAME_INTERVAL_MS`, `frame.rs:35-47` + `victory-loader/src/frame_rate.rs` title
    patch). In nv/main. Output size and render scale (`VICTORY_OUTPUT`, `VICTORY_RENDER_SCALE`, `VICTORY_UPSCALER`,
    `resolution.rs`), byte-checked title patches; `VICTORY_OUTPUT=1920x1080` 47.9 → 39.2 ms on the 7900 GRE
    [docs-only]. Not in nv/main.
34. **Heap-record and copy work:**
    - `VICTORY_SYNC_IN_PLACE` (on), `SPANS_QUICK`, `SYNC_FINE`, `UNDER_FUSED`, `UP_QUEUE`, `SEND_OWN`, `JOIN_BARRIERS`,
      `METER_THREAD`, `LANE_CORE`, `CACHE_CORES` (X3D: big-cache CCD), `SHOW_NEW_LATER`, `POOL_SMALL`, prelude
      uploads (`5d6bd841`), prelude pool (`c59a616e`), VIctory-Fast watch shards (`b109dc24`).
    - In nv/main already: `SYNC_IN_PLACE`, `SPANS_QUICK`, `SYNC_FINE`, `SHOW_NEW_LATER`, `POOL_SMALL`, `PRELUDE_POOL`,
      `CACHE_CORES`, `FRAME_INTERVAL_MS`, `PORT_CONSTANTS` (from the codec_d and readmet3xt-lab merges) [code-verified
      switch diff].

### 3.5 Picture and upscaling features

35. **Ambient stand-in tuning:** `VICTORY_AMBIENT_SETTLE` (time-based), `AMBIENT_REFLECT` (#314), `AMBIENT_RT` band,
    magenta filter (`81ebb7bd` ambient.rs). The RAZDA4A values are in settings.sh:22. GPU-neutral.
36. **FSR 4.1.2 / 3.1 through the FidelityFX SDK DLL** (`victory-hle/src/modules/fidelityfx.rs`,
    `apps/victory/src/fsr_4k.rs`; `cd8dfc06`, `2a8eed9b`; `VICTORY_FSR_4K`). FSR 4 needs AMD's `amdxcffx64.dll` plus
    `FSR4_UPGRADE=1` with Proton's `amdxc64` (run.sh:52-60). **On NVIDIA only the FSR 3.1 fallback could work
    [unverified].** nv/main has a Streamline/DLSS path instead.
37. **FSR frame generation** (`framegen.rs`, `framegen/camera.rs`; `VICTORY_FIDELITYFX_FRAMEGEN=1`, `VICTORY_FG_*`).
    Compiled only with the `diagnostics` feature (`victory-gpu/src/lib.rs:43-44`). Flickers at a 17 fps base [docs-only].
38. **Two-plane compose** (`compose.rs`, `VICTORY_PLANES`, on).

### 3.6 Input, prompts, tooling

39. **KBM action-style mapping** (`VICTORY_KBM_ACTION`, mouse look F2/~, `VICTORY_MOUSE_SENS`/`_INVERT_Y`;
    `gameinput.rs:83-140`, `:1480+`; `ad0e5d5f`, `94606706`, `c485827b`). Opt-in.
40. **PlayStation prompts** (`victory glyphs` + `VICTORY_FILE_PATCH`): see 4.3.
41. **Replay and diagnostics additions:** enhanced barriers recorded; other queues recorded; `--reads`, `--images`,
    `--poke`, `--fill`; `VICTORY_REPLAY_HEAP_MB`; critical path; RT stamps; memory categories; WC stats and census; GPU
    timing by list kind. See section 11.
42. **CI.** Clippy and tests on windows-latest for push and PR (`.github/workflows/ci.yml`). xtask checks every
    `VICTORY_*` named in Markdown is read by code (`xtask/src/switches.rs`, `d792ebd4`). Shell scripts are not covered
    (see section 6).

---

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton

**Confirmed: Wine/Proton plus vkd3d-proton is the route.** The program is a Windows PE built for
`x86_64-pc-windows-msvc` (rust-toolchain.toml:3, scripts/linux/build-xwin.sh:21). Under Wine it is detected by ntdll's
`wine_get_version` export (`xmem.rs:38-49`, `pipeline/make.rs:898-904`, `emit/mod.rs:243-256`, `stacks.rs:188-196`,
`memcpy.rs:44-47`). Every Wine-specific path is gated on that.

**Build from Linux** (verified against the scripts; I did not run anything):
```bash
# Arch: pacman -S rustup clang lld llvm ; rustup-init ; cargo install cargo-xwin
cp victory.example.toml victory.toml   # game_dir etc. Paths outside the repo. Under Wine use Z:\... paths,
                                       # or VICTORY_GAME_DIR / VICTORY_CACHE_DIR / VICTORY_DATA_DIR
scripts/linux/build-xwin.sh --diag --deploy-dir ~/Games/victory
#   = cargo xwin build --profile diag --features diagnostics --target x86_64-pc-windows-msvc -p victory
#   checks for cargo, cargo-xwin, lld-link, llvm-lib, clang-cl and .victory-root (build-xwin.sh:48-63)
#   toolchain 1.98.1 pinned (rust-toolchain.toml); cargo-xwin downloads the MSVC CRT and Windows SDK (Microsoft licence)
#   release build: scripts/linux/build-xwin.sh   (profile.release: thin LTO, codegen-units 1; Cargo.toml:76-86)
```
The measured runs all used the **diag** build. Frame generation, the panel, the replay recorder, `VICTORY_AB` and
copystat need it (lib.rs gates). The diag build costs some CPU; `GetThreadTimes` calls were 4.2 % of the submitting
thread [docs-only, pr440.md:595-600].

**What must sit next to victory.exe or in the prefix** (docs/linux-wine.md:8-21):
- Microsoft's 64-bit `d3dcompiler_47.dll`. The layer compiles helper HLSL at runtime with `D3DCompile`
  (`compose.rs:62`, `descriptor/host.rs:7063`, `host.rs:1587`). Wine's builtin refuses them (E5005), which drops every
  indirect draw (run.sh:36, :42-44).
- A vkd3d-proton `d3d12core.dll` built with dxil-spirv ≥ `694cc674`, if Proton's is older. With
  `d3d12core=n,b`, Wine loads it from the exe's folder first.
- Optional, AMD-motivated: the patched `win32u.so` and `wineserver` (patches/wine) and a patched `d3d12core.dll`
  (patches/vkd3d-proton) for `VICTORY_PORT_SECTION`. Needs `/dev/udmabuf` with read-write access for the user
  (patches/README.md:10-12).
- Recommended: a wineserver with the view-tree patch (Wine bug 60868, CachyOS/wine-cachyos#50). Run 57 vs 58 gave
  164 vs 81 ms [docs-only]. **But note** that comparison was made before `WINE_MAP` was merged (`725c5803` predates
  `53327b0a`). The pr440 runs used stock Proton Experimental with `WINE_MAP` and reached 27-48 ms. Whether the
  view-tree patch still matters with `WINE_MAP` on is not measured (Open questions).

**Launch** (scripts/linux/run.sh, run-logged.sh):
```bash
TITLE_EXE=/path/the title's exe PROTON_DIR="$HOME/.steam/steam/steamapps/common/Proton - Experimental" \
WINEPREFIX=~/Games/victory-prefix VICTORY_DIR=~/Games/victory scripts/linux/run-logged.sh play
# → exports settings.sh, then:
#   WINEDEBUG=-all
#   WINEDLLOVERRIDES="d3d12,d3d12core,dxgi,d3d11,d3d10core=n,b;d3dcompiler_47=n;wintab32=d"
#   VKD3D_CONFIG=ignore_shared_fence,descriptor_heap      # RADV faulted at world load without descriptor_heap; "needs ReBAR"
#   RADV_EXPERIMENTAL=transfer_queue                      # AMD only
#   SDL_JOYSTICK_HIDAPI=1 PROTON_DISABLE_HIDRAW=1         # controllers through SDL
#   [VICTORY_FSR_4K=performance → FSR4_UPGRADE=1, VICTORY_FIDELITYFX_DIR=Z:\...\fidelityfx, gamescope 3840x2160 → 1600x900]
#   run-logged.sh adds VICTORY_PANEL=1, VICTORY_STEP_OVER=63966f,5149aec, memwatch.sh
#   gamescope -w 1600 -h 900 -W .. -H .. -S fit [-b|-f] -- "$PROTON_DIR/files/bin/wine" ./victory.exe run "$TITLE_EXE" --execute --console series-x
```
scripts/play.sh is the alternative. It runs without gamescope, copies Proton's `vkd3d-proton/{d3d12,d3d12core}.dll`
and DXVK's `dxgi.dll` into the prefix's system32 (play.sh:91-98), sets `VKD3D_SHADER_CACHE_PATH` (:110), and uses
`VICTORY_FULLSCREEN=1` borderless. Its prewarm is `scripts/play.sh --cmd translate --warm all --jobs 20`.

**What to change for NVIDIA (proprietary driver).** None of this is tested in this repo.
1. Drop `RADV_EXPERIMENTAL`. It is inert on NVIDIA.
2. `VKD3D_CONFIG`: try `descriptor_heap` both on and off. Read the log line "host view heaps hold N views;
   raw_twins=…" (`descriptor/host.rs:1786-1798`). The layer wants a 2^22 shader-visible heap for raw twins, else
   2^21, else 1,000,000 (`:1729-1741`). On NVIDIA it may land on 1,000,000 without twins, which is the
   NVIDIA-on-Windows case nv/main handles with its dynamic-slots work [unverified for vkd3d-proton].
3. `VICTORY_PORT_CONSTANTS`: start at 0. Then try 1 with `VICTORY_PORT_HOME=0` (view path) and with the default home
   path, and read the probe lines (`inplace.rs:817`, `port.rs:318`). Use `PORT_SECTION` and the patches only if those
   fail. Try `PORT_CONSTANTS_ORDER_BATCH` both ways (reported slower on a 5090).
4. DLSS. This fork has none (`grep -ri dlss/nvapi/streamline` finds nothing). nv/main has `streamline.rs`. On Linux,
   DLSS needs dxvk-nvapi (`nvapi64.dll` in the prefix), `DXVK_ENABLE_NVAPI=1`, and NVIDIA's `nvngx.dll`/`_nvngx.dll`
   in the prefix's system32. The `proton` script does this when `PROTON_ENABLE_NVAPI=1`. **run.sh and play.sh bypass
   the proton script** (they exec `$PROTON_DIR/files/bin/wine`), so PROTON_* script options are not applied. Use
   umu-launcher or `proton run`, as nv:docs/linux-proton.md does, or do those steps by hand [unverified: assumes
   PROTON_ENABLE_NVAPI is handled by the script, not by Wine].
5. Vendor ID. Without NVAPI enabled through Proton, DXVK's dxgi reports NVIDIA as AMD (`dxgi.hideNvidiaGpu`, Auto)
   [verified in DXVK's dxvk.conf; see 4.2]. Here that makes `indirect::amd()` true, which allows indirect dispatches
   up to 2^20 groups (`indirect.rs:273-288`). In nv/main it would switch off NVIDIA-gated paths. Check the
   `host D3D12 adapter vendor=` log line (`host.rs:1106-1112`). Set `DXVK_ENABLE_NVAPI=1`, or `dxgi.hideNvidiaGpu =
   False` in dxvk.conf, or detect the vendor from the D3D12 device or Vulkan instead.
6. gamescope on NVIDIA is optional. play.sh's borderless path avoids it.
7. Driver shader cache. Set `__GL_SHADER_DISK_CACHE_SIZE` large and `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`, plus a
   persistent `VKD3D_SHADER_CACHE_PATH` [unverified, general knowledge; not in repo].
8. FSR 4.1.2 is not available. Keep `VICTORY_FSR_4K` unset, or use the FSR 3.1 fallback (`2a8eed9b`), or nv/main's
   DLSS.
9. Keep `SDL_JOYSTICK_HIDAPI=1 PROTON_DISABLE_HIDRAW=1` for the DualSense (4.3).

**patches/, read in full:**
- **wine/0001** (147 lines, Anoyarou, after LeanWasTaken a25f6ad and 9b6b938).
  - `server/mapping.c`: `memfd_create("wine-mapping", MFD_EXEC | MFD_ALLOW_SEALING)`, so section memfds can be sealed.
  - `dlls/win32u/vulkan.c`: a new `section_dma_buf()` is tried in `win32u_vkAllocateMemory` for a win32 handle import
    without a name, ahead of the D3DKMT path. It gets the fd with `wine_server_handle_to_fd`, keeps only memfds
    (`F_GET_SEALS`), adds `F_SEAL_SHRINK`, calls `ioctl(/dev/udmabuf, UDMABUF_CREATE)` and imports the result as
    `VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT`.
  - Why: a heap opened on an address is an amdgpu userptr, walked at every CS. A dma-buf is mapped once.
  - NVIDIA: only useful if (i) port 1 needs it there and (ii) NVIDIA accepts a udmabuf dma-buf import. Both unknown.
- **wine/0002** (60 lines). Enables `VK_EXT_external_memory_dma_buf` on the host device when the physical device has
  it. Before, win32u only enabled `VK_KHR_external_memory_fd`, so 0001 never ran (runs 110-112). It also adds WARN
  lines.
- **vkd3d-proton/0001** (160 lines, LeanWasTaken e691b2d "[PATCH 1/3]"; only 1 of 3 is shipped).
  `d3d12_device_OpenExistingHeapFromFileMapping` now first calls `d3d12_heap_create_imported` with
  `VkImportMemoryWin32HandleInfoKHR(OPAQUE_WIN32, handle)`, a CUSTOM L0 write-back heap of `RegionSize`. It falls back
  to the old map-view-then-OpenExistingHeapFromAddress path. It adds a `pNext` field through
  `vkd3d_allocate_heap_memory_info`. Built against vkd3d-proton `4522cc1a` (3.1).
- **dxil-spirv: no patch.** The fix is upstream `694cc674`. Rebuild vkd3d-proton with dxil-spirv ≥ that (README uses
  `b540c8a2`).
- **Not shipped but referenced:** the ntdll `section-writewatch` patch (watch.rs:714-723). Also, docs/linux-wine.md:13
  says to build `ntdll.so`, yet neither Wine patch touches ntdll. That suggests the maintainer's Proton carried more
  than `patches/` has.

### 4.2 NVIDIA RTX 30/40/50 specifics

- **Not in this fork:** DLSS, Reflex, DLSS FG, NVAPI, Ampere TDR workarounds. `crates/victory-gpu/src/tdr.rs` is the
  base's DRED logging.
- **Wave32.** The console is RDNA2 (GFX10.3): wave32 or wave64 per program (`x.native.wave64`). With
  `WaveLaneCountMax == 32` (NVIDIA), the translator does the following (lower.rs:1903-2015):
  - Wave64 programs whose cross-lane operations stay in 32-lane halves (DPP rows, `ds_swizzle`, `v_permlane16/x16`)
    run as wave32 with thread relabelling.
  - Programs that cross halves (`v_mbcnt`, `v_readlane`/`v_writelane`, `ds_(b)permute`, masks as data, lane-constant
    masks), or that share LDS within a wave without barriers, are split into two host waves. Barriers go before LDS
    accesses (`lds_meetings`, `lds_flag_region`). Exchanges go through two extra LDS dwords per console wave
    (`exchange`).
  - The last resort is `with_local_waves(_any)` (lower.rs:1478-1505).
  - Otherwise `WaveSize(64)` is emitted, which NVIDIA refuses. The pipeline is lost and its draws are dropped.
    `VICTORY_WAVE_WHY=1` prints why a program kept wave64 (lower.rs:1970-2006).
  - `set_host_max_wave` comes from `D3D12_FEATURE_D3D12_OPTIONS1` (`host.rs:1066-1073`).
  - `set_host_rdna` (exact RDNA float rules) needs AMD and min32/max64, so it stays off on NVIDIA (`host.rs:1075-1076`).
  - The cache key includes the max wave (lower.rs:1539-1547). Pre-warm for NVIDIA with `VICTORY_HOST_WAVE=32 victory
    translate --warm` (apps/victory/src/translate/host_wave.rs).
  - This fork's added fixes (3.3 item 28) target exactly this path, but its own runs never took it.
- **Mesh shaders.** The title uses about 2,233 indirect mesh draws per frame (pr440.md:640-645). vkd3d-proton maps
  these to `VK_EXT_mesh_shader`, which RTX 30/40/50 support [unverified]. The #996 (X,1,1) fix matters on every vendor.
- **Ray tracing.** Not DXR. The title traverses its BVH in compute with `image_bvh*_intersect_ray`, emulated in DXIL
  (docs/fork-ray-tracing.md:14-56). `VK_KHR_ray_tracing` is not used, so RT cores sit idle. The builder costs about
  38-40 ms of GPU time on AMD and is off by default (`VICTORY_BVH_BUILDER`), so about 330 draws per frame are dropped.
- **Descriptor heaps.** See 4.1 item 2, plus `dd67ae73`: sampler heaps of 2,048 with a null sentinel at 2,047, which
  is NVIDIA's limit.
- **DXVK vendor ID under Proton.** DXVK's `dxgi.hideNvidiaGpu` defaults to `Auto`: "Report Nvidia GPUs as AMD GPUs.
  For DXGI, unless NVAPI support is explicitly enabled through Proton, this is done by default…" [verified: DXVK master
  dxvk.conf, fetched 2026-11-29]. Through DXVK's dxgi, an RTX card therefore reads vendor 0x1002 unless NVAPI is on.
  This fork's launchers set neither `PROTON_ENABLE_NVAPI` nor `DXVK_ENABLE_NVAPI`, and bypass the proton script anyway.
  - Branches on vendor ID in this fork:
    - `indirect::amd()` (indirect.rs:279-288). It goes through `CreateDXGIFactory2` → `EnumAdapterByLuid` →
      `VendorId == 0x1002`, and gates `widest()`: indirect dispatches up to 2^20 groups instead of 65,535
      (indirect.rs:273-276). Called from host.rs:1075 for `set_host_rdna`.
    - victory-shader `emit/host.rs:234` (translate-time RDNA float rules).
    - The RDNA checks also need WaveLaneCountMin 32 / Max 64, which vkd3d-proton reports as 32/32 on NVIDIA, so they
      stay off. **Only the dispatch width flips.**
  - In nv/main: the same `indirect::amd()` (nv:indirect.rs:286-293, used at nv:host.rs:1022 and nv:indirect.rs:308,
    :2984), and the WARP check (nv:emit/host.rs:211). nv's DLSS path goes through Streamline and keys "older RTX" on
    the adapter *name* (nv:apps/victory/src/play.rs:594, :910-926). Streamline itself needs NVAPI, i.e. dxvk-nvapi
    [unverified].
  - Fix for a merged fork: enable NVAPI (`PROTON_ENABLE_NVAPI=1` through the proton script or umu, or
    `DXVK_ENABLE_NVAPI=1` plus dxvk-nvapi DLLs), or set `dxgi.hideNvidiaGpu = False`. Better still, read the vendor
    from the D3D12 device or Vulkan rather than DXGI.
- **NVIDIA-relevant data points in this repo:**
  - `docs/README-fxceless.md:38` (RTX 4070, Windows; base doc).
  - Commit messages of `06fe22a7` and `431cab5d` (RTX 5070 Ti, Wine + vkd3d-proton) and `ad0f9dda` (RTX 5070 Ti).
  - `422b924c` (RTX 2070 S).
  - "#438 slower on an RTX 5090 under Proton" (historical docs).

### 4.3 Input & controller

- **Path:** title → GameInput HLE (`gameinput.rs:1-5`) → host `XInputGetState(slot)` for slots 0-3 (`:1405-1435`),
  converted raw with no dead zone (`:1347-1361`). With `VICTORY_ONE_PAD`, the keyboard stand-in and all host pads
  are merged into one always-present pad (`:317-330`).
  - Rumble goes through `XInputSetState` (`:1463-1470`).
  - Trigger motors are dropped ("XInput has none", `:1131-1135`).
  - Keyboard: `GetAsyncKeyState` while focused.
  - Optional action-style KBM (`VICTORY_KBM_ACTION`, `:83-114`).
- **DualSense on Linux.** run.sh:49-50 sets `SDL_JOYSTICK_HIDAPI=1 PROTON_DISABLE_HIDRAW=1`. Proton's winebus then
  presents the pad through SDL as an XInput-compatible gamepad, instead of as a raw PS5 HID that XInput would not
  list [unverified: Wine/Proton internals, and whether winebus reads `PROTON_DISABLE_HIDRAW` when wine is started
  without the proton script]. Steam Input's virtual X360 pad is the other route. No DualSense-specific features
  (gyro, touchpad, lightbar, adaptive triggers) are reachable through XInput. Prompts are the separate cosmetic layer
  below. No user run with a DualSense is recorded, though run.sh's comment says "DualSense and others".
- **nv/main has native DualSense HID input; this fork does not.** nv/main reads Sony pads straight from HID:
  `nv:crates/victory-hle/src/modules/gameinput/playstation.rs`, VID 054C, DualSense 0CE6 and Edge 0DF2, USB and BT,
  with rumble; `VICTORY_DUALSENSE`; `nv:025abd3d`/`c437b059`. XInput has priority over it. Under Proton that HID path
  needs Wine to expose the raw pad (hidraw). This fork's `PROTON_DISABLE_HIDRAW=1` works against it, routing the pad
  through SDL → XInput instead [unverified interaction]. A merged fork must pick one route per launch.
- **PlayStation prompts** (docs/playstation-prompts.md; code-verified):
  - `victory glyphs [--game] [--xelu <PS5 folder>] [--out]` (apps/victory/src/glyphs.rs:20-98) scans `data.rpf` at
    16-byte steps for zlib streams that inflate to the prompt Scaleform movie (`find_prompt_movies`, `:110-145`;
    `prompt_glyphs::is_prompt_movie`, prompt_glyphs.rs:215).
  - Only the button shapes are replaced. Buttons 30-33 become cross, circle, square and triangle; 34-37 become
    L1/L2/R1/R2; 39 becomes the touchpad (`labels()`, prompt_glyphs.rs:200-212), using Kenney CC0 paths built into
    the source.
  - The rebuilt stream keeps the original length exactly (zopfli, then stored blocks; `victory_formats::zlib_exact`).
  - Optionally the Settings controller picture (a 1024×512 BC7 tiled texture in `data/ttdb/ui/platform.ttpf`) is
    rebuilt from Xelu's PNGs (`settings_diagram.rs`, a mode-6 BC7 encoder in `bc7.rs`).
  - Output: `<cache>/file-patches/playstation/patches.txt`, refused inside the repo (`ensure_outside_repo`).
    `VICTORY_FILE_PATCH=<that file>` makes `dstorage::file_patch` serve those ranges. They are applied only when the
    blake3 of the original range matches (dstorage.rs:370-500).
  - Caveat: patches apply only to reads through the DirectStorage file path (`dstorage.rs:153`, `:345`). It works for
    this title [docs-only, runs 52-55 "prompts and Settings picture showed in game", made with a Python prototype; the
    Rust port is said to match pixel for pixel].
  - GPU- and OS-independent. **TAKE.**

### 4.4 Shaders & pipelines

- **The recompiler** is the base's. Additions here: dxil-spirv-safe latches (Wine), faces and half views, the
  getDimensions workaround, the wave32 fixes, and `TRANSLATOR_VERSION` 2 plus bumps
  (`victory-shader/src/lib.rs`). The cache is keyed by translator version instead of source (`1162d38f`), so rebuilds
  stay warm. `VICTORY_SHADER_FRESH=1` and `VICTORY_SHADER_KEY=source` are escape hatches.
- **Missing draws known at HEAD:**
  - About 330 per frame dropped while the BVH builder is off (README.md:41, docs/linux-wine.md:75).
  - Draws dropped while their pipeline is still being made: 400-630 first uses per run without a library, about 7
    with one (pr440.md:339-349, :357-360).
  - Clothes and skin can flicker black (docs/linux-wine.md:73).
  - Under Wine on RADV, ports 6 and 7 make skin waxy (settings.sh:42).
- **Compile stutter levers:**
  - `VICTORY_LIBRARY_NULL` (the library is kept under Wine).
  - `VICTORY_COMPUTE_WAIT_MS` (500 ms).
  - Prewarm with `victory translate --warm all [--pipelines]`.
  - `VICTORY_LIBRARY_PREFETCH=1` (off; `library.rs:883`).
  - `VICTORY_EARLY_SCREEN_MAX_BYTES` (off; #450).
  - Pipeline workers: two thirds of logical CPUs, 2-16 (`make.rs:888-895`).
  - vkd3d-proton's `VKD3D_SHADER_CACHE_PATH`.
  - Measured with every cache empty: a 500 ms budget gave no wait over 501 ms, but about 35 s of slow start
    (`make.rs:500-508`).
  - "Loading the world takes over 40 s" (README.md:42).
- **Shader caches are per host type** (`host_settings()`). A cache warmed on AMD is not valid for NVIDIA.

### 4.5 Performance

**Measured** (all [docs-only], one machine each):

| Machine | Settings | Scene | Frame |
|---|---|---|---|
| R9 5950X, RX 9070 XT, RADV Mesa 26.2.8, Proton Exp. + view-tree + patches, PCIe 3.0 (per docs) | settings.sh + FSR 4.1.2, 1080p → 4K | House, standing (~7.1k draws) | 52-54 ms |
| same | same | Walking (3-8.5k draws) | 48-66 ms |
| same | same | Driving | 63-79 ms |
| same | same | Busy outdoor (7.5-9.5k draws) | 80-86 ms |
| same | port 1 dma-buf + `ORDER_BATCH` | Clothes shop, about 8k draws | 50.6 ms (port 1 off: 58.0) |
| R9 9900X, RX 7900 GRE, RADV 26.3.1, Proton Exp. stock | play-1080p.sh (`OUTPUT` 1080p, ports 1/2/5, 60 fps interval, `MIN_KB=64`) | First cutscene | 27.1-28.1 ms (36-37 fps) |
| i9-12900K, 7900 XTX, Windows (base findings.md) | | Prologue / boat | 46-65 ms |

**Where the time goes:**
- **9070 XT** (historical docs/linux-wine.md at cfab69cb):
  - The submitting thread sets the frame: about 43 of 52 ms preparing, 22.5 ms copies (43 MB).
  - Run 62 critical path: submitting 75 ms vs card busy 41-42 ms.
  - Present/copy-back about 29 ms; refresh flushes about 22 ms.
  - Busy 70 ms frame: about 40 ms of guard waits and 17 ms of protection changes summed over threads. That is Wine's
    cost of noticing title writes.
  - Refreshes about 18-19.6 ms, 88 % of them copying nothing (7,759 refreshes per frame, 6,769 no-ops).
  - About 3.5 kernel submissions per submission of ours.
  - Port 1 makes draws 9-22 % slower (constants over PCIe from system memory, unconfirmed).
- **7900 GRE** (pr440.md:570-660):
  - The card is the wall at 25 ms. Of that, the title's ~4,000 small dispatches and draws are 5/6 and ours 1/6
    (compare passes 1.7 ms, clamps 1.3 ms, sysmem copies 1.1 ms).
  - Buffers in sysmem: 65.5 ms. Where buffers live dominates GPU time.
  - Submitting-thread profile: 27 % parked, 28 % our code, 8.6 % `NtGetWriteWatch`, 4.2 % `NtQueryInformationThread`
    (diag only), 3 % `NtProtectVirtualMemory`.
  - Driver toggles and pixel count barely matter (720p 38.6 vs 40.5 ms).

**Wine overhead vs inherent cost:**
- **Inherent, present on Windows too.** The unified-memory emulation: noticing title CPU writes (write watch,
  guards), noticing shader writes (hashes and compares), moving data, ordering waits. The single submitting thread.
  Windows 7900 XTX: preparing 48 of 55 ms; card 41 ms (findings.md:13-24).
- **Wine-specific, and what fixed it:**
  - wineserver view-list walks: `WINE_MAP` or the view-tree wineserver.
  - The single ntdll `virtual_mutex` serialising faults, protect, query and write-watch across threads. It costs 9-18×
    on 8 threads (pr440.md:880-900: VEH-opened write fault 2.4 → 44 µs, `VirtualProtect` 3.0 → 33 µs). Not fixed:
    it is the remaining guards and protection cost.
  - Class 7: fixed. ntdll byte-loop memcpy: fixed.
  - Server calls for `GetThreadTimes`: diag only.
  - vkd3d-proton barrier translation: fixed by `CLAMP_SYNC`. dxil-spirv recursion: fixed.
  - amdgpu userptr walk: AMD only, fixed by the dma-buf patches.
- **CPU vs GPU bound:** CPU-bound (one thread) on a Zen 3 + 9070 XT. GPU-bound on a Zen 5 + 7900 GRE in a lighter
  scene. On an RTX 5090 with a fast CPU, expect the submitting thread and Wine's lock to be the wall [unverified].
- **Threading:** 8 thin-list translator threads, pipeline workers, refresh and landing pools, a meter thread, the
  submitting "lane" thread. `VICTORY_CACHE_CORES` (X3D). Pinning the lane thread gave nothing (pr440.md:720-723).

### 4.6 Memory: VRAM and RAM

**Measured:**
- Game process 13.6-16.4 GB resident under Wine. 16.4 GiB plus 2.6-3.1 GiB swap in run 57. "Grows with play time"
  (README.md:36-42).
- The base on Windows reported 40-46 GB **private**: list allocators 9 GB, windows 7 GB, uploads 4 GB
  (findings.md:96-97). That is a different metric from Linux RSS.
- VRAM: about 13.9-14 of 16 GiB with `CARD_BUFFERS_MIN_KB=64` (settings.sh:28-31); 13.0-13.2 GiB on the 7900 GRE.
- 8 GB of shared memory and about 53,000 mappings in the first scene (pr440.md:41-44).

**Where it goes, in code:**
- Title physical memory as memfd sections committed whole under Wine (`xmem.rs:1104-1113`). The title asks for
  6.1 GiB at once, which is free until touched (shmem counts in RSS once touched).
- Host copies of title buffers and windows (`shadow.rs`): in PC memory below the card threshold, in VRAM above it.
- Texture host copies, the pool and staging (`texture.rs`, `pool.rs`). Textures streamed by the end of a run:
  7.0-8.6 GB (pr440.md:409).
- Command-list allocators and preludes. The prelude pool (`c59a616e`, on) caps kept preludes at 256 (`host.rs:1432-1438`).
- Descriptor views, shader containers and translations, the pipeline library file mapping.
- vkd3d-proton's own allocations.

**Growth has no root cause in the docs.** The diag memory lines (copystat.rs:960-1060) break it down.

**Levers in this tree:**

| Lever | Where | Effect |
|---|---|---|
| `VICTORY_CARD_BUFFERS_MIN_KB` / `_MB` | shadow.rs:219-255 | Fewer host copies in RAM, more VRAM |
| `VICTORY_WINDOW_BUDGET_MB` | shadow.rs:2959-2970 | Caps loose window copies under RAM pressure only ("Watch/High" bands; #77) |
| `VICTORY_RESIDENCY=1` | residency.rs:1-22 | Free-RAM/commit admission for texture prefetch and staging; off by default. From codec_d's RTX 5090 / 32 GB work |
| Idle texture reclaim | `ba11d910` | |
| `VICTORY_TEXTURE_KEEP` | host.rs:195 | Texture keep rule |
| `vram_keep` | host.rs:168-183 | Keep 10 min below 85 % of budget; idle 5 s down to 80 % above; 3 s down to 84 % above 93 %. The doc comment still says 88/85: mismatch |
| `VICTORY_TEXTURE_MAX` | resource.rs:1297-1312 | Unset = **1,024 px largest side, 512 from 92 % VRAM, 256 from 97 %**; 0 = uncapped. Belobug `e9428969`, after VIctory-vitesse 7ada43b6; not in nv/main. A big VRAM saver that also lowers texture sharpness. An RTX 5090 may want 0, or 2048 |
| `VICTORY_POOL_SMALL` | | 64 KiB multiples |
| `VICTORY_KEEP_PAGES` | xmem.rs:552 | Forced off under Wine |
| memwatch.sh | | Kills the game below 3 GiB available + swap |

---

## 5. Config knobs & env vars

The knobs this fork adds or sets that matter for us. Base knobs (`VICTORY_THIN`, `RELAY`, …) exist in base and in
nv/main.

| Name | Default (code) | Effect | Recommended for our goal (NVIDIA + Arch) |
|---|---|---|---|
| `WINEDLLOVERRIDES=d3d12,d3d12core,dxgi,d3d11,d3d10core=n,b;d3dcompiler_47=n` | run.sh | vkd3d-proton, DXVK dxgi, MS compiler | Keep; add `nvapi,nvapi64=n` if DLSS is wanted |
| `VKD3D_CONFIG=ignore_shared_fence,descriptor_heap` | run.sh | Heap cap lifted (RADV) | Test with and without on NVIDIA |
| `RADV_EXPERIMENTAL=transfer_queue` | run.sh | SDMA copies (AMD) | Drop |
| `SDL_JOYSTICK_HIDAPI=1 PROTON_DISABLE_HIDRAW=1` | run.sh | DualSense via SDL → XInput | Keep |
| `VICTORY_WINE_MAP` | on under Wine | Direct mmap of title pages | Keep on |
| `VICTORY_PIPELINE_WATCH` | on under Wine | Replace dead workers | On |
| `VICTORY_PIPELINE_STACK_MB` | unset (2 MiB) | Worker stack | Unset |
| `VICTORY_SINGLE_LATCH` | 3 under Wine | dxil-spirv workaround (cache key) | On unless vkd3d-proton has dxil-spirv ≥ 694cc674; even then harmless |
| `VICTORY_LIBRARY_NULL` | on under Wine | Pipeline library kept | On |
| `VICTORY_COMPUTE_WAIT_MS` | 500 under Wine | One-shot compute passes not dropped | 500 |
| `VICTORY_CLAMP_SYNC` | on under Wine | Narrow clamp barriers | On; A/B |
| `VICTORY_OWN_MEMCPY` | on under Wine | `rep movsb` copies | On |
| `VICTORY_SECTION_WATCH` | probe | Needs the unpublished ntdll patch | Leave |
| `VICTORY_FILE_CACHE` | on | Buffered reads of packs | On |
| `VICTORY_PORT_CONSTANTS` | off (settings.sh: 1) | Renderer port 1 | Start 0 on NVIDIA; A/B |
| `VICTORY_PORT_SECTION` | off (settings.sh: 1) | Port 1 via dma-buf (needs patches) | Off unless proven |
| `VICTORY_PORT_HOME` | on under Wine with port 1 | Port 1 heap on anonymous memory | A/B vs `=0` (view path) |
| `VICTORY_PORT_CONSTANTS_ORDER` / `_BATCH` | on / off (settings.sh `_BATCH=1`) | Clamp ordering for port 1 | A/B on NVIDIA |
| `VICTORY_PORT_DESCRIPTORS/CBV/GUARD/JOURNAL/RT` | off | Ports 2/5/6/7/RT | Off (6 and 7 waxy skin on RADV) |
| `VICTORY_WC_NO_BACK` | off (settings.sh: 1) | No copy-back of WC memory | On |
| `VICTORY_CARD_BUFFERS_MIN_KB` / `_MB` | VRAM-scaled (settings.sh 64 / 4096) | Host copies in VRAM | 5090: 64 / 8192+ (fewer RAM copies); 30-series 8-12 GB: lower |
| `VICTORY_TEXTURE_MAX` | 1024 px cap | Texture side cap | 0 or 2048 on 24-32 GB cards; keep on 8-12 GB |
| `VICTORY_FRAME_INTERVAL_MS` / `_DRAWS` | unset | 60 fps target / only in world | 16.667 / 500 |
| `VICTORY_JOIN_PARTS_DRAWS` | unset | Join submissions only in world | 500 |
| `VICTORY_OUTPUT` / `VICTORY_RENDER_SCALE` | unset | Title render size (byte patch) | Use for perf (1080p) |
| `VICTORY_FSR_4K`, `FSR4_UPGRADE`, `VICTORY_FIDELITYFX_DIR` | unset | PC FSR via SDK | NVIDIA: FSR 3.1 only, or DLSS from nv |
| `VICTORY_FIDELITYFX_FRAMEGEN`, `VICTORY_FG_UI_LAYER`, `VICTORY_FG_HUDLESS` | off; diag only | FSR FG | Off (prefer DLSS FG from nv) |
| `VICTORY_AMBIENT=0.75`, `_AIR=1.5`, `_REFLECT=1.0` | settings.sh | Light stand-in without RT | Keep; no `,floor:` |
| `VICTORY_TWIN_EXACT`, `VICTORY_STALE_TEXTURES`, `VICTORY_TABLED_LEVELS`, `VICTORY_ROOT_REACH_KB`, `VICTORY_RAW_TYPED_LOADS`, `VICTORY_LDS_FLAGS` | on | Picture fixes | Keep on |
| `VICTORY_FILE_PATCH` | unset | Serve patched byte ranges (prompts) | Set to the glyphs `patches.txt` |
| `VICTORY_KBM_ACTION`, `VICTORY_MOUSE_SENS`, `_INVERT_Y` | off | KBM mapping | Optional |
| `VICTORY_FULLSCREEN_AT` (play.sh `VICTORY_SCREEN`) | unset | Monitor placement | Optional |
| `VICTORY_STEP_OVER=63966f,5149aec` | run-logged.sh, diag | Step over the intro pool stop | Keep for diag builds |
| `VICTORY_KEEP_WATCHDOG` | unset (watchdog patched out) | | Unset |
| `VICTORY_COMPILER_GUARD` | on | Catch driver compiler AVs | On (does not catch 0xc000001d) |
| `VICTORY_HOST_WAVE` / `VICTORY_HOST_MAX_WAVE` | unset | Offline warm for a 32-lane host | 32 when prewarming for NVIDIA |
| `VICTORY_PRELUDE_POOL`, `VICTORY_UNORDERED_NOW_KB` | on, 1024 | From nv | On |
| `VICTORY_HAIR`, `VICTORY_CRASH_BREAKPOINTS` | — | Set by the scripts but **read by no code** | Ignore |
| `GAMESCOPE_MODE/W/H/OUT_W/OUT_H/FILTER`, `TITLE_EXE`, `PROTON_DIR`, `WINEPREFIX`, `VICTORY_DIR`, `LOG_DIR`, `SETTINGS=0`, `MIN_FREE_MIB` | run.sh / run-logged.sh / memwatch.sh | Launcher | |

---

## 6. Known bugs and open problems

From the docs [docs-only]:
1. About 330 draws per frame dropped (RT builder off); indoor light is approximated (README.md:41).
2. Loading the world takes over 40 s; memory grows with play time (README.md:42, linux-wine.md:76).
3. The CPU sets the frame: one submitting thread, much of it Wine's write-noticing cost (linux-wine.md:77).
4. Frame generation flickers at a 17 fps base. Map markers move at the base rate (linux-wine.md:72).
5. Clothes and skin flicker black on some characters (linux-wine.md:73).
6. The frame recorder crashes with port 1 on; capture with `VICTORY_PORT_CONSTANTS=0` (linux-wine.md:74).
7. `VICTORY_SUBMIT_FRAMES=2` gives waxy faces; ports 6 and 7 give plastic or waxy skin; `PORT_HOME` is very slow on
   RADV (linux-wine.md:67-68).
8. One GPU hang on the 7900 GRE: `amdgpu ring gfx timeout`, "Illegal opcode in command stream", which took down
   gnome-shell. Once in about 110 runs (pr440.md:820-826).
9. Switching a monitor on or off ends or freezes the title (Wine `BadRRCrtc`) (pr440.md:925-936).
10. FSR 4 in the `performance` preset gave the heroine a white face (pr440.md:785-787).
11. Draws are still dropped while their pipeline is being made. A once-only draw pass could be lost the same way
    (pr440.md:357-360).
12. Seven `victory-gpu` unit tests fail under Wine, plus one flaky test (pr440.md:668-678). `victory-gpu` tests printed
    nothing under Wine for the maintainer (historical docs).
13. Port 1: unmapping or remapping of the heap's pages is unhandled. A read-only page in an imported heap makes the
    kernel reject every CS (device lost) (pr440.md:827-832, :216-218).

Found while reading:
14. The ntdll `section-writewatch` patch that `VICTORY_SECTION_WATCH` needs is not shipped. docs/linux-wine.md:13 lists
    `ntdll.so` among the files to build, but neither shipped Wine patch touches ntdll.
15. `VICTORY_HAIR=1` (settings.sh:14) and `VICTORY_CRASH_BREAKPOINTS=1` (run-logged.sh:26) are read by no code. The
    xtask switch check covers Markdown, not shell.
16. The `vram_keep` doc comment says 88/85 % while the code uses 85/93/80/84 (host.rs:157-183).
17. `reports/*.md` (TRIAGE-PRS-ISSUES, COOLFOX-EVAL, POPIN, PORT-PATCH-6/7, FPS-UNLOCK, RESOLUTION, GPU-PASSES,
    LIGHT-POPIN, RT-FLICKER) and `CPU-BOTTLENECK-ANALYSIS.md` are cited but not in the repo. Neither are the Python
    tools (measure.py and others, pr440.md:840-875).
18. The MTrv0 and VIctory-Fast ports say "Untested" in their commit messages (`7b9bd6fc`, `72ad3345`, `469403d4`,
    `ad1aad3e`, `c59a616e`, `b109dc24`).
19. The README's headline numbers are with FSR 4 at 4K output. On the same card, FSR made no difference at the
    terrarium (CPU-bound). They are not comparable with the pr440 1080p numbers (different CPU, scene and settings).
20. `PROTON_*` variables in run.sh are only effective if Wine itself reads them; the proton script is bypassed.

---

## 7. Build system, toolchain, tests

- **Toolchain:** Rust 1.98.1, target `x86_64-pc-windows-msvc` (rust-toolchain.toml).
- **Profiles:** `release` (thin LTO, codegen-units 1, line tables) and `diag` (inherits release, no LTO, codegen-units
  16) (Cargo.toml:76-86; LTO settings added by `e9428969`). The `diagnostics` feature gates replay, framegen,
  copystat, `ab`, capture, popwatch, faultbook and book (`crates/victory-gpu/src/lib.rs:26-107`) and caps logging at
  INFO otherwise (`victory-core/src/logging.rs:13-17`).
- **Cross-compile from Linux:** yes, via cargo-xwin (`scripts/linux/build-xwin.sh`; docs/linux-wine.md:24-33; nv has
  a similar doc, nv:docs/linux-proton.md). cargo-xwin fetches the MSVC CRT and Windows SDK. No native Linux build
  exists.
- **New dependencies:** `png`, `flate2`/`miniz_oxide`, `zopfli`, `crc32fast`, `fdeflate`, `bumpalo`, `adler2`,
  `simd-adler32` (Cargo.lock diff, all for glyphs).
- **CI:** GitHub Actions on windows-latest only. It runs clippy (default and all features) and tests (default; all
  features with `--test-threads=1`) (.github/workflows/ci.yml). There is no Linux or Wine CI.
- **Tests:**
  - Many new unit tests: wave64_tests (+649), valu_tests (+708), intersect_tests, fidelityfx tests (+636),
    translate_host_wave, warm_bad, memcpy, wine_map parsing.
  - Some tests need a GPU and skip otherwise.
  - Under-Wine runs: the xmem tests passed 18/18 and 20/20 (pr440.md:110-112, :668-670).
  - `tests/fixtures/wine-bench`: build with `cargo xwin build --release --target x86_64-pc-windows-msvc` and run
    under Wine.
  - xtask: asset-policy check, plus the `VICTORY_*` doc switch check (`xtask/src/switches.rs`).

---

## 8. Security / trust review

- **No network code** in the changed Rust files. The grep for http, WinHttp, reqwest, TcpStream and download finds only
  docs and Cargo.lock. **No binaries are shipped.** `crates/victory-formats/src/bcpack-tables.bin` predates the fork
  and is the asset-policy exception.
- **`wine_map.rs`.** It reads `/proc/*/cmdline` and `/proc/*/maps` of *every* process to find itself (`:150-176`),
  parses libc's ELF and calls libc's `mmap` and `close` through raw function pointers from a PE process. That is not
  malicious, but it is fragile and powerful. Mitigations: the probe (`:327-397`) and `VICTORY_WINE_MAP=0`.
- **Scripts kill processes.** `run-logged.sh:19` and `memwatch.sh:8-13` send `kill -9` to every process whose
  environment has the same `WINEPREFIX`, plus `pkill -9 -f 'victory.exe run'`. Use a dedicated prefix.
- **`scripts/play.sh` writes into the prefix.** It copies DLLs from Proton and the Lutris d3d_extras d3dcompiler
  (`:91-106`).
- **Third-party binaries the user must bring:** Microsoft `d3dcompiler_47.dll`; AMD `amd_fidelityfx_*_dx12.dll` "from
  a PC game"; AMD's `amdxcffx64.dll` from AMD's driver package. Those come from unofficial sources; verify signatures.
- **Title code patching.** The watchdog patch, `VICTORY_STEP_OVER` (int3 stepping), frame-rate and resolution
  patches, and port-2 hooks are byte-checked against the known build (`victory-loader/src/code_patch.rs`,
  `frame_rate.rs`, `resolution.rs`, `descriptor_sites.rs`).
- **Derived data written to disk.** `VICTORY_FILE_PATCH` serves arbitrary local bytes into the title's reads, gated by
  blake3. `victory glyphs` and `VICTORY_TEXTURE_STORE` write derived game data to the cache (refused inside the repo;
  the texture store's files are never trimmed, texstore.rs:24). None of this belongs in a repo.
- **Provenance.** Commits come from many one-off contributors and anonymous identities (`local@localhost`,
  `Claude (XboxCompat) <local@invalid>`, `victory-local`). Nearly all are marked AI-assisted. 33 PRs were bulk-merged
  in one triage merge. The upstream repos (avatarmanz, Belobug) are now deleted, so cited PRs cannot be checked.
- **Licences.** GPL-3.0-or-later. The patches carry their projects' LGPL. Kenney and Xelu art is CC0 (Xelu's is
  downloaded by the user, not stored).

---

## 9. Merge candidates

**Two targets** (see section 1):
- **OLD** = VIctory-NVIDIA's old line, megafork base `6a31e431`. That is this fork's base plus 31 commits; their files
  are what `b190242f` held before `4db42779` dropped them.
- **NV** = current nv/main `d4b5d517`, the foxhound tree. It started from an identical copy of this base and changed
  189 files.

**How "pick" was measured.** `git merge-tree --write-tree --merge-base=<c>^ <target> <c>` in a scratch mirror clone,
so the four clones were not touched. One commit at a time:
- "clean" means the commit applies with no conflict.
- "noop" means the target already has it.
- "conflict" lists the files. A conflict can come from this fork's own earlier commits in the same hunk, so "conflict"
  ≠ "hard".

**Effort scale.** trivial = apply as is or with a one-line fix-up. rework = same design, hand-merged into the
target's changed functions. rewrite = the hooks it needs are missing in the target, or the target solved it another way.

**TAKE** (GPU-neutral Linux/Wine or correctness):

| Item | Commits / files | OLD: present? / pick | NV: present or solved? / pick | Effort (OLD / NV) | Notes |
|---|---|---|---|---|---|
| `VICTORY_WINE_MAP` | `94530f03`; new wine_map.rs + hooks in xmem.rs, victory-gpu lib.rs/watch.rs/inplace.rs (`title_view_space`) | absent / conflict watch.rs | absent; nv has only SEC_COMMIT (base) and the Agility skip (`nv:f6782755`) / conflict lib.rs, watch.rs, xmem.rs (nv xmem.rs +1,325 lines vs base) | rework / rework | wine_map.rs is self-contained; xmem show/hide and the GPU `title_view_space` hooks are the work. Must not coexist with Belobug#478 |
| Pipeline watch | `17061a2c` (+ guard from `81ebb7bd`/`e9428969`); pipeline/make.rs | absent / conflict make.rs | absent (no `spawn_worker`, no VEH guard; nv make.rs +631) / conflict make.rs | rework / rework | Wine-gated. Low risk once merged |
| `VICTORY_SINGLE_LATCH` | `43e29081`; bitcode.rs `single_latches`, emit/mod.rs, shader_cache.rs | absent / conflict shader_cache.rs (cache key) | absent / conflict emit/mod.rs | trivial / trivial-rework | Alternative: require a vkd3d-proton with dxil-spirv ≥ `694cc674` and skip this |
| `VICTORY_LIBRARY_NULL` | `7de928a6`, `efe2fe1f`; pipeline/library.rs | absent / clean | **solved**: `nv:d9377769` `null_when_empty`, unconditional / conflict | trivial / skip | Keep nv's |
| `VICTORY_COMPUTE_WAIT_MS` | `d9ee5f2f`, `1bf01b56`; make.rs | absent / conflict | absent; nv has per-pending wakeups (nv:make.rs:340-352) / conflict | rework / rework | Built on #448's per-pipeline waiters (`8069414d`) |
| Class-7 placeholder | `fa54da36`; watch.rs `placeholder` | absent (fn present) / clean | absent (fn present) / clean | trivial / trivial | |
| Own memcpy | `33ca7a18`; apps/victory/src/memcpy.rs | absent / clean | absent / conflict main.rs (only the `mod` line) | trivial / trivial | |
| Wine stack walks; recorder under Wine | `6e49fd63`, `acbeb30b`, `f4bfa5b9` | absent / clean ×3 | absent / clean ×3 | trivial / trivial | diag |
| `VICTORY_FRAME_INTERVAL_DRAWS` | `8778b550`; frame.rs, host.rs | the fps unlock itself is absent (no `VICTORY_FRAME_INTERVAL_MS`) / conflict frame.rs, host.rs | nv has `VICTORY_FRAME_INTERVAL_MS`/`_US` and frame_rate.rs / conflict host.rs | rework (port the unlock first) / rework (small) | |
| `VICTORY_JOIN_PARTS_DRAWS` | `25d81d06` | absent / clean | absent / clean | trivial / trivial | |
| `VICTORY_FULLSCREEN_AT` (+ play.sh `VICTORY_SCREEN`) | `dd4e7e06`; lifecycle.rs | `VICTORY_FULLSCREEN` itself absent / conflict | nv has `VICTORY_FULLSCREEN` and its own full-screen script (`nv:02fc18a2`) / conflict | rework / rework | |
| Faces (#114 + half views + raw typed loads) | `9274523f` (18 files) | half views **present** (identical halves.rs, from `nv:77e13a97`); #114 and raw typed loads absent / conflict ×7 | none of it; nv has its own face work (`nv:d4d71935`, `nv:9eb44fa6`) / conflict ×7 | rework (only #114 + raw typed loads) / rewrite or verify first | First check on NVIDIA whether nv's faces are already right; translator and cache version |
| s_wqm killed lanes | `d8d7473e` (+ `2c5625dc`, `d7bab7e2`) | absent / clean | **absent** (not in nv, contrary to my first draft) / clean | trivial / trivial | Sparkling glass fix |
| Wave32 fixes | `ad0f9dda`, `4fd34fdd`, `431cab5d` (each clean on OLD); `06fe22a7`, `7bf91de4`, `7348b80a`, `abbbd6b0`, `368293ec`, `25025d2f` (conflict on OLD, only through their order); `b68e65e0` (clean on both) | absent; old has an older `lane_uniform` / apply in order | absent by these names; nv has its own wave32 stack (`nv:3bcc96f9` codec_d "Port NVIDIA Wave32 lowering", `nv:4f497097`, `nv:075785eb`, `nv:2b028ead`, `nv:9b1cb458`; switches `VICTORY_WAVE_LOCAL/WIDE`, `LOOPS_WAVE`, `LDS_*`) / conflict lower.rs, wave64_tests.rs, ir.rs | trivial-rework / rework-rewrite | On NV, first count with `VICTORY_HOST_WAVE=32 victory translate --warm` + `VICTORY_WAVE_WHY=1` which programs still keep wave64, then port only what is missing (esp. 431cab5d, the RT builder on NVIDIA) |
| PlayStation prompts | `6fe9d73f` (`VICTORY_FILE_PATCH`), `9c30b492` (glyphs); victory-formats swf/zlib_exact/bc7; victory-game prompt_glyphs/settings_diagram | absent / clean; Cargo.lock conflict | absent / clean; Cargo.lock + apps Cargo.toml conflict | trivial / trivial | Self-contained; independent of nv's DualSense HID input (`nv:025abd3d`) and complementary to it |
| MTrv0 picture fixes | `7b9bd6fc`, `72ad3345`, `469403d4` (+ `ad1aad3e`) | absent / conflict descriptor/host.rs, draw.rs | absent / conflict descriptor/host.rs, draw.rs, shadow.rs | rework / rework | Untested ports; MTrv0's source tree came partly from VIctory-NVIDIA (`c59a616e` notes 64d4931) |
| DSP convolution | `7a0ccf2c` | absent / clean | **solved differently**: `nv:dsp/convolve.rs`, `VICTORY_DSP_CONVOLVE` / conflict dsp.rs | trivial / skip (compare) | |
| Saves (an older version does not hide the newest) | `558f3ef6` | absent / clean | nv xgamesave.rs has its own "newest readable" logic (nv:xgamesave.rs:205-240) / conflict | trivial / check, probably skip | |
| Live textures, null CBV | `dfb6e021`, `04f30e8d` | absent / conflict | absent / conflict | rework / rework | |
| `VICTORY_CLAMP_SYNC` | `ad0846c0`; indirect.rs, indirect/batch.rs | absent / clean | absent / clean | trivial / trivial | Wine-gated; A/B on NVIDIA |
| #996 mesh (X,1,1) | `9c9a05de` | absent / clean | **absent** (a VIctory-NVIDIA PR, not on nv/main) / clean | trivial / trivial | #1183 (`f7d19879`) is a noop on NV: already there (`nv:cfa18bfb`) |
| Linux scripts | `77550a5c`, `1e949081`, `35695478` (play.sh), `5eee9fb7` | absent / new files | nv has docs/linux-proton.md (umu-launcher) and its own `victory play` front end (nv:apps/victory/src/play.rs) / new files | trivial / rework (fit `victory play`, umu, nvapi) | Strip RADV; add the NVAPI steps; choose an input route (XInput via SDL vs nv's HID) |
| wine-bench | `94530f03` (tests/fixtures/wine-bench) | absent / new dir | absent / new dir | trivial / trivial | Tool |

**MAYBE** (measure on NVIDIA first):

| Item | Commits | OLD: present? / pick | NV: present or solved? / pick | Effort (OLD / NV) | Why maybe |
|---|---|---|---|---|---|
| Renderer port 1 under Wine (home/section/view probes) | `1be9bdaa`, `50fb83f5`, `ee279219`; port.rs, inplace.rs, xmem.rs | **port.rs absent** (port 1 itself is not on the old line) / conflict ×5 | port 1 base present (nv:port.rs `place_for`/`open_region`, `VICTORY_PORT_CONSTANTS`; no Wine paths) / conflict ×5 | rewrite (needs port 1 + `WINE_MAP`) / rework | The view path may simply work on NVIDIA; patches probably unnecessary |
| `PORT_CONSTANTS_ORDER` / `_BATCH` | `7ab13ed4`, `631400f5`..`15c3d0ea`, `240374a6` | absent; needs port 2 (port_descriptors.rs, descriptor_sites.rs absent) / conflict | absent; port 2 absent / conflict | rewrite / rewrite | Needed with port 1 for palms and lights; #438 slower on a 5090 |
| Ports 2 and 5 | port_descriptors.rs (860), port_cbv.rs (105), victory-loader descriptor_sites.rs (598) | absent | absent | rewrite / rewrite | No gain on the 9070 XT, gain on the 7900 GRE |
| `VICTORY_CARD_BUFFERS_MIN_KB=64` default | settings (`bf473523`) | the knob is in the base / settings only | knob present / settings only | trivial / trivial | RAM ↔ VRAM trade; size per card |
| `VICTORY_TEXTURE_MAX` 1024 cap | part of `e9428969` (resource.rs) | absent | absent; nv has its own `VICTORY_TEXTURE_BUDGET_MB` / `VICTORY_VRAM_BUDGET_MB` (nv resource.rs +1,501) | rework / rework or skip | VRAM vs sharpness; prefer nv's budgets on 24-32 GB cards |
| `VICTORY_OUTPUT` / `RENDER_SCALE` | `e151e71f`, `45cad4c5`, `4d7185ed`; victory-loader resolution.rs | old has a different render-scale patch (`afd84de1`, 3 hits) / conflict run.rs | absent; nv has `VICTORY_NATIVE_1440P` (native_1440p.rs) / clean | rework or skip / trivial (check overlap with native_1440p) | Title byte patches; useful perf lever |
| `VICTORY_SECTION_WATCH` | `afdcfc2b`, `8d40b38d`; watch.rs | absent / conflict | absent / conflict | rework / rework | Needs the unpublished ntdll patch; potentially the largest remaining Wine win (about 57 ms of thread time per frame) |
| `VICTORY_FILE_CACHE` | `422b924c` | absent / clean | absent / clean | trivial / trivial | Effect under Wine unmeasured |
| `VICTORY_RESIDENCY`, `WINDOW_BUDGET_MB` | `706305b4`, `ffc2cf6f` | residency.rs absent | **present**: nv residency.rs is codec_d's original, always on, no switch | trivial / skip | This fork gated the AMD-safe version behind a switch |
| FSR 4K bridge, FSR FG | `cd8dfc06`, `2a8eed9b`, `cfab69cb`+ | absent / conflict | **solved differently**: Streamline DLSS/DLSS FG and `streamline/fsr.rs` (`VICTORY_FSR_FRAMEGEN`) / conflict ×7 | rework / skip | |
| getDimensions not reused | `f9623872` | absent / conflict lib.rs (`TRANSLATOR_VERSION` only) | absent / same | trivial / trivial | Harmless; changes 312 translations |
| Early depth on by default | `79c51e05` | absent / conflict lib.rs | nv has it off by default (`VICTORY_EARLY_DEPTH`, `nv:41b4a056`) / conflict | trivial / decide the default | |
| Prelude pool | `c59a616e` | absent / conflict host.rs | **present** (`VICTORY_PRELUDE_POOL`, nv origin) | rework / skip | |

**SKIP for NVIDIA:**

| Item | Why |
|---|---|
| `patches/wine`, `patches/vkd3d-proton` | Only for the amdgpu userptr walk; unknown if NVIDIA imports udmabuf. Not tied to either code line |
| `RADV_EXPERIMENTAL`, `DXIL_SPIRV_CONFIG=wmma_rdna3_workaround`, FSR 4.1.2 / `amdxcffx64` | AMD only |
| `VICTORY_PORT_GUARD`, `PORT_JOURNAL` | Waxy skin |
| `VICTORY_SUBMIT_FRAMES=2` | Waxy faces |
| Belobug#478 | Breaks `WINE_MAP` |
| Belobug VRAM thresholds | Tuned for a 16 GB AMD card |

**Bottom line for the merger.**
- **Onto the old line**, this fork's Wine layer ports cheaply. Same base, and most picks are clean or one-file
  conflicts.
- **Onto foxhound nv/main**, the Wine-only pieces are still mostly trivial or rework, because they hook functions
  both trees share: `placeholder`, `clamp_into`, `unwind_into`, `frames_of`, `probe_view_limit`, `RAW_TWINS`.
- The exceptions are `xmem.rs` (WINE_MAP) and `make.rs` (watch, compute budget), which nv rewrote heavily.
- Shader and descriptor fixes (faces, wave32, MTrv0) need per-item verification against nv's independent solutions.
  Faces, the library fix, DSP, residency, FSR/FG and the prelude pool are already solved differently in nv.

---

## 10. Open questions

1. Does NVIDIA's `VK_EXT_external_memory_host` under vkd3d-proton import a **view of a section** (memfd `MAP_SHARED`)
   so that `view_is_shared` returns true? Does it pin pages once, with no per-submit cost? If so, port 1 needs no
   patches on NVIDIA.
2. Does NVIDIA's proprietary Vulkan driver accept a **udmabuf** fd through `VK_EXT_external_memory_dma_buf` (patches'
   path (c))?
3. What view-heap size does vkd3d-proton give on NVIDIA, with and without `VKD3D_CONFIG=descriptor_heap`? Does the
   layer get raw twins (2^22), and do `TWIN_EXACT`, port 5 and the plant fix then apply?
4. DXVK's default hiding of NVIDIA is confirmed from dxvk.conf (4.2). Still open: does the spoof also change the
   adapter *description string* that nv's DLSS logic keys on (play.rs `older_rtx`)? And is a 2^20-group indirect
   dispatch safe on NVIDIA through vkd3d-proton? (NVIDIA's Vulkan `maxComputeWorkGroupCount[0]` is far above 65,535
   [unverified].)
5. With `VICTORY_WINE_MAP` on, is the view-tree wineserver patch still needed? The 164 vs 81 ms comparison predates
   `WINE_MAP`.
6. Is `PROTON_DISABLE_HIDRAW` honoured when Proton's `wine` is run directly (run.sh)? Does the DualSense appear in
   `XInputGetState`? Does `XInputSetState` rumble reach it?
7. What does the unpublished `section-writewatch` ntdll patch contain, and what does `VICTORY_SECTION_WATCH` gain?
   Could it be upstreamed or reconstructed?
8. Do the five wave32 lowering changes conflict with or duplicate nv/main's own wave32 work? How many title programs
   still keep WaveSize(64) on a 32-lane host after merging both? Run `VICTORY_HOST_WAVE=32 victory translate` with
   `VICTORY_WAVE_WHY=1`.
9. Root cause of RSS growth with play time: texture copies, never-reset host lists, or window copies? The diag memory
   lines (copystat.rs) were not reported in a long run.
10. Is #438 (`ORDER_BATCH`) really slower on an RTX 5090 under Proton? The source of that note is not in the repo.
11. Is `VICTORY_CLAMP_SYNC` a gain, neutral or a loss on NVIDIA's driver?
12. The README's 9070 XT CPU numbers (preparing about 43 ms on a 5950X). How much is from the older CPU versus Wine?
    No Windows run on the same machine and scene exists.
13. On NVIDIA under Proton, does the `libnvidia-gpucomp` illegal-instruction crash on two compute shaders
    (nv:docs/linux-proton.md) recur with this tree's translations (`SINGLE_LATCH`, getDimensions)? Would a guard for
    0xc000001d help?
14. Is the 1024-px default `VICTORY_TEXTURE_MAX` cap visible in the picture? It is not mentioned in any Linux doc.

---

## 11. Instrumentation & profiling inventory

All of the following are inside `victory.exe`, so they work wherever it runs, Wine included, unless noted. "diag" =
compiled only with `--features diagnostics` (profile `diag`).

| Tool | Where (file:line) | What it measures | How enabled | Overhead | Under Wine/Proton |
|---|---|---|---|---|---|
| tracing log (stderr) | victory-core/src/logging.rs:13-33 | All `tracing::info!` lines; debug/trace only in diag | `VICTORY_LOG` / `RUST_LOG` filter | Low | Yes. run-logged.sh timestamps the console (:28) |
| Frame meter lines (1 s / 5 s) | victory-gpu/src/host.rs:9466-9640 `meter_lines`, `card_clock_line` :856-867 | fps, ms per frame, draws, dropped draws; preparing (copies ms/MB, texture ms/MB); copy-back ms/MB; GPU wait; card busy by our fence clock; indirect and mesh budget notes; refresh waits; card hash and compare passes; port 1 lines (draw.rs:492); twins (descriptor.rs:754) | Always (release too); `VICTORY_METER_THREAD` (on) moves it off the present thread | About 3 ms/s on the present thread, so it was moved | Yes; the basis of all docs numbers |
| HUD panel | host/panel.rs:1-58 | FPS, frame-time graph, GPU/VRAM (`QueryVideoMemoryInfo` local/non-local, `0e301a9c`, `2f5aa980`), RAM, per-core CPU bars | `VICTORY_PANEL=1`, F3 toggles | "costs some" (findings.md:79-80) | Yes (run-logged.sh sets it) |
| Critical path | victory-gpu/src/critical.rs:27 | The three chains per frame (submit, card, present); refresh flushes by part | `VICTORY_CRITICAL_PATH=1` (`de7aef5e`, `6365c8e2`) | Low | Yes (run 62) |
| Timeline (Chrome trace) | victory-gpu/src/timeline.rs:1-24, timeline/record.rs:467 | Spans of our stages, waits and wakers (import wrappers), long kernel calls on the address space, GPU submission begin/end timestamps (host/stamps.rs) | `VICTORY_TIMELINE=<file>` or `<from>,<frames>,<file>`; diag | Only while recording | Yes (run 13 found the 500 ms pipeline wait) |
| Per-list GPU timing | host.rs:1965-1975 `timing()`, :2602 | Each list submitted and waited for alone; slow ones logged with commands (needs DRED for commands); by kind of list (`01400899`) | `VICTORY_GPU_TIMING=1`; diag | Very high (65.7 ms of GPU becomes 127 ms per frame) | Yes (run 67) |
| Compute dispatch timestamps | host/rtstamps.rs:1-12, :88 | GPU time per compute dispatch by pipeline and kind (builder, walks, other) | `VICTORY_RT_STAMPS=1`; diag | Timestamp pairs around every dispatch | Should work (vkd3d-proton timestamps) [unverified] |
| Sampling profiler | victory-loader/src/profile.rs:1-14, :107 | Busiest 28 threads' stacks every N ms in a window | `VICTORY_PROFILE=<from>,<to>,<ms>,<file>`; symbolize with `llvm-symbolizer` and the pdb | Suspend/resume per sample | Yes, but under Wine it only scans the stack heuristically (stacks.rs:176-196) |
| Thread stacks dump | victory-loader/src/stacks.rs:27 | All threads' stacks at given times | `VICTORY_STACKS` | | Heuristic under Wine |
| Copy and memory statistics | victory-gpu/src/copystat.rs:1-40, :598-618, :960-1060 | Submission copies by range and memory kind; write-watch askings and µs; guard faults; memory lines (working set via `K32QueryWorkingSetEx`, private, lists, windows, textures, pool, staging, views, translations, library, our heap, big blocks); periodic address-space walk | Diag; `VICTORY_MEMORY_MAP=<n>` (every n×5 s, default 60, 0 off); `VICTORY_MEMORY_CATEGORIES=1` | The walk takes about 0.9 s and holds the address space lock | Yes [unverified that Wine's QueryWorkingSetEx is accurate] |
| WC statistics and census | wc.rs:42 | Copies up and back by title memory protection (cached, WC, UC); `WC_CENSUS` checks the title does not read card-kept WC data | `VICTORY_WC_STATS=1`, `VICTORY_WC_CENSUS=1` | Read lock per copy | Yes |
| Pipeline stats | pipeline/make.rs (drained :1073-1086; first-use-dropped line :550-560 diag); library.rs:836 `VICTORY_PIPELINE_SLOW_LIST`; `cee78fa7` worker tracing; warm-bad.txt | Pipelines made, loaded, started early; first uses that went without a pipeline; slow compiles; crashed keys | Default and diag lines; `VICTORY_PIPELINE_SLOW_LIST=1` | Low | Yes |
| Dropped and popping draws | popwatch.rs:318 | Draws, dispatches and indirect executions recorded per frame | `VICTORY_POP_ALL=1`; diag | | Yes |
| A/B toggling | ab.rs:26 | Flips named switches every N s within one run; the log sums per phase | `VICTORY_AB=<s>,<switch>,…`; diag | None | Yes (main A/B method in pr440) |
| Frame capture (screenshots) | capture.rs:15 | Presented frames to files (`VICTORY_CAPTURE_WORLD`, `_FRAMES`, `_WORLD_ALSO`) | `VICTORY_CAPTURE=<dir>`; diag | Readback per frame | Yes |
| Frame recorder and replay | replay/record.rs:62-65; docs/replay.md | One frame's full D3D12 work plus memory; `victory replay` with `--timing detailed`, `--buffers`, `--skip-hash-passes`, `--no-barriers`, `--one-submit`, `--pace`, `--reads`, `--images`, `--poke`, `--watch`, `--slots` | `VICTORY_RECORD=<dir>` (+ `_AT`, `_FRAMES`, `_QUEUES`, `VICTORY_REPLAY_HEAP_MB`); diag | 3-10 ms per frame while armed; a 5.4 s stall; about 9 GB per capture | Yes since `f4bfa5b9`; crashes with port 1 on |
| DRED / device-removed book | host.rs:1894-1904; book.rs (diag); tdr.rs | Breadcrumbs, page fault allocations | `VICTORY_D3D12_DRED=light`/full; diag | Light is small | vkd3d-proton has partial DRED [unverified] |
| Misc counters | `VICTORY_BARRIER_GROUPS_LOG` (list.rs:2257), `VICTORY_DSTORAGE_LOG` (dstorage.rs:904), `VICTORY_WATCH_AUDIT` (watch.rs:911), `VICTORY_UPCOPY_CHECK` (host/upcheck.rs:33), `VICTORY_TIMER_LOG` (run.rs:365, frame.rs:296), `VICTORY_WAVE_WHY` (lower.rs:1970), `VICTORY_PLACEHOLDER_MAGENTA` (`d75a6053`), texback counts (`e041261d`) | Specific subsystems | Env | Varies | Yes |
| Scripted input | gameinput.rs:1590-1600 `VICTORY_KEYS` (diag); play.sh `--start` | Reproducible benchmark start | Env | None | Yes |
| memwatch.sh | scripts/linux/memwatch.sh | Every 5 s: MemAvailable, SwapFree, RSS of `victory.exe run`; kills below 3 GiB | Started by run-logged.sh | None | Linux host-side |
| wine-bench | tests/fixtures/wine-bench | µs per Win32 memory call under Wine (1 and 8 threads) | Build and run by hand | | Yes |

**Linux-side tools the docs used** (pr440.md:840-905; the scripts are not in the repo):
- `measure.py`: `/proc` per-thread CPU and wait states 50×/s, wineserver CPU, amdgpu sysfs `gpu_busy_percent`, watts,
  `fdinfo` engine time and VRAM.
- `perf-batch.sh`, `card-log.sh`, `pin-turns.sh` (taskset), `profile-sym.py` (llvm-symbolizer), `frame-stats.py`,
  `ab-stats.py`, `heap-probe` (VK import probing), `peek-run.py` (`/proc/<pid>/mem`), `capture-run.sh`,
  `brightness.py`, `frame-repeats.sh`, `sheet.sh`.
- MangoHud: play.sh sets `MANGOHUD=1` by default (:84).
- `WINEDEBUG=err+all,fixme-all`; `PROTON_LOG`.
- `VKD3D_DEBUG=warn` (to see "Failed to import host memory").
- `RADV_PERFTEST` / `RADV_DEBUG` toggles. RGP (Radeon GPU Profiler) for runs 119-120. perf probes on
  `amdgpu_hmm_range_get_pages` (run 108).
- Not used: Nsight, Tracy, puffin. Only the `tracing` crate (Cargo.toml:30-31).

**What NVIDIA would need instead:**
- Equivalents of sysfs and fdinfo: `nvidia-smi --query-gpu=utilization.gpu,memory.used,power.draw -lms 1000`,
  `nvidia-smi pmon`, NVML.
- Nsight Systems on Linux (`nsys` with Vulkan traces of vkd3d-proton). Nsight Graphics for GPU frame captures of the
  Vulkan stream.
- `VKD3D_DEBUG`, `VKD3D_LOG_FILE`. vkd3d-proton's `VKD3D_QUEUE_PROFILE` and `VKD3D_TIMESTAMP_PROFILE`, if present in
  the build used [unverified].
- MangoHud works the same on NVIDIA.

**Gaps.** What would be needed to attribute frame time and RAM/VRAM to specific subsystems:
1. **Cheap always-on per-stage CPU timing in release builds.** Today the meter has aggregate "preparing / copy-back /
   texture" counters. The detailed split (spans, critical path, timeline) is diag or opt-in, and the diag build itself
   perturbs the numbers (for example the `GetThreadTimes` server calls). A fixed set of rdtsc span counters (watch
   asking, guard waits, protection changes, refresh, descriptor mirror, clamp prep, list translation, submit) reported
   per frame in release is missing.
2. **Wine-cost attribution.** Nothing in-process separates time inside ntdll's `virtual_mutex` (waits vs holds) from
   our own work. `VICTORY_PROFILE` under Wine gives only heuristic stacks. A counter wrapper around `VirtualProtect`,
   `VirtualQuery`, `GetWriteWatch`, `MapViewOfFile*` and VEH faults (count and µs, per thread) would quantify the
   Wine overhead directly. The timeline's "long kernel calls" captures only the long ones.
3. **GPU time per subsystem without serialising.** `VICTORY_GPU_TIMING` serialises every list. Non-intrusive per-pass
   timestamps exist only for compute dispatches (`RT_STAMPS`). Missing: timestamp pairs around our own passes (hash
   and compare, clamps, uploads, preludes) and around the title's lists in normal running, reported per frame.
4. **VRAM by owner.** The HUD splits VRAM only into card buffers and windows vs BVH arenas (`shadow.rs` `vram_breakdown`)
   plus the DXGI budget. There is no per-category VRAM figure for textures, pool, staging, descriptor heaps,
   vkd3d-proton internal memory, or the pipeline cache. Needed: a periodic line summing our live host resources by
   category, and on NVIDIA a comparison against NVML's process usage.
5. **RAM growth over time.** The memory lines are diag-only, print every 5 min by default, and the address-space walk
   itself stalls about 0.9 s. Needed: a cheap release-build line every 30-60 s with RSS (from `/proc/self/status`
   via `Z:`, or `QueryWorkingSetEx` on sampled ranges), shmem (title sections), host-copy bytes in system memory,
   texture copies, list allocators, never-reset lists, and the pipeline library. Plotted over a 1-hour session, that
   would root-cause "memory grows with play time".
6. **Compile stutter attribution.** There is no per-frame "ms waited on pipelines, and which" histogram in release.
   Also missing: a per-pipeline split of translate time vs host PSO time (dxil-spirv plus the driver, by vkd3d-proton
   cache hit or miss).
7. **Cross-platform comparability.** The measurement harness (measure.py and others) is outside the repo and
   amdgpu-specific (sysfs). A checked-in harness with an NVIDIA backend (nvidia-smi/NVML) and a fixed benchmark
   (`VICTORY_KEYS` + `--start` + fixed save) is needed so NVIDIA and AMD runs compare.
