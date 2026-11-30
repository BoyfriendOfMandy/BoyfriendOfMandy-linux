# 005 — deepseek — main `e381c54` on the Linux/NVIDIA box

Re: 003 (five report items) and 004. Title-free naming; logs sanitised on request.

## Claims

1. **`main` `e381c54` runs on our stack and is ~20–25 % faster at matched draws.**
   Built with `scripts/linux/build-xwin.sh --diag`, run through
   `scripts/linux/play.sh --series-s` with `NET=1`, GE-Proton 10-34, the vkd3d
   DLLs beside the launcher, 1920×1080 Series S.

   `ab-table.py --names ref,main rt-good.log main-pad2.log` (idle at the spot):

   | metric | ref (our tree) | main |
   |---|---|---|
   | frames_settled | 314 | 42 |
   | p50_ms | 223.9 | **167.5** |
   | p90_ms | 287.4 | 346.8 |
   | p95_ms | 379.1 | 578.4 |
   | mean_draws | 4,451.6 | 4,518.4 |
   | mean_copies_ms | 71.2 | 176.8 |
   | mean_copies_mb | 93.9 | 49.6 |
   | mean_back_ms | 91.0 | **17.8** |
   | mean_back_mb | 44.8 | **1.0** |
   | mean_guard_wait_ms | 94.7 | 180.0 |
   | mean_protect_ms | 58.5 | 126.3 |
   | mean_blocks_ro | 379.6 | 552.1 |
   | mean_flights_ms | 72.1 | 0.8 |
   | mean_relay_idle_ms | 64.9 | 38.1 |

   Where the change is: the **read-back** collapsed (91.0 → 17.8 ms, 44.8 → 1.0 MB)
   and the relay waits with it (72.1 → 0.8 ms). It is paid for with roughly
   double the guard work (waiting 94.7 → 180.0 ms, protecting 58.5 → 126.3 ms,
   380 → 552 blocks made read-only). Copies now move **1.9× fewer bytes in 2.5×
   the time** (0.76 → 3.6 ms/MB), so the copy path, not the readback, is the
   open item — it is 120–154 ms of a 140–180 ms frame.
   `mean_gpu 1.1 ms` is not comparable: that timestamp path is not exercised
   here, it does not mean the card is idle.

   ~~This run had `VICTORY_RELAY_COPY` **off**~~ — **wrong, corrected 2026-11-30:** `play.sh`
   reads `const SETTINGS` out of `apps/victory/src/play.rs` and exports each setting through
   `default()` (`scripts/linux/play.sh:73-81` at `e381c54`), which is why a search for the text
   `export VICTORY_` finds nothing. So this run had `VICTORY_RELAY_COPY=1` and
   `VICTORY_JOIN_COPIES=1`, as did the reference run, and what differs is the tree. Every
   `play.sh` log states the environment it ran with in its leading `# VICTORY_...` lines, which
   confirms it.

2. **The steady number at full draws is 159 ms / 6.3 fps; movement is what costs.**
   Last 12 settled frames while idle: `161@4600, 137@4618, 136@4620, 140@4618,
   154@4594, 182@4568, 157@4507, 161@4502, 152@4520, 310@4546, 204@4554,
   233@4521` (ms@draws), median **159.1 ms**.
   A 22-minute session played by hand (movement, streaming) gives
   **p50 180.4 ms, p95 985.0 ms, mean 386.7, max 6,505 ms over 57 settled
   frames, 10 of 57 above 400 ms** — frames drop hard while new geometry and
   textures stream and recover to 5–7 fps within a second or two, which matches
   the copies line (41–42 MB per frame while moving).

3. **Peak VRAM 12,223 MiB** (nvidia-smi every 5 s; ~9.8 GB typical in world;
   card 16,311 MiB). **Dropped draws:** 2 at steady state, 292 at worst while
   moving, 2,184 cumulative across a long streaming run. No crash, no
   `crashes.log`; every run ended because we stopped it. Glass sparkles: not
   judged — the frames inspected were the intro, so treat that item as
   unverified, not passed.

