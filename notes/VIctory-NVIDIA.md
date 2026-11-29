# VIctory-NVIDIA — deep-dive notes

Repo: `/home/user/repos/VIctory-NVIDIA` (trustno1-coder/VIctory-NVIDIA), HEAD `d4b5d51` (2026-11-28 13:34 -0800), 1,747 commits (538 merges).
Reference baseline cloned read-only at `/home/user/repos/_upstream/VIctory` (Marvisak/VIctory, HEAD `63bcca4`, 2026-11-26, 692 commits; the NVIDIA repo was fetched into it as remote `nv` for comparisons; none of the four clones was modified).
Evidence labels: `[code-verified path:line]`, `[docs-only]`, `[unverified]`. Paths are relative to the repo root unless they start with `/`.

The title is never named in the README, but the code names it (`PLAY_FRAMEGEN.cmd`, `pipeline/make.rs:197`): it is GTA VI's Xbox Series build v1.0.2.1 (`game_scarlett_master.exe`, BLAKE3 `b99f876b…` in `crates/victory-game/src/lib.rs:39`). Every title patch in this repo checks bytes first and leaves any other build alone.

---

## 0. TL;DR

- **What it is.** The hub fork. Since 2026-11-26 its *file tree* is **foxhound** (readmet3xt-lab), which is itself the "7900 XTX" fork (avatarmanz, author name `local` in git) on top of fxceless's `victory-gta6` squash on top of Marvisak/VIctory `ffe310e` (2026-11-24). NVIDIA's own pre-11-26 work is kept in history only (an "ours"-style merge, `4db4277`), and its own additions since then sit on top: about 37 own commits and about 100 merged community PRs (11-26 to 11-28).
- **Topology trap for merging.** The other forks' bases (`0a43566532` for RDNA4-linux, `6a31e431e7` for the megafork) are on the **discarded old line**, not on the live first-parent line. `0a43566`'s tree is byte-identical to `aebe5a0` on the live line (the history was rebased, 611 commits duplicated), so a 3-way merge from `0a43566` is clean in content. A merge from `6a31e43` is not: NVIDIA's live tree has **deleted** the old line's own work (for example `crates/victory-loader/src/hooks.rs` and `crates/victory-shader/src/emit/halves.rs`), so git reads it as NVIDIA reverting the megafork's base. See §1 and §9.
- **Windows program; Linux = Wine/Proton + vkd3d-proton (confirmed).** It is a PE built for `x86_64-pc-windows-msvc` only (`rust-toolchain.toml`). On any other target `run()` just errors out (`apps/victory/src/run.rs:789-792`), and almost every GPU, HLE and loader module is `#[cfg(windows)]`. There is real, if thin, Proton support: `on_wine()` checks (`apps/victory/src/main.rs:144`, `crates/victory-hle/src/modules/xmem.rs:38`), vkd3d-proton fixes (`pipeline/host.rs:118-125`, `pipeline/library.rs:509-515`) and a two-minute test on an RTX 5080 with driver 620.73 (`docs/linux-proton.md`).
- **Most valuable for our goal (1): the NVIDIA wave32 work.** NVIDIA GPUs have 32-lane waves, while console shaders are often wave64. The recompiler has a whole retry ladder for wave64 programs on 32-lane hosts (`crates/victory-shader/src/emit/mod.rs:619-1060`), a static LDS hazard prover (`emit/lds.rs`, PR #43, about 4,000 lines), "own-bits" wave-OR proofs (`emit/own_bits.rs`) and per-shader widening for named digests. 24 of about 25,760 programs still have no wave32 lowering (`docs/findings.md`, RTX 5090 D section). `[code-verified]`
- **Most valuable (2): descriptor-heap handling for NVIDIA's 1,000,000-view cap.** The host view heap is probed, and dynamic slots are carved inside the cap (`crates/victory-gpu/src/descriptor/host.rs:2200-2360`). This is what stopped thousands of dropped draws per frame. `[code-verified]`
- **Most valuable (3): DLSS SR, DLSS FG (2x to 6x) and Reflex through Streamline,** plus an FSR3 FG fallback and an MFG-Unlocker mod loader. The title's FidelityFX dispatch is interposed and DLSS runs in its place (`crates/victory-gpu/src/streamline.rs`, `crates/victory-hle/src/modules/fidelityfx.rs`). On Series X this needs title patches that turn on the FidelityFX path (`apps/victory/src/native_1440p.rs:206`). `[code-verified]`
- **Most valuable (4): the submission machinery.** THIN deferred list recording, the async submission "line", late wait and relay, card steps, card-side hashing of buffer copies, and multithreaded landing. The measured bottleneck on every RTX card is **CPU (the submitting thread)**, not the GPU. RTX 5080 at 1440p DLSS Perf: about 35 fps median; RTX 5090 D at 4K DLSS Balanced: about 20-22 fps rendered, 72-87 fps with FG 4x (`docs/findings.md`). `[docs-only numbers]`
- **Most valuable (5): input.** GameInput is implemented in HLE. Sources: XInput slots, DualShock 4 / DualSense / DualSense Edge read **directly over HID** (USB and BT, with rumble), mouse+keyboard through `bindings.ini`, and a keyboard stand-in pad. By default all of these merge into one pad that never disconnects (`crates/victory-hle/src/modules/gameinput.rs:1-7, 263`, `gameinput/playstation.rs`). There are no PlayStation button prompts. `[code-verified]`
- **Memory is the weak point.** The design keeps up to three copies of GPU-visible title memory: title RAM, host system-memory copies, and VRAM card copies with "before" twins. Measured process commit on an RTX 5090 with 32 GB RAM was **26-34 GiB** (`docs/bug-journal.md`). VRAM fills to the DXGI budget by design. There are levers: `VICTORY_VRAM_BUDGET_MB` (`crates/victory-gpu/src/host.rs:878`), the memory stack on by default since 11-28, and more (§4.6).
- **Critical Linux findings (new, not in any doc):**
  - (a) Upstream fix `e04c078` (#2143, "constant table starts after its instructions — GBs of NVIDIA video memory under vkd3d-proton") is **missing**: `crates/victory-shader/src/emit/lower.rs:2464-2505` still builds the table from offset `first`.
  - (b) Internal shaders (indirect-argument clamp, compose, ambient, plane pass, GPU detile) are compiled at run time with `D3DCompile` from HLSL with `[RootSignature(...)]` (`crates/victory-gpu/src/indirect.rs:47-81, 306-345`). If Wine's builtin `d3dcompiler_47` refuses that, **all indirect draws are dropped** (`indirect.rs:251`). `[unverified on Proton]`
  - (c) The menu restart and all downloaders need `powershell.exe` (`crates/victory-gpu/src/host/menu.rs:795`, `apps/victory/src/play.rs:462-740`).
  - (d) Every title reservation is `MEM_WRITE_WATCH` (`crates/victory-hle/src/modules/xmem.rs:136-141`). Wine emulates write-watch with page faults, which is a likely CPU cost on Linux. `[unverified]`

---

## 1. Identity and lineage

**Merge-base with Marvisak/VIctory:** `ffe310e` (2026-11-24 10:53 +0100, "Shaders: the console's waterfall loop over a first-lane table offset"). From there:

| | Count |
|---|---|
| NVIDIA commits after MB | 1,534 |
| …of them only on the discarded old line | 443 |
| …on the live line | 1,091 (754 non-merge) |
| Upstream commits after MB | 479 |
| …non-merge, unique subjects | 342 |
| …of those found in NVIDIA by subject | 90 (re-applied by hand, e.g. `329df7a` "VIctory's 88 commits fitted in", `38410b8`) |
| …not found by subject | 252 |

Subject matching under-counts, because many upstream fixes were re-done under other wording. Verified examples: depth bounds is present (`crates/victory-gpu/src/draw.rs:1856`), as are `ds_bpermute` scoping and `v_sad`/`v_msad`. Verified missing: #2143 (`e04c078`) and #1430 (`fd94726`). Others, unchecked, include #2468, #2306 (discard), #2395 (POPS), #2484 (straddling writes), #2462 and #2449.

Tree size against the MB: `git diff --shortstat ffe310e HEAD` gives 279 files, +179,909 / −4,985 lines. `victory-gpu` grew from 15.7k to 130k lines of Rust, `victory-shader` from 26.4k to 62.4k, `victory-hle` from 18.0k to 28.7k. (Upstream HEAD today: gpu 35.3k, shader 48.5k.)

**Live first-parent lineage (oldest first):**
1. **Marvisak/VIctory** to `45c6e80` / `ffe310e` (11-23 to 11-24), including about 80 upstream PR merges.
2. **fxceless "victory-gta6"**: `6fa814f` (11-24 13:02) is one squash of +32,334 lines on `ffe310e`. It brought world rendering, lighting, frame rate and memory work on an RTX 4070, plus XCL's console-instruction emulation (`crates/victory-loader/src/console_insn.rs:5`), the BVH emulation (`crates/victory-shader/src/bvh.rs`, `emit/intersect.rs`) and `spill.rs`. It was followed by about 20 fxceless commits.
3. **`local` = the 7900 XTX fork (avatarmanz/VIctory-7900XTX)**, 183 commits on 11-24 and 11-25, RX 7900 XTX (`docs/findings.md` first section; codec_d's `f5847e6` calls it "VIctory-7900XTX (0a43566)"). It added THIN, the relay and landing, card steps, texture pools, the frame replayer, the timeline, the ambient stand-in, BVH builder translation, write sites and hand-merges of upstream. It ends at `aebe5a0` "README: where it is cloned from" (11-25 16:14). **That tree equals `0a43566532`** (`git diff 0a43566532 aebe5a0` is empty), where RDNA4-linux branched; the two histories are rebased copies of each other (611 commits each, merge-base `934e67f`).
4. **codec_d (cool_fox) "pareto-residency"**, `f5847e6..545f890`, 6 commits on 11-25 for RTX 5090 and 32 GB RAM: two-plane compose, fallback heaps, TablePlan, a residency guard, 256 MiB DirectStorage staging, WaitOnAddress fence wakes, the NVIDIA Wave32 lowering port, staging admission and pool back-off, and `Play-VIctory.cmd`.
5. **readmet3xt-lab "foxhound"**, about 70 commits on 11-26 and 11-27 ending at `02fc18a`: DLSS and DLSS-FG through Streamline, FidelityFX interposing, Series X 1440p, VRAM-budget-sized card copies, texture-queue lock work, heap-sync switches, soft views, `VICTORY_LEAVE_OUT`, wave64 multi-wave meets, early depth and the reflection stand-in. Also late `local` commits merged via foxhound: the frame-rate switch (`bacb402`, `45f6250`) and "Renderer port 1" (`9075710`).
6. **trustno1-coder (NVIDIA)**, from `22c6be2` (11-26 19:41): the F1 menu, live FG 2x-6x, no fps cap and the FPS line. Then `4db4277` merges the old NVIDIA `main` (`b190242`) with **the foxhound tree kept** (`git diff 22c6be2 4db4277` is empty). Then own work (F3 panel everywhere, FSR3 FG, Agility SDK handling, MFG Unlocker, save sharing, PS4 pads, the memory stack) and about 100 PR merges on 11-27 and 11-28 (full list in `git log --first-parent 02fc18a..HEAD`).

**Old (discarded) NVIDIA line:** `0a43566 → 7997a20 … 6a31e43 → 9e7ab9d → 6395727 → b190242` (11-25 15:42 to 11-26 18:11). trustno1's first NVIDIA work went here: `VICTORY_DYNAMIC_SLOTS`, the Series S interface plane, `hooks.rs` (`VICTORY_RENDER_SCALE`, `VICTORY_OWN_UPSCALER`, `VICTORY_NO_WATCHDOG`), `VICTORY_BVH_MISS`, the `play-*.ps1` launchers, `VICTORY_ADAPTER`, PRs #1-#13, and "CGBJ's renderer, DLSS, F1 menu, FG, RT switch" (`6395727`). `git diff --stat 0a43566 6a31e43`: 51 files, +3,683. Some of these were re-implemented in the live tree (`VICTORY_BVH_MISS`, `VICTORY_ADAPTER`, `scrub_nan`, dynamic slots). **`VICTORY_RENDER_SCALE`, `hooks.rs` and `emit/halves.rs` are not in HEAD.**

**What NVIDIA gained after the other forks' bases:**
- **After `0a43566532` (RDNA4-linux base):** everything on the live line after `aebe5a0`, 334 non-merge commits. `git diff --shortstat 0a43566532 HEAD`: 189 files, +63,946 / −2,869. That covers all of codec_d (step 4), all of foxhound (step 5) and all of trustno1 plus the PRs (step 6). RDNA4-linux may have pulled some of it from `mega/main`; check its notes.
- **After `6a31e431e7` (megafork base):** content-wise **the entire foxhound-based tree** (`git diff --shortstat 6a31e43 HEAD`: 208 files, +63,866 / −6,268), and 754 live non-merge commits are unreachable from it. It also includes the removal of the old-line files listed above.

**Why forked:** to make the title playable on GeForce RTX: draws dropped by NVIDIA's view-heap cap, wave64 shaders, DLSS/FG, an F1 menu for non-technical players (README "What this fork brings"). It moved to foxhound because foxhound ran "the same rooms at close to twice the frame rate" (README "The base since 2026-11-26"). `[docs-only]`

**Authorship:** 559 `local`, 200 Marvis, 180 trustno1-coder, 91 readmet3xt-lab, 37 fxceless, and a long tail of PR authors. Many commits carry "Co-Authored-By: Claude …".

### 1.1 The foxhound move: its origin, and what it changed against the old NVIDIA line (verified)

**The merge.** `4db4277` (2026-11-26 19:41 -0800, "Merge the fork's main until 2026-11-26 into the foxhound base") has two parents:
- 1st parent `22c6be2` (trustno1's first commit on the foxhound tree);
- 2nd parent `b190242` (old NVIDIA `main`).

Its tree is `f83f2a38`, the **same tree as `22c6be2`** (`git rev-parse 4db4277^{tree} 22c6be2^{tree}`). `22c6be2` sits on top of foxhound's `02fc18a` (tree `16dea52f`). So nothing of `b190242`'s tree was kept: the old line survives in history only. `git diff --shortstat 4db4277^2 4db4277` gives **112 files, +18,106 / −7,705**.

**Consequence.** `0a43566532` (RDNA4-linux base) and `6a31e431e7` (megafork base) are ancestors of HEAD **only through parent 2**, and HEAD's code descends from foxhound. It helps that `0a43566`'s tree equals `aebe5a0`, which *is* on the foxhound first-parent chain (the history was rebased, as described above). RDNA4-linux therefore shares HEAD's code **up to `aebe5a0`** and lacks everything after it. The megafork shares that too, plus about 3.7k lines of old-line work that HEAD does not have.

**Where foxhound comes from** (first parents):
1. Marvisak `ffe310e`
2. fxceless `6fa814f` (victory-gta6 squash, RTX 4070)
3. `local` = avatarmanz VIctory-7900XTX, 183 commits ending at `aebe5a0`
4. codec_d / cool_fox "pareto-residency" (`f5847e6` "Merge VIctory-7900XTX (0a43566) with RTX 5090 fidelity & 32 GB RAM optimizations" … `545f890`)
5. readmet3xt-lab foxhound (`2f0fbe1` … `02fc18a`), which also merged late `local` work (frame-rate switch `bacb402`/`45f6250`, renderer port 1 `9075710`)

foxhound was tuned on an RTX 4070 SUPER (`docs/README-foxhound.md`).

**What the move changed, old line (`b190242`) → foxhound tree (`4db4277`), by theme** (files from `git diff --stat/--name-status 4db4277^2 4db4277`):

| Theme | Gained (foxhound + codec_d + late `local`, plus `22c6be2`) | Lost (old-line-only, not in HEAD) |
|---|---|---|
| DLSS / FG | foxhound's own Streamline integration: `streamline.rs` rewritten (3,972 lines changed), new `streamline/abi.rs` (hand-written SL 2.14 ABI) and `streamline/plan.rs`, `crates/victory-hle/src/modules/fidelityfx.rs` (FFX interposer), `docs/dlss.md`; FG 2x-6x via `22c6be2` | The old line's CGBJ / cool_fox DLSS from `6395727`: `crates/victory-gpu/src/dlss.rs`, `fg.rs`, `stretch.rs`, `crates/victory-hle/src/modules/ffx.rs` (deleted) |
| Resolution / upscaler path | `apps/victory/src/native_1440p.rs` (Series X 2560x1440 and the FidelityFX path on Series X, from DexNom) | `crates/victory-loader/src/hooks.rs` (`VICTORY_RENDER_SCALE`, `VICTORY_OWN_UPSCALER`, `VICTORY_NO_WATCHDOG`, from `afd84de`) |
| Frame rate | `crates/victory-loader/src/frame_rate.rs` (the title's 30-fps setting patched), `frame.rs` overrides (`2f0fbe1`, `bacb402`) | — |
| Title-memory tracking | `watch.rs` +967 (soft views `fb838e8`, unlocked faults `3f55056`, hot-block rest `71fb272`), `xmem.rs` +1,282 (codec_d residency and commit handling, soft views), `safecopy.rs`, `port.rs` (renderer port 1), `heap_marks.rs`, `inplace.rs` | — |
| Descriptors / textures | `descriptor/host.rs` +1,360 (texture-queue lock work, `HEAP_SYNC_FIRST`/`SYNC_IN_PLACE`/`SPANS_QUICK`/`SYNC_FINE`/`AT_SUBMIT`, codec_d TablePlan and fallback heaps), `texture.rs`, `pool.rs` (back-off `efeef1d`), VRAM-budget-sized card copies (`2203538`) | Old-line dynamic-slot and interface-plane variants (`7997a20`, `a9632bc`); HEAD has its own versions (dynamic slots from `local` `b9672fd`; two-plane compose from codec_d `f5847e6`) |
| Submission | `queue/behind.rs` (spread-work wakeups, kept batches), `host/two_queues.rs` (plan only), `indirect/merge.rs`, `external.rs`, `VICTORY_HELPER_PRIORITY`, `VICTORY_WC_NO_BACK` | — |
| Shaders | `emit/lower.rs` +863 and `emit/mod.rs` +284 (wave64 groups of several console waves `4f49709`, volumetric widen `eeb17cc`, LDS-order meets `89cfae2`, early depth `41b4a05`, `VICTORY_FILTER_3D` + `filter3d_tests.rs`) | `crates/victory-shader/src/emit/halves.rs` (old-line wave32-halves helper) and the old-line `valu_tests` additions |
| Lighting stand-ins | `ambient.rs` +358 (reflection stand-in `2db59d4`, `AMBIENT_ONCE`), `VICTORY_LEAVE_OUT` (`672442b`) | `scripts/rt_off_hashes.txt` |
| UX / launch | `scripts/play-foxhound.ps1`, `fullscreen.ps1`, `Play-VIctory.cmd` (codec_d), F1 menu + FPS line (`22c6be2`, menu.rs/font.rs) | `scripts/play-S-*.ps1` / `play-X-*.ps1` (10 per-resolution launchers), `build-nvidia.ps1`; old `play-nvidia.ps1` content (now a 3-line wrapper) |
| Diagnostics | `scripts/faultbook.py`, `examples/capture_probe.rs`, `lut3d_probe.rs`, `docs/bug-journal.md`, `docs/README-foxhound.md` | — |

### 1.2 Where each post-11-25 gain came from (relevant to porting RDNA4-linux onto HEAD)

Introducing commits were found with `git log -S'"VICTORY_X"' HEAD ^b190242`. "Pre-base" means the code is already in RDNA4-linux's base (an ancestor of `aebe5a0`); only later changes, such as launcher defaults, are new.

| Feature (§3 ref) | Origin | Commit | In RDNA4 base? |
|---|---|---|---|
| THIN (A1), ASYNC_SUBMIT (A2), LAND (A3), CARD_STEPS (A4), CARD_BUFFERS_MIN_KB (A5), WRITE_SITES (A7), PATCH_WAITS (A8), TEXTURE_POOL / UPLOAD_AHEAD (A10), INDIRECT_BATCH (A11), PIPELINE_BOOK (A14), DYNAMIC_SLOTS (B2), AMBIENT (B3), TEXTURE_BACK (B6), PANEL, TIMELINE, RECORD, ONE_PAD | `local` (7900 XTX) | `4fa9655`, `92cce2a`, `590af7c`, `e4670d9`, `e3fa9c6`, `2ad419b`, `9ec6973`, `dd33079`, `1cfc476`, `ce3c03a`, `2f22f6e`, `b9672fd`, `1316d08`, `41d9b5b`, `edcde68`, `7c62f5b`, `59a556e`, `e878a2d` | **yes** (tuning since: launcher defaults, PRs) |
| RELAY, WAVE_WIDE / own-bits wave32 core, SHADER_OPT, CARD_WINDOWS_MB | fxceless | `6fa814f`, `af8f4c6`, `d7823e8` | **yes** |
| Two-plane compose, TablePlan / fallback heaps, residency guard, DSTORAGE_STAGING 256 MiB, WaitOnAddress fence wakes, Wave32 port, pool back-off | codec_d (cool_fox) | `f5847e6`, `45e90f4`, `3bcc96f`, `933b382`, `efeef1d` | no |
| Frame-rate switch (A13: `FRAME_INTERVAL_MS`, title rate patch), renderer port 1 | late `local`, via foxhound | `bacb402`, `45f6250`, `9075710` | no |
| DLSS SR + DLSS FG + Reflex (C1, C2), FFX interposer, 1440p (`NATIVE_1440P`), HEAP_SYNC_* (A6), SOFT_VIEWS (A7), HELPER_PRIORITY (A9), WC_NO_BACK, LEAVE_OUT (A15), EARLY_DEPTH (B5), AMBIENT_SPECULAR (B3), wave64 multi-wave meets, `FRAME_INTERVAL_US`, sampler-order groundwork, card copies from the VRAM budget (E2), texture-queue lock work | **foxhound** (readmet3xt-lab) | `fc8b9ca`, `d11233a`, `4fcaebd`, `9a79132`, `66f7e54`/`769fe52`/`96dfd9b`/`d2e24b3`, `fb838e8`, `002cf4a`, `50c15a1`, `672442b`, `41b4a05`, `2db59d4`, `4f49709`, `2f0fbe1`, `2203538`, `abf1020`/`2ad55e6` | no |
| F1 menu, FG 2x-6x (`FRAMEGEN_X`), FPS line, F3 in every build, water light (`35c1560`), FSR3 FG (C3), MFG Unlocker (C4), Agility SDK (C5), `VICTORY_HOME`, save share, PS4-pad port, memory stack + `VRAM_BUDGET_MB` + `SAMPLER_ORDER` (E1, E4), tearing (C7), Wine D3D12-check skip (D1) | **NVIDIA own** (trustno1) | `22c6be2`, `35c1560`, `29d8dbf`, `0cef07e`, `0f0ada1`/`f3534e6`, `e69e39c`, `c1cbdc9`, `64d4931` (memory stack credited to "skornuta"), `8fc2254`, `f678275` | no |
| DualSense HID (#20), MnK (ItsMK1, `4715a42`), window/input (#17), DPI/ultrawide (#132), Skip Bink (#26), `BVH_MISS` (#82, vvzxcvv `0721b91`), `NAN_SCRUB` (vvzxcvv `dbe0895`), LDS hazard analysis (#43), DXIL optimiser (#42), GPU detile (#36), upload/shared pools (#991, `UPLOAD_POOL_MB`), CPU placement and submit core (#1093), proton null blob (`d937776`), Linux doc (`73ce91d`), about 90 more | **community PRs merged by NVIDIA** (11-26 to 11-28) | see the PR table via `git log --first-parent 02fc18a..HEAD` | no |

**Porting note for RDNA4-linux's Linux work.** The files Linux work most likely touches were heavily rewritten after its base. `git diff --stat 0a43566532 HEAD`:

| File | Lines changed |
|---|---|
| `descriptor/host.rs` | +3,841 |
| `draw.rs` | +3,612 |
| `host.rs` | +3,320 |
| `emit/lower.rs` | +2,269 |
| `shadow.rs` | +1,944 |
| `watch.rs` | +1,381 |
| `xmem.rs` | +1,360 |
| `apps/victory/src/play.rs` | new, 1,274 |
| `emit/mod.rs` | +778 |
| `gameinput.rs` | +481 |
| `list.rs` | +425 |
| `main.rs` | +381 |
| `lifecycle.rs` | +354 |
| `run.rs` | +337 |
| `indirect.rs` | +210 |
| `upload.rs` | +207 |
| `pipeline/library.rs` | +141 |
| `pipeline/host.rs` | +28 |

Expect hand ports of intent rather than clean cherry-picks, except for small, local fixes in `pipeline/host.rs`, `pipeline/library.rs` and `indirect.rs`.


---

## 2. Architecture as this repo has it

### 2.1 Crates (Rust line counts at HEAD)

| Crate | Lines | Purpose | Key files / types |
|---|---|---|---|
| `apps/victory` | 5.7k | The CLI `victory.exe`. A bare double-click means `play` (`apps/victory/src/main.rs:433-435`). | `main.rs` (Agility-SDK exports `D3D12SDKVersion`/`D3D12SDKPath` at :49/:200; `on_wine` :144; `match_d3d12_core` :163; subcommands :216-405), `play.rs` (launcher, settings, downloads), `run.rs` (`run()` :106, the end-to-end start), `native_1440p.rs` (title patches for 1440p and the FidelityFX path), `translate.rs` / `warm.rs` (shader and pipeline precompile), `replay.rs` (diag), `census.rs`, `inspect.rs` |
| `victory-core` | 0.5k | Config (`victory.toml`, `VICTORY_HOME`/`GAME_DIR`/`CACHE_DIR`/`DATA_DIR`), the asset-policy runtime guard `ensure_outside_repo`, tracing setup | `config.rs`, `policy.rs`, `logging.rs` (`VICTORY_LOG`, `VICTORY_LOG_FILE`; debug and trace only in `diagnostics` builds) |
| `victory-pe` | 1.6k | Read-only PE32+ and COFF import-library parser | `image.rs` (`ImageInfo`), `implib.rs`, `layout.rs` (raw header offsets) |
| `victory-loader` | 5.8k | Runs the title's x86-64 code natively in-process | `prepare.rs:92` (marks the exe as a DLL, zeroes the entry, empties imports, detaches TLS callbacks, neutralises the TLS reloc for Wine's rebasing at :146), `windows.rs:55` (`LoadLibraryExW` of the patched copy written to the cache, `bind_imports` :222), `tls.rs` (slot-0 TLS redirect), `threads.rs` (DLL_THREAD_ATTACH fan-out), `thunks.rs` (stubs for missing imports), `console_insn.rs` (emulates and patches Zen-2-only instructions: clzero, monitorx/mwaitx, rdpru, extrq/insertq, clwb), `write_sites.rs` (look-before-write stubs), `frame_rate.rs` (patches the title's 30-fps setting), `crash.rs` (crash log, `module+rva` stack walk) |
| `victory-hle` | 28.7k | The console API: about 30 modules registered in `modules/mod.rs:46-79`, resolved first, then the host allow-list (`host.rs:17-58`), then title DLLs, then stubs | `kernel.rs`, `xmem.rs` (3.8k: virtual and physical memory, sections, placeholders), `files.rs` (G:/T: drives), `dstorage.rs` (3k: DirectStorage with zlib/BCPack), `gameinput.rs` + `gameinput/playstation.rs` + `mnk.rs`, `audio.rs`/`apu.rs`/`dsp.rs` (XAudio2 passthrough, XMA, SHAPE DSP), `xgamesave.rs`, `xasync.rs`, `xuser.rs`, `xstore.rs`, `net.rs` (loopback only), `lifecycle.rs` (window, suspend, relaunch, fullscreen, mouse capture), `d3d12x.rs` (`D3D12XboxCreateDevice` → `victory-gpu`), `fidelityfx.rs` (FFX interposer), `bink.rs` (movie skipper), `media.rs` (MF passthrough) |
| `victory-gpu` | 130k | D3D12.X → host D3D12: objects, command lists, queues, memory copies, descriptors, pipelines, present, DLSS/FG, F1/F3 overlays | See §2.2 |
| `victory-shader` | 62.4k | Console DXBC+XDAT+GFX10 code → PC DXIL (SM 6.6) | `native.rs` (XDAT/XBCH/FSSM unpack), `gfx10/` (decoder, SP3 printer), `ir.rs` (one-to-one SSA), `structure.rs` (EXEC removal and structurisation), `resource.rs` (descriptor tracing to root params), `spill.rs`, `io.rs`, `emit/` (`lower.rs` 15k lines, `bitcode.rs` + `bitcode/opt.rs` optimizer, `wave.rs`, `lds.rs`, `own_bits.rs`, `intersect.rs`, `rect.rs`, `container.rs` (hash, PSV0), `validator.rs` (dxil.dll, tests only)) |
| `victory-formats` | 6.4k | Pure codecs | `texture.rs` (GFX10.3 tiling after addrlib, every swizzle mode since #932), `bcpack.rs` (+ the asset-policy-excepted `bcpack-tables.bin`), `xma.rs` (after FFmpeg wmaprodec) |
| `victory-pipeline` | 0.3k | Content-addressed cache with atomic writes | `cache.rs` |
| `victory-game` | 0.3k | Title-specific build identity and code patches | `lib.rs:39-65` (two "upscaler choice" patches, Series S keeps type 6), `sgd5.rs` |
| `xtask` | 0.4k | `cargo xtask policy` (allow-list of file types, size and binary checks), git hooks | `policy.rs` |
| `tests/fixtures/hle-probe` | 0.1k | A stand-in title for loader tests | |

### 2.2 `victory-gpu` internals (by concern)

- **Object model.** Console objects are `#[repr(C)]` with a vtable of fixed slots (`crates/victory-gpu/src/object.rs:42-60`). The title's inlined D3D12.X code writes packets only while its "put pointer" is below a limit. **All our limits are 0, so every command arrives as a call** (`crates/victory-gpu/src/lib.rs:3-7`, `list.rs:1-6`). Device: `device.rs:128` `create`, `configure_virtual_memory` :200. DXGI side: `dxgi.rs` (one adapter, reported to the title as AMD `0x1002`, `dxgi.rs:142`).
- **Host device** (`host.rs:904 create()`). Adapter choice: the card with the monitor, else the most VRAM, else `VICTORY_ADAPTER` (`crates/victory-shader/src/emit/host.rs:78-115`). Feature level 12_0. It requires SM 6.6 and directly indexed heaps or exits with code 3 (`host.rs:11951-11970`). Then it primes static samplers (`pipeline/samplers.rs:94`), queries the wave lane range and feeds the translator (`host.rs:1013-1024`), hands the device to Streamline (`streamline::device_made`), makes **one DIRECT queue** and a fence, and reserves low address space (`upload::reserve_early`). The compute queues the title uses are only *planned* for a second host queue (`host/two_queues.rs`, `VICTORY_ASYNC_QUEUE=plan`); a copy queue exists for texture first-uploads (`texture/ahead.rs`).
- **Command lists** (`list.rs`). `create_list` :646 / `create_list_x` :669. Each method mutates `draw::State` (`with_state` :152). Draws and dispatches (`list.rs:1895-1981`) go to `draw.rs:5267 draw()` / `:4064 dispatch()`, which at each draw: binds the host pipeline and our root signature, writes the user-data root constants the translated shader reads, makes the host copies of vertex, index, constant and view buffers current, makes descriptor tables current, and transitions textures. Waits on memory values (`wait_value` :2256), bottom-of-pipe writes (`write32/64` :2421), indirect execution (`execute_indirect` :2012), `copy_*` / `resolve` / `clear_*`. **THIN mode** (`list/thin.rs:45`, launcher default on): calls only append words to a stream, and our threads replay them into a host list (hands over every 1,024 words, `thin.rs:41`). `VICTORY_THIN_BAKE=2` translates the decoration-bake lists at call time (PR #620).
- **Queues / submission** (`queue.rs:608 execute`, `:732 execute_x`). Lists are detached (`list::detach` :587) and either submitted on the title thread or put in the **line** (`queue/behind.rs`, served in order by our thread; THIN turns it on). `host.rs:6245 submit()` holds one submission lock. "Preparing" a submission means:
  1. card steps planned (`host/card_steps.rs`);
  2. a wait for flights it reads from (`late_blocked`, `settle`);
  3. descriptor-heap sync (`descriptor.rs:353 begin_sync_heaps` / :516);
  4. shadow refreshes from write-watch and guards (`shadow.rs:3565 refresh`);
  5. texture detile and upload;
  6. `ExecuteCommandLists` (`host.rs:6552/6607`).
  With `late()` (`host.rs:2979`, on through `VICTORY_RELAY=2`) submissions fly ahead. A relay thread lands them (`relay_worker` :4142, `relay_land` :5618, `land.rs`): it fetches what shaders wrote from card copies and merges it into title memory (dword diffs, AVX2 compares, `safecopy::merge`). Fences and the title's bottom-of-pipe writes are signalled only after landing.
- **Title memory and copies** (the core cost centre, `docs/findings.md` "The one idea behind most of it"). Title memory is ordinary process memory that the host GPU cannot read, so:
  - `watch.rs` tracks title writes: `GetWriteWatch` (:343-356) on write-watched reservations, and **read-only guards plus a vectored handler** (`on_write` :3280, installed first at :3406) on physical-page views, which cannot be watched. One page may show at several addresses; all views are guarded and opened together.
  - `shadow.rs` keeps host copies of title buffers: a persistent system-memory buffer per buffer on first use, refreshed by 64 KiB pages or 4 KiB parts. Copies of buffers of 64 KiB and up go to **card copies** in VRAM (`card_limits` :236, launcher `VICTORY_CARD_BUFFERS_MIN_KB=64`), with "before" twins and card-side hash compares to find what shaders wrote. `gpu_writes` :3631.
  - `memory.rs` pages raw-address memory (BVH structures) into 64 MiB arenas, with a page directory on the card.
  - `upload.rs` gives `allocate_upload` memory inside [4 GiB, 2^37) (`reserve_space` :154), because translated shaders have 40-bit addresses.
  - `inplace.rs` (OpenExistingHeapFromAddress probe and census) and `port.rs` (opt-in: the title's 32-bit graphics heap used in place).
  - `titlewrite.rs` and `write_sites.rs` cut write faults.
- **Textures** (`texture.rs`, `pool.rs`, `tiles.rs`, `texture/ahead.rs`, `gpudetile.rs`, `texback.rs`). A title texture lives tiled in title memory. On change, which is found by write-watch or by hashing for physical views, it is detiled on the CPU (or on the card with `VICTORY_GPU_DETILE`) into staging and copied into a host texture cut from 64 MiB pool blocks. A per-frame **texture queue** (`descriptor/host.rs`, `TextureQueue`) admits uploads against the VRAM budget (`resource.rs:2340-2430 room_line`). Textures that the CPU reads back (the ocean height map) are copied back into title memory (`texback.rs`, default on).
- **Descriptors** (`descriptor.rs`, `descriptor/host.rs` 8.9k). Title heaps are zeroed memory and handles are addresses, with 32-byte views and 16-byte samplers (RDNA2 sizes, `descriptor.rs:1-7`). Host shader-visible heaps mirror the title heaps **slot for slot**, because translated shaders index `ResourceDescriptorHeap[]` at the console index. The mirroring happens at view creation and copy, at "heap sync" before a submission, and lazily per table. `probe_view_limit` (`descriptor/host.rs:2237`) tries 2^22 (raw twins), then 2^21, then **1,000,000 (NVIDIA)**. The null slot sits at the end and every shader clamps indices to it. Dynamic slots for per-draw tables: `DYNAMIC = 2^18` (:2286), capped at 2^19 inside the 1M cap (:2292-2335).
- **Pipelines** (`pipeline.rs`, `pipeline/host.rs`, `make.rs`, `library.rs`, `known.rs`, `samplers.rs`).
  - Title pipeline creation only records containers and state: about 60k-84k are created, about 2k are drawn with (`pipeline.rs:6-10`, `known.rs:6-8`).
  - A host pipeline is made **on first draw by worker threads**: 2/3 of the cores, clamped to 2-16 (`make.rs:740-752`). Each title frame may wait **500 ms** in total (`make.rs:395-404`, `VICTORY_PIPELINE_WAIT_MS`); screen passes get 10 s (`:409-412`). After that, the draw or dispatch is **dropped**.
  - Compute dispatches wait for their pipeline by default (`VICTORY_PIPELINE_COMPUTE_WAIT`, `:478-482`, PR #243).
  - Our own root signature: per-stage root constants for user data, root views, static samplers, directly indexed heaps (`pipeline/host.rs:1-6`). Geometry and tessellation stages are refused (`pipeline/host.rs:429-433`).
  - Compiled pipelines go to an `ID3D12PipelineLibrary1` file, mapped and not read (`library.rs:1-60`, `open` :518), keyed by BLAKE3 of the host description.
  - Titles' pipelines are listed (`known-pipelines.bin`, `VICTORY_PIPELINE_BOOK=1`) for `victory warm` / `preload`, which build them in child processes.
  - Static samplers are made in a fixed order per process so the NVIDIA driver cache hits (`samplers.rs:1-40`).
  - Leave-out rules: `VICTORY_LEAVE_OUT`, water light, and dead-RT passes when there is no BVH (`make.rs:150-246`).
  - Scene-critical pipelines are made at creation (`scene_input` :250-272, including the head blend-shape map `61e54e90adccaf6a`).
- **Shader cache** (`shader_cache.rs`). The key is the translator's BLAKE3 (`build.rs`) plus the translation switches (`shader_cache.rs:46-110`: `VICTORY_WAVE_WIDE`, `BVH_MISS`, `NAN_SCRUB`, `EARLY_DEPTH`, …) plus the host view limit and wave width. Translation happens on first use, or ahead with `victory shaders`.
- **Present** (`queue.rs:941 present`). PresentX planes: one plane is copied to our swap chain, and Series S uses two planes composited (`compose.rs`, `queue.rs:694-711`, 72-byte retail stride). Swap chain: `host.rs:11095-11160`, FLIP_DISCARD with **ALLOW_TEARING on by default** (`host.rs:10139`, `VICTORY_TEARING=0` to turn it off). It goes through Streamline's factory and queue proxies when FG is ready, or through FidelityFX's frame-interpolation swap chain for FSR3 FG. Frame pacing is our clock (`frame.rs`), patched together with the title's own rate (`crates/victory-loader/src/frame_rate.rs`).
- **Overlays.** F1 menu (`host/menu.rs`, items :150-201, actions :202-210), F3 panel (`host/panel.rs`), FPS line and the start notice. They are drawn on the swap-chain buffer with our 5x7 font (`host/font.rs`).
- **Other:** `indirect.rs` (GPU clamp of indirect records into scratch, our HLSL, batching), `ambient.rs` (indirect-light and reflection stand-ins), `cores.rs` (CPU-set placement), `tdr.rs` (logs TDR registry), `save_share.rs`, `streamline.rs` (+ `abi.rs` hand-written SL 2.14 ABI, `plan.rs`, `fsr.rs`), `replay/` (diag frame recorder/replayer), `timeline/`, `copystat.rs`, `book.rs`, `capture.rs` (diag).

### 2.3 End-to-end path

1. **Start** (`apps/victory/src/main.rs:419`). `match_d3d12_core()` picks the Agility SDK version (:163). `reserve_upload_space()` reserves [4 GiB, 2^37) before anything else allocates (:422-424). A bare start means `play`: `play::prepare()` (`play.rs:863`) clears inherited `VICTORY_*` except `KEPT` (:135), applies `SETTINGS` (:55-129), the F1 file and `--set`, and offers downloads. Then `run::run(...)` with `execute=true` (`main.rs:439-460`).
2. **Loader** (`apps/victory/src/run.rs:106`).
   1. AVX2 check, wait for a relaunched predecessor.
   2. Streamline init before any GPU object (`run.rs:127-129`).
   3. `victory_loader::prepare` (:157), then `victory_game::identify` (BLAKE3), then title code patches (:166). Optional 1440p / upscaler-path patches go to their own image cache folder (:170-229).
   4. `victory_loader::load` (:232) writes the patched copy into `cache\images\…` and `LoadLibraryExW`s it (`crates/victory-loader/src/windows.rs:55-95`). Windows (or Wine) relocates it and registers unwind data; no title code runs.
   5. Mount G: (package) and T: (temp); title id from `MicrosoftGame.config`; console model set (`run.rs:257-280`). Title DLLs mapped (:281).
   6. `bind_imports` through `HleResolver` → `WithTitleDlls` → `SkipMovies` (Bink) → `fidelityfx::Interpose` (:324-345). Every `dll!fn` resolves HLE first, then host (allow-listed DLLs, System32 only, `crates/victory-hle/src/host.rs:118-140`; `tests/no_dll_planting.rs`), then title DLL, then trap stub.
   7. Write sites and frame-rate patches (:346-387), crash reporter, then `spawn_main` (:410).
3. **Runtime / HLE.** The title calls XGameRuntime, XMem, DirectStorage, GameInput and so on. `XMemVirtualAlloc` makes write-watched reservations (`xmem.rs:126-150`). Physical pages are pagefile sections mapped into placeholders (`xmem.rs:721-770`; committed whole under Wine at :744-748). The network is loopback-only (`crates/victory-hle/src/modules/net.rs:1-17`).
4. **D3D12.X.** `D3D12XboxCreateDevice` (`crates/victory-hle/src/modules/d3d12x.rs:13-25`) installs XMem's allocators into the GPU crate and creates our device object. The title records lists through our vtables (THIN: a word stream), executes on queues, and presents with PresentX.
5. **Shader recompile.** On a pipeline's first use, `victory_shader::emit::translate` (`crates/victory-shader/src/emit/mod.rs:530`) runs:
   1. `native` unpack;
   2. `spill::build` + `ir::build` (SSA);
   3. `structure` (EXEC → per-lane bools, reducible CFG);
   4. `resource::track` (descriptor provenance, waterfall loops);
   5. `io::raise`;
   6. `emit` (`:587`).
   The emitter tries the plain form; if a wave64 program on a 32-lane host still needs 64 lanes, it retries: without early-outs, without skips, deep skips, wave-wide branches (barriers), local waves (exact idiom first, then **approximate**) (`:619-1040`). It then refuses with "no wave32 lowering" (`:1048`). Output: DXIL SM 6.6 with a validator-1.6 container and our own hash, so dxil.dll is not needed at run time (`emit/validator.rs:1-5`).
6. **Pipeline:** worker-made, from the library or freshly compiled (§2.2).
7. **Submit:** prepare, copy and sync, execute, land (§2.2).
8. **Present:** copy to the back buffer (or compose two planes), overlays, DLSS-FG tagging (`streamline.rs:1884 present_begins`), Present.

---

## 3. What this fork changes vs its base (Marvisak `ffe310e`), grouped

Format: **Name / area** | files/functions | mechanism | why | claimed vs verified | default | knob | risk / vendor.

### A. Performance: CPU submit path (the measured bottleneck)
1. **THIN list recording** | `crates/victory-gpu/src/list/thin.rs:1-60` | Title list calls append args to a word stream; our threads translate | 45-60k calls per frame at 3.5 µs each held 5 title threads (`thin.rs:5-12`) | claimed 75→68 ms (7900 XTX) [docs-only]; code [code-verified] | **on** (launcher `play.rs:57`) | `VICTORY_THIN`, `_THREADS`, `_BAKE` | Faces without skin on first start were reported with THIN on or off (`menu.rs:192-196`); vendor-neutral.
2. **Submission line (async submit)** | `crates/victory-gpu/src/queue/behind.rs` | Submissions are prepared and sent by our thread in title order; fences and presents go in the line | 58 ms of a 77 ms frame was in submit calls (`behind.rs:7-11`) | [code-verified] | on via THIN; `VICTORY_ASYNC_SUBMIT=1` without THIN | — | Required for DLSS-FG and FSR-FG (`streamline.rs:523-531`).
3. **Late wait / relay / land** | `host.rs:2979-3115 late()/relay()`, `relay_worker :4142`, `land.rs` | Flights run ahead; one relay thread lands GPU writes into title memory in order; multithreaded dword merge | Settles cost 172 of 200 ms (`host.rs` stage-2 doc) | [code-verified] | **on** (`VICTORY_RELAY=2`, `RELAY_COPY=1`, `LAND` default) | `VICTORY_LATE_WAIT`, `VICTORY_RELAY` (F1 "RELAY") | Correctness relies on ordered landing; GPU timing turns it off (`host.rs:2987`).
4. **Card steps** | `host/card_steps.rs` | Reads of title memory that flights may write are done on the card in order, so the CPU does not wait | [code-verified] | on (`VICTORY_CARD_STEPS=2`) | F1 "CARD STEPS" | —
5. **Card copies + card-side hashing** | `shadow.rs:229-275 card_limits`, `host.rs:2569-2760` | Title buffer copies of 64 KiB and up live in VRAM with twins; the GPU hashes pieces with 64 threads to find shader writes | "Memory compares moved to the card: 11 to ~22 fps" (README) [docs-only]; RTX 4070S: 3→21-25 fps with windows on card (`shadow.rs:510-518`) [docs-only] | on (`CARD_BUFFERS_MIN_KB=64`, `WIDE_BACK`, `CARD_REHASH_RUNS`, `JOIN_COPIES`) | `VICTORY_CARD_BUFFERS_MB/_MIN_KB`, `CARD_WINDOWS_MB` | VRAM cost scales with budget (§4.6).
6. **Heap sync rework** | `descriptor.rs:353-520`, `descriptor/host.rs` | Byte-compared pages, bitsets, multithreaded, started at submit or in place (`HEAP_SYNC_FIRST`, `SYNC_IN_PLACE`, `SPANS_QUICK`, `SYNC_FINE`, `HEAP_SYNC_AT_SUBMIT`) | 280→124 ms frame (7900 XTX) [docs-only] | on (launcher `play.rs:96-100`) | those | —
7. **Fewer write faults** | `watch.rs`, `titlewrite.rs`, `crates/victory-loader/src/write_sites.rs`, foxhound soft views | Guard rest, hot blocks, the fault opens only its view, soft views (page-mapping copies kept without Windows views), look-first stubs for flag writes | Faults were tens of ms per frame (`titlewrite.rs:7-12`) | [code-verified] | `SOFT_VIEWS=copies` on; `WRITE_SITES`, `COPY_BESIDE` off | F1 "SOFT VIEWS" | Under Wine every fault is a signal, so this matters more there.
8. **Zen-2 instruction patching** | `crates/victory-loader/src/console_insn.rs:49-117` | monitorx/mwaitx/clzero loops are rewritten in place on first fault (cmpxchg16b) | clzero query storms took 25-78% of 6 threads (`console_insn.rs:18-24`) | [code-verified] | on | `VICTORY_PATCH_WAITS`, `_PATCH_CLZERO`, `_CLZERO_ASK` | Matters on Intel CPUs; AMD Zen hosts mostly execute natively.
9. **CPU placement / priorities** | `cores.rs`, `crates/victory-hle/src/modules/lifecycle.rs`, `runtime.rs:244-290` | CPU sets for V-Cache CCD or P-cores, helper priority, submit thread on its own core (#1093), process above normal, EcoQoS off | foxhound: cutscene worst second 74.8→63.8 ms (`play.rs:76-77`) [docs-only] | `HELPER_PRIORITY=1` on; `CACHE_CORES`, `SUBMIT_CORE=1`, `FAST_CORES` default on | — | Wine CPU-set APIs may be stubs [unverified].
10. **Texture pipeline** | `pool.rs`, `texture/ahead.rs`, `descriptor/host.rs` TextureQueue, PR #797 | Pooled 64 MiB blocks (310 µs per allocation avoided, `pool.rs:6-11`), first uploads on a copy queue, show-after-upload, prelude uploads, texture-queue lock work | [code-verified] | on (`TEXTURE_POOL`, `UPLOAD_AHEAD`, `SHOW_AFTER`, `TEXTURE_NO_WAIT`, …) | many | The texture-queue lock is still the biggest lock (`docs/findings.md`, 5090 D).
11. **Batched indirect clamps** | `indirect.rs`, `indirect/batch.rs` | Indirect records clamped on the GPU into scratch, in batches, with no barrier between draws | Prevents 4-billion-vertex draws and TDRs | [code-verified] | on (`INDIRECT_WINDOW=1`, `INDIRECT_BATCH=2`) | — | **Needs `D3DCompile` with root-signature HLSL at run time** (`indirect.rs:47-81, 306-345`); a failure drops indirect execution (`:251`). Linux risk.
12. **DXIL optimiser** | `crates/victory-shader/src/emit/bitcode/opt.rs` (6.8k lines, PR #42: folds, LICM, load reuse, barrier dedup) | Exact passes before the driver sees the DXIL | Claimed smaller DXIL; card time <1 ms total (`findings.md`) [docs-only] | on | `VICTORY_SHADER_OPT` | Wrong-code risk; covered by tests (356 in the crate).
13. **No 30-fps cap** | `crates/victory-loader/src/frame_rate.rs:1-47, 84-110`, `frame.rs`, `run.rs:349-387` | Our clock interval set and the title's own rate setting rewritten at 2 sites (+ min step) | The title's 30 was the cap (README) | [code-verified]; `play.rs:397` sets `VICTORY_FRAME_INTERVAL_US=1e6/fps`, default fps 1000 = uncapped | **on** | `--fps`, F1 "FRAME RATE CAP", `VICTORY_TITLE_FPS` | Game step becomes 1/rate (`frame_rate.rs:26-31`), so gameplay timing at 60/120 is untested [unverified].
14. **Pipeline workers / library / warm** | `pipeline/make.rs`, `library.rs`, `known.rs`, `samplers.rs`, `apps/victory/src/warm.rs` | See §2.2 | Stutter and dropped draws on first run | [code-verified] | Book on (`PIPELINE_BOOK=1`); preload via F1 | `VICTORY_PIPELINE_WORKERS/_WAIT_MS/_SLOW`, `SCREEN_WAIT_MS` | Static-sampler priming is NVIDIA-Windows-driver specific (`samplers.rs:3-40`).
15. **Leave-outs** | `pipeline/make.rs:180-246`, `play.rs:115` | The face-relocation defrag compute `02384a60fda6f2d0` (11.85 ms GPU) and the heat haze `731a39171b568298` are left out; RT passes too when there is no BVH | Perf and smearing | [code-verified] | **on** | F1 "FACE RELOCATION AND HEAT HAZE", `VICTORY_RT_RESOLVE`, `ACTIVATE_RAYS` | **Visual loss** (face relocation: `PLAY_FACES_FIX.cmd` exists to turn it on).

### B. Correctness / rendering on NVIDIA
1. **Wave64 → wave32** | `crates/victory-shader/src/emit/mod.rs:619-1060`, `emit/lds.rs` (#43), `own_bits.rs`, `wave.rs`, `lower.rs:1545 set_host_max_wave` | Forms and proofs so wave64 programs run in 32-lane host waves; named digests widened (`mod.rs:746-777`, title-specific) | NVIDIA has no wave64 | [code-verified]; 24 programs remain refused (`docs/findings.md`) [docs-only] | on | `VICTORY_WAVE_WIDE` (off globally: TDRs in runs 121-124, `mod.rs:727-731`), `_WAVE_LOCAL`, `_WAVE_WHY` | "APPROXIMATE" local-wave forms give half-tile results, a correctness risk; NVIDIA-specific (on RDNA wave64 is native, `host.rs:1023`).
2. **Dynamic descriptor slots in a 1M heap** | `descriptor/host.rs:2200-2360`, #28 slot-heap identity, `1d3b414` slot return | See §2.2 | Thousands of draws dropped per frame on NVIDIA | [code-verified] | on | `VICTORY_DYNAMIC_SLOTS` | NVIDIA-specific cap; slots past `fitted` read null (`:2414-2428`).
3. **RT off + stand-ins** | `ambient.rs`, `pipeline.rs:257` builder gate, `play.rs:101-110` | The title's BVH builder is off; rays miss (`BVH_MISS`); estimated indirect light (`AMBIENT=0.8`), fog cap (`AMBIENT_AIR=1.5`) and reflections (`AMBIENT_SPECULAR=1`) | The builder is slow (−11 fps on 5080) and the picture broken | [code-verified]; quality [docs-only] | on | F1 rows | Not the title's real lighting.
4. **NaN scrub** | shader emit `scrub_nan` (`a9b73c6`), PR #534 compose clamp | NaN/Inf in written colours become 0 | Black blobs spread by TAA and DLSS | [code-verified] | on | `VICTORY_NAN_SCRUB` | Slight cost.
5. **Early depth** | foxhound `41b4a05` | Pixel programs keep the console's early-Z | Haze and overdraw | [code-verified in key `shader_cache.rs`] | on | `VICTORY_EARLY_DEPTH` | —
6. **Texture read-back** | `texback.rs` | GPU-written water textures are tiled back into title memory | Boats sank | [code-verified] | on | `VICTORY_TEXTURE_BACK` | Costs about 1 MB per list.
7. **Series S two planes, 1440p UI scale** | `compose.rs`, `queue.rs:694-711`, `native_1440p.rs` (#541) | UI plane over the scene | Black menus on Series S; HUD 1.5x too large at 1440p | [code-verified] | on | `--series-s`, `--res` | —
8. **Faces** | `make.rs:250-272` (blend-shape map made at creation), #938 (face LDS), #58 (placed-view padding), #33 (prelude recheck) | — | Floating eyes, confetti faces | [code-verified] | on | — | —
9. **vkd3d-proton blend on integer RTs** | `pipeline/host.rs:118-140` | Blend off for integer targets | vkd3d-proton refuses the PSO | [code-verified] | on | — | Proton fix.
10. **Bounded views** | #24 `VICTORY_RAW_VIEW_CLAMP`, #74 typed formats, #1197 | Views stay inside buffers | Device loss | [code-verified] | on | — | —

### C. NVIDIA features
1. **DLSS SR** | `streamline.rs:1-30, 515-560`, `crates/victory-hle/src/modules/fidelityfx.rs:136 Interpose`, `apps/victory/src/native_1440p.rs:206 prepare_upscaler` | The title's `ffxDispatch` upscale (type 0x10001) is replaced by DLSS at the same point in the list; Series X is patched to renderer 7 (FidelityFX path) at the DLSS scale | — | [code-verified]; perf claim on 5070 Ti: no fps change (`findings.md`) | **on if the files are present** (`play.rs:358-362`, default `--dlss quality`) | `VICTORY_DLSS`, `_MODE`, `_PRESET` (F1 "DLSS MODEL" k/j/m/l), `_JITTER`, `_MV`, `_REACTIVE` | NVIDIA only; needs Streamline 2.14.16 DLLs.
2. **DLSS FG 2x-6x + Reflex** | `streamline.rs:926-950` (Reflex low-latency on only with FG), `:1884` tagging, `:2031` frame count | Streamline proxies for the queue and swap chain; depth and MV from the last upscale; hudless colour on Series X | — | [code-verified]; "exactly 2, 4, 6" [docs-only] | **off** unless `--framegen N` / F1 (made ready only when asked, #544) | `VICTORY_FRAMEGEN`, `_X`, `_HUDLESS`, `_CYCLE` | RTX 40/50 only, by name match (`streamline.rs:682-693`); >2x needs RTX 50; needs THIN or the line; reserves VRAM (`TEXTURE_ROOM_PERCENT` 80/86, `play.rs:375`).
3. **FSR3 FG fallback** | `streamline/fsr.rs` | FidelityFX frame-interpolation swap chain | RTX 20/30 and others | [code-verified] | off; auto on non-FG cards when FG is asked | `VICTORY_FSR_FRAMEGEN`, `--fg-type` | 2x max; needs DLSS on (#331/#459 crash otherwise).
4. **MFG Unlocker loader** | `play.rs:585-692`, `streamline.rs:770` `load_mod` | A third-party DLL loaded before the device | RTX 20/30 FG | [code-verified] | off | `VICTORY_MFG_UNLOCKER` | No signature check at load (§8); not needed on RTX 5090.
5. **Agility SDK handling** | `apps/victory/src/main.rs:23-190`, `apps/victory/build.rs` (`/DELAYLOAD:d3d12.dll`) | Exports `D3D12SDKVersion` matching any `D3D12\D3D12Core.dll`, else the OS's own | Windows 10 SM 6.5; 0x887E0003 | [code-verified] | on | `VICTORY_WINDOWS_BUILD` | Irrelevant under vkd3d-proton.
6. **`upscaler-check`** | `main.rs:394-405` | Tests DLSS and FG without the title | — | [code-verified] | — | — | Good Linux smoke test.
7. **Tearing / independent flip** | `host.rs:10133-10157` | ALLOW_TEARING | Rounding to refreshes cost 2 fps | [code-verified] | on | `VICTORY_TEARING=0` | —

### D. Linux / Proton
1. `on_wine()` in two places (`apps/victory/src/main.rs:144`, `crates/victory-hle/src/modules/xmem.rs:38`): the launcher skips the shader-model and Agility check (`play.rs:756-763`, `f678275`); physical-page sections use `SEC_COMMIT` (sparse under Wine, which avoids per-page wineserver calls, `xmem.rs:744-748`, `commit()` no-op :2075). [code-verified]
2. Pipeline library: a null pointer for the empty blob (`pipeline/library.rs:509-515`, `d937776`, 11-27 17:53). This plausibly fixes the "no host pipeline library" seen at `29d8dbf` (`docs/linux-proton.md`). [code-verified fix; effect unverified]
3. Integer-RT blend (B9), the WARP-adapter check (`host.rs:1109-1130`, upstream PR #41), host-upload path for staging (`list.rs:1187-1190`, upstream #680), TLS reloc for Wine rebasing (`crates/victory-loader/src/prepare.rs:146`).
4. `docs/linux-proton.md`: a cargo-xwin cross build; umu-run; Proton-cachyos crash in `libnvidia-gpucomp` (vkd3d-proton 3.1.0) that Proton Experimental (3.2.0) avoided; about 2 minutes, about 670 pipelines, DLSS off. [docs-only]
5. GitHub `linux-proton` label (`.github/workflows/title-labels.yml:39`). No CI on Linux.

### E. Memory
1. **VRAM budget cap** `VICTORY_VRAM_BUDGET_MB` (min 2048), applied to every budget-derived size (`host.rs:870-886, 11389`). [code-verified]; default: the system budget.
2. Card copies and windows sized from the budget (`2203538`; `shadow.rs:229-275, 495-525`): 512 MiB at ≤12 GiB, 2 GiB at 16 GB, up to 8 GiB at ≥20 GiB; windows 9% of budget, max 1 GiB.
3. Render-target reserve sized by peak (#76, `resource.rs:2185-2225`; 3,072 MiB flat if the env var is set).
4. **Memory stack on by default since 11-28** (`play.rs:116-122`):
   - `SLOT_EVICT=1` (`resource.rs:2848`, 256 MiB steps);
   - `ALLOCATOR_TRIM=1` (`host.rs:1497-1520`, command allocators never shrink otherwise: "lists' allocators 9 GB", `findings.md`);
   - `BUDGET_PACK=1` (`host.rs:2092`).
5. Upload and shared buffers from pooled blocks (#991), spare pools capped (`host.rs:2289-2297` 128 MiB / 1 GiB; `UPLOAD_POOL_MB` 1024, `:2476-2480`), trimmed under pressure (`:2506-2535`).
6. Pool growth back-off and commit-headroom admission (`residency.rs:58-80`, `efeef1d`); reclaim of unmapped host textures under pressure (#394); exact-buffer pool (#181).
7. Pipeline library mapped, not read: 1,352 MB RSS saved (`library.rs:26-37`). The patched image is dropped after mapping: 2×114.7 MB (`run.rs:233-237`).
8. DirectStorage staging floor of 256 MiB (`crates/victory-hle/src/modules/dstorage.rs:300-315`).

### F. Input and UX
- **GameInput sources** (`gameinput.rs`): system XInput, plus an optional Microsoft GameInput XInput shim (`:1261-1290`, `VICTORY_GAMEPAD_SHIM`).
- **PlayStation HID** (#20 DualSense and the DS4 port), `gameinput/playstation.rs`.
- **MnK** (`ItsMK1/VIctory-MnK-patches`), `mnk.rs` + `bindings.ini`.
- **Window**: fullscreen, IME and mouse capture (#17, `lifecycle.rs:212-340`); DPI v2 and ultrawide (#132).
- **F1 menu** (`host/menu.rs:150-210`, about 37 items) and **F3 panel**; FPS line; start notice.
- **Save export/import** (`save_share.rs`); `VICTORY_HOME`.
- **Skip Bink** (#26, `crates/victory-hle/src/modules/bink.rs`); audio DSP mono convolutions (#77).

---

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton
**Required: yes.** Windows PE only (`rust-toolchain.toml` targets only MSVC; non-Windows `run()` bails, `apps/victory/src/run.rs:789-792`). The intended path is cross-build with cargo-xwin (`docs/linux-proton.md`), then run `victory.exe play <exe> --dlss off --no-framegen-ready` under umu-run with Proton Experimental. vkd3d-proton must be **≥3.2.0** per the doc's crash table. [docs-only]

**What works or is handled:** loader mapping (Wine rebases DYNAMIC_BASE; the TLS reloc fix), vectored handlers, placeholders, sections (`SEC_COMMIT`), the integer-blend and empty-blob vkd3d-proton fixes, and skipping the Agility check. A run lasted about 2 minutes on an RTX 5080 with driver 620.73.04. [docs-only]

**Windows-only, or likely to break under Proton, and the patches needed:**
1. **PowerShell dependencies.** DLSS/FSR/D3D12/MFG fetchers (`play.rs:462, 525, 602, 719`), the F1 "SAVE AND RESTART" and "PRELOAD" relaunch (`host/menu.rs:780-812`), and the FG warm-up restart. Under Proton the DLLs must be placed by hand (`VICTORY_STREAMLINE_DIR`). Patch: relaunch `victory.exe` directly with `CreateProcessW`; make fetching a Rust or host-side step.
2. **Runtime `D3DCompile` of internal HLSL with `[RootSignature]`.** Sites: indirect clamp (`indirect.rs:47-81, 306-345, 640, 1029`), compose (`compose.rs:81-116`), plane pass (`host.rs:1689-1764`), ambient (`ambient.rs:585, 728`), GPU detile (`gpudetile.rs:159-175`). Wine's builtin d3dcompiler_47 (vkd3d-shader HLSL) may not support SM 5.1 root signatures. If the clamp fails, "no argument clamp: indirect execution dropped" (`indirect.rs:251`), meaning most world draws vanish. [unverified] Patch options: precompile these at build time (they are our own HLSL, so there is no asset issue, but the xtask policy bans binary blobs and they would have to be generated in `build.rs` on the build host), port them to the in-house DXIL emitter, or install native `d3dcompiler_47` in the prefix.
3. **Write-watch everywhere** (`xmem.rs:136-141`, `upload.rs` `MEM_WRITE_WATCH`). Wine emulates `GetWriteWatch` by write-protecting pages and catching SIGSEGV. Combined with the guard-page faults of `watch.rs`, the "noticing writes" cost (already the largest CPU item on Windows) is likely higher. [unverified; measure]
4. **Missing upstream #2143** (`crates/victory-shader/src/emit/lower.rs:2464-2505`). Under vkd3d-proton the code-constant table becomes a private array in NVIDIA local memory, and upstream measured **GBs of VRAM** reserved. Port `e04c078` (`code_table_start`). **TAKE.**
5. **Streamline/NGX on Proton** needs `PROTON_ENABLE_NVAPI=1` (dxvk-nvapi) and the driver's nvngx. `WinVerifyTrust` (`streamline.rs:790-820`) must pass under Wine. DXVK may present the GPU as AMD without NVAPI, and adapter-name checks (`streamline.rs:682`) would then disable FG. [unverified]
6. CPU-set and priority calls (`cores.rs`): Wine support is partial; they fail soft. [unverified]
7. The pipeline library under vkd3d-proton is vkd3d's own implementation; `victory warm` warms vkd3d-proton and the NVIDIA driver caches (`VKD3D_SHADER_CACHE_PATH`, `__GL_SHADER_DISK_CACHE*`) only indirectly. `--preload` showed vkd3d-proton cache-file contention (`docs/linux-proton.md` "Also seen").
8. Logs go under the prefix `drive_c/users/steamuser/AppData/Local/victory/logs`; `PROTON_LOG` is huge (about 290 MB).

### 4.2 NVIDIA RTX 30/40/50
- **DLSS SR:** all RTX cards. **DLSS FG:** RTX 40/50, detected by **name string** (`streamline.rs:682-693`). More than 2x needs RTX 50, taken from SL state (`streamline.rs:2031`). The RTX 5090 gets 2x-6x. Reflex is set to low-latency **only when FG loads** (`streamline.rs:932-946`); there is no standalone Reflex toggle. [code-verified]
- **RTX 30:** FSR3 FG (2x) or the MFG-Unlocker mod.
- **Ampere TDR:** no specific workaround. `tdr.rs` only logs TdrLevel/TdrDelay. What helps instead: indirect clamps (`indirect.rs:1-20`), `VICTORY_WAVE_WIDE` kept off because of device loss (`emit/mod.rs:727-731`), view-index clamping (`descriptor/host.rs:2231-2236`), and "fix the device loss introduced by the wave64 update" (`ae23bdb`).
- **NVIDIA driver quirks handled:** the 1M view-heap cap; static-sampler ordering for driver-cache hits (`samplers.rs`); a 32-lane wave (all of §3 B1); a `libnvidia-gpucomp` illegal-instruction crash on one shader under proton-cachyos (`docs/linux-proton.md`).
- **`VICTORY_CARD_AWAKE=1`** keeps clocks up between submissions (`86694b5`). PR #542 measured `=0` as part of a faster run C on the 5090 D (`findings.md`). [docs-only]
- **HAGS** is required for FG on Windows (`docs/dlss.md`). The Linux equivalent is n/a.

### 4.3 Input & controller
Path: the title imports `gameinput.dll!GameInputCreate` (`gameinput.rs:681`; ordinal 1 at `:1220-1230`). The Hub poll thread runs every **8 ms** (`:85`) and builds readings from `Source::pad/keys/mouse`. Per pad poll:
- XInput slots 0-3 (`:1336-1384`); an empty slot is rechecked after 1 s.
- `playstation::slots(mode, …)` (`gameinput/playstation.rs:282-312`). With `VICTORY_DUALSENSE` unset (Auto), HID PS pads are used **only when XInput lists none**; `1` reads both, `0` none.
- The HID reader: SetupDi/HidD enumeration every 2 s (`playstation.rs:349, 805-870`), a reader thread per pad, USB or BT report parsing (`:117-148`), rumble with the BT CRC32 (`:186-255`); triggers' motors are dropped (`gameinput.rs:1054-1057`).
- **One-pad mode** (default, `gameinput.rs:256-265`): every host pad and the keyboard stand-in merge into one pad that never disconnects. This prevents Steam Input duplicates and empty-slot churn, so upstream #1430 matters less here.
- The F1 menu suppresses keyboard and mouse (`SETTINGS_MENU_OPEN`, `crates/victory-gpu/src/lib.rs:49-51`).
- MnK (`VICTORY_MNK=1`): `bindings.ini` maps keys to pad buttons and the mouse to the right stick (`mnk.rs:223-280`), written to `%LOCALAPPDATA%\victory\bindings.ini` (`play.rs:893-905`).
- The keyboard is read with `GetAsyncKeyState` while focused (`gameinput.rs:1426-1458`); there are no characters (code point 0).
- **Prompts:** `DeviceInfo` reports zero vendor and product (`gameinput.rs:327-335`), and nothing selects PS glyphs; the Xbox build presumably only has Xbox prompts. [unverified whether it has any others]

**DualSense on Arch + Proton:**
- (a) **Steam Input on** (simplest): the pad appears as an XInput pad, which works today with Xbox prompts.
- (b) **Steam Input off, Proton hidraw enabled** for 054C:0CE6 (udev permissions on /dev/hidraw*): `playstation.rs` could read it directly through Wine's hidclass if `SetupDiGetClassDevsW(HID)` + `HidD_GetFeature` + overlapped `ReadFile` work under winebus hidraw. [unverified] Note that Wine's own xinput may also expose the same pad through SDL, and then Auto mode uses XInput and ignores HID.
- (c) A prompt swap would need title-side glyph remapping (texture or string hooks), and nothing exists for that.

### 4.4 Shaders & pipelines
- **Recompiler correctness:** about 25,760 programs translate. 227 do not: 198 are not VS/PS/CS/MS, 24 are wave64 programs with no wave32 lowering, 5 read a descriptor as data (`docs/findings.md`, 5090 D section). [docs-only] Some wave64 programs use **approximate** local-wave forms (`emit/mod.rs:678-688, 840-880`), whose results are half-tile and approximate.
- **Draws dropped:** 80-127 per frame without the BVH builder (passes that need it), and up to 400-1,685 per frame while about 1,000 pipelines are still compiling on a cold cache (`docs/windows-memory.md`). Dropping after the 500 ms per-frame budget is by design (`make.rs:13-23, 395-404`).
- **Deliberately left out:** face relocation, heat haze, CS_RaytracingResolve, dead RT passes, and (with `VICTORY_WATER_LIGHT=0`) water light. Geometry and tessellation stages are refused (`pipeline/host.rs:429-433`); the doc comment in `pipeline.rs:12-16` is stale about mesh.
- **Correctness gaps against upstream:** #2143, #2468, #2306, #2395, #2484, #2462, #2449 and others not ported (§1).
- **Stutter:** `victory shaders` translates everything ahead (155 s on a 9800X3D). `victory warm --used` builds the drawn pipelines (4,010 in 567 s; p99 10.8 s, max 19.4 s per pipeline on the 5090 D). F1 "PRELOAD SHADERS" does both. `known.rs` + `library.rs` start the previous run's pipelines during loading. The first run after a translator or driver change still stutters (README "What is known to be wrong"). Under Linux the caches that matter are vkd3d-proton's and NVIDIA's.
- **The shader cache key** includes the translation-affecting env vars (`shader_cache.rs:46-110`). Changing F1 lighting or wave switches invalidates translations.

### 4.5 Performance (measured, all `[docs-only]`)

| GPU / CPU | Profile | Rendered fps | Bound by | Source |
|---|---|---|---|---|
| RTX 5070 12 GB / 9800X3D | X, 1440p, DLSS Q | 26-30 (33-38 ms) | CPU submit | README |
| RTX 4070 SUPER / 7800X3D | X, 1440p, DLSS Q | 27-30 (34-37 ms); water 21 | CPU; GPU on water | `docs/README-foxhound.md` |
| RTX 5080 / 9950X3D | X, 1440p, DLSS Perf, diag | 35.2 median (p10 26, p90 45); with BVH builder ~23.5 | `preparing` 20-22 ms; card 68-87% busy | `docs/findings.md` |
| RTX 5090 D / 9800X3D | X, **4K**, DLSS Bal, FG 4x | ~18-22 rendered; **72-87 shown** | submitting thread 43-48 ms; texture-queue lock | `docs/findings.md` |
| RTX 5090 / 32 GB RAM (codec_d build) | — | 54-64 ms/frame | commit pressure | `docs/bug-journal.md` |
| RTX 5070 Ti Laptop / 14900HX | X | 2.4 (383-410 ms) | a 226-326 ms settle on a 174 MB view | `docs/findings.md` |
| RTX 3050 4 GB | S, DLSS Perf | ~2.3 | VRAM | `docs/windows-memory.md` |

Takeaways: on our RTX 5090, ≥30 fps rendered at 1440p is plausible on Windows (20-22 at 4K). 60 rendered needs the submit-thread work halved. FG gives the 120 "shown" stretch. The frame is the submitting thread's: refreshes, card-step planning, write-watch asks and landing. Lowering the render resolution does not help (`findings.md` 5070 Ti table). Threads: title recording threads, THIN translators, the submit and line thread, relay and land pool, pipeline workers (2/3 of cores), DirectStorage workers, texture-ahead, heap-sync pool, the HID scan and readers, and the 8 ms input poll.

### 4.6 Memory: VRAM & RAM
**Big RAM consumers** (system memory):
1. Title memory itself: XMem heaps and physical-page sections, of which the title asks 6.1 GiB in one go (`xmem.rs:741-743`).
2. **Host system-memory copies** of every title buffer a draw uses (`shadow.rs:1-12`), effectively a second copy, plus "before" snapshots (`KEEP_SNAPSHOTS_MB` 256, `shadow.rs:3149`).
3. Upload, scratch and staging pools (`host.rs:2289-2540`; `UPLOAD_POOL_MB` 1024, `SPARE_KEPT` 1 GiB), texture staging blocks (`pool.rs`, `TEXTURE_STAGE_MB`).
4. Command allocators: 9 GB before trimming (`docs/findings.md` "What is next" 5); **trim is on now**.
5. "Windows" (7 GB) and uploads (4 GB) (same line of `findings.md`).
6. BVH arenas, 64 MiB each (`memory.rs`, `upload.rs:86-120`, `LOW_EARLY_MB` 3200 with the builder).
7. DirectStorage staging, 256 MiB.
8. Pipeline library, mapped.

Measured: process commit **27-34 GiB** (5090, 32 GB host) (`docs/bug-journal.md`); "40-46 GB private" (7900 XTX, earlier) (`findings.md`); foxhound "32 GB is enough" [docs-only].

**VRAM:** textures fill up to `room_line(budget)` (budget minus max(768 MiB, 5%), never under 90%) (`resource.rs:2380-2430`), plus card buffer copies with twins (§E2), render targets (reserve sized by peak), FG 1.5-2 GB, BVH arenas' card copies, and our heaps (2^21-2^22 slots × the descriptor size). foxhound: "about 8 GB of VRAM" on 12 GB. 5090: whole-adapter use 17.5-19 GiB.

**Leaks and growth:** "long-session memory" fixes (`64d4931`), allocator trim, slot eviction, sweeps every 15 s (#340). The fork claims no proof of a flat long session. [unverified]

**Levers for lowest use:**
- `VICTORY_VRAM_BUDGET_MB` (cap the budget, for example 8192-12288 on a 32 GB card);
- `VICTORY_CARD_BUFFERS_MB` / `_MIN_KB` (fewer VRAM twins, more bus traffic);
- `VICTORY_CARD_WINDOWS_MB`;
- `VICTORY_TEXTURE_ROOM_PERCENT`;
- `VICTORY_CARD_ROOM_FOR_TARGETS_MB`;
- `VICTORY_SLOT_EVICT_*`, `VICTORY_SAMPLED_MARKS=1` + `SAMPLED_EVICT=1` (evict unsampled bindless textures);
- `VICTORY_UPLOAD_POOL_MB`, `VICTORY_KEEP_SNAPSHOTS_MB`, `VICTORY_DSTORAGE_STAGING_MB` (the title asks for 32);
- `VICTORY_PIPELINE_WORKERS` (fewer concurrent compiles, less commit, `docs/windows-memory.md`);
- the Series S profile;
- FG off;
- **porting #2143** (Linux VRAM).

A design lever not present: `VICTORY_INPLACE` / `PORT_CONSTANTS` (the title's memory as the GPU's own, no copies) are probe or experimental only (`inplace.rs`, `port.rs`), and are the only way to remove the duplicate copies.

---

## 5. Config knobs & env vars

There are about 555 `VICTORY_*` names. This table covers the launcher defaults (`apps/victory/src/play.rs:55-129`; the launcher **clears every other inherited `VICTORY_*` except `KEPT`**, `:135-147, 969-982`) and the knobs relevant to us.

| Name | Default (launcher) | Effect | Recommendation |
|---|---|---|---|
| `VICTORY_THIN` | 1 | Deferred list recording | keep 1 (needed for FG) |
| `VICTORY_JOIN_PARTS` | 8 | Submission parts prepared together | keep; `=1` if geometry goes missing |
| `VICTORY_RELAY` / `_RELAY_COPY` | 2 / 1 | Late flights + relay landing | keep |
| `VICTORY_CARD_STEPS` | 2 | Title-memory reads done on the card | keep |
| `VICTORY_CARD_BUFFERS_MIN_KB` | 64 | Smallest buffer with a VRAM copy | raise to cut VRAM |
| `VICTORY_WIDE_BACK`, `CARD_REHASH_RUNS`, `JOIN_COPIES`, `CARD_AWAKE` | 1 | Copy-back / hash / clocks | keep; test `CARD_AWAKE=0` (#542) |
| `VICTORY_INDIRECT_WINDOW` / `_BATCH` | 1 / 2 | Indirect clamp batching | keep (Linux: verify the clamp compiles) |
| `VICTORY_UPLOAD_AHEAD`, `SHOW_AFTER`, `MAP_THREADS` | 1 | Texture first uploads on a copy queue | keep |
| `VICTORY_TEXSPK_PASS_MS` / `PASSES_HOT` | 8 / 1 | Texture pass pacing | keep |
| `VICTORY_HELPER_PRIORITY` | 1 | Helper thread priority | keep |
| `VICTORY_WC_NO_BACK` / `_MIN_KB` | 1 / 1024 | Big WC copies keep shader writes on the card | keep |
| `VICTORY_SOFT_VIEWS` | copies | Page-mapping copies without Windows views | keep |
| `VICTORY_TEXTURE_POOL`, `RIPE_BLOCKS=0`, `TEXTURE_NO_WAIT`, `TEXTURE_CATCHUP`, `TEXTURE_STAGE_MS=24`, `LEVELS_ON_DEMAND=0`, `PRELUDE_UPLOADS`, `SHOW_NEW_LATER`, `POOL_SMALL=0`, `TABLED_REREAD`, `QUEUE_HOST_TEXTURES=0` | as listed | Texture pipeline | keep; `LEVELS_ON_DEMAND=1` = reserved textures (less VRAM, untested on this base) |
| `VICTORY_HEAP_SYNC_FIRST`, `SYNC_IN_PLACE`, `SPANS_QUICK`, `SYNC_FINE`, `HEAP_SYNC_AT_SUBMIT` | 1 | Heap sync | keep |
| `VICTORY_AMBIENT` / `_AIR` / `_SPECULAR` | 0.8 / 1.5 / 1 | Light stand-ins | keep |
| `VICTORY_BVH_MISS` | 1 | Rays miss | keep (builder off) |
| `VICTORY_BVH_BUILDER` | unset | The title's RT | off (−11 fps, broken) |
| `VICTORY_NAN_SCRUB`, `VICTORY_EARLY_DEPTH` | 1 | Correctness | keep |
| `VICTORY_LEAVE_OUT` | `02384a60fda6f2d0,731a39171b568298` | Face relocation + heat haze skipped | keep for fps; empty for fidelity |
| `VICTORY_PIPELINE_BOOK` | 1 | Lists pipelines for warm | keep |
| `VICTORY_SLOT_EVICT`, `ALLOCATOR_TRIM`, `BUDGET_PACK` | 1 | Memory stack | keep |
| `VICTORY_NATIVE_1440P` / `RENDER_1080P` | via `--res` (1440 default) | Series X output size | 1440 |
| `VICTORY_DLSS`, `_MODE`, `_PRESET`, `VICTORY_STREAMLINE_DIR` | on if the files are found; quality | DLSS SR | on (Linux: NVAPI) |
| `VICTORY_FRAMEGEN`, `_X`, `--framegen-ready` | off | DLSS FG | 2-4x on the 5090 for the 120 stretch |
| `VICTORY_FSR_FRAMEGEN`, `VICTORY_FIDELITYFX_DIR` | auto when FG is asked on non-FG cards | FSR3 FG | n/a on the 5090 |
| `VICTORY_TEXTURE_ROOM_PERCENT` | 80 (FG on) / 86 (ready) / unset → `line_for` | Texture VRAM line | lower to cut VRAM |
| `VICTORY_FRAME_INTERVAL_US` | 1e6/fps (fps 1000 = uncapped) | Our clock + the title's rate | `--fps 60` for stable pacing |
| `VICTORY_TITLE_FPS` | derived | The title's rate (`off` leaves 30) | — |
| `VICTORY_VRAM_BUDGET_MB` | unset | Caps the VRAM budget (≥2048) | **set** (e.g. 10240) for the low-VRAM goal |
| `VICTORY_CARD_BUFFERS_MB` / `CARD_WINDOWS_MB` / `CARD_ROOM_FOR_TARGETS_MB` | from budget | VRAM copies / reserve | tune |
| `VICTORY_UPLOAD_POOL_MB` | 1024 | Spare upload pool | 256 for low RAM |
| `VICTORY_DSTORAGE_STAGING_MB` | 256 | DS staging floor | 64-128 for low RAM |
| `VICTORY_PIPELINE_WORKERS` / `_WAIT_MS` / `VICTORY_SCREEN_WAIT_MS` | 2/3 cores (2-16) / 500 / 10000 | Compile workers / budget | fewer workers lowers RAM |
| `VICTORY_DUALSENSE` | auto | PS HID pads (0 off, 1 both) | auto; `1` if Steam Input is off |
| `VICTORY_ONE_PAD` | on | Merge all pads | keep |
| `VICTORY_MNK`, `VICTORY_MNK_BINDINGS` | off | Mouse/keyboard virtual pad | optional |
| `VICTORY_GAMEPAD_SHIM` / `_LOG` | off | GameInput's XInput DLL / logging | Windows only |
| `VICTORY_MOUSE_CAPTURE`, `FULLSCREEN`, `IME_ENGLISH`, `DPI_AWARE` | off | Window | as needed |
| `VICTORY_TEARING` | on | ALLOW_TEARING | keep (VRR) |
| `VICTORY_WATER_LIGHT` | on (unless 0) | Water volumetrics on 32-lane | keep |
| `VICTORY_WAVE_WIDE` | per-digest only | Wave-wide branches | do not force 1 (TDR) |
| `VICTORY_HOME`, `VICTORY_ADAPTER`, `VICTORY_CACHE_DIR`, `VICTORY_DATA_DIR`, `VICTORY_LOG` | kept | Paths, card, log filter | — |
| `VICTORY_SKIP_BINK` | off | Skip movies | optional |
| `VICTORY_MFG_UNLOCKER` | off | Third-party mod | never on the 5090 |

---

## 6. Known bugs and open problems
- From the README: no RT (the builder is slow and broken); FG needs VRAM headroom; FG only with focus; first-run stutter; "SAVE AND RESTART NOW can leave the old process behind"; foxhound's heat haze is left out and cutscenes hitch.
- From the docs: black cutscene while pipelines compile or the texture queue starves (`docs/windows-memory.md`); white-out of sunlit surfaces on 8 GB (#609); Windows commit exhaustion at 32 GB without a page file; the Proton-cachyos shader-compiler crash.
- `docs/findings.md`: the texture-queue lock (`TextureQueue` BTreeMap scan, 226-278 ms per 5 s); the 174 MB view-extent settle on the 5070 Ti; 22-24 wave64 programs untranslated; BVH compacted-size uncertainty.
- Stale docs, verified: the README says water light is "left out … `VICTORY_WATER_LIGHT=1` runs them", but the code runs them unless `=0` (`pipeline/make.rs:197-214`). The README says "first start of each new version restarts", but the code does so only with FG on (`play.rs:941-951`). `pipeline.rs:12-16` says mesh pipelines get no host pipeline, but they do (`pipeline/host.rs:436-450`).
- Code markers: 169 `shortcut:` comments (known simplifications, e.g. `queue.rs:939` single-plane present, `shadow.rs:13` directly indexed buffers keep their first copy, `texture.rs:13` a whole-texture re-detile, `gameinput.rs:1054` trigger rumble dropped) and only 1 TODO (`crates/victory-hle/src/modules/display.rs:62`, HDR).
- Issues referenced in commits: #290/#123 (Windows 10 root signatures), #331/#459 (FSR FG without DLSS crashes), #514, #515/#574 (14 fps with the SL swap chain ready), #539/#570 (underwater flares), #609, #1054 (TDR freeze), #1320 (split-submission slot leak, fixed `1d3b414`).

---

## 7. Build system, toolchain, tests
- **Toolchain:** Rust 1.98.1 pinned, target `x86_64-pc-windows-msvc` only (`rust-toolchain.toml`); edition 2024; MSRV 1.88. Release: `cargo build --release --locked -p victory`. Diag: `--profile diag --features diagnostics` (`Cargo.toml:76-82`).
- **Dependencies:** pure Rust plus `windows` 0.62 / `windows-sys` 0.61, blake3, zlib-rs, opus-pure, clap, tracing. No NVIDIA or AMD SDK is needed at build time.
- **Build scripts:** `apps/victory/build.rs` (MSVC link args `/EXPORT:D3D12SDK*`, `/DELAYLOAD:d3d12.dll`, delayimp.lib), and `crates/victory-gpu/build.rs` / `crates/victory-shader/build.rs` (hash the translator sources into `VICTORY_TRANSLATOR`; they read files only). [code-verified]
- **Cross-compile from Linux:** `cargo xwin build --release --locked -p victory --target x86_64-pc-windows-msvc` worked at `29d8dbf` (`docs/linux-proton.md`). [docs-only] cargo-xwin downloads the MSVC CRT and SDK (Microsoft licence).
- **Tests:** about 1,424 `#[test]` (gpu 649, shader 356, hle 203, formats 62, loader 52, pe 36, app 32, core 16, xtask 7, pipeline 7, game 4); 60 ignored. Many need a D3D12 device (WARP or a card), and several need real title files through env vars (`VICTORY_TEST_TITLES`). CI: `windows-latest` running clippy (both feature sets, `-D warnings`) and `cargo test --workspace --locked` (`.github/workflows/ci.yml`). There is no Linux CI; on Linux, much is `cfg(windows)`-gated.
- **Asset policy:** `cargo xtask policy` (pre-commit) is an allow-list; the one exception is `bcpack-tables.bin` (`docs/asset-policy.md`).

---

## 8. Security / trust review
- **Downloads, all opt-in or prompted, all through `powershell.exe -ExecutionPolicy Bypass` on a script embedded in the exe** (`play.rs:42-48, 581, 462-480, 525-541, 602-620, 719-735`). The script is written to `%LOCALAPPDATA%\victory\…` or `%TEMP%` and deleted after.
  - `scripts/get-nvidia-sdks.ps1`: pinned tag `v2.14.16`, but **no SHA-256** for the 8 DLLs. It pulls byte ranges from the GitHub release zip with its own zip-directory parser (checks only the uncompressed size), with a fallback to the whole 263 MB zip. Integrity relies on TLS plus the **Authenticode check of `sl.interposer.dll` only**, at load (`streamline.rs:515-521, 788-820`; `WTD_REVOKE_NONE`, cache-only). Streamline checks its plugins itself. [docs-only, `docs/dlss.md`] Weakest of the four; add pinned hashes.
  - `get-amd-fsr.ps1`: SHA-256 pinned (FidelityFX SDK v2.4.0, `signedbin/`), plus Authenticode at load (`streamline/fsr.rs:345`). Good.
  - `get-d3d12.ps1`: the nupkg and the DLL are both SHA-256 pinned, plus Authenticode and a subject check. Good.
  - `get-mfg-unlocker.ps1`: the zip and the DLL are SHA-256 pinned (v1.7.2), **but the DLL is loaded with plain `LoadLibraryW` and no hash or signature check at load** (`streamline.rs:770-786`), from a user-writable folder or from any path in `VICTORY_MFG_UNLOCKER_DLL`. It is a third-party hook DLL. Off by default; offered only on RTX 20/30 (`play.rs:594-600, 633, 926`). **Skip for our build.**
- **DLL search-order proxies:** `mod_dlls` only *logs* `winmm.dll`, `version.dll`, `dxgi.dll`, `d3d12.dll`, `xinput1_4.dll`, `dinput8.dll` or `winhttp.dll` found beside the exe (`play.rs:837-842`). Windows will load them, so drop-in proxies are an accepted pattern. HLE host passthrough loads only from System32 (`crates/victory-hle/src/host.rs:118-140`, test `no_dll_planting.rs`). Streamline loads with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | SYSTEM32` (`streamline.rs:822-830`).
- **Phone-home:** none found. The only URLs in Rust are test strings. Title networking is loopback-only (`net.rs:1-17`). Streamline OTA is disabled ("No downloads (OTA)", `streamline.rs:546-552`).
- **`.cmd` launchers:** `Get-NVIDIA-DLSS.cmd` and `Get-AMD-FSR.cmd` run the scripts with `-ExecutionPolicy Bypass`. `PLAY_FRAMEGEN.cmd` and `PLAY_FACES_FIX.cmd` run `scripts/play-gta6-framegen.ps1` (pwsh). `Play-VIctory.cmd` runs a `victory-3d-rtx-pareto-residency.exe` *if present beside it*, a binary not in the repo, a leftover from codec_d's release. All are benign as read; the Play-VIctory.cmd fallback-binary pattern is dubious.
- **Binaries shipped:** only `crates/victory-formats/src/bcpack-tables.bin` (78 KB, format constants). Release `victory.exe` files on GitHub are unsigned (README).
- **Runtime self-modification:** the title's code is patched in memory (frame rate, write sites, instruction patches); there is a vectored exception handler; and the process sets above-normal priority and CPU sets. Expected for this design.
- **Workflows:** spam and game-request moderation (`spam.yml` can use an admin token secret, `SPAM_DELETE_TOKEN`) and title labels. CI is `contents: read`. Nothing suspicious.

---

## 9. Merge candidates (this repo is the hub, so it says what to keep, strip or pull in)

**TAKE (keep as the base):**
- The whole live tree at `d4b5d51`: the submission machinery (§3A), NVIDIA wave32 (§3B1), dynamic slots (§3B2), DLSS/FG/Reflex (§3C1-2), input (§3F) and the memory stack (§3E).
  - **Conflicts:** RDNA4-linux (base `0a43566` = tree `aebe5a0`) merges by normal 3-way. Expect overlaps in `descriptor/host.rs`, `draw.rs`, `host.rs`, `shadow.rs`, `streamline*` and `pipeline/make.rs`, which all saw heavy foxhound and PR churn after the base.
- **Port upstream `e04c078` (#2143)** into `crates/victory-shader/src/emit/lower.rs:2464-2505`. It applies by hand (same function shape; add `code_table_start`). Essential for NVIDIA + vkd3d-proton VRAM.
- **Patches for Linux** (new work, not in any fork here unless RDNA4-linux has them):
  - relaunch without PowerShell (`host/menu.rs:780-812`, `play.rs` warm-up);
  - downloads without PowerShell, or manual docs;
  - verify or replace runtime `D3DCompile` root-signature shaders (`indirect.rs`, `compose.rs`, `host.rs:1689`, `ambient.rs`, `gpudetile.rs`);
  - the NVAPI/adapter-name handling for FG detection under DXVK (`streamline.rs:682`).
- `VICTORY_VRAM_BUDGET_MB` and the memory stack defaults: keep.

**MAYBE:**
- Upstream post-MB shader fixes not found here: #2468, #2306, #2395, #2484, #2462, #2449, #2286, #2301 (`git -C /home/user/repos/_upstream/VIctory log --grep '#NNNN)'`). The structurisers diverged (`dead_on_edge` does not exist here), so each needs a hand port and a test.
- Upstream #1430 (all-zero XInput slots). Mostly moot with one-pad mode; relevant if `VICTORY_ONE_PAD=0`.
- Old-line features absent from HEAD (megafork carries them): `VICTORY_RENDER_SCALE` / `VICTORY_OWN_UPSCALER` / `VICTORY_NO_WATCHDOG` (`hooks.rs`, from `afd84de`), and `emit/halves.rs`. Take only if measured useful; render scale overlaps with DLSS modes.
- `VICTORY_GPU_DETILE` (#36) and `VICTORY_SAMPLED_MARKS`/`EVICT` (#1074, #1145), both off: potential CPU and VRAM wins; test.
- `VICTORY_INPLACE` / `PORT_CONSTANTS`: the only way to drop duplicate copies; experimental.

**SKIP:**
- MFG Unlocker and its downloader (not needed on RTX 5090; unchecked load).
- `Play-VIctory.cmd` (references an external binary).
- Windows-10 Agility fetch path (irrelevant on Proton; harmless because it is skipped under Wine).
- Spam and game-request workflows (repo moderation only).

**Megafork-specific warning:** a 3-way merge with base `6a31e43` makes NVIDIA's foxhound move look like NVIDIA deleted `hooks.rs`, `halves.rs` and the `play-S/X-*.ps1` scripts and rewrote most GPU files. Diff the megafork's own 8 commits as patches against HEAD instead of merging its branch (`git -C …/victory-nvidia-megafork log 6a31e43..HEAD`).

---

## 10. Open questions
1. Does Wine/Proton's builtin `d3dcompiler_47` compile `cs_5_1` HLSL with `[RootSignature(...)]` and emit an RTS0 part that vkd3d-proton accepts? Check a Proton log for "argument clamp:" / "no argument clamp" (`indirect.rs:251, 326-335`). If not, all indirect draws are dropped.
2. Is the pipeline library working under vkd3d-proton since `d937776`? The doc's run predates it.
3. How much CPU does Wine's write-watch emulation add, given every title reservation is `MEM_WRITE_WATCH` (`xmem.rs:141`)? Compare `asking the write watch` and fault counts in the frame line on Windows and Proton.
4. Do Streamline and DLSS-FG load under Proton on driver 620.x with `PROTON_ENABLE_NVAPI=1` (does `WinVerifyTrust` pass, does the adapter name read "RTX 5090")? Run `victory upscaler-check --device --present` first.
5. Does the HID DualSense path work through Wine's hidclass with hidraw enabled, and does Wine's xinput then also list the pad (so Auto mode ignores HID)?
6. Does the title (Xbox build) contain PlayStation glyphs at all? If not, prompts need asset-free remapping hooks.
7. Gameplay timing at 60/120 fps with the title's step patched to 1/rate (`frame_rate.rs:26-31`): are physics and scripts correct?
8. Are the "APPROXIMATE" local-wave programs visibly wrong on NVIDIA? Which digests take that path (run `VICTORY_WAVE_WHY=1 victory shaders`)?
9. RAM floor: what is the real process commit at 1440p on a 32 GB / 64 GB Linux box with the memory stack on? No measurement on this base exists.
10. Does `VICTORY_CARD_AWAKE` on or off matter on the proprietary Linux driver?

---

## 11. Instrumentation & profiling inventory

| Tool | Where | Measures | Enable | Overhead | Wine/Proton |
|---|---|---|---|---|---|
| `tracing` logging | `crates/victory-core/src/logging.rs` | Everything below that logs | `VICTORY_LOG` (filter; debug/trace **only in diag builds**), `VICTORY_LOG_FILE` (the launcher sets it, `play.rs:960-967`) | low | works (file under the prefix) |
| Frame meter / frame-rate line / caption | `crates/victory-gpu/src/host.rs:10160-10200` (`Meter`, `frame_times_line` with median, p95, p99, longest, >50/>100 ms counts), `METER_FPS_TENTHS` | Present-to-present fps and spread; window-caption fps each second | always (release) | negligible | works |
| Release "frame line" counters | `host.rs` `SPLIT`/`PREPARING`/`MADE`/`LISTS`/`ALIVE` statics (:774-807), submit split in release (`ed252ec`), texture/copy/indirect lines (`host.rs:10260-10420`) | Submitting-thread phases (preparing, card steps, write-watch asks, copies, landing), draws/dispatches, indirect budget refusals, texture queue, copies, card buffer bytes | always, every few seconds | small atomics | works |
| Card clock | `host.rs:680-770` (`CARD_CLOCK_US`, `card_clock_watch`) | GPU busy/idle from fence-completion times; "idle behind us" | always | one thread + fence | works (timeline semaphores), coarser timing [unverified] |
| Draw counters | `queue.rs:972-1000` (frames that are powers of two: draws, drawn, dispatches, shader-cache hits/misses) | Recorded vs run on host | always | negligible | works |
| Pipeline stats | `pipeline/make.rs` (wait budget logs, `:564` screen-pass waits), `pipeline/library.rs` (loads/saves, `MADE`), `known.rs` | Pending pipelines, drops, library hits, save stalls | always | low | works |
| `victory warm` timing | `apps/victory/src/warm.rs` | Per-pipeline compile time (median, p90, p99, max in `findings.md`), crashes to `warm-bad.txt` | command | — | works (child processes) |
| Memory / VRAM | `host.rs:11354-11432` (`video_memory`, `log_video_memory`: DXGI local/non-local budget and use), budget-change log (:11372-11387); `pool.rs:544-570` (`VICTORY_POOL_STATS=1`); texture staging counters (`texture.rs:578-600`); library bytes (`library.rs:75, 243`) | VRAM budget and use; pool blocks; staging; library | always (POOL_STATS opt-in) | low | DXVK implements QueryVideoMemoryInfo with VK_EXT_memory_budget [unverified] |
| F3 panel / FPS line | `host/panel.rs` (`VICTORY_PANEL`, F3), `host/menu.rs:326` (`VICTORY_FPS_LINE`, default on) | fps, FG shown fps, draws, GPU busy, submit busy, copies, RAM, VRAM on screen; "recording time" only in diag | runtime toggles | the panel "costs some" (`findings.md`) | works |
| Streamline timing line | `streamline.rs:2550-2565` (`8a93538`), `VICTORY_STREAMLINE_LOG=<dir>` | Time in SL present, markers, FG state | with FG; log dir opt-in | low | works if SL works |
| GPU timestamps per list | `host.rs:1419, 2183-2190, 6588`; `copystat.rs:217` | Each list run and timed alone; slow lists logged with commands | `VICTORY_GPU_TIMING` (**diag**; turns late mode off, `host.rs:2987`) | high (serialises) | vkd3d-proton timestamps work [unverified] |
| copystat + counting allocator | `copystat.rs` (diag-only module; `#[global_allocator] Counting` at :422-467; `VICTORY_MEMORY_MAP` :570; `VICTORY_COPY_MODE`) | Where title-memory copies go, rates; Rust heap by size; memory map lines | diag build | the allocator cost 4.8 ms per frame when it was unconditional (#548) | works |
| Timeline (Chrome trace) | `timeline.rs`, `timeline/record.rs:480`, `timeline/hooks.rs` (wraps WaitOnAddress / title waits by binding imports) | Spans of all threads, waits and wakers, kernel VM calls, GPU submission times; text summary of each present's critical chain | `VICTORY_TIMELINE=<file>` / `_AT` / `_FRAMES` (**diag**) | moderate while recording; none otherwise | likely works; hooks bind host imports [unverified] |
| Sampling profiler | `crates/victory-loader/src/profile.rs` (`VICTORY_PROFILE=<from>,<to>,<ms>,<file>`), `stacks.rs` (`VICTORY_STACKS`) | Thread stacks (`module+rva`) by frame phase | **diag** | per-sample suspend | `SuspendThread`/`GetThreadContext` under Wine OK; symbolisation is module+rva only |
| Frame record/replay | `replay/` (`record.rs:61` `VICTORY_RECORD`, `play.rs`, `pixel.rs`, `diverge.rs`), `apps/victory/src/replay.rs`, `docs/replay.md` | One frame's D3D12 work and memory, replayed offline; per-pass medians; `--pixel` (which command changed a pixel); A/B shader translations | **diag** | big capture | probably works; captures are vendor-tagged (`replay/play.rs:3561`) |
| PNG capture | `capture.rs:15` (`VICTORY_CAPTURE=<dir>`) | Presented frames at powers of two | **diag** | readback | works |
| DRED / debug layer / GBV / WARP | `host.rs:905-955, 1999-2030` | Device-loss breadcrumbs and faulting address; validation | `VICTORY_D3D12_DRED[=light/faults]`, `_DEBUG`, `_GBV`, `_WARP` (**diag**) | light/faults ≈ free; full is slow | vkd3d-proton has its own breadcrumbs (`VKD3D_CONFIG=breadcrumbs`); DRED is partial [unverified] |
| GPU memory book | `book.rs` (`VICTORY_BOOK`, `VICTORY_SLOT_CHECK=1`) | Who owned the faulting VRAM address; stale slots | diag, with DRED | low | AMD descriptor bit layouts (`book.rs` note) |
| Fault book | `faultbook.rs:91` (`VICTORY_FAULT_BOOK=<file>`), `scripts/faultbook.py` | Write faults by site | **diag** | per-fault log | works (Wine faults also counted) |
| Pop watch, A/B, image watch, poke, timers | `popwatch.rs` (`VICTORY_POP_WATCH`), `ab.rs` (`VICTORY_AB` live toggles), `apps/victory/src/run.rs:446-540` (`VICTORY_WATCH`, `VICTORY_TIMER_LOG`, `VICTORY_POKE`), `crates/victory-hle/src/image_watch.rs` | Texture pops, A/B switch flips, title variables | diag mostly | low | works |
| Input / DS / translation logs | `VICTORY_GAMEPAD_LOG` (`gameinput.rs:1351`), `VICTORY_DSTORAGE_LOG` (`dstorage.rs:831`), `VICTORY_WAVE_WHY`, `VICTORY_SHADER_CENSUS` (`emit/bitcode/census.rs:63`), `VICTORY_DESC_WHY` | Per-subsystem traces | env | low | works |
| Up-copy check | `host/upcheck.rs` (`VICTORY_UPCOPY_CHECK=1`) | Correctness of card copies (stale sends) | release, opt-in | high | works |
| Crash log | `crates/victory-loader/src/crash.rs` | Faults as module+rva with stack, commit-limit messages (`xmem.rs:2089-2130`) | always | none | works |

**Not present:** no Tracy, puffin or ETW/PIX markers (beyond optional D3D object names for DRED), no PresentMon integration (the bug journal notes PresentMon produced nothing), and no per-subsystem VRAM attribution in release builds.

**Gaps to fill for our goals:**
- (1) Per-subsystem RAM attribution in **release**: the counting allocator is diag-only. Add cheap per-pool atomics (shadow copies, snapshots, upload/scratch spares, allocators, texture staging, DS staging, library) printed on one memory line.
- (2) VRAM by category: card buffer copies + twins, windows, textures, targets, heaps, FG, arenas. The counters exist piecemeal (`CARD_BYTES`, `WINDOW_CARD_BYTES`, `HOST_TEXTURES`) but there is no single summed line.
- (3) GPU time per pass in release without serialising: timestamp pairs per submission rather than per list in `VICTORY_GPU_TIMING` mode.
- (4) A Linux-side check: Wine page-fault counts and write-watch time (expose `watch` counters in release), plus vkd3d-proton and NVIDIA pipeline-cache hit rates.
- (5) A machine-readable frame log (CSV/JSON per second) instead of prose log lines, so runs can be compared automatically across forks.
- (6) Input latency is not measured at all. Reflex markers exist only with FG.
