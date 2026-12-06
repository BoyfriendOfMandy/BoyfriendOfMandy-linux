//! Records that carry their executions' root constants (build plan of
//! 2026-12-06, part D1: level 2 of `super::merge`).
//!
//! Two indirect executions the title binds alike but for its root constants
//! are recorded as one when each record carries the user data its execution
//! was bound with: the root constants the host's root signature has for each
//! stage (`crate::pipeline::host::Stage::user_data`), whole, in front of the
//! record's arguments ([`Layout`]). The batch's pass writes them there with
//! the clamped arguments (`super::batch::Table::place_carried`), and the run
//! is recorded with a command signature that sets those root constants for
//! each record ([`signature`]). A command signature that changes root
//! arguments belongs to a root signature, so there is one per root
//! signature and set of parameters, made at its first use and kept for the
//! process ([`Made`]). One the host refuses is not asked for again: those
//! executions stay apart as level 1 keeps them, and that is said once.
//!
//! After an execution through such a signature the parameters it set are
//! zeros on the host list (D3D12's rule for indirect arguments): every
//! binding sets its user data again, so nothing reads them.

use windows::Win32::Graphics::Direct3D12::*;

/// The user data of a binding: per root parameter of user data (one per
/// stage that has some, in the stages' order), its values as bound.
pub(crate) type User = Vec<(u32, Vec<u32>)>;

/// Where a carried record's words go: each root parameter of user data,
/// whole, then the execution's arguments.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Layout {
    /// PC numbering: 0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch.
    pub(crate) kind: u32,
    /// The root parameters and their 32-bit values.
    pub(crate) params: Vec<(u32, u32)>,
}

impl Layout {
    /// The layout of `user` for executions of `kind`: `None` for an unknown
    /// kind.
    pub(crate) fn of(kind: u32, user: &User) -> Option<Layout> {
        super::batch::words(kind)?;
        Some(Layout { kind, params: user.iter().map(|(param, values)| (*param, values.len() as u32)).collect() })
    }

    /// The words a record carries in front of its arguments.
    pub(crate) fn carried(&self) -> u32 {
        self.params.iter().map(|&(_, n)| n).sum()
    }

    /// The bytes from one record to the next: what it carries, then its
    /// arguments.
    pub(crate) fn stride(&self) -> u32 {
        (self.carried() + super::batch::words(self.kind).unwrap_or(0)) * 4
    }

    /// The words a record of `user` carries, in the layout's order: `None` if
    /// `user` is not of this layout.
    pub(crate) fn pack(&self, user: &User) -> Option<Vec<u32>> {
        if user.len() != self.params.len() {
            return None;
        }
        let mut words = Vec::with_capacity(self.carried() as usize);
        for (&(param, n), (p, values)) in self.params.iter().zip(user) {
            if param != *p || n as usize != values.len() {
                return None;
            }
            words.extend_from_slice(values);
        }
        Some(words)
    }
}

/// What a run held back at level 2 keeps for carrying ([`super::merge::Held`]).
pub(crate) struct Pending {
    /// Its executions bind the compute side (dispatches), else the graphics side.
    pub(crate) compute: bool,
    /// Their pipeline's root signature.
    pub(crate) root: ID3D12RootSignature,
    /// Whether their pipeline's binding depends on root constants through
    /// its user data alone ([`safe`]).
    pub(crate) safe: bool,
    /// The user data the run's last execution was bound with.
    pub(crate) user: User,
    /// The run's records while it does not carry: the host copy's number and
    /// the record's offset there, in order (none for a record that is not a
    /// batch's slot: such a run cannot carry).
    pub(crate) records: Vec<(u64, u64)>,
    /// Its layout once it carries.
    pub(crate) layout: Option<Layout>,
}

