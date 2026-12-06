//! The engine's root view setters, seen (`VICTORY_ROOT_SIZE=<file>`; off
//! without it): each setter stores a root shader resource view's address
//! and its size in the recording context before the bind. The bind itself
//! carries the address only, so the layer takes a root view as all that is
//! left of its buffer and brings all of that up to date for every draw.
//! With the setters detoured (`crate::detour`), the layer is told the size
//! (victory-gpu `rootsize`).
//!
//! The idea and the two setters are larp's (gamingwithhomie/larp
//! `crates/larp-gpu/src/rootsize.rs`, GPL-3.0); larp replaces the setters
//! whole, here they are run as they are and the context read afterwards.
//!
//! **Where the sites are.** Not in this repository: the file the switch
//! names holds one line per setter (`#` starts a comment):
//!
//! ```text
//! <graphics|compute> <offset> <len> <blake3> <rip offsets|-> <address at> <size at>
//! ```
//!
//! offset: the setter's offset in the image; len: the bytes the jump
//! displaces (whole instructions); blake3: the hash of those bytes
//! (`victory re title-hash <exe> --offset <offset> --len <len>`); rip
//! offsets: comma-separated offsets of RIP-relative displacements in them;
//! address at / size at: where in the context the setter stores the two.
//! Numbers are decimal or 0x hex. A line whose bytes do not hash to its
//! hash (another build) is left alone and said so.

use std::sync::atomic::AtomicUsize;

/// One setter of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub compute: bool,
    pub at: usize,
    pub len: usize,
    pub hash: String,
    pub rip: Vec<usize>,
    pub address_at: usize,
    pub size_at: usize,
}

fn number(s: &str) -> Option<usize> {
    match s.strip_prefix("0x") {
        Some(h) => usize::from_str_radix(&h.replace('_', ""), 16).ok(),
        None => s.parse().ok(),
    }
}

/// The sites of the file's text; an error names the first bad line.
pub fn parse(text: &str) -> Result<Vec<Site>, String> {
    let mut sites = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let bad = || {
            format!(
                "line {}: expected `<graphics|compute> <offset> <len> <blake3> <rip|-> <address at> <size at>`",
                n + 1
            )
        };
        let f: Vec<&str> = line.split_whitespace().collect();
        let [kind, at, len, hash, rip, address_at, size_at] = f[..] else {
            return Err(bad());
        };
        let compute = match kind {
            "graphics" => false,
            "compute" => true,
            _ => return Err(bad()),
        };
        let rip = if rip == "-" {
            Vec::new()
        } else {
            rip.split(',')
                .map(number)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(bad)?
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        sites.push(Site {
            compute,
            at: number(at).ok_or_else(bad)?,
            len: number(len).ok_or_else(bad)?,
            hash: hash.to_ascii_lowercase(),
            rip,
            address_at: number(address_at).ok_or_else(bad)?,
            size_at: number(size_at).ok_or_else(bad)?,
        });
    }
    Ok(sites)
}

/// What the layer gives for each kind: its handler, where the original goes,
/// and a call telling it the context offsets once the detour is placed.
pub struct Handlers<'a> {
    pub handler: [usize; 2],
    pub original: [&'a AtomicUsize; 2],
    pub placed: &'a dyn Fn(bool, usize, usize),
}

/// Reads the file `VICTORY_ROOT_SIZE` names and detours each setter whose
/// bytes match, in the image of `size` bytes at `base`. Returns how many
/// were placed (0 with the switch unset). Every outcome goes to the log.
///
/// # Safety
/// The image is mapped at `base` and none of its code runs yet; the
/// handlers have the setters' signature (`(context, address, size) -> size`,
/// win64) and live for the process.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize, h: &Handlers) -> usize {
    let Some(path) = std::env::var_os("VICTORY_ROOT_SIZE") else {
        return 0;
    };
    let sites = match std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| parse(&t))
    {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(file = ?path, "root size: the sites file is not usable, nothing hooked: {e}");
            return 0;
        }
    };
    let mut placed = 0;
    for s in &sites {
        let kind = if s.compute { "compute" } else { "graphics" };
        let offset = format_args!("{:#x}", s.at);
        if s.at.checked_add(s.len).is_none_or(|end| end > size) {
            tracing::warn!(kind, site = %offset, "root size: setter outside the image, left alone");
            continue;
        }
        // SAFETY: inside the mapped image (checked above).
        let there = unsafe { std::slice::from_raw_parts((base + s.at) as *const u8, s.len) };
        if blake3::hash(there).to_hex().as_str() != s.hash {
            tracing::warn!(kind, site = %offset, "root size: setter bytes differ from the file's hash (another build?), left alone");
            continue;
        }
        let i = usize::from(s.compute);
        // SAFETY: matched bytes of the title's function (whole instructions by
        // the file's word); the handler by the caller.
        match unsafe {
            crate::detour::detour(base + s.at, s.len, &s.rip, h.handler[i], h.original[i])
        } {
            Ok(()) => {
                (h.placed)(s.compute, s.address_at, s.size_at);
                placed += 1;
                tracing::info!(kind, site = %offset, "root size: setter detoured (VICTORY_ROOT_SIZE)");
            }
            Err(why) => {
                tracing::warn!(kind, site = %offset, "root size: setter not detoured: {why}")
            }
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines_and_refuses_bad_ones() {
        let h = "a".repeat(64);
        let text = format!(
            "# sites\ngraphics 0x10 7 {h} - 0xda40 0xda60\ncompute 32 7 {h} 3 0xdac0 0xdae0 # c\n"
        );
        let s = parse(&text).unwrap();
        assert_eq!(s.len(), 2);
        assert!(!s[0].compute && s[0].at == 0x10 && s[0].rip.is_empty() && s[0].size_at == 0xda60);
        assert!(s[1].compute && s[1].at == 32 && s[1].rip == [3]);
        assert!(parse("graphics 0x10 7 xyz - 1 2").is_err());
        assert!(parse(&format!("vertex 0x10 7 {h} - 1 2")).is_err());
        assert!(parse(&format!("graphics 0x10 7 {h} -")).is_err());
    }
}
