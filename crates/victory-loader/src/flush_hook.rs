//! The title's cache-line flush, handed to us (`VICTORY_FLUSH_HOOK=1`; off
//! without it): the entry of one small function of the title's becomes a
//! jump to a handler of ours.
//!
//! What the function is (game.exe 1.0.2.1, image offset +0x4e4b670, 30
//! bytes; our words for what the owner's decompile of the functions the
//! harness named showed, docs/reverse-engineering.md): a leaf that takes a
//! start and a length and writes back every 64-byte cache line from the
//! start, rounded down to a line, up to the last byte of the range. It
//! returns nothing and touches no other memory. On the console that is how
//! the processor makes bytes it has just written visible to the card; the
//! title calls it right after filling memory the card reads.
//!
//! On a PC it does nothing we need: the card reads PC memory through the
//! processor's caches' own coherence, and our layer copies the bytes itself.
//! But each call names exactly the bytes the title changed for the card.
//! With the switch, the handler (victory-gpu `flush`) is given the two
//! arguments and keeps them; the lines are not written back, which changes
//! nothing a PC can see.
//!
//! As `glass_ssr`: the site is an offset, a length and a BLAKE3 hash, never
//! bytes of the title. The hash is compared with the bytes of the mapped
//! image before anything is written; bytes that differ (another build) are
//! left alone and said so. The owner computed the hash from the executable's
//! file, read at that offset through its section table (`victory re
//! title-hash <exe> --offset 0x4e4b670 --len 30` prints the same). The
//! mapped bytes are the file's: this leaf holds no absolute address a
//! relocation could change, and a copy of the image prepared with a patch
//! over it would differ and be refused. A site whose hash is empty (one not
//! computed yet) is refused with a line in the log.

#[cfg(test)]
thread_local! {
    /// A test's own setting of the switch, for its thread only.
    static TEST_ASKED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// What [`say`] said on this thread.
    static SAID: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A function of the title's to hook: its offset in the image, and the
/// length and BLAKE3 hash (64 hex characters) of its bytes, compared first.
/// An empty hash is one not filled in yet: the site is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub at: usize,
    pub len: usize,
    pub hash: &'static str,
}

/// The sites, one a known build of the title, each hash from the owner's
/// `victory re title-hash`. An entry with an empty hash (a build whose hash
/// is not computed yet) is refused.
pub const SITES: [Site; 1] = [
    // game.exe 1.0.2.1 (build b99f876b74d4a77f03af5f878223b27b): the flush,
    // all 30 bytes of it.
    Site {
        at: 0x4e4b670,
        len: 30,
        hash: "64f9fc06c1b628c35b844991221fbf292eea927658a36ef001c88a9e2276732c",
    },
];

/// The jump written at the entry: `jmp [rip+0]` and the eight bytes of the
/// address it reads. It reaches any address and changes no register.
pub const JUMP_LEN: usize = 14;

/// [`JUMP_LEN`] bytes that jump to `to` from wherever they lie.
pub fn jump_to(to: usize) -> [u8; JUMP_LEN] {
    let mut code = [0u8; JUMP_LEN];
    code[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    code[6..].copy_from_slice(&(to as u64).to_le_bytes());
    code
}

/// What became of a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hooked {
    Done,
    /// The site's hash is not filled in: nothing was read or written.
    NoHash,
    /// Its bytes are not the ones expected: left alone.
    Differs,
    Failed(&'static str),
}

/// `VICTORY_FLUSH_HOOK`: `1` (or `on`, `true`) asks for the hook; unset or
/// anything else leaves the title as it is.
pub fn parse(set: Option<&str>) -> bool {
    matches!(set.map(str::trim), Some("1" | "on" | "true"))
}

/// The switch, read once.
pub fn asked() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ASKED.with(std::cell::Cell::get) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse(std::env::var("VICTORY_FLUSH_HOOK").ok().as_deref()))
}

/// Whether `there` are the bytes `site` expects: of its length, of its hash.
/// Never for a site whose hash is empty.
pub fn expected(site: &Site, there: &[u8]) -> bool {
    !site.hash.is_empty()
        && there.len() == site.len
        && blake3::hash(there).to_hex().as_str() == site.hash
}

