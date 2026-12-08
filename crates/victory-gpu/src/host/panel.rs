//! The run's numbers on the picture, in every build (`VICTORY_PANEL=1`; off
//! by default; F3 or the settings menu shows and hides it while our window
//! has the focus; the time spent recording is counted in diagnostics builds
//! only), in the upper left corner of what is shown, so that a
//! screenshot carries them, with what it costs itself on the submitting
//! thread. Made again twice a second from the counters of
//! the frame-rate line, memory and textures; a frame itself only copies the
//! box out of a buffer in the card's memory. Copied onto the swap chain's
//! buffer, behind the title's picture: saved frames and the frame recorder
//! see the title's own.
//!
//! In the new look (`overlay`, the default) F3 goes round three layouts: the compact box (the
//! frame-rate line's place, `VICTORY_FPS_LINE`), the detailed layout (this panel's numbers in
//! sections, with a frame-time graph), and nothing. Its numbers are made twice a second as the
//! panel's always were, its graphs ten (the compact box's) and five (the detailed layout's)
//! times a second. `VICTORY_OVERLAY_STYLE=classic`: the old look, white dots on a black box,
//! and F3 shows and hides this panel alone, exactly as before.

use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F3, VK_F7, VK_F8};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::font::{colours, glyph};
use super::overlay::canvas::{Canvas, PixelFormat};
use super::overlay::history::{self, History};
use super::overlay::look::{self, Tone};
use super::overlay::words::sentence_case;
use super::overlay::{self, Layout, classic};
use super::{Host, HostList, transition};

/// How often the numbers change.
const EVERY: Duration = Duration::from_millis(500);

/// A character's dots, and with the space beside and below it.
const GLYPH: (u32, u32) = (5, 7);
const CELL: (u32, u32) = (6, 9);
/// Characters in a line, lines, and the box's rim in dots.
const COLUMNS: u32 = 40;
const LINES: u32 = 10;
const RIM: u32 = 3;

/// The texts are put into one of these in turn: the card reads the others,
/// at most half a second old.
const UPLOADS: usize = 4;

fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_PANEL"))
}

/// Whether it is shown now.
pub(super) fn shown() -> &'static AtomicBool {
    static SHOWN: OnceLock<AtomicBool> = OnceLock::new();
    SHOWN.get_or_init(|| AtomicBool::new(asked()))
}

/// F3 was pressed since the last call, with one of our windows in front.
fn pressed() -> bool {
    static DOWN: AtomicBool = AtomicBool::new(false);
    // SAFETY: a plain query.
    let down = unsafe { GetAsyncKeyState(i32::from(VK_F3)) } < 0;
    if DOWN.swap(down, Ordering::Relaxed) || !down {
        return false;
    }
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

/// F8 or F7 was pressed since the last call, with one of our windows in
/// front: the flush it asks for (`crate::resource::ask_flush`).
fn flush_pressed() -> Option<u8> {
    static DOWN: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
    let mut asked = None;
    let keys = [
        (VK_F8, crate::resource::FLUSH_SOFT),
        (VK_F7, crate::resource::FLUSH_HARD),
    ];
    for (was, (key, kind)) in DOWN.iter().zip(keys) {
        // SAFETY: a plain query.
        let down = unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
        if !was.swap(down, Ordering::Relaxed) && down {
            asked = Some(kind);
        }
    }
    let kind = asked?;
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    (process == std::process::id()).then_some(kind)
}

/// A box's characters in a line, and lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Shape {
    columns: u32,
    lines: u32,
}

/// The numbers panel's box.
const PANEL: Shape = Shape { columns: COLUMNS, lines: LINES };

/// The box's size in pixels, a dot being `scale` of them each way.
const fn size(shape: Shape, scale: u32) -> (u32, u32) {
    ((shape.columns * CELL.0 + 2 * RIM) * scale, (shape.lines * CELL.1 + 2 * RIM) * scale)
}

/// Pixels to a dot for a picture that high: a 720-line screenshot of it
/// shows one and a third.
fn scale(height: u32) -> u32 {
    (height / 540).max(1)
}

/// Whether a dot of the picture of `lines` is white.
fn lit(lines: &[String], shape: Shape, x: u32, y: u32) -> bool {
    let (Some(x), Some(y)) = (x.checked_sub(RIM), y.checked_sub(RIM)) else {
        return false;
    };
    if x % CELL.0 >= GLYPH.0 || y % CELL.1 >= GLYPH.1 || x / CELL.0 >= shape.columns {
        return false;
    }
    let Some(&c) = lines.get((y / CELL.1) as usize).and_then(|l| l.as_bytes().get((x / CELL.0) as usize)) else {
        return false;
    };
    (glyph(c.to_ascii_uppercase())[(y % CELL.1) as usize] >> (GLYPH.0 - 1 - x % CELL.0)) & 1 != 0
}

/// The box as rows of `pitch` bytes.
fn painted(lines: &[String], shape: Shape, scale: u32, colours: [&[u8]; 2], pitch: usize) -> Vec<u8> {
    let (width, height) = size(shape, scale);
    let bytes = colours[0].len();
    let mut out = vec![0; pitch * height as usize];
    for y in 0..height / scale {
        let top = pitch * (y * scale) as usize;
        for x in 0..width / scale {
            let colour = colours[usize::from(lit(lines, shape, x, y))];
            for i in 0..scale {
                let at = top + (x * scale + i) as usize * bytes;
                out[at..at + bytes].copy_from_slice(colour);
            }
        }
        for i in 1..scale as usize {
            out.copy_within(top..top + pitch, top + i * pitch);
        }
    }
    out
}

/// The counters read for it. They grow, and go back to 0 with the frame-rate
/// line (right behind a look of ours).
#[derive(Clone, Copy, Default)]
struct Counters([u64; COUNTERS]);

const COUNTERS: usize = 11;

impl Counters {
    fn now() -> Counters {
        use super::{CARD_CLOCK_US, COPY_BACK, PREPARING};
        #[cfg(feature = "diagnostics")]
        let recording = crate::copystat::peek(crate::copystat::C::RecordNs);
        #[cfg(not(feature = "diagnostics"))]
        let recording = 0;
        let get = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Relaxed);
        Counters([
            super::worked(),
            get(&CARD_CLOCK_US[0]),
            get(&CARD_CLOCK_US[1]),
            get(&CARD_CLOCK_US[2]),
            get(&PREPARING[3]),
            get(&COPY_BACK[0]),
            get(&COPY_BACK[1]),
            get(&crate::shadow::CARD_STATS[0]),
            crate::draw::dropped_now(),
            recording,
            crate::draw::drawn(),
        ])
    }

    /// What came since `before`, per frame.
    fn since(self, before: Counters, frames: f64) -> [f64; COUNTERS] {
        let mut out = [0.0; COUNTERS];
        for (i, out) in out.iter_mut().enumerate() {
            let (was, is) = (before.0[i], self.0[i]);
            *out = if is >= was { is - was } else { is } as f64 / frames;
        }
        out
    }
}

/// The process's memory in bytes: in physical memory, and committed
/// (private bytes).
pub(crate) fn process_memory() -> (u64, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.WorkingSetSize as u64, c.PagefileUsage as u64)
}

