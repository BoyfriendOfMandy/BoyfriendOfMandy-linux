# What memory tracking costs, area by area, and what was done about it

Written 2026-12-05 from the code and from the fourth harness report's processor ledger (`victory re report`,
"Processor load by area"). Nothing here was run with the title: every number is the report's or another tree's,
and every "why" is read from the code. Where the code cannot say, this says so.

## 1. What the ledger's columns are

All three time columns come from one place, a refresh of a host copy of title memory (`Shadow::update`,
`crates/victory-gpu/src/shadow.rs`), recorded by `crates/victory-gpu/src/re_mem.rs`:

| Column | What is counted | Where |
|---|---|---|
| Bytes asked | the length of every `Shadow::update(address, len)`, cut to the copy, whether or not anything is then asked or copied | `re_mem::refresh_asked` |
| Asking | the time from the start of an `update` to the start of its copy, when the write watch or the host kernel's scan answered | `re_mem::refresh_copied`, `guarded == false` |
| Guarding | the same time, when the guards answered (`watch::guard`) | the same, `guarded == true`; set by `re_mem::writes_found` |
| Refresh copies, bytes moved | the copy itself (`Shadow::copy_stale`, `take_all`) | the same |

Three things follow.

- **"Asked" is not work.** It counts requests. A refresh that `Shadow::nothing_new` answers from the bits never
  reaches `update`, and one that reaches it and finds the range published costs a few loads. The ratio of asked to
  moved says how often and how widely the same memory is requested, not how much is walked.
- **Guarding and asking time is counted for every refresh that reached `watch::writes`, whether or not it then copied anything.** It holds the waits
  inside `watch::writes`: for the range (`Asking::hold`), for the guards' lock (`guards_timed`), for the journal,
  and every protection change and question to the host made under them.
- **The time is spread over the range asked** (`State::share`), by bytes. An area gets a share of a refresh that
  only crossed it.

## 2. Why 33 times more is asked than moved

A refresh is not of what a draw reads. It is of one range per copy per group of a submission:

1. **A root view has no length.** `State::root_srv_table` (`draw.rs`) refreshes `s.left(a)`: from the view's address
   to the end of its copy. For memory outside a buffer object the copy is a window (`shadow::loose`): its 4 MiB
   cell and 2 MiB of the next (`unsized_window`, `reach`; `VICTORY_WINDOW_KB`, `VICTORY_WINDOW_REACH_KB`). The
   title binds each mesh's vertex block that way. So one mesh draw asks for up to 6 MiB.
2. **Refreshes of one copy are merged into the range that covers them** (`Batch::add`, `Batch::copy_spans`,
   `front_spans` in `host.rs`). Two small ranges at the ends of a copy become one ask for all between them.
3. **Each submission asks again**, and so does each group of a submission that follows a step that wrote title
   memory (`Batch::title_written`). A frame has some 28 submissions.

What is moved is only the 4 KiB parts of 64 KiB pages found written since the copy last took them
(`Journal::parts_since`, `by_parts_into`; `VICTORY_PAGE_PARTS`), or whole 64 KiB blocks where the guards answer
(they know no parts: `guard` tells every block as `WHOLE`).

So 236 MiB asked for 7.2 MiB moved is what the design gives: wide ranges, asked once a submission, mostly
unchanged. It is a cost only where each ask is not answered from the bits (section 3).

## 3. The three costliest areas

### `645aab108518de72`: the title's allocation its pages are mapped into (38.5 ms; guarding 31.0)

**What it is.** A virtual range the title reserves as a placeholder (`XMemVirtualAlloc` in
`crates/victory-hle/src/modules/xmem.rs`) and maps physical 64 KiB pages into as it streams. Meshes, textures
and other streamed data lie side by side in it. Class 3 in the harness's terms: the processor writes, the card
reads, and pages are mapped into it.

