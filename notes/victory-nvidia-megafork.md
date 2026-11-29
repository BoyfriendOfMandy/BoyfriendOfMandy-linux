# victory-nvidia-megafork — deep-dive notes

Repo: `/home/user/repos/victory-nvidia-megafork` (rorodev6/victory-nvidia-megafork), HEAD `79f36b3b` (2026-11-26 22:49 +0100).
`nv/main` = VIctory-NVIDIA HEAD `d4b5d517` (2026-11-28). All `path:line` refer to this repo's HEAD unless prefixed `nv/main:`.
Tags: `[code-verified file:line]`, `[docs-only]`, `[unverified]`.

## 0. TL;DR

- **What it is:** a snapshot of VIctory-NVIDIA at `6a31e431e7` (2026-11-26 10:50 PST), plus 8 commits made the same evening (6 of them by an OpenAI "Codex" agent). Its own code is small: a pipeline-worker panic guard, a build-time app-local D3D12 Agility SDK 1.620 for Windows 10, `VICTORY_THIN=0` in both launchers, and PowerShell launcher hardening. The rest is docs (README rewrite, `AGENTS.md`, `NVIDIA-TESTING.md`).
- **Key lineage fact:** about 2 h after this base, VIctory-NVIDIA replaced its whole file tree with readmet3xt-lab's "foxhound" tree. Merge `4db42779` keeps the old tree only as its second parent; its tree is identical to the first parent's (`f83f2a38`). **So current `nv/main` code does not descend from the code in this repo.** The two lines split at upstream `934e67fb` (2026-11-23). "1095 commits behind" is mostly foxhound history plus about 150 PR merges.
- **Shared lineage with RDNA4-linux:** this fork has the same history as VIctory-RDNA4-linux. RDNA4's branch point `0a435665` is an ancestor of `6a31e431`, 31 commits back. Current `nv/main` does not contain `0a435665`. Patches from RDNA4-linux should port onto this code with fewer conflicts than onto `nv/main`.
- **Most valuable thing here:** the 31 NVIDIA commits from `0a435665` to `6a31e431` (11-25/26), which are a catalogue of where the frame rate came from on NVIDIA:
  - descriptor-slot fix for NVIDIA's 1,000,000-view heap cap (`descriptor/host.rs:1455`);
  - title patches for half render scale, the title's own upscaler and the watchdog (`victory-loader/src/hooks.rs`);
  - ray walks that end at the root (`VICTORY_BVH_MISS`, `emit/intersect.rs:62`);
  - Series S interface plane compositor (`compose.rs`);
  - fxceless #927 face-network "halves" fix (`emit/halves.rs`);
  - NaN scrub, ambient bounds, wait-once pipelines, intro-video fix;
  - card-side memory compares tuned to 1 MiB/1536 MiB. This lever measured 11 → 21.8 fps [docs-only].
- **Measured:** about 18–22 fps (19.3 in one run) on an RTX 5070 + 9800X3D, Series S profile, 540p internal. Frames are **CPU-bound** (about 34 ms "preparing", 4.6 ms GPU) [docs-only, README:354-357]. The title's own 33.3 ms frame interval is honoured (`frame.rs:43`), so **this snapshot cannot exceed 30 fps**. `nv/main` later added a frame-rate patch (`nv/main:crates/victory-loader/src/frame_rate.rs`).
- **Linux:** the code already has several Wine paths:
  - sections committed whole under Wine (`xmem.rs:656-660`);
  - no blending on integer render targets, which vkd3d-proton refuses (`pipeline/host.rs:125`);
  - a WARP check for Proton (`host.rs:986`);
  - a Wine upload-buffer path (`list.rs:1059`).

  Three things are missing:
  - **Pipeline library under vkd3d-proton.** The library is not created, because an empty slice is passed as a non-null pointer. `nv/main` fixed this in `d9377769`.
  - **Native `d3dcompiler_47`.** Several runtime HLSL passes use `D3DCompile`, including the indirect clamp and the card compare, so a native `d3dcompiler_47` is needed under Wine.
  - **A Linux launcher.** Only PowerShell launchers exist.
- **Agility SDK change:** irrelevant on Linux/Proton (vkd3d-proton is the D3D12 runtime) and harmless there; nothing needs disabling. On Windows it is superseded by `nv/main`'s runtime version-matching Agility code.
- **Panic guard (`b5fc0300`):** already in `nv/main` as `4f5ae578`, so not needed separately.
- **`THIN=0` (`79f36b3b`):** a deliberate trade of speed for correctness, in response to RTX 5060 Ti whiteout reports. `nv/main` kept `THIN=1`, and no whiteout fix was found there.
- **What this fork lacks** (beyond §9): DLSS SR/FG, Streamline, FSR3 FG, a frame-rate uncap, DualSense/DS4 HID input, mouse and keyboard, the F1 menu, the Proton pipeline-library fix, VRAM budget and eviction controls, a p95/p99 frame meter, and Linux docs.

## 1. Identity and lineage

**Base.** `6a31e431e7ea63264a88ac4da443845670e82ed7`, 2026-11-26 10:50:57 -0800, trustno1-coder, "Merge pull request #9 from superboynick/feat/mouse-device". `git merge-base HEAD nv/main` = `6a31e431`. `git rev-list --count HEAD` = 660; `HEAD..nv/main` = 1095.

**The 8 own commits** (`git log nv/main..HEAD`, all 2026-11-26, +0100):

