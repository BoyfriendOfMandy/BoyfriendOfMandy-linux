//! A box of pixels the processor paints the overlay in: plain rectangles, text and the
//! frame-time graph's columns, in sRGB colours, then written out in the swap chain's format.
//!
//! Text is smoothed against what is already painted beneath it (the box's own colours), so the
//! box needs no blending on the card: it is copied over the picture as it is.

use std::ops::Range;

use super::typeface::Letters;

/// A colour, as sRGB values.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Colour(pub(crate) u8, pub(crate) u8, pub(crate) u8);

impl Colour {
    /// This colour laid over `under` with `alpha` (0 none, 255 all), in sRGB values as the
    /// picture's own interface would be (it keeps light text on dark as heavy as it is drawn).
    pub(crate) fn over(self, under: Colour, alpha: u8) -> Colour {
        let a = u32::from(alpha);
        Colour(mix(self.0, under.0, a), mix(self.1, under.1, a), mix(self.2, under.2, a))
    }

    /// The pixel of this colour, as the box keeps it: red, green, blue and an opaque alpha.
    fn pixel(self) -> [u8; 4] {
        [self.0, self.1, self.2, 0xFF]
    }
}

/// `top` laid over `bottom` at `a` of 255, rounded to nearest: x / 255 as (x + x / 256) / 256 of
/// x + 128, exact over this range.
fn mix(top: u8, bottom: u8, a: u32) -> u8 {
    let x = u32::from(top) * a + u32::from(bottom) * (255 - a) + 128;
    ((x + (x >> 8)) >> 8) as u8
}

/// A pixel of the box laid over by `colour` at `a`.
fn blend_pixel(p: &mut [u8; 4], colour: Colour, a: u8) {
    let a = u32::from(a);
    *p = [mix(colour.0, p[0], a), mix(colour.1, p[1], a), mix(colour.2, p[2], a), 0xFF];
}

/// The swap chain formats the overlay is written in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PixelFormat {
    /// 8 bits a channel, red first, sRGB values (`R8G8B8A8_UNORM`).
    Rgba8,
    /// 8 bits a channel, blue first (`B8G8R8A8_UNORM`).
    Bgra8,
    /// 10 bits a channel and 2 of alpha (`R10G10B10A2_UNORM`, the sRGB curve as the 8-bit ones).
    Rgb10a2,
    /// Half floats, linear light, 1.0 the sRGB white (`R16G16B16A16_FLOAT`, scRGB).
    Rgba16Float,
}

impl PixelFormat {
    /// Bytes a pixel.
    pub(crate) fn bytes(self) -> usize {
        match self {
            PixelFormat::Rgba16Float => 8,
            _ => 4,
        }
    }
}

/// A rectangle of the box, in pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Rect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Rect {
    pub(crate) fn new(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    pub(crate) fn right(self) -> i32 {
        self.x + self.width as i32
    }

    pub(crate) fn bottom(self) -> i32 {
        self.y + self.height as i32
    }
}

/// The box's pixels, rows from the top: sRGB red, green and blue, and an opaque alpha (the
/// first swap chain format's own bytes).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Canvas {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pixels: Vec<[u8; 4]>,
}

impl Canvas {
    pub(crate) fn new(width: u32, height: u32, background: Colour) -> Canvas {
        Canvas { width, height, pixels: vec![background.pixel(); width as usize * height as usize] }
    }

