#!/usr/bin/env bash
# Runs the test checklist's runs one after another (confirmations 008 to 012): the
# baseline first, then one switch each against it, every run through play.sh with
# FRAMES=1. What to send back goes into one file: each run's report
# (scripts/bench/frames.py report) and its frame times against the baseline's.
#
#   scripts/linux/playtest.sh [--list] [--dry-run] [--second] [RUN ...] [-- <args for play.sh>]
#
# RUN is one of the names --list shows (default: the runs marked "default", in that
# order). The baseline runs first whatever is named. These runs are never in the
# default list:
#   before    the Linux defaults of before 2026-12-01 (fast waits, the host's mmap,
#             the kernel noting writes, windows in card memory through the
#             resizable BAR and short-lived targets in memory of their own are
#             play.sh's defaults since; since session G also the alias views read
#             in place, alias copies in one step, the two reflection programs
#             paired and mimalloc)
#   writecheck every copy sent up checked: for the picture and the report's up-copy
#             check lines, not timed
#   cardwindows, native1440: whether the card waits for the bus or is held back by
#             pixels (an eGPU's narrow link: notes/PLAYTEST-2026-11-30-5090.md)
#   4knative, 4kdlssq, 4kdlssb, 4kdlssp: the render size and the upscaler at the
#             3840x2160 output (docs/linux-proton.md, "Render size and upscaler"):
#             the scene at the output's own size with no DLSS, and DLSS quality,
#             balanced and performance (2560x1440, 2227x1252 and 1920x1080 scenes)
#             through play.sh's PLAY_RES and PLAY_DLSS. The DLSS runs need NVIDIA's
#             files (scripts/linux/get-dlss.sh, once); each report's "picture" and
#             "DLSS" lines say what the run drew
#   nobar     windows back in the PC's memory: what play.sh's default of keeping
#             them in card memory through the resizable BAR buys, and its RAM
#   base2     the baseline again, last: what two runs with nothing changed differ
#             by, which a difference has to beat
#   cardspans how long the card itself works, by its own timestamps: whether play
#             waits for the card or for the processor
#   gputiming the card's time by command and by pipeline; slow, so not timed
#   aliascopy0 no alias copies: the most making them unneeded can give; the
#             picture goes wrong on purpose (stale sky and probe light)
#   ownstamps, lazytwins, awaited0, refusedkeep, guardbatch, takeblocks,
#   widenested, hashbackoff, rangememo, library0, cardall, waterlight0, hostfloat,
#   floatshort, shadowlit, fenceglobal0, twinbias:
#             the fork batch of 2026-12-01
#             (notes/FORK-SWEEP-2026-12-01.md), one switch each
#   nanscrub0, scrubbits, scrubinf, raymisskeep: for the coloured strips in strong
#             light (the picture, at a spot that shows them; notes/PLAYTEST-2026-11-30-5090.md)
#   wide71883, wide34992: the two refused reflection programs given the wave-wide
#             form again (11-30: each breaks the picture; 7168dd78 did not, and has it now),
#             with VICTORY_PAIRED_FOR empty (play.sh pairs the two since session G)
#   unpaired  the two reflection programs in their own form again: what play.sh's
#             default of the paired form (notes/PAIRED-FORM-PLAN.md) buys; the two are
#             translated again
#   pairedest the reflection estimate in place of the sky's light, with the ray-miss
#             program run, on the paired default (notes/REFLECTIONS-INPUTS-PLAN.md A1)
#   cap30     the title's 30 fps cap again: play.sh sets no cap since session H
#   aliascast0, aliasdirect0, heapsys: play.sh's defaults of session G
#             turned off one at a time: what each buys on this PC
#   constonce0, digestaes0, twinbias0, hostfloat0: play.sh's defaults of session H
#             turned off one at a time (twinbias0 and hostfloat0 translate again:
#             hostfloat02 is hostfloat0's second start, the one to judge it by)
#   libsamplers pipelines with static samplers kept in the library: the first
#             minute, and graded light (the fork review of 2026-12-02)
#   thin3     three list threads, for a six-core processor
#   noticerev0, noticeheap0, texlook0, texretry0: the stand-in fixes of session I
#             (on by default) turned off one at a time
#   widenv0   indirect dispatches on NVIDIA capped at 65535 groups again: play.sh's
#             default of session I turned off
#   opaquegrey, planes, smallcopy, noquery, pageask: session I's switches that are
#             off by default
#   pageslots DirectStorage writes make the texture slots under them due again:
#             stand-in assets and textures that stay stale (the picture)
#   nothingnull texture views the title places at address 0 read zeros, not the grey
#             stand-in: white or grey surfaces that never get a texture (the picture)
#   objects   the texture pass makes targets, depth and unordered-access textures
#             whose views sit in the heap: white surfaces, and the card memory
#   sampledmarks, sampledfirst: shaders mark the slots they read by index (the
#             report says which stand-ins draws read), and with sampledfirst such
#             a slot is looked at first and a texture object behind it made;
#             sampledfirst is compared with sampledmarks, which run first
#   pool0     every texture an allocation of its own, none cut from a block: do
#             miscoloured or garbled textures go away without the pool (the picture)
#   alias1    short-lived targets sharing pages, the layer's default on a card of
#             20 GB or less: what memory of their own buys on a larger one
#   alias0    memory of their own on a card of 20 GB or less: the picture, against
#             the card memory it takes at world entry
#   bigdirect only in a session of its own on a release build, baseline and all:
#             VICTORY_EXE=<release victory.exe> scripts/linux/playtest.sh bigdirect
#             (the diag build's allocator keeps no big blocks: there it is the
#             baseline again)
#   viewsplit, tablesame, findindex, keptapart: the translation of the title's
#             lists, where a processor profile has our layer's time (the views
#             table's lock, table entries gone through again, the walk for the
#             buffer that holds an address, the dynamic slots' lock), one switch
#             each, off by default; translocks: the four at once; abtransl: the
#             three that can turn inside a run
#   viewgates the views table's lock taken through a gate for each reading thread
#             (our own, for the same lock as viewsplit: one run each, and the
#             better of the two stays)
#   flushhook, flushcheck: the title's cache-line flush handed to the layer
#             (docs/reverse-engineering.md, "The title's flushes"): flushhook the
#             hook alone, for what it costs; flushcheck the census on a diagnostics
#             build, not timed: per area, the bytes the write tracking found
#             changed that no flush covered (the report's last window; the log has
#             every window)
#   texcap50, texcap70, poolsmall, abpoolsmall, softviews0, titlecommitted,
#   mapthreads0, mapruns, ambient0, relaycopy0: the independent audit's
#             measurements of play.sh's own defaults (card memory as a fill line,
#             64 KiB small textures, soft views, what the title is told of its
#             memory, the mapping pool, the ambient stand-in, the relay's copy queue)
#   relayeach, abrelayeach: the title told of its frame as soon as the flights
#             ahead of its signal have landed (row 17 of the tracker), as a run of
#             its own and as an in-run A/B
#   clamponce to rootreach (the rows after abbeside): the independent
#             audit's fixes (notes/NEXT-SESSIONS-AND-BATCH.md), each behind a
#             switch that is off unless a run asks for it. An ab row turns its
#             switch inside one run, every 10 s (the adoption test for a small
#             effect). boundwaits translates every shader again, so boundwaits2
#             is the run to judge; eventcheck, eventcheckall and askgroupcheck
#             count on a diagnostics build and are not timed (auditcounts runs the
#             first and last together); smallbatch runs the fixes each under a
#             millisecond together; rootreach records how far each program reads
#             each root view, and translates every shader again
#   barwin12, barwin16: windows of title memory in card memory through the
#             resizable BAR up to 12 and 16 GiB, not play.sh's 6 GiB, each with
#             the card stamps on and compared with cardspans (run cardspans first)
#   placeprobe whether card memory can be moved to an address Wine gave the process
#             and stay card memory there (the place probe lines of the log)
#   windowreach0 root views refreshed to the end of their 4 MiB cell, not 2 MiB past it
#             (whether the tracking costs fall with the window; the picture may break)
#   rootcallers which title functions bind root views (the root view callers lines)
#   finals, bufobj, takenrings, abfinals, abbufobj, finalscheck: the final copy
#             classes ported from the larp project, one switch each (the finals
#             lines of the log, every 300 presents); finalscheck on a diagnostics
#             build, not timed
#   larp, larpchecks: every part of the memory redesign ported from the larp
#             project at once (VICTORY_LARP=1), and the same with its checks on
#   arch, archold, archchecks, archbatch1: the build plan of 2026-12-06 at once
#             (VICTORY_ARCH=new), named off, with every check on (not timed), and on
#             batch mode 1; then each part alone on the layer of today (feednotes,
#             copysend, textures, copyback, inplace, tables, addrmap, permanent,
#             viewtable, listcuts, planskip, relayshort, chunked, elide, merge2,
#             clamp2, pairedall, computeq, threads16), arch without each part
#             (archno...), and in-run A/B rows of arch (abarch...)
#   archgputiming: arch's card time by command and pipeline (not timed); archdred: arch
#             naming where the card stopped if it hangs or faults (not timed)
#   archprofile, archoldprofile: arch and archold profiled (not timed): where the frame
#             goes lane by lane from the run alone, and the wall (scripts/bench/lanes.py)
#   archspanslists, archoldspanslists: arch and archold with the card stamps around each
#             list and on the copy queues (not timed): where the card time inside our
#             submissions goes, by kind of list and between lists (lanes.py too)
#   pager     the streaming pager's resource maps from an arena of plain memory and
#             streamed buffers as pieces of the layer's (the pager and pieces lines)
#   gpurocheck, gpuroskip, lazycompare, lazynarrow, pagesbeside, abbeside: the
#             memory-tracking switches of notes/TRACKING-COSTS.md, all off unless
#             asked for. gpurocheck first: gpuroskip is only safe where it finds
#             nothing. lazynarrow is judged against lazycompare
#   heapsys   the system's heap: play.sh asks for mimalloc since session G, which
#             only a build with it linked in has (build-xwin.sh --diag, not with
#             --no-mimalloc; a release build with --mimalloc). The report's "heap:"
#             line says which heap the run was on
#
# Each run: the same save; get to the same spot, in control; then, the window
# focused and hands off, 70 s by a timer (10 s to settle, then the 60 s measured)
# and quit at once (Alt+F4). Each run is measured over its last 60 s, ending 2 s
# before its end (frames.py --last 60), however long its title screen and load
# took; a run quit late or early measures another scene, which the draws a
# frame beside the frame times show. Environment as play.sh (PROTON,
# GAME_EXE, VL_HOME, ...); VICTORY_ADVISOR_FIRST is 0 unless set, so the F2 panel
# does not draw over a measured run, and VICTORY_MEMORY_MAP is 0 unless set: the
# diag build's walk of the whole address space every sixth memory line takes
# Wine's memory lock, which guards, faults and write-watch asks wait for.
#
# --second runs the second session's runs (marked "second" in --list) after the
# baseline: switches that exist and wait for one run each (confirmation 013).
#
# Out: $VL_HOME/logs/playtest-<stamp>.txt (paste it as it is).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
PLAY_SH="${PLAY_SH:-$SCRIPT_DIR/play.sh}"
FRAMES_PY="$REPO_DIR/scripts/bench/frames.py"
LANES_PY="$REPO_DIR/scripts/bench/lanes.py"

