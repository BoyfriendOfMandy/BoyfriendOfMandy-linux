//! Where the process's time goes: `VICTORY_PROFILE=<from>,<to>,<ms>,<file>`
//! samples the stacks of the busiest threads every `<ms>` milliseconds
//! between two times (seconds, as `VICTORY_STACKS`), and writes them counted
//! to `<file>` at the end (several of them, one after another, with `;`
//! between). `VICTORY_PROFILE=go,<seconds>,<ms>,<file>` starts its window
//! when a file `<file>.go` appears instead, and keeps it `<seconds>` long:
//! as the frame recorder's `go` file, so a window can wait out a prologue of
//! any length. A thread that waits is sampled like one that runs: its top
//! frame says which (`ntdll`'s system calls).
//!
//! The file: `rounds <n>`, `window <ms> <every ms>` (the window's wall
//! time), `phase <phase> <rounds>`, `thread <id> <start> <cpu ms> <samples>
//! <name>`, then `stack <thread> <phase> <count> <frame>;<frame>;...`
//! (innermost first, as `module+rva`), where the phase is what the caller's
//! function says of the frame at that moment, and `module <size> <name>`, the
//! `SizeOfImage` of each module the stacks name. `victory re profile` reads
//! it.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::{
    GetThreadTimes, OpenThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

use crate::crash::locate;
use crate::stacks::{frames_of, name_of, other_threads, start_of};

/// The threads sampled: those that ran most since they were last chosen.
const BUSIEST: usize = 28;
/// How often they are chosen anew.
const CHOOSE: Duration = Duration::from_secs(1);
/// How often a `go` window looks for its file.
const GO_POLL: Duration = Duration::from_millis(100);

/// When a window is.
#[derive(Clone, Debug, PartialEq)]
enum When {
    /// From and to, since the profiler was started.
    Between(Duration, Duration),
    /// From when `<file>.go` exists, this long.
    Go(Duration),
}

/// What `VICTORY_PROFILE` says of one window.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    when: When,
    every: Duration,
    file: String,
}

/// One window of `VICTORY_PROFILE`: `<from>,<to>,<ms>,<file>` or
/// `go,<seconds>,<ms>,<file>`; the file may hold commas.
fn asked(list: &str) -> Option<Asked> {
    let mut parts = list.splitn(4, ',');
    let seconds = |s: &str| Duration::try_from_secs_f64(s.trim().parse::<f64>().ok()?).ok();
    let first = parts.next()?;
    let when = if first.trim().eq_ignore_ascii_case("go") {
        let long = seconds(parts.next()?)?;
        (!long.is_zero()).then_some(When::Go(long))?
    } else {
        let (from, to) = (seconds(first)?, seconds(parts.next()?)?);
        (from < to).then_some(When::Between(from, to))?
    };
    let every = Duration::try_from_secs_f64(parts.next()?.trim().parse::<f64>().ok()? / 1000.0).ok()?;
    let file = parts.next()?.trim().to_string();
    Some(Asked { when, every, file }).filter(|a| !a.every.is_zero() && !a.file.is_empty())
}

/// The file whose appearance starts a `go` window.
fn go_file(file: &str) -> PathBuf {
    PathBuf::from(format!("{file}.go"))
}

/// Returns once `path` exists, looking every `poll`.
fn wait_for(path: &Path, poll: Duration) {
    while !path.exists() {
        std::thread::sleep(poll);
    }
}

struct Thread {
    handle: HANDLE,
    start: String,
    name: String,
    /// Its processor time, 100 ns: when opened, when last chosen (0 until
    /// then), now.
    first: u64,
    last: u64,
    now: u64,
    samples: u64,
}

fn cpu(thread: HANDLE) -> u64 {
    // SAFETY: zeroed is a valid FILETIME, and the calls write them.
    let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let [a, b, c, d] = &mut t;
    // SAFETY: an open thread; the pointers are to the structures above.
    unsafe { GetThreadTimes(thread, a, b, c, d) };
    let of = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    of(&t[2]) + of(&t[3])
}

