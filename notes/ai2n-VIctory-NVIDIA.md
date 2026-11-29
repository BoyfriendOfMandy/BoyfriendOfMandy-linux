# ai2n-VIctory-NVIDIA — deep-dive notes

Repo: `/home/user/repos/ai2n-VIctory-NVIDIA` (clone of github.com/ai2n-dev/VIctory-NVIDIA). Read only; nothing was built
or run. Primary subject: `origin/dev/nvidia-blackwell` (tip `e83e2da8`, 2026-11-28 20:57 +0500), called **bw** below.
Line numbers are from that tip unless a ref is named (`main:` = `origin/main` `4f62c2a5`, `nv:` = trustno1
VIctory-NVIDIA HEAD `d4b5d517`, `rdna4:` = RDNA4-linux HEAD `f7d19879`, `up:` = Marvisak upstream `63bcca43`).
Evidence labels: `[code-verified path:line]`, `[docs-only]`, `[unverified]`. Trees were exported with `git archive`
into the scratchpad for grepping. The clone was not modified.

---

## 0. TL;DR

- **What it is.** A Windows-only, AI-agent-driven aggregation fork. It is **not** a Linux fork and **not** an
  NVIDIA-feature fork:
  - `main` is a verbatim copy of **Belobug/VIctory-Belobug-AMD**'s history up to 2026-11-25. That is the RX 9070 XT
    Windows fork, 5-8 fps. `beloooo` is Belobug (§1).
  - `dev/nvidia-blackwell` is `main` plus 232 commits made on 11-25..11-28. ChatGPT, Codex, Antigravity and Claude
    agents adapted them from about 15 other forks, plus their own micro-optimisations. They were tested on WARP in
    Windows CI and on an RTX 5070 Ti **Laptop** (`xtask/src/gpu_gate.rs:1767`).
  - The other two branches add no code (§1).
- **No gameplay measurement on NVIDIA exists in this fork.** `docs/cto-checkpoint.md:10`: "No validated gameplay FPS for
  this branch yet". 48 of the 226 bw commit bodies say "CI pending", "no workstation GPU execution" or similar. Two full
  Windows freezes happened during local GPU tests, cause unknown (`docs/agent.md:43`). `[docs-only]`
- **Nothing for Linux/Proton.** It adds no Wine, Proton or vkd3d-proton code. The only Wine paths are upstream's
  (`crates/victory-hle/src/modules/xmem.rs:39-48, 446, 1003`).
- **Nothing NVIDIA-specific either.** No DLSS, no Reflex, no frame generation, no NVAPI (0 files match). "Blackwell" in
  the branch name means only:
  - the constant-table fix (`c24c55ea` = upstream `e04c078`/#2143, already phase 1 of the plan);
  - a 4-byte mesh payload that Blackwell drivers need, but only for the fork's own amplification-shader launcher
    (`crates/victory-shader/src/emit/shader.rs:15-22`);
  - a 1,000,000-view heap cap measured on the 5070 Ti (`82c029b9`, which NV already handles).
- **Key finding about the compat package** (`COMPAT-PACKAGE-REVIEW.md`). Its frame-timer vocabulary does not exist in
  any branch here. These phrases are all **trustno1/foxhound** frame-line strings: "asking the write watch",
  "refreshes … known to copy nothing", "waiting for flights", "waited … for the card with nothing to land",
  `VICTORY_SUBMIT_DEPTH`, `VICTORY_LIGHT_REFRESH`, `VICTORY_RELAY_COPY` (`nv:crates/victory-gpu/src/host.rs:4350-4356,
  8750-8757, 10310`, also at `8fc22547`). There is no soft-dirty helper, no `PAGEMAP_SCAN`, no `clear_refs` and no
  `/proc/self` code in any branch or in history.
  - **So the package measured a foxhound build.** Most likely `8fc22547`, which `dev/trustno1-foxhound` was made to
    import. That is an **ancestor of our base `d4b5d51`**, so its cost ordering applies to our base more directly than
    the review assumed.
- **Worth taking (few, all small to medium, none measured):**
  1. God489 `366615a7`. A mask operation's SCC read as a number is the console wave's. Example: `WaveActiveAnyTrue`
     selecting a value, where "on NVIDIA one half read 5 and the other 7". Absent from NV and RDNA4.
  2. Tex `0540ff1b` + eIBart0 `21340e72`. Mesh and pixel shaders are translated as a pair, so unread mesh outputs are
     dropped under D3D12's 32 KiB limit. NV refuses those pipelines (`nv:crates/victory-shader/src/emit/lower.rs:5858`).
     Absent from NV, RDNA4 and upstream.
  3. `s_wqm_b32/b64` as a value op, plus `v_cvt_pknorm_{i16,u16}_f16` (`2ccde7f6`). Both absent from NV.
  4. Profiling pieces for phase 0:
     - `VICTORY_FRAMETIME` per-present CSV (`frametrace.rs`);
     - a release memory ledger that counts resources until their destruction via `SetPrivateDataInterface`
       (`memstat.rs:44-110`);
     - non-serialising per-list GPU timestamps (`cardmeter.rs`).
- **Reference only:**
  - `VICTORY_CARD_PREFETCH_READBACK` (`card.rs:964-1076`): the compare flags and the declared card pages come back
    under a **single fence**, up to 1 MiB per submission. It is the closest existing code to the package's
    "coalesced readback".
  - Opt-in GPU BCPack decoders (`bcpack.rs`, `VICTORY_BCPACK_GPU`).
- **Skip the rest:**
  - Belobug's AMD architecture: no THIN, relay or flights.
  - The ambient stand-in. NV's `ambient.rs:12` already credits and supersedes beloooo's.
  - Dozens of micro-optimisations on code paths NV does not share.
  - Dead DXR scaffolding.
  - The agents' Windows-only test harness.
  - Porting cost onto NV is high for everything outside `victory-shader`.

---

## 1. Identity and lineage

**Refs** (`git rev-list --count`; merge-bases computed locally):

| Ref | Tip | Date | Commits | What it is |
|---|---|---|---|---|
| `origin/main` (default) | `4f62c2a5` | 2026-11-25 15:56 -0500 | 751 (550 since `8e79c80e`, 199 merges) | Belobug's "VIctory fork for AMD Radeon" |
| `origin/dev/nvidia-blackwell` | `e83e2da8` | 2026-11-28 20:57 +0500 | 983 = main + 232 (6 merges) | ai2n's integration branch |
| `origin/cto/shader-hash-perf` | `aae3979b` | 2026-11-26 12:12 | 884 | **ancestor** of bw (99 behind, 0 ahead), so nothing unique |
| `origin/dev/trustno1-foxhound` | `928cbacd` | 2026-11-28 08:24 | 973 | bw at `4d230c7a` + 1 workflow commit (below) |
| `refs/pull/1/head` (remote only) | `9bfd4801` | 11-26 | — | a docs commit, already in bw |

All four branches share history with the other lines only up to Marvisak upstream `8e79c80e` (2026-11-24 09:55 +0100,
"CI: clippy and tests on pull requests and main"). That is the merge-base with `up/main`, `nv/main` and `rdna4/main`.
No commit of `8e79c80e..main` is reachable from nv or rdna4. By patch-id, 20 of main's 351 non-merge commits match
upstream, 26 match nv and 13 match rdna4 (cherry-picked upstream PRs).

**`main` is Belobug/VIctory-Belobug-AMD's history.** `[code-verified]`
- `beloooo <email redacted>` wrote 148 of main's commits.
- NV's own `ambient.rs:12` credits "beloooo's find (VIctory-Belobug-AMD, 06031237, 4f45ab88, cd9f78ce)". Those exact
  hashes are on ai2n `main`, authored by beloooo.
- bw commits cite "Adapt Belobug ff920f22…" (`b0675229`, also on main by beloooo) and "Belobug PR #18 (a0a4591a)".
- `docs/upstream-integration-2026-11-26.md:19` says "The pinned main still describes Belobug's 5–8 FPS world".
- The README (`main:README.md:1-30`) gives: Windows 11, RX 9070 XT, 9800X3D, 5-8 fps, "Nothing here has been run on an
  NVIDIA or Intel card".
- Belobug's later work (`81ebb7bd`, `4eb6cfdf`, on avatarmanz's base) is only in rdna4, not here. The GitHub fork
  parent could not be queried (API refused); the content evidence above is conclusive.

