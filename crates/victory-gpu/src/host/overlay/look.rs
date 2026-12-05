//! The overlay's look: its colours, sizes and the layouts of its boxes, painted by the processor
//! from plain numbers (nothing here touches the card): the compact box, the detailed layout, and
//! the lines of the settings menu (F1), the advisor (F2) and the start's notice.

use super::canvas::{Canvas, Colour, Rect};
use super::classic::Reading;
use super::history::{self, History};
use super::menu_look;
use super::typeface::{Letters, Weight};

/// The colours, sRGB: a deep indigo box with violet for this project (its name, the headings,
/// the line picked, the stripe along each box's top), unlike the old look's white dots on black
/// and the other fork's amber on slate; green, amber and red say how a number fares and appear
/// nowhere else.
pub(crate) mod palette {
    use super::Colour;

    /// The box, a raised band (a title, the graph's well), the line picked, and the box's edge.
    pub(crate) const BOX: Colour = Colour(20, 17, 32);
    pub(crate) const RAISED: Colour = Colour(34, 29, 54);
    pub(crate) const PICKED: Colour = Colour(53, 42, 92);
    pub(crate) const EDGE: Colour = Colour(66, 56, 106);
    /// Text: numbers and what matters, labels, and the author's line.
    pub(crate) const TEXT: Colour = Colour(240, 238, 248);
    pub(crate) const LABEL: Colour = Colour(163, 156, 190);
    pub(crate) const FAINT: Colour = Colour(116, 108, 148);
    /// This project's own colour, violet: its name, the headings, a setting's value, the line
    /// picked and each box's top.
    pub(crate) const ACCENT: Colour = Colour(167, 139, 250);
    /// How a number fares: well, so-so, badly.
    pub(crate) const GOOD: Colour = Colour(74, 222, 128);
    pub(crate) const FAIR: Colour = Colour(251, 191, 36);
    pub(crate) const POOR: Colour = Colour(248, 113, 113);
}

/// How a number fares.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fares {
    Well,
    SoSo,
    Badly,
}

impl Fares {
    pub(crate) fn colour(self) -> Colour {
        match self {
            Fares::Well => palette::GOOD,
            Fares::SoSo => palette::FAIR,
            Fares::Badly => palette::POOR,
        }
    }
}

/// Frame rates from which the number is green and amber: about 60 and 30, 5 % under them so a
/// rate held at 60 or 30 by a cap (59.6, 29.8) reads as that cap, not as missing it.
pub(crate) const GREEN_FROM_FPS: f64 = 57.0;
pub(crate) const AMBER_FROM_FPS: f64 = 28.5;

/// How a frame rate fares: green about 60 and up, amber from about 30, red under that.
pub(crate) fn frame_rate_fares(fps: f64) -> Fares {
    if fps >= GREEN_FROM_FPS {
        Fares::Well
    } else if fps >= AMBER_FROM_FPS {
        Fares::SoSo
    } else {
        Fares::Badly
    }
}

/// How a frame time in ms fares: as the frame rate it would be held at.
pub(crate) fn frame_time_fares(ms: f64) -> Fares {
    frame_rate_fares(1000.0 / ms.max(0.001))
}

/// Shares of the video memory budget from which the bar is amber and red. The advisor (F2) calls
/// the memory full at 97 %; the bar warns before that.
pub(crate) const AMBER_FROM_SHARE: f64 = 0.80;
pub(crate) const RED_FROM_SHARE: f64 = 0.95;

/// How the video memory in use fares against the budget.
pub(crate) fn memory_fares(used: f64, budget: f64) -> Fares {
    let share = if budget > 0.0 { used / budget } else { 0.0 };
    if share >= RED_FROM_SHARE {
        Fares::Badly
    } else if share >= AMBER_FROM_SHARE {
        Fares::SoSo
    } else {
        Fares::Well
    }
}

/// The letters and spacing for a picture of a height: everything is sized for 1080 lines and
/// scaled with the height (at least to 3/4, at 720 lines and under, to stay readable).
pub(crate) struct Type {
    /// Pixels to a pixel at 1080 lines.
    pub(crate) unit: f32,
    /// Body text, and in bold (a box's title, a line's lead); small labels; small bold
    /// (headings); the big frame rate; mid-size bold.
    pub(crate) body: Letters,
    pub(crate) body_bold: Letters,
    pub(crate) small: Letters,
    pub(crate) heading: Letters,
    pub(crate) big: Letters,
    pub(crate) mid: Letters,
}

impl Type {
    pub(crate) fn new(height: u32) -> Type {
        let unit = (height as f32 / 1080.0).clamp(0.75, 4.0);
        // The widths of a character at 1080 lines: 9 pixels is 15-pixel text.
        let width = |at_1080: f32| (at_1080 * unit).round() as u32;
        Type {
            unit,
            body: Letters::new(Weight::Body, width(9.0)),
            body_bold: Letters::new(Weight::Bold, width(9.0)),
            small: Letters::new(Weight::Body, width(8.0)),
            heading: Letters::new(Weight::Bold, width(8.0)),
            big: Letters::only(Weight::Bold, width(21.0), NUMBERS),
            mid: Letters::only(Weight::Bold, width(12.0), NUMBERS),
        }
    }

    /// `at_1080` pixels at this height.
    pub(crate) fn px(&self, at_1080: f32) -> u32 {
        ((at_1080 * self.unit).round() as u32).max(1)
    }
}

/// What the big sizes write.
const NUMBERS: &str = "0123456789.";

/// Pixels below a line's baseline its letters may reach.
fn below(letters: &Letters) -> u32 {
    letters.line - letters.above
}