/// The `SizeOfImage` of the loaded module holding `address`, from its
/// headers in memory.
fn image_size(address: usize) -> Option<u32> {
    let mut module = std::ptr::null_mut();
    // SAFETY: looks up the module containing `address`; no reference taken.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 || module.is_null() {
        return None;
    }
    let base = module as usize;
    // SAFETY: a loaded module's headers are mapped and readable: its DOS
    // header, and the NT headers it points to, checked before the read.
    unsafe {
        let nt = base + ((base + 0x3C) as *const u32).read_unaligned() as usize;
        let pe = (nt as *const u32).read_unaligned() == u32::from_le_bytes(*b"PE\0\0");
        let pe32_plus = ((nt + 24) as *const u16).read_unaligned() == 0x20B;
        (pe && pe32_plus).then(|| ((nt + 24 + 56) as *const u32).read_unaligned())
    }
}

/// Reads `VICTORY_PROFILE` and, if set, starts the thread that samples.
/// `phase` is asked at each round.
pub fn profile_on_schedule(phase: fn() -> u32) {
    let Ok(list) = std::env::var("VICTORY_PROFILE") else {
        return;
    };
    let start = Instant::now();
    let all: Vec<_> = list.split(';').filter_map(asked).collect();
    for one in &all {
        if matches!(one.when, When::Go(_)) {
            let go = go_file(&one.file);
            if go.exists() {
                eprintln!("VIctory: {} exists already: the profile begins at once", go.display());
            }
        }
    }
    std::thread::spawn(move || {
        for one in all {
            profile(one, start, phase);
        }
    });
}

fn profile(asked: Asked, start: Instant, phase: fn() -> u32) {
    let until = match asked.when {
        When::Between(from, to) => {
            std::thread::sleep(from.saturating_sub(start.elapsed()));
            start + to
        }
        When::Go(long) => {
            let go = go_file(&asked.file);
            eprintln!("VIctory: the profile begins when {} exists", go.display());
            wait_for(&go, GO_POLL);
            Instant::now() + long
        }
    };
    eprintln!("VIctory: the profile begins");
    let began = Instant::now();
    let mut threads: HashMap<u32, Thread> = HashMap::new();
    let mut chosen: Vec<u32> = Vec::new();
    let mut counts: HashMap<(u32, u32, Vec<u64>), u64> = HashMap::new();
    let mut phases: HashMap<u32, u64> = HashMap::new();
    let mut choose_at = Instant::now();
    let mut rounds = 0u64;
    while Instant::now() < until {
        let round = Instant::now();
        if round >= choose_at {
            choose_at = round + CHOOSE;
            choose(&mut threads, &mut chosen);
        }
        let phase = phase();
        *phases.entry(phase).or_default() += 1;
        for id in &chosen {
            if let Some(t) = threads.get_mut(id) {
                let (frames, _) = frames_of(t.handle);
                t.samples += 1;
                if !frames.is_empty() {
                    *counts.entry((*id, phase, frames)).or_default() += 1;
                }
            }
        }
        rounds += 1;
        std::thread::sleep(asked.every.saturating_sub(round.elapsed()));
    }
    let window = (began.elapsed(), asked.every);
    choose(&mut threads, &mut chosen);
    let file = &asked.file;
    if let Err(e) = write(file, &threads, &counts, &phases, rounds, window) {
        eprintln!("VIctory: the profile was not written: {e}");
    } else {
        eprintln!("VIctory: the profile is in {file}");
    }
}

/// A thread's processor time read again: what it ran since it was last
/// chosen. A reading below the one before is passed over (Wine reads 0 for
/// a thread that has ended), so its time never goes down.
fn read_again(t: &mut Thread, reading: u64) -> u64 {
    t.now = t.now.max(reading);
    let ran = t.now - t.last;
    t.last = t.now;
    ran
}

/// Opens the threads that are new, and chooses the ones to sample.
fn choose(threads: &mut HashMap<u32, Thread>, chosen: &mut Vec<u32>) {
    for id in other_threads() {
        threads.entry(id).or_insert_with(|| {
            // SAFETY: opens a thread of our own process; kept open for the
            // profile's life, so the id stays its own.
            let handle =
                unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION, 0, id) };
            let first = if handle.is_null() { 0 } else { cpu(handle) };
            Thread {
                handle,
                start: if handle.is_null() { String::new() } else { locate(start_of(handle)) },
                name: if handle.is_null() { String::new() } else { name_of(handle) },
                first,
                // Its whole time so far at the first choice: a thread
                // opened now has run nothing since.
                last: 0,
                now: first,
                samples: 0,
            }
        });
    }
    let mut ran: Vec<(u64, u32)> = Vec::new();
    for (&id, t) in threads.iter_mut().filter(|(_, t)| !t.handle.is_null()) {
        let reading = cpu(t.handle);
        ran.push((read_again(t, reading), id));
    }
    ran.sort_unstable_by(|a, b| b.cmp(a));
    *chosen = ran.into_iter().take(BUSIEST).map(|(_, id)| id).collect();
}

