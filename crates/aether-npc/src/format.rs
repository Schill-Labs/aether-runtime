//! Versioned JSON data formats and `aether-diag` (`AE-NPC-*`) validation for behavior trees,
//! utility action sets, perception configurations, and combined NPC profiles.

use crate::blackboard::{BlackboardCondition, BlackboardKeyDecl, BlackboardType};
use crate::bt::{ActionRegistry, BehaviorTree, BtNodeDef, ParallelPolicy};
use crate::perception::{PerceptionConfig, SoundFalloff};
use crate::utility::{ResponseCurve, SelectionPolicy, UtilityActionDef, UtilitySet};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Schema identifier for serialized behavior tree assets.
pub const BT_SCHEMA: &str = "aether.npc.bt.v1";

/// Schema identifier for serialized utility action set assets.
pub const UTILITY_SCHEMA: &str = "aether.npc.utility.v1";

/// Schema identifier for serialized perception configuration assets.
pub const PERCEPTION_SCHEMA: &str = "aether.npc.perception.v1";

/// Schema identifier for combined NPC profile assets.
pub const PROFILE_SCHEMA: &str = "aether.npc.profile.v1";

fn default_true() -> bool {
    true
}

/// Top-level JSON document describing a behavior tree and its declared blackboard schema.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviorTreeAsset {
    /// Must equal [`BT_SCHEMA`].
    pub schema: String,
    /// Human-readable tree name.
    pub name: String,
    /// Optional declared blackboard keys and defaults.
    #[serde(default)]
    pub blackboard: Vec<BlackboardKeyDecl>,
    /// Root node definition.
    pub root: BtNodeDef,
}

impl BehaviorTreeAsset {
    /// Validate and compile this asset into an immutable [`BehaviorTree`].
    pub fn compile(&self) -> Result<BehaviorTree, Report> {
        let report = validate_behavior_tree(self);
        if report.has_error() {
            return Err(report);
        }
        Ok(BehaviorTree::from_parts(
            self.name.clone(),
            self.blackboard.clone(),
            &self.root,
        ))
    }

    /// Validate against `registry` and compile into an immutable [`BehaviorTree`].
    pub fn compile_with_registry<C>(
        &self,
        registry: &ActionRegistry<C>,
    ) -> Result<BehaviorTree, Report> {
        let report = validate_behavior_tree_with_registry(self, registry);
        if report.has_error() {
            return Err(report);
        }
        Ok(BehaviorTree::from_parts(
            self.name.clone(),
            self.blackboard.clone(),
            &self.root,
        ))
    }
}

/// Top-level JSON document describing a utility AI action set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UtilitySetAsset {
    /// Must equal [`UTILITY_SCHEMA`].
    pub schema: String,
    /// Action set name.
    pub name: String,
    /// Selection strategy.
    #[serde(default)]
    pub policy: SelectionPolicy,
    /// Whether Dave Mark's IAUS compensation factor is enabled (default `true`).
    #[serde(default = "default_true")]
    pub use_compensation: bool,
    /// Optional score margin that breaks active commitment early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commitment_override_margin: Option<f32>,
    /// Candidate utility actions.
    pub actions: Vec<UtilityActionDef>,
}

impl UtilitySetAsset {
    /// Wrap a [`UtilitySet`] in a versioned JSON envelope.
    pub fn from_set(set: UtilitySet) -> Self {
        Self {
            schema: UTILITY_SCHEMA.to_string(),
            name: set.name,
            policy: set.policy,
            use_compensation: set.use_compensation,
            commitment_override_margin: set.commitment_override_margin,
            actions: set.actions,
        }
    }

    /// Convert to a runtime [`UtilitySet`] without re-validating.
    pub fn into_set(self) -> UtilitySet {
        UtilitySet {
            name: self.name,
            policy: self.policy,
            use_compensation: self.use_compensation,
            commitment_override_margin: self.commitment_override_margin,
            actions: self.actions,
        }
    }

    /// Borrow as a [`UtilitySet`] clone.
    pub fn to_set(&self) -> UtilitySet {
        UtilitySet {
            name: self.name.clone(),
            policy: self.policy,
            use_compensation: self.use_compensation,
            commitment_override_margin: self.commitment_override_margin,
            actions: self.actions.clone(),
        }
    }
}

