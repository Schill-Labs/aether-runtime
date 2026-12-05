//! Basic OpenUSD stage composition (subLayers, references, payloads, inherits, variantSets).
//!
//! Composition follows strongest-opinion-wins semantics (LIVRPS: Local > Inherits > VariantSets >
//! References > Payloads > Specializes, with `subLayers` ordered strongest-first under the root
//! layer). Referenced subtrees remap internal SdfPaths from the referenced root path to the
//! mounting prim path so materials and shader connections stay intact.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::layer::{AssetRef, AttrSpec, Layer, PrimSpec, PropertySpec, RelSpec, Specifier, UpAxis};
use crate::{parse_layer_bytes, UsdError};

const MAX_COMPOSITION_DEPTH: usize = 32;

/// Composed USD stage ready for scene extraction.
#[derive(Clone, Debug)]
pub struct ComposedStage {
    pub up_axis: UpAxis,
    pub meters_per_unit: f64,
    pub start_time_code: Option<f64>,
    pub time_codes_per_second: f64,
    pub root_prims: Vec<PrimSpec>,
    pub notes: Vec<String>,
}

/// Compose a root [`Layer`] using a filesystem-backed layer cache.
pub fn compose_layer(root: Layer) -> Result<ComposedStage, UsdError> {
    let mut cache = LayerCache::new();
    let mut active_layers = HashSet::new();
    if let Some(p) = &root.source_path {
        active_layers.insert(canonical_or_clean(p));
    }

    let mut notes = Vec::new();
    let flattened = flatten_sublayers(root, &mut cache, &mut active_layers, 0, &mut notes)?;

    let up_axis = flattened.up_axis.unwrap_or(UpAxis::Y);
    let meters_per_unit = match flattened.meters_per_unit {
        Some(m) if m.is_finite() && m > 0.0 => m,
        _ => 0.01,
    };
    let time_codes_per_second = flattened
        .time_codes_per_second
        .or(flattened.frames_per_second)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(24.0);

    // Snapshot of the sublayer-flattened root layer for internal references / inherits.
    let stage_snapshot = flattened.clone();
    let mut composed_roots = Vec::with_capacity(flattened.root_prims.len());
    let mut prim_stack = HashSet::new();
    for prim in flattened.root_prims {
        let path = format!("/{}", prim.name);
        let resolved = compose_prim(
            prim,
            &path,
            &stage_snapshot,
            &mut cache,
            &mut prim_stack,
            0,
            &mut notes,
        )?;
        composed_roots.push(resolved);
    }

    Ok(ComposedStage {
        up_axis,
        meters_per_unit,
        start_time_code: flattened.start_time_code,
        time_codes_per_second,
        root_prims: composed_roots,
        notes,
    })
}

struct LayerCache {
    layers: HashMap<PathBuf, Layer>,
}

impl LayerCache {
    fn new() -> Self {
        Self {
            layers: HashMap::new(),
        }
    }

