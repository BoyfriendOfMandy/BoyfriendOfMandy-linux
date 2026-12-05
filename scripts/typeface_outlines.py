#!/usr/bin/env python3
"""Writes crates/victory-gpu/src/host/overlay/outlines.rs: the outlines of the overlay's letters.

The overlay (crates/victory-gpu/src/host/overlay/) draws its text from TrueType outlines kept as Rust
source, two weights of JetBrains Mono 2.304 (SIL Open Font License 1.1; the licence is
crates/victory-gpu/src/host/overlay/OFL.txt). This script reads the two font files and writes the
outlines of the characters the overlay uses, as they are in the font (thousandths of an em, quadratic
contours), nothing else of the font: no hinting, kerning or other tables.

Usage: python3 scripts/typeface_outlines.py REGULAR.ttf BOLD.ttf > crates/victory-gpu/src/host/overlay/outlines.rs
(Debian and Ubuntu: the package fonts-jetbrains-mono, /usr/share/fonts/truetype/jetbrains-mono/
JetBrainsMono-Medium.ttf and JetBrainsMono-ExtraBold.ttf.) Standard library only.
"""

import struct
import sys

# Printable ASCII, then a few typographic marks the overlay writes: the middle dot, the times sign,
# the micro sign, the em dash and the ellipsis; then the menu's: single angle quotes round a value,
# the arrows of its keys and the bullet that marks a change.
CHARACTERS = "".join(chr(c) for c in range(32, 127)) + "·×µ—…" + "‹›←→↑↓•"


class Font:
    def __init__(self, path):
        self.data = open(path, "rb").read()
        count = struct.unpack(">H", self.data[4:6])[0]
        self.tables = {}
        for i in range(count):
            tag, _, offset, length = struct.unpack(">4sIII", self.data[12 + 16 * i : 28 + 16 * i])
            self.tables[tag.decode("latin-1")] = (offset, length)
        head = self.tables["head"][0]
        self.units = struct.unpack(">H", self.data[head + 18 : head + 20])[0]
        self.long_offsets = struct.unpack(">h", self.data[head + 50 : head + 52])[0] == 1
        hhea = self.tables["hhea"][0]
        self.metrics = struct.unpack(">H", self.data[hhea + 34 : hhea + 36])[0]
        self.cmap = self._cmap()

    def _u16(self, at):
        return struct.unpack(">H", self.data[at : at + 2])[0]

    def _cmap(self):
        base = self.tables["cmap"][0]
        out = {}
        for i in range(self._u16(base + 2)):
            platform, encoding, offset = struct.unpack(">HHI", self.data[base + 4 + 8 * i : base + 12 + 8 * i])
            table = base + offset
            if (platform, encoding) not in ((3, 1), (0, 3)) or self._u16(table) != 4:
                continue
            segments = self._u16(table + 6) // 2
            ends = table + 14
            starts = ends + 2 * segments + 2
            deltas = starts + 2 * segments
            ranges = deltas + 2 * segments
            for s in range(segments):
                end, start = self._u16(ends + 2 * s), self._u16(starts + 2 * s)
                delta, range_offset = self._u16(deltas + 2 * s), self._u16(ranges + 2 * s)
                for c in range(start, end + 1):
                    if c == 0xFFFF:
                        continue
                    if range_offset == 0:
                        glyph = (c + delta) & 0xFFFF
                    else:
                        at = ranges + 2 * s + range_offset + 2 * (c - start)
                        glyph = self._u16(at)
                        if glyph:
                            glyph = (glyph + delta) & 0xFFFF
                    out.setdefault(c, glyph)
            break
        return out

    def advance(self, glyph):
        hmtx = self.tables["hmtx"][0]
        index = min(glyph, self.metrics - 1)
        return self._u16(hmtx + 4 * index)

    def _location(self, glyph):
        loca = self.tables["loca"][0]
        if self.long_offsets:
            a, b = struct.unpack(">II", self.data[loca + 4 * glyph : loca + 4 * glyph + 8])
        else:
            a, b = (2 * v for v in struct.unpack(">HH", self.data[loca + 2 * glyph : loca + 2 * glyph + 4]))
        glyf = self.tables["glyf"][0]
        return glyf + a, b - a

    def contours(self, glyph):
        """The glyph's contours, each a list of (x, y, on the curve)."""
        at, length = self._location(glyph)
        if length == 0:
            return []
        count = struct.unpack(">h", self.data[at : at + 2])[0]
        if count < 0:
            return self._composite(at + 10)
        ends = struct.unpack(">%dH" % count, self.data[at + 10 : at + 10 + 2 * count])
        points = ends[-1] + 1
        p = at + 10 + 2 * count
        p += 2 + self._u16(p)  # the instructions, not kept
        flags = []
        while len(flags) < points:
            f = self.data[p]
            p += 1
            flags.append(f)
            if f & 8:
                repeat = self.data[p]
                p += 1
                flags.extend([f] * repeat)
        coordinates = []
        for short, same in ((2, 16), (4, 32)):
            value, values = 0, []
            for f in flags:
                if f & short:
                    step = self.data[p]
                    p += 1
                    value += step if f & same else -step
                elif not f & same:
                    value += struct.unpack(">h", self.data[p : p + 2])[0]
                    p += 2
                values.append(value)
            coordinates.append(values)
        out, first = [], 0
        for end in ends:
            out.append([(coordinates[0][i], coordinates[1][i], bool(flags[i] & 1)) for i in range(first, end + 1)])
            first = end + 1
        return out

    def _composite(self, p):
        out = []
        while True:
            flags, glyph = struct.unpack(">HH", self.data[p : p + 4])
            p += 4
            if flags & 1:
                dx, dy = struct.unpack(">hh", self.data[p : p + 4])
                p += 4
            else:
                dx, dy = struct.unpack(">bb", self.data[p : p + 2])
                p += 2
            if not flags & 2:
                raise ValueError("composite glyph placed by points")
            scale = None
            if flags & 8:
                scale = (struct.unpack(">h", self.data[p : p + 2])[0] / 16384.0,) * 2
                p += 2
            elif flags & 0x40:
                scale = tuple(v / 16384.0 for v in struct.unpack(">hh", self.data[p : p + 4]))
                p += 4
            elif flags & 0x80:
                raise ValueError("composite glyph with a 2x2 transform")
            for contour in self.contours(glyph):
                moved = []
                for x, y, on in contour:
                    if scale:
                        x, y = round(x * scale[0]), round(y * scale[1])
                    moved.append((x + dx, y + dy, on))
                out.append(moved)
            if not flags & 0x20:
                return out


