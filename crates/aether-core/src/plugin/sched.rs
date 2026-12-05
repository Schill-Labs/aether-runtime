//! SCHEDULING SHIM (temporary).
//!
//! Plugins register tick systems through the [`SystemRegistrar`] trait. Until the engine-wide
//! system-registration API lands in `sim.rs` (work package WP1, branch `wp/script`), the plugin
//! registry runs those systems itself, in this module's order: phase, then plugin dependency
//! order, then registration order, refined by explicit `after` edges inside one phase.
//!
//! When WP1 merges, implement [`SystemRegistrar`] for its scheduler and forward the registry's
//! drained system registrations to it instead of running them here; nothing in the plugin trait
//! or the C ABI changes.

use std::collections::BTreeSet;

/// Where in the frame a system runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SystemPhase {
    PreUpdate = 0,
    Update = 1,
    PostUpdate = 2,
}

impl SystemPhase {
    pub fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::PreUpdate),
            1 => Some(Self::Update),
            2 => Some(Self::PostUpdate),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PreUpdate => "pre_update",
            Self::Update => "update",
            Self::PostUpdate => "post_update",
        }
    }
}

/// Description of a system a plugin wants scheduled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemDesc {
    pub name: String,
    pub phase: SystemPhase,
    /// Systems that must run earlier in the same phase: bare names (own plugin) or `plugin::name`.
    pub after: Vec<String>,
}

impl SystemDesc {
    pub fn new(name: &str, phase: SystemPhase) -> Self {
        Self { name: name.to_string(), phase, after: Vec::new() }
    }

    pub fn after(mut self, other: &str) -> Self {
        self.after.push(other.to_string());
        self
    }
}

/// Boxed system body.
pub type SystemFn = Box<dyn FnMut(&mut super::host::SystemCtx<'_>) -> Result<(), String> + Send>;

/// Anything that can accept plugin systems. The plugin registry implements this for its own
/// shim scheduler; the engine scheduler from WP1 will implement it too.
pub trait SystemRegistrar {
    fn register_system(
        &mut self,
        plugin_id: &str,
        desc: SystemDesc,
        run: SystemFn,
    ) -> Result<(), String>;
}

/// One system as seen by the orderer.
pub struct OrderKey<'a> {
    pub phase: SystemPhase,
    pub plugin_rank: usize,
    pub seq: u64,
    pub full_name: &'a str,
    pub after: Vec<String>,
}

/// Compute the run order (indices into `keys`). Returns the order and any ordering problems
/// (cycles are broken by falling back to key order for the systems involved).
pub fn order_systems(keys: &[OrderKey<'_>]) -> (Vec<usize>, Vec<String>) {
    let mut idx: Vec<usize> = (0..keys.len()).collect();
    idx.sort_by_key(|&i| (keys[i].phase, keys[i].plugin_rank, keys[i].seq));
    let mut problems = Vec::new();
    let mut out: Vec<usize> = Vec::with_capacity(keys.len());
    for phase in [SystemPhase::PreUpdate, SystemPhase::Update, SystemPhase::PostUpdate] {
        let mut remaining: Vec<usize> = idx.iter().copied().filter(|&i| keys[i].phase == phase).collect();
        let mut done: BTreeSet<&str> = BTreeSet::new();
        let in_phase: BTreeSet<&str> = remaining.iter().map(|&i| keys[i].full_name).collect();
        while !remaining.is_empty() {
            let pos = remaining.iter().position(|&i| {
                keys[i]
                    .after
                    .iter()
                    .all(|a| !in_phase.contains(a.as_str()) || done.contains(a.as_str()))
            });
            let pos = match pos {
                Some(p) => p,
                None => {
                    problems.push(format!(
                        "system ordering cycle in phase {} involving '{}'",
                        phase.as_str(),
                        keys[remaining[0]].full_name
                    ));
                    0
                }
            };
            let i = remaining.remove(pos);
            done.insert(keys[i].full_name);
            out.push(i);
        }
    }
    (out, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key<'a>(phase: SystemPhase, rank: usize, seq: u64, name: &'a str, after: &[&str]) -> OrderKey<'a> {
        OrderKey { phase, plugin_rank: rank, seq, full_name: name, after: after.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn orders_by_phase_rank_seq_then_after_edges() {
        let keys = [
            key(SystemPhase::Update, 1, 3, "b::late", &[]),
            key(SystemPhase::PostUpdate, 0, 1, "a::post", &[]),
            key(SystemPhase::Update, 0, 2, "a::mid", &["b::late"]),
            key(SystemPhase::PreUpdate, 1, 4, "b::pre", &[]),
            key(SystemPhase::Update, 0, 0, "a::first", &[]),
        ];
        let (order, problems) = order_systems(&keys);
        let names: Vec<&str> = order.iter().map(|&i| keys[i].full_name).collect();
        assert!(problems.is_empty());
        assert_eq!(names, vec!["b::pre", "a::first", "b::late", "a::mid", "a::post"]);
    }

    #[test]
    fn cycles_are_reported_and_broken() {
        let keys = [
            key(SystemPhase::Update, 0, 0, "a::x", &["a::y"]),
            key(SystemPhase::Update, 0, 1, "a::y", &["a::x"]),
        ];
        let (order, problems) = order_systems(&keys);
        assert_eq!(order.len(), 2);
        assert_eq!(problems.len(), 1);
    }
}