/// Top-level JSON document describing an NPC perception configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerceptionAsset {
    /// Must equal [`PERCEPTION_SCHEMA`].
    pub schema: String,
    /// Profile name.
    pub name: String,
    /// Sensor and awareness parameters.
    pub config: PerceptionConfig,
}

/// Combined JSON asset bundling perception, behavior tree, and optional utility set for one NPC archetype.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcProfileAsset {
    /// Must equal [`PROFILE_SCHEMA`].
    pub schema: String,
    /// Archetype name (e.g. `"patrol_guard"`).
    pub name: String,
    /// Perception sensor configuration.
    #[serde(default)]
    pub perception: PerceptionConfig,
    /// Behavior tree definition.
    pub behavior_tree: BehaviorTreeAsset,
    /// Optional utility action set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utility_set: Option<UtilitySetAsset>,
}

/// Parse and validate a [`BehaviorTreeAsset`] from JSON.
pub fn parse_behavior_tree_json(json: &str) -> Result<BehaviorTreeAsset, Report> {
    let asset: BehaviorTreeAsset = serde_json::from_str(json).map_err(|err| {
        Report::single(Diagnostic::new(
            &codes::NPC_PARSE_ERROR,
            format!("failed to parse behavior tree JSON: {err}"),
        ))
    })?;
    let report = validate_behavior_tree(&asset);
    if report.has_error() {
        return Err(report);
    }
    Ok(asset)
}

/// Parse, validate, and compile a [`BehaviorTree`] from JSON.
pub fn compile_behavior_tree_json(json: &str) -> Result<BehaviorTree, Report> {
    let asset = parse_behavior_tree_json(json)?;
    asset.compile()
}

/// Parse, validate against `registry`, and compile a [`BehaviorTree`] from JSON.
pub fn compile_behavior_tree_json_with_registry<C>(
    json: &str,
    registry: &ActionRegistry<C>,
) -> Result<BehaviorTree, Report> {
    let asset: BehaviorTreeAsset = serde_json::from_str(json).map_err(|err| {
        Report::single(Diagnostic::new(
            &codes::NPC_PARSE_ERROR,
            format!("failed to parse behavior tree JSON: {err}"),
        ))
    })?;
    asset.compile_with_registry(registry)
}

/// Parse and validate a [`UtilitySetAsset`] from JSON.
pub fn parse_utility_set_json(json: &str) -> Result<UtilitySetAsset, Report> {
    let asset: UtilitySetAsset = serde_json::from_str(json).map_err(|err| {
        Report::single(Diagnostic::new(
            &codes::NPC_PARSE_ERROR,
            format!("failed to parse utility set JSON: {err}"),
        ))
    })?;
    let report = validate_utility_asset(&asset);
    if report.has_error() {
        return Err(report);
    }
    Ok(asset)
}

/// Parse, validate, and extract a runtime [`UtilitySet`] from JSON.
pub fn load_utility_set_json(json: &str) -> Result<UtilitySet, Report> {
    Ok(parse_utility_set_json(json)?.into_set())
}

/// Parse and validate a [`PerceptionAsset`] from JSON.
pub fn parse_perception_json(json: &str) -> Result<PerceptionAsset, Report> {
    let asset: PerceptionAsset = serde_json::from_str(json).map_err(|err| {
        Report::single(Diagnostic::new(
            &codes::NPC_PARSE_ERROR,
            format!("failed to parse perception config JSON: {err}"),
        ))
    })?;
    let report = validate_perception_asset(&asset);
    if report.has_error() {
        return Err(report);
    }
    Ok(asset)
}

/// Parse, validate, and extract a [`PerceptionConfig`] from JSON.
pub fn load_perception_config_json(json: &str) -> Result<PerceptionConfig, Report> {
    Ok(parse_perception_json(json)?.config)
}

/// Parse and validate a combined [`NpcProfileAsset`] from JSON.
pub fn parse_npc_profile_json(json: &str) -> Result<NpcProfileAsset, Report> {
    let asset: NpcProfileAsset = serde_json::from_str(json).map_err(|err| {
        Report::single(Diagnostic::new(
            &codes::NPC_PARSE_ERROR,
            format!("failed to parse NPC profile JSON: {err}"),
        ))
    })?;
    let report = validate_npc_profile(&asset);
    if report.has_error() {
        return Err(report);
    }
    Ok(asset)
}