def face(path, name, doc):
    font = Font(path)
    assert font.units == 1000, "the overlay's letters are kept in thousandths of an em"
    lines = [f"/// {doc}", f"pub(super) const {name}: [&[i16]; {len(CHARACTERS)}] = ["]
    for c in CHARACTERS:
        glyph = font.cmap[ord(c)]
        assert font.advance(glyph) == 600, f"{c!r} is not 600 wide: the overlay's letters are all one width"
        values = []
        contours = font.contours(glyph)
        values.append(len(contours))
        for contour in contours:
            values.append(len(contour))
            for x, y, on in contour:
                values.extend((2 * x + int(on), y))
        lines.append(f"    // {c!r} U+{ord(c):04X}")
        text = ", ".join(str(v) for v in values)
        lines.append(f"    &[{text}],")
    lines.append("];")
    return "\n".join(lines)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    regular, bold = sys.argv[1:]
    print("// @generated by scripts/typeface_outlines.py: do not edit.")
    print("//")
    print("// Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono).")
    print("// This file is licensed under the SIL Open Font License, Version 1.1 (OFL.txt beside it), not")
    print("// under the repository's GPL-3.0. It is a Modified Version of JetBrains Mono 2.304 in the")
    print("// licence's terms: the outlines of the characters below, Medium and ExtraBold, written as Rust")
    print("// source; no hinting or other tables. Our own name for it: the overlay's letters.")
    print()
    print("//! The overlay's letters as outlines: for each character of [`CHARACTERS`], its contours, each")
    print("//! a count of points and then the points, x and y in thousandths of an em from the left of the")
    print("//! character's cell and its baseline, x doubled and 1 added for a point on the curve (a point")
    print("//! off it is a quadratic control point, TrueType's way). Every character is 600 wide.")
    print()
    print("/// The characters, in the order of each weight's outlines below.")
    escaped = CHARACTERS.replace("\\", "\\\\").replace('"', '\\"')
    print(f'pub(super) const CHARACTERS: &str = "{escaped}";')
    print()
    print(face(regular, "BODY", "The body text's weight (Medium)."))
    print()
    print(face(bold, "BOLD", "The heavy weight (ExtraBold), for the frame rate and the headings."))


if __name__ == "__main__":
    main()