# name|switches|in the default list|what it answers|compared with (default base; - not timed)
RUNS_TABLE='base||yes|the baseline (008 run 1, 009 run 1)
meshlink|VICTORY_MESH_LINK=1|yes|oversized mesh shaders linked to their pixel program (009 run 2)
pieces|VICTORY_PIPELINE_PIECES=1|yes|pipelines from pieces, graphics; fills the list of stages that fail (009 run 3 B)
refusing|VICTORY_PIPELINE_PIECES=1 VICTORY_PIPELINE_PIECES_REFUSE_UNTRANSLATED=1|yes|the same, refusing those stages (009 run 3 C; after pieces)
meshstrict|VICTORY_MESH_OUTPUT_STRICT=1|yes|which dropped draws are oversized mesh shaders (008 Q24)
gpucheck|VICTORY_GPU_ONLY=check|yes|whether title code writes the render-target pool (008 run 2)
bigdirect|VICTORY_BIG_DIRECT=1|no|big allocations outside the heap lock (008 run 6); a release build only, see --help
heapsys|VICTORY_HEAP=|no|the system heap again, as before session G (the play.sh default asks for mimalloc: 4.9 percent more fps there, within what two baselines differ by): frame times, preparing, and per frame the heap calls; on a build without mimalloc both runs are on the system heap
cap30|VICTORY_FRAME_INTERVAL_US=33333|no|the title 30 fps cap again (the play.sh default sets no cap since session H, as the Windows launcher does): fps and frame times against base, to tell what the cap held back
dswake|VICTORY_DSTORAGE_WAKE=one|yes|one DirectStorage worker woken per command (008 run 6)
batch1|VICTORY_INDIRECT_BATCH=1|yes|a dispatch ends a batch of clamped indirect arguments (the launcher sets 2, which keeps it open until the title waits): whether the sea surface still drops out for a frame, and what it costs (011)
picked|VICTORY_PICKED_WRITES=1|yes|buffers shaders write through views they pick are declared: torn or flashing triangles (011)
rtresolve|VICTORY_RT_RESOLVE=1|yes|ray-tracing resolve passes run, every ray a miss: magenta blocks and stepped bars in shade; its first run builds ~1,000 more pipelines, so its frame times are slow at first (011)
writecheck|VICTORY_UPCOPY_CHECK=1|no|every copy sent up checked against title memory, on the defaults (the kernel noting writes among them): the picture, and the up-copy check lines of the report; not timed (the check is slow)|-
base2||no|the baseline again, last: what two runs with nothing changed differ by, which a difference has to beat
cardspans|VICTORY_CARD_SPANS=1|no|how long the card itself works on our submissions, by its own timestamps (the report card stamps line): whether play waits for the card or for the processor; two timestamp lists around each submission, so a little slower
nanscrub0|VICTORY_NAN_SCRUB=0|no|the NaN scrub off (the launcher sets 1): do the coloured strips in strong light go, or turn into black or white blotches? It is part of the shader key, so every shader is translated again and the first minutes are slow
scrubbits|VICTORY_NAN_SCRUB_BITS=1|no|an image store keeps the bits of an integer (a mask with every bit set, a packed texel), only the NaN and infinities arithmetic makes are scrubbed (mandy 60507626e): the picture where the strips are; shaders translated again
scrubinf|VICTORY_NAN_SCRUB_INF=1|no|an infinity held at 65504 with its sign, not made 0 a channel at a time (mandy 9c31718bc): does an overflowing warm light keep its colour instead of turning green or blue; shaders translated again
raymisskeep|VICTORY_RAYMISS_KEEP=1|no|the reflections ray-miss program run (left out by default): coloured sparkles on glossy or backlit surfaces turning into white grain mean texels the left-out miss never writes
wide71883|VICTORY_WAVE_WIDE_FALLBACK_SKIP=068786c4b7e04851,0ffd3b911e35e7d0,1069ceb574bc92ca,34992f2b65a789a5,3c9d23fa83d63d43,4031c6c05fa7ec48,441c0b3940ddfa2d,6547aeeef562cc81,780546beec578f2c,81c535cf85fd9fd5,cdaa46da629ca631 VICTORY_PAIRED_FOR=|no|one of the two refused reflection programs, 71883e40 (the opaque temporal resolve), given the wave-wide form again (the other eleven of the translator list stay without it): what it breaks (11-30: glowing green and red eyes); shaders translated again; VICTORY_PAIRED_FOR empty, as play.sh pairs the two since session G
wide34992|VICTORY_WAVE_WIDE_FALLBACK_SKIP=068786c4b7e04851,0ffd3b911e35e7d0,1069ceb574bc92ca,3c9d23fa83d63d43,4031c6c05fa7ec48,441c0b3940ddfa2d,6547aeeef562cc81,71883e40620a567a,780546beec578f2c,81c535cf85fd9fd5,cdaa46da629ca631 VICTORY_PAIRED_FOR=|no|one of the two refused reflection programs, 34992f2b, given the wave-wide form again (the other eleven of the translator list stay without it): what it breaks (11-30: red and green strips on glass); shaders translated again; VICTORY_PAIRED_FOR empty, as play.sh pairs the two since session G
before|VICTORY_GPU_ONLY=0 VICTORY_WINE_MAP=0 VICTORY_WRITE_TRACK=off VICTORY_WINDOWS_BAR_MB=0 VICTORY_ALIAS_TARGETS=1 WINEFSYNC=0 WINEESYNC=0 WINENTSYNC=0 VICTORY_ALIAS_CAST=0 VICTORY_ALIAS_DIRECT=0 VICTORY_PAIRED_FOR= VICTORY_HEAP= VICTORY_FRAME_INTERVAL_US=33333 VICTORY_CONSTANTS_ONCE=0 VICTORY_TWIN_BIAS=0 VICTORY_HOST_FLOAT=0 VICTORY_DIGEST_AES=0 VICTORY_INDIRECT_WIDE_NV=0|no|the Linux defaults before 2026-12-01 (no fast waits, no host mmap, guards in place of the kernel noting writes, windows in the PC memory, short-lived targets sharing pages; and none of session G: alias copies through a buffer, the reflection programs in their own form, the system heap, the 30 fps cap): what the defaults buy on this PC; on one whose processor is its limit, the most; the two reflection programs are translated again
cardwindows|VICTORY_CARD_WINDOWS_MB=4096|no|up to 4 GB of the title memory its draws read (windows) copied to the card, not 1 GB, where they are not in card memory through the resizable BAR already (the play.sh default; on a PC without one, all of them): on a narrow link (an eGPU, 4 lanes) whether the card waits for the bus; the report card idle and fps
nobar|VICTORY_WINDOWS_BAR_MB=0|no|windows back in the PC memory, as before 2026-12-01 (play.sh keeps them in card memory the processor writes through a resizable BAR, where the card offers it): what that default buys on this PC, and the RAM it saves (frames.py windows on the framelog: ram_resident_mb)
alias1|VICTORY_ALIAS_TARGETS=1|no|short-lived render targets and UAV textures sharing 64 KiB pages, as the layer does by default on a card of 20 GB or less (on a larger one it gives each memory of its own): do the coloured strips and the glitter on the boat come back; the card memory it saves (frames.py windows: vram_used_mb)
alias0|VICTORY_ALIAS_TARGETS=0|no|short-lived targets each in memory of their own on a card of 20 GB or less, where the layer shares their pages by default: the strips, glitter and face mosaic gone, against a world-entry freeze when the 3 GB more puts the textures over their budget (confirmations/025): the first minutes in the world and the report texture queue lines
native1440|VICTORY_NATIVE_1440P=1|no|the output made at 2560x1440, not 3840x2160 (less than half its pixels; the scene is 2560x1440 either way, so only the passes at the output size shrink): whether the card is held back by pixels; fps and card idle
4knative|PLAY_RES=4k PLAY_DLSS=off VICTORY_SCENE_NATIVE=1|no|the 3840x2160 output from a scene of the same size, through the title own temporal pass, with no DLSS (the default draws the scene at 2560x1440: 2.25 times its pixels here): what the scene pixels alone cost the card; the report picture line, fps, the card time and the picture
4kdlssq|PLAY_RES=4k PLAY_DLSS=quality|no|DLSS quality at the 3840x2160 output: a 2560x1440 scene, as the default has, upscaled by DLSS in place of the title own temporal pass (NVIDIA files: scripts/linux/get-dlss.sh): what the upscaler alone changes; the report picture and DLSS lines, fps, the card time, and the picture (edges, hair, water, trails behind moving things)
4kdlssb|PLAY_RES=4k PLAY_DLSS=balanced|no|DLSS balanced at the 3840x2160 output: a 2227x1252 scene, three quarters of the default scene pixels: the report picture and DLSS lines, fps, the card time, and the picture
4kdlssp|PLAY_RES=4k PLAY_DLSS=performance|no|DLSS performance at the 3840x2160 output: a 1920x1080 scene, 56 percent of the default scene pixels: the report picture and DLSS lines, fps, the card time, and the picture
unpaired|VICTORY_PAIRED_FOR=|no|the two reflection programs in their own form again, as before session G (the play.sh default pairs them: 6.5 percent more fps there, no glowing eyes, no mosaic on faces, no glitter on glass): the picture at glass, glasses, faces and eyes; the two are translated again
pairedest|VICTORY_RAYMISS_KEEP=1 VICTORY_AMBIENT_SPECULAR=1 VICTORY_AMBIENT_SPECULAR_BOUND=1|no|the reflection estimate written over the miss program sky light, with the miss program run, on the paired default (notes/REFLECTIONS-INPUTS-PLAN.md A1): reflections back with no sky glare and no white grain, and no green or purple vehicles; runtime switches only
gputiming|VICTORY_GPU_TIMING=1 VICTORY_D3D12_DRED=1|no|each list of a submission run and timed on its own, every command noted: the card time by command and by pipeline in the report, the heaviest first; slow (the lists do not overlap, and every command is written out), so not timed|-
aliascopy0|VICTORY_ALIAS_COPY=0|no|no alias copies on the card (7 ms a frame in session E): the most that making them unneeded can give (notes/CARD-TIME-PLAN.md); the sky and probe light go stale, so the picture is not the point; fps and the report card lines
aliasdirect0|VICTORY_ALIAS_DIRECT=0|no|the alias copies that stay made through a buffer again, as before session G (the play.sh default makes them texture to texture: 15.5 percent more fps on its own there): fps; with aliascast0, the copies of session E
aliascast0|VICTORY_ALIAS_CAST=0|no|the R9G9B9E5 views copied out of the R32 texture again, as before session G (the play.sh default reads them in place: 16.1 percent more fps there, the sky and room light as before): the report alias cast lines and fps
ownstamps|VICTORY_OWN_STAMPS=1|no|the layer own lists timed on the card: sends, compares, preludes, present (mandy 281280d3f): the report line our own lists on the card, against the 15 ms of the card busy frame no command carries
lazytwins|VICTORY_LAZY_TWINS=1|no|depth twins made lazily again, as before (play.sh now makes them at first use, upstream 4ffb47bb): blocks of stale content coming back
awaited0|VICTORY_PIPELINE_AWAITED=0|no|pipelines made in the order asked again, as before (now one a frame waits for jumps the queue, mandy ffd3681b2): stalls on first entry to new places
refusedkeep|VICTORY_REFUSED_KEEP=1|no|write-watch askings the kernel refuses are not asked again for 64 frames, and read-only view memory is not asked (upstream b36fff9e, 897b0f92; under Proton on an RTX 4070 SUPER, kernel asks 34 to 7-17 ms, preparing -5 ms): ask and preparing in the report
guardbatch|VICTORY_GUARD_BATCH=1|no|each submission guards its refreshed view ranges in one go (foxhound 8ecf5ab5; guards 156 to 60 a frame there): protect, guards lock waits and preparing in the report
takeblocks|VICTORY_TAKE_BLOCKS=1|no|written pages go up by the 4 KiB blocks that changed (mandy d920d850d; 27 to 10 MB sent a frame there, frame -1.7 ms): copied MB and copy in the report
widenested|VICTORY_WIDE_NESTED=1|no|a refresh job does its own nested copies in place instead of queueing them behind other buffers (VIctory-RDNA 69ebdaf): copy and preparing in the report
hashbackoff|VICTORY_TEXTURE_HASH_BACKOFF=1|no|quiet guarded textures hashed one turn in 16 (mandy b8bd37111; frame -0.8 to -1.7 ms there): preparing, and textures that change late
digestaes0|VICTORY_DIGEST_AES=0|no|guarded textures hashed with folded multiplications again, as before session H (play.sh hashes them with AES rounds: the same decisions, 23.5 to 70-139 GB/s): copy and preparing ms
rangememo|VICTORY_RANGE_MEMO=1|no|ranges already compared are not read again (upstream 8ab3c034, 7ada6b27; about 60 MB a frame there): copy and preparing in the report
constonce0|VICTORY_CONSTANTS_ONCE=0|no|constant buffers of the same bytes filled again for every table that shows them, as before session H (play.sh fills them once in a list: +4.8 and +3.3 percent there): fps, and colours loading late
library0|VICTORY_LIBRARY=0|no|no host pipeline library: pipelines come from vkd3d-proton and the driver disk cache only (Vice-Tay d9d53e70: under Wine on NVIDIA the library pipelines were compiled again at every launch): the first minute fps and stalls; run it twice in a row
libsamplers|VICTORY_LIBRARY_STATIC_SAMPLERS=1|no|pipelines with static samplers loaded from and kept in the pipeline library, not made again every start (about 1,200 compiled per start, tapin): the first minute and the opening cutscene; the picture where light is graded (posterized light in steps with green and magenta fringes was what NVIDIA on Windows did before the samplers were made in one order)
thin3|VICTORY_THIN_THREADS=3|no|three list threads, not eight (for a six-core processor: VIctory-Neo had frames over 50 ms about halved on a six-core stand-in, fps about the same): frames over 50 ms and fps
noticerev0|VICTORY_NOTICE_REVISIT=0|no|placed textures not revisited once after their list of memory notices overflowed, as before session I (on since: every placed slot made due once after a drop, klbf): grey stand-ins and low-detail characters early on against base
noticeheap0|VICTORY_NOTICE_PER_HEAP=0|no|the memory notices read by the first view heap alone, as before session I (on since: each heap reads them from its own cursor, vinividivici): placed textures that stay stale where the title uses a second heap
texlook0|VICTORY_TEXTURE_LOOK_MS=0|no|a slot whose memory is away looked at again only every pass or 256 frames, as before session I (on since: about every 4 s by the frame clock, VIctory-RDNA): grey stand-ins against base, and preparing
texretry0|VICTORY_TEXTURE_RETRY=0|no|a texture refused for want of card memory refused for good, as before session I (on since: tried again after 500 ms, never at the budget, ruff-lab): missing textures, most on 16 GB cards
opaquegrey|VICTORY_STANDIN_OPAQUE=1|no|the 1x1 grey stand-in made opaque (its alpha was 0.5, which flips alpha-tested foliage in and out; SlaktarnVI): the distant trees flickering, against a solid grey card until a texture arrives
widenv0|VICTORY_INDIRECT_WIDE_NV=0|no|indirect dispatches on NVIDIA capped at 65535 groups again, as before session I (play.sh lets them run as wide as the device says since: the title tile list of 67440 lost its last 1905 tiles, the lowest of the picture, a smear over the boat in every run without it): the bottom of the picture and fps
planes|VICTORY_PLANE_LOCKLESS=1|no|single-level planes the processor writes read without the runtime mapping lock first, kept only when no mapping change overlapped the read (foxhound PLANE_PIN, made safe): preparing while scenes stream in
smallcopy|VICTORY_SMALL_COPY=1|no|copies under 1 KiB by SSE2 moves inside the fault range, not rep movsb (upstream 36c23d49: 64 B at 1.4 to 4.8 GB/s, Ryzen 7 3700X): copy and preparing in the report against base
noquery|VICTORY_FAULT_NO_QUERY=1|no|a write fault waiting while another thread opens its block asks Windows nothing, trusting a bit the opening set (foxhound: the fault handler 29-30 to 7 ms a frame summed over the title threads): faults and preparing in the report
pageask|VICTORY_PAGE_ASK=1|no|a fault asks about its one page (QueryWorkingSetEx) before the whole region (VirtualQuery; VIctory-Neo: title threads fault time 17 to 3 ms a frame): faults and preparing in the report, whether GE-Proton answers one page cheaper
abfaults|VICTORY_AB=10,VICTORY_FAULT_NO_QUERY,VICTORY_PAGE_ASK|no|inside one run, each switch on and off every 10 s in all four ways (a fault that waits trusts the opening, a fault asks about its one page): stay 5 minutes in the world; the A/B turns lines of the report, not the comparison with base
abcopy|VICTORY_AB=10,VICTORY_SMALL_COPY,VICTORY_RANGE_MEMO|no|inside one run, small copies by SSE2 and the range memo on and off every 10 s: stay 15 minutes in the world (session I stayed 5 and had 8 cycles; a switch is adopted if faster in three quarters of 20 or more); the A/B turns lines of the report
abguards|VICTORY_AB=10,VICTORY_GUARD_BATCH,VICTORY_REFUSED_KEEP|no|inside one run, guards taken in one go and refused askings kept, on and off every 10 s (both lost single runs in session H with their own counters better: judged again inside a run): stay 5 minutes in the world; the A/B turns lines of the report
abconst|VICTORY_AB=10,VICTORY_CONSTANTS_ONCE|no|inside one run, the constants filled once of session H on and off every 10 s (its play.sh default is set aside while it turns): stay 5 minutes in the world; the A/B turns lines of the report
pipewait|VICTORY_PIPELINE_WAIT_MS=10000|no|draws wait up to 10 s a frame for a pipeline being made instead of being left out after 500 ms (as XLauncher sets it): the black walls and floors of the prologue, and its hitches
notrips|VICTORY_LOOP_TRIPS=0|no|every loop cut at its stage cap again, as before the translator batch (play now runs loops whose count the program fixes to that count: 256 and 512 where pixel loops were cut at 128): specular light, reflections and the checkered window reflections against base; it translates again
cubearr0|VICTORY_CUBE_ARRAYS=0|no|cube arrays read as plain cubes again, as before the translator batch (play now decodes 8 x slice + face): reflections and the sky and light probes against base; it translates again
glassssr|VICTORY_GLASS_SSR=1|no|glass takes the screen-space reflection pre-pass of the title, as opaque surfaces and water do (one byte of the title code changed at load, its bytes checked by hash first; ReVIctory b1d65e8b): do the window reflections lose their checkered pixels, or glitter green and purple; the log line glass SSR should say patched
sweepfirst0|VICTORY_SWEEP_FIRST=0|no|the heap buffer refreshes back in the list that began the pass, as before (on since: the first list of the frame submitted that reads them carries them, ReVIctory b2a3e09a): objects that vanish for a frame, stale scene data, distant trees flickering against base; and anything that now looks a frame late
texatonce0|VICTORY_TEXTURES_AT_ONCE=0|no|slots written after the frame texture passes wait for the next frame again, as before (on since: made by the next list that picks views, a pass of at most 4 ms, ReVIctory dddc21cb): grey stand-ins, white faces and late colours in the prologue against base; the report grey stand-in line and preparing
abheap|VICTORY_AB=10,VICTORY_SWEEP_FIRST,VICTORY_TEXTURES_AT_ONCE|no|inside one run, the two heap timing fixes on and off every 10 s: what they cost the processor (most of all on a six-core one): stay 5 minutes in the world; the A/B turns lines of the report
cardall|VICTORY_CARD_ALL=1|no|every title buffer given a copy on the card, not only those of 64 KiB and up (in upstream 11-30 benchmark set; session G: 1.1 percent more fps, within the noise, left off for the card memory a 16 GB card lacks): fps, card memory
pool0|VICTORY_TEXTURE_POOL=0|no|every texture the title fills an allocation of its own again, none cut from a 64 MiB block (pool.rs; a piece used again holds what the texture before it left there until every level of the new one is uploaded, an allocation of its own starts empty): do miscoloured or garbled textures, or a face with the lettering of another texture, go away against base at the same spot; slower while the world loads (an allocation a texture), so judge the picture, not the fps; the report stand-ins by cause line
nothingnull|VICTORY_NOTHING_NULL=1|no|texture views the title places at address 0 (views of nothing: no texture can come for them) read zeros, not the grey stand-in with alpha 0.5 they get for the whole run by default (descriptor/host.rs nothing_null; the refused slots of the stand-ins lines): white or grey trees, faces and bridges and the pink and green distant stand-ins against base at the same spot, and anything that turns black; the report stand-ins lines
objects|VICTORY_OBJECT_TEXTURES=1|no|the texture pass makes the host copy of a target, depth or unordered-access texture whose view it finds in a heap slot, at most 16 a pass and only with room on the card (descriptor/host.rs object_textures; by default such a texture is made when a list first names it, and one a shader only picks from the heap by index never is: the object slots of the stand-ins by cause line): white surfaces against base; the card memory (frames.py windows: vram_used_mb), since every such texture is made, read or not; the report texture objects lines
sampledmarks|VICTORY_SAMPLED_MARKS=1|no|shaders mark the slots they read textures through by an index they work out (sampled.rs): the report line the grey stand-in, picked by index says which stand-ins draws read that way; fps is what the marks cost, the run sampledfirst is judged against; shaders translated again
sampledfirst|VICTORY_SAMPLED_MARKS=1 VICTORY_SAMPLED_FIRST=1 VICTORY_OBJECT_TEXTURES=sampled|no|a slot shaders read while it shows the stand-in is looked at first by the next texture pass, and a texture object behind it gets its host copy (those only: objects makes every one): walls whose textures come late, white faces and trees against sampledmarks, run before it (shaders as sampledmarks translated them); the report picked by index and texture objects lines|sampledmarks
pageslots|VICTORY_PAGE_WRITES=1|no|a DirectStorage write also makes the placed textures picked by index under it due again, not only the guarded blocks (watch.rs page_writes, bits 1 and 2; by default a texture slot is checked again only 4, 12, 40, 120 and 400 frames after its upload): grey stand-in assets, missing walls, a cutscene outfit that comes and goes; the report texture queue lines, since bit 2 once flooded the queue
waterlight0|VICTORY_WATER_LIGHT=0|no|the water two tiled light programs left out (upstream default on 32-lane cards since 11-29): fps at the boat, and how much darker the water looks
hostfloat0|VICTORY_HOST_FLOAT=0|no|max, min, med3 and the legacy multiply in the console form again, as before session H (play.sh writes them as plain host operations on NVIDIA: +8.1 and +6.4 percent on its second start): its first start, translating again
hostfloat02|VICTORY_HOST_FLOAT=0|no|hostfloat0 again, right after it: its second start, on the translations its first start made: the fps to judge it by
floatshort|VICTORY_MINMAX_NONZERO=1 VICTORY_MED3_CLAMP=1|no|float min and max with a non-zero constant and med3 of constants in shorter code with the same bits (mandy 52db6f8d4): fps; shaders translated again
shadowlit|VICTORY_SHADOW_RAYS_LIT=1|no|shadow rays lit again while no ray-tracing structures are built, as before (now they count as blocked, upstream 8e53c2c5): does a regular grid of white dots in shade come back; shaders translated again
fenceglobal0|VICTORY_UAV_FENCE_GLOBAL=0|no|programs that write only through global stores without the UAV fence at group barriers, as before (now counted, VIctory-RDNA 7bc31e7): what the fences cost the card; shaders translated again
twinbias0|VICTORY_TWIN_BIAS=0|no|raw buffer-view twins that do not begin on 16 bytes made null again, as before session H (play.sh keeps them with a bias: null twins 700 to 8 a frame, +5.0 and +3.3 percent there): the raw twins line, and the picture; it translates again
viewsplit|VICTORY_VIEW_SHAPES_SPLIT=1|no|the shapes of placed views under a lock of their own, the table of views in hash tables, a resource forgotten without the table taken alone (upstream 9a8249b2: on an RTX 5090 D the views lock wait -52 percent, 20.15 to 21.78 fps; the processor profile has views_read at 34.6 ms a frame at the boat and 51.0 on the street, summed over the list threads): fps, and the list threads ms in the report line of submissions (the waits for the views lock are in the log, in the 5-second line of the pass over textures picked by index)
tablesame|VICTORY_TABLE_SAME=1|no|an entry of a table not made afresh is left as it is when the list brought the same record up to date for the same reader with nothing changed since (upstream 426f5764): fps, the report line table entries not made afresh with how many were left, and the picture (textures that stay stale or grey where a table is read twice)
findindex|VICTORY_FIND_INDEX=1|no|the buffer that holds an address found in a sorted index with a tree of the greatest end over it, not by a walk over the 64 nearest (Darner 1f84fae: translating list calls -12 percent thread time there): fps, and the list threads ms in the report line of submissions; the same buffer is found either way
keptapart|VICTORY_KEPT_APART=1|no|the dynamic descriptor slots of a list go back in batches, the table of heaps taken once a list and the slot lock once for 64 tables, not once each for every table (the aim of Darner 65fd27b, lock wait -61 percent there; the batch is upstream 72b7f1cc): fps, and the list threads ms in the report line of submissions; which slots a table gets is unchanged
viewgates|VICTORY_VIEW_GATES=1|no|the table of views read through a gate of the reading thread own, 32 reader-writer words in place of one that every list thread writes at every read (gates.rs; not from another tree: the profile has views_read, which only takes that lock shared, at 34.6 and 51.0 ms a frame): fps, and the list threads ms in the report line of submissions; against base and against viewsplit
translocks|VICTORY_VIEW_SHAPES_SPLIT=1 VICTORY_TABLE_SAME=1 VICTORY_FIND_INDEX=1 VICTORY_KEPT_APART=1|no|the four translation switches together (viewsplit, tablesame, findindex, keptapart): what they give at once, against the sum of the four runs
abtransl|VICTORY_AB=10,VICTORY_TABLE_SAME,VICTORY_FIND_INDEX,VICTORY_KEPT_APART|no|inside one run, the three translation switches that can turn while the title runs, on and off every 10 s in all eight ways (viewsplit is read once at the start: its own run): stay 10 minutes in the world; the A/B turns lines of the report
flushhook|VICTORY_FLUSH_HOOK=1|no|the title cache-line flush hooked (one function of the title, its bytes checked by hash first; its calls recorded in a buffer a thread and drained once a frame, the lines not written back): what the hook alone costs, fps and frame times against base; the report flush hook line says whether it took, and the flushes line the calls and bytes a frame
flushcheck|VICTORY_FLUSH_HOOK=1 VICTORY_FLUSH_CHECK=1|no|the flush census, on a diagnostics build: every refresh of a host copy compared with the title flushes, per area by the key the reports use (the memory hooks keep their address map for it): the bytes found changed, those a flush covered, and those none did (not: 0 over a long run means the flushes are a complete list of that area changes); slow, so not timed; play several minutes, the log has a line a window|-
gpurocheck|VICTORY_GPU_RO_CHECK=1|no|the check for gpuroskip, first: everything shaders declare written stays declared, and a stretch the compares find changed inside memory the title asked for as read-only to the GPU is warned of and counted (shadow.rs gpu_ro_check_found; upstream 62312dfd): the frame line GPU-read-only title memory in shaders declared writes must end with 0 changed stretches wholly in such memory, and says how many MB a frame gpuroskip would leave out; not timed|-
gpuroskip|VICTORY_GPU_RO_SKIP=1|no|memory the title asked for as read-only to the GPU (the front of its 174 MiB constants heap) left out of what shaders are declared to write (upstream 62312dfd, Darner GPU_RO_SKIP: +16 percent when processor-bound and +5.8 percent when card-bound on an RTX 3080 there); only after gpurocheck found nothing: fps, flights_wait and preparing in the report, the frame line MB left out, and constants or skinned figures going wrong
lazycompare|VICTORY_LAZY_COMPARE_MB=64|no|of a card copy of 64 MiB and up (the constants heap) a submission compares only the pieces written lately, those about to be sent up and a sweep of 128 more (upstream f7cc776d, Darner LAZY_COMPARE_MB: about 2.2 GB of card reads a frame there): the card time and the compare passes line of the report; what shaders write there for the first time reaches title memory up to a sweep late
lazynarrow|VICTORY_LAZY_COMPARE_MB=64 VICTORY_LAZY_NARROW=1|no|with lazycompare, steps wait for flights only where such a copy was written lately (upstream f7cc776d and e3985af9, Darner LAZY_NARROW: planning of steps on the card 7.4 to 1.7 ms there): flights_wait and preparing in the report, against lazycompare and base; constants that look a frame old|lazycompare
pagesbeside|VICTORY_PAGES_BESIDE=1|no|a DirectStorage write into physical pages leaves the guards of the blocks under it and tells them as written by a bit (watch.rs pages_beside; not from another tree): protect, faults and the guards lock wait in the report, the frame line writes behind the guards (blocks told with their guards left); textures or models that stay stale after streaming in would be its fault
relayeach|VICTORY_RELAY_EACH=1|no|the relay lands only up to and with the first signal or fence write that tells the title, so the title learns its frame is done before the flights behind it land (ImTaneax bd79bb1 via mandy; the busiest title thread waits for such a fence most of each frame): fps and frame times against base, and the report relay line (flights a landing); nothing to win where the card is the wall
abrelayeach|VICTORY_AB=10,VICTORY_RELAY_EACH|no|inside one run, relayeach on and off every 10 s: stay 5 minutes in the world, at the boat or the street; the A/B turns lines of the report (the adoption test for a small effect)
texcap50|VICTORY_TEXTURE_ROOM_PERCENT=50|no|host texture copies made only up to half the card budget, not up to the line near the whole of it (the independent audit: card memory is a fill line set by policy, not need): card memory in the report and the frame log, stand-ins by cause, late textures, fps; what the title needs against what the layer keeps
texcap70|VICTORY_TEXTURE_ROOM_PERCENT=70|no|as texcap50, with the line at 70 percent of the budget|texcap50
poolsmall|VICTORY_POOL_SMALL=1|no|small textures placed in 4 KiB pieces of their block, not 64 KiB each (play.sh sets 0, a workaround for another vendor; a sibling fork measured 4 KiB at 3.4 GB less card memory and 3.2 GB less PC memory): card and PC memory, picture, fps
abpoolsmall|VICTORY_AB=10,VICTORY_POOL_SMALL|no|inside one run, poolsmall on and off every 10 s: stay 5 minutes in the world, streaming; the A/B turns lines of the report
softviews0|VICTORY_SOFT_VIEWS=0|no|title views no longer kept in the books of the runtime alone (play.sh sets copies): with the host mmap and the kernel scan on, the costliest tracked area is asked by the scan, not guarded (the independent audit); guards lock waits, protect, faults, fps, and freezes at scene cuts (the reason soft views were added)
titlecommitted|VICTORY_TITLE_COMMITTED=1|no|the title told its own committed memory when it asks how much it uses, not that of the whole process (about twice its limit; the independent audit): views shown a second, late textures, card memory, fps; the log line the title asks how much memory it uses says whether it asks at all
mapthreads0|VICTORY_MAP_THREADS=0|no|title views mapped by the calling thread, not by the pool of mapping threads (play.sh sets 1; the pool was tuned for another path): the view lines of the log, title threads kernel time, fps
mapruns|VICTORY_MAP_RUNS=1|no|a run of pages mapped as one view, not one view a page: the view lines of the log, kernel time, fps
ambient0|VICTORY_AMBIENT=|no|the ambient light stand-in off (play.sh sets 0.8; its gather pass is fixed card work every frame): fps, the card stamps if on, and where the picture loses light
relaycopy0|VICTORY_RELAY_COPY=0|no|the relay fetches over the drawing queue again, not a copy queue (play.sh sets 1; the session record has its reverse at -24 percent here, a collaborator measured it slower): fps and the relay line
abbeside|VICTORY_AB=10,VICTORY_PAGES_BESIDE|no|inside one run, pagesbeside on and off every 10 s: stay 5 minutes in the world, streaming (drive or fly); the A/B turns lines of the report
clamponce|VICTORY_CLAMP_ONCE=1|no|a batch of clamped indirect arguments stays open past dispatches that store to no buffer (audit 4.1): fps, the card time, and per frame the indirect commands bounded and the dispatches that left a batch open (copy statistics lines); the picture where indirect draws are (meshes, tiled light, water, the sea surface)
clamponce1|VICTORY_INDIRECT_BATCH=1 VICTORY_CLAMP_ONCE=1|no|the same on batch mode 1, which has no stale clamps of its own (mode 2, the launcher value, lost the sea surface for a frame now and then): against batch1, how much of the mode 2 speed it gives back|batch1
abclamponce|VICTORY_AB=10,VICTORY_CLAMP_ONCE|no|inside one run, the clamp kept past dispatches that store to no buffer on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
rootintern|VICTORY_ROOT_INTERN=1|no|host root signatures interned by their blob (bind by change stage 1): frame times against base; pipelines made at start against the base (a silent rebuild of the pipeline library would show there; the library names are meant to be unchanged); in a diagnostics build the stage 0 lines give root signature sets a frame and root signature objects against blobs
scanbuf|VICTORY_SCAN_BUFFER=1|no|the kernel write tracker gives each page-map scan room for 4096 runs in a list kept between askings (audit 4.7, section 5 item 15): frame times and the submitting thread kernel time against base (play.sh sets VICTORY_WINE_MAP=1 and VICTORY_WRITE_TRACK=scan)
askindex|VICTORY_ASK_INDEX=1|no|ranges being asked about kept in order, and a waiting thread woken only when an overlapping range is let go (audit section 5 item 14): frame times, and the ranges column of the lock waits line, against base
slotblocks|VICTORY_SLOT_BLOCKS=1|no|a list takes the dynamic descriptor slots of its tables a block at a time (64 doubling to 1024) and hands them out without the heap lock, the rest given back at its close (audit 4.6, slice 03 3.2): fps, the list threads ms in the report line of submissions, and in a diagnostics build the dynamic slots line (tables asked, ms searching); refused tables must not rise
abslotblocks|VICTORY_AB=10,VICTORY_SLOT_BLOCKS|no|inside one run, slotblocks on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
hostqueries|VICTORY_HOST_QUERIES_KEPT=1|no|answers of host objects that never change (a host copy buffer address and flags, a view heap first handle, a list newer interfaces) kept beside the object, not asked of the driver at every bind (audit section 5 item 2): fps and the list threads ms in the report line of submissions; a small item, expect noise
abhostqueries|VICTORY_AB=10,VICTORY_HOST_QUERIES_KEPT|no|inside one run, hostqueries on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
targetviews|VICTORY_TARGET_VIEWS_KEPT=1|no|render target and depth views kept beside their textures and used again, not made afresh at every target change and clear (audit section 5 item 3): fps and the list threads ms in the report line of submissions; the picture must be the same (a stale view would draw into the wrong target)
abtargetviews|VICTORY_AB=10,VICTORY_TARGET_VIEWS_KEPT|no|inside one run, targetviews on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
memcpysize|VICTORY_OWN_MEMCPY=2|no|memcpy and memmove by size (short copies by overlapping moves, middle ones by AVX2, rep movsb into an aligned destination from 4 KiB, streaming stores from 4 MiB): memcpy ms in the profile, wide and relay lines
dspworker|VICTORY_DSP_WORKER=1|no|reverb and the speakers in the world (TVs, phone calls) computed on a thread of ours instead of the title audio thread: listen for crackles, gaps or late echoes indoors and near a TV; the report title thread times against base
xordetile|VICTORY_XOR_DETILE_TABLES=1|no|XOR texture layouts detiled by per-axis tables with the same bytes: compare texture_ms, stand-ins and loading time
onepass|VICTORY_REFRESH_ONE_PASS=1|no|refresh copies that compare take each page in one pass, same bytes and ranges as before: copy and refreshes ms in the report, wide lines
onepassblocks|VICTORY_TAKE_BLOCKS=1 VICTORY_REFRESH_ONE_PASS=1|no|the same with every written page compared by 4 KiB (more pages go the one pass): against takeblocks, copy and refreshes ms in the report|takeblocks
abonepass|VICTORY_AB=10,VICTORY_REFRESH_ONE_PASS|no|inside one run, refreshes in one pass on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
boundwaits|VICTORY_BOUNDED_WAITS=1|no|the translation wait loops that had no bound (the half meet of a console wave, the LDS subtract and float min and max loops) left after 2^20 tries (audit 4.3 item 2): its first start, translating every shader again (a preload with the same switch first, PRELOAD=1, where the session has time), so its frame times are not the ones to judge|-
boundwaits2|VICTORY_BOUNDED_WAITS=1|no|boundwaits again, right after it: its second start, on the translations the first start made: the fps and frame times to judge it by (expected the same as base, since the bound is never reached in normal play), and no device loss
linebyqueue|VICTORY_LINE_BY_QUEUE=1|no|the line of submissions kept by queue: each queue first entry found without a walk over the line, and fewer locks a step (audit section 5 item 11): fps, and the submitting thread and lock waits lines against base
ablinebyqueue|VICTORY_AB=10,VICTORY_LINE_BY_QUEUE|no|inside one run, the line kept by queue on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
keysnapshot|VICTORY_KEYBOARD_SNAPSHOT=1|no|the keyboard read in one call a poll instead of about 244: walk, drive and use the menus with the keyboard and check no key sticks or goes missing, also a key held while the title starts; the report Wine and wineserver time against base
eventcheck|VICTORY_EVENT_CHECK=1|no|the event census, on a diagnostics build: at every asking of the write tracking, the bytes found written in the textures the layer made for placed views compared with the events the layer saw (storage requests, remaps, views made real, landings, layer copies, file reads), per area by the key the reports use and per writer (the memory hooks keep their address map for it): found, named, not named (title store, left open, forgotten, none seen) and never (0 over long runs at the boat and on the street means the area can be tracked by its events); slow, so not timed; play several minutes while streaming, the log has a line a window|-
eventcheckall|VICTORY_EVENT_CHECK=all|no|the event census for every area the memory hooks know (the reservation the title maps its pages into too): which writer dominates each area, and what is never named; slow, so not timed|-
stagingrecord|VICTORY_STAGING_IN_RECORD=1|no|texture staging states kept in each texture record under its own lock instead of one global map, so making a staging buffer for one texture no longer holds up every recording thread (audit section 5 item 17): fps and the list threads ms in the report line of submissions
sendbar|VICTORY_SEND_BAR=1|no|the bytes submissions send up written into card memory through the BAR, alone: measured on 2026-11-25 (card copies 5.4 to 0.4 ms of card time, the submitting thread 8 to 9 ms against 3) before the fill went to the helper threads, not since; the report card copies and taking lines, card time and fps against base
sendbeside|VICTORY_SEND_FILL_BESIDE=1|no|the bytes submissions send up moved by the helper threads while the submitting thread records the list that sends them, the thread waiting only before the list goes: the report taking line (the thread time) and fps against base; the picture must not change
sendbarbeside|VICTORY_SEND_BAR=1 VICTORY_SEND_FILL_BESIDE=1|no|the two together, the audit item: card memory through the BAR with the fill beside the list; card copies and taking lines, card time and fps against sendbar (and base)|sendbar
absendbeside|VICTORY_AB=10,VICTORY_SEND_FILL_BESIDE|no|inside one run, sendbeside on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
absendbarbeside|VICTORY_SEND_BAR=1 VICTORY_AB=10,VICTORY_SEND_FILL_BESIDE|no|inside one run with the BAR sends on, the fill beside the list on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
freecontainers|VICTORY_FREE_CONTAINERS=1|no|vertex and compute shader containers let go once their host pipelines are made (audit 4.9): the memory line (shader containers kept) and resident memory against base, over the same minutes of play; the picture must not change
abfreecontainers|VICTORY_AB=10,VICTORY_FREE_CONTAINERS|no|inside one run, containers let go in alternate phases: frame times only, since what is let go stays let go; stay 5 minutes in the world; the A/B turns lines of the report
onepool|VICTORY_ONE_POOL=1|no|one pool of helpers with a slot each for every spread of work, and a bounded 50 us wait awake for the caller (audit section 5 item 10): frame times, the submitting thread time and the wide and landing lines against base
abonepool|VICTORY_AB=10,VICTORY_ONE_POOL|no|inside one run, the one pool on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
fencewaiters|VICTORY_FENCE_WAITERS=1|no|a blocking fence wait sleeps in the fence list of waiters and is woken only by a write that reaches its value (audit section 5 item 13): the report line blocking fence waits (how many, and how many woken early without the switch), fps and frame times against base
abfencewaiters|VICTORY_AB=10,VICTORY_FENCE_WAITERS|no|inside one run, fencewaiters on and off every 10 s: stay 5 minutes in the world, at the boat or the street; the A/B turns lines of the report
relaywalk|VICTORY_RELAY_WALK=1|no|the relay finds what it can land by walking the line to the first flight not run, not by a vector of every fence in the line made each turn under the line lock (audit section 5 item 12): fps and the report relay line against base; expected within the noise
abrelaywalk|VICTORY_AB=10,VICTORY_RELAY_WALK|no|inside one run, relaywalk on and off every 10 s: stay 5 minutes in the world; the A/B turns lines of the report
askgroupcheck|VICTORY_ASK_GROUP=check|no|stage 4a of the submit restructure: one write-watch asking for the submissions queued together checked against each one own asking, nothing changed: the report line on that asking must show 0 ranges written in between since the start over a long run at the boat and the street before stage 4b is built; the maybe count says how much the watch cannot tell; not timed|-
smallbatch|VICTORY_HOST_QUERIES_KEPT=1 VICTORY_TARGET_VIEWS_KEPT=1 VICTORY_STAGING_IN_RECORD=1 VICTORY_ASK_INDEX=1 VICTORY_SCAN_BUFFER=1 VICTORY_RELAY_WALK=1 VICTORY_FENCE_WAITERS=1|no|the audit fixes each under a millisecond by its own pull request, all at once (a single run cannot show one of them against the swing between bases): the list threads ms and the submitting thread time in the report against base, then fps; any that loses goes to its own A/B row
auditcounts|VICTORY_EVENT_CHECK=1 VICTORY_ASK_GROUP=check|no|eventcheck and askgroupcheck in one long run on a diagnostics build: several minutes at the boat, then driving on the street; their census lines; not timed|-
rootreach|VICTORY_ROOT_REACH=1|no|on a diagnostics build every load through a root view records how far it reads (tracker row 63, audit 4.2 and open question 9): the root-view reach line once a second names the heaviest program and root parameter pairs with their reach, the windows the layer refreshes, reads past a view (a correctness finding, also warned once a pair) and how much of the windows was never read; its first start translates every shader again (a preload with the same switch first, PRELOAD=1); one long run at the boat, then driving on the street; not timed|-
barwin12|VICTORY_WINDOWS_BAR_MB=12288 VICTORY_CARD_SPANS=1|no|windows of title memory kept in card memory the processor writes through the resizable BAR up to 12 GiB, not the 6 GiB play.sh sets, with the card stamps on (Session S on the street: the 6 GiB were full, vram_bar_windows_mb 6144 with 11 GB of the card budget free; a replay with every buffer in card memory had the submissions 19 % shorter on the card; the 6 GiB themselves gave +23 % in session G): the card stamps line against cardspans, vram_bar_windows_mb and shared_used_mb in the frame log, fps; windows still go there only while a fifth of the budget is free|cardspans
barwin16|VICTORY_WINDOWS_BAR_MB=16384 VICTORY_CARD_SPANS=1|no|as barwin12 with 16 GiB: whether more helps, or the fifth of the budget kept free stops it first|cardspans
placeprobe|VICTORY_PLACE_PROBE=1|no|whether card memory the processor maps can be moved to an address Wine gave the process and still be card memory there (tracker row 64, notes/PLACE-PLAN.md section 3): once, 60 presents into the run, on a thread of its own, for 64 MiB and 1 GiB, the place probe lines of the log say PASS or FAIL for each step (the move, the card reading what the processor wrote there, the processor reading what the card wrote, Wine calls on the address, the move back) and a RESULT line; needs VICTORY_WINE_MAP=1, which play.sh sets; any spot; not timed|-
windowreach0|VICTORY_WINDOW_REACH_KB=0|no|a root view without a length refreshed, asked about and guarded to the end of its 4 MiB cell, not 2 MiB past it (Session T: about 95 % of those windows never read): whether the guards lock waits, protect, faults, refreshes and the asking fall with the window; the picture may break where a stream lies past the cell (meshes without bodies), which is expected; not for adoption|-
rootcallers|VICTORY_ROOT_CALLERS=1|no|which of the title functions bind root views (one call in 64 sampled, by the offsets of their call chain): the root view callers line of the log, every 300 presents; diagnostics builds; not timed|-
rootsizes|VICTORY_ROOT_SIZES=1|no|the first part of the memory redesign ported from the larp project: the two root view setters of the engine hooked, so each root view brings up to date only the size the engine gave it, not all that is left of its copy at every bind (Session T: about 95 percent of those bytes never read): fps, the guards lock waits, protect, faults, the refresh asked for line, and the root sizes line of the log (binds with a size against without, MB by size against MB to the end); the picture (meshes without bodies would mean a shader reads past the size of the engine)
abrootsizes|VICTORY_AB=10,VICTORY_ROOT_SIZES|no|inside one run, root view sizes from the setters of the engine on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report, and the root sizes line of the log says each phase
finals|VICTORY_FINALS=1|no|a part of the memory redesign ported from the larp project: the buffers of the write-combined heap of the title copied once from the close of a write lock to the next lock, nothing asked about them in between (the buffer creation, lock, unlock and releases of the title hooked, their bytes checked by hash first): fps, the guards lock waits, protect, faults and the refresh asked for line, and the finals lines of the log every 300 presents (ranges made final, copied once, passed over unasked, ended and why); the picture (stale or flickering geometry and constants would mean a write the title makes outside its locks: run finalscheck)|base
bufobj|VICTORY_BUFOBJ=1|no|the buffers the processor writes and the card only reads, in the write-combined and coherent heaps, copied once at their creation and again at each close of a write lock, nothing asked about them in between (larp port, the same hooks as finals): fps and the tracking costs as for finals, and the buffer objects line of the log (objects in the class, made final again at a close, left the class by a read lock, shader writes or a copy-back: expected near 0); the picture|base
takenrings|VICTORY_TAKEN_RINGS=1|no|the buffers the card writes in the write-combined heap (an unordered-access or copy destination bind, and the members of four kinds of ring) kept on the card only, nothing snapshotted, compared or put back, title memory sent up whole at their creation and at each close of a write lock (larp port; read once, the A/B does not turn it): fps, the landing and copy-back lines of the report, the taken part of the finals lines (taken, sent up at a close, read locks on taken buffers since the start: expected 0); the picture at the boat (the water) and in ray-traced reflections (the instance rings)|base
abfinals|VICTORY_AB=10,VICTORY_FINALS|no|inside one run, the final ranges of the write-combined heap passed over and not, every 10 s (the ranges are kept either way, so each phase is safe): stay 5 minutes in the world on the street; the A/B turns lines of the report, and the finals line says which phase was on
abbufobj|VICTORY_AB=10,VICTORY_BUFOBJ|no|inside one run, the buffer objects passed over and not, every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report, and the finals line says which phase was on
finalscheck|VICTORY_FINALS=1 VICTORY_BUFOBJ=1 VICTORY_TAKEN_RINGS=1 VICTORY_FINALS_CHECK=1|no|the check of the final copy classes, on a diagnostics build: the title bytes of every final range hashed at its first copy and again once a frame (at most 32 MB a frame) while a copy passes over it and when a write lock opens over it: the finals checked line of the log, and a warning for each range whose bytes changed while final (expected none: each is a write the title makes outside its locks, which the copies would miss); slow, so not timed; play several minutes in the world|-
heapfeed|VICTORY_HEAP_FEED=1|no|the graphics heap of the larp project: the 174 MB constants heap is one buffer in card memory, fed from title memory only where the title states a range written (cache write-backs through the flush hook, the frame heap flip, transient pages at enqueues and kicks, material constants, the record pool, draw packets, instance lists); no refresh, guard, compare or landing for it, so nothing waits for flights on its account; table constants on 256 bytes bound where they are, the constant uploads patched to 256 bytes: fps, flights_wait, the guards lock waits, protect and faults in the report, the fed graphics heap line of the log every 300 presents (ranges and MB fed by kind, refused, constants in place) and the heap events line; the picture (stale or flickering constants, materials or meshes would mean a write the title never states); read once, so no A/B run
heapfeedfills|VICTORY_HEAP_FEED=1 VICTORY_HEAP_FEED_FILLS=1|no|as heapfeed with the table constants of the heap filled from title memory at submission as before and the constant uploads not patched: if heapfeed breaks the picture and this run does not, the cause is a constant bound in place before the title states it|heapfeed
heapfeedcheck|VICTORY_HEAP_FEED=1 VICTORY_HEAP_FEED_CHECK=1|no|the fed heap checked (diagnostics build): a model of every byte that went up, compared with title memory at each flip and with the ranges each submission asked for: the lines of the log on the fed graphics heap at the flip and at a submission say what the title wrote and never stated; slow, not timed|-
pager|VICTORY_PAGER=1|no|the second part of the memory redesign ported from the larp project, larp group A: the resource maps of the streaming pager come from an arena of plain write-watched memory, committed and decommitted at each hand-out, in place of physical pages mapped into two windows (mip levels stay in the windows of the title), and streamed buffers are pieces of buffers of the layer, their bytes uploaded once at creation and at each vertex copy fill, never refreshed, asked about or copied back; placed whole or not at all, the log says which: fps, the guards lock waits, protect, faults, memory used (process and card), the pager and pieces lines of the log every 300 presents (arena committed and decommitted MB, hand-outs, pieces made and live, MB uploaded, binds served by pieces, fallbacks, writes refused and broken invariants both expected 0), the picture (geometry missing, stretched or flickering, glass and vehicles that deform), and streaming while driving fast (holes, pop-in)|base
larp|VICTORY_LARP=1|no|the whole memory redesign ported from the larp project at once (root sizes, final copy classes, buffer objects, taken rings, the fed graphics heap, the pager and pieces): the title tells the layer what it writes instead of the layer watching; fps, ms per frame, the guards lock waits, protect, faults, the refresh asked for line, RAM and card memory, and every part line of the log; the picture, and streaming while driving|base
larpchecks|VICTORY_LARP=1 VICTORY_FINALS_CHECK=1 VICTORY_HEAP_FEED_CHECK=1|no|as larp with the checks of the final copy classes and the fed heap on (diagnostics build): when larp shows a wrong picture, which part let title bytes go stale; not timed|-
arch|VICTORY_ARCH=new|no|every part of the build plan of 2026-12-06 at once (event-fed memory, described binding, batched card work; the larp ports among them): fps, ms per frame, every lane of the report, the tiers line and the new columns of the frame log; the picture, streaming while driving|base
archold|VICTORY_ARCH=old|no|the build plan named and turned off: the layer of today, for the A against arch with the same build|base
archchecks|VICTORY_ARCH=new VICTORY_ARCH_CHECK=1 VICTORY_FINALS_CHECK=1 VICTORY_HEAP_FEED_CHECK=1|no|as arch with every check on (diagnostics build, not timed): when arch shows a wrong picture, the check lines name the class, address and frame of a write the title never stated; watch the sea surface (batch mode 2)|-
archbatch1|VICTORY_ARCH=new VICTORY_INDIRECT_BATCH=1|no|as arch on batch mode 1 (mode 2, the launcher value, lost the sea surface for a frame now and then): what the mode costs under the build plan|arch
archprofile|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_OWN_STAMPS=1|no|arch profiled (not timed: the stamps cost a little): where its frame goes lane by lane, from this run alone (lanes.py): the title, the list threads, the submitting line by stage, the helpers, Wine, the card working and waiting for us, our own lists on the card, the relay; and the wall, the lane that takes most of the frame. Stay in the world on the street for the last minute|-
archoldprofile|VICTORY_ARCH=old VICTORY_CARD_SPANS=1 VICTORY_OWN_STAMPS=1|no|archold profiled the same way: the lanes of the layer of today, against archprofile|-
archgputiming|VICTORY_ARCH=new VICTORY_GPU_TIMING=1 VICTORY_D3D12_DRED=1|no|arch with each list of a submission run and timed on its own, every command noted: the card time of the new layer by command and by pipeline in the report, the heaviest first, beside that of gputiming on the layer of today; slow, so not timed|-
archdred|VICTORY_ARCH=new VICTORY_D3D12_DRED=light|no|arch with the breadcrumbs of the card and the faulting address kept: if the card hangs or faults, the report names the list and the command it stopped in, and the address it faulted at; not timed|-
archspans|VICTORY_ARCH=new VICTORY_CARD_SPANS=1|no|arch with the own stamps of the card around each submission (not timed): its work inside our submissions and the longest one, the reference of the archspans rows of the same batch|-
archspansold|VICTORY_ARCH=old VICTORY_CARD_SPANS=1|no|archold with the stamps of the card (not timed): the card work of the layer of today, against archspans|-
archspansnocuts|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_LIST_CUTS=0|no|archspans without list cuts (not timed): whether the extra card work of the new layer goes with them|-
archspansmerge2|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_INDIRECT_MERGE=2|no|archspans with executions joined at level 2, out of new since Session X5 (not timed): its card work|-
archspansclamp2|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_CLAMP_ONCE=2|no|archspans with the clamp after the writing pass, level 2, out of new since Session X5 (not timed): its card work|-
archspansnotextures|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_TEXTURES=0|no|archspans with textures and the pager the old way (not timed): whether the extra card work goes with them|-
archspansnocopyback|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_COPYBACK=0|no|archspans with read-backs the old way (not timed): whether the extra card work goes with them|-
archspansnoheapfeed|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_HEAP_FEED=0|no|archspans without the fed graphics heap (not timed): whether the extra card work goes with it|-
archspansnocutsmerge|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_LIST_CUTS=0 VICTORY_INDIRECT_MERGE=0|no|archspans without list cuts and with executions joined as today (not timed): if the two share the extra card work, neither alone shows it|-
archspansasync|VICTORY_ARCH=new VICTORY_CARD_SPANS=1 VICTORY_ASYNC_QUEUE=on|no|archspans with the host compute queue (not timed): the card work of both queues with it|-
archspanslists|VICTORY_ARCH=new VICTORY_CARD_SPANS=lists|no|arch with a pair of the own stamps of the card around each list of a submission and on the copy queues (not timed): where the card time inside our submissions goes, by kind of list (the title lists, preludes, sends, compares, the steps done on the card, the present, the direct queue waiting for the copy queue, the rest) and between lists (within one call, and from one call to the next), with the lists, calls and submissions a frame; and each copy queue working, with its copies and MB a frame (the report lines card stamps by list, between lists and on the copy queue, and the lanes; the log says once whether copy queues can stamp). The card stamps line stays: against archspans it says what the stamps around each list add|-
archoldspanslists|VICTORY_ARCH=old VICTORY_CARD_SPANS=lists|no|archold stamped the same way (not timed): the card time by kind of list and between lists, and the copy queues, of the layer of today, against archspanslists|-
feednotes|VICTORY_FEED_NOTES=1 VICTORY_HEAP_FEED=1|no|a part of the build plan alone on the layer of today, A1: the written ranges of the fed heap noted on the title threads and copied by a drain at the submission and a worker, not on the title threads (heapfeed line; title thread time)|base
copysend|VICTORY_COPY_SEND=1 VICTORY_UPLOAD_QUEUE=1 VICTORY_HEAP_FEED=1|no|a part of the build plan alone on the layer of today, A2: copies a title event made final go on the copy queue straight into the card buffer when no list still to run reads them with the fed heap on to give it title-final ranges (without one nothing goes straight) (submitting thread time, flights_wait; against heapfeed)|heapfeed
textures|VICTORY_TEXTURES=1|no|a part of the build plan alone on the layer of today, A3: textures and mip levels on the card fed at the title events, the pager in its full mode (texture lines; the picture: stale or missing textures, pop-in)|base
copyback|VICTORY_COPYBACK=1|no|a part of the build plan alone on the layer of today, A4: readback objects read by the title directly, copied back at its read locks (landing lines; the picture where the title reads back)|base
inplace|VICTORY_IN_PLACE_PAGES=1|no|a part of the build plan alone on the layer of today, A5: arrays of physical pages read by the card in place, on a second view of their section (tiers line; RAM and card memory)|base
tables|VICTORY_TABLES=1|no|a part of the build plan alone on the layer of today, B1: descriptor tables described once at the title fill and bound with one call (heap sync and list thread time; the picture)|base
addrmap|VICTORY_ADDR_MAP=1|no|a part of the build plan alone on the layer of today, B2: title addresses found in one flat map before the directory of copies (list thread time)|base
permanent|VICTORY_PERMANENT=1|no|a part of the build plan alone on the layer of today, B4: copies that live as long as the process neither kept per list nor retired (list thread time)|base
viewtable|VICTORY_VIEW_TABLE=1|no|a part of the build plan alone on the layer of today, B5: the views read without a lock from a published snapshot (list thread time, lock waits)|base
listcuts|VICTORY_LIST_CUTS=1|no|a part of the build plan alone on the layer of today, B6: long lists cut where their state is complete and translated on several threads (list threads ms, frames over 50 ms)|base
planskip|VICTORY_PLAN_SKIP=1|no|a part of the build plan alone on the layer of today, C1: submissions that read only tier 1 and 2 memory skip the card plan, preludes and compares (submitting thread time)|base
relayshort|VICTORY_RELAY_SHORT=1 VICTORY_RELAY_EACH=1|no|a part of the build plan alone on the layer of today, C2: flights with nothing to land told straight from their fence (relay line, relay_short_n)|base
chunked|VICTORY_CHUNKED_SEND=1|no|a part of the build plan alone on the layer of today, C3: each translated list sent as soon as it and those before it are translated (line_wait_lists_ms, card_idle_ms)|base
elide|VICTORY_BARRIER_ELIDE=1|no|a part of the build plan alone on the layer of today, D3: barriers between dispatches whose declared writes do not meet left out (barriers_elided_n; the picture)|base
merge2|VICTORY_INDIRECT_MERGE=2|no|a part of the build plan alone on the layer of today, D1: indirect executions joined beyond the rule of today, root constants and counts carried (indirect_merged_n, card busy)|base
clamp2|VICTORY_CLAMP_ONCE=2|no|a part of the build plan alone on the layer of today, D2: one clamp right after the pass that wrote the arguments (the copy statistics, card busy)|base
pairedall|VICTORY_PAIRED_FOR=all|no|a part of the build plan alone on the layer of today, D4: the paired form for every program that reaches the wave-wide or exchange forms (needs a preload; card busy, the picture)|base
computeq|VICTORY_ASYNC_QUEUE=on|no|a part of the build plan alone on the layer of today, D5: the compute queues of the title on a host compute queue (compute_submits_n, card busy and idle)|base
threads16|VICTORY_THIN_THREADS=16|no|a part of the build plan alone on the layer of today, B6: sixteen list threads, not eight (list threads ms)|base
archnofeednotes|VICTORY_ARCH=new VICTORY_FEED_NOTES=0|no|arch without one part (VICTORY_FEED_NOTES=0): what that part gives inside the whole|arch
archnocopysend|VICTORY_ARCH=new VICTORY_COPY_SEND=0|no|arch without one part (VICTORY_COPY_SEND=0): what that part gives inside the whole|arch
archnotextures|VICTORY_ARCH=new VICTORY_TEXTURES=0|no|arch without one part (VICTORY_TEXTURES=0; the pager group, which goes in with it under the arch alone, stays out too): what that part gives inside the whole|arch
archnocopyback|VICTORY_ARCH=new VICTORY_COPYBACK=0|no|arch without one part (VICTORY_COPYBACK=0): what that part gives inside the whole|arch
archinplace|VICTORY_ARCH=new VICTORY_IN_PLACE_PAGES=1 VICTORY_D3D12_DRED=light|no|arch with page arrays in place (A5), left out of new after Session X4: whether the card faults with it, its breadcrumbs kept so the report names where (not timed)|-
archnotables|VICTORY_ARCH=new VICTORY_TABLES=0|no|arch without one part (VICTORY_TABLES=0): what that part gives inside the whole|arch
archnoaddrmap|VICTORY_ARCH=new VICTORY_ADDR_MAP=0|no|arch without one part (VICTORY_ADDR_MAP=0): what that part gives inside the whole|arch
archnopermanent|VICTORY_ARCH=new VICTORY_PERMANENT=0|no|arch without one part (VICTORY_PERMANENT=0): what that part gives inside the whole|arch
archnoviewtable|VICTORY_ARCH=new VICTORY_VIEW_TABLE=0|no|arch without one part (VICTORY_VIEW_TABLE=0): what that part gives inside the whole|arch
archnolistcuts|VICTORY_ARCH=new VICTORY_LIST_CUTS=0|no|arch without one part (VICTORY_LIST_CUTS=0): what that part gives inside the whole|arch
archnoplanskip|VICTORY_ARCH=new VICTORY_PLAN_SKIP=0|no|arch without one part (VICTORY_PLAN_SKIP=0): what that part gives inside the whole|arch
archnorelayshort|VICTORY_ARCH=new VICTORY_RELAY_SHORT=0|no|arch without one part (VICTORY_RELAY_SHORT=0): what that part gives inside the whole|arch
archnochunked|VICTORY_ARCH=new VICTORY_CHUNKED_SEND=0|no|arch without one part (VICTORY_CHUNKED_SEND=0): what that part gives inside the whole|arch
archnoelide|VICTORY_ARCH=new VICTORY_BARRIER_ELIDE=0|no|arch without one part (VICTORY_BARRIER_ELIDE=0): what that part gives inside the whole|arch
archnorootsizes|VICTORY_ARCH=new VICTORY_ROOT_SIZES=0|no|arch without one of the parts ported from the larp project, root view sizes from the engine setters (VICTORY_ROOT_SIZES=0): what that part gives inside the whole|arch
archnofinals|VICTORY_ARCH=new VICTORY_FINALS=0|no|arch without one of the parts ported from the larp project, the final copy classes of the write-combined heap (VICTORY_FINALS=0): what that part gives inside the whole|arch
archnobufobj|VICTORY_ARCH=new VICTORY_BUFOBJ=0|no|arch without one of the parts ported from the larp project, the buffer objects (VICTORY_BUFOBJ=0): what that part gives inside the whole|arch
archtakenrings|VICTORY_ARCH=new VICTORY_TAKEN_RINGS=1|no|arch with the buffers taken for the card at their creation (larp port), out of new since Session X5 (754 such ranges changed by the title with no event: the flashing): whether the flashing comes back|arch
archnoheapfeed|VICTORY_ARCH=new VICTORY_HEAP_FEED=0|no|arch without one of the parts ported from the larp project, the fed graphics heap (VICTORY_HEAP_FEED=0): what that part gives inside the whole|arch
archnopager|VICTORY_ARCH=new VICTORY_PAGER=0|no|arch without one of the parts ported from the larp project, the pager and pieces (and so the textures part, which needs it) (VICTORY_PAGER=0): what that part gives inside the whole|arch
archmerge2|VICTORY_ARCH=new VICTORY_INDIRECT_MERGE=2|no|arch with executions joined at level 2, out of new since Session X5 (it joined 10 of about 5500 a frame): what it gives inside the whole|arch
archclamp2|VICTORY_ARCH=new VICTORY_CLAMP_ONCE=2|no|arch with the clamp after the writing pass, level 2, out of new since Session X5 as the first suspect of the card faults (Xid 13): run 3 minutes walking; a fault here and none in arch names it|arch
archpairedall|VICTORY_ARCH=new VICTORY_PAIRED_FOR=all|no|arch with the paired form for every program that reaches the wave-wide or exchange forms (taken out of new after Session X3, where the card took 53 ms a frame: under new the two programs of before): what it gives inside the whole (needs a preload; card busy, the picture)|arch
archasync|VICTORY_ARCH=new VICTORY_ASYNC_QUEUE=on|no|arch with the host compute queue (D5), left out of new after Session X4: what that part gives or costs inside the whole|arch
archnocutsmerge|VICTORY_ARCH=new VICTORY_LIST_CUTS=0 VICTORY_INDIRECT_MERGE=0|no|arch without list cuts and with executions joined by the rule of today: if the two share the extra card time of the new layer, neither row alone shows it|arch
archlean|VICTORY_ARCH=new VICTORY_HEAP_FEED=0 VICTORY_TEXTURES=0 VICTORY_LIST_CUTS=0 VICTORY_CHUNKED_SEND=0 VICTORY_RELAY_SHORT=0|no|arch with every suspect of the card time outside the game commands off at once (the fed heap, textures and the pager the new way, list cuts, chunked send, the short relay; Session X5: 24.6 ms a frame): the fps of the lean new layer|arch
archupq4|VICTORY_ARCH=new VICTORY_UPLOAD_QUEUE=4|no|arch with the copy queue only for sends of 4 MiB or more, the smaller ones staged on the drawing queue as before: what the copy round trip of every submission costs the submitting line; the copy sends then go straight only in sends of 4 MiB or more, so compare with archnocopysend too|arch
archnothreads16|VICTORY_ARCH=new VICTORY_THIN_THREADS=8|no|arch with VICTORY_THIN_THREADS at the value of today (8): what that part gives inside the whole|arch
abarchcopysend|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_COPY_SEND|no|inside one arch run, VICTORY_COPY_SEND on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchaddrmap|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_ADDR_MAP|no|inside one arch run, VICTORY_ADDR_MAP on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchpermanent|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_PERMANENT|no|inside one arch run, VICTORY_PERMANENT on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchlistcuts|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_LIST_CUTS|no|inside one arch run, VICTORY_LIST_CUTS on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchplanskip|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_PLAN_SKIP|no|inside one arch run, VICTORY_PLAN_SKIP on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchrelayshort|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_RELAY_SHORT|no|inside one arch run, VICTORY_RELAY_SHORT on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchelide|VICTORY_ARCH=new VICTORY_AB=10,VICTORY_BARRIER_ELIDE|no|inside one arch run, VICTORY_BARRIER_ELIDE on and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report
abarchmerge2|VICTORY_ARCH=new VICTORY_INDIRECT_MERGE=2 VICTORY_AB=10,VICTORY_INDIRECT_MERGE|no|inside one arch run, VICTORY_INDIRECT_MERGE between 2 and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report|arch
abarchclamp2|VICTORY_ARCH=new VICTORY_CLAMP_ONCE=2 VICTORY_AB=10,VICTORY_CLAMP_ONCE|no|inside one arch run, VICTORY_CLAMP_ONCE between 2 and off every 10 s: stay 5 minutes in the world on the street; the A/B turns lines of the report|arch
filltitle|VICTORY_FILL_TITLE=1|two|small fills the title wrote itself do not wait for flights: flights_wait in the report, and constants that look a frame old (013)
placedfills|VICTORY_PLACED_FILLS=1|two|a fill behind a copy at its place is given that copy on the card, not a wait for the flights: flights_wait, and the picture (013)
placedreads|VICTORY_PLACED_READS=1|two|the same fill done on the card out of the bytes the copy reads: flights_wait, and the picture; after placedfills (013)
storebeside|VICTORY_STORE_BESIDE=1|two|a store that faults is done through a view of our own, with no protection change: protect and faults in the report (013)
relay0|VICTORY_RELAY_COPY=0|two|the relay fetches on the drawing queue (the launcher sets 1, which a collaborator tree measured slower: 240.5 against 219.8 ms) (013)
askfirst|VICTORY_ASK_FIRST=1|two|the submission write-watch asking begun beside its planning: ask and preparing in the report (013)
tabledlevels|VICTORY_TABLED_LEVELS=1|two|textures read through tables get their larger levels: sharper textures, or new faults (PR 25; 013)
samplemask0|VICTORY_SAMPLE_MASK=0|two|draws under the sample mask without the pixel program that leaves pixels out: do plants flicker, or objects come and go (013)'

