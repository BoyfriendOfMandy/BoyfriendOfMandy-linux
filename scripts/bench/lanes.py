#!/usr/bin/env python3
"""Where one run's frame goes, lane by lane, from its own logs (the build plan of 2026-12-06).

  lanes.py RUN.log [--json OUT.json] [--last S] [--end-skip E]

One profile run (playtest.sh's archprofile or archoldprofile rows, FRAMES=1 with the card's stamps,
our own lists' stamps and Wine's counts on) holds everything the frame diagram needs:

  RUN.log            the card's own stamps line (working inside our submissions, and between them),
                     our own lists on the card, the frame line; with VICTORY_CARD_SPANS=lists the card's
                     time by the kind of list and between lists, and each copy queue's stamps;
  RUN.framelog.csv   a line a second: the submitting thread's stages, the title's waits, Wine's calls
                     on memory, the waits for the trackers' locks, the build plan's columns;
  RUN.threads.csv    each thread's processor time every 5 s (the title's busiest thread, the list
                     threads, the relay, the helpers, wineserver).

It prints the lanes in ms a frame over the run's last minute: the title, the list threads (one
thread's share), the submitting line and its stages, the helpers, Wine, the card (working, waiting
for us, our own lists), the relay that lands results. Then it names the wall: the lane that takes
the most of the frame, since the lanes run side by side and the slowest one sets the frame.

With --json it writes the steps in the frame diagram's form ([lane, name, [ms, label], kind, focus,
full name, source]), so the diagram is drawn from the run itself. Labels: M measured, D derived
(from measured numbers by arithmetic: a thread's share of the frame), A assumed (which threads are
the title's). Standard library only.
"""

import argparse
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import frames  # noqa: E402

CARD_STAMPS = re.compile(
    r"the card's own stamps per frame: ([\d.]+) submissions, working inside their brackets ([\d.]+) ms, "
    r"between brackets ([\d.]+) ms"
)
# The host's compute queue (VICTORY_ASYNC_QUEUE=on, build plan part D5): its own stamps, a lane of its own.
COMPUTE_STAMPS = re.compile(
    r"the card's own stamps on the compute queue per frame: ([\d.]+) submissions, working inside their brackets "
    r"([\d.]+) ms, between brackets ([\d.]+) ms"
)
OWN_LISTS = re.compile(r"the layer's own lists on the card per frame: (.*?) \(lists per frame")
# VICTORY_CARD_SPANS=lists (host/spans.rs): the card's time inside our submissions by the kind of list, the time
# between lists (within one call, and from one call to the next) with what was sent, and each copy queue's stamps.
CARD_LISTS = re.compile(r"the card's own stamps by list per frame: (.*?) \(lists read per frame")
CARD_GAPS = re.compile(
    r"the card's own stamps between lists per frame: ([\d.]+) ms between the lists of one call in ([\d.]+) gaps, "
    r"([\d.]+) ms between the calls of a submission in ([\d.]+) gaps; sent ([\d.]+) lists in ([\d.]+) "
    r"ExecuteCommandLists calls and ([\d.]+) submissions"
)
COPY_STAMPS = re.compile(
    r"the card's own stamps on the copy queue of (.+?) per frame: ([\d.]+) submissions, working inside their "
    r"brackets ([\d.]+) ms, between brackets ([\d.]+) ms"
)
OWN_ITEM = re.compile(r"([a-z][a-z ]*?) ([\d.]+) ms")

# The submitting thread's stages (framelog.rs COLUMNS), in the order a submission does them, with the
# diagram's names.
SUBMIT_STAGES = (
    ("line_wait_lists_ms", "waits for lists", "wait"),
    ("lock_wait_ms", "waits for the lock", "wait"),
    ("plan_ms", "plans", "w"),
    ("flights_wait_ms", "waits for flights", "wait"),
    ("ask_ms", "asks what changed", "w"),
    ("refresh_ms", "refreshes", "w"),
    ("copies_fills_ms", "copies and fills", "w"),
    ("card_copies_ms", "card copies", "w"),
    ("prelude_ms", "preludes", "w"),
    ("heaps_ms", "heaps", "w"),
    ("feed_drain_ms", "drains the fed heap's notes", "w"),
    ("copy_send_ms", "copy sends", "w"),
    ("send_ms", "sends", "w"),
)
# Wine's calls and the trackers' locks, ms a frame summed over threads.
WINE = (
    ("guards_wait_ms", "guard-lock waits"),
    ("protect_ms", "protect"),
    ("faults_ms", "write faults"),
    ("watch_ms", "write watch"),
    ("query_ms", "queries"),
)
# Threads of ours that are lanes of their own (thread_group's names, the kernel's 15 characters).
LIST_THREADS = "victory-list-*"
RELAY = "victory-relay"
SUBMIT_THREAD = "victory-submit"
# Threads that are neither the title's nor ours (A: by their names).
NOT_TITLE = ("wineserver", "vkd3d", "wine", "nv", "threaded-opt", "uploads ahead")