/// `text` cut to `columns` characters, an ellipsis in place of what is cut.
pub(crate) fn fit(text: &str, columns: usize) -> String {
    if text.chars().count() <= columns {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(columns.saturating_sub(1)).collect();
    if columns > 0 {
        out.push('\u{2026}');
    }
    out
}

/// `text` right-aligned in `columns` characters (cut to them).
fn right(text: &str, columns: usize) -> String {
    let text = fit(text, columns);
    format!("{}{text}", " ".repeat(columns - text.chars().count()))
}

/// The graph's top in ms for frames as long as `longest`, and whether a frame went past it: the
/// smallest of a few round heights that holds them, never under 40 ms (so both guides show) nor
/// over 200 (a load's second-long frame would flatten the rest to nothing; it is drawn cut at
/// the top, and the longest frame's number says how long it was).
pub(crate) fn graph_top(longest: f32) -> (f32, bool) {
    const TOPS: [f32; 6] = [40.0, 50.0, 70.0, 100.0, 150.0, 200.0];
    match TOPS.iter().find(|&&top| longest <= top) {
        Some(&top) => (top, false),
        None => (TOPS[TOPS.len() - 1], true),
    }
}

/// The frame time each of `width` columns shows for the `seconds` before `now`: the longest
/// frame that lasted into its slice of time (none if nothing did), so a spike is never lost
/// between two columns and a long frame is as wide as it lasted.
pub(crate) fn columns(frames: impl Iterator<Item = (f64, f32)>, now: f64, seconds: f64, width: u32) -> Vec<Option<f32>> {
    let mut out = vec![None; width as usize];
    if width == 0 || seconds <= 0.0 {
        return out;
    }
    let start = now - seconds;
    let per = f64::from(width) / seconds;
    for (end, ms) in frames {
        let began = end - f64::from(ms) / 1e3;
        if end < start || began > now {
            continue;
        }
        let first = ((began - start) * per).floor().max(0.0) as usize;
        let last = (((end - start) * per).ceil() as usize).clamp(1, width as usize) - 1;
        for column in &mut out[first.min(last)..=last] {
            *column = Some(column.map_or(ms, |c: f32| c.max(ms)));
        }
    }
    out
}

/// A column of the graph is a spike, drawn in red, when its frame took half as long again as
/// the window's middle frame and at least this many ms more.
const SPIKE_MS: f32 = 8.0;

/// The frame times of the `seconds` before `now` as a graph filling `r`: a column for each pixel,
/// in the colour of how the window's middle frame fares, its spikes in red; dashed guides at 60
/// and 30 frames a second (16.7 and 33.3 ms), labelled in `labels` (if given) to the right of
/// the frames; a frame past the top is cut there, with a red mark.
fn graph(canvas: &mut Canvas, r: Rect, history: &History, now: f64, seconds: f64, labels: Option<&Letters>) {
    canvas.fill(r, palette::RAISED);
    let gutter = labels.map_or(0, |l| l.width("33.3") + 2 * l.advance / 2);
    let plot = Rect::new(r.x, r.y, r.width.saturating_sub(gutter), r.height);
    let columns = columns(history.since(now, seconds), now, seconds, plot.width);
    let mut times: Vec<f32> = columns.iter().flatten().copied().collect();
    times.sort_by(f32::total_cmp);
    let middle = times.get(times.len() / 2).copied().unwrap_or(0.0);
    let longest = times.last().copied().unwrap_or(0.0);
    let (top, _) = graph_top(longest);
    let usual = frame_time_fares(f64::from(middle)).colour();
    let spike = (middle * 1.5).max(middle + SPIKE_MS);
    let (usual_area, spike_area) = (usual.over(palette::RAISED, 70), palette::POOR.over(palette::RAISED, 70));
    let height = plot.height as f32;
    let y_of = |ms: f32| plot.bottom() as f32 - (ms.min(top) / top) * height;
    for (i, column) in columns.iter().enumerate() {
        let Some(ms) = *column else { continue };
        let x = plot.x + i as i32;
        let (colour, area) = if ms >= spike { (palette::POOR, spike_area) } else { (usual, usual_area) };
        let y = y_of(ms);
        let whole = y.ceil() as i32;
        // The area under the line (the well's colour, tinted), then the line: two pixels, its
        // top edge smoothed.
        canvas.fill(Rect::new(x, whole, 1, (plot.bottom() - whole).max(0) as u32), area);
        let edge = ((whole as f32 - y) * 255.0).round() as u8;
        canvas.blend(x, whole - 1, colour, edge);
        canvas.blend(x, whole, colour, 255);
        canvas.blend(x, whole + 1, colour, 200);
        if ms > top {
            canvas.fill(Rect::new(x, plot.y, 1, (plot.height / 12).max(2)), palette::POOR);
        }
    }
    let guides = [(33.3f32, "33.3"), (16.7, "16.7")].map(|(ms, label)| (y_of(ms).round() as i32, label));
    for (i, &(y, label)) in guides.iter().enumerate() {
        canvas.dashes(Rect::new(plot.x, y, plot.width, 1), palette::TEXT, 90, 3);
        let Some(letters) = labels else { continue };
        // Centred on its guide; the lower one left out when the two would touch (a high top).
        let cap = letters.capitals() as i32;
        if i == 1 && y - guides[0].0 < cap + 3 {
            continue;
        }
        let x = plot.right() + letters.advance as i32 / 2;
        canvas.text(letters, x, (y + cap / 2).clamp(r.y + cap, r.bottom()), label, palette::LABEL, Some(r));
    }
}

/// The compact box's sparkline: the last seconds of frame times.
pub(crate) const SPARKLINE_SECONDS: f64 = 5.0;

/// What the compact box shows: the frames rendered a second (the meter's, as the frame-rate
/// line had them) and, with frame generation, the frames shown for each one rendered.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Compact {
    pub(crate) fps: f64,
    pub(crate) shown_per_frame: u32,
}

/// The compact box's parts: where each goes in a box of `size`.
struct CompactParts {
    size: (u32, u32),
    /// The number's right edge, the labels' left edge, and the baselines of the two (or, with
    /// frame generation, three) lines.
    number_right: i32,
    labels_left: i32,
    labels_columns: usize,
    baselines: [i32; 3],
    sparkline: Rect,
}

/// The parts of a compact box whose big number has `digits` places.
fn compact_parts(t: &Type, framegen: bool, digits: usize) -> CompactParts {
    let pad = t.px(10.0) as i32;
    let bar = t.px(3.0) as i32;
    let gap = t.px(7.0) as i32;
    let number_right = bar + pad + digits as i32 * t.big.advance as i32;
    let labels_left = number_right + gap;
    // "rendered fps", or "fps"; under it the frame time, at most "999.9 ms".
    let labels_columns = if framegen { 12 } else { 8 };
    let sparkline_left = labels_left + labels_columns as i32 * t.small.advance as i32 + gap;
    let first = pad + t.small.capitals() as i32;
    let second = first + t.small.line as i32;
    // Frame generation's line, under a little space.
    let third = second + t.small.line as i32 + t.px(4.0) as i32;
    let last = if framegen { third } else { second };
    let height = last + below(&t.small) as i32 + pad - t.px(2.0) as i32;
    let width = sparkline_left + t.px(100.0) as i32 + pad;
    let sparkline = Rect::new(sparkline_left, pad, (width - pad - sparkline_left) as u32, (second + below(&t.small) as i32 - pad) as u32);
    CompactParts {
        size: (width as u32, height as u32),
        number_right,
        labels_left,
        labels_columns,
        baselines: [first, second, third],
        sparkline,
    }
}

/// The most places the compact box's big number takes: up to 999 frames a second.
const DIGITS: usize = 3;

/// The compact box's texts: the frame rate rendered, the frame time, and with frame generation
/// the frame rate shown; and how many places the big number takes (two at least, so the box
/// keeps its width from 10 to 99 frames a second).
fn compact_texts(t: &Type, c: &Compact) -> (String, String, Option<String>, usize) {
    let fps = format!("{:.0}", c.fps.clamp(0.0, 999.0));
    let ms = format!("{:.1} ms", (1000.0 / c.fps.max(0.001)).min(999.9));
    let shown = (c.shown_per_frame > 1).then(|| format!("{:.0}", (c.fps * f64::from(c.shown_per_frame)).clamp(0.0, 9999.0)));
    let shown_places = shown.as_ref().map_or(0, |s| t.mid.width(s).div_ceil(t.big.advance) as usize);
    let places = fps.len().max(shown_places).clamp(2, DIGITS);
    (fps, ms, shown, places)
}

/// The largest compact box, with frame generation's line or without: what its buffers hold.
pub(crate) fn compact_size(t: &Type, framegen: bool) -> (u32, u32) {
    compact_parts(t, framegen, DIGITS).size
}

