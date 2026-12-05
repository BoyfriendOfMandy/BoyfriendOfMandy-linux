//! The settings menu (F1) in the new look: this project's name over it, its settings in short
//! sections in our own words, and our name, build and author under it. Pure: `menu.rs` keeps
//! the settings themselves (`ITEMS`: their variables, values and which apply at once) and the
//! keys, and builds a [`View`] of its state for [`lines`]; the classic style keeps the old menu.

use super::look::{Tone, fit};

/// This project's name, as the menu's and the detailed layout's headers give it.
pub(crate) const NAME: &str = "VIctory Linux \u{b7} NVIDIA";
/// Its author, under the menu's footer.
pub(crate) const BY: &str = "by BoyfriendOfMandy";

/// Characters in a line of the menu's box, and the lines of it: the header, the hint, a blank,
/// [`ROWS`] lines of the list, a blank, three lines on the line picked, the note, the footer and
/// the author.
pub(crate) const COLUMNS: u32 = 64;
pub(crate) const ROWS: usize = 20;
pub(crate) const LINES: u32 = ROWS as u32 + 10;
/// The widest setting's name and value, in characters.
pub(crate) const LABEL_COLUMNS: usize = 30;
pub(crate) const VALUE_COLUMNS: usize = 20;

/// A setting as the menu names it: its variable (one of `menu.rs`'s `ITEMS`), its name, and each
/// of its values with the name shown for it, in the order `ITEMS` gives them.
pub(crate) struct Setting {
    pub(crate) var: &'static str,
    pub(crate) label: &'static str,
    pub(crate) values: &'static [(&'static str, &'static str)],
}

/// A section of the menu: its heading and its settings, in the order they are shown and stepped
/// through with Up and Down.
pub(crate) struct Section {
    pub(crate) heading: &'static str,
    pub(crate) settings: &'static [Setting],
}

const OFF_ON: &[(&str, &str)] = &[("", "Off"), ("1", "On")];
const ON_OFF: &[(&str, &str)] = &[("1", "On"), ("", "Off")];
const STAGES: &[(&str, &str)] = &[("2", "2"), ("1", "1"), ("0", "0, off")];

