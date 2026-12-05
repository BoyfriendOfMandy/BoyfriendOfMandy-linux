//! Lines written in capitals (for the old dot letters, which had no others) as sentences: the
//! advisor's (F2), the start's notice and the settings menu's notes, in the new look. The words
//! and their meaning stay as they are; only their case changes.

/// Words kept in capitals: abbreviations, units written so, and the names that are.
const CAPITALS: &[&str] = &[
    "AMD", "API", "CPU", "DLAA", "DLL", "DLSS", "FG", "FSR", "GB", "GPU", "GTX", "HAGS", "HDR", "ID", "KB", "LB", "LS", "LT", "MB", "MFG", "NVIDIA",
    "OK", "PC", "RAM", "RB", "RS", "RT", "RTX", "SDK", "USB", "VRAM",
];

/// Words with capitals of their own inside.
const NAMES: &[(&str, &str)] = &[
    ("DLLS", "DLLs"),
    ("FIDELITYFX", "FidelityFX"),
    ("GEFORCE", "GeForce"),
    ("GITHUB", "GitHub"),
    ("INTEL", "Intel"),
    ("RADEON", "Radeon"),
    ("SERIES", "Series"),
    ("STREAMLINE", "Streamline"),
    ("WINDOWS", "Windows"),
];

/// The words that follow the letter A when it is the article (PRESS A KEY), not the pad's button
/// (PRESS A AT THE TITLE SCREEN).
const AFTER_THE_ARTICLE: &[&str] = &["KEY", "MOUSE", "BUTTON", "SAVE", "NEW", "LATER", "LOWER", "ONE"];

/// `line` as a sentence: small letters, but a capital to begin it and each sentence after a full
/// stop, abbreviations and names as they are written ([`CAPITALS`], [`NAMES`]), function keys
/// (F1), single letters (keys, the console's X and S) and the switches' names (VICTORY_...) as
/// they are. A line already in small letters is left as it is.
pub(crate) fn sentence_case(line: &str) -> String {
    if line.chars().any(|c| c.is_ascii_lowercase()) {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len());
    // The words, with what lies between them.
    let mut pieces: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut in_word = None;
    for (i, c) in line.char_indices() {
        let is = word(c);
        if in_word != Some(is) {
            if i > start {
                pieces.push((in_word == Some(true), &line[start..i]));
            }
            start = i;
            in_word = Some(is);
        }
    }
    if start < line.len() {
        pieces.push((in_word == Some(true), &line[start..]));
    }
    let words: Vec<&str> = pieces.iter().filter(|p| p.0).map(|p| p.1).collect();
    let mut index = 0usize;
    // A sentence begins at the line's start and after a full stop, question or exclamation mark
    // and a space.
    let mut begins = true;
    for (is_word, text) in &pieces {
        if !is_word {
            out.push_str(text);
            if text.contains(['.', '?', '!']) && text.ends_with(' ') {
                begins = true;
            }
            continue;
        }
        let before = index.checked_sub(1).map(|i| words[i]);
        let after = words.get(index + 1).copied();
        index += 1;
        let small = cased(text, before, after);
        if begins && small.starts_with(|c: char| c.is_ascii_lowercase()) {
            let mut letters = small.chars();
            out.extend(letters.next().map(|c| c.to_ascii_uppercase()));
            out.extend(letters);
        } else {
            out.push_str(&small);
        }
        begins = false;
    }
    out
}

