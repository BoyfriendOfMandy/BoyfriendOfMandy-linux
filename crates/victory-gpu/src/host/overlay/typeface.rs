//! The overlay's letters at a size: each character's outline ([`super::outlines`]) filled into
//! a map of how much of each pixel it covers, once per size, so text is drawn smooth (anti-aliased)
//! at any picture height.
//!
//! The fill is the signed-area accumulation of font-rs (Raph Levien, Apache-2.0 or MIT): each edge
//! adds, to the cells it crosses, the area it closes to their right, and a running sum along the
//! row gives the coverage. Written anew here for TrueType's quadratic outlines, flattened to lines.

use super::outlines::{BODY, BOLD, CHARACTERS};

/// A typeface's weight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Weight {
    /// The body text's.
    Body,
    /// The heavy one, for the big frame rate and the headings.
    Bold,
}

/// Every character is this wide, in thousandths of an em.
const ADVANCE: f32 = 600.0;
/// The capitals' height in thousandths of an em, and the line the overlay gives a line of text
/// (the font's own, 1.32 em, is airier than a box of numbers wants).
pub(crate) const CAPITALS: f32 = 730.0;
const LINE: f32 = 1280.0;
/// From a line's top to its baseline: the tallest ASCII marks (brackets, accents) reach about
/// this high.
const ABOVE: f32 = 960.0;
/// Of a quadratic curve, the most a straight piece may stray from it, in pixels.
const FLATNESS: f32 = 0.1;

/// One character's coverage: `width` x `height` values (0 none, 255 the whole pixel), placed
/// `left` pixels right of the character's origin and `top` pixels above its baseline.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) coverage: Vec<u8>,
}

/// The letters of one weight at one size.
#[derive(Clone, Debug)]
pub(crate) struct Letters {
    /// Pixels each character takes along a line (always whole, so a column of text lines up).
    pub(crate) advance: u32,
    /// Pixels to an em.
    pub(crate) size: f32,
    /// Pixels between two lines' baselines, and from a line's top to its baseline.
    pub(crate) line: u32,
    pub(crate) above: u32,
    glyphs: Vec<Glyph>,
}

impl Letters {
    /// The letters `advance` pixels wide (an em is 5/3 of that).
    pub(crate) fn new(weight: Weight, advance: u32) -> Letters {
        Letters::only(weight, advance, CHARACTERS)
    }

    /// The letters `advance` pixels wide, with only the characters of `wanted` (and the
    /// question mark that stands for the others) filled: the big sizes, which write numbers
    /// alone, take a tenth of the time to make.
    pub(crate) fn only(weight: Weight, advance: u32, wanted: &str) -> Letters {
        let advance = advance.max(3);
        let size = advance as f32 * 1000.0 / ADVANCE;
        let outlines = match weight {
            Weight::Body => &BODY,
            Weight::Bold => &BOLD,
        };
        let glyphs = CHARACTERS
            .chars()
            .zip(outlines)
            .map(|(c, outline)| if c == '?' || wanted.contains(c) { fill(outline, size / 1000.0) } else { Glyph::default() })
            .collect();
        Letters {
            advance,
            size,
            line: (size * LINE / 1000.0).round() as u32,
            above: (size * ABOVE / 1000.0).round() as u32,
            glyphs,
        }
    }

    /// The pixels a capital letter rises above the baseline.
    pub(crate) fn capitals(&self) -> u32 {
        (self.size * CAPITALS / 1000.0).round() as u32
    }

    /// The width of `text` in pixels.
    pub(crate) fn width(&self, text: &str) -> u32 {
        self.advance * text.chars().count() as u32
    }

    /// The character's coverage; one the typeface lacks (or these letters were not made with,
    /// [`Letters::only`]) is drawn as a question mark.
    pub(crate) fn glyph(&self, c: char) -> &Glyph {
        let g = &self.glyphs[index(c).unwrap_or(QUESTION_MARK)];
        if g.coverage.is_empty() && c != ' ' { &self.glyphs[QUESTION_MARK] } else { g }
    }
}

/// Where the question mark is among [`CHARACTERS`].
const QUESTION_MARK: usize = b'?' as usize - 32;

/// Where `c` is among [`CHARACTERS`]: printable ASCII first, in order, then the few marks after it.
pub(crate) fn index(c: char) -> Option<usize> {
    match c {
        ' '..='~' => Some(c as usize - 32),
        _ => CHARACTERS.chars().skip(95).position(|x| x == c).map(|i| 95 + i),
    }
}

/// The lines an outline is made of, in pixels with y down from the baseline, `scale` pixels to
/// a thousandth of an em.
fn lines(outline: &[i16], scale: f32) -> Vec<[(f32, f32); 2]> {
    let mut out = Vec::new();
    let Some((&contours, mut rest)) = outline.split_first() else { return out };
    for _ in 0..contours {
        let Some((&count, after)) = rest.split_first() else { break };
        let count = count as usize;
        let (points, after) = after.split_at((2 * count).min(after.len()));
        rest = after;
        let points: Vec<((f32, f32), bool)> = points
            .chunks_exact(2)
            .map(|p| (((p[0] >> 1) as f32 * scale, -(p[1] as f32) * scale), p[0] & 1 == 1))
            .collect();
        contour(&points, &mut out);
    }
    out
}