**Who writes it** (from the code; the shares are for a run to say):
- our DirectStorage, into physical pages through a view of the runtime's own (`dstorage.rs` `into_destination`,
  then `xmem.rs` tells each address the title has the pages at: `watch::title_memory_written(at, len, true)`).
  The frame line "writes behind the guards" counts these and the guarded blocks under them;
- the title's own stores, which fault on a guarded block (`watch::on_write`, `open_unlocked`);
- what shaders wrote, landed from the card (`shadow::put_changed`, `watch::landing`, `land.rs`);
- the title's flushes cover exactly what its own code wrote for the card: the census of #92 will say which of
  the above dominates.

**How it is tracked.** By the guards, not by the host kernel's scan, although play.sh turns the scan on
(`VICTORY_WINE_MAP`, `VICTORY_WRITE_TRACK=scan`):
- views are sections and cannot be write-watched, so `kernel_written` fails for them;
- the scan (`watch::scanned`, `victory-core`'s `linux_abi::Tracker`) answers only for a range that lies in a view
  space, holds no memory the title committed there itself, and holds **no view kept in the runtime's books alone**
  (`soft_runs`). The launcher sets `VICTORY_SOFT_VIEWS=copies`: the views the title's page-mapping copies make
  are kept in the books. That is this area. One such view in a refresh's range hands the whole range to the
  guards;
- once any block of a range is read-only by our hand (`PROTECTED`), `watch::writes` no longer asks the kernel at
  all (`refused`), so the range stays with the guards.

**Why guarding costs what it does.** Per refresh that is not answered from the bits (`published`):
- the range is held (`Asking::hold`), the guards' lock taken (`guard`, `guards_timed`), the blocks that are
  neither clean nor known holes found word by word (`guard_locked`);
- holes not yet known are asked of the host (`uncommitted_end`, `is_view`: `VirtualQuery`);
- each run of blocks to guard is made read-only (`protect_here`: one `VirtualProtect` a run, none for a view in
  the books), and **every other view of each page is made read-only too** (`cover`, `protect_alias`: one
  `VirtualProtect` for each 64 KiB block of each other view). Under Wine each is an `mprotect`, which the host
  answers by flushing the pages' entries on every processor that runs the title's threads: the TLB shootdowns of
  the profile. The lock is let go and taken again between runs;
- the journal's write lock, then the guards' lock again to publish (`publish`).

A range stops being answered from the bits when one block of it is opened: by a fault, by our own write
(`writing`, `title_memory_written` -> `open`), or by a remap. With 6 MiB ranges (section 2) a write anywhere in a
window's tail sends every refresh of that window down this path until it is guarded again, and several threads
refresh at once (`wide_each_from`), each waiting for the one lock.

### `09742b0729f9249a` and `42f7c1c9b6475ede`: textures the layer made for placed views, BC1 (26.6 and 16.2 ms)

**What they are.** Not a memory of their own: the harness keys a range by the newest thing made over it, and
these are the textures the layer makes for views the title places at addresses (`resource::texture_at`,
keyed by `re_mem::layer_made`). They lie inside the allocation above. The ledger rows are **buffer refreshes that
crossed texture memory**, not texture uploads (a texture's own check goes through `watch::Tracked::take`, which
the ledger's refresh columns do not count).

**Who writes them.** Texture memory is filled by our DirectStorage (page destinations) as the title streams;
the title's processor rarely stores there. So this is the case "memory our own emulation fills".

**Why they are asked and copied at all.** The windows of section 2: a mesh block bound as a root view asks for
everything up to its window's end, and the textures streamed next to it lie in that tail. Their bytes are told
as written (correctly), and copied into the window's copy (5.9 and 3.7 MiB a frame), where as far as the code can
tell no buffer view reads them. Their guarding time is their share of the same guard rounds as above.

### `58adc6912321028e`: the 174 MiB constants heap (7.6 ms)

Mixed only because one unordered-access view covers all of it and every byte of a view counts as written
(`Shadow::gpu_writes`). Its costs are the card's compares of every piece after every submission
(`Host::submit`'s `CardPlan`, `card_pass`) and the fills out of it that wait for flights or are planned onto the
card (`late_blocked`, `card_steps`).

## 4. What was done: four switches, all off unless asked for

Each has a playtest row (`scripts/linux/playtest.sh`) and tests that run the same operations off and on.

| Switch | What it does | Area | Tests |
|---|---|---|---|
| `VICTORY_PAGES_BESIDE=1` | a DirectStorage page write leaves the guards of the blocks under it; the blocks are told as written by their `BESIDE` bits (`watch::tell_beside`), as bytes put in beside a guard are. Saves the change of protection at the write and the one at the next refresh, for each block and each other view | the first three | `watch::guard_trim_tests`: twin views, the same stores, page writes and refreshes; both copies hold title memory's bytes after every refresh |
| `VICTORY_GPU_RO_SKIP=1` | memory the title asked for as read-only to the GPU is left out of what shaders are declared to write (`Shadow::shader_writes`; the runtime tells the protections, `xmem::note_gpu_protection`) | the fourth | `shadow::gpu_readonly_tests`: the same declared ranges and shader writes land the same bytes |
| `VICTORY_GPU_RO_CHECK=1` | its check mode: everything stays declared, and a changed stretch wholly inside such memory is warned of and counted. Run it first | the fourth | the same module |
| `VICTORY_LAZY_COMPARE_MB=<MiB>`, `VICTORY_LAZY_NARROW=1` | of a card copy that large, a submission compares only the pieces written lately, those about to be sent up, and a sweep; with the second, steps wait for flights only on those pieces (`host/lazy.rs`) | the fourth | `host::lazy::tests`: a model of sends, shader writes, compares and landings ends with the same title memory |

Also new, in diagnostics builds: the frame line "guarded where the host's kernel tracks writes" (looks, blocks,
and how many of the blocks are views in the books alone), for the first item of section 6.

### Where the ports depart from upstream and Darner

`GPU_RO_SKIP` is upstream `62312dfd`; the lazy pair is upstream `f7cc776d` and `e3985af9`. Darner (`e3dc83a`)
carries all three unchanged but for names.

- **Off by default.** Upstream and Darner have `GPU_RO_SKIP` on, and Darner's launcher sets the lazy pair. Here
  defaults do not change before a run.
- **`GPU_RO_SKIP`, forgetting.** Upstream forgets what was noted in a new allocation's range only when the
  address was asked for under a bound. A read-only part that begins inside an allocation freed with no length
  then stays noted over whatever comes next, and that memory's shader writes would not come back. Here every new
  allocation forgets its range first.
- **`GPU_RO_CHECK`, what counts.** Upstream warns for any changed 64 KiB piece that overlaps such memory. A piece
  that straddles the edge may have changed outside it. Here only a stretch wholly inside counts as found; the
  others are counted apart. The check also looks at copies in the PC's memory (`Shadow::copy_back`), and passes
  over pieces the lazy compare held back from a hash pass, which differ by the processor's bytes.
- **`shader_writes` calls `gpu_writes`** for each range kept, so in-place, GPU-only and write-combined copies are
  decided as before. Upstream copies those decisions into the new function.
- **Lazy pair, the line of flights.** This tree keeps each flight's writes joined (`Flight::written`,
  `flight_writes`) and no longer its texture read-back ranges; with `VICTORY_LAZY_NARROW` a flight keeps them
  (`Flight::textures`) so the narrowed list can be made anew at a landing, as upstream makes it.
- **Tests.** Upstream has none for the lazy compare.

### What each gives up

- `PAGES_BESIDE`: a block the title's code writes after a page write landed there faults for it (opened, it took
  the store as it came). If the title fixes up most of what it streams, the faults outweigh the saving: the row
  says.
- `GPU_RO_SKIP`: a shader store into memory the title called read-only to the GPU does not come back to title
  memory. The console's GPU cannot make one; the check is the proof for this title.
- Lazy pair: a piece shaders write for the first time reaches title memory, and is waited for, up to one sweep
  late (accepted upstream). Shader bytes in a 4 KiB page the processor sends up before the piece's compare are
  lost (upstream's own note).

## 5. PR #93 (`fix/written-or-away`) and the kernel's scan

- **The claim is right, on a kernel where it applies.** With `Named::WrittenOrAway` the scan asks for pages
  "written or not present" and `Tracker::written` takes every run named. A page that is protected and not there
  (dropped clean, or never touched at that address: it carries the protection's marker and reads as swapped, not
  written) is then told as written at every asking, at every address of its pages, and copied again.
  `Tracker::leave` already filters by `WRITTEN || !(PRESENT | SWAPPED)`; the PR uses the same filter in `written`.
- **Whether it applies** is one log line: "writes to title pages are noted by the host's kernel ... exact=".
  `try_kernel` picks `WrittenOrAway` only if a written page dropped with `MADV_DONTNEED` is no longer named as
  written. On Linux 6.18 it is still named (`notes/WRITE-TRACKING-PLAN.md`, "What is built"; tried again natively on 6.18.44 for this note: `Tracker::exact()` is true), so `exact` is true
  there and the PR changes nothing.
- **It does not explain this ledger.** "Asked" counts requests, not answers; and the area with the 33x ratio is
  answered by the guards, not by the scan, and moves little. Were the tracker inexact, the sign would be the
  opposite: megabytes moved every frame in scan-tracked memory that nothing wrote.
- **One thing to ask of it before merging:** `try_kernel` accepts `WrittenOrAway` when the unfiltered scan names
  the dropped page. With the PR, `written` filters. The trial should use the same filter, so that what is tried
  is what is used.
- It touches nothing the four switches touch.

## 6. Not done, and why

- **Asking the kernel for the blocks of a guarded range that are not views in the books.** Today one view in the
  books, or one block read-only by our hand, makes the whole range the guards'. Cut at those edges, the real
  views' blocks would need no protection and take no fault. It changes `watch::writes`' core (who holds the
  range, which asking's number stands, a range passing from the guards to the scan with blocks still read-only),
  and how much it would save is not known. The new frame line counts the blocks it would move.
- **Not copying streamed texture bytes into window copies** (the two BC1 rows: 9.6 MiB a frame moved for, as far
  as the code can tell, no reader). It needs to know that no buffer view reads those bytes. A placed texture's
  record can outlive the memory's use as a texture, and a root view has no length, so a wrong guess draws meshes
  from stale bytes. A shorter reach for root views (`VICTORY_WINDOW_REACH_KB`) cuts off real vertex streams
  (`shadow::reach`'s own note).
- **One range per copy per group** (section 2, item 2): keeping two or three ranges instead of the one that
  covers them would ask and copy less where a copy's reads lie far apart. For windows read through root views it
  gains nothing (each ask already runs to the window's end), and it changes `Batch`, `front_spans` and
  `Copied::took_whole` together.
- **Fewer scans or later re-protection for scan-tracked memory.** A submission already asks once
  (`VICTORY_ASK_ONCE`, on), joining ranges within 8 MiB (`VICTORY_ASK_GAP_KB`; 512 KiB and 32 MiB both measured
  slower). A scan re-protects only the pages it found written, in the same walk. Asking less often than once a
  submission would show a submission older bytes.
- **Switches that exist and wait for a run**, all for the same costs: `VICTORY_GUARD_BATCH` (a submission's view
  ranges guarded in one go), `VICTORY_REFUSED_KEEP`, `VICTORY_STORE_BESIDE` (a faulting store done through our
  own view), `VICTORY_RANGE_MEMO`, `VICTORY_FAULT_NO_QUERY`, `VICTORY_PAGE_ASK`. `PAGES_BESIDE` is
  `STORE_BESIDE`'s idea applied to our own writes, where no fault and no decoding of a store is needed.
