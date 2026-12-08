#!/usr/bin/env python3
"""Tests of lanes.py: one profile run's logs to the lanes of its frame and the wall."""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lanes  # noqa: E402


def write_run(d, *, card=True, own=True, threads=True, framelog=True, list_pct=300.0, title_pct=40.0):
    """A run's three files: the log, the per-second log (20 fps, 50 ms frames, for 80 s) and the threads file."""
    log = os.path.join(d, "play-x.log")
    with open(log, "w") as f:
        f.write("# switches VICTORY_ARCH=new\n")
        if card:
            f.write("2026-12-07T10:00:00Z  INFO victory_gpu::host::spans: the card's own stamps per frame: 9.0 "
                    "submissions, working inside their brackets 24.2 ms, between brackets 18.9 ms (includes "
                    "unmeasured helpers and idle), the longest 6.0 ms, 0.0 samples skipped\n")
        if own:
            f.write("2026-12-07T10:00:01Z  INFO victory_gpu::host::ownstamps: the layer's own lists on the card per "
                    "frame: sends 1.23 ms, compares 0.50 ms, preludes 2.00 ms, present 0.25 ms (lists per frame: "
                    "sends 1.0, compares 1.0, preludes 40.0, present 1.0; VICTORY_OWN_STAMPS=1)\n")
    if framelog:
        columns = ["at_s", "frames", "fps", "frame_ms", "line_busy_ms", "line_wait_lists_ms", "plan_ms", "ask_ms",
                   "refresh_ms", "send_ms", "title_present_ms", "protect_ms", "guards_wait_ms", "card_idle_ms",
                   "feed_drain_ms", "tables_ms", "tier1_mb", "indirect_merged_n"]
        with open(os.path.join(d, "play-x.framelog.csv"), "w") as f:
            f.write(",".join(columns) + "\n")
            for s in range(1, 81):
                values = [s, 20, 20, 50.0, 30.0, 3.0, 3.5, 6.0, 12.0, 0.2, 18.0, 4.0, 9.0, 18.9, 0.4, 7.5, 174, 12]
                f.write(",".join(str(v) for v in values) + "\n")
    if threads:
        with open(os.path.join(d, "play-x.threads.csv"), "w") as f:
            f.write("# hz 100\n")
            for s in range(0, 85, 5):
                # Ticks so far at 100 a second: a thread at p % of a core gains p ticks a second.
                rows = [("title", "11", "GameMain", title_pct), ("title", "12", "GameRender", title_pct / 2)]
                rows += [("title", str(20 + i), f"victory-list-{i}", list_pct / 8) for i in range(8)]
                rows += [("title", "40", "victory-relay", 19.0), ("title", "41", "victory-heap-sync", 30.0),
                         ("title", "42", "vkd3d_queue", 90.0), ("wineserver", "50", "wineserver", 20.0)]
                for kind, tid, name, pct in rows:
                    f.write(f"{s},{kind},{tid},{name},{int(pct * s)}\n")
    return log


