//! Clamps of many executions in one pass: the arguments of every indirect
//! execution between two points where they may change are bounded together,
//! at the first of them.
//!
//! The executions that come after it are not known yet when the pass is
//! recorded, so it reads what to clamp from a table of jobs in upload
//! memory, which the CPU goes on filling while the list is recorded: the
//! pass is as wide as the table and its threads past the count do nothing.
//! An execution that asks for a record already in the table (the title's
//! tile classes) reads the same clamped one.
//!
//! What the records charge the list's budget is as for records clamped
//! alone, times the executions that read them.
//!
//! At level 2 of joining (`super::merge::level`, build plan of 2026-12-06,
//! D1) a batch is wide ([`Table::new_wide`], [`room`]): its table has two
//! words more a job and room for words records carry, and its pass
//! ([`SOURCE`] with `WIDE`) also
//! - leaves a record empty when it lies past its execution's count
//!   ([`Table::place_counted`]: an execution with a count buffer or more
//!   records clamped a slot a record), and
//! - writes in front of a record the words it carries, its execution's root
//!   constants ([`Table::place_carried`], `super::carry`).
//!
//! A batch that is not wide is compiled, filled and run as before.

use windows::Win32::Graphics::Direct3D12::*;

use super::{Clamp, uav_barrier};
use crate::host::transition;

/// The jobs of one pass.
pub(crate) const JOBS: u32 = 256;
/// The bytes of its table in upload memory: the count, then the jobs.
pub(crate) const TABLE: u64 = 16 + 16 * JOBS as u64;
/// The bytes of a clamped record's place in the scratch buffer.
pub(crate) const SLOT: u32 = 32;
/// The source buffers a pass can read.
pub(crate) const SOURCES: usize = 4;
/// The most executions charged by one job: the most a record costs (2^26)
/// as often still fits 32 bits.
pub(crate) const TIMES: u32 = 31;
/// A wide table ([`Table::new_wide`]): after the jobs, two words a job (a
/// record's count, [`Table::place_counted`]), then the words records carry
/// ([`Table::place_carried`]).
pub(crate) const LIMITS: u64 = TABLE;
pub(crate) const CARRIED: u64 = LIMITS + 8 * JOBS as u64;
/// The bytes of carried records a wide batch holds, in its table and in the
/// scratch buffer after its slots.
pub(crate) const CARRY_BYTES: u32 = 8 << 10;
/// The bytes of a wide table.
pub(crate) const TABLE_WIDE: u64 = CARRIED + CARRY_BYTES as u64;
/// The most records of an execution with a count buffer or more records
/// clamped in slots of a wide batch.
pub(crate) const COUNTED_MOST: u32 = 64;

/// The bytes of the scratch buffer a batch takes: its slots, and with
/// `wide` (`super::merge::wide`: level 2 may come on in this run) the
/// carried records' room after them.
pub(crate) fn room(wide: bool) -> u32 {
    JOBS * SLOT + if wide { CARRY_BYTES } else { 0 }
}