/// The menu's settings, every one of `ITEMS` once (`menu.rs` tests it).
#[rustfmt::skip]
pub(crate) const SECTIONS: &[Section] = &[
    Section { heading: "On screen", settings: &[
        Setting { var: "VICTORY_ADVISOR", label: "Frame rate advice (F2)", values: &[("0", "Hidden"), ("1", "Shown")] },
        Setting { var: "VICTORY_FPS_LINE", label: "Frame rate box (F3)", values: &[("1", "Shown"), ("0", "Hidden")] },
        Setting { var: "VICTORY_PANEL", label: "Detailed stats (F3)", values: &[("0", "Hidden"), ("1", "Shown")] },
    ] },
    Section { heading: "Upscaling and frame generation", settings: &[
        Setting { var: "VICTORY_MENU_DLSS", label: "DLSS upscaling", values: &[("quality", "Quality"), ("balanced", "Balanced"), ("performance", "Performance"), ("ultraperformance", "Ultra performance"), ("dlaa", "DLAA, full size"), ("off", "Off")] },
        Setting { var: "VICTORY_DLSS_PRESET", label: "DLSS model", values: &[("", "Driver's choice"), ("k", "Preset K"), ("j", "Preset J"), ("m", "Preset M"), ("l", "Preset L")] },
        Setting { var: "VICTORY_MENU_FRAMEGEN", label: "Frame generation", values: &[("0", "Off"), ("2", "2\u{d7}"), ("3", "3\u{d7}"), ("4", "4\u{d7}"), ("5", "5\u{d7}"), ("6", "6\u{d7}, the most")] },
        Setting { var: "VICTORY_MENU_FG_TYPE", label: "Frame generation by", values: &[("auto", "Best available"), ("dlss", "DLSS"), ("fsr", "FSR 3, older cards")] },
        Setting { var: "VICTORY_MFG_UNLOCKER", label: "MFG Unlocker mod (RTX 20/30)", values: OFF_ON },
    ] },
    Section { heading: "Frame rate", settings: &[
        Setting { var: "VICTORY_MENU_FPS", label: "Frame rate cap", values: &[("1000", "None"), ("120", "120"), ("60", "60"), ("30", "30, the game's own")] },
    ] },
    Section { heading: "Display", settings: &[
        Setting { var: "VICTORY_MENU_CONSOLE", label: "Console profile", values: &[("series-x", "Series X"), ("series-s", "Series S, faster")] },
        Setting { var: "VICTORY_MENU_RES", label: "Picture size (Series X)", values: &[("1440", "2560\u{d7}1440"), ("1080to1440", "1080p up to 1440p"), ("4k", "3840\u{d7}2160")] },
        Setting { var: "VICTORY_MENU_S_RES", label: "Picture size (Series S)", values: &[("1080", "1920\u{d7}1080, DLAA"), ("720", "1280\u{d7}720, the game's"), ("626", "1113\u{d7}626"), ("540", "960\u{d7}540"), ("360", "640\u{d7}360, fastest")] },
        Setting { var: "VICTORY_FULLSCREEN", label: "Borderless fullscreen", values: OFF_ON },
    ] },
    Section { heading: "Controls", settings: &[
        Setting { var: "VICTORY_MNK", label: "Mouse and keyboard", values: OFF_ON },
        Setting { var: "VICTORY_MENU_KEY_BINDINGS", label: "Key bindings", values: &[("", "Enter to edit")] },
        Setting { var: "VICTORY_MOUSE_CAPTURE", label: "Keep the mouse in the window", values: OFF_ON },
        Setting { var: "VICTORY_IME_ENGLISH", label: "English keyboard layout", values: OFF_ON },
    ] },
    Section { heading: "Lighting and effects", settings: &[
        Setting { var: "VICTORY_BVH_BUILDER", label: "Ray tracing", values: OFF_ON },
        Setting { var: "VICTORY_AMBIENT", label: "Light estimate", values: &[("0.8", "0.8"), ("1", "1"), ("0.5", "0.5"), ("", "Off")] },
        Setting { var: "VICTORY_PROBE_NEUTRAL", label: "Neutral probe light", values: &[("0.3", "On"), ("0", "Off")] },
        Setting { var: "VICTORY_AMBIENT_SPECULAR", label: "Reflection estimate", values: ON_OFF },
        Setting { var: "VICTORY_AMBIENT_AIR", label: "Fog limit", values: &[("1.5", "1.5"), ("1", "1"), ("2", "2"), ("", "None")] },
        Setting { var: "VICTORY_WATER_LIGHT", label: "Water lighting", values: &[("", "On"), ("0", "Off")] },
        Setting { var: "VICTORY_LEAVE_OUT", label: "Face relocation, heat haze", values: &[("02384a60fda6f2d0,731a39171b568298", "Left out"), ("", "Run, slower, smears")] },
    ] },
    Section { heading: "Advanced", settings: &[
        Setting { var: "VICTORY_EARLY_DEPTH", label: "Early depth test", values: ON_OFF },
        Setting { var: "VICTORY_WC_NO_BACK", label: "Skip large copy-backs", values: ON_OFF },
        Setting { var: "VICTORY_SOFT_VIEWS", label: "Soft views (no cut freezes)", values: &[("copies", "On"), ("", "Off")] },
        Setting { var: "VICTORY_TEXTURE_NO_WAIT", label: "Don't wait for textures", values: ON_OFF },
        Setting { var: "VICTORY_RELAY", label: "Relay (speed, triangles)", values: STAGES },
        Setting { var: "VICTORY_CARD_STEPS", label: "Card steps", values: STAGES },
        Setting { var: "VICTORY_PLACED_FILLS", label: "Constants after placed copies", values: OFF_ON },
        Setting { var: "VICTORY_INDIRECT_BATCH", label: "Indirect batching", values: STAGES },
        Setting { var: "VICTORY_CARD_BUFFERS_MIN_KB", label: "Card compares from (KB)", values: &[("64", "64"), ("1024", "1024")] },
        Setting { var: "VICTORY_PORT_CONSTANTS", label: "Constants heap in place", values: OFF_ON },
        Setting { var: "VICTORY_THIN", label: "Thin lists", values: ON_OFF },
        Setting { var: "VICTORY_JOIN_PARTS", label: "Join parts", values: &[("8", "8"), ("", "1, off")] },
        Setting { var: "VICTORY_ASYNC_SUBMIT", label: "Async submit (FG, no thin)", values: OFF_ON },
    ] },
];

