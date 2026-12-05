//! Dependency and version resolution for plugins.
//!
//! One version per plugin id per project. A small backtracking solver walks the required
//! dependencies of every root (enabled) plugin over the local index, then the chosen set is
//! topologically ordered (dependencies first, ties broken by id so the order is deterministic).
//! Every failure names the plugins on both sides of the broken edge.

use super::manifest::{PluginManifest, PluginTarget};
use super::semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One installable `(id, version)` the solver may choose.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub version: Version,
    /// `(dependency id, range, optional)`.
    pub deps: Vec<(String, VersionReq, bool)>,
    /// `Err(reason)` when this candidate cannot be used (engine range, target gating).
    pub usable: Result<(), Unusable>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unusable {
    Engine { required: String, engine: String },
    Target { target: PluginTarget },
}

impl Candidate {
    /// Build a candidate from a manifest, evaluating engine compatibility and target gating.
    pub fn from_manifest(
        m: &PluginManifest,
        engine: &Version,
        target: PluginTarget,
        os: &str,
    ) -> Result<Self, String> {
        let version = m.parsed_version()?;
        let usable = if !m.engine_req()?.matches(engine) {
            Err(Unusable::Engine { required: m.engine.clone(), engine: engine.to_string() })
        } else if m.modules_for(target, os).is_empty() && !m.modules.is_empty() {
            Err(Unusable::Target { target })
        } else {
            Ok(())
        };
        Ok(Self { id: m.id.clone(), version, deps: m.parsed_dependencies()?, usable })
    }
}

/// Why resolution failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// `required_by` needs `id` but no such plugin is installed.
    Missing { id: String, required_by: String, constraint: String },
    /// Installed versions of `id` cannot satisfy every requester.
    Incompatible { id: String, constraints: Vec<(String, String)>, available: Vec<String> },
    /// `id` is installed but disabled or blocked for `reason`.
    Blocked { id: String, required_by: String, reason: String },
    /// Dependency cycle; `path` starts and ends with the same id.
    Cycle { path: Vec<String> },
    /// The only matching versions of `id` do not support this engine.
    EngineIncompatible { id: String, version: String, required: String, engine: String, required_by: String },
    /// `id` has no module for the current target/OS.
    TargetUnavailable { id: String, required_by: String, target: PluginTarget },
}

impl ResolveError {
    /// The plugin that must be blocked so the others can still resolve.
    pub fn culprit(&self) -> Option<&str> {
        match self {
            Self::Missing { required_by, .. }
            | Self::Blocked { required_by, .. }
            | Self::EngineIncompatible { required_by, .. }
            | Self::TargetUnavailable { required_by, .. } => Some(required_by),
            Self::Incompatible { constraints, .. } => constraints.last().map(|(who, _)| who.as_str()),
            Self::Cycle { path } => path.first().map(String::as_str),
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { id, required_by, constraint } => write!(
                f,
                "missing dependency: '{required_by}' requires '{id}' ({constraint}) but it is not installed"
            ),
            Self::Incompatible { id, constraints, available } => {
                let who: Vec<String> = constraints.iter().map(|(p, r)| format!("'{p}' needs {r}")).collect();
                write!(
                    f,
                    "incompatible versions of '{id}': {} (installed: {})",
                    who.join(", "),
                    if available.is_empty() { "none".to_string() } else { available.join(", ") }
                )
            }
            Self::Blocked { id, required_by, reason } => {
                write!(f, "'{required_by}' requires '{id}' which is unavailable: {reason}")
            }
            Self::Cycle { path } => write!(f, "dependency cycle: {}", path.join(" -> ")),
            Self::EngineIncompatible { id, version, required, engine, required_by } => write!(
                f,
                "'{required_by}' requires '{id}' {version} which needs engine {required}, but this engine is {engine}"
            ),
            Self::TargetUnavailable { id, required_by, target } => write!(
                f,
                "'{required_by}' requires '{id}' which has no module for target '{}' on this OS",
                target.as_str()
            ),
        }
    }
}

/// Inputs of one resolution run.
pub struct ResolveInput<'a> {
    pub candidates: &'a [Candidate],
    /// Enabled plugins that must be activated.
    pub roots: &'a [String],
    /// Installed ids that may not be used, with the reason (disabled in project, failed to verify).
    pub blocked: &'a BTreeMap<String, String>,
    /// Versions pinned by an existing lockfile; preferred when they still satisfy the ranges.
    pub locked: &'a BTreeMap<String, Version>,
}