pub(crate) const SOURCE: &str = r#"
#define RS "SRV(t0), SRV(t1), SRV(t2), SRV(t3), SRV(t4), UAV(u0), UAV(u1)"
ByteAddressBuffer src0 : register(t0);
ByteAddressBuffer src1 : register(t1);
ByteAddressBuffer src2 : register(t2);
ByteAddressBuffer src3 : register(t3);
// The count, 12 bytes of nothing, then per job: source (bits 0-1), kind
// (4-7), words (8-11) and the executions that read it (16-31); the
// record's offset in the source; its place in the scratch buffer; nothing.
ByteAddressBuffer jobs : register(t4);
RWByteAddressBuffer dst_args : register(u0);
RWByteAddressBuffer budget : register(u1);
static const uint BUDGET = 1u << 27;
static const uint GROUPS = 1u << 20;
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
uint load(uint source, uint at) {
    if (source == 0) return src0.Load(at);
    if (source == 1) return src1.Load(at);
    if (source == 2) return src2.Load(at);
    return src3.Load(at);
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    bool active = id.x < count;
    uint4 job = uint4(0, 0, 0, 0);
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = 0;
    uint words = 0;
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    // As the clamp of one execution (`super::SOURCE`) bounds them.
    if (active) {
        job = jobs.Load4(16 + id.x * 16);
        kind = (job.x >> 4) & 15;
        words = min((job.x >> 8) & 15, 5);
        for (uint w = 0; w < words; w++) {
            record[w] = load(job.x & 3, job.y + w * 4);
        }
#ifdef WIDE
        // A record of an execution with a count (`Table::place_counted`):
        // the count's offset with bit 0 set, then the count's source (bits
        // 30-31) and the record's number. Past the count it is empty.
        uint2 limit = jobs.Load2(LIMITS + id.x * 8);
        if ((limit.x & 1u) != 0 && (limit.y & 0x3fffffffu) >= load(limit.y >> 30, limit.x & ~3u)) {
            for (uint e = 0; e < 5; e++) {
                record[e] = 0;
            }
        }
#endif
        if (kind <= 1) {
            if (record[0] >= 1u << 23) {
                record[0] = 0;
                record[1] = 0;
            }
            record[1] = min(record[1], (1u << 26) / max(record[0], 1u));
            cost = record[0] * record[1];
        } else if (kind == 2) {
            uint3 g = uint3(record[0], record[1], record[2]);
            g = min(g, uint3(g.x <= WIDEST ? WIDEST : 65535u, 65535u, 65535u));
            if ((g.y != 0 && g.x > GROUPS / g.y) || (g.z != 0 && g.x * g.y > GROUPS / g.z)) {
                g = uint3(0, 0, 0);
            }
            cost = g.x * g.y * g.z * 64u;
            record[0] = g.x;
            record[1] = g.y;
            record[2] = g.z;
        } else {
            // The console supplies only X for mesh dispatches.
            if (record[0] > 65535u) {
                record[0] = 0;
                record[1] = 0;
                record[2] = 0;
            } else {
                record[1] = 1;
                record[2] = 1;
            }
            asked = record[0];
            cost = record[0] * 128u;
        }
        cost *= job.x >> 16;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && kind > 2) {
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    uint first = id.x - gi;
    uint n = count > first ? min(64u, count - first) : 0u;
    if (gi == 0 && n > 0) {
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next < c) ? (REST ? BUDGET : next) : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        uint refused = 0;
        uint biggest = 0;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at < c) ? (REST ? BUDGET : at) : (at + c);
                refused += 1 - fit;
                biggest = max(biggest, c);
            }
            fits[k] = fit;
        }
        // Diagnostics: the records that run empty for want of budget, and
        // the largest cost there was (small ones are not told).
        uint told;
        if (refused > 0) {
            budget.InterlockedAdd(12, refused, told);
        }
        if (biggest >= (1u << 22)) {
            budget.InterlockedMax(16, biggest, told);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0 && all_asked > 0) {
        uint was;
        budget.InterlockedMax(4, largest_asked, was);
        budget.InterlockedAdd(8, all_asked, was);
    }
    if (!active) {
        return;
    }
    if (fits[gi] == 0) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
#ifdef WIDE
    // The words the record carries in front of its arguments
    // (`Table::place_carried`): how many (bits 0-7), and where they are in
    // the table's room for them, in words (8-31).
    uint carried = job.w & 255u;
    for (uint c = 0; c < carried; c++) {
        dst_args.Store(job.z - (carried - c) * 4, jobs.Load(CARRIED + (job.w >> 8) * 4 + c * 4));
    }
#endif
}
"#;

/// The words of a record of `kind` (PC argument numbering).
pub(crate) fn words(kind: u32) -> Option<u32> {
    super::min_stride(kind).map(|bytes| bytes / 4)
}

