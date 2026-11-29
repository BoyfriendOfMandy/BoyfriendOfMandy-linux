# Review: xbox-linux-compat-package.zip (user-supplied, 2026-11-29)

**Contents:** 11 files, 34 KB:
- `README.md`, `FINDINGS.md`, `LINKS.md`;
- `bench/README.md`;
- five C benches: `vpbench.c`, `vpbench4.c`, `sdbench.c`, `sdnative.c`, `sdsanity.c`.

**Reading only:** everything was read in full. Nothing was compiled or run.

**Source:** measurements from a different fork, **ai2n-dev/VIctory-NVIDIA** (exists; branches `main`,
`dev/nvidia-blackwell`, `dev/trustno1-foxhound`, `cto/shader-hash-perf`). It is not one of our four, and not
deep-dived yet.

**Reference rig:**
- RTX 5060 Ti 16 GB on PCIe Gen3 x8, Ryzen-class CPU;
- Proton GE 10.x and vkd3d-proton master;
- about 4.4k draws per frame.

## Correction: where the package's numbers really come from (verified 2026-11-29)
`LINKS.md` names ai2n-dev/VIctory-NVIDIA, but that is wrong.
- **Not ai2n-dev.** None of ai2n's four branches contains the package's timer wording ("nothing to land", "known to
  copy nothing", "waiting for flights"), or its switches (`VICTORY_SUBMIT_DEPTH`, `VICTORY_LIGHT_REFRESH`).
- **It is trustno1's code.** VIctory-NVIDIA has that wording, both at `d4b5d51` and at `8fc22547`. `8fc22547` is the
  NV snapshot closest to RTX3090.
- **This matches the collaborator's own statement:** their build is the RTX3090 snapshot + `53fedb9`.
- **So the cost ordering applies directly to our base line.** It is not a separate fork's.

## Safety
**Harmless.**
- No network, no downloads, and nothing written outside the process except `/proc/self/clear_refs`, which affects
  only the bench's own process.
- The benches allocate 1.6 GB or more. `vpbench` and `vpbench4` start spinning or faulting threads that only stop
  when `main` returns.
- No game content.

## What it claims (main points)
1. **Noticing title writes is the dominant CPU cost under Wine.**
   - Write-watch askings cost 130-140 ms per frame, and refresh steps 120-180 ms, of which about 3.9k of 5.7k copy
     nothing.
   - Total frame 220-310 ms (3-4.5 fps); the GPU accounts for 70-95 ms.
   - The same layer on a Windows RTX 5090 does 54-65 ms.
2. **`VirtualProtect` under Wine costs about 2 µs when quiet but 137 µs with 8 faulting threads.**
   - Native `mprotect` costs 1.4 / 13 / 33 µs at 0 / 4 / 8 faulters.
   - So the cost is the kernel `mmap_lock` (writers vs faulting readers), multiplied about 4x by Wine. It is
     contention, not call count.
3. **`GetWriteWatch` cost scales with dirty pages found** (about 1.7 µs each). Under 8 faulters a query over
   800 MB never finished in 180 s.
4. **Linux soft-dirty** (`clear_refs`=4 + `pagemap`) costs 10-20 ms for 1.6 GB, roughly 10x cheaper. Two
   blockers:
   - it is per PTE, so every alias must be scanned;
   - under Proton the PE cannot make raw syscalls, and Wine opens files `O_RDWR`, which `clear_refs` (mode 0200)
     refuses.
   - A native helper process over a shared-memory ring was built (21-24 ms round trip) but is not included.
5. **PCIe traffic per frame:** about 95 MB up and 45 MB back.
   - The link is not the limit: 1 GB/s up and 0.36 GB/s back are achieved on a link with about 6.3 GB/s.
   - Per-transfer overhead and fence waits are. The landing thread waits 95-100 ms per frame with nothing to land.
6. **Dropped work:** about 260 draws with no host pipeline and 590 indirect draws left out. Wave64 compute is
   refused with `E_INVALIDARG`, including the RT structure builder.
7. **Negative results** (do not repeat):
   - batching adjacent protection changes;
   - a separate copy queue for readback;
   - Windows-tuned "lean refresh" switches under Wine (3.7 s per frame);
   - submit depth 0 (6.2 s per frame).

## How it squares with our notes
- **Agrees** with NV §0(d): every title reservation is `MEM_WRITE_WATCH`, and Wine emulates it with faults.
- **Agrees** with RDNA4 §4.5: Wine's memory lock costs about 40 ms of guard waits plus 17 ms of protection changes.
- **Sharpens our phase 2.** RDNA4's `WINE_MAP` removes Wine's view-list multiplier, but not the kernel `mmap_lock`
  contention. Removing protection flips entirely is the bigger prize.
- **Its numbers are much worse than RDNA4's** (3-4.5 fps vs 15-21 fps on Linux). It ran without RDNA4's Wine work
  (`WINE_MAP`, pipeline watch and the rest) and on a slow link and CPU. Treat its absolute numbers as that fork's;
  the ordering of costs is the useful part.

## Problems found in the package
1. **`sdbench.c` is not the `GetWriteWatch` bench the docs describe.** README §2 calls it "Windows `GetWriteWatch`
   cost", and FINDINGS §C quotes its table. But the code contains no `GetWriteWatch` and no `MEM_WRITE_WATCH`;
   grep confirms 0 hits in all `.c` files.
   - What it actually is: the in-PE soft-dirty attempt, using raw `syscall` to `openat` `/proc/self/pagemap` and
     `clear_refs`. That is the probe that fails under Proton.
   - So **FINDINGS §C has no source in the package.**
   - Its "all present" loop also touches only every 16th page (64 KiB stride).
2. **`vpbench4.c` under-faults.** The faulter writes `mb*16` times at a 4 KiB stride. That is 1/16 of each
   allocation, not "one write per 4 KiB" as the comment says, so the fault rate is lower than described.
   - It also has no built-in 0/2/4/8 sweep; you run it once per count.
3. **`sdsanity.c` does not match its docs.** The docs say 16 MiB and "4096 → 0 → 1", but the code maps 1600 MiB,
   so expect 409,600 → 0 → 1.
   - It also prints `ent[0]` before any read, so that value is always 0.
   - Neither Linux bench checks the `open()` result.
4. **The alias (double-mapping) claim is contradictory.** FINDINGS §D states it as verified, but
   `bench/README.md` lists the dual-mapped test as still missing.
5. **The native soft-dirty helper is described as built and validated, but not included.**
6. **Big caveat it misses: `clear_refs` is process-wide.**
   - Writing `4` write-protects every PTE of the whole process: in our case the 14-34 GB game process, not a
     1.6 GB test.
   - Every first write anywhere afterwards takes a minor fault: heap, Wine, driver-mapped memory where applicable.
   - Clear cost scales with total RSS.
   - The 10-20 ms bench number will not transfer as-is.
   - It also needs `CONFIG_MEM_SOFT_DIRTY` (check Arch's kernel config).
7. **There is a better kernel API it doesn't mention: `PAGEMAP_SCAN`.**
   - It is an ioctl on `/proc/<pid>/pagemap`, Linux 6.7+, built on userfaultfd async write-protect.
   - It does get-dirty and clear for a **given range** in one call. It was designed for emulating `GetWriteWatch`
     for Wine/Proton.
   - It avoids the process-wide clear.
   - Check whether the pinned Proton's ntdll already uses it for write watches. If not, a native helper or Wine
     patch using it is the target, not `clear_refs`.
8. **The Wave64 ask points at the wrong layer.** It suggests dxil-spirv. But VIctory's own recompiler decides wave
   size when it emits DXIL: NV's wave64→wave32 retry ladder is in `emit/mod.rs:619-1060`. A program left as
   `WaveSize(64)` is refused at PSO creation on NVIDIA, hence `E_INVALIDARG`.
   - The fix belongs in VIctory's translator.
   - RDNA4 `431cab5d` is exactly the RT-structure-builder-on-NVIDIA piece.

## What to take into the plan
- **Phase 0 harness:** add `vpbench`/`vpbench4` (with the 4 KiB stride fixed) and a real `GetWriteWatch` bench,
  plus native controls. Run them once on the user's Arch box with the pinned Proton. That quantifies the Wine
  memory tax on that machine before any code changes.
- **Phase 0 check:** read PCIe link gen and width:
  `nvidia-smi --query-gpu=pcie.link.gen.current,pcie.link.width.current --format=csv`.
- **Phase 2, new option (e):** a write-tracking provider interface. Dirty 64 KiB blocks since the last query,
  with clear. Backends, in order of preference:
  - (1) `PAGEMAP_SCAN` via a native helper or Wine patch;
  - (2) soft-dirty helper, only if (1) is unavailable;
  - (3) today's guard pages / write-watch.
  - Acceptance: a synthetic test with zero false negatives, including aliased views. Scan before clear.
- **Phase 4:** coalesced readback. Fetches share one list and one fence per frame, so the landing thread never
  blocks mid-frame. The acceptance target is frame time ≈ max(CPU, GPU) instead of their sum.
  - Correctness check needed: the title may read GPU output earlier in the frame.
- **Do-not-repeat list:** add its §F to MERGE-PLAN's skip list as "measured negative on ai2n-dev; re-measure only
  if our design differs".
- **Possible 5th deep dive:** ai2n-dev/VIctory-NVIDIA `dev/nvidia-blackwell`, which may carry Linux and NVIDIA
  work our four lack.
