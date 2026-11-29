# VIctory-RTX3090 — deep-dive notes

All paths are relative to `/home/user/repos/VIctory-RTX3090` unless noted. Every NVIDIA hash cited is a
hash in `/home/user/repos/VIctory-NVIDIA` (or the `nv/main` ref). Every RTX hash is a hash in this clone.
Nothing was built or run. Claims are tagged `[code-verified file:line]`, `[docs-only]` or `[unverified]`.

## 0. TL;DR

- **This repo is a history-rewritten republish of Kemerd/VIctory-NVIDIA-RT, plus one day (2026-11-28) of work by Cyphco.**
  Every commit was rewritten by a text replacement ("Grand Theft Auto VI"/"GTA VI"/"GTA6"/"Leonida" became
  "Unspecified Xbox Game"/"Game"/"another project", and `play-gta6-framegen.ps1` was renamed). That is why
  no hash is shared with NVIDIA. The trees are the same apart from those strings. RTX `99713504` = NV `22c6be2`
  and RTX `2be0a9f6` = NV `64d4931` [code-verified by `git diff`, see §1].
- **The closest NVIDIA snapshot is NV `8fc22547`** (2026-11-27 18:44 PST). The diff to RTX HEAD is the smallest of
  451 NVIDIA first-parent commits checked: 127 files, +43,412/−3,665 lines, excluding `.md`/`.cmd`. The code
  descends from the **foxhound line**: Kemerd branched at NV `a0fb040`, just after the foxhound merge `4db42779`.
  The pre-foxhound line's best match is 79,781 lines away (§1). RTX lacks
  **about 340 later NVIDIA commits** (NV HEAD `d4b5d51`) and 20 commits from the 64d4931..8fc2254 range, including the
  **vkd3d-proton empty-blob fix `d937776`** (relevant to the Arch/Proton goal).
- **Most valuable code unique to this fork, and absent even from NV HEAD:**
  1. **Pipelines from pieces** (`VICTORY_PIPELINE_PIECES`). The base always fails the title's device methods
     0x1c8 and 0x218, so about 8,000 pipelines are silently missing. This fork assembles and translates them, which
     closes a whole class of missing draws (goal 5) [code-verified `crates/victory-gpu/src/device.rs:349-410`].
  2. **The submit-thread CPU work package**: parallel send thread, refresh sets, title-write ranges, 4 KiB part
     merges and lean probes. These are generic D3D12-host CPU optimisations with self-check modes.
  3. **Standalone NVIDIA Reflex, HDR10 output and 32:9/21:9 output**, including the fix for the upload memory that
     crashed 32:9 runs.
  4. **The sampler-table path**, which lets static-sampler pipelines live in the pipeline library. This speeds up
     loading only; it does not raise fps.
  5. **Extra shader-translator ops and fixes** (eleboucher: `s_absdiff_i32`, `s_pack_*_b32_b16`, exact
     `v_ldexp_f32`, DPP compares, pieces blend and interpolation fixes) and about 45 not-yet-merged trustno1 PRs.
- **Native DXR ray tracing** (`VICTORY_NATIVE_BVH/RAYS/GLASS/SHADOW`): host BLAS/TLAS are built from the title's
  `XboxBvhBuilder` calls, and specific title shaders are binary-spliced to inline RayQuery. The code is ported from
  Linox-IDK/LNX-victory and Dekubi X. It has no measured fps, stalls the submit thread (CPU decode and resource
  creation under a global mutex), history includes Ampere TDRs, and test coverage is minimal. **Not worth taking for
  the ≥30 fps goal.** Keep as a later experiment at most.
- **The claimed RTX 5090 numbers (11.8 → 21.9 fps median) are a single README table from Kemerd** [docs-only
  `README.md:12-15`]. No log, scene definition or method is in the tree. They compare the whole ~30-switch "fast"
  set against "official settings", not individual changes. Several of the switches carry Kemerd's own note
  "Compiled only; not run in the game yet" (commit `d47ba060`).
- **Ampere-specific content is thin.** A launcher `VICTORY_NATIVE_BVH_BATCH=0` workaround for DXR build TDRs
  (D3D12 breadcrumb op 31 = BuildRaytracingAccelerationStructure) was added at 20:23 and **silently reverted 30
  minutes later** in `6817005f`. There is a fast-trace triangle cap against >2 s builds. Everything else (FSR 3
  frame generation on RTX 20/30, the MFG Unlocker option) is inherited from NVIDIA.