/// Validate a [`BehaviorTreeAsset`] structurally and against its declared blackboard schema.
pub fn validate_behavior_tree(asset: &BehaviorTreeAsset) -> Report {
    let mut diagnostics = Vec::new();
    validate_bt_into(asset, "", &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

/// Validate a [`BehaviorTreeAsset`] structurally and verify every action/condition exists in `registry`.
pub fn validate_behavior_tree_with_registry<C>(
    asset: &BehaviorTreeAsset,
    registry: &ActionRegistry<C>,
) -> Report {
    let mut diagnostics = Vec::new();
    validate_bt_into(asset, "", &mut diagnostics);
    check_registry_refs(&asset.root, "root", registry, &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

fn prefix_span(prefix: &str, span: &str) -> String {
    if prefix.is_empty() {
        span.to_string()
    } else {
        format!("{prefix}.{span}")
    }
}

fn validate_bt_into(asset: &BehaviorTreeAsset, prefix: &str, out: &mut Vec<Diagnostic>) {
    if asset.schema != BT_SCHEMA {
        out.push(
            Diagnostic::new(
                &codes::NPC_UNSUPPORTED_SCHEMA,
                format!(
                    "expected behavior tree schema {BT_SCHEMA:?}, got {:?}",
                    asset.schema
                ),
            )
            .with_span(prefix_span(prefix, "schema")),
        );
    }
    if asset.name.trim().is_empty() {
        out.push(
            Diagnostic::new(
                &codes::NPC_EMPTY_KEY,
                "behavior tree name must not be empty",
            )
            .with_span(prefix_span(prefix, "name")),
        );
    }

    let mut declared: BTreeMap<&str, BlackboardType> = BTreeMap::new();
    for (idx, decl) in asset.blackboard.iter().enumerate() {
        let span = prefix_span(prefix, &format!("blackboard[{idx}]"));
        if decl.key.trim().is_empty() {
            out.push(
                Diagnostic::new(
                    &codes::NPC_EMPTY_KEY,
                    "blackboard declaration key must not be empty",
                )
                .with_span(span),
            );
            continue;
        }
        if let Some(ref default_val) = decl.default {
            if default_val.value_type() != decl.value_type {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_TYPE_MISMATCH,
                        format!(
                            "default value for blackboard key {:?} has type {}, expected {}",
                            decl.key,
                            default_val.value_type(),
                            decl.value_type
                        ),
                    )
                    .with_span(format!("{span}.default")),
                );
            } else if !default_val.is_finite() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_TYPE_MISMATCH,
                        format!(
                            "default value for blackboard key {:?} must be finite",
                            decl.key
                        ),
                    )
                    .with_span(format!("{span}.default")),
                );
            }
        }
        declared.insert(decl.key.as_str(), decl.value_type);
    }

    let mut seen_names = BTreeSet::new();
    let root_span = prefix_span(prefix, "root");
    validate_bt_node(&asset.root, &root_span, &declared, &mut seen_names, out);
}