/// The heading of the lines after the settings, and their names (`menu.rs`'s `ACTIONS`, in order).
pub(crate) const ACTIONS_HEADING: &str = "Actions";
pub(crate) const ACTIONS: [&str; 7] = [
    "Save and restart now",
    "Save for the next start",
    "Preload shaders (restarts the game)",
    "Reset all to the play defaults",
    "Export my save (to Saves)",
    "Import a save (from Saves)",
    "Close",
];

/// The settings' header and hint, and what the note line says when nothing just happened.
pub(crate) const SETTINGS: &str = "Settings";
pub(crate) const HINT: &str = "\u{2191}\u{2193} choose   \u{2190}\u{2192} change   Enter runs it   F1 or Esc closes";
pub(crate) const LEGEND: &str = "\u{2022} changed: applies at the next start, or at once if live";

/// What is said of the line picked (`menu.rs`'s `ABOUT_...`, the same things in our words).
pub(crate) const ABOUT_PRELOAD: [&str; 3] = [
    "Builds every shader ahead of play, then starts the game again.",
    "It takes a while, perhaps a long time on slower hardware.",
    "A later update of this build may want a new preload.",
];
pub(crate) const ABOUT_EXPORT: [&str; 3] = [
    "Zips your save into Saves, in the folder of the game's exe.",
    "Send that zip to share it.",
    "Your own save stays as it is; game settings are left out.",
];
pub(crate) const ABOUT_IMPORT: [&str; 3] = [
    "Put a save zip into Saves, in the folder of the game's exe,",
    "then press Enter here and pick it from the list.",
    "Your game settings are kept.",
];
pub(crate) const ABOUT_MFG: [&str; 3] = [
    "Someone else's mod: DLSS frame generation on RTX 20 and 30.",
    "On: downloaded from its GitHub at the next start, then run.",
    "NVIDIA does not support it. If the game fails, turn it off.",
];
pub(crate) const ABOUT_NO_DLSS: [&str; 3] = [
    "NVIDIA's DLSS files are not on this PC yet. They are fetched",
    "from NVIDIA on GitHub at the next start (about 70 MB, once).",
    "Save and restart now does it.",
];
pub(crate) const ABOUT_FRAMEGEN_RESTART: [&str; 3] = [
    "This run started without frame generation, so turning it on",
    "takes a restart: Save and restart now does it. After that it",
    "changes, or turns off, while you play.",
];
pub(crate) const ABOUT_S_RES: [&str; 3] = [
    "The size the game renders at; the picture stays 1920\u{d7}1080.",
    "Sizes other than 720 need DLSS and set its mode: 1080 DLAA,",
    "720 quality, 626 balanced, 540 performance, 360 ultra perf.",
];

/// The list IMPORT SAVE opens.
pub(crate) const PICK_TITLE: &str = "Import a save";
pub(crate) const PICK_HELP: &str = "\u{2191}\u{2193} choose   Enter twice imports it   Esc goes back";
pub(crate) const PICK_NONE: &str = "No saves yet: put a save zip into Saves in the game folder";
pub(crate) const BACK: &str = "Back to the settings";
pub(crate) const ABOUT_PICK: [&str; 3] = [
    "The save zips in Saves, in the game's folder, newest first.",
    "Enter twice: the game restarts with the save picked.",
    "Your old save is zipped into Saves first, so it is kept.",
];

/// The list KEY BINDINGS opens, and its lines' names (`menu.rs`'s `binds::ROWS`, in order).
pub(crate) const BINDS_TITLE: &str = "Key bindings";
pub(crate) const BINDS_HELP: &str = "\u{2191}\u{2193} choose   Enter, then a key or mouse button   Esc goes back";
pub(crate) const ABOUT_BINDS: [&str; 3] = [
    "The key or mouse button you press replaces the line's keys.",
    "Esc cancels. \u{2190}\u{2192} change the mouse sensitivity.",
    "Saved to bindings.ini and used at once.",
];
pub(crate) const BIND_LABELS: [&str; 21] = [
    "Move forward",
    "Move back",
    "Move left",
    "Move right",
    "RT (shoot, accelerate)",
    "LT (aim, brake)",
    "A (confirm)",
    "B (back)",
    "X",
    "Y (in or out of a car)",
    "LB",
    "RB",
    "Left stick click",
    "Right stick click",
    "Menu",
    "View",
    "D-pad up",
    "D-pad down",
    "D-pad left",
    "D-pad right",
    "Mouse sensitivity",
];