/// Puts the log line for what became of `site` (`None`: the switch is off).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn say(site: &Site, done: Option<Hooked>) {
    let offset = format_args!("{:#x}", site.at);
    let line = match done {
        None => {
            tracing::info!(
                site = %offset,
                "flush hook: off, the title's cache-line flush left as it is \
                 (VICTORY_FLUSH_HOOK=1 turns it on)"
            );
            "off"
        }
        Some(Hooked::Done) => {
            tracing::info!(
                site = %offset,
                "flush hook: the title's cache-line flush hooked: its calls are recorded, \
                 the lines not written back (VICTORY_FLUSH_HOOK)"
            );
            "hooked"
        }
        Some(Hooked::NoHash) => {
            tracing::warn!(
                site = %offset,
                len = site.len,
                "flush hook: not hooked, the expected hash of the title's bytes there is not \
                 filled in yet (victory re title-hash prints it)"
            );
            "no hash"
        }
        Some(Hooked::Differs) => {
            tracing::warn!(
                site = %offset,
                "flush hook: not hooked, the title's bytes there are not the ones expected \
                 (another build?)"
            );
            "another build"
        }
        Some(Hooked::Failed(why)) => {
            tracing::warn!(site = %offset, why, "flush hook: not hooked");
            "failed"
        }
    };
    #[cfg(test)]
    SAID.with(|s| s.borrow_mut().push(line));
    #[cfg(not(test))]
    let _ = line;
}

/// Makes the entry of `site`, in the image of `size` bytes at `base`, a jump
/// to `handler`, once its bytes are the ones expected. `write` puts bytes at
/// an address (the title's code is not writable as it lies). What became of
/// it, said in the log too.
///
/// # Safety
/// `size` bytes at `base` are mapped and readable, `write` can write the
/// bytes it is given, no thread runs the image's code yet, and `handler` is
/// the address of a function that takes the site's function's arguments in
/// its registers, keeps every register its caller may count on, and stays
/// for as long as the image runs.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
unsafe fn hook_with(
    base: usize,
    size: usize,
    site: &Site,
    handler: usize,
    write: impl FnOnce(usize, &[u8]) -> Result<(), &'static str>,
) -> Hooked {
    let done = (|| {
        if site.hash.is_empty() {
            return Hooked::NoHash;
        }
        if site.len < JUMP_LEN {
            return Hooked::Failed("too short for the jump");
        }
        if site.at.checked_add(site.len).is_none_or(|end| end > size) {
            return Hooked::Failed("outside the image");
        }
        let at = base + site.at;
        // SAFETY: inside the mapped image (checked above).
        let there = unsafe { std::slice::from_raw_parts(at as *const u8, site.len) };
        if !expected(site, there) {
            return Hooked::Differs;
        }
        match write(at, &jump_to(handler)) {
            Ok(()) => Hooked::Done,
            Err(why) => Hooked::Failed(why),
        }
    })();
    say(site, Some(done));
    done
}

/// [`hook_with`] if the switch asks for it; `None` (said in the log) if not,
/// with nothing read or written.
///
/// # Safety
/// As [`hook_with`].
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
unsafe fn apply_asked_with(
    base: usize,
    size: usize,
    site: &Site,
    handler: usize,
    write: impl FnOnce(usize, &[u8]) -> Result<(), &'static str>,
) -> Option<Hooked> {
    if !asked() {
        say(site, None);
        return None;
    }
    // SAFETY: by the caller.
    Some(unsafe { hook_with(base, size, site, handler, write) })
}

/// Writes `code` at `at` in the title's code: made writable for this and put
/// back, and the processor told. Under the lock every change of code takes
/// (`console_insn`): a second thread would take the loosened protection for
/// the page's own. (No title thread runs yet, so the bytes need not be
/// stored in one piece.)
///
/// # Safety
/// `code.len()` bytes at `at` are in a mapped image whose code no thread
/// runs yet.
#[cfg(windows)]
unsafe fn write_code(at: usize, code: &[u8]) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let _one = crate::console_insn::PATCHING
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut old = 0;
    // SAFETY: bytes of the mapped image, made writable for this write and
    // put back before any of its code runs.
    unsafe {
        if VirtualProtect(at as *const _, code.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("Windows would not make it writable");
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        VirtualProtect(at as *const _, code.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, code.len());
    }
    Ok(())
}

