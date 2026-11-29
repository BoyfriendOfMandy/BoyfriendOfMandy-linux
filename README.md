# victory-linux-nvidia

An Xbox Series compatibility layer for Linux + NVIDIA. It runs Series-era titles
by executing the console's x86-64 code natively on the host CPU, providing the
console services (kernel, user, memory, storage, input, audio) in HLE, and
translating the console's D3D12 usage to Vulkan through vkd3d-proton.

Status: experimental. It is developed against one title on one machine
(6-core desktop CPU, 16 GB NVIDIA GPU over PCIe Gen 3 ×8, Pop!_OS, GE-Proton
10-34) and makes no promise about another.

## What is here

- `crates/victory-loader` — PE image loading, console instruction emulation,
  write-site and code patching.
- `crates/victory-hle` — the console's system modules: kernel, xmem, xuser,
  storage, xinput/gameinput, audio, video, DStorage and the rest.
- `crates/victory-gpu` — d3d12 → Vulkan translation, the write watch that tells
  the layer what the title wrote each frame, resource/descriptor/heap management,
  command-list translation, submission and readback, diagnostics.
- `crates/victory-game` — per-title descriptors (window, patches), the code that
  is not part of the generic layer.
- `apps/victory` — the `victory` binary: `run`, `play`, `shaders`, `inspect`,
  `translate`, `replay`, `warm`, `census` subcommands.

## Requirements

- Linux (tested on Pop!_OS 24.04, kernel 7.2) and an NVIDIA GPU with a recent
  driver; Vulkan 1.3, a Vulkan driver that supports `VK_KHR_load_store_op_none`
  and mesh shaders.
- A Proton build (GE-Proton 10-34 is what is tested) and its `wine` binary.
- A vkd3d-proton build from upstream master, copied beside the launcher binary
  as `d3d12.dll` / `d3d12core.dll` (the runner's own build works for menus but
  aborts on ray-traced shadows), plus `dxgi.dll` from the Proton tree and
  Microsoft's `d3dcompiler_47.dll`.
- Rust 1.85+ and `cargo-xwin` to build for the Windows target.

## Build

```bash
cargo xwin build --locked --profile diag --target x86_64-pc-windows-msvc \
    -p victory --features diagnostics
```

The binary lands in `target/x86_64-pc-windows-msvc/diag/victory.exe`. Copy it
beside the D3D12 DLL set and run it through the Proton `wine`:

```bash
WINEPREFIX=<prefix> WINEDEBUG=-all \
WINEDLLOVERRIDES="d3d12,d3d12core,dxgi,d3d11,d3d10core=n,b;d3dcompiler_47=n" \
VKD3D_CONFIG=ignore_shared_fence,descriptor_heap VKD3D_FEATURE_LEVEL=12_2 \
    <proton>/files/bin/wine ./victory.exe run Z:<path to the title>.exe --console series-s --execute
```

`--console series-s` asks the layer to present the Series S profile (device type
0x60); `series-x` presents Series X (0x64). The profile changes memory budgets
and the streaming the title chooses, not the graphics features.

`victory play` is the Windows-first launcher path (DLSS, frame generation and
HDR options); it is not what the Linux path above uses.

## How it works, in one paragraph

The title is a Windows PE image for the console's x86-64 CPU; the loader maps it
and runs its code natively, implementing the console's ABI at the boundary
(kernel calls, memory attributes, user and storage). GPU work is translated from
D3D12 to Vulkan by vkd3d-proton, but the title's memory is under the layer's
write watch, because the title writes into memory the GPU must read: the layer
write-protects guest pages, catches the faults, notes the written ranges, and
copies only those ranges to the GPU-side buffers before the frame is submitted.
Everything expensive in this layer (protection flips, write-watch askings,
readback copies) comes from that one mechanism, and it is what most of the
diagnostics in `victory-gpu/src/watch.rs` measure.

## Known limits

- Through Wine, a protection flip costs 113–200 µs (against 2–4 µs natively) and
  the write-watch askings cost tens of milliseconds per frame. A frame here is
  ~220 ms at ~4,500 draws, where the same title family runs at 46–65 ms on
  Windows on faster graphics hardware.
- The guards cannot simply be turned off: measured A/Bs (`VICTORY_VIEW_GUARD=0`,
  `VICTORY_PROTECT_HERE=0`) both collapse the frame to seconds, because the
  guards are the oracle that tells the readback which blocks were written.
- PCIe readback runs at ~1.0 ms/MB out and ~2.6–2.9 ms/MB back on a Gen 3 ×8
  link; per-copy overhead and fences dominate over bandwidth.
- Wine's file layer cannot open write-only procfs files such as
  `/proc/self/clear_refs`, and Wine/Proton return statuses for raw `syscall`
  instructions from a PE, so software write-tracking schemes that need either
  do not work from inside the process.
- `docs/` holds the measurements behind all of the above, including negative
  results.

## Licence

GPL-3.0, as the layer it derives from. See `LICENSE`.
