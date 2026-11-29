# Profiling plan (phase 0.4 of MERGE-PLAN.md, in detail)

## What the forks already have (all inside victory.exe, so it works under Wine unless noted)
Release builds (always available):
- **Frame meter.** Median/p95/p99/longest and counts over 50/100 ms (NV `host.rs:10160-10200`).
- **Submit-thread split.** Preparing, card steps, write-watch asks, copies, landing.
- **Card clock.** GPU busy measured from fence times.
- **Draw counters.** Draws and dropped draws (dropped = no host pipeline).
- **Pipeline stats.**
- **VRAM.** DXGI budget/use via `QueryVideoMemoryInfo`.
- **F3 panel.** FPS, draws, GPU/submit busy, RAM, VRAM. NV and RTX3090.
- **`VICTORY_POOL_STATS`.**
- **Critical path** (RDNA4 `VICTORY_CRITICAL_PATH`). The submit, card and present chains per frame.

Diagnostics builds only (`--features diagnostics`):
- **Timeline.** Chrome trace with spans, waits and wakers (`VICTORY_TIMELINE`).
- **Sampling profiler.** `VICTORY_PROFILE`, output as module+rva. Heuristic under Wine.
- **Per-list GPU timing.** `VICTORY_GPU_TIMING`. **Serialises lists and disables the send thread, so it measures a
  different program.** 65.7 ms of GPU becomes 127 ms.
- **Per-submission GPU stamps.** `VICTORY_CARD_SPANS` (megafork), `VICTORY_RT_STAMPS` (RDNA4).
- **Counting allocator and memory map.** `copystat.rs`; the address-space walk stalls about 0.9 s.
- **A/B toggling.** `VICTORY_AB`.
- **Frame record/replay.** `VICTORY_RECORD`, `victory replay --timing detailed`.
- **Captures, fault book, pop watch.**
- **DRED / debug layer.** **Does not work under vkd3d-proton;** use `VKD3D_CONFIG=breadcrumbs` instead.

Outside the exe (RDNA4 only):
- MangoHud, `memwatch.sh`, `tests/fixtures/wine-bench`.
- AMD-only `measure.py`, perf probes and RGP. These scripts are referenced in its docs but not in the repo.

Nobody used Tracy, Nsight, perf+hotspot on NVIDIA, or NVML. The RTX3090 5090 numbers have no recorded method.

## Gaps
1. Release builds can't break down CPU time per stage cheaply. The detailed tools are diag-only and perturb the
   result.
2. Nothing sees Wine's Unix side: wineserver, ntdll's `virtual_mutex`, winevulkan, the NVIDIA driver.
3. There is no GPU time per pass without serialising.
4. There is no RAM or VRAM breakdown by owner, and no peak tracker.
5. There is no compile-stutter histogram.
6. There is no machine-readable per-frame log.
7. There is no repeatable benchmark harness.