def messages(path):
    """The traced messages of a log (play.sh's)."""
    out = []
    for line in frames.complete_lines(path):
        m = frames.TRACED.match(frames.ANSI.sub("", line))
        if m:
            out.append(m.group(2))
    return out


def last_match(texts, pattern):
    found = [m for m in (pattern.search(t) for t in texts) if m]
    return found[-1] if found else None


def beside(log, suffix):
    path = log[: -len(".log")] + suffix if log.endswith(".log") else log + suffix
    return path if os.path.exists(path) else None


def lanes(log, last=frames.REPORT_LAST_S, end_skip=frames.END_SKIP_S):
    """The lanes of the run whose log is `log`: a dict with the frame, the steps (diagram form), the
    walls (lane, ms) busiest first, and what was missing."""
    texts = messages(log) if os.path.exists(log) else []
    missing = []
    framelog = beside(log, ".framelog.csv")
    means = {}
    if framelog:
        rows = frames.read_windows(framelog, last=last, end_skip=end_skip)
        means = dict(frames.window_means(rows)[0])
    else:
        missing.append("the per-second log (FRAMES=1)")
    frame = means.get("frame_ms")
    steps, walls = [], []

    def step(lane, name, ms, label, kind, focus, full, source):
        steps.append([lane, name, None if ms is None else [round(ms, 2), label], kind, focus, full, source])

    # Threads: the title's busiest, the list threads, the relay, the helpers (D: a share of the frame).
    threads = beside(log, ".threads.csv")
    shares = frames.thread_shares(threads, last, end_skip) if threads else None
    if not shares or not shares[1]:
        missing.append("the threads file (FRAMES=1)")
        shares = (0.0, [])
    groups = {name: (n, total, most) for name, n, total, most in shares[1]}

    def thread_ms(pct):
        return None if frame is None else pct / 100.0 * frame

    title = [(name, most) for name, (n, total, most) in groups.items()
             if not name.startswith("victory") and not name.startswith(NOT_TITLE)]
    if title:
        name, most = max(title, key=lambda t: t[1])
        ms = thread_ms(most)
        step("title", "busiest thread busy", ms, "D", "w", "title",
             f"the title's busiest thread ({name}) busy", "threads file: its share of the frame")
        if ms is not None:
            walls.append(("the title's busiest thread", ms))
    if "title_present_ms" in means:
        step("title", "waits for our fence", means["title_present_ms"], "M", "wait", "port",
             "the title's threads wait at presents", "per-second log: title_present_ms")
    if LIST_THREADS in groups:
        n, total, _ = groups[LIST_THREADS]
        each = thread_ms(total / max(n, 1))
        step("xl", f"translates lists ({n} threads)", each, "D", "w", "xlate",
             "each list thread, in the title's list calls", f"threads file: their share ÷ {n}")
        if each is not None:
            walls.append(("each list thread", each))
    if "tables_ms" in means:
        step("xl", "binds tables", means["tables_ms"], "M", "s", "xlate",
             "binding descriptor tables, by today's path or described at the fill", "per-second log: tables_ms")
    if "line_busy_ms" in means:
        walls.append(("the submitting line", means["line_busy_ms"]))
    for column, name, kind in SUBMIT_STAGES:
        if column in means:
            step("sub", name, means[column], "M", kind, "xlate", f"the submitting thread {name}", f"per-second log: {column}")
    for name, (n, total, _) in sorted(groups.items(), key=lambda g: -g[1][1]):
        if name.startswith("victory") and name not in (LIST_THREADS, RELAY, SUBMIT_THREAD):
            ms = thread_ms(total)
            if ms is not None and ms >= 0.5:
                step("help", name, ms, "D", "s", "none", f"{name} ({n} threads), summed", "threads file")
    for column, name in WINE:
        if column in means:
            step("wine", name, means[column], "M", "s", "port", f"{name}, all threads", f"per-second log: {column}")
    if "wineserver" in groups:
        step("wine", "wineserver", thread_ms(groups["wineserver"][1]), "D", "s", "port", "wineserver's threads, summed",
             "threads file")
    # The card.
    stamps = last_match(texts, CARD_STAMPS)
    if stamps:
        working, between = float(stamps.group(2)), float(stamps.group(3))
        step("gpu", "working", working, "M", "w", "card", "the card working inside our submissions", "the card's own stamps")
        step("gpu", "between submissions", between, "M", "wait", "port",
             "the card between our submissions (idle, or our unmeasured helpers)", "the card's own stamps")
        walls.append(("the card", working))
    else:
        missing.append("the card's own stamps (VICTORY_CARD_SPANS=1)")
        if "card_idle_ms" in means:
            step("gpu", "idle, waits for us", means["card_idle_ms"], "M", "wait", "port", "the card idle", "per-second log")
    # The compute queue, with VICTORY_ASYNC_QUEUE=on: its lane beside the direct queue's (both run at once).
    compute = last_match(texts, COMPUTE_STAMPS)
    if compute:
        working, between = float(compute.group(2)), float(compute.group(3))
        step("gpu-compute", "working", working, "M", "w", "card", "the card working on the compute queue's submissions",
             "the card's own stamps, the compute queue")
        step("gpu-compute", "between submissions", between, "M", "wait", "port",
             "the compute queue between its submissions (idle, or waiting for the direct queue)",
             "the card's own stamps, the compute queue")
        walls.append(("the card's compute queue", working))
    # VICTORY_CARD_SPANS=lists: inside our submissions on the direct queue, each kind of list and the time between
    # lists (the boundaries' cost: two stamp lists back to back within a call); then each copy queue, a lane of its
    # own beside the direct queue's.
    by_list = last_match(texts, CARD_LISTS)
    if by_list:
        for name, ms in OWN_ITEM.findall(by_list.group(1)):
            step("gpu-lists", name, float(ms), "M", "w", "card", f"the card on our submissions' lists: {name}",
                 "the card's own stamps by list")
    gaps = last_match(texts, CARD_GAPS)
    sent = None
    if gaps:
        step("gpu-lists", "between the lists of a call", float(gaps.group(1)), "M", "w", "port",
             f"from one list's end to the next one's start in one call ({gaps.group(2)} a frame)",
             "the card's own stamps between lists")
        step("gpu-lists", "between the calls", float(gaps.group(3)), "M", "w", "port",
             f"from one call's last list to the next call's first in a submission ({gaps.group(4)} a frame)",
             "the card's own stamps between lists")
        sent = {"lists": float(gaps.group(5)), "calls": float(gaps.group(6)), "submissions": float(gaps.group(7))}
    copies = {}
    for t in texts:
        m = COPY_STAMPS.search(t)
        if m:
            copies[m.group(1)] = m
    for name, m in copies.items():
        working, between = float(m.group(3)), float(m.group(4))
        step("gpu-copy", f"{name}: working", working, "M", "w", "card",
             f"the card working on the copy queue of {name}", "the card's own stamps, the copy queues")
        step("gpu-copy", f"{name}: between submissions", between, "M", "wait", "port",
             f"the copy queue of {name} between its submissions (idle, or another queue's turn)",
             "the card's own stamps, the copy queues")
        walls.append((f"the card's copy queue of {name}", working))
    own = last_match(texts, OWN_LISTS)
    if own:
        for name, ms in OWN_ITEM.findall(own.group(1)):
            lane = "gpu-compute" if name.startswith("compute ") else "gpu"
            step(lane, f"our {name}", float(ms), "M", "w", "card", f"our own lists on the card: {name}", "our own stamps")
    else:
        missing.append("our own lists' stamps (VICTORY_OWN_STAMPS=1)")
    if RELAY in groups:
        ms = thread_ms(groups[RELAY][2])
        step("land", "lands results", ms, "D", "w", "port", "the relay thread lands the card's results", "threads file")
        if ms is not None:
            walls.append(("the relay", ms))
    walls.sort(key=lambda w: -w[1])
    return {"frame": frame, "fps": means.get("fps"), "steps": steps, "walls": walls, "missing": missing,
            "arch": {k: means[k] for k in frames.ARCH_COLUMNS if k in means}, "sent": sent}


