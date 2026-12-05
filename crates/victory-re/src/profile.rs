//! The sampling profiler's file (`VICTORY_PROFILE`, victory-loader's `profile.rs`) and what is read off it:
//! whose code each frame is in, the threads' groups, and the summary `victory re profile` prints. Section 6 of the
//! report ("The title's own frame thread") reads the file through the same functions.
//!
//! A thread's name is read only to put the thread in a group (`threads.py`'s rules, after a local thread-groups
//! file's); nothing here prints one, nor a path, and the title is only ever "title".

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// One thread of a profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    pub id: u64,
    /// Where it started, as a frame.
    pub start: String,
    /// Its processor time in the window, from when the profiler first saw it.
    pub cpu_ms: u64,
    /// The rounds it was sampled in.
    pub samples: u64,
    /// For its group only: never printed.
    pub name: String,
}

/// The sampling profiler's output: threads, and counted stacks of `module+offset` frames, innermost first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub threads: Vec<Thread>,
    /// Thread id, count, frames.
    pub stacks: Vec<(u64, u64, Vec<String>)>,
    pub rounds: Option<u64>,
    /// The window's wall time and the time between rounds (a profile written before the `window` line: none).
    pub window_ms: Option<f64>,
    pub every_ms: Option<f64>,
    /// `SizeOfImage` by module name (`module` lines).
    pub modules: BTreeMap<String, u64>,
}

impl Profile {
    /// Reads the profiler's text: `rounds <n>`, `window <ms> <every ms>`, `thread <id> <start> <cpu ms> <samples>
    /// <name>`, `stack <thread> <phase> <count> <frame>;<frame>;...` and `module <size> <name>` lines; others are
    /// passed over.
    pub fn parse(text: &str) -> Profile {
        let mut profile = Profile::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                ["thread", id, start, cpu, samples, ..] => {
                    if let (Ok(id), Ok(cpu_ms), Ok(samples)) = (id.parse(), cpu.parse(), samples.parse()) {
                        // The name is the rest of the line: it may hold spaces.
                        let name = line.splitn(6, ' ').nth(5).unwrap_or("").to_owned();
                        let start = (*start).to_owned();
                        profile.threads.push(Thread { id, start, cpu_ms, samples, name });
                    }
                }
                ["stack", id, _phase, count, frames] => {
                    if let (Ok(id), Ok(count)) = (id.parse(), count.parse()) {
                        let frames = frames.split(';').filter(|f| !f.is_empty()).map(str::to_owned).collect();
                        profile.stacks.push((id, count, frames));
                    }
                }
                ["rounds", n] => profile.rounds = n.parse().ok(),
                ["window", ms, every] => {
                    profile.window_ms = ms.parse().ok();
                    profile.every_ms = every.parse().ok();
                }
                ["module", size, _, ..] => {
                    if let (Ok(size), Some(name)) = (size.parse(), line.splitn(3, ' ').nth(2)) {
                        profile.modules.insert(name.to_owned(), size);
                    }
                }
                _ => {}
            }
        }
        profile
    }
}

// -- whose code a frame is in ------------------------------------------------------------------------------------

/// Whose code a frame is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    /// A prepared copy of one of the title's images (`victory-image-<16 hex>[-p<8 hex>].dll`).
    Title,
    /// Our layer: any other module whose name starts with `victory`.
    Ours,
    /// Wine's, Windows' and the graphics runtime's modules ([`SYSTEM`]).
    System,
    /// Code in no module (a frame that is a bare address), and modules none of the above name.
    Other,
}

/// The modules counted as the system's, by the start of their names.
pub const SYSTEM: [&str; 37] = [
    "ntdll", "kernel", "win32u", "user32", "gdi32", "wine", "vkd3d", "d3d1", "dxgi", "nv", "ucrtbase", "msvc",
    "vcruntime", "combase", "ole", "advapi32", "sechost", "rpcrt4", "ws2_32", "libvkd3d", "dxcore", "?", "vulkan",
    "xinput", "dinput", "hid", "setupapi", "winmm", "bcrypt", "crypt32", "shell32", "shlwapi", "version", "imm32",
    "dbghelp", "mmdevapi", "xaudio2",
];

/// The modules whose innermost frame is a sample in a system call: what a thread that waits is in.
pub const SYSTEM_CALL: [&str; 3] = ["ntdll", "kernelbase", "win32u"];

/// A frame's module: the text before its `+`, or the whole frame where there is none (a bare address).
fn module_part(frame: &str) -> &str {
    frame.split('+').next().unwrap_or("")
}

/// Whether a module is a prepared copy of a title image: `victory-image-<16 hex>.dll` or
/// `victory-image-<16 hex>-p<8 hex>.dll` (`victory_loader::prepare`), in any case.
pub fn is_title_image(module: &str) -> bool {
    let module = module.to_ascii_lowercase();
    let Some(rest) = module.strip_prefix("victory-image-").and_then(|r| r.strip_suffix(".dll")) else {
        return false;
    };
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
    match rest.split_once("-p") {
        None => hex(rest, 16),
        Some((hash, patch)) => hex(hash, 16) && hex(patch, 8),
    }
}