## Tool stack for Arch + NVIDIA + Proton
| Layer | Tool | Use |
|---|---|---|
| In-layer CPU zones | **Tracy** (`tracy-client` crate, `enable` feature; server/GUI native on Linux; client in the PE connects over loopback TCP) | manual zones on every submit-thread stage, pipeline worker, title call, wait; plots for RAM/VRAM ledgers; frame marks. Sampling/ETW parts won't work under Wine; zones and plots do |
| In-layer GPU | D3D12 timestamp query pairs per submission and per own pass (hash/compare, clamps, uploads, compose, DLSS, FG), read back a frame late; fed into Tracy's GPU context | non-serialising GPU timing in release |
| Native side of Wine | **`perf record -g --call-graph dwarf`** on the whole process tree, viewed in **Hotspot**; `perf stat` for page faults and context switches; `perf trace -s` / `strace -c -f` on wineserver | time in wineserver, ntdll Unix side, winevulkan, `libnvidia-glcore`, `libnvidia-gpucomp`, kernel. PE frames show as anonymous offsets (MSVC PDBs aren't readable by perf); use Tracy for those |
| Vulkan/driver/GPU timeline | **Nsight Systems** (`nsys profile --trace=vulkan,osrt,nvtx`; check the version supports Blackwell) | CPU threads vs Vulkan submits vs GPU workload on one timeline; shows whether the GPU starves |
| GPU frame | **Nsight Graphics** (GPU Trace / frame debugger on the Vulkan stream from vkd3d-proton) | per-pass GPU cost, occupancy, which translated shaders are expensive |
| vkd3d-proton | `VKD3D_CONFIG=breadcrumbs`, `VKD3D_DEBUG`/`VKD3D_LOG_FILE`; its queue-profile env (e.g. `VKD3D_QUEUE_PROFILE`): check it exists in the pinned build before relying on it | submits and fences, device-lost debugging, host-memory import failures |
| GPU memory and clocks | **NVML / `nvidia-smi`** (`--query-gpu=utilization.gpu,memory.used,clocks.gr,power.draw -lms 500`; per-process usage) | independent check of the layer's VRAM ledger |
| Cross-check overlay and log | **MangoHud** with CSV logging (`output_folder`, `autostart_log`, `log_duration`) | an external frame-time, CPU, GPU and VRAM record that doesn't depend on our code |
| RAM | `/proc/<pid>/smaps_rollup` and `status` sampled every 10 s (RSS, Shmem, Private); plus the in-layer ledger | the growth leak |

Optional, CPU-specific: AMD uProf (Ryzen) or Intel VTune, if `perf` isn't enough.

## What we add to the code (behind a `profiling` cargo feature unless marked always-on)
1. **Always-on stage counters.** rdtsc spans accumulated in per-thread atomics, flushed once per frame (a few ns per
   span), covering:
   - write-watch asks, guard waits, protection changes, refresh, descriptor mirror;
   - clamp prep, list translation, submit, present wait, pipeline wait.
2. **Per-frame CSV.** `VICTORY_FRAMELOG=<file>`, written by a background thread, one row per frame:
   - frame time and the stage counters;
   - GPU busy (stamps);
   - draws issued, and dropped by reason;
   - pipelines compiled and ms waited on them;
   - RAM commit and RSS;
   - VRAM by category.
3. **Memory ledger.** Add and subtract an atomic per category at every allocation site:
   - host copies, twins, staging, upload rings, list allocators;
   - textures, card buffers, windows, heaps;
   - pipeline library, shader cache, FG/DLSS, BVH.
   - Reported in the CSV and as Tracy plots. Peaks are tracked.
4. **Wine-call wrappers.** Count and time `VirtualProtect`, `VirtualQuery`, `GetWriteWatch`/`ResetWriteWatch`,
   `MapViewOfFile*`, and VEH faults, per thread, in release (the import-wrapping hook mechanism from `timeline/hooks.rs`
   already exists).
5. **Tracy zones and GPU context** behind the feature. Zero cost when it is off.
6. **Benchmark harness** (`bench/`):
   - fixed save plus `VICTORY_KEYS` scripted input, five scenes, 60 s each after warm-up;
   - collects our CSV, MangoHud CSV, NVML and smaps;
   - `bench/compare.py` prints median/p95/p99, peak RAM/VRAM and dropped draws, A vs B, with run-to-run noise from
     three repeats.

## How a bottleneck is chased (no brute forcing)
1. Run the harness, then read the CSV. Classify each scene as CPU-bound (submit-thread time ≈ frame time, GPU idle)
   or GPU-bound.
2. If CPU-bound:
   - Find the top stage counter.
   - Open Tracy for that stage's zones.
   - If the time is inside Wine calls, use `perf` and Hotspot on the native side.
3. If GPU-bound:
   - Find the top pass from the stamps.
   - Use Nsight Graphics for that pass's shaders.
4. Write the hypothesis, the fix design and the expected gain. Implement it behind a switch, re-run the harness, and
   accept or reject per MERGE-PLAN.md §6.