    pub(crate) fn rect(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// The pixel at `x`, `y` (none outside the box): for the tests and the previews.
    #[cfg(test)]
    pub(crate) fn at(&self, x: i32, y: i32) -> Option<Colour> {
        (x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height).then(|| {
            let p = self.pixels[y as usize * self.width as usize + x as usize];
            Colour(p[0], p[1], p[2])
        })
    }

    /// `r`, cut to the box.
    fn clip(&self, r: Rect) -> (Range<usize>, Range<usize>) {
        let x0 = r.x.clamp(0, self.width as i32) as usize;
        let x1 = r.right().clamp(0, self.width as i32) as usize;
        let y0 = r.y.clamp(0, self.height as i32) as usize;
        let y1 = r.bottom().clamp(0, self.height as i32) as usize;
        (x0..x1.max(x0), y0..y1.max(y0))
    }

    /// Paints `r` in `colour`.
    pub(crate) fn fill(&mut self, r: Rect, colour: Colour) {
        let (xs, ys) = self.clip(r);
        let width = self.width as usize;
        for y in ys {
            self.pixels[y * width + xs.start..y * width + xs.end].fill(colour.pixel());
        }
    }

    /// Lays `colour` over one pixel at `alpha`.
    pub(crate) fn blend(&mut self, x: i32, y: i32, colour: Colour, alpha: u8) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            blend_pixel(&mut self.pixels[y as usize * self.width as usize + x as usize], colour, alpha);
        }
    }

    /// A line across of `r`'s width at its top, a dash of `dash` pixels lit then `dash` dark
    /// (0: unbroken).
    pub(crate) fn dashes(&mut self, r: Rect, colour: Colour, alpha: u8, dash: u32) {
        for x in 0..r.width {
            if dash == 0 || (x / dash).is_multiple_of(2) {
                for y in 0..r.height {
                    self.blend(r.x + x as i32, r.y + y as i32, colour, alpha);
                }
            }
        }
    }

    /// Writes `text` with its first character's origin at `x` and its baseline at `baseline`,
    /// cut at `clip` (none: the box); the x where it ends.
    pub(crate) fn text(&mut self, letters: &Letters, x: i32, baseline: i32, text: &str, colour: Colour, clip: Option<Rect>) -> i32 {
        let (xs, ys) = self.clip(clip.unwrap_or(self.rect()));
        let width = self.width as usize;
        let mut origin = x;
        for c in text.chars() {
            let g = letters.glyph(c);
            // The glyph's rows and columns inside the clip.
            let (gx, gy) = (origin + g.left, baseline - g.top);
            let cols = (xs.start as i32 - gx).max(0)..(xs.end as i32 - gx).min(g.width as i32);
            let rows = (ys.start as i32 - gy).max(0)..(ys.end as i32 - gy).min(g.height as i32);
            origin += letters.advance as i32;
            if cols.is_empty() || rows.is_empty() {
                continue;
            }
            for row in rows {
                let from = (row as u32 * g.width) as usize;
                let coverage = &g.coverage[from + cols.start as usize..from + cols.end as usize];
                let at = (gy + row) as usize * width + (gx + cols.start) as usize;
                for (p, &a) in self.pixels[at..at + coverage.len()].iter_mut().zip(coverage) {
                    match a {
                        0 => {}
                        255 => *p = colour.pixel(),
                        a => blend_pixel(p, colour, a),
                    }
                }
            }
        }
        origin
    }

    /// Writes the rows `rows` of the box in `format`, each `pitch` bytes apart in `out`
    /// (which holds every row of the box, `pitch` * height bytes or more).
    pub(crate) fn write(&self, format: PixelFormat, pitch: usize, rows: Range<u32>, out: &mut [u8]) {
        let width = self.width as usize;
        let bytes = format.bytes();
        for y in rows.start.min(self.height)..rows.end.min(self.height) {
            let line = &self.pixels[y as usize * width..(y as usize + 1) * width];
            let to = &mut out[y as usize * pitch..y as usize * pitch + width * bytes];
            match format {
                PixelFormat::Rgba8 => to.copy_from_slice(line.as_flattened()),
                PixelFormat::Bgra8 => {
                    // Red and blue swapped, as words (which the compiler does many at a time).
                    for (o, p) in to.as_chunks_mut::<4>().0.iter_mut().zip(line) {
                        let v = u32::from_le_bytes(*p);
                        *o = ((v & 0xFF00_FF00) | (v >> 16 & 0xFF) | (v & 0xFF) << 16).to_le_bytes();
                    }
                }
                PixelFormat::Rgb10a2 => {
                    for (o, p) in to.as_chunks_mut::<4>().0.iter_mut().zip(line) {
                        let packed = TEN_BITS[p[0] as usize] | TEN_BITS[p[1] as usize] << 10 | TEN_BITS[p[2] as usize] << 20 | 3 << 30;
                        *o = packed.to_le_bytes();
                    }
                }
                PixelFormat::Rgba16Float => {
                    let halves = halves();
                    for (o, p) in to.as_chunks_mut::<8>().0.iter_mut().zip(line) {
                        let [r, g, b] = [p[0], p[1], p[2]].map(|v| halves[v as usize].to_le_bytes());
                        *o = [r[0], r[1], g[0], g[1], b[0], b[1], 0x00, 0x3C];
                    }
                }
            }
        }
    }
}

/// Each 8-bit value as a 10-bit one, rounded (looked up: quicker here than working it out).
const TEN_BITS: [u32; 256] = {
    let mut out = [0u32; 256];
    let mut v = 0;
    while v < 256 {
        out[v] = (v as u32 * 1023 + 127) / 255;
        v += 1;
    }
    out
};

/// Each sRGB value's linear light as a half float, for the scRGB format; made once.
fn halves() -> &'static [u16; 256] {
    static HALVES: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    HALVES.get_or_init(|| {
        let mut out = [0u16; 256];
        for (v, half) in out.iter_mut().enumerate() {
            let s = v as f32 / 255.0;
            let linear = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
            *half = to_half(linear);
        }
        out
    })
}

