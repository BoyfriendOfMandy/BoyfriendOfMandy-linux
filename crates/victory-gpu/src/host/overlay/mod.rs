//! The overlay's look, painted by the processor: what `panel.rs` and `menu.rs` copy onto the
//! swap chain's buffer. Nothing here touches the card or Windows, so it builds, is tested and
//! paints its previews on any system.
//!
//! - The compact box (the frame-rate line's place, `VICTORY_FPS_LINE`, on by default): the
//!   frame rate rendered, big and coloured by how it fares, the frame time and a sparkline of
//!   the last seconds; with frame generation, the frames shown too.
//! - The detailed layout (F3's second step, `VICTORY_PANEL=1`): the stats panel's numbers in
//!   sections, with a frame-time graph, the 1 % low and a bar of video memory.
//! - The settings menu (F1): this project's name over it, its settings in sections in our own
//!   words ([`menu_look`]), our name, build and author under it.
//! - The advisor (F2) and the start's notice: their lines in sentences ([`words`]), in the same
//!   letters and colours.
//!
//! Its colours are its own: a deep indigo box, violet for this project (names, headings, the
//! line picked, a stripe along each box's top), green, amber and red for how a number fares.
//!
//! The letters are JetBrains Mono's (SIL Open Font License 1.1, `OFL.txt`), kept as outlines in
//! `outlines.rs` and filled at the picture's size: smooth from 720 lines to 2160 and over. Every
//! box is opaque and smoothed against its own colours: a frame copies it, as it copied the old
//! boxes; nothing is blended on the card.
//!
//! `VICTORY_OVERLAY_STYLE=classic` brings back the old look exactly (white dots on black, the
//! panel's ten lines, the line at the top): [`classic`].

pub(crate) mod canvas;
pub(crate) mod classic;
pub(crate) mod history;
pub(crate) mod look;
pub(crate) mod menu_look;
#[rustfmt::skip]
mod outlines;
pub(crate) mod typeface;
pub(crate) mod words;

use std::sync::{Arc, Mutex, OnceLock};

/// Which look the overlay has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Style {
    /// This one: the compact box, the detailed layout, the new letters.
    New,
    /// The old one, exactly: the line at the top, the ten-line panel, the dot letters.
    Classic,
}

/// The style `VICTORY_OVERLAY_STYLE` asks for: `classic` the old look, anything else (or unset)
/// the new one.
pub(crate) fn style_of(value: Option<&str>) -> Style {
    match value {
        Some(v) if v.trim().eq_ignore_ascii_case("classic") => Style::Classic,
        _ => Style::New,
    }
}

/// The look `VICTORY_OVERLAY_STYLE` asks for, read once.
pub(crate) fn style() -> Style {
    static STYLE: OnceLock<Style> = OnceLock::new();
    *STYLE.get_or_init(|| style_of(std::env::var("VICTORY_OVERLAY_STYLE").ok().as_deref()))
}

/// Whether the old look was asked for (`VICTORY_OVERLAY_STYLE=classic`).
pub(crate) fn classic() -> bool {
    style() == Style::Classic
}

/// What F3 shows in the new look: the compact box, the detailed layout, or nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Layout {
    Compact,
    Detailed,
    Off,
}

impl Layout {
    /// The layout two switches give: the stats panel's (`VICTORY_PANEL`, the detailed layout)
    /// before the frame-rate line's (`VICTORY_FPS_LINE`, the compact box).
    pub(crate) fn of(panel: bool, fps_line: bool) -> Layout {
        match (panel, fps_line) {
            (true, _) => Layout::Detailed,
            (false, true) => Layout::Compact,
            (false, false) => Layout::Off,
        }
    }

    /// F3 pressed: compact, then detailed, then off, then compact again. The two switches (the
    /// panel's, the frame-rate line's) that give the next layout.
    pub(crate) fn after_f3(self) -> (bool, bool) {
        match self {
            Layout::Compact => (true, true),
            Layout::Detailed => (false, false),
            Layout::Off => (false, true),
        }
    }
}