/// Hooks `site` in the image of `size` bytes at `base`.
///
/// # Safety
/// As [`hook_with`], and the image stays mapped.
#[cfg(windows)]
pub unsafe fn apply(base: usize, size: usize, site: &Site, handler: usize) -> Hooked {
    // SAFETY: `hook_with` gives it bytes of the image (by the caller).
    let write = |at: usize, code: &[u8]| unsafe { write_code(at, code) };
    // SAFETY: by the caller.
    unsafe { hook_with(base, size, site, handler, write) }
}

/// Hooks the first of [`SITES`] if `VICTORY_FLUSH_HOOK` asks for it; `None`
/// if it does not. Either way the log says what became of it. Only
/// `Some(Hooked::Done)` means the handler will be called.
///
/// # Safety
/// As [`apply`].
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize, handler: usize) -> Option<Hooked> {
    // SAFETY: `hook_with` gives it bytes of the image (by the caller).
    let write = |at: usize, code: &[u8]| unsafe { write_code(at, code) };
    // SAFETY: by the caller.
    unsafe { apply_asked_with(base, size, &SITES[0], handler, write) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny xorshift, seeded.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.next() as u8).collect()
        }
    }

    /// The switch set for this thread, for `f`.
    fn with_switch<T>(on: bool, f: impl FnOnce() -> T) -> T {
        let before = TEST_ASKED.with(|a| a.replace(Some(on)));
        let out = f();
        TEST_ASKED.with(|a| a.set(before));
        out
    }

    /// What was said on this thread since the last call.
    fn said() -> Vec<&'static str> {
        SAID.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    /// The site of `bytes` at `at`, its hash computed here.
    fn site_of(at: usize, bytes: &[u8]) -> Site {
        Site {
            at,
            len: bytes.len(),
            hash: Box::leak(blake3::hash(bytes).to_hex().to_string().into_boxed_str()),
        }
    }

    /// A write into a buffer of ours, counted.
    fn plain_write(
        writes: &std::cell::Cell<u32>,
    ) -> impl FnOnce(usize, &[u8]) -> Result<(), &'static str> + '_ {
        move |at, code| {
            writes.set(writes.get() + 1);
            // SAFETY: inside the test's buffer (the hook checked the range).
            unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len()) };
            Ok(())
        }
    }

    /// A hook of a buffer of ours, as the code does it.
    fn hook(image: &mut [u8], site: &Site, handler: usize, writes: &std::cell::Cell<u32>) -> Hooked {
        // SAFETY: the buffer is ours, readable and writable; nothing runs it.
        unsafe {
            hook_with(
                image.as_mut_ptr() as usize,
                image.len(),
                site,
                handler,
                plain_write(writes),
            )
        }
    }

    /// The negative control: the hook without its comparison of the bytes.
    fn hook_unchecked(
        image: &mut [u8],
        site: &Site,
        handler: usize,
        writes: &std::cell::Cell<u32>,
    ) -> Hooked {
        if site.len < JUMP_LEN
            || site
                .at
                .checked_add(site.len)
                .is_none_or(|end| end > image.len())
        {
            return Hooked::Failed("outside the image");
        }
        let at = image.as_mut_ptr() as usize + site.at;
        match plain_write(writes)(at, &jump_to(handler)) {
            Ok(()) => Hooked::Done,
            Err(why) => Hooked::Failed(why),
        }
    }

    #[test]
    fn the_switch() {
        for (set, on) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("off"), false),
            (Some("2"), false),
            (Some("yes"), false),
            (Some("1"), true),
            (Some(" 1 "), true),
            (Some("on"), true),
            (Some("true"), true),
        ] {
            assert_eq!(parse(set), on, "{set:?}");
        }
        assert!(with_switch(true, asked));
        assert!(!with_switch(false, asked));
    }

    /// Every site is a place, a length that holds the jump, and a hash that
    /// is empty (not filled in yet) or 64 lower-case hex characters: no
    /// bytes of the title.
    #[test]
    fn the_sites_are_hashes() {
        assert_eq!((SITES[0].at, SITES[0].len), (0x4e4b670, 30));
        for site in SITES {
            assert!(site.len >= JUMP_LEN);
            assert!(
                site.hash.is_empty()
                    || site.hash.len() == 64
                        && site
                            .hash
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "{site:?}"
            );
        }
    }

    /// The jump is `jmp [rip+0]` and the address, whatever the address.
    #[test]
    fn the_jump_holds_the_address() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        for _ in 0..1000 {
            let to = rng.next() as usize;
            let code = jump_to(to);
            assert_eq!(code[..6], [0xff, 0x25, 0, 0, 0, 0]);
            assert_eq!(u64::from_le_bytes(code[6..].try_into().unwrap()), to as u64);
        }
    }

    /// On, with the bytes expected: exactly the entry's 14 bytes change, to
    /// the jump to the handler; it is said; a second hook sees bytes that
    /// differ and changes nothing.
    #[test]
    fn on_and_matching_writes_the_jump_only() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for round in 0..2000 {
            let len = 30 + rng.below(4096);
            let mut image = rng.bytes(len);
            let at = rng.below(len - 29);
            let bytes = rng.bytes(30);
            image[at..at + 30].copy_from_slice(&bytes);
            let site = site_of(at, &bytes);
            let handler = rng.next() as usize;
            let before = image.clone();
            let writes = std::cell::Cell::new(0);
            let done = with_switch(true, || {
                // SAFETY: the buffer is ours; nothing runs it.
                unsafe {
                    apply_asked_with(
                        image.as_mut_ptr() as usize,
                        image.len(),
                        &site,
                        handler,
                        plain_write(&writes),
                    )
                }
            });
            assert_eq!(done, Some(Hooked::Done), "round {round}");
            assert_eq!(said(), ["hooked"]);
            assert_eq!(writes.get(), 1);
            let mut after = before.clone();
            after[at..at + JUMP_LEN].copy_from_slice(&jump_to(handler));
            assert_eq!(image, after, "round {round}");
            assert_eq!(hook(&mut image, &site, handler, &writes), Hooked::Differs);
            assert_eq!(said(), ["another build"]);
            assert_eq!((image, writes.get()), (after, 1));
        }
    }

    /// Off: the image is as it was, nothing is written, and that it is off is
    /// said; the same as before the hook existed, when nothing was called.
    #[test]
    fn off_leaves_the_image_untouched() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for round in 0..2000 {
            let len = 30 + rng.below(4096);
            let mut image = rng.bytes(len);
            let at = rng.below(len - 29);
            let bytes = rng.bytes(30);
            // Half of them hold the expected bytes, half do not.
            if round % 2 == 0 {
                image[at..at + 30].copy_from_slice(&bytes);
            }
            let site = site_of(at, &bytes);
            let before = image.clone();
            let writes = std::cell::Cell::new(0);
            let done = with_switch(false, || {
                // SAFETY: the buffer is ours.
                unsafe {
                    apply_asked_with(
                        image.as_mut_ptr() as usize,
                        image.len(),
                        &site,
                        0x1000,
                        plain_write(&writes),
                    )
                }
            });
            assert_eq!(done, None);
            assert_eq!(said(), ["off"]);
            assert_eq!((&image, writes.get()), (&before, 0), "round {round}");
        }
        // Not even a site outside the image is looked at.
        let mut image = vec![0u8; 8];
        let writes = std::cell::Cell::new(0);
        let done = with_switch(false, || {
            // SAFETY: the buffer is ours; nothing is read when off.
            unsafe {
                apply_asked_with(
                    image.as_mut_ptr() as usize,
                    image.len(),
                    &SITES[0],
                    0x1000,
                    plain_write(&writes),
                )
            }
        });
        assert_eq!((done, said(), writes.get()), (None, vec!["off"], 0));
    }

    /// A site whose hash is not filled in is refused whatever the bytes are,
    /// with a line: nothing read, nothing written.
    #[test]
    fn an_empty_hash_is_refused_and_said() {
        let mut rng = Rng(0x0dd0_1234_feed_5eed);
        for round in 0..500 {
            let len = 30 + rng.below(512);
            let mut image = rng.bytes(len);
            let at = rng.below(len - 29);
            let site = Site {
                at,
                len: 30,
                hash: "",
            };
            assert!(!expected(&site, &image[at..at + 30]));
            let before = image.clone();
            let writes = std::cell::Cell::new(0);
            assert_eq!(hook(&mut image, &site, 0x1000, &writes), Hooked::NoHash);
            assert_eq!(said(), ["no hash"]);
            assert_eq!((&image, writes.get()), (&before, 0), "round {round}");
        }
        // Not even where the site lies outside the image (nothing is read).
        let mut image = vec![0u8; 8];
        let writes = std::cell::Cell::new(0);
        let done = with_switch(true, || {
            // SAFETY: the buffer is ours; nothing is read for an empty hash.
            unsafe {
                apply_asked_with(
                    image.as_mut_ptr() as usize,
                    image.len(),
                    &SITES[0],
                    0x1000,
                    plain_write(&writes),
                )
            }
        });
        if SITES[0].hash.is_empty() {
            assert_eq!(
                (done, said(), writes.get()),
                (Some(Hooked::NoHash), vec!["no hash"], 0)
            );
        } else {
            // (Once the hash is filled in: the site is outside this image.)
            assert_eq!(done, Some(Hooked::Failed("outside the image")));
        }
        // No bytes hash to the empty string, nor to anything that is not a hash.
        for hash in ["", "0", "not a hash"] {
            let site = Site {
                at: 0,
                len: 30,
                hash,
            };
            assert!(!expected(&site, &[0u8; 30]));
        }
    }

    /// Bytes that differ (another build): every image of a seeded set is left
    /// as it was, nothing written, and that is said. `Err` names the first
    /// case that was not.
    fn another_build_left_alone(
        hook: impl Fn(&mut [u8], &Site, usize, &std::cell::Cell<u32>) -> Hooked,
    ) -> Result<(), String> {
        let mut rng = Rng(0xd1b5_4a32_d192_ed03);
        let mut cases: Vec<(Vec<u8>, Site)> = Vec::new();
        // Each one of the 30 bytes changed, by every bit.
        let bytes = rng.bytes(30);
        for i in 0..30 {
            for bit in 0..8 {
                let mut image = rng.bytes(96);
                image[24..54].copy_from_slice(&bytes);
                image[24 + i] ^= 1 << bit;
                cases.push((image, site_of(24, &bytes)));
            }
        }
        // The expected bytes one place off, and seeded images of other bytes.
        let mut image = rng.bytes(96);
        image[25..55].copy_from_slice(&bytes);
        cases.push((image, site_of(24, &bytes)));
        for _ in 0..2000 {
            let len = 30 + rng.below(512);
            let at = rng.below(len - 29);
            let bytes = rng.bytes(30);
            cases.push((rng.bytes(len), site_of(at, &bytes)));
        }
        for (n, (mut image, site)) in cases.into_iter().enumerate() {
            let before = image.clone();
            let writes = std::cell::Cell::new(0);
            let done = hook(&mut image, &site, 0x7fff_0000_1000, &writes);
            if done != Hooked::Differs || image != before || writes.get() != 0 {
                return Err(format!("case {n}: {done:?}, {} writes", writes.get()));
            }
        }
        Ok(())
    }

    #[test]
    fn another_build_is_left_alone_and_said() {
        said();
        assert_eq!(another_build_left_alone(hook), Ok(()));
        let lines = said();
        assert!(lines.len() > 2000 && lines.iter().all(|l| *l == "another build"));
    }

    /// The negative control: a hook that does not compare the bytes fails
    /// the test above.
    #[test]
    fn a_hook_without_the_comparison_fails_another_build() {
        assert!(another_build_left_alone(hook_unchecked).is_err());
    }

    /// A site that does not fit in the image, or cannot hold the jump, is
    /// not read: said, and left.
    #[test]
    fn outside_the_image_or_too_short() {
        let bytes = Rng(11).bytes(30);
        let writes = std::cell::Cell::new(0);
        for (len, at) in [(29, 0), (30, 1), (64, 35), (64, usize::MAX - 4)] {
            let mut image = vec![0u8; len];
            assert_eq!(
                hook(&mut image, &site_of(at, &bytes), 0x1000, &writes),
                Hooked::Failed("outside the image")
            );
            assert_eq!(said(), ["failed"]);
            assert!(image.iter().all(|&b| b == 0));
        }
        let mut image = bytes.clone();
        let before = image.clone();
        assert_eq!(
            hook(&mut image, &site_of(0, &bytes[..13]), 0x1000, &writes),
            Hooked::Failed("too short for the jump")
        );
        assert_eq!(said(), ["failed"]);
        assert_eq!((image, writes.get()), (before, 0));
    }

    /// What the synthetic function's hook was called with.
    #[cfg(windows)]
    static SEEN: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

    #[cfg(windows)]
    extern "win64" fn seen(start: usize, length: usize) {
        SEEN.lock().unwrap().push((start, length));
    }

    /// The real hook: a 30-byte function of our own in executable memory
    /// that is not writable as it lies. Before the hook it runs as written;
    /// hooked, each call of it reaches the handler with its two arguments,
    /// and the page's protection is put back. Another function beside it,
    /// of other bytes, is left alone.
    #[cfg(windows)]
    #[test]
    fn a_synthetic_function_is_hooked_and_its_calls_seen() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ,
            PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery,
        };
        // Our own function, nothing of the title's: `lea rax, [rcx+rdx]`,
        // `ret`, and one-byte no-ops up to 30 bytes.
        let mut body = vec![0x48, 0x8d, 0x04, 0x11, 0xc3];
        body.resize(30, 0x90);
        // The same but for `lea rax, [rdx+rcx]`: other bytes.
        let mut other = body.clone();
        other[3] = 0x0a;
        // SAFETY: fresh memory of our own, run only as the code written here.
        unsafe {
            let place = VirtualAlloc(
                std::ptr::null(),
                0x10000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            ) as *mut u8;
            assert!(!place.is_null());
            // (`int3` wherever the test's code is not.)
            std::ptr::write_bytes(place, 0xcc, 0x10000);
            std::ptr::copy_nonoverlapping(body.as_ptr(), place.add(0x1230), 30);
            std::ptr::copy_nonoverlapping(other.as_ptr(), place.add(0x2230), 30);
            let mut old = 0;
            assert!(VirtualProtect(place as *const _, 0x10000, PAGE_EXECUTE_READ, &mut old) != 0);
            let before = std::slice::from_raw_parts(place, 0x10000).to_vec();
            type Function = extern "win64" fn(usize, usize) -> usize;
            let function: Function = std::mem::transmute(place.add(0x1230));
            let beside: Function = std::mem::transmute(place.add(0x2230));
            assert_eq!(function(0x4000, 0x123), 0x4123);
            said();
            SEEN.lock().unwrap().clear();
            let handler = seen as extern "win64" fn(usize, usize) as usize;
            assert_eq!(
                apply(place as usize, 0x10000, &site_of(0x1230, &body), handler),
                Hooked::Done
            );
            assert_eq!(
                apply(place as usize, 0x10000, &site_of(0x2230, &body), handler),
                Hooked::Differs
            );
            let empty = Site {
                at: 0x2230,
                len: 30,
                hash: "",
            };
            assert_eq!(
                apply(place as usize, 0x10000, &empty, handler),
                Hooked::NoHash
            );
            assert_eq!(said(), ["hooked", "another build", "no hash"]);
            let after = std::slice::from_raw_parts(place, 0x10000);
            let mut expected = before.clone();
            expected[0x1230..0x1230 + JUMP_LEN].copy_from_slice(&jump_to(handler));
            assert!(after == expected.as_slice());
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
            assert!(VirtualQuery(place.add(0x1232) as *const _, &mut info, size) != 0);
            assert_eq!(info.Protect, PAGE_EXECUTE_READ);
            // Hooked: the calls reach the handler; the function beside runs as written.
            for (start, length) in [(0x7000_0040usize, 0x80usize), (0x1_2345_6789, 1), (64, 0)] {
                function(start, length);
            }
            assert_eq!(beside(0x4000, 0x123), 0x4123);
            assert_eq!(
                *SEEN.lock().unwrap(),
                [(0x7000_0040, 0x80), (0x1_2345_6789, 1), (64, 0)]
            );
            VirtualFree(place.cast(), 0, MEM_RELEASE);
        }
    }
}