    fn load(&mut self, path: &Path) -> Result<Layer, UsdError> {
        let key = canonical_or_clean(path);
        if let Some(cached) = self.layers.get(&key) {
            return Ok(cached.clone());
        }
        let bytes = fs::read(path).map_err(|e| UsdError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        let layer = parse_layer_bytes(&bytes, Some(path.to_path_buf()))?;
        self.layers.insert(key, layer.clone());
        Ok(layer)
    }
}

fn flatten_sublayers(
    mut layer: Layer,
    cache: &mut LayerCache,
    active_layers: &mut HashSet<PathBuf>,
    depth: usize,
    notes: &mut Vec<String>,
) -> Result<Layer, UsdError> {
    if depth >= MAX_COMPOSITION_DEPTH || layer.sub_layers.is_empty() {
        return Ok(layer);
    }
    let base_dir = layer.source_dir();
    let sub_layers = std::mem::take(&mut layer.sub_layers);

    for sub in sub_layers {
        let Some(sub_path) = resolve_local_asset(base_dir.as_deref(), &sub.asset_path) else {
            notes.push(format!("usd_sublayer_unresolved:{}", sub.asset_path));
            continue;
        };
        let key = canonical_or_clean(&sub_path);
        if active_layers.contains(&key) {
            notes.push(format!("usd_sublayer_cycle_skipped:{}", sub.asset_path));
            continue;
        }
        let loaded = match cache.load(&sub_path) {
            Ok(l) => l,
            Err(err) => {
                notes.push(format!("usd_sublayer_load_failed:{}:{err}", sub.asset_path));
                continue;
            }
        };
        active_layers.insert(key.clone());
        let weaker = flatten_sublayers(loaded, cache, active_layers, depth + 1, notes)?;
        active_layers.remove(&key);

        // Merge stage metadata (stronger wins).
        if layer.up_axis.is_none() {
            layer.up_axis = weaker.up_axis;
        }
        if layer.meters_per_unit.is_none() {
            layer.meters_per_unit = weaker.meters_per_unit;
        }
        if layer.default_prim.is_none() {
            layer.default_prim = weaker.default_prim;
        }
        if layer.start_time_code.is_none() {
            layer.start_time_code = weaker.start_time_code;
        }
        if layer.end_time_code.is_none() {
            layer.end_time_code = weaker.end_time_code;
        }
        if layer.time_codes_per_second.is_none() {
            layer.time_codes_per_second = weaker.time_codes_per_second;
        }
        if layer.frames_per_second.is_none() {
            layer.frames_per_second = weaker.frames_per_second;
        }

        // Merge root prims (stronger `layer` wins over `weaker`).
        for wprim in weaker.root_prims {
            if let Some(existing) = layer.root_prims.iter_mut().find(|p| p.name == wprim.name) {
                merge_prim_weaker_into_stronger(existing, wprim);
            } else {
                layer.root_prims.push(wprim);
            }
        }
    }

    Ok(layer)
}

fn compose_prim(
    mut prim: PrimSpec,
    prim_path: &str,
    current_layer: &Layer,
    cache: &mut LayerCache,
    stack: &mut HashSet<(Option<PathBuf>, String)>,
    depth: usize,
    notes: &mut Vec<String>,
) -> Result<PrimSpec, UsdError> {
    if depth >= MAX_COMPOSITION_DEPTH {
        notes.push(format!("usd_composition_depth_limit:{prim_path}"));
        return Ok(prim);
    }

    // 1. Apply VariantSets selected on this prim (weaker than Local, stronger than References).
    let selections = prim.variant_selections.clone();
    for (set_name, sel_name) in &selections {
        if let Some(variant_prim) = prim
            .variant_sets
            .get(set_name)
            .and_then(|set| set.get(sel_name))
            .cloned()
        {
            merge_prim_weaker_into_stronger(&mut prim, variant_prim);
        }
    }

    // 2. Apply Inherits (internal class/prim paths).
    let inherits = prim.inherits.resolve();
    for target_path in inherits {
        let key = (current_layer.source_path.clone(), target_path.clone());
        if stack.contains(&key) {
            continue;
        }
        if let Some(mut target) = current_layer.find_prim(&target_path).cloned() {
            stack.insert(key.clone());
            target = compose_prim(
                target,
                &target_path,
                current_layer,
                cache,
                stack,
                depth + 1,
                notes,
            )?;
            stack.remove(&key);
            remap_prim_paths(&mut target, &target_path, prim_path);
            // Inheriting from a `class` prim should not turn a `def` into a `class`, nor should
            // `class` specifier override `def`.
            if target.specifier == Specifier::Class {
                target.specifier = Specifier::Over;
            }
            merge_prim_weaker_into_stronger(&mut prim, target);
        }
    }

    // 3. Apply References and Payloads (strongest-first in each list; references stronger than payloads).
    let refs = prim.references.resolve();
    let payloads = prim.payloads.resolve();
    for asset_ref in refs.into_iter().chain(payloads) {
        if let Some(mut target) = resolve_asset_ref(
            &asset_ref,
            prim_path,
            current_layer,
            cache,
            stack,
            depth + 1,
            notes,
        )? {
            // Re-apply variants if the referenced prim defined variantSets selected by the local prim.
            for (set_name, sel_name) in &prim.variant_selections {
                if let Some(vprim) = target
                    .variant_sets
                    .get(set_name)
                    .and_then(|set| set.get(sel_name))
                    .cloned()
                {
                    merge_prim_weaker_into_stronger(&mut target, vprim);
                }
            }
            merge_prim_weaker_into_stronger(&mut prim, target);
        }
    }

    // 4. Apply Specializes (weakest).
    let specializes = prim.specializes.resolve();
    for target_path in specializes {
        let key = (current_layer.source_path.clone(), target_path.clone());
        if stack.contains(&key) {
            continue;
        }
        if let Some(mut target) = current_layer.find_prim(&target_path).cloned() {
            stack.insert(key.clone());
            target = compose_prim(
                target,
                &target_path,
                current_layer,
                cache,
                stack,
                depth + 1,
                notes,
            )?;
            stack.remove(&key);
            remap_prim_paths(&mut target, &target_path, prim_path);
            if target.specifier == Specifier::Class {
                target.specifier = Specifier::Over;
            }
            merge_prim_weaker_into_stronger(&mut prim, target);
        }
    }

    // 5. Recursively compose children.
    let children = std::mem::take(&mut prim.children);
    let mut composed_children = Vec::with_capacity(children.len());
    for child in children {
        let child_path = format!("{prim_path}/{}", child.name);
        composed_children.push(compose_prim(
            child,
            &child_path,
            current_layer,
            cache,
            stack,
            depth + 1,
            notes,
        )?);
    }
    prim.children = composed_children;

    Ok(prim)
}

fn resolve_asset_ref(
    asset_ref: &AssetRef,
    mount_path: &str,
    current_layer: &Layer,
    cache: &mut LayerCache,
    stack: &mut HashSet<(Option<PathBuf>, String)>,
    depth: usize,
    notes: &mut Vec<String>,
) -> Result<Option<PrimSpec>, UsdError> {
    if asset_ref.asset_path.is_empty() {
        // Internal reference within the current layer (`</SomePrim>`).
        let Some(target_path) = asset_ref.prim_path.as_deref() else {
            return Ok(None);
        };
        let key = (current_layer.source_path.clone(), target_path.to_string());
        if stack.contains(&key) {
            notes.push(format!("usd_ref_cycle_skipped:{target_path}"));
            return Ok(None);
        }
        let Some(mut target) = current_layer.find_prim(target_path).cloned() else {
            notes.push(format!("usd_internal_ref_missing:{target_path}"));
            return Ok(None);
        };
        stack.insert(key.clone());
        target = compose_prim(
            target,
            target_path,
            current_layer,
            cache,
            stack,
            depth,
            notes,
        )?;
        stack.remove(&key);
        remap_prim_paths(&mut target, target_path, mount_path);
        return Ok(Some(target));
    }

    // External reference/payload to a local file.
    let base_dir = asset_ref
        .source_dir
        .as_deref()
        .or_else(|| current_layer.source_path.as_deref().and_then(Path::parent));
    let Some(file_path) = resolve_local_asset(base_dir, &asset_ref.asset_path) else {
        notes.push(format!("usd_ref_unresolved:{}", asset_ref.asset_path));
        return Ok(None);
    };
    let loaded = match cache.load(&file_path) {
        Ok(l) => l,
        Err(err) => {
            notes.push(format!(
                "usd_ref_load_failed:{}:{err}",
                asset_ref.asset_path
            ));
            return Ok(None);
        }
    };
    let mut sub_active = HashSet::new();
    sub_active.insert(canonical_or_clean(&file_path));
    let target_layer = flatten_sublayers(loaded, cache, &mut sub_active, depth, notes)?;

    let target_path = if let Some(explicit) = &asset_ref.prim_path {
        explicit.clone()
    } else if let Some(default_prim) = &target_layer.default_prim {
        if default_prim.starts_with('/') {
            default_prim.clone()
        } else {
            format!("/{default_prim}")
        }
    } else if let Some(first_root) = target_layer.root_prims.first() {
        format!("/{}", first_root.name)
    } else {
        return Ok(None);
    };

    let key = (Some(canonical_or_clean(&file_path)), target_path.clone());
    if stack.contains(&key) {
        notes.push(format!(
            "usd_ref_cycle_skipped:{}<{target_path}>",
            asset_ref.asset_path
        ));
        return Ok(None);
    }
    let Some(mut target) = target_layer.find_prim(&target_path).cloned() else {
        notes.push(format!(
            "usd_ref_prim_missing:{}<{target_path}>",
            asset_ref.asset_path
        ));
        return Ok(None);
    };
    stack.insert(key.clone());
    target = compose_prim(
        target,
        &target_path,
        &target_layer,
        cache,
        stack,
        depth,
        notes,
    )?;
    stack.remove(&key);
    remap_prim_paths(&mut target, &target_path, mount_path);
    Ok(Some(target))
}

/// Merge a weaker [`PrimSpec`] into a stronger [`PrimSpec`] (strongest opinion wins).
pub(crate) fn merge_prim_weaker_into_stronger(stronger: &mut PrimSpec, weaker: PrimSpec) {
    if stronger.specifier == Specifier::Over && weaker.specifier == Specifier::Def {
        stronger.specifier = Specifier::Def;
    }
    if stronger.type_name.is_none() {
        stronger.type_name = weaker.type_name;
    }
    if stronger.active.is_none() {
        stronger.active = weaker.active;
    }
    if stronger.kind.is_none() {
        stronger.kind = weaker.kind;
    }
    if stronger.source_dir.is_none() {
        stronger.source_dir = weaker.source_dir;
    }
    stronger.references = stronger.references.compose_with_weaker(&weaker.references);
    stronger.payloads = stronger.payloads.compose_with_weaker(&weaker.payloads);
    stronger.inherits = stronger.inherits.compose_with_weaker(&weaker.inherits);
    stronger.specializes = stronger
        .specializes
        .compose_with_weaker(&weaker.specializes);

    for (k, v) in weaker.variant_selections {
        stronger.variant_selections.entry(k).or_insert(v);
    }
    for (set_name, variants) in weaker.variant_sets {
        let dst_set = stronger.variant_sets.entry(set_name).or_default();
        for (vname, vprim) in variants {
            if let Some(existing) = dst_set.get_mut(&vname) {
                merge_prim_weaker_into_stronger(existing, vprim);
            } else {
                dst_set.insert(vname, vprim);
            }
        }
    }

    for (prop_name, wprop) in weaker.properties {
        match stronger.properties.get_mut(&prop_name) {
            None => {
                stronger.properties.insert(prop_name, wprop);
            }
            Some(sprop) => merge_property_weaker_into_stronger(sprop, wprop),
        }
    }

    for wchild in weaker.children {
        if let Some(schild) = stronger.child_mut(&wchild.name) {
            merge_prim_weaker_into_stronger(schild, wchild);
        } else {
            stronger.children.push(wchild);
        }
    }
}

fn merge_property_weaker_into_stronger(stronger: &mut PropertySpec, weaker: PropertySpec) {
    match (stronger, weaker) {
        (PropertySpec::Attribute(s), PropertySpec::Attribute(w)) => {
            merge_attr_weaker_into_stronger(s, *w);
        }
        (PropertySpec::Relationship(s), PropertySpec::Relationship(w)) => {
            merge_rel_weaker_into_stronger(s, w);
        }
        _ => {}
    }
}

fn merge_attr_weaker_into_stronger(stronger: &mut AttrSpec, weaker: AttrSpec) {
    if stronger.type_name.is_empty() {
        stronger.type_name = weaker.type_name;
    }
    if !stronger.value_blocked {
        if stronger.default_value.is_none() && weaker.default_value.is_some() {
            stronger.default_value = weaker.default_value;
            if stronger.source_dir.is_none() {
                stronger.source_dir = weaker.source_dir.clone();
            }
        }
        if stronger.time_samples.is_empty() && !weaker.time_samples.is_empty() {
            stronger.time_samples = weaker.time_samples;
            if stronger.source_dir.is_none() {
                stronger.source_dir = weaker.source_dir;
            }
        }
    }
    stronger.connections = stronger
        .connections
        .compose_with_weaker(&weaker.connections);
    if stronger.interpolation.is_none() {
        stronger.interpolation = weaker.interpolation;
    }
    if stronger.element_size.is_none() {
        stronger.element_size = weaker.element_size;
    }
}

fn merge_rel_weaker_into_stronger(stronger: &mut RelSpec, weaker: RelSpec) {
    stronger.targets = stronger.targets.compose_with_weaker(&weaker.targets);
}

/// Remap SdfPaths inside a referenced/inherited prim subtree from `from_prefix` to `to_prefix`.
fn remap_prim_paths(prim: &mut PrimSpec, from_prefix: &str, to_prefix: &str) {
    if from_prefix == to_prefix {
        return;
    }
    let remap_one = |p: &mut String| {
        if p == from_prefix {
            *p = to_prefix.to_string();
        } else if let Some(rest) = p.strip_prefix(from_prefix) {
            if rest.starts_with('/') || rest.starts_with('.') {
                *p = format!("{to_prefix}{rest}");
            }
        }
    };
    let remap_list = |list: &mut crate::layer::ListOp<String>| {
        if let Some(exp) = &mut list.explicit {
            for item in exp {
                remap_one(item);
            }
        }
        for item in &mut list.prepended {
            remap_one(item);
        }
        for item in &mut list.appended {
            remap_one(item);
        }
        for item in &mut list.added {
            remap_one(item);
        }
        for item in &mut list.deleted {
            remap_one(item);
        }
        for item in &mut list.ordered {
            remap_one(item);
        }
    };

    remap_list(&mut prim.inherits);
    remap_list(&mut prim.specializes);
    for prop in prim.properties.values_mut() {
        match prop {
            PropertySpec::Attribute(a) => remap_list(&mut a.connections),
            PropertySpec::Relationship(r) => remap_list(&mut r.targets),
        }
    }
    for child in &mut prim.children {
        remap_prim_paths(child, from_prefix, to_prefix);
    }
}

/// Resolve a local USD asset path (`@sub/file.usda@`) relative to `base_dir`.
/// Rejects remote URI schemes (`http://`, etc.) and empty strings.
pub(crate) fn resolve_local_asset(base_dir: Option<&Path>, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains("://") {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    let candidate = Path::new(&normalized);
    if candidate.is_absolute() {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let base = base_dir?;
    // Normalize `.` and `..` cleanly.
    let joined = clean_join(base, candidate);
    joined.is_file().then_some(joined)
}

fn clean_join(base: &Path, rel: &Path) -> PathBuf {
    let mut out = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(seg) => out.push(seg),
            Component::RootDir | Component::Prefix(_) => return rel.to_path_buf(),
        }
    }
    out
}

fn canonical_or_clean(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