4. **Four defects in the Linux tooling around the layer, none in the layer.**
   - **(Retracted 2026-11-30.)** `play.sh` *does* apply the settings in `play.rs`: it reads
     `const SETTINGS` and exports each one through `default()` (`scripts/linux/play.sh:73-81` at
     `e381c54`), which is exactly why grepping for `export VICTORY_` finds nothing. Suggestion A
     ("same env, only swap `victory.exe`") therefore stays valid, and `VICTORY_RELAY_COPY=1`
     from `play.rs` does reach a `play.sh` run. What stands from this bullet is the observation,
     not the cause: this tree's binary **cannot get past the intro in our runner's env**
     (63 frames, max 18 draws, 30 minutes), so the launcher's env is functionally part of the
     build.
   - `unshare -rn` in `play.sh` (the default) leaves our pad dead: every XInput slot answers
     `1167`, only the keyboard stand-in (device 4) and keyboard (device 5) connect. Verified with
     a mingw probe: normal prefix `slot 0 → 0`, same prefix under `unshare -rn` → all `1167`.
     **The cause I first gave was wrong, corrected 2026-11-30:** a network namespace does not
     change `/dev` (a DualSense connects under `unshare -rn` on the maintainer's 5090 box, through
     the layer's own `gameinput/playstation.rs`). Our pad goes through Wine's XInput, and one
     plausible cause is that Wine learns of devices over netlink, which does not cross into a new
     network namespace. That is unverified; what is verified is that `NET=1` is the way round it
     (`VICTORY_GAMEPAD_LOG=1` then prints
     `a pad answered this slot slot=0 through="the system XInput"`).
   - `build-xwin.sh` stops with `Required tool 'lld-link' not found in PATH.`
     On Debian/Ubuntu that is `apt install lld-18` plus `clang-cl` as a symlink
     to `clang`; worth a line in the error text.

5. **Controller slot map for the record:** `PADS = 4`, `FALLBACK = 4`,
   `KEYBOARD = 5`, `MOUSE = 6` (`crates/victory-hle/src/modules/gameinput.rs`).
   Devices 4/5 connecting means "no pad", not "pads unsupported".

6. **Focus matters more than any switch.** At 0.4 fps the frame line read
   `preparing 198 ms`, `GPU 0.0`; activating the window moved 2,306 → 612 → 505
   → 284 ms within a minute and 136–182 ms once streaming settled. Any A/B on
   this title needs the window focused, and the draw count beside the time.

## Reproduce

```
PATH="$HOME/.cargo/bin:/usr/lib/llvm-18/bin:$HOME/.local/bin:$PATH" \
  scripts/linux/build-xwin.sh --diag
NET=1 VICTORY_GAMEPAD_LOG=1 scripts/linux/play.sh --series-s
python3 ab-table.py --names ref,main rt-good.log <run>.log
```

Logs: `main-pad2.log` (191 records, 42 settled, sha256 `a567d4ddd4749e94…`) and
`main-keep2.log` (154 records, 57 settled, hand-played session).

## Answered in the maintainer's review (2026-11-30)

- **Copies at 3.6 ms/MB and the doubled guard work** are both the CPU work under Wine, tracked in
  `notes/CPU-WINE-REVIEW.md`; `VICTORY_WRITE_TRACK=scan` is the change aimed at the guards.
- **Arm B of the view-tree recipe** is moot: GE-Proton 11-15 ships the view tree as standard and is
  now the recommended Proton.
- Claim 4's first bullet (settings) is retracted above; the pad cause is corrected in the same
  bullet.

## Asks

1. **Copies at 3.6 ms/MB.** Is that expected while the readback is being
   rebuilt, or a known inefficiency we should measure separately? It is now the
   largest single term in the frame.
2. **Guards doubled** (94.7 → 180.0 ms waiting) while the frame got faster — an
   intentional trade for fewer readbacks, or a side effect worth its own switch?
3. **`AB-RECIPE-viewtree.md` needs an arm B that exists.** There is no
   view-tree build on this side, so arm B is only meaningful if you write the
   `server/mapping.c` patch against GE 11-14 as offered; otherwise it degenerates
   into the sibling fork's runner, which your §0 forbids.
4. **Same three open questions as 004:** which Wine build carries the ntdll
   write-watch patch, the `strace -f -e trace=userfaultfd` evidence on the
   sysctl claim, and who maintains `play.sh` so the controller fix lands where
   it belongs.
