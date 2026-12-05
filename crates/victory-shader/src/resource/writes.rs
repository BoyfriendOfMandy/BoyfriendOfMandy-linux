//! What a program stores through, by how the view it stores through is named (an offline
//! census; the independent audit of 2026-12-05, section 4.4, and its design 3, "the translator
//! exports, per program, which views it writes", stage 0).
//!
//! The layer declares as written every unordered-access view a program binds, over its whole
//! range, when the program has any store at all (`victory-gpu`'s `pipeline.rs`, `stores`). The
//! tracker knows more: for every descriptor use, where the descriptor came from. This counts a
//! program's stores and atomics by that source, so that a census over the title's programs can
//! say what declaring only the views a program writes would leave out, before anything is built
//! on it. Nothing here changes a translation: only `victory translate`'s census calls it.
//!
//! The kinds, as the design names them; anything the tracker cannot reduce to one view is
//! [`WriteKind::Picked`], never "not written":
//! - [`WriteKind::Fixed`]: a view the root signature fixes: a table's entry at an offset known
//!   at translation, or a root view (a root descriptor);
//! - [`WriteKind::RootIndexed`]: a table's entry at an index a root constant gives
//!   ([`super::RootIndexedView`]), known when the draw is bound;
//! - [`WriteKind::Picked`]: picked at run time: an index computed from data, the heap itself,
//!   a descriptor each lane has its own of, one read from memory, or paths that join different
//!   views;
//! - [`WriteKind::Address`]: memory named by an address the program holds or computes, not by a
//!   view (`global_*`, `s_store_*`, a buffer descriptor built around such an address).

use super::{Descriptor, Resources, Role, RootIndexedView, Site, Source, Tracer};
use crate::ShaderError;
use crate::gfx10::Fields;
use crate::ir::Program;
use crate::native::{HwStage, RootParam, RootType};
use crate::structure::Structured;

/// How a store names what it writes (the module notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    Fixed,
    RootIndexed,
    Picked,
    Address,
}

/// What a store writes into: a buffer (through a view, or memory by address) or an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteTo {
    Buffer,
    Image,
}

/// A view the root signature names, which a store writes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The entry at `byte_offset` of the table in root parameter `slot`.
    Table { slot: u8, byte_offset: u32 },
    /// The root view (root descriptor) in root parameter `slot`.
    Root { slot: u8 },
    /// A table's entry at an index a root constant gives.
    Indexed(RootIndexedView),
}

/// One store or atomic of a program: where it is, what it writes into, how it names it, and
/// the view where that is one the root signature names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Write {
    pub site: Site,
    pub to: WriteTo,
    pub kind: WriteKind,
    pub view: Option<View>,
}

/// The stores and atomics of `p`, which runs as `stage` with the root parameters `layout` and
/// whose descriptors and addresses `res` traced ([`super::track`], with `lanes` as it had): one
/// [`Write`] each, in program order (the descriptor uses first, then the stores by address).
/// Fails where the tracker would.
pub fn writes(
    p: &Program,
    layout: &[RootParam],
    stage: HwStage,
    lanes: Option<&Structured>,
    res: &Resources,
) -> Result<Vec<Write>, ShaderError> {
    let t = Tracer::new(p, layout, stage, lanes)?;
    let mut out = Vec::new();
    for d in res.descriptors.iter().filter(|d| d.role == Role::Resource) {
        let inst = &p.blocks[d.site.0].insts[d.site.1];
        if !stores(inst.name()) {
            continue;
        }
        let to = match inst.fields {
            Fields::Image { .. } => WriteTo::Image,
            Fields::Buffer { .. } | Fields::Smem { .. } => WriteTo::Buffer,
            _ => continue,
        };
        let (kind, view) = match view_of(&t, layout, res, d.site, &d.source) {
            Ok(view) => (kind_of(view), Some(view)),
            Err(kind) => (kind, None),
        };
        out.push(Write {
            site: d.site,
            to,
            kind,
            view,
        });
    }
    for &(site, address) in &res.scalar {
        if !stores(p.blocks[site.0].insts[site.1].name()) {
            continue;
        }
        // (an address in a root view's range: that view; any other address is the program's)
        let (kind, view) = match layout.get(address.param) {
            Some(rp) if rp.root == RootType::Descriptor => {
                (WriteKind::Fixed, Some(View::Root { slot: rp.slot }))
            }
            _ => (WriteKind::Address, None),
        };
        out.push(Write {
            site,
            to: WriteTo::Buffer,
            kind,
            view,
        });
    }
    Ok(out)
}