/// The compact box: the frame rate rendered, big and coloured by how it fares; the frame time;
/// a sparkline of the last [`SPARKLINE_SECONDS`]; and, while frame generation shows more frames
/// than are rendered, both, labelled. As wide as its number needs, at most [`compact_size`].
pub(crate) fn compact(t: &Type, c: &Compact, history: &History, now: f64) -> Canvas {
    let framegen = c.shown_per_frame > 1;
    let (fps, ms, shown, places) = compact_texts(t, c);
    let p = compact_parts(t, framegen, places);
    let mut canvas = Canvas::new(p.size.0, p.size.1, palette::BOX);
    let fares = frame_rate_fares(c.fps);
    frame(&mut canvas, t, Some(fares.colour()));
    let x = p.number_right - t.big.width(&fps) as i32;
    canvas.text(&t.big, x, p.baselines[1], &fps, fares.colour(), None);
    let labels = Rect::new(p.labels_left, 0, p.labels_columns as u32 * t.small.advance, p.size.1);
    let name = if framegen { "rendered fps" } else { "fps" };
    canvas.text(&t.small, p.labels_left, p.baselines[0], name, palette::LABEL, Some(labels));
    canvas.text(&t.small, p.labels_left, p.baselines[1], &fit(&ms, p.labels_columns), palette::TEXT, Some(labels));
    if let Some(shown) = shown {
        let x = p.number_right - t.mid.width(&shown) as i32;
        canvas.text(&t.mid, x, p.baselines[2], &shown, palette::TEXT, None);
        let all = Rect::new(p.labels_left, 0, p.size.0 - p.labels_left as u32, p.size.1);
        let name = format!("shown fps \u{b7} {}\u{d7} frame gen", c.shown_per_frame);
        canvas.text(&t.small, p.labels_left, p.baselines[2], &name, palette::LABEL, Some(all));
    }
    graph(&mut canvas, p.sparkline, history, now, SPARKLINE_SECONDS, None);
    canvas
}

/// The box's edge, this project's violet stripe along its top, and a bar down its left side in
/// `accent` if given.
fn frame(canvas: &mut Canvas, t: &Type, accent: Option<Colour>) {
    let r = canvas.rect();
    let one = t.px(1.0);
    canvas.fill(Rect::new(0, r.bottom() - one as i32, r.width, one), palette::EDGE);
    canvas.fill(Rect::new(0, 0, one, r.height), palette::EDGE);
    canvas.fill(Rect::new(r.right() - one as i32, 0, one, r.height), palette::EDGE);
    canvas.fill(Rect::new(0, 0, r.width, stripe(t)), palette::ACCENT);
    if let Some(colour) = accent {
        canvas.fill(Rect::new(0, 0, t.px(3.0), r.height), colour);
    }
}

/// The violet stripe's height.
fn stripe(t: &Type) -> u32 {
    t.px(2.0)
}

/// What the detailed layout shows; each number as the stats panel has always given it
/// (`panel.rs`, its `Reading`).
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Detailed {
    /// Frames rendered a second, a frame's time and the longest frame's, in ms, over the last
    /// half second; the 1 % low of the graph's seconds.
    pub(crate) fps: f64,
    pub(crate) ms: f64,
    pub(crate) longest: f64,
    pub(crate) one_percent_low: Option<f64>,
    /// "GPU QUEUED": the ms of a frame the card had work queued (a frame's time less the card's
    /// idle time; not its busy time: with submissions sent ahead it always has some). "WAITS FOR
    /// GPU": the ms of a frame the submitting thread waited for the card.
    pub(crate) queued_ms: f64,
    pub(crate) waits_ms: f64,
    pub(crate) draws: f64,
    pub(crate) dropped: f64,
    /// The picture's size, the scene's (DLSS's, when it upscales), DLSS's mode and preset.
    pub(crate) output: (u32, u32),
    pub(crate) scene: Option<(u32, u32)>,
    pub(crate) dlss: Option<(String, Option<char>)>,
    pub(crate) shown_per_frame: u32,
    pub(crate) rays: bool,
    /// GB: the process's committed memory, the card's memory in use and its budget, and the
    /// shared memory in use.
    pub(crate) ram: f64,
    pub(crate) vram: f64,
    pub(crate) budget: f64,
    pub(crate) shared: f64,
    /// The console profile, the build, and what the overlay costs the submitting thread in µs a
    /// frame.
    pub(crate) console: String,
    pub(crate) build: String,
    pub(crate) cost_us: f64,
}

impl Detailed {
    /// The detailed layout's numbers: the stats panel's `reading` (every number as it gives
    /// it), the 1 % low and what the overlay costs a frame.
    pub(crate) fn of(r: &Reading, one_percent_low: Option<f64>, cost_us: f64) -> Detailed {
        Detailed {
            fps: r.fps,
            ms: r.ms,
            longest: r.worst,
            one_percent_low,
            queued_ms: r.queued_ms,
            waits_ms: r.waits_ms,
            draws: r.draws,
            dropped: r.dropped,
            // With DLSS, its output's size, as the panel's "OUTPUT"; else the picture's.
            output: r.dlss.map_or(r.output, |(_, _, [w, h], _)| (w, h)),
            scene: r.dlss.map(|(_, [w, h], _, _)| (w, h)),
            dlss: r.dlss.map(|(mode, _, _, preset)| (mode.to_owned(), preset)),
            shown_per_frame: r.shown_per_frame,
            rays: r.rays,
            ram: r.ram,
            vram: r.vram,
            budget: r.budget,
            shared: r.shared,
            console: words(r.console),
            build: r.build.to_owned(),
            cost_us,
        }
    }
}

/// "SERIES X" as "Series X".
fn words(capitals: &str) -> String {
    let word = |w: &str| {
        let mut letters = w.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters.flat_map(char::to_lowercase)).collect())
    };
    capitals.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// The detailed layout's lengths: its columns of text, in characters.
const LEFT_COLUMNS: usize = 26;
const RIGHT_COLUMNS: usize = 32;
const GUTTER_COLUMNS: usize = 3;
/// The width of a label in the right column.
const RIGHT_LABELS: usize = 12;
/// Lines of the card's and the picture's sections, and of memory's and the build's.
const CARD_LINES: usize = 6;
const MEMORY_LINES: usize = 4;

/// Where the detailed layout's parts go.
struct DetailedParts {
    size: (u32, u32),
    pad: i32,
    /// The header's height (this project's name on a band).
    header: i32,
    right_x: i32,
    /// The headings' baselines: performance, the card and the picture, memory and the build.
    headings: [i32; 3],
    /// The two lines under the performance heading, the graph, and the first line of the
    /// card's section and of memory's.
    numbers: [i32; 2],
    graph: Rect,
    card: i32,
    memory: i32,
}