fn validate_bt_node<'a>(
    node: &'a BtNodeDef,
    span: &str,
    declared: &BTreeMap<&str, BlackboardType>,
    seen_names: &mut BTreeSet<&'a str>,
    out: &mut Vec<Diagnostic>,
) {
    let explicit_name = match node {
        BtNodeDef::Sequence { name, .. }
        | BtNodeDef::Selector { name, .. }
        | BtNodeDef::Parallel { name, .. }
        | BtNodeDef::Inverter { name, .. }
        | BtNodeDef::Repeater { name, .. }
        | BtNodeDef::Cooldown { name, .. }
        | BtNodeDef::Timeout { name, .. }
        | BtNodeDef::Condition { name, .. }
        | BtNodeDef::BlackboardGuard { name, .. }
        | BtNodeDef::Action { name, .. }
        | BtNodeDef::CheckBlackboard { name, .. }
        | BtNodeDef::CheckCondition { name, .. }
        | BtNodeDef::Wait { name, .. } => name.as_deref(),
    };
    if let Some(name) = explicit_name {
        if !name.trim().is_empty() && !seen_names.insert(name) {
            out.push(
                Diagnostic::new(
                    &codes::NPC_DUPLICATE_NODE_NAME,
                    format!("duplicate behavior tree node name {name:?}"),
                )
                .with_span(span),
            );
        }
    }

    match node {
        BtNodeDef::Sequence { children, .. } | BtNodeDef::Selector { children, .. } => {
            if children.is_empty() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_EMPTY_COMPOSITE,
                        "composite node must have at least one child",
                    )
                    .with_span(span),
                );
            }
            for (i, child) in children.iter().enumerate() {
                validate_bt_node(
                    child,
                    &format!("{span}.children[{i}]"),
                    declared,
                    seen_names,
                    out,
                );
            }
        }
        BtNodeDef::Parallel {
            policy, children, ..
        } => {
            if children.is_empty() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_EMPTY_COMPOSITE,
                        "parallel node must have at least one child",
                    )
                    .with_span(span),
                );
            } else if let ParallelPolicy::Threshold {
                success_threshold,
                failure_threshold,
            } = *policy
            {
                let n = children.len();
                if success_threshold == 0
                    || success_threshold > n
                    || failure_threshold == 0
                    || failure_threshold > n
                {
                    out.push(
                        Diagnostic::new(
                            &codes::NPC_INVALID_THRESHOLD,
                            format!(
                                "parallel thresholds (success={success_threshold}, failure={failure_threshold}) must be in 1..={n}"
                            ),
                        )
                        .with_span(format!("{span}.policy")),
                    );
                }
            }
            for (i, child) in children.iter().enumerate() {
                validate_bt_node(
                    child,
                    &format!("{span}.children[{i}]"),
                    declared,
                    seen_names,
                    out,
                );
            }
        }
        BtNodeDef::Inverter { child, .. } => {
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::Repeater { count, child, .. } => {
            if *count == Some(0) {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_REPEAT_COUNT,
                        "repeater count must be >= 1 or omitted for infinite repeat",
                    )
                    .with_span(format!("{span}.count")),
                );
            }
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::Cooldown {
            duration_secs,
            child,
            ..
        } => {
            if !duration_secs.is_finite() || *duration_secs <= 0.0 {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_DURATION,
                        format!(
                            "cooldown duration_secs must be finite and > 0, got {duration_secs}"
                        ),
                    )
                    .with_span(format!("{span}.duration_secs")),
                );
            }
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::Timeout {
            duration_secs,
            child,
            ..
        } => {
            if !duration_secs.is_finite() || *duration_secs <= 0.0 {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_DURATION,
                        format!(
                            "timeout duration_secs must be finite and > 0, got {duration_secs}"
                        ),
                    )
                    .with_span(format!("{span}.duration_secs")),
                );
            }
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::Condition {
            predicate, child, ..
        } => {
            if predicate.trim().is_empty() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_EMPTY_KEY,
                        "condition decorator predicate name must not be empty",
                    )
                    .with_span(format!("{span}.predicate")),
                );
            }
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::BlackboardGuard {
            condition, child, ..
        } => {
            validate_bb_condition(condition, &format!("{span}.condition"), declared, out);
            validate_bt_node(child, &format!("{span}.child"), declared, seen_names, out);
        }
        BtNodeDef::Action { action, .. } => {
            if action.trim().is_empty() {
                out.push(
                    Diagnostic::new(&codes::NPC_EMPTY_KEY, "action leaf name must not be empty")
                        .with_span(format!("{span}.action")),
                );
            }
        }
        BtNodeDef::CheckBlackboard { condition, .. } => {
            validate_bb_condition(condition, &format!("{span}.condition"), declared, out);
        }
        BtNodeDef::CheckCondition { predicate, .. } => {
            if predicate.trim().is_empty() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_EMPTY_KEY,
                        "check_condition predicate name must not be empty",
                    )
                    .with_span(format!("{span}.predicate")),
                );
            }
        }
        BtNodeDef::Wait { duration_secs, .. } => {
            if !duration_secs.is_finite() || *duration_secs <= 0.0 {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_DURATION,
                        format!("wait duration_secs must be finite and > 0, got {duration_secs}"),
                    )
                    .with_span(format!("{span}.duration_secs")),
                );
            }
        }
    }
}

