"""Tests of census_join.py on the fixture files in fixtures/ (a synthetic census, a synthetic
VICTORY_GPU_TIMING log and a `translate --list` excerpt):
python3 -m unittest discover -s scripts/bench -p 'test_census_join.py'"""

import io
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import census_join  # noqa: E402

CENSUS = os.path.join(HERE, "fixtures", "census.txt")
LOG = os.path.join(HERE, "fixtures", "gputiming.txt")
LIST = os.path.join(HERE, "fixtures", "translate-list.txt")


def traced(message):
    """A line of the layer's log as play.sh captures it, coloured (test_frames.py's `traced`)."""
    return (f"\x1b[2m2026-12-01T10:00:00.000000Z\x1b[0m \x1b[32m INFO\x1b[0m "
            f"\x1b[2mvictory_gpu::copystat\x1b[0m\x1b[2m:\x1b[0m {message}")


def timed(ms, n, what):
    return traced(f"  the card's time by command (timing run): {ms} ms a frame in {n} commands a frame, "
                  f"the longest 0.10 ms: {what}")


class Census(unittest.TestCase):
    def test_lines_are_read_by_container_code_and_stage(self):
        by_hash, by_code = census_join.read_census(CENSUS)
        self.assertEqual(len(by_hash), 7)
        p = by_hash[("2222222222222222", "Cs")]
        self.assertEqual((p.code, p.name), ("bbbb2222", "CS_Light_Tiles"))
        self.assertEqual(p.fields["form"], "wide fallback+wave-wide branches")
        self.assertEqual((p.number("total"), p.number("barrier"), p.number("x_fcmp")), (2400, 24, 10))
        self.assertIs(by_code[("aaaa1111", "Cs")], by_hash[("1111111111111111", "Cs")])
        self.assertNotIn(("5555555555555555", "Cs"), by_hash)
        self.assertIn(("5555555555555555", "Vs"), by_hash)

    def test_the_form_says_what_the_line_says_of_its_waves(self):
        by_hash, _ = census_join.read_census(CENSUS)
        form = lambda h: by_hash[(h, "Cs")].form()  # noqa: E731
        self.assertEqual(form("1111111111111111"), "paired")
        self.assertEqual(form("3333333333333333"), "plain, two host waves")
        self.assertEqual(form("4444444444444444"), "plain")
        self.assertEqual(form("7777777777777777"), "(no form: an older census)")
        kept = census_join.Program("ab" * 8, "Cs", fields={"wave64": "1", "form": "plain", "wave": "64"})
        self.assertEqual(kept.form(), "plain, wave64 kept")

    def test_duplicates_come_from_the_list(self):
        self.assertEqual(census_join.read_list(LIST), {"eeeeeeeeeeeeeeee": "aaaa1111"})