fn detailed_parts(t: &Type) -> DetailedParts {
    let pad = t.px(12.0) as i32;
    let body = &t.body;
    let line = body.line as i32;
    let width = 2 * pad + (LEFT_COLUMNS + GUTTER_COLUMNS + RIGHT_COLUMNS) as i32 * body.advance as i32;
    let right_x = pad + (LEFT_COLUMNS + GUTTER_COLUMNS) as i32 * body.advance as i32;
    let heading_gap = t.heading.capitals() as i32 + t.px(9.0) as i32;
    let section_gap = t.px(14.0) as i32;
    let header = (body.line + t.px(10.0)) as i32;
    let first_heading = header + pad + t.heading.capitals() as i32;
    let numbers = [first_heading + heading_gap + t.px(4.0) as i32, 0];
    let numbers = [numbers[0], numbers[0] + line];
    let graph_top = numbers[1] + below(body) as i32 + t.px(6.0) as i32;
    let graph = Rect::new(pad, graph_top, (width - 2 * pad) as u32, t.px(62.0));
    let card_heading = graph.bottom() + section_gap + t.heading.capitals() as i32;
    let card = card_heading + heading_gap;
    let memory_heading = card + (CARD_LINES as i32 - 1) * line + below(body) as i32 + section_gap + t.heading.capitals() as i32;
    let memory = memory_heading + heading_gap;
    let height = memory + (MEMORY_LINES as i32 - 1) * line + below(body) as i32 + pad;
    DetailedParts {
        size: (width as u32, height as u32),
        pad,
        header,
        right_x,
        headings: [first_heading, card_heading, memory_heading],
        numbers,
        graph,
        card,
        memory,
    }
}

/// The detailed layout's size.
pub(crate) fn detailed_size(t: &Type) -> (u32, u32) {
    detailed_parts(t).size
}

/// Where the detailed layout's graph is, for [`detailed_graph`].
pub(crate) fn detailed_graph_rect(t: &Type) -> Rect {
    detailed_parts(t).graph
}

/// A `w`x`h` size as the picture's lines are written.
fn size_text((w, h): (u32, u32)) -> String {
    format!("{w}\u{d7}{h}")
}

/// The texts of the detailed layout's columns (label, value) by section: the card, the picture,
/// memory (after its bar) and the build. Pure, for the tests.
pub(crate) fn detailed_texts(d: &Detailed) -> [Vec<(String, String)>; 4] {
    let card = vec![
        ("GPU queued".to_owned(), format!("{:.1} ms", d.queued_ms)),
        ("waits for GPU".to_owned(), format!("{:.1} ms", d.waits_ms)),
        ("draws".to_owned(), format!("{:.0}", d.draws)),
        ("dropped".to_owned(), format!("{:.0}", d.dropped)),
    ];
    let (upscaler, preset) = match &d.dlss {
        Some((mode, Some(preset))) => (mode.clone(), preset.to_string()),
        Some((mode, None)) => (mode.clone(), "default".to_owned()),
        None => ("off, title upscales".to_owned(), "\u{2014}".to_owned()),
    };
    let framegen = match d.shown_per_frame {
        0 | 1 => "off".to_owned(),
        per => format!("{per}\u{d7}, {:.1} fps shown", d.fps * f64::from(per)),
    };
    let picture = vec![
        ("output".to_owned(), size_text(d.output)),
        ("scene".to_owned(), d.scene.map_or_else(|| "not known".to_owned(), size_text)),
        ("DLSS".to_owned(), upscaler),
        ("preset".to_owned(), preset),
        ("frame gen".to_owned(), framegen),
        ("ray tracing".to_owned(), if d.rays { "on" } else { "off" }.to_owned()),
    ];
    let memory = vec![
        ("RAM".to_owned(), format!("{:.1} GB", d.ram)),
        ("shared".to_owned(), format!("{:.1} GB", d.shared)),
    ];
    let build = vec![
        (d.console.clone(), String::new()),
        ("build".to_owned(), d.build.clone()),
        ("overlay".to_owned(), format!("{:.0} \u{b5}s a frame", d.cost_us)),
    ];
    [card, picture, memory, build]
}

/// The detailed layout: performance (the frame rate, frame time, 1 % low and longest frame,
/// and the last [`history::SECONDS`] of frame times with guides at 16.7 and 33.3 ms), the card,
/// the picture, memory (a bar of video memory against the budget, coloured as it fills) and
/// the build.
pub(crate) fn detailed(t: &Type, d: &Detailed, history: &History, now: f64) -> Canvas {
    let p = detailed_parts(t);
    let mut canvas = Canvas::new(p.size.0, p.size.1, palette::BOX);
    frame(&mut canvas, t, None);
    let left = Rect::new(p.pad, 0, LEFT_COLUMNS as u32 * t.body.advance, p.size.1);
    let right = Rect::new(p.right_x, 0, RIGHT_COLUMNS as u32 * t.body.advance, p.size.1);
    let whole = Rect::new(p.pad, 0, p.size.0 - 2 * p.pad as u32, p.size.1);
    // The header: this project's name, and what this is.
    let one = t.px(1.0);
    canvas.fill(Rect::new(one as i32, stripe(t) as i32, p.size.0 - 2 * one, p.header as u32 - stripe(t)), palette::RAISED);
    let baseline = (p.header + stripe(t) as i32 + t.body.capitals() as i32) / 2;
    canvas.text(&t.body_bold, p.pad, baseline, menu_look::NAME, palette::ACCENT, Some(whole));
    let what = "detailed stats \u{b7} F3";
    canvas.text(&t.small, whole.right() - t.small.width(what) as i32, baseline, what, palette::LABEL, Some(whole));
    heading(&mut canvas, t, p.pad, p.headings[0], "Performance", whole);
    // The frame rate and the frame time, then the 1 % low and the longest frame.
    let fares = frame_rate_fares(d.fps);
    let fps = format!("{:.1}", d.fps.min(9999.9));
    let mid_right = p.pad + 6 * t.mid.advance as i32;
    canvas.text(&t.mid, mid_right - t.mid.width(&fps) as i32, p.numbers[0], &fps, fares.colour(), Some(left));
    let x = mid_right + t.body.advance as i32;
    canvas.text(&t.body, x, p.numbers[0], "fps", palette::LABEL, Some(left));
    let ms = format!("{:.1}", d.ms.min(9999.9));
    canvas.text(&t.mid, mid_right - t.mid.width(&ms) as i32, p.numbers[1] + t.px(2.0) as i32, &ms, palette::TEXT, Some(left));
    canvas.text(&t.body, x, p.numbers[1] + t.px(2.0) as i32, "ms a frame", palette::LABEL, Some(left));
    let low = d.one_percent_low.map_or_else(|| "\u{2014}".to_owned(), |v| format!("{:.1} fps", v.min(9999.9)));
    let low_colour = d.one_percent_low.map_or(palette::TEXT, |v| frame_rate_fares(v).colour());
    pair(&mut canvas, t, p.right_x, p.numbers[0], ("1 % low", &low), RIGHT_COLUMNS, low_colour, right);
    let longest = format!("{:.0} ms", d.longest.min(99999.0));
    let longest_colour = frame_time_fares(d.longest).colour();
    pair(&mut canvas, t, p.right_x, p.numbers[1] + t.px(2.0) as i32, ("longest", &longest), RIGHT_COLUMNS, longest_colour, right);
    graph(&mut canvas, p.graph, history, now, history::SECONDS, Some(&t.small));
    let [card, picture, memory, build] = detailed_texts(d);
    heading(&mut canvas, t, p.pad, p.headings[1], "The card", left);
    heading(&mut canvas, t, p.right_x, p.headings[1], "Picture", right);
    let line = t.body.line as i32;
    for (i, (label, value)) in card.iter().enumerate() {
        pair(&mut canvas, t, p.pad, p.card + i as i32 * line, (label, value), LEFT_COLUMNS, palette::TEXT, left);
    }
    for (i, (label, value)) in picture.iter().enumerate() {
        let (label, value) = (fit(label, RIGHT_LABELS - 1), fit(value, RIGHT_COLUMNS - RIGHT_LABELS));
        canvas.text(&t.body, p.right_x, p.card + i as i32 * line, &label, palette::LABEL, Some(right));
        let x = p.right_x + RIGHT_LABELS as i32 * t.body.advance as i32;
        canvas.text(&t.body, x, p.card + i as i32 * line, &value, palette::TEXT, Some(right));
    }
    heading(&mut canvas, t, p.pad, p.headings[2], "Memory", left);
    heading(&mut canvas, t, p.right_x, p.headings[2], "Build", right);
    // Video memory: its numbers, then a bar of them.
    let vram = format!("{:.1} / {:.1} GB", d.vram, d.budget);
    let vram_fares = memory_fares(d.vram, d.budget);
    pair(&mut canvas, t, p.pad, p.memory, ("VRAM", &vram), LEFT_COLUMNS, palette::TEXT, left);
    let bar_top = p.memory + below(&t.body) as i32 + t.px(1.0) as i32;
    let bar = Rect::new(p.pad, bar_top, left.width, t.px(6.0));
    canvas.fill(bar, palette::RAISED);
    let share = if d.budget > 0.0 { (d.vram / d.budget).clamp(0.0, 1.0) } else { 0.0 };
    canvas.fill(Rect::new(bar.x, bar.y, (f64::from(bar.width) * share).round() as u32, bar.height), vram_fares.colour());
    for (i, (label, value)) in memory.iter().enumerate() {
        pair(&mut canvas, t, p.pad, p.memory + (i as i32 + 2) * line, (label, value), LEFT_COLUMNS, palette::TEXT, left);
    }
    for (i, (label, value)) in build.iter().enumerate() {
        let y = p.memory + i as i32 * line;
        if value.is_empty() {
            canvas.text(&t.body, p.right_x, y, &fit(label, RIGHT_COLUMNS), palette::TEXT, Some(right));
            continue;
        }
        let (label, value) = (fit(label, RIGHT_LABELS - 1), fit(value, RIGHT_COLUMNS - RIGHT_LABELS));
        canvas.text(&t.body, p.right_x, y, &label, palette::LABEL, Some(right));
        let x = p.right_x + RIGHT_LABELS as i32 * t.body.advance as i32;
        canvas.text(&t.body, x, y, &value, palette::LABEL, Some(right));
    }
    canvas
}

