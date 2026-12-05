//! The stats panel's ten lines as they have always been (`VICTORY_OVERLAY_STYLE=classic`, and the
//! numbers every look shows): what was `text` in `panel.rs`, now from a [`Reading`].

/// What the stats panel reads, twice a second, every number as the panel gives it.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Reading {
    /// Frames a second and a frame's time over the last half second, and the longest frame, ms.
    pub(crate) fps: f64,
    pub(crate) ms: f64,
    pub(crate) worst: f64,
    /// "SERIES S" or "SERIES X", and the build's name.
    pub(crate) console: &'static str,
    pub(crate) build: &'static str,
    /// What DLSS upscaled in the last two seconds: its mode, the scene's size, the output's and
    /// the preset's letter; else the picture's size.
    pub(crate) dlss: Option<(&'static str, [u32; 2], [u32; 2], Option<char>)>,
    pub(crate) output: (u32, u32),
    /// Frames shown for each one rendered, and whether ray tracing is on.
    pub(crate) shown_per_frame: u32,
    pub(crate) rays: bool,
    /// A frame's time less the card's idle time (queued, not busy: with submissions sent ahead
    /// the card always has some), and the submitting thread's wait for the card, in ms.
    pub(crate) queued_ms: f64,
    pub(crate) waits_ms: f64,
    /// Draws a frame, and draws a frame dropped.
    pub(crate) draws: f64,
    pub(crate) dropped: f64,
    /// GB: committed memory; the card's budget, its memory in use, and the shared memory in use.
    pub(crate) ram: f64,
    pub(crate) budget: f64,
    pub(crate) vram: f64,
    pub(crate) shared: f64,
}

/// The frame generation line: `per` frames shown for each one rendered.
pub(crate) fn generated(fps: f64, per: u32) -> String {
    match per {
        0 | 1 => "FRAME GEN OFF".to_owned(),
        per => format!("FRAME GEN {per}X  SHOWN {:.1} FPS", fps * f64::from(per)),
    }
}

/// The upscaling line: DLSS's mode and preset, or that the title's own upscaling runs.
pub(crate) fn upscaler(dlss: Option<(&str, Option<char>)>) -> String {
    match dlss {
        Some((mode, Some(preset))) => format!("DLSS {mode}  PRESET {preset}").to_uppercase(),
        Some((mode, None)) => format!("DLSS {mode}").to_uppercase(),
        None => "DLSS OFF  THE TITLE UPSCALES".to_owned(),
    }
}

/// The panel's ten lines.
pub(crate) fn lines(r: &Reading) -> Vec<String> {
    let size = |[w, h]: [u32; 2]| format!("{w}X{h}");
    let picture = match r.dlss {
        Some((_, scene, out, _)) => format!("SCENE {}  OUTPUT {}", size(scene), size(out)),
        None => format!("OUTPUT {}", size([r.output.0, r.output.1])),
    };
    let rays = if r.rays { "RAY TRACING ON" } else { "RAY TRACING OFF" };
    let (fps, ms, worst) = (r.fps, r.ms, r.worst);
    vec![
        format!("FPS {fps:.1}  FRAME {ms:.1} MS  LONGEST {worst:.0}"),
        format!("{}  BUILD {}", r.console, r.build).to_uppercase(),
        picture,
        upscaler(r.dlss.map(|(mode, _, _, preset)| (mode, preset))),
        generated(fps, r.shown_per_frame),
        rays.to_owned(),
        // (Queued, not busy: with submissions sent ahead the card always has some, whether it computes or not.)
        format!("GPU QUEUED {:.1} MS  WAITS FOR GPU {:.1}", r.queued_ms, r.waits_ms),
        format!("DRAWS {:.0}  DROPPED {:.0}", r.draws, r.dropped),
        format!("RAM {:.1} GB", r.ram),
        format!("VRAM {:.1}/{:.1} GB  SHARED {:.1}", r.vram, r.budget, r.shared),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters in a line of the classic panel (`panel.rs`).
    const COLUMNS: u32 = 40;

    /// The frame generation line fits the box and says what is shown.
    #[test]
    fn generated_frames_are_told() {
        assert_eq!(generated(27.5, 1), "FRAME GEN OFF");
        assert_eq!(generated(27.5, 6), "FRAME GEN 6X  SHOWN 165.0 FPS");
        assert!(generated(999.9, 6).len() <= COLUMNS as usize);
    }

    /// The upscaling line names DLSS's mode and preset, and fits the box.
    #[test]
    fn the_upscaler_is_told() {
        assert_eq!(upscaler(Some(("quality", Some('K')))), "DLSS QUALITY  PRESET K");
        assert_eq!(upscaler(Some(("ultra performance", None))), "DLSS ULTRA PERFORMANCE");
        assert_eq!(upscaler(None), "DLSS OFF  THE TITLE UPSCALES");
        assert!(upscaler(Some(("ultra performance", Some('M')))).len() <= COLUMNS as usize);
    }

    /// The ten lines, word for word as `panel.rs`'s `text` wrote them before the new look.
    #[test]
    fn the_lines_are_the_panels_as_they_were() {
        let r = Reading {
            fps: 1e3 / 36.4,
            ms: 36.4,
            worst: 81.6,
            console: "SERIES X",
            build: "v2026.11.28.03-290",
            dlss: Some(("ultra performance", [1280, 720], [3840, 2160], Some('K'))),
            output: (3840, 2160),
            shown_per_frame: 4,
            rays: false,
            queued_ms: 36.4 - 0.3,
            waits_ms: 12.04,
            draws: 4213.4,
            dropped: 0.4,
            ram: 9.449,
            budget: 11.2,
            vram: 7.91,
            shared: 0.44,
        };
        assert_eq!(
            lines(&r),
            [
                "FPS 27.5  FRAME 36.4 MS  LONGEST 82",
                "SERIES X  BUILD V2026.11.28.03-290",
                "SCENE 1280X720  OUTPUT 3840X2160",
                "DLSS ULTRA PERFORMANCE  PRESET K",
                "FRAME GEN 4X  SHOWN 109.9 FPS",
                "RAY TRACING OFF",
                "GPU QUEUED 36.1 MS  WAITS FOR GPU 12.0",
                "DRAWS 4213  DROPPED 0",
                "RAM 9.4 GB",
                "VRAM 7.9/11.2 GB  SHARED 0.4",
            ]
        );
        let plain = Reading { dlss: None, shown_per_frame: 1, rays: true, ..r };
        let l = lines(&plain);
        assert_eq!((l[2].as_str(), l[3].as_str(), l[4].as_str(), l[5].as_str()), ("OUTPUT 3840X2160", "DLSS OFF  THE TITLE UPSCALES", "FRAME GEN OFF", "RAY TRACING ON"));
    }
}
