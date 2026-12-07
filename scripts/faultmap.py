"""Where the guards' faults and re-protections land: by area of title memory,
by address run, and how often the same block is made read-only and faults
again within one frame (the churn a smaller fix could cut).

    python -I scripts/faultmap.py <book>.0.bin [...] [--log RUN.log] [--top N]

The books are a diagnostics run's `VICTORY_FAULT_BOOK=<file>` (40 frames from
each of `VICTORY_FAULT_BOOK_AT`; records read by `faultbook.py`). `--log` is
the same run's log: its `title memory asked for as protection ...` lines name
the title's big reservations, which become the areas; without it, memory is
cut into 1 GiB areas. Blocks are 64 KiB (`watch.rs` BLOCK). Standard library
only. Check: python3 -m unittest scripts/test_faultmap.py
"""

import argparse
import collections
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from faultbook import records  # noqa: E402

BLOCK = 64 << 10
FRAME, FAULT, TAKEN, OURS, ALIAS, OPEN, UNLOCKED = 0, 1, 2, 5, 6, 7, 11
AREA_LINE = re.compile(r"title memory asked for as protection (0x[0-9a-f]+).*?(\d+) MB, last (0x[0-9a-f]+)\+(0x[0-9a-f]+)")


def areas_of(log):
    """(start, end, name) of the title's reservations the log names."""
    out = {}
    with open(log, errors="replace") as f:
        for line in f:
            m = AREA_LINE.search(line)
            if m:
                at, size = int(m.group(3), 16), int(m.group(4), 16)
                out[at] = (at, at + size, "%#x+%dMB prot %s" % (at, size >> 20, m.group(1)))
    return sorted(out.values())


def area(areas, address):
    for start, end, name in areas:
        if start <= address < end:
            return name
    return "GiB %#x (no reservation named)" % (address >> 30 << 30)


def runs(blocks):
    """Consecutive block numbers joined: [(first, last_exclusive)]."""
    out = []
    for b in sorted(blocks):
        if out and out[-1][1] == b:
            out[-1][1] = b + 1
        else:
            out.append([b, b + 1])
    return out


def faultmap(rs, areas, top=12):
    """Lines of the report for one book's records `rs` (also returned for tests)."""
    lines = []
    say = lines.append
    frame_at = 0
    n_frames = max(1, sum(1 for r in rs if r[5] == FRAME) - 1)
    faults = collections.Counter()  # block -> faults
    taken = collections.Counter()  # block -> times made read-only
    churn = collections.Counter()  # block -> frames in which it faulted 2+ times
    in_frame = collections.Counter()
    frames_of = collections.defaultdict(set)  # block -> frames it faulted in
    aliases = 0  # other views of a page made read-only again (a protect call each)
    by_area = collections.defaultdict(lambda: [0, 0, 0.0])  # faults, takings, ms
    for r in rs:
        what = r[5]
        if what == FRAME:
            churn.update(b for b, n in in_frame.items() if n > 1)
            in_frame.clear()
            frame_at += 1
        elif what in (FAULT, UNLOCKED, OPEN):
            block = r[1]
            ms = ((r[2] & 0xFFFFFFFF) + r[3]) / 1e6 if what == FAULT else (r[3] if what == UNLOCKED else r[2]) / 1e6
            faults[block] += 1
            in_frame[block] += 1
            frames_of[block].add(frame_at)
            a = by_area[area(areas, block * BLOCK)]
            a[0] += 1
            a[2] += ms
        elif what == ALIAS:
            aliases += 1
        elif what == TAKEN:
            for b in range(r[1], max(r[2], r[1] + 1)):
                taken[b] += 1
                by_area[area(areas, b * BLOCK)][1] += 1
    churn.update(b for b, n in in_frame.items() if n > 1)

    say("frames %d; faults %.1f, blocks made read-only %.1f, other views made read-only again %.1f per frame" % (
        n_frames, sum(faults.values()) / n_frames, sum(taken.values()) / n_frames, aliases / n_frames))
    say("by area (faults, made read-only, ms in fault handling, per frame):")
    for name, (f, t, ms) in sorted(by_area.items(), key=lambda kv: -kv[1][0] - kv[1][1]):
        say("  %-48s %8.1f %8.1f %8.2f" % (name, f / n_frames, t / n_frames, ms / n_frames))

    # Ping-pong: blocks faulting in most frames, so guarded again every frame
    # (by a taking, or by the settling of opened blocks, which the book does
    # not record as a taking).
    every = [b for b in faults if len(frames_of[b]) >= n_frames * 3 // 4]
    say("ping-pong blocks (faulting in 3 of 4 frames or more): %d (%.1f MB), %.1f faults a frame of %.1f" % (
        len(every), len(every) * BLOCK / 1048576, sum(faults[b] for b in every) / n_frames, sum(faults.values()) / n_frames))
    multi = sum(churn.values())
    say("block-frames with 2+ faults in one frame: %d (%.1f per frame) -- re-taken within the frame" % (
        multi, multi / n_frames))

    say("hottest address runs (64 KiB blocks joined; faults, made read-only per frame):")
    hot = runs(b for b in faults if faults[b] >= n_frames // 2)
    scored = sorted(((sum(faults[b] for b in range(s, e)), s, e) for s, e in hot), reverse=True)
    for n, s, e in scored[:top]:
        t = sum(taken[b] for b in range(s, e))
        say("  %#014x +%7d KiB  %-40s %7.1f %7.1f" % (
            s * BLOCK, (e - s) * 64, area(areas, s * BLOCK)[:40], n / n_frames, t / n_frames))
    return lines


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("books", nargs="+")
    p.add_argument("--log", help="the run's log, for the title's reservations")
    p.add_argument("--top", type=int, default=12)
    args = p.parse_args()
    areas = areas_of(args.log) if args.log else []
    for path in args.books:
        print("== %s" % path)
        print("\n".join(faultmap(records(path), areas, args.top)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