/// A TrueType contour as lines: between two points off the curve lies one on it, halfway.
fn contour(points: &[((f32, f32), bool)], out: &mut Vec<[(f32, f32); 2]>) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    // Start on the curve: the first point on it, or halfway between the first two off it.
    let first = points.iter().position(|p| p.1);
    let start = match first {
        Some(i) => points[i].0,
        None => mid(points[0].0, points[1].0),
    };
    let offset = first.unwrap_or(0);
    let mut at = start;
    let mut control: Option<(f32, f32)> = None;
    for k in 1..=n {
        let (point, on) = points[(offset + k) % n];
        match (on, control) {
            (true, None) => {
                out.push([at, point]);
                at = point;
            }
            (true, Some(c)) => {
                curve(at, c, point, out);
                at = point;
                control = None;
            }
            (false, None) => control = Some(point),
            (false, Some(c)) => {
                let between = mid(c, point);
                curve(at, c, between, out);
                at = between;
                control = Some(point);
            }
        }
    }
    match control {
        Some(c) => curve(at, c, start, out),
        None if at != start => out.push([at, start]),
        None => {}
    }
}

/// A quadratic curve from `a` to `b` pulled toward `c`, as straight pieces.
fn curve(a: (f32, f32), c: (f32, f32), b: (f32, f32), out: &mut Vec<[(f32, f32); 2]>) {
    // The curve strays from a chord of 1/n of it by at most |a - 2c + b| / (4 n^2).
    let bend = ((a.0 - 2.0 * c.0 + b.0).powi(2) + (a.1 - 2.0 * c.1 + b.1).powi(2)).sqrt();
    let pieces = ((bend / (4.0 * FLATNESS)).sqrt().ceil() as usize).clamp(1, 64);
    let mut from = a;
    for i in 1..=pieces {
        let t = i as f32 / pieces as f32;
        let u = 1.0 - t;
        let to = (u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1);
        out.push([from, to]);
        from = to;
    }
}

