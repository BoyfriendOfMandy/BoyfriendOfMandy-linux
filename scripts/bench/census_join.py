#!/usr/bin/env python3
"""Sets the card time a run measured per program against the form the translator gave each one.

  census_join.py CENSUS RUN.log [--list LIST] [--batches N] [--top N] [--tsv]

CENSUS is the file `VICTORY_SHADER_CENSUS=<file> victory translate <the title's folder>` appends
to (apps/victory/src/translate.rs, `census_line`): one line per translated program, its label
(`... #<container hash> ~<code hash> <stage>`), then tab-separated `name=value` fields: `wave64`
(the console program's), `form` (the tries of the translator that made it: `plain`, `paired`,
`wide fallback+wave-wide branches` and so on), `wave` (the host wave size it asks for, 0 none),
`x_*` (console instructions the translation writes out in a form of its own for exactness), and
the host module's instructions by kind (`total`, `barrier`, `wave_op`, `guard_select`, ...).
Take it as the run translates: the run's `VICTORY_*` switches, and `VICTORY_HOST_WAVE=32` for a
card of 32-lane waves (NVIDIA). Older census files without `form` and `wave` still join.

RUN.log is the log of a run with `VICTORY_GPU_TIMING=1` (scripts/linux/playtest.sh's `gputiming`
row): with every frame line the card's time over all commands, then the 40 heaviest kinds of
command, each a command word and a pipeline (`dispatch [compute <hash>]`, `draw [vertex <hash>,
pixel <hash>]`). The last N of those batches (--batches, default 1) are taken; a pipeline a batch
does not name counts 0 there, below that batch's cut.

LIST (optional) is `victory translate --list`'s output: a container whose code another container
has already (its `~` hash) is translated once and has no census line; the list's `duplicate`
lines give its code's census line.

Out: per pipeline, the heaviest first, its card time a frame, share of all commands, commands a
frame and microseconds a command, then each of its programs: stage, container hash, form, host
wave, host instructions, group barriers, wave operations, the exactness sites, and its name; then
card time by form (a compute pipeline by its program's form, a graphics one by its programs').
--tsv writes the per-pipeline rows tab-separated instead. Standard library only. Tests:
python3 -m unittest discover -s scripts/bench -p 'test_census_join.py'
"""

import argparse
import os
import re
import sys
from dataclasses import dataclass, field

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import frames  # noqa: E402

# A census line's label: the container's hash (16 hex digits, as a run's log names a shader),
# the hash of its code (8), and the program's stage, last.
LABEL_HASH = re.compile(r"#([0-9a-f]{16})\b")
LABEL_CODE = re.compile(r"~([0-9a-f]{8})\b")
LABEL_NAME = re.compile(r"@0x[0-9a-fA-F]+ (.*?) #[0-9a-f]{16}")
# `victory translate --list`'s line of a container translated already under another one's code.
LIST_DUPLICATE = re.compile(r"#([0-9a-f]{16}) ~([0-9a-f]{8})\s+duplicate\s*$")
# The census's stage of each of a pipeline's shaders (the layer's `Shader::stage`).
STAGE_OF = {"compute": "Cs", "vertex": "Vs", "pixel": "Ps", "mesh": "Ms", "geometry": "Gs", "domain": "Ds", "hull": "Hs"}
# The total of a batch: "all 320 kinds together: 61.5 ms a frame; ..."
BATCH_TOTAL = re.compile(r"all (\d+) kinds together: ([\d.]+) ms a frame")
# The exactness sites of a census line, in its order (translate.rs EXACT_SITES).
EXACT = ("x_fcmp", "x_div", "x_minmax", "x_typed_load", "x_color")


@dataclass
class Program:
    """One census line."""
    hash: str
    stage: str
    code: str = ""
    name: str = ""
    fields: dict = field(default_factory=dict)

    def form(self):
        """The form, with what the census line says of its waves: `plain` alone says nothing
        of a console wave64 program run in host waves of 32 (two of them exchanging)."""
        form = self.fields.get("form", "")
        if not form:
            return "(no form: an older census)"
        wave64, wave = self.fields.get("wave64") == "1", self.fields.get("wave", "")
        if wave64 and wave == "32" and form == "plain":
            return "plain, two host waves"
        if wave64 and wave == "64":
            return form + ", wave64 kept"
        return form

    def number(self, name):
        try:
            return int(self.fields.get(name, ""))
        except ValueError:
            return None