/// Whose code a frame is in.
pub fn owner(frame: &str) -> Owner {
    let module = module_part(frame).to_ascii_lowercase();
    if is_title_image(&module) {
        Owner::Title
    } else if module.starts_with("victory") {
        Owner::Ours
    } else if SYSTEM.iter().any(|s| module.starts_with(s)) {
        Owner::System
    } else {
        Owner::Other
    }
}

/// Whether a frame is in ntdll, kernelbase or win32u: the innermost frame of a thread in a system call (a wait,
/// a Wine call to its Unix side), or running Wine's own code there.
pub fn in_system_call(frame: &str) -> bool {
    let module = module_part(frame).to_ascii_lowercase();
    let module = module.strip_suffix(".dll").unwrap_or(&module);
    SYSTEM_CALL.contains(&module)
}

/// How frames are printed: a title image as `title` (the largest, by the `module` lines: the executable),
/// `title.2`, ... ; our and the system's modules by name; any other module as `pe-other` (its name may be the
/// title's text); code in no module as `anonymous`.
pub struct Names {
    titles: BTreeMap<String, String>,
    /// Whether two or more title images were told apart without their sizes.
    pub by_name: bool,
}

impl Names {
    pub fn new(profile: &Profile) -> Names {
        let mut images: BTreeSet<&str> = BTreeSet::new();
        for frame in profile.stacks.iter().flat_map(|s| &s.2).chain(profile.threads.iter().map(|t| &t.start)) {
            let module = module_part(frame);
            if frame.contains('+') && is_title_image(module) {
                images.insert(module);
            }
        }
        let size = |m: &str| profile.modules.get(m).copied();
        let mut order: Vec<&str> = images.into_iter().collect();
        order.sort_by_key(|m| (std::cmp::Reverse(size(m)), m.to_string()));
        let by_name = order.len() > 1 && order.iter().any(|m| size(m).is_none());
        let titles = order
            .iter()
            .enumerate()
            .map(|(i, m)| (m.to_string(), if i == 0 { "title".to_owned() } else { format!("title.{}", i + 1) }))
            .collect();
        Names { titles, by_name }
    }

    pub fn frame(&self, frame: &str) -> String {
        let Some((module, offset)) = frame.split_once('+') else {
            return if owner(frame) == Owner::System { frame.to_owned() } else { "anonymous".to_owned() };
        };
        match owner(frame) {
            Owner::Title => format!("{}+{offset}", self.titles.get(module).map_or("title", String::as_str)),
            Owner::Ours | Owner::System => frame.to_owned(),
            Owner::Other => format!("pe-other+{offset}"),
        }
    }
}

/// The report's frame thread (section 6): the thread with the most samples whose innermost frame is in the
/// title's code; of two alike, the lower id.
pub fn frame_thread(profile: &Profile) -> Option<u64> {
    let mut title: BTreeMap<u64, u64> = BTreeMap::new();
    for (thread, count, frames) in &profile.stacks {
        if frames.first().is_some_and(|f| owner(f) == Owner::Title) {
            *title.entry(*thread).or_default() += count;
        }
    }
    title.into_iter().max_by_key(|(id, n)| (*n, std::cmp::Reverse(*id))).map(|(id, _)| id)
}

// -- thread groups -----------------------------------------------------------------------------------------------

/// The thread groups by number, as `threads.py` names them (`crate::ThreadGroup`'s order).
pub const GROUPS: [&str; 10] = [
    "title-main-workers",
    "title-other",
    "list",
    "submit",
    "wide",
    "relay-land",
    "heap-sync-records",
    "storage",
    "pipelines",
    "other-ours",
];
/// The group of a name no rule matches: the title's.
pub const TITLE_OTHER: u8 = 1;

/// `threads.py`'s built-in rules: a glob over the kernel's name of a thread, and its group; the first match wins.
pub const RULES: [(&str, u8); 29] = [
    ("title-main", 0),
    ("victory-list-*", 2),
    ("victory-submit", 3),
    ("victory-wide-*", 4),
    ("victory-relay", 5),
    ("victory-land-*", 5),
    ("victory-under-*", 5),
    ("victory-late-wa*", 5),
    ("victory-heap-sy*", 6),
    ("victory-records*", 6),
    ("victory-views-*", 6),
    ("dstorage *", 7),
    ("victory-pipelin*", 8),
    ("victory-pieces", 8),
    ("victory-program*", 8),
    ("victory-known", 8),
    ("victory*", 9),
    ("main", 9),
    ("wine*", 9),
    ("vkd3d*", 9),
    ("dxvk*", 9),
    ("uploads ahead *", 9),
    ("mapping *", 9),
    ("slot check", 9),
    ("settings menu*", 9),
    ("probe-worker", 9),
    ("pop watch", 9),
    ("card accounting", 9),
    ("PlayStation pad*", 9),
];