/// A float in [0, 1] as a half float (rounded to nearest).
fn to_half(v: f32) -> u16 {
    let v = v.clamp(0.0, 1.0);
    if v == 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exponent <= 0 {
        // Too small for a normal half: a subnormal one, 2^-24 a step.
        return (v / 2f32.powi(-24)).round() as u16;
    }
    let mantissa = bits & 0x7F_FFFF;
    let half = ((exponent as u32) << 10) | (mantissa >> 13);
    // Round half up on the bits dropped; a carry into the exponent is still right.
    (half + ((mantissa >> 12) & 1)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_laid_over_each_other() {
        let white = Colour(255, 255, 255);
        let black = Colour(0, 0, 0);
        assert_eq!(white.over(black, 0), black);
        assert_eq!(white.over(black, 255), white);
        assert_eq!(white.over(black, 128), Colour(128, 128, 128));
        assert_eq!(Colour(200, 100, 0).over(Colour(0, 100, 200), 51), Colour(40, 100, 160));
        // The quick division is the exact one, rounded, for every value and alpha.
        for top in 0..=255u8 {
            for bottom in [0u8, 1, 77, 128, 254, 255] {
                for a in 0..=255u32 {
                    let exact = ((f64::from(top) * f64::from(a) + f64::from(bottom) * f64::from(255 - a)) / 255.0).round() as u8;
                    assert_eq!(mix(top, bottom, a), exact, "{top} {bottom} {a}");
                }
            }
        }
    }

    #[test]
    fn half_floats_are_exact_where_they_can_be() {
        assert_eq!(to_half(0.0), 0);
        assert_eq!(to_half(1.0), 0x3C00);
        assert_eq!(to_half(0.5), 0x3800);
        assert_eq!(to_half(0.25), 0x3400);
        assert_eq!(to_half(2f32.powi(-24)), 1);
        let table = halves();
        assert_eq!((table[0], table[255]), (0, 0x3C00));
        assert_eq!((TEN_BITS[0], TEN_BITS[1], TEN_BITS[128], TEN_BITS[255]), (0, 4, 514, 1023));

        // Rising, as the light does.
        assert!(table.windows(2).all(|w| w[0] < w[1]));
    }

    /// Each format writes the colours where its channels are, and nothing past the rows asked.
    #[test]
    fn every_format_writes_its_own_bytes() {
        let mut c = Canvas::new(2, 2, Colour(255, 0, 0));
        c.fill(Rect::new(1, 0, 1, 2), Colour(0, 0, 255));
        for (format, red, blue) in [
            (PixelFormat::Rgba8, vec![255, 0, 0, 255], vec![0, 0, 255, 255]),
            (PixelFormat::Bgra8, vec![0, 0, 255, 255], vec![255, 0, 0, 255]),
            (PixelFormat::Rgb10a2, 0xC000_03FFu32.to_le_bytes().to_vec(), 0xFFF0_0000u32.to_le_bytes().to_vec()),
            (PixelFormat::Rgba16Float, vec![0, 0x3C, 0, 0, 0, 0, 0, 0x3C], vec![0, 0, 0, 0, 0, 0x3C, 0, 0x3C]),
        ] {
            let pitch = 32;
            let mut out = vec![0xAA; pitch * 2];
            c.write(format, pitch, 0..1, &mut out);
            let n = format.bytes();
            assert_eq!(&out[..n], &red[..], "{format:?}");
            assert_eq!(&out[n..2 * n], &blue[..], "{format:?}");
            assert!(out[2 * n..].iter().all(|&b| b == 0xAA), "{format:?}: only the row asked for");
        }
    }

    #[test]
    fn painting_stays_inside_the_box() {
        let mut c = Canvas::new(4, 3, Colour(0, 0, 0));
        c.fill(Rect::new(-2, -2, 100, 100), Colour(9, 9, 9));
        assert!(c.pixels.iter().all(|&p| p == Colour(9, 9, 9).pixel()));
        c.fill(Rect::new(10, 10, 5, 5), Colour(1, 1, 1));
        c.dashes(Rect::new(-5, 1, 2, 2), Colour(1, 1, 1), 255, 0);
        c.blend(-1, 0, Colour(1, 1, 1), 255);
        c.blend(4, 0, Colour(1, 1, 1), 255);
        assert!(c.pixels.iter().all(|&p| p == Colour(9, 9, 9).pixel()));
        assert_eq!(c.at(4, 0), None);
    }
}
