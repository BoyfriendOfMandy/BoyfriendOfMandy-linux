# BoyfriendOfMandy-linux

(Named victory-linux-nvidia until 2026-12-07; GitHub and the GitLab mirror redirect the old name.)

A compatibility layer that runs an Xbox Series title on **Linux, under Proton, on NVIDIA RTX cards**. It is a fork of
the VIctory family (base: trustno1-coder/VIctory-NVIDIA at `d4b5d51`, with its full history), written in Rust and
built as a Windows program that runs under Proton.

**This repository contains no game files, game code, assets, shader dumps or keys, and never will.** Bring your own
copy. It is not affiliated with or endorsed by the title's developer or publisher, or by the authors of the forks it
draws on. For personal use.

## Where it stands (2026-12-05)
- **It plays.** The title runs from its menus into the open world under GE-Proton11-15 and vkd3d-proton, on the
  owner's PC (Ryzen 9 7945HX, RTX 5090 over an OCuLink Gen 3 ×4 link) and on the collaborator's (i5-10400,
  RTX 5060 Ti).
- **Frame rate (M):** about 26-30 fps in play on the owner's PC with the tuned defaults: a 3840×2160 output, the
  scene drawn at 2560×1440, the Series X profile. Seven identical base runs spanned 25.6-29.6 fps (session H). The goal is 60 fps of real frames at 4K; frame generation is an extra
  on top, never the measure.
- **What holds the frame** is the subject of `notes/NEXT-SESSIONS-AND-BATCH.md` (newest first) and of the study
  "Where the frame goes". In short:
  - the title's busiest thread waits on one of our fences;
  - our submitting line is occupied about 36 of 38 ms;
  - whether the card shares the limit is the first open question, and the next measurement settles it.