class Lanes(unittest.TestCase):
    def test_the_compute_queue_is_a_lane_of_its_own(self):
        """With the host's compute queue (VICTORY_ASYNC_QUEUE=on) its stamps and its preludes are a card lane
        beside the direct queue's; without them there is no such lane (negative control)."""
        with tempfile.TemporaryDirectory() as d:
            log = write_run(d)
            plain = lanes.lanes(log)
            with open(log, "a") as f:
                f.write("2026-12-07T10:00:02Z  INFO victory_gpu::host::spans: the card's own stamps on the compute "
                        "queue per frame: 19.0 submissions, working inside their brackets 1.6 ms, between brackets "
                        "40.1 ms (includes unmeasured helpers and idle), the longest 0.4 ms, 0.0 samples skipped\n")
                f.write("2026-12-07T10:00:03Z  INFO victory_gpu::host::ownstamps: the layer's own lists on the card "
                        "per frame: sends 1.23 ms, compares 0.50 ms, preludes 2.00 ms, present 0.25 ms, compute "
                        "preludes 0.30 ms (lists per frame: sends 1.0, compares 1.0, preludes 40.0, present 1.0, "
                        "compute preludes 9.0; VICTORY_OWN_STAMPS=1)\n")
            result = lanes.lanes(log)
        self.assertFalse([s for s in plain["steps"] if s[0] == "gpu-compute"])
        by = {(s[0], s[1]): s[2] for s in result["steps"]}
        self.assertEqual(by[("gpu-compute", "working")], [1.6, "M"])
        self.assertEqual(by[("gpu-compute", "between submissions")], [40.1, "M"])
        self.assertEqual(by[("gpu-compute", "our compute preludes")], [0.3, "M"])
        # The direct queue's lane is as before.
        self.assertEqual(by[("gpu", "working")], [24.2, "M"])
        self.assertEqual(by[("gpu", "our preludes")], [2.0, "M"])
        self.assertIn(("the card's compute queue", 1.6), result["walls"])

    def test_the_lists_and_the_copy_queues_are_card_lanes(self):
        """With VICTORY_CARD_SPANS=lists: the card's time by the kind of list and between lists is a lane, each
        copy queue a lane and a wall of its own, and what was sent is said; without the lines there are none of
        them (negative control)."""
        with tempfile.TemporaryDirectory() as d:
            log = write_run(d)
            plain = lanes.lanes(log)
            with open(log, "a") as f:
                f.write("2026-12-08T10:00:02Z  INFO victory_gpu::host::spans: the card's own stamps by list per frame: "
                        "title 22.10 ms, preludes 1.20 ms, sends 3.00 ms, compares 0.40 ms, own steps 0.20 ms, relay "
                        "fetches 0.00 ms, present 0.30 ms, waits for the copy queue 6.50 ms, other 0.10 ms (lists read "
                        "per frame: title 120.0, preludes 100.0, sends 40.0, compares 2.0, own steps 9.0, relay "
                        "fetches 0.0, present 1.0, waits for the copy queue 38.0, other 1.0; "
                        "VICTORY_CARD_SPANS=lists)\n")
                f.write("2026-12-08T10:00:02Z  INFO victory_gpu::host::spans: the card's own stamps between lists per "
                        "frame: 9.40 ms between the lists of one call in 230.0 gaps, 4.25 ms between the calls of a "
                        "submission in 21.0 gaps; sent 273.0 lists in 102.0 ExecuteCommandLists calls and 40.0 "
                        "submissions; 0.0 pairs unwritten (VICTORY_CARD_SPANS=lists)\n")
                for name, working in (("uploads", "12.00"), ("uploads", "14.50"), ("copy-backs", "0.30")):
                    f.write(f"2026-12-08T10:00:03Z  INFO victory_gpu::host::spans: the card's own stamps on the copy "
                            f"queue of {name} per frame: 38.0 submissions, working inside their brackets {working} "
                            "ms, between brackets 30.00 ms (idle, or another queue's turn), the longest 2.00 ms, 0.0 "
                            "samples skipped, 0.0 pairs unwritten, 3900.0 copies, 24.10 MB (VICTORY_CARD_SPANS=lists)\n")
            result = lanes.lanes(log)
            out = lanes.text(result)
        for lane in ("gpu-lists", "gpu-copy"):
            self.assertFalse([s for s in plain["steps"] if s[0] == lane], lane)
        self.assertIsNone(plain["sent"])
        by = {(s[0], s[1]): s[2] for s in result["steps"]}
        self.assertEqual(by[("gpu-lists", "title")], [22.1, "M"])
        self.assertEqual(by[("gpu-lists", "waits for the copy queue")], [6.5, "M"])
        self.assertEqual(by[("gpu-lists", "own steps")], [0.2, "M"])
        self.assertEqual(by[("gpu-lists", "between the lists of a call")], [9.4, "M"])
        self.assertEqual(by[("gpu-lists", "between the calls")], [4.25, "M"])
        # Each copy queue by its last line.
        self.assertEqual(by[("gpu-copy", "uploads: working")], [14.5, "M"])
        self.assertEqual(by[("gpu-copy", "uploads: between submissions")], [30.0, "M"])
        self.assertEqual(by[("gpu-copy", "copy-backs: working")], [0.3, "M"])
        self.assertIn(("the card's copy queue of uploads", 14.5), result["walls"])
        self.assertEqual(result["sent"], {"lists": 273.0, "calls": 102.0, "submissions": 40.0})
        self.assertIn("sent to the direct queue per frame: 273.0 lists in 102.0 ExecuteCommandLists calls and 40.0 "
                      "submissions", out)
        # The direct queue's lane is as before.
        self.assertEqual(by[("gpu", "working")], [24.2, "M"])

    def test_a_run_gives_every_lane_and_the_wall(self):
        with tempfile.TemporaryDirectory() as d:
            result = lanes.lanes(write_run(d))
        self.assertAlmostEqual(result["frame"], 50.0)
        by = {(s[0], s[1]): s[2] for s in result["steps"]}
        # The title: its busiest thread (not a list thread, not vkd3d's) at 40 % of 50 ms.
        self.assertEqual(by[("title", "busiest thread busy")], [20.0, "D"])
        self.assertEqual(by[("title", "waits for our fence")], [18.0, "M"])
        # A list thread: 300 % over 8 threads, 37.5 % of the frame each.
        self.assertEqual(by[("xl", "translates lists (8 threads)")], [18.75, "D"])
        self.assertEqual(by[("sub", "refreshes")], [12.0, "M"])
        self.assertEqual(by[("sub", "drains the fed heap's notes")], [0.4, "M"])
        self.assertEqual(by[("xl", "binds tables")], [7.5, "M"])
        self.assertEqual(by[("gpu", "working")], [24.2, "M"])
        self.assertEqual(by[("gpu", "between submissions")], [18.9, "M"])
        self.assertEqual(by[("gpu", "our preludes")], [2.0, "M"])
        self.assertEqual(by[("land", "lands results")], [9.5, "D"])
        self.assertEqual(by[("help", "victory-heap-sy")] if ("help", "victory-heap-sy") in by
                         else by[("help", "victory-heap-sync")], [15.0, "D"])
        self.assertEqual(by[("wine", "guard-lock waits")], [9.0, "M"])
        # The wall: the submitting line (30 ms) before the card (24.2) and the title (20).
        self.assertEqual(result["walls"][0], ("the submitting line", 30.0))
        self.assertEqual([w[0] for w in result["walls"][1:3]], ["the card", "the title's busiest thread"])
        self.assertEqual(result["missing"], [])
        self.assertEqual(result["arch"]["tier1_mb"], 174)

    def test_the_wall_moves_with_the_lanes(self):
        # Negative control: the same run with busier list threads (600 % over 8: 37.5 ms each) has them as the
        # wall, not the line.
        with tempfile.TemporaryDirectory() as d:
            result = lanes.lanes(write_run(d, list_pct=600.0))
        self.assertEqual(result["walls"][0][0], "each list thread")

    def test_what_a_run_lacks_is_said_not_guessed(self):
        with tempfile.TemporaryDirectory() as d:
            result = lanes.lanes(write_run(d, card=False, own=False, threads=False))
        self.assertIn("the card's own stamps (VICTORY_CARD_SPANS=1)", result["missing"])
        self.assertIn("our own lists' stamps (VICTORY_OWN_STAMPS=1)", result["missing"])
        self.assertIn("the threads file (FRAMES=1)", result["missing"])
        names = {(s[0], s[1].split(" (")[0]) for s in result["steps"]}
        self.assertNotIn(("xl", "translates lists"), names, "no thread's share without the threads file")
        # Without the card's stamps, the card's idle time from the per-second log.
        self.assertIn(("gpu", "idle, waits for us"), {(s[0], s[1]) for s in result["steps"]})

    def test_the_text_names_the_wall_and_the_json_is_the_diagrams(self):
        with tempfile.TemporaryDirectory() as d:
            log = write_run(d)
            out = os.path.join(d, "lanes.json")
            from io import StringIO
            from contextlib import redirect_stdout
            buf = StringIO()
            with redirect_stdout(buf):
                lanes.main([log, "--json", out])
            with open(out) as f:
                data = json.load(f)
        text = buf.getvalue()
        self.assertIn("frame 50.0 ms (20.0 fps)", text)
        self.assertIn("the wall: the submitting line, 30.0 ms, 60 % of the frame", text)
        self.assertEqual(data["frame"], 50.0)
        # The diagram's form: [lane, name, [ms, label], kind, focus, full name, source].
        first = data["steps"][0]
        self.assertEqual(len(first), 7)
        self.assertIn(first[3], ("w", "wait", "s", "u"))


if __name__ == "__main__":
    unittest.main()
