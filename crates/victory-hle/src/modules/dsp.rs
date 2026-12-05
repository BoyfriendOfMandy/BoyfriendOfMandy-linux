//! The console's audio DSP (`chad.dll`): streams that convolve blocks of
//! float samples with an impulse response (reverb), or run other block
//! transforms, on a coprocessor.
//!
//! A title connects once with a memory block for the DSP, activates
//! streams, and submits one command per block (gains, an input and an
//! output buffer). Activation hands back a status block whose second word is
//! the ticket of the last completed command and whose fourth is its result;
//! the title checks it one block later and treats a late command as an
//! overrun. Commands complete when submitted here, or, with
//! `VICTORY_DSP_WORKER=1`, on a thread of ours ([`worker_on`]).
//!
//! Mono convolutions of 1024-frame blocks, the only kind the title has been
//! seen to use, are computed here ([`convolve`]): reverb, and the speakers in
//! the world (TVs, phone calls), whose sound goes through the DSP alone.
//! `VICTORY_DSP_CONVOLVE=0` turns that off.
// shortcut: stereo and 512-frame convolutions and the other block transforms
// are not computed; their outputs are zeros.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

mod convolve;

/// Whether mono convolutions are computed (`VICTORY_DSP_CONVOLVE=0`: not).
fn convolve_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_DSP_CONVOLVE").is_none_or(|v| v != "0"))
}

/// What the computed convolutions are scaled by: `VICTORY_DSP_GAIN`, else 2.
/// The hardware's own scaling is not known. With the textbook 1/2048 of the
/// inverse FFT, TVs and phone calls sounded quiet next to the rest of the
/// mix; twice that sounded right by ear.
const GAIN: f32 = 2.0;

fn gain() -> f32 {
    static GAIN_SET: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *GAIN_SET.get_or_init(|| {
        std::env::var("VICTORY_DSP_GAIN").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(GAIN)
    })
}

/// Whether the commands of streams whose convolution is computed complete on
/// a thread of ours, the DSP's (`VICTORY_DSP_WORKER=1`; off by default: they
/// complete inside `XDspSubmitCommand`, on the title's audio thread, as
/// before).
///
/// Why: the audit's section 5 item 21 (slice 06, section 3.7):
/// `XDspSubmitCommand` (`dsp.rs:234-268` at the audit's commit) computes a
/// block before it returns, though the interface is asynchronous: the title
/// reads the ticket of the last completed command one block (21 ms) later.
/// A block is two 2048-point complex transforms and 1,024 complex
/// multiply-adds per 1,024 samples of the response (D): of the order of
/// tenths of a millisecond per stream per block of the title's thread (A),
/// which this gives back to it.
///
/// What stays as it was: tickets are numbered as before, and `submitted` is
/// written before the call returns; each stream's commands complete in the
/// order they were submitted (one thread takes all of them in turn); a
/// command's `result` and then `completed` are written only after its output
/// block is whole. The input block is copied when the command is submitted,
/// so the title may reuse its buffer at once; the output buffer is written
/// later, as the coprocessor would. Deactivation waits for the stream's
/// commands still in the air.
fn worker_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_DSP_WORKER").is_some_and(|v| v == "1"))
}

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const CONVOLUTION: u32 = 1;
/// Option bits that need a stereo stream, and one convolution refuses.
const STEREO_OPTIONS: u32 = 2 | 8;
const NOT_FOR_CONVOLUTION: u32 = 4;

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
}

/// What activation describes.
#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

/// The status block a stream's owner polls.
#[repr(C)]
pub struct Status {
    submitted: u32,
    completed: u32,
    reserved: u32,
    result: HRESULT,
}

pub struct Stream {
    dsp: *mut Dsp,
    frames: u32,
    channels: u32,
    status: Box<Status>,
    /// Set for a stream whose convolution is computed inside
    /// `XDspSubmitCommand`.
    convolver: Option<convolve::Convolver>,
    /// Set instead of `convolver` for a stream whose convolution is computed
    /// on the DSP's thread ([`worker_on`]).
    worked: Option<Arc<Worked>>,
}

/// What of a stream the DSP's thread works with ([`worker_on`]).
struct Worked {
    convolver: Mutex<convolve::Convolver>,
    /// Commands submitted and not completed yet; `idle` is told when none is
    /// left.
    left: Mutex<u32>,
    idle: Condvar,
}

