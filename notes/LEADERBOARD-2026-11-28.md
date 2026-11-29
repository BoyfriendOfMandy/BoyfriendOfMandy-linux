# Port tracker extract (vuyp.github.io/port-tracker)

**About the source:**
- Pasted by the user on 2026-11-29. Last check was 00:17 UTC on 28 Nov; the tracker is no longer updated.
- An AI-compiled page that reads projects' own READMEs. **Every figure is self-reported and unverified.**
- It counts rendered frames only (frame generation excluded).
- Playable bar: 20 fps and 30 min without a crash. Next goal: 30 fps for 1 h.

## Legal / risk signals in it (read before publishing anything)
- **The files come from a leak.** The projects work from a leaked Xbox build (posted 19 Nov), plus the executable
  (leaked 23 Nov). Take-Two's notice calls the build "stolen game files". It also argues that a project made to run
  it facilitates infringement even when users supply their own files.
- **A takedown hit the setting's whole fork network.** GitHub applied Take-Two's notice of 24 Nov to all 3,007
  repositories in it.
- **Two forks in our lineage have been removed.** Per PortWatch, GitHub removed VIctory-7900XTX and
  VIctory-Belobug-AMD, repositories *and owner accounts*, for ToS violations around 27 Nov. Several others stopped
  answering, reason unknown: Vertex, the console fork, Neptune+GDeflate, Port of the Americas, keylime, CGBJ.
- **Pressure beyond GitHub.** One private build's developer reported a letter from the publisher; Discord servers were
  removed; footage takedowns were reported.
- **Malware.** Downloads offered as "the title for PC" have carried malware.
- **The game phones home on crash.** Per one project, its crash reporter sends data to an outside server on each
  crash. Keep the layer's loopback-only network clamp (NV HLE `net.rs`), and consider blocking the prefix's network.

## Where our studied forks stand on the tracker
| Fork | Stage | Figures it reports |
|---|---|---|
| Vice-Tay | 7, playable by own report (only one) | 21.1 fps median over 30 min played (scripted pad inputs), RTX 4090, Series S. **Linux: about 20 fps on an RTX 5080 under Proton, from 2.7-4 before a Linux-side change.** View-record leak fix (16.7 GB after 70 min). Dev paused until 30 Nov. |
| VIctory-NVIDIA (our base) | 6 | 26-30 fps, opening rooms and first boat, RTX 5070, DLSS, 1440p Series X; no run length given |
| ReVIctory, RDNA4-linux, RTX3090, megafork, Kemerd, ai2n | not listed | — |
| VIctory-7900XTX / Belobug (in our lineage) | 6, repos removed | 13-17 fps; 5-8 fps |

## Not yet studied, possibly relevant to our goals
| Project | Why it might matter | Reported |
|---|---|---|
| **VI-BR-PORT** (edsuuu) | NVIDIA **8 GB** cards (RTX 30/40 low-VRAM goal) | 26.6-29.1 fps scripted, RTX 4060 Ti 8 GB, Series S 1080p; 12 min stable; "new base it doesn't name" |
| **vilocity** (voidopcode) | NVIDIA; **title watchdog wait limited to 12 s** (first-start kill); 26 programs dropped on 32-lane cards | 25 fps @ 9k draws, 28-29 @ 5k, RTX 5080 + 9950X3D, Series S; 12 min unattended |
| **HybridGt** (LowBacon) | VIctory-NVIDIA + own patches: **VRAM 5.6 GB vs 9.2 GB**, and 14.2 vs 5.8 fps | RTX 4070 Ti, scripted route |
| **CBL VIctory** | Vice-Tay's renderer on an RTX 5080 | 14.5 fps median over 73 min played, 1440p |
| **AnyXboxX / El1xr / Victory-United** | built on Vice-Tay's code; AnyXboxX tested on Linux | about 24 fps over 14 min, RTX 4070 SUPER |
| **victory-fork** (fxceless) | now based on VIctory-NVIDIA; memory gate keeps the card under budget; own RT | 10-12.6 fps with RT, RTX 4070 |
| **Kelvaroq** | a claimed memory layer: bookkeeping 18 s → 5 ms per heavy frame; card 22 ms with data in VRAM vs 140 ms copy loop. **Not public.** | — |
| **victory-rtx3060** | VIctory-NVIDIA on an RTX 3060 12 GB (RTX 30 data point) | 14-17 fps scripted |
| Linux-only projects: Scarlight, TuxBox, the setting Continued | AMD/Mesa or early stage | 0.1-3 fps or no world yet |

## RTX 30-series data points (for the 30/40/50 goal)
| Card | Build | fps | Conditions |
|---|---|---|---|
| RTX 3080 10 GB | an outside build of CGBJ code | 21.5-23 world, 29-30 cutscenes | Series S; no run length |
| RTX 3080 Ti | Victory-United | 10 | half render scale |
| RTX 3060 12 GB | VIctory-NVIDIA | 14-17 | scripted |
| RTX 3070 8 GB | victory-unified | 2-3 | 58 min stable |
| RTX 3060 | a port | 7-8 | — |