**Who wrote main** (`git log 8e79c80e..main`):
- 189 "Claude <noreply@anthropic.com>", committed by Belobug's Claude Code sessions (`Claude-Session:` trailers);
- 148 beloooo;
- about 50 community authors with 1-43 commits each (upstream PRs merged into Belobug's integration);
- README credits: "developed with Claude Code and Gemini (Antigravity)" (`main:README.md`, Credits).

**Who wrote bw** (`main..bw`):
- 188 ai2n-dev (110 + 78 under two emails);
- 7 romainhedouin, 7 beloooo (re-applied from main), 4 dutch2005, 4 God489;
- 3 each Marvis and Flamingo, 2 each eIBart0, alexdeliu and adritoyalser, and singles.

Several "community" authors (`Flamingo`, `fxceless`, `DexNom`, `Marvis` at `@noreply.invalid`, timezone +0500) are
ai2n's agents committing **adapted** code under the original author's name. The author field there is attribution, not
authorship. `[code-verified: commit headers vs bodies, e.g. 85fc8e90, 6cb087c3, fa1320d9]`

**How ai2n works** (`docs/agent.md`, Russian, and `docs/cto-checkpoint.md`) `[docs-only]`:
- Agents split by area:
  - ChatGPT: architecture, GPU, VRAM, CARD_COMPARE, readback;
  - Antigravity: local builds and hardware checks;
  - Codex and Claude: threading and memory audit.
- They develop on the owner's Windows machine (`D:\WORK\…`).
- They "publish each finished logical patch immediately, without waiting for all tests and benchmarks".
- Hourly automation monitors other public forks: trustno1, avatarmanz, fxceless, realblastex/flamingo, cool_fox,
  Belobug, Kelvaroq and others.

**Sources ported into bw** (from commit bodies): avatarmanz renderer ports 5 and 6; codec_d/DoubleGhosty cool_fox
(TablePlan, residency hysteresis, source fingerprint); TaynanGT/Vice-Tay (lazy prelude, prelude pool, mimalloc, placed
SRV shapes, 64 KiB card threshold); fxceless/victory-fork (DIRTY_4K, parallel refresh, middle mips, legacy-FMA FTZ, BC7
rotation via upstream #3111); trustno1 (descriptor reserve `a9632bc8`, wait-once `77e13a97`, loader fix `202d2853`,
async cancel `4902d456`); realblastex/flamingo (texback, POPS ROV, guard-page VEH); DexNom/VIctory (quad_pick, mask
copies); Kelvaroq (mesh launcher); vitutu1/victory-perf (scoped budget barrier, rehash gap); ka1qux/BRVIctory-ka1qux
(exact-byte landing); POMXARK/bcpack-gpu-sdk (GPU BCPack); Ryanabcraft/scarlett-victory-bench (DXGI upload budget);
upstream Marvisak #2449, #2462, #2493, `a1a2077`, `286a00e`, `a74a651`, #2143. Licences are cited per commit
(GPL-3.0; MIT/Apache for BCPack).

**`dev/trustno1-foxhound`** = bw at `4d230c7a` + `928cbacd`, which adds `.github/workflows/import-trustno1.yml` (23
lines). On a push it fetches trustno1-coder/VIctory-NVIDIA, checks that `8fc22547…` exists, pushes it to
`refs/heads/upstream/trustno1-pure` and verifies the ref. `[code-verified]`
- It is **not** a port onto foxhound. It is a one-time mirror of pinned trustno1 code into ai2n's repo.
- `8fc22547` (2026-11-27) is an ancestor of `nv/main`.
- That ref is **not on the remote now** (`git ls-remote` lists only the 4 heads and `pull/1`). Either the workflow
  failed or the branch was deleted.

**Timeline:**
- 11-24 00:48-02:59 UTC: Claude merges 129 numbered upstream PRs (#25..#342) into Belobug's "integration". It reverts 13
  and reapplies 3 within ten minutes, then reverts 26 more as "not serving the 3D picture or stability" (`a62995fe`).
- 11-24/25: Belobug's AMD fixes.
- 11-25 19:46 → 11-28: ai2n's bw.
  - 11-26: RC0 plan and the gpu-gate after the two freezes.
  - 11-27/28: fixes ported from trustno1 and Vice-Tay.

**Why it was forked** `[docs-only]`: "Stable native 30+ FPS across representative gameplay, not generated frames"
(`docs/cto-checkpoint.md:8-10`) on NVIDIA Blackwell, Windows. `docs/rc0-validation.md` describes a "first integrated
hardware validation" that the docs do not report as done.

---

## 2. Architecture as this repo has it

It is upstream Marvisak's architecture as of 11-24, plus Belobug's AMD additions. It is a **different renderer line**
from NV's foxhound:
- it has no THIN deferred recording, no flights/relay/landing thread and no card steps;
- `host.rs` is 6,447 lines against NV's 13,040; `lower.rs` 12,344 + `lower/alu.rs` 4,100 against NV's 15,151.

Sizes in bw (lines of `.rs`): victory-shader 52,466; victory-gpu 47,983; victory-hle 19,420; victory-formats 4,808;
victory-loader 3,546; xtask 2,177; apps/victory 2,078; victory-pe 758; victory-core 424; victory-pipeline 413;
victory-game 167.

| Crate | Purpose | Key files (bw) |
|---|---|---|
| apps/victory | CLI: `inspect`, `census`, `shader-info`, `translate`, `run`, `config`, and new `cache-shaders` (`apps/victory/src/cache_shaders.rs`, `2542e4ef`) | `run.rs:7-363` (Windows), `run.rs:364-366` bails "running titles requires Windows" `[code-verified]`; `build.rs` links `/STACK:4194304` |
| victory-loader | `prepare()` patches the title PE into a DLL; Windows loader maps it; imports bound to HLE | `lib.rs:1-22`, `prepare.rs` (overflow-checked RVAs, `4d230c7a`), `windows.rs`, `threads.rs`, `tls.rs`, `crash.rs` |
| victory-hle | Xbox runtime services | `modules/xmem.rs` (reservations, `MEM_WRITE_WATCH` `:145-150`, physical-page sections `:446`, `map_whole` `:709`, memory log `:1186-1260`); `dstorage.rs`; `gameinput.rs` + `dualsense.rs`; `xasync.rs`; `xgamesave.rs`; `d3d12x.rs` |
| victory-gpu | D3D12.X command streams on host D3D12 | `host.rs` (device, submission `:2530-2700`, meter `:5370-5513`, present `:5517`); `draw.rs`; `descriptor/host.rs` (heaps, capped layout `:672-760`); `shadow.rs` (host copies of title buffers, sparse tiles, copy-back); `watch.rs` (write watch and guards); `card.rs` (VRAM "card buffers" with GPU hash compare); `texture.rs`/`texback.rs`; `indirect.rs` (clamps, hoisting); `launch.rs` (mesh launcher); `ambient.rs`; `bcpack.rs`; plus new tooling `cardmeter.rs`, `framelog.rs`, `frametrace.rs`, `drvwatch.rs`, `preflight.rs`, `memstat.rs`, `residency.rs`, `workpool.rs` |
| victory-shader | RDNA2 GCN → DXIL recompiler | `emit/lower.rs` + `emit/lower/alu.rs` (ALU split out by feanorsun `14acd5e9`); `emit/mod.rs` (wave policy `:544-590`, `translate_linked` `:472`); `emit/shader.rs` (DXIL module, payload, ray-query builders); `emit/validator.rs` (dxil.dll); `structure.rs`; `ir.rs`; `build.rs` (BLAKE3 source fingerprint) |
| victory-formats | textures, BCPack, XMA | `bcpack.rs` (+ `GpuTables` for the GPU decoder), `bcpack-tables.bin` (sha256 `1f1d4760…`, identical to nv and up) |
| victory-pipeline | shader cache store | `cache.rs` (coalesced concurrent misses, `f24e7176`) |
| xtask | `policy` (asset policy), `install-hooks`, **`gpu-gate`** (new, 1,891 lines) | `xtask/src/gpu_gate.rs` |

**End-to-end path** (`[code-verified]`, upstream design):
1. `run::run` (`apps/victory/src/run.rs:8-60`) reads the exe, `victory_loader::prepare`, then `victory_game::identify`
   by BLAKE3, then `victory_loader::load`.
2. Imports bind to `victory-hle` modules, and the entry runs on a title thread.
3. The title records D3D12.X commands through method calls. `victory-gpu` turns each into host D3D12 (lists in
   `list.rs`, draws in `draw.rs`, descriptors in `descriptor/host.rs`).
4. Title GPU memory is CPU memory. The host keeps system-memory shadows (`shadow.rs`), refreshed from pages
   `GetWriteWatch` reports or guard faults catch (`watch.rs`).
5. Large buffers, by default those of 4 MiB to 2048 MiB (`card.rs:165-200`), live in VRAM "card buffers". After a
   submission a compute pass hashes 64 KiB pieces, and only changed pieces are fetched back (`card.rs:1-17`).
6. Shaders are translated on first use (`victory-shader::emit`), DXIL-validated (`preflight.rs:166`) and made into
   PSOs on worker threads (`pipeline/make.rs:291`).
7. Present goes through `queue.rs:347`, which calls `framelog::frame()` and `frametrace::present()` (`queue.rs:362-363`).
8. Frame pacing replaces the title's interval with a 240 Hz clock by default (`frame.rs:42-56`).

Submissions are **synchronous by default** on bw: `VICTORY_ASYNC_SUBMIT=1` opts in (`host.rs:160-167`). On main it was
on by default (`docs/upstream-integration-2026-11-26.md:39`).

---

## 3. What this fork changes vs its base

### 3A. `main` vs upstream `8e79c80e` (Belobug's AMD work), only what matters to us

- **Ambient stand-in.**
  - Files: `ambient.rs`. Switches: `VICTORY_AMBIENT` (0.6), `_TINT`, `_SHADE`, `_SKY` (on), `_REFLECT` (0.5), `_FILE`
    (diag).
  - Replaces the output of `CS_ScreenProbes_TemporalResolve` with a constant, and holds `CS_UpdateHistory`
    reflections to a share of it (`ambient.rs:1-120`).
  - **Superseded:** NV's `ambient.rs:12-29` credits it and implements a screen-derived estimate plus a
    `constant:<level>` mode. Skip.
- **Shader clean-up passes** (`VICTORY_SHADER_OPT`, "from the VIctory fork at ba8697aa"). NV also has
  `VICTORY_SHADER_OPT`. Upstream lineage, skip.
- **Hoisted clamps.**
  - `VICTORY_HOIST_CLAMPS` defaults to 7 (`indirect.rs:349`).
  - Claim: GPU time 225 → ~80 ms/frame at 9,000 draws on the 9070 XT `[docs-only main:README]`.
  - NV uses batched clamps and `INDIRECT_MERGE` instead. Skip.
- **Card buffers with GPU page hashing** (`card.rs`, `3afed018`, beloooo, 11-24). The design is similar in spirit to
  NV's card copies, with a different implementation.
- **View guard:** every view of a guarded physical page is guarded with it (`watch.rs:1-31`, `VICTORY_VIEW_GUARD`).
  NV has the same switch.
- **`VICTORY_STRETCH`:** a 64 KiB-view stretch is used in place through one extra mapping (`shadow.rs:1534`).
  Claim: copy-back 36 → 12 ms and 3.8-4.4 → 4.6-5.0 fps (`04adeaa4` body) `[docs-only]`.
- **Texture cap.** `VICTORY_TEXTURE_MAX` defaults to 1024 px, 512 from 70 % VRAM and 256 from 85 %
  (`resource.rs:1172-1191`). It is the same lever RDNA4 carries.
- **Frame pacing cap.** 240 fps by default; `VICTORY_FPS=<n>` sets it and `0` uncaps (`frame.rs:42-56`).
  - **Bug:** `VICTORY_FPS=0` also hides the FPS overlay (`readout.rs:24`). One switch has two meanings.
  - Changing the pacing clock does not patch the title's simulation step, unlike NV `frame_rate.rs`.
- **DualSense over HID** (upstream PR #150 by Kam471): `dualsense.rs:1-13` reads the pad through HidP usages, with no
  rumble, gyro or touchpad. NV's `gameinput/playstation.rs` is better. Skip.
- **The 189 "Claude" commits** are on main, not bw. They are merges of upstream PRs (quality notes in §8).

### 3B. `dev/nvidia-blackwell` vs `main` (232 commits, 103 files, +29,825/−5,879)

Grouped by area. "Default" means without the env var. "In NV?" was checked with
`git grep` of the new function or test names in `nv/main`.

**B1. NVIDIA / "Blackwell"**

| Change | Files / commit | Mechanism | Claim vs verified | Default / knob | In NV? / risk |
|---|---|---|---|---|---|
| Constant table starts after the instructions | `emit/lower.rs:1234-1259`, `c24c55ea` (OctoAlgo, "victory-fork #1006 / Marvisak#2143") | `code_table_start`: the table starts at the end of the code unless a fixed-offset load reads below it | Claim "fixes Blackwell MMU/VRAM". Upstream's message: the private array goes to NVIDIA thread-local memory under vkd3d-proton → GBs of VRAM `[docs-only]`. The code matches upstream `e04c078` except an extra `!a.includes_base` term. That is likely a no-op, since includes_base addresses carry `dynamic` (`resource.rs:35-40`) `[inference]` | always | Absent in NV (plan phase 1). Port **upstream's** version |
| Amplification-shader mesh launcher | `launch.rs`, `launch.hlsl`, `launch_code.rs` (4,384-byte DXIL blob), `pipeline/host.rs` +514, `717abd35` ("from Kelvaroq 0041") | Every mesh PSO gets an AS of ours that reads the indirect record in place, applies the clamp's bounds and budget, and calls `DispatchMesh`. No clamp pass or barrier between draws (`launch.rs:1-20`) | No measurement. Blackwell refuses an AS+MS pair whose MS declares no payload, hence `MESH_PAYLOAD_BYTES=4` (`shader.rs:15-22`) `[docs-only]`. **Bug carried:** `min(asked.y, 1u)` / `min(asked.z, 1u)` (`launch.hlsl:43`, same in `indirect.rs:79`), so console (X,0,0) terrain records launch **0 groups**. That is exactly what RDNA4 `9c9a05de` (NV PR #996) fixes `[code-verified]` | **on** (`VICTORY_MESH_LAUNCH=0` off, `launch.rs:42-46`) | Absent in NV. Skip for now; if ever taken, fix (X,0,0)→(X,1,1) |
| Capped view heap fixes | `a9ff4960` (God489), `82c029b9`, `21519ff9`, `66c02404`, `fdcc01aa`; `descriptor/host.rs:672-760` | Keep min(title, cap share) slots. Indices past the kept title slots clamp to a reserved null slot (`clamp_shader_indices` `:715`). Opt-in `VICTORY_DYNAMIC_SLOTS` reserve (`:682`, "inspired by trustno1 a9632bc8") | 1,000,000 works and 1,048,576 gives E_INVALIDARG on the RTX 5070 Ti (`82c029b9` body) `[docs-only]` | on; reserve 65,536 | NV has its own null-slot clamp (`nv:descriptor/host.rs:2207-2428`). Skip |
| Adapter choice | `2f9d2b9b` (dutch2005), `55755a28`; `host.rs:1089-1160` | `VICTORY_ADAPTER=<text>` picks a hardware adapter by name; LUID/caps confirmation; WARP must be software (`:1161`) | For hybrid laptops | off | NV has `VICTORY_ADAPTER` (`nv:emit/host.rs:93`). Skip |
| Stack reserve 16 → 4 MiB | `apps/victory/build.rs`, `6a6d0442` | `/STACK:4194304` | "~555 MiB of <4 GiB VA across 37+ threads … blocks 32-bit title reservations on Windows + NVIDIA" (Issue #121) `[docs-only]` | — | NV sets no `/STACK` (MSVC 1 MiB). Under Wine it also sizes vkd3d-proton and driver threads. Leave NV's choice; note for the Wine stack-overflow item (RDNA4 pipeline watch) |
| DXR 1.1 inline ray-query emission | `shader.rs:31, 344-400`, `24ee3059` | DXIL builders for `TraceRayInline` and a TLAS root SRV | Only a validator test calls them (`emit/mod.rs:1219`). There is no host BVH and no `BuildRaytracingAccelerationStructure` anywhere `[code-verified]` | dead code | Skip |

**B2. Shader translator (`victory-shader`), mostly vendor-neutral**

| Change | Commit | Mechanism | In NV? | Notes |
|---|---|---|---|---|
| Mask op's SCC read as a number counts as a whole-wave read | `366615a7` (God489) | `mask_sccs` (`lower.rs:931`, used `:1372`). An `s_and_b64 mask, exec` → `s_cselect` program goes to the console flow on 32-lane hosts, or asks for WaveSize(64) elsewhere | **No** (`mask_sccs` 0 hits in nv and rdna4) | "On NVIDIA one half read 5 and the other 7" `[docs-only]`. Test in `split_tests.rs` |
| Linked mesh+pixel translation under 32 KiB | `0540ff1b` (Tex, cherry-pick of `35ae33b5`), `21340e72` (eIBart0) | `pipeline.rs:416 translate_linked` → `emit/mod.rs:472`. The MS is re-translated keeping only outputs the PS reads (`KeptOutputs`, `prune_signature`); a pair still over `MESH_OUTPUT_LIMIT` is refused (`container.rs:8`, `lower.rs:1497`) | **No** (0 hits in nv, rdna4 and up) | Belobug's README counted "71 mesh shaders pass the host's 32 KiB". Recovery count unmeasured. In-memory cache only (re-translated every run) |
| `s_wqm_b32/b64`, `s_quadmask_b32/b64`, `v_cvt_pknorm_{i16,u16}_f16` | `2ccde7f6` | `lower/alu.rs:809, 961, 2846-2851, 2942 wqm32, 2991 cvt_norm16_half` | NV has `s_quadmask` (`nv:lower.rs:7255`) but **no `s_wqm` value lowering and no `v_cvt_pknorm_*16_f16`** | Distinct from RDNA4 `d8d7473e` (structure-level s_wqm). Its refusal-list lines are stale (`opcode_refusals.txt:330-331`, harmless per `opcode_audit.rs:298-311`) |
| f16 round-to-nearest-even; min/max/med3 denormals as ±0 | `8f69668e` (alexdeliu) | Narrow on the bits honouring `s_round_mode`/`s_setreg` instead of `legacyF32ToF16` | NV still uses `legacyF32ToF16` (`nv:lower.rs:4546, 8544, 10017`); upstream `77053a0` (Marvis, 11-24 22:36) is the canonical equivalent and is **not** in NV's base | "RX 9070, RDNA2 iGPU and WARP all round toward zero" `[docs-only]`. NVIDIA's rounding is unknown |
| Whole-wave FP16 inline constants as half bits | `891097c1` (port of upstream `f3578e38` = #2493) | `wave.rs` | Not in NV by name | Add #2493 to the upstream list |
| SDWA half sign and unsigned float rounding | `bbb024e1` | | No (test names) | small |
| Legacy-FMA input FTZ | `9693c9f4` (from fxceless `f6a09d3b`) | `lower/alu.rs` | ? | small |
| getDimensions kept at use sites during CSE | `a1efb313` (Belobug `4eb6cfdf`) | `bitcode/opt.rs` | = RDNA4 MAYBE "getDimensions not reused" | AMD-compiler workaround |
| Quad reads via `quadReadLaneAt`/`quadOp`; in-quad DPP8 | `6cb087c3` (DexNom `921d8d3`) | | NV has a different `quad_pick` | perf and helper-lane correctness |
| UAV flags for VS/GS/MS; DXIL DCE; WAVE_OPS flag only when used; POPS heap UAVs as ROVs | `2abf2f61`/`cef92a00` (upstream `a1a2077`), `e3e36b55` (upstream `286a00e`), `9d2ec5c0`, `8ef09a60` | metadata | NV has its own UAV-flag fix (`9a6c829d`) | take from upstream directly, not from here |
| Code-built descriptor bounds | `02a99ac2` | `lower.rs:26-32 built_bounds`, `:8225 built_buffer_ok`: OOB loads and stores through `Source::Built` descriptors follow the console's `num_records` | Unclear in NV | Stability (OOB writes) vs ALU cost. **On** by default (`VICTORY_BUILT_BOUNDS=0` off) |
| Wave64 policies | `b44b4cb0`, `b7004030`; `emit/mod.rs:544-590` | `VICTORY_WAVE64_MODE=auto\|strict\|independent\|paired`; strict refuses instead of the legacy per-lane approximation (which emits WaveSize(64) → E_INVALIDARG on NVIDIA) | No | diagnostic only |
| God489 LDS and multi-wave console flow | `261d151c`, `ee900805` | `lds_meet`, `pair_meet`, `both_halves` | **Yes**, NV has all three (from readmet3xt-lab `4f497097`) | Skip |
| Wave64 masks restored from scalar copies | `6cf5c065` (DexNom `76749ce`) | | Yes (NV has the test) | Skip |
| Upstream #2449 null CBV, #2462 typed UAV format | `fab1cb0d`, `e0b046e7` | | Both are on the plan's upstream list | Port from upstream |

**B3. Copies of title memory, write tracking, readback** (Belobug's architecture; ports onto NV are mostly rewrites)

- **Write watch** (upstream design).
  - `watch.rs:180-258 writes()` calls `GetWriteWatch(WRITE_WATCH_FLAG_RESET)` **while holding the global `JOURNAL`
    mutex** (`:109, :203-221`). Every asking in the process serialises there.
  - Physical-page views can't be watched. Copies make 64 KiB blocks read-only (`protect` `:979-1047`, tried as one
    run, then block by block). A VEH (`install` `:1341-1369`) opens a block on the first write (`try_open_guarded`
    `:1258-1338`, taking the `GUARDS` **write** lock per fault unless `PORT_GUARD`).
  - Every alias view is flipped as well (`:1014-1046`).
  - `[code-verified]`. This is the cost model the compat package describes.
- **New on bw, all opt-in unless noted:**
  - `REGION_EPOCHS`: a 64 MiB-region epoch fast path (`:41-89`, on).
  - `VICTORY_PORT_GUARD`: lock-free `Bits` maps and per-block claims, from avatarmanz port 6 (`:297-304, 315-470`).
    **RDNA4 found ports 6/7 give waxy skin under Wine/RADV** (RDNA4 §9 SKIP).
  - `VICTORY_DIRTY_4K`: 4 KiB sub-page masks from GetWriteWatch, to narrow refresh copies (`:117-153`, fxceless
    `e4245f3c`).
  - `fully_clean` and `expire_pins` (kernel write pins open for 2 s; `2851a8d1`, `8f8e4f9b`).
  - `title_memory_remapped` clears journal entries (`0d349816`).
- **Copy-back.**
  - Exact modified byte runs (`c65eee43`): already in NV (`nv:shadow.rs:2344-2415`, upstream #2009, title's byte
    wins).
  - AVX-512/AVX2 skip of unchanged 64-byte runs (`ae0942a9`): micro.
  - Union of overlapping declarations (`e20d869c`); parallel sparse snapshots (`4d85beeb`, `VICTORY_PARALLEL_SNAPSHOTS`).
- **Card readback** (`card.rs:964-1180`):
  - The post-submission compare list writes per-piece flags (`differs`), copied to readback or written directly to a
    mapped L0 UAV with `VICTORY_CARD_DIRECT_FLAGS=1` (`:563, 1031-1046`).
  - After the submission fence, `finish_back` reads the flags. For dirty pieces it records a **second** list and
    `execute_and_wait_locked` (`:1143`): a second fence per submission with card writes.
  - `VICTORY_CARD_PREFETCH_READBACK=1` copies the declared pieces into readback **in the same list as the compare**
    when they total ≤1 MiB (`:652, 972-1007`), which gives one fence.
  - `VICTORY_ASYNC_CARD_COMPARE=1` defers completion with async submit (`host.rs:184-192`, `b17fbe58`).
  - So "one fence per landing" holds here only with PREFETCH and only within 1 MiB. Nothing coalesces across a frame.
    `[code-verified]`
- **Texture readback** (texback, `85fc8e90`, Flamingo): UAV-written textures matching `VICTORY_TEXTURE_BACK` (default
  `256x256f41,256x256f16,64x64f16,128x128f36`, `texback.rs:38`) are copied back and re-tiled after the list's fence.
  NV has its own texback (22 hits).
- **Sparse tiles:** `VICTORY_SWEEP_TILES` defaults to 0, "so the copies' memory only grows (3.8 GB of tiles after a
  quarter of an hour's drive)". 1 crashed the GPU; 2 frees only title-unmapped tiles (`shadow.rs:1918-1931`)
  `[docs-only figure]`. NV has no sparse tiles, but this is a concrete leak pattern to test for in NV (phase 5).

**B4. Submission / CPU** (micro-optimisations on Belobug's `host.rs`/`draw.rs`, none measured)

- romainhedouin ×7: no allocations per draw, pipeline rebind lookup, hash tables. Main's README: "None of the eight
  moved the frame time measurably here".
- Atomic recorded-work counter (`af48217b`); batched descriptor mirroring (`94b1c9c7`); concurrent descriptor view
  lookups via RwLock (`b0675229`).
- `u64` dynamic-slot bitmaps (`a09057cb`); refresh ranges indexed by resource (`0aaf6a7b`); OMSetRenderTargets and
  RTV/DSV cache (`32cd255a`, `VICTORY_BIND_CACHE`, **on**); redundant state dedup (`07f1ba15`).
- TablePlan per shader (`666900d6`, cool_fox; NV has TablePlan); persistent work pool sized by physical cores
  (`workpool.rs`, `VICTORY_COPY_THREADS`).
- Submission mutex released during external fence waits (`fde57e95`); lazy prelude and prelude pool
  (`VICTORY_LAZY_PRELUDE`, `VICTORY_PRELUDE_POOL`; NV has a prelude pool).
- CBV fill reuse (`e83e2da8`, `VICTORY_REUSE_CBV_FILLS`); zero-copy CBVs (`a0132f41`, `VICTORY_PORT_CBV`, avatarmanz
  port 5; RDNA4 saw no gain on the 9070 XT).
- Scoped UAV barrier for the hoisted budget (`9b39a30d`, `VICTORY_HOIST_SCOPED_BUDGET`); bounded PSO waits
  (`028e211c`, `VICTORY_PIPELINE_WAIT_ONCE`, can skip draws).
- `mimalloc` cargo feature (`3b084c49`, `lib.rs:18-22`, off).
- `VICTORY_FLIGHT_HAZARDS` (diag): declared-write overlap tracker for future independent flights (`afc5d741`,
  `host.rs:60-130`).
- **Verdict:** they are tied to an architecture NV replaced, and unmeasured. Skip, except `mimalloc` as a trivial A/B.

**B5. Memory**

- Retired objects stop waiting for the 8 s timer while DXGI reports ≥90 % of the budget in use (`58974d9a`;
  `host.rs:343-379`, `VICTORY_KEEP_SECS`, `_KEEP_STRICT`).
- RAM/commit pressure hysteresis from cool_fox (`residency.rs:1-110`); `VICTORY_TRIM_SNAPSHOTS`,
  `VICTORY_ADAPT_TEXTURE_STAGING`, both off.
- Upload `E_OUTOFMEMORY` back-off (`ad06476c`); DXGI-budget-aware GPU upload heaps (`VICTORY_RESERVE_CARD_VRAM`,
  `card.rs:124-160`); `VICTORY_CARD_BUFFERS_MIN_KB=64` allowed (`64454001`, Vice-Tay 4070 profile);
  `VICTORY_READ_KEEP_MB` (`texture.rs:225`).
- **Release memory ledger** (`memstat.rs`): `track()` (`:44-110`) attaches a COM guard with
  `SetPrivateDataInterface`, so live bytes per kind (upload, readback, shared, UAV, texture heaps, tile heaps) are
  subtracted when D3D12 destroys the resource. `report()` (`:114-150`) is logged every `VICTORY_MEMORY_LOG_SECS`
  (default 5 s) by `xmem.rs:1186-1260`, together with a **full `VirtualQuery` walk of the address space**.

**B6. HLE and loader**

- Overflow-checked PE RVAs (`4d230c7a`, credited port of trustno1 `202d2853`; already in NV).
- Async work kept across cancellation (`3deb8b62`, port of NV `4902d456`); timer thread for delayed task-queue
  callbacks (`48da6ee3`); task queue survives a failed thread start (`b6be290e`).
- DirectStorage: a panicking request fails instead of killing the worker (`6da9ad04`); destination page arrays read at
  run time (`4ff61218`); small intermediates reused (`33c68970`).
- `map_whole` only for reservations ≥16 MiB (`009ec9e2`, `xmem.rs:699`); a fixed commit notifies the GPU watch
  (`7685ce76`); an unremovable save version doesn't fail the container (`50202124`).
- Middle-mip streamed textures detected via `any_committed` (`fa1320d9`, fxceless #1023). NV's `committed()`
  (`nv:texture.rs:2201-2235`) needs the whole range. MAYBE.
- **GPU BCPack decode** (`ec9861f7`, `bcpack.rs` + 6 HLSL kernels from POMXARK/bcpack-gpu-sdk, MIT/Apache):
  BC1/3/4/5/6H/7 requests ≥64 KiB on a compute queue, kernels compiled at first use through `dxcompiler.dll`, CPU
  fallback. Off (`VICTORY_BCPACK_GPU`). Validation: CPU table test and DXC compile only; "WARP parity test left for
  remote CI" `[docs-only]`. Absent in NV and RDNA4.

**B7. Tooling, tests, process**

- `xtask gpu-gate` (`gpu_gate.rs`): one local GPU test at a time across clones and agents. It uses `CreateProcessW`
  suspended plus a kill-on-close JobObject, a reboot-resilient journal, quarantine and a CI-green check via
  `gh run list` (`:1158`), and scrubs "hazardous" env vars (`:41-64`, which include `VICTORY_CARD_METER`,
  `VICTORY_ASYNC_SUBMIT`). Windows-only.
- `preflight.rs`: CPU-checked invariants.
  - It validates DXIL containers and **runs `IDxcValidator` on every PSO by default** when `dxil.dll` is found
    (`:166-202`, `pipeline/host.rs:679`; `VICTORY_VALIDATE_DXIL=0` off). The validator sits behind one global
    mutex.
  - It also validates every submission batch (`host.rs:2537-2551`) and prelude barriers (`:3521-3540`) in release,
    allocating Vecs per submission. A rejection calls `fail()`, which aborts.
  - `VICTORY_LAST_OP_FILE` fsyncs the last GPU op to disk (`:205-230`).
- Cross-device VALU fuzzer, hardware vs WARP (`5cedfb91`, alexdeliu; `emit/fuzz_tests.rs`, ignored by default;
  `VICTORY_FUZZ_*`).
- Instrumentation: `framelog.rs`, `cardmeter.rs`, `frametrace.rs`, `drvwatch.rs` (§11).
- CI on bw/cto pushes (`.github/workflows/ci.yml`): windows-latest, clippy `-D warnings` twice, workspace tests. About
  8 commits are Clippy/CI fix-ups.
- Docs: `docs/agent.md` (agent rules), `cto-checkpoint.md`, `rc0-validation.md`, `upstream-integration-2026-11-26.md`,
  `wave64-nvidia.md`, `nvidia-descriptor-reserve.md`.

---

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton

**What the fork has:**
- **It is a Windows program, as in every fork.** `rust-toolchain.toml` targets only `x86_64-pc-windows-msvc`, and
  `run.rs:364-366` refuses other targets. The GPU and HLE modules are `#[cfg(windows)]` (`victory-gpu/src/lib.rs`).
  Wine/Proton plus vkd3d-proton stays required. `[code-verified]`
- **Wine paths are upstream's only:**
  - `on_wine()` (`xmem.rs:39-48`);
  - sections `SEC_COMMIT` under Wine (`:446`) and no per-view commit (`:1003-1004`);
  - the vkd3d-proton integer-RT blend refusal (`pipeline/host.rs:125`);
  - "EnumWarpAdapter may return hardware under Proton" (`host.rs:1161`).
  - bw adds nothing for Linux; the only diff hit is a comment (`git diff 8e79c80e..bw | grep -i wine`).

**What bw adds that matters under Proton:**
- **Runtime DXIL validation.** `Validator::default_path` (`emit/validator.rs:124-160`) looks in `VICTORY_DXIL`, then
  `C:\Program Files (x86)\Windows Kits\10\bin\*\x64\dxil.dll`, then `PortableBuildTools\xwin\bin\x64\dxil.dll` in up to
  6 ancestors of cwd/exe. A Proton prefix normally has none of these, so validation is skipped with one warning: no
  cost, no protection.
- **Runtime `D3DCompile` with `[RootSignature]`** for the card compare (`card.rs:33-90, 570-590`), ambient and clamps.
  This is the same dependency as NV (plan check 0.3a).
- **Release memory log every 5 s** with a full `VirtualQuery` walk (`xmem.rs:1186-1260`). Under Wine each query takes
  ntdll's `virtual_mutex` over a view list of tens of thousands of entries. That contends with the title's own faults.
  Set `VICTORY_MEMORY_LOG_SECS=0` if this code were ever run under Proton `[unverified cost]`.
- **Possibly unimplemented under Wine** `[unverified]`: `drvwatch` (`EvtSubscribe` on the System log, `drvwatch.rs:59-80`)
  and framelog's `GetSystemCpuSetInformation` (`framelog.rs:117-157`, `cpu_sets`). If so they no-op; if not, they are cheap.
- **GPU BCPack and the validator both need Microsoft DLLs** (`dxcompiler.dll`, `dxil.dll`) that Proton doesn't ship.

**Compat-package claims checked against this code** (the package says its numbers came from this fork):

| Package claim | In ai2n code? | Where it really lives | Verdict |
|---|---|---|---|
| Frame timers: "write-watch askings", "refresh steps … copy nothing", "waiting for flights", landing thread "nothing to land" | **No** (0 hits in all 4 branches: `git grep 'nothing to land\|waiting for flights\|known to copy nothing'`). ai2n can print write-watch askings only in **diag** builds (`copystat.rs:25-26`, with `watch.rs:239-244`), and "refreshes/skipped" (`copystat.rs:93-118`) | `nv:host.rs:4350-4356` (relay line), `:8750-8757` (preparing line), `:10310`; identical strings at `8fc22547:host.rs:4140, 8377-8382, 9826` | The numbers come from a **foxhound (trustno1) build**, not ai2n's published code `[code-verified strings; provenance inference]` |
| "Submit depth 0 (6.2 s/frame)", "lean refresh 3.7 s/frame", "separate copy queue for readback" negative results | No `SUBMIT_DEPTH`, `LIGHT_REFRESH`, `RELAY_COPY` or copy queue here (`COMMAND_LIST_TYPE_COPY` 0 hits) | `nv:queue/behind.rs:727-730` (`VICTORY_SUBMIT_DEPTH`, clamped `.max(1)`, so "0" runs as 1); `nv:watch.rs:1034` (`LIGHT_REFRESH`); `nv:host.rs:3088-3110` (`VICTORY_RELAY_COPY`) | Foxhound-specific |
| "Batching adjacent protection changes" (negative) | **Yes:** `protect()` tries the whole run in one `VirtualProtect` (`watch.rs:1003-1012`; Belobug `a873b241` "coalesce VirtualProtect") | also upstream/NV | Consistent with the cost being contention, not call count |
| `GetWriteWatch` cost scales with dirty pages found | `writes()` uses `WRITE_WATCH_FLAG_RESET` per asking under one mutex (`watch.rs:203-221`) | same pattern in NV | Plausible. The package has no source for its numbers (review §Problems 1) |
| Guard / protection path | VEH per 64 KiB block; alias views flipped too; `GUARDS` write lock per fault (`watch.rs:979-1047, 1258-1338`) | NV adds fault-unlocked guards and `GUARD_HOT` | Code supports the contention model (mmap_lock × Wine) |
| Soft-dirty native helper "built" | **Absent everywhere:** no `soft-dirty`, `pagemap`, `PAGEMAP_SCAN`, `clear_refs`, `userfaultfd` or `/proc/self` in any branch; `git log --all -S` finds only nv/rdna4 hits for other meanings | — | Unpublished or never committed |
| Coalesced readback / one fence per landing | Per submission: 1 fence, plus a 2nd fetch fence when card pieces are dirty (`card.rs:1143`); PREFETCH ≤1 MiB makes it one (`:652, 972-1007`). Nothing coalesces across a frame | NV relay: each flight's card fetch is its own submission ("seven fetches of 94 MB", `nv:host.rs:3095-3100`) | Neither fork implements per-frame coalescing. ai2n's PREFETCH is a small working prototype of the idea |
| ~260 draws without a host pipeline, ~590 indirect left out | Same phrase in ai2n's meter (`host.rs:5436-5446`) and NV's (`nv:host.rs:10639`) | both | Format exists in both |
| Wave64 compute refused with `E_INVALIDARG`, incl. RT builder | Translator: legacy per-lane fallback sets WaveSize(64) when the console flow can't run (`lower.rs:1418-1477`); `Target::ANY` default (`emit/mod.rs:306-314`). On a 32-lane host the PSO is then refused. Belobug's README says RT builders fail **at translation** here (195 programs take console addresses in scalar registers) | NV wave32 ladder `nv:emit/mod.rs:619-1060` | The mechanism is in the translator, as the review said; strict mode (`VICTORY_WAVE64_MODE=strict`) turns it into a translation refusal |

**Consequence for our plan:** the package's numbers are not from an unrelated code line. They describe NV's own submission
design: flights, relay, write-watch asking per submission, refresh steps. Phase 2 (write tracking) and phase 4
(coalesced readback) priorities therefore apply to the base as measured. This is better evidence than the review
assumed. Absolute numbers are still those of a 5060 Ti on PCIe Gen3 x8.

### 4.2 NVIDIA RTX 30/40/50 specifics
- **Missing:** no DLSS, Streamline, Reflex, frame generation, NVAPI or Ampere workarounds.
- **Present, by test hardware:** an "NVIDIA GeForce RTX 5070 Ti Laptop GPU" string in gpu-gate test fixtures
  (`gpu_gate.rs:1767, 1776, 1875-1886`). The README's NVIDIA issues are #11 (RTX 4060) and #16 (RTX 5070 Ti)
  (`docs/view-heap-limit.md:13-14, 72`).
- **Blackwell facts recorded** `[docs-only]`:
  - the view heap caps at 1,000,000 (`82c029b9`);
  - an AS+MS pipeline with a payload-less MS gives `E_INVALIDARG` (`shader.rs:19-21`);
  - the constant-table VRAM blow-up (`c24c55ea`).
- **Wave32 on NVIDIA:** the only gap here that NV lacks is `366615a7` (§3B2). Everything else in the wave area is in NV
  or diagnostic.
- `VICTORY_CARD_METER` sits on gpu-gate's "hazardous" list (`gpu_gate.rs:52`). That hints that the timestamp queries
  were suspected around the two freezes. Unconfirmed.

### 4.3 Input & controller
- **The path:** GameInput HLE (`gameinput.rs`) reads XInput slots (`:1102-1160`). A DualSense or DualSense Edge is read
  over HID when no XInput pad answers (`dualsense.rs:1-13, 54-56`: Sony 0x054c, 0x0ce6, 0x0df2, HidP parsing for USB
  and BT). A keyboard stand-in pad comes last (`main:README.md`).
- **The limits:** rumble goes to XInput only; trigger motors are dropped (`gameinput.rs:926`); the DualSense gets no
  rumble ("not sent back yet", `dualsense.rs:12-13`); no gyro, touchpad or lightbar; no PlayStation prompts.
- **Unchanged on bw.** NV's `gameinput/playstation.rs` (DS4/DualSense/Edge with rumble) is strictly better. Nothing to
  take.

### 4.4 Shaders & pipelines
- **What is refused** (main README, AMD, `[docs-only]`):
  - 266 programs don't translate: 195 take console addresses in scalar registers (RT builders, a geometry-shader
    family), and 71 mesh shaders exceed 32 KiB of outputs;
  - one compute program crashes the AMD compiler;
  - `CS_ScreenProbes_ActivateRays` is left out without rays (`pipeline.rs:85-95`);
  - hair/strand programs are left out in diag builds unless `VICTORY_HAIR` is set (`pipeline.rs:97-125`).
- **bw changes:**
  - **mesh/pixel linking** recovers some of the 71 (count unmeasured);
  - **IDxcValidator on every PSO** (stutter cost on Windows when dxil.dll is present; zero under Proton);
  - **`BUILT_BOUNDS` on**;
  - **mesh launcher on**: every mesh PSO gains an AS, so every mesh pipeline is a new variant;
  - CPU-only `victory cache-shaders` precompiles translations for supplied containers (`2542e4ef`);
  - shader-cache keys from source BLAKE3 (`crates/victory-shader/build.rs`, `c63899e1`; NV already keys by source,
    `nv:shader_cache.rs:42-46`);
  - concurrent identical cache misses coalesced (`f24e7176`);
  - PSO library saved independently of the early-use list (`5546b028`);
  - contended PSO cache stores deferred (`34921d71`, `VICTORY_LIBRARY_STORE_LATER`).
- **Correctness items worth carrying to NV:** see §9 (`366615a7`, `0540ff1b`+`21340e72`, `2ccde7f6`, upstream
  `77053a0`/#2493).
- **No face fixes** (no `halves.rs`, no #114).
- **Known shader-opt caveat** (main README): "the first launch after such a change rebuilds every pipeline … and the
  water is missing until the game is started again" `[docs-only]`.

### 4.5 Performance
- **bw:** no in-game numbers. Microbenchmarks only, for the work pool (`68b50bcc`; `workpool/bench.rs`, ignored test):
  - 30.7 GB/s cached copies, about 15 GB/s from main memory from about 8 threads;
  - an empty call costs 1.4 µs with 2 threads, 6.1 µs with 8, 9.5 µs with 16 `[docs-only]`.
- **main (Belobug, Windows 11, RX 9070 XT, 9800X3D, Series X profile)** `[docs-only]`:
  - 5-8 fps in the world; 7.2-7.7 standing in an 8,800-draw scene;
  - hoisted clamps: 225 → about 80 ms GPU per frame;
  - async submit: 200-238 → 150-186 ms/frame;
  - stretch: 227-266 → 202-216 ms (3.8-4.4 → 4.6-5.0 fps);
  - parallel snapshots: copy-back 43 → 33 ms, fps unchanged.
  - What a frame waits for (PIX): the submitting thread's preparing (the `bindless_plan` walk of every slot) and about
    100 MB/frame of title-memory copies.
  - The descriptor views table was a mutex: five recording threads at 6,600 context switches per second each, now an
    RwLock.
  - CPU-bound like every other fork.
- **Compat package** (RTX 5060 Ti, Proton GE 10.x, foxhound code per §4.1): 3-4.5 fps; write-watch askings 130-140 ms
  and refresh 120-180 ms per frame `[docs-only, package]`.

### 4.6 Memory: VRAM & RAM
- **Measured, main, AMD 16 GB** `[docs-only]`:
  - about 22 GB RAM and "more video memory than a 16 GB card has";
  - "commits about 33 GB after a quarter of an hour's drive (the title's own 7 GB, 8 GB of textures on the card,
    copies of its buffers, and the system's backing of video memory)";
  - sparse tile copies grow without bound: 3.8 GB after 15 min (`shadow.rs:1921-1923`).
- **Levers:**
  - `VICTORY_TEXTURE_MAX` (1024/512/256 auto);
  - `VICTORY_CARD_BUFFERS[_MIN_KB|_MIN_MB|_MB]` (`card.rs:165-200`, default 4 MiB-2048 MiB);
  - `VICTORY_KEEP_SECS` (8 s, shortened at ≥90 % VRAM);
  - `VICTORY_SWEEP_TILES`;
  - `VICTORY_TRIM_SNAPSHOTS`, `VICTORY_ADAPT_TEXTURE_STAGING`, `VICTORY_RESERVE_CARD_VRAM`, `VICTORY_READ_KEEP_MB`;
  - `mimalloc`.
- **What we can reuse:** none of these levers are tuned for NVIDIA or measured on bw. The **ledger mechanism**
  (`memstat.rs:44-110`) and the 15-minute tile-growth observation are reusable as phase-5 method and hypothesis.

---

## 5. Config knobs & env vars

155 `VICTORY_*` literals on bw, against 101 on main (54 new, none removed). These are the ones that matter to us; the
rest are listed in §3.

| Name | Default | Effect | Recommendation for our goal |
|---|---|---|---|
| `VICTORY_ASYNC_SUBMIT` | off on bw (`host.rs:160-167`); on in main | title submissions return before the GPU finishes | n/a (NV has its own) |
| `VICTORY_ASYNC_CARD_COMPARE` | off | async card compare completion | n/a |
| `VICTORY_CARD_PREFETCH_READBACK` | off | single-fence card readback ≤1 MiB (`card.rs:565, 652`) | design reference for phase 4 |
| `VICTORY_CARD_DIRECT_FLAGS` | off | compare flags into mapped L0 UAV | n/a |
| `VICTORY_CARD_BUFFERS`, `_MIN_KB`, `_MIN_MB`, `_MB` | on, 4 MiB, 2048 MiB | VRAM card buffers | n/a (NV has card tuning) |
| `VICTORY_CARD_REHASH_GAP` | 0 (≤16) | coalesce rehash runs | skip |
| `VICTORY_DIRTY_4K` | off | 4 KiB sub-page refresh masks | idea only |
| `VICTORY_PORT_GUARD`, `_PORT_GUARD_PLAN` | off | avatarmanz port 6 guard | skip (waxy skin on RDNA4/Wine) |
| `VICTORY_PORT_CBV`, `_PORT_CBV_PLACE` | off, on | port 5 raw-view CBVs | skip |
| `VICTORY_VIEW_GUARD` | on | alias-view guarding | NV has it |
| `VICTORY_STRETCH` | on | in-place stretch mapping | n/a |
| `VICTORY_HOIST_CLAMPS` | 7 | hoisted indirect clamps | n/a |
| `VICTORY_HOIST_SCOPED_BUDGET` | off | budget-only UAV barrier | skip |
| `VICTORY_MESH_LAUNCH` | **on** | AS-launched mesh records (`launch.rs:42-46`) | not ported; if ported, fix (X,0,0) first |
| `VICTORY_WAVE64_MODE` | auto | strict/independent/paired translation policies | diagnostic; optional |
| `VICTORY_BUILT_BOUNDS` | **on** | console bounds for code-built buffer descriptors | MAYBE port, A/B |
| `VICTORY_VALIDATE_DXIL`, `_REQUIRE_DXIL_VALIDATOR`, `VICTORY_DXIL` | on if dxil.dll is found | IDxcValidator per PSO | not for gameplay builds |
| `VICTORY_DYNAMIC_SLOTS` | 65,536 | capped-heap reserve | NV has its own |
| `VICTORY_TEXTURE_MAX` | auto 1024/512/256 | streamed texture cap | low-VRAM profile only (plan phase 5) |
| `VICTORY_KEEP_SECS`, `_KEEP_STRICT` | 8 s, off | retirement wait | idea for NV retirement under VRAM pressure |
| `VICTORY_SWEEP_TILES` | 0 | free unused sparse tiles | hypothesis for the leak hunt |
| `VICTORY_TRIM_SNAPSHOTS`, `VICTORY_ADAPT_TEXTURE_STAGING`, `VICTORY_RESERVE_CARD_VRAM`, `VICTORY_READ_KEEP_MB` | off, off, off, — | memory pressure policies | NV has cool_fox residency |
| `VICTORY_MEMORY_LOG_SECS` | 5 | memory log plus `VirtualQuery` walk | set 0 under Wine if ever used |
| `VICTORY_FPS` | 240 | pacing cap; **0 uncaps and hides the overlay** (`frame.rs:52`, `readout.rs:24`) | n/a (NV `frame_rate.rs` is correct) |
| `VICTORY_FRAMETIME=<file>` | off | per-present CSV (`frametrace.rs:72`) | **port** (phase 0) |
| `VICTORY_FRAME_LOG` | on in diag | per-frame breakdown, long frames (`framelog.rs:168-176`) | idea for the phase-0 frame log |
| `VICTORY_CARD_METER` | on in diag | per-list GPU timestamps (`cardmeter.rs:119-127`) | MAYBE (compare with NV `CARD_SPANS`) |
| `VICTORY_DRIVER_WATCH` | on | Windows event-log TDR watch | Windows only |
| `VICTORY_LAST_OP_FILE` | off | fsync of the last GPU op | crash triage; optional |
| `VICTORY_FENCE_TIMEOUT_MS` | none outside tests | bounded fence waits (`host.rs:933`) | idea |
| `VICTORY_BCPACK_GPU`, `_BCPACK_GPU_MIN_BYTES`, `VICTORY_DXC_DLL` | off, 64 KiB | GPU BCPack via dxcompiler.dll | MAYBE (needs DLL or offline DXIL) |
| `VICTORY_ADAPTER` | fastest | adapter by name | NV has it |
| `VICTORY_COPY_THREADS` | physical cores, ≤16 | work-pool size | n/a |
| `VICTORY_PARALLEL_REFRESH`, `VICTORY_PARALLEL_SNAPSHOTS` | off | parallel texture refresh / snapshots | n/a |
| `VICTORY_LAZY_PRELUDE`, `VICTORY_PRELUDE_POOL`, `VICTORY_REUSE_CBV_FILLS`, `VICTORY_BIND_CACHE` | off, off, off, **on** | draw-path micro-opts | n/a |
| `VICTORY_PIPELINE_WAIT_ONCE`, `VICTORY_LIBRARY_STORE_LATER`, `VICTORY_LIBRARY_SAVE_S` | off | PSO wait / library save policy | n/a |
| `VICTORY_SHADER_CACHE_DIR` | — | shader-only cache dir | n/a |
| `VICTORY_AMBIENT*` | 0.6, sky on, reflect 0.5 | ambient stand-in | NV supersedes |

---

## 6. Known bugs and open problems

**From the docs** `[docs-only]`:
- **From main's README:**
  - the in-game phone blacks out the world;
  - per-draw descriptor slots run out in heavy places, so draws are dropped;
  - about 33 GB commit after 15 min;
  - no RT light;
  - textures capped at 1024;
  - 266 untranslated programs;
  - `VICTORY_RAYS=1` removes the device after about 90 s;
  - Windows 10 start-up issue (#9);
  - failing tests `list::tests::lists_are_cut_at_waits_that_follow_work` and five `xmem` tests (#2, #8);
  - a driver timeout once per session.
- **On bw:**
  - two full Windows freezes during local GPU tests, cause unknown (`docs/agent.md:43`, `cto-checkpoint.md:66-67`);
  - `host::tests::repeated_host_list_and_wait_cycles_do_not_leak_handles` quarantined after "intermittent 0xC0000409
    + 13:38 freeze" (`gpu_gate.rs:34-38`);
  - a separate CI abort 0xc0000409 on `b17fbe58`, cause "not established" (`f3aaae05`, `028e211c` bodies).

**Found in code** `[code-verified]`:
- **Mesh launcher (on by default)** and the clamp both run (X,0,0) mesh records as zero groups (`launch.hlsl:43`,
  `indirect.rs:79`). This is the bug NV PR #996 / RDNA4 `9c9a05de` fixes.
- `VICTORY_FPS` is overloaded: `0` both uncaps pacing (`frame.rs:52`) and hides the overlay (`readout.rs:24`).
- bw's README says "`VICTORY_ASYNC_SUBMIT=0` turns it off", but bw defaults it off (`host.rs:160-167`). Stale doc.
- `VICTORY_SWEEP_TILES=0` default: tile copies never shrink (`shadow.rs:1918-1931`). Mode 1 "stopped the host GPU".
- **Release-build hot-path validation:** per-submission `preflight::validate_submission_batch` (`host.rs:2537-2551`)
  and barrier validation (`:3521-3540`) allocate per call and abort on rejection. Global mutex around `IDxcValidator`
  (`preflight.rs:172-186`).
- `opcode_refusals.txt` still lists `s_wqm_b32/b64` after they were implemented. Harmless.
- `profile.release-lto` is identical to `profile.release`, which already has thin LTO and cgu=1 (`Cargo.toml`). Redundant
  (`a3f6607b`).
- TODO/FIXME: 2 in all of `crates`/`apps`; 140 `// shortcut:` notes mark known approximations.

---

## 7. Build system, toolchain, tests

- **Toolchain:** Rust 1.98.1, target `x86_64-pc-windows-msvc` only (`rust-toolchain.toml`). Edition 2024, resolver 3.
- **Profiles:** `release` (thin LTO, cgu=1, line tables), `diag` (release + `--features diagnostics`), `release-lto`
  (same as release).
- **Optional feature `mimalloc`:** `apps/victory` → `victory-hle` → `victory-gpu`; it adds `libmimalloc-sys`, which
  compiles C through `cc`.
- **`crates/victory-shader/build.rs`** hashes its own sources, manifests, `Cargo.lock` and the `VICTORY_*` switch names
  into `VICTORY_SHADER_SOURCE_HASH` and `VICTORY_SHADER_SWITCHES` (`lib.rs:11-14`).
- **Cross-compiling from Linux:** not set up in-tree. The validator's search for `PortableBuildTools\xwin\…` shows the
  agents use an xwin-style MSVC SDK on Windows. cargo-xwin should work as for RDNA4 `[unverified]`; `mimalloc` would
  need clang-cl.
- **CI:** windows-latest; `clippy --workspace --all-targets --locked -D warnings`, the same with `--all-features`, and
  `cargo test --workspace --locked`. GPU tests run on WARP; on a CI runner WARP is the only adapter.
- **Tests:** 814 `#[test]` on bw (24 ignored), against 596 on main, 898 at `up/main` and 1,424 at `nv/main`. New suites
  include `emit/fuzz_tests.rs` (VALU fuzzer, ignored), `helper_lane_tests.rs`, `split_tests.rs` +593,
  `victory-shader/tests/debug_layer*.rs`, `victory-pipeline/tests/cache_workloads.rs`, `card_roundtrip` (WARP), the
  `workpool::bench` sweep, and the preflight unit tests.
- **Local hardware testing** goes through `cargo xtask gpu-gate` (§3B7). It is Windows-only and of no use to us beyond
  the idea.
- **Asset policy:** `.githooks/pre-commit` → `cargo xtask policy --staged`; `.gitattributes` says text-only.

---

## 8. Security / trust review

**Runtime: no network, downloads, telemetry or process spawning.** `[code-verified]`
- URLs in `crates/`/`apps/` are only `example.invalid` / `example.com` test strings.
- `Command::new` appears only in tests (`threads.rs:428`, `opcode_audit.rs:239`, `pipeline/host.rs:1257`,
  `diff_tests.rs:674` running a local `dxc`) and in xtask.

**DLL loading:**
- `dxil.dll`: `VICTORY_DXIL`, Windows SDK paths, or `PortableBuildTools\xwin\bin\x64\dxil.dll` in up to 6 ancestors of
  cwd and exe dir, then `LoadLibraryW` search (`validator.rs:124-171`).
- `dxcompiler.dll`: the same pattern via `VICTORY_DXC_DLL` (`bcpack.rs:131-170`), only with `VICTORY_BCPACK_GPU=1`.
- Searching ancestor directories is a mild DLL-planting surface. Harmless in a Proton prefix, where none exist.
- d3d12 is loaded with `LOAD_LIBRARY_SEARCH_SYSTEM32` (`root.rs:59-70`).

**Binaries in the tree:**
- `crates/victory-gpu/src/launch_code.rs`: a 4,384-byte DXBC/DXIL container written as a byte array. It says it was
  compiled from `launch.hlsl` with SDK dxc 10.0.26100.0. It can't be verified without dxc; it is a GPU shader only, and
  a GPU test runs it.
- `bcpack-tables.bin`: byte-identical to nv and up (sha256 `1f1d4760…`; megafork §8 verified it as plain data).
- No game bytes or title code found: the only large byte array is the launcher blob, and there are no title patch
  tables or loader hooks.

**Workflows:**
- `ci.yml` has `permissions: contents: read`.
- `import-trustno1.yml` (foxhound branch only) has `contents: write` and pushes one fixed, verified SHA of trustno1 to
  a new branch of the same repo. Benign.
- xtask gpu-gate calls `gh run list` for the hard-coded `ai2n-dev/VIctory-NVIDIA` (`gpu_gate.rs:31, 1158`). It is a dev
  tool, not in the exe.

**Trust signals: the 189 "Claude" commits on `main`** (Belobug's sessions):
- Dates: all between 2026-11-24 00:48 and 02:59 UTC. 144 merges and 45 non-merges. Trailers: 75 "Co-Authored-By:
  Claude Opus 5.5", 18 "Claude Fable 5.2", plus `Claude-Session:` links.
- They merge 129 numbered upstream PRs (#25-#342). Only 4 of those numbers ever appear as "(#N)" in upstream's own
  history. The rest were open PRs that upstream never merged.
- There are 13 bulk reverts, then 3 reapplies 9 minutes later.
- `a62995fe` reverts 26 more merges (audio/XMA, saves, XAsync, PE checks) as "not known to change what the RX 7600
  shows". `85f90f11` reverts #234 after it broke.
- Positive signs:
  - tests were run (`6cdedbec` "Fix the three Windows tests that failed on integrate/all");
  - conflict resolutions are explained in merge bodies (e.g. `4a8d5ec2`).
- Negative signs: no in-game measurement, and about 2 minutes per merged PR on average.
- The README later says "Pull requests … read line by line and run in the world before merging". That covers 11
  Belobug-repo PRs, not the 129 upstream PRs merged by Claude.
- **Overall:** fast mass integration, honestly reverted when things broke, unmeasured.

**Trust signals: bw's AI-agent commits:**
- Positive:
  - commit bodies state validation status honestly (48 say pending or none);
  - licences and source SHAs are cited for adapted code, with credited ports (e.g. `4d230c7a` ← trustno1 `202d2853`,
    same patch-id);
  - CPU-only regression tests accompany most changes.
- Negative:
  - "publish immediately without waiting for tests" policy (`docs/agent.md:15`);
  - 8 Clippy/CI fix-up commits and 2 duplicated commit pairs from cross-branch cherry-picks;
  - an unresolved CI abort;
  - two machine freezes;
  - code attributed to original authors who didn't write the adapted diff (§1);
  - dead code (DXR builders);
  - a default-on launcher with a known missing-draw bug.
- Treat every bw claim as `[unverified]` unless this note marks it code-verified.

**Nothing malicious found.**

---

## 9. Merge candidates

Target: our base NV `d4b5d51` (foxhound). This fork's line split from it at upstream `8e79c80e`, so nothing merges with
git. Every item is a hand port.
- **Effort scale:** trivial (self-contained module + 1-2 call sites), rework (same design, hand-merged into NV's
  diverged functions), rewrite (NV lacks the hooks or solved it differently).

**TAKE**

| Item | Commits / files | Why | Effort onto NV | Phase | Conflicts / checks |
|---|---|---|---|---|---|
| Mask-op SCC read as a number = console wave's | `366615a7` (God489): `lower.rs` `mask_sccs` (`:931`, `:1372`), `split_tests.rs` | NVIDIA wave32 correctness ("one half read 5, the other 7"); absent in NV and RDNA4 | rework (NV `lower.rs` wave-size decision differs; port the helper and the `reads_scc` term) | 3 (wave32), gated by check 0.3f | Re-run `VICTORY_HOST_WAVE=32 VICTORY_WAVE_WHY=1 victory translate --warm` before and after; programs move to the console flow, so check LDS budget and `pair_meet` |
| Linked mesh+pixel translation under 32 KiB | `0540ff1b` (Tex), `21340e72` (eIBart0): `pipeline.rs:330-440 translate_linked`, `emit/mod.rs:472`, `container.rs:8` (`MESH_OUTPUT_LIMIT`, `mesh_output_bytes`), `lower.rs` (`KeptOutputs`, `prune_signature`), `pipeline/host.rs` refusal | Missing mesh draws (goal 5). NV refuses these at `nv:lower.rs:5858` | rework (about 800 lines into NV's `emit/mod.rs`, `lower.rs` mesh path and `pipeline/make.rs`; add a persistent cache key) | 3 (missing draws), behind a switch | Count NV's "outputs pass the host's 32 KiB" refusals first (`victory translate --pipelines`). If zero on the user's build, drop it |
| `s_wqm_b32/b64` value lowering; `v_cvt_pknorm_{i16,u16}_f16` | `2ccde7f6`: `lower/alu.rs:809, 961, 2846-2851, 2942, 2991`; tests in `opcode_tests.rs`/`valu_tests.rs` | Translator ops NV lacks (NV has only structure-level s_wqm and `s_quadmask`) | rework-small (NV has no `lower/alu.rs` split) | 1 (translator ops, next to RTX3090's eleboucher ops) | Only if NV's census or translate log refuses these opcodes on the user's build |
| Per-present frame-time CSV | `34ee6d0f`: `frametrace.rs` (151 lines incl. tests), call at `queue.rs:363` | PROFILING gap 6 (machine-readable per-frame log); 1 %/0.1 % lows | trivial (one module + one call in NV's present) | 0.4 | Move the flush off the present thread (it writes there at most once a second) |
| Release resource ledger by destruction guard | `memstat.rs:44-150` (`track`, `report`) | PROFILING gap 4 (VRAM/RAM by owner, release-grade). The `SetPrivateDataInterface` guard needs no bookkeeping at free sites | rework (call `track()` at NV's allocation sites per category) | 0.4 / 5 | Check vkd3d-proton honours `SetPrivateDataInterface` release on destroy `[unverified]`. **Don't** take xmem's 5-second `VirtualQuery` walk under Wine |
| Upstream fixes found via this fork | upstream `77053a0` (f16 RNE, min/max/med3 denormals, discards stay helpers; ai2n `8f69668e` is the community twin); upstream `f3578e38` (#2493, whole-wave f16 inline constants; ai2n `891097c1`); upstream `a1a2077`/`286a00e` if NV's own versions don't cover them | NV still uses `legacyF32ToF16` (`nv:lower.rs:4546, 8544, 10017`); these aren't in the plan's upstream list | hand-port from **upstream**, not from here | 1 (upstream shader fixes row) | NVIDIA's f16 rounding mode under vkd3d-proton is unknown; a WARP/HW differential (fuzzer idea below) would settle it |

**MAYBE**

| Item | Commits / files | Why maybe | Effort | Phase |
|---|---|---|---|---|
| Single-fence card readback prototype | `card.rs:964-1076` (`record_after` prefetch), `:1079-1180` (`finish_back`), `b17fbe58` | Design reference for "coalesced readback" (compare plus copy under one fence; trade bytes for waits). NV's relay fetches per flight | rewrite (NV relay and card steps) | 4 |
| Non-serialising per-list GPU timestamps | `cardmeter.rs` (633 lines), `c94b2c77`, `3309bb7f`, `521e3ac7` | PROFILING gap 3. NV already has per-submission `host/spans.rs` (diag) | rework; first just un-gate NV's spans. Take cardmeter's per-list kinds and the "slots live until list reset" rule | 0.4 |
| Long-frame breakdown | `framelog.rs` (thread user/kernel, page faults, guard faults, pipeline waits, disk) | The pattern for the phase-0 frame log | rework (wire to NV counters) | 0.4 |
| Cross-device VALU fuzzer | `5cedfb91`, `039f30b7`: `emit/fuzz_tests.rs` | Finds numeric divergence between hardware and WARP. Windows-only (no WARP under Proton, `host.rs:1161`) | rework (NV emit API) | 1 (test tooling) |
| Code-built descriptor bounds | `02a99ac2` (`lower.rs:26-32, 8225-8296`) | Possible stability fix (OOB through `Source::Built`); ALU cost | rework | 3, behind a switch, A/B |
| Middle-mip streamed textures | `fa1320d9` (`any_committed`) | NV's `committed()` needs the whole range; partial residency might skip textures | rework | 3 |
| GPU BCPack decode | `ec9861f7`, `bcpack.rs`, `bcpack/*.hlsl` | CPU offload during streaming if DirectStorage decode is a measured hotspot. Unvalidated on hardware; needs `dxcompiler.dll` or precompiled DXIL | rework | 4/5, only after profiling |
| `mimalloc` A/B | `3b084c49` | Trivial feature; effect under Wine unknown | trivial | 4 (A/B only) |
| Retirement shortened under VRAM pressure | `58974d9a` (`host.rs:343-379`) | Lower VRAM on small cards; NV has its own eviction | rework | 5 |
| Sparse-tile growth finding | `shadow.rs:1918-1931` | A hypothesis for the RAM-growth hunt: host copies never freed after the title unmaps | method only | 5 |
| Wave64 policy modes | `b44b4cb0` | Diagnostic A/B of wave routes | rework | 3, optional |

**SKIP**
- **Belobug's architecture and everything tuned to it:** card.rs engine, hoisted clamps, STRETCH, async submit, work
  pool, sparse snapshots, all draw-path micro-optimisations (B4), DIRTY_4K, `fde57e95`, `FLIGHT_HAZARDS`. NV replaced
  this line, and nothing here is measured on NVIDIA.
- **`VICTORY_PORT_GUARD` / `VICTORY_PORT_CBV`** (avatarmanz ports 6/5). RDNA4 found waxy skin (6) and no gain (5).
- **Mesh launcher.** On by default here, with the (X,0,0) zero-group bug. NV batches clamps instead.
- **Ambient stand-in.** NV's `ambient.rs` supersedes and credits it.
- **DXR inline builders.** Dead code.
- **Descriptor-cap work.** NV has its own null-slot clamp.
- **Adapter selection, source-hash cache key, TablePlan, prelude pool.** NV already has them.
- **Exact-byte copy-back** (`c65eee43`). NV has it (upstream #2009).
- **DualSense HID.** NV's is better.
- **Runtime IDxcValidator and per-submission preflight in release builds.** CPU cost and stutter, against goals 5-6.
  Keep NV's offline `--validate` path.
- **gpu-gate, drvwatch, `LAST_OP_FILE`.** Windows dev harness.
- **240 fps pacing default.** NV's `frame_rate.rs` patches the step correctly.
- **`/STACK` 4 MiB.** Decide Wine thread stacks on NV's own evidence (RDNA4 pipeline watch).

**Known cross-fork conflicts:**
- Everything outside `victory-shader` conflicts structurally with NV: different `host.rs`, `shadow.rs`, `watch.rs` and
  `card.rs`.
- Within `victory-shader`, ai2n split ALU lowering into `lower/alu.rs` (`14acd5e9`); NV didn't. Ports must re-home
  functions into NV's single `lower.rs`.
- RDNA4 and RTX3090 carry none of the TAKE items. RTX3090's eleboucher ops are a different op set; check for overlap
  with `2ccde7f6` when porting both.

**Verdict for MERGE-PLAN.md.** This fork is not a source of Linux, NVIDIA-feature or performance work: it has none
measured, and its runtime architecture is the one NV left behind. It should enter the plan in **four small places**:
1. **Phase 0.4 (harness):**
   - port `frametrace.rs` (`VICTORY_FRAMETIME`, trivial);
   - adopt the `memstat.rs` destruction-guard ledger pattern for the per-category RAM/VRAM ledger (rework);
   - un-gate NV's own `host/spans.rs`, using `cardmeter.rs` only as a per-list reference.
2. **Phase 1 (translator ops / upstream fixes):**
   - add `2ccde7f6` (`s_wqm` value op, `v_cvt_pknorm_*16_f16`), conditional on refusals in the user's census;
   - add upstream `77053a0` and #2493 (`f3578e38`) to the upstream list (hand-port from upstream).
3. **Phase 3 (missing draws / wave32):**
   - add God489 `366615a7` under the wave32 bullet;
   - add Tex/eIBart0 `0540ff1b`+`21340e72` (linked mesh/pixel under 32 KiB) as its own bullet, behind a switch;
   - both are rework, both measured by translate refusal counts before and after.
4. **Ground truth / COMPAT-PACKAGE-REVIEW.md:**
   - record that the package's counters and negative results are **foxhound (trustno1 ≈ `8fc22547`) strings**, not
     ai2n code, so its cost ordering applies to our base directly;
   - record that no soft-dirty/PAGEMAP_SCAN helper exists in any ai2n branch;
   - phase 4's coalesced readback can cite `card.rs` PREFETCH as the only existing single-fence prototype.

Nothing else from ai2n should enter the plan.

---

## 10. Open questions

1. **Package provenance.** Did the package author measure trustno1 `8fc22547` via the `upstream/trustno1-pure` ref,
   which is now gone from the remote, or an unpublished local foxhound build? The answer decides whether its 3-4.5 fps
   includes NV changes after 11-27. Ask the user or package author.
2. **The "built and validated" native soft-dirty helper.** It is in no branch or ref (`git ls-remote` shows only 4 heads
   and `pull/1`). Does it exist anywhere public?
3. **How many title mesh shaders does NV refuse for >32 KiB outputs**, and how many would linking recover? (A
   `victory translate --pipelines` count on the user's build.)
4. **Does `366615a7`'s pattern occur in NV-translated programs?** I.e. `s_and_b64 mask, exec` followed by `s_cselect`
   consumed as data in a wave64 program on a 32-lane host. Grep NV's `VICTORY_WAVE_WHY` output, or add a test that runs
   ai2n's `split_tests` case through NV.
5. **Does NV refuse `s_wqm_*` with a non-exec destination, or `v_cvt_pknorm_i16/u16_f16`**, in the user's shader set
   (census)?
6. **NVIDIA f16 conversion rounding.** Does it round to nearest even or toward zero under vkd3d-proton (DXIL
   `legacyF32ToF16` → SPIR-V)? This decides whether upstream `77053a0` changes pixels on NVIDIA.
7. **Does vkd3d-proton release an `ID3D12Object`'s private-data interface on destruction?** `memstat::track` relies on
   it.
8. **The two system freezes on an RTX 5070 Ti Laptop.** Were they driver hangs from the card meter's timestamp queries
   (gpu-gate lists `VICTORY_CARD_METER` as hazardous) or from the WARP/hardware test harness? This matters if
   cardmeter-style timing is ported to NVIDIA.
9. **The 4 MiB vs 1 MiB `/STACK` choice under Wine.** Do vkd3d-proton's or the NVIDIA driver's own threads overflow at
   NV's 1 MiB default? (Relates to RDNA4's pipeline watch.)
10. **Vice-Tay (TaynanGT/Vice-Tay).** It has `docs/rtx5080-16gb.md` and `docs/rtx4070-performance.md` (cited by
    `64454001`) and is not one of our deep dives. It may hold NVIDIA tuning data; not reviewed.

---

## 11. Instrumentation & profiling inventory

All of this is inside `victory.exe` (bw). "diag" means compiled only with `--features diagnostics`.

| Tool | Where (file:line) | Measures | How enabled | Overhead | Wine/Proton |
|---|---|---|---|---|---|
| `tracing` log | `victory-core/src/logging.rs` | everything logged | `VICTORY_LOG`; release logs info+ | low | works |
| 5-second frame-rate line | `victory-gpu/src/host.rs:5370-5446` (`frame()`), counters `SUBMISSION_US`, `PREPARING`, `COPY_BACK`, `BINDLESS_US` | fps, ms/frame, preparing (copies ms/MB, textures ms/MB, bindless plans), GPU wait, copy-back ms/MB, bindless records, draws, dropped without a host pipeline (+ being made), indirect left out; descriptor backlog | always (release) | atomics | works (it is the line the package's "dropped" figures match) |
| Window caption / FPS overlay | `host.rs:5486-5513` (caption thread); `readout.rs:24` | fps, ms, draws | always; `VICTORY_FPS=0` hides the overlay (and uncaps pacing) | caption set on its own thread | works |
| Per-frame breakdown and long frames | `framelog.rs:13-56` (counters), `:168-176` (`on`), `:181-216` (`text`), `:421-470` (`frame`) | per frame: render-thread user/kernel time, present/show, execute, pacing, submissions, preparing, card wait, copies and copy-back MB, cardmeter sync/check/lists, texture refresh, remaps, pipelines made/loaded/waited, DirectStorage reads/MB/worker ms, page and guard faults, process times, draws, dispatches, free RAM, slow-core presents; frames > max(1.5× usual, usual+40 ms) itemised | default on in diag; `VICTORY_FRAME_LOG=1/0` | 4 OS queries per frame (`GetThreadTimes`, `GetProcessTimes`, `K32GetProcessMemoryInfo`, `GlobalMemoryStatusEx`) plus a mutex | works; each query is a wineserver/ntdll call (cheap at 30 fps) `[unverified]`; `GetSystemCpuSetInformation` support in Wine `[unverified]` |
| Per-present CSV | `frametrace.rs:1-90`, call `queue.rs:363` | `frame,at_us,frame_us` for every present | `VICTORY_FRAMETIME=<file>` | about 100 ns per frame, 1 s / 32 KiB flush on the present thread (test asserts <2 µs) | works (Windows path in prefix or `Z:`) |
| Per-list GPU timestamps | `cardmeter.rs:1-15` (design), `:119-127` (`on`), `Kind` `:26-33` | GPU time of our card sync lists, card compare lists, and all other lists, read after the real fence; no extra waits; 8,192 pairs | default on in diag; `VICTORY_CARD_METER=1` in release | 2 timestamps + 1 resolve per list | timestamps via vkd3d-proton `[unverified]`; gpu-gate treats it as "hazardous" |
| Copy statistics | `copystat.rs:1-148` (diag), `VICTORY_COPY_MODE=plain\|none` `:50-56` | submissions, title copies, refreshes vs skipped, runs, queries, moves, unmapped, page faults, **write-watch askings + µs** (`watch.rs:239-244`), MB checked/unchanged, fallbacks, guard faults, texture watch/hash; top 10 ranges with memory type | diag | atomics + one mutex per range | works |
| Card readback stats | `card.rs:108 take_fetch_stats`, logged `host.rs:5420-5431` | fetch waits, wait ms, MB, copies | diag | low | works |
| GPU waits / per-command GPU time | `host.rs:1909-1984` (`timing()`, `log_gpu_waits`, `log_gpu_times`) | GPU wait reasons; GPU ms per command kind | diag; `VICTORY_GPU_TIMING=1` serialises lists | high with timing | works |
| Sampling profiler | `profile.rs:1-15` (diag) | submitting-thread stacks every 1 ms, top functions every 20 s | `VICTORY_PROFILE=<file>` | suspend per sample | symbols as module+rva; heuristic stacks under Wine (as NV/RDNA4) |
| Memory ledger + commit log | `memstat.rs:1-150`; `xmem.rs:1186-1260` | title GPU heaps, buffer copies, host textures (+placed), upload/readback/shared/UAV/texture-heap/tile-heap bytes and counts (destruction-tracked), lists, retired bytes, card refusals, staging, snapshots; process commit and peak, private/mapped/image commit, title vs host private by allocation size | always; `VICTORY_MEMORY_LOG_SECS` (5; 0 off) | atomics; **plus a full `VirtualQuery` walk every 5 s** | walk is costly under Wine (virtual_mutex) `[unverified magnitude]` |
| Driver event watch | `drvwatch.rs:1-80` | Windows System log events from `nvlddmkm`/`amdkmdag`/`igfx`/`Display` (TDRs) | on; `VICTORY_DRIVER_WATCH=0` | event subscription | Windows only; probably a no-op under Wine `[unverified]` |
| Last GPU op file | `preflight.rs:205-230`, call sites `host.rs:813-856`, `pipeline/host.rs:738, 921` | last fence/PSO/execute op, fsynced | `VICTORY_LAST_OP_FILE=<file>` | an fsync per op (heavy) | works |
| DXIL semantic validation | `preflight.rs:166-202`, `pipeline/host.rs:679` | refuses invalid DXIL before PSO | on when dxil.dll is found; `VICTORY_VALIDATE_DXIL=0` | one validator call per PSO, global mutex | skipped (no dxil.dll) |
| Mesh launch line | `launch.rs:131-146` | mesh records launched by the card vs CPU-known counts | always when used | atomics | works |
| Port-CBV / sparse-writes lines | `port_cbv.rs` log, `shadow::sparse_writes_text` (diag) | raw-view CBV use; sparse writes | always / diag | low | works |
| Frame capture | `capture.rs` (diag), `VICTORY_PRESENT_TARGET` `:325-340` | presented frames; show any render target instead | diag | readback | works |
| VALU fuzzer | `emit/fuzz_tests.rs` (`VICTORY_FUZZ_CASES`, `_MODS`, `_OPS`, `_OUT`) | hardware vs WARP ALU differences | ignored test | test only | no WARP under Proton |
| Work-pool bench | `workpool/bench.rs` | copy bandwidth and call overhead by thread count | ignored test | test only | works |
| gpu-gate | `xtask/src/gpu_gate.rs` | which test ran on which adapter, timeouts, quarantine | `cargo xtask gpu-gate` | — | Windows only |

**What it has that our base lacks:**
- the per-present CSV (`frametrace`);
- per-list GPU timing usable in release (`cardmeter`; NV's `CARD_SPANS` is diag and per submission);
- a destruction-tracked resource ledger in release (`memstat::track`);
- a long-frame itemiser (`framelog`).

**What it lacks:**
- no Tracy, ETW, PIX markers or NVML;
- no Wine-side attribution: no counters around `VirtualProtect`, `VirtualQuery`, `GetWriteWatch` or VEH faults beyond
  diag copystat's asking count, and nothing for `NtProtectVirtualMemory` time or guard-lock waits;
- no per-pass GPU timing (per-list only);
- no draws dropped **by reason** in release (diag only: `pipeline::take_drops`, `host.rs:5404, 5468-5475`);
- no compile-stutter histogram;
- no VRAM split of title textures vs our copies vs driver (only DXGI totals plus our counters);
- no benchmark harness.

These are the same gaps `PROFILING.md` lists. This fork closes gap 6 (per-frame log) and partly gaps 3 and 4.