/// Paints the detailed layout's graph again, in `canvas` (the layout painted before): the
/// graph changes five times a second (`panel.rs`), its numbers twice.
pub(crate) fn detailed_graph(canvas: &mut Canvas, t: &Type, history: &History, now: f64) {
    graph(canvas, detailed_parts(t).graph, history, now, history::SECONDS, Some(&t.small));
}

/// A section's heading at `x`, `baseline`, with a hairline after it to the end of `within`.
fn heading(canvas: &mut Canvas, t: &Type, x: i32, baseline: i32, text: &str, within: Rect) {
    let end = canvas.text(&t.heading, x, baseline, text, palette::ACCENT, Some(within));
    let gap = t.heading.advance as i32;
    let y = baseline - t.heading.capitals() as i32 / 2;
    let rule = Rect::new(end + gap, y, (within.right() - end - gap).max(0) as u32, t.px(1.0));
    canvas.fill(rule, palette::EDGE);
}

/// A label and its value in a column of `columns` characters at `x`: the label on the left,
/// the value right-aligned in `colour`.
#[allow(clippy::too_many_arguments)]
fn pair(canvas: &mut Canvas, t: &Type, x: i32, baseline: i32, (label, value): (&str, &str), columns: usize, colour: Colour, clip: Rect) {
    let value = fit(value, columns.saturating_sub(2));
    let label = fit(label, columns - value.chars().count() - 1);
    canvas.text(&t.body, x, baseline, &label, palette::LABEL, Some(clip));
    let value = right(&value, columns - label.chars().count());
    let x = x + label.chars().count() as i32 * t.body.advance as i32;
    canvas.text(&t.body, x, baseline, &value, colour, Some(clip));
}

/// How a line of the menu, the advisor or the notice is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tone {
    /// The menu's first line: this project's name in violet on a band, the rest after it.
    Header,
    /// The box's title, in bold on a band.
    Title,
    /// A section's heading, in violet, with a hairline after it.
    Section,
    /// The author's line, small and faint.
    Credit,
    /// Plain text.
    Plain,
    /// How to use the box, and what is there for reference: dimmer.
    Quiet,
    /// The line picked, on a band with a bar of the accent colour.
    Picked,
    /// What the line picked does.
    About,
    /// What just happened (a save, a failure): amber.
    Note,
}

/// A box of `columns` x `rows` lines of text, each drawn in its tone: the settings menu, the
/// advisor and the start's notice in the new look. Words that lead a line (Limit:, Also:, Note:,
/// Try:) take the colour of what they say; a setting's "‹ value ›" the accent colour, a change's
/// mark (•) amber and "live" green.
pub(crate) fn lines_box(t: &Type, lines: &[(String, Tone)], columns: u32, rows: u32) -> Canvas {
    let (width, height) = lines_box_size(t, columns, rows);
    let mut canvas = Canvas::new(width, height, palette::BOX);
    let pad = lines_pad(t);
    let body = &t.body;
    let line = lines_line(t);
    let inner = Rect::new(pad, 0, columns * body.advance, height);
    for (i, (text, tone)) in lines.iter().take(rows as usize).enumerate() {
        let top = pad + i as i32 * line as i32;
        let band = Rect::new(t.px(1.0) as i32, top - t.px(1.0) as i32, width - 2 * t.px(1.0), line);
        let baseline = top + (line as i32 + body.capitals() as i32) / 2;
        let text = fit(text, columns as usize);
        // The first line's band reaches the box's top.
        let top_band = if i == 0 { Rect::new(band.x, 0, band.width, band.bottom() as u32) } else { band };
        match tone {
            Tone::Header => {
                canvas.fill(top_band, palette::RAISED);
                let name = text.strip_prefix(menu_look::NAME).map(|rest| (menu_look::NAME, rest));
                let (name, rest) = name.unwrap_or(("", &text));
                let end = canvas.text(&t.body_bold, pad, baseline, name, palette::ACCENT, Some(inner));
                canvas.text(body, end, baseline, rest, palette::LABEL, Some(inner));
            }
            Tone::Title => {
                canvas.fill(top_band, palette::RAISED);
                canvas.text(&t.body_bold, pad, baseline, &text, palette::TEXT, Some(inner));
            }
            Tone::Section => {
                let end = canvas.text(&t.body_bold, pad, baseline, &text, palette::ACCENT, Some(inner));
                let y = baseline - body.capitals() as i32 / 2;
                let gap = body.advance as i32;
                canvas.fill(Rect::new(end + gap, y, (inner.right() - end - gap).max(0) as u32, t.px(1.0)), palette::EDGE);
            }
            Tone::Credit => {
                canvas.text(&t.small, pad, baseline, &text, palette::FAINT, Some(inner));
            }
            Tone::Picked => {
                canvas.fill(band, palette::PICKED);
                canvas.fill(Rect::new(band.x, band.y, t.px(3.0), band.height), palette::ACCENT);
                setting(&mut canvas, t, pad, baseline, &text, palette::TEXT, inner);
            }
            Tone::Plain => {
                if !led(&mut canvas, t, pad, baseline, &text, inner) {
                    setting(&mut canvas, t, pad, baseline, &text, palette::TEXT, inner);
                }
            }
            Tone::Quiet => {
                canvas.text(body, pad, baseline, &text, palette::LABEL, Some(inner));
            }
            Tone::About => {
                canvas.text(body, pad, baseline, &text, palette::ACCENT.over(palette::TEXT, 150), Some(inner));
            }
            Tone::Note => {
                canvas.text(body, pad, baseline, &text, palette::FAIR, Some(inner));
            }
        }
    }
    frame(&mut canvas, t, None);
    canvas
}