/// The letters for a picture `height` lines high: made once for a height and kept while the
/// picture keeps it (every box is drawn on the same picture).
pub(crate) fn type_for(height: u32) -> Arc<look::Type> {
    static LAST: Mutex<Option<(u32, Arc<look::Type>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((h, t)) if *h == height => t.clone(),
        _ => {
            let t = Arc::new(look::Type::new(height));
            *last = Some((height, t.clone()));
            t
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_is_asked_by_name_alone() {
        assert_eq!(style_of(None), Style::New);
        assert_eq!(style_of(Some("")), Style::New);
        assert_eq!(style_of(Some("new")), Style::New);
        assert_eq!(style_of(Some("1")), Style::New);
        assert_eq!(style_of(Some("classic")), Style::Classic);
        assert_eq!(style_of(Some(" Classic ")), Style::Classic);
        assert_eq!(style_of(Some("CLASSIC")), Style::Classic);
    }

    /// F3 goes round compact, detailed, off, from wherever the switches started it.
    #[test]
    fn f3_goes_round_the_three_layouts() {
        assert_eq!(Layout::of(false, true), Layout::Compact);
        assert_eq!(Layout::of(true, true), Layout::Detailed);
        assert_eq!(Layout::of(true, false), Layout::Detailed);
        assert_eq!(Layout::of(false, false), Layout::Off);
        for start in [(false, true), (true, true), (true, false), (false, false)] {
            let mut switches = start;
            let mut seen = Vec::new();
            for _ in 0..6 {
                let layout = Layout::of(switches.0, switches.1);
                seen.push(layout);
                switches = layout.after_f3();
            }
            let next = |l: Layout| match l {
                Layout::Compact => Layout::Detailed,
                Layout::Detailed => Layout::Off,
                Layout::Off => Layout::Compact,
            };
            assert!(seen.windows(2).all(|w| w[1] == next(w[0])), "{start:?}: {seen:?}");
        }
    }

    #[test]
    fn letters_are_made_once_for_a_height() {
        let a = type_for(1080);
        let b = type_for(1080);
        assert!(Arc::ptr_eq(&a, &b));
        let c = type_for(2160);
        assert_eq!(c.body.advance, 2 * a.body.advance);
    }
}

/// What painting costs the submitting thread: each box at 1080, 1440 and 2160 lines, painted
/// and written out in each swap chain format, as a frame pays for it when its numbers or its
/// graph change. Run it with `cargo test -p victory-gpu --release painting_cost -- --ignored
/// --nocapture` (or `rustc --test` on this folder, anywhere).
#[cfg(test)]
mod cost {
    use std::time::Instant;

    use super::canvas::{Canvas, PixelFormat};
    use super::history::History;
    use super::look::{self, Compact, Detailed, Tone, Type};

    /// The median of `runs` timings of `f`, in µs.
    fn time(runs: usize, mut f: impl FnMut()) -> f64 {
        let mut all: Vec<f64> = (0..runs)
            .map(|_| {
                let began = Instant::now();
                f();
                began.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        all.sort_by(f64::total_cmp);
        all[runs / 2]
    }

    fn written(c: &Canvas, format: PixelFormat, rows: std::ops::Range<u32>, out: &mut Vec<u8>) {
        let pitch = (c.width as usize * format.bytes()).next_multiple_of(256);
        out.resize(pitch * c.height as usize, 0);
        c.write(format, pitch, rows, out);
    }

    #[test]
    #[ignore = "a benchmark: run it by name"]
    fn painting_cost() {
        let mut history = History::default();
        let mut at = 0.0;
        for i in 0..400 {
            let ms = if i % 40 == 0 { 90.0 } else { 24.0 };
            at += f64::from(ms) / 1e3;
            history.push(at, ms);
        }
        let detailed = Detailed { fps: 41.3, ms: 24.2, longest: 90.0, one_percent_low: Some(11.1), output: (3840, 2160), console: "Series X".into(), build: "v2026.11.28.03-290".into(), ..Detailed::default() };
        let lines: Vec<(String, Tone)> = (0..29).map(|i| (format!("  SETTING NUMBER {i:<12} < VALUE {i} >"), if i == 5 { Tone::Picked } else { Tone::Plain })).collect();
        let mut out = Vec::new();
        println!("µs per paint (median of 200): paint, then write out as RGBA8 / BGRA8 / RGB10A2 / RGBA16F");
        for height in [1080u32, 1440, 2160] {
            let made = Instant::now();
            let t = Type::new(height);
            println!("{height} lines: letters made in {:.0} µs", made.elapsed().as_secs_f64() * 1e6);
            let compact = Compact { fps: 41.3, shown_per_frame: 1 };
            let c = look::compact(&t, &compact, &history, at);
            let d = look::detailed(&t, &detailed, &history, at);
            let m = look::lines_box(&t, &lines, 60, 29);
            let graph = look::detailed_graph_rect(&t);
            let band = graph.y as u32..graph.bottom() as u32;
            let rows = |c: &Canvas| 0..c.height;
            let formats = [PixelFormat::Rgba8, PixelFormat::Bgra8, PixelFormat::Rgb10a2, PixelFormat::Rgba16Float];
            let report = |name: &str, size: (u32, u32), paint: f64, writes: [f64; 4]| {
                println!(
                    "  {name:<22} {:>4}x{:<4} paint {paint:>7.1}  write {:>6.1} {:>6.1} {:>6.1} {:>6.1}",
                    size.0, size.1, writes[0], writes[1], writes[2], writes[3]
                );
            };
            let paint = time(200, || drop(look::compact(&t, &compact, &history, at)));
            let writes = formats.map(|f| time(200, || written(&c, f, rows(&c), &mut out)));
            report("compact (all)", (c.width, c.height), paint, writes);
            let paint = time(200, || drop(look::detailed(&t, &detailed, &history, at)));
            let writes = formats.map(|f| time(200, || written(&d, f, rows(&d), &mut out)));
            report("detailed (numbers)", (d.width, d.height), paint, writes);
            let mut again = d.clone();
            let paint = time(200, || look::detailed_graph(&mut again, &t, &history, at));
            let writes = formats.map(|f| time(200, || written(&d, f, band.clone(), &mut out)));
            report("detailed (graph only)", (graph.width, graph.height), paint, writes);
            let paint = time(200, || drop(look::lines_box(&t, &lines, 60, 29)));
            let writes = formats.map(|f| time(200, || written(&m, f, rows(&m), &mut out)));
            report("menu", (m.width, m.height), paint, writes);
        }
    }
}