fn write(
    file: &str,
    threads: &HashMap<u32, Thread>,
    counts: &HashMap<(u32, u32, Vec<u64>), u64>,
    phases: &HashMap<u32, u64>,
    rounds: u64,
    (window, every): (Duration, Duration),
) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(file)?);
    writeln!(out, "rounds {rounds}")?;
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    writeln!(out, "window {:.1} {:.3}", ms(window), ms(every))?;
    for (phase, n) in phases {
        writeln!(out, "phase {phase} {n}")?;
    }
    let mut names: HashMap<u64, String> = HashMap::new();
    for (id, t) in threads {
        writeln!(out, "thread {id} {} {} {} {}", t.start, (t.now - t.first) / 10_000, t.samples, t.name)?;
        if !t.handle.is_null() {
            // SAFETY: opened by `choose`.
            unsafe { CloseHandle(t.handle) };
        }
    }
    let mut sizes: BTreeMap<String, u32> = BTreeMap::new();
    for ((id, phase, frames), n) in counts {
        write!(out, "stack {id} {phase} {n} ")?;
        for f in frames {
            let name = names.entry(*f).or_insert_with(|| locate(*f as usize));
            if let Some((module, _)) = name.split_once('+')
                && !sizes.contains_key(module)
                && let Some(size) = image_size(*f as usize)
            {
                sizes.insert(module.to_owned(), size);
            }
            write!(out, "{name};")?;
        }
        writeln!(out)?;
    }
    for (module, size) in &sizes {
        writeln!(out, "module {size} {module}")?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    #[test]
    fn what_is_asked_is_read_whole_or_not_at_all() {
        let between = |from, to, every, file: &str| Asked {
            when: When::Between(from, to),
            every,
            file: file.to_string(),
        };
        assert_eq!(
            asked("150, 160.5,5,D:\\a b,c.txt"),
            Some(between(
                Duration::from_secs(150),
                Duration::from_millis(160_500),
                Duration::from_millis(5),
                "D:\\a b,c.txt"
            ))
        );
        assert_eq!(asked("150,160,5"), None);
        assert_eq!(asked("160,150,5,x"), None);
        assert_eq!(asked("a,160,5,x"), None);
        assert_eq!(asked("-1,160,5,x"), None);
        assert_eq!(asked("1,160,0,x"), None);
        assert_eq!(asked("1,160,5, "), None);
    }

    /// `go,<seconds>,<ms>,<file>`: from the go file on, that long; the old
    /// form is read as before beside it.
    #[test]
    fn a_window_from_a_go_file_is_read() {
        assert_eq!(
            asked(" go ,30,2.5,D:\\a b,c.txt"),
            Some(Asked {
                when: When::Go(Duration::from_secs(30)),
                every: Duration::from_micros(2500),
                file: "D:\\a b,c.txt".into()
            })
        );
        assert_eq!(asked("GO,0.5,5,x").map(|a| a.when), Some(When::Go(Duration::from_millis(500))));
        assert_eq!(asked("go,0,5,x"), None);
        assert_eq!(asked("go,-3,5,x"), None);
        assert_eq!(asked("go,30,0,x"), None);
        assert_eq!(asked("go,30,5"), None);
        assert_eq!(asked("go,x,5,y"), None);
        assert_eq!(asked("gone,30,5,x"), None);
        let all: Vec<_> = "go,30,5,a.txt;100,130,1,b.txt;bad".split(';').filter_map(asked).collect();
        assert_eq!(
            all.iter().map(|a| (a.when.clone(), a.file.as_str())).collect::<Vec<_>>(),
            [
                (When::Go(Duration::from_secs(30)), "a.txt"),
                (When::Between(Duration::from_secs(100), Duration::from_secs(130)), "b.txt")
            ]
        );
        assert_eq!(go_file("D:\\p\\profile.txt"), PathBuf::from("D:\\p\\profile.txt.go"));
    }

    /// At its first choice a thread counts its whole time so far; then what
    /// it ran since; a reading that went down (an ended thread under Wine)
    /// counts nothing and leaves its time as it was.
    #[test]
    fn a_threads_time_never_goes_down() {
        let mut t = Thread {
            handle: std::ptr::null_mut(),
            start: String::new(),
            name: String::new(),
            first: 500,
            last: 0,
            now: 500,
            samples: 0,
        };
        assert_eq!(read_again(&mut t, 520), 520);
        assert_eq!(read_again(&mut t, 600), 80);
        assert_eq!(read_again(&mut t, 0), 0);
        assert_eq!((t.first, t.last, t.now), (500, 600, 600));
        assert_eq!(read_again(&mut t, 650), 50);
    }

    fn phase() -> u32 {
        3
    }

    /// A `go` window waits for its file, then samples for its length and
    /// writes the file `victory re profile` reads: a busy thread of this
    /// process is in it with its samples, and each module the stacks name
    /// with its size. In a process of its own: the sampler suspends every
    /// other thread of its process, and a test running beside it in the same
    /// process (a file published at the same moment) failed under Wine.
    #[test]
    fn a_go_window_waits_for_its_file_then_samples() {
        const ALONE: &str = "VICTORY_PROFILE_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = "profile::tests::a_go_window_waits_for_its_file_then_samples";
            let done = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--test-threads", "1"])
                .env(ALONE, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&done.stdout) + String::from_utf8_lossy(&done.stderr);
            assert!(done.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profile.txt").to_str().unwrap().to_owned();
        let stop = Arc::new(AtomicBool::new(false));
        let id = Arc::new(AtomicU32::new(0));
        let busy = {
            let (stop, id) = (stop.clone(), id.clone());
            std::thread::spawn(move || {
                // SAFETY: a plain query of the calling thread.
                id.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Ordering::SeqCst);
                let mut n = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(7));
                }
                n
            })
        };
        let asked = Asked {
            when: When::Go(Duration::from_millis(400)),
            every: Duration::from_millis(5),
            file: file.clone(),
        };
        let sampler = std::thread::spawn(move || profile(asked, Instant::now(), phase));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!Path::new(&file).exists(), "nothing is written before the go file");
        std::fs::write(go_file(&file), b"").unwrap();
        let went = Instant::now();
        sampler.join().unwrap();
        let took = went.elapsed();
        stop.store(true, Ordering::Relaxed);
        busy.join().unwrap();
        // The window: its length after the go file was seen (looked for every 100 ms).
        assert!(took >= Duration::from_millis(400) && took < Duration::from_secs(5), "{took:?}");
        let text = std::fs::read_to_string(&file).unwrap();
        let line = |word: &str| text.lines().find(|l| l.starts_with(&format!("{word} "))).map(str::to_owned);
        let window: Vec<f64> =
            line("window").unwrap().split(' ').skip(1).map(|w| w.parse().unwrap()).collect();
        assert!(window[0] >= 400.0 && window[0] < 5000.0, "{window:?}");
        assert_eq!(window[1], 5.0);
        let rounds: u64 = line("rounds").unwrap()[7..].parse().unwrap();
        assert!(rounds > 0);
        assert_eq!(line("phase").unwrap(), format!("phase 3 {rounds}"));
        // The busy thread: chosen, sampled in every round, and busy.
        let id = id.load(Ordering::SeqCst);
        let thread = line(&format!("thread {id}")).unwrap();
        let fields: Vec<&str> = thread.splitn(6, ' ').collect();
        assert!(fields[3].parse::<u64>().unwrap() > 0, "{thread}");
        assert_eq!(fields[4].parse::<u64>().unwrap(), rounds, "{thread}");
        let stacks: u64 = text
            .lines()
            .filter(|l| l.starts_with(&format!("stack {id} 3 ")))
            .map(|l| l.split(' ').nth(3).unwrap().parse::<u64>().unwrap())
            .sum();
        assert!(stacks > 0 && stacks <= rounds, "{stacks} of {rounds}");
        // This test's own executable is among the modules, with its SizeOfImage.
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap().to_owned();
        let size = victory_pe::ImageInfo::parse(&std::fs::read(&exe).unwrap()).unwrap().size_of_image;
        assert!(text.lines().any(|l| l == format!("module {size} {name}")), "{text}");
    }
}