class Timing(unittest.TestCase):
    def test_batches_from_the_frame_lines_on(self):
        batches = census_join.read_timing(LOG)
        self.assertEqual([(b.kinds, b.total_ms) for b in batches], [(100, 28.0), (120, 30.0)])
        # (the line before the first batch is no batch's; another thread's line is skipped)
        self.assertEqual(batches[0].entries, {
            "dispatch [compute 1111111111111111]": (4.0, 2.0, 2.2),
            "dispatch [compute 2222222222222222]": (3.0, 10.0, 0.5),
        })
        self.assertEqual(len(batches[1].entries), 10)

    def test_coloured_lines_and_repeated_kinds(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "run.log")
            with open(path, "w") as f:
                f.write("\n".join([
                    traced("  the card's time by command (timing run), all 3 kinds together: 10.0 ms a frame; x"),
                    timed("2.00", "4.0", "dispatch [compute 0123456789abcdef]"),
                    timed("1.00", "1.0", "dispatch [compute 0123456789abcdef]"),
                    "a line cut off",
                ]))
            batches = census_join.read_timing(path)
        self.assertEqual(len(batches), 1)
        self.assertEqual(batches[0].entries, {"dispatch [compute 0123456789abcdef]": (3.0, 5.0, 0.1)})

    def test_pipelines_and_their_shaders(self):
        self.assertEqual(census_join.pipeline_of("dispatch [compute 0123456789abcdef]"),
                         ("compute 0123456789abcdef", [("Cs", "0123456789abcdef")]))
        self.assertEqual(census_join.pipeline_of("mesh [mesh 1111111111111111, pixel 2222222222222222]")[1],
                         [("Ms", "1111111111111111"), ("Ps", "2222222222222222")])
        self.assertIsNone(census_join.pipeline_of("copy resource"))
        self.assertIsNone(census_join.pipeline_of("clear [nothing here]"))

    def test_rows_sum_a_pipelines_commands_and_average_over_the_batches(self):
        batches = census_join.read_timing(LOG)
        rows = census_join.rows_of(batches[-1:])
        self.assertEqual([r.pipeline[-16:] for r in rows][:3],
                         ["2222222222222222", "6666666666666666", "1111111111111111"])
        b = rows[0]
        self.assertEqual((b.ms, b.commands, b.longest, b.words), (5.0, 15.0, 0.6, {"dispatch", "indirect"}))
        self.assertNotIn("copy resource", [r.pipeline for r in rows])
        both = {r.pipeline: r for r in census_join.rows_of(batches)}
        # (a pipeline one batch does not name counts 0 there)
        self.assertEqual((both["compute 1111111111111111"].ms, both["compute 1111111111111111"].batches), (3.0, 2))
        self.assertEqual((both["compute 3333333333333333"].ms, both["compute 3333333333333333"].batches), (0.6, 1))