field() { awk -F'|' -v n="$1" -v f="$2" '$1 == n { print $f }' <<< "$RUNS_TABLE"; }

DRY=()
PASS=()
NAMED=()
SECOND=0
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; exit 0 ;;
        --list)
            awk -F'|' '{ printf "%-12s %-8s %s\n             %s\n", $1, ($3 == "yes" ? "default" : ($3 == "two" ? "second" : "")), $4, ($2 == "" ? "(no switch)" : $2) }' <<< "$RUNS_TABLE"
            exit 0 ;;
        --dry-run) DRY=(--dry-run) ;;
        --second) SECOND=1 ;;
        --) shift; PASS=("$@"); break ;;
        -*) echo "ERROR: unknown argument '$1' (see --help)" >&2; exit 2 ;;
        *)
            [ -n "$(field "$1" 1)" ] || { echo "ERROR: no run '$1' (see --list)" >&2; exit 2; }
            NAMED+=("$1") ;;
    esac
    shift
done
if [ "$SECOND" = 1 ]; then
    mapfile -t -O "${#NAMED[@]}" NAMED < <(awk -F'|' '$3 == "two" { print $1 }' <<< "$RUNS_TABLE")
elif [ ${#NAMED[@]} -eq 0 ]; then
    mapfile -t NAMED < <(awk -F'|' '$3 == "yes" { print $1 }' <<< "$RUNS_TABLE")
fi
RUNS=(base)
for run in "${NAMED[@]}"; do
    [ "$run" = base ] || RUNS+=("$run")
done

# A switch of these runs set already would be on in every run, the baseline too.
for name in $(awk -F'|' '{ print $2 }' <<< "$RUNS_TABLE" | tr ' ' '\n' | sed -n 's/=.*//p' | sort -u); do
    if [ -n "${!name+x}" ]; then
        echo "ERROR: $name is set (to '${!name}'); unset it: it would be on in every run, the baseline too" >&2
        exit 2
    fi
done

VL_HOME="${VL_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/victory-linux}"
LOG_DIR="$VL_HOME/logs"
SESSION="$(date +%Y%m%d-%H%M%S)"
OUT="$LOG_DIR/playtest-$SESSION.txt"
mkdir -p "$LOG_DIR"
{
    echo "playtest $SESSION: ${RUNS[*]}"
    echo "build: $(git -C "$REPO_DIR" log -1 --format='%h %s' 2>/dev/null || echo 'no git')"
} > "$OUT"

i=0
for run in "${RUNS[@]}"; do
    i=$((i + 1))
    switches="$(field "$run" 2)"
    echo
    echo "== run $i of ${#RUNS[@]}: $run: $(field "$run" 4)"
    echo "   switches: ${switches:-none beyond the defaults}"
    if [ -t 0 ]; then
        read -r -p "   Enter to start (the same save and spot; quit the title to go on) " _
    fi
    stamp="playtest-$SESSION-$run"
    status=0
    # (the run's switches as words: NAME=value each)
    # shellcheck disable=SC2086
    env -u VICTORY_FRAMETIME -u VICTORY_FRAMELOG PLAY_STAMP="$stamp" FRAMES=1 VICTORY_ADVISOR_FIRST="${VICTORY_ADVISOR_FIRST:-0}" VICTORY_MEMORY_MAP="${VICTORY_MEMORY_MAP:-0}" $switches \
        "$PLAY_SH" "${DRY[@]}" ${PASS[@]+"${PASS[@]}"} || status=$?
    {
        echo
        echo "== $run (${switches:-baseline}), exit $status"
        if [ -f "$LOG_DIR/play-$stamp.report.txt" ]; then
            cat "$LOG_DIR/play-$stamp.report.txt"
        else
            echo "(no report: the run did not get far enough to write a log)"
        fi
        # Against its run (the baseline unless the table names another), over the last
        # 60 s of each: the minute each run ends with.
        against="$(field "$run" 5)"
        against="${against:-base}"
        against_csv="$LOG_DIR/play-playtest-$SESSION-$against.frametime.csv"
        this_csv="$LOG_DIR/play-$stamp.frametime.csv"
        if [ "$run" = base ]; then
            :
        elif [ "$against" = - ]; then
            echo "frame times: not compared (this run is not timed)"
        elif [ ! -f "$against_csv" ]; then
            echo "frame times: not compared (no $against run before it in this session)"
        elif [ -f "$this_csv" ]; then
            echo "frame times against $against (frames.py compare, the last 60 s of each, ending 2 s before its end):"
            python3 "$FRAMES_PY" compare --a "$against_csv" --b "$this_csv" --last 60 2>&1 || true
        fi
        # A profile run (archprofile, archoldprofile), or one with the card stamps around each list
        # (archspanslists, archoldspanslists): where its frame goes, lane by lane, and the
        # wall (lanes.py, the last 60 s); the steps for the frame diagram beside the log.
        if { [ "${run%profile}" != "$run" ] || [ "${run%spanslists}" != "$run" ]; } && [ -f "$LOG_DIR/play-$stamp.log" ]; then
            echo "where the frame goes (lanes.py, the last 60 s):"
            python3 "$LANES_PY" "$LOG_DIR/play-$stamp.log" --json "$LOG_DIR/play-$stamp.lanes.json" 2>&1 || true
        fi
    } >> "$OUT"
done
echo
echo "done: send $OUT"
