//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

mod host;
mod image_watch;
#[cfg(all(windows, feature = "diagnostics"))]
pub use victory_gpu::frame_phase;
pub use victory_gpu::frames_begun;

pub mod modules;
/// The layer's allocator in the streaming pager's place (`VICTORY_PAGER=1`): the hooks' handlers and their placing.
#[cfg(windows)]
pub mod pager_front;
/// The pieces' replacements and detours, placed with the pager's (`VICTORY_PAGER=1`).
#[cfg(windows)]
pub mod pieces_front;
/// Mip levels' handlers: the title's mip streaming replaced (build plan part A3, `VICTORY_TEXTURES`; larp port).
#[cfg(windows)]
pub mod mips_front;
/// The copy-back hooks' handlers (build plan part A4, `VICTORY_COPYBACK`; larp port).
#[cfg(windows)]
pub mod copyback_front;
/// The table fill hooks' handlers (build plan part B1, `VICTORY_TABLES`; larp port).
#[cfg(windows)]
pub mod tables_front;
mod registry;
pub mod runtime;
/// The storage reads' address destinations in flight, for the allocator in the pager's place.
#[cfg_attr(not(windows), allow(dead_code))]
mod stream_dest;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use victory_gpu::console;
/// The layer's build name, commit and kind, for the launcher's start-up line.
pub use victory_gpu::{BUILD as LAYER_BUILD, COMMIT as LAYER_COMMIT, DIAGNOSTICS as LAYER_DIAGNOSTICS};
/// The title's acceleration-structure builder, watched for sizes answered
/// at its call (`VICTORY_BVH_SIZE_ANSWER`).
#[cfg(windows)]
pub use victory_gpu::dxr;
/// DLSS and frame generation (`VICTORY_DLSS`, `VICTORY_FRAMEGEN`).
#[cfg(windows)]
pub use victory_gpu::streamline;
pub use victory_gpu::save_share;
/// The title's cache-line flushes (`VICTORY_FLUSH_HOOK=1`): the handler the loader's hook jumps to, and the
/// layer's side of it.
#[cfg(windows)]
pub use victory_gpu::flush as title_flush;
/// The sizes of root views from the engine's setters (victory-loader `root_sizes`): where the loader's hooks
/// hand them, and the layer's side.
pub use victory_gpu::rootsize as root_sizes;
/// The final copy classes' title events (victory-loader `finals`): where the loader's hooks hand them.
#[cfg(windows)]
pub use victory_gpu::wcheap as finals;
/// The graphics heap fed in the card's memory (victory-loader `heap_events`, `VICTORY_HEAP_FEED=1`): where the
/// loader's hooks hand the title's statements.
pub use victory_gpu::heapfeed as heap_feed;
#[cfg(windows)]
pub use victory_gpu::reserve_upload_space;
/// A thread of ours kept off the frame's cores (the reverse-engineering harness's writer).
#[cfg(windows)]
pub use victory_gpu::keep_off_the_frames_cores;
/// The harness's check mode (`VICTORY_RE_TABLE` with `VICTORY_RE_CHECK=1`): started once by the launcher.
#[cfg(all(windows, feature = "diagnostics"))]
pub use victory_gpu::re_check::start as start_re_check;
/// Placement by table (`VICTORY_PLACE=<table file>`): started once by the launcher, after check mode.
#[cfg(all(windows, feature = "diagnostics"))]
pub use victory_gpu::re_place::start as start_re_place;
#[cfg(all(windows, feature = "diagnostics"))]
pub use victory_gpu::replay;

#[cfg(windows)]
pub use victory_gpu::pipeline::known as known_pipelines;

use victory_loader::{ImportResolver, Provenance, Resolution};
use victory_pe::ImportSymbol;

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address,
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}

// The registry is code-only, so the "Missing" outcome can be checked on any
// host; host pass-through itself needs Windows.
#[cfg(test)]
mod tests {
    use super::*;

    fn name(n: &str) -> ImportSymbol {
        ImportSymbol::Name {
            hint: 0,
            name: n.into(),
        }
    }

    #[test]
    fn console_api_resolves_to_hle() {
        let r = HleResolver::new(HostPolicy::none());
        assert_eq!(
            r.classify("XGameRuntime.dll", &name("XGameRuntimeInitialize")),
            Some(Provenance::Hle)
        );
    }

    #[test]
    fn strict_policy_reports_missing() {
        let r = HleResolver::new(HostPolicy::none());
        assert_eq!(
            r.classify("api-ms-win-core-synch-l1-1-0.dll", &name("Sleep")),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn shared_api_sets_pass_through_to_host() {
        let r = HleResolver::default();
        assert_eq!(
            r.classify("api-ms-win-core-synch-l1-2-0.dll", &name("Sleep")),
            Some(Provenance::Host)
        );
        // Console-only DLLs never pass through.
        assert_eq!(
            r.classify("xmem.dll", &name("XMemSetAllocationHooks")),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn overrides_win_over_host() {
        let r = HleResolver::default();
        assert_eq!(
            r.classify(
                "api-ms-win-core-libraryloader-l1-2-0.dll",
                &name("GetModuleHandleW")
            ),
            Some(Provenance::Hle)
        );
    }

    // #510: the RPC runtime's GUID calls are ours, so the DLL itself stays
    // outside the host policy (its own `ws2_32` imports would be a network
    // path `modules::net` never sees).
    #[test]
    fn the_rpc_runtime_is_implemented_here() {
        let r = HleResolver::new(HostPolicy::none());
        for call in [
            "UuidCreate",
            "UuidCreateSequential",
            "UuidFromStringA",
            "UuidFromStringW",
            "UuidToStringA",
            "UuidToStringW",
            "RpcStringFreeA",
            "RpcStringFreeW",
        ] {
            assert_eq!(
                r.classify("rpcrt4.dll", &name(call)),
                Some(Provenance::Hle),
                "{call}"
            );
        }
        // A call we do not implement is not passed to the host either.
        assert_eq!(r.classify("rpcrt4.dll", &name("RpcServerRegisterIf")), None);
    }
}