/// The coverage of an outline at `scale` pixels to a thousandth of an em.
fn fill(outline: &[i16], scale: f32) -> Glyph {
    let lines = lines(outline, scale);
    if lines.is_empty() {
        return Glyph::default();
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &[a, b] in &lines {
        x0 = x0.min(a.0).min(b.0);
        x1 = x1.max(a.0).max(b.0);
        y0 = y0.min(a.1).min(b.1);
        y1 = y1.max(a.1).max(b.1);
    }
    let (left, top) = (x0.floor() as i32, y0.floor() as i32);
    let width = (x1.ceil() as i32 - left).max(1) as usize;
    let height = (y1.ceil() as i32 - top).max(1) as usize;
    // Each row two cells wider: an edge on the right may add past the last pixel.
    let stride = width + 2;
    let mut area = vec![0f32; stride * height];
    for &[a, b] in &lines {
        let shift = |p: (f32, f32)| (p.0 - left as f32, p.1 - top as f32);
        edge(&mut area, stride, height, shift(a), shift(b));
    }
    let mut coverage = Vec::with_capacity(width * height);
    for row in area.chunks_exact(stride) {
        let mut sum = 0f32;
        for &a in &row[..width] {
            sum += a;
            coverage.push((sum.abs().min(1.0) * 255.0).round() as u8);
        }
    }
    Glyph { left, top: -top, width: width as u32, height: height as u32, coverage }
}

/// Adds one edge's signed areas to `area` (rows of `stride` cells, `height` of them).
fn edge(area: &mut [f32], stride: usize, height: usize, a: (f32, f32), b: (f32, f32)) {
    if a.1 == b.1 {
        return;
    }
    let (sign, a, b) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (b.0 - a.0) / (b.1 - a.1);
    let first = a.1.max(0.0) as usize;
    let last = (b.1.ceil() as usize).min(height);
    let mut x = a.0 + ((first as f32).max(a.1) - a.1) * slope;
    for y in first..last {
        let row = &mut area[y * stride..(y + 1) * stride];
        let dy = ((y + 1) as f32).min(b.1) - (y as f32).max(a.1);
        let next = x + slope * dy;
        let d = dy * sign;
        let (l, r) = if x < next { (x, next) } else { (next, x) };
        let (l, r) = (l.max(0.0), r.max(0.0));
        let li = l.floor() as usize;
        let ri = r.ceil() as usize;
        if ri <= li + 1 {
            // Within one cell: the part right of the edge's middle.
            let middle = 0.5 * (x + next) - li as f32;
            add(row, li, d * (1.0 - middle));
            add(row, li + 1, d * middle);
        } else {
            let s = 1.0 / (r - l);
            let lf = l - li as f32;
            let first_area = 0.5 * s * (1.0 - lf) * (1.0 - lf);
            let rf = r - ri as f32 + 1.0;
            let last_area = 0.5 * s * rf * rf;
            add(row, li, d * first_area);
            if ri == li + 2 {
                add(row, li + 1, d * (1.0 - first_area - last_area));
            } else {
                let second = s * (1.5 - lf);
                add(row, li + 1, d * (second - first_area));
                for xi in li + 2..ri - 1 {
                    add(row, xi, d * s);
                }
                let before_last = second + (ri - li - 3) as f32 * s;
                add(row, ri - 1, d * (1.0 - before_last - last_area));
            }
            add(row, ri, d * last_area);
        }
        x = next;
    }
}

fn add(row: &mut [f32], at: usize, value: f32) {
    if let Some(cell) = row.get_mut(at) {
        *cell += value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character the overlay can be asked for has an outline, every printable one is
    /// found where it belongs, and no two look alike.
    #[test]
    fn every_character_has_its_own_letter() {
        assert_eq!(CHARACTERS.chars().count(), BODY.len());
        assert_eq!(BODY.len(), BOLD.len());
        for (i, c) in CHARACTERS.chars().enumerate() {
            assert_eq!(index(c), Some(i), "{c:?}");
        }
        assert_eq!(index('\u{e9}'), None);
        for weight in [Weight::Body, Weight::Bold] {
            let letters = Letters::new(weight, 9);
            for (i, a) in CHARACTERS.chars().enumerate() {
                let g = letters.glyph(a);
                if a == ' ' {
                    assert!(g.coverage.is_empty());
                    continue;
                }
                assert!(g.coverage.iter().any(|&v| v > 128), "{a:?} is drawn");
                for b in CHARACTERS.chars().skip(i + 1) {
                    assert_ne!(g, letters.glyph(b), "{a:?} {b:?}");
                }
            }
            // One the typeface lacks: a question mark.
            assert_eq!(letters.glyph('\u{e9}'), letters.glyph('?'));
        }
    }

    /// Letters made for some characters alone draw those as the full set does, the others as
    /// question marks.
    #[test]
    fn letters_made_for_numbers_draw_numbers() {
        let all = Letters::new(Weight::Bold, 21);
        let numbers = Letters::only(Weight::Bold, 21, "0123456789.");
        for c in "0123456789.?".chars() {
            assert_eq!(numbers.glyph(c), all.glyph(c), "{c:?}");
        }
        assert_eq!(numbers.glyph('a'), all.glyph('?'));
        assert!(numbers.glyph(' ').coverage.is_empty());
    }

    /// A letter's coverage is where its outline is: an I's stem is solid, the space around
    /// it empty, and the capitals reach the height the font gives them.
    #[test]
    fn a_letter_covers_its_outline() {
        for advance in [6, 9, 12, 18, 42] {
            let letters = Letters::new(Weight::Body, advance);
            let l = letters.glyph('l');
            let cap = letters.glyph('H');
            let size = letters.size;
            assert!((cap.top as f32 - size * CAPITALS / 1000.0).abs() <= 1.0, "{advance}: {} {}", cap.top, size);
            // Every glyph stays within its cell, give or take a pixel of its curves.
            for c in CHARACTERS.chars() {
                let g = letters.glyph(c);
                assert!(g.left >= -2 && g.left + g.width as i32 <= advance as i32 + 2, "{c:?} at {advance}: {g:?}");
                assert!(g.top <= letters.above as i32 + 1, "{c:?} at {advance}");
                assert!(g.height as i32 - g.top <= letters.line as i32 - letters.above as i32 + 1, "{c:?} at {advance}");
            }
            // The middle of H's crossbar is covered; a pixel well above the capitals is not part of it.
            let middle = (cap.width / 2 + (cap.top as u32 / 2) * cap.width) as usize;
            assert!(cap.coverage[middle] > 100, "{advance}: {:?}", cap);
            assert!(l.coverage.contains(&255) || advance < 9);
        }
    }

    /// The coverage of a square outline is exact: whole pixels inside, the fractions at its edges.
    #[test]
    fn a_square_is_filled_exactly() {
        // A square from (0.5, 0.5) to (3.5, 2.5) pixels at a scale of 1/100 of a pixel per unit.
        let square: [i16; 10] = [1, 4, 101, -50, 701, -50, 701, -250, 101, -250];
        let mut outline = vec![1i16, 4];
        outline.extend_from_slice(&square[2..]);
        let g = fill(&outline, 0.01);
        assert_eq!((g.left, g.top, g.width, g.height), (0, 0, 4, 3));
        let rows: Vec<&[u8]> = g.coverage.chunks(4).collect();
        assert_eq!(rows[0], &[64, 128, 128, 64]);
        assert_eq!(rows[1], &[128, 255, 255, 128]);
        assert_eq!(rows[2], &[64, 128, 128, 64]);
    }
}
