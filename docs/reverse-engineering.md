# Reverse engineering: sessions, reports and static facts

The harness records, while the title runs, what it does with its memory and its GPU work, and turns the
records into reports: what should live on the card, what our layer spends today, and what each placement would
cost in card memory. It places nothing. This page starts with the sessions of a first use, in order, then covers
the scripts under `scripts/linux/re/` one by one: recording a session, the measurements beside one, the processor
profile, reading the reports, check mode, the placement switch, the replay proof, function fingerprints, the
Ghidra fact passes, the decompile pass for the functions the harness names, the optional agent setup, and what
stays on your machine.

**Anything an AI agent reads is sent to its model provider.** A fact file, a report, a log line, a decompiled
function: once an agent has read it, it has left your machine, whatever the files do. Decide what an agent may
read with that in mind (see "An agent and the static view" below).

## First use: the sessions, in order

Run everything from the checkout, with `PROTON` and `GAME_EXE` set as for `scripts/linux/play.sh`. `$VL_RE` is
the knowledge base (`~/.local/share/victory-linux/re` unless you chose another). Each `session.sh` run records
into a folder of its own under `$VL_RE/sessions/`, named `<stamp>-<spot>-<scene>`; below, `$S` stands for the
folder of the session just recorded. Quit the title the usual way at the end of a session: the last records
are written when it exits.

### 1. Once: the build, the knowledge base, perf, Ghidra

```sh
scripts/linux/build-xwin.sh --diag                 # the diagnostics build: only it records
scripts/linux/re/kb-init.sh                        # the knowledge base, outside the checkout
scripts/linux/play.sh                              # once, if it never ran with this Proton: it makes the prefix
sudo sysctl -w kernel.perf_event_paranoid=1        # for the perf session (step 3); until the next boot
```

- `victory re` and `victory replay` are subcommands of `victory.exe`, a Windows program.
  `scripts/linux/re/victory.sh` runs them under the same Proton and prefix, and hands every absolute Linux
  path on its command line to Wine: `scripts/linux/re/victory.sh re info $S/re-*.vre`.