/// Whether the instruction `name` stores or is an atomic (which may store): a buffer, image,
/// scalar or global store or atomic. Loads, samples and the ray tests are not.
fn stores(name: &str) -> bool {
    name.contains("store") || name.contains("atomic")
}

fn kind_of(view: View) -> WriteKind {
    match view {
        View::Table { .. } | View::Root { .. } => WriteKind::Fixed,
        View::Indexed(_) => WriteKind::RootIndexed,
    }
}

/// The view the descriptor `src`, used at `site`, names, or the kind of a store through it that
/// names none ([`WriteKind::Picked`] or [`WriteKind::Address`]).
pub(super) fn view_of(
    t: &Tracer,
    layout: &[RootParam],
    res: &Resources,
    site: Site,
    src: &Source,
) -> Result<View, WriteKind> {
    match src {
        Source::Loaded { load, first } => {
            let Some(&(_, a)) = res.scalar.iter().find(|s| s.0 == *load) else {
                return Err(WriteKind::Picked);
            };
            match layout.get(a.param) {
                Some(rp) if rp.root == RootType::Table && a.dynamic.is_none() => Ok(View::Table {
                    slot: rp.slot,
                    byte_offset: a.offset.wrapping_add(4 * u32::from(*first)),
                }),
                Some(rp) if rp.root == RootType::Table => {
                    let d = Descriptor {
                        site,
                        role: Role::Resource,
                        source: src.clone(),
                    };
                    t.root_indexed_view(&d, &res.scalar)
                        .map(View::Indexed)
                        .ok_or(WriteKind::Picked)
                }
                // (the heap itself, a descriptor read from memory or from the code)
                _ => Err(WriteKind::Picked),
            }
        }
        Source::Built { address, .. } => match layout.get(address.param) {
            Some(rp) if rp.root == RootType::Descriptor => Ok(View::Root { slot: rp.slot }),
            _ => Err(WriteKind::Address),
        },
        Source::Constant(_) => Err(WriteKind::Address),
        // (each lane its own)
        Source::Fetched { .. } | Source::Lanes { .. } | Source::LanePhi { .. } => {
            Err(WriteKind::Picked)
        }
        // (paths that join: one view if every path names the same, else picked)
        Source::Phi { args, .. } | Source::Select { args, .. } => {
            let mut each = args.iter().map(|a| view_of(t, layout, res, site, a));
            let first = each.next().unwrap_or(Err(WriteKind::Picked));
            if each.all(|v| v == first) {
                first
            } else {
                Err(WriteKind::Picked)
            }
        }
    }
}

/// A program's [`Write`]s counted: what `victory translate`'s census writes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriteCensus {
    /// Stores and atomics into buffers, through views or by address, by [`WriteKind`]: fixed,
    /// root-indexed, picked, by address.
    pub buffer: [u32; 4],
    /// Stores and atomics into images, the same way (never by address).
    pub image: [u32; 4],
    /// The distinct views the buffer stores of each kind write through: fixed, root-indexed.
    pub buffer_views: [u32; 2],
}

impl WriteCensus {
    /// The census of `writes`.
    pub fn of(writes: &[Write]) -> Self {
        let mut c = Self::default();
        let mut views = Vec::new();
        for w in writes {
            let k = match w.kind {
                WriteKind::Fixed => 0,
                WriteKind::RootIndexed => 1,
                WriteKind::Picked => 2,
                WriteKind::Address => 3,
            };
            match w.to {
                WriteTo::Buffer => c.buffer[k] += 1,
                WriteTo::Image => c.image[k] += 1,
            }
            if let (WriteTo::Buffer, Some(view)) = (w.to, w.view)
                && !views.contains(&view)
            {
                views.push(view);
                c.buffer_views[usize::from(matches!(view, View::Indexed(_)))] += 1;
            }
        }
        c
    }
}