/// What the panel reads. `c`: [`Counters`] per frame, `ms` a frame's time, `worst` the
/// longest frame's, `output` the picture's size. (Its ten lines, [`classic::lines`], were made
/// here as they are there.)
fn reading(c: &[f64; COUNTERS], ms: f64, worst: f64, output: (u32, u32), host: &Host) -> classic::Reading {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    let (_, private) = process_memory();
    let [budget, used, _, shared] = host.video_memory().unwrap_or_default();
    let idle = (c[1] / 1e3).min(ms);
    let fps = 1e3 / ms.max(0.001);
    let console = match crate::console::current() {
        crate::console::Console::SeriesS => "SERIES S",
        crate::console::Console::SeriesX => "SERIES X",
    };
    classic::Reading {
        fps,
        ms,
        worst,
        console,
        build: env!("VICTORY_BUILD"),
        dlss: crate::streamline::upscaled_lately(),
        output,
        shown_per_frame: crate::streamline::shown_per_frame(),
        rays: std::env::var_os("VICTORY_BVH_BUILDER").is_some_and(|v| v == "1"),
        queued_ms: ms - idle,
        waits_ms: c[3] / 1e3,
        draws: c[10],
        dropped: c[8],
        ram: gb(private),
        budget: gb(budget),
        vram: gb(used),
        shared: gb(shared),
    }
}

/// The buffers of a box that size and format.
struct Buffers {
    shape: Shape,
    format: DXGI_FORMAT,
    scale: u32,
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    /// The upload written last.
    turn: usize,
    /// It is not in the card's buffer yet.
    fresh: bool,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Buffers {}

impl Buffers {
    fn new(host: &Host, shape: Shape, format: DXGI_FORMAT, scale: u32) -> Option<Buffers> {
        let (width, height) = size(shape, scale);
        let pitch = (width * colours(format)?[0].len() as u32).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(height);
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card)
                .ok()?;
        }
        let card = card?;
        crate::hang::made(&card, "the panel's picture on the card");
        Some(Buffers { shape, format, scale, pitch, uploads, card, turn: 0, fresh: false })
    }

    fn write(&mut self, lines: &[String]) {
        let Some(colours) = colours(self.format) else { return };
        let picture = painted(lines, self.shape, self.scale, colours, self.pitch as usize);
        self.turn = (self.turn + 1) % UPLOADS;
        // SAFETY: a mapped upload buffer of the picture's size, which the card read a second or more ago.
        unsafe { std::ptr::copy_nonoverlapping(picture.as_ptr(), self.uploads[self.turn].1, picture.len()) };
        self.fresh = true;
    }

    /// Records the copy of the box onto `back` (of `width` x `height`, in the
    /// state to be copied into), its upper left corner at `at`.
    fn copy(&mut self, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, at: (u32, u32), (width, height): (u32, u32)) {
        let (w, h) = size(self.shape, self.scale);
        if at.0 >= width || at.1 >= height {
            return;
        }
        // SAFETY: an open list and live resources; the box lies within both.
        unsafe {
            if std::mem::take(&mut self.fresh) {
                list.CopyResource(&self.card, &self.uploads[self.turn].0);
                list.ResourceBarrier(&[transition(&self.card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&self.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: self.format,
                            Width: w,
                            Height: h,
                            Depth: 1,
                            RowPitch: self.pitch,
                        },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX { left: 0, top: 0, front: 0, right: w.min(width - at.0), bottom: h.min(height - at.1), back: 1 };
            list.CopyTextureRegion(&to, at.0, at.1, 0, &from, Some(&part));
        }
    }
}

/// The swap chain's format as the new look paints it (none: one it does not paint in; the old
/// look's [`colours`] has the same four).
pub(super) fn pixel_format(format: DXGI_FORMAT) -> Option<PixelFormat> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => PixelFormat::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM => PixelFormat::Bgra8,
        DXGI_FORMAT_R10G10B10A2_UNORM => PixelFormat::Rgb10a2,
        DXGI_FORMAT_R16G16B16A16_FLOAT => PixelFormat::Rgba16Float,
        _ => return None,
    })
}

/// Where a box is drawn: onto `back`, a buffer of the swap chain of `size` and `format` in the
/// state to be copied into, by `list`.
pub(super) struct Target<'a> {
    pub(super) host: &'a Host,
    pub(super) list: &'a ID3D12GraphicsCommandList,
    pub(super) back: &'a ID3D12Resource,
    pub(super) size: (u32, u32),
    pub(super) format: DXGI_FORMAT,
}

/// Upload buffers of the compact box, painted ten times a second: one is written at most once a
/// frame and a tenth of a second, so the card read it six frames or more ago. (The detailed
/// layout, written at most seven times a second and some MB at 2160 lines, takes the old boxes'
/// [`UPLOADS`], as the menu does: written at most once a frame, read four frames or more ago.)
const GRAPH_UPLOADS: usize = 6;