/// Successful resolution: ids in activation order (dependencies first) and their versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub order: Vec<String>,
    pub versions: BTreeMap<String, Version>,
}

#[derive(Clone)]
struct Pending {
    id: String,
    requester: String,
    req: VersionReq,
}

#[derive(Clone, Default)]
struct SolveState {
    chosen: BTreeMap<String, Version>,
    constraints: BTreeMap<String, Vec<(String, VersionReq)>>,
    pending: Vec<Pending>,
}

/// Resolve `input`; returns the first error encountered when no assignment exists.
pub fn resolve(input: &ResolveInput<'_>) -> Result<Resolution, ResolveError> {
    let mut by_id: BTreeMap<&str, Vec<&Candidate>> = BTreeMap::new();
    for c in input.candidates {
        by_id.entry(c.id.as_str()).or_default().push(c);
    }
    for list in by_id.values_mut() {
        list.sort_by(|a, b| b.version.cmp(&a.version));
    }
    let mut state = SolveState::default();
    for r in input.roots {
        state.pending.push(Pending { id: r.clone(), requester: "(project)".into(), req: VersionReq::any() });
    }
    // Roots are visited in reverse so `pop` yields them in the order given.
    state.pending.reverse();
    let solved = solve(state, &by_id, input)?;
    order_chosen(&solved.chosen, &by_id)
}

fn solve(
    mut state: SolveState,
    by_id: &BTreeMap<&str, Vec<&Candidate>>,
    input: &ResolveInput<'_>,
) -> Result<SolveState, ResolveError> {
    let Some(p) = state.pending.pop() else {
        return Ok(state);
    };
    if let Some(reason) = input.blocked.get(&p.id) {
        return Err(ResolveError::Blocked { id: p.id, required_by: p.requester, reason: reason.clone() });
    }
    let Some(cands) = by_id.get(p.id.as_str()) else {
        return Err(ResolveError::Missing { id: p.id, required_by: p.requester, constraint: p.req.to_string() });
    };
    state.constraints.entry(p.id.clone()).or_default().push((p.requester.clone(), p.req.clone()));
    let all_reqs = state.constraints[&p.id].clone();

    if let Some(v) = state.chosen.get(&p.id) {
        if all_reqs.iter().all(|(_, r)| r.matches(v)) {
            return solve(state, by_id, input);
        }
        return Err(incompatible(&p.id, &all_reqs, cands));
    }

    let mut ordered: Vec<&Candidate> = cands.clone();
    if let Some(pin) = input.locked.get(&p.id) {
        ordered.sort_by_key(|c| &c.version != pin); // stable: pinned first, rest keep newest-first
    }
    let mut last_err: Option<ResolveError> = None;
    let mut saw_version_match = false;
    for cand in ordered {
        if !all_reqs.iter().all(|(_, r)| r.matches(&cand.version)) {
            continue;
        }
        saw_version_match = true;
        if let Err(u) = &cand.usable {
            last_err = Some(match u {
                Unusable::Engine { required, engine } => ResolveError::EngineIncompatible {
                    id: cand.id.clone(),
                    version: cand.version.to_string(),
                    required: required.clone(),
                    engine: engine.clone(),
                    required_by: p.requester.clone(),
                },
                Unusable::Target { target } => ResolveError::TargetUnavailable {
                    id: cand.id.clone(),
                    required_by: p.requester.clone(),
                    target: *target,
                },
            });
            continue;
        }
        let mut next = state.clone();
        next.chosen.insert(p.id.clone(), cand.version.clone());
        for (dep, req, optional) in cand.deps.iter().rev() {
            if *optional && !optional_present(dep, req, by_id, input) {
                continue;
            }
            next.pending.push(Pending { id: dep.clone(), requester: cand.id.clone(), req: req.clone() });
        }
        match solve(next, by_id, input) {
            Ok(done) => return Ok(done),
            Err(e) => last_err = Some(e),
        }
    }
    if saw_version_match {
        Err(last_err.expect("a matching candidate produced an error"))
    } else {
        Err(incompatible(&p.id, &all_reqs, cands))
    }
}