/// The size of a [`lines_box`] of `columns` x `rows`.
pub(crate) fn lines_box_size(t: &Type, columns: u32, rows: u32) -> (u32, u32) {
    let pad = lines_pad(t) as u32;
    (columns * t.body.advance + 2 * pad, rows * lines_line(t) + 2 * pad)
}

fn lines_pad(t: &Type) -> i32 {
    t.px(12.0) as i32
}

/// A line's height in a [`lines_box`]: the body's, a little tighter (the menu has 29 lines).
fn lines_line(t: &Type) -> u32 {
    (t.body.line as f32 * 0.92).round() as u32
}

/// The tones of the advisor's lines (`panel.rs`, `advice`, `advice` lines of it and then the
/// first start's two): the headline, the causes and what helps, and the first start's word.
pub(crate) fn advisor_tones(lines: &[String], advice: usize) -> Vec<Tone> {
    (0..lines.len()).map(|i| if i == 0 { Tone::Title } else if i < advice { Tone::Plain } else { Tone::Quiet }).collect()
}

/// The tones of the start's notice: its first line as a title, then plain.
pub(crate) fn notice_tones(lines: &[String]) -> Vec<Tone> {
    (0..lines.len()).map(|i| if i == 0 { Tone::Title } else { Tone::Plain }).collect()
}

/// A line that leads with LIMIT:, ALSO:, NOTE: or TRY: (the advisor's), its lead coloured by
/// what it says; whether it was one.
fn led(canvas: &mut Canvas, t: &Type, x: i32, baseline: i32, text: &str, clip: Rect) -> bool {
    let trimmed = text.trim_start();
    let indent = text.len() - trimmed.len();
    let leads = [("LIMIT:", palette::POOR, palette::TEXT), ("ALSO:", palette::FAIR, palette::TEXT), ("NOTE:", palette::ACCENT, palette::TEXT), ("TRY:", palette::GOOD, palette::LABEL)];
    let Some((lead, colour, rest)) = leads.iter().find(|(lead, ..)| trimmed.get(..lead.len()).is_some_and(|l| l.eq_ignore_ascii_case(lead))) else { return false };
    let x = x + indent as i32 * t.body.advance as i32;
    let end = canvas.text(&t.body_bold, x, baseline, &trimmed[..lead.len()], *colour, Some(clip));
    canvas.text(&t.body, end, baseline, &trimmed[lead.len()..], *rest, Some(clip));
    true
}