/// A job's first word.
pub(crate) fn job(source: u32, kind: u32, times: u32) -> u32 {
    source | (kind << 4) | (words(kind).unwrap_or(0) << 8) | (times << 16)
}

/// The text the wide pass ([`Table::new_wide`]) is compiled from: [`SOURCE`]
/// with what it adds.
pub(crate) fn wide_source() -> String {
    format!("#define WIDE 1\n#define LIMITS {LIMITS}\n#define CARRIED {CARRIED}\n{SOURCE}")
}

/// The jobs of a pass as the CPU fills them ([`SOURCE`]), and where it
/// keeps which record is where.
#[derive(Default)]
pub(crate) struct Table {
    /// The table in upload memory ([`TABLE`] bytes).
    at: usize,
    /// The place of the first clamped record in the scratch buffer.
    base: u32,
    /// The host copies it can read, by number ([`crate::shadow::Shadow::id`];
    /// 0: none).
    sources: [u64; SOURCES],
    /// How many executions each job is charged for so far.
    times: Vec<u32>,
    /// The job of a record (source, offset, kind).
    known: std::collections::HashMap<(u32, u32, u32), u32>,
    /// A wide table ([`Table::new_wide`]): the bytes of carried records
    /// placed so far (else 0 and unused).
    wide: bool,
    carried: u32,
}

thread_local! {
    /// The lists of the table dropped last on this thread, emptied, for the
    /// next ([`Table::new`]): a pass is opened up to a thousand times a
    /// frame, and each table grew its two lists anew (per-frame review
    /// 2026-12-01).
    static SPARE: std::cell::Cell<Option<Lists>> = const { std::cell::Cell::new(None) };
}

/// A table's `times` and `known`.
type Lists = (Vec<u32>, std::collections::HashMap<(u32, u32, u32), u32>);

impl Table {
    /// A table at `at`, with no job yet.
    ///
    /// # Safety
    /// `at` is [`TABLE`] bytes of mapped upload memory, 4-byte aligned, that
    /// live until the list that reads them is recorded and is not run
    /// before.
    pub(crate) unsafe fn new(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: the caller's.
        unsafe { at.cast::<u32>().write_volatile(0) };
        // (Empty either way: [`SPARE`] holds them emptied.)
        let (times, known) = SPARE
            .try_with(std::cell::Cell::take)
            .ok()
            .flatten()
            .unwrap_or_default();
        Table {
            at: at as usize,
            base,
            sources,
            times,
            known,
            wide: false,
            carried: 0,
        }
    }

    /// A wide table at `at`, with no job yet ([`TABLE_WIDE`] bytes; its
    /// carried records go into the scratch buffer after its slots, at
    /// `base` + [`JOBS`] slots).
    ///
    /// # Safety
    /// As [`Table::new`], for [`TABLE_WIDE`] bytes.
    pub(crate) unsafe fn new_wide(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: the caller's.
        let mut table = unsafe { Table::new(at, base, sources) };
        table.wide = true;
        table
    }

    /// Writes the job `i` of `words` (and with a wide table its limit).
    ///
    /// # Safety
    /// `i` is below [`JOBS`].
    unsafe fn write_job(&self, i: u32, words: [u32; 4], limit: [u32; 2]) {
        let table = self.at as *mut u32;
        // SAFETY: inside the table ([`Table::new`], [`Table::new_wide`]).
        unsafe {
            let to = table.add(4 + 4 * i as usize);
            for (k, w) in words.into_iter().enumerate() {
                to.add(k).write_volatile(w);
            }
            if self.wide {
                let to = table.add(LIMITS as usize / 4 + 2 * i as usize);
                to.write_volatile(limit[0]);
                to.add(1).write_volatile(limit[1]);
            }
            table.write_volatile(i + 1);
        }
    }