- Ghidra is optional and only for the static questions the last report section asks ("Static facts with
  Ghidra" below): your own Ghidra, `GHIDRA_HOME` pointing at it, then `ghidra/import.sh` on the executable.

### 2. Memory sessions: five places, played normally

One session each with `--mem`, at two outdoor spots, an interior, a cutscene and a loading transition. Play as
you would and move around: an area's class rests on what was seen done with it, so what the session never does
is not seen. `FRAMES=1` adds the frame log the report reads.

```sh
FRAMES=1 scripts/linux/re/session.sh --spot boat-start --scene play --mem
VICTORY_DATA_DIR=~/victory-saves/street FRAMES=1 \
  scripts/linux/re/session.sh --spot street --scene play --mem
FRAMES=1 scripts/linux/re/session.sh --spot interior-1 --scene play --mem
FRAMES=1 scripts/linux/re/session.sh --spot boat-start --scene cutscene --mem
FRAMES=1 scripts/linux/re/session.sh --spot street --scene loading --mem
```

- The first spot is where a new game starts (the boat). The second is a street, loaded from a test save.
  `VICTORY_DATA_DIR` is the folder the launcher keeps saves in: point it at a folder that holds the test save
  and your own saves stay where they are. Given as a Linux path, `play.sh` hands it to Wine (so are
  `VICTORY_CACHE_DIR` and `VICTORY_RECORD`).
- For the loading session, load a save or travel so that a loading screen falls inside the session.
- The labels are yours: lower-case letters, digits and dashes.

Then look at one session and at all of them:

```sh
scripts/linux/re/victory.sh re info $S/re-*.vre
scripts/linux/re/victory.sh re report $VL_RE/sessions/*/re-*.vre \
  --framelog ~/.local/share/victory-linux/logs/play-<stamp>.framelog.csv -o $VL_RE/reports/first
```

`info` should show Frame, Chunk and Access records and few or none dropped. The report is `report.md` and
`report.html` in the folder given ("Reading the reports" below, and step 7).

### 3. A perf-sampling session: who reads and writes, by sampling

A memory session with `perf mem` beside it, to see which of the title's instructions load from and store to
each area. In one terminal the session; in a second, once you stand at the spot, the sampler and (if you want
the processor ledger's thread rows) the thread reader:

```sh
FRAMES=1 scripts/linux/re/session.sh --spot street --scene play --mem          # terminal 1
scripts/linux/re/perf_mem.sh --dir $S --seconds 60                             # terminal 2
scripts/linux/re/threads.sh --dir $S --seconds 60 \
  --frametime ~/.local/share/victory-linux/logs/play-<stamp>.frametime.csv     # terminal 2, after it
```

After the session, the join (it writes `re-<stamp>.samples.vre` beside the record file):

```sh
perf script -i $S/perf-mem-<stamp>.data -F tid,time,event,addr,data_src,ip > $S/perf.txt
python3 scripts/linux/re/perf_mem_join.py $S/re-<stamp>.vre $S/perf.txt --offset-file $S/perf-mem-<stamp>.data.offset
rm $S/perf.txt                                   # large, and it holds the title's addresses
```

The join's last lines say how many samples it placed and how many it left out, and why. Give the side files
to `report` and `classify` with the sessions' record files: `$VL_RE/sessions/*/re-*.vre` matches them too.

### 4. A read-watch session: proof for the keys the report names

Sampling sees most readers, not all. The classes that put an area on the card alone (1, 2 and 3) rest on the
processor never reading it. Section 3 of the report lists each area's class and says so where nothing has
looked for reads; pick the keys of the largest such areas, write them into a file, one key (16 hex digits) a
line, and watch them:

```sh
scripts/linux/re/session.sh --spot street --scene play --mem --read $VL_RE/notes/keys-1.txt
```

Every touch of a watched area by the title's code faults and is recorded with the instruction's offset, so
this session is slow on purpose: a few keys at a time. Stay where the earlier sessions were and do what they
did. A key whose memory our own layer reads is given back unwatched, and the report lists it under "Keys the
read watch could not confirm"; `--read-force` watches such a key all the same and can slow the session to a
crawl.

### 5. A frame-structure session, and one capture for the prune proof

Standing still at one spot, so that the recorded frames are alike:

```sh
scripts/linux/re/session.sh --spot street --scene still --mem --frames every:60
scripts/linux/re/victory.sh re hazards $S/re-<stamp>.vre
```

The session's records hold each frame's commands, barriers (the title's and ours), queue events, indirect
executions and the work our layer added. They do not hold what each draw touches, so `hazards` says of such
frames that their barriers are not judged. A capture holds that. Record one frame in a run of its own, at the
same spot, and prove the verdicts on the card:

```sh
mkdir -p $VL_RE/sessions/captures
VICTORY_RECORD=$VL_RE/sessions/captures scripts/linux/play.sh      # terminal 1; stand at the spot
touch $VL_RE/sessions/captures/go                                  # terminal 2: capture the next frame
scripts/linux/re/victory.sh replay $VL_RE/sessions/captures --prune-check
```

The log says `frame recorder: the frame is captured` when it is done (`docs/replay.md`). `--prune-check`
judges every barrier of the captured frame, writes the capture again without the redundant ones, plays it
twice as it is and once pruned, and compares everything the frame writes. It ends with the counts and with
whether the pruned frame is the same, bit for bit.

### 6. Classify, then a check-mode session

```sh
scripts/linux/re/victory.sh re classify $VL_RE/sessions/*/re-*.vre -o $VL_RE/builds/table-1.toml
scripts/linux/re/session.sh --spot street --scene play --mem --table $VL_RE/builds/table-1.toml
```

`classify` gives every area a class from all sessions together and writes the placement table (one build's
sessions only: it refuses a mix). The check-mode session runs the title as always and tests every access
against the table's class for its area. Play somewhere and somehow the earlier sessions did not. Each access
the table did not predict is recorded as a contradiction, and a log line a second counts them; nothing is
placed. Report it with the table:

```sh
scripts/linux/re/victory.sh re report $VL_RE/sessions/*/re-*.vre \
  --table $VL_RE/builds/table-1.toml -o $VL_RE/reports/checked
```

A clean check session over new ground is the evidence a later placement needs; a contradiction names the area,
the rule broken and the frame, and that area's class is not yet to be trusted.

### 7. Reading the report

1. **The end-state gap** (the first table): today against the stored-once state, for card memory, PC memory,
   processor time a frame and link bytes a frame. Each row names the steps that close it and the evidence still
   missing.
2. **Section 1, sessions and coverage**: which sessions the report rests on and whether records were dropped.
   Read this before trusting anything below it.
3. **Section 3, what should live on the card**: each area's class, what decided it, and whether the sessions
   agree. Under it, the keys the read watch could not confirm.
4. **Section 15, the ranked recommendations**: each candidate change with what it moves in each ledger and what
   is still unproved.
5. **Section 14, contradictions** (with `--table`): what a check-mode session found against the table.
6. **Section 16, open questions**: the offsets a static pass should look at, each with its question. The
   functions holding them can be decompiled for an agent to read ("Decompiling the functions the harness names").

The three ledgers (memory, processor, GPU) and sections 2 to 13 are the detail behind those. Every figure says
whether it was measured or derived, and from how many sessions.

**What has run.** The harness was built and tested without the title (its parts on synthetic records, its hooks
under Wine on memory of the tests' own, its device tests in CI), and has since run with the title in the owner's
sessions J to O (four editions of its report). If a session's `info` shows no Chunk records, or many dropped, stop
there and keep the log.

## The knowledge base

Everything the harness produces lives in one local folder, never in the checkout:

```sh
scripts/linux/re/kb-init.sh            # $VL_HOME/re, i.e. ~/.local/share/victory-linux/re
scripts/linux/re/kb-init.sh /some/dir  # or a folder of your choice (then set VL_RE=/some/dir)
```

It refuses a folder inside the checkout (any folder that holds `.victory-root`, or lies below one, through
links too), makes the folders readable by you only, and can be run again at any time: it adds what is missing
and changes nothing that is there.

| Path | Holds |
|---|---|
| `sessions/<stamp>-<spot>-<scene>/` | one recorded session: `.vre` record files, `session.toml`, `perf` data, thread side files, fault books, captures |
| `builds/<build id>/` | one build of the title, named by the first 16 bytes of the executable's BLAKE3 (the build hash in every record file): `facts/` (the static passes' files), `functions.tsv`, `contexts.tsv` |
| `reports/` | `victory re report` output |
| `ghidra/` | the Ghidra project (`re`), the copies of the passes it runs, Ghidra's logs, and `decompiled/`: the decompile pass's last run |
| `notes/` | prose in our own words |
| `roles.tsv` | our role word for a function identity (length, masked hash) |
| `thread-groups.tsv` | thread-name patterns for `threads.sh` (the title's own thread names stay here) |
| `questions.md` | open questions, each with its offsets and what would settle it |

The scripts find it through `VL_RE` (default `$VL_HOME/re`; `VL_HOME` as `play.sh` has it).

## Recording a session

A session is one run through `play.sh` with the harness's recorders on. It needs a diagnostics build
(`scripts/linux/build-xwin.sh --diag`); a release build ignores the switches and says so in its log.

```sh
PROTON=... GAME_EXE=... FRAMES=1 \
  scripts/linux/re/session.sh --spot harbour-day --scene drive --mem
```

| Option | Switch it sets | Records |
|---|---|---|
| `--mem` | `VICTORY_RE_MEM=1` | memory areas, mappings, views, our copies and the accesses to each area a frame |
| `--frame` | `VICTORY_RE_FRAME=1` | the frame's structure (passes, commands, barriers), every 300th frame in play |
| `--frames n,m,...` or `--frames every:k` | `VICTORY_RE_FRAME=1`, `VICTORY_RE_FRAMES` | the same, for those frames |
| `--read FILE` | `VICTORY_RE_READ=FILE` | the read watch on the context keys FILE lists (slow on purpose) |
| `--read-open-ms N`, `--read-force` | `VICTORY_RE_READ_OPEN_MS`, `VICTORY_RE_READ_FORCE=1` | with `--read`: how long a watched page stays open; also areas our layer reads (can slow the session to a crawl) |
| `--table FILE` | `VICTORY_RE_TABLE=FILE`, `VICTORY_RE_CHECK=1` | check mode against a placement table: contradictions, nothing placed |
| `--chain-depth N`, `--chain-maps` | `VICTORY_RE_CHAIN_DEPTH`, `VICTORY_RE_CHAIN_MAPS=1` | the context key's depth (1 to 6); every mapping a chunk of its own, keyed by the title's mapping call (see "What a key is") |

`VICTORY_RE` is always set, to the session's folder (`--dir`, default
`$VL_RE/sessions/<stamp>-<spot>-<scene>`). `play.sh` hands `VICTORY_RE`, `VICTORY_RE_READ` and `VICTORY_RE_TABLE`
to Wine as `Z:\...` paths, and likewise `VICTORY_DATA_DIR`, `VICTORY_CACHE_DIR` and `VICTORY_RECORD` when they
are given as Linux paths. Labels are our own words: lower-case letters, digits and dashes, up to 32 (a spot
such as `harbour-day` or `interior-1`, a scene such as `drive`, `cutscene` or `loading`).

- `--dry-run` prints exactly the switches the session would set, one `NAME=value` a line, and runs nothing.
- A run refuses to start when any `VICTORY_RE*` variable is already set, so the session has exactly the
  switches asked. Every other variable reaches `play.sh` as it is: `FRAMES=1` gives the frame log and the
  threads file the report reads beside the records.
- `<dir>/session.toml` is written when the run starts and again when it ends: `format`, `spot`, `scene`,
  `recorders`, `play_stamp` and `play_log` (the run's `play.sh` log), `started`, `ended`, `status`, and the
  `[switches]` the run had. The script ends with `play.sh`'s status.

The order of a first use is at the top of this page. A key is trusted only over several sessions: at least
four, covering two world spots, one interior, one cutscene and one loading transition (the owner's default).

Every record of a session carries one frame number: it starts at 0 and rises by one at each present, with the
Frame record that present writes.

### What a key is

An area is the chunks of one context key. A key is the hash of the title's return offsets at the call that made
the chunk (up to `VICTORY_RE_CHAIN_DEPTH` of them, 6 by default, among the 16 return addresses nearest the
call). Where such a chain cannot tell uses apart, the key is made from what the chunk is
(`crates/victory-re/src/attribution.rs`):

| Chunk | Why its chain does not do | Its key |
|---|---|---|
| A texture the layer makes itself for a view the title placed at an address (`resource::texture_at`) | It is made at the view's first use, on a thread of ours or inside a draw: no call of the title's allocates it. All of them had key 0 and were one area, "(no title frame)" | The entry, the key of the outermost chunk its address lies in (the title's own allocation of that range), and the view's dimension, format and resource flags |
| A virtual allocation | One short chain can ask for a reservation pages are mapped into, a committed block and a write-combined block alike | The chain's key and what the title asked for: allocation type, flags, page protection |
| A mapping that is a chunk (`--chain-maps`) made with no title frame | No chain | The entry, the outermost chunk it maps into, and the outermost chunk its pages come from |

Every input is an argument of the title's or another chunk's key: none is an address, a size or a time, so a
use has the same key in every session of one build. The outermost chunk is used, not the nearest: what lies
between (an older texture at the same address, a mapping) differs from run to run.

The reports apply the same rule to a file recorded before the recorder did (its Chunk and ResourceDesc records
hold everything the rule needs), so **an existing recording needs no new session for this**: run `victory re
report` again. Section 2's table "Areas keyed by what they are" lists every such key, what it stands for and the
key its chunks shared before. Two things an existing recording cannot give:

- **Access samples already joined** (`re-<stamp>.samples.vre`) name areas by key, so they name the key the
  parts shared. The reports count such a sample for every part (the command says how many), which can only
  weaken their classes. To give each sample its own part, write the session's file with the new keys and join
  again from the kept `perf.txt`:
  `victory re attribute <dir>/re-<stamp>.vre -o <dir>/keyed/re-<stamp>.vre`, then `perf_mem_join.py` on that
  file.
- **What lies under an old texture of the layer's.** The layer never lets such a texture go, and the older
  recorder never ended its chunk: it went on taking what was done at its address after the title had put other
  memory there. So in an existing recording the time of buffer mechanisms (asking, guarding, refresh copies)
  on such an area is of refreshes of buffer copies whose span covers its bytes, not of the texture. A recording
  made from now on ends the chunk when pages are mapped into its range or the range is freed.

**Inside a range the title maps pages into**, an access goes to the resource at that address; where there is
none it goes to the range itself, which is then one area whatever the pages are used for. An Access record
names a chunk, not an address, so an existing recording cannot be split further. `--chain-maps` makes every
mapping a chunk: an access with no resource over it then goes to the mapping that shows at that address, keyed
by the title's mapping call (or, without one, by the range and by whose pages they are). Mappings lie under the
title's resources and heaps and over its allocations, so a resource keeps what is done to it when pages are
mapped under it. A range that is still one costly area needs one new `--mem --chain-maps` session.

### Stand-ins by cause: a record type added to the format

Where a texture's own view cannot be shown yet, the layer shows a 1x1 grey stand-in in its slot. A `--mem`
session writes a StandIn record (type 17: frame, time, cause `u8`, shown_ms `u32`) for each slot that stops
showing it: the cause it had at its end and for how long it had shown it. The report's "Assets: storage to
screen" section has them as "Stand-ins by cause": how many ended, the median, the 95th percentile and the
longest. The same slots while they show it are in the framelog's `standin_cause_*` columns (slots at each
window's end, and the oldest of each cause), which `scripts/bench/frames.py report` gives as "stand-ins by cause".

| `cause` | Name | What it says of the slot |
|---|---|---|
| 1 | queued | a placed texture's view, written and not looked at by the texture pass since |
| 2 | object | a texture object with no host copy yet (made at its first use) |
| 3 | pass_time | the texture pass took it and stopped before it, out of its time |
| 4 | pass_bytes | the same, out of the bytes a frame uploads |
| 5 | pass_room | the same, the card having no room |
| 6 | pass_memory | the same, memory refusing an upload (the PC's commit reserve, a staging buffer or a pool block not to be had) |
| 7 | unmapped | none of its memory was mapped at the pass's look (not streamed in yet) |
| 8 | gone | its memory went after it was shown |
| 9 | card_full | held back by the pass: no room on the card |
| 10 | evicted | its host copy was evicted |
| 11 | upload | its upload had not run yet |
| 12 | lists | lists sent before its texture was made might still run |
| 13 | refused | the host made no view of it (a format, kind or size no host copy is made of) |
| 14 | stale | its memory held another texture's view |

A cause is where the code left the slot, not whether anything can still take the stand-in away. Three things
changed after session O's counts (2,700 "object" slots as old as the run, 1,400 to 1,900 "queued" for minutes):
- A slot whose view went stale while it waited (not made yet) was taken out of the texture queue and kept the
  cause it had, for as long as the title left the slot alone. It is counted as `stale` now.
- A slot that had waited as an `object` and was then written with a placed texture's view kept `object`. A
  write names the cause anew now.
- The age of the oldest slot of a cause could read 536870911 ms: a slot given the stand-in in the millisecond
  after the count's clock was read. Such an age is 0 now.

A diagnostics build also looks at each slot that shows the stand-in once a window and logs what it holds now
(`crates/victory-gpu/src/descriptor/census.rs`); `frames.py report` gives the last of each line:
- "stand-ins by what their slots hold": by cause, the slots by what their record is. "no view record" is a
  dead slot: its texture was released, and nothing but a write of the slot changes it. "a placed texture's, not
  in the queue" is one no pass will look at. "a target's (depth texture's, unordered-access texture's) that
  waits for a first use" is a texture object no list has named.
- "stand-ins of views the host refused, by reason and format": the reason (a view of nothing at address 0, no
  texture for its memory, the host copy refused for want of memory or for good, a view the host does not allow,
  no view format of a typeless texture, a view format of another family), the view's format and the texture's
  as DXGI numbers, and the slots.
- "texture objects that wait for a first use, with their memory": how many textures those slots view, by kind,
  and what their host copies would take.
- "stand-ins of refused views that draws read through tables, a frame": which refused views the reads of "the
  grey stand-in" line are, by reason and format, and the same of a draw's own copy of a table (made afresh for
  the draw; a refused entry there shows the stand-in too and no other count has it; counted at each making).
- "the grey stand-in, picked by index" (with `VICTORY_SAMPLED_MARKS=1`, any build): the slots shaders read by an
  index they work out while the slot showed the stand-in, by reason. The line "the grey stand-in" counts reads
  through tables only.

The format's version is unchanged (file 1, record 1): a reader from before has no type 17 and skips it by the
record's length; this reader reads older files as before and says "no StandIn records" for them. A cause past
14 is read as its number. Not counted, here or in the framelog: a slot of a cube or a volume that waits shows a
null view, not the grey one; and a texture uploaded before the title filled its memory shows what the memory
held (the texture pass looks at it again 4, 12, 40, 120 and 400 frames later).

### The link back: a record added to the format

A `--mem` session counts the bytes our layer copies from the card's memory into PC memory, by memory area and
frame. They are written as ReadBack records (type 15: chunk, frame, time, bytes `u32`, pieces `u16`, why `u8`)
with a fourth value of `why`:

| `why` | Name | `bytes` | `pieces` |
|---|---|---|---|
| 0 | relay | the span the submissions declared for shader writes (compared, not fetched) | ranges landed |
| 1 | texture back | (not written today) | |
| 2 | sync | the bytes that differed and were put into title memory | ranges landed |
| 3 | link back | bytes copied from the card's memory into PC memory for the chunk in the frame | copies |

A link-back record is a count, not a landing. One is written for chunk 0 in every frame (the bytes that lie in
no chunk, 0 where there are none), so a session that holds any link-back record counted the link back in every
frame; a session without one was recorded before the count existed, and the report says "not recorded" for it.
The format's version is unchanged (file 1, record 1): a reader from before skips a `why` it has no name for,
by the record's length, and reads the rest; this reader reads older files as before.

What is counted:

- the pieces of a copy in the card's memory that a landing fetches after the card's compare flagged them, with
  or without the relay (whole pieces where the torn-piece check fetches them whole);
- the rows of a target the title reads back, and a texture read back for the title (in the host's layout, as it
  comes down);
- a range of a copy held in a BAR window that a compare on the CPU reads.

What is not: what shaders write straight into copies we hold in PC memory (the card writes there itself, no
copy of ours moves them; the bytes that differed are the sync read-backs); the compare's own results (4 bytes a
piece compared); the card's clock stamps of a timing run; start-up probes; captures and replays.

## Beside a session: threads and `perf mem`

Both run from a second terminal while the session is at its spot. Both find the title's process by its command
line (`victory.exe run`), and only when exactly one process matches: Wine names the process itself `main`, so its
name finds nothing or the wrong one. `--pid` names it instead.

**Processor time by thread group** (`threads.sh`): read from outside the process, from
`/proc/<pid>/task/*/stat` and `schedstat` at the start and the end of the span; nothing in the process pays for
it and nothing is changed.

```sh
scripts/linux/re/threads.sh --dir <session folder> --seconds 60 --frametime ~/.local/share/victory-linux/logs/play-<stamp>.frametime.csv
```

It writes `<dir>/re-<stamp>.threads.vre`: a record file (the harness's 64-byte header, with zeros where the
sampler cannot know the build or the image) holding one Thread record (type 28) a group: the span's first and
last frame, the group, processor nanoseconds and run-queue wait nanoseconds. The frames come from `--frames
FIRST:LAST`, or from the frame-time file of a `FRAMES=1` run (its last frame at the start and at the end), else
0 and 0. Give the file to `victory re report` with the session's records. A thread that ends during the span is
not counted (the table says how many); one that starts during it counts whole; without `schedstat` a thread's time
comes from its ticks and its wait is 0 (the table says so).

Threads are grouped by the kernel's name of each (15 bytes at most: `victory-pipelines-3` is `victory-pipelin`),
the first matching pattern winning: the knowledge base's `thread-groups.tsv` (a pattern, a tab, a group a line),
then these:

| Group | Built-in patterns |
|---|---|
| `title-main-workers` (0) | `title-main`: the title's main thread, which we name, and the threads it makes without a name of their own |
| `title-other` (1) | any name no pattern matches |
| `list` (2) | `victory-list-*` |
| `submit` (3) | `victory-submit` |
| `wide` (4) | `victory-wide-*` |
| `relay-land` (5) | `victory-relay`, `victory-land-*`, `victory-under-*`, `victory-late-wa*` |
| `heap-sync-records` (6) | `victory-heap-sy*`, `victory-records*`, `victory-views-*` |
| `storage` (7) | `dstorage *` |
| `pipelines` (8) | `victory-pipelin*`, `victory-pieces`, `victory-program*`, `victory-known` |
| `other-ours` (9) | every other `victory*`, `main`, `wine*`, `vkd3d*`, `dxvk*`, and our unprefixed threads (`uploads ahead *`, `mapping *`, ...) |

The title's own thread names are the title's text: they go into the local `thread-groups.tsv`, never into the
tree. `--names` lists every name with its group on the terminal, to write that file. A thread the driver or Wine
makes without naming it carries its maker's name, so it counts with its maker's group.

**Loads and stores by site** (`perf_mem.sh`): `perf mem record` on the process for the span (default 60 s), into
`<dir>/perf-mem-<stamp>.data`. It needs `kernel.perf_event_paranoid` at 1 or lower (or `CAP_PERFMON`), and the
processor's memory sampling: Intel's load-latency events, or AMD's IBS from Linux 6.1. `--dry-run` prints the
command; options after `--` go to `perf mem record`. Then `perf_mem_join.py` (in the same folder) turns the
samples into AccessSample rows against the session's records:

```sh
perf script -i <dir>/perf-mem-<stamp>.data -F tid,time,event,addr,data_src,ip > <dir>/perf.txt
python3 scripts/linux/re/perf_mem_join.py <dir>/re-<stamp>.vre <dir>/perf.txt
```

It writes `<dir>/re-<stamp>.samples.vre`, a side file of the record file's format. Samples are matched to the
chunk that held the address at that time. perf records on the monotonic clock unless options after `--` name one
(`-k`, `--clockid`): some kernels refuse `CLOCK_REALTIME` for every event. `perf_mem.sh` then writes Unix time
minus the monotonic clock, read before and after the span, to `<dir>/perf-mem-<stamp>.data.offset`, and the join
takes it with `--offset-file` (or the number itself with `--offset-us`). With `-- -k CLOCK_REALTIME`, where the
kernel takes it, perf's times are Unix times and need neither. Without a time, samples are matched over the whole
run.

## The processor profile

`threads.sh` says how much processor time each thread group spends; the profile says where it goes. It samples the
title's process with `perf record` (cycles, 999 times a second: not 1000, which would run in step with the timer
tick) and places every sample in a module, in a function and in a thread group, with how much of it is spinning:
the title's code, our layer, vkd3d-proton, Wine, the driver and the kernel, per frame. Like `threads.sh` it works
from outside the process and changes nothing in it.

It is meant for a **plain play run**: `FRAMES=1` (for the frame count), and no `session.sh` recording, whose own
watching (the memory hooks, the read watch, the record writer) would be in the profile it measures.

```sh
FRAMES=1 scripts/linux/play.sh                                     # first terminal: play to the spot
sudo sysctl -w kernel.perf_event_paranoid=1                        # once a boot (or CAP_PERFMON)
scripts/linux/re/perf_cpu.sh --dir $VL_RE/profiles/<spot> --seconds 60 \
    --frametime ~/.local/share/victory-linux/logs/play-<stamp>.frametime.csv     # second terminal
```

`--dir` may not be inside the checkout. The process is found as for `threads.sh` (`--pid` names it instead).
`--freq HZ` changes the rate, `--groups FILE` the thread-groups file (default `$VL_RE/thread-groups.tsv`, then
the built-in patterns of `threads.sh`), `--top N` the number of title functions in the offsets file (default 40, at
most 256: what the decompile pass takes in one run). `--dry-run` prints the two commands. The script refuses to
start without `perf` on `PATH`, or with `kernel.perf_event_paranoid` above 1 and no `CAP_PERFMON`, and says the
`sysctl` to set.

What it does, in order: reads each thread's group and processor time and copies `/proc/<pid>/maps` (and the last
frame of the frame-time file); runs
`perf record -e cycles -F 999 -p <pid> -o <dir>/perf-cpu-<stamp>.data -- sleep 60`; reads the threads and the
maps again; streams `perf script -F tid,period,event,ip` into `perf_cpu.py`, which writes the files and prints the
summary. To read a kept `.data` file again, run that pipe yourself; `--dry-run` prints it for a stamp's files:

```sh
RE_STAMP=<stamp> scripts/linux/re/perf_cpu.sh --dir <dir> --pid 1 --dry-run    # its second line is the pipe
```

**How time is counted.** Each thread's total is its processor time between the two readings, from `/proc`
(`schedstat`'s run time, the kernel's user plus system time in nanoseconds; its ticks where there is no
`schedstat`): exact. Only the split of that time within a thread comes from the samples, weighted by their period
(cycles), not counted one each. The figures are milliseconds a frame (the frames between the two readings), or a
second without `--frametime`. A thread that ended during the span, or that neither reading saw, has its samples
scaled by the process's average (the summary says how much); a thread with time and no sample counts as
`unsampled`.

**Modules and roles.** The modules come from both maps readings, so a module loaded or unloaded during the span is
known. A PE image (a file that starts with `MZ` and `PE\0\0`) spans `SizeOfImage` from its mapping at offset 0 (its
headers, at the image base): Wine maps the headers from the file but may read the sections into anonymous memory,
so the mappings' own extents are not the image's. ELF files and other files: their own mappings. Then, by file name
and folder:

| Role | What |
|---|---|
| `title` | `victory-image-<16 hex>.dll` and `victory-image-<16 hex>-p<8 hex>.dll`, the prepared copies of the title's images: printed as `title` (the largest: the executable, whose offsets the harness uses) and `title.2`, `title.3`, ... for images of its own DLLs |
| `layer` | `victory.exe` |
| `vkd3d-proton`, `dxgi`, `nvapi`, `dlss` | `d3d12.dll` and `d3d12core.dll`; `dxgi.dll`; `nvapi*.dll`; `*nvngx*.dll` |
| `wine` | every other PE file: Wine's own (`ntdll.dll`, `kernelbase.dll`, ...) |
| `wine-unix` | `.so` files under a `lib/wine/` folder, and Wine's loader |
| `vulkan` | `libvulkan*`, `winevulkan*`, `vulkan-1.dll` |
| `driver` | `libnvidia-*`, `libGLX_nvidia*`, `libEGL_nvidia*`, `libcuda*` |
| `system` | every other ELF file, and the vdso |
| `kernel` | addresses at or above 1 << 47 (and 0): system calls, page faults, the scheduler |
| `anonymous` | code in no file: generated code, stubs, and an image Wine could not map from its file |
| `unsampled` | a thread's time without a sample of it |

What is printed names roles, thread groups, thread ids (numbers the kernel gives), offsets, the basenames of
modules that are not the title's and the Rust module paths of our layer's functions: the title is only ever `title`,
no path and no thread name is printed, and a PE file that is not under a Wine or Windows folder (nor beside
`victory.exe`) is printed as `pe-other`, since one loaded from the title's folder may carry the title's text in its
name.

**Functions.** A sample in a PE image goes to its function through the image's exception table (`.pdata`), read
from the file on disk through seeks (the title's is several hundred MB). A chained entry counts with its primary
function: an entry whose unwind RVA has bit 0 set points to another entry, and an `UNWIND_INFO` with
`UNW_FLAG_CHAININFO` names the entry it continues; at most 4 steps are followed. Code in no entry (a leaf function,
which needs no unwind data, or an image without `.pdata`) counts by 256-byte block, said as `block`. ELF files, the
kernel and anonymous code count by module only. Our layer's functions get names where `llvm-symbolizer` is on
`PATH` and `victory.pdb` lies beside the mapped `victory.exe` (`build-xwin.sh` deploys it there): it takes a PE's
addresses as its preferred image base plus the RVA and finds the PDB beside the image (checked by a test with LLVM
18, `clang-cl` and `lld-link`, which runs where those are installed). Without them the layer's functions are
offsets, and the summary says why.

**Spin.** A sample is spinning when a `PAUSE` instruction (F3 90) lies in the 8 bytes ending 2 bytes after its
address (the sample lands on the `PAUSE` or just after it), as the module's file on disk holds them; PE images
only. The summary gives the spin share by thread group, by role and by module and function, and the kernel's share
by thread group.

**The files**, in `--dir`, all local only (they hold the title's offsets; the maps and `.data` hold paths):

| File | |
|---|---|
| `perf-cpu-<stamp>.data` | perf's own data, kept |
| `cpu-<stamp>.maps`, `cpu-<stamp>.end.maps` | `/proc/<pid>/maps` at the start and the end |
| `cpu-<stamp>.start.threads`, `cpu-<stamp>.end.threads` | each thread's group and processor time (no names) |
| `cpu-<stamp>.txt` | the summary, as printed: the total and by thread group (with spin and kernel shares), by role, by module, the biggest group-by-role cells, the ten busiest threads by role, the top 20 title functions, the top 20 layer functions, our layer by Rust module, the top 10 vkd3d-proton functions, the samples and the share left unattributed. Short enough to paste into a chat; no path, no thread name |
| `cpu-<stamp>.functions.tsv` | a row a function, block or module, by time: role, module (`title` for the title), kind, entry RVA, size, ms a frame (or a second), share, spin share, hottest sampled RVA, the top two thread groups, our layer's name (every layer row, where there are names) |
| `cpu-<stamp>.offsets.txt` | the title's top N functions as the decompile pass's offsets file: the hottest sampled offset of each, a line, then after `#` its ms a frame, its spin share and its function's entry (or block) |

**The busiest threads.** A row a thread, the ten with the most processor time over the span: its thread id (on your
own machine, while the title runs, `/proc/<pid>/task/<tid>/comm` names it, to write a rule for `thread-groups.tsv`;
`threads.sh --names` lists every name with its group), its group, its ms a frame, `busy` (its processor time over the span's wall time: 100 % never
waits), its spin share, then its ms a frame by role: `title`, `layer`, `kernel`, `vkd3d` (vkd3d-proton), `driver`,
`wine` (Wine's PE files and its Unix side) and `other` (dxgi, nvapi, dlss, vulkan, the system's libraries, anonymous
code, unsampled time). The roles add up to the thread's ms. `averaged` marks a thread with no processor time of its
own over the span (it ended during it): its samples are scaled by the process's average. How to read it: when no
thread is near 100 % busy, the frame is held either by hand-offs between threads or by the card, and a thread that
sleeps on helpers it dispatched looks the same; "Where the frame waits" below, the card's own stamps
(`cardspans`, `ownstamps`) and the fence-path line tell them apart. Of a title thread's time, `title` is the title's own code; `layer`, `kernel` and `wine` are ours and the
system's running for it (a fault of ours, a wait, a heap call, a system call).

**Our layer by module.** Our layer's ms a frame by the Rust module of each function's name: the crate and its top
module (`victory_gpu::descriptor`, `victory_gpu::host`; the crate alone for a function at its root), from the names
`llvm-symbolizer` reads in `victory.pdb`: every sampled function by its entry, and a 256-byte block's samples offset
by offset (a block may hold the end of one function and the start of the next). A method is its type's
(`<victory_gpu::host::Batch>::submit` is `victory_gpu::host`), a trait's method on a primitive the trait's. The
standard library and other crates follow the same rule (`core::ptr` is mostly drop glue, `std::sync` locks,
`alloc::vec` growing vectors), and four rows are their own:

| Row | What |
|---|---|
| `memcpy-like` | the C runtime's `memcpy`, `memmove`, `memset` and `memcmp`, and `compiler_builtins::mem`. Only the import thunks: the copying itself runs in `vcruntime140.dll` and counts under role `wine`, as the system heap's work in `ntdll.dll` does (the busiest threads' `wine` column) |
| `allocator` | the Rust allocator's entry points (`__rust_alloc` and the like), `alloc::alloc`, `std::sys::alloc`, mimalloc's `mi_*` where it is linked, and the C runtime's `malloc` and `free`. Our own heap code is `victory_gpu::heap`, the diagnostics build's counting allocator `victory_gpu::copystat` |
| `no path` | any other plain name (`__chkstk`) |
| `unnamed` | code without a name in the PDB, or that `llvm-symbolizer` could not place |

The columns: ms a frame, the share of the layer's time, the spin share and the functions in it; the top 20, then the
rest summed. Without names (no `llvm-symbolizer`, no `victory.pdb` beside `victory.exe`) one line says so and why.
How to read it: a module's ms is what its work costs the threads that run it, and frame time only where those
threads hold the frame; read it beside the busiest threads (`victory_gpu::descriptor` on the submit thread when the
submit thread is the one the frame waits for). The `victory_gpu::descriptor` row is the descriptor bookkeeping,
partly there because Direct3D 12 keeps descriptors in heaps where the console keeps them in plain memory.

**The title's hot functions, decompiled.** The offsets file is a list of the functions the harness names, read by
the decompile pass like the one `victory re sites` writes, under the owner's decision of 2026-12-04 ("Decompiling
the functions the harness names" below) and its limits: the text stays in the knowledge base and the lead agent's
chat, never the repository.

```sh
scripts/linux/re/ghidra/pass.sh <build id> decompile $VL_RE/profiles/<spot>/cpu-<stamp>.offsets.txt
```

Its offsets are of the image named `title` only (the executable, whose build id the pass takes); a function of
`title.2` and the others is in the summary and the TSV, not in the offsets file.

**What not to trust.**

- **Spin, where the code in memory is not the file.** The bytes are read from the file on disk: code that is
  protected, packed or decrypted at run time, code patched in memory (hooks, Wine's hot-patching), or a file
  replaced since it was mapped make the spin figures of that module wrong. F3 90 inside another instruction's
  bytes counts too; a wait without `PAUSE` (a plain load loop, a yield or `Sleep(0)` loop) does not.
- **Skid.** A cycles sample lands on an instruction a little after the one that spent the cycles: hottest offsets
  are approximate, and a sample at a function's last bytes can count in the next function.
- **Cycles are not time.** Within a thread the split is by cycles: a cycle at a lower clock lasts longer. The
  thread totals are exact, the split approximate.
- **Leaf functions** have no `.pdata` entry: they count as 256-byte blocks. The decompile pass asks Ghidra for
  the function holding the block's hottest offset, and Ghidra knows most leaf functions from their calls.
- **Threads not read at both ends** (ended during the span, or started and ended inside it) are scaled by the
  process's average; the summary gives their share.
- **No hardware counter** (a virtual machine): perf falls back to a software clock event; the summary says so,
  and the split is then by time.

**Status.** `perf_cpu.py` and `perf_cpu.sh` are tested by `scripts/linux/re/test_perf_cpu.py` with a synthetic PE
image (sections whose file alignment is not their section alignment, plain, bit-0 and `UNW_FLAG_CHAININFO` chained
`.pdata` entries, a `PAUSE` loop), synthetic maps, `perf script` text and `/proc` trees, and a stand-in `perf`; the
seek reader, the module lookup and the function lookup are checked against plain reference forms. The busiest
threads are checked to split the same time as the group-by-role cells; the layer by module with a stand-in
`llvm-symbolizer`, and its grouping on names copied from a real `victory.pdb`. The real `perf record` and `perf
script` (perf 6.8) ran against a Linux process, and against the title under Wine in session P (2026-12-04). Its
`cycles` event does not sample a core halted in a wait (`mwaitx`, `hlt`); `--event task-clock` does.

## Where the frame waits

`perf` sees a thread only while it runs: the processor profile says how busy each thread is and in whose code, not
what a thread waits on while it does not run. The sampler inside the process does: `VICTORY_PROFILE` (the
diagnostics build, which `play.sh` runs first) suspends the busiest threads every few milliseconds and keeps their
stacks, waiting or not, and `victory re profile` sums its file up. Section 6 of the report ("The title's own frame
thread", `--profile`) reads the same file by the same rules.

| `VICTORY_PROFILE=` | The window |
|---|---|
| `<from>,<to>,<ms>,<file>` | from `<from>` to `<to>` seconds after the process started, a round every `<ms>` milliseconds |
| `go,<seconds>,<ms>,<file>` | from when a file `<file>.go` appears, for `<seconds>`: as the frame recorder's `go` file (`docs/replay.md`), for a spot reached after a prologue of any length |

Several windows: `;` between them, each with its own file. At a window's end its file is written (`VIctory: the
profile is in ...` on the terminal). The file is opened by `victory.exe` under Wine: give it as `Z:` and the Linux
path (Wine reads `/` as `\`). A `.go` file left from an earlier run starts the window at once, and the terminal says
so: remove it before a run.

```sh
mkdir -p $VL_RE/profiles                                                              # the file's folder must exist
VICTORY_PROFILE="go,30,5,Z:$VL_RE/profiles/boat.txt" FRAMES=1 scripts/linux/play.sh   # play to the spot
touch $VL_RE/profiles/boat.txt.go                                                     # there: 30 s from now
scripts/linux/re/victory.sh re profile $VL_RE/profiles/boat.txt --groups $VL_RE/thread-groups.tsv
```

The file holds each thread seen with its name, and the title's offsets: it is local only, like the knowledge base.
The summary prints no thread name and no path, and the title only as `title`. Its parts:

- **The busiest threads**: the ten with the most processor time in the window (the sampler's reading, from when it
  first saw the thread), each with its group (`--groups FILE`'s patterns first, then `threads.sh`'s built-in ones,
  over the name as the kernel keeps it, 15 bytes), `busy` (its processor time over the window's wall time), and its
  samples (those with a stack) by the innermost frame: `title` (the title's images), `ours` (`victory.exe`),
  `other` (vkd3d-proton, Wine's other DLLs, code in no module), `syscall` (ntdll, kernelbase or win32u: in a system
  call). `frame thread` marks section 6's frame thread: the one with the most samples innermost in the title's code.
- **Where they wait**: their samples in a system call, by the innermost frame outside ntdll, kernelbase and win32u:
  the code that called into the system. `from` adds who asked: for a site of ours, the title's frame below it; for
  another module's (`d3d12core.dll`, `winevulkan.dll`), the title's or ours. `threads (#)`: the busiest threads' rows
  its samples are from, with their shares. `ntdll, kernelbase, win32u only`: a stack with no frame outside them.
- **Where they run**: their other samples by the innermost frame. That is an instruction: a hot loop shows as several
  offsets close together.

Frames are named as the processor profile names modules: `title+<offset>` for the title's executable (`title.2`, ...
for its DLLs, by the sizes the file holds), `victory.exe+<offset>` for ours (`llvm-symbolizer
--obj=victory.exe` names it with `victory.pdb` beside it), Wine's, Windows' and the graphics runtime's DLLs by name,
any other module `pe-other`, code in no module `anonymous`. A title offset is an image offset the decompile pass
takes.

How to read it, for the title's frame thread: its row says how much of the window it runs its own code, ours, and
how much it is in a system call; the wait rows with its number say where. A wait in `victory.exe` from a title
offset is the title waiting on our layer (what it waits for is the code of ours at that offset); a wait in
`d3d12core.dll` from ours is vkd3d-proton waiting for the card or a queue on our behalf. The same rows for our submit
and list threads say what each hand-off of the frame waits on.

**What not to trust.**

- **Stacks under Wine are read, not unwound**: the sampler takes a thread's instruction, then the words of its stack
  that point into images, nearest first (unwinding another thread faults in Wine's `RtlVirtualUnwind`). The frames
  after the first are likely return addresses, not certain ones: a `from`, or a wait site, can be a stale word.
- **`syscall` is not only waiting**: a thread in Wine's Unix side (the driver under `winevulkan.dll`, a call to the
  wineserver) or running ntdll's own code (the heap, a lock's spin) counts there too; its wait site tells them apart.
- **The threads sampled** are chosen anew every second by the processor time they took since, and at a window's
  start by their whole time so far: a thread that turns busy is sampled from the next second on. A thread is
  suspended for each sample: the profile slows what it measures a little.
- **A thread without a name** is `title-other` here; on Linux (`threads.sh`, `perf_cpu.sh`) it carries the name of
  the thread that made it, so the two can put it in different groups.

**Status.** The `go` window is tested under Wine (`cargo xwin test -p victory-loader --features diagnostics`), and
the old form's reading beside it: a window waits for its file, samples a busy thread of the test's own process for
its length, and writes the file with its window and module lines. One such file was read by the summary by hand.
The summary and its parts are tested on synthetic profile files, and the thread groups against `threads.py` with one
shared fixture (`scripts/linux/re/fixtures/thread_groups.txt`).

## Reading the reports

`victory re`, a subcommand of `victory.exe`, reads the records. On Linux, `scripts/linux/re/victory.sh re ...`
runs it under Proton's Wine in `play.sh`'s prefix, with no network, and hands absolute Linux paths to Wine
(`--dry-run` prints the command).

| Command | Does |
|---|---|
| `victory re info <file.vre>` | the header, counts by record type, records dropped |
| `victory re report <files...> [--table t.toml] [--framelog f.csv] [--profile p] [--threads t.csv] [--roles roles.tsv] [--console x\|s] [--card-gb n] -o <dir>` | `report.md` and a self-contained `report.html` |
| `victory re classify <files...> -o table.toml` | a class for every memory area, as a placement table (one build's sessions) |
| `victory re diff <a.vre> <b.vre>` | areas whose class or accesses differ between two sessions |
| `victory re attribute <file.vre> -o <out.vre>` | the record file again with every chunk's key as the reports read it ("What a key is"), for tools that read record files themselves: the `perf mem` join |
| `victory re hazards <file.vre> [--frame n]` | each barrier and queue wait of the recorded frames needed or redundant, by pass; overlap candidates; dead work |
| `victory re profile <profile file> [--groups FILE]` | the summary of a `VICTORY_PROFILE` file: the busiest threads by group, the share of their samples in the title's code, in ours and in a system call, and where they wait and run ("Where the frame waits") |
| `victory re sites <files...> --keys <keys file> -o <offsets file>` | for the keys of a keys file, the title offsets the records hold: their allocations' call chains and the load and store sites seen, as the offsets file of the decompile pass ("Decompiling the functions the harness names") |
| `victory re fingerprint <executable> -o functions.tsv` | the unmasked function fingerprints (below), as a fact file |
| `victory replay <capture> --prune-check` | the replay proof on a captured frame (below) |

The files given to `report` and `classify` are record files and side files, told apart by what they hold: a
session's `re-<stamp>.vre`, the join's `re-<stamp>.samples.vre`, the thread reader's `re-<stamp>.threads.vre`.
`report` judges barriers itself whenever a file holds Command and Barrier records.

A report opens with the gap between today and the stored-once state (card memory, PC memory, processor time a
frame, link bytes a frame), then three ledgers: memory (how many copies of each byte exist and where, against the
console's budget, for a 32 GB and a 16 GB card), processor (title against our layer by thread group, our layer by
mechanism and by memory area) and GPU (what the title asked for, what we added, which of ours can go). Then the
sessions it rests on, the memory map, the class of each area and why, the asset delays, the read-backs, the
frame's structure, barriers, indirect arguments, overlap and dead work, contradictions, the ranked
recommendations, and the open questions for the static passes. Every figure says whether it was measured or
derived, and from how many sessions. Memory areas are named by key, entry, kind and size class, with our role
word from `roles.tsv` where there is one.

What the figures count:

- **A frame.** The layer records every frame as play. The report reads a frame's phase off the records: under
  1,000 draws it is load (a loading screen, a menu, the title screen); an in-world frame of a session whose
  `session.toml` scene is `cutscene` is cutscene. Every "a frame" figure is a sum over the in-world frames'
  records divided by the number of in-world frames, and each table's source line says how many those are. A
  framelog's columns are per frame over each window of about a second; the report takes its in-world windows,
  each weighed by its frames.
- **Memory.** PC memory today is the bytes the title's chunks hold themselves, once, plus our copies in PC
  memory. A chunk holds bytes of its own if it is physical pages, a committed virtual allocation no pages are
  mapped into, or a heap or resource that lies in no other chunk. A reservation, and a range the title maps
  pages into, hold none: their length is in the "address span" column, which is address space and in no total.
  Own bytes are committed or allocated memory; whether the title touched them is in no record.
- **Class 5 through other areas.** The layer records an access against the innermost chunk at the address, and
  nothing can name physical pages. An area the card uses only through areas inside it, or through ranges that
  show its pages, is class 5 by construction; the report gives it no placement and says so.
- **The link back.** A landing records the span the submissions declared for shader writes. The card compares
  it and fetches only the pieces that differ. The report shows the span as a span. The bytes back over the link
  are the link-back records ("Recording a session" above), over the in-world frames of the sessions that hold
  them; for sessions recorded before that count the report writes "not recorded". "Defer the read-back" is
  ranked by those bytes and by the fetch and landing time it removes.
- **The ranking.** A step is ranked only if the card can hold what it puts there (`--card-gb`, else the
  framelog's `vram_budget_mb`, else 32 GiB); the others are listed apart with the reason. Steps that grow no
  resource come first; a step that grows one says so under "Makes worse" and comes after them, whatever it
  frees elsewhere.

Reports hold image offsets and behaviour, no code. They stay in the knowledge base; a finding goes into a note in
the tree only in our own words.

## Check mode

`session.sh --table FILE` (`VICTORY_RE_TABLE=FILE` with `VICTORY_RE_CHECK=1`, beside `--mem`) runs the title
against a placement table before anything is placed by it. Every memory area gets its class from the table when
it is made, and every later record of what the processor or the card did with it is tested against that class:

| The table's class | A contradiction is |
|---|---|
| 1 card-only | a processor write after the frame of creation, a processor read, a shader write |
| 2 CPU writes, card reads | a processor read, a shader write, pages mapped into it after creation |
| 3 the same, remapped | a processor read, a shader write |
| 4 shader writes or card reads, CPU reads at few sites | a processor write after creation, a ninth distinct reading site |
| 5 not read by the card | a card read or a view of it, a shader write |
| 6 mixed | nothing |
| not in the table | the area itself, said once a key |

Each is written as a Contradiction record (the area, the table's class, the rule, the frame, a detail: bytes,
or the reading site's offset), and the log has a line a second with the counts by rule. Nothing else changes:
the session's other records are those it would have without the table. A table of another build of the title
is refused, since its keys are offsets of that build's image. Processor reads are only seen by a read watch
(`--read`) or a perf join, so a check session without either tests writes, card reads, shader writes and
mappings.

## From the report to a placement

`VICTORY_PLACE=<table file>` (diagnostics build, off by default) is the run that follows a clean check: the
title's allocations decided by the placement table. The owner's end state is memory of class 2 (the processor
writes it, the card reads it) living in card memory the processor writes through the resizable BAR, where the
layer neither watches nor refreshes nor sends it.

**What the switch does today, and what it does not.** It decides, checks and logs. It moves no memory: no way
of handing the title card memory could be proven without the card, the driver and the title, so the layer's
card answers every request with the reason it cannot (`notes/PLACE-PLAN.md` has the study: card memory is
mapped where the driver chooses, not where the title's call allows; under Wine the system does not know such a
mapping; pages cannot be mapped into it). A run with the switch plays exactly as a run without it. Its log
says, for every area the table puts in class 2 or 3, how many bytes it is and what stands between it and card
memory, and it measures the one fact the next step turns on: where the driver maps card memory.

### 1. The table, from the report

```sh
scripts/linux/re/victory.sh re classify $VL_RE/sessions/*/re-*.vre -o $VL_RE/builds/table-1.toml
```

Give it every session of the build (memory sessions, the perf join's `*.samples.vre`, the read-watch sessions):
a class rests on all of them together. The file (`crates/victory-re/src/table.rs`) is TOML, hashes and numbers
only:

```toml
format = 1
build = "<32 hex: the title's build>"
sessions = 5

[[key]]
id = "<16 hex: the context key>"
entry = 1          # the entry point the area is made at (1 a virtual allocation, 7 a heap, ...)
kind = 12288
size_class = 26    # ceil(log2(bytes)) of its largest instance
class = 2          # 1 to 6, as in "Check mode" above
evidence = { instances = 4, frames = 9000, sessions = 5 }
```

Read the report's section 3 beside it. To hold an area back, set its `class` to 6 by hand (mixed: nothing is
placed and nothing contradicts); do not remove the row. The table stays in the knowledge base, not in the tree.

### 2. Check mode first

```sh
scripts/linux/re/session.sh --spot street --scene play --mem --read $VL_RE/notes/keys-1.txt \
  --table $VL_RE/builds/table-1.toml
scripts/linux/re/victory.sh re report $VL_RE/sessions/*/re-*.vre --table $VL_RE/builds/table-1.toml \
  -o $VL_RE/reports/checked
```

Play ground the earlier sessions did not cover. `--read` with the class 2 and 3 keys is what makes a processor
read visible; without it the check tests writes, card reads, shader writes and mappings only. Go on to step 3
when the report's section 14 holds no contradiction of a class 2 or class 3 key. A key that contradicts goes
back to step 1 with the new session among the files (its class will change), or to class 6 by hand.

### 3. The placed run

```sh
VICTORY_PLACE=$VL_RE/builds/table-1.toml scripts/linux/re/session.sh --spot street --scene play --mem
```

(`session.sh` hands `VICTORY_PLACE` on as it is, and the layer reads a Linux path through Wine's `Z:` drive.
Without a recorder: `VICTORY_PLACE=... scripts/linux/play.sh`; the log then says the run is not checked.) The
table must be of the running build, as in check mode; a table of another build turns the switch off and says so.

The run's log (`play-<stamp>.log`), every line beginning `placement:`:

| Line | Says |
|---|---|
| `on (VICTORY_PLACE)` | the table was read; how many keys |
| `the table holds N areas; A are class 2 ..., B class 3` and one `entry E: ...` line an entry point | what the table asks for, and for each entry point what stands between its areas and card memory |
| `the driver maps card memory at 0x...` | once: where one small buffer in card memory was mapped (it is let go again). Above the range the title's calls allow (2^40, or what their flags say), handing the title the driver's mapping is closed |
| `key K (entry E, class C): not placed, N bytes stay on today's path: <reason>; T times, B bytes so far` | an area the table puts in class 2 or 3, and why it stays: the first time for each reason, then at the 2nd, 4th, 8th.. time |
| `key K (class C) contradicts its class: <rule>; from here on it stays on today's path` | the check found an access the table did not predict (with a recorder): once a key |
| `key K ...: placed, N bytes at 0x...` | memory was given. Not seen today |

The reasons: the title chose the address; a reservation (its bytes are later commits or mapped pages); class 3
(pages are mapped into it); no device yet (the allocation came before the device was made); a fifth of the
card's budget would not stay free (the windows' guard); the driver's address is outside the call's bounds; and,
where none of those holds, that no way of handing the memory over is proven yet. Send the `placement:` lines
back: the bytes behind each reason say what a way of giving memory would be worth, and which way is open.

### 4. A playtest

Nothing is moved, so a placed run should time as an unplaced one; the playtest shows that the switch costs
nothing where it is off and next to nothing where it is on:

```sh
FRAMES=1 scripts/linux/play.sh                                        # the same spot and route, twice
FRAMES=1 VICTORY_PLACE=$VL_RE/builds/table-1.toml scripts/linux/play.sh
scripts/bench/frames.py compare --a <first run's play-<stamp>.frametime.csv> --b <second run's> --last 60
```

The playtest that measures placement itself comes with the change that gives memory.

## The replay proof

`victory replay <capture> --prune-check` (through `victory.sh` on Linux) takes a captured frame
(`VICTORY_RECORD`, `docs/replay.md`), which holds what every command touches. It judges each barrier needed or
redundant, writes the capture again without the redundant ones into `pruned` in its folder, plays the capture
twice as it is and once pruned, and compares every resource the frame writes. It prints each verdict, the
counts, the resources that already differ between two plain runs (left out of the verdict), and those that
differ only without the barriers; it fails if any do. Barriers kept for the state they set, or for what the
records do not show (aliasing barriers), are counted apart. A command whose root signature lets shaders index
the descriptor heaps directly, as every translated shader does, is taken to read every resource a view of the
bound heaps shows and to write every one a writing view shows: the capture does not say which slots a shader
indexes.
It needs a D3D12 device.

## Function fingerprints

Two kinds, over the same functions: the entries of the image's exception table (`.pdata`).

| | Unmasked | Masked |
|---|---|---|
| Made by | `victory re fingerprint` (`crates/victory-pe/src/fingerprint.rs`) | `ghidra/pass.sh <build> fingerprint` (`ghidra/fingerprint.py`) |
| Hash | BLAKE3 of the function's bytes as they are | BLAKE3 of its bytes with every address-dependent field cleared |
| Needs | nothing (no instruction decoder) | Ghidra, whose decoder names each operand's bits |
| Identifies | a function within one build | a function across builds: `(length, masked hash)` holds while the function is unchanged, wherever it lies |
| Fact schema | `fingerprints-raw` | `fingerprints` |

Both write `offset, length, hash` rows (offset in hex, length in decimal, the first 16 bytes of the hash as 32
hex). For a function with nothing to clear the two hashes are equal. The masked one clears: references and
branches that leave the function (calls, jumps, RIP-relative data, imports), address operands outside it, and
immediates that fall inside the image as absolute addresses, each by the operand's bits as Ghidra's decoder gives
them (the whole instruction where it gives none). Branches inside the function are its own shape and are kept. A
displacement that is an image offset without Ghidra knowing it (a switch table read relative to the image base,
say) is not cleared, so such a function can miss in another build; `diff_builds.py` finds it by its callers and
callees.

## Static facts with Ghidra

The questions a trace cannot settle (is this area ever read here; what does this loop wait for; is this the
same function in the new build) go to a handful of headless passes. **They return facts only**: offsets,
lengths, counts, hashes and yes/no. None prints or writes instruction text, decompiled text, strings or names.
That is the default. One separate pass, `decompile`, writes code text, by the owner's decision of 2026-12-04; it
has its own section below ("Decompiling the functions the harness names").

Setup, once: your own Ghidra (11.3 or later runs the passes with PyGhidra; set `GHIDRA_PY=jython` for an older
one's Jython), `GHIDRA_HOME` pointing at it, and the knowledge base. On Arch, `sudo pacman -S ghidra` installs it
to `/opt/ghidra` with the JDK it needs; anywhere else, unpack the official release and have JDK 21 installed.
PyGhidra installs itself on its first start, which needs the network once; start
`$GHIDRA_HOME/support/pyghidraRun` yourself for that. With `b3sum` installed (Arch: the `b3sum` package),
`import.sh` hashes the executable at once; without it, in Python, which takes a few minutes.

Three things the scripts handle for you, all first met with Ghidra 12.2 on Arch (2026-12-04):
- **The home folder.** Ghidra runs without network inside `unshare -rn`, where the user is root and Java takes
  `/root` for its home: Ghidra then found neither its saved JDK nor PyGhidra's environment and waited on a question
  nobody saw. `re_headless` tells Java the real home (`JAVA_TOOL_OPTIONS=-Duser.home=$HOME`, before any options of
  yours).
- **No dot in the project's path.** Ghidra 12.2 refuses a project location with an element that starts with a dot
  ("Path element starting with '.' is not permitted"), which the knowledge base's default under `~/.local/share`
  has. Ghidra is then given a link without dots to the project folder, `$XDG_RUNTIME_DIR/victory-re-ghidra` (or one
  in a private folder under `$TMPDIR` without a usable runtime folder), made again each run; the project's files
  stay in `$VL_RE/ghidra`. A knowledge base whose path has no dot is given as it is.
- **The heap.** `analyzeHeadless` takes 2 GB unless `GHIDRA_HEADLESS_MAXMEM` says otherwise, too small for the
  title's image: the first import crawled at 2 GB and went through in about 20 minutes at 24 GB. Unless you set
  it, the scripts give Ghidra half the PC's memory, at least 2 GB and at most 24 GB.

```sh
export GHIDRA_HOME=/opt/ghidra                                # Arch's package; else where you unpacked it
scripts/linux/re/ghidra/import.sh /path/to/the/title.exe      # prints the build id; analysis takes long
scripts/linux/re/ghidra/pass.sh <build id> fingerprint
scripts/linux/re/ghidra/pass.sh <build id> functions
scripts/linux/re/ghidra/pass.sh <build id> xrefs 0x1a2b30 0x2c4d58
scripts/linux/re/ghidra/pass.sh <build id> pointer-use 0x1a2b30 arg1
scripts/linux/re/ghidra/pass.sh <build id> wait-loop 0x2c4d58
python3 scripts/linux/re/ghidra/diff_builds.py <old build id> <new build id>
```

| Pass | Writes (`builds/<id>/facts/`) | Columns |
|---|---|---|
| `fingerprint` | `fingerprints.tsv` | offset, length, masked hash of each `.pdata` function |
| `functions` | `functions.tsv` | offset, length, callers, callees (distinct functions; a jump to another function's start counts as a call); then each caller-callee pair once |
| `xrefs <offset>...` | `xrefs-<offset>.tsv` | per offset: the function holding it, and each of its callers and callees by offset |
| `pointer-use <function> <argN or register>` | `pointer-use-<function>-<pointer>.tsv` | loads and stores through the pointer (copies, casts, pointer arithmetic and joins followed), calls that pass it on, and whether any path loads through it; from the decompiler's data flow, held in memory only |
| `wait-loop <offset>` | `wait-loop-<offset>.tsv` | the innermost loop around the offset; each fixed location it reads and how many instructions write it (and which, by offset); whether it reads through a register instead; whether it pauses, yields, sleeps (`Sleep(0)` included) or waits, and how many other calls it makes |
| `diff_builds.py A B` (no Ghidra) | the terminal, or `-o FILE` | each identity of A missing from B, with B's best three candidates by shared callers' and callees' identities |

How the rule is kept:

- **`import.sh`** imports the executable through a link named `<build id>.exe` into the project folder
  `/<build id>`, and refuses an executable inside the checkout. Ghidra's own output goes to
  `ghidra/logs/` in the knowledge base, not the terminal: it names the program.
- **`pass.sh`** runs a pass read-only, without analysis, from a copy of the scripts in the knowledge base (so
  nothing Ghidra's Python keeps beside a script lands in the checkout), inside `unshare -rn` where the kernel
  allows it, and checks the file afterwards. A file that is not all facts is deleted.
- **`facts.py`** is the one format: sections of `#facts <schema> 1`, the schema's column names, and rows of
  typed fields. Its parser refuses a field over 32 characters, any field not of its column's type (a hex offset,
  a decimal count, `yes`/`no`, a 32-hex hash, a word of a fixed list), anything outside printable ASCII, any other
  comment line, and any schema or column it does not know. Its errors name the line and the column, never what
  was there. Every pass writes through it; `python3 scripts/linux/re/ghidra/facts.py check FILE...` checks any
  file.
- **To see code**, open the project in Ghidra yourself (`$GHIDRA_HOME/ghidraRun`, the project in
  `$VL_RE/ghidra`), or run the `decompile` pass below. No fact pass shows it; an agent never gets it from the
  fact passes.

**Status.** The passes' pure parts (the fact format, BLAKE3, the `.pdata` walk, masking, the call graph, the
pointer slice, the wait-loop rules, the build diff) are tested by `scripts/linux/re/test_re.py`. Their Ghidra side
(`ghidra_glue.py` and the passes' few lines around it) was written against Ghidra's API without a Ghidra to run
it in; the tests check its arithmetic against a stand-in of the few classes it uses, and `import.sh` and `pass.sh`
around a stand-in launcher. Its first run on your machine is its first test against Ghidra itself. If a pass
fails, its log in `ghidra/logs/` says where.

### Decompiling the functions the harness names

**The owner's decision, 2026-12-04.** An agent may read the decompiled code of the specific functions the
harness names: the ones holding the offsets of report section 16 and of the records behind it (the instructions
seen to load and store in the costliest memory areas, and the callers that allocated those areas). It is for
understanding only. The text stays on the owner's machine, in the knowledge base, and in the lead agent's chat
where the owner attaches it; it never goes into the repository, in any form. Nothing else of the title is
decompiled for an agent, and facts-only remains the default: the fact passes above are unchanged, and code text
comes only from this one pass, run on purpose. What an agent learns from it goes into the tree only as our own
words and our own code. As the top of this page says, a file an agent reads goes to its model provider.

The steps, after the import above:

```sh
# 1. The keys to ask about: a file with one key a line, as the report writes them (16 hex characters; the rest
#    of a line, and anything after #, is passed over, so a cell pasted from the report reads as its key).
$EDITOR $VL_RE/keys.txt

# 2. Their offsets, from the sessions' records: the return addresses of the allocations' call chains, and the
#    instructions seen to load or store in that memory (read-watch faults, perf samples).
scripts/linux/re/victory.sh re sites $S/re-*.vre --keys $VL_RE/keys.txt -o $VL_RE/offsets.txt

# 3. The functions holding them, decompiled, each once.
scripts/linux/re/ghidra/pass.sh <build id> decompile $VL_RE/offsets.txt
scripts/linux/re/ghidra/pass.sh <build id> decompile $VL_RE/offsets.txt --callers 1    # their callers too

# 4. Attach the .c files of $VL_RE/ghidra/decompiled/ (and index.tsv) to the lead agent's chat.
ls $VL_RE/ghidra/decompiled/
```

- **`victory re sites <files...> --keys <keys file> -o <offsets file>`** takes the files `report` takes (record
  files and side files of access samples; give the join's `re-<stamp>.samples.vre` beside the session's file to
  get the sampled sites). It writes one offset a line, `+0x...`, with the word `ret` after a return address and,
  after `#`, the key and what was seen there (a chain's place, loads, stores). It refuses a path inside the
  checkout, sessions of two builds, and says which keys it found nothing for. An offsets file can also be
  written by hand from section 16's "Image offset" column: the pass reads `+0x...` or `0x...` lines.
- **`pass.sh <build id> decompile <offsets file> [--callers N] [--timeout SECONDS]`** finds the function holding
  each offset (for a `ret` line, the function holding the call before it), decompiles each function once with
  Ghidra's decompiler (at most `--timeout` seconds a function, default 120), and writes
  `$VL_RE/ghidra/decompiled/<function entry offset>.c` and `index.tsv` (offset, function, size, lines, status:
  `ok`, `timeout`, `failed`, `no-function`). `--callers N` adds the callers of each function, N calls up (1 to
  3; at most 8 callers of one function and 256 functions a run; what was left out is counted in the index), for
  "what does this write produce" questions. Each run empties the folder of the run before it.
- **A `.c` file** opens with our comment: the function's entry offset, its size, the offsets asked that lie in
  it with the lines they are on, for a caller whom it calls, and the status. It names no module, file or
  program. In the text, `/* <== +0x... */` at a line's end marks an offset asked for, placed by the address
  Ghidra's decompiler gives the line (`near` when no line holds the offset exactly).
- **Where it writes.** Only into a folder of a knowledge base (`.victory-kb` above it) that is not inside the
  checkout (`.victory-root` above it): `dccore.py` refuses anything else before it writes, and `pass.sh`
  refuses an offsets file inside the checkout. The terminal and Ghidra's log get counts, never code text.

**Status.** `dccore.py` (the offsets file, which functions and callers, the files, the refusals) and
`victory re sites` are tested without Ghidra. `decompile.py`, the lines that ask Ghidra (the function holding an
address, its callers, the decompiler and its tokens' addresses), was written against Ghidra's API and has only
run against a stand-in in the tests. Its first run on your machine is its first test against Ghidra itself; in
particular, check a few `<==` marks against Ghidra's own window before trusting them. If the marks cannot be read
from Ghidra, the text is written without them.

## The title's flushes: a hook and a census

**What the function is** (our words for what the decompile pass above showed; no code of the title's is in the
tree). The title has one small leaf function, at image offset `+0x4e4b670`, 30 bytes long: it takes a start and
a length and writes back every 64-byte cache line from the start, rounded down to a line, up to the range's
last byte. It returns nothing and touches no other memory. On the console that is how the processor makes bytes
it has just written visible to the card. At least eight functions of the title call it right after filling
memory the card reads; the usual shape is: take a small block from the constants ring, fill it, flush exactly
what was filled, bind it. Samples put most of those calls in area `58adc6912321028e`, a 174 MiB placed heap
our layer spends about 7.6 ms a frame on (asking, refresh copies, compares). Whether the title flushes the
layer's costlier areas too (`645aab108518de72`, the two layer-made BC1 texture areas) is not known: the census
below is how to find out.

On a PC the flush does nothing we need (the card's reads of PC memory go through the processor's own coherent
caches, and our layer copies the bytes itself), but **each call names exactly the bytes the title changed for
the card.** If, for an area, every byte the layer's write tracking finds changed was also flushed, the layer
could take the flushed ranges as that area's changes and stop guarding, scanning and comparing it. Nothing of
that is built. What is built is the hook and the census that answers the "if".

**The hook** (`VICTORY_FLUSH_HOOK=1`; off without it; any build). Before any title thread runs, the loader
compares the 30 bytes at that offset of the mapped image with an expected BLAKE3
(`crates/victory-loader/src/flush_hook.rs`; as `glass_ssr.rs`, the tree holds the offset, the length and the
hash, never bytes) and then writes a 14-byte absolute jump over the function's entry, to a handler of ours
(`crates/victory-re/src/flush.rs`). Bytes that differ (another build), or a site whose hash is not filled in,
leave everything alone with one line in the log. The handler keeps every register, puts the two arguments into
a buffer of the calling thread (16,384 calls between two drains; more are counted lost), and returns to the
title's caller. It does not write the lines back: on a PC a line still in a cache and a line written back read
the same to everything that reads it. The layer drains the buffers once a frame, at the present
(`crates/victory-gpu/src/flush.rs`).

The expected hash of a site comes from the owner's executable, never from an agent:

```sh
scripts/linux/re/victory.sh re title-hash /path/to/the/title.exe --offset 0x4e4b670 --len 30
```

It prints the 64 hex characters and nothing else, reads the range from the file through the section table,
and refuses an executable inside the checkout. The file's bytes are the mapped image's unless a base
relocation lies in the range (a leaf like this one holds no absolute address).

**The census** counts, and changes nothing: the write tracking asks, guards, compares and copies as without
it. One line a window of the log, and `scripts/bench/frames.py report` gives the last of each:

- `the title's flushes, a frame (VICTORY_FLUSH_HOOK): ...`: calls and bytes a frame, calls of no bytes, calls
  lost, calls in no known area, and the busiest areas by the context key the reports use. The layer knows
  areas only while the memory hooks keep their address map: in a `--mem` session, or in check mode. Without
  the map the line gives the totals and says so.
- `bytes refreshes found changed against the title's flushes, this window (VICTORY_FLUSH_CHECK): ...`, with
  `VICTORY_FLUSH_CHECK=1` beside the hook in a diagnostics build (**check mode**). At every refresh of a host
  copy by the write tracking, the pages it takes again are compared before and after the take. Every byte the
  refresh changed in the copy is looked up: did a flush cover its cache line since this copy's refresh of
  those bytes before? Per area and window the line gives the bytes changed, those flushed, those **not**, and of
  those not: the bytes a flush covered within two frames after (`late`: a refresh that ran between the title's
  write and its flush) and those none did (`never`). `first takes` are pages a copy took for the first time,
  with nothing to compare. **"not" is the whole question**: 0 for an area over a long run, in every window,
  says the flushes are a complete list of that area's changes. A window that lost flushes says `NOT COMPLETE`.

Check mode turns the memory hooks' address map on by itself (no `VICTORY_RE` needed; with none, nothing is
written) and copies everything a refresh takes a second time, so it is slow: a check run is not a timed run.
What it cannot tell apart, all read as "not" where no flush covers them: what shaders wrote that a landing put
into the copy during the refresh, and writes into title memory by anything that never flushes (the runtime's
own, DirectStorage's). And one thing it can miss: a flush that came late for one change stays on the books and
covers a later change of the same lines. Memory that is not write-watched is copied whole at every refresh and
is not compared.

Playtest rows (`scripts/linux/playtest.sh`): `flushhook`, the hook alone, timed against the baseline (what it
costs); `flushcheck`, the hook and check mode, not timed (the census). For areas in the same terms as a
session's report, the census also runs inside a memory session:
`VICTORY_FLUSH_HOOK=1 VICTORY_FLUSH_CHECK=1 scripts/linux/re/session.sh --mem ...`.

**What would follow** if the census shows "not" at 0 for an area, across the sessions a key is trusted over
(not built here): that area's host copies take the flushed line ranges, drained before each submission, as
their change list; the area's pages are no longer asked about, guarded or compared; and a check like this
one stays as a diagnostics switch that proves it per run. Open before that: what a lost flush does (a full
buffer must fall back to tracking, not drop a change), first takes, shader writes landing in the same area,
and a per-area table by build, like the placement table.

**Status.** Tested without the title: the site check and the jump (a synthetic 30-byte function of our own,
hooked and called, on Windows and under Wine), the handler (its arguments kept, every register given back),
the buffers and their drain, the census's arithmetic against a byte-at-a-time form, the check at a real
refresh of watched memory, `title-hash`, the log lines and the report. The site's hash was confirmed on the owner's
copy (2026-12-05); that the hooked function is reached in play, what a frame's calls cost, and every number of the
census are still for its first session (R) to show.

## An agent and the static view (optional)

Without anything more, an agent can run the fact passes of `pass.sh` and read the fact files: that is the
default, and the only way that keeps code text from it. Anything it reads goes to its model provider, as said at
the top: facts, reports, logs.

**Code text, by the owner's decision of 2026-12-04.** An agent may read decompiled code of the functions the
harness names (report section 16 and the offsets `victory re sites` lists for its keys), for understanding only.
The owner runs the `decompile` pass ("Decompiling the functions the harness names" above) and attaches the `.c`
files to the lead agent's chat. The scope is those named functions and, where asked, their callers: no other
part of the title. The text is local only: the knowledge base and that chat, never the repository, a commit
message, a note in the tree or a pull request. An agent that has read it writes findings in its own words and
its own code. Facts-only remains the default for everything else, and for any agent the owner has not handed the
files to.

A Ghidra MCP server lets an agent ask the project questions directly. If you set one up:

- **Headless-first.** Pick a server that opens the project without Ghidra's window (a pyghidra-based one), from
  its official repository, at a version you pin. Prefer one with no tool that runs arbitrary scripts or code.
- **No network.** Start it inside the same sandbox `play.sh` gives the title: a network namespace of its own
  (`unshare -rn`, with the loopback up). Inside it, "localhost" is the namespace's own: a client outside cannot
  reach a TCP port there. So run the server over **stdio**, the agent's MCP configuration starting it as
  `unshare -rn sh -c 'ip link set lo up; exec <the server, with its stdio option, on $VL_RE/ghidra>'`. A server
  that only speaks TCP binds to `127.0.0.1`, and the agent's client runs in the same namespace.
- **Facts only.** Allow, in the agent's tool permissions, only the server's tools that return addresses,
  counts and cross-references (functions, callers, callees, references to and from an address). Leave out
  decompiling, disassembling, strings, data listings, renaming, comments and script running: the decision above
  covers the files the `decompile` pass writes for named functions, not a server that decompiles whatever it is
  asked. Changes to the project (names, comments) go through our own reviewed scripts, not the server.
- **Read-only.** Point it at the project in the knowledge base, never at anything in the checkout; the server's
  own logs and caches go to the knowledge base too.

This page names no server and no flags: they change between releases. Check the chosen server's own
documentation for how to select stdio, open a project read-only and turn tools off.

## The repository and the local boundary

| In the tree | Local only (the knowledge base) |
|---|---|
| All code and tests of the harness; this page | `.vre` files, `perf` data, fault books, captures, `session.toml`, processor profiles (`perf_cpu.sh`'s files) |
| Later, by the owner's decision: placement tables (hashes and classes only) | `functions.tsv`, `roles.tsv`, `contexts.tsv` (the chains behind keys), `thread-groups.tsv`, `questions.md`, notes |
| Synthetic fixtures our own code makes | The Ghidra project, its logs, any listing, the executable |
| | Keys files, offsets files (`victory re sites`), and `ghidra/decompiled/`: the decompiled text of the named functions |
| | Reports (`report.md`, `report.html`): they hold image offsets and behaviour |

What enforces it:

- `cargo xtask policy` (`xtask/src/policy.rs`): allowed file types, no binary content, no long encoded runs,
  no known binary formats. A `.vre` file is binary and cannot be committed by mistake.
- CI's "no title names" step covers notes and docs: role words are generic ("constants ring writer").
- `docs/asset-policy.md`: build identities and per-build offsets under our names are allowed; any part of the
  executable, and anything disassembled or decompiled, is not. The fingerprints store no byte pattern at all.
- The record writer, `kb-init.sh`, `session.sh`, `threads.sh`, `perf_mem.sh`, `perf_cpu.sh`, the fact writer and
  `victory re sites` refuse a path inside a directory that holds `.victory-root`. The decompile pass's writer
  refuses that too, and any folder that is not inside a knowledge base.

## Files

| File | |
|---|---|
| `scripts/linux/re/session.sh` | one recorded session through `play.sh` |
| `scripts/linux/re/victory.sh` | `victory re ...` and `victory replay ...` under Proton's Wine |
| `scripts/linux/re/threads.sh`, `threads.py` | processor time and run-queue wait by thread group, as Thread records |
| `scripts/linux/re/perf_mem.sh` | `perf mem record` on the title's process |
| `scripts/linux/re/perf_mem_join.py` | the samples joined with a session's records, as AccessSample records |
| `scripts/linux/re/perf_cpu.sh`, `perf_cpu.py` | the processor profile: time by module, function and thread group, spinning, and the title's top functions as an offsets file |
| `scripts/linux/re/fixtures/side_files.txt` | the record format's shared test fixture (hex text): read and written the same by the Rust and the Python side |
| `scripts/linux/re/fixtures/thread_groups.txt` | thread names and their groups under a local rules file: grouped the same by `threads.py` and `victory re profile` |
| `crates/victory-loader/src/profile.rs`, `crates/victory-re/src/profile.rs` | the sampler inside the process (`VICTORY_PROFILE`) and its file read: whose code a frame is in, thread groups, `victory re profile`'s summary |
| `scripts/linux/re/kb-init.sh` | the knowledge base |
| `scripts/linux/re/lib.sh` | shared: the checkout check, the process lookup, labels |
| `scripts/linux/re/ghidra/import.sh`, `pass.sh`, `common.sh` | Ghidra headless: import, and one fact pass |
| `scripts/linux/re/ghidra/fingerprint.py`, `functions.py`, `xrefs.py`, `pointer_use.py`, `wait_loop.py` | the passes (Ghidra scripts) |
| `scripts/linux/re/ghidra/ghidra_glue.py` | what the passes ask of Ghidra |
| `scripts/linux/re/ghidra/decompile.py`, `dccore.py` | the decompile pass (the one that writes code text, into the knowledge base only): what asks Ghidra, and its pure part |
| `scripts/linux/re/ghidra/fpcore.py` | the passes' pure parts: BLAKE3, `.pdata`, masking, call graph, pointer slice, wait loops |
| `scripts/linux/re/ghidra/facts.py` | the fact format, its parser and writer |
| `scripts/linux/re/ghidra/diff_builds.py` | two builds' identities compared (no Ghidra) |
| `scripts/linux/re/test_re.py`, `test_perf_mem_join.py`, `test_perf_cpu.py` | the tests: `python3 -m unittest` in `scripts/linux/re` |
| `crates/victory-re/` | the records, the classifier, the hazard interpreter, check mode's rules, the reports: `cargo test -p victory-re` |
| `crates/victory-gpu/src/re_mem.rs`, `re_read.rs`, `re_frame.rs`, `re_check.rs`, `replay/prune.rs` | the layer's hooks: memory, the read watch, frame structure, check mode, the replay proof |
| `crates/victory-loader/src/flush_hook.rs`, `crates/victory-re/src/flush.rs`, `crates/victory-gpu/src/flush.rs` | the title's flushes (`VICTORY_FLUSH_HOOK`, `VICTORY_FLUSH_CHECK`): the hook at load, the handler, buffers and census arithmetic, the layer's drain and check |
| `crates/victory-re/src/place.rs`, `crates/victory-gpu/src/re_place.rs`, `notes/PLACE-PLAN.md` | placement by table (`VICTORY_PLACE`): the decision, the layer's switch and hooks, the study and what is blocked |