/// A line of the menu's list: a section's heading, or a line that can be picked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Entry {
    Heading(&'static str),
    Row {
        label: String,
        /// What it is set to: between ‹ and › when Left and Right change it (`arrows`).
        value: Option<String>,
        arrows: bool,
        /// Changed since the start, and applied at once.
        changed: bool,
        live: bool,
        picked: bool,
    },
}

/// What the menu shows now: the header's title, the hint, the list, what is said of the line
/// picked, the note (what just happened, as the menu keeps it, in capitals; none: `legend`),
/// and the build.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub(crate) title: &'static str,
    pub(crate) hint: &'static str,
    pub(crate) entries: Vec<Entry>,
    pub(crate) about: [&'static str; 3],
    pub(crate) note: Option<String>,
    pub(crate) legend: String,
    pub(crate) build: String,
}

/// A line of the list as text: the change mark, the name, the value, and LIVE's place at the end.
fn row(label: &str, value: Option<&str>, arrows: bool, changed: bool, live: bool) -> String {
    let mark = if changed { '\u{2022}' } else { ' ' };
    let mut line = match value {
        Some(value) => {
            let label = fit(label, LABEL_COLUMNS);
            let value = if arrows { format!("\u{2039} {} \u{203a}", fit(value, VALUE_COLUMNS)) } else { fit(value, VALUE_COLUMNS + 4) };
            format!("{mark} {label:<LABEL_COLUMNS$} {value}")
        }
        None => format!("{mark} {}", fit(label, COLUMNS as usize - 2)),
    };
    if live {
        let end = COLUMNS as usize - "live".len();
        let shown = line.chars().count();
        line.extend(std::iter::repeat_n(' ', end.saturating_sub(shown).max(1)));
        line.push_str("live");
    }
    fit(&line, COLUMNS as usize)
}