    /// The job of a new record: its number, if there is room.
    fn next_job(&mut self) -> Option<u32> {
        let i = self.times.len() as u32;
        (i < JOBS).then(|| {
            self.times.push(1);
            i
        })
    }

    /// The source number of host copy `id`, and `offset` as the pass reads
    /// it, if it can read a record of `kind` there.
    fn source(&self, id: u64, offset: u64, kind: u32) -> Option<(u32, u32)> {
        let source = self.sources.iter().position(|&s| s == id)? as u32;
        let offset = u32::try_from(offset).ok().filter(|o| o.is_multiple_of(4))?;
        offset.checked_add(words(kind)? * 4)?;
        Some((source, offset))
    }

    /// The `records` records of an execution of `kind` with records
    /// `stride` bytes apart from `offset` of the host copy `id`, and, if it
    /// has one, its count at `count` (a host copy's number and an offset
    /// there): each the slot of a job of its own, one after the other, a
    /// record past the count left empty (wide tables only). The place of
    /// the first, or `None` with nothing placed if they do not fit.
    pub(crate) fn place_counted(
        &mut self,
        (id, offset): (u64, u64),
        (kind, stride, records): (u32, u32, u32),
        count: Option<(u64, u64)>,
    ) -> Option<u64> {
        if !self.wide || records == 0 || records > COUNTED_MOST || self.times.len() as u32 + records > JOBS {
            return None;
        }
        let last = offset.checked_add(u64::from(stride) * u64::from(records - 1))?;
        let (source, first) = self.source(id, offset, kind)?;
        self.source(id, last, kind)?;
        if !stride.is_multiple_of(4) {
            return None;
        }
        let limit = match count {
            Some((count_id, count_offset)) => {
                let count_source = self.sources.iter().position(|&s| s == count_id)? as u32;
                let at = u32::try_from(count_offset).ok().filter(|o| o.is_multiple_of(4) && o.checked_add(4).is_some())?;
                Some((count_source, at))
            }
            None => None,
        };
        let mut place = None;
        for k in 0..records {
            let i = self.next_job()?;
            let words = [job(source, kind, 1), first + k * stride, self.base + i * SLOT, 0];
            let limit = limit.map_or([0, 0], |(count_source, at)| [at | 1, count_source << 30 | k]);
            // SAFETY: fewer than [`JOBS`] jobs before it.
            unsafe { self.write_job(i, words, limit) };
            place.get_or_insert(u64::from(self.base + i * SLOT));
        }
        place
    }

    /// Whether the pass can read a record of `kind` at `offset` of the host
    /// copy `id`.
    pub(crate) fn reads(&self, id: u64, offset: u64, kind: u32) -> bool {
        self.source(id, offset, kind).is_some()
    }

    /// Whether `records` more records of `stride` bytes each fit among the
    /// carried ones (wide tables only), with a job each.
    pub(crate) fn carries(&self, records: u32, stride: u32) -> bool {
        self.wide
            && self.times.len() as u32 + records <= JOBS
            && u64::from(self.carried) + u64::from(records) * u64::from(stride) <= u64::from(CARRY_BYTES)
    }

    /// The record of `kind` at `offset` of the host copy `id`, carrying
    /// `carried` in front of its arguments, as the next of the carried
    /// records `stride` bytes apart (wide tables only, [`Table::carries`]):
    /// where it begins (its first carried word) once the pass has run.
    pub(crate) fn place_carried(&mut self, id: u64, offset: u64, kind: u32, carried: &[u32], stride: u32) -> Option<u64> {
        let n = carried.len() as u32;
        if n > 255 || !stride.is_multiple_of(4) || stride < (n + words(kind)?) * 4 || !self.carries(1, stride) {
            return None;
        }
        let (source, offset) = self.source(id, offset, kind)?;
        let i = self.next_job()?;
        let at = self.base + JOBS * SLOT + self.carried;
        let table = self.at as *mut u32;
        // SAFETY: inside the table's room for carried words ([`Table::carries`]).
        unsafe {
            let to = table.add((CARRIED as usize + self.carried as usize) / 4);
            for (k, w) in carried.iter().enumerate() {
                to.add(k).write_volatile(*w);
            }
        }
        let words = [job(source, kind, 1), offset, at + n * 4, n | (self.carried / 4) << 8];
        // SAFETY: fewer than [`JOBS`] jobs before it.
        unsafe { self.write_job(i, words, [0, 0]) };
        self.carried += stride;
        Some(u64::from(at))
    }