fn validate_bb_condition(
    condition: &BlackboardCondition,
    span: &str,
    declared: &BTreeMap<&str, BlackboardType>,
    out: &mut Vec<Diagnostic>,
) {
    let key = condition.key();
    if key.trim().is_empty() {
        out.push(
            Diagnostic::new(
                &codes::NPC_EMPTY_KEY,
                "blackboard condition key must not be empty",
            )
            .with_span(span),
        );
        return;
    }

    match condition {
        BlackboardCondition::Eq { value, .. } | BlackboardCondition::Ne { value, .. } => {
            if !value.is_finite() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_TYPE_MISMATCH,
                        format!("blackboard condition value for {key:?} must be finite"),
                    )
                    .with_span(span),
                );
            }
            if let Some(&expected) = declared.get(key) {
                if value.value_type() != expected {
                    out.push(
                        Diagnostic::new(
                            &codes::NPC_TYPE_MISMATCH,
                            format!(
                                "blackboard condition on {key:?} compares {}, but key is declared as {expected}",
                                value.value_type()
                            ),
                        )
                        .with_span(span),
                    );
                }
            }
        }
        BlackboardCondition::Lt { value, .. }
        | BlackboardCondition::Le { value, .. }
        | BlackboardCondition::Gt { value, .. }
        | BlackboardCondition::Ge { value, .. } => {
            if !value.is_finite() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_TYPE_MISMATCH,
                        format!("numeric comparison value for {key:?} must be finite"),
                    )
                    .with_span(span),
                );
            }
            if let Some(&expected) = declared.get(key) {
                if !matches!(
                    expected,
                    BlackboardType::Float | BlackboardType::Int | BlackboardType::Bool
                ) {
                    out.push(
                        Diagnostic::new(
                            &codes::NPC_TYPE_MISMATCH,
                            format!(
                                "numeric comparison on {key:?} is invalid for declared type {expected}"
                            ),
                        )
                        .with_span(span),
                    );
                }
            }
        }
        BlackboardCondition::IsSet { .. }
        | BlackboardCondition::IsUnset { .. }
        | BlackboardCondition::IsTrue { .. }
        | BlackboardCondition::IsFalse { .. } => {}
    }
}

fn check_registry_refs<C>(
    node: &BtNodeDef,
    span: &str,
    registry: &ActionRegistry<C>,
    out: &mut Vec<Diagnostic>,
) {
    match node {
        BtNodeDef::Sequence { children, .. }
        | BtNodeDef::Selector { children, .. }
        | BtNodeDef::Parallel { children, .. } => {
            for (i, child) in children.iter().enumerate() {
                check_registry_refs(child, &format!("{span}.children[{i}]"), registry, out);
            }
        }
        BtNodeDef::Inverter { child, .. }
        | BtNodeDef::Repeater { child, .. }
        | BtNodeDef::Cooldown { child, .. }
        | BtNodeDef::Timeout { child, .. }
        | BtNodeDef::BlackboardGuard { child, .. } => {
            check_registry_refs(child, &format!("{span}.child"), registry, out);
        }
        BtNodeDef::Condition {
            predicate, child, ..
        } => {
            if !predicate.trim().is_empty() && !registry.has_condition(predicate) {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_UNKNOWN_ACTION,
                        format!("unregistered condition predicate {predicate:?}"),
                    )
                    .with_span(format!("{span}.predicate")),
                );
            }
            check_registry_refs(child, &format!("{span}.child"), registry, out);
        }
        BtNodeDef::Action { action, .. } => {
            if !action.trim().is_empty() && !registry.has_action(action) {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_UNKNOWN_ACTION,
                        format!("unregistered action {action:?}"),
                    )
                    .with_span(format!("{span}.action")),
                );
            }
        }
        BtNodeDef::CheckCondition { predicate, .. } => {
            if !predicate.trim().is_empty() && !registry.has_condition(predicate) {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_UNKNOWN_ACTION,
                        format!("unregistered condition predicate {predicate:?}"),
                    )
                    .with_span(format!("{span}.predicate")),
                );
            }
        }
        BtNodeDef::CheckBlackboard { .. } | BtNodeDef::Wait { .. } => {}
    }
}