- **Regressions against NVIDIA in the cherry-picked base:**
  - Frame generation is made "ready" by default again. NVIDIA reverted that because it costs about 30 %
    (14 vs 20 fps on a 5070 Ti).
  - The FSR-without-DLSS boot-crash guard (#331/#459) is missing.
  - The Proton blob fix is missing.
  - `target-cpu=x86-64-v3` is forced in `.cargo/config.toml`.
  - Several default-on PR behaviours violate the repo's own "off by default" rule.
- **Security:** nothing hidden or malicious was found.
  - The downloads are NVIDIA Streamline (HTTPS, no hash pinning, WinVerifyTrust at load), AMD FidelityFX, the
    Microsoft Agility SDK and the third-party MFG Unlocker mod (all three SHA-256 pinned).
  - Downloads only happen on demand or after a prompt.
  - The title's own network access is clamped to loopback by HLE `net.rs`.

## 1. Identity and lineage

**Remote.** `self` = github.com/Cyphco/VIctory-RTX3090; `nv/main` = trustno1-coder/VIctory-NVIDIA HEAD `d4b5d51`
(2026-11-28 13:34 PST). There are 1,577 commits; the root is "Marvis Initial commit", 2026-11-23 01:15 +0100.

**Why no shared history.** The root commits have the same author and timestamp but different trees (RTX
`d44f4689` vs NV `f4504f64`). The diff between them is only the title name in six files. In mid-history,
RTX `99713504` vs NV `22c6be2` and RTX `2be0a9f6` vs NV `64d4931` differ only in scrubbed strings and one file
rename (`scripts/play-gta6-framegen.ps1` → `scripts/play-framegen.ps1`). So the entire history was passed through a
`git filter-repo --replace-text`-style rewrite. The last commit `5c2301ab` ("scrub title naming") is where Cyphco
did it. Every hash changed, while authors and dates were kept. Matching commits on (author time, email, subject)
gives 1,378 of 1,577 RTX commits matched to NVIDIA and 199 unmatched.

**Closest NVIDIA snapshot.** `git diff --shortstat <nv> HEAD -- . ':!*.md' ':!*.cmd'` was run for all 451 NV
first-parent commits since 2026-11-25. The minimum is NV `8fc22547` with 47,077 changed lines; next are `9b712a6a`
(47,163), `b4e1b082` and `63b902fe`. Against NV HEAD the diff is 186 files, +45,751/−31,960. The working base is
therefore **NV 8fc2254 minus the commits listed below, plus the fork's own code**. Cyphco's commit `abc2d954` is even
titled "Merge upstream 8fc2254", but it is a squashed single-parent commit of four files.

**Which NVIDIA line it descends from: the foxhound line.** NV merge `4db42779` (2026-11-26 19:41 PST, "Merge
the fork's main until 2026-11-26 into the foxhound base") has two parents:
- first parent `22c6be2`, the readmet3xt-lab "foxhound" tree;
- second parent `b190242`, the pre-foxhound trustno1/"local" line.

`git diff 22c6be2 4db42779` is empty, so the merge kept the foxhound tree. RTX holds the same merge as `7b56f3d3`,
which differs from NV `4db42779` only by the scrub (10 files, 14 lines). Its parents are RTX `99713504` (= NV
`22c6be2`) and RTX `96a78736` (= NV `b190242`).

**Kemerd's first commit `2c40dba9` has parent RTX `446fe559` = NV `a0fb040`** ("Update README.md", 2026-11-26 20:51
PST; the tree diff is only the scrub: 12 files, 16 lines). That commit is on NV's first-parent chain **after**
`4db42779`.

Smallest line diffs to RTX HEAD on each line (excluding `.md`/`.cmd`):

| Line | Commit | Lines |
|---|---|---|
| pre-foxhound (`b190242` first-parent) | NV `0a435665`, 2026-11-25 | 79,781 |
| foxhound before the merge (`22c6be2^` first-parent) | NV `02fc18a2` | 59,321 |
| post-merge | NV `8fc22547` | 47,077 |

So **all of this fork's code descends from the foxhound line.** The pre-foxhound files survive only as history. This
matters for merging: VIctory-RDNA4-linux branched from NV `0a43566532`, which is on the pre-foxhound line.

**Timeline and layers** (sizes from `git diff --shortstat`):

| Layer | Who | When | Base / what | Size |
|---|---|---|---|---|
| Marvisak/VIctory → "local" 7900XTX fork → trustno1 "foxhound" base | various | 11-23..11-26 | shared with NVIDIA | — |
| Kemerd/VIctory-NVIDIA-RT | Kemerd (55 commits), D Everett Hinton (29) | 11-26 22:40 → 11-27 16:07 PST | Branched at NV `a0fb040` (RTX `446fe559`, just after the foxhound merge `4db42779`); merged NV `64d4931` at RTX `2f0bc2d9` | +20,648/−627 over NV 64d4931 (81 files) |
| `pr/k12`, `pr/k9` merges | Erwan Leboucher (eleboucher, 16 shader/pieces commits), Victorywillbeours222 (face fix = NV `9eb44fa6`) | merged 11-28 13:02 CET | — | +1,191/−127 |
| Cherry-picks | Cyphco as committer | 11-28 13:02-13:04 CET | 35 NV commits from 64d4931..8fc2254 replayed linearly, a partial squash of 8fc2254 (DXGI tearing, underwater shader fallback, FG warm-up), and about 25 open trustno1 PRs | +12,417/−1,567 |
| Cyphco's own commits | Cyphco | 11-28 13:04 → 22:46 CET (47 commits in about 10 h, empty bodies, agent-paced) | Launchers, PR merges #1014 #402 #521 #993 #1242 #1094 #1204 #818, revert of T#845, native DXR port, RAGE decode, ReVIctory port | +14,532/−2,246 (66 files) |

**NVIDIA commits in 64d4931..8fc2254 that RTX lacks** (matched on author time and email):
- `d937776` — Proton empty-blob fix.
- `261078d` — Windows 10 runtime-version assertion.
- `c1cbdc9` — save sharing in F1, restarts keep options, DLSS fixes, monitor's card.
- `b4e1b08` (#544) — frame generation ready only when asked.
- `e68f48a` — stand-in pad by key position.
- `8fc2254` itself — only partly squashed.
- `805c77f`, `a4d05e7`, `9a7cd87` — README/credits.
- Docs `800dada`, `de4c8af`, `36fd13d`, `27d2d73`, `6d3ac70`, `7abed99`, `73ce91d` (docs/linux-proton.md), `1db4cea`,
  `7448ece`, `19cc6f0`, `f8eab8b`.

**Files present in NV HEAD and missing here:**
- Code: `gpudetile.rs`, `host/upq.rs`, `sampled.rs`, `save_share.rs`, `hle/modules/mnk.rs` (mouse and keyboard),
  `emit/lds.rs`, `emit/water_tile_append.rs`.
- Launcher and docs: `PLAY_FACES_FIX.cmd`, `bindings.ini`, `docs/linux-proton.md`, `docs/windows-memory.md`, issue
  templates.

**Third-party sources named in the code:**
- `native_rt.rs` is "Ported from Linox-IDK/LNX-victory c04e615 … Adapted for Dekubi X"
  [code-verified `crates/victory-gpu/src/native_rt.rs:1-3`].
- `traverse.rs` is "Copyright (c) 2026 Dekubi X contributors" [code-verified `crates/victory-shader/src/emit/traverse.rs:1`].
- `rt_bind.rs` follows fxceless victory-fork `9a9091d180`.
- Card window tiers come from crossducking/RAZDA4A-XEN 76b5813 (`shadow.rs:590-603`).
- The ambient reflection clamp comes from TaynanGT/Vice-Tay#99, itself from Serph91P's avatarmanz/VIctory-7900XTX#314.
- "ReVIctory", the source of `94484f9c`, is named only in a commit subject. Its origin is unknown (Open Questions).

**Why it was forked** [docs-only `README.md:1-10`, launcher headers]. Kemerd released VIctory-NVIDIA-RT "on its own"
for higher fps, 32:9 and HDR10, a one-click launcher, and groundwork for the title's ray tracing on RTX cores.
Cyphco then built an "RTX 3090 combined" preset for an Intel Core Ultra 7 270K Plus, 48 GB RAM and an RTX 3090 24 GB
(`PLAY-RTX3090.cmd:2-5`), and spent the rest of the day on hardware DXR.

## 2. Architecture as this repo has it

The crate layout is the one shared with NVIDIA. Only what this fork adds or changes is detailed.

| Crate | Purpose | Fork-relevant files |
|---|---|---|
| `apps/victory` | CLI and runner: `play`, `run`, `preload`, `warm`, `get-*` | `play.rs`: settings and launcher logic, built-in `SETTINGS` at `:54-111`, `settings()` at `:277-375`, env clearing at `:904-916`. `run.rs`: startup order. `native_1440p.rs`: 1440p and wide output patch. `main.rs`: Agility SDK exports |
| `victory-loader` | PE load, title-code patches, crash and profiling | `frame_rate.rs`: title fps patch. **`submit_merge.rs`** (new): title-code patch. `profile.rs`/`stacks.rs`: diagnostics sampling profiler |
| `victory-hle` | HLE of console DLLs and services | **`bvh_builder.rs`** (new): `XboxBvhBuilder.dll` interposer. `display.rs`: HDR answer. `gameinput.rs` + `gameinput/playstation.rs`: XInput, DualSense/DS4 over HID, keyboard stand-in. `dstorage.rs`: ring order. `xmem.rs`: write-watch, `on_wine()` at `:38`. `kernel.rs`: title affinity at `:461`. `net.rs`: loopback-only network |
| `victory-gpu` | D3D12.X → D3D12 translation, submission, memory mirroring, present, Streamline | New: `host/send_thread.rs`, `host/sets.rs`, `host/lean.rs`, `pipeline/pieces.rs`, `streamline/reflex.rs`, `streamline/guides.rs`, `streamline/targets.rs`, `hdr.rs`, `aspect.rs`, `keybinds.rs`, `loading.rs`, `native_rt.rs` + `native_rt/{batch,rage,refit}.rs`, `rt_bind.rs`, `descriptor/slots.rs` (mint17 PR), `descriptor/host/view_addresses.rs`. Heavily changed: `host.rs`, `shadow.rs`, `memory.rs`, `draw.rs`, `pipeline/{host,make,library}.rs`, `streamline.rs`, `texback.rs` |
| `victory-shader` | GFX10 decode → IR → DXIL | New: `native/pieces.rs` (3,407 lines), `emit/traverse.rs` (2,430), `emit/{glass,shadow}_{patch,splice}.rs`, `emit/glass_query.rs`, `emit/heap_address.rs`, `emit/mask_elsewhere.rs`, `emit/host_tlas.rs` (test-only DXR scene). Changed: `emit/lower.rs` (+1,304) |
| `victory-formats` | Texture layouts, BCPack | `bcpack.rs` rewritten by mint17 PR 5125e8dc (strip streaming, branchless rANS) |
| `victory-core`, `-pe`, `-pipeline`, `-game`, `xtask` | Config, PE parse, cache, title ids, asset policy | Unchanged in substance |

**End-to-end path** [code-verified `apps/victory/src/run.rs:106-430`]:

1. `play.rs` builds an env map: built-in `SETTINGS`, then launcher flags, then F1 `victory-settings.txt`, then
   `--set`. It clears every other `VICTORY_*` (`play.rs:904-916`) and calls `run`.
2. `victory_hle::streamline::Asked::from_env()` and `streamline::init` load Streamline early (`run.rs:127-129`).
3. `victory_loader::prepare` builds the image, then `native_1440p::prepare_sized` patches the display mode, scanout
   reservation and temporal scale for 2560x1440 or the wide size (`run.rs:157-240`). The title's FidelityFX
   upscaler is redirected to DLSS (`prepare_upscaler`).
4. `victory_loader::load` maps the image. Title DLLs are loaded (`load_title_dlls`) and imports are resolved
   through `HleResolver` → `SkipMovies` → `fidelityfx::Interpose` → **`bvh_builder::Interpose`** (`run.rs:338-360`).
5. Title-code patches: `write_sites`, then **`submit_merge::apply_asked`** (`run.rs:365-371`), then the
   `frame_rate` sites when a frame interval is asked (`run.rs:380-398`).
6. The title runs. Its D3D12.X device and list vtables are ours (`victory-gpu/src/device.rs`, `list.rs`). List calls
   are recorded and translated, either inline or by `VICTORY_THIN` workers (`list/thin.rs`).
7. Console shaders, as containers or now as pieces (device methods 0x1c8 and 0x218), are decoded and translated to
   DXIL in `victory-shader`. Workers build host pipelines (`pipeline/make.rs`), backed by the pipeline library
   (`pipeline/library.rs`).
8. The submitting thread (`host.rs`, `Host::submit`) mirrors title memory into host copies (`shadow.rs`, `watch.rs`,
   `memory.rs`), runs refresh and landing steps, then executes lists. With `VICTORY_SEND_THREAD=1` the execute and
   signal happen on `victory-send` (`host/send_thread.rs`).
9. Present (`host.rs:~11240-11275`) composes the scene, the UI plane and HDR10 into the swap chain (`compose.rs`,
   `hdr.rs`). Streamline DLSS SR/RR/FG and Reflex markers wrap it. The panel and menu are drawn on top.

## 3. What this fork changes vs its base

Base = NV `8fc22547`. "Default on?" means in code with no env set. "Launcher" means PLAY.cmd fast set and/or the
PLAY-RTX3090 files.

### 3A. Kemerd / Hinton (VIctory-NVIDIA-RT), 2026-11-26/27

1. **Parallel submit / send thread**
   - **Files:** `crates/victory-gpu/src/host/send_thread.rs:1-48` (`on()`), `:146` `hand_over`, `:173` `wait_idle`.
     Called from `host.rs:6477`; `card_before` waits at `host.rs:5066`/`5418`; present waits at `host.rs:11255-11262`.
   - **Mechanism:** after `send::take` freezes a submission's bytes, `ExecuteCommandLists` plus the fence `Signal`
     move to a `victory-send` thread. The submitting thread prepares the next submission at once. Order rules are
     documented at `send_thread.rs:15-34`.
   - **Requires `late()`**, which with the default `VICTORY_RELAY=2` is stage 3 (`host.rs:2866-2880`).
     `VICTORY_GPU_TIMING` forces `late()` off and so disables it.
   - **Benefit:** removes the queue calls from the submit thread, which is "the limit at 32:9" [docs-only
     `README.md:92-95`]. Kemerd's own commit says "Compiled only" (`d47ba060`, `d06b7abb`).
   - **Default** off; launcher `VICTORY_SEND_THREAD=1`.
   - **Risk:** medium. Hinton's `4c0d0e96` had to make Present wait, because otherwise the device was removed with
     0x887A002B (comment at `host.rs:11255-11261`). Cyphco removed it from the RT launcher in `6c2080b5` after hangs.
   - Generic D3D12, not NVIDIA-only.

2. **Refresh sets**
   - **Files:** `host/sets.rs:1-45`; `Step::RefreshSet` at `host.rs:2712`, `7943`.
   - **Mechanism:** `Memory::bring_up` used to push one `Step::Refresh` per title-memory copy (about 245 copies ×
     191 lists, "~52,000 single steps a frame" per README). With sets, a list holds one immutable shared `CopySet`.
     Walks take a set once, and batches re-add only invalidated members (`Seen`). `VICTORY_REFRESH_SET_CHECK=1` runs
     both forms and falls back if they disagree.
   - **Default** off; launcher on.
   - **Risk:** low-medium. Idempotence argument at `sets.rs:13-21`; there is a self-check mode. Generic.

3. **Title-write ranges**
   - **Files:** `host.rs:9387-9431` (`Batch::title_written`), `host/lean.rs:349-362`.
   - **Mechanism:** a title-memory write step that states its ranges drops only the overlapping refresh-ahead
     entries, instead of all of them. `_CHECK=1` verifies and reverts for that submission.
   - **Default** off; launcher on. **Risk:** medium; it relies on writes declaring their ranges correctly. Generic.

4. **4 KiB part merges**
   - **Files:** `shadow.rs:2842-2852`, `Shadow::merge_under_writes` at `shadow.rs:5126`.
   - **Mechanism:** a page copied before is re-read only in the 4 KiB parts that `watch::parts_written` journals as
     written since. A page never taken is read whole. `VICTORY_PAGE_PARTS=0` makes the journal report all parts.
   - **Default** off; launcher on. **Risk:** low-medium (it depends on journal accuracy). Generic.

5. **Lean probes**
   - **Files:** `host/lean.rs:13-56`, `:212-233`.
   - **Mechanism:**
     - `VICTORY_REFRESH_PROBE_US=<µs>` tries a small flush inline before waking threads.
     - `VICTORY_DECLARE_ACROSS_LISTS=1` drops repeat write declarations within a submission.
     - `VICTORY_REFRESH_PROBE_TEXTURES=1` stops light textures from pushing a small flush to the threads.
   - **Default** off; launcher 300 µs (150 µs in the RT launchers), plus 1 and 1. Low risk. Generic.

6. **Memory-by-address tuning**
   - **Files:** `memory.rs:110-245` (`faults_all`, `dirty_on`, `lean_on`, `buffer_faults_on`, `land_sent`),
     `:454-494` (`ASK_RUNS`, `ARENAS_AHEAD`), `:1588-1750`, `:2242` (`QUIET`).
   - **Mechanism:** the switches are `VICTORY_MEMORY_LEAN`, `_DIRTY`, `_BUFFER_FAULTS`, `_FAULT_PAGES`, `_FRESH`,
     `_ARENAS_AHEAD`, `_QUIET`, `_LAND_SENT` and `_ASK_RUNS`. They only matter for shaders that read memory through
     raw 40-bit addresses (`memory.rs:1-5`), i.e. the console's BVH builder and BVH walkers: **the title's
     ray-tracing path**.
   - **Benefit:** `_DIRTY` removed "7 to 8 ms of the submitting thread a frame" in RT runs [docs-only
     `memory.rs:125-133`].
   - **Default** off; launcher on.
   - **Risk:** without RT it is near no-op. `MEMORY_FAULT_PAGES=40000` (launcher) raises the 2,048-page budget about
     20×, so more arena memory in RT runs. Generic.

7. **Pipelines from pieces** ← most valuable for goal 5
   - **Files:**
     - `device.rs:349-410` (`unknown_pipeline<0x1c8|0x218>`).
     - `pipeline/pieces.rs:1-26` (layouts), `:43-51` `asked()`, `:186-197` `REFUSE_UNTRANSLATED`, `:286-294` `ONLY`.
     - `victory-shader/src/native/pieces.rs:1-110` (packet and register layouts; 32 tests).
     - Follow-ups `84f0ab41` (pieces carry the program hash so hash lists such as `VICTORY_LEAVE_OUT` and the UI
       composite match), `1a8500b7`, `c5a40cbd` (`VICTORY_HEAP_VIEW`, views from the resource heap; off),
       `6d9c88a6`, `0549d44c`, and eleboucher's blend, SRC1, FP16-interpolation, semantic-index and SV_Position fixes.
   - **Mechanism:**
     - The base returns failure for both methods, and "the title … goes without that pipeline, silently"
       (`device.rs:349-358`).
     - With the switch, the description (root signature + packet + state piece + per-stage code and metadata in
       title memory) is read and hashed on the title thread. Each stage is wrapped in a synthetic container (`VPP1`
       part + ISG1/OSG1), so the normal translation cache and translator apply.
     - With `REFUSE_UNTRANSLATED`, a stage that does not translate makes creation fail, so the title takes its own
       fallback.
   - **Benefit:** README says "so those draws happen" [docs-only]. The mechanism is code-verified.
   - **Default** off. The launcher sets `=1`, `_REFUSE_UNTRANSLATED=1` and `_ONLY=graphics` (compute from pieces
     is "being fixed", README:53).
   - **Risk:** medium.
     - Layouts were "observed in 48 calls of each method", with several fields labelled GUESS (`native/pieces.rs:12-80`).
     - A wrong register reading gives wrong blend, depth or cull state, i.e. wrong pixels rather than a crash.
     - Each wrong reading is refused with a reason that is logged once.
   - Generic. The `VICTORY_HEAP_VIEW` toggle is **not** in the shader cache key (`shader_cache.rs:75-95`), so stale
     cache entries are possible.

8. **Sampler table**
   - **Files:** `pipeline/host.rs:359-392`, `pipeline/library.rs:292-338`, `draw.rs:2388-2418`,
     `descriptor/host.rs:2090`.
   - **Mechanism:**
     - Immediate (static) samplers become a 256-slot tail table appended to every host sampler heap.
     - Pipelines then have no static samplers and can be stored in and loaded from `ID3D12PipelineLibrary`.
     - The base kept such pipelines out of the library because the NVIDIA driver bakes static-sampler slots into
       compiled PSOs. A PSO loaded in another process reads the wrong samplers: posterized colour grading was
       measured on a 4070 SUPER (`library.rs:298-315`).
   - **Benefit:** "1,593 of 2,759 host pipelines, 58%, were made again by the driver in every run"
     [docs-only `pipeline/host.rs:362-365`]. README says ~1,100 × 1.4 s. **Load time only.**
   - **Default** off. PLAY.cmd sets it always; all RTX3090 launchers set it.
   - **Risk:** if the bound sampler heap has no tail, the **draw is dropped** (`draw.rs:2400-2406`, counted by
     `sampler_refused`).
   - The underlying driver bug is NVIDIA-Windows. The fix itself is generic and also helps vkd3d-proton, provided
     the pipeline library opens at all (see 4.1).

9. **Pipeline wait policy**
   - **Files:** `pipeline/make.rs:426-431`, `:519-531` (`backlog`), `:551-575`, `:885-910` (`SLOW_WORKERS`).
   - **Mechanism:**
     - `WAIT_ONCE=1`: a wait that cannot end within the frame budget is not begun.
     - `WAIT_BACKLOG=64`: with more than 64 pipelines queued, the draw is dropped at once.
     - `SLOW_WORKERS=8`: extra threads compile slow early pipelines while idle.
   - **Benefit:** "list threads 780 to 260 ms a frame" in one RT run [docs-only `make.rs:556-562`].
   - **Default** off; launcher on.
   - **Risk:** trades stutter for **transient missing draws**, i.e. pop-in. This is in tension with goal 5. Generic.

10. **Streaming tweaks**
    - **Files:** `texture.rs:465-490` (`TEXTURE_LOOK_ONCE`), `texture/ahead.rs` (`TEXTURE_READ_AHEAD`),
      `pool.rs:524-536` (`STAGING_NO_ZERO`), `shadow.rs:362-375` (`SEND_COPIED_FIND`), `hle/modules/files.rs`
      (`FILES_BUFFERED`).
    - **Mechanism:** read a guarded texture at most once a frame; read staged buffers ahead on our threads; skip
      zero-filling staging that detiling fully overwrites; find copied ranges by start; buffered file reads.
    - **Default** off; launcher on. Low risk. Generic.

11. **Standalone NVIDIA Reflex**
    - **Files:** `streamline/reflex.rs:1-60` (`Reflex::from_switch`), `:453` `begin`, `:508` `sample`;
      `streamline.rs:19-21`, `:146`, `:447` (needs Streamline loaded), `:682-697`, `:1067-1080`; input-sample hook in
      `hle/modules/gameinput.rs` (`14f973b3`).
    - **Mechanism:**
      - `slReflexSleep` plus PCL markers. The sleep and SimulationStart sit at the title's first pad or keyboard
        reading of a simulation, not at the frame-origin wait.
      - Frame tokens come from that index, and frames are assumed "one frame deep" (`reflex.rs:11-33`).
      - The base NV only had Reflex enabled as part of DLSS-FG.
    - **Default** off; PLAY.cmd and the RTX3090 launchers use `boost`.
    - **Risk:** low-medium. The sleep happens on a title thread, and the depth assumption is unverified.
      NVIDIA-only; it needs DLSS or FG loaded.

12. **HDR10 output**
    - **Files:** `hdr.rs:1-60` (switch, PQ, paper white), `:149` probe, `:241-290` `set_swap_chain`
      (G2084/P2020 + `SetHDRMetaData`); `hle/modules/display.rs:57-93`; `compose.rs`.
    - **Mechanism:**
      - Only if `VICTORY_HDR=1` **and** the primary output reports HDR10.
      - The title's `TryEnableHdr` returns "enabled" with the display's nits. The value `HDR_ENABLED=0` is labelled
        "GUESS … never confirmed against a run" (`display.rs:59-62`).
      - SDR UI is placed at `VICTORY_HDR_WHITE` (default 203 nits).
    - **Default** off. **Risk:** medium; the enum value and the info layout are guesses. Generic DXGI.

13. **32:9 and 21:9 output, and the upload-memory crash fix**
    - **Files:**
      - `apps/victory/src/native_1440p.rs:35-62` (`VICTORY_DISPLAY_WIDE`, width 2560..7680 in steps of 8, height
        1440), `:75-110` (patches the SDR mode and the scanout reservation).
      - `play.rs:300-312` (`--res wide` = 5120x1440, `ultrawide` = 3440x1440).
      - `compose.rs:136-143` and `draw.rs:5376-5496` (`VICTORY_UI_LETTERBOX`; the UI composite is found by title
        hashes **or by shape**, a one-triangle premultiplied output-sized draw).
      - Alternative `aspect.rs` (`VICTORY_ASPECT`, which rewrites projection `_11` in title memory; not used by the
        launchers).
      - **The 32:9 crash fix** is `77153e48` at `upload.rs:55-91`.
    - **Mechanism (crash fix):** at 5120x1440, the title's screen-sized memory left about 150 MiB in the
      [4 GiB, 2^37) window where list uploads must live. The memory-by-address directory and arenas took 80 MiB, the
      19th upload arena failed, `allocate_upload` returned null and the title exited. With `VICTORY_DISPLAY_WIDE` set,
      those reservations try [2^37, 2^40) first (`out_of_reach_order`). A null upload now logs a warning (`list.rs`).
      Mumogg's cherry-picked `69d0b600` (title memory below 128 GiB) is related.
    - **Default** off; set by `--res wide|ultrawide`.
    - **Risk:** low for the fix. The UI-by-shape heuristic could misfire. The 16:10 and 2560x1080 sizes are refused
      (README:34). Generic.

14. **Frame-rate fix**
    - **Files:** `crates/victory-loader/src/frame_rate.rs:45-75` (`interval_ms_of`).
    - **Mechanism:** the launcher's `VICTORY_FRAME_INTERVAL_US`, not only `_MS`, now patches the title's rate reads
      (the `SimRate` site). Otherwise above 30 fps game time ran too fast. `--fps N` → `VICTORY_FRAME_INTERVAL_US`
      (`play.rs:353`) → our frame clock (`victory-gpu/src/frame.rs:70-90`) plus title patches (`run.rs:380-398`).
    - **Default** on with the launcher. NV HEAD fixed the same independently (`asked_interval_us`), so this is not
      unique any more. Generic.

15. **Title ray tracing through the builder (`VICTORY_RT_NATIVE`)**
    - **Files:** `hle/modules/bvh_builder.rs:1-30`, `:158-170` `on()`, `:248-305` `Interpose`; `pipeline/make.rs:118-127`.
    - **Mechanism:** the title's 7 `XboxBvhBuilder` imports are wrapped, counted and forwarded, and the console
      builder's own 52-53 compute programs run on the card (`builder_runs`, `pipeline.rs:469`).
    - **Benefit:** README says "It works, at 5-8 fps" [docs-only].
    - **Default** off. PLAY.cmd option 3 sets `=1`. The RTX3090 RT launchers set `=0` and use native DXR instead.
    - **Not useful for ≥30 fps.**

16. **DLSS Ray Reconstruction**
    - **Files:** `streamline/guides.rs:1-50`, `streamline/targets.rs`, `streamline.rs:29`, `:111`, `:274`, `:439`
      (`a814820b`, `1de3cfb4`).
    - **Mechanism:** finds the G-buffer as "the first four other render targets" of draws that write the DLSS
      motion target, then converts them to RR guides with a compute pass.
    - **Benefit:** "the reading … not yet confirmed". **Useless without RT.**
    - **Default** off. NVIDIA-only.

17. **PLAY.cmd one-click launcher** (Kemerd `0e73c908` + Hinton). See §5. Windows batch only.

18. **Small things:**
    - Loading lines under the FPS line (`loading.rs`).
    - "pipelines being made" line.
    - Crash files `crash-<run>.log`/`.dmp` next to `PLAY.cmd` (`5fbd9600`).
    - Rebindable keyboard stand-in pad keys in F1 (`keybinds.rs`, `4c0d0e96`). This **replaced** NV's
      layout-position mapping (`gameinput.rs` diff: `LETTER_POSITIONS` and `pad_key` removed), so the AZERTY fix
      regressed.
    - Hinton crash fixes `e0850f13`: jitter phase count, clzero stubs out of reach, upload refusals logged.
    - Win10 Agility SDK in PLAY.cmd (`bc72d445`).

### 3B. Cyphco (RTX3090 combined), 2026-11-28

19. **Cherry-picked open trustno1 PRs** (not present in NV HEAD by subject search, except `3d695c1f`, NV `843f9de`).
    The ones that change defaults:
    - **#1014 GPU-read-only clip.**
      - `1fa9f448` (`shadow.rs:3193-3206`, `hle/modules/xmem.rs`).
      - Shader UAV write declarations are clipped where XMem says the memory is `PAGE_GRAPHICS_READONLY`.
      - Claimed "+16% FPS" [unverified].
      - **Default ON** (`VICTORY_GPU_RO_SKIP=0` disables it; `_CHECK=1` verifies).
      - Risk: lost GPU writes if the title writes through such memory anyway.
    - **`233d3ed3` write-watch large `XMemAllocDefault`.** **Default ON** (`xmem.rs:348`).
    - **`8ca5bed1` pooled persistently-mapped readback.** **Default ON** (`texback.rs:57`).
    - **`6d124f7e` title thread affinity "fast cores first".** **Default ON** (`kernel.rs:461-475`). On Wine the
      efficiency-class data may be absent.
    - **`ea75d686` card windows sized for 16/24 GB.** **More VRAM by default.**
      - ≥20 GiB budget: 5,120 MiB of windows and 91 % budget line.
      - >12 GiB: 2,560 MiB and 89 %.
      - Code at `shadow.rs:604-637`.
      - Applies to both the 3090 and the 5090.
    - **`82dc473d` dynamic slots 458,752**, plus `VICTORY_DYNAMIC_SLOTS` (`descriptor/host.rs:2047`).
    - **`943945c4` `runs_wide`** for >65,535-group indirect dispatches on NVIDIA.
    - **`72b7f1cc` 2-level bitmap DynamicSlots allocator** (`descriptor/slots.rs`, 1,028 lines).
    - **`5125e8dc` BCPack rewrite.** 3,390-line churn; a correctness-sensitive texture decode.
    - **`93591cb1` root-signature dedupe and OPTIONS19 cache** (`samplers.rs:120-171`).
    - Others: `40752d0c`, `d169b124`, `96a743f1`, `0e85db17`, `b10a2049`, `7612b4c4` (AVX2 non-temporal stores),
      `06260d43`, `f283b8d0`/`34fa6837` (fence events), `abdd7bef` (X-only mesh indirect), `668a5919` (depth planes),
      `eb6595c1` (`ds_bpermute` on Wave32), `50b1bbfe` (divergent wave64 latches), `b94e624f` (DPP/swizzle EXEC rules),
      `e2449564`, `c207eabf` (`VICTORY_MEMORY_NEAR`), `1be5149e` (RT arenas against their own budget),
      `8dcaf739` (#818 ambient reflect clamp).
    - Later merges in `50dd72bf`:
      - #521: NaN/Inf/negative light-probe scrub.
      - #993: device-removed fence text.
      - #1242: dense TextureQueue.
      - #1094: lock-free `PageEpochs`, SeqLock ranges, lock-free `land::Pool`. This is concurrency-heavy, so
        **high review need**.
      - #614: AVX2 `word_runs`.
    - #1204 root SRV byte bias (`4a5016e6`).
    - #402 `CS_RaytracingResolve` in a background queue (`543cef17`; `VICTORY_RT_RESOLVE`, `pipeline/make.rs:140-151`).
    - Risk overall: many concurrency changes merged in minutes with no run evidence in the tree.

20. **Revert of T#845** (`e739b919`). It drops 1,543 lines of crosslane tests plus a `lower.rs` change that "rejected
    hundreds of game pixel shaders with divergent quad reads". This deliberately prefers translating possibly-wrong
    quad reads over refusing them. Check against NV HEAD's handling.

21. **eleboucher shader fixes** (via `pr/k12`, `pr/k9`):
    - `s_absdiff_i32` and `s_pack_ll/lh/hh_b32_b16` translations. Present here (`emit/lower.rs`, `emit/valu_tests.rs`);
      NV HEAD only has the opcode names in `gfx10/opcodes.rs`.
    - Exact `v_ldexp_f32`.
    - DPP first operand on compares.
    - SCC of mask ops in 32-lane pixel waves.
    - Lane-mask join.
    - Pieces: blend constant and SRC1, FP16 interpolation, cull distance, semantic index, SV_Position, 8/16-bit typed
      vertex fetch.
    - Cyphco follow-up `2cc4ffc1` passes the guard to DPP in `v_cmp` and removes a duplicate arm.
    - **Directly useful for goal 5.** Generic.

22. **Native DXR**
    - **Files:**
      - `native_rt.rs` (2,030 lines): `on()` `:33-41`, `build` `:650-756`, `build_one` `:758-1276`, `buffer` `:427-460`.
      - `native_rt/{batch.rs,refit.rs,rage.rs}`.
      - `rt_bind.rs:1-98`.
      - `bvh_builder.rs:174-240` (`parse_native_build`), `:479-491` (native build before the title's own call).
      - `emit/traverse.rs:1-64`, `emit/glass_patch.rs:1-35`, `emit/shadow_patch.rs:1-40`, `emit/heap_address.rs:1-26`,
        `emit/mask_elsewhere.rs:1-25`.
      - Shader cache key entries at `shader_cache.rs:81-91`.
    - **Mechanism:** see §4.2.
    - **Default** off. The RT/DEBUG/DRED/PROFILE launchers turn it all on.
    - **Risk:** high (see §4.2). NVIDIA-tested. DXR tier ≥1.0 is needed (`native_rt.rs:479-495`, `:665-671`), so it
      is vendor-generic in principle.

23. **RAGE vertex and index decode** (`6817005f`). See §4.2.
    - **Files:** `native_rt/rage.rs:1-30`, `:65-110`, `:114-130` (VB fingerprint), `:175-215` (meshlet unpack),
      `:217-238` (IB fingerprint); cache in `native_rt.rs:548-646`.
    - The same commit **silently reverted `VICTORY_NATIVE_BVH_BATCH=0` → `1`** in all three RT launchers.

24. **BVH flag policy** (`refit.rs:28-43`, `:98-118`; commits `f48a0d30`, `9f7c1d7f`, `6b01d320`, `20e750ea`,
    `514d5099`, `b9733a85`, `f2160d41`):
    - Static non-updatable BLAS ≤ `VICTORY_FAST_TRACE_MAX_TRIS` (24,576) are upgraded from PREFER_FAST_BUILD to
      PREFER_FAST_TRACE. Larger ones stay, "to avoid >2 s NVIDIA DXR SAH build TDR hangs (0x887A0006)".
    - `ALLOW_COMPACTION` is always stripped, because copies alias the source buffer.
    - A refit is allowed only `init_frame + 2` frames after a build (`native_rt.rs:96-101`).
    - There is a pre-build UAV barrier, and replaced structures get a 16-frame retire (`native_rt.rs:101-111`).

25. **Ampere TDR workaround** (`5fc43cba`, reverted by `6817005f`). See §4.2.

26. **ReVIctory port** (`94484f9c`):
    - **Submit merge.**
      - `crates/victory-loader/src/submit_merge.rs:1-25` (what), `:65-104` (byte layout of 1.0.2.1), `:241-282`
        (`apply`), `:286-310` (`apply_asked`).
      - A 7-byte title-code patch with a near trampoline: the title's cache-flush list goes into the same
        `ExecuteCommandListsX` as the lists around it, so one call instead of three.
      - Guarded by an exact byte compare of a 184-byte window.
      - Off by default. Only the RT/DEBUG/DRED launchers set `VICTORY_TITLE_SUBMIT_MERGE=1`; PLAY-RTX3090.cmd does not.
      - Risk: medium. It changes the title's submission granularity, which the layer's per-submission
        refresh/landing logic sees. No run evidence.
    - **DirectStorage order** (`hle/modules/dstorage.rs:810-860`, `:1049-1150`).
      - `VICTORY_DSTORAGE_ORDER` defaults to **`oldest`**: oldest batch first, costliest reads first within a batch
        (cost model at `:840`).
      - `VICTORY_DSTORAGE_WAKE` defaults to **`one`**: notify one idle worker per read, using an `IDLE_WORKERS` counter.
      - **Both are default ON**, which violates AGENTS.md "off by default".
      - Reads are sorted only within a run between Status entries, so completion semantics hold.
      - Risk: low-medium (wake logic).
    - **`draw.rs` HeapRanges** (`:788-810` `has`, `forget_part` sparse path at `:795`) and **`heap_buffer_pass`**
      (`:1269`, which skips no-op `None` updates and borrows rather than clones the `Arc`). Low risk.
    - **`shadow.rs` scan reductions.** Low risk.

27. **Card dirty-range coalescing**
    - **Files:** `4a5016e6`; `shadow.rs:837-875`, `:1093-1123`.
    - **Mechanism:** dirty ranges ≤ `VICTORY_CARD_COALESCE_GAP` (**default 256 bytes, ON**) apart are merged before
      the CPU→card copy, for buffers that are not shader-written.
    - **Risk:** medium. Gap bytes are re-sent from the CPU side. If anything else wrote the card copy (card steps or
      relay copies) without the CPU side knowing, the copy clobbers it. There is no check mode.

28. **Build flag**: `.cargo/config.toml` forces `-C target-cpu=x86-64-v3` for `x86_64-pc-windows-msvc`, tuned for
    the Core Ultra 7. The binary is AVX2/BMI2/FMA-only; fine for any RTX-era CPU, but unannounced.

29. **Launchers** `PLAY-RTX3090*.cmd` (see §5), diagnostics `13f38fd3` (DRED batch printout, deduplicated debug
    logs), `91b4f62d` (keep `--set` across warm-up and F1 restarts), `a7300657` (`VICTORY_WARMUP_RESTART=0`).

30. **Regressions relative to the NV 8fc2254 that `abc2d954` claims to merge** (`git diff 8fc22547 HEAD -- apps/victory/src/play.rs`):
    - **FG made ready by default again.** `play.rs:318-327` sets `framegen_x = Some(0)` unless `--no-framegen-ready`.
      NV's comment says ready-but-off routes frames through Streamline's swap chain, "which held an RTX 5070 Ti's
      first playable part at 14 a second (20 without)" [docs-only NV 8fc2254 `play.rs`]. PLAY.cmd's default is
      `C_FG=ready`, and the RTX3090 launchers never pass `--no-framegen-ready`.
    - **The FSR-FG guard is gone.** `play.rs:337-351` lost the `dlss_on &&` guard that NV added for #331/#459 (a
      boot-screen crash, 0x80000003).
    - **`offer_dlss` #514 lost.** DLSS picked in F1 no longer auto-fetches after an earlier "no".
    - **`WARMUP_SECONDS` 10 → 30** (`play.rs:777`).
    - **Missing `d937776`** (Proton pipeline-library fix).
    - **Missing `261078d`** (Windows 10 runtime-version assertion).

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton

- The program is Windows-only by design: the `x86_64-pc-windows-msvc` target (`rust-toolchain.toml`), the Windows CI
  runner (`.github/workflows/ci.yml:19`) and `windows`/`windows-sys` crates everywhere. **Wine/Proton plus
  vkd3d-proton is required.** Nothing in this fork adds Linux support.
- Wine-aware code is inherited:
  - `on_wine()` checks for `wine_get_version` (`hle/modules/xmem.rs:37-47`) and switches section commits
    (`:858-882`, `:2189`).
  - WARP-on-Proton handling (`host.rs:1084`).
  - A vkd3d-proton `E_INVALIDARG` note (`pipeline/host.rs:126`).
- **Missing Proton fix.** RTX still calls `CreatePipelineLibrary(&[])` with a non-null empty slice
  (`pipeline/library.rs:543-575`). NV `d937776` explains: "vkd3d-proton refuses a zero-length blob whose pointer is
  not null". Under Proton the library never opens, so this fork's sampler-table benefit is lost there. It must be
  ported.
- **PLAY.cmd under Wine.** It reads `ver`. A Wine prefix reporting Windows 10 (build < 22000) triggers the `:win10`
  branch (`PLAY.cmd:23-26`, `:313-347`). That branch tries `%SystemRoot%\System32\curl.exe` and `certutil`, which a
  standard Wine prefix does not ship (unverified), to fetch Microsoft's `D3D12Core.dll`, and then switches to
  `victory-win10.exe`. Under vkd3d-proton the Agility SDK is irrelevant. Either set the prefix to Windows 11 or call
  `victory.exe play …` directly.
- **Auto-downloaders spawn `powershell.exe -ExecutionPolicy Bypass`** (`play.rs:417-430`, `:467-480`, `:544-560`).
  This will not work in a stock Wine prefix; place the DLLs manually.
- **Streamline (DLSS, Reflex, DLSS-FG) needs NVAPI under Proton**: `PROTON_ENABLE_NVAPI=1` / dxvk-nvapi, and the GPU
  not spoofed as AMD.
  - FG capability is decided **by adapter name** (`streamline.rs:810-816`; 4-digit model starting 40 or 50), so a
    spoofed name disables DLSS-FG.
  - Streamline DLLs must pass `WinVerifyTrust` (`streamline.rs:913-943`, called at `:604`). Whether Wine's wintrust
    validates NVIDIA's Authenticode chain is unverified (Open Questions).
- **HDR10** needs `DXGI_OUTPUT_DESC1` to report G2084 (`hdr.rs:149-190`). Under Proton that requires an HDR-capable
  path (gamescope or KDE with DXVK/vkd3d HDR enabled) [unverified].
- `MEM_WRITE_WATCH`/`GetWriteWatch` and `VirtualAlloc2` with address requirements are used heavily (`upload.rs:105-130`,
  `xmem.rs`); Wine supports both. The wide-output reservation range up to 2^40 is within Wine's 47-bit user space.
- **The title's network is clamped to loopback** (`hle/modules/net.rs:1-17`, `:729-760`). That suits single-player
  and is harmless under Wine.

### 4.2 NVIDIA RTX 30/40/50 specifics

**DLSS SR/RR/FG and MFG.**
- `play.rs:316-336`: `--dlss` → `VICTORY_DLSS=1`, `VICTORY_DLSS_MODE`, `VICTORY_STREAMLINE_DIR`.
  `--framegen N` → `VICTORY_FRAMEGEN=1`, `VICTORY_FRAMEGEN_X=N`. "Ready" means `X=0`.
- `VICTORY_TEXTURE_ROOM_PERCENT` is 80 with FG on and 86 when ready.
- `streamline.rs:2690-2706` caps `num_frames_to_generate` at Streamline's `numFramesToGenerateMax`, so 3x-6x only
  work where the card reports them (RTX 50).
- `--fg-type auto|dlss|fsr` (`play.rs:337-351`): on RTX 20/30 AMD FSR 3 FG at 2x is used (inherited
  `streamline/fsr.rs`). MFG Unlocker is opt-in (`play.rs:534-635`).
- **All inherited except RR.**

**Reflex.** Standalone (3A #11). This fork only.

**Ampere TDR workaround.**
- Commit `5fc43cba` set `VICTORY_NATIVE_BVH_BATCH=0` in the RT launchers "to avoid Ampere DXR op 31 TDR hangs". In
  D3D12's breadcrumb enum, op 31 is `BUILDRAYTRACINGACCELERATIONSTRUCTURE`.
- **`6817005f` (30 minutes later) put it back to `=1` without saying so** [code-verified launcher diffs].
- Plausibly, decoding the quantized `vf=16` vertices (instead of feeding them to DXR as `R32G32_FLOAT` garbage, i.e.
  huge degenerate triangles) removed the slow SAH builds that caused the TDR. This is **unverified**.
- What BATCH means (`native_rt/batch.rs:1-19`): `=1` gives builds of one title call separate parts of a scratch
  arena with barriers only on dependencies. `=0` puts one shared scratch and a barrier after every build. On a 5090,
  512 small BLAS took 62.9 ms at `=0` against 0.73 ms at `=1` [docs-only `batch.rs:8-11`]. **`=0` is incompatible
  with 30 fps.**
- The remaining guard is the fast-trace cap (`refit.rs:28-43`). It is not Ampere-specific.
- The README's Windows advice is `TdrDelay=10` plus stock clocks (`README.md:21-28`). It does not apply on Linux.
  There the NVIDIA driver reports an Xid and vkd3d-proton reports device loss; behaviour is unverified.

**Other Ampere-relevant items.**
- `VICTORY_ADAPTER=RTX 3090` in the launchers is a name filter. A mismatch falls back to the card with the most
  memory (`victory-shader/src/emit/host.rs:91-105`), so it is harmless on a 5090.
- Large-VRAM defaults (5,120 MiB windows, 91 %) kick in at ≥20 GiB budget, i.e. on the 3090, 4090 and 5090.
  RTX 30 cards with 8-12 GB get 9 %/≤1,024 MiB (`shadow.rs:604-637`).

**Native DXR, how it works.**
1. **Hook.** Any of `VICTORY_NATIVE_BVH/RAYS/GLASS/SHADOW=1` or `VICTORY_RT_NATIVE=1` makes
   `bvh_builder::Interpose` wrap the 7 builder imports (`bvh_builder.rs:158-170`). `VICTORY_BVH_HOOK`, set by the
   launchers, is **never read** (only mentioned in comments in `rt_bind.rs:1` and `native_rt.rs:4`).
2. **Build.** In `build_batched`, before calling the title's own function, each batched desc's standard
   `D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS` is parsed into a `Build::Bottom` (56-byte triangle geometry
   descs, triangles only) or a `Build::Top` (`bvh_builder.rs:174-240`, `:479-491`).
   `victory_gpu::native_rt::build` then queues a closure on the title list via `list::external`. The closure runs on
   the recording or thin worker, takes the global `STORE` mutex, sweeps idle structures (`IDLE_FRAMES=300`), issues a
   UAV barrier-all, and builds each structure (`native_rt.rs:650-756`).
   - BLAS inputs are host GPU addresses of the layer's host copies of the title's index, vertex and transform buffers
     (`host_address` → `shadow.refresh`, `:415-425`).
   - TLAS instances are read from title memory and retargeted to host BLAS addresses (`retarget_instances`, `:462`),
     then uploaded.
   - Result buffers are per-structure `CreateCommittedResource` calls in a DEFAULT heap (`:427-460`), made **on that
     worker under `STORE`**. That is D3D12 object creation under a lock every frame needs, which AGENTS.md forbids.
3. **The title's own builder programs do not run** with `VICTORY_RT_NATIVE=0` (`pipeline/make.rs:118-127`,
   `pipeline.rs:469-480`). The title still records its builder calls, and their compute dispatches are dropped.
4. **RAGE quantized vertices and meshlet indices** (`native_rt/rage.rs`):
   - `vertex_format == 16`: 24-24-16-bit quantized positions with a 32-byte bias/swizzle/scale header at `vb - 32`.
     They are decoded on the CPU to `R32G32B32_FLOAT` (`:65-110`).
   - `index_format == 53`: cluster-packed triangles (header, 16-byte clusters, 7-bit local indices) unpacked to
     `R16_UINT` (`:175-215`).
   - `stride & 0x8000`: winding flip.
   - The decoded buffers are put in **UPLOAD heaps** (system RAM, read over PCIe by the build;
     `native_rt.rs:534-546`).
   - They are cached by a fingerprint of **only the 32-byte header plus the first vertex** (or the IB header plus the
     first primitive) (`rage.rs:114-130`, `:217-238`). Deforming or reused buffers whose first bytes do not change
     will use **stale geometry**.
   - The layouts' provenance is "XboxBvhBuilder.dll (LoadTriangles/ReloadTriangles)". They read as reverse-engineered
     from the title's DLL. No capture evidence is in the tree [unverified].
5. **Rays.**
   - `traverse.rs` pattern-matches the console's software BVH4 loop plus epilogue in SSA IR and replaces it with
     inline `RayQuery` against `SLOT_TLAS`. It declines on any mismatch, which leaves the emulated node test.
     **It has 1 unit test for 2,430 lines** (`traverse.rs:1-17`, `:42-64`). Cyphco claims "45 matched title shaders
     (0 DXIL errors)" [docs-only commit `cddb9e87`].
   - The glass and shadow traces are handled by **binary splicing of specific title programs identified by container
     digest** (`glass_patch.rs:1-35`, `shadow_patch.rs:1-40`). Notes from those files: opaque geometry only, so
     alpha-tested foliage is invisible to these rays; geometric normal 0, so the "screen-reuse test fails and every
     hit goes to the resolve". A per-dispatch selector (`ttmp15`) falls back to the title walk when host TLASes are
     not bound.
   - `rt_bind.rs` matches each dispatch's structure view address to a host TLAS. The glass trace on the water layer
     is skipped unless `VICTORY_NATIVE_GLASS_WATER=1` (`:89-98`).
   - `heap_address.rs` and `mask_elsewhere.rs` are translator changes these programs need. All of these switches are
     in the shader cache key (`shader_cache.rs:81-91`).
6. **Performance evidence.**
   - The only number is a comment claiming fast-trace BLAS cut "raytracing GPU time from ~130 ms to ~10 ms"
     [docs-only `refit.rs:108-110`]. There are no fps figures.
   - The README's 5-8 fps is the *software* RT_NATIVE path.
   - CPU costs: decode, instance reads and `CreateCommittedResource` calls happen on the submit/thin workers.
   - VRAM: no compaction, no budget cap (only the `BYTES`/`DECODED_BYTES` counters in `summary`, `native_rt.rs:1333`),
     and a 300-frame idle retention.
   - History: thin-worker deadlock (`029f5f5a`, `480a4eec`), RayQuery hang (`ed036ae7`), Ampere TDR (`5fc43cba`).
7. **Verdict for ≥30 fps:** **SKIP for the first merge.** The non-RT path is already at about 22-30 fps on
   5070-5090-class cards (README tables), and this adds BVH builds plus traversal on top. If ever revisited, the
   design must change: move resource creation off the hot path, use DEFAULT-heap decoded geometry with full-content
   hashing or write-watch invalidation, re-enable compaction, and add a VRAM cap.

### 4.3 Input and controller

- Input path, inherited from NV:
  - The HLE GameInput module reads XInput slots 0-3 first.
  - Sony pads (DS4, DualSense, DualSense Edge) are read over raw HID, USB or Bluetooth, with rumble
    (`hle/modules/gameinput/playstation.rs:1-40`; ported from AnyXboxX and FrancescoGelosoEterea/VIscosity d8db7a0).
    Their report layouts follow Linux's `hid-playstation`.
  - The keyboard drives a stand-in pad.
- Fork changes:
  - The stand-in pad's keys are rebindable from F1 (`victory-gpu/src/keybinds.rs`, `VICTORY_KEY_*`).
  - NV's scan-code layout mapping was lost (3A #18).
  - The Reflex input-sample marker sits at the pad reading (`14f973b3`).
- **No PlayStation button prompts** in this fork.
- **DualSense on Linux:**
  - Via Steam Input, the pad appears as XInput: works.
  - Via the built-in HID reader, Wine must expose hidraw for Sony devices (winebus hidraw).
  - Feasibility is high either way. Untested here.

### 4.4 Shaders and pipelines

- **Pipelines from pieces** is the single biggest missing-draw fix in any fork reviewed here (3A #7). It is graphics
  only by launcher default. Compute pieces exist but are "being fixed".
- eleboucher translator fixes (3B #21). Revert of T#845 (3B #20).
- Pipeline waits trade stutter for transient dropped draws (3A #9). Sampler table trades a tail of 256 sampler slots
  per heap for library storage (3A #8). Both drop draws on failure rather than drawing wrong.
- Dropped draws are visible in the FPS line: "dropped N without a host pipeline (M being made)" (`host.rs:10756-10760`).
  The sampler table has a `sampler_refused` counter.
- Base NV leaves out the ~1,000 `CS_RaytracingResolve` shaders when the builder is off (`pipeline/make.rs:140-151`).
  This fork's #402 only moves them to a background queue when RT is on.
- Compile stutter: the base has `victory warm`, `VICTORY_PIPELINE_BOOK`, the library and preload. This fork adds the
  slow workers and wait policy. `VICTORY_PRELOAD_JOBS=16` set by the RTX3090 launchers is **cleared** by `prepare()`
  (not in `KEPT`, `play.rs:123-133`, `:904-916`) before `preload` runs, so it has no effect.

### 4.5 Performance

- **Claimed** [docs-only `README.md:12-15`]: RTX 5090, 2560x1440, DLSS Quality, open world, no FG.

  | | official | fast |
  |---|---|---|
  | median | 11.8 fps | 21.9 fps |
  | best | 18.3 fps | 31.9 fps |

  The CPU, scene, duration and log are not stated. "Official settings" means the trustno1 release of about 11-27.
  Fast = the `:fast` switch block (PLAY.cmd:264-275). **The parts were never measured separately in the tree.**
- **Which changes plausibly produce it.** The submit-thread CPU work: refresh sets, title-write ranges, under-parts,
  lean probes, send thread, and the texture/streaming once-per-frame changes. README:92-95 says the submit thread is
  "the limit at 32:9".
  - Pieces adds draws, so it can only *cost* fps.
  - Sampler table is load time only.
  - The memory-by-address switches matter only with RT.
  - In short, the frame was **CPU-bound on the submitting thread**. That matches base findings: "The thread that
    prepares submissions: 48 ms. It is the wall" (`docs/findings.md:15-18`, 7900XTX).
- PR #1014 claims +16 % [unverified]. The fast-trace BLAS claim is ~130 → ~10 ms GPU RT time [unverified].
- **Threading:**
  - Title threads have affinity to fast cores (PR, default on).
  - `VICTORY_THIN` workers record lists (default 1, `THIN_THREADS=12` in the RT launchers).
  - Wide refresh threads: default 3/8 of logical CPUs, 2-8 (`shadow.rs:2003-2010`); 12 in the RT launchers.
  - Pipeline workers plus 8 slow workers; DirectStorage workers; send thread; relay thread.
- `--fps 155` in PLAY-RTX3090.cmd patches the title rate to 155 too. Above 30 fps the game-time step follows real
  time (3A #14).

### 4.6 Memory: VRAM and RAM

**What this fork changes:**
- **32:9 upload fix** (address-window placement only, no size change; 3A #13).
- **Larger card windows on ≥12 GiB cards** (PR `ea75d686`). "The CPU's side stays in the PC's memory"
  (`shadow.rs:575-578`), so windows on the card **duplicate** RAM in VRAM. That trade was worth 3 → 21-25 fps on a
  4070 SUPER [docs-only `shadow.rs:592-597`].
  - **Levers:** `VICTORY_CARD_WINDOWS_MB`, `VICTORY_CARD_WINDOWS_PERCENT` (50-97).
- **RT arenas counted against their own budget** (`1be5149e`; `ARENA_CARD_BYTES`, `shadow.rs:661`, `:7126`).
- **Memory-by-address on the card is capped** at ¼ of the card budget above 4 GiB (`aac5f373`).
- **`MEMORY_FAULT_PAGES=40000`** in the fast set raises the faulted-page budget about 20× (RT path only).
- **FG ready by default** keeps 14 % of the texture budget free (`play.rs:334`). That is good for headroom, but pays
  the Streamline swap-chain cost.
- **Native DXR:** uncompacted BLAS, decoded geometry in upload heaps (RAM), per-structure committed resources, no cap
  (§4.2).
- **The RT launchers** add `VICTORY_ALLOCATOR_TRIM=1` (rotate list allocators every 30 s, `host.rs:1455-1463`),
  `VICTORY_BUDGET_PACK=1` (pack budget words into 64 KiB slabs, `host.rs:2030-2039`) and `VICTORY_SLOT_EVICT=1`
  (evict texture copies above 85 % of budget, `resource.rs:2480-2487`). All three are inherited NV switches and are
  good RAM/VRAM levers. **PLAY-RTX3090.cmd (non-RT) does not set them.**

**Measured numbers.** None in this fork. Base 7900XTX finding: "Memory, 40-46 GB private: lists' allocators 9 GB,
windows 7, uploads 4" (`docs/findings.md:95-96`).

**Accounting.** The F3 panel shows private and working-set RAM plus VRAM used/budget/shared (`host/panel.rs:164-209`).
Diagnostics builds add a memory map line (`copystat.rs:551-556`).

## 5. Config knobs and env vars

**How the launchers pass switches.** `victory play --set K=V` writes the process env after clearing every other
`VICTORY_*` except `KEPT` (`play.rs:123-133`: HOME, ADAPTER, CONFIG, GAME_DIR, CACHE_DIR, DATA_DIR, STREAMLINE_DIR,
FIDELITYFX_DIR, LOG). Precedence: built-in `SETTINGS` → flags → F1 file → `--set` (`play.rs:277-375`). PLAY.cmd strips
`VICTORY_MENU_RES/DLSS/FRAMEGEN/FPS/CONSOLE`, `VICTORY_HDR`, `DISPLAY_WIDE`, `RT_NATIVE`, `UI_LETTERBOX`, `FULLSCREEN`
and `REFLEX` from the F1 file first (`PLAY.cmd:237-241`).

**Built-in `SETTINGS`** (every `victory play`; `play.rs:54-111`):
- Submission: `THIN=1`, `JOIN_PARTS=8`, `RELAY=2`, `RELAY_COPY=1`, `WIDE_BACK=1`, `CARD_REHASH_RUNS=1`,
  `JOIN_COPIES=1`, `CARD_STEPS=2`, `CARD_AWAKE=0`, `CARD_BUFFERS_MIN_KB=64`, `INDIRECT_WINDOW=1`, `INDIRECT_BATCH=2`,
  `UPLOAD_AHEAD=1`, `SHOW_AFTER=1`, `MAP_THREADS=1`.
- Passes and threads: `TEXSPK_PASS_MS=8`, `PASSES_HOT=1`, `HELPER_PRIORITY=1`, `WC_NO_BACK=1`,
  `WC_NO_BACK_MIN_KB=1024`, `SOFT_VIEWS=copies`.
- Textures: `TEXTURE_POOL=1`, `RIPE_BLOCKS=0`, `TEXTURE_NO_WAIT=1`, `TEXTURE_CATCHUP=1`, `TEXTURE_STAGE_MS=24`,
  `LEVELS_ON_DEMAND=0`, `PRELUDE_UPLOADS=1`, `SHOW_NEW_LATER=1`, `POOL_SMALL=0`, `TABLED_REREAD=1`,
  `QUEUE_HOST_TEXTURES=0`.
- Descriptor heaps: `HEAP_SYNC_FIRST=1`, `SYNC_IN_PLACE=1`, `SPANS_QUICK=1`, `SYNC_FINE=1`, `HEAP_SYNC_AT_SUBMIT=1`.
- Light and other: `AMBIENT=0.8`, `AMBIENT_AIR=1.5`, `AMBIENT_SPECULAR=1`, `EARLY_DEPTH=1`,
  `LEAVE_OUT=02384a60fda6f2d0,731a39171b568298`, `PIPELINE_BOOK=1`.
- Always derived: `VICTORY_FRAME_INTERVAL_US=round(1e6/fps)`, plus the `VICTORY_MENU_*` mirrors.

**Per-profile env sets** (all `VICTORY_` prefixes dropped):

| Profile | Exe | Flags | Switches |
|---|---|---|---|
| **PLAY.cmd** (Kemerd; defaults remembered in `%LOCALAPPDATA%\victory\launcher-last.cmd`) | `victory.exe` (or `victory-win10.exe` on Win10 with `D3D12\D3D12Core.dll`) | `--res 1440 --dlss quality --fps 1000`; optional `--series-s`, `--no-framegen-ready` or `--framegen 2..6` | Always `HDR=0/1`, `FULLSCREEN=1/0`, `PIPELINE_SAMPLER_TABLE=1`. Optional: `DISPLAY_WIDE=WxH` (21:9 or custom), `UI_LETTERBOX=0` (stretch), `REFLEX=boost/on` (omitted when off), `RT_NATIVE=1` (speed option 3). Fast block (default): `PIPELINE_WAIT_ONCE=1 PIPELINE_WAIT_BACKLOG=64 PIPELINE_SLOW_WORKERS=8 TEXTURE_LOOK_ONCE=1 TEXTURE_READ_AHEAD=1 STAGING_NO_ZERO=1 SEND_COPIED_FIND=1 FILES_BUFFERED=1 MEMORY_FRESH=1 MEMORY_ARENAS_AHEAD=1 MEMORY_QUIET=1 MEMORY_LAND_SENT=1 MEMORY_ASK_RUNS=1 MEMORY_LEAN=1 MEMORY_DIRTY=1 MEMORY_BUFFER_FAULTS=1 MEMORY_FAULT_PAGES=40000 REFRESH_PROBE_US=300 DECLARE_ACROSS_LISTS=1 REFRESH_PROBE_TEXTURES=1 REFRESH_SPLIT=1 WAIT_SPLIT=1 DSTORAGE_STATS=1 PIPELINE_PIECES=1 PIPELINE_PIECES_REFUSE_UNTRANSLATED=1 PIPELINE_PIECES_ONLY=graphics REFRESH_SET=1 TITLE_WRITE_RANGE=1 UNDER_PARTS=1 SEND_THREAD=1` (`PLAY.cmd:264-275`) |
| **PLAY-RTX3090.cmd** | `target\release\victory.exe`, else `victory.exe`. Game from `local.cmd` `GAME_EXE`, `VICTORY_GAME_EXE`, or beside | `--res 1440 --dlss quality --fg-type auto --fps 155`, plus the game path and `%*` | Shell env: `ADAPTER="RTX 3090"`, `PRELOAD_JOBS=16` (cleared, no effect). `--set`: `FULLSCREEN=1 REFLEX=boost TEARING=1 CARD_AWAKE=0 PIPELINE_SAMPLER_TABLE=1 RT_NATIVE=0 AMBIENT=1.05 AMBIENT_REFLECT=1.5 AMBIENT_REFLECT_IN=CS_TemporalResolve2_Opaque,CS_TemporalResolve1_Alpha`, plus the **entire PLAY.cmd fast block** (`PLAY-RTX3090.cmd:29-47`) |
| **PLAY-RTX3090-RT.cmd** | release | as above | Same shell env and `FULLSCREEN, REFLEX, TEARING, CARD_AWAKE, SAMPLER_TABLE`. RT: `RT_NATIVE=0 BVH_HOOK=1` (BVH_HOOK is dead) `NATIVE_BVH=1 NATIVE_BVH_BATCH=1 NATIVE_BVH_REFIT=1 NATIVE_GLASS=1 NATIVE_SHADOW=1 NATIVE_RAYS=1 HEAP_VIEW_ADDRESS=1 MASK_ELSEWHERE=1 RT_RESOLVE=1`. Memory: `ALLOCATOR_TRIM=1 BUDGET_PACK=1 SLOT_EVICT=1 MEMORY_DIRTY=1 MEMORY_LEAN=1 MEMORY_QUIET=1 MEMORY_ASK_RUNS=1 MEMORY_ARENAS_AHEAD=1 MEMORY_BUFFER_FAULTS=1 MEMORY_NEAR=1`. Also `WARMUP_RESTART=0 REFRESH_SET=1 TITLE_WRITE_RANGE=1 DECLARE_ACROSS_LISTS=1 REFRESH_PROBE_US=150 REFRESH_PROBE_TEXTURES=1 TEXTURE_LOOK_ONCE=1 WIDE_THREADS=12 THIN_THREADS=12 PORT_CONSTANTS=1 TITLE_SUBMIT_MERGE=1`. **No** SEND_THREAD, PIECES or AMBIENT override (`PLAY-RTX3090-RT.cmd:24-35`) |
| **PLAY-RTX3090-DRED.cmd** | `target\diag\victory.exe` (diagnostics) | as RT | RT set + `D3D12_DRED=light` |
| **PLAY-RTX3090-DEBUG.cmd** | diag | as RT | RT set + `D3D12_DEBUG=1 D3D12_DRED=light` |
| **PLAY-RTX3090-PROFILE.cmd** | diag | as RT | RT set **minus** `WIDE_THREADS/THIN_THREADS/PORT_CONSTANTS/TITLE_SUBMIT_MERGE`, **plus** `GPU_TIMING=1 D3D12_DRED=1` (full DRED). `GPU_TIMING` forces `late()` off (`host.rs:2872`), which changes the pipeline being measured |
| **Play-VIctory.cmd** (inherited "pareto-residency") | `victory-3d-rtx-pareto-residency.exe` or release; `run --console series-s --execute` | — | `AMBIENT_AIR=1.5 CACHE_DIR=%LOCALAPPDATA%\VIctory\cache-pareto TEXTURE_NO_WAIT=1 RELAY=2 WIDE_BACK=1 CARD_REHASH_RUNS=1 JOIN_COPIES=1 INDIRECT_WINDOW=1 RELAY_COPY=1 CARD_STEPS=2 INDIRECT_BATCH=2 MAP_THREADS=1 CARD_AWAKE=0 SHOW_AFTER=1 AMBIENT=0.8 THIN=1 JOIN_PARTS=8 UPLOAD_AHEAD=1 LEVELS_ON_DEMAND=1 CARD_BUFFERS_MIN_KB=64 LOG=warn` |
| **PLAY_FRAMEGEN.cmd** | → `scripts\play-framegen.ps1 -Mode 1..6` (inherited) | — | — |

**AGENTS.md** sets no env vars. It is a coding-rules file: "New behaviour comes behind a VICTORY_* environment
variable, off by default" (`AGENTS.md:97-106`). This fork breaks that rule for `DSTORAGE_ORDER/WAKE`,
`CARD_COALESCE_GAP`, `GPU_RO_SKIP`, `WATCH_LARGE_XMEM`, `READBACK_POOL` and `TITLE_AFFINITY`.

**Fork-specific knobs and recommendations:**

| Name | Default | Effect | Recommended for our goal |
|---|---|---|---|
| `PIPELINE_PIECES` / `_REFUSE_UNTRANSLATED` / `_ONLY` | off | build the title's pieces pipelines (missing draws) | **1 / 1 / graphics**; later try compute |
| `HEAP_VIEW` | off | pieces programs with resource-heap views | test; not in the cache key |
| `PIPELINE_SAMPLER_TABLE` | off | static samplers → table so pipelines go into the library | 1, after porting the Proton blob fix |
| `LIBRARY_STATIC_SAMPLERS` | off | old unsafe behaviour (store static-sampler PSOs) | leave off |
| `SEND_THREAD` | off | Execute/Signal on own thread (needs `late()`) | 1, after validating |
| `REFRESH_SET`, `_CHECK` | off | one shared refresh step per list | 1; use `_CHECK=1` in test runs |
| `TITLE_WRITE_RANGE`, `_CHECK` | off | narrow invalidation | 1; `_CHECK` in test runs |
| `UNDER_PARTS` | off | 4 KiB part merges | 1 |
| `REFRESH_PROBE_US`, `DECLARE_ACROSS_LISTS`, `REFRESH_PROBE_TEXTURES` | off | lean probes | 300 / 1 / 1 |
| `REFRESH_SPLIT`, `WAIT_SPLIT`, `DSTORAGE_STATS` | off | stats only | on for profiling, off for play |
| `PIPELINE_WAIT_ONCE`, `_BACKLOG`, `SLOW_WORKERS` | off / unset / 0 | stutter vs dropped draws | 1 / 64 / 4-8; watch the dropped count |
| `TEXTURE_LOOK_ONCE`, `TEXTURE_READ_AHEAD`, `STAGING_NO_ZERO`, `SEND_COPIED_FIND`, `FILES_BUFFERED` | off | streaming CPU cuts | 1 |
| `MEMORY_*` (LEAN, DIRTY, BUFFER_FAULTS, FAULT_PAGES, FRESH, ARENAS_AHEAD, QUIET, LAND_SENT, ASK_RUNS, NEAR) | off | memory-by-address for RT shaders | irrelevant without RT |
| `REFLEX` | off | on/1/boost: standalone Reflex | `on` (boost raises power) |
| `HDR`, `HDR_WHITE` | off, 203 | HDR10 swap chain | optional |
| `DISPLAY_WIDE` | unset | 2560..7680x1440 output patch | user choice |
| `UI_LETTERBOX` | 16:9 | UI band on wide output | default |
| `ASPECT` | unset | old projection rewrite | do not use with `DISPLAY_WIDE` |
| `DLSS_RR`, `RR_GBUFFER/_NORMALS/_ALBEDO/_TARGETS` | off | Ray Reconstruction | off (no RT) |
| `RT_NATIVE` | off | software title RT (5-8 fps) | off |
| `NATIVE_BVH`, `_BATCH`, `_REFIT`, `NATIVE_RAYS`, `_PROGRAMS`, `NATIVE_GLASS`, `_WATER`, `NATIVE_SHADOW`, `NATIVE_RT_BIND`, `HEAP_VIEW_ADDRESS`, `MASK_ELSEWHERE`, `FAST_TRACE_MAX_TRIS`, `BVH_NO_HIT`, `RT_TRACE` | off; 24,576 | native DXR | off |
| `TITLE_SUBMIT_MERGE` | off | title-code patch, flush list merged | off until measured |
| `DSTORAGE_ORDER`, `DSTORAGE_WAKE` | **oldest**, **one** | DirectStorage scheduling | keep, but make it opt-in in the merge |
| `CARD_COALESCE_GAP` | **256** | bridge dirty gaps | 0 until verified |
| `GPU_RO_SKIP`, `GPU_RO_CHECK` | **on**, off | clip read-only UAV ranges | keep; run `_CHECK=1` once |
| `WATCH_LARGE_XMEM` | **on** | write-watch big XMem blocks | keep |
| `READBACK_POOL` | **on** | pooled readback | keep |
| `TITLE_AFFINITY` | **fast** | fast/free/keep | test under Wine |
| `CARD_WINDOWS_MB`, `CARD_WINDOWS_PERCENT` | 5,120 / 91 on ≥20 GiB | VRAM spent on windows | **lower for VRAM goal** (try 2,560 / 85) and measure fps |
| `DYNAMIC_SLOTS` | 458,752 | descriptor slots | default |
| `AMBIENT_REFLECT`, `_IN` | off | clamp resolved reflections | 1.5 as in the launcher (fixes glowing floors and eyes) |
| `RT_RESOLVE` | off | compile RT resolve shaders | off without RT |
| `ROOT_CACHE` | on | root-signature dedupe | default |
| `LDS_BOUNDS_EXEMPT` | unset | translator LDS bound exemptions (in the cache key) | default |
| `KEY_*` | layout | stand-in pad keys | — |
| `WARMUP_RESTART` | on | 30 s first-run auto restart | 0 in dev |
| `TEARING` | on | allow-tearing presents | 1 |

## 6. Known bugs and open problems

**From README and docs:**
- "If faces invisible restart game once" (`README.md:18`). NV HEAD has `PLAY_FACES_FIX.cmd` and further fixes; this
  fork has only the shared-memory fix `509774b1`.
- "If low FPS turn down DLSS, or turn off RT".
- `DXGI_ERROR_*` device removed: lower GPU clocks, `TdrDelay=10` (`README.md:21-28`).
- Compute pipelines from pieces are "being fixed" (`README.md:53`).
- 16:10 and 2560x1080 are impossible (`README.md:34`).
- The DLSS RR G-buffer reading is "not yet confirmed".
- The HDR enabled value is a GUESS (`display.rs:59-62`).

**From commits:**
- RayQuery hang (`ed036ae7`).
- Thin-worker deadlock with native_rt (`029f5f5a`). VICTORY_THIN is still on by default, and the RT launcher no
  longer disables it.
- `STORE` mutex self-deadlock (fixed in `480a4eec`).
- Ampere DXR op-31 TDR (`5fc43cba`, workaround reverted).
- Present/send-thread race that removed the device with 0x887A002B (fixed in `4c0d0e96`).
- 32:9 upload-arena exhaustion (fixed in `77153e48`).

**From code review:**
- Native RT creates D3D12 resources and does CPU decoding under the global `STORE` lock on recording workers
  (`native_rt.rs:686-756`, `:427-460`).
- RAGE decode cache keyed by a weak fingerprint (`rage.rs:114-130`, `:217-238`).
- The RT launchers set the dead `VICTORY_BVH_HOOK`.
- `VICTORY_PRELOAD_JOBS` in the RTX3090 launchers is cleared before use.
- `VICTORY_HEAP_VIEW` is missing from the shader-cache key.
- `README.md:10` says "random_xbox_game.exe", a scrub artifact; the launchers want `game_scarlett_master.exe`.
- The `native_rt.rs:4-9` header is stale ("Nothing reads them yet: this is Stage 2").
- `traverse.rs` has 1 test for 2,430 lines.
- The `CARD_COALESCE_GAP` default lacks a check mode.
- The play.rs regressions in 3B #30.

**`shortcut:` / GUESS markers** (the repo uses `shortcut:` instead of TODO):
- `pipeline/library.rs:316-318`: static samplers compiled every run.
- `pipeline.rs:395-398`: builder gated.
- `draw.rs:2430-2432`: root views have no size.
- `native/pieces.rs` layout guesses (`:30`, `:56-60`, `:67-72`).

## 7. Build system, toolchain, tests

- **Toolchain:** Rust `1.98.1`, target `x86_64-pc-windows-msvc` only, `rustfmt` and `clippy`
  (`rust-toolchain.toml`). Edition 2024, MSRV 1.88, release `lto="thin"`, a `diag` profile with the `diagnostics`
  feature (`Cargo.toml:50-74`). `.cargo/config.toml` adds `target-cpu=x86-64-v3`.
- **Workspace lints:** this fork relaxed clippy for `type_complexity`, `needless_range_loop`,
  `undocumented_unsafe_blocks` (with the note "eleven blocks … still lack one") and others (`Cargo.toml:44-60`).
- **Dependencies:** `windows` 0.62, `windows-sys` 0.61, `blake3`, `zlib-rs`, `opus-pure`, `object`, `clap`, `tracing`.
  No network crates.
- **CI:** windows-latest. Clippy (plain and all-features) with `-D warnings`, then `cargo test --workspace --locked`,
  which includes xtask's asset-policy check (`.github/workflows/ci.yml`). A pre-commit hook runs
  `cargo xtask policy --staged`.
- **Cross-compiling from Linux:** not supported or documented. It would need `cargo-xwin` or an MSVC sysroot. The
  workspace builds parts of `victory-hle` on non-Windows (`hdr.rs:7-10` says so), but the app is Windows-only.
- **Tests:** about 1,535 `#[test]` functions here, against 1,231 in NV 8fc2254 and 1,424 in NV HEAD. Many shader tests
  need a live D3D12 device (`emit/*_tests.rs`). New-code coverage: `native/pieces.rs` 32, `pipeline/pieces.rs` 11,
  `reflex.rs` 20, `dstorage.rs` 24, `sets.rs` 9, `lean.rs` 9, `send_thread.rs` 4, `native_rt.rs` 11, `refit.rs` 7,
  `rage.rs` 4, `traverse.rs` 1, `shadow_patch_tests` 9, `glass_patch_tests` 5, `submit_merge.rs` 3, `hdr.rs` 3,
  `aspect.rs` 3. Cyphco fixed test fixtures (`2bd8e1ce`, `51637492`, `f4a6a888`, `c6c866e8`). Whether CI was green is
  unknown.

## 8. Security / trust review

**PLAY.cmd** (`:313-347`):
- On Windows build < 22000 only, after a `[Y/n]` prompt, it downloads `Microsoft.Direct3D.D3D12/1.620.2` from
  nuget.org with `%SystemRoot%\System32\curl.exe`.
- It extracts only `build/native/bin/x64/D3D12Core.dll` with `tar.exe` and copies it to `.\D3D12\` only if the
  `certutil` SHA-256 equals `70a6d47d…aeaa0`. There is no Authenticode check; the hash pin suffices.
- It writes `%LOCALAPPDATA%\victory\launcher-last.cmd`, which it later **`call`s** (`PLAY.cmd:41`). Anyone who can
  write that file gets code executed by the launcher. This is local-only and low risk.
- It edits `victory-settings.txt` with findstr.

**PLAY-RTX3090\*.cmd:** no downloads. They `call "%~dp0local.cmd"` if present (`:19`). That is user-provided, local,
and has the same trust as the repo.

**`scripts/get-nvidia-sdks.ps1`:**
- Fetches Streamline `v2.14.16` from `github.com/NVIDIA-RTX/Streamline` releases over HTTPS. It uses HTTP range
  requests to pull just the needed DLLs out of the zip. The hand-written zip parser rejects zip64 and checks lengths.
  It falls back to the whole 263 MB zip.
- **No hash pinning.** Integrity relies on TLS and GitHub, plus **runtime `WinVerifyTrust`** (`streamline.rs:913-943`)
  before `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | SYSTEM32` (`:945-955`).
- The revocation check is off (`WTD_REVOKE_NONE`).
- The `-RayReconstruction` flag adds `sl.dlss_d.dll` and `nvngx_dlssd.dll`.
- The script is embedded in the exe (`include_str!`, `play.rs:41`) and run via `powershell -ExecutionPolicy Bypass`.

**`get-amd-fsr.ps1`:** FidelityFX SDK v2.4.0 DLLs from raw.githubusercontent.com, **SHA-256 pinned per file**, and
signature-checked at load (`streamline/fsr.rs:317-341`).

**`get-d3d12.ps1`:** Agility 1.614.1 from api.nuget.org. Both the package and the DLL are SHA-256 pinned, plus
Authenticode and a `CN=Microsoft Corporation` subject check.

**`get-mfg-unlocker.ps1` and `play.rs:534-635`:**
- A third-party mod (dashdogy/MFG-Unlocker v1.7.2), **unsigned**. Zip and DLL are SHA-256 pinned at download.
- It is loaded into the process at every start from `%LOCALAPPDATA%\victory\mfg-unlocker\MFGUnlocker.dll`
  **without re-hashing at load** (`load_mfg`, `play.rs:626-636`). A user-writable path leaves a tampering window.
- It is opt-in: F1, or a `[y/N]` prompt on RTX 20/30. It writes its own logs beside the exe.
- Inherited from NV.

**Other scripts:**
- `fullscreen.ps1` adds a C# type to restyle the game window; no network.
- `faultbook.py` uses the standard library only, reads files, no network.
- `play.ps1` and `play-foxhound.ps1` set env and run the exe.

**Network and telemetry in the Rust code:**
- No HTTP client crates.
- The title's own Winsock/WinHTTP traffic is blocked except loopback, and proxies and WPAD are disabled
  (`hle/modules/net.rs:1-17`, `:729-760`).
- No phone-home was found.

**Binaries shipped:** none in the tree. The README points to Kemerd's GitHub releases (`victory.exe`,
`victory-win10.exe`), which are **unsigned** ("Windows may say the publisher is unknown"). Build from source instead.

**Title-code patching:**
- `submit_merge.rs` writes x86 code into the title image after an exact 184-byte compare (`:241-282`).
- `frame_rate.rs` and `native_1440p.rs` patch sites compared by BLAKE3 hash.
- All refuse other builds. This is expected for the project.

**Asset policy:** container digests of title shaders are embedded (`glass_patch.rs` `CONTAINER`, `shadow_patch.rs`),
along with "RAGE" naming and byte windows of title code (`submit_merge.rs:65-95`, raw bytes of the title's `.text`).
The latter arguably conflicts with AGENTS.md "No captured bytes … in the tree" (`AGENTS.md:119-124`); the base's
other patches store only hashes. **Flag for the merger.**

**History rewrite:** this is cosmetic (title-name scrub), not concealment. All authors are preserved.

## 9. Merge candidates

Conflicts are against NV HEAD, which since 8fc2254 has rewritten `host.rs` (±2,326), `descriptor/host.rs` (±2,507),
`shadow.rs` (±3,436), `draw.rs` (±2,019), `pipeline/make.rs` (±1,006), `streamline.rs` (±1,641) and `emit/lower.rs`
(±2,382), and added `gpudetile.rs`, `lds.rs` and `upq.rs`. Expect manual ports, not cherry-picks.

**TAKE:**
- **Pipelines from pieces.**
  - Files: `crates/victory-gpu/src/pipeline/pieces.rs`, `crates/victory-shader/src/native/pieces.rs`, the
    `device.rs:380-410` hook, and the pieces glue in `pipeline.rs`, `pipeline/host.rs` and `pipeline/known.rs`.
  - Commits: `807966e7`, `57303f01`, `1a8500b7`, `ed6c08f4`, `23a7cc9b`, `84f0ab41`, `2f8e8b9b`, `c5a40cbd`,
    `6d9c88a6`, `0549d44c`, plus eleboucher `9612135a`, `da1c64a7`, `30f20892`, `e0a55533`, `053f3837`, `35dee2a3`,
    `341c9ff8`, `291f4593`.
  - Reason: the biggest missing-draw fix for goal 5.
  - Add `VICTORY_HEAP_VIEW` to the cache key.
  - Conflicts with NV HEAD `lower.rs` and `pipeline/make.rs`.
- **eleboucher translator ops.** `dd2ef36d`, `9550f5a2`, `888e8e8a`, `67338cdc`, `42b4483a`, `9d67e9aa`, `10f05b10`,
  plus Cyphco `2cc4ffc1` and `c6c866e8`. Reason: shader correctness. Small and contained.
- **32:9 upload placement fix.** `77153e48` (`upload.rs:55-91`, `memory.rs`, `list.rs`). Small, generic.
- **Wide output and UI letterbox.** `2181fb2c`, `2f8e8b9b`, `f8b1433d`, `bd48a7e1` (`native_1440p.rs` wide,
  `compose.rs`, `draw.rs` composite, `play.rs` `--res wide|ultrawide`). Medium size.
- **Standalone Reflex.** `64631416`, `eca711dd`, `14f973b3` (`streamline/reflex.rs`, `streamline.rs`, `gameinput.rs`
  hook). NVIDIA-only. Needs NVAPI under Proton.
- **Submit-thread CPU package, behind switches with checks.**
  - `host/sets.rs`, `host/lean.rs`, `host/send_thread.rs`, and the `UNDER_PARTS`/`TITLE_WRITE_RANGE` hunks in
    `shadow.rs`/`host.rs`/`watch.rs`.
  - Commits: `d47ba060`, `d06b7abb`, `8b402309`, `05c8fa95`, `03ef5ac8`, `4c0d0e96` (present wait).
  - Reason: the only plausible source of the claimed fps doubling; CPU-bound frames.
  - Heaviest conflicts. Validate with the `_CHECK` modes.
- **Sampler table.** `29a6a5f7` plus the `pipeline/host.rs:359-392`, `library.rs:292-338`, `draw.rs:2388-2418` and
  `descriptor/host.rs` tail hunks. **Together with NV `d937776`.**
- **Streaming one-offs.** Hinton `35cafebc` (TEXTURE_LOOK_ONCE), `7a166c4b` (STAGING_NO_ZERO), `84d94c5b`
  (SEND_COPIED_FIND), `19f0de63` (TEXTURE_READ_AHEAD), `10536392` (FILES_BUFFERED), `27a2cc86` (PIPELINE_WAIT_ONCE),
  `1f64b0b0` (SLOW_WORKERS), Kemerd `109f2c8b` (WAIT_BACKLOG). All off by default. Check whether NV HEAD
  `gpudetile.rs` supersedes STAGING_NO_ZERO.

**MAYBE:**
- **HDR10.** `ea1285c2` (`hdr.rs`, `display.rs`, `compose.rs`). The enum value is a guess; Linux HDR depends on the
  compositor.
- **Open trustno1 PRs.** Check each against NV HEAD first; many may since be merged in another form.
  - Default-on and concurrency-heavy: `50dd72bf` (#1094, #1242), `72b7f1cc`, `5125e8dc` (BCPack rewrite), `1fa9f448`
    (#1014, keep `_CHECK`), `233d3ed3`, `8ca5bed1`, `6d124f7e`, `ea75d686` (VRAM ↑; make the tiers tunable for the
    VRAM goal).
  - Small fixes: `943945c4`, `82dc473d`, `abdd7bef`, `668a5919`, `eb6595c1`, `50b1bbfe`, `b94e624f`, `f283b8d0`,
    `34fa6837`, `69d0b600`, `06260d43`.
- **ReVIctory DirectStorage order and wake.** Part of `94484f9c`. Make it opt-in.
- **draw.rs HeapRanges micro-opts.** Low risk.
- **Title submit merge** `submit_merge.rs`. Off; measure first; asset-policy concern (raw title bytes).
- **#818 ambient reflect clamp** `8dcaf739`, plus launcher `AMBIENT_REFLECT=1.5`. Visual fix for glowing floors and eyes.
- **Revert T#845** `e739b919`. Decide against NV HEAD's current crosslane handling.
- **Loading and pipeline-progress lines** (`a309f8e2`, `a11702a6`, `loading.rs`). Cheap instrumentation.

**SKIP:**
- **Native DXR.** `5cfe77f6` … `6817005f`, `native_rt*`, `rt_bind.rs`, `traverse.rs`, `glass_*`, `shadow_*`,
  `heap_address.rs`, `mask_elsewhere.rs`. Reasons in §4.2; not compatible with the 30-fps floor as written.
- **`VICTORY_RT_NATIVE` software RT** (`bvh_builder.rs` interposer). 5-8 fps. Keep only if native DXR is revisited.
- **DLSS RR** (`a814820b`, `1de3cfb4`). Useless without RT.
- **`CARD_COALESCE_GAP` default-on** (`4a5016e6` shadow hunk). Correctness risk; at most opt-in.
- **The play.rs regressions** (FG-ready default, removed FSR guard, `offer_dlss` #514, warm-up 30 s).
- **Keyboard keybind change** as it stands, because it regresses AZERTY. Re-port on top of NV's position mapping.
- **`.cargo/config.toml` `target-cpu=x86-64-v3`.**
- **The RTX3090 launchers as files.** They are Windows-batch, hardware-specific and carry the dead `BVH_HOOK` and the
  cleared `PRELOAD_JOBS`. Keep only their switch lists as data.
- **`aspect.rs` `VICTORY_ASPECT`.** Superseded by `DISPLAY_WIDE`.

**Known cross-fork conflicts:**
- VIctory-RDNA4-linux branched from NV `0a43566532` (11-25). That commit is on the **pre-foxhound** line
  (second parent of NV `4db42779`), whereas this fork is on the **foxhound** line. It is the pre-foxhound commit
  closest to RTX HEAD and still differs by 79,781 lines. RDNA4-linux therefore lacks every 3A item and the whole
  foxhound tree; expect structural, not textual, conflicts in `host.rs`, `shadow.rs` and `descriptor/host.rs`.
- The megafork branched at NV `6a31e431e7` (11-26). Its relation to Kemerd is unknown and should be checked by tree
  diff.

## 10. Open questions

1. **Where are the 11.8 → 21.9 fps runs?** Which CPU, scene and duration; was FG "ready" (Streamline swap chain) in
   both columns? How much does each fast switch contribute? Nothing in the tree answers this.
2. **What is "ReVIctory"** (the source of `94484f9c`)? Is Dekubi X / Linox-IDK/LNX-victory the canonical native-RT
   upstream, and are there newer versions with measured fps?
3. **Why was `VICTORY_NATIVE_BVH_BATCH=0` reverted** in `6817005f`? Did the RAGE decode fix the Ampere op-31 TDRs, or
   was the revert accidental?
4. **Are the RAGE `vf=16` / `if=53` layouts right?** Only CPU-side decode and logging exist; there is no visual
   verification in the tree.
5. **Does Wine's `WinVerifyTrust` accept NVIDIA's and AMD's Authenticode signatures** (`streamline.rs:913-943`)? If
   not, DLSS and FSR never load under Proton without a patch.
6. **Does `TitleAffinity::Fast` behave under Wine?** Is processor efficiency-class info available there? Possible
   bad pinning.
7. **Is `HDR_ENABLED=0` the right GDK result value**, and does the title read the 3-float info struct as assumed?
8. **Has `VICTORY_TITLE_SUBMIT_MERGE` ever run in the game?** How does merging the flush list interact with the
   layer's per-submission refresh and landing?
9. **Does `CARD_COALESCE_GAP` ever re-send bytes that a card-side copy (CARD_STEPS/relay) changed?** Needs a reasoned
   proof or a check mode.
10. **Which of the ~45 cherry-picked open PRs has NV HEAD since merged in another form?** Matching was by subject; NV
    may have reworked some (e.g. the bitmap DynamicSlots vs NV's own descriptor rework).
11. **Does NVIDIA's Linux driver have a timeout equivalent to Windows TDR** for long DXR builds under vkd3d-proton?
12. **Does vkd3d-proton honour DXR builds from UPLOAD-heap vertex data efficiently**, and does it support everything
    the splices need (RayQuery in compute, SM 6.6 dynamic resources)?

## 11. Instrumentation and profiling inventory

| Tool | Where | What it measures | How enabled | Overhead | Under Wine/Proton |
|---|---|---|---|---|---|
| Frame meter (FPS line) | `crates/victory-gpu/src/host.rs:10334-10345` (`Meter`), `:10391`, `:10750-10790` | Every few seconds: fps, ms/frame; CPU "preparing" split (copies ms and MB, textures ms and MB); GPU ms; copy-back; draws/frame; **draws dropped without a host pipeline (and how many are being made)**; indirect left out; heap-buffer passes; raw-view clamps; depth twins | always (release builds) | small | yes (log only) |
| Frame-time spread | `host.rs:10316-10330` (`frame_times_line`) | median, p95, p99, longest present interval, count over 50 and 100 ms | always | small | yes |
| Window caption and top-left FPS | `host.rs:10305` (`METER_FPS_TENTHS`), `:10817-10818` | fps, FG-shown fps | always | negligible | yes |
| F3 stats panel | `crates/victory-gpu/src/host/panel.rs:1-42`, `:164-209` | FPS, frame and longest; FG; draws and dropped; submit busy; waits for GPU; GPU busy/idle; copy back; MB up/textures/back; **RAM private and working set (`K32GetProcessMemoryInfo`)**; **VRAM used/budget/shared (`QueryVideoMemoryInfo`)**; its own cost in µs | `VICTORY_PANEL=1` or F3, any build | "THIS PANEL n US A FRAME" self-reported | likely yes (Wine implements psapi; vkd3d-proton gives budget via VK_EXT_memory_budget) [unverified] |
| Loading lines | `crates/victory-gpu/src/loading.rs` (`a309f8e2`), `host/menu.rs:288` | DirectStorage rate and queue, textures due, uploads in flight, pipelines being made | always | small | yes |
| Submit-stage splits | `shadow.rs:3039-3046`/`:3119` (`REFRESH_SPLIT`), `host.rs:3228-3236`/`:4254` (`WAIT_SPLIT`), `host/lean.rs:299-313`, `host.rs:4318` (`UNDER_PARTS` line), `host.rs:10738` (`SEND_COPIED_FIND`), merge counters `shadow.rs:2833-2840` | Refresh no-op check time; MB of new vs rewritten pages; % that truly changed (3 probes); landing waits split by card-done vs in-flight; probe/declaration savings | `VICTORY_REFRESH_SPLIT=1`, `VICTORY_WAIT_SPLIT=1` (the fast set turns them on) | REFRESH_SPLIT reads title memory 3× for samples: moderate | yes |
| DirectStorage summary | `hle/modules/dstorage.rs:905-916` (`stats()`) | MB read, longest submit→status wait | `VICTORY_DSTORAGE_STATS=1` | small ("compiled only") | yes |
| Pipeline waits | `pipeline/make.rs:426-451` | waits that outlast the budget, first uses, skipped | `VICTORY_PIPELINE_WAIT_ONCE=1` or `=count` | small | yes |
| Pipeline library stats | `pipeline/library.rs` (`BLOB`, `CALLS`, `LABEL`) | library bytes loaded/rejected, per-pipeline labels | always (info logs) | none | **library fails to open under Proton without `d937776`** |
| Native-RT summary | `native_rt.rs:1333-1380` (`summary`) | BLAS/TLAS built, skips by reason, refits, fast-trace capped, **decoded MB, live MB** | with native RT | small | — |
| Builder report | `hle/modules/bvh_builder.rs:322-358` | builder calls/s, structures built/unpacked/copied per second, ms/s on title threads | `VICTORY_RT_NATIVE` path; `VICTORY_RT_TRACE=1` dumps descriptions | small | yes |
| Pool stats | `pool.rs:422-430` | texture block contents every 5 s | `VICTORY_POOL_STATS=1` | small | yes |
| Readback timings | `texback.rs:971-990` | pooled vs unpooled readback median/p95 µs | with READBACK_POOL logic | small | yes |
| GPU per-list timing | `host.rs:2128-2135` (`timing()`), `:2872` | each list run and timed on its own (timestamp queries), slow ones logged with their commands | `VICTORY_GPU_TIMING=1`, **diagnostics build only** | **high; also disables `late()` and therefore SEND_THREAD**, so it measures a different pipeline (PROFILE launcher) | timestamps work in vkd3d-proton [unverified] |
| DRED | `host.rs:1943-1975` (`dred_on/light/faults`), `note_bvh` `:7729`, DRED batch printout (`13f38fd3`) | breadcrumbs (op per list), faulting VA, pipelines bound; `light` without texts; `faults` only the address | `VICTORY_D3D12_DRED=1|light|faults`, **diagnostics only** | full: high; light: moderate; faults: about none | vkd3d-proton has its own breadcrumbs (`VKD3D_CONFIG=breadcrumbs`); D3D12 DRED interfaces are partial [unverified] |
| D3D12 debug layer | `host.rs:883`, `victory-shader/src/emit/host.rs:139` | validation messages (deduplicated by `13f38fd3`) | `VICTORY_D3D12_DEBUG=1`, diagnostics | very high | **no** (no `d3d12SDKLayers` under vkd3d-proton; use `VKD3D_CONFIG`/Vulkan validation) |
| Timeline (Chrome trace) | `crates/victory-gpu/src/timeline.rs:1-21`, `timeline/record.rs:480-487`, `hooks.rs`, `report.rs` | per-thread spans of ours, title calls, waits and wakers (wrapping imports and `WaitOnAddress`), slow kernel calls, card begin/end timestamps; JSON plus text chain per present | `VICTORY_TIMELINE=<file>` (`_AT`, `_FRAMES`), diagnostics only | one atomic add per event; wrappers only while on | mostly yes (PE import wrapping); card timestamps via vkd3d [unverified] |
| Sampling profiler | `crates/victory-loader/src/profile.rs:1-30` (+ `stacks.rs`) | stacks of the 28 busiest threads every N ms between two times, written as `module+rva` | `VICTORY_PROFILE=<from>,<to>,<ms>,<file>`, diagnostics only | suspends threads to sample | Suspend/GetThreadContext work in Wine; host-side frames show Wine DLLs |
| Stack dumps | `crates/victory-loader/src/stacks.rs` | stacks at scheduled times | `VICTORY_STACKS`, diagnostics | — | as above |
| Memory map | `crates/victory-gpu/src/copystat.rs:540-600` (`log_memory_map`, `system_memory`) | address-space walk by kind, in-memory bytes, available physical memory and pagefile | diagnostics only; on by default there (`VICTORY_MEMORY_MAP=0` off) | page queries: moderate | VirtualQuery and QueryWorkingSetEx are emulated [unverified] |
| List-memory example | `crates/victory-gpu/examples/list_memory.rs` | allocator and list memory growth | run as example | — | — |
| Fault book | `crates/victory-gpu/src/faultbook.rs` + `scripts/faultbook.py` | write-fault records per frame and hot blocks | `VICTORY_FAULT_BOOK=<file>`, diagnostics | moderate | yes |
| Frame capture / replay | `capture.rs:15-120`, `crates/victory-gpu/src/replay/` | captured frames for offline replay | `VICTORY_CAPTURE*`, diagnostics | high | — |
| `tracing` crate | workspace `Cargo.toml:30-31`; every crate | all of the above lines; per-run log `%LOCALAPPDATA%\victory\logs\victory-nvidia-play-*.log` whose first line lists **every switch** (`play.rs:892-901`) | always; `VICTORY_LOG`/`RUST_LOG` filters | — | yes |
| Crash files | `5fbd9600`, `victory-loader/src/crash.rs` | crash report in the log plus `crash-<run>.dmp` minidump next to the exe | always | none | minidumps under Wine are limited [unverified] |

There is no tracy, puffin or other external profiler crate.

**How the 11.8 → 21.9 fps figures were measured:** not recorded anywhere. "median" and "best" suggest the meter or
frame-time line over one session, but this is unverified.

**Gaps to close, so frame time and RAM/VRAM can be attributed per subsystem:**
1. **Release-build GPU pass timing.** Today GPU timing is diagnostics-only and serialises lists. We need low-overhead
   timestamp pairs per title submission and per host pass (DLSS, FG, compose, BVH builds) that keep `late()` and
   SEND_THREAD on.
2. **Per-thread CPU budget lines in release builds.** Submit thread, send thread, thin workers, wide-refresh pool,
   pipeline workers, DirectStorage workers and title threads, as CPU ms per frame (`GetThreadTimes` per named
   thread). This makes CPU-bound vs GPU-bound explicit. The panel's "SUBMIT BUSY" is only one number.
3. **VRAM by category.** Windows/title-buffer copies, textures (pool), render targets and depth twins, arenas,
   upload rings, readback pool, descriptor heaps, pipeline objects, BLAS/TLAS, decoded RT geometry, Streamline/FG
   reserves. Each allocation site needs a counter and a periodic line. Only fragments exist today (`ARENA_CARD_BYTES`,
   `WINDOW_CARD_BYTES`, native-RT `BYTES`).
4. **RAM by category in release builds.** Host copies of title memory, staging, list allocators (9 GB in the 7900XTX
   run), upload heaps, shader and translation caches, pipeline library mapping. Today only private/working-set totals
   and the diagnostics-only memory map exist.
5. **Draw-correctness counters with reasons, in one line.** Dropped draws already show "no host pipeline", sampler
   table refusal, root UAV refusal and pieces refusal reasons, but in separate places. We need a per-reason tally per
   frame, plus a list of untranslated shader hashes, for the "no missing draws" goal.
6. **A Linux-friendly path.** A plain-text periodic stats file, or a socket, readable outside Wine. Map the D3D12
   debug layer and DRED onto `VKD3D_CONFIG=breadcrumbs`/validation; document `MANGOHUD`/`DXVK_HUD`-style overlays as
   cross-checks.
7. **Benchmark harness.** A fixed scripted route (the inherited `VICTORY_KEYS` scripted keys could drive it) plus a
   summary dump of median/p95/p99 fps and peak RAM/VRAM. A/B switch runs then become reproducible; the README numbers
   are not.