    /// The record of `kind` at `offset` of the host copy `id`, placed
    /// before ([`Table::place`]), is read by one execution less (its record
    /// is carried in another place): it is charged one execution less, and
    /// none when none reads it (it is still clamped).
    pub(crate) fn unplace(&mut self, id: u64, offset: u64, kind: u32) {
        let Some((source, offset)) = self.source(id, offset, kind) else {
            return;
        };
        if let Some(&i) = self.known.get(&(source, offset, kind))
            && self.times[i as usize] > 0
        {
            self.times[i as usize] -= 1;
            let table = self.at as *mut u32;
            // SAFETY: the job's own word of the table.
            unsafe { table.add(4 + 4 * i as usize).write_volatile(job(source, kind, self.times[i as usize])) };
        }
    }

    /// The place in the scratch buffer of the record of `kind` at `offset`
    /// of the host copy `id`, once the pass has run: a job of it is added if
    /// there is none. `None` if the pass cannot read that copy or has no
    /// room for another job.
    pub(crate) fn place(&mut self, id: u64, offset: u64, kind: u32) -> Option<u64> {
        let (source, offset) = self.source(id, offset, kind)?;
        let key = (source, offset, kind);
        let table = self.at as *mut u32;
        let base = self.base;
        let place = |i: u32| u64::from(base + i * SLOT);
        if let Some(&i) = self.known.get(&key)
            && self.times[i as usize] < TIMES
        {
            self.times[i as usize] += 1;
            // SAFETY: the job's own word of the table ([`Table::new`]).
            unsafe { table.add(4 + 4 * i as usize).write_volatile(job(source, kind, self.times[i as usize])) };
            return Some(place(i));
        }
        let i = self.next_job()?;
        self.known.insert(key, i);
        // SAFETY: fewer than [`JOBS`] jobs before it.
        unsafe { self.write_job(i, [job(source, kind, 1), offset, self.base + i * SLOT, 0], [0, 0]) };
        Some(place(i))
    }
}

impl Drop for Table {
    /// Leaves its lists, emptied, for the next table of the thread
    /// ([`SPARE`]).
    fn drop(&mut self) {
        let (mut times, mut known) = (
            std::mem::take(&mut self.times),
            std::mem::take(&mut self.known),
        );
        times.clear();
        known.clear();
        let _ = SPARE.try_with(|spare| spare.set(Some((times, known))));
    }
}