/// Places a join that carries in `table`
/// (`super::batch::Table::place_carried`, records `layout`'s stride apart):
/// where the run does not carry yet, its records so far first (`before`:
/// where they are, and the user data they were bound with), then the
/// joining execution's at `record` (its host copy's number and offset),
/// carrying `user`; the plain place each had is given back
/// (`super::batch::Table::unplace`). Where the run began carrying here, the
/// first carried record's place. `None`, with nothing placed, if they do not
/// fit or are not of the layout.
pub(crate) fn place(
    table: &mut super::batch::Table,
    layout: &Layout,
    kind: u32,
    before: Option<(&[(u64, u64)], &User)>,
    record: (u64, u64),
    user: &User,
) -> Option<Option<u64>> {
    let stride = layout.stride();
    let words = layout.pack(user)?;
    let earlier = match before {
        Some((records, run_user)) => Some((records, layout.pack(run_user)?)),
        None => None,
    };
    let records = earlier.as_ref().map_or(&[][..], |(r, _)| *r);
    let all = || records.iter().chain(std::iter::once(&record));
    if !table.carries(records.len() as u32 + 1, stride) || !all().all(|&(id, offset)| table.reads(id, offset, kind)) {
        return None;
    }
    let mut first = None;
    if let Some((records, run_words)) = &earlier {
        for &(id, offset) in *records {
            first.get_or_insert(table.place_carried(id, offset, kind, run_words, stride)?);
            table.unplace(id, offset, kind);
        }
    }
    table.place_carried(record.0, record.1, kind, &words, stride)?;
    table.unplace(record.0, record.1, kind);
    Some(first)
}

/// Whether the binding of `p` depends on root constants only through the
/// user data it sets: no view it reads is chosen by a root constant (views
/// selected from root state, views a shader picks from the heap, title
/// memory by address, buffers picked by index). Executions of another kind
/// of pipeline are not bound again for a join: what a different root
/// constant would make the binding record (a texture's state, a refresh)
/// would come before the execution held back.
pub(crate) fn safe(p: &crate::pipeline::host::HostPipeline) -> bool {
    use victory_shader::emit::{SLOT_MEMORY, SLOT_STRIDES};
    p.stages.iter().all(|stage| {
        let t = stage.translated();
        t.host.root_indexed_views.is_empty()
            && !t.stores_by_address
            && !t.host.root_srvs.iter().any(|&s| s == SLOT_MEMORY || s == SLOT_STRIDES)
            && !(t.stores && crate::picked::picks(&stage.shader, &t.picks))
    })
}

/// Things made once per key, and those refused once: a key refused is not
/// asked for again.
pub(crate) struct Made<K, V> {
    made: Vec<(K, Option<V>)>,
}

impl<K: PartialEq, V> Made<K, V> {
    pub(crate) const fn new() -> Self {
        Made { made: Vec::new() }
    }

    /// The thing of `key`, made by `make` the first time it is asked for;
    /// `None` if that refused.
    pub(crate) fn get(&mut self, key: K, make: impl FnOnce() -> Option<V>) -> Option<&V> {
        let i = match self.made.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                let made = make();
                self.made.push((key, made));
                self.made.len() - 1
            }
        };
        self.made[i].1.as_ref()
    }

    /// How many keys were asked for.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.made.len()
    }
}

/// A signature, and the root signature it belongs to, kept alive with it (a
/// root signature let go and another made at its address is another key).
struct Kept(&'static ID3D12CommandSignature, #[allow(dead_code)] ID3D12RootSignature);

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Kept {}

/// The command signatures of carried records, by root signature and layout.
static SIGNATURES: std::sync::Mutex<Made<(usize, Layout), Kept>> = std::sync::Mutex::new(Made::new());

#[cfg(test)]
thread_local! {
    /// A test's refusal of every signature that carries ([`signature`]), for its thread only.
    pub(crate) static REFUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The command signature of records of `layout` for the root signature
/// `root`, made once; `None` if the host refused it (said once).
pub(crate) fn signature(root: &ID3D12RootSignature, layout: &Layout) -> Option<&'static ID3D12CommandSignature> {
    #[cfg(test)]
    if REFUSE.get() {
        return None;
    }
    let key = (windows::core::Interface::as_raw(root) as usize, layout.clone());
    let mut made = SIGNATURES.lock().unwrap_or_else(|e| e.into_inner());
    made.get(key, || {
        let device = &crate::host::host()?.device;
        match make(device, root, layout) {
            Ok(signature) => Some(Kept(Box::leak(Box::new(signature)), root.clone())),
            Err(e) => {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    tracing::warn!(
                        error = %e,
                        kind = layout.kind,
                        "a command signature that sets root constants was refused: such executions stay apart, as \
                         VICTORY_INDIRECT_MERGE=1 keeps them (said once)"
                    );
                });
                None
            }
        }
    })
    .map(|k| k.0)
}