class Report(unittest.TestCase):
    def test_ranked_card_time_against_each_programs_form(self):
        lines = census_join.report(CENSUS, LOG, LIST)
        self.assertIn("7 census lines, the last 1 of 2 timing batches; all commands 30.00 ms a frame, of which the "
                      "named pipelines 14.30", lines[0])
        self.assertEqual(lines[1], "  1.   5.00 ms (16.7%) in 15.0 commands (333 us each, the longest 0.60 ms): "
                                   "dispatch+indirect [compute 2222222222222222]")
        self.assertEqual(lines[2], "       Cs 22222222: wide fallback+wave-wide branches, wave 32, 2400 insts, 24 "
                                   "barriers, 40 wave ops, exact: fcmp 10 minmax 6, CS_Light_Tiles")
        text = "\n".join(lines)
        # (a graphics pipeline: each of its programs)
        self.assertIn("       Vs 55555555: plain, wave 0, 380 insts, exact: minmax 1 typed_load 3, VS_Mesh\n"
                      "       Ps 66666666: plain, wave 0, 650 insts, 4 wave ops, exact: fcmp 3 div 2 color 2, PS_Mesh",
                      text)
        # (a duplicate container: its code's line; a program the census does not have)
        self.assertIn("dispatch [compute eeeeeeeeeeeeeeee]\n       Cs eeeeeeee: paired, wave 32, 900 insts", text)
        self.assertIn("       Cs 99999999: no census line", text)
        self.assertIn("       Cs 33333333: plain, two host waves, wave 32, 700 insts, 6 barriers", text)
        self.assertNotIn("copy resource", text)
        at = lines.index("card time by form:")
        self.assertEqual(lines[at + 1:], [
            "    5.00 ms (16.7%) in 1 pipelines: compute: wide fallback+wave-wide branches",
            "    3.50 ms (11.7%) in 2 pipelines: compute: paired",
            "    3.00 ms (10.0%) in 1 pipelines: graphics: Vs plain / Ps plain",
            "    1.20 ms ( 4.0%) in 1 pipelines: compute: plain, two host waves",
            "    0.80 ms ( 2.7%) in 1 pipelines: compute: no census line",
            "    0.50 ms ( 1.7%) in 1 pipelines: compute: plain",
            "    0.30 ms ( 1.0%) in 1 pipelines: compute: (no form: an older census)",
        ])

    def test_without_the_list_a_duplicate_has_no_line(self):
        text = "\n".join(census_join.report(CENSUS, LOG))
        self.assertIn("dispatch [compute eeeeeeeeeeeeeeee]\n       Cs eeeeeeee: no census line", text)
        self.assertIn("    2.00 ms ( 6.7%) in 1 pipelines: compute: paired", text)

    def test_top_shows_fewer_and_the_sums_keep_all(self):
        lines = census_join.report(CENSUS, LOG, LIST, top=2)
        self.assertEqual(sum(1 for line in lines if line[:4].strip().endswith(".")), 2)
        self.assertIn("    0.30 ms ( 1.0%) in 1 pipelines: compute: (no form: an older census)", lines)

    def test_tsv_is_a_program_a_row(self):
        lines = census_join.report(CENSUS, LOG, LIST, tsv=True)
        head = lines[0].split("\t")
        rows = [dict(zip(head, line.split("\t"))) for line in lines[1:]]
        self.assertEqual(len(rows), 9)  # 8 pipelines, the graphics one two programs
        self.assertTrue(all(len(line.split("\t")) == len(head) for line in lines))
        self.assertEqual((rows[0]["rank"], rows[0]["form"], rows[0]["barrier"], rows[0]["name"]),
                         ("1", "wide fallback+wave-wide branches", "24", "CS_Light_Tiles"))
        self.assertEqual([r["stage"] for r in rows if r["rank"] == "2"], ["Vs", "Ps"])
        self.assertEqual(rows[-1]["form"], "(no form: an older census)")

    def test_no_names_keeps_hashes_and_forms_and_leaves_out_every_name(self):
        named = census_join.report(CENSUS, LOG, LIST)
        bare = census_join.report(CENSUS, LOG, LIST, names=False)
        self.assertEqual(len(bare), len(named))
        self.assertEqual(bare[2], "       Cs 22222222: wide fallback+wave-wide branches, wave 32, 2400 insts, 24 "
                                  "barriers, 40 wave ops, exact: fcmp 10 minmax 6")
        text = "\n".join(bare)
        for name in ("CS_Light_Tiles", "VS_Mesh", "PS_Mesh"):
            self.assertIn(name, "\n".join(named))
            self.assertNotIn(name, text)
        self.assertEqual(bare[bare.index("card time by form:"):], named[named.index("card time by form:"):])
        rows = census_join.report(CENSUS, LOG, LIST, tsv=True, names=False)
        head = rows[0].split("\t")
        self.assertEqual({dict(zip(head, r.split("\t")))["name"] for r in rows[1:]}, {""})

    def test_main_without_names(self):
        out = io.StringIO()
        with redirect_stdout(out):
            census_join.main([CENSUS, LOG, "--list", LIST, "--no-names"])
        self.assertIn("Cs 22222222: wide fallback+wave-wide branches", out.getvalue())
        self.assertNotIn("CS_Light_Tiles", out.getvalue())

    def test_a_log_without_timing(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "run.log")
            with open(path, "w") as f:
                f.write(traced("30.0 fps, 33.3 ms/frame") + "\n")
            self.assertEqual(census_join.report(CENSUS, path),
                             ["run.log: no timing lines (a run without VICTORY_GPU_TIMING=1)"])

    def test_main(self):
        out = io.StringIO()
        with redirect_stdout(out):
            census_join.main([CENSUS, LOG, "--list", LIST, "--batches", "2", "--top", "1"])
        text = out.getvalue()
        self.assertIn("the last 2 of 2 timing batches; all commands 29.00 ms a frame", text)
        self.assertIn("  1.   4.00 ms (13.8%) in 12.5 commands (320 us each, the longest 0.60 ms, named in 2 of 2)", text)
        with self.assertRaises(SystemExit), redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            census_join.main([CENSUS, LOG, "--batches", "0"])


if __name__ == "__main__":
    unittest.main()