/// Records the pass over the table at `jobs` (a host address) into `dst`,
/// which is in state `before` and left in `INDIRECT_ARGUMENT`: after every
/// earlier shader write (the title's argument passes), before what reads
/// the clamped records.
pub(super) fn record(
    c: &Clamp,
    l: &ID3D12GraphicsCommandList,
    (dst, before): (&ID3D12Resource, D3D12_RESOURCE_STATES),
    budget: u64,
    sources: [u64; SOURCES],
    jobs: u64,
) {
    let after = transition(
        dst,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
    );
    // Under Wine (`super::narrow`): the pass waits for the compute passes
    // before it and no more (its place in `dst` is its own,
    // `HostList::batch_place`: no execution before it reads there), and
    // what reads its records waits for the pass alone.
    let narrow = super::narrow_list(l);
    // SAFETY: an open list; our root signature and pipeline; live buffers:
    // the sources and the table are read in the common state (promoted).
    unsafe {
        match &narrow {
            Some(l7) => super::wait(l7, super::COMPUTE, super::COMPUTE),
            None => l.ResourceBarrier(&[
                uav_barrier(),
                transition(dst, before, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
            ]),
        }
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        for (i, source) in sources.into_iter().enumerate() {
            l.SetComputeRootShaderResourceView(i as u32, source);
        }
        l.SetComputeRootShaderResourceView(SOURCES as u32, jobs);
        l.SetComputeRootUnorderedAccessView(SOURCES as u32 + 1, dst.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(SOURCES as u32 + 2, budget);
        l.Dispatch(JOBS.div_ceil(64), 1, 1);
        // Nothing else the pass writes is read before the next full wait
        // (the budget, by the next pass): only the records have to be there.
        match &narrow {
            Some(l7) => super::wait(l7, super::COMPUTE, super::READ),
            None => l.ResourceBarrier(&[after]),
        }
    }
}

/// What the wide pass makes of the table in `table` (its words) reading
/// `sources` (each a buffer's words), for records it leaves as they are
/// (no clamp bounds them, the budget holds them): the scratch buffer's
/// `words` words after it ran, words it did not write left as `0xdeadbeef`.
/// A model of [`SOURCE`] with `WIDE`, for the tests of what is packed where.
#[cfg(test)]
pub(crate) fn model(table: &[u32], sources: &[&[u32]], words: usize) -> Vec<u32> {
    let mut dst = vec![0xdead_beef_u32; words];
    for i in 0..table[0] as usize {
        let job = &table[4 + 4 * i..8 + 4 * i];
        let (source, n) = ((job[0] & 3) as usize, (job[0] >> 8 & 15).min(5) as usize);
        let at = job[1] as usize / 4;
        let mut record: Vec<u32> = (0..n).map(|w| sources[source][at + w]).collect();
        let limit = &table[LIMITS as usize / 4 + 2 * i..][..2];
        if limit[0] & 1 != 0 && (limit[1] & 0x3fff_ffff) >= sources[(limit[1] >> 30) as usize][(limit[0] & !3) as usize / 4] {
            record.iter_mut().for_each(|w| *w = 0);
        }
        let to = job[2] as usize / 4;
        dst[to..to + n].copy_from_slice(&record);
        let carried = (job[3] & 255) as usize;
        for c in 0..carried {
            dst[to - carried + c] = table[CARRIED as usize / 4 + (job[3] >> 8) as usize + c];
        }
    }
    dst
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`Table::place`] before wide tables (its text then), on `t`.
    fn old_place(t: &mut Table, id: u64, offset: u64, kind: u32) -> Option<u64> {
        let source = t.sources.iter().position(|&s| s == id)? as u32;
        let offset = u32::try_from(offset).ok().filter(|o| o.is_multiple_of(4))?;
        offset.checked_add(words(kind)? * 4)?;
        let key = (source, offset, kind);
        let table = t.at as *mut u32;
        let place = |i: u32| u64::from(t.base + i * SLOT);
        if let Some(&i) = t.known.get(&key)
            && t.times[i as usize] < TIMES
        {
            t.times[i as usize] += 1;
            // SAFETY: the job's own word of the table.
            unsafe { table.add(4 + 4 * i as usize).write_volatile(job(source, kind, t.times[i as usize])) };
            return Some(place(i));
        }
        let i = t.times.len() as u32;
        if i == JOBS {
            return None;
        }
        t.times.push(1);
        t.known.insert(key, i);
        // SAFETY: inside the table.
        unsafe {
            let to = table.add(4 + 4 * i as usize);
            to.write_volatile(job(source, kind, 1));
            to.add(1).write_volatile(offset);
            to.add(2).write_volatile(t.base + i * SLOT);
            to.add(3).write_volatile(0);
            table.write_volatile(i + 1);
        }
        Some(place(i))
    }

    /// A table that is not wide places every record as before wide tables:
    /// the same places and the same table in memory, for seeded records
    /// (known and not, readable and not, to the table's end).
    #[test]
    fn a_table_that_is_not_wide_places_as_before() {
        let mut seed = 0x0DE5_EED0_0000_0001;
        for _ in 0..60 {
            let mut old_memory = vec![0x1234_5678u32; TABLE as usize / 4 + 1];
            let mut new_memory = old_memory.clone();
            let sources = [1 + xorshift(&mut seed) % 3, 4, 0, 5];
            // SAFETY: the vectors hold the tables and outlive their use.
            let (mut old, mut new) = unsafe {
                (
                    Table::new(old_memory.as_mut_ptr().cast(), 512, sources),
                    Table::new(new_memory.as_mut_ptr().cast(), 512, sources),
                )
            };
            for _ in 0..xorshift(&mut seed) % 700 {
                let r = xorshift(&mut seed);
                let id = [1, 2, 3, 4, 5, 6, 0][(r % 7) as usize];
                let offset = match (r >> 8) % 8 {
                    0 => (r >> 16) % 64 * 4 + 2,
                    1 => 1 << 32,
                    _ => (r >> 16) % 48 * 4,
                };
                let kind = [0, 1, 2, 10, 3][((r >> 40) % 5) as usize];
                assert_eq!(old_place(&mut old, id, offset, kind), new.place(id, offset, kind));
            }
            assert_eq!(old_memory, new_memory);
        }
    }

    /// Executions with a count clamped in slots of a wide table: each record
    /// a slot of its own, one execution after the other, a record past its
    /// execution's count left empty, so the records that run are the sum of
    /// the counts.
    #[test]
    fn a_wide_table_runs_the_sum_of_the_counts() {
        const DISPATCH: u32 = 2;
        let mut memory = vec![0x5555_5555_u32; TABLE_WIDE as usize / 4];
        // SAFETY: the vector holds a wide table and outlives its use.
        let mut t = unsafe { Table::new_wide(memory.as_mut_ptr().cast(), 0, [1, 2, 0, 0]) };
        // Source 1: dispatch records 12 bytes apart, (k + 1) groups each;
        // source 2: counts.
        let args: Vec<u32> = (0..64u32).flat_map(|k| [k + 1, 1, 1]).collect();
        let counts = [3u32, 0, 2, 9];
        // 4 records counted 3; 3 records from record 10 counted 2; 2
        // records counted 9; 2 records counted 0; 2 records with no count.
        let places = [
            t.place_counted((1, 0), (DISPATCH, 12, 4), Some((2, 0))),
            t.place_counted((1, 120), (DISPATCH, 12, 3), Some((2, 8))),
            t.place_counted((1, 240), (DISPATCH, 12, 2), Some((2, 12))),
            t.place_counted((1, 360), (DISPATCH, 12, 2), Some((2, 4))),
            t.place_counted((1, 480), (DISPATCH, 12, 2), None),
        ];
        let slot = u64::from(SLOT);
        assert_eq!(places, [Some(0), Some(4 * slot), Some(7 * slot), Some(9 * slot), Some(11 * slot)]);
        // (The sources by their place in the table: copies 1 and 2.)
        let out = model(&memory, &[&args, &counts], (13 * SLOT) as usize / 4);
        let groups: Vec<u32> = (0..13).map(|i| out[i * SLOT as usize / 4]).collect();
        assert_eq!(groups, [1, 2, 3, 0, 11, 12, 0, 21, 22, 0, 0, 41, 42]);
        let counted = [3, 2, 2, 0, 2];
        assert_eq!(groups.iter().filter(|&&g| g != 0).count(), counted.iter().sum::<usize>(), "the counts, summed");
        // Not more than [`COUNTED_MOST`], nor a count the pass cannot read,
        // nor past the jobs; a table that is not wide places none.
        assert_eq!(t.place_counted((1, 0), (DISPATCH, 12, COUNTED_MOST + 1), None), None);
        assert_eq!(t.place_counted((1, 0), (DISPATCH, 12, 2), Some((7, 0))), None);
        assert_eq!(t.place_counted((1, 0), (DISPATCH, 12, 2), Some((2, 2))), None);
        let mut plain = vec![0u32; TABLE as usize / 4];
        // SAFETY: as above.
        let mut p = unsafe { Table::new(plain.as_mut_ptr().cast(), 0, [1, 2, 0, 0]) };
        assert_eq!(p.place_counted((1, 0), (DISPATCH, 12, 2), None), None);
        let used = memory[0];
        for _ in 0..(JOBS - used) / 2 {
            assert!(t.place_counted((1, 0), (DISPATCH, 12, 2), None).is_some());
        }
        assert_eq!(t.place_counted((1, 0), (DISPATCH, 12, 2), None), None, "full");
        assert_eq!(memory[0], JOBS - (JOBS - used) % 2);
    }

    fn xorshift(state: &mut u64) -> u64 {
        let mut x = *state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *state = x;
        x
    }

    /// [`Table::new`] before the per-frame review of 2026-12-01: new lists
    /// (`..Table::default()` spelled out, as a type with `Drop` takes no
    /// such update).
    ///
    /// # Safety
    /// As [`Table::new`].
    unsafe fn old_new(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: the caller's.
        unsafe { at.cast::<u32>().write_volatile(0) };
        Table { at: at as usize, base, sources, times: Vec::new(), known: Default::default(), wide: false, carried: 0 }
    }

    /// Tables made one after another on one thread, each on the lists the
    /// one before left ([`SPARE`]), and new ones as before, given the same
    /// seeded records (known and not, readable and not, to the table's
    /// end): the same places, and the same table in memory, every time.
    #[test]
    fn a_table_on_spare_lists_places_as_a_new_one() {
        let mut seed = 0x7AB1_E5EE_D000_0001;
        let mut old_memory = vec![0u32; TABLE as usize / 4 + 1];
        let mut new_memory = old_memory.clone();
        let mut reused = 0;
        for round in 0..60 {
            let fill = xorshift(&mut seed) as u32;
            old_memory.fill(fill);
            new_memory.fill(fill);
            let sources = [
                1 + xorshift(&mut seed) % 3,
                4,
                0,
                5 + xorshift(&mut seed) % 2,
            ];
            let base = (xorshift(&mut seed) % 64) as u32 * 256;
            if round > 0 {
                let spare = SPARE.take();
                assert!(
                    spare
                        .as_ref()
                        .is_some_and(|(times, known)| times.is_empty() && known.is_empty())
                );
                reused += usize::from(
                    spare
                        .as_ref()
                        .is_some_and(|(times, _)| times.capacity() > 0),
                );
                SPARE.set(spare);
            }
            // SAFETY: the vectors hold the tables and outlive their use.
            let (mut old, mut new) = unsafe {
                (
                    old_new(old_memory.as_mut_ptr().cast(), base, sources),
                    Table::new(new_memory.as_mut_ptr().cast(), base, sources),
                )
            };
            for _ in 0..xorshift(&mut seed) % 700 {
                let r = xorshift(&mut seed);
                let id = [1, 2, 3, 4, 5, 6, 7, 0][(r % 8) as usize];
                let offset = match (r >> 8) % 16 {
                    0 => (r >> 16) % 64 * 4 + 2,
                    1 => u64::from(u32::MAX) & !3,
                    2 => 1 << 32,
                    _ => (r >> 16) % 48 * 4,
                };
                let kind = [0, 1, 2, 10, 3][((r >> 40) % 5) as usize];
                assert_eq!(old.place(id, offset, kind), new.place(id, offset, kind));
            }
            assert_eq!(old_memory, new_memory);
            drop(old);
            drop(new);
        }
        assert!(reused > 30, "the lists were taken again");
    }
}