/// The menu's lines and their tones: [`LINES`] of them, each at most [`COLUMNS`] characters.
pub(crate) fn lines(view: &View) -> Vec<(String, Tone)> {
    let width = COLUMNS as usize;
    let header = format!("{NAME}{:>w$}", view.title, w = width - NAME.chars().count());
    let mut out = vec![(fit(&header, width), Tone::Header), (fit(view.hint, width), Tone::Quiet), (String::new(), Tone::Plain)];
    // The list, as many lines of it as fit, the line picked in the middle where it can be.
    let picked = view.entries.iter().position(|e| matches!(e, Entry::Row { picked: true, .. })).unwrap_or(0);
    let total = view.entries.len();
    let first = picked.saturating_sub(ROWS / 2).min(total.saturating_sub(ROWS));
    for entry in &view.entries[first..(first + ROWS).min(total)] {
        out.push(match entry {
            Entry::Heading(heading) => (fit(heading, width), Tone::Section),
            Entry::Row { label, value, arrows, changed, live, picked } => {
                let tone = if *picked { Tone::Picked } else { Tone::Plain };
                (row(label, value.as_deref(), *arrows, *changed, *live), tone)
            }
        });
    }
    out.resize(3 + ROWS, (String::new(), Tone::Plain));
    out.push((String::new(), Tone::Plain));
    out.extend(view.about.iter().map(|l| (fit(l, width), Tone::About)));
    out.push(match &view.note {
        Some(note) => (fit(&super::words::sentence_case(note), width), Tone::Note),
        None => (fit(&view.legend, width), Tone::Quiet),
    });
    out.push((fit(&format!("{NAME} \u{b7} build {}", view.build), width), Tone::Quiet));
    out.push((BY.to_owned(), Tone::Credit));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::typeface::index;

    fn view(entries: Vec<Entry>, note: Option<&str>) -> View {
        View {
            title: SETTINGS,
            hint: HINT,
            entries,
            about: ABOUT_PRELOAD,
            note: note.map(str::to_owned),
            legend: LEGEND.to_owned(),
            build: "v2026.12.05-12".to_owned(),
        }
    }

    fn all_rows(picked: usize) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut n = 0;
        for section in SECTIONS {
            entries.push(Entry::Heading(section.heading));
            for s in section.settings {
                entries.push(Entry::Row { label: s.label.to_owned(), value: Some(s.values[0].1.to_owned()), arrows: true, changed: n % 3 == 0, live: n % 4 == 0, picked: n == picked });
                n += 1;
            }
        }
        entries.push(Entry::Heading(ACTIONS_HEADING));
        for a in ACTIONS {
            entries.push(Entry::Row { label: a.to_owned(), value: None, arrows: false, changed: false, live: false, picked: n == picked });
            n += 1;
        }
        entries
    }

    /// Every name and value fits its column, is written in sentence case (no word of three
    /// letters or more in capitals but abbreviations), and has its letters in the typeface.
    #[test]
    fn the_words_fit_and_read_as_sentences() {
        let abbreviations = ["DLSS", "DLAA", "MFG", "RTX", "FSR", "KB", "FG"];
        let mut texts: Vec<&str> = vec![NAME, BY, SETTINGS, HINT, LEGEND, ACTIONS_HEADING, PICK_TITLE, PICK_HELP, PICK_NONE, BACK, BINDS_TITLE, BINDS_HELP];
        for section in SECTIONS {
            texts.push(section.heading);
            for s in section.settings {
                assert!(s.label.chars().count() <= LABEL_COLUMNS, "{}", s.label);
                texts.push(s.label);
                for (_, name) in s.values {
                    assert!(name.chars().count() <= VALUE_COLUMNS, "{name}");
                    texts.push(name);
                }
            }
        }
        texts.extend(ACTIONS);
        texts.extend(BIND_LABELS);
        for about in [ABOUT_PRELOAD, ABOUT_EXPORT, ABOUT_IMPORT, ABOUT_MFG, ABOUT_NO_DLSS, ABOUT_FRAMEGEN_RESTART, ABOUT_S_RES, ABOUT_PICK, ABOUT_BINDS] {
            texts.extend(about);
        }
        for text in texts {
            assert!(text.chars().count() <= COLUMNS as usize, "{text}");
            assert!(text.chars().all(|c| index(c).is_some()), "{text}");
            for word in text.split(|c: char| !c.is_ascii_alphanumeric()) {
                let capitals = word.len() >= 3 && word.chars().all(|c| c.is_ascii_uppercase());
                assert!(!capitals || abbreviations.contains(&word) || word == "NVIDIA", "{word} in {text}");
            }
        }
        // Nothing names another project's repository.
        for text in [NAME, BY] {
            assert!(!text.to_ascii_lowercase().contains("github"), "{text}");
        }
    }

    /// The box has its lines whatever is picked: the header with our name, the list with the
    /// line picked in it, our name and build, and the author last.
    #[test]
    fn the_menu_has_its_lines_wherever_the_pick_is() {
        let rows = SECTIONS.iter().map(|s| s.settings.len()).sum::<usize>() + ACTIONS.len();
        for picked in 0..rows {
            let lines = lines(&view(all_rows(picked), None));
            assert_eq!(lines.len(), LINES as usize);
            assert!(lines[0].0.starts_with(NAME) && lines[0].0.ends_with(SETTINGS), "{:?}", lines[0]);
            assert_eq!(lines[0].1, Tone::Header);
            assert_eq!(lines.iter().filter(|l| l.1 == Tone::Picked).count(), 1, "{picked}");
            let n = lines.len();
            assert_eq!(lines[n - 1], (BY.to_owned(), Tone::Credit));
            assert!(lines[n - 2].0.starts_with(NAME) && lines[n - 2].0.ends_with("v2026.12.05-12"), "{:?}", lines[n - 2]);
            assert_eq!(lines[n - 3], (LEGEND.to_owned(), Tone::Quiet));
            assert_eq!(&lines[n - 6..n - 3].iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), &ABOUT_PRELOAD);
            for (line, _) in &lines {
                assert!(line.chars().count() <= COLUMNS as usize, "{line}");
                assert!(line.chars().all(|c| index(c).is_some()), "{line}");
            }
        }
        // A note says what just happened, in sentences.
        let lines = lines(&view(all_rows(0), Some("SAVED. ON NOW")));
        assert_eq!(lines[LINES as usize - 3], ("Saved. On now".to_owned(), Tone::Note));
    }

    #[test]
    fn a_line_shows_its_change_its_value_and_live() {
        assert_eq!(row("Frame generation", Some("4\u{d7}"), true, true, true), format!("\u{2022} {:<30} \u{2039} 4\u{d7} \u{203a}{}live", "Frame generation", " ".repeat(64 - 4 - 39)));
        assert_eq!(row("Close", None, false, false, false), "  Close");
        let long = row("A very long name of a setting that goes on", Some("a very long value that goes on"), true, false, true);
        assert_eq!(long.chars().count(), 64, "{long}");
        assert!(long.ends_with(" live"), "{long}");
        assert_eq!(row("Move forward", Some("W"), false, false, false), format!("  {:<30} W", "Move forward"));
    }
}