/// A box of the new look (`overlay`) in buffers of the card: upload buffers written in turn and
/// one in the card's memory that each frame copies the box from, as [`Buffers`] holds the old
/// look's boxes. Its rows can be written alone (the detailed layout's graph).
pub(super) struct Plate {
    format: DXGI_FORMAT,
    pixel: PixelFormat,
    /// The largest box it holds, and the box's size now (no larger).
    room: (u32, u32),
    size: (u32, u32),
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    /// The upload written last, and its rows not in the card's buffer yet.
    turn: usize,
    fresh: Option<Range<u32>>,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Plate {}

impl Plate {
    /// Buffers for boxes up to `room` in `format`, with `uploads` upload buffers.
    pub(super) fn new(host: &Host, format: DXGI_FORMAT, room: (u32, u32), uploads: usize) -> Option<Plate> {
        let pixel = pixel_format(format)?;
        let pitch = (room.0 * pixel.bytes() as u32).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(room.1);
        let uploads = (0..uploads.max(2)).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card)
                .ok()?;
        }
        let card = card?;
        crate::hang::made(&card, "a plate's picture on the card");
        Some(Plate { format, pixel, room, size: (0, 0), pitch, uploads, card, turn: 0, fresh: None })
    }

    /// Writes the rows `rows` of `canvas` into the next upload buffer, for the next copy to
    /// take to the card's buffer. A canvas larger than the room is not written.
    pub(super) fn write(&mut self, canvas: &Canvas, rows: Range<u32>) {
        if canvas.width > self.room.0 || canvas.height > self.room.1 {
            return;
        }
        self.size = (canvas.width, canvas.height);
        self.turn = (self.turn + 1) % self.uploads.len();
        let bytes = self.pitch as usize * self.room.1 as usize;
        // SAFETY: a mapped upload buffer of `bytes`, ours alone, which the card read uploads.len()
        // writes ago (a frame or more each); only written, never read (write-combined memory).
        let out = unsafe { std::slice::from_raw_parts_mut(self.uploads[self.turn].1, bytes) };
        canvas.write(self.pixel, self.pitch as usize, rows.clone(), out);
        self.fresh = Some(rows.start.min(canvas.height)..rows.end.min(canvas.height));
    }

    /// The box's size now.
    pub(super) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Records the copy of the box onto the target, its upper left corner at `at`; with the
    /// rows last written first taken to the card's buffer.
    pub(super) fn copy(&mut self, target: &Target, at: (u32, u32)) {
        let (width, height) = target.size;
        let (w, h) = self.size;
        if at.0 >= width || at.1 >= height || w == 0 || h == 0 {
            return;
        }
        let list = target.list;
        // SAFETY: an open list and live resources; the box lies within both.
        unsafe {
            if let Some(rows) = self.fresh.take().filter(|r| !r.is_empty()) {
                let (from, to) = (u64::from(rows.start) * u64::from(self.pitch), u64::from(rows.end) * u64::from(self.pitch));
                list.CopyBufferRegion(&self.card, from, &self.uploads[self.turn].0, from, to - from);
                list.ResourceBarrier(&[transition(&self.card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&self.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: self.format,
                            Width: self.room.0,
                            Height: self.room.1,
                            Depth: 1,
                            RowPitch: self.pitch,
                        },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(target.back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX { left: 0, top: 0, front: 0, right: w.min(width - at.0), bottom: h.min(height - at.1), back: 1 };
            list.CopyTextureRegion(&to, at.0, at.1, 0, &from, Some(&part));
        }
    }
}

/// A box of lines in the new look ([`look::lines_box`]): the advisor's, the start's notice's and
/// the settings menu's. Painted again when its lines change; a frame copies it.
pub(super) struct LinesBox {
    plate: Option<Plate>,
    failed: bool,
}

impl LinesBox {
    pub(super) fn new() -> LinesBox {
        LinesBox { plate: None, failed: false }
    }

    /// Makes the buffers of a box of `columns` x `rows` lines for the target's size and format
    /// when it has none (or none for these), the old kept (the card may still read them):
    /// whether it must be painted now (new buffers). None: no buffers.
    pub(super) fn ready(&mut self, target: &Target, t: &look::Type, (columns, rows): (u32, u32)) -> Option<bool> {
        if self.failed {
            return None;
        }
        let room = look::lines_box_size(t, columns, rows);
        if self.plate.as_ref().is_some_and(|p| (p.format, p.room) == (target.format, room)) {
            return Some(false);
        }
        std::mem::forget(self.plate.take());
        self.plate = Plate::new(target.host, target.format, room, UPLOADS);
        self.failed = self.plate.is_none();
        self.plate.as_ref().map(|_| true)
    }

    /// Paints `lines` into the next upload buffer.
    pub(super) fn paint(&mut self, t: &look::Type, lines: &[(String, Tone)], (columns, rows): (u32, u32)) {
        if let Some(plate) = &mut self.plate {
            let canvas = look::lines_box(t, lines, columns, rows);
            plate.write(&canvas, 0..canvas.height);
        }
    }

    /// Records the copy of the box onto the target at the place `at` gives for its size.
    pub(super) fn copy(&mut self, target: &Target, at: impl FnOnce((u32, u32)) -> (u32, u32)) {
        if let Some(plate) = &mut self.plate {
            let place = at(plate.size());
            plate.copy(target, place);
        }
    }
}

/// The gap between a box of the new look and the picture's edge, in pixels at 1080 lines.
const MARGIN: f32 = 12.0;
/// How often the compact box's sparkline and the detailed layout's graph are painted again (the
/// numbers change twice a second at most): the sparkline costs a few tens of µs, the graph a
/// hundred or more at 2160 lines (`overlay::cost`).
const SPARKLINE_EVERY: Duration = Duration::from_millis(100);
const GRAPH_EVERY: Duration = Duration::from_millis(200);

/// The new look's part of the panel: the compact box and the detailed layout.
struct Look {
    /// The frame times of the last seconds, on a clock from `epoch`, and when the last frame
    /// counted ended (none: the last frame showed nothing).
    history: History,
    epoch: Instant,
    ended: Option<Instant>,
    /// The layout of the last frame, and the numbers of each layout.
    layout: Layout,
    compact: Option<look::Compact>,
    detailed: Option<look::Detailed>,
    /// The numbers changed since they were painted; the graph's last painting.
    numbers: bool,
    graphed: Instant,
    /// Each layout's box as painted last (the detailed layout's graph is painted again in it
    /// alone), and its buffers.
    compact_canvas: Option<Canvas>,
    detailed_canvas: Option<Canvas>,
    compact_plate: Option<Plate>,
    detailed_plate: Option<Plate>,
    failed: bool,
    /// What the overlay took of the submitting thread since its last numbers, and in how many
    /// frames.
    spent: Duration,
    spent_frames: u32,
}

impl Look {
    fn new() -> Look {
        let now = Instant::now();
        Look {
            history: History::default(),
            epoch: now,
            ended: None,
            layout: Layout::Off,
            compact: None,
            detailed: None,
            numbers: false,
            graphed: now,
            compact_canvas: None,
            detailed_canvas: None,
            compact_plate: None,
            detailed_plate: None,
            failed: false,
            spent: Duration::ZERO,
            spent_frames: 0,
        }
    }

    /// Seconds on the history's clock.
    fn seconds(&self, at: Instant) -> f64 {
        (at - self.epoch).as_secs_f64()
    }
}

/// The layout shown now in the new look.
fn layout() -> Layout {
    Layout::of(shown().load(Ordering::Relaxed), super::menu::fps_line_on().load(Ordering::Relaxed))
}

/// The panel of a presenter.
pub(super) struct Panel {
    since: Instant,
    frames: u32,
    last: Instant,
    worst: f64,
    /// What this took since the last text.
    cost: Duration,
    before: Counters,
    lines: Vec<String>,
    changed: bool,
    buffers: Option<Buffers>,
    failed: bool,
    /// The picture's size, as the last draw had it.
    output: (u32, u32),
    /// The new look's compact box and detailed layout (not in the classic style).
    look: Look,
}

impl Panel {
    pub(super) fn new() -> Panel {
        let now = Instant::now();
        Panel {
            since: now,
            frames: 0,
            last: now,
            worst: 0.0,
            cost: Duration::ZERO,
            before: Counters::default(),
            lines: Vec::new(),
            changed: false,
            buffers: None,
            failed: false,
            output: (0, 0),
            look: Look::new(),
        }
    }

    /// A frame was presented; `line`: the counters go back to 0 right behind
    /// this call. (Not shown it asks for the key's state and no more.)
    pub(super) fn frame(&mut self, line: bool) {
        if let Some(kind) = flush_pressed() {
            crate::resource::ask_flush(kind);
        }
        if overlay::classic() {
            self.frame_classic(line);
        } else {
            self.frame_look(line);
        }
    }

    /// [`Panel::frame`] in the old look: F3 shows and hides the panel.
    fn frame_classic(&mut self, line: bool) {
        if pressed() {
            shown().fetch_xor(true, Ordering::Relaxed);
        }
        if !shown().load(Ordering::Relaxed) {
            self.frames = 0;
            return;
        }
        let now = Instant::now();
        if self.frames == 0 && now - self.last > 2 * EVERY {
            // (Shown from here on.)
            (self.since, self.last, self.worst, self.before) = (now, now, 0.0, Counters::now());
            self.frames = 0;
        }
        self.frames += 1;
        self.worst = self.worst.max((now - self.last).as_secs_f64() * 1e3);
        self.last = now;
        let elapsed = now - self.since;
        if elapsed < EVERY && !(line && elapsed * 2 >= EVERY) {
            return;
        }
        let Some(host) = super::host() else { return };
        let frames = f64::from(self.frames);
        let counters = Counters::now();
        let c = counters.since(self.before, frames);
        self.before = counters;
        self.lines = classic::lines(&reading(&c, elapsed.as_secs_f64() * 1e3 / frames, self.worst, self.output, host));
        self.changed = true;
        (self.since, self.frames, self.worst) = (now, 0, 0.0);
        self.cost = now.elapsed();
    }

    /// [`Panel::frame`] in the new look: F3 goes round the layouts; each frame's time goes to
    /// the graphs while one is shown; the detailed layout's numbers are read as the panel's
    /// always were, the compact box's from the frame-rate meter as the line's were.
    fn frame_look(&mut self, line: bool) {
        let began = Instant::now();
        if pressed() {
            let (panel, fps_line) = layout().after_f3();
            shown().store(panel, Ordering::Relaxed);
            super::menu::fps_line_on().store(fps_line, Ordering::Relaxed);
        }
        let layout = layout();
        let entered = layout != self.look.layout;
        if entered {
            self.look.numbers = true;
        }
        self.look.layout = layout;
        if layout == Layout::Off {
            self.frames = 0;
            self.look.ended = None;
            return;
        }
        let now = Instant::now();
        match self.look.ended {
            Some(ended) => {
                let at = self.look.seconds(now);
                self.look.history.push(at, (now - ended).as_secs_f32() * 1e3);
            }
            // Shown again: the graphs start afresh.
            None => self.look.history.clear(),
        }
        self.look.ended = Some(now);
        match layout {
            Layout::Detailed => self.count_detailed(line, now, entered),
            Layout::Compact => {
                self.frames = 0;
                let fps = f64::from(super::METER_FPS_TENTHS.load(Ordering::Relaxed)) / 10.0;
                let compact = (fps > 0.0).then(|| look::Compact { fps, shown_per_frame: crate::streamline::shown_per_frame() });
                if compact != self.look.compact {
                    self.look.compact = compact;
                    self.look.numbers = true;
                }
            }
            Layout::Off => {}
        }
        if layout == Layout::Detailed {
            self.look.spent += began.elapsed();
            self.look.spent_frames += 1;
        }
    }

    /// The detailed layout's numbers, over the frames since the last (as [`Panel::frame_classic`]
    /// reads the panel's); `entered`: shown from this frame on.
    fn count_detailed(&mut self, line: bool, now: Instant, entered: bool) {
        if entered || (self.frames == 0 && now - self.last > 2 * EVERY) {
            (self.since, self.last, self.worst, self.before) = (now, now, 0.0, Counters::now());
            self.frames = 0;
            (self.look.spent, self.look.spent_frames) = (Duration::ZERO, 0);
            // (Not the numbers of when it was last shown: none until this window's.)
            self.look.detailed = None;
        }
        self.frames += 1;
        self.worst = self.worst.max((now - self.last).as_secs_f64() * 1e3);
        self.last = now;
        let elapsed = now - self.since;
        if elapsed < EVERY && !(line && elapsed * 2 >= EVERY) {
            return;
        }
        let Some(host) = super::host() else { return };
        let frames = f64::from(self.frames);
        let counters = Counters::now();
        let c = counters.since(self.before, frames);
        self.before = counters;
        let reading = reading(&c, elapsed.as_secs_f64() * 1e3 / frames, self.worst, self.output, host);
        let low = self.look.history.one_percent_low(self.look.seconds(now), history::SECONDS);
        let cost = self.look.spent.as_secs_f64() * 1e6 / f64::from(self.look.spent_frames.max(1));
        self.look.detailed = Some(look::Detailed::of(&reading, low, cost));
        self.look.numbers = true;
        (self.look.spent, self.look.spent_frames) = (Duration::ZERO, 0);
        (self.since, self.frames, self.worst) = (now, 0, 0.0);
    }

    /// Records the copy of the box onto `back`, a buffer of the swap chain of
    /// that size and format in the state to be copied into.
    pub(super) fn draw(
        &mut self,
        host: &Host,
        list: &HostList,
        back: &ID3D12Resource,
        (width, height): (u32, u32),
        format: DXGI_FORMAT,
    ) {
        if overlay::classic() {
            self.draw_classic(host, list, back, (width, height), format);
        } else {
            let target = Target { host, list: &list.list, back, size: (width, height), format };
            self.draw_look(&target);
        }
    }

    /// [`Panel::draw`] in the old look.
    fn draw_classic(
        &mut self,
        host: &Host,
        list: &HostList,
        back: &ID3D12Resource,
        (width, height): (u32, u32),
        format: DXGI_FORMAT,
    ) {
        if !shown().load(Ordering::Relaxed) || self.lines.is_empty() || self.failed {
            return;
        }
        let began = Instant::now();
        self.output = (width, height);
        // Not the title's: the frame recorder leaves it out.
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        let scale = scale(height);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            // (What the card may still read stays: a picture's size changes once or twice in a run.)
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, PANEL, format, scale);
            self.failed = self.buffers.is_none();
            self.changed = true;
        }
        let Some(buffers) = &mut self.buffers else { return };
        if std::mem::take(&mut self.changed) {
            buffers.write(&self.lines);
        }
        buffers.copy(&list.list, back, (0, 0), (width, height));
        self.cost += began.elapsed();
    }

    /// [`Panel::draw`] in the new look: the compact box (not while the settings menu is open, as
    /// the frame-rate line was not) or the detailed layout, in the upper left corner. Its numbers
    /// are painted when they change, its graph alone ten or five times a second between.
    fn draw_look(&mut self, target: &Target) {
        self.output = target.size;
        let layout = self.look.layout;
        if layout == Layout::Off || self.look.failed || (layout == Layout::Compact && crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed)) {
            return;
        }
        let began = Instant::now();
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        let t = overlay::type_for(target.size.1);
        let compact = layout == Layout::Compact;
        let room = if compact { look::compact_size(&t, true) } else { look::detailed_size(&t) };
        let look = &mut self.look;
        let (plate, canvas) = if compact {
            (&mut look.compact_plate, &mut look.compact_canvas)
        } else {
            (&mut look.detailed_plate, &mut look.detailed_canvas)
        };
        if plate.as_ref().is_none_or(|p| (p.format, p.room) != (target.format, room)) {
            // (What the card may still read stays: a picture's size changes once or twice in a run.)
            std::mem::forget(plate.take());
            *plate = Plate::new(target.host, target.format, room, if compact { GRAPH_UPLOADS } else { UPLOADS });
            look.failed = plate.is_none();
            *canvas = None;
        }
        let Some(plate) = plate else { return };
        let now = Instant::now();
        let at = (now - look.epoch).as_secs_f64();
        let graph_due = now - look.graphed >= if compact { SPARKLINE_EVERY } else { GRAPH_EVERY };
        if look.numbers || canvas.is_none() || (compact && graph_due) {
            let painted = if compact {
                look.compact.map(|c| look::compact(&t, &c, &look.history, at))
            } else {
                look.detailed.as_ref().map(|d| look::detailed(&t, d, &look.history, at))
            };
            // (No numbers yet: nothing is shown.)
            let Some(painted) = painted else { return };
            plate.write(&painted, 0..painted.height);
            *canvas = Some(painted);
            (look.numbers, look.graphed) = (false, now);
        } else if graph_due && let Some(canvas) = canvas {
            look::detailed_graph(canvas, &t, &look.history, at);
            let graph = look::detailed_graph_rect(&t);
            plate.write(canvas, graph.y as u32..graph.bottom() as u32);
            look.graphed = now;
        }
        let margin = t.px(MARGIN);
        plate.copy(target, (margin, margin));
        if !compact {
            look.spent += began.elapsed();
        }
    }
}