/// A command for the DSP's thread: the input block as it was submitted (none
/// when the title gave no input or no output), where the output goes, and
/// the stream's status block with the ticket that completes there.
struct Job {
    worked: Arc<Worked>,
    input: Option<Vec<f32>>,
    output: *mut f32,
    samples: usize,
    gain: f32,
    status: *mut Status,
    ticket: u32,
}

// SAFETY: the output buffer and the status block stay where they are until the
// command completes: the title's output buffer by the interface's contract,
// the status block because deactivation waits for `Worked::left`.
unsafe impl Send for Job {}

impl Job {
    /// The block as `XDspSubmitCommand` computes it inline, then the
    /// completion: the result and the ticket, after the output.
    fn run(self) {
        if !self.output.is_null() {
            let mut convolver = self.input.is_some().then(|| self.worked.convolver.lock().unwrap_or_else(|e| e.into_inner()));
            // SAFETY: the title's output buffer holds one block of the stream.
            let output = unsafe { std::slice::from_raw_parts_mut(self.output, self.samples) };
            match (&self.input, convolver.as_mut()) {
                (Some(input), Some(convolver)) => convolver.process(input, output, self.gain),
                _ => output.fill(0.0),
            }
        }
        // The block is whole before the title can see the ticket.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
        // SAFETY: the stream's status block, alive until `left` falls to 0
        // below; read by title code on other threads.
        unsafe {
            std::ptr::write_volatile(&raw mut (*self.status).result, S_OK);
            std::ptr::write_volatile(&raw mut (*self.status).completed, self.ticket);
        }
        let mut left = self.worked.left.lock().unwrap_or_else(|e| e.into_inner());
        *left -= 1;
        if *left == 0 {
            self.worked.idle.notify_all();
        }
    }
}

/// The DSP's thread, started by the first command for it; `None` if it could
/// not be started (its commands then complete when submitted).
fn worker() -> Option<&'static std::sync::mpsc::Sender<Job>> {
    static SEND: OnceLock<Option<std::sync::mpsc::Sender<Job>>> = OnceLock::new();
    SEND.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Job>();
        let started = std::thread::Builder::new().name("victory-dsp".into()).spawn(move || {
            for job in receive {
                job.run();
            }
        });
        match started {
            Ok(_) => Some(send),
            Err(error) => {
                tracing::warn!(%error, "no thread for the audio DSP: its commands complete when submitted");
                None
            }
        }
    })
    .as_ref()
}

/// One block of work.
#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    tracing::info!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        "audio DSP connected"
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspConnectWithMaximumStreamLimit`; disconnected
    // once, after its streams.
    drop(unsafe { Box::from_raw(dsp) });
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NOT_FOR_CONVOLUTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    activate(dsp, desc, status, stream, worker_on())
}

/// `XDspActivate`; `on_worker`: the commands of a stream whose convolution is
/// computed complete on the DSP's thread ([`worker_on`]).
fn activate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
    on_worker: bool,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its description.
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let (ir, ir_floats) = (desc.ir, desc.ir_floats);
    let convolver = if convolve_on() && kind == CONVOLUTION && channels == 1 && frames == 0x400 && !ir.is_null() {
        // SAFETY: the title's description says the impulse response holds this many floats.
        convolve::Convolver::new(unsafe { std::slice::from_raw_parts(ir, ir_floats as usize) })
    } else {
        None
    };
    tracing::debug!(
        kind,
        options,
        frames,
        channels,
        ir_floats,
        computed = convolver.is_some(),
        on_worker = on_worker && convolver.is_some(),
        "audio DSP stream activated"
    );
    {
        // SAFETY: a connection from `XDspConnectWithMaximumStreamLimit`.
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    let (convolver, worked) = match convolver {
        Some(convolver) if on_worker => (
            None,
            Some(Arc::new(Worked {
                convolver: Mutex::new(convolver),
                left: Mutex::new(0),
                idle: Condvar::new(),
            })),
        ),
        convolver => (convolver, None),
    };
    let new = Box::new(Stream {
        dsp,
        frames: desc.frames,
        channels: desc.channels,
        status: Box::new(Status {
            submitted: 0,
            completed: 0,
            reserved: 0,
            result: S_OK,
        }),
        convolver,
        worked,
    });
    // SAFETY: checked non-null.
    unsafe {
        status.write(&*new.status);
        stream.write(Box::into_raw(new));
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspActivate`; deactivated once.
    let stream = unsafe { Box::from_raw(stream) };
    // Its commands still on the DSP's thread write its status block.
    if let Some(worked) = &stream.worked {
        let mut left = worked.left.lock().unwrap_or_else(|e| e.into_inner());
        while *left > 0 {
            left = worked.idle.wait(left).unwrap_or_else(|e| e.into_inner());
        }
    }
    // SAFETY: the connection outlives its streams.
    let dsp = unsafe { &*stream.dsp };
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