/// The command signature of records of `layout` for `root` on `device`.
pub(crate) fn make(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    layout: &Layout,
) -> windows::core::Result<ID3D12CommandSignature> {
    let mut arguments: Vec<D3D12_INDIRECT_ARGUMENT_DESC> = layout
        .params
        .iter()
        .map(|&(param, n)| D3D12_INDIRECT_ARGUMENT_DESC {
            Type: D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT,
            Anonymous: D3D12_INDIRECT_ARGUMENT_DESC_0 {
                Constant: D3D12_INDIRECT_ARGUMENT_DESC_0_1 {
                    RootParameterIndex: param,
                    DestOffsetIn32BitValues: 0,
                    Num32BitValuesToSet: n,
                },
            },
        })
        .collect();
    arguments.push(D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE(layout.kind as i32),
        ..Default::default()
    });
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: layout.stride(),
        NumArgumentDescs: arguments.len() as u32,
        pArgumentDescs: arguments.as_ptr(),
        NodeMask: 0,
    };
    let mut signature: Option<ID3D12CommandSignature> = None;
    // SAFETY: a description of the arguments above, which outlive the call;
    // a live root signature.
    unsafe { device.CreateCommandSignature(&desc, root, &mut signature)? };
    signature.ok_or_else(windows::core::Error::empty)
}