/// Validate a [`UtilitySetAsset`] including its schema field.
pub fn validate_utility_asset(asset: &UtilitySetAsset) -> Report {
    let mut diagnostics = Vec::new();
    validate_utility_asset_into(asset, "", &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

/// Validate a runtime [`UtilitySet`].
pub fn validate_utility_set(set: &UtilitySet) -> Report {
    let mut diagnostics = Vec::new();
    validate_utility_set_into(set, "", &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

fn validate_utility_asset_into(asset: &UtilitySetAsset, prefix: &str, out: &mut Vec<Diagnostic>) {
    if asset.schema != UTILITY_SCHEMA {
        out.push(
            Diagnostic::new(
                &codes::NPC_UNSUPPORTED_SCHEMA,
                format!(
                    "expected utility set schema {UTILITY_SCHEMA:?}, got {:?}",
                    asset.schema
                ),
            )
            .with_span(prefix_span(prefix, "schema")),
        );
    }
    validate_utility_set_into(&asset.to_set(), prefix, out);
}

fn validate_utility_set_into(set: &UtilitySet, prefix: &str, out: &mut Vec<Diagnostic>) {
    if set.name.trim().is_empty() {
        out.push(
            Diagnostic::new(&codes::NPC_EMPTY_KEY, "utility set name must not be empty")
                .with_span(prefix_span(prefix, "name")),
        );
    }
    if set.actions.is_empty() {
        out.push(
            Diagnostic::new(
                &codes::NPC_EMPTY_UTILITY_SET,
                "utility action set must define at least one action",
            )
            .with_span(prefix_span(prefix, "actions")),
        );
    }
    if let Some(margin) = set.commitment_override_margin {
        if !margin.is_finite() || margin < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!("commitment_override_margin must be finite and >= 0, got {margin}"),
                )
                .with_span(prefix_span(prefix, "commitment_override_margin")),
            );
        }
    }
    if let SelectionPolicy::WeightedRandom {
        top_k,
        temperature,
        min_score,
    } = set.policy
    {
        if top_k == Some(0) {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    "weighted_random top_k must be >= 1 when specified",
                )
                .with_span(prefix_span(prefix, "policy.top_k")),
            );
        }
        if !temperature.is_finite() || temperature <= 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!(
                        "weighted_random temperature must be finite and > 0, got {temperature}"
                    ),
                )
                .with_span(prefix_span(prefix, "policy.temperature")),
            );
        }
        if !min_score.is_finite() || min_score < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!("weighted_random min_score must be finite and >= 0, got {min_score}"),
                )
                .with_span(prefix_span(prefix, "policy.min_score")),
            );
        }
    }

    let mut seen_ids = BTreeSet::new();
    for (i, action) in set.actions.iter().enumerate() {
        let span = prefix_span(prefix, &format!("actions[{i}]"));
        if action.id.trim().is_empty() {
            out.push(
                Diagnostic::new(&codes::NPC_EMPTY_KEY, "utility action id must not be empty")
                    .with_span(format!("{span}.id")),
            );
        } else if !seen_ids.insert(action.id.as_str()) {
            out.push(
                Diagnostic::new(
                    &codes::NPC_DUPLICATE_ACTION,
                    format!("duplicate utility action id {:?}", action.id),
                )
                .with_span(format!("{span}.id")),
            );
        }

        if !action.weight.is_finite() || action.weight < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!("action {:?} weight must be finite and >= 0", action.id),
                )
                .with_span(format!("{span}.weight")),
            );
        }
        if !action.inertia_bonus.is_finite() || action.inertia_bonus < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!(
                        "action {:?} inertia_bonus must be finite and >= 0",
                        action.id
                    ),
                )
                .with_span(format!("{span}.inertia_bonus")),
            );
        }
        if !action.min_commitment_secs.is_finite() || action.min_commitment_secs < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!(
                        "action {:?} min_commitment_secs must be finite and >= 0",
                        action.id
                    ),
                )
                .with_span(format!("{span}.min_commitment_secs")),
            );
        }
        if !action.cooldown_secs.is_finite() || action.cooldown_secs < 0.0 {
            out.push(
                Diagnostic::new(
                    &codes::NPC_INVALID_WEIGHT,
                    format!(
                        "action {:?} cooldown_secs must be finite and >= 0",
                        action.id
                    ),
                )
                .with_span(format!("{span}.cooldown_secs")),
            );
        }

        for (j, c) in action.considerations.iter().enumerate() {
            let cspan = format!("{span}.considerations[{j}]");
            if c.input_key.trim().is_empty() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_EMPTY_KEY,
                        "consideration input_key must not be empty",
                    )
                    .with_span(format!("{cspan}.input_key")),
                );
            }
            if !c.min.is_finite()
                || !c.max.is_finite()
                || c.min >= c.max
                || !c.default_input.is_finite()
            {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_RANGE,
                        format!(
                            "consideration {:?} requires finite min < max and finite default_input (got min={}, max={})",
                            c.display_name(),
                            c.min,
                            c.max
                        ),
                    )
                    .with_span(cspan.clone()),
                );
            }
            validate_curve(&c.curve, &format!("{cspan}.curve"), out);
        }
    }
}