/// A menu line: a change's mark (•) leading it in amber, a setting's "‹ value ›" in the accent
/// colour, and after it "live" in green.
fn setting(canvas: &mut Canvas, t: &Type, x: i32, baseline: i32, text: &str, colour: Colour, clip: Rect) {
    let (x, text) = match text.strip_prefix('\u{2022}') {
        Some(rest) => (canvas.text(&t.body, x, baseline, "\u{2022}", palette::FAIR, Some(clip)), rest),
        None => (x, text),
    };
    let value = text.find('\u{2039}').and_then(|open| text.rfind('\u{203a}').filter(|&close| close > open).map(|close| (open, close + '\u{203a}'.len_utf8())));
    let Some((open, close)) = value else {
        canvas.text(&t.body, x, baseline, text, colour, Some(clip));
        return;
    };
    let end = canvas.text(&t.body, x, baseline, &text[..open], colour, Some(clip));
    let end = canvas.text(&t.body, end, baseline, &text[open..close], palette::ACCENT, Some(clip));
    canvas.text(&t.body, end, baseline, &text[close..], palette::GOOD, Some(clip));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_rate_is_coloured_by_how_it_fares() {
        assert_eq!(frame_rate_fares(144.0), Fares::Well);
        assert_eq!(frame_rate_fares(60.0), Fares::Well);
        assert_eq!(frame_rate_fares(59.6), Fares::Well);
        assert_eq!(frame_rate_fares(56.9), Fares::SoSo);
        assert_eq!(frame_rate_fares(45.0), Fares::SoSo);
        assert_eq!(frame_rate_fares(30.0), Fares::SoSo);
        assert_eq!(frame_rate_fares(29.8), Fares::SoSo);
        assert_eq!(frame_rate_fares(28.4), Fares::Badly);
        assert_eq!(frame_rate_fares(24.0), Fares::Badly);
        assert_eq!(frame_rate_fares(0.0), Fares::Badly);
        assert_eq!(frame_time_fares(16.7), Fares::Well);
        assert_eq!(frame_time_fares(33.4), Fares::SoSo);
        assert_eq!(frame_time_fares(41.7), Fares::Badly);
        assert_eq!(Fares::Well.colour(), palette::GOOD);
        assert_eq!(Fares::SoSo.colour(), palette::FAIR);
        assert_eq!(Fares::Badly.colour(), palette::POOR);
        // Video memory: green, amber from 80 %, red from 95 %; no budget known is not full.
        assert_eq!(memory_fares(6.0, 12.0), Fares::Well);
        assert_eq!(memory_fares(9.7, 12.0), Fares::SoSo);
        assert_eq!(memory_fares(11.5, 12.0), Fares::Badly);
        assert_eq!(memory_fares(13.0, 12.0), Fares::Badly);
        assert_eq!(memory_fares(1.0, 0.0), Fares::Well);
    }

    #[test]
    fn the_graph_scales_to_its_frames_and_cuts_spikes() {
        assert_eq!(graph_top(0.0), (40.0, false));
        assert_eq!(graph_top(16.7), (40.0, false));
        assert_eq!(graph_top(41.7), (50.0, false));
        assert_eq!(graph_top(90.0), (100.0, false));
        assert_eq!(graph_top(200.0), (200.0, false));
        assert_eq!(graph_top(1500.0), (200.0, true));
        // Ten seconds over 100 columns, a frame of 25 ms every 25 ms and one spike of 300 ms.
        let mut h = History::default();
        let mut at = 0.0;
        while at < 10.0 {
            let ms = if (5.0..5.025).contains(&at) { 300.0 } else { 25.0 };
            at += f64::from(ms) / 1e3;
            h.push(at, ms);
        }
        let c = columns(h.since(at, 10.0), at, 10.0, 100);
        assert_eq!(c.len(), 100);
        // The spike lasted 0.3 s: three columns at least show it, and every column has a frame.
        let spiked = c.iter().filter(|v| **v == Some(300.0)).count();
        assert!((3..=4).contains(&spiked), "{c:?}");
        assert!(c.iter().all(Option::is_some), "{c:?}");
        assert!(c.iter().flatten().all(|&v| v == 25.0 || v == 300.0));
        // Frames before the window, or none: empty columns.
        let empty = columns(h.since(at, 10.0), at + 60.0, 10.0, 50);
        assert!(empty.iter().all(Option::is_none));
        assert!(columns(std::iter::empty(), 0.0, 10.0, 0).is_empty());
        // One long frame covers the columns it lasted, and is cut at the window's start.
        let long = columns([(10.0, 4000.0f32)].into_iter(), 10.0, 10.0, 10);
        assert_eq!(long.iter().filter(|v| v.is_some()).count(), 4, "{long:?}");
        let longer = columns([(10.0, 60_000.0f32)].into_iter(), 10.0, 10.0, 10);
        assert!(longer.iter().all(|v| *v == Some(60_000.0)));
    }

    #[test]
    fn fitted_text_never_passes_its_columns() {
        assert_eq!(fit("frame gen", 20), "frame gen");
        assert_eq!(fit("v2026.11.28.03-290-with-a-long-name", 10), "v2026.11.\u{2026}");
        assert_eq!(fit("abc", 0), "");
        assert_eq!(right("12.5 ms", 10), "   12.5 ms");
        assert_eq!(right("123456789012", 5), "1234\u{2026}");
    }

    /// A painted box's pixels outside its text are the box's own colours (text drawn past its
    /// place would show as other colours there).
    fn ink_outside(canvas: &Canvas, inside: &[Rect]) -> Option<(i32, i32)> {
        let allowed = [palette::BOX, palette::EDGE, palette::RAISED, palette::PICKED, palette::ACCENT];
        for y in 0..canvas.height as i32 {
            for x in 0..canvas.width as i32 {
                if inside.iter().any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()) {
                    continue;
                }
                let p = canvas.at(x, y).unwrap_or_default();
                if !allowed.contains(&p) {
                    return Some((x, y));
                }
            }
        }
        None
    }

    fn sample(fps: f64, per: u32) -> Detailed {
        Detailed {
            fps,
            ms: 1000.0 / fps,
            longest: 3000.0 / fps,
            one_percent_low: Some(fps * 0.7),
            queued_ms: 900.0 / fps,
            waits_ms: 0.4,
            draws: 4213.0,
            dropped: 0.0,
            output: (3840, 2160),
            scene: Some((2560, 1440)),
            dlss: Some(("ultra performance".to_owned(), Some('K'))),
            shown_per_frame: per,
            rays: true,
            ram: 9.44,
            vram: 7.9,
            budget: 11.2,
            shared: 0.4,
            console: "Series X".to_owned(),
            build: "v2026.11.28.03-290".to_owned(),
            cost_us: 14.0,
        }
    }

    fn spiky(fps: f64) -> History {
        let mut h = History::default();
        let mut at = 0.0;
        let mut i = 0;
        while at < 10.0 {
            let ms = if i % 37 == 0 { 3.5 * 1000.0 / fps } else { 1000.0 / fps } as f32;
            at += f64::from(ms) / 1e3;
            h.push(at, ms);
            i += 1;
        }
        h
    }

    /// The layouts' sizes at 1080, 1440 and 2160 lines: they grow with the picture, stay a
    /// modest share of it, and every text keeps to its place.
    #[test]
    fn layouts_fit_their_boxes_at_every_size() {
        let mut sizes = Vec::new();
        for height in [720, 1080, 1440, 2160] {
            let t = Type::new(height);
            let width = height * 16 / 9;
            let compact_box = compact_size(&t, false);
            let compact_fg = compact_size(&t, true);
            let detailed_box = detailed_size(&t);
            let menu = lines_box_size(&t, menu_look::COLUMNS, menu_look::LINES);
            let advisor = lines_box_size(&t, 68, 9);
            assert!(compact_fg.1 > compact_box.1);
            assert!(compact_fg.0 <= width / 4 && compact_fg.1 <= height / 10, "{height}: {compact_fg:?}");
            // (At 720 lines and under the letters stop shrinking, to stay readable: a larger share.)
            let share = if height < 1080 { 5 } else { 4 };
            let tall = if height < 1080 { 10 } else { 9 };
            assert!(detailed_box.0 <= width * share / 12 && detailed_box.1 <= height * tall / 20, "{height}: {detailed_box:?}");
            assert!(menu.0 <= width / 2 && menu.1 <= height * 13 / 20, "{height}: {menu:?}");
            assert!(advisor.0 <= width / 2 && advisor.1 <= height / 4, "{height}: {advisor:?}");
            sizes.push((height, compact_box, compact_fg, detailed_box, menu, advisor));
            for (fps, per) in [(65.3f64, 1), (24.2, 1), (27.4, 4), (999.0, 6), (0.4, 1), (12345.0, 6)] {
                let history = spiky(fps.clamp(1.0, 500.0));
                let c = compact(&t, &Compact { fps, shown_per_frame: per }, &history, 10.0);
                let most = compact_size(&t, per > 1);
                assert!(c.width <= most.0 && c.height == most.1, "{height} {fps}: {:?} {most:?}", (c.width, c.height));
                let d = detailed(&t, &sample(fps, per), &history, 10.0);
                assert_eq!((d.width, d.height), detailed_box);
            }
        }
        // Proportional to the picture's height, within the rounding of whole pixels.
        let (_, c1080, _, d1080, m1080, _) = sizes[1];
        let (_, c2160, _, d2160, m2160, _) = sizes[3];
        for (small, big) in [(c1080, c2160), (d1080, d2160), (m1080, m2160)] {
            let ratio = big.0 as f32 / small.0 as f32;
            assert!((1.9..=2.1).contains(&ratio), "{small:?} {big:?}");
        }
        let (_, c1440, _, _, _, _) = sizes[2];
        assert!(c1440.0 > c1080.0 && c1440.0 < c2160.0);
    }

    /// The big number takes two places from 0 to 99 frames a second and three above, the box
    /// growing by one place; the frame rate shown with frame generation fits under it.
    #[test]
    fn the_compact_box_is_as_wide_as_its_number() {
        let t = Type::new(1080);
        let width = |fps: f64, per: u32| compact(&t, &Compact { fps, shown_per_frame: per }, &History::default(), 0.0).width;
        assert_eq!(width(0.0, 1), width(65.3, 1));
        assert_eq!(width(9.6, 1), width(99.4, 1));
        assert_eq!(width(144.0, 1), width(65.3, 1) + t.big.advance);
        assert_eq!(width(2000.0, 1), width(144.0, 1));
        assert_eq!(compact_size(&t, false).0, width(144.0, 1));
        // 27 rendered and 110 shown: the shown number fits in two big places.
        assert_eq!(width(27.4, 4), width(27.4, 4));
        assert!(width(27.4, 4) < compact_size(&t, true).0);
        let (fps, ms, shown, places) = compact_texts(&t, &Compact { fps: 27.4, shown_per_frame: 4 });
        assert_eq!((fps.as_str(), ms.as_str(), shown.as_deref(), places), ("27", "36.5 ms", Some("110"), 2));
        let (_, _, shown, places) = compact_texts(&t, &Compact { fps: 250.0, shown_per_frame: 6 });
        assert_eq!((shown.as_deref(), places), (Some("1500"), 3));
    }

    /// Text drawn in the compact box stays within its parts: nothing is painted on the rim,
    /// whatever the numbers.
    #[test]
    fn no_text_leaves_its_place() {
        for height in [1080, 1440, 2160] {
            let t = Type::new(height);
            for (fps, per) in [(65.3f64, 1), (24.2, 1), (27.4, 4), (999.9, 6), (12345.0, 6), (0.01, 1)] {
                let history = spiky(fps.clamp(1.0, 500.0));
                let c = compact(&t, &Compact { fps, shown_per_frame: per }, &history, 10.0);
                let pad = t.px(10.0) as i32 - t.px(2.0) as i32;
                let inside = Rect::new(pad, pad, c.width - 2 * pad as u32, c.height - 2 * pad as u32);
                let bar = Rect::new(0, 0, t.px(3.0), c.height);
                assert_eq!(ink_outside(&c, &[inside, bar]), None, "{height} {fps} {per}");
                let d = detailed(&t, &sample(fps, per), &history, 10.0);
                // (The header's text sits under the stripe, above the padding.)
                let pad = t.px(12.0) as i32 - 1;
                let top = stripe(&t) as i32;
                let inside = Rect::new(pad, top, d.width - 2 * pad as u32, d.height - pad as u32 - top as u32 + 2);
                assert_eq!(ink_outside(&d, &[inside]), None, "{height} {fps} {per}");
            }
            // The menu's longest lines, the advisor's.
            let long = "X".repeat(200);
            let lines: Vec<(String, Tone)> = [Tone::Header, Tone::Title, Tone::Section, Tone::Credit, Tone::Plain, Tone::Quiet, Tone::Picked, Tone::About, Tone::Note]
                .into_iter()
                .map(|tone| (format!("\u{2022} {long} \u{2039} {long} \u{203a} live"), tone))
                .chain([("  TRY: ".to_owned() + &long, Tone::Plain), ("LIMIT: ".to_owned() + &long, Tone::Plain)])
                .collect();
            let b = lines_box(&t, &lines, menu_look::COLUMNS, menu_look::LINES);
            let pad = lines_pad(&t);
            let inside = Rect::new(pad, 0, menu_look::COLUMNS * t.body.advance, b.height);
            let bars = Rect::new(0, 0, t.px(4.0), b.height);
            // Bands are the box's raised colour; text must end where the columns do.
            assert_eq!(ink_outside(&b, &[inside, bars]), None, "{height}");
        }
    }

    /// The detailed layout takes the panel's reading as it is: the same numbers, DLSS's output
    /// as the picture's size when it upscales.
    #[test]
    fn the_detailed_layout_reads_what_the_panel_reads() {
        let r = Reading {
            fps: 27.5,
            ms: 36.4,
            worst: 81.6,
            console: "SERIES S",
            build: "v1",
            dlss: Some(("ultra performance", [1280, 720], [3840, 2160], Some('K'))),
            output: (2560, 1440),
            shown_per_frame: 4,
            rays: true,
            queued_ms: 36.1,
            waits_ms: 12.0,
            draws: 4213.0,
            dropped: 2.0,
            ram: 9.4,
            budget: 11.2,
            vram: 7.9,
            shared: 0.4,
        };
        let d = Detailed::of(&r, Some(20.0), 14.0);
        assert_eq!((d.fps, d.ms, d.longest, d.one_percent_low), (27.5, 36.4, 81.6, Some(20.0)));
        assert_eq!((d.queued_ms, d.waits_ms, d.draws, d.dropped), (36.1, 12.0, 4213.0, 2.0));
        assert_eq!((d.output, d.scene), ((3840, 2160), Some((1280, 720))));
        assert_eq!(d.dlss, Some(("ultra performance".to_owned(), Some('K'))));
        assert_eq!((d.shown_per_frame, d.rays, d.ram, d.vram, d.budget, d.shared), (4, true, 9.4, 7.9, 11.2, 0.4));
        assert_eq!((d.console.as_str(), d.build.as_str(), d.cost_us), ("Series S", "v1", 14.0));
        let plain = Detailed::of(&Reading { dlss: None, console: "SERIES X", ..r }, None, 0.0);
        assert_eq!((plain.output, plain.scene, plain.dlss, plain.console.as_str()), ((2560, 1440), None, None, "Series X"));
    }

    /// Every number the detailed layout writes is the panel's, with the same precision; what it
    /// says of the card keeps the panel's words for it.
    #[test]
    fn the_detailed_texts_keep_the_panels_numbers() {
        let d = sample(65.3, 4);
        let [card, picture, memory, build] = detailed_texts(&d);
        let all: Vec<String> = card.iter().chain(&picture).chain(&memory).chain(&build).map(|(l, v)| format!("{l} {v}")).collect();
        assert_eq!(card[0], ("GPU queued".to_owned(), format!("{:.1} ms", 900.0 / 65.3)));
        assert_eq!(card[1], ("waits for GPU".to_owned(), "0.4 ms".to_owned()));
        assert!(!all.iter().any(|l| l.to_ascii_lowercase().contains("busy")), "{all:?}");
        assert_eq!(picture[0].1, "3840\u{d7}2160");
        assert_eq!(picture[1].1, "2560\u{d7}1440");
        assert_eq!(picture[2].1, "ultra performance");
        assert_eq!(picture[3].1, "K");
        assert_eq!(picture[4].1, "4\u{d7}, 261.2 fps shown");
        assert_eq!(memory[0].1, "9.4 GB");
        for (label, value) in card.iter() {
            assert!(label.len() + value.chars().count() < LEFT_COLUMNS, "{label} {value}");
        }
        for (label, value) in picture.iter().chain(&build) {
            assert!(label.len() < RIGHT_LABELS && value.chars().count() <= RIGHT_COLUMNS - RIGHT_LABELS, "{label} {value}");
        }
        let off = Detailed { dlss: None, scene: None, shown_per_frame: 1, rays: false, ..d };
        let [_, picture, _, _] = detailed_texts(&off);
        assert_eq!(picture[1].1, "not known");
        assert_eq!(picture[2].1, "off, title upscales");
        assert_eq!(picture[3].1, "\u{2014}");
        assert_eq!(picture[4].1, "off");
        assert_eq!(picture[5].1, "off");
        let default = Detailed { dlss: Some(("quality".to_owned(), None)), ..sample(30.0, 1) };
        assert_eq!(detailed_texts(&default)[1][3].1, "default");
    }
}