/// How long the start's notice stays.
const NOTICE_FOR: Duration = Duration::from_secs(30);
/// The longest notice line, in characters.
const NOTICE_COLUMNS: u32 = 52;

/// What this card does for frame generation, said at the top of the picture
/// for the first [`NOTICE_FOR`] of a run (`crate::streamline::notice`); in
/// every build, nothing without a notice.
pub(super) struct Notice {
    lines: Vec<String>,
    shape: Shape,
    /// Its lines in the new look, in sentences, and their box's columns.
    sentences: Vec<String>,
    sentence_columns: u32,
    since: Option<Instant>,
    buffers: Option<Buffers>,
    written: bool,
    done: bool,
    /// Its box in the new look.
    lines_box: LinesBox,
}

impl Notice {
    pub(super) fn new() -> Notice {
        // The first start of a new victory.exe says first that it restarts by itself (menu.rs).
        let seconds = super::menu::warmup_seconds();
        let warmup = seconds.map(super::menu::warmup_notice).unwrap_or_default();
        let card = crate::streamline::notice();
        let lines: Vec<String> = warmup.into_iter().chain(card.iter().cloned()).map(|l| l.to_ascii_uppercase()).collect();
        let columns = lines.iter().map(|l| l.len() as u32).max().unwrap_or(0).min(NOTICE_COLUMNS);
        let shape = Shape { columns, lines: lines.len() as u32 };
        let card: Vec<String> = card.iter().map(|l| l.to_ascii_uppercase()).collect();
        let sentences: Vec<String> = seconds
            .map(super::menu::warmup_notice_in_sentences)
            .unwrap_or_default()
            .into_iter()
            .chain(notice_in_sentences(&card, crate::streamline::notice_gpu_line()))
            .collect();
        let sentence_columns = sentences.iter().map(|l| l.chars().count() as u32).max().unwrap_or(0).min(NOTICE_COLUMNS);
        Notice {
            done: lines.is_empty(),
            lines,
            shape,
            sentences,
            sentence_columns,
            since: None,
            buffers: None,
            written: false,
            lines_box: LinesBox::new(),
        }
    }