/// An optional dependency is pulled in only when a usable, unblocked, matching version exists.
fn optional_present(
    dep: &str,
    req: &VersionReq,
    by_id: &BTreeMap<&str, Vec<&Candidate>>,
    input: &ResolveInput<'_>,
) -> bool {
    !input.blocked.contains_key(dep)
        && by_id
            .get(dep)
            .is_some_and(|cs| cs.iter().any(|c| c.usable.is_ok() && req.matches(&c.version)))
}

fn incompatible(id: &str, reqs: &[(String, VersionReq)], cands: &[&Candidate]) -> ResolveError {
    ResolveError::Incompatible {
        id: id.to_string(),
        constraints: reqs.iter().map(|(who, r)| (who.clone(), r.to_string())).collect(),
        available: cands.iter().map(|c| c.version.to_string()).collect(),
    }
}

/// Topologically order the chosen set (dependencies first); report a cycle with its path.
fn order_chosen(
    chosen: &BTreeMap<String, Version>,
    by_id: &BTreeMap<&str, Vec<&Candidate>>,
) -> Result<Resolution, ResolveError> {
    let mut edges: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (id, ver) in chosen {
        let cand = by_id[id.as_str()].iter().find(|c| &c.version == ver).expect("chosen candidate exists");
        let deps = edges.entry(id.as_str()).or_default();
        for (dep, req, _optional) in &cand.deps {
            if let Some(dv) = chosen.get(dep) {
                if req.matches(dv) {
                    deps.insert(dep.as_str());
                }
            }
        }
    }
    let mut order: Vec<String> = Vec::new();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    while done.len() < edges.len() {
        let ready: Vec<&str> = edges
            .iter()
            .filter(|(id, deps)| !done.contains(*id) && deps.iter().all(|d| done.contains(d)))
            .map(|(id, _)| *id)
            .collect();
        let Some(next) = ready.first().copied() else {
            let start = edges.keys().find(|id| !done.contains(*id)).copied().expect("unfinished node");
            return Err(ResolveError::Cycle { path: find_cycle(start, &edges, &done) });
        };
        done.insert(next);
        order.push(next.to_string());
    }
    Ok(Resolution { order, versions: chosen.clone() })
}

