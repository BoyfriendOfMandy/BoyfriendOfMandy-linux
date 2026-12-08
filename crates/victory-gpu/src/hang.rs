//! The hang report and the check of raw root views (diagnostics builds): which work, and which address, a GPU page
//! fault comes from.
//!
//! Under `VICTORY_ARCH=new` the card stops every minute or two on a page fault of one shader instruction (NVIDIA's Xid
//! 13, the same warp PC in every run), and nothing outside the layer names the draw or dispatch: vkd3d-proton's
//! device-removed data is a stub and its breadcrumbs need a trace build. Of what the layer binds, only a raw root view
//! (a shader resource or unordered access view given by address,
//! `Set{Compute,Graphics}Root{ShaderResource,UnorderedAccess}View`) reaches memory no descriptor bounds: vkd3d-proton
//! hands the shader a plain address. So:
//!
//! - every host buffer the layer makes is booked by its GPU range from when it is made until it is destroyed
//!   ([`made`], at the chokepoints where buffers are made and named; [`books::Registry`]);
//! - each list notes, as it is recorded, the pipelines set on it and every raw root view bound: what the view is for,
//!   the pipeline, the address and how far the shader may reach ([`Binds`]); a submission takes its lists' notes in
//!   the order they run, and the last 64 submissions are kept ([`sent`]; [`books::Ring`]);
//! - with `VICTORY_ARCH_CHECK=1` a raw root view that lies outside every live buffer is said as it is bound, once per
//!   tag and pipeline ([`books::Checker`]);
//! - a thread reads the queues' fences four times a second; when the card has finished nothing for 2 s with work
//!   outstanding, it says the oldest submission not finished, its lists, their pipelines and raw root views, and of
//!   each view whether a live buffer holds it now, or which buffer, gone since, it was taken from ([`books::Watch`],
//!   [`books::report`]).
//!
//! On in diagnostics builds unless `VICTORY_HANG_REPORT=0` (which turns the check of raw root views off too: it needs
//! the registry). Without the feature nothing of it is built but what the call sites see: [`Binds`] is empty and every
//! function returns at once. With it on, a list pays one push for each raw root view bound and each pipeline set.

#[cfg(feature = "diagnostics")]
pub(crate) mod books;

#[cfg(feature = "diagnostics")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "diagnostics")]
pub(crate) use books::Listed;

/// Whether the report is kept: in a diagnostics build unless `VICTORY_HANG_REPORT=0`, read once.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VICTORY_HANG_REPORT").is_none_or(|v| v != "0"))
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        false
    }
}

/// What a raw root view is for: the pass and the view's part in it, and for one of the title's root views its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) struct Tag {
    what: &'static str,
    slot: Option<u32>,
}

impl Tag {
    /// A view of ours: `what` it is for.
    pub(crate) const fn of(what: &'static str) -> Tag {
        Tag { what, slot: None }
    }

    /// A view `what` of slot (or root parameter) `slot`.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) const fn slot(what: &'static str, slot: u32) -> Tag {
        Tag { what, slot: Some(slot) }
    }
}

#[cfg(feature = "diagnostics")]
impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.slot {
            Some(slot) => write!(f, "{} slot {slot}", self.what),
            None => f.write_str(self.what),
        }
    }
}

/// What kind of list a submission runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) enum Kind {
    /// A host list of one of the title's lists: a part of its submission.
    #[default]
    Title,
    /// What a host list's submission makes ready ahead of it: the textures' states, a twin's copy, a texture's detile.
    Prelude,
    /// The layer's sends ahead of a submission's lists: what changed of the copies in the card's memory, and their
    /// hashes made again.
    Sends,
    /// A list of the layer's own: the compare of the copies in the card's memory, steps done on the card, uploads of
    /// mip levels, timestamps, the layer's passes run on a list of their own.
    Own,
    /// The fetch of what shaders wrote in copies in the card's memory, as a settle makes it.
    Fetch,
    /// The relay's fetch of the same (`VICTORY_RELAY`).
    RelayFetch,
    /// The present's copy.
    Present,
}