    /// Records the copy of the notice onto `back` (as [`Panel::draw`]), at
    /// the top in the middle, while it is due.
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        if self.done {
            return;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() > NOTICE_FOR {
            // (Its buffers stay: the card may still read them.)
            std::mem::forget(self.buffers.take());
            std::mem::forget(self.lines_box.plate.take());
            self.done = true;
            return;
        }
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        if !overlay::classic() {
            let target = Target { host, list: &list.list, back, size: (width, height), format };
            let t = overlay::type_for(height);
            let shape = (self.sentence_columns, self.sentences.len() as u32);
            let Some(fresh) = self.lines_box.ready(&target, &t, shape) else {
                self.done = true;
                return;
            };
            if fresh {
                let lines: Vec<(String, Tone)> = self.sentences.iter().cloned().zip(look::notice_tones(&self.sentences)).collect();
                self.lines_box.paint(&t, &lines, shape);
            }
            let top = t.px(48.0);
            self.lines_box.copy(&target, |(w, _)| (width.saturating_sub(w) / 2, top));
            return;
        }
        let scale = scale(height);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, self.shape, format, scale);
            self.written = false;
            if self.buffers.is_none() {
                self.done = true;
                return;
            }
        }
        let Some(buffers) = &mut self.buffers else { return };
        if !std::mem::replace(&mut self.written, true) {
            buffers.write(&self.lines);
        }
        let (w, _) = size(self.shape, scale);
        let at = (width.saturating_sub(w) / 2, 24 * scale);
        buffers.copy(&list.list, back, at, (width, height));
    }
}

/// Whether the performance explainer is shown (`VICTORY_ADVISOR=1`; the settings menu's
/// "WHAT LIMITS FPS" changes it).
pub(super) fn advisor_shown() -> &'static AtomicBool {
    static SHOWN: OnceLock<AtomicBool> = OnceLock::new();
    SHOWN.get_or_init(|| AtomicBool::new(crate::switch::on("VICTORY_ADVISOR")))
}

/// The explainer's box: what holds the frame rate back now, and what helps.
const ADVISOR: Shape = Shape { columns: 68, lines: 9 };
/// The lines [`advice`] may fill; the last two are the first start's ([`FIRST_START`]).
const ADVICE_LINES: usize = 7;

/// F2 was pressed since the last call, with one of our windows in front: the explainer is
/// shown or hidden.
fn f2_pressed() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F2;
    static DOWN: AtomicBool = AtomicBool::new(false);
    // SAFETY: a plain query.
    let down = unsafe { GetAsyncKeyState(i32::from(VK_F2)) } < 0;
    if DOWN.swap(down, Ordering::Relaxed) || !down {
        return false;
    }
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}

/// How long the explainer is shown on the first start of a build, whether it is asked for.
const FIRST_START_FOR: Duration = Duration::from_secs(60);
/// What it says then, below the advice.
const FIRST_START: [&str; 2] = [
    "SHOWN FOR 1 MINUTE ON THE FIRST START OF A NEW BUILD, TO SAY WHAT",
    "THE GAME IS DOING. KEEP IT ON: F2, OR F1 > WHAT LIMITS FPS (F2)",
];

/// [`FIRST_START`] in the new look: the same, in sentences, naming the menu's line as the new
/// look's menu does (`overlay::menu_look`).
const FIRST_START_IN_SENTENCES: [&str; 2] = [
    "Shown for a minute on the first start of a new build, to say what",
    "the game is doing. Keep it: F2, or F1 \u{203a} Frame rate advice (F2)",
];

/// The start's notice in the new look: in sentences, the card's name in its own case (`gpu`,
/// the line naming it, when the notice has one).
fn notice_in_sentences(lines: &[String], gpu: Option<String>) -> Vec<String> {
    lines
        .iter()
        .map(|line| match &gpu {
            Some(gpu) if gpu.to_ascii_uppercase() == *line => gpu.clone(),
            _ => sentence_case(line),
        })
        .collect()
}