fn validate_curve(curve: &ResponseCurve, span: &str, out: &mut Vec<Diagnostic>) {
    match curve {
        ResponseCurve::Linear { slope, intercept } => {
            if !slope.is_finite() || !intercept.is_finite() {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_CURVE,
                        "linear curve slope and intercept must be finite",
                    )
                    .with_span(span),
                );
            }
        }
        ResponseCurve::Quadratic {
            slope,
            exponent,
            x_shift,
            y_shift,
        } => {
            if !slope.is_finite()
                || !exponent.is_finite()
                || *exponent <= 0.0
                || !x_shift.is_finite()
                || !y_shift.is_finite()
            {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_CURVE,
                        "quadratic curve parameters must be finite with exponent > 0",
                    )
                    .with_span(span),
                );
            }
        }
        ResponseCurve::Logistic {
            steepness,
            midpoint,
            slope,
            y_shift,
        } => {
            if !steepness.is_finite()
                || !midpoint.is_finite()
                || !slope.is_finite()
                || !y_shift.is_finite()
            {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_CURVE,
                        "logistic curve parameters must be finite",
                    )
                    .with_span(span),
                );
            }
        }
        ResponseCurve::PiecewiseLinear { points } => {
            if points.len() < 2 {
                out.push(
                    Diagnostic::new(
                        &codes::NPC_INVALID_CURVE,
                        "piecewise_linear curve must contain at least 2 control points",
                    )
                    .with_span(span),
                );
                return;
            }
            for (k, &[x, y]) in points.iter().enumerate() {
                if !x.is_finite()
                    || !y.is_finite()
                    || !(0.0..=1.0).contains(&x)
                    || !(0.0..=1.0).contains(&y)
                {
                    out.push(
                        Diagnostic::new(
                            &codes::NPC_INVALID_CURVE,
                            format!(
                                "piecewise point[{k}] ({x}, {y}) must have finite coordinates in [0.0, 1.0]"
                            ),
                        )
                        .with_span(format!("{span}.points[{k}]")),
                    );
                }
                if k > 0 && x <= points[k - 1][0] {
                    out.push(
                        Diagnostic::new(
                            &codes::NPC_INVALID_CURVE,
                            format!(
                                "piecewise point[{k}] x={x} must be strictly greater than previous x={}",
                                points[k - 1][0]
                            ),
                        )
                        .with_span(format!("{span}.points[{k}]")),
                    );
                }
            }
        }
    }
}