| Commit | Time | Author | Subject |
|---|---|---|---|
| `b5fc0300` | 19:05 | Filip Michalski | Finish failed NVIDIA pipeline jobs after a Rust panic (adapts fxceless/victory-fork#1353, `46da5eec`) |
| `2360d521` | 21:58 | Codex `<codex@openai.com>` | Document NVIDIA profiles and shared AMD validation |
| `7e6c57ed` | 22:07 | rorodev6 | Enable the app-local D3D12 Agility SDK on Windows 10 (adapts rorodev6/victory@bdd68c2, domints fxceless#402) |
| `e2dfa6b6` | 22:07 | Codex | Expand setup, Windows 10 and GPU troubleshooting guides |
| `9e2bd108` | 22:26 | Codex | Handle literal title paths and forward launcher exit codes |
| `4d5e3f41` | 22:26 | Codex | Document agent setup and GPU validation (AGENTS.md) |
| `c4f166b3` | 22:31 | Codex | Use the renamed public Megafork URLs (`-private` repos renamed) |
| `79f36b3b` | 22:49 | Codex | Disable deferred list recording by default on NVIDIA (`VICTORY_THIN=0`) |

Diff vs the base: 24 files, +664/−41 (`git diff --stat nv/main...HEAD`). Of that, about 300 lines are code: xtask agility 233, apps/victory 71, make.rs 32, emit/host.rs 3. The rest is docs and PowerShell.

**Why it was forked** [docs-only, README:3]. It is "experimental Windows compatibility layer… starts from trustno1-coder's NVIDIA tuning and adds the shared pipeline recovery fix and the Windows 10 Direct3D 12 runtime setup". It is a sibling of an AMD megafork (`rorodev6/victory-megafork-amd`). NVIDIA-TESTING.md:21 says the two share ancestor `0a435665`.

**Upstream graph (critical for merging):**

```
upstream Marvisak ... 934e67fb (11-23, ismailchaka1)
   ├── "old NVIDIA" line: 7900XTX "local" history ... 0a435665 (11-25, RDNA4-linux branch point)
   │        └─ 31 commits (NVIDIA work, see table below) ─ 6a31e431 (11-26 10:50 PST) ─┬─ this megafork (+8)
   │                                                                                   └─ 9e7ab9d9, 63957271, b190242f (11-26 17:10–18:11 PST)
   └── "foxhound" line (readmet3xt-lab / codec_d cool_fox) ... 22c6be2e (11-26 19:41 PST)
                                         4db42779 = merge(22c6be2e, b190242f), tree == 22c6be2e's (f83f2a38)
                                                 └─ 208 first-parent commits ─ nv/main d4b5d517 (11-28)
```

- Verified with:
  - `git rev-parse 4db42779^{tree} 22c6be2e^{tree}` (both `f83f2a38`);
  - `git merge-base --is-ancestor 6a31e431 b190242f` (true);
  - `... 0a435665 22c6be2e` (false).
- The `4db42779` message: "This fork's files are now foxhound's with this fork's additions on top. What main held before (CGBJ's renderer with DLSS through the DLSS SDK, the first F1 menu) stays reachable as this merge's second parent."

**What the base pulled in: the 31 commits `0a435665..6a31e431` (all trustno1-coder or PRs to them).** This is the code the README credits.

| Commit | What | Files |
|---|---|---|
| `7997a203` | more dynamic descriptor slots; Series S interface plane (compose, port of fxceless #1189) | compose.rs (new, 244), queue.rs, host.rs |
| `a9632bc8` | `VICTORY_DYNAMIC_SLOTS` on a capped view heap | descriptor/host.rs |
| `afd84de1` | Loader: render scale, own upscaler and watchdog title patches (from vitutu1/victory-perf ← ZigZagBoi1/ScarlettPort) | victory-loader/src/hooks.rs (new, 258), lib.rs, windows.rs |
| `24a479d3` | `VICTORY_BVH_MISS` | emit/intersect.rs |
| `a1849fac` | `scripts/play-nvidia.ps1`, Smooth Motion by default | scripts |
| `77e13a97` | Faces move (fxceless #927, `emit/halves.rs`), ray tracing mostly off (`rt_off_hashes.txt`), intro video fix, NaN scrub, ambient bounds, wait-once | 13+ files |
| `d3cd650c` | per-console/resolution launchers | scripts/play-[SX]-*.ps1 |
| `033be27f` | `VICTORY_ADAPTER`, RTX 5060 Ti results, "Series S 1080p crashes" | host.rs, README |
| `d1fe0bd0`, `c05b44b3`, `fdc8bbc5`, `f110b577` (jeremygold02 PRs #1-#4) | buffer compares submitted after state decay; ambient depth bound only to a matching SRV; buffer compares in GPU timings; paired wave32 shader dir (diag) | host.rs, ambient.rs, draw.rs, shader_cache.rs |
| `b8fcd99b` (LucaruluDev #5) | diag: descriptor view table usage by kind | |
| `cda4987a` / `1b0fd752` / `85a529b6` (Indy2l #6, jeremygold02 #8) | `VICTORY_WINDOWS_BAR_MB` for 16 GB PCs; opt-in, then automatic under 24 GB RAM | play-nvidia.ps1 |
| `2d1dc382` (Indy2l #7) | texture read-backs on a thread of their own; landing timing split | texback.rs, land.rs |
| `12b1d16d` (superboynick #9) | HLE mouse device (camera follows mouse) | gameinput.rs |

**Old-line commits after the base that are in neither this fork nor `nv/main`'s files** (only reachable as `4db42779^2`):
- `5b367589`: gate the filler-twins statistics behind diagnostics (perf: removes a mutex and an O(n) scan per placed-texture lookup).
- `63957271` (11-26 17:56 PST): "CGBJ's renderer, DLSS, an F1 settings menu, frame generation, ray tracing switch". 55 files, +8022/−1279. Contents:
  - codec-d/cool_fox `f4b48ad` renderer;
  - DLSS SR (feature `dlss`, from avatarmanz/VIctory-7900XTX PR 203);
  - Streamline frame generation 2x–6x;
  - `VICTORY_FPS_CAP`;
  - real ray tracing on NVIDIA with `VICTORY_BVH_BUILDER=1`;
  - `residency.rs`, `stretch.rs`, `streamline.rs`, `fg.rs`, `dlss.rs`, `host/menu.rs`.

  Measured "about 15-17 fps without ray tracing, 13-15 with it" on an RTX 5070 with DLSS [docs-only, commit message].
- `b190242f`: README.

**Timeline summary.**
- 11-23: the two lines split at `934e67fb`.
- 11-25: `0a435665`; RDNA4-linux branches here.
- 11-25/26: NVIDIA work.
- 11-26 10:50 PST: `6a31e431`; this fork's base.
- 11-26 10:05–13:49 PST (19:05–22:49 +0100): this fork's 8 commits.
- 11-26 19:41 PST: `nv/main` switches to foxhound.
- 11-27/28: about 200 merges in `nv/main`.

## 2. Architecture as this repo has it

Crate layout and role [code-verified docs/architecture.md:24-38 and each lib.rs header]:

| Crate | Purpose | Key files / types |
|---|---|---|
| `victory-core` | config (`victory.toml`, env overrides), asset-policy guard (`ensure_outside_repo`), logging | `logging.rs:20` `init()` (tracing-subscriber, `VICTORY_LOG`/`RUST_LOG`, info cap without `diagnostics`) |
| `victory-pe` | read-only PE32+/COFF analysis | `image.rs`, `layout.rs` |
| `victory-loader` | prepare a patched copy of the title exe (marked DLL, no entry point/imports/TLS callbacks), `LoadLibraryExW` it, bind imports, run TLS + entry on a thread of the right stack size; crash reporter; title code patches | `lib.rs:1-25`; `windows.rs:59-110` (map + TLS redirect + **hooks**); `hooks.rs` (this fork's NVIDIA title patches); `crash.rs` |
| `victory-hle` | console API surface | `modules/` = `xmem` (physical pages, sections, views), `kernel`, `files` (virtual drives G:/T:), `gameinput` (XInput, keyboard, mouse), `d3d12x` (D3D12.X entry), `dstorage`, `audio`/`apu`/`dsp` (XMA, Opus), `xgamesave`, `xuser`, `xstore`, `net`, ... |
| `victory-gpu` | D3D12.X on host D3D12 (largest crate) | `host.rs` (10,453 lines: `Host`, submission preparation, relay, frame line); `shadow.rs` (host copies of title memory); `watch.rs` (write watch and guards); `descriptor/host.rs` (host heaps, dynamic slots, half views); `draw.rs`; `list.rs` + `list/thin.rs`; `queue.rs` + `queue/behind.rs` (line of submissions); `pipeline.rs` + `pipeline/{make,library,host}.rs`; `texture.rs` + `texture/ahead.rs`; `resource.rs`; `pool.rs`; `land.rs`; `texback.rs`; `inplace.rs`; `compose.rs`; `ambient.rs`; `frame.rs`; `timeline*`; `replay/` |
| `victory-shader` | Xbox DXBC/DXIL with embedded GFX10 code → host DXIL | `ir.rs` (SSA build), `structure.rs` (EXEC removal), `resource.rs` (descriptor tracing), `emit/lower.rs` (13.5k lines), `emit/halves.rs`, `emit/intersect.rs`, `emit/wave.rs`, `emit/bitcode*` (DXIL writer, opt passes), `emit/container.rs` (container hash, so no `dxil.dll` at runtime: `emit/validator.rs:1-3`) |
| `victory-formats` | texture tiling, BCPack decode (`bcpack.rs`, `bcpack-tables.bin`), XMA | |
| `victory-pipeline` | converter trait + content-addressed cache | |
| `victory-game` | title-specific: SGD5 container, build identities (`KNOWN_BUILDS` is empty: `lib.rs:18`) | |
| `apps/victory` | CLI: `inspect`, `census`, `translate`, `shaders` (precompile), `warm`, `run`, `replay` (diag), `config`; this fork adds `agility.rs` | `main.rs:180-233`, `run.rs:39-200` |
| `xtask` | `policy` (asset allowlist), `install-hooks`, this fork's `agility` | |

**End-to-end path** [code-verified `apps/victory/src/run.rs:39-200`]:

1. **CPU and image.** `check_cpu_features()` requires AVX2 (`run.rs:29`). The exe is read and `victory_loader::prepare()` makes a patched copy. Its BLAKE3 is looked up in `victory_game::identify` (no known builds), and the hooks use their own hash prefix `b99f876b74d4a77f` = 1.0.2.1 (`hooks.rs:14`).
2. **Shader cache.** `d3d12x::use_shader_cache(cache/shaders)`.
3. **Load and patch.** `victory_loader::load` writes the copy into `cache/images` and `LoadLibraryExW`s it (`windows.rs:63`). TLS is redirected (`windows.rs:82-85`). Then **this line's title patches** run: `disarm_watchdog` if `VICTORY_NO_WATCHDOG` is set (`windows.rs:88-91`), and `resolution_levers` for `VICTORY_RENDER_SCALE` / `VICTORY_OWN_UPSCALER` (`windows.rs:93-101`).
4. **Title setup.** The manifest (`MicrosoftGame.config`) gives the title id and storage. The `G:` drive is mounted at the exe dir and `T:` under data_dir. The console model is set from `--console` (`run.rs:104-108`). The title's own DLLs are mapped and imports bound: HLE first, then a host pass-through per `HostPolicy`, then title DLLs, then stubs (`docs/architecture.md:42-52`).
5. **Execute.** `--execute` runs `report_crashes`, `log_crashes_to(crashes.log)`, `use_console_timers`, then `spawn_main` (`run.rs:171-195`).
6. **Runtime: graphics.** The title calls D3D12.X through `victory-gpu`, with every packet arriving as a call (`victory-gpu/src/lib.rs:1-7`).
   - Lists are recorded into host lists, or, with `VICTORY_THIN=1`, written down and translated on 8 threads (`list/thin.rs:1-27`).
   - Submissions are prepared on the submitting thread, or on "the line" (`queue/behind.rs:638`).
   - Preparing a submission:
     - title memory pages changed since the last copy are found by write watch and guards (`watch.rs`);
     - host copies are refreshed (`shadow.rs:1-16`);
     - card copies receive what changed;
     - descriptor records are mirrored.
   - After the GPU runs, shader writes are found by a card-side hash compare or a CPU compare, fetched, and landed into title memory (`land.rs`, relay `host.rs:2470`).
7. **Runtime: shaders and pipelines.** Shaders are translated at pipeline creation from the bytes the title passes (`docs/architecture.md:19-22`). Host pipelines are built by workers (`pipeline/make.rs:1-22`, count `make.rs:505`) and kept in a D3D12 pipeline library file (`pipeline/library.rs`).
8. **Present.** Present copies the title's back buffer to a host swap chain. With `VICTORY_COMPOSE=1` the Series S interface plane is laid over it first (`queue.rs:1020`, `compose.rs:126`). Frame pacing follows the title's interval (`frame.rs:43-60`).

## 3. What this fork changes vs its base (one entry per change)

### 3.1 `b5fc0300` — pipeline worker survives a Rust panic

- **Area / files:** `crates/victory-gpu/src/pipeline/make.rs` (+32/−2).
- **Mechanism** [code-verified make.rs:90-108]:
  - `Pending::make` now calls `make_with(build)`.
  - `make_with` wraps the build in `catch_unwind(AssertUnwindSafe(build))` inside `self.made.get_or_init(...)`.
  - A panic logs `"host pipeline build panicked"` with key and shaders, then stores `None` (refused). `None` is the same result an untranslatable pipeline gets.
  - It always `notify_all`s the `DONE` condvar afterwards, so waiters wake.
  - New test `a_panicking_pipeline_is_refused_and_the_worker_continues` (make.rs:587).
- **Why:** before this, a panic in `HostPipeline::new` (translation or creation) killed the worker thread. It also left `made` empty forever, so the draw's waiters spent their whole wait budget every frame and the worker pool shrank.
- **Claimed vs verified:** the claim is defensive recovery, and the code does exactly that. The workspace sets no `panic = "abort"` (Cargo.toml), so unwinding works.
- **Default on?** Yes, unconditional. **Knob:** none.
- **Risk:** low. A panic mid-way through the D3D12 calls could leave partial state, but `HostPipeline` is per-pipeline.
- **In `nv/main`?** **Yes, an equivalent exists:** `4f5ae578` (fxceless, 2026-11-27, "a panicking pipeline build is refused and its worker carries on"), at `nv/main:crates/victory-gpu/src/pipeline/make.rs:25,338-352`.
  - Same structure and comment; the only difference is that the warn omits the key.
  - `nv/main` also wraps THIN recording (`nv/main:crates/victory-gpu/src/list/thin.rs:474`), which this fork lacks.
- **Still needed?** Only if the merged fork is based on this tree. It is the same change.

### 3.2 `7e6c57ed` — app-local D3D12 Agility SDK 1.620 (Windows 10)

- **Area / files:**
  - `apps/victory/build.rs` (new);
  - `apps/victory/src/agility.rs` (new);
  - `apps/victory/src/main.rs` (+2);
  - `xtask/src/agility.rs` (new, 233);
  - `xtask/src/main.rs`, `xtask/Cargo.toml` (adds `flate2`, `sha2`, `tempfile`);
  - `crates/victory-shader/src/emit/host.rs:117-120` (error text);
  - Cargo.lock: 13 new crates.io packages, all standard (adler2, flate2, miniz_oxide, sha2, digest, ...).
- **Mechanism** [code-verified]:
  - **`cargo xtask agility`** (`xtask/src/main.rs:31-48`, `xtask/src/agility.rs:29-56`):
    - downloads `microsoft.direct3d.d3d12.1.620.2.nupkg` from `api.nuget.org` with `curl` (`agility.rs:75-82`);
    - checks SHA-512 against a pinned hex (`agility.rs:19-20`);
    - extracts `build/native/bin/x64/{D3D12Core.dll,d3d12SDKLayers.dll}` with its own zip reader (`agility.rs:108-155`);
    - installs them atomically into `<target>/{debug,release,diag}/D3D12/`;
    - touches `apps/victory/build.rs`'s mtime so Cargo reruns it (`agility.rs:50-54`).
  - **`apps/victory/build.rs`:** only for `windows` + `msvc` + `x86_64` (lines 7-12). If `<OUT_DIR>/../../../D3D12/D3D12Core.dll` exists at build time, it sets `cfg(victory_agility_sdk)` and links `/EXPORT:D3D12SDKVersion,DATA` and `/EXPORT:D3D12SDKPath,DATA` (lines 21-26).
  - **`agility.rs`:** exports `D3D12SDKVersion: u32 = 620` (line 10) and `D3D12SDKPath = ".\\D3D12\\"` (line 22) under that cfg. `victory config` prints the SDK status (`agility.rs:24-41`, `main.rs:252`).
  - Test `version_matches_the_executable` (`xtask/src/agility.rs:228`) ties the nupkg minor version to `SDK_VERSION`.
- **Why:** Windows 10's in-box D3D12 tops out at SM 6.5, and the translated shaders use SM 6.6 with directly indexed heaps (`emit/host.rs:104-121`). The device check refuses below 6.6.
- **Claimed vs verified:**
  - Hash pinning is real. I checked the pinned SHA-512 against NuGet's catalog entry for Microsoft.Direct3D.D3D12 1.620.2 (published 2026-11-09, author Microsoft): `packageHash` base64 `1oP/f1cm…MnNQ==` decodes to exactly the pinned hex [code-verified + externally verified].
  - Authenticode signatures are **not** checked (only the nupkg hash).
  - "In-game validation on Windows 10 is pending" (README:278) [docs-only].
- **Default on?** No. Exports exist only if the DLL was present when the exe was built. **Knob:** `cargo xtask agility [--target-dir]`.
- **Risks:**
  - The SDK is baked in at build time. If `D3D12\D3D12Core.dll` later goes missing, or is replaced with another version, the exe still asks for 620. Windows then refuses D3D12 with `0x887E0003`; `nv/main` documented this failure for mismatched versions (`nv/main:apps/victory/src/main.rs:30-42`). README:276 says "rebuild" for this case.
  - `victory_sm.exe` (Smooth Motion copy) sits in the same folder, so it shares `D3D12\`.
  - Cross-compiling with `--target x86_64-pc-windows-msvc` puts `OUT_DIR` under `target/x86_64-pc-windows-msvc/<profile>`, but the xtask installs to `target/<profile>`, so the cfg is silently off [code-verified build.rs:16-21 vs agility.rs:27,35].
- **In `nv/main`? Superseded by a more robust version** [code-verified `nv/main:apps/victory/build.rs`, `nv/main:apps/victory/src/main.rs:23-200`, `nv/main:apps/victory/src/play.rs:700-835`]:
  - always exports;
  - `/DELAYLOAD:d3d12.dll` so the version set in `main` is the one read;
  - `D3D12SDKVersion` is an `AtomicU32` set at start by `match_d3d12_core()` from the actual DLL's VS_FIXEDFILEINFO, or from System32's `D3D12Core.dll` export (capped at 614);
  - fetches 1.614 at runtime via `scripts/get-d3d12.ps1` (signature plus SHA-256 checked, per `nv/main:README.md:82-88`);
  - **skips everything under Wine** (`nv/main:apps/victory/src/play.rs:761`, `on_wine()` at `nv/main:apps/victory/src/main.rs:144`).
- **Still needed?** No. Take `nv/main`'s approach for Windows 10 users. The megafork's xtask is only useful as a build-time, offline alternative.

**Linux/Proton assessment (asked):**
- Under Proton the D3D12 runtime is vkd3d-proton's `d3d12.dll` plus `d3d12core.dll`. Proton/RDNA4-linux copy them into system32 and set `WINEDLLOVERRIDES=d3d12,d3d12core=n` (`VIctory-RDNA4-linux/scripts/play.sh:92-107`).
- Only Microsoft's own `d3d12.dll` loader reads `D3D12SDKVersion`/`D3D12SDKPath` exports. `nv/main`'s own comment states that vkd3d-proton "never loads Microsoft's D3D12Core.dll" (`nv/main:apps/victory/src/play.rs:756-759`) [docs-only in nv/main; consistent with how vkd3d-proton loads `d3d12core.dll` by name; unverified against vkd3d-proton source here].
- The Agility files sit in a **subfolder** `D3D12\`, which a plain name search for `d3d12core.dll` (app dir, then system32) never looks in.
- **Conclusion:**
  - The change does nothing under Proton and is harmless. It does not have to be disabled.
  - The Linux build should simply not run `cargo xtask agility`. With `cargo xwin --target ...` the cfg would be off anyway (path mismatch above).
  - Never copy Microsoft's `D3D12Core.dll` flat beside `victory.exe`. RDNA4-linux's docs place a rebuilt vkd3d-proton `d3d12core.dll` there (`VIctory-RDNA4-linux/docs/linux-wine.md:14`), and a name clash would break that.
  - The SM 6.6 requirement is met by vkd3d-proton on NVIDIA [unverified: vkd3d-proton reports SM 6.6+ given VK_EXT_mutable_descriptor_type / descriptor-buffer support, which NVIDIA's Linux driver has; `nv/main/docs/linux-proton.md` shows an RTX 5080 on 620.73.04 running past translation, which implies SM ≥6.6 there].

### 3.3 `79f36b3b` — `VICTORY_THIN=0` by default in both launchers

- **Files:** `scripts/play-nvidia.ps1:38-39`, `scripts/play.ps1:20-21` (THIN moved out of the not-`-Safe` branch), README:155-157 and :386.
- **Mechanism:** `VICTORY_THIN` was `1` in the speed set and is now `0`. The code default was already off (`list/thin.rs:56-59`: on only if `=="1"`), so `'0'` equals unset.
- **Why** [docs-only]: "reported whiteout with THIN enabled on RTX 5060 Ti and related blur on RTX 5070 Ti", avatarmanz/VIctory-7900XTX#112 and #62. I did not see those issues; no root cause is in the code.
- **Side effect** [code-verified]:
  - THIN is one of only two things that turn on "the line of submissions": `queue/behind.rs:645-647` requires `VICTORY_ASYNC_SUBMIT=1 || thin::wanted()`.
  - `VICTORY_JOIN_PARTS` is consumed only by the line (`queue/behind.rs:461-465` via `host::joins()` at `host.rs:3080`).
  - With THIN=0 and no `ASYNC_SUBMIT`, **`VICTORY_JOIN_PARTS=8` in both launchers is a no-op**, and submissions are prepared on the title's submitting thread.
  - `VICTORY_UPLOAD_AHEAD` is independent (`texture/ahead.rs:40-47`).
- **Claimed benefit vs verified:** correctness on some RTX 50 cards [docs-only].
- **Measured cost:**
  - 7900 XTX: THIN took frames from 75 to 68 ms (docs/findings.md:41).
  - `nv/main` `b891a9c5`: THIN faster on a 6-core PC, 23.6 vs 21.1 fps warm.
  - `nv/main` `5986a64d`: an RTX 5080 report was faster *without* THIN+JOIN_PARTS (21–28 vs 14 fps). This is mixed evidence.
- **Default on?** Yes (launchers). **Knob:** `-More @{VICTORY_THIN='1'}` (README:157).
- **Risk:** lower fps on CPU-bound PCs. NVIDIA-specific.
- **In `nv/main`?** No; `nv/main` keeps `VICTORY_THIN=1` (`nv/main:apps/victory/src/play.rs:57`, `nv/main:Play-VIctory.cmd:33`).
  - It fixed a *different* THIN artefact (coloured noise baked into clothes) with `VICTORY_THIN_BAKE` (`1586707f`, default 2).
  - `b891a9c5` concluded that the "heads missing" reports came from the first start, not from THIN.
  - No whiteout fix was found (`git log --grep` for whiteout/washed/5060 Ti in nv/main: none relevant).
- **Still needed?** It is a policy decision. For the merged fork: keep THIN as a switch, test it on the RTX 5090 with `nv/main`'s THIN_BAKE fix, and default it on if no whiteout appears. Under vkd3d-proton the whiteout cause (possibly ordering/synchronisation) is unknown; see Open Questions.

### 3.4 `9e2bd108` — literal title paths and exit codes

- **Files:** all 10 `scripts/play-[SX]-*.ps1` (`exit $LASTEXITCODE` appended), `scripts/play-nvidia.ps1`, `scripts/play.ps1`.
- **Mechanism** [code-verified]:
  - Every `Test-Path`, `Get-Content`, `Get-Item`, `Copy-Item`, `Resolve-Path` and `Push-Location` uses `-LiteralPath` (`play-nvidia.ps1:68-69,105-111,119,122`). This handles `[`/`]` in paths, which PowerShell treats as wildcards otherwise.
  - Missing files `exit 1` instead of `return`.
  - The runtime's `$LASTEXITCODE` is captured inside `try` and re-exited after `Pop-Location` (`play-nvidia.ps1:123-129`).
- **Why:** game folders with brackets; CI and agents need real exit codes. AGENTS.md:35 asks for exactly this test.
- **Default on?** Yes. **Risk:** none. Windows-only (PowerShell).
- **In `nv/main`?** `nv/main` no longer has these per-resolution scripts. It has `play-nvidia.ps1`, `play.ps1` and `victory play` (`nv/main:apps/victory/src/play.rs`), and PR #94 (`fix(scripts): launchers exit with the title's failure, not 0`) plus #92 (resolve `-Exe` before changing folder) did the equivalent there. **Not needed** for a Linux launcher.

### 3.5 Doc commits `2360d521`, `e2dfa6b6`, `4d5e3f41`, `c4f166b3`

- **`2360d521`:** creates NVIDIA-TESTING.md (base, benchmarks and references; sharing code with the AMD megafork).
- **`e2dfa6b6`:** README Requirements / How to run / Windows 10 setup / Troubleshooting (+92/−22).
- **`4d5e3f41`:** AGENTS.md, covered in §5.
- **`c4f166b3`:** `-private` repo URLs renamed to public ones.
- Code impact: none. Their content is extracted in §5 and §11.
- One factual inconsistency: README:173 says "Render scale 1.0 on Series S has not been tested", while README:303 and :328 say it crashes at start.

### 3.6 README "Built from many projects" mapped to code (the catalogue of frame-rate sources)

Each item lists: what it does mechanically, where it is, its default, the launcher value, and the measured effect [docs-only unless stated].

1. **Descriptor fix** (README:107-113; `7997a203` + `a9632bc8`). [code-verified]
   - **Problem:**
     - NVIDIA caps a shader-visible CBV/SRV/UAV heap at 1,000,000 views (`PORTABLE_VIEWS`, `descriptor/host.rs:1363`).
     - `probe_view_limit()` creates test heaps and picks a size (`descriptor/host.rs:1397-1435`): 2^22 with raw twins (AMD), else 2^21, else 1,000,000. It then clamps every view index in translated shaders to the null slot (`set_view_heap_limit(views-1)`).
     - On the capped heap, the dynamic slots used for per-draw tables (`DYNAMIC = 1<<18`, `descriptor/host.rs:1447`) come out of the title's own slots.
   - **Fix:**
     - `dynamic_slots()` (`descriptor/host.rs:1455-1481`): when `null < PORTABLE_VIEWS`, take `VICTORY_DYNAMIC_SLOTS` clamped to `[2^18, null/2]`.
     - With the launcher's 524288 on a 1M heap this gives **499,999** slots (the `null/2` clamp binds).
   - **Effect:** refused tables went from 1,100–4,800 per frame to 0–33; draws are no longer dropped, so the picture stops "jumping".
   - **Default:** 2^18 when unset; the launcher sets 524288. Part of correctness, not just speed.
   - **Linux:** the probe adapts to whatever vkd3d-proton's heap limit is [unverified what vkd3d-proton reports on NVIDIA].
2. **Half render scale** (README:72-76; `afd84de1`, `hooks.rs:67-200`). [code-verified]
   - Only for build `b99f876b74d4a77f` (1.0.2.1). Every patch checks the hash and the exact expected bytes (`hooks.rs:204-225`, `VirtualProtect` + `FlushInstructionCache`).
   - `render_scale_patches` (`hooks.rs:107-151`):
     - the own upscaler's minimum-scale immediate at RVA `0x28f1e7e` (2/3) is set to `scale`;
     - its max is made equal to the min (`vmaxss` → `vmovss` at `0x28f1e87`);
     - if FSR is active and the scale is 0.5, 0.4, 1/3 or 0.75, FSR's scale load at `0x28ef6b2` is repointed to a matching read-only constant, and vtable slot 11 is pointed at slot 10's function (`0x6300ba8`).
   - Range 0.2–1.0 (`parse_scale`, `hooks.rs:154-157`).
   - Effect: 6.0 → 7.2 fps at full vs half scale on Series X; GPU 110 → 82–88 ms (README:60-61).
3. **Own upscaler** (README:77-81; `hooks.rs:82-89`). [code-verified]
   - NOPs the `cmovne eax, ecx` at RVA `0x7e9426`, so the upscaler choice stays 6 (own TAA upscaler) instead of FSR.
   - Why: on Series S the title's FSR compute programs "cannot be translated here" [docs-only], so the upscale step drew nothing.
   - Required for scale < 1 on Series S.
   - Launcher sets it to 1. With it on, the FSR patches are skipped (`hooks.rs:185`).
4. **Watchdog patch** (README:121-124; `hooks.rs:27-65`). [code-verified]
   - Two patches: jump over the watchdog call plus fallback fault at `0x2215c27`, and NOP the handler's deliberate `mov [0], imm` at `0x23cf683`.
   - Why: the title kills itself after about 30 one-second ticks without main-thread progress, which slow first frames trigger.
   - Applied only with `VICTORY_NO_WATCHDOG` set (`windows.rs:88`). **The launcher does not set it** (grep: not in scripts).
5. **Ray-walk skip** (README:82-86 and 125-128; `24a479d3`). [code-verified]
   - With `VICTORY_BVH_MISS=1`, the translated ray-intersection code returns `bvh::NONE` children for boxes and `bvh::MISS` for triangles without reading nodes (`emit/intersect.rs:62-68,202-217`). Every walk ends at the root.
   - Included in the shader-cache key (`shader_cache.rs:66`).
   - Effect: avoids a hang and saves "about 10 ms a frame" (README:85); costs bounced light (dark rooms).
   - Needed because the BVH builder is off by default (`pipeline.rs:328-333`, `VICTORY_BVH_BUILDER=1` to allow). README:139-140 says "its 64-lane programs are refused" [docs-only].
6. **Ray tracing mostly off** (README:137-146). [code-verified]
   - `scripts/rt_off_hashes.txt` holds 1,034 comma-separated 16-hex shader hashes (1,000 `CS_RaytracingResolve` + 34 traced-shadow, per the README).
   - `play-nvidia.ps1:67-70` passes them to `VICTORY_SKIP_PIPELINES`.
   - **Diagnostics builds only** (`pipeline.rs:506-523`, `#[cfg(all(windows, feature = "diagnostics"))]`). This is why all measurements are of the `diag` profile.
7. **Series S interface plane, fxceless PR 1189** (README:114-120; `7997a203`). [code-verified]
   - `queue.rs:1015-1048` `second_plane()` reads plane 1 of a present (72-byte plane records) when `VICTORY_COMPOSE=1`.
   - `compose.rs:126-244` records a compute pass into the present's list. It uses an HLSL source `D3DCompile`d at first use (`compose.rs:24-41,62-77`, cs_5_1, embedded root signature). The pass reads game (Load) and UI (bilinear), lerps by UI alpha (or premultiplied with `VICTORY_PLANE_PREMULTIPLIED=1`), and writes an RGBA8 texture that is presented instead.
   - Only RGBA8 formats (`compose.rs:115-117`).
   - Effect: menus, loading screens and subtitles are no longer black on Series S.
   - `nv/main` has its own different compose.rs (pixel shader, `VICTORY_SHADOW_LIFT`, `VICTORY_COMPOSE_NAN`).
8. **Face-network fix, fxceless PR 927** (README:130-135; part of `77e13a97`). [code-verified]
   - `emit/halves.rs:21-148` `read_only_as_halves()` proves that a typed buffer load's result is only read as 16-bit halves (`v_cvt_f32_f16`, `v_fma_mix*` with `op_sel_hi`).
   - Such loads and stores then move the raw 16 bits through an unsigned-format twin view:
     - `half_view()` remaps R16_FLOAT/SINT to R16_UINT (`descriptor/host.rs:3310-3345`);
     - `half_inexact()` reports formats that would not round-trip (`descriptor/host.rs:3356-3378`).
   - `lower.rs:11958-11975` and `12152-12170` handle the d16 paths.
   - Draw tables include the half-view descriptors past their range starts (`draw.rs:3302-3311`), with test `descriptor.rs:1686`.
   - The shader cache stores `half_views` (`shader_cache.rs:316-317`).
   - Effect: faces animate instead of being zero-driven on NVIDIA [docs-only].
   - `nv/main` has no `halves.rs` (it has `integer_view`, `nv/main:crates/victory-shader/src/emit/lower.rs:9014`, from VIctory 4243a96a) → see §10.
9. **ScarlettPort render scale / upscaler / watchdog patches:** items 2-4 above. Provenance per the `hooks.rs:3-4` comment: "copied from vitutu1/victory-perf … which ported it from ZigZagBoi1/ScarlettPort (`runtime/victory`, GPL-3.0-or-later)".
10. **7900XTX threading** (README:14-16, 398-403). All present [code-verified]:
    - **THIN:** list calls are written to a word stream; 8 threads (`VICTORY_THIN_THREADS`, `list/thin.rs:302-303`) translate them. Measured 45–60k list calls per frame at 3.5 µs each, 160–190 ms of CPU per frame (`list/thin.rs:4-18`).
    - **Line of submissions:** `queue/behind.rs:635-648` (`VICTORY_ASYNC_SUBMIT`/THIN). `VICTORY_SUBMIT_DEPTH` 64 (`behind.rs:613-616`), `VICTORY_SUBMIT_FRAMES` 1 (`:621`), `JOIN_PARTS` (`host.rs:3066-3093`).
    - **Landing pool:** `land.rs:1-45`, `VICTORY_LAND` on.
    - **Wide back:** snapshots and compares in about 1 MiB pieces on kept threads (`shadow.rs:1437-1455`, on by default).
    - **Wide refresh / refresh ahead** (`host.rs:7584-7600`).
    - **Pipeline workers:** 2/3 of logical CPUs, 2–16, plus 2 screen workers (`make.rs:490,502-510`).
    - **Heap pass aside** (`host/aside.rs:1-10`).
11. **Write relay** (README:15). [code-verified]
    - `shadow.rs:907-924` and `host.rs:2460-2510`. The copy-back of shader writes runs on its own thread outside the submission lock. Flights land in order. A card-side compare stores its own hash, so each flight flags exactly what changed. Stage 2 (`VICTORY_RELAY=2`, the default when relay is on) waits only for flights that declared the memory read (`host.rs:2476-2487`).
    - Default on (`shadow.rs:923`: unset → on outside tests).
    - The `-Quality` launcher sets stage 1, because stage 2 plus card steps "hand skinned meshes back before they are done" (stretched bodies) (README:164).
12. **Card fills / card steps** (README:15). [code-verified]
    - `host/card_steps.rs:1-83`. Constant-buffer fills (stage 1) and title buffer copies (stage 2) that read memory flights may still write are done by a list of ours on the card, in flight order, instead of on the CPU after waiting.
    - Why: 25–30 ms of a 105 ms frame waiting on skinning passes (`card_steps.rs:17-25`).
    - Off by default; the launcher sets 2; `-Quality` sets 0.
    - Related: `VICTORY_COPIES_IN_PLACE` (on, `host/place.rs:1-10`), `VICTORY_FILL_TITLE` (`host.rs:2808-2815`, off).
13. **Copy queue** (README:16). [code-verified]
    - **Texture first uploads on their own copy queue:** `texture/ahead.rs:1-47` (`VICTORY_UPLOAD_AHEAD`, off by default; launcher 1). At most 96 MB in flight, 16 MB/64 textures per batch (`ahead.rs:33-36`).
    - **Relay fetches on the copy queue:** `VICTORY_RELAY_COPY=1` (`host.rs:2490-2508`). Measured: 48 ms of a 120 ms frame was the landing thread waiting on seven fetches of 94 MB on the draw queue.
14. **Texture read-back** (README:16). [code-verified]
    - `texback.rs:1-40`. Textures of the kinds in `VICTORY_TEXTURE_BACK` (default `256x256f41,256x256f16,64x64f16,128x128f36`, the ocean height and displacement maps) are copied back after their list and re-tiled into title memory, so the CPU physics sample them ("boats float").
    - On by default. Base commit `2d1dc382` moved the writes to a thread of their own.
15. **Memory compares on the card** (README:90-95). [code-verified]
    - `shadow.rs:126-301`. Title buffers ≥ `min` bytes get a two-sided copy:
      - a CPU staging side in RAM;
      - a card side in VRAM;
      - a "before" twin in VRAM for buffers shaders write.
    - After a submission, a compute pass compares each declared range in 64 KiB pieces against "before", and only changed pieces are fetched.
    - Defaults scale with the VRAM budget (`default_card_limits_mb`, `shadow.rs:179-196`):
      - ≤12 GiB: (16, 512) MiB;
      - 12–20 GiB: (4, 2048);
      - ≥20 GiB: (1, budget/4 ≤ 8192).
    - The launcher forces (1, 1536).
    - Effect: CPU copy-back 27 → 10 ms per frame, **11 → 21.8 fps** on the RTX 5070 (README:62-63, 94-95).
    - The compare shader is built with `D3DCompile` (`host.rs:4176-4190`). If that fails: "no host copies in the card's memory" (`host.rs:4171`), and the gain is lost. This matters for Wine.
16. **Smooth Motion** (README:99-103; `play-nvidia.ps1:107-114`).
    - The launcher copies the build to `victory_sm.exe`, refreshed by mtime, so an NVIDIA App per-exe Smooth Motion profile applies.
    - Driver-generated frames only; input still about 20 fps. Windows NVIDIA App only.
    - On Linux the NVIDIA driver has its own Smooth Motion env switch [unverified: `NVPRESENT_ENABLE_SMOOTH_MOTION=1`, 580+ drivers, Vulkan, RTX 40/50]. It would apply to vkd3d-proton's Vulkan swapchain; untested here.
17. **Other base fixes in the README table** (README:162-168). [code-verified]
    - `VICTORY_AMBIENT_AIR` (`ambient.rs:107-117`) and `VICTORY_AMBIENT_MOST` (`ambient.rs:119-129`, default 4, launcher 2): bound the ambient stand-in and fog when there are no rays.
    - `VICTORY_PIPELINE_WAIT_ONCE` (on, `make.rs:270-284`): each pipeline is waited for at most one budget per run (fxceless #1181).
    - `VICTORY_NAN_SCRUB` (`lower.rs:107-110`, `scrub_nan` at `lower.rs:12200-12206`): colours and image stores that are NaN become 0; part of the cache key.
    - The intro video fix (`VICTORY_VIDEO_PLANES`, `texture.rs:1800-1812`, on): linear one-level R8 planes are hashed at every check (fxceless #489).
18. **"Also in, off by default"** (README:175-187). [code-verified]
    - `VICTORY_CONSTANT_MARKS` (`emit/shader.rs:52-54`; fxceless #1216).
    - `VICTORY_TARGET_VARIANTS`: the README says off, but **the code says on unless 0** (`make.rs:187-190`), so the README is wrong.
    - F9 capture (`capture.rs:15,383`, diag).
    - `VICTORY_ADAPTER` (`host.rs:986-1000`).

**Measurement table** (README:57-63), all on RTX 5070 12 GB + Ryzen 7 9800X3D, prologue [docs-only; none reproducible here]:

| Setup | fps | GPU ms/frame |
|---|---|---|
| 7900 XTX fork's settings, Series X | "high, but thousands of draws a frame skipped" | – |
| + descriptor fix, Series X, full scale | 6.0 | 110 |
| same, half scale | 7.2 | 82–88 |
| Series S, half scale, own upscaler, ray walks skipped | 11.0 | 33 |
| + memory compares on the card | 21.8 | about 6 |

- Series X 1080p internal: about 7 fps; 2160p: about 6 fps (README:307-309).
- Series S 540p: 18–22 fps (README:305).
- RTX 5060 Ti 16 GB on PCIe 4.0 x4: 14.9 fps, 50 ms CPU prepare, 5.4 ms GPU, against the 5070's 19.3 fps / 34 ms / 4.6 ms (README:354-357). This shows the **PCIe link is a first-order factor**, because "tens of MB a frame" move both ways.

## 4. Goal-by-goal assessment

### 4.1 Linux / Wine / Proton / vkd3d-proton

**Wine/Proton is required.** The binary is a Windows PE program:
- `rust-toolchain.toml` targets only `x86_64-pc-windows-msvc`;
- the whole runtime is `#[cfg(windows)]`;
- `run.rs:532` bails with "running titles requires Windows" otherwise;
- the loader uses `LoadLibraryExW` on the title image (`windows.rs:63`);
- the GPU layer is host D3D12 via the `windows` crate.

So on Arch it runs under Wine/Proton with vkd3d-proton (D3D12 → Vulkan) and DXVK's dxgi [code-verified].

**Wine-specific code already here** [code-verified]:
- `xmem.rs:37-47` `on_wine()` (ntdll `wine_get_version`).
- `xmem.rs:656-660`: physical-page sections are `SEC_COMMIT` under Wine (sparse file, free until touched; committing a reserved section page by page costs a wineserver round trip each). `commit()` returns early under Wine (`xmem.rs:1672-1674`). `victory_gpu::title_memory_section(..., on_wine())` (`xmem.rs:680`) tells the in-place census.
- `pipeline/host.rs:118-127`: blending off on integer render targets, because vkd3d-proton returns `E_INVALIDARG` and the draws are lost.
- `host.rs:986`: DXGI may return hardware for `EnumWarpAdapter` under Proton; checked.
- `list.rs:1059-1062`: Wine can report a mapped upload buffer's address as `MEM_FREE`, so the host-upload path is used.
- `prepare.rs:98`: Wine always relocates the image (needs relocations).

**Windows-only or at risk under Wine:**
1. **`D3DCompile` (`d3dcompiler_47.dll`) at runtime.** It is used in:
   - `compose.rs:66`;
   - `host.rs:1392-1400` (shared `compile()`, the indirect clamp);
   - `host.rs:4178-4190` (card compare/hash passes);
   - `indirect.rs:316,856` (clamp with `RWByteAddressBuffer` `InterlockedOr`/`InterlockedCompareExchange`, `indirect.rs:150-198`);
   - `inplace.rs`;
   - `host/awake.rs` (CARD_AWAKE loop);
   - `replay/play/merge.rs`.

   RDNA4-linux found that Wine's builtin `d3dcompiler_47` (vkd3d-shader HLSL) "cannot compile the runtime's internal shaders (InterlockedOr on byte buffers...), which leaves the picture black". It ships a native `d3dcompiler_47.dll` with `d3dcompiler_47=n` (`VIctory-RDNA4-linux/scripts/play.sh:99-107`). **The same applies here.** Without it, the card compare (the 11→21.8 fps lever) and the indirect clamp fail.
2. **D3D12 pipeline library.** `pipeline/library.rs:466` calls `CreatePipelineLibrary(&[])` with a Rust empty slice, whose pointer is non-null. vkd3d-proton refuses that, giving "no host pipeline library: pipelines are not kept" (`library.rs:453`). `nv/main` `d9377769` passes a null pointer for empty blobs. **Take it.** Without it there is no cross-run host-pipeline cache; vkd3d-proton's own `VKD3D_SHADER_CACHE_PATH` and NVIDIA's driver cache partly compensate.
3. **Launchers.** All 12 are PowerShell (`play-nvidia.ps1` also uses `Get-CimInstance` for RAM, line 94). A Linux launcher must:
   - set the env vars itself;
   - run `victory.exe run <exe> --execute --console series-s` from the repo root (`victory.toml` is looked up there, `play-nvidia.ps1:122`);
   - skip the `victory_sm.exe` trick.
4. **Smooth Motion** (NVIDIA App), **TDR registry read** (`tdr.rs`, harmless), and **DRED/debug layer** (diag; vkd3d-proton uses `VKD3D_CONFIG=breadcrumbs` instead) are all Windows-specific.
5. **`D3D12_HEAP_TYPE_GPU_UPLOAD`** (`VICTORY_WINDOWS_BAR_MB`, `VICTORY_SEND_BAR`) is feature-checked (`host.rs:9289-9321`, `OPTIONS16.GPUUploadHeapSupported`), so it falls back safely [code-verified]. Whether vkd3d-proton on NVIDIA with ReBAR reports it is [unverified].
6. **`OpenExistingHeapFromAddress/FileMapping`** (`inplace.rs:9-35`): off by default (`VICTORY_INPLACE` 0, `inplace.rs:84-87`). RDNA4-linux needed Wine and vkd3d-proton patches for file-mapping heaps. Not needed for the default path.
7. **Placeholder views** (`MapViewOfFile3`/`UnmapViewOfFile2` with `MEM_PRESERVE_PLACEHOLDER`, `xmem.rs:21,1404,1624`): rely on Wine's VirtualAlloc2 family [unverified here; RDNA4-linux's notes are authoritative].

**Build from Linux:** not documented in this repo. `nv/main:docs/linux-proton.md` shows `cargo xwin build --release --locked -p victory --target x86_64-pc-windows-msvc` working for the nv/main tree with umu-launcher and Proton Experimental 11.0-20261123b (vkd3d-proton 3.2.0) on an RTX 5080 with NVIDIA 620.73.04. The same toolchain should work for this tree, which uses the same `windows` crate and toolchain [unverified for this tree].

**Proton notes from nv/main** [docs-only]:
- proton-cachyos with vkd3d-proton 3.1.0 crashed inside `libnvidia-gpucomp` (illegal instruction) on two compute shaders (`4e296b1885c37b29`, `8bb272e763f76148`).
- Proton Experimental with vkd3d-proton 3.2.0 did not crash.
- So pin Proton Experimental or a vkd3d-proton ≥ 3.2.0.

### 4.2 NVIDIA RTX 30/40/50 specifics

- **Descriptor heap cap** (1M views), handled by the dynamic-slot split (§3.6 item 1). Raw twins (`VICTORY_RAW_VIEWS`) need 2^22 views, so they are **never on NVIDIA** (`descriptor/host.rs:1376-1383,1410-1413`).
- **Wave32 hosts:** wave64 console programs are emitted as two host waves of 32. Cross-lane code stays in 32-lane halves (`host.rs:919` comment; `emit/wave.rs`; cache-keyed switches `VICTORY_WAVE_*`).
- **Group barriers:** "NVIDIA's wait is for every thread: the group stands until Windows resets the card", so `VICTORY_GROUP_SYNC` exists (`emit/mod.rs:166-180`).
- **No DLSS, no Reflex, no Streamline, no NVAPI** in this tree (grep: none). `nv/main` has DLSS SR via the title's FidelityFX dispatch, DLSS FG/MFG, FSR3 FG, and an MFG Unlocker for RTX 20/30 (see §9).
- **Ampere TDR:** no specific workaround. `tdr.rs` only reads and logs `TdrLevel`/`TdrDelay`. The watchdog title patch is opt-in. Pipelines are built off-thread with the screen-pass budget kept below the title's 30 s watchdog (`make.rs:157-165`).
- **RTX 50 reports:** whiteout with THIN on a 5060 Ti and blur on a 5070 Ti (§3.3); Series S 1080p crash also on an RTX 2080 [docs-only].
- **Smooth Motion:** RTX 40/50 only (driver feature) [docs-only/README].
- **RTX 5090 implications at this snapshot:**
  - Card-buffer defaults for a ≥20 GiB budget allow up to budget/4 ≈ 7.6 GiB of card copies (plus "before" twins). The launcher's 1536 MiB caps that.
  - The texture queue may fill to 90% of the budget (§4.6).
  - GPU time will be tiny: the frame is CPU- and PCIe-bound.

### 4.3 Input & controller

[code-verified `crates/victory-hle/src/modules/gameinput.rs:1-5,1243-1330`]
- `gameinput.dll` is HLE'd.
  - Gamepads come from **XInput slots 0–3** (`XInputGetState`, `gameinput.rs:1251`).
  - With no pad connected, the keyboard drives a stand-in pad (`FALLBACK_BUTTONS`).
  - The keyboard is its own device (`GetAsyncKeyState` over VK 0x08–0xFE while focused).
  - A mouse device came from base commit `12b1d16d`; `VICTORY_GAMEPAD_MOUSE=0` disables it.
- `DeviceInfo.vendor/product` are left 0 (`gameinput.rs:226-245`), so the title cannot tell the pad type and will show Xbox prompts.
- **DualSense:** no HID path here. Under Wine/Proton, Wine's `xinput1_4` plus winebus (SDL/hidraw) presents a DualSense as an XInput pad, and so does Steam Input. **That is the zero-code path on Arch** [unverified on this tree, but no special requirement in code: plain XInput].
- `nv/main` added a native HID reader for DS4/DualSense/Edge (`nv/main:crates/victory-hle/src/modules/gameinput/playstation.rs`; `VICTORY_DUALSENSE`, rumble, USB/BT CRC) and MnK (`mnk.rs`, `bindings.ini`). Neither has PlayStation prompt logic (grep for prompt/glyph: none).
- PlayStation glyphs would need title-side hooks. Whether the Xbox build even ships PS glyph assets is unknown (§10).

### 4.4 Shaders & pipelines

**Translator** [code-verified `docs/architecture.md:56-72`]:
- SSA from GFX10 code;
- structurisation that removes EXEC;
- descriptor tracing (waterfall loops become non-uniform heap indexing);
- DXIL bitcode emitted directly with our own container hash, so no `dxcompiler`/`dxil.dll` at runtime (`emit/validator.rs:1-3`). Good for vkd3d-proton, which consumes DXIL through dxil-spirv.
- Clean-up passes are selected by `VICTORY_SHADER_OPT` (default 63; `emit/mod.rs:205-223`).

**Correctness fixes specific to this line:**
- halves face fix (§3.6 item 8);
- NaN scrub (`lower.rs:12200`);
- BVH_MISS;
- `VICTORY_HELPER_OWN` (on);
- the ambient stand-in for missing rays (`ambient.rs:1-40`; launcher `VICTORY_AMBIENT=0.8` = 0.8 of a frame-derived estimate);
- `VICTORY_TARGET_VARIANTS` (on: a pipeline is made again for the RT formats bound).

**Missing draws** [code-verified]:
- Draws whose pipeline is not ready are dropped once the per-frame wait budget is spent (`make.rs:10-14`): default 500 ms (`make.rs:146-157`), launcher 10,000 ms, screen passes 10 s (`make.rs:160-165`).
- `VICTORY_PIPELINE_WAIT_ONCE` limits a stuck pipeline to one budget per run.
- Diag builds log "dropped N/frame without a host pipeline: <why>" (`host.rs:8835-8840`).
- The ray-tracing resolve shaders are skipped deliberately (1,034 hashes, diag only).

**Compile stutter controls** [code-verified]:
- workers at 2/3 of logical CPUs, capped 2–16 (`make.rs:505-510`), plus 2 screen workers (`make.rs:490`);
- the translated-shader disk cache keyed by translator BLAKE3, settings and host (`shader_cache.rs:1-16,40-100`; the translator hash includes Cargo.lock: `victory-gpu/build.rs:23-28`);
- the D3D12 pipeline library file `host-pipelines.bin`, mapped rather than read (1.35 GB of RAM saved), with its handle kept open to avoid zero pages (`pipeline/library.rs:1-50,436-500`);
- early pipelines `early-pipelines.txt`: pipelines a run drew with are started at creation in the next run (`library.rs:10-13`);
- slow pipelines (≥1000 ms) are noted and remembered (`library.rs:705,723-741`);
- CLI `victory shaders <archives>` (precompile) and `victory warm --used` (README:372-375).
- First-sight hitches remain [docs-only README:388].

**Panic recovery:** `b5fc0300` (§3.1).

### 4.5 Performance (this snapshot)

**Measured** (§3.6 table) [docs-only]:
- Default launcher (Series S, 540p internal, own upscaler, BVH_MISS, card compares, THIN off since `79f36b3b`): **18–22 fps** in prologue interiors and **24–31** in lighter places (README:209), on RTX 5070 + 9800X3D, `diag` build, Windows 11, 64 GB.
- `-Quality`: about 13 fps (play-nvidia.ps1:6).
- Series X: 6–7 fps.
- No measurement exists with `THIN=0`. The 18–22 figure is "the upstream speed preset", which **had THIN=1** (README:155-156). So the current default is **unmeasured and probably slower**.

**Where frame time goes:**
- RTX 5070: about 34 ms CPU "preparing" against 4.6 ms GPU (README:354-357, 316-319: "the frame time is mostly the CPU preparing the GPU's work").
- 7900 XTX (docs/findings.md:9-24), 55 ms frame on the water:
  - submitting thread 48 ms:
    - list steps 18 (host-copy refreshes 10);
    - card steps 7;
    - descriptor records 6;
    - write watch 5;
    - card copies 4;
    - bytes under shader writes 4;
  - card 41 ms;
  - list calls 36k per frame, 230 ms of work over 8 threads;
  - landing 16 MB per frame.
- **CPU-bound by one thread** (the submitting thread), plus the PCIe bus (5060 Ti x4 result).
- On an RTX 5090 + PCIe 5.0 x16 the GPU share shrinks further. The ceiling is the submit thread and the title's **30 fps frame interval**: `frame.rs:43-60` `set_interval` honours the title's `SetFrameIntervalX` (33,333 µs), and there is no override in this tree. `nv/main` `frame_rate.rs` documents the title's 30 Hz pacing and min-step logic.

**Threads:**
- the title's own (5 recording threads);
- THIN 8 (off);
- the line (off with THIN=0);
- relay landing thread plus `land` pool;
- wide-back pool;
- pipeline workers 2–16 plus 2;
- mapping threads (launcher 1);
- texture read-back thread;
- CARD_AWAKE GPU loop;
- caption thread (`host.rs:8858-8870`);
- DirectStorage workers (24, per `xmem.rs` comments).

`cores.rs` keeps our threads on fast cores (hybrid CPUs; from fxceless `framelog.rs` 0b0074e0).

**Every performance lever in `play-nvidia.ps1`** (code default → launcher; mechanism; evidence):

| Env | Code default | Launcher | Mechanism (file:line) | Evidence [docs-only unless noted] |
|---|---|---|---|---|
| `--console series-s` | X | S | the title picks the Series S profile: 1080p game plane, S LOD/budgets (`run.rs:104`) | 11 fps vs 6–7 X |
| `VICTORY_RENDER_SCALE` | unset | 0.5 (or `-Resolution`/1080 or 2160) | §3.6 item 2 | 6.0 → 7.2 X |
| `VICTORY_OWN_UPSCALER` | off | 1 | §3.6 item 3 | needed on S below 1.0 |
| `VICTORY_BVH_MISS` | off | 1 | §3.6 item 5 | about 10 ms/frame |
| `VICTORY_SKIP_PIPELINES` | none | 1,034 RT hashes (diag) | §3.6 item 6 | picture (white haze) |
| `VICTORY_CARD_BUFFERS_MIN_MB/_MB` | VRAM-scaled | 1 / 1536 | §3.6 item 15 | 11 → 21.8 fps |
| `VICTORY_DYNAMIC_SLOTS` | 2^18 | 524288 (→499,999) | §3.6 item 1 | 0–33 vs 1,100–4,800 refused tables |
| `VICTORY_THIN` | off | 0 | `list/thin.rs:1-27,45-59` | 75 → 68 ms (XTX) when on |
| `VICTORY_JOIN_PARTS` | 1 | 8 | `host.rs:3066-3093` (no-op without the line) | 51.4 vs 54.8 ms thread (with line) |
| `VICTORY_UPLOAD_AHEAD` | off | 1 | `texture/ahead.rs:1-47` | black/grey slots for 1–2 frames avoided |
| `VICTORY_RELAY` | 2 (on) | 2; Quality 1 | `shadow.rs:907-924`, `host.rs:2476-2487` | walls drawn; Quality costs about 7 fps |
| `VICTORY_CARD_STEPS` | 0 | 2; Quality 0 | `card_steps.rs:9-83` | 25–30 ms of 105 ms waits removed |
| `VICTORY_TEXTURE_NO_WAIT` | off | 1; Quality 0 | `texture.rs:363-390` (kernel read if remap lock held; 0.6 vs 0.3 ms/MB) | frames with 300–3,708 ms texture waits |
| `VICTORY_WIDE_BACK` | on | 1 | `shadow.rs:1437-1455` | 51 ms snapshots + 35 ms compares on one thread before |
| `VICTORY_CARD_REHASH_RUNS` | off | 1 | `host.rs:2140-2155` | 514 passes/frame → runs |
| `VICTORY_JOIN_COPIES` | off | 1 | `host.rs:3745-3766` | 14,042 kernel calls/frame (19 ms) |
| `VICTORY_INDIRECT_WINDOW` | off | 1 | `draw.rs:195-221` | 5,068 clamps/frame one at a time before |
| `VICTORY_INDIRECT_BATCH` | 1 | 2 | `draw.rs:226-257` | replay 84.6 → 75.3/77.7 ms |
| `VICTORY_RELAY_COPY` | off | 1 | `host.rs:2490-2508` | 48 ms of 120 ms waiting |
| `VICTORY_MAP_THREADS` | 8 | 1 | `xmem.rs:1285-1330` | 16 threads: 260 vs 125 ms/frame in the dorm |
| `VICTORY_TITLE_PRIORITIES` | remap idle→below normal | 0 (as the title sets) | `kernel.rs:409-436` | stream loads 1.1 s late on average with remap off (stream-3) |
| `VICTORY_CARD_AWAKE` | off | 1 | `host/awake.rs:1-80` (a compute loop keeps clocks up while submissions flow) | captured frame 38–40 vs 30 ms |
| `VICTORY_SHOW_AFTER` | off | 1 | `descriptor/host.rs:281-291` | device-loss avoidance |
| `VICTORY_PIPELINE_WAIT_MS` | 500 | 10000 | `make.rs:146-157` | no missing draws; hitch on first sight |
| `VICTORY_D3D12_DRED` | off | light (diag) | `host.rs:1697-1725` | crash diagnosis, small cost |
| `VICTORY_COMPOSE` | off | 1 | `compose.rs` | UI visible on S |
| `VICTORY_NAN_SCRUB`, `VICTORY_AMBIENT*` | off/4 | 1, 0.8, 1.5, 2 | `lower.rs:12200`, `ambient.rs` | picture fixes |
| `VICTORY_WINDOWS_BAR_MB` | 0 | 3072 if RAM <24 GB | `shadow.rs:474-490` (windows in GPU-UPLOAD VRAM) | card 26 vs 29 ms, frame 32 vs 36 |

**Levers present but not used by the launcher** [code-verified]:
- `VICTORY_ASYNC_SUBMIT=1`: turns on the line without THIN, which brings back `JOIN_PARTS`. `nv/main` `5986a64d` notes frame generation needs the line. **Best first experiment.**
- `VICTORY_CARD_WINDOWS_MB` (`shadow.rs:448-452`, 0): window copies in VRAM. Windows are about 2/3 of shared memory (3,552 MB of 5,400 in run 104).
- `VICTORY_CARD_BUFFERS_MIN_KB=64` (`shadow.rs:236-247`; findings "not measured").
- `VICTORY_CARD_ALL` (`shadow.rs:367-370`).
- `VICTORY_SEND_BAR` (`host/send.rs:133-136`; loss while CPU-bound).
- `VICTORY_KEEP_SNAPSHOTS` (`shadow.rs:2510-2527`; saves 1,050 MB/frame of copying, unsafe).
- `VICTORY_INPLACE=1/2` (`inplace.rs:61-87`; zero-copy title memory, locks pages).
- `VICTORY_LATE_WAIT` (`host.rs:2380-2386`).
- `VICTORY_FILL_TITLE` (`host.rs:2808`).
- `VICTORY_PIPELINE_WORKERS` (`make.rs:513-520`).
- `VICTORY_SCREEN_WAIT_MS`.
- `VICTORY_SUBMIT_DEPTH`/`FRAMES`.
- `VICTORY_THIN_THREADS`.

**Bottom line for goal 6** (≥30 minimum): this snapshot is CPU-capped at about 20 fps (5070/9800X3D) and frame-interval-capped at 30. A 5090 does not change the CPU side. Reaching 30+ needs:
- the line back (THIN or ASYNC_SUBMIT);
- the frame-interval patch from `nv/main`;
- `nv/main`'s submit-thread work (#1093 `victory-submit` on a dedicated core / V-Cache CCD0, #1392, #1400, #1134, `f1edd663` "submitting thread's work");
- DLSS SR at a low internal resolution (nv/main `#68`/`#1299`: own temporal pass instead of FSR4 measured 28.5 → 30.9 fps in the prologue cell) [docs-only].

### 4.6 Memory: VRAM & RAM (this snapshot)

**Model** [code-verified]. Title memory is ordinary CPU memory owned by the title.
- **Physical-page sections:** the title asks for 6.1 GiB at once (`xmem.rs:648-651`).
  - SEC_RESERVE plus per-view commit on Windows; SEC_COMMIT under Wine (sparse until touched).
  - Every host-side structure duplicates parts of this.
- **Host copies of title buffers** (`shadow.rs:26-125`): a host buffer the size of the title buffer, persistent from first use.
  - Small buffers: one side, in system memory the GPU reads over PCIe (counts as **shared GPU memory**).
  - Big buffers (≥ min, `card_limits`): **three** allocations:
    - CPU staging side (RAM);
    - card side (VRAM);
    - for buffers shaders write, a "before" twin (VRAM). "A copy shaders write takes its size twice" (`shadow.rs:209-211`).
  - Totals are counted in `CARD_BYTES` (`shadow.rs:248`).
- **Windows** (`shadow.rs:448-530`): copies of title memory outside buffers, in 4 MiB windows.
  - Run 104 had 861 windows, 3,552 MB of the 5,400 MB of shared memory.
  - Idle windows are let go (`used` field, `let_go_idle`).
- **Snapshots** (pre-submission bytes, used to detect shader writes):
  - pool of 8 buffers (`VICTORY_SNAPSHOT_POOL`, `shadow.rs:1279-1290`);
  - kept snapshots capped at 256 MB (`VICTORY_KEEP_SNAPSHOTS_MB`, `shadow.rs:2534-2540`; 768 MB ran a PC out of memory in 27 s).
- **Textures:**
  - host copies are made lazily on first use (`VICTORY_LAZY_TEXTURES`, `resource.rs:1485-1488`);
  - texture blocks come from a pool (`pool.rs`; pieces reused after 2.5 s, `pool.rs:58`; 12 ripe blocks made ahead);
  - idle VRAM textures go after a pressure-scaled timeout (`VICTORY_TEXTURE_KEEP`, `host.rs:165-176`; 88,000 textures / 31 GB went after 5 s with 7 GB free in one session);
  - unnamed copies are swept (`VICTORY_TEXTURE_SWEEP`, `resource.rs:2005-2020`; 18,639 placed textures / 2.5 GB leaked before);
  - slots whose memory is unmapped are nulled after `VICTORY_TEXTURE_AWAY_MS` (`descriptor/host.rs:2096-2110`).
- **Textures picked by index** (heap textures, `draw.rs:2128-2145`):
  - made "always up to the floor" = min(2 GiB, budget/4) (`resource.rs:1655-1666`);
  - then while process VRAM use (plus room kept for buffer copies and render targets) is **below 90% of the OS budget** (`resource.rs:1676-1706`; `VICTORY_TEXTURE_ROOM_PERCENT` 50–97, `resource.rs:1758-1775`);
  - **`VICTORY_TEXTURE_BUDGET_MB` replaces that with a hard byte cap** (`resource.rs:1680-1689`).
  - On a 32 GB RTX 5090 the default policy will fill toward about 27–29 GB.
- **Render-target reserve:** `VICTORY_CARD_ROOM_FOR_TARGETS_MB` 3,072 (`resource.rs:1707-1735`). Targets measured at 2.3–3.1 GB in the world.
- **`VICTORY_KEEP_FREED`** (on, `host.rs:345-363`): freed card memory is *kept* below 85% of the budget. This protects against page faults from out-of-bounds reads, which caused device losses, at the cost of footprint.
- **Lists:**
  - host lists reused (`VICTORY_LIST_POOL`, `list.rs:240-243`);
  - 4 MiB scratch chunks shared (`VICTORY_SCRATCH_POOL`, `host.rs:1885-1897`; before, about 57 upload buffers of 4 MiB were made per frame).
- **Pipeline library:** a mapped file, trimmed after 10 s without loads (`VICTORY_LIBRARY_TRIM`, `library.rs:363-376`; 1.3–1.5 GB otherwise resident).
- **Residency:** `VICTORY_WAIT_RESIDENT` (on, `host.rs:205-216`) makes new memory resident before use.

**Measured numbers** [docs-only]:
- 7900 XTX, Series X, 64 GB: **40–46 GB private**: list allocators 9 GB, windows 7 GB, uploads 4 GB (docs/findings.md:91).
- 16 GB PC + RTX 3060: shared GPU memory hit its limit about 1 minute into the world, `0x8007000E` then a driver fault. The launcher's `VICTORY_WINDOWS_BAR_MB=3072` for <24 GB RAM was the fix (PR #6; README:333-342, play-nvidia.ps1:88-99).
- The 7900XTX fork's run 189: 94 of 95 card buffer copies made within 2 s at world load; 87 MB kept of a 1,024 MB limit (`shadow.rs:265-281`).
- No VRAM peak is recorded for the RTX 5070 runs.

**Growth over time / leaks** [code-verified doc-comments]: the comments themselves record fixed leaks (placed textures never released; snapshots fresh from the kernel each submission; per-copy upload buffers). No open leak is documented in this snapshot. `nv/main` later added "long-session memory" work (`64d4931b`) and an allocator trim → see §9.

**Levers to cut usage at this snapshot (for goal 7):**

| Lever | Effect | Cost |
|---|---|---|
| `VICTORY_TEXTURE_BUDGET_MB=<n>` | hard cap on heap-texture copies (the biggest VRAM consumer on big cards) | late or blurry textures if too low |
| `VICTORY_TEXTURE_ROOM_PERCENT=50..` | soft cap as % of budget | same |
| `VICTORY_CARD_BUFFERS_MB` (launcher 1536) | VRAM of card copies (×2 for written ones) | lower: more CPU compares (fps); 1536 is a good balance |
| `VICTORY_CARD_BUFFERS_MIN_MB` | which buffers go to VRAM | raising it saves VRAM, costs bus traffic |
| `VICTORY_CARD_ROOM_FOR_TARGETS_MB` | reserve, not usage | lower means more room for textures |
| `VICTORY_KEEP_FREED=0` | gives freed VRAM back | device-loss risk (`host.rs:345-360`) |
| `VICTORY_TEXTURE_KEEP=0` | 5 s idle timeout instead of pressure-scaled | more re-uploads |
| `VICTORY_WINDOWS_BAR_MB` | moves windows from shared RAM to BAR VRAM | VRAM up, RAM/shared down |
| `VICTORY_CARD_WINDOWS_MB` | window copies to VRAM; the CPU side remains | VRAM up, nothing saved in RAM |
| `VICTORY_LIBRARY_TRIM` (on) | drops pipeline-library pages | none |
| `VICTORY_KEEP_SNAPSHOTS_MB` (256) | keep low | — |
| `VICTORY_SNAPSHOT_POOL` (8) | more pooled snapshots means less churn, more RAM | — |
| Series S profile plus a lower render scale | smaller title-side budgets and targets | picture |

**Missing at this snapshot** (gained in `nv/main`):
- a global VRAM budget override (`VICTORY_VRAM_BUDGET_MB`, `nv/main:crates/victory-gpu/src/host.rs:873`);
- slot eviction (`VICTORY_SLOT_EVICT*`, `nv/main:crates/victory-gpu/src/resource.rs:2837`) and sampled-mark eviction (#1074/#1145);
- an upload buffer pool (`VICTORY_UPLOAD_POOL_MB`, 1024; 19,324 shared buffers and 9.3 s of waits in 5 minutes before);
- upload/shared buffers cut from blocks (#991);
- copy-source pool (#57);
- allocator trim (`VICTORY_ALLOCATOR_TRIM`);
- the render-target reserve sized by peak, not a flat 3 GiB (#76);
- the library not saved mid-burst (#81);
- 8 GB GPU fixes (#1179);
- `docs/windows-memory.md`.

## 5. Config knobs & env vars

**Launcher-set values** are in §4.5's table. The table below covers the rest that matter for the goal.

| Name | Default | Effect | Recommended for our goal |
|---|---|---|---|
| `VICTORY_CONFIG`, `VICTORY_GAME_DIR`, `VICTORY_CACHE_DIR`, `VICTORY_DATA_DIR` | `victory.toml`; `%LOCALAPPDATA%\victory\{cache,data}` | paths; must be outside the repo (`victory.example.toml:1-21`). The launcher keeps these four and clears all other `VICTORY_*` (`play-nvidia.ps1:116-118`) | set explicitly in the Linux launcher |
| `VICTORY_LOG` / `RUST_LOG` | info | tracing filter (`logging.rs:21`); debug/trace only in `diagnostics` builds | `info` |
| `VICTORY_NO_WATCHDOG` | unset | title watchdog patch (1.0.2.1) | set it while first frames are slow |
| `VICTORY_RENDER_SCALE` | unset | 0.2–1.0 | 0.5–0.667 on S |
| `VICTORY_OWN_UPSCALER` | off | TAA upscaler instead of FSR | 1 (until DLSS is ported) |
| `VICTORY_BVH_MISS` / `VICTORY_BVH_BUILDER` | off / off | ray walks / BVH builder | MISS=1 on this tree |
| `VICTORY_DYNAMIC_SLOTS` | 2^18 | dynamic descriptor slots on a capped heap | 524288 |
| `VICTORY_COMPOSE`, `VICTORY_PLANE_PREMULTIPLIED` | off, off | Series S UI plane | 1, 0 |
| `VICTORY_THIN`, `VICTORY_THIN_THREADS` | off, 8 | deferred list translation | test 1 on the 5090 |
| `VICTORY_ASYNC_SUBMIT` | off | line of submissions | test 1 |
| `VICTORY_JOIN_PARTS` / `VICTORY_JOIN_LISTS` | 1 / 48 | join parts in the line | 8 (only with the line) |
| `VICTORY_SUBMIT_DEPTH` / `VICTORY_SUBMIT_FRAMES` | 64 / 1 | line depth | default |
| `VICTORY_RELAY`, `VICTORY_CARD_STEPS`, `VICTORY_TEXTURE_NO_WAIT` | 2, 0, 0 | speed vs correctness trio | 2/2/1 speed; 1/0/0 quality |
| `VICTORY_CARD_BUFFERS[_MIN_MB/_MB/_MIN_KB]`, `VICTORY_CARD_ALL` | on, VRAM-scaled | card copies | 1 / 1536 |
| `VICTORY_TEXTURE_BUDGET_MB`, `VICTORY_TEXTURE_ROOM_PERCENT` | none, 90 | heap-texture VRAM cap | set a cap (for example 6144–8192) for the lowest-VRAM goal |
| `VICTORY_WINDOWS_BAR_MB`, `VICTORY_CARD_WINDOWS_MB`, `VICTORY_SEND_BAR` | 0, 0, off | windows/sends in VRAM | BAR only if shared memory is the limit |
| `VICTORY_PIPELINE_WAIT_MS`, `VICTORY_SCREEN_WAIT_MS`, `VICTORY_PIPELINE_WAIT_ONCE`, `VICTORY_PIPELINE_WORKERS` | 500, 10000, on, 2/3 of CPUs | pipeline waits/workers | 10000, default, on, default |
| `VICTORY_SKIP_PIPELINES` | none (diag only) | skip by shader hash | RT list, on diag builds |
| `VICTORY_NAN_SCRUB`, `VICTORY_AMBIENT`, `VICTORY_AMBIENT_AIR`, `VICTORY_AMBIENT_MOST`, `VICTORY_AMBIENT_SHADE` | off, off, title's, 4, – | picture fixes without rays | 1, 0.8, 1.5, 2 |
| `VICTORY_TARGET_VARIANTS` | **on** | per-RT-format pipeline variants | on |
| `VICTORY_CONSTANT_MARKS` | off | fxceless #1216 constant-slot marks | test |
| `VICTORY_VIDEO_PLANES` | on | intro video fix | on |
| `VICTORY_TEXTURE_BACK` | 4 water kinds | texture read-back | default |
| `VICTORY_GAMEPAD_MOUSE` | on | mouse device | on |
| `VICTORY_ADAPTER` | default adapter | GPU by name or `#index` | set on multi-GPU |
| `VICTORY_SHADER_OPT`, `VICTORY_GROUP_SYNC`, `VICTORY_WAVE_*`, `VICTORY_HELPER_OWN`, `VICTORY_SHADER_LOOP_LIMIT` (diag) | 63, 2, –, on, – | translator; all cache-keyed (`shader_cache.rs:55-85`) | defaults |
| `VICTORY_LIBRARY_MAP`, `VICTORY_LIBRARY_HANDLE`, `VICTORY_LIBRARY_LOCK`, `VICTORY_LIBRARY_TRIM` | on, on, off, on | pipeline library | defaults |
| `VICTORY_INPLACE`, `VICTORY_INPLACE_MB`, `VICTORY_INPLACE_PROBE` | 0, 4096, 0 | zero-copy title memory | off (needs Wine/vkd3d patches) |
| `VICTORY_KEEP_FREED`, `VICTORY_TEXTURE_KEEP`, `VICTORY_WAIT_RESIDENT`, `VICTORY_SHOW_AFTER` | on, scaled, on, off | stability vs memory | defaults; SHOW_AFTER=1 |
| `VICTORY_SECTION_WINDOW` | on | one kept view per section for DirectStorage writes (`xmem.rs:399-413`) | on |
| `VICTORY_MAP_THREADS` | 8 (`auto` exists) | page mapping threads | 1 per the launcher; re-measure under Wine |
| `VICTORY_TITLE_PRIORITIES` | remap | thread priorities | Wine: test both |
| `VICTORY_CARD_AWAKE` | off | GPU clock keep-alive | on Linux prefer `nvidia-settings` PowerMizer "prefer maximum performance"; test |

**Launcher switches** (`play-nvidia.ps1:1-30`):
- `-Exe`; `-NoSmoothMotion`; `-SeriesX`;
- `-Quality` (relay 1, card steps 0, texture wait);
- `-RayTracing` (no skip list; `play.ps1` then sets `VICTORY_BVH_BUILDER=1`, but `play-nvidia.ps1` does not);
- `-Resolution 2160|1440|1080|720|540|480` → scale = height / output height (1080 S, 2160 X), above output → exit 1;
- `-Adapter`; `-Build diag|release`; `-WindowsBarMB`; `-More @{}` (wins over everything).
- It advises running from a normal (non-admin) window so the driver shader cache is kept (line 18).

**`AGENTS.md` extract** (AGENTS.md:1-49):
- Copy `victory.toml` only if absent; never touch title files.
- On Windows 10 run `cargo xtask agility`, then build `--locked --profile diag -p victory --features diagnostics`, then `victory.exe config`.
- Baseline launch: `-Quality -Resolution 720 -NoSmoothMotion`. Try 540p if GPU time is high.
- Diagnose:
  - record the command and exit code;
  - cold vs warm cache;
  - CPU submission vs GPU time;
  - keep cache and data dirs separate.
- Validate:
  - `cargo xtask policy`, `cargo test -p xtask --locked`, package tests;
  - launcher tested with spaces and brackets in paths;
  - renderer A/B with the same commit pair, scene, driver, profile, resolution and cache;
  - record median and p95 frame times, peak VRAM and defects;
  - "A faster run with missing draws fails the comparison";
  - check AMD and NVIDIA separately before sharing a default.
- Area map: launch profiles `scripts/play-nvidia.ps1`; CLI and Agility `apps/victory`; config `victory-core`; xtask; GPU `victory-gpu`; shaders `victory-shader`.

**`NVIDIA-TESTING.md` extract** (lines 1-24):
- Base `6a31e431`.
- Reference numbers [docs-only, external]:
  - RTX 5070 at about 20–22 fps;
  - RTX 5080 at about 25 fps (fxceless issue 1379, "stack of additional patches");
  - RTX 4080 at 27.2 fps median (fxceless issue 1268);
  - Cool Fox `30e54b4` at about 30 fps median on an RTX 4090. That project is the "foxhound"/cool_fox line that `nv/main` now uses as its base.
- Other projects: Geckomacabre/vx-layer (samplers, GPU waits) and stellarr-studio/kelvaroq (memory management).
- First run: Quality 720p `-NoSmoothMotion`. Then compare without `-Quality`.
- Record: commit, GPU, driver, CPU, RAM, cache state, internal and output resolution, settings.
- Capture: opening close-up plus a fixed city route.
- Compare: median and p95, missing faces/geometry, device losses. Keep generated frames separate.
- AMD sharing: common ancestor `0a435665`; keep separate defaults for wave execution, descriptor budgets and upscaling.

## 6. Known bugs and open problems

- **Whiteout of the 3D scene with THIN on** (RTX 5060 Ti) and blur on an RTX 5070 Ti: 7900XTX#112/#62 [docs-only]. The workaround is THIN=0. Root cause unknown; not fixed in `nv/main` either.
- **Series S at render scale 1.0 (1080p) crashes at start** ("stops at a breakpoint", also on an RTX 2080; not VRAM) [docs-only README:303,328-330]. README:173 contradicts this ("not tested").
- **Stretched/jumping bodies** with RELAY=2 + CARD_STEPS=2 (avatarmanz #13, fxceless #89); **rainbow skin** with TEXTURE_NO_WAIT=1 [docs-only README:164-165]. The speed preset knowingly carries these.
- **Picture faults left:**
  - common room by sunlit windows beige and hazy;
  - smearing at half scale (TAA);
  - two orange glows;
  - dark rooms because of BVH_MISS;
  - far-plant flicker outdoors;
  - late textures;
  - first-run stutter (README:170-173, 218-226).
- **First sight of a place** stalls while pipelines are made (README:212, 388).
- **16 GB RAM PCs:** shared memory exhaustion `0x8007000E`; the BAR window is a mitigation (README:333-342).
- **Windows 10 in-game validation pending** for the Agility path (README:278).
- **Agility exe/DLL mismatch** after a DLL is deleted or replaced gives `0x887E0003` (§3.2 risk).
- **`JOIN_PARTS=8` silently inactive** with THIN=0 (§3.3) [code-verified].
- **README errors:**
  - README:181 says `VICTORY_TARGET_VARIANTS` is off by default, but the code has it on (`make.rs:187-190`);
  - the README says the measurements are "of what `scripts\play-nvidia.ps1` turns on", but that launcher now has THIN=0.
- **Pipeline library under Proton** not created (§4.1).
- **`victory-game::KNOWN_BUILDS` is empty** (`victory-game/src/lib.rs:18`). Build identification relies only on the hooks' own hash prefix.
- **Code markers:** 167 `shortcut:` markers (deliberate simplifications), 1 TODO (`hle/src/modules/display.rs:62`), no FIXMEs. Notable shortcuts:
  - compose ignores plane placement and source rectangles (`compose.rs:10-12`);
  - texture read-back is by kind, not by texture (`texback.rs:17-20`);
  - `MAP_THREADS=auto` is not the default (`xmem.rs:1290-1294`).

## 7. Build system, toolchain, tests

- **Workspace:** Rust **1.98.1** pinned, target `x86_64-pc-windows-msvc` only, components rustfmt and clippy (`rust-toolchain.toml`). Edition 2024, resolver 3, MSRV 1.88 (`Cargo.toml:9-14`).
- **Profiles:** `release` (line tables) and `diag` (= release plus `--features diagnostics`, its own folder; `Cargo.toml:73-80`). All measurements are of `diag`, because the RT skip list and the panel are diag-only.
- **Key deps:** `windows` 0.62.2, `windows-sys` 0.61.2, `blake3`, `zlib-rs`, `opus-pure`, `object`, `tracing`. No C/C++ code and no bundled native libs.
- **Build scripts:**
  - `victory-gpu/build.rs`: a BLAKE3 fingerprint of the translator sources, Cargo.lock and the toolchain file becomes `VICTORY_TRANSLATOR`, which keys the shader cache. Changing Cargo.lock (for example this fork's xtask deps) invalidates translated shaders.
  - `victory-shader/build.rs`.
  - `apps/victory/build.rs` (Agility).
- **CI:** `.github/workflows/ci.yml`, `windows-latest`. Steps: clippy `-D warnings` in both feature sets, then `cargo test --workspace --locked`, which includes the xtask policy test.
- **Pre-commit:** `.githooks/pre-commit` runs `cargo xtask policy --staged`.
- **Cross-compiling from Linux:**
  - Not documented here.
  - `cargo-xwin` worked for the `nv/main` tree (`nv/main:docs/linux-proton.md:18-30`); expected to work here [unverified].
  - `cargo xtask` itself is host-native, but `policy` and `agility` use `curl` and Windows paths; agility is not needed on Linux.
- **Tests:**
  - 1,032 `#[test]` functions across the crates, plus `victory-gpu/tests/replay.rs` and `replay_big.rs`, plus the `tests/fixtures/hle-probe` stand-in title.
  - Many GPU tests skip without a card or `dxil.dll`/`dxc.exe` (they use the Windows SDK's).
  - Megafork additions: 1 pipeline test (make.rs:587) and 2 xtask agility tests (zip extract, version match).

## 8. Security / trust review

- **Downloads:** only `cargo xtask agility` downloads at build time, and only when run by hand:
  - `curl https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/...nupkg` (`xtask/src/agility.rs:67-82`);
  - SHA-512 pinned and verified before use (`:84-88`);
  - **the pin matches NuGet's own catalog** (verified externally: packageHash for 1.620.2, published 2026-11-09 by Microsoft);
  - no Authenticode check of the DLLs;
  - extracts only two named files, zip parsed by its own code (no zip64, sizes checked);
  - writes only under `target/`, and touches `apps/victory/build.rs` mtime (content unchanged).
- **The runtime never downloads or phones home** [code-verified]:
  - no HTTP clients in deps;
  - the only URLs are `example.invalid` stubs in xuser and xnetworking, plus a test URL in media.rs;
  - `net` answers as offline.
  - `Command::new` at runtime only re-spawns itself (audio capture `VICTORY_AUDIO_CAPTURE`, diag tests); dxc is test-only (`pipeline/host.rs:1163-1182`, inside `mod tests`).
- **Binary in repo:** `crates/victory-formats/src/bcpack-tables.bin`, 77,982 bytes, SHA-256 `1f1d4760419202bb5672f0c428ce51e456b5d08fbaec8f371d043fd94e01c36b`. **Identical in nv/main** and from upstream commit `28494774` (Marvis, 2026-11-23).
  - **What it is:** the constant tables of the BCPack texture-compression format. These are 128 rANS models × 9 u16 buckets, rank tables, 512 BC7 control words, and 255-entry dictionaries for BC1/3/4/5/6H/7 (`bcpack.rs:1-13,123-200`). Pure data, loaded with `include_bytes!` and parsed by `Tables::parse`, which checks the exact size (`TABLES_SIZE`, `bcpack.rs:37-45`) and that every model tiles 65,536.
  - **Checked here without executing it:**
    - size equals the formula (77,982);
    - all 128 models tile 65,536;
    - Shannon entropy 3.9 bits/byte (structured tables, not compressed or encrypted code);
    - no MZ/ELF/PK/shebang signatures.
  - **Licensing:** documented as the only asset-policy exception, "part of the format, not our work, and the repository's licence does not cover them" (`docs/asset-policy.md:26-35`; allowlisted in `xtask/src/policy.rs:33`). This is a licensing caveat for redistribution; there is no execution risk.
- **Other committed data:** `scripts/rt_off_hashes.txt` holds 1,034 16-hex shader hashes (identifiers, not game data).
- **Code patching of the title at runtime:** `hooks.rs` writes bytes into the mapped title `.text` after checking a BLAKE3 prefix and exact original bytes (`hooks.rs:204-225`). Expected for this project.
- **PowerShell launchers:**
  - remove all `VICTORY_*` env vars in the session except the four path vars;
  - copy `victory.exe` to `victory_sm.exe`;
  - read RAM via CIM.
  - Nothing else.
- **Authorship:** 6 of the 8 commits are by an AI agent ("Codex"), as are most docs. The README itself credits Claude Code for the base fork's changes. No suspicious content found.

## 9. Merge candidates

**TAKE** (into the combined fork; the base should be this tree or RDNA4-linux's lineage, because `nv/main` is a different tree):

| Item | Files / commits | Reason | Conflicts |
|---|---|---|---|
| NVIDIA descriptor dynamic-slot split | `descriptor/host.rs:1440-1481` (`a9632bc8`, `7997a203`) | prevents thousands of dropped draws per frame on NVIDIA's 1M heap | `nv/main` has its own (PR #48 "honor VICTORY_DYNAMIC_SLOTS on PORTABLE_VIEWS hosts"); RDNA4-linux has `VICTORY_DYNAMIC_SLOTS` at `descriptor/host.rs:1817` |
| Title levers: render scale, own upscaler, watchdog | `victory-loader/src/hooks.rs`, `lib.rs:27-29`, `windows.rs:87-101` (`afd84de1`) | biggest GPU lever; required for Series S below 1.0 | RDNA4-linux has `victory-loader/src/resolution.rs` (`VICTORY_RENDER_SCALE`/`FFX_SCALE`/`UPSCALER`) and `nv/main` has `VICTORY_TITLE_PATCHES` + `RENDER_1080P`/`NATIVE_1440P`/`DLSS_MODE`: pick one implementation |
| Face-network halves fix (fxceless #927) | `emit/halves.rs`, `lower.rs:11958-11975,12152-12170`, `descriptor/host.rs:3300-3378`, `draw.rs:3191-3311`, `shader_cache.rs:316-404` (`77e13a97`) | faces animate on NVIDIA | RDNA4-linux has its own port (`9274523f`); `nv/main` lacks halves.rs, so verify faces there |
| `VICTORY_BVH_MISS` | `emit/intersect.rs:62-68,202-217`, `shader_cache.rs:66` | about 10 ms/frame plus hang avoidance until the BVH builder works | small |
| Card-buffer tuning 1 MiB / 1536 MiB | launcher values; `shadow.rs:179-275` | 11 → 21.8 fps; also caps VRAM on big cards | none (env) |
| Series S compose | `compose.rs`, `queue.rs:1015-1048` | UI on Series S | both other trees have their own; pick one |
| NaN scrub, ambient bounds, wait-once, video-planes fix | `lower.rs:12200`, `ambient.rs:107-129`, `make.rs:270-290`, `texture.rs:1800-1812` (`77e13a97`) | picture correctness | `nv/main` has its own NaN scrub (#82, `a9b73c6b`) |
| Panic-safe pipeline workers | `make.rs:90-108` (`b5fc0300`) = `nv/main 4f5ae578` | robustness | identical |
| Launcher semantics (not the PowerShell) | `play-nvidia.ps1:31-121` | the tested env set; resolution→scale formula; RAM-based BAR choice; exit codes | rewrite as a bash/umu launcher |
| **From nv/main:** pipeline-library null-blob fix | `d9377769` | required under vkd3d-proton | trivial |
| **From nv/main:** frame-interval/fps patch | `nv/main:crates/victory-loader/src/frame_rate.rs`, `VICTORY_FRAME_INTERVAL_MS`, PR #269 | the only way past 30 fps | applies to the title, not the renderer tree |
| **From nv/main:** PlayStation HID pads | `nv/main:crates/victory-hle/src/modules/gameinput/playstation.rs` (`64d4931b`, PR #20) | native DualSense and rumble | `gameinput.rs` structure differs |
| **From nv/main:** frame meter p50/p95/p99 | `9fed8976` | needed for the NVIDIA-TESTING procedure | host.rs frame line |
| **From nv/main:** memory controls | `VICTORY_VRAM_BUDGET_MB`, `SLOT_EVICT`, `UPLOAD_POOL_MB`, #991, #57, #76, #81, `ALLOCATOR_TRIM`, `docs/windows-memory.md` | goal 7 | written against the foxhound tree: expect porting work |
| **From nv/main:** THIN_BAKE | `1586707f` | THIN correctness, if THIN is turned back on | thin.rs differs slightly |

**MAYBE:**
- `VICTORY_THIN=0` default (`79f36b3b`): keep as a switch and decide by measurement on the 5090 under vkd3d-proton.
- Smooth Motion copy trick: Windows only. On Linux use the driver env switch [unverified].
- `VICTORY_WINDOWS_BAR_MB` automatic under 24 GB RAM: keep the rule; check vkd3d-proton GPU-upload heap support.
- `VICTORY_CARD_AWAKE=1`: under Linux prefer driver power settings; measure.
- `-Quality` preset as the default for correctness (13 fps) vs the speed preset (about 20): user choice.
- `VICTORY_ASYNC_SUBMIT=1` (untested here) to recover JOIN_PARTS.
- The `nv/main` DLSS SR/FG and Streamline stack (`streamline.rs`, `fidelityfx.rs`, `docs/dlss.md`): big win potential on RTX, but it is built on the foxhound renderer and needs Windows PowerShell downloads. DLSS under Proton is supported by Proton's nvngx path [unverified]; `nv/main` lists "DLSS … not tested" under Proton.

**SKIP:**
- The Agility SDK xtask and exports (`7e6c57ed`, `apps/victory/{build.rs,src/agility.rs}`, `xtask/src/agility.rs`): irrelevant under Proton. On Windows, `nv/main`'s runtime version-matching (`nv/main:apps/victory/src/main.rs:23-200`) is better.
- PowerShell per-resolution wrappers (`9e2bd108`): Windows-only. Re-express in the Linux launcher.
- Docs commits: keep their content in notes only.
- `rt_off_hashes.txt` via `VICTORY_SKIP_PIPELINES` is diag-only. Instead use a release-build mechanism (`nv/main` has `VICTORY_LEAVE_OUT` in every build, `672442b7`) or make the real BVH builder run (`nv/main` `63957271` claims it runs on NVIDIA with the cool_fox renderer) [docs-only].

**Precise list of what NVIDIA gained after `6a31e431` that this fork lacks** (by area; env names are from a set diff of `"VICTORY_*"` literals: 552 in `nv/main` vs 359 here, 193 only in `nv/main`):

- **Whole renderer base:** the foxhound/cool_fox tree (readmet3xt-lab, codec_d), merged as `4db42779`. It includes:
  - texture-queue lock work;
  - write-combined title memory (`VICTORY_WC_NO_BACK`, `VICTORY_WC_BAR`, `717687b4`, `2f81d0c8`);
  - lazy pool views;
  - `VICTORY_MAP_RUNS`;
  - fault-unlocked guards / `GUARD_HOT`;
  - `VICTORY_INDIRECT_MERGE`;
  - two host queues (`VICTORY_ASYNC_QUEUE`);
  - early depth (`VICTORY_EARLY_DEPTH`);
  - reflections stand-in (`VICTORY_AMBIENT_SPECULAR*`);
  - heap-sync switches (`HEAP_SYNC_FIRST`/`SYNC_IN_PLACE`/`SPANS_QUICK`/`SYNC_FINE`/`HEAP_SYNC_AT_SUBMIT`);
  - `VICTORY_SOFT_VIEWS`;
  - Belobug frame-interval port;
  - `VICTORY_PORT_CONSTANTS` (32-bit heap in place);
  - `VICTORY_LEAVE_OUT`;
  - GPU detile (`VICTORY_GPU_DETILE`, `gpudetile.rs`);
  - LDS hazard work (`emit/lds.rs`, `VICTORY_LDS_*`);
  - water tiles (`water_tile_append.rs`, `VICTORY_WATER_*`);
  - 3D filter (`VICTORY_FILTER_3D`);
  - samplers (`pipeline/samplers.rs`);
  - `heap_marks.rs`, `sampled.rs`, `residency.rs`, `port.rs`.
- **Upscaling and frame generation:**
  - DLSS SR via the title's FidelityFX dispatch (`VICTORY_DLSS*`, `streamline.rs`, `streamline/{abi,plan,fsr}.rs`, `hle/modules/fidelityfx.rs`);
  - DLSS FG/MFG (`VICTORY_FRAMEGEN*`, `--framegen-ready` `b4e1b082`);
  - AMD FSR3 FG (`29d8dbf7`, `VICTORY_FSR_FRAMEGEN`);
  - MFG Unlocker for RTX 20/30 (`0cef07e9`, `e7d8150d`);
  - Series S picture without DLSS uses the title's own temporal pass (`#68`, `#1299` `VICTORY_RENDERER_TEMPORAL`);
  - 640x360 DLSS ultra-performance (#1115);
  - 1440p output (#541, `native_1440p.rs`).
- **Frame rate:** `VICTORY_FRAME_INTERVAL_MS`/`_US`, `VICTORY_TITLE_FPS` (`frame_rate.rs`; PR #269); "frames shown as soon as presented" (`8fc22547`).
- **Input and window:**
  - DS4/DualSense HID (`playstation.rs`, `VICTORY_DUALSENSE`);
  - MnK (`mnk.rs`, `4715a428`, `bindings.ini`);
  - fullscreen, IME, mouse capture (#17, `VICTORY_FULLSCREEN*`, `VICTORY_IME_ENGLISH`, `VICTORY_MOUSE_*`);
  - DPI awareness and ultrawide (#132);
  - F1 menu (`host/menu.rs`, `host/font.rs`, `VICTORY_MENU_*`).
- **Startup and UX:**
  - `victory play` (`apps/victory/src/play.rs`): one-exe start; D3D12 Agility runtime matching and fetch; Wine detection;
  - `VICTORY_HOME`;
  - warm-up restart (`VICTORY_WARMUP_*`);
  - preload (`VICTORY_PRELOAD*`, `--jobs`);
  - Bink skip (`hle/modules/bink.rs`, `VICTORY_SKIP_BINK`);
  - save sharing (`save_share.rs`).
- **Linux:** `docs/linux-proton.md` (`73ce91d1`), the vkd3d-proton pipeline-library fix (`d9377769`), launcher skips the D3D12 check under Wine (`f6782755`).
- **Memory:** `VICTORY_VRAM_BUDGET_MB`, `VICTORY_ALLOCATOR_TRIM[_S]`, `VICTORY_SLOT_EVICT*`, `VICTORY_SAMPLED_EVICT`/`MARKS` (#1074, #1145), `VICTORY_UPLOAD_POOL_MB`, `VICTORY_BUFFER_POOL`, `VICTORY_DEFRAG`, `VICTORY_FACE_HEADROOM_MB`, `VICTORY_LOW_EARLY_MB` (#88 arena room reserved), `VICTORY_EXACT_POOL_MB` (#181), #57, #76, #81, #991, #1179 (8 GB GPUs), #712 (4 GB RT reserve), `64d4931b` (long-session memory), `docs/windows-memory.md`.
- **Submit-thread CPU work:**
  - `f1edd663` (time split, host lists reused, batches kept, spread work wakes only needed threads);
  - #1093 (dual-CCD V-Cache placement, `victory-submit` isolated; `VICTORY_SUBMIT_CORE`/`PRIORITY`);
  - #1392, #1400, #1134, #801, #390, #126 (`VICTORY_WIDE_CHUNK`), #127 (`VICTORY_ASK_FIRST`), #125 (`VICTORY_WAIT_SPIN`), #34 (`VICTORY_PLACED_ORDER` default on), #740 (`VICTORY_PLACED_FILLS`), #620 (`VICTORY_GROUP_WAITS`), #697;
  - `5b367589` (old line).
- **Shaders and correctness:**
  - THIN_BAKE (`1586707f`);
  - faces (#938 shared memory past header, #703 blend-shape map, #378 face relocation);
  - #222 interpolation;
  - #35/#43/#101/#560 LDS and wave32;
  - #865;
  - `0745a5de`;
  - `1f6fa783`;
  - #458;
  - water light (`64d4931b`);
  - reflections without sky for misses (#428);
  - #47 `VICTORY_BVH_NO_HIT` + dead RT pass skipping;
  - chroma scrub (#48);
  - neutral probe light (#851);
  - shadow lift (#852);
  - HDR clamp (#534);
  - BC7 rotation (`40219cee`);
  - DXBC extent (`18a8dc26`);
  - typed buffer formats vs host support (#74).
- **Diagnostics:**
  - frame meter spread (`9fed8976`);
  - F3 panel in every build (`35c15608`);
  - `VICTORY_POOL_STATS` (`ecfa1a6a`);
  - Streamline timing line;
  - `VICTORY_LOG_FILE`, `VICTORY_TIMER_LOG`.
- **Also lost from the old line** (`63957271`): CGBJ renderer, DLSS through the DLSS SDK, the first F1 menu, Streamline FG, `VICTORY_FPS_CAP`. These are not in `nv/main`'s files either.

**What this fork has that `nv/main` lacks** (env set diff; 16 literals):
- `VICTORY_RENDER_SCALE`, `VICTORY_OWN_UPSCALER`, `VICTORY_NO_WATCHDOG` (hooks.rs);
- `VICTORY_COMPOSE` and `VICTORY_PLANE_PREMULTIPLIED` (`nv/main` compose differs);
- `VICTORY_CONSTANT_MARKS`, `VICTORY_TARGET_VARIANTS`, `VICTORY_PIPELINE_WAIT_ONCE`, `VICTORY_AMBIENT_MOST`, `VICTORY_VIDEO_PLANES`, `VICTORY_TEXBACK_ASYNC`, `VICTORY_GAMEPAD_MOUSE`, `VICTORY_FAIR_DUE`, `VICTORY_RELOOK_MS`, `VICTORY_PAIRED_SHADER_DIR`, `VICTORY_VIDEO_HOT_FRAMES`;
- `emit/halves.rs` (#927 halves).
- `nv/main` may cover some of these differently, for example title patches via `VICTORY_TITLE_PATCHES`.

## 10. Open questions

1. **Root cause of the THIN whiteout.** 7900XTX#112 (RTX 5060 Ti) is unknown. Is it present with `nv/main`'s `VICTORY_THIN_BAKE=2`, and under vkd3d-proton at all? The issues were not read; there is no network access to GitHub issues in this task.
2. **Is fxceless #927's halves fix needed on the foxhound tree?** `nv/main` has `integer_view` but no `read_only_as_halves`/`half_views`. Do faces animate on `nv/main` + NVIDIA? Its #938 and #703 face fixes suggest face problems were tackled differently.
3. **vkd3d-proton heap size on NVIDIA.** What maximum shader-visible CBV/SRV/UAV heap does it allow on 620.x drivers (1,000,000, or more)? `probe_view_limit` adapts, but the dynamic-slot logic only engages below 1,000,000 (`descriptor/host.rs:1463`).
4. **vkd3d-proton GPU upload heap.** Does it report `GPUUploadHeapSupported` on NVIDIA with ReBAR (needed for `VICTORY_WINDOWS_BAR_MB` under Linux)?
5. **Wine placeholders.** Does Wine/Proton's `VirtualAlloc2`/`MapViewOfFile3`/`UnmapViewOfFile2` placeholder support cover xmem's view mapping at the title's rate (about 100,000 one-page views)? Is `VICTORY_MAP_THREADS=1` still right under wineserver? RDNA4-linux's notes should answer this.
6. **`D3DCompile` scope.** Is the native-`d3dcompiler_47` requirement only for the indirect clamp and card compare? Does Wine's vkd3d-shader compile `compose.rs` and `awake.rs`? Needs a test.
7. **Agility SDK 1.620 on Windows 10.** Is it actually supported by 22H2 (`nv/main` chose 1.614)? Not relevant for Linux.
8. **Watchdog patch need.** Is the watchdog patch (`VICTORY_NO_WATCHDOG`) needed under Wine, where first frames may be slower? The launcher never set it.
9. **PlayStation glyphs.** Does the title's Xbox build contain PlayStation glyph assets or a path to select them? If not, only a remap is possible.
10. **Unmeasured default.** No fps exists for the current default (THIN=0). README numbers were taken with THIN=1.
11. **Smooth Motion on Linux.** Does it work through vkd3d-proton (`NVPRESENT_ENABLE_SMOOTH_MOTION`)? Is it a meaningful "120 stretch" path, given that input stays at the real rate?
12. **Pinning.** Which Proton/vkd3d-proton to pin: Proton Experimental 11.0-20261123b worked and proton-cachyos 11.0-20261015 crashed in the NVIDIA compiler [docs-only, nv/main].

## 11. Instrumentation & profiling inventory

Wine column: whether it would work under Wine/Proton + vkd3d-proton.
- "likely" means it uses APIs Wine/vkd3d-proton implement, but it is not tested here.
- "no" means it depends on a Microsoft-only component.

| What | file:line | Measures | Enable | Overhead | Wine/Proton |
|---|---|---|---|---|---|
| **tracing** (the only tracing crate; no tracy/puffin/PIX/superluminal) | `crates/victory-core/src/logging.rs:14-35` | all log lines to stderr; debug/trace only in `diagnostics` builds (`CAP`) | `VICTORY_LOG`/`RUST_LOG` filters | low at info | yes |
| **Frame-rate line** | `crates/victory-gpu/src/host.rs:8599-8800` (`fn frame`, log at `:8795`) | fps and ms/frame per window; CPU preparing ms (`SUBMISSION_US[0]`, `host.rs:610-613`); GPU-wait ms (`SUBMISSION_US[1]`); copies ms/MB, textures ms/MB, copy-back ms/MB; draws/frame; dropped draws without a pipeline (and how many being made); indirect count; heap-texture uploads; descriptor slots. Logged every 5 s in every build; the window caption is updated every second (`host.rs:8852`) | always | small | yes |
| Card clock line | `host.rs:707-720` (`CARD_CLOCK_US`) | time from send to our wake behind each submission's signal | always (frame line) | small | yes (vkd3d fences) |
| Card-copy stats | `host.rs:2157`, `:2527`, frame-line sub-lines (`host.rs:8640-8790`) | hash passes, compares, fetched MB, relay landing time, join-copies counts | always / some diag | small | yes |
| **Per-stage timeline** (Chrome trace JSON + text summary) | `crates/victory-gpu/src/timeline.rs:1-21`, `timeline/record.rs:467`, `timeline/hooks.rs`, `timeline/report.rs` | spans for title calls, submitting-thread stages, relay, pools, textures and streaming; every wait and its waker (IAT-wrapped `WaitOnAddress` and the title's waits); slow kernel calls; card start/end per submission via GPU timestamps (`host/stamps.rs`) | diag build + `VICTORY_TIMELINE=<file>` (or `<from s>,<frames>,<file>`), `VICTORY_TIMELINE_AT` (60 s), `VICTORY_TIMELINE_FRAMES` (3) | without the env: one flag load per span; while recording: significant | likely (IAT patching and timestamp queries are supported by Wine/vkd3d-proton; Unix-side driver time is invisible) |
| **GPU timestamps per submission** | `crates/victory-gpu/src/host/spans.rs:1-80` (`VICTORY_CARD_SPANS=1`, `:69`), `host/stamps.rs` (timeline) | the card's own busy time per submission, excluding OS hand-off | diag + env | two tiny lists per submission | likely (vkd3d-proton timestamp queries) |
| Bus traffic | `crates/victory-gpu/src/host/traffic.rs:1-10` | per host copy: bytes sent up and fetched per frame, distinct 64 KiB pieces; top 8 every 5 s | diag (in the frame line) | small | yes |
| **Memory line** | `crates/victory-gpu/src/copystat.rs:720-760` (`log_memory`), `log_memory_map` (`:530-718`, `VICTORY_MEMORY_MAP`, on in diag) | process working set and private, system free, host copies, staged textures, host textures, windows, census by kind, **VRAM budget/usage local and non-local** via `QueryVideoMemoryInfo` (`host.rs:9148-9215`); every 6th line walks the address space (biggest private groups) | diag | the memory-map walk runs on its own thread | likely (DXVK dxgi implements `QueryVideoMemoryInfo` via VK_EXT_memory_budget; Wine implements `GetProcessMemoryInfo` and `VirtualQuery`) |
| Copy-mode timing switch | `copystat.rs:1-5,179` (`VICTORY_COPY_MODE=plain/none`) | timing of submission copies without the guard, or without copies | diag | changes behaviour (testing only) | yes |
| **On-screen panel** (F3) | `crates/victory-gpu/src/host/panel.rs:1-60` (`VICTORY_PANEL`, `:39`; 5x7 bitmap font) | frame-line numbers, memory, textures, with its own cost; burned into captures | diag; `VICTORY_PANEL=1` or F3 | "costs some" (findings.md:79-80) | yes (own font, `GetAsyncKeyState`) |
| **A/B switching in one run** | `crates/victory-gpu/src/ab.rs:1-110` (`VICTORY_AB=<s>,<switch>...`) | per-phase frame times: mean, median, **p90**, draws/frame | diag | none beyond the switches | yes |
| Pop watch | `crates/victory-gpu/src/popwatch.rs:1-46` (`VICTORY_POP_WATCH`) | texture pops ("blips"/"steps") by reading back presented frames | diag | readback per frame in the window | likely |
| Frame capture | `crates/victory-gpu/src/capture.rs:1-15,383` (`VICTORY_CAPTURE=<dir>`, F9 + `VICTORY_DUMP_TARGETS=1`) | PNGs of power-of-two frames; F9 dumps a frame's commands and every 2D target | diag | per capture | likely |
| **Frame record / replay** | `crates/victory-gpu/src/replay/*`, `docs/replay.md`, `apps/victory/src/replay.rs` | replays a captured frame's D3D12 work: `--pace` (gaps between submissions), `--pixel` (which commands change a pixel), divergence | diag CLI | offline | likely |
| Pipeline accounting | `pipeline/make.rs` (`WAITING`, `making()`), `library.rs:705-741` (`SLOW_MS`=1000 → slow list persisted), `host.rs:8835-8840` | queued and being-made pipelines; drops per frame with reasons; slow pipelines; library loaded/rejected messages (`library.rs:453-488`); "host pipeline wait budget per frame" | always / diag | small | yes (the library is refused under Proton without `d9377769`) |
| Translated-shader cache counters | `crates/victory-gpu/src/shader_cache.rs:35-37` (`counts()` hits/misses) | cache hits vs translations | always | none | yes |
| Indirect execution counters | frame line `host.rs:8634-8637` | largest mesh group count, groups/frame, records emptied for want of budget | always | none | yes |
| Stack sampling profiler | `crates/victory-loader/src/profile.rs:1-64` (`VICTORY_PROFILE=<from>,<to>,<ms>,<file>`) | busiest threads' stacks as `module+rva`, counted | diag | sampling cost | likely for PE frames; Wine's Unix-side frames are not resolved |
| Scheduled stack dumps | `crates/victory-loader/src/stacks.rs:1-27` (`VICTORY_STACKS=<s>,...`) | every thread's stack at given times | diag | one-off | likely |
| Fault book | `crates/victory-gpu/src/faultbook.rs:1-87` (`VICTORY_FAULT_BOOK=<file>`, `_AT`) | write faults on guarded view memory (40-byte records) | diag | moderate while recording | likely (Wine VEH and guard pages) |
| Card memory book | `crates/victory-gpu/src/book.rs:1-10` | who holds which GPU address, for device-loss reports | diag | small | yes |
| Device-loss data | `host.rs:1697-1725` (`VICTORY_D3D12_DRED=1/light/faults`), `host/indirects.rs` (what indirect executions ran per list) | DRED breadcrumbs and page faults | diag | `light` is small | **no / partial**: vkd3d-proton does not implement Microsoft DRED; use `VKD3D_CONFIG=breadcrumbs` |
| D3D12 debug layer | `host.rs:834`, `emit/host.rs:73` (`VICTORY_D3D12_DEBUG`) | validation | diag | high | **no** (use the Vulkan validation layers or vkd3d debug instead) |
| Up-copy and fetch checks | `host/upcheck.rs:33` (`VICTORY_UPCOPY_CHECK`), `host/torn.rs:35` (`VICTORY_FETCH_CHECK`), `VICTORY_CARD_ACCOUNTING` (`draw.rs:2054`) | correctness of sends/fetches, torn pieces, card accounting | env | moderate | yes |
| TDR settings | `crates/victory-gpu/src/tdr.rs:1-10` | logs `TdrLevel`/`TdrDelay` | always | none | n/a (registry keys absent under Wine) |
| Crash reporter | `crates/victory-loader/src/crash.rs`, `run.rs:172-173` (`crashes.log` under data `temp/..`) | faults as `module+rva`, unwound stacks, commit-limit info (`xmem.rs:1682-1690`) | `--execute` | none until a crash | likely |
| Audio capture | `hle/src/modules/audio/capture.rs:1-80` (`VICTORY_AUDIO_CAPTURE=<wav>`, plus a `Sleep(1)` timing probe at debug level) | what the title plays; timer resolution | env | child process | unknown (process loopback capture under Wine) |
| Benchmarks | `crates/victory-gpu/src/indirect/bench.rs:470-495` (medians), `object.rs:488` | microbenchmarks (indirect clamp, object table) | tests | – | – |

**NVIDIA-TESTING.md / AGENTS.md measurement procedure** [docs-only]:
1. Build `diag`.
2. Run with `-Quality -Resolution 720 -NoSmoothMotion`, then without `-Quality`.
3. Record commit, GPU, driver, CPU, RAM, cache state, internal and output resolution, and settings.
4. Capture the same opening close-up and a fixed city route.
5. Report median and p95 frame times, peak VRAM, missing faces or geometry, device losses, and crashes.
6. Report first-run compile stalls separately.
7. Keep generated (Smooth Motion) frames separate.
8. Missing draws fail a comparison.

**Gaps:**
- **No p95/p99 or frame-time histogram** in the normal frame line. Only mean fps is logged, plus p90 inside `VICTORY_AB` phases. The procedure asks for p95, so the code cannot produce it. `nv/main` `9fed8976` adds median/p95/p99/longest/frames over 50/100 ms.
- **No peak-VRAM tracker:** the memory line gives a snapshot, not a maximum.
- **No compile-stutter histogram:** there is a per-frame count of drops and a slow-pipeline list (≥1 s), but no per-frame pipeline-wait time distribution.
- **No external profiler integration** (Tracy/PIX/Nsight markers), and no GPU debug markers on lists with DRED `light` (`host/indirects.rs:1-8`).
- **Most instrumentation is diag-only.** Release builds have only the 5 s frame line and the caption.
- **No machine-readable output** (CSV/JSON) for the frame line, except the timeline's Chrome trace.
- **Under Linux:** DRED and the debug layer do not work; Unix-side CPU time (winevulkan, NVIDIA driver, wineserver) is invisible to `VICTORY_PROFILE`/timeline. Use `perf`, MangoHud (RDNA4-linux hooks MangoHud's Vulkan layer: `VIctory-RDNA4-linux/scripts/play.sh:88`), and `VKD3D_CONFIG`/`VKD3D_DEBUG` instead.