/// Whether this is the first start of this build here: its mark
/// (`%LOCALAPPDATA%\victory\advisor-shown\<build>`) is written now, so the next start is not.
/// `VICTORY_ADVISOR_FIRST=0`: never shown by itself.
fn first_start_of_build() -> bool {
    if std::env::var_os("VICTORY_ADVISOR_FIRST").is_some_and(|v| v == "0") {
        return false;
    }
    let Some(home) = std::env::var_os("LOCALAPPDATA") else { return false };
    let build: String = env!("VICTORY_BUILD").chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    let mark = std::path::Path::new(&home).join("victory").join("advisor-shown").join(build);
    if mark.exists() {
        return false;
    }
    let _ = std::fs::create_dir_all(mark.parent().unwrap_or(&mark));
    // (Unwritten, it is shown again at the next start: no harm.)
    let _ = std::fs::write(&mark, "the performance explainer was shown on this build's first start\r\n");
    true
}

/// What a half second of play said, for [`advice`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    fps: f64,
    /// A frame's time and the submitting thread's wait for the card (the sign of a card limit; the card's
    /// queue never running empty is not one, see [`advice`]).
    ms: f64,
    wait_ms: f64,
    /// Pipelines being made, and draws a frame skipped for want of one.
    making: u64,
    dropped: f64,
    /// Video memory in use and the budget, in GB.
    vram: f64,
    budget: f64,
    /// The frame rate cap (0: none), ray tracing, the upscaler's mode, frame generation's factor.
    cap: f64,
    rays: bool,
    dlss: Option<&'static str>,
    framegen: u32,
}

/// The explainer's lines for `s`: a headline, then each cause with what helps.
fn advice(s: &Sample) -> Vec<String> {
    let mut out = vec![format!("{:.0} FPS  ({:.1} MS PER FRAME)", s.fps, s.ms)];
    let mut add = |what: String, help: &str| {
        if out.len() + 2 <= ADVICE_LINES {
            out.push(what);
            out.push(format!("  TRY: {help}"));
        }
    };
    let capped = s.cap > 0.0 && s.fps >= s.cap * 0.95;
    // The card limits the frame when the submitting thread stands waiting for it. Its queue never running empty
    // says nothing either way: with submissions sent ahead the card's idle time (`card_idle`) is near zero by
    // construction, and an RTX 5090 whose queue was never empty gained nothing from DLSS at 56 % of the pixels
    // (independent audit, 2026-12-05).
    let gpu = s.wait_ms >= s.ms * 0.25;
    let gpu_help = if s.rays {
        "TURN OFF RAY TRACING IN F1, OR PICK A LOWER DLSS MODE"
    } else if matches!(s.dlss, Some("quality" | "dlaa") | None) {
        "SET DLSS TO BALANCED OR PERFORMANCE IN F1"
    } else if s.framegen < 2 {
        "TURN ON FRAME GENERATION IN F1"
    } else {
        "PICK A LOWER DLSS MODE OR A SMALLER RESOLUTION"
    };
    let gpu_line = |lead: &str| format!("{lead}: YOUR GPU (THE CPU WAITS {:.0} OF EVERY {:.0} MS FOR IT)", s.wait_ms, s.ms);
    if s.making > 0 {
        // The processor is making them: what it says of the CPU then is the compiling.
        add(
            format!("LIMIT: {} SHADERS STILL COMPILING (STUTTER, MISSING OBJECTS)", s.making),
            "WAIT, IT CLEARS BY ITSELF. RUN THE PRELOAD BEFORE PLAYING",
        );
        if gpu {
            add(gpu_line("ALSO"), gpu_help);
        }
    } else if capped {
        add(format!("LIMIT: THE FRAME RATE CAP ({:.0} FPS)", s.cap), "RAISE FRAME RATE CAP IN F1");
    } else if gpu {
        add(gpu_line("LIMIT"), gpu_help);
    } else {
        let help = if s.framegen < 2 {
            "TURN ON FRAME GENERATION IN F1. LOWER GRAPHICS WILL NOT HELP"
        } else {
            "CLOSE BACKGROUND APPS. LOWER GRAPHICS WILL NOT HELP"
        };
        add(format!("LIMIT: YOUR CPU (IT WAITS {:.1} OF EVERY {:.0} MS FOR THE GPU)", s.wait_ms, s.ms), help);
    }
    if s.budget > 0.0 && s.vram >= s.budget * 0.97 {
        add(
            format!("ALSO: VIDEO MEMORY IS FULL ({:.1} OF {:.1} GB)", s.vram, s.budget),
            "A LOWER DLSS MODE, OR CLOSE APPS THAT USE THE GPU",
        );
    }
    if s.making == 0 && s.dropped >= 1.0 {
        add(
            format!("NOTE: {:.0} DRAWS SKIPPED, THEIR SHADERS CANNOT BE CONVERTED YET", s.dropped),
            "NOTHING ON YOUR SIDE. A LATER BUILD FIXES THESE",
        );
    }
    out
}

/// The explainer at the top in the middle (`VICTORY_ADVISOR=1`, or F1): what limits the frame
/// rate now (shaders being made, video memory, the card, the processor or the cap) and what
/// helps, made again twice a second from the stats panel's counters.
pub(super) struct Advisor {
    since: Instant,
    frames: u32,
    before: Counters,
    lines: Vec<String>,
    changed: bool,
    buffers: Option<Buffers>,
    failed: bool,
    /// The first start of this build ([`first_start_of_build`]): shown for [`FIRST_START_FOR`]
    /// from when it is first drawn, whether it is asked for.
    first: bool,
    first_since: Option<Instant>,
    /// Its box in the new look.
    lines_box: LinesBox,
}

impl Advisor {
    /// Whether it is shown now: asked for, or the first start's minute.
    fn on(&self) -> bool {
        advisor_shown().load(Ordering::Relaxed) || self.first
    }

    pub(super) fn new() -> Advisor {
        Advisor {
            since: Instant::now(),
            frames: 0,
            before: Counters::default(),
            lines: Vec::new(),
            changed: false,
            buffers: None,
            failed: false,
            first: first_start_of_build(),
            first_since: None,
            lines_box: LinesBox::new(),
        }
    }