/// Validate a [`PerceptionAsset`] including its schema field.
pub fn validate_perception_asset(asset: &PerceptionAsset) -> Report {
    let mut diagnostics = Vec::new();
    if asset.schema != PERCEPTION_SCHEMA {
        diagnostics.push(
            Diagnostic::new(
                &codes::NPC_UNSUPPORTED_SCHEMA,
                format!(
                    "expected perception schema {PERCEPTION_SCHEMA:?}, got {:?}",
                    asset.schema
                ),
            )
            .with_span("schema"),
        );
    }
    if asset.name.trim().is_empty() {
        diagnostics.push(
            Diagnostic::new(
                &codes::NPC_EMPTY_KEY,
                "perception profile name must not be empty",
            )
            .with_span("name"),
        );
    }
    validate_perception_into(&asset.config, "config", &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

/// Validate a [`PerceptionConfig`].
pub fn validate_perception_config(cfg: &PerceptionConfig) -> Report {
    let mut diagnostics = Vec::new();
    validate_perception_into(cfg, "", &mut diagnostics);
    Report::from_diagnostics(diagnostics)
}

fn validate_perception_into(cfg: &PerceptionConfig, prefix: &str, out: &mut Vec<Diagnostic>) {
    let s = &cfg.sight;
    if !s.range.is_finite()
        || s.range <= 0.0
        || !s.lose_sight_range.is_finite()
        || s.lose_sight_range < s.range
        || !s.fov_deg.is_finite()
        || s.fov_deg <= 0.0
        || s.fov_deg > 360.0
        || !s.peripheral_fov_deg.is_finite()
        || s.peripheral_fov_deg < s.fov_deg
        || s.peripheral_fov_deg > 360.0
        || !s.peripheral_gain_scale.is_finite()
        || !(0.0..=1.0).contains(&s.peripheral_gain_scale)
        || !s.gain_rate.is_finite()
        || s.gain_rate < 0.0
        || !s.max_age_secs.is_finite()
        || s.max_age_secs < 0.0
    {
        out.push(
            Diagnostic::new(
                &codes::NPC_INVALID_PERCEPTION_CONFIG,
                "invalid sight config: check positive range, lose_sight_range >= range, 0 < fov <= peripheral_fov <= 360, and non-negative rates",
            )
            .with_span(prefix_span(prefix, "sight")),
        );
    }

    let h = &cfg.hearing;
    let falloff_ok = match h.falloff {
        SoundFalloff::Linear => true,
        SoundFalloff::InverseSquare { reference_distance } => {
            reference_distance.is_finite() && reference_distance > 0.0
        }
    };
    if !h.range.is_finite()
        || h.range < 0.0
        || !h.min_audibility.is_finite()
        || h.min_audibility < 0.0
        || !h.awareness_scale.is_finite()
        || h.awareness_scale < 0.0
        || !h.max_age_secs.is_finite()
        || h.max_age_secs < 0.0
        || !falloff_ok
    {
        out.push(
            Diagnostic::new(
                &codes::NPC_INVALID_PERCEPTION_CONFIG,
                "invalid hearing config: check non-negative range, min_audibility, awareness_scale, max_age_secs, and positive reference_distance",
            )
            .with_span(prefix_span(prefix, "hearing")),
        );
    }

    let d = &cfg.damage;
    if !d.awareness_gain.is_finite()
        || d.awareness_gain < 0.0
        || !d.max_age_secs.is_finite()
        || d.max_age_secs < 0.0
    {
        out.push(
            Diagnostic::new(
                &codes::NPC_INVALID_PERCEPTION_CONFIG,
                "invalid damage config: awareness_gain and max_age_secs must be finite and >= 0",
            )
            .with_span(prefix_span(prefix, "damage")),
        );
    }

    let t = &cfg.touch;
    if !t.proximity_radius.is_finite()
        || t.proximity_radius < 0.0
        || !t.awareness_gain.is_finite()
        || t.awareness_gain < 0.0
        || !t.max_age_secs.is_finite()
        || t.max_age_secs < 0.0
    {
        out.push(
            Diagnostic::new(
                &codes::NPC_INVALID_PERCEPTION_CONFIG,
                "invalid touch config: proximity_radius, awareness_gain, and max_age_secs must be finite and >= 0",
            )
            .with_span(prefix_span(prefix, "touch")),
        );
    }

    let a = &cfg.awareness;
    if !a.suspicious_threshold.is_finite()
        || !a.alerted_threshold.is_finite()
        || !a.alerted_drop_threshold.is_finite()
        || a.suspicious_threshold <= 0.0
        || a.suspicious_threshold > a.alerted_threshold
        || a.alerted_threshold > 1.0
        || a.alerted_drop_threshold < 0.0
        || a.alerted_drop_threshold > a.alerted_threshold
        || !a.decay_delay_secs.is_finite()
        || a.decay_delay_secs < 0.0
        || !a.decay_rate_per_sec.is_finite()
        || a.decay_rate_per_sec < 0.0
        || !a.forget_after_secs.is_finite()
        || a.forget_after_secs < 0.0
    {
        out.push(
            Diagnostic::new(
                &codes::NPC_INVALID_PERCEPTION_CONFIG,
                "invalid awareness config: require 0 < suspicious <= alerted <= 1, 0 <= drop <= alerted, and non-negative timings",
            )
            .with_span(prefix_span(prefix, "awareness")),
        );
    }
}

/// Validate a combined [`NpcProfileAsset`].
pub fn validate_npc_profile(profile: &NpcProfileAsset) -> Report {
    let mut diagnostics = Vec::new();
    if profile.schema != PROFILE_SCHEMA {
        diagnostics.push(
            Diagnostic::new(
                &codes::NPC_UNSUPPORTED_SCHEMA,
                format!(
                    "expected NPC profile schema {PROFILE_SCHEMA:?}, got {:?}",
                    profile.schema
                ),
            )
            .with_span("schema"),
        );
    }
    if profile.name.trim().is_empty() {
        diagnostics.push(
            Diagnostic::new(&codes::NPC_EMPTY_KEY, "NPC profile name must not be empty")
                .with_span("name"),
        );
    }
    validate_perception_into(&profile.perception, "perception", &mut diagnostics);
    validate_bt_into(&profile.behavior_tree, "behavior_tree", &mut diagnostics);
    if let Some(ref utility) = profile.utility_set {
        validate_utility_asset_into(utility, "utility_set", &mut diagnostics);
    }
    Report::from_diagnostics(diagnostics)
}