- **An independent audit** of the whole layer (474 of 476 files, 2026-12-05) was reviewed to consensus. What it found
  is being built behind switches, each off until a measured A/B on real hardware says otherwise (see
  [Switches](#switches-and-how-one-is-adopted)).

## How it works
- **The processor side.** The title is an x86-64 PE image built for the console's Zen 2 processor, so its code
  needs no translation. `victory-loader` maps it and runs it natively inside our process. `victory-hle` provides
  the console's system modules: kernel, memory, users, storage, input, audio, video, DirectStorage and the rest.
- **The graphics side.** The title records Direct3D 12 for the console (D3D12.X). `victory-gpu` translates those
  command lists to PC Direct3D 12, which vkd3d-proton turns into Vulkan. `victory-shader` converts the console's
  shaders to host DXIL.
- **Memory the title shares with the card.** On the console, the processor and the card share one memory. Here, the
  layer must find what the title wrote each frame and copy it to the card. Most of the layer's cost under Wine is
  this tracking:
  - guards (page protection and faults);
  - the write watch, and a kernel-side scan of the pages the title wrote (`VICTORY_WRITE_TRACK=scan`);
  - title memory mapped where the card can read it (`VICTORY_WINE_MAP`, `VICTORY_GPU_ONLY`);
  - windows of title memory kept in card memory, written through the resizable BAR (`VICTORY_WINDOWS_BAR_MB`).

  `notes/TRACKING-COSTS.md` gives each area's cost and what was done about it.
- **Telling the title.** When the card has run a submission, the layer copies back what the title reads, then
  writes the title's fence values (`relay_land`). The title waits on those values.

`docs/architecture.md` has a diagram of the parts.

## Requirements
- **Linux** with an NVIDIA RTX 30, 40 or 50 card and the proprietary driver (open kernel modules work). It needs
  Vulkan 1.3, mesh shaders and `VK_KHR_load_store_op_none`.
- **`vm.max_map_count` of 262,144 or more.** Below that, three Linux defaults stay off and every run prints a
  warning. To raise it:
  ```bash
  sudo sysctl -w vm.max_map_count=1048576
  ```
- **Proton: GE-Proton11-15** (the owner's choice). GE-Proton 10-34 is the fallback.
- **The D3D12 files.** vkd3d-proton from upstream master, as `d3d12.dll` and `d3d12core.dll`. Also `dxgi.dll` from
  the Proton tree and Microsoft's `d3dcompiler_47.dll`. `scripts/linux/get-dlss.sh` fetches NVIDIA's DLSS files for
  the upscaler (`docs/dlss.md`).
- **To build:** Rust (the version in `rust-toolchain.toml`) and `cargo-xwin`.

## Building
On Linux, cross-built for `x86_64-pc-windows-msvc`:
```bash
XWIN_ACCEPT_LICENSE=1 scripts/linux/build-xwin.sh --diag
```
- `--diag` gives the diagnostics build, with counters, the profiler hooks and mimalloc. Without it you get the
  release build.
- `--check` runs clippy exactly as CI does, with `-D warnings` on both feature sets.

Every run's log names the layer's build, commit and kind (`layer <build> (commit <hash>, <kind> build)`). The report
checks that line against the checkout.

On Windows, `cargo build` works as in the base (`docs/upstream/VIctory-NVIDIA-README.md`).

## Running on Linux
```bash
PROTON=<GE-Proton11-15 folder> GAME_EXE=<your copy of the title's .exe> DLL_DIR=<the D3D12 files> \
    scripts/linux/play.sh --series-x
```
- `--dry-run` shows what it would run.
- `play.sh` applies the launcher's tuned settings (`const SETTINGS` in `apps/victory/src/play.rs`), the Wine,
  vkd3d-proton and NVIDIA settings, and the Linux defaults measured to win. Each default carries its session record
  in the script. Any variable you set yourself wins.
- It runs without network by default (`NET=1` allows it).
- It writes a log and a report per run under `~/.local/share/victory-linux/logs`.
- **Run `PRELOAD=1 scripts/linux/play.sh` once per build first.** It translates every shader and builds every
  pipeline seen before, so a run compiles none of its own.
- `PLAY_RES` and `PLAY_DLSS` choose the picture's size and the upscaler.
- `--series-s` and `--series-x` choose the console profile. The profile changes memory budgets and the title's
  streaming, not its graphics features.

`docs/linux-proton.md` has the details. `victory play` is the Windows launcher, with the same settings plus DLSS,
frame generation and HDR (`docs/dlss.md`).

## Measuring
- **`FRAMES=1 scripts/linux/play.sh`** writes the benchmark logs beside the run's log:
  - every present's time;
  - a line a second with the frame meter, the submitting thread's split, Wine's memory and synchronization calls,
    the card's clock, draws, RAM and VRAM;
  - each thread's processor time.
- **`scripts/bench/frames.py`** reads those logs: `report`, `summary`, `compare` and `windows`.
- **`scripts/linux/playtest.sh`** runs a test session. It runs a base, then one switch per run against it, then
  base2, and gathers the reports into one file to send back, with no paths in it. `--list` shows every row.
- **`VICTORY_AB=<seconds>,<switch>[,<switch>…]`** (diagnostics build) turns switches on and off while the title
  runs, so one run measures both sides in the same scene. The harness's `ab…` rows use it.
- **Profiling.** `scripts/linux/re/perf_cpu.sh` profiles the processor (`--busiest N`, `--event task-clock`).
- **The reverse-engineering harness** (`VICTORY_RE`, `victory re`) records what the title does with its memory and
  its GPU work (`docs/reverse-engineering.md`). Decompiled output stays on the owner's machine and is never
  committed.
- **The fence-path line** times each of our fences:
  1. asked;
  2. sent;
  3. taken for landing;
  4. told to the title.

  It also counts how many frames ahead the title runs.
- **`docs/replay.md`** records one frame's D3D12 work and runs it again.
- **`scripts/bench/census_join.py`** joins each program's card time from a `gputiming` run with the form the
  translator gave it, from `victory translate`'s census (`VICTORY_SHADER_CENSUS`). The census also counts each
  program's stores by kind.

## Switches, and how one is adopted
Every change that could alter speed or the picture goes behind a `VICTORY_*` switch, off by default. Each switch's
doc comment says three things:
- what the switch does;
- why, with the finding and its `path:line`;
- the expected size, labelled **M** (measured), **D** (derived) or **A** (assumed).

A switch becomes a default in `play.sh` only by the owner's adoption rule (2026-12-05):
- **Large effects:** it beats both the base run before it and the base2 run after it, and the picture is fine.
  Identical bases swing about 9 % in one session.
- **Small effects:** either an in-run A/B (`VICTORY_AB`) that is faster in at least three quarters of at least 20
  cycles, or a profile metric against a base profile from the same sitting, quoted with draws a frame. In both
  cases fps must be no worse against base and base2, and the picture must be fine.

**Switches added since the audit.** All are off by default, and each has a row in `playtest.sh`. Where a switch
can change while the title runs, an `ab…` row turns it inside one run.

| Switch | What it does | PR |
|---|---|---|
| `VICTORY_RELAY_EACH` | A landing stops at the first submission that tells the title, so the title hears sooner | #99 |
| `VICTORY_FENCE_WAITERS` | A blocking fence wait is woken only by the write that reaches its value | #129 |
| `VICTORY_RELAY_WALK` | The relay finds what it can land by walking the line, not by a vector rebuilt each turn | #132 |
| `VICTORY_ASK_GROUP=check` | Checks, without acting on it, whether one write-watch asking could serve the submissions queued together | #134 |
| `VICTORY_LINE_BY_QUEUE` | The line of submissions keeps each queue's entries apart, with fewer locks a step | #123 |
| `VICTORY_SEND_FILL_BESIDE` | The helpers fill a submission's sent bytes while the submitting thread records its list | #130 |
| `VICTORY_ONE_POOL` | One pool of helper threads, each with a slot of its own, for every spread of work | #125 |
| `VICTORY_REFRESH_ONE_PASS` | Refreshes that compare read each page of title memory once, not three times | #127 |
| `VICTORY_OWN_MEMCPY=2` | `memcpy` and `memmove` chosen by size, not one `rep movsb` for every copy | #118 |
| `VICTORY_SCAN_BUFFER` | The kernel scan of written pages returns more runs per call | #116 |
| `VICTORY_ASK_INDEX` | Write-watch holds are kept in order, and a waiter wakes only for a range that overlaps its own | #117 |
| `VICTORY_CLAMP_ONCE` | A batch of clamped indirect arguments stays open past dispatches that write no buffer | #113 |
| `VICTORY_ROOT_INTERN` | Pipelines with identical root signatures share one, so a pipeline switch keeps root arguments | #115 |
| `VICTORY_SLOT_BLOCKS` | Each recording takes descriptor-table slots in blocks, not one at a time from one mutex | #111 |
| `VICTORY_HOST_QUERIES_KEPT` | Fixed answers from host objects (addresses, descriptions, interfaces) are kept, not asked each time | #114 |
| `VICTORY_TARGET_VIEWS_KEPT` | Render-target and depth views are kept beside their textures and used again | #120 |
| `VICTORY_STAGING_IN_RECORD` | Each texture keeps its staging state under its own lock, not in one global map | #128 |
| `VICTORY_XOR_DETILE_TABLES` | The console's XOR texture layouts are detiled by per-axis tables (10-22 times as fast, same bytes) | #121 |
| `VICTORY_BOUNDED_WAITS` | The translation's wait loops that had no bound are left after 2^20 tries (translates every shader again) | #122 |
| `VICTORY_FREE_CONTAINERS` | Vertex and compute shader containers are let go once their pipelines are made | #131 |
| `VICTORY_DSP_WORKER` | Reverb and in-world speakers are computed on a thread of ours, not the title's audio thread | #119 |
| `VICTORY_KEYBOARD_SNAPSHOT` | The keyboard is read in one call a poll instead of about 244 | #124 |
| `VICTORY_EVENT_CHECK` | Diagnostics: what the write tracking finds against what the layer's own events name | #126 |
| `VICTORY_ROOT_REACH` | Diagnostics: how far each program reads each root view, against what the layer refreshes (translates every shader again) | #140 |

Diagnostics builds also log the cost of each change of the title's views, by kind of call and by lock (#133).

The adopted defaults and the session that adopted each are in `play.sh` section 4.

## Layout
| Path | What it is |
|---|---|
| `apps/victory` | The `victory` program: `run`, `play`, `preload`, `shaders`, `translate`, `warm`, `census`, `inspect`, `replay`, `re`, `glyphs` |
| `crates/victory-loader` | Loads the PE image and runs its code natively; emulates the few console instructions; places code patches |
| `crates/victory-hle` | The console's system modules |
| `crates/victory-gpu` | D3D12.X to PC D3D12: command lists, descriptors, resources, memory tracking, submission, landing, counters |
| `crates/victory-shader` | Console shaders to host shaders |
| `crates/victory-formats` | Texture layouts and other pure data formats |
| `crates/victory-pe` | Read-only analysis of PE images and import libraries |
| `crates/victory-pipeline` | Offline conversion of the user's own game data into the user's cache |
| `crates/victory-game` | What is specific to the title: build identities and hash-checked hooks (offsets and BLAKE3 only) |
| `crates/victory-re` | The reverse-engineering harness's records |
| `crates/victory-core` | Shared plumbing: where the user's files live, the asset policy at run time, Linux ABI helpers |
| `xtask` | `cargo xtask policy`, the asset-policy check |
| `scripts/linux` | `play.sh`, `playtest.sh`, `build-xwin.sh`, `get-dlss.sh`, the profiler and RE scripts (`re/`) |
| `scripts/bench` | `frames.py`, the report, and its tests |
| `docs/` | How things work: architecture, Linux and Proton, DLSS, replay, reverse engineering, asset policy |
| `notes/` | Research, plans and session results |
| `confirmations/` | Where the people and agents working on this agree on things |

## Where to read next
| File | What it is |
|---|---|
| `notes/NEXT-SESSIONS-AND-BATCH.md` | **Start here.** What the measurements say and what comes next, newest first |
| `notes/PLAYTEST-2026-11-30-5090.md` | The owner's test sessions and their results |
| `notes/TRACKING-COSTS.md` | What memory tracking costs, area by area |
| `docs/linux-proton.md` | Linux and Proton in detail: settings, link width, what each option maps to |
| `docs/reverse-engineering.md` | The RE harness: sessions, reports and static facts |
| `notes/MERGE-PLAN.md` | The original plan: base choice, phases, what was taken from each fork |
| `notes/UPSTREAM-SYNC.md` | How upstream updates are merged without breaking the Linux build |
| `notes/<fork>.md`, `notes/*-REVIEW.md` | Deep dives and reviews of the forks studied |

`notes/STATUS.md` is kept for its history; it was superseded on 2026-12-01.

## Rules for contributions
- **Asset policy** (`docs/asset-policy.md`), checked by `cargo xtask policy` and by CI:
  - no game binaries, assets, shaders, dumps, decompiled text or pieces of the title's code;
  - title patches keep only an offset, a length and a BLAKE3 hash, and are applied only where the hash matches.
- **No names.** The title, its publisher, its executable and its characters are never named in the repository.
  CI runs a check for this.
- **One logical change per pull request,** with unit tests. A change that must give the same results is tested
  against the old path.
- **New behaviour goes behind a switch, off by default** (see above).
- **Every number names its source and its label (M, D or A).** Only rendered frames count; generated frames are
  reported apart.

## Licence and credits
GPL-3.0, inherited from the base (`LICENSE`). `crates/victory-formats/src/bcpack-tables.bin` holds texture-format
constant tables inherited from upstream. It is plain data, and the base documents it as its one asset-policy
exception.

The work this builds on belongs to its authors: Marvisak/VIctory and the forks named in `notes/`. Their licences
apply to their code.