    /// A frame was presented.
    pub(super) fn frame(&mut self) {
        if f2_pressed() {
            // On during the first start's minute: kept on. Off: off, that minute too.
            let on = !self.on();
            advisor_shown().store(on, Ordering::Relaxed);
            self.first = false;
            self.changed = true;
        }
        if self.first_since.is_some_and(|at| at.elapsed() >= FIRST_START_FOR) {
            self.first = false;
            self.changed = true;
        }
        if !self.on() {
            self.frames = 0;
            return;
        }
        let now = Instant::now();
        if self.frames == 0 {
            (self.since, self.before) = (now, Counters::now());
        }
        self.frames += 1;
        let elapsed = now - self.since;
        if elapsed < EVERY || self.frames < 2 {
            return;
        }
        let Some(host) = super::host() else { return };
        let frames = f64::from(self.frames - 1);
        let counters = Counters::now();
        let c = counters.since(self.before, frames);
        self.before = counters;
        let ms = elapsed.as_secs_f64() * 1e3 / frames;
        let [budget, used, _, _] = host.video_memory().unwrap_or_default();
        let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let dlss = crate::streamline::upscaled_lately().map(|(mode, ..)| mode);
        let dlss = dlss.and_then(|m| {
            ["quality", "balanced", "performance", "ultraperformance", "dlaa"].into_iter().find(|k| m.eq_ignore_ascii_case(k))
        });
        let cap = std::env::var("VICTORY_MENU_FPS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|&c| c < 1000.0);
        let sample = Sample {
            fps: 1e3 / ms.max(0.001),
            ms,
            wait_ms: c[3] / 1e3,
            making: crate::pipeline::making(),
            dropped: c[8],
            vram: gb(used),
            budget: gb(budget),
            cap: cap.unwrap_or(0.0),
            rays: std::env::var_os("VICTORY_BVH_BUILDER").is_some_and(|v| v == "1"),
            dlss,
            framegen: crate::streamline::shown_per_frame(),
        };
        self.lines = advice(&sample);
        self.changed = true;
        (self.since, self.frames) = (now, 1);
    }

    /// Records the copy of the box onto `back` (as [`Panel::draw`]), at the top in the middle;
    /// not while the start's notice has that place.
    pub(super) fn draw(
        &mut self,
        host: &Host,
        list: &HostList,
        back: &ID3D12Resource,
        (width, height): (u32, u32),
        format: DXGI_FORMAT,
        notice: bool,
    ) {
        if notice || !self.on() || self.lines.is_empty() || self.failed {
            return;
        }
        if self.first && self.first_since.is_none() {
            self.first_since = Some(Instant::now());
        }
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        if !overlay::classic() {
            let target = Target { host, list: &list.list, back, size: (width, height), format };
            let t = overlay::type_for(height);
            let shape = (ADVISOR.columns, ADVISOR.lines);
            let Some(fresh) = self.lines_box.ready(&target, &t, shape) else { return };
            if std::mem::take(&mut self.changed) || fresh {
                let lines: Vec<String> = self.shown_lines(FIRST_START_IN_SENTENCES).iter().map(|l| sentence_case(l)).collect();
                let lines: Vec<(String, Tone)> = lines.iter().cloned().zip(look::advisor_tones(&lines, ADVICE_LINES)).collect();
                self.lines_box.paint(&t, &lines, shape);
            }
            let top = t.px(MARGIN);
            self.lines_box.copy(&target, |(w, _)| (width.saturating_sub(w) / 2, top));
            return;
        }
        let scale = scale(height);
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, ADVISOR, format, scale);
            self.failed = self.buffers.is_none();
            self.changed = true;
        }
        let lines = self.changed.then(|| self.shown_lines(FIRST_START));
        let Some(buffers) = &mut self.buffers else { return };
        if let Some(lines) = lines {
            self.changed = false;
            buffers.write(&lines);
        }
        let (w, _) = size(ADVISOR, scale);
        buffers.copy(&list.list, back, (width.saturating_sub(w) / 2, 0), (width, height));
    }
}

impl Advisor {
    /// The box's lines: the advice, and on the first start of a build not asked for, the
    /// first start's word under it (`first_start`: [`FIRST_START`], or in the new look its words).
    fn shown_lines(&self, first_start: [&str; 2]) -> Vec<String> {
        let mut lines = self.lines.clone();
        lines.resize(ADVICE_LINES, String::new());
        if self.first && !advisor_shown().load(Ordering::Relaxed) {
            lines.extend(first_start.map(str::to_owned));
        }
        lines.resize(ADVISOR.lines as usize, String::new());
        lines
    }
}