/// A thread-groups file, as `threads.py` reads one: a glob, a tab, a group (its word or number) a line; `#`
/// comments and blank lines skipped.
pub fn read_rules(text: &str) -> Result<Vec<(String, u8)>, String> {
    let mut rules = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let [pattern, word] = parts.as_slice() else {
            return Err(format!("line {}: a pattern, a tab and a group", number + 1));
        };
        if pattern.is_empty() {
            return Err(format!("line {}: a pattern, a tab and a group", number + 1));
        }
        let word = word.trim();
        let group = match GROUPS.iter().position(|g| *g == word) {
            Some(i) => i as u8,
            None if !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()) => match word.parse::<u8>() {
                Ok(n) if usize::from(n) < GROUPS.len() => n,
                _ => return Err(no_such_group(number)),
            },
            None => return Err(no_such_group(number)),
        };
        rules.push(((*pattern).to_owned(), group));
    }
    Ok(rules)
}

fn no_such_group(number: usize) -> String {
    format!("line {}: no such group (one of {}, or 0 to 9)", number + 1, GROUPS.join(", "))
}

/// A thread's name as the kernel keeps it, as `threads.sh` and `perf_cpu.sh` read it: its first 15 bytes (Wine
/// hands a thread's description to the kernel), cut before a character those would split.
pub fn kernel_name(name: &str) -> &str {
    let mut end = name.len().min(15);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// A thread's group by its name: the local rules first, then the built-in ones; else the title's.
pub fn group_of(name: &str, rules: &[(String, u8)]) -> u8 {
    let name = kernel_name(name);
    let local = rules.iter().map(|(p, g)| (p.as_str(), *g));
    local.chain(RULES.iter().copied()).find(|(pattern, _)| glob(pattern, name)).map_or(TITLE_OTHER, |(_, g)| g)
}

/// A glob as Python's `fnmatch.fnmatchcase` reads one: `*`, `?`, `[set]` and `[!set]` (ranges `a-z`; a `]` first
/// in a set is one of it, a `-` first or last too), and a `[` without its `]` is itself.
pub fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    // The last `*` and the name's position it was tried at: where to go back to on a mismatch.
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        let step = match p.get(pi) {
            Some('*') => {
                star = Some((pi, ni));
                pi += 1;
                continue;
            }
            Some('?') => Some(pi + 1),
            Some('[') => match set(&p, pi + 1) {
                Some((end, negated, items)) => (items.iter().any(|&(lo, hi)| lo <= n[ni] && n[ni] <= hi) != negated)
                    .then_some(end),
                None => (n[ni] == '[').then_some(pi + 1),
            },
            Some(&c) => (c == n[ni]).then_some(pi + 1),
            None => None,
        };
        match (step, star) {
            (Some(next), _) => {
                pi = next;
                ni += 1;
            }
            (None, Some((at, tried))) => {
                star = Some((at, tried + 1));
                pi = at + 1;
                ni = tried + 1;
            }
            (None, None) => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// The set whose text starts at `at` (after its `[`): the index after its `]`, whether it is negated, and its
/// ranges; `None` without a `]`.
fn set(p: &[char], at: usize) -> Option<(usize, bool, Vec<(char, char)>)> {
    let mut i = at;
    let negated = p.get(i) == Some(&'!');
    if negated {
        i += 1;
    }
    let first = i;
    if p.get(i) == Some(&']') {
        i += 1;
    }
    while p.get(i).is_some_and(|&c| c != ']') {
        i += 1;
    }
    if i >= p.len() {
        return None;
    }
    let body = &p[first..i];
    let mut items = Vec::new();
    let mut k = 0;
    while k < body.len() {
        if k + 2 < body.len() && body[k + 1] == '-' {
            items.push((body[k], body[k + 2]));
            k += 3;
        } else {
            items.push((body[k], body[k]));
            k += 1;
        }
    }
    Some((i + 1, negated, items))
}

// -- the summary -------------------------------------------------------------------------------------------------

/// The busiest threads in the summary.
pub const BUSIEST: usize = 10;
/// Rows of the wait and run tables.
pub const SITES: usize = 20;

/// Where a sample is, by its innermost frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Where {
    Title,
    Ours,
    Other,
    SystemCall,
}

fn where_of(frames: &[String]) -> Where {
    match frames.first() {
        Some(f) if in_system_call(f) => Where::SystemCall,
        Some(f) => match owner(f) {
            Owner::Title => Where::Title,
            Owner::Ours => Where::Ours,
            Owner::System | Owner::Other => Where::Other,
        },
        None => Where::Other,
    }
}

/// Of a sample in a system call: the innermost frame outside ntdll, kernelbase and win32u (the site that waits),
/// and the frame it was reached from that says more: for a site of ours, the first of the title's below it; for
/// any other site but the title's, the first of the title's or ours.
fn wait_site(frames: &[String]) -> (Option<&String>, Option<&String>) {
    let Some(at) = frames.iter().position(|f| !in_system_call(f)) else {
        return (None, None);
    };
    let site = &frames[at];
    let below = &frames[at + 1..];
    let from = match owner(site) {
        Owner::Title => None,
        Owner::Ours => below.iter().find(|f| owner(f) == Owner::Title),
        Owner::System | Owner::Other => below.iter().find(|f| matches!(owner(f), Owner::Title | Owner::Ours)),
    };
    (Some(site), from)
}

fn pct(part: u64, whole: u64) -> String {
    if whole == 0 { "-".to_owned() } else { format!("{:.1}%", part as f64 * 100.0 / whole as f64) }
}

/// The rows of a site table: by samples, then by name; with the busiest threads' ranks (1-based) and shares.
fn site_rows<K: Ord + Clone>(rows: &BTreeMap<K, BTreeMap<usize, u64>>) -> Vec<(K, u64, String)> {
    let mut out: Vec<(K, u64, String)> = rows
        .iter()
        .map(|(key, by)| {
            let n: u64 = by.values().sum();
            let mut ranks: Vec<(&usize, &u64)> = by.iter().collect();
            ranks.sort_by_key(|(rank, count)| (std::cmp::Reverse(**count), **rank));
            let threads = ranks.iter().take(2).map(|(rank, c)| format!("{} {}", **rank + 1, pct(**c, n)));
            (key.clone(), n, threads.collect::<Vec<_>>().join(", "))
        })
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// What `victory re profile` prints: the busiest threads by processor time with the share of their samples in the
/// title's code, in ours, elsewhere and in a system call; where they wait and where they run, as module+offset.
/// Group names only, never a thread's name; the title only as "title".
pub fn summary(profile: &Profile, rules: &[(String, u8)]) -> String {
    let names = Names::new(profile);
    let mut out = String::new();
    let w = &mut out;
    let _ = writeln!(w, "sampling profile (VICTORY_PROFILE)");
    let window = profile.window_ms.filter(|ms| *ms > 0.0);
    let _ = writeln!(
        w,
        "window     {}, {} rounds{}; {} threads seen",
        window.map_or("not in the file".to_owned(), |ms| format!("{:.1} s", ms / 1000.0)),
        profile.rounds.map_or("?".to_owned(), |n| n.to_string()),
        profile.every_ms.map_or(String::new(), |ms| format!(" {ms:.3} ms apart")),
        profile.threads.len()
    );
    let mut busiest: Vec<&Thread> = profile.threads.iter().collect();
    busiest.sort_by_key(|t| (std::cmp::Reverse(t.cpu_ms), std::cmp::Reverse(t.samples), t.id));
    busiest.truncate(BUSIEST);
    let rank: BTreeMap<u64, usize> = busiest.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let stacks: Vec<_> = profile.stacks.iter().filter(|s| rank.contains_key(&s.0)).collect();
    let _ = writeln!(
        w,
        "samples    {} with a stack, {} of them of the {} busiest threads",
        profile.stacks.iter().map(|s| s.1).sum::<u64>(),
        stacks.iter().map(|s| s.1).sum::<u64>(),
        busiest.len()
    );
    if busiest.is_empty() {
        let _ = writeln!(w, "\nthe profile holds no thread");
        return out;
    }
    let frame = frame_thread(profile);
    let _ = writeln!(w);
    let _ = writeln!(
        w,
        "busiest threads, top {BUSIEST} by processor time in the window; their samples by the innermost frame"
    );
    let _ = writeln!(
        w,
        "{:>2}  {:<8} {:<20} {:>8} {:>6} {:>8} {:>6} {:>6} {:>6} {:>7}",
        "#", "tid", "group", "cpu ms", "busy", "samples", "title", "ours", "other", "syscall"
    );
    for (i, t) in busiest.iter().enumerate() {
        let mut by: BTreeMap<Where, u64> = BTreeMap::new();
        for s in stacks.iter().filter(|s| s.0 == t.id) {
            *by.entry(where_of(&s.2)).or_default() += s.1;
        }
        let all: u64 = by.values().sum();
        let share = |at: Where| pct(by.get(&at).copied().unwrap_or(0), all);
        let busy = window.map_or("?".to_owned(), |ms| format!("{:.1}%", t.cpu_ms as f64 * 100.0 / ms));
        let _ = writeln!(
            w,
            "{:>2}  {:<8} {:<20} {:>8} {:>6} {:>8} {:>6} {:>6} {:>6} {:>7}{}",
            i + 1,
            t.id,
            GROUPS[usize::from(group_of(&t.name, rules))],
            t.cpu_ms,
            busy,
            all,
            share(Where::Title),
            share(Where::Ours),
            share(Where::Other),
            share(Where::SystemCall),
            if frame == Some(t.id) { "  frame thread" } else { "" }
        );
    }
    let _ = writeln!(
        w,
        "  (samples: those with a stack; syscall: innermost in ntdll, kernelbase or win32u; frame thread: the \
         report's, section 6)"
    );
    if let Some(id) = frame.filter(|id| !rank.contains_key(id)) {
        let _ = writeln!(w, "  (the report's frame thread, {id}, is not among them)");
    }

    // Where they wait: by the site outside the system call, and what it was reached from.
    let mut waits: BTreeMap<(String, String), BTreeMap<usize, u64>> = BTreeMap::new();
    let mut runs: BTreeMap<String, BTreeMap<usize, u64>> = BTreeMap::new();
    let (mut waited, mut ran) = (0u64, 0u64);
    for (thread, count, frames) in &stacks {
        let r = rank[thread];
        if where_of(frames) == Where::SystemCall {
            waited += count;
            let (site, from) = wait_site(frames);
            let site = site.map_or("ntdll, kernelbase, win32u only".to_owned(), |f| names.frame(f));
            let from = from.map_or("-".to_owned(), |f| names.frame(f));
            *waits.entry((site, from)).or_default().entry(r).or_default() += count;
        } else {
            ran += count;
            let site = frames.first().map_or("no frame".to_owned(), |f| names.frame(f));
            *runs.entry(site).or_default().entry(r).or_default() += count;
        }
    }
    let _ = writeln!(w);
    let _ = writeln!(
        w,
        "where they wait, top {SITES}: their samples in a system call, by the innermost frame outside ntdll, \
         kernelbase and win32u (share: of those samples)"
    );
    let _ = writeln!(w, "{:<32} {:>8} {:>7}  {:<32} threads (#)", "site", "samples", "share", "from");
    let rows = site_rows(&waits);
    for ((site, from), n, threads) in rows.iter().take(SITES) {
        let _ = writeln!(w, "{site:<32} {n:>8} {:>7}  {from:<32} {threads}", pct(*n, waited));
    }
    if rows.is_empty() {
        let _ = writeln!(w, "  (no sample in a system call)");
    }
    let _ = writeln!(
        w,
        "  (from: for a site of ours, the title's frame below it; for another module's, the title's or ours)"
    );
    let _ = writeln!(w);
    let _ = writeln!(
        w,
        "where they run, top {SITES}: their other samples, by the innermost frame (share: of those samples)"
    );
    let _ = writeln!(w, "{:<32} {:>8} {:>7}  threads (#)", "site", "samples", "share");
    let rows = site_rows(&runs);
    for (site, n, threads) in rows.iter().take(SITES) {
        let _ = writeln!(w, "{site:<32} {n:>8} {:>7}  {threads}", pct(*n, ran));
    }
    if rows.is_empty() {
        let _ = writeln!(w, "  (no sample outside a system call)");
    }

    let _ = writeln!(w);
    let _ = writeln!(
        w,
        "groups     by thread name as the kernel keeps it (15 bytes): --groups FILE's patterns first, then \
         threads.sh's; a thread without a name is title-other"
    );
    if window.is_none() {
        let _ = writeln!(w, "busy       not known: the file has no window line (a profile from before it was written)");
    }
    if names.by_name {
        let _ = writeln!(
            w,
            "title      several title images and no module sizes in the file: title, title.2, ... are by name, not \
             by size"
        );
    }
    let _ = writeln!(
        w,
        "stacks     under Wine the sampler reads a thread's instruction, then the words of its stack that point into \
         images: the frames after the first are likely return addresses, not certain ones"
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fixtures/thread_groups.txt's sections.
    fn fixture() -> BTreeMap<String, Vec<String>> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/linux/re/fixtures/thread_groups.txt");
        let text = std::fs::read_to_string(path).expect("the shared fixture");
        let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut at = String::new();
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                at = name.to_owned();
            } else {
                sections.entry(at.clone()).or_default().push(line.to_owned());
            }
        }
        sections
    }

    /// The groups and rules are `threads.py`'s, as its source holds them.
    #[test]
    fn the_rules_are_threads_py_s() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/linux/re/threads.py");
        let text = std::fs::read_to_string(path).unwrap();
        let block = |start: &str| {
            let from = text.find(start).unwrap() + start.len();
            let to = from + text[from..].find("\n)\n").unwrap();
            text[from..to].to_owned()
        };
        let quoted = |line: &str| line.split('"').nth(1).map(str::to_owned);
        let groups: Vec<String> = block("GROUPS = (\n").lines().filter_map(quoted).collect();
        assert_eq!(groups, GROUPS);
        let rules: Vec<(String, u8)> = block("RULES = (\n")
            .lines()
            .map(|line| {
                let number = line.rsplit(',').nth(1).unwrap().trim().trim_end_matches(')');
                (quoted(line).unwrap(), number.parse().unwrap())
            })
            .collect();
        assert_eq!(rules, RULES.map(|(p, g)| (p.to_owned(), g)));
        // The numbers are the record format's.
        for (i, _) in GROUPS.iter().enumerate() {
            assert!(crate::ThreadGroup::from_raw(i as u8).is_some());
        }
    }

    /// Every name of the shared fixture is in the group `threads.py` gives it (scripts/linux/re/test_re.py tests
    /// the same file).
    #[test]
    fn the_shared_fixture_groups_alike() {
        let sections = fixture();
        let rules = read_rules(&sections["rules"].join("\n")).unwrap();
        assert_eq!(rules.len(), sections["rules"].len());
        let cases: Vec<(&str, &str)> = sections["cases"].iter().map(|l| l.split_once('\t').unwrap()).collect();
        assert!(cases.len() > 40);
        for (name, word) in &cases {
            assert_eq!(GROUPS[usize::from(group_of(name, &rules))], *word, "{name}");
        }
        for (pattern, group) in RULES {
            assert!(cases.iter().any(|(name, _)| glob(pattern, name) && group_of(name, &[]) == group), "{pattern}");
        }
    }

    #[test]
    fn globs_and_names() {
        assert!(glob("a*b*c", "axxbyyc") && glob("a*b*c", "abc") && !glob("a*b*c", "abcd"));
        assert!(glob("*", "") && glob("", "") && !glob("?", "") && !glob("", "a"));
        assert!(glob("*x", "xxx") && glob("[a-c]?", "b9") && !glob("[!a-c]?", "b9"));
        assert!(glob("[]-]", "-") && glob("[]-]", "]") && !glob("[]-]", "a"));
        assert!(glob("ü*", "über") && glob("?ber", "über"));
        // As the kernel keeps them: 15 bytes, not cutting a character.
        assert_eq!(kernel_name("victory-pipelines-3"), "victory-pipelin");
        assert_eq!(kernel_name("ab"), "ab");
        assert_eq!(kernel_name("aaaaaaaaaaaaaaüx"), "aaaaaaaaaaaaaa");
        assert_eq!(group_of("victory-pipelines-3", &[]), 8);
        assert_eq!(group_of("victory-submit-the-long-one", &[]), 9); // victory-submit-: not victory-submit
        assert_eq!(group_of("", &[]), TITLE_OTHER);
        for bad in ["a", "a\tnope", "\tlist", "a\t10", "a\t+7", "a\tlist\tx"] {
            assert!(read_rules(bad).is_err(), "{bad}");
        }
        assert_eq!(
            read_rules("# c\n\nW*\t 07 \r\nX\tlist\n").unwrap(),
            [("W*".to_owned(), 7), ("X".to_owned(), 2)]
        );
    }

    #[test]
    fn whose_frames() {
        for (frame, who) in [
            ("victory-image-0123456789abcdef.dll+0x10", Owner::Title),
            ("VICTORY-IMAGE-0123456789ABCDEF.DLL+0x10", Owner::Title),
            ("victory-image-0123456789abcdef-p89abcdef.dll+0x10", Owner::Title),
            ("victory-image-0123.dll+0x10", Owner::Ours),
            ("victory.exe+0x10", Owner::Ours),
            ("victory+0x10", Owner::Ours),
            ("ntdll.dll+0x10", Owner::System),
            ("d3d12core.dll+0x10", Owner::System),
            ("vulkan-1.dll+0x10", Owner::System),
            ("?", Owner::System),
            ("thing.dll+0x10", Owner::Other),
            ("0x7f0012345678", Owner::Other),
        ] {
            assert_eq!(owner(frame), who, "{frame}");
        }
        for frame in ["ntdll.dll+0x1", "KernelBase.dll+0x1", "win32u+0x1"] {
            assert!(in_system_call(frame), "{frame}");
        }
        assert!(!in_system_call("kernel32.dll+0x1") && !in_system_call("ntdll.so+0x1") && !in_system_call("0x10"));
    }

    /// Title images by size where the file says it, else by name; other modules and bare addresses never named.
    #[test]
    fn names_of_frames() {
        let a = "victory-image-aaaaaaaaaaaaaaaa.dll";
        let b = "victory-image-bbbbbbbbbbbbbbbb-p00000001.dll";
        let text = format!("stack 1 0 5 {a}+0x10;{b}+0x20;thing.dll+0x30;0x7f00;victory.exe+0x40;ntdll.dll+0x50;\n");
        let by_name = Names::new(&Profile::parse(&text));
        assert!(by_name.by_name);
        assert_eq!(by_name.frame(&format!("{a}+0x10")), "title+0x10");
        assert_eq!(by_name.frame(&format!("{b}+0x20")), "title.2+0x20");
        let sized = Names::new(&Profile::parse(&format!("{text}module 4096 {a}\nmodule 900000 {b}\n")));
        assert!(!sized.by_name);
        assert_eq!(sized.frame(&format!("{b}+0x20")), "title+0x20");
        assert_eq!(sized.frame(&format!("{a}+0x10")), "title.2+0x10");
        assert_eq!(sized.frame("thing.dll+0x30"), "pe-other+0x30");
        assert_eq!(sized.frame("0x7f00"), "anonymous");
        assert_eq!(sized.frame("victory.exe+0x40"), "victory.exe+0x40");
        assert_eq!(sized.frame("ntdll.dll+0x50"), "ntdll.dll+0x50");
        // One title image is the title, sizes or not.
        let one = Names::new(&Profile::parse(&format!("stack 1 0 5 {a}+0x10;\n")));
        assert!(!one.by_name);
        assert_eq!(one.frame(&format!("{a}+0x10")), "title+0x10");
    }

    #[test]
    fn the_file_is_read() {
        let profile = Profile::parse(
            "rounds 64\nwindow 407.8 5.000\nphase 3 64\nthread 36 victory.exe+0x1bd070 10 64 main\n\
             thread 264 victory.exe+0x17c400 370 64 \nthread 9 0x0 5 2 Worker (x) 1\n\
             stack 264 3 16 victory.exe+0x2da04;victory.exe+0x39885;\nmodule 3780608 ntdll.dll\n\
             module 12 my lib.dll\nmodule x bad\n",
        );
        assert_eq!((profile.rounds, profile.window_ms, profile.every_ms), (Some(64), Some(407.8), Some(5.0)));
        let threads: Vec<_> = profile.threads.iter().map(|t| (t.id, t.cpu_ms, t.samples, t.name.as_str())).collect();
        assert_eq!(threads, [(36, 10, 64, "main"), (264, 370, 64, ""), (9, 5, 2, "Worker (x) 1")]);
        assert_eq!(profile.threads[0].start, "victory.exe+0x1bd070");
        assert_eq!(profile.stacks, [(264, 16, vec!["victory.exe+0x2da04".to_owned(), "victory.exe+0x39885".into()])]);
        assert_eq!(
            profile.modules,
            BTreeMap::from([("ntdll.dll".to_owned(), 3_780_608), ("my lib.dll".to_owned(), 12)])
        );
    }

    const TITLE: &str = "victory-image-0123456789abcdef.dll";

    /// A synthetic profile: a title thread that runs and waits under our wait and in vkd3d-proton, our submit
    /// thread, an unnamed thread, and a thread that never ran.
    fn synthetic() -> String {
        let t = TITLE;
        [
            "rounds 1000".to_owned(),
            "window 5000.0 5.000".into(),
            "phase 3 1000".into(),
            format!("thread 10 {t}+0x100 3700 1000 GameMain"),
            "thread 20 victory.exe+0x200 3050 1000 victory-submit".into(),
            "thread 30 ntdll.dll+0x300 500 400 ".into(),
            "thread 40 victory.exe+0x400 0 0 victory-list-0".into(),
            // Thread 10: 1000 samples. 400 run in the title, 100 in ours, 50 in vkd3d-proton.
            format!("stack 10 3 300 {t}+0x1000;{t}+0x2000;"),
            format!("stack 10 3 100 {t}+0x1010;{t}+0x2000;"),
            format!("stack 10 3 100 victory.exe+0x5000;{t}+0x2100;"),
            format!("stack 10 3 50 d3d12core.dll+0x700;victory.exe+0x5100;{t}+0x2200;"),
            // 450 wait: 300 in our wait called from the title, 100 in vkd3d-proton under ours, 50 in the title.
            format!("stack 10 3 200 ntdll.dll+0x50;kernelbase.dll+0x60;victory.exe+0x6000;{t}+0x3000;"),
            format!("stack 10 3 100 ntdll.dll+0x50;victory.exe+0x6000;ntdll.dll+0x99;{t}+0x3100;"),
            format!("stack 10 3 100 win32u.dll+0x10;d3d12core.dll+0x800;victory.exe+0x6100;{t}+0x3200;"),
            format!("stack 10 3 50 ntdll.dll+0x50;{t}+0x4000;"),
            // Thread 20: 600 samples, 400 run in ours, 200 wait in vkd3d-proton.
            "stack 20 3 400 victory.exe+0x7000;".into(),
            "stack 20 3 200 ntdll.dll+0x50;d3d12core.dll+0x900;victory.exe+0x7100;".into(),
            // Thread 30 (no name): 400 samples, in a module of its own and in code in no module, and all in ntdll.
            "stack 30 3 100 thing.dll+0x10;".into(),
            "stack 30 3 100 0x7f0012345678;".into(),
            "stack 30 3 200 ntdll.dll+0x50;ntdll.dll+0x60;".into(),
            format!("module 400000000 {t}"),
        ]
        .join("\n")
            + "\n"
    }

    #[test]
    fn the_summary() {
        let text = summary(&Profile::parse(&synthetic()), &[]);
        let line = |start: &str| {
            text.lines()
                .find(|l| l.trim_start().starts_with(start))
                .unwrap_or_else(|| panic!("no line starts with {start:?}\n{text}"))
                .split_whitespace()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            line("window"),
            ["window", "5.0", "s,", "1000", "rounds", "5.000", "ms", "apart;", "4", "threads", "seen"]
        );
        assert_eq!(line("samples")[1], "2000");
        // #, tid, group, cpu ms, busy, samples; title, ours, other, syscall shares.
        assert_eq!(
            line("1  10"),
            ["1", "10", "title-other", "3700", "74.0%", "1000", "40.0%", "10.0%", "5.0%", "45.0%", "frame", "thread"]
        );
        assert_eq!(line("2  20"), ["2", "20", "submit", "3050", "61.0%", "600", "0.0%", "66.7%", "0.0%", "33.3%"]);
        assert_eq!(line("3  30"), ["3", "30", "title-other", "500", "10.0%", "400", "0.0%", "0.0%", "50.0%", "50.0%"]);
        assert_eq!(line("4  40"), ["4", "40", "list", "0", "0.0%", "0", "-", "-", "-", "-"]);
        // Where they wait: 850 samples; the site, what it was reached from, the threads by rank.
        assert_eq!(line("victory.exe+0x6000"), ["victory.exe+0x6000", "200", "23.5%", "title+0x3000", "1", "100.0%"]);
        let waits: Vec<Vec<&str>> = text
            .lines()
            .skip_while(|l| !l.starts_with("where they wait"))
            .skip(2)
            .take_while(|l| !l.starts_with("  ("))
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(
            waits,
            [
                vec!["d3d12core.dll+0x900", "200", "23.5%", "victory.exe+0x7100", "2", "100.0%"],
                vec!["ntdll,", "kernelbase,", "win32u", "only", "200", "23.5%", "-", "3", "100.0%"],
                vec!["victory.exe+0x6000", "200", "23.5%", "title+0x3000", "1", "100.0%"],
                vec!["d3d12core.dll+0x800", "100", "11.8%", "victory.exe+0x6100", "1", "100.0%"],
                // The first frame outside the three is ours; ntdll below it is not skipped to.
                vec!["victory.exe+0x6000", "100", "11.8%", "title+0x3100", "1", "100.0%"],
                vec!["title+0x4000", "50", "5.9%", "-", "1", "100.0%"],
            ]
        );
        let runs: Vec<Vec<&str>> = text
            .lines()
            .skip_while(|l| !l.starts_with("where they run"))
            .skip(2)
            .take_while(|l| !l.trim().is_empty())
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(
            runs,
            [
                vec!["victory.exe+0x7000", "400", "34.8%", "2", "100.0%"],
                vec!["title+0x1000", "300", "26.1%", "1", "100.0%"],
                vec!["anonymous", "100", "8.7%", "3", "100.0%"],
                vec!["pe-other+0x10", "100", "8.7%", "3", "100.0%"],
                vec!["title+0x1010", "100", "8.7%", "1", "100.0%"],
                vec!["victory.exe+0x5000", "100", "8.7%", "1", "100.0%"],
                vec!["d3d12core.dll+0x700", "50", "4.3%", "1", "100.0%"],
            ]
        );
        // No thread's name, no title image's file name.
        for name in ["GameMain", "victory-image", "thing.dll", "0x7f0012345678"] {
            assert!(!text.contains(name), "{name}");
        }
        // A local rule puts the title's thread in its group.
        let rules = read_rules("Game*\ttitle-main-workers\n").unwrap();
        let text = summary(&Profile::parse(&synthetic()), &rules);
        assert!(text.lines().any(|l| l.starts_with(" 1  10       title-main-workers")), "{text}");
    }

    /// The shares of a thread are its samples by where their innermost frame is, summed two ways alike: by
    /// thread in the first table, by site in the other two.
    #[test]
    fn the_tables_add_up() {
        let profile = Profile::parse(&synthetic());
        let text = summary(&profile, &[]);
        let sum = |from: &str, column: usize| -> u64 {
            text.lines()
                .skip_while(|l| !l.starts_with(from))
                .skip(2)
                .take_while(|l| !l.starts_with("  (") && !l.trim().is_empty())
                .map(|l| {
                    let words: Vec<&str> = l.split_whitespace().collect();
                    let at = words.iter().position(|w| w.ends_with('%')).unwrap() - 1;
                    words[at - column].parse::<u64>().unwrap()
                })
                .sum()
        };
        assert_eq!(sum("where they wait", 0) + sum("where they run", 0), 2000);
        assert_eq!(sum("where they wait", 0), 850);
    }

    /// A site's threads: the two with the most of its samples, by their rank in the first table.
    #[test]
    fn a_site_s_threads() {
        let rows = BTreeMap::from([
            ("a".to_owned(), BTreeMap::from([(0, 1), (4, 3), (2, 4)])),
            ("b".to_owned(), BTreeMap::from([(1, 8)])),
            ("c".to_owned(), BTreeMap::from([(3, 8)])),
        ]);
        assert_eq!(
            site_rows(&rows),
            [
                ("a".to_owned(), 8, "3 50.0%, 5 37.5%".to_owned()),
                ("b".to_owned(), 8, "2 100.0%".to_owned()),
                ("c".to_owned(), 8, "4 100.0%".to_owned()),
            ]
        );
    }

    /// Ten threads busier than the title's frame thread: it is named apart, by its id.
    #[test]
    fn the_frame_thread_beyond_the_ten() {
        let mut text = format!("window 1000.0 5.000\nthread 99 0x1 1 10 x\nstack 99 0 10 {TITLE}+0x10;\n");
        for id in 1..=10 {
            text += &format!("thread {id} 0x1 {} 10 victory-list-{id}\nstack {id} 0 10 victory.exe+0x10;\n", 100 + id);
        }
        let said = summary(&Profile::parse(&text), &[]);
        assert_eq!(frame_thread(&Profile::parse(&text)), Some(99));
        assert!(said.contains("  (the report's frame thread, 99, is not among them)\n"), "{said}");
        assert!(!said.lines().any(|l| l.split_whitespace().nth(1) == Some("99")));
        assert!(said.lines().any(|l| l.starts_with(" 1  10       list")), "{said}");
    }

    #[test]
    fn a_profile_without_a_window_or_threads() {
        let old = Profile::parse("thread 7 0x1 900 1000 frame\nstack 7 1 600 app.exe+0x1234;\n");
        let text = summary(&old, &[]);
        assert!(text.contains("window     not in the file, ? rounds; 1 threads seen"), "{text}");
        assert!(text.contains("busy       not known"));
        assert!(text.lines().any(|l| l.starts_with(" 1  7 ") && l.contains("  ?  ")), "{text}");
        let text = summary(&Profile::default(), &[]);
        assert!(text.contains("the profile holds no thread"));
    }
}