fn find_cycle(start: &str, edges: &BTreeMap<&str, BTreeSet<&str>>, done: &BTreeSet<&str>) -> Vec<String> {
    // Every unfinished node has at least one unfinished dependency; walking them must revisit a node.
    let mut path: Vec<&str> = vec![start];
    let mut cur = start;
    loop {
        let next = edges[cur].iter().find(|d| !done.contains(*d)).copied().expect("unfinished dependency");
        if let Some(pos) = path.iter().position(|p| *p == next) {
            let mut cycle: Vec<String> = path[pos..].iter().map(|s| s.to_string()).collect();
            cycle.push(next.to_string());
            return cycle;
        }
        path.push(next);
        cur = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, ver: &str, deps: &[(&str, &str, bool)]) -> Candidate {
        Candidate {
            id: id.into(),
            version: Version::parse(ver).unwrap(),
            deps: deps.iter().map(|(d, r, o)| (d.to_string(), VersionReq::parse(r).unwrap(), *o)).collect(),
            usable: Ok(()),
        }
    }

    fn run(cands: &[Candidate], roots: &[&str]) -> Result<Resolution, ResolveError> {
        let roots: Vec<String> = roots.iter().map(|s| s.to_string()).collect();
        resolve(&ResolveInput {
            candidates: cands,
            roots: &roots,
            blocked: &BTreeMap::new(),
            locked: &BTreeMap::new(),
        })
    }

    #[test]
    fn orders_dependencies_first_deterministically() {
        let cands = [
            cand("app", "1.0.0", &[("lib.b", "^1", false), ("lib.a", "^1", false)]),
            cand("lib.a", "1.2.0", &[("core", "^2", false)]),
            cand("lib.b", "1.0.0", &[("core", "^2.1", false)]),
            cand("core", "2.0.0", &[]),
            cand("core", "2.3.0", &[]),
        ];
        let r = run(&cands, &["app"]).unwrap();
        assert_eq!(r.order, vec!["core", "lib.a", "lib.b", "app"]);
        assert_eq!(r.versions["core"], Version::new(2, 3, 0));
    }

    #[test]
    fn backtracks_to_older_version() {
        let cands = [
            cand("top", "1.0.0", &[("x", "^1", false), ("y", "^1", false)]),
            cand("x", "1.5.0", &[("z", "^2", false)]),
            cand("x", "1.0.0", &[("z", "^1", false)]),
            cand("y", "1.0.0", &[("z", "^1", false)]),
            cand("z", "1.1.0", &[]),
            cand("z", "2.0.0", &[]),
        ];
        let r = run(&cands, &["top"]).unwrap();
        assert_eq!(r.versions["x"], Version::new(1, 0, 0));
        assert_eq!(r.versions["z"], Version::new(1, 1, 0));
    }

    #[test]
    fn missing_incompatible_cycle_errors_are_clear() {
        let missing = run(&[cand("a", "1.0.0", &[("ghost", "^1", false)])], &["a"]).unwrap_err();
        assert_eq!(
            missing.to_string(),
            "missing dependency: 'a' requires 'ghost' (^1) but it is not installed"
        );

        let incompat = run(
            &[
                cand("a", "1.0.0", &[("c", "^1", false), ("b", "^1", false)]),
                cand("b", "1.0.0", &[("c", "^2", false)]),
                cand("c", "1.0.0", &[]),
                cand("c", "2.0.0", &[]),
            ],
            &["a"],
        )
        .unwrap_err();
        // c 1.x (from a) and c 2.x (from b) cannot both hold; error names both requesters.
        let text = incompat.to_string();
        assert!(text.contains("'a' needs ^1") && text.contains("'b' needs ^2"), "{text}");

        let cycle = run(
            &[
                cand("a", "1.0.0", &[("b", "*", false)]),
                cand("b", "1.0.0", &[("c", "*", false)]),
                cand("c", "1.0.0", &[("a", "*", false)]),
            ],
            &["a"],
        )
        .unwrap_err();
        assert_eq!(cycle.to_string(), "dependency cycle: a -> b -> c -> a");
    }

    #[test]
    fn optional_dependency_only_when_present_and_matching() {
        let cands = [cand("a", "1.0.0", &[("opt", "^1", true)]), cand("opt", "2.0.0", &[])];
        let r = run(&cands, &["a"]).unwrap();
        assert_eq!(r.order, vec!["a"]);
        let cands = [cand("a", "1.0.0", &[("opt", "^1", true)]), cand("opt", "1.0.0", &[])];
        let r = run(&cands, &["a", "opt"]).unwrap();
        assert_eq!(r.order, vec!["opt", "a"]);
    }

    #[test]
    fn engine_and_target_gating_and_blocked() {
        let mut old = cand("lib", "1.0.0", &[]);
        old.usable = Err(Unusable::Engine { required: ">=9".into(), engine: "0.1.0".into() });
        let e = run(&[cand("a", "1.0.0", &[("lib", "^1", false)]), old], &["a"]).unwrap_err();
        assert!(matches!(e, ResolveError::EngineIncompatible { .. }), "{e}");
        assert!(e.to_string().contains("needs engine >=9"));

        let mut ed = cand("ed", "1.0.0", &[]);
        ed.usable = Err(Unusable::Target { target: PluginTarget::DedicatedServer });
        let e = run(&[cand("a", "1.0.0", &[("ed", "*", false)]), ed], &["a"]).unwrap_err();
        assert!(matches!(e, ResolveError::TargetUnavailable { .. }), "{e}");

        let blocked: BTreeMap<String, String> = [("lib".to_string(), "disabled in project".to_string())].into();
        let cands = [cand("a", "1.0.0", &[("lib", "*", false)]), cand("lib", "1.0.0", &[])];
        let e = resolve(&ResolveInput {
            candidates: &cands,
            roots: &["a".to_string()],
            blocked: &blocked,
            locked: &BTreeMap::new(),
        })
        .unwrap_err();
        assert!(e.to_string().contains("disabled in project"), "{e}");
        assert_eq!(e.culprit(), Some("a"));
    }

    #[test]
    fn lock_pins_preferred_version() {
        let cands = [cand("lib", "1.0.0", &[]), cand("lib", "1.4.0", &[])];
        let locked: BTreeMap<String, Version> = [("lib".to_string(), Version::new(1, 0, 0))].into();
        let r = resolve(&ResolveInput {
            candidates: &cands,
            roots: &["lib".to_string()],
            blocked: &BTreeMap::new(),
            locked: &locked,
        })
        .unwrap();
        assert_eq!(r.versions["lib"], Version::new(1, 0, 0));
    }
}