def text(result):
    out = []
    frame = result["frame"]
    if frame is not None:
        out.append(f"frame {frame:.1f} ms ({1000.0 / frame:.1f} fps), the run's last minute")
    lane = None
    for st in result["steps"]:
        if st[0] != lane:
            lane = st[0]
            out.append(f"{lane}:")
        value = "  (?)" if st[2] is None else f"{st[2][0]:7.2f} ms {st[2][1]}"
        summed = " (summed over threads)" if st[3] == "s" else ""
        out.append(f"  {st[1]:<34} {value}{summed}")
    if result.get("sent"):
        sent = result["sent"]
        out.append(f"sent to the direct queue per frame: {sent['lists']:.1f} lists in {sent['calls']:.1f} "
                   f"ExecuteCommandLists calls and {sent['submissions']:.1f} submissions")
    if result["arch"]:
        out.append("build plan: " + ", ".join(f"{k} {frames.fmt(v)}" for k, v in result["arch"].items()))
    if result["walls"]:
        name, ms = result["walls"][0]
        share = f", {ms / frame * 100:.0f} % of the frame" if frame else ""
        out.append(f"the wall: {name}, {ms:.1f} ms{share}; then " +
                   ", ".join(f"{n} {m:.1f}" for n, m in result["walls"][1:]))
    for what in result["missing"]:
        out.append(f"missing: {what}")
    return "\n".join(out) + "\n"


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("log")
    p.add_argument("--json")
    p.add_argument("--last", type=float, default=frames.REPORT_LAST_S)
    p.add_argument("--end-skip", type=float, default=frames.END_SKIP_S)
    a = p.parse_args(argv)
    result = lanes(a.log, a.last, a.end_skip)
    sys.stdout.write(text(result))
    if a.json:
        with open(a.json, "w") as f:
            json.dump({"frame": result["frame"], "fps": result["fps"], "steps": result["steps"]}, f, indent=1)
    return 0


if __name__ == "__main__":
    sys.exit(main())
