use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

use aether_core::asset_meta::AssetId;
use aether_diag::codes;
use aether_diag::{Diagnostic, Report};

use crate::catalog::{self, AssetRecord, Catalog};
use crate::paths;
use crate::scan::{self, Class, MissingRef};

pub struct Graph {
    assets: Vec<AssetRecord>,
    edges: Vec<Edge>,
    missing: Vec<MissingRef>,
    cycles: Vec<Vec<AssetId>>,
    orphans: Vec<AssetId>,
    by_id: BTreeMap<AssetId, usize>,
    by_path: BTreeMap<String, AssetId>,
    report: Report,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: AssetId,
    pub to: AssetId,
    pub kind: String,
    pub via: String,
}

impl Graph {
    pub fn assets(&self) -> &[AssetRecord] {
        &self.assets
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn missing(&self) -> &[MissingRef] {
        &self.missing
    }

    pub fn cycles(&self) -> &[Vec<AssetId>] {
        &self.cycles
    }

    pub fn orphans(&self) -> &[AssetId] {
        &self.orphans
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn get(&self, id: &AssetId) -> Option<&AssetRecord> {
        self.by_id.get(id).map(|&index| &self.assets[index])
    }

    pub fn lookup(&self, token: &str) -> Option<AssetId> {
        let token = token.trim();
        if let Ok(id) = AssetId::from_str(token) {
            if self.by_id.contains_key(&id) {
                return Some(id);
            }
        }
        let rel = paths::norm_rel(token)?;
        self.by_path.get(&rel).copied()
    }

    pub fn dependents(&self, id: &AssetId) -> Vec<AssetId> {
        related(&self.edges, *id, true)
    }

    pub fn dependencies(&self, id: &AssetId) -> Vec<AssetId> {
        related(&self.edges, *id, false)
    }
}

pub fn load(project: &Path) -> Result<Graph, String> {
    let project_abs = paths::project_abs(project)?;
    let mut cat = catalog::open(&project_abs)?;
    let found = scan::scan(&project_abs, &cat)?;
    Ok(assemble(&mut cat, found))
}

fn assemble(cat: &mut Catalog, found: crate::scan::Found) -> Graph {
    let mut edges = Vec::new();
    let mut missing = found.missing;
    let mut diagnostics = std::mem::take(&mut cat.diagnostics);
    diagnostics.extend(found.diagnostics);
    for raw in &found.refs {
        let from = cat.by_path.get(&raw.owner).copied();
        let ref_path = raw
            .path
            .clone()
            .or_else(|| raw.guid.clone())
            .unwrap_or_default();
        match scan::classify(raw, cat) {
            Class::Edge(to) => {
                let Some(from) = from else {
                    continue;
                };
                if from == to {
                    continue;
                }
                edges.push(Edge {
                    from,
                    to,
                    kind: raw.kind.clone(),
                    via: raw.via.clone(),
                });
            }
            Class::Missing => missing.push(MissingRef {
                from_path: raw.owner.clone(),
                from_id: from,
                ref_path,
                guid: raw.guid.clone(),
                kind: raw.kind.clone(),
            }),
            Class::Skip => {}
        }
    }
    edges.sort_by_key(edge_key);
    edges.dedup();
    missing.sort_by(|a, b| {
        a.from_path
            .cmp(&b.from_path)
            .then(a.ref_path.cmp(&b.ref_path))
            .then(a.kind.cmp(&b.kind))
    });
    missing.dedup();

    let mut deps: BTreeMap<AssetId, BTreeSet<AssetId>> = BTreeMap::new();
    let mut rev: BTreeMap<AssetId, BTreeSet<AssetId>> = BTreeMap::new();
    for edge in &edges {
        deps.entry(edge.from).or_default().insert(edge.to);
        rev.entry(edge.to).or_default().insert(edge.from);
    }
    let ids: Vec<AssetId> = cat.assets.iter().map(|asset| asset.id).collect();
    let cycles = cycles_of(&ids, &deps);
    let mut orphans = Vec::new();
    for asset in &cat.assets {
        if asset.kind.eq_ignore_ascii_case("scene") {
            continue;
        }
        if rev.get(&asset.id).is_none_or(|set| set.is_empty()) {
            orphans.push(asset.id);
        }
    }
    orphans.sort_by_key(|id| id.to_string());

    for item in &missing {
        diagnostics.push(
            Diagnostic::new(
                &codes::REF_MISSING,
                format!("missing reference {}", item.ref_path),
            )
            .with_asset(&item.from_path)
            .with_span(&item.ref_path)
            .with_fix_args(serde_json::json!({ "path": item.ref_path })),
        );
    }
    for id in &orphans {
        let path = cat
            .assets
            .iter()
            .find(|asset| asset.id == *id)
            .map(|asset| asset.path.as_str())
            .unwrap_or("");
        diagnostics.push(
            Diagnostic::new(&codes::REF_ORPHAN, format!("nothing depends on {path}"))
                .with_asset(path)
                .with_span(id.to_string()),
        );
    }
    for cycle in &cycles {
        let text = cycle
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(" -> ");
        diagnostics.push(
            Diagnostic::new(&codes::REF_CYCLE, format!("dependency cycle {text}")).with_span(text),
        );
    }
    let mut by_id = BTreeMap::new();
    let mut by_path = BTreeMap::new();
    for (index, asset) in cat.assets.iter().enumerate() {
        by_id.insert(asset.id, index);
        by_path.insert(asset.path.clone(), asset.id);
    }
    Graph {
        assets: std::mem::take(&mut cat.assets),
        edges,
        missing,
        cycles,
        orphans,
        by_id,
        by_path,
        report: report::finish(diagnostics),
    }
}

fn related(edges: &[Edge], id: AssetId, inbound: bool) -> Vec<AssetId> {
    let mut ids: Vec<AssetId> = edges
        .iter()
        .filter(|edge| {
            if inbound {
                edge.to == id
            } else {
                edge.from == id
            }
        })
        .map(|edge| if inbound { edge.from } else { edge.to })
        .collect();
    ids.sort_by_key(|id| id.to_string());
    ids.dedup();
    ids
}

fn edge_key(edge: &Edge) -> (String, String, String, String) {
    (
        edge.from.to_string(),
        edge.to.to_string(),
        edge.kind.clone(),
        edge.via.clone(),
    )
}

fn cycles_of(nodes: &[AssetId], deps: &BTreeMap<AssetId, BTreeSet<AssetId>>) -> Vec<Vec<AssetId>> {
    let mut color: BTreeMap<AssetId, u8> = BTreeMap::new();
    let mut stack = Vec::new();
    let mut found = Vec::new();
    let mut order = nodes.to_vec();
    order.sort_by_key(|id| id.to_string());
    for node in order {
        if color.get(&node).copied().unwrap_or(0) == 0 {
            dfs(node, deps, &mut color, &mut stack, &mut found);
        }
    }
    found.sort_by(|a, b| {
        let left: Vec<String> = a.iter().map(|id| id.to_string()).collect();
        let right: Vec<String> = b.iter().map(|id| id.to_string()).collect();
        left.cmp(&right)
    });
    found.dedup();
    found
}

fn dfs(
    node: AssetId,
    deps: &BTreeMap<AssetId, BTreeSet<AssetId>>,
    color: &mut BTreeMap<AssetId, u8>,
    stack: &mut Vec<AssetId>,
    found: &mut Vec<Vec<AssetId>>,
) {
    color.insert(node, 1);
    stack.push(node);
    if let Some(nexts) = deps.get(&node) {
        for next in nexts.iter().copied() {
            match color.get(&next).copied().unwrap_or(0) {
                1 => {
                    if let Some(start) = stack.iter().position(|id| *id == next) {
                        let mut cycle = stack[start..].to_vec();
                        cycle.push(next);
                        found.push(canon(cycle));
                    }
                }
                0 => dfs(next, deps, color, stack, found),
                _ => {}
            }
        }
    }
    stack.pop();
    color.insert(node, 2);
}

fn canon(mut cycle: Vec<AssetId>) -> Vec<AssetId> {
    if cycle.len() >= 2 && cycle.first() == cycle.last() {
        cycle.pop();
    }
    if cycle.is_empty() {
        return cycle;
    }
    let start = cycle
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.to_string().cmp(&b.1.to_string()))
        .map(|(index, _)| index)
        .unwrap_or(0);
    let mut rotated = cycle[start..].to_vec();
    rotated.extend_from_slice(&cycle[..start]);
    let first = rotated[0];
    rotated.push(first);
    rotated
}

pub mod report {
    use aether_diag::{Diagnostic, Report};

    pub fn finish(mut diagnostics: Vec<Diagnostic>) -> Report {
        diagnostics.sort_by(|a, b| {
            a.asset
                .cmp(&b.asset)
                .then(a.code.cmp(b.code))
                .then(a.span.cmp(&b.span))
                .then(a.message.cmp(&b.message))
        });
        diagnostics.dedup();
        Report::from_diagnostics(diagnostics)
    }
}