def read_census(path):
    """{(container hash, stage): Program} and {(code hash, stage): Program} of a census file;
    a line without a container hash is skipped, a later line of the same program wins."""
    by_hash, by_code = {}, {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            parts = line.rstrip("\r\n").split("\t")
            label = parts[0]
            h = LABEL_HASH.search(label)
            words = label.split()
            if not h or not words:
                continue
            fields = dict(p.split("=", 1) for p in parts[1:] if "=" in p)
            code = LABEL_CODE.search(label)
            name = LABEL_NAME.search(label)
            p = Program(h.group(1), words[-1], code.group(1) if code else "", (name.group(1) if name else "").strip(), fields)
            by_hash[(p.hash, p.stage)] = p
            if p.code:
                by_code[(p.code, p.stage)] = p
    return by_hash, by_code


def read_list(path):
    """{container hash: code hash} of `translate --list`'s duplicate lines."""
    out = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            m = LIST_DUPLICATE.search(line.rstrip("\r\n"))
            if m:
                out[m.group(1)] = m.group(2)
    return out


@dataclass
class Batch:
    total_ms: float
    kinds: int
    # what (a command word and a pipeline) -> (ms a frame, commands a frame, longest ms)
    entries: dict = field(default_factory=dict)


def read_timing(path):
    """The timing batches of a run's log, in order: each frame line's total and its heaviest
    commands. Lines of other threads between them are skipped."""
    batches = []
    for line in frames.complete_lines(path):
        m = frames.TRACED.match(frames.ANSI.sub("", line))
        if not m:
            continue
        text = m.group(2)
        if frames.CARD_BY_COMMAND_ALL in text:
            t = BATCH_TOTAL.search(text)
            batches.append(Batch(float(t.group(2)) if t else 0.0, int(t.group(1)) if t else 0))
            continue
        c = frames.CARD_BY_COMMAND.search(text)
        if c and batches:
            what = c.group(4).strip()
            ms, n, longest = float(c.group(1)), float(c.group(2)), float(c.group(3))
            was = batches[-1].entries.get(what, (0.0, 0.0, 0.0))
            batches[-1].entries[what] = (was[0] + ms, was[1] + n, max(was[2], longest))
    return batches


def pipeline_of(what):
    """The pipeline a timed command names (the text in its brackets) and its shaders as
    (stage, container hash); None for a command without a pipeline (a copy, a clear)."""
    m = re.search(r"\[([^\]]*)\]", what)
    if not m:
        return None
    shaders = []
    for part in m.group(1).split(","):
        words = part.split()
        if len(words) == 2 and words[0] in STAGE_OF:
            shaders.append((STAGE_OF[words[0]], words[1]))
    return (m.group(1), shaders) if shaders else None


@dataclass
class Row:
    pipeline: str
    shaders: list
    words: set
    ms: float = 0.0
    commands: float = 0.0
    longest: float = 0.0
    batches: int = 0


def rows_of(batches):
    """Per pipeline over `batches`: card ms a frame and commands a frame (means over the
    batches, 0 where one does not name it), the longest command, and in how many it is named;
    the heaviest first. Commands without a pipeline are left out."""
    rows = {}
    for b in batches:
        seen = set()
        for what, (ms, n, longest) in b.entries.items():
            p = pipeline_of(what)
            if p is None:
                continue
            key, shaders = p
            r = rows.setdefault(key, Row(key, shaders, set()))
            r.words.add(what.split(" ", 1)[0])
            r.ms += ms / len(batches)
            r.commands += n / len(batches)
            r.longest = max(r.longest, longest)
            if key not in seen:
                r.batches += 1
                seen.add(key)
    return sorted(rows.values(), key=lambda r: (-r.ms, r.pipeline))


def find(stage, h, by_hash, by_code, duplicates):
    """The census line of the program `h` runs as `stage`, through its code's hash where it is
    a duplicate; None when the census has none."""
    p = by_hash.get((h, stage))
    if p is None and h in duplicates:
        p = by_code.get((duplicates[h], stage))
    return p


def program_text(stage, h, p, names=True):
    """A program's part of a pipeline's line (`names`: with the program's name from its census label)."""
    if p is None:
        return f"{stage} {h[:8]}: no census line"
    n = p.number
    exact = " ".join(f"{k[2:]} {n(k)}" for k in EXACT if n(k))
    parts = [
        f"{stage} {h[:8]}: {p.form()}",
        f"wave {p.fields.get('wave', '?')}",
        f"{n('total')} insts" if n("total") is not None else "insts ?",
        f"{n('barrier')} barriers" if n("barrier") else "",
        f"{n('wave_op')} wave ops" if n("wave_op") else "",
        f"exact: {exact}" if exact else "",
        p.name if names else "",
    ]
    return ", ".join(x for x in parts if x)


def form_key(programs):
    """What a pipeline's card time is summed under: a compute pipeline's program's form; a
    graphics pipeline's programs' forms, by stage."""
    if len(programs) == 1:
        stage, _, p = programs[0]
        return f"{'compute' if stage == 'Cs' else stage}: {p.form() if p else 'no census line'}"
    return "graphics: " + " / ".join(f"{stage} {p.form() if p else 'no census line'}" for stage, _, p in programs)


def report(census_path, log_path, list_path=None, batches=1, top=40, tsv=False, names=True):
    """The report's lines. `names`: False leaves out each program's name (its census label names the title's
    file it came from, which is not to leave the PC); the hashes stay."""
    by_hash, by_code = read_census(census_path)
    duplicates = read_list(list_path) if list_path else {}
    timing = read_timing(log_path)
    if not timing:
        return [f"{os.path.basename(log_path)}: no timing lines (a run without VICTORY_GPU_TIMING=1)"]
    taken = timing[-batches:]
    rows = rows_of(taken)
    total = sum(b.total_ms for b in taken) / len(taken)
    out = []
    if tsv:
        out.append("\t".join(["rank", "ms_frame", "share", "commands_frame", "us_command", "longest_ms", "batches",
                              "commands", "pipeline", "stage", "hash", "form", "wave", "total", "barrier", "wave_op",
                              "guard_select", *EXACT, "name"]))
    else:
        out.append(f"card time by pipeline against the translator's form: {len(by_hash)} census lines, the last "
                   f"{len(taken)} of {len(timing)} timing batches; all commands {total:.2f} ms a frame, of which the "
                   f"named pipelines {sum(r.ms for r in rows):.2f}")
    by_form = {}
    for rank, r in enumerate(rows, 1):
        programs = [(stage, h, find(stage, h, by_hash, by_code, duplicates)) for stage, h in r.shaders]
        key = form_key(programs)
        ms, n = by_form.get(key, (0.0, 0))
        by_form[key] = (ms + r.ms, n + 1)
        if rank > top:
            continue
        each = r.ms / r.commands * 1000 if r.commands else 0.0
        share = r.ms / total * 100 if total else 0.0
        if tsv:
            for stage, h, p in programs:
                f = (lambda k: p.fields.get(k, "")) if p else (lambda k: "")
                out.append("\t".join([str(rank), f"{r.ms:.3f}", f"{share:.1f}", f"{r.commands:.1f}", f"{each:.0f}",
                                      f"{r.longest:.3f}", f"{r.batches}/{len(taken)}", "+".join(sorted(r.words)),
                                      r.pipeline, stage, h, p.form() if p else "", f("wave"), f("total"), f("barrier"),
                                      f("wave_op"), f("guard_select"), *(f(k) for k in EXACT), p.name if p and names else ""]))
            continue
        named = f", named in {r.batches} of {len(taken)}" if len(taken) > 1 else ""
        out.append(f"{rank:>3}. {r.ms:6.2f} ms ({share:4.1f}%) in {r.commands:.1f} commands ({each:.0f} us each, "
                   f"the longest {r.longest:.2f} ms{named}): {'+'.join(sorted(r.words))} [{r.pipeline}]")
        for stage, h, p in programs:
            out.append("       " + program_text(stage, h, p, names))
    if not tsv:
        out.append("card time by form:")
        for key, (ms, n) in sorted(by_form.items(), key=lambda kv: (-kv[1][0], kv[0])):
            share = ms / total * 100 if total else 0.0
            out.append(f"  {ms:6.2f} ms ({share:4.1f}%) in {n} pipelines: {key}")
    return out


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("census", help="the file VICTORY_SHADER_CENSUS names (victory translate)")
    p.add_argument("log", help="a run's log with VICTORY_GPU_TIMING=1")
    p.add_argument("--list", help="victory translate --list's output: the duplicates' code")
    p.add_argument("--batches", type=int, default=1, help="the last N timing batches (default 1)")
    p.add_argument("--top", type=int, default=40, help="pipelines shown (default 40; the by-form sums take all)")
    p.add_argument("--tsv", action="store_true", help="the rows tab-separated, a program a row")
    p.add_argument("--no-names", action="store_true",
                   help="leave out the programs' names (they name the title's files): what may be sent off the PC")
    args = p.parse_args(argv)
    if args.batches < 1:
        p.error("--batches is at least 1")
    sys.stdout.write("\n".join(report(args.census, args.log, args.list, args.batches, args.top, args.tsv, not args.no_names)) + "\n")


if __name__ == "__main__":
    main()