/// One word in its case, `before` and `after` the words beside it.
fn cased(word: &str, before: Option<&str>, after: Option<&str>) -> String {
    if CAPITALS.contains(&word) || word.contains('_') {
        return word.to_owned();
    }
    if let Some((_, name)) = NAMES.iter().find(|(upper, _)| *upper == word) {
        return (*name).to_owned();
    }
    let function_key = word.len() <= 3 && word.starts_with('F') && word[1..].chars().all(|c| c.is_ascii_digit()) && word.len() > 1;
    if function_key {
        return word.to_owned();
    }
    if word == "A" {
        let button = before == Some("PRESS") && !after.is_some_and(|a| AFTER_THE_ARTICLE.contains(&a));
        return if button { "A" } else { "a" }.to_owned();
    }
    if word.len() == 1 && word.chars().all(|c| c.is_ascii_uppercase()) {
        return word.to_owned();
    }
    word.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitals_become_sentences() {
        let cases = [
            ("24 FPS  (41.3 MS PER FRAME)", "24 fps  (41.3 ms per frame)"),
            ("LIMIT: YOUR GPU (THE CPU WAITS 18 OF EVERY 41 MS FOR IT)", "Limit: your GPU (the CPU waits 18 of every 41 ms for it)"),
            ("  TRY: TURN OFF RAY TRACING IN F1, OR PICK A LOWER DLSS MODE", "  Try: turn off ray tracing in F1, or pick a lower DLSS mode"),
            ("ALSO: VIDEO MEMORY IS FULL (10.9 OF 11.2 GB)", "Also: video memory is full (10.9 of 11.2 GB)"),
            ("NOTE: 3 DRAWS SKIPPED, THEIR SHADERS CANNOT BE CONVERTED YET", "Note: 3 draws skipped, their shaders cannot be converted yet"),
            ("  TRY: NOTHING ON YOUR SIDE. A LATER BUILD FIXES THESE", "  Try: nothing on your side. A later build fixes these"),
            ("LIMIT: YOUR CPU (IT WAITS 1.0 OF EVERY 50 MS FOR THE GPU)", "Limit: your CPU (it waits 1.0 of every 50 ms for the GPU)"),
            ("LOADS INTO THE GAME (PRESS A AT THE TITLE SCREEN)", "Loads into the game (press A at the title screen)"),
            ("FIRST START OF THIS VERSION: A ONE-TIME WARM-UP", "First start of this version: a one-time warm-up"),
            ("PRESS A KEY OR MOUSE BUTTON: MOVE FORWARD", "Press a key or mouse button: move forward"),
            ("SAVED. APPLIES WHEN VICTORY.EXE STARTS THE GAME", "Saved. Applies when victory.exe starts the game"),
            ("NVIDIA DLSS FILES NOT FOUND (VICTORY_STREAMLINE_DIR)", "NVIDIA DLSS files not found (VICTORY_STREAMLINE_DIR)"),
            ("FRAME GEN: DLSS, SUPPORTED HERE (F1 MENU: 2X-6X)", "Frame gen: DLSS, supported here (F1 menu: 2x-6x)"),
            ("MORE THAN 2X NEEDS AN RTX 50 CARD", "More than 2x needs an RTX 50 card"),
            ("(AMD FIDELITYFX DLLS, VICTORY_FIDELITYFX_DIR)", "(AMD FidelityFX DLLs, VICTORY_FIDELITYFX_DIR)"),
            ("GPU: NVIDIA GEFORCE RTX 5070", "GPU: NVIDIA GeForce RTX 5070"),
            ("SERIES X  BUILD V2026.11.28.03-290", "Series X  build v2026.11.28.03-290"),
            ("MOVE FORWARD: W", "Move forward: W"),
            ("COULD NOT SAVE BINDINGS.INI", "Could not save bindings.ini"),
            ("", ""),
            ("Already written", "Already written"),
        ];
        for (capitals, sentence) in cases {
            assert_eq!(sentence_case(capitals), sentence, "{capitals}");
        }
    }

    /// The words are the same, letter for letter but for their case.
    #[test]
    fn only_the_case_changes() {
        for line in ["THE GAME IS DOING. KEEP IT ON: F2, OR F1 > WHAT LIMITS FPS (F2)", "RTX 20/30: MFG UNLOCKER (MOD)", "1080 2X? YES! NO."] {
            let out = sentence_case(line);
            assert_eq!(out.to_ascii_uppercase(), line.to_ascii_uppercase(), "{line}");
            assert_eq!(out.len(), line.len());
        }
    }
}
