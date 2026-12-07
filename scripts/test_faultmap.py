"""Check of faultmap.py: python3 -m unittest scripts/test_faultmap.py"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import faultmap as fm  # noqa: E402


def rec(what, a=0, b=0, c=0):
    return (0, a, b, c, 1, what)


class FaultMap(unittest.TestCase):
    def test_ping_pong_and_areas(self):
        base = 0x300200000 // fm.BLOCK
        rs = [rec(fm.FRAME)]
        for _ in range(4):
            rs += [rec(fm.TAKEN, base, base + 2), rec(fm.FAULT, base, 0, 1000),
                   rec(fm.TAKEN, base, base + 1), rec(fm.FAULT, base, 0, 1000),
                   rec(fm.FAULT, base + 1, 0, 1000), rec(fm.FRAME)]
        areas = [(0x300200000, 0x700200000, "streaming")]
        out = "\n".join(fm.faultmap(rs, areas))
        self.assertIn("faults 3.0, blocks made read-only 3.0, other views made read-only again 0.0 per frame", out)
        self.assertIn("streaming", out)
        self.assertIn("ping-pong blocks (faulting in 3 of 4 frames or more): 2 (0.1 MB), 3.0", out)
        self.assertIn("2+ faults in one frame: 4 (1.0 per frame)", out)
        self.assertIn("+    128 KiB", out)

    def test_area_line(self):
        line = ("INFO victory_hle::modules::xmem: title memory asked for as protection 0x4, kind 0x2000, "
                "flags 0x21: 1 times, 16384 MB, last 0x300200000+0x400000000")
        m = fm.AREA_LINE.search(line)
        self.assertEqual((m.group(3), m.group(4)), ("0x300200000", "0x400000000"))