impl Kind {
    /// Its name in the report.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Title => "title part",
            Kind::Prelude => "prelude",
            Kind::Sends => "sends",
            Kind::Own => "our own",
            Kind::Fetch => "fetch",
            Kind::RelayFetch => "relay fetch",
            Kind::Present => "present",
        }
    }
}

/// What a list notes for the report as it is recorded: the pipelines set on it and the raw root views bound
/// ([`books::Record`]), and what kind of list it is. A host list has its own ([`crate::host::HostList::binds`]); a
/// list of the layer's that is no host list notes into one made for it. Empty, and every method nothing, without the
/// report (and in a build without diagnostics).
#[derive(Default)]
pub(crate) struct Binds {
    #[cfg(feature = "diagnostics")]
    open: Mutex<Open>,
}

/// A list's notes.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct Open {
    /// What was recorded since the list was reset, or since its notes were sent.
    record: books::Record,
    /// What was sent of it, taken at its first submission ([`Binds::listed`]): a list submitted again without a reset
    /// sends the same.
    sent: Option<Arc<books::Record>>,
    kind: Kind,
    label: &'static str,
}

#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
impl Binds {
    #[cfg(feature = "diagnostics")]
    fn open(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The list is of `kind`, and is `label` of ours (empty for none): from now on, its resets included.
    #[inline]
    pub(crate) fn set_kind(&self, kind: Kind, label: &'static str) {
        #[cfg(feature = "diagnostics")]
        if on() {
            let mut open = self.open();
            (open.kind, open.label) = (kind, label);
        }
    }

    /// A pipeline of ours, `name`, is set on the list.
    #[inline]
    pub(crate) fn ours(&self, name: &'static str) {
        #[cfg(feature = "diagnostics")]
        if on() {
            self.open().record.ours(name);
        }
    }

    /// A pipeline of the title's, named `name` as the logs name it, is set on the list (or binds what follows: noted
    /// again only if another was set since).
    #[inline]
    pub(crate) fn title(&self, name: &std::sync::Arc<str>) {
        #[cfg(feature = "diagnostics")]
        if on() {
            self.open().record.title(name);
        }
    }

    /// A raw root view of `tag` is bound at `address`, `extent` bytes of which the shader may reach (0: not known).
    /// With `VICTORY_ARCH_CHECK=1` it is checked against the live buffers.
    #[inline]
    pub(crate) fn raw(&self, tag: Tag, address: u64, extent: u64) {
        #[cfg(feature = "diagnostics")]
        if on() {
            bound(self.open(), tag, address, extent);
        }
    }

    /// [`Binds::raw`] for a view of the title's pipeline `name` (noted first if another was set since: the layer's
    /// own passes set theirs between the title's draws).
    #[inline]
    pub(crate) fn raw_title(&self, name: &std::sync::Arc<str>, tag: Tag, address: u64, extent: u64) {
        #[cfg(feature = "diagnostics")]
        if on() {
            let mut open = self.open();
            open.record.title(name);
            bound(open, tag, address, extent);
        }
    }

    /// The list is reset: what it noted goes (its kind stays).
    #[inline]
    pub(crate) fn reset(&self) {
        #[cfg(feature = "diagnostics")]
        if on() {
            let mut open = self.open();
            open.record = books::Record::default();
            open.sent = None;
        }
    }

    /// The list goes to the card: what it noted, as its submission keeps it. What was noted before is sent again by a
    /// list submitted again without a reset.
    #[cfg(feature = "diagnostics")]
    pub(crate) fn listed(&self) -> Listed {
        let mut open = self.open();
        let more = std::mem::take(&mut open.record);
        let record = match open.sent.take() {
            Some(sent) if more.is_empty() => sent,
            Some(sent) => {
                let mut all = (*sent).clone();
                all.append(more);
                Arc::new(all)
            }
            None => Arc::new(more),
        };
        open.sent = Some(record.clone());
        Listed { kind: open.kind, label: open.label, record }
    }

    /// [`Binds::listed`] as a list of `kind`, `label` (one of ours that is no host list).
    #[cfg(feature = "diagnostics")]
    pub(crate) fn listed_as(&self, kind: Kind, label: &'static str) -> Listed {
        Listed { kind, label, ..self.listed() }
    }
}

/// [`Binds::raw`] into the notes `open`, which are let go before the check.
#[cfg(feature = "diagnostics")]
fn bound(mut open: std::sync::MutexGuard<'_, Open>, tag: Tag, address: u64, extent: u64) {
    open.record.bind(tag, address, extent);
    if crate::check::on() {
        let pipe = open.record.current().cloned();
        drop(open);
        checked(tag, pipe.as_ref(), address, extent);
    }
}

/// The host buffers alive and gone.
#[cfg(feature = "diagnostics")]
static REGISTRY: Mutex<Option<books::Registry>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
fn registry<T>(f: impl FnOnce(&mut books::Registry) -> T) -> T {
    f(REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// The check of raw root views' findings so far.
#[cfg(feature = "diagnostics")]
static CHECKER: Mutex<Option<books::Checker>> = Mutex::new(None);

/// The check of a raw root view as it is bound ([`books::Checker`]): a finding is said and counted in the frame log
/// (`crate::tiers::Count::CheckFindings`).
#[cfg(feature = "diagnostics")]
fn checked(tag: Tag, pipe: Option<&books::Pipe>, address: u64, extent: u64) {
    let text = {
        let registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        // (Nothing booked yet: nothing to tell a view by.)
        let Some(registry) = registry.as_ref() else {
            return;
        };
        CHECKER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(Default::default)
            .bound(registry, tag, pipe, address, extent)
    };
    if let Some(text) = text {
        tracing::warn!("{text}");
        crate::tiers::count(crate::tiers::Count::CheckFindings, 1);
    }
}

#[cfg(windows)]
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// The layer made `resource`, `what` it is: if it is a buffer, its GPU range is booked as live until it is destroyed
/// (a private-data notice on it says when, `crate::book::when_gone`). Made again (a buffer named after it was made,
/// `crate::host::name`): `what` names it from then on. Nothing without the report.
#[cfg(windows)]
#[inline]
#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
pub(crate) fn made(resource: &ID3D12Resource, what: &str) {
    #[cfg(feature = "diagnostics")]
    if on() {
        made_on(resource, what);
    }
}

/// [`made`] with the report on.
#[cfg(all(windows, feature = "diagnostics"))]
fn made_on(resource: &ID3D12Resource, what: &str) {
    use windows::core::Interface;
    /// The key of the private data that tells when a booked buffer goes.
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x6b1e_93c4_0d2a_4f57_9a61_e2c8_5d10_7f3b);
    let Some(range) = crate::check::slots::range_of(resource) else {
        return;
    };
    let object = resource.as_raw() as usize;
    let now = crate::host::now_ms();
    let Some(id) = registry(|r| r.made(object, range, what, now)) else {
        return;
    };
    let Ok(as_object) = resource.cast::<windows::Win32::Graphics::Direct3D12::ID3D12Object>() else {
        return;
    };
    if !crate::book::when_gone(&as_object, &KEY, id, object, gone) {
        // (Booked for good: a buffer whose end cannot be told is taken as alive, so that nothing is blamed on it.)
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("hang report: a host buffer takes no private data: its destruction is not told"));
    }
}

/// The buffer booked as `id`, of the interface pointer `object`, is destroyed.
#[cfg(all(windows, feature = "diagnostics"))]
fn gone(id: u64, object: usize) {
    let now = crate::host::now_ms();
    registry(|r| r.gone(id, object, now));
}

/// The value last signalled behind what went to each host queue (direct, compute) that the report knows of.
#[cfg(feature = "diagnostics")]
static LAST: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The last submissions sent.
#[cfg(feature = "diagnostics")]
static RING: Mutex<books::Ring> = Mutex::new(books::Ring::new());

/// Lists of the layer's that went to the card ahead of the submission being prepared, outside it (its sends,
/// `Host::card_before`): the submission takes them first ([`take_ahead`]). Under the submission lock.
#[cfg(feature = "diagnostics")]
static AHEAD: Mutex<Vec<Listed>> = Mutex::new(Vec::new());

/// `listed` went to the card just now, ahead of the submission being prepared ([`AHEAD`]).
#[cfg(feature = "diagnostics")]
pub(crate) fn ahead(listed: Listed) {
    if on() {
        AHEAD.lock().unwrap_or_else(|e| e.into_inner()).push(listed);
    }
}

/// What went to the card ahead of the submission being prepared ([`ahead`]), in order.
#[cfg(feature = "diagnostics")]
pub(crate) fn take_ahead() -> Vec<Listed> {
    std::mem::take(&mut *AHEAD.lock().unwrap_or_else(|e| e.into_inner()))
}

/// `lists` went to the card as submission `number` (or a fetch after it), in that order, and `done_at` was signalled
/// behind them on each host queue's fence (direct, compute; 0: nothing went there). Kept in the ring, and the
/// watchdog started with the first.
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn sent(number: u64, done_at: [u64; 2], lists: Vec<Listed>) {
    use std::sync::atomic::Ordering;
    if !on() {
        return;
    }
    for (last, value) in LAST.iter().zip(done_at) {
        last.fetch_max(value, Ordering::AcqRel);
    }
    let at = crate::host::now_ms();
    RING.lock().unwrap_or_else(|e| e.into_inner()).push(books::Sent { number, done_at, at, lists });
    static WATCHING: std::sync::Once = std::sync::Once::new();
    WATCHING.call_once(|| {
        let _ = std::thread::Builder::new().name("hang watch".into()).spawn(watch);
    });
}

/// `f` of what `lock` holds, had with `try_lock`, tried every 10 ms for 200 ms: `None` if it stayed locked.
#[cfg(feature = "diagnostics")]
fn had<T, R>(lock: &Mutex<T>, f: impl FnOnce(&T) -> R) -> Option<R> {
    for _ in 0..20 {
        match lock.try_lock() {
            Ok(held) => return Some(f(&held)),
            Err(std::sync::TryLockError::Poisoned(held)) => return Some(f(&held.into_inner())),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    None
}

/// The watchdog's thread: every 250 ms the queues' fences against the values last sent to them ([`books::Watch`]);
/// at a stall, the report, at ERROR.
///
/// It takes no lock a stuck submitting thread may hold forever (the submission lock `Host::submitted` is held across a
/// wait for the card): the fences are read with `ID3D12Fence::GetCompletedValue`, the values sent are atomics
/// ([`LAST`]), and the ring and the registry are had with `try_lock` ([`had`]), which gives up after 200 ms and says
/// what it could not have. Their locks are only ever held for a push or a lookup.
#[cfg(all(windows, feature = "diagnostics"))]
fn watch() {
    use std::sync::atomic::Ordering;
    let mut watch = books::Watch::new(crate::host::now_ms());
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let Some(host) = crate::host::host_made() else {
            continue;
        };
        let completed = host.completed_now();
        let sent = [LAST[0].load(Ordering::Acquire), LAST[1].load(Ordering::Acquire)];
        let now = crate::host::now_ms();
        let stuck = watch.look(now, completed, sent);
        for (seen, value) in SEEN.iter().zip(watch.completed()) {
            seen.store(value, Ordering::Release);
        }
        let Some(stuck) = stuck else {
            continue;
        };
        tell(&books::Stall { failed: None, now, stuck, completed: watch.completed(), sent, lost: completed.contains(&u64::MAX) });
    }
}

/// What each host queue's fence (direct, compute) had completed at the watchdog's last look, a lost device's left as
/// they were before: for a report made at a failure ([`failed`]).
#[cfg(all(windows, feature = "diagnostics"))]
static SEEN: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The report of `stall`, at ERROR. It takes the ring and the registry with `try_lock` only ([`had`]).
#[cfg(all(windows, feature = "diagnostics"))]
fn tell(stall: &books::Stall) {
    let ring: Option<Vec<books::Sent>> = had(&RING, |r| r.sent().iter().cloned().collect());
    if ring.is_none() {
        tracing::error!("hang report (VICTORY_HANG_REPORT): the submissions kept could not be had (their lock stayed busy)");
    }
    let ring = ring.unwrap_or_default();
    let lines = had(&REGISTRY, |r| books::report(stall, &ring, r.as_ref())).unwrap_or_else(|| books::report(stall, &ring, None));
    for line in lines {
        tracing::error!("{line}");
    }
}

/// A host GPU call failed, `what` (`crate::host::fail`, or the device found removed): the report is made at once, since
/// the run ends before the watchdog would see a stall. Once in a process, and only once something was sent; nothing
/// without the report. It waits for no lock (the failing thread may hold the submission lock).
#[cfg_attr(not(all(windows, feature = "diagnostics")), allow(unused_variables))]
#[inline]
pub(crate) fn failed(what: &str) {
    #[cfg(all(windows, feature = "diagnostics"))]
    {
        use std::sync::atomic::Ordering;
        static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let sent = [LAST[0].load(Ordering::Acquire), LAST[1].load(Ordering::Acquire)];
        if !on() || sent == [0, 0] || TOLD.swap(true, Ordering::AcqRel) {
            return;
        }
        let read = crate::host::host_made().map(|host| host.completed_now());
        let lost = read.is_some_and(|c| c.contains(&u64::MAX));
        // A fence that reads all ones (or one not read) has completed what the watchdog last saw.
        let completed = [0usize, 1].map(|q| match read {
            Some(c) if c[q] != u64::MAX => c[q],
            _ => SEEN[q].load(Ordering::Acquire),
        });
        tell(&books::Stall { failed: Some(what.to_owned()), now: crate::host::now_ms(), stuck: 0, completed, sent, lost });
    }
}

#[cfg(all(test, feature = "diagnostics"))]
mod tests {
    use super::*;

    /// A list's notes go with its submission, kind and label kept; a list submitted again without a reset sends the
    /// same; a reset empties them and keeps the kind.
    #[test]
    fn a_list_s_notes_are_taken_at_its_submission_and_go_at_its_reset() {
        if !on() {
            return;
        }
        let binds = Binds::default();
        binds.set_kind(Kind::Present, "");
        binds.ours("compose");
        binds.raw(Tag::of("compose planes"), 0x1000, 0x100);
        let first = binds.listed();
        assert_eq!((first.kind, first.label), (Kind::Present, ""));
        assert_eq!(first.record.binds().len(), 1);
        let again = binds.listed();
        assert!(Arc::ptr_eq(&first.record, &again.record), "submitted again: the same notes");
        binds.reset();
        let after = binds.listed();
        assert!(after.record.is_empty());
        assert_eq!(after.kind, Kind::Present, "the kind stays");
        let own = Binds::default().listed_as(Kind::Sends, "copies in the card's memory brought up to date");
        assert_eq!((own.kind, own.label), (Kind::Sends, "copies in the card's memory brought up to date"));
    }

    /// `had` gives up on a lock held elsewhere, and has one that is free.
    #[test]
    fn the_watchdog_waits_for_no_lock() {
        let lock = Mutex::new(5);
        let held = lock.lock().unwrap();
        let began = std::time::Instant::now();
        assert_eq!(had(&lock, |v| *v), None);
        assert!(began.elapsed() < std::time::Duration::from_secs(2));
        drop(held);
        assert_eq!(had(&lock, |v| *v + 1), Some(6));
    }
}