/// Completes the command at once: its output block is the convolution where
/// it is computed, silence otherwise. A stream whose convolution is computed
/// on the DSP's thread ([`worker_on`]) has its commands completed there.
pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a stream from `XDspActivate`, the title's command.
    let (stream, command) = unsafe { (&mut *stream, &*command) };
    let samples = (stream.frames * stream.channels) as usize;
    if let Some(worked) = &stream.worked {
        let status: *mut Status = &raw mut *stream.status;
        // SAFETY: the stream's status block; `submitted`, which the DSP's
        // thread does not write.
        let next = unsafe { std::ptr::read_volatile(&raw const (*status).submitted) }.wrapping_add(1);
        let input = (!command.output.is_null() && !command.input.is_null()).then(|| {
            // SAFETY: the title's input buffer holds one block of the stream.
            unsafe { std::slice::from_raw_parts(command.input, samples) }.to_vec()
        });
        let job = Job {
            worked: Arc::clone(worked),
            input,
            output: command.output,
            samples,
            gain: command.gains[0] * gain(),
            status,
            ticket: next,
        };
        *worked.left.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        // SAFETY: as above; read by title code on other threads.
        unsafe { std::ptr::write_volatile(&raw mut (*status).submitted, next) };
        match worker() {
            Some(send) => {
                if let Err(std::sync::mpsc::SendError(job)) = send.send(job) {
                    job.run();
                }
            }
            None => job.run(),
        }
        if !ticket.is_null() {
            // SAFETY: optional out parameter.
            unsafe { ticket.write(next) };
        }
        return S_OK;
    }
    if !command.output.is_null() && !command.input.is_null() && let Some(convolver) = stream.convolver.as_mut() {
        // SAFETY: the title's input and output buffers each hold one block of the stream.
        let (input, output) = unsafe {
            (std::slice::from_raw_parts(command.input, samples), std::slice::from_raw_parts_mut(command.output, samples))
        };
        convolver.process(input, output, command.gains[0] * gain());
    } else if !command.output.is_null() {
        // SAFETY: the title's output buffer holds one block of the stream.
        unsafe { std::ptr::write_bytes(command.output, 0, samples) };
    }
    let status = &mut *stream.status;
    let next = status.submitted.wrapping_add(1);
    // SAFETY: the status block is read by title code on other threads.
    unsafe {
        std::ptr::write_volatile(&mut status.submitted, next);
        std::ptr::write_volatile(&mut status.result, S_OK);
        std::ptr::write_volatile(&mut status.completed, next);
    }
    if !ticket.is_null() {
        // SAFETY: optional out parameter.
        unsafe { ticket.write(next) };
    }
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convolution_stream_as_the_title_drives_it() {
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(
                base.as_mut_ptr().cast(),
                0x10_0000,
                24,
                0x80,
                1,
                &mut dsp
            ),
            S_OK
        );
        let ir = vec![0f32; 0x800];
        // Stereo convolution with option 2, as the title asks for.
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 2,
            frames: 0x400,
            channels: 2,
            ir_floats: 0x800,
            ir: ir.as_ptr(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
        let mut output = vec![1f32; 0x800];
        let input = vec![0.5f32; 0x800];
        let command = Command {
            gains: [1.0, 1.0],
            input: input.as_ptr(),
            output: output.as_mut_ptr(),
            reserved: 0,
        };
        let mut ticket = 0;
        assert_eq!(XDspSubmitCommand(stream, &command, &mut ticket), S_OK);
        // SAFETY: the stream's status block.
        let (completed, result) = unsafe { ((*status).completed, (*status).result) };
        assert_eq!((completed, result), (ticket, S_OK));
        assert!(output.iter().all(|&s| s == 0.0));
        assert_eq!(XDspDeactivate(stream), S_OK);

        // Mono streams refuse stereo options; transforms are mono only.
        let bad = StreamDesc {
            channels: 1,
            ..desc
        };
        assert_eq!(
            XDspActivate(dsp, &bad, &mut status, &mut stream),
            E_INVALIDARG
        );
        let transform = StreamDesc {
            kind: 2,
            options: 0,
            channels: 1,
            ir_floats: 0,
            ir: std::ptr::null(),
            ..desc
        };
        assert_eq!(
            XDspActivate(dsp, &transform, &mut status, &mut stream),
            S_OK
        );
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    #[test]
    fn a_mono_convolution_is_computed() {
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(XDspConnectWithMaximumStreamLimit(base.as_mut_ptr().cast(), 0x10_0000, 24, 0x80, 1, &mut dsp), S_OK);
        // a response of one sample, 0.5, two samples late
        let ir = convolve::layout(&[0.0, 0.0, 0.5]);
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 0,
            frames: 0x400,
            channels: 1,
            ir_floats: ir.len() as u32,
            ir: ir.as_ptr(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
        let input: Vec<f32> = (0..0x400).map(|i| (i % 7) as f32 / 7.0).collect();
        let mut output = vec![0f32; 0x400];
        let command = Command { gains: [1.0, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        let mut ticket = 0;
        assert_eq!(XDspSubmitCommand(stream, &command, &mut ticket), S_OK);
        for n in 2..0x400 {
            let want = input[n - 2] * 0.5 * gain();
            assert!((output[n] - want).abs() < 1e-4, "sample {n}: {} vs {want}", output[n]);
        }
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    /// A connection; its memory block is kept beside it.
    fn connect() -> (Vec<u8>, *mut Dsp) {
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(XDspConnectWithMaximumStreamLimit(base.as_mut_ptr().cast(), 0x10_0000, 24, 0x80, 1, &mut dsp), S_OK);
        (base, dsp)
    }

    /// A response of three blocks and a bit, in the hardware's layout.
    fn response() -> Vec<f32> {
        let samples: Vec<f32> = (0..2500).map(|i| ((i * 37 % 101) as f32 - 50.0) / 400.0 * (-(i as f32) / 900.0).exp()).collect();
        convolve::layout(&samples)
    }

    /// A mono convolution of 1024-frame blocks with `ir`, its commands
    /// completed inline or on the DSP's thread.
    fn mono_stream(dsp: *mut Dsp, ir: &[f32], on_worker: bool) -> (*const Status, *mut Stream) {
        let desc = StreamDesc { kind: CONVOLUTION, options: 0, frames: 0x400, channels: 1, ir_floats: ir.len() as u32, ir: ir.as_ptr() };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(activate(dsp, &desc, &mut status, &mut stream, on_worker), S_OK);
        // SAFETY: just activated.
        assert_eq!(unsafe { (*stream).worked.is_some() }, on_worker);
        (status, stream)
    }

    /// The status block's words: submitted, completed, result.
    fn words(status: *const Status) -> (u32, u32, HRESULT) {
        // SAFETY: a live stream's status block, written on other threads.
        unsafe {
            (
                std::ptr::read_volatile(&raw const (*status).submitted),
                std::ptr::read_volatile(&raw const (*status).completed),
                std::ptr::read_volatile(&raw const (*status).result),
            )
        }
    }

    /// Waits until the command with `ticket` has completed.
    fn wait_for(status: *const Status, ticket: u32) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while words(status).1 != ticket {
            assert!(std::time::Instant::now() < deadline, "ticket {ticket} did not complete");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // What the DSP's thread wrote before the ticket.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
    }

    fn bits(block: &[f32]) -> Vec<u32> {
        block.iter().map(|v| v.to_bits()).collect()
    }

    #[test]
    fn the_dsp_thread_gives_the_blocks_computed_inline() {
        let (_base, dsp) = connect();
        let ir = response();
        let (inline_status, inline) = mono_stream(dsp, &ir, false);
        let (worked_status, worked) = mono_stream(dsp, &ir, true);
        let sound = |seed: usize| -> Vec<f32> { (0..0x400).map(|i| (((i + seed) * 13 % 29) as f32 - 14.0) / 20.0).collect() };
        // As a title sends them: sound, a block without input, silence, one
        // without output, and sound again while the response still rings.
        let blocks: Vec<(Option<Vec<f32>>, bool)> = vec![
            (Some(sound(0)), true),
            (Some(sound(5)), true),
            (None, true),
            (Some(vec![0.0; 0x400]), true),
            (Some(sound(9)), false),
            (Some(sound(11)), true),
            (Some(vec![0.0; 0x400]), true),
            (Some(sound(3)), true),
        ];
        for (n, (input, with_output)) in blocks.iter().enumerate() {
            let mut outputs = [vec![f32::NAN; 0x400], vec![f32::NAN; 0x400]];
            let mut tickets = [0u32; 2];
            for (i, stream) in [inline, worked].into_iter().enumerate() {
                let command = Command {
                    gains: [0.75, 1.0],
                    input: input.as_ref().map_or(std::ptr::null(), |b| b.as_ptr()),
                    output: if *with_output { outputs[i].as_mut_ptr() } else { std::ptr::null_mut() },
                    reserved: 0,
                };
                assert_eq!(XDspSubmitCommand(stream, &command, &mut tickets[i]), S_OK);
            }
            wait_for(worked_status, tickets[1]);
            assert_eq!(tickets[0], tickets[1], "block {n}");
            assert_eq!(bits(&outputs[0]), bits(&outputs[1]), "block {n}");
            assert_eq!(words(inline_status), words(worked_status), "block {n}");
            assert_eq!(words(worked_status), (n as u32 + 1, n as u32 + 1, S_OK), "block {n}");
        }
        assert_eq!(XDspDeactivate(inline), S_OK);
        assert_eq!(XDspDeactivate(worked), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    #[test]
    fn a_command_on_the_dsp_thread_completes_after_its_block() {
        let (_base, dsp) = connect();
        let ir = response();
        let (_, reference) = mono_stream(dsp, &ir, false);
        let (status, stream) = mono_stream(dsp, &ir, true);
        let mut input: Vec<f32> = (0..0x400).map(|i| ((i * 7 % 23) as f32 - 11.0) / 16.0).collect();
        let mut want = vec![0f32; 0x400];
        let command = Command { gains: [1.0, 1.0], input: input.as_ptr(), output: want.as_mut_ptr(), reserved: 0 };
        assert_eq!(XDspSubmitCommand(reference, &command, &mut 0), S_OK);

        // SAFETY: a stream from `activate`.
        let worked = unsafe { (*stream).worked.clone() }.unwrap();
        // The DSP's thread waits for this before it computes the block.
        let held = worked.convolver.lock().unwrap();
        let mut output = vec![f32::NAN; 0x400];
        let command = Command { gains: [1.0, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        let mut ticket = 0;
        assert_eq!(XDspSubmitCommand(stream, &command, &mut ticket), S_OK);
        assert_eq!(ticket, 1);
        // The title may reuse its input buffer once the call returns.
        input.fill(9.0);
        std::thread::sleep(std::time::Duration::from_millis(50));
        // Submitted, not completed: nothing of the block is written yet.
        assert_eq!(words(status), (1, 0, S_OK));
        assert!(output.iter().all(|v| v.is_nan()));
        drop(held);
        wait_for(status, ticket);
        assert_eq!(bits(&output), bits(&want));
        assert_eq!(words(status), (1, 1, S_OK));
        assert_eq!(XDspDeactivate(reference), S_OK);
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    #[test]
    fn deactivation_waits_for_commands_on_the_dsp_thread() {
        let (_base, dsp) = connect();
        let ir = response();
        let (_, stream) = mono_stream(dsp, &ir, true);
        // SAFETY: a stream from `activate`.
        let worked = unsafe { (*stream).worked.clone() }.unwrap();
        let held = worked.convolver.lock().unwrap();
        let input = vec![0.25f32; 0x400];
        let mut output = vec![f32::NAN; 0x400];
        let command = Command { gains: [1.0, 1.0], input: input.as_ptr(), output: output.as_mut_ptr(), reserved: 0 };
        assert_eq!(XDspSubmitCommand(stream, &command, &mut 0), S_OK);
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let deactivating = {
            let (done, stream) = (Arc::clone(&done), stream as usize);
            std::thread::spawn(move || {
                let result = XDspDeactivate(stream as *mut Stream);
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                result
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "deactivated with a command in the air");
        drop(held);
        assert_eq!(deactivating.join().unwrap(), S_OK);
        assert!(output.iter().all(|v| v.is_finite()));
        assert_eq!(*worked.left.lock().unwrap(), 0);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }
}