/// Binds `user` on `list` again (the compute side, or the graphics side).
pub(crate) fn apply(list: &ID3D12GraphicsCommandList, compute: bool, user: &User) {
    for (param, values) in user {
        // SAFETY: an open list with the root signature `user` was bound with;
        // `values` covers the parameter.
        unsafe {
            if compute {
                list.SetComputeRoot32BitConstants(*param, values.len() as u32, values.as_ptr().cast(), 0);
            } else {
                list.SetGraphicsRoot32BitConstants(*param, values.len() as u32, values.as_ptr().cast(), 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPATCH: u32 = 2;
    const INDEXED: u32 = 1;

    #[test]
    fn a_record_carries_each_parameter_whole_then_its_arguments() {
        let user: User = vec![(3, vec![10, 11, 12, 13]), (5, vec![20, 21])];
        let layout = Layout::of(INDEXED, &user).unwrap();
        assert_eq!(layout.params, [(3, 4), (5, 2)]);
        assert_eq!((layout.carried(), layout.stride()), (6, 6 * 4 + 20));
        assert_eq!(layout.pack(&user).unwrap(), [10, 11, 12, 13, 20, 21]);
        // Another execution's values, of the same layout.
        let other: User = vec![(3, vec![1, 2, 3, 4]), (5, vec![5, 6])];
        assert_eq!(layout.pack(&other).unwrap(), [1, 2, 3, 4, 5, 6]);
        // Not of the layout: another parameter, another size, a stage more or less.
        assert_eq!(layout.pack(&vec![(4, vec![1, 2, 3, 4]), (5, vec![5, 6])]), None);
        assert_eq!(layout.pack(&vec![(3, vec![1, 2, 3]), (5, vec![5, 6])]), None);
        assert_eq!(layout.pack(&vec![(3, vec![1, 2, 3, 4])]), None);
        // A dispatch: three words of arguments; no kind of ours: none.
        assert_eq!(Layout::of(DISPATCH, &user).unwrap().stride(), 6 * 4 + 12);
        assert_eq!(Layout::of(7, &user), None);
    }

    /// One signature per root signature and layout, made once; one refused
    /// is not asked for again.
    #[test]
    fn signatures_are_made_once_per_root_signature_and_layout() {
        let mut made: Made<(usize, Layout), u32> = Made::new();
        let mut asked = 0;
        let a = Layout { kind: DISPATCH, params: vec![(0, 4)] };
        let b = Layout { kind: DISPATCH, params: vec![(0, 8)] };
        let mut get = |root: usize, layout: &Layout, refuse: bool| {
            made.get((root, layout.clone()), || {
                asked += 1;
                (!refuse).then_some(asked)
            })
            .copied()
        };
        assert_eq!(get(1, &a, false), Some(1));
        assert_eq!(get(1, &a, false), Some(1), "kept");
        assert_eq!(get(1, &b, false), Some(2), "another layout");
        assert_eq!(get(2, &a, false), Some(3), "another root signature");
        assert_eq!(get(3, &a, true), None, "refused");
        assert_eq!(get(3, &a, false), None, "and not asked again");
        assert_eq!((asked, made.len()), (4, 4));
    }

    /// A run that begins to carry: its records so far carry the run's user
    /// data, the joining one its own, one after the other at the layout's
    /// stride, each its user data in front of its arguments (what the wide
    /// pass makes of them, `super::super::batch::model`); their plain places
    /// charge nothing any more.
    #[test]
    fn a_join_that_carries_packs_each_records_user_data_in_front() {
        use super::super::batch::{JOBS, SLOT, TABLE_WIDE, Table, model};
        let mut memory = vec![0u32; TABLE_WIDE as usize / 4];
        // SAFETY: the vector holds a wide table and outlives its use.
        let mut t = unsafe { Table::new_wide(memory.as_mut_ptr().cast(), 0, [1, 0, 0, 0]) };
        let args: Vec<u32> = (0..16u32).flat_map(|k| [k + 1, 1, 1]).collect();
        // Two executions joined as level 1 joins them (records 0 and 1),
        // bound with the run's user data, and a third (record 2) placed for
        // the join.
        for r in 0..3 {
            assert_eq!(t.place(1, 12 * r, DISPATCH), Some(r * u64::from(SLOT)));
        }
        let run_user: User = vec![(0, vec![7, 70])];
        let user: User = vec![(0, vec![8, 80])];
        let layout = Layout::of(DISPATCH, &run_user).unwrap();
        let base = u64::from(JOBS * SLOT);
        let first = place(&mut t, &layout, DISPATCH, Some((&[(1, 0), (1, 12)], &run_user)), (1, 24), &user);
        assert_eq!(first, Some(Some(base)));
        // The next joins after them (the run carries already).
        assert_eq!(place(&mut t, &layout, DISPATCH, None, (1, 36), &vec![(0, vec![9, 90])]), Some(None));
        let stride = layout.stride() as usize;
        assert_eq!(stride, 20);
        let out = model(&memory, &[&args], base as usize / 4 + stride);
        let record = |i: usize| out[(base as usize + i * stride) / 4..][..stride / 4].to_vec();
        assert_eq!(record(0), [7, 70, 1, 1, 1]);
        assert_eq!(record(1), [7, 70, 2, 1, 1]);
        assert_eq!(record(2), [8, 80, 3, 1, 1]);
        assert_eq!(record(3), [9, 90, 4, 1, 1]);
        // Their plain places are clamped still but charge nothing (the
        // executions in a job's first word, bits 16-31).
        for job in 0..3 {
            assert_eq!(memory[4 + 4 * job] >> 16, 0, "job {job}");
        }
        // Not of the layout: nothing placed.
        let jobs = memory[0];
        assert_eq!(place(&mut t, &layout, DISPATCH, None, (1, 48), &vec![(0, vec![1, 2, 3])]), None);
        assert_eq!(memory[0], jobs);
        // Past the room for carried records: nothing placed.
        let mut big = vec![0u32; TABLE_WIDE as usize / 4];
        // SAFETY: as above.
        let mut t = unsafe { Table::new_wide(big.as_mut_ptr().cast(), 0, [1, 0, 0, 0]) };
        let wide: User = vec![(0, vec![0; 200])];
        let layout = Layout::of(DISPATCH, &wide).unwrap();
        let fit = super::super::batch::CARRY_BYTES / layout.stride();
        for _ in 0..fit {
            assert!(place(&mut t, &layout, DISPATCH, None, (1, 0), &wide).is_some());
        }
        assert_eq!(place(&mut t, &layout, DISPATCH, None, (1, 0), &wide), None);
        assert_eq!(big[0], fit);
    }
}