impl Notice {
    /// Whether the start's notice is still due.
    pub(super) fn showing(&self) -> bool {
        !self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character the lines use has its own picture, and no two look
    /// alike.
    #[test]
    fn characters_differ() {
        let used: Vec<u8> = (b'0'..=b'9').chain(b'A'..=b'Z').chain(*b"./- ").collect();
        for (i, a) in used.iter().enumerate() {
            assert_ne!(glyph(*a), glyph(b'#'), "{} has a picture", *a as char);
            assert!(glyph(*a).iter().all(|row| row >> GLYPH.0 == 0));
            for b in &used[i + 1..] {
                assert_ne!(glyph(*a), glyph(*b), "{} {}", *a as char, *b as char);
            }
        }
    }

    /// The panel as it was painted before the new look (the code of `painted` and `lit` at
    /// that commit, kept here word for word): the classic style must give these bytes.
    fn painted_before(lines: &[String], shape: Shape, scale: u32, colours: [&[u8]; 2], pitch: usize) -> Vec<u8> {
        fn lit(lines: &[String], shape: Shape, x: u32, y: u32) -> bool {
            let (Some(x), Some(y)) = (x.checked_sub(RIM), y.checked_sub(RIM)) else {
                return false;
            };
            if x % CELL.0 >= GLYPH.0 || y % CELL.1 >= GLYPH.1 || x / CELL.0 >= shape.columns {
                return false;
            }
            let Some(&c) = lines.get((y / CELL.1) as usize).and_then(|l| l.as_bytes().get((x / CELL.0) as usize)) else {
                return false;
            };
            (glyph(c.to_ascii_uppercase())[(y % CELL.1) as usize] >> (GLYPH.0 - 1 - x % CELL.0)) & 1 != 0
        }
        let (width, height) = size(shape, scale);
        let bytes = colours[0].len();
        let mut out = vec![0; pitch * height as usize];
        for y in 0..height / scale {
            let top = pitch * (y * scale) as usize;
            for x in 0..width / scale {
                let colour = colours[usize::from(lit(lines, shape, x, y))];
                for i in 0..scale {
                    let at = top + (x * scale + i) as usize * bytes;
                    out[at..at + bytes].copy_from_slice(colour);
                }
            }
            for i in 1..scale as usize {
                out.copy_within(top..top + pitch, top + i * pitch);
            }
        }
        out
    }

    /// The classic style (`VICTORY_OVERLAY_STYLE=classic`) paints the panel, the advisor and the
    /// notice byte for byte as before the new look: the same ten lines from the same reading,
    /// in every format and at every scale.
    #[test]
    fn the_classic_style_paints_as_before() {
        let r = classic::Reading {
            fps: 1e3 / 41.3,
            ms: 41.3,
            worst: 131.0,
            console: "SERIES X",
            build: "v2026.11.28.03-290",
            dlss: Some(("balanced", [1707, 960], [2560, 1440], Some('K'))),
            output: (2560, 1440),
            shown_per_frame: 1,
            rays: true,
            queued_ms: 40.9,
            waits_ms: 18.2,
            draws: 6120.0,
            dropped: 3.0,
            ram: 12.8,
            budget: 11.2,
            vram: 10.9,
            shared: 1.3,
        };
        let lines = classic::lines(&r);
        assert_eq!(lines[0], "FPS 24.2  FRAME 41.3 MS  LONGEST 131");
        let advice = advice(&Sample { fps: 24.2, ms: 41.3, wait_ms: 18.2, budget: 11.2, vram: 10.9, rays: true, ..Sample::default() });
        for (lines, shape) in [(lines, PANEL), (advice, ADVISOR)] {
            for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT] {
                let colours = colours(format).unwrap();
                for scale in 1..=4 {
                    let pitch = (size(shape, scale).0 * colours[0].len() as u32).next_multiple_of(256) as usize;
                    assert!(painted(&lines, shape, scale, colours, pitch) == painted_before(&lines, shape, scale, colours, pitch), "{format:?} {scale}");
                }
            }
        }
        // The two looks paint in the same formats.
        for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB] {
            assert_eq!(colours(format).is_some(), pixel_format(format).is_some(), "{format:?}");
            if let (Some(c), Some(p)) = (colours(format), pixel_format(format)) {
                assert_eq!(c[0].len(), p.bytes());
            }
        }
    }

    /// The advisor and the notice in the new look: the same words in sentences, fitting their
    /// boxes, every letter in the typeface; the card's name as the card gives it.
    #[test]
    fn the_advisor_and_the_notice_read_as_sentences() {
        let base = Sample { fps: 24.0, ms: 41.3, wait_ms: 18.0, budget: 11.2, vram: 10.9, rays: true, dropped: 3.0, dlss: Some("quality"), ..Sample::default() };
        for sample in [base, Sample { making: 40, ..base }, Sample { cap: 24.0, ..base }, Sample { wait_ms: 1.0, framegen: 2, ..base }] {
            for line in advice(&sample).iter().map(String::as_str).chain(FIRST_START_IN_SENTENCES) {
                let sentence = sentence_case(line);
                assert_eq!(sentence.to_ascii_uppercase(), line.to_ascii_uppercase(), "{line}");
                assert!(sentence.chars().count() <= ADVISOR.columns as usize, "{sentence}");
                assert!(sentence.chars().all(|c| overlay::typeface::index(c).is_some()), "{sentence}");
                assert!(!sentence.contains(" FPS") && !sentence.contains(" MS "), "{sentence}");
            }
        }
        assert_eq!(sentence_case(&advice(&base)[1]), "Limit: your GPU (the CPU waits 18 of every 41 ms for it)");
        let notice = ["GPU: NVIDIA GEFORCE RTX 5070", "FRAME GEN: DLSS, SUPPORTED HERE (F1 MENU: 2X-6X)"].map(str::to_owned);
        let shown = notice_in_sentences(&notice, Some("GPU: NVIDIA GeForce RTX 5070".to_owned()));
        assert_eq!(shown, ["GPU: NVIDIA GeForce RTX 5070", "Frame gen: DLSS, supported here (F1 menu: 2x-6x)"]);
        let shown = notice_in_sentences(&notice, Some("GPU: Another card".to_owned()));
        assert_eq!(shown[0], "GPU: NVIDIA GeForce RTX 5070");
        let warmup = super::super::menu::warmup_notice_in_sentences(45);
        assert_eq!(warmup.len(), super::super::menu::warmup_notice(45).len());
        for line in &warmup {
            assert!(line.chars().count() <= NOTICE_COLUMNS as usize, "{line}");
            assert!(line.chars().all(|c| overlay::typeface::index(c).is_some()), "{line}");
        }
    }

    #[test]
    fn a_box_is_painted() {
        let lines = vec!["I".to_owned(), " i".to_owned()];
        for scale in [1, 2, 4] {
            let (width, height) = size(PANEL, scale);
            let pitch = (width * 4).next_multiple_of(256) as usize;
            let colours = colours(DXGI_FORMAT_R10G10B10A2_UNORM).unwrap();
            let picture = painted(&lines, PANEL, scale, colours, pitch);
            assert_eq!(picture.len(), pitch * height as usize);
            let at = |x: u32, y: u32| &picture[y as usize * pitch + x as usize * 4..][..4];
            // The rim is black, the first letter's top row lit in its middle.
            assert_eq!(at(0, 0), colours[0]);
            assert_eq!(at((RIM + 2) * scale, RIM * scale), colours[1]);
            assert_eq!(at((RIM + 2) * scale + scale - 1, RIM * scale + scale - 1), colours[1]);
            assert_eq!(at(RIM * scale, RIM * scale), colours[0]);
            // Small letters are shown as capitals, a line and a cell on.
            assert_eq!(at((RIM + CELL.0 + 2) * scale, (RIM + CELL.1) * scale), colours[1]);
            // Nothing past a line's end.
            assert_eq!(at((RIM + CELL.0 * 2 + 2) * scale, (RIM + CELL.1) * scale), colours[0]);
        }
    }

    #[test]
    fn counters_that_went_back_to_nothing_count_from_there() {
        let (mut a, mut b) = (Counters::default(), Counters::default());
        (a.0[0], b.0[0]) = (10, 30);
        (a.0[1], b.0[1]) = (50, 20);
        let c = b.since(a, 10.0);
        assert_eq!((c[0], c[1]), (2.0, 2.0));
    }

    #[test]
    fn the_advisor_names_what_limits_the_frame_rate() {
        let base = Sample {
            fps: 20.0,
            ms: 50.0,
            wait_ms: 1.0,
            budget: 10.0,
            vram: 6.0,
            rays: true,
            dlss: Some("quality"),
            ..Sample::default()
        };
        // The submitting thread waits long for the card: the card is the limit.
        let lines = advice(&Sample { wait_ms: 20.0, ..base });
        assert!(lines[1].starts_with("LIMIT: YOUR GPU (THE CPU WAITS 20 OF EVERY 50 MS"), "{lines:?}");
        assert!(lines[2].contains("TURN OFF RAY TRACING"), "{lines:?}");
        // The card's queue never empty (46 of 50 ms) but the thread hardly waits for it: not the card.
        let cpu = advice(&base);
        assert!(cpu[1].starts_with("LIMIT: YOUR CPU (IT WAITS 1.0 OF EVERY 50 MS"), "{cpu:?}");
        assert!(!cpu.iter().any(|l| l.contains("DLSS")), "{cpu:?}");
        let busy = advice(&Sample { making: 40, dropped: 12.0, vram: 10.0, wait_ms: 20.0, ..base });
        assert!(busy[1].starts_with("LIMIT: 40 SHADERS") && busy[3].starts_with("ALSO: YOUR GPU") && busy[5].starts_with("ALSO: VIDEO MEMORY"), "{busy:?}");
        assert_eq!(busy.len(), ADVICE_LINES);
        let skipped = advice(&Sample { dropped: 47.0, ..base });
        assert!(skipped[3].starts_with("NOTE: 47 DRAWS SKIPPED"), "{skipped:?}");
        let capped = advice(&Sample { fps: 60.0, ms: 16.7, cap: 60.0, ..base });
        assert!(capped[1].contains("CAP"), "{capped:?}");
        let compiling = advice(&Sample { making: 247, ..base });
        assert!(compiling[1].starts_with("LIMIT: 247 SHADERS") && !compiling.iter().any(|l| l.contains("CPU")), "{compiling:?}");
        let first = FIRST_START.map(str::to_owned);
        for line in lines.iter().chain(&cpu).chain(&busy).chain(&skipped).chain(&capped).chain(&compiling).chain(&first) {
            assert!(line.len() <= ADVISOR.columns as usize, "{line}");
            assert!(line.bytes().all(|b| b == b' ' || glyph(b) != glyph(b'~')), "{line}");
        }
    }
}
