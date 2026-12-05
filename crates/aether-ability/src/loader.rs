//! Serde JSON ability pack schema, loader, Draft-07 JSON Schema export, and `aether-diag` validation.

use crate::abilities::{AbilityDef, AbilityStepDef, CooldownDef, InstancingPolicy};
use crate::attributes::{
    compute_attribute_eval_order, AttributeDef, AttributeSetDef, DerivedFormula,
    MAX_MODIFIER_CHANNEL,
};
use crate::effects::{
    CurveDef, EffectDef, EffectDurationPolicy, ExecutionRegistry, MagnitudeSpec, StackingType,
};
use crate::tags::GameplayTag;
use aether_diag::{codes, Diagnostic, Report};
use schemars::r#gen::SchemaSettings;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Supported ability pack data schema version.
pub const ABILITY_PACK_SCHEMA_VERSION: u32 = 1;

fn default_tps() -> u32 {
    60
}

fn default_true() -> bool {
    true
}

/// One declared tag entry in an [`AbilityPack`] tag dictionary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TagDecl {
    /// Hierarchical tag string (e.g. `"Combat.Damage.Fire"`).
    pub tag: GameplayTag,
    /// Optional author description.
    #[serde(default)]
    pub description: Option<String>,
}

/// One ability entry inside a Lyra-style modular [`AbilitySetDef`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbilitySetEntry {
    /// Ability definition id declared in [`AbilityPack::abilities`].
    pub ability_id: String,
    /// Initial granted ability level (`>= 1`).
    #[serde(default = "default_level")]
    pub level: u32,
}

fn default_level() -> u32 {
    1
}

/// Reusable Lyra-style bundle of attribute sets, abilities, and initial tags attachable to actors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbilitySetDef {
    /// Unique ability set identifier (e.g. `"Archetype.FireMage"`).
    pub id: String,
    /// Attribute set ids instantiated on actors using this set.
    #[serde(default)]
    pub attribute_sets: Vec<String>,
    /// Granted abilities included in this set.
    #[serde(default)]
    pub abilities: Vec<AbilitySetEntry>,
    /// Initial loose tags granted with count 1.
    #[serde(default)]
    pub initial_tags: Vec<GameplayTag>,
}

/// Top-level JSON content pack describing tags, curves, attributes, effects, and abilities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbilityPack {
    /// Must equal [`ABILITY_PACK_SCHEMA_VERSION`] (`1`).
    pub schema_version: u32,
    /// Stable pack identifier (e.g. `"fantasy_combat"`).
    pub pack_id: String,
    /// Nominal fixed simulation tick rate in Hz (metadata for tooling/UI; simulation runs on integer ticks).
    #[serde(default = "default_tps")]
    pub ticks_per_second: u32,
    /// When `true` and `tags` is non-empty, every tag referenced by effects/abilities must be declared in `tags` (or be an ancestor of a declared tag).
    #[serde(default = "default_true")]
    pub strict_tags: bool,
    /// Optional authoritative tag dictionary.
    #[serde(default)]
    pub tags: Vec<TagDecl>,
    /// Named piecewise lookup curves for level/stat scaling.
    #[serde(default)]
    pub curves: Vec<CurveDef>,
    /// Attribute set templates attachable to actors.
    #[serde(default)]
    pub attribute_sets: Vec<AttributeSetDef>,
    /// Gameplay effect definitions.
    #[serde(default)]
    pub effects: Vec<EffectDef>,
    /// Gameplay ability definitions.
    #[serde(default)]
    pub abilities: Vec<AbilityDef>,
    /// Optional Lyra-style reusable ability sets bundling attribute sets, abilities, and tags.
    #[serde(default)]
    pub ability_sets: Vec<AbilitySetDef>,
}

/// Validated, indexed ability pack ready for deterministic runtime execution.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedAbilityPack {
    /// Pack identifier.
    pub pack_id: String,
    /// Nominal ticks per second.
    pub ticks_per_second: u32,
    /// Explicitly declared tags.
    pub declared_tags: BTreeSet<GameplayTag>,
    /// Curves indexed by id.
    pub curves: BTreeMap<String, CurveDef>,
    /// Attribute sets indexed by id.
    pub attribute_sets: BTreeMap<String, AttributeSetDef>,
    /// All attribute definitions flattened and indexed by id.
    pub attributes: BTreeMap<String, AttributeDef>,
    /// Deterministic topological order for clamping and derived attribute recalculation.
    pub attribute_eval_order: Vec<String>,
    /// Effects indexed by id.
    pub effects: BTreeMap<String, EffectDef>,
    /// Abilities indexed by id.
    pub abilities: BTreeMap<String, AbilityDef>,
    /// Reusable modular ability sets indexed by id.
    pub ability_sets: BTreeMap<String, AbilitySetDef>,
    /// Canonical SHA-256 digest of the pack definition (validated on snapshot restore).
    pub pack_hash: [u8; 32],
}

impl ValidatedAbilityPack {
    /// Hex-encoded canonical SHA-256 digest of this validated pack.
    pub fn pack_hash_hex(&self) -> String {
        self.pack_hash.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Generate the Draft-07 JSON Schema for [`AbilityPack`].
pub fn ability_pack_schema() -> serde_json::Value {
    let settings = SchemaSettings::draft07();
    let generator = settings.into_generator();
    let schema = generator.into_root_schema_for::<AbilityPack>();
    serde_json::to_value(schema).expect("AbilityPack JSON Schema serializes")
}

/// Parse and validate an [`AbilityPack`] from a JSON string.
///
/// Pass `executions: Some(&registry)` to also verify that every [`crate::effects::ExecutionRef`]
/// references a registered pure-Rust calculation (`AE-ABL-0009`).
pub fn load_pack_from_str(
    json: &str,
    asset: Option<&str>,
    executions: Option<&ExecutionRegistry>,
) -> Result<ValidatedAbilityPack, Report> {
    let pack: AbilityPack = serde_json::from_str(json).map_err(|err| {
        let mut diag = Diagnostic::new(
            &codes::ABL_PARSE,
            format!("failed to parse ability pack JSON: {err}"),
        );
        if let Some(a) = asset {
            diag = diag.with_asset(a);
        }
        Report::single(diag)
    })?;
    validate_pack(&pack, asset, executions)
}

/// Read, parse, and validate an [`AbilityPack`] from disk.
pub fn load_pack_from_path(
    path: &Path,
    executions: Option<&ExecutionRegistry>,
) -> Result<ValidatedAbilityPack, Report> {
    let asset = path.to_string_lossy().to_string();
    let content = std::fs::read_to_string(path).map_err(|err| {
        Report::single(
            Diagnostic::new(
                &codes::READ_FAILED,
                format!("could not read ability pack '{}': {err}", path.display()),
            )
            .with_asset(&asset),
        )
    })?;
    load_pack_from_str(&content, Some(&asset), executions)
}

/// Validate an already-deserialized [`AbilityPack`] and collect all `aether-diag` errors.
pub fn validate_pack(
    pack: &AbilityPack,
    asset: Option<&str>,
    executions: Option<&ExecutionRegistry>,
) -> Result<ValidatedAbilityPack, Report> {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let push_err =
        |diags: &mut Vec<Diagnostic>, code: &'static codes::CodeInfo, span: String, msg: String| {
            let mut d = Diagnostic::new(code, msg).with_span(span);
            if let Some(a) = asset {
                d = d.with_asset(a);
            }
            diags.push(d);
        };

    if pack.schema_version != ABILITY_PACK_SCHEMA_VERSION {
        push_err(
            &mut diags,
            &codes::ABL_SCHEMA_VERSION,
            "schema_version".to_string(),
            format!(
                "unsupported schema_version {} (expected {})",
                pack.schema_version, ABILITY_PACK_SCHEMA_VERSION
            ),
        );
    }

    if !is_valid_id(&pack.pack_id) {
        push_err(
            &mut diags,
            &codes::ABL_INVALID_ID,
            "pack_id".to_string(),
            format!("pack_id '{}' is empty or invalid", pack.pack_id),
        );
    }

    if pack.ticks_per_second == 0 {
        push_err(
            &mut diags,
            &codes::ABL_INVALID_DURATION,
            "ticks_per_second".to_string(),
            "ticks_per_second must be greater than 0".to_string(),
        );
    }

    // 1. Tag dictionary
    let mut declared_tags: BTreeSet<GameplayTag> = BTreeSet::new();
    let mut declared_with_ancestors: BTreeSet<GameplayTag> = BTreeSet::new();
    for (idx, decl) in pack.tags.iter().enumerate() {
        let span = format!("tags[{idx}].tag");
        if let Err(err) = decl.tag.validate() {
            push_err(&mut diags, &codes::ABL_INVALID_TAG, span, err.to_string());
            continue;
        }
        if !declared_tags.insert(decl.tag.clone()) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                span,
                format!("duplicate tag declaration '{}'", decl.tag),
            );
        }
        for anc in decl.tag.hierarchy() {
            declared_with_ancestors.insert(anc);
        }
    }

    let enforce_strict_tags = pack.strict_tags && !pack.tags.is_empty();
    let check_tag = |diags: &mut Vec<Diagnostic>, tag: &GameplayTag, span: String| {
        if let Err(err) = tag.validate() {
            push_err(diags, &codes::ABL_INVALID_TAG, span, err.to_string());
        } else if enforce_strict_tags && !declared_with_ancestors.contains(tag) {
            push_err(
                diags,
                &codes::ABL_UNDECLARED_TAG,
                span,
                format!("tag '{}' is not declared in pack.tags", tag),
            );
        }
    };

    // 2. Curves
    let mut curves: BTreeMap<String, CurveDef> = BTreeMap::new();
    for (idx, curve) in pack.curves.iter().enumerate() {
        let span = format!("curves[{idx}]");
        if !is_valid_id(&curve.id) {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ID,
                format!("{span}.id"),
                format!("invalid curve id '{}'", curve.id),
            );
        } else if curves.contains_key(&curve.id) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                format!("{span}.id"),
                format!("duplicate curve id '{}'", curve.id),
            );
        } else {
            curves.insert(curve.id.clone(), curve.clone());
        }

        if curve.keys.is_empty() {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_CURVE,
                format!("{span}.keys"),
                format!("curve '{}' must contain at least one keyframe", curve.id),
            );
        } else {
            let mut prev_x: Option<f64> = None;
            for (k_idx, kf) in curve.keys.iter().enumerate() {
                if !kf.x.is_finite() || !kf.y.is_finite() {
                    push_err(
                        &mut diags,
                        &codes::ABL_INVALID_CURVE,
                        format!("{span}.keys[{k_idx}]"),
                        format!("curve '{}' keyframe has non-finite coordinate", curve.id),
                    );
                    continue;
                }
                if let Some(px) = prev_x {
                    if kf.x < px {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_CURVE,
                            format!("{span}.keys[{k_idx}].x"),
                            format!(
                                "curve '{}' keys are not monotonic ({} < {})",
                                curve.id, kf.x, px
                            ),
                        );
                    }
                }
                prev_x = Some(kf.x);
            }
        }
    }

    // 3. Attribute sets and attributes
    let mut attribute_sets: BTreeMap<String, AttributeSetDef> = BTreeMap::new();
    let mut attributes: BTreeMap<String, AttributeDef> = BTreeMap::new();
    for (s_idx, set) in pack.attribute_sets.iter().enumerate() {
        let s_span = format!("attribute_sets[{s_idx}]");
        if !is_valid_id(&set.id) {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ID,
                format!("{s_span}.id"),
                format!("invalid attribute set id '{}'", set.id),
            );
        } else if attribute_sets.contains_key(&set.id) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                format!("{s_span}.id"),
                format!("duplicate attribute set id '{}'", set.id),
            );
        } else {
            attribute_sets.insert(set.id.clone(), set.clone());
        }

        for (a_idx, attr) in set.attributes.iter().enumerate() {
            let a_span = format!("{s_span}.attributes[{a_idx}]");
            if !is_valid_id(&attr.id) {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ID,
                    format!("{a_span}.id"),
                    format!("invalid attribute id '{}'", attr.id),
                );
            } else if attributes.contains_key(&attr.id) {
                push_err(
                    &mut diags,
                    &codes::ABL_DUPLICATE_ID,
                    format!("{a_span}.id"),
                    format!("duplicate attribute id '{}'", attr.id),
                );
            } else {
                attributes.insert(attr.id.clone(), attr.clone());
            }

            if !attr.base_value.is_finite() {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    format!("{a_span}.base_value"),
                    format!("attribute '{}' base_value must be finite", attr.id),
                );
            }
            if let Some(min_v) = attr.min_value {
                if !min_v.is_finite() {
                    push_err(
                        &mut diags,
                        &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                        format!("{a_span}.min_value"),
                        format!("attribute '{}' min_value must be finite", attr.id),
                    );
                }
            }
            if let Some(max_v) = attr.max_value {
                if !max_v.is_finite() {
                    push_err(
                        &mut diags,
                        &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                        format!("{a_span}.max_value"),
                        format!("attribute '{}' max_value must be finite", attr.id),
                    );
                }
            }
            if let (Some(min_v), Some(max_v)) = (attr.min_value, attr.max_value) {
                if min_v.is_finite() && max_v.is_finite() && min_v > max_v {
                    push_err(
                        &mut diags,
                        &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                        a_span.clone(),
                        format!(
                            "attribute '{}' min_value ({min_v}) exceeds max_value ({max_v})",
                            attr.id
                        ),
                    );
                }
            }
        }
    }

    // 3b. Cross-check attribute bounds & derived formulas now that all attributes are indexed.
    for (s_idx, set) in pack.attribute_sets.iter().enumerate() {
        for (a_idx, attr) in set.attributes.iter().enumerate() {
            let a_span = format!("attribute_sets[{s_idx}].attributes[{a_idx}]");
            if let Some(ref min_a) = attr.min_attribute {
                if !attributes.contains_key(min_a) {
                    push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_ATTRIBUTE,
                        format!("{a_span}.min_attribute"),
                        format!(
                            "attribute '{}' min_attribute '{}' is not declared",
                            attr.id, min_a
                        ),
                    );
                }
            }
            if let Some(ref max_a) = attr.max_attribute {
                if !attributes.contains_key(max_a) {
                    push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_ATTRIBUTE,
                        format!("{a_span}.max_attribute"),
                        format!(
                            "attribute '{}' max_attribute '{}' is not declared",
                            attr.id, max_a
                        ),
                    );
                }
            }
            if let Some(ref formula) = attr.derived {
                validate_derived_formula(
                    formula,
                    &attr.id,
                    &a_span,
                    &attributes,
                    &mut diags,
                    asset,
                );
            }
        }
    }

    let attribute_eval_order = match compute_attribute_eval_order(&attributes) {
        Ok(order) => order,
        Err(cycle) => {
            push_err(
                &mut diags,
                &codes::ABL_DERIVED_CYCLE,
                "attribute_sets".to_string(),
                format!(
                    "cyclic derived/clamp attribute dependency involving: {}",
                    cycle.join(", ")
                ),
            );
            Vec::new()
        }
    };

    // 4. Index effects first so overflow_effects can reference any effect in the pack.
    let mut effects: BTreeMap<String, EffectDef> = BTreeMap::new();
    for (e_idx, effect) in pack.effects.iter().enumerate() {
        let e_span = format!("effects[{e_idx}]");
        if !is_valid_id(&effect.id) {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ID,
                format!("{e_span}.id"),
                format!("invalid effect id '{}'", effect.id),
            );
        } else if effects.contains_key(&effect.id) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                format!("{e_span}.id"),
                format!("duplicate effect id '{}'", effect.id),
            );
        } else {
            effects.insert(effect.id.clone(), effect.clone());
        }
    }

    // 4b. Validate effect bodies.
    for (e_idx, effect) in pack.effects.iter().enumerate() {
        let e_span = format!("effects[{e_idx}]");
        let is_instant = matches!(effect.duration, EffectDurationPolicy::Instant);
        if let EffectDurationPolicy::HasDuration { duration_ticks } = effect.duration {
            if duration_ticks == 0 {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.duration.duration_ticks"),
                    format!("effect '{}' duration_ticks must be >= 1", effect.id),
                );
            }
        }
        if is_instant && !effect.granted_tags.is_empty() {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_DURATION,
                format!("{e_span}.granted_tags"),
                format!(
                    "instant effect '{}' cannot grant persistent tags; use has_duration or infinite",
                    effect.id
                ),
            );
        }
        if let Some(periodic) = effect.periodic {
            if is_instant {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.periodic"),
                    format!(
                        "instant effect '{}' cannot configure periodic execution",
                        effect.id
                    ),
                );
            }
            if periodic.period_ticks == 0 {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.periodic.period_ticks"),
                    format!("effect '{}' period_ticks must be >= 1", effect.id),
                );
            }
        }
        if let Some(ref stacking) = effect.stacking {
            if is_instant {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.stacking"),
                    format!("instant effect '{}' cannot configure stacking", effect.id),
                );
            }
            if stacking.limit == 0 {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.stacking.limit"),
                    format!("effect '{}' stacking.limit must be >= 1", effect.id),
                );
            }
            if stacking.kind == StackingType::None && stacking.limit > 1 {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.stacking.kind"),
                    format!(
                        "effect '{}' has stacking.limit {} with stacking.kind = none",
                        effect.id, stacking.limit
                    ),
                );
            }
            if let crate::effects::StackDurationRefresh::ExtendByDuration {
                max_duration_ticks: Some(0),
            } = stacking.duration_refresh
            {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_DURATION,
                    format!("{e_span}.stacking.duration_refresh.max_duration_ticks"),
                    format!(
                        "effect '{}' max_duration_ticks must be >= 1 when specified",
                        effect.id
                    ),
                );
            }
            for (o_idx, overflow_id) in stacking.overflow_effects.iter().enumerate() {
                if !effects.contains_key(overflow_id) {
                    push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_EFFECT,
                        format!("{e_span}.stacking.overflow_effects[{o_idx}]"),
                        format!(
                            "effect '{}' overflow_effect '{}' is not declared",
                            effect.id, overflow_id
                        ),
                    );
                }
            }
        }

        // Validate effect tags
        for tag in effect.asset_tags.iter() {
            check_tag(&mut diags, tag, format!("{e_span}.asset_tags"));
        }
        for tag in effect.granted_tags.iter() {
            check_tag(&mut diags, tag, format!("{e_span}.granted_tags"));
        }
        for tag in effect.application_immunity_tags.iter() {
            check_tag(
                &mut diags,
                tag,
                format!("{e_span}.application_immunity_tags"),
            );
        }
        for tag in effect.remove_effects_with_tags.iter() {
            check_tag(
                &mut diags,
                tag,
                format!("{e_span}.remove_effects_with_tags"),
            );
        }
        for tag in effect.cue_tags.iter() {
            check_tag(&mut diags, tag, format!("{e_span}.cue_tags"));
        }
        effect.application_tag_requirements.visit_tags(&mut |t| {
            check_tag(
                &mut diags,
                t,
                format!("{e_span}.application_tag_requirements"),
            );
        });
        effect.ongoing_tag_requirements.visit_tags(&mut |t| {
            check_tag(&mut diags, t, format!("{e_span}.ongoing_tag_requirements"));
        });

        // Validate modifiers
        for (m_idx, modifier) in effect.modifiers.iter().enumerate() {
            let m_span = format!("{e_span}.modifiers[{m_idx}]");
            if !attributes.contains_key(&modifier.attribute) {
                push_err(
                    &mut diags,
                    &codes::ABL_UNKNOWN_ATTRIBUTE,
                    format!("{m_span}.attribute"),
                    format!(
                        "effect '{}' modifier references undeclared attribute '{}'",
                        effect.id, modifier.attribute
                    ),
                );
            }
            if modifier.channel > MAX_MODIFIER_CHANNEL {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_MODIFIER,
                    format!("{m_span}.channel"),
                    format!(
                        "effect '{}' modifier channel {} exceeds maximum {}",
                        effect.id, modifier.channel, MAX_MODIFIER_CHANNEL
                    ),
                );
            }
            validate_magnitude(
                &modifier.magnitude,
                &format!("{m_span}.magnitude"),
                &attributes,
                &curves,
                &mut diags,
                asset,
            );
            modifier.source_tags.visit_tags(&mut |t| {
                check_tag(&mut diags, t, format!("{m_span}.source_tags"));
            });
            modifier.target_tags.visit_tags(&mut |t| {
                check_tag(&mut diags, t, format!("{m_span}.target_tags"));
            });
        }

        // Validate executions
        for (x_idx, exec) in effect.executions.iter().enumerate() {
            let x_span = format!("{e_span}.executions[{x_idx}]");
            if !is_valid_id(&exec.id) {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ID,
                    format!("{x_span}.id"),
                    format!(
                        "effect '{}' execution id '{}' is invalid",
                        effect.id, exec.id
                    ),
                );
            } else if let Some(reg) = executions {
                if !reg.contains(&exec.id) {
                    push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_EXECUTION,
                        format!("{x_span}.id"),
                        format!(
                            "effect '{}' references unregistered execution '{}'",
                            effect.id, exec.id
                        ),
                    );
                }
            }
            for (c_idx, cap) in exec.captures.iter().enumerate() {
                if !attributes.contains_key(&cap.attribute) {
                    push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_ATTRIBUTE,
                        format!("{x_span}.captures[{c_idx}].attribute"),
                        format!(
                            "effect '{}' execution capture references undeclared attribute '{}'",
                            effect.id, cap.attribute
                        ),
                    );
                }
            }
            for (k, v) in &exec.params {
                if !v.is_finite() {
                    push_err(
                        &mut diags,
                        &codes::ABL_INVALID_MODIFIER,
                        format!("{x_span}.params.{k}"),
                        format!(
                            "effect '{}' execution param '{k}' must be finite",
                            effect.id
                        ),
                    );
                }
            }
        }
    }

    // 5. Abilities
    let mut abilities: BTreeMap<String, AbilityDef> = BTreeMap::new();
    for (ab_idx, ability) in pack.abilities.iter().enumerate() {
        let ab_span = format!("abilities[{ab_idx}]");
        if !is_valid_id(&ability.id) {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ID,
                format!("{ab_span}.id"),
                format!("invalid ability id '{}'", ability.id),
            );
        } else if abilities.contains_key(&ability.id) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                format!("{ab_span}.id"),
                format!("duplicate ability id '{}'", ability.id),
            );
        } else {
            abilities.insert(ability.id.clone(), ability.clone());
        }

        if let Some(ref binding) = ability.input_binding {
            if !is_valid_id(binding) {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ID,
                    format!("{ab_span}.input_binding"),
                    format!(
                        "ability '{}' input_binding '{}' is invalid",
                        ability.id, binding
                    ),
                );
            }
        }

        if let Some(ref cost_id) = ability.cost_effect {
            match effects.get(cost_id) {
                None => push_err(
                    &mut diags,
                    &codes::ABL_UNKNOWN_EFFECT,
                    format!("{ab_span}.cost_effect"),
                    format!(
                        "ability '{}' cost_effect '{}' is not declared",
                        ability.id, cost_id
                    ),
                ),
                Some(eff) if !matches!(eff.duration, EffectDurationPolicy::Instant) => push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ABILITY_DEF,
                    format!("{ab_span}.cost_effect"),
                    format!(
                        "ability '{}' cost_effect '{}' must use duration policy 'instant'",
                        ability.id, cost_id
                    ),
                ),
                _ => {}
            }
        }

        for (c_idx, cost) in ability.attribute_costs.iter().enumerate() {
            let c_span = format!("{ab_span}.attribute_costs[{c_idx}]");
            if !attributes.contains_key(&cost.attribute) {
                push_err(
                    &mut diags,
                    &codes::ABL_UNKNOWN_ATTRIBUTE,
                    format!("{c_span}.attribute"),
                    format!(
                        "ability '{}' attribute cost references undeclared attribute '{}'",
                        ability.id, cost.attribute
                    ),
                );
            }
            validate_magnitude(
                &cost.amount,
                &format!("{c_span}.amount"),
                &attributes,
                &curves,
                &mut diags,
                asset,
            );
        }

        if let Some(ref cd) = ability.cooldown {
            match cd {
                CooldownDef::Effect { effect_id } => match effects.get(effect_id) {
                    None => push_err(
                        &mut diags,
                        &codes::ABL_UNKNOWN_EFFECT,
                        format!("{ab_span}.cooldown.effect_id"),
                        format!(
                            "ability '{}' cooldown effect '{}' is not declared",
                            ability.id, effect_id
                        ),
                    ),
                    Some(eff) if matches!(eff.duration, EffectDurationPolicy::Instant) => push_err(
                        &mut diags,
                        &codes::ABL_INVALID_ABILITY_DEF,
                        format!("{ab_span}.cooldown.effect_id"),
                        format!(
                            "ability '{}' cooldown effect '{}' must have a non-instant duration",
                            ability.id, effect_id
                        ),
                    ),
                    _ => {}
                },
                CooldownDef::Simple {
                    duration_ticks,
                    tags,
                } => {
                    if *duration_ticks == 0 {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_ABILITY_DEF,
                            format!("{ab_span}.cooldown.duration_ticks"),
                            format!(
                                "ability '{}' simple cooldown duration_ticks must be >= 1",
                                ability.id
                            ),
                        );
                    }
                    for tag in tags.iter() {
                        check_tag(&mut diags, tag, format!("{ab_span}.cooldown.tags"));
                    }
                }
            }
        }

        if ability.instancing == InstancingPolicy::NonInstanced && ability.has_latent_tasks() {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ABILITY_DEF,
                format!("{ab_span}.instancing"),
                format!(
                    "non_instanced ability '{}' cannot contain latent wait tasks",
                    ability.id
                ),
            );
        }

        // Validate all ability tag containers
        for (field, container) in [
            ("ability_tags", &ability.ability_tags),
            (
                "cancel_abilities_with_tag",
                &ability.cancel_abilities_with_tag,
            ),
            (
                "block_abilities_with_tag",
                &ability.block_abilities_with_tag,
            ),
            ("activation_owned_tags", &ability.activation_owned_tags),
            (
                "activation_required_tags",
                &ability.activation_required_tags,
            ),
            ("activation_blocked_tags", &ability.activation_blocked_tags),
            ("source_required_tags", &ability.source_required_tags),
            ("source_blocked_tags", &ability.source_blocked_tags),
            ("target_required_tags", &ability.target_required_tags),
            ("target_blocked_tags", &ability.target_blocked_tags),
            ("cancel_on_tags", &ability.cancel_on_tags),
        ] {
            for tag in container.iter() {
                check_tag(&mut diags, tag, format!("{ab_span}.{field}"));
            }
        }

        // Validate steps
        for (st_idx, step) in ability.steps.iter().enumerate() {
            let st_span = format!("{ab_span}.steps[{st_idx}]");
            match step {
                AbilityStepDef::Commit => {}
                AbilityStepDef::ApplyEffects {
                    effects: step_effects,
                    set_by_caller,
                    ..
                } => {
                    if step_effects.is_empty() {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_ABILITY_DEF,
                            format!("{st_span}.effects"),
                            format!(
                                "ability '{}' apply_effects step must specify at least one effect",
                                ability.id
                            ),
                        );
                    }
                    for (se_idx, eff_id) in step_effects.iter().enumerate() {
                        if !effects.contains_key(eff_id) {
                            push_err(
                                &mut diags,
                                &codes::ABL_UNKNOWN_EFFECT,
                                format!("{st_span}.effects[{se_idx}]"),
                                format!(
                                    "ability '{}' step references undeclared effect '{}'",
                                    ability.id, eff_id
                                ),
                            );
                        }
                    }
                    for (k, v) in set_by_caller {
                        if !v.is_finite() {
                            push_err(
                                &mut diags,
                                &codes::ABL_INVALID_ABILITY_DEF,
                                format!("{st_span}.set_by_caller.{k}"),
                                format!(
                                    "ability '{}' step set_by_caller '{k}' must be finite",
                                    ability.id
                                ),
                            );
                        }
                    }
                }
                AbilityStepDef::WaitTicks { ticks } => {
                    if *ticks == 0 {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_ABILITY_DEF,
                            format!("{st_span}.ticks"),
                            format!("ability '{}' wait_ticks must be >= 1", ability.id),
                        );
                    }
                }
                AbilityStepDef::WaitForTag {
                    tag, timeout_ticks, ..
                } => {
                    check_tag(&mut diags, tag, format!("{st_span}.tag"));
                    if *timeout_ticks == Some(0) {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_ABILITY_DEF,
                            format!("{st_span}.timeout_ticks"),
                            format!(
                                "ability '{}' wait_for_tag timeout_ticks must be >= 1 when set",
                                ability.id
                            ),
                        );
                    }
                }
                AbilityStepDef::WaitForEvent {
                    event_tag,
                    timeout_ticks,
                    ..
                } => {
                    check_tag(&mut diags, event_tag, format!("{st_span}.event_tag"));
                    if *timeout_ticks == Some(0) {
                        push_err(
                            &mut diags,
                            &codes::ABL_INVALID_ABILITY_DEF,
                            format!("{st_span}.timeout_ticks"),
                            format!(
                                "ability '{}' wait_for_event timeout_ticks must be >= 1 when set",
                                ability.id
                            ),
                        );
                    }
                }
                AbilityStepDef::EmitCue { cue_tag } => {
                    check_tag(&mut diags, cue_tag, format!("{st_span}.cue_tag"));
                }
            }
        }
    }

    // 6. Modular ability sets
    let mut ability_sets: BTreeMap<String, AbilitySetDef> = BTreeMap::new();
    for (as_idx, aset) in pack.ability_sets.iter().enumerate() {
        let as_span = format!("ability_sets[{as_idx}]");
        if !is_valid_id(&aset.id) {
            push_err(
                &mut diags,
                &codes::ABL_INVALID_ID,
                format!("{as_span}.id"),
                format!("invalid ability set id '{}'", aset.id),
            );
        } else if ability_sets.contains_key(&aset.id) {
            push_err(
                &mut diags,
                &codes::ABL_DUPLICATE_ID,
                format!("{as_span}.id"),
                format!("duplicate ability set id '{}'", aset.id),
            );
        } else {
            ability_sets.insert(aset.id.clone(), aset.clone());
        }
        for (s_idx, attr_set_id) in aset.attribute_sets.iter().enumerate() {
            if !attribute_sets.contains_key(attr_set_id) {
                push_err(
                    &mut diags,
                    &codes::ABL_UNKNOWN_ATTRIBUTE,
                    format!("{as_span}.attribute_sets[{s_idx}]"),
                    format!(
                        "ability set '{}' references undeclared attribute set '{}'",
                        aset.id, attr_set_id
                    ),
                );
            }
        }
        for (e_idx, entry) in aset.abilities.iter().enumerate() {
            if !abilities.contains_key(&entry.ability_id) {
                push_err(
                    &mut diags,
                    &codes::ABL_UNKNOWN_ABILITY,
                    format!("{as_span}.abilities[{e_idx}].ability_id"),
                    format!(
                        "ability set '{}' references undeclared ability '{}'",
                        aset.id, entry.ability_id
                    ),
                );
            }
            if entry.level == 0 {
                push_err(
                    &mut diags,
                    &codes::ABL_INVALID_ABILITY_DEF,
                    format!("{as_span}.abilities[{e_idx}].level"),
                    format!(
                        "ability set '{}' ability '{}' level must be >= 1",
                        aset.id, entry.ability_id
                    ),
                );
            }
        }
        for (t_idx, tag) in aset.initial_tags.iter().enumerate() {
            check_tag(&mut diags, tag, format!("{as_span}.initial_tags[{t_idx}]"));
        }
    }

    let report = Report::from_diagnostics(diags);
    if report.has_error() {
        return Err(report);
    }

    // Compute canonical pack hash from serialized canonical pack JSON.
    let mut hasher = Sha256::new();
    hasher.update(b"AETHER_ABILITY_PACK_V1");
    let canonical_json = serde_json::to_vec(pack).expect("validated pack serializes");
    hasher.update(&canonical_json);
    let pack_hash: [u8; 32] = hasher.finalize().into();

    Ok(ValidatedAbilityPack {
        pack_id: pack.pack_id.clone(),
        ticks_per_second: pack.ticks_per_second,
        declared_tags,
        curves,
        attribute_sets,
        attributes,
        attribute_eval_order,
        effects,
        abilities,
        ability_sets,
        pack_hash,
    })
}

fn validate_derived_formula(
    formula: &DerivedFormula,
    attr_id: &str,
    span: &str,
    attributes: &BTreeMap<String, AttributeDef>,
    diags: &mut Vec<Diagnostic>,
    asset: Option<&str>,
) {
    let push =
        |diags: &mut Vec<Diagnostic>, code: &'static codes::CodeInfo, sub: &str, msg: String| {
            let mut d = Diagnostic::new(code, msg).with_span(format!("{span}.derived.{sub}"));
            if let Some(a) = asset {
                d = d.with_asset(a);
            }
            diags.push(d);
        };

    for dep in formula.referenced_attributes() {
        if !attributes.contains_key(dep) {
            push(
                diags,
                &codes::ABL_UNKNOWN_ATTRIBUTE,
                "attribute",
                format!("derived attribute '{attr_id}' references undeclared attribute '{dep}'"),
            );
        }
    }

    match formula {
        DerivedFormula::Linear { bias, terms } => {
            if !bias.is_finite() {
                push(
                    diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    "bias",
                    format!("derived attribute '{attr_id}' linear bias must be finite"),
                );
            }
            for (idx, term) in terms.iter().enumerate() {
                if !term.coefficient.is_finite() {
                    push(
                        diags,
                        &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                        &format!("terms[{idx}].coefficient"),
                        format!("derived attribute '{attr_id}' term coefficient must be finite"),
                    );
                }
            }
        }
        DerivedFormula::Ratio {
            scale,
            zero_fallback,
            ..
        } => {
            if !scale.is_finite() || !zero_fallback.is_finite() {
                push(
                    diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    "scale",
                    format!("derived attribute '{attr_id}' ratio scale/fallback must be finite"),
                );
            }
        }
        DerivedFormula::Product {
            attributes: list,
            scale,
        } => {
            if list.is_empty() || !scale.is_finite() {
                push(
                    diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    "attributes",
                    format!("derived attribute '{attr_id}' product requires non-empty attributes and finite scale"),
                );
            }
        }
        DerivedFormula::Min { attributes: list } | DerivedFormula::Max { attributes: list } => {
            if list.is_empty() {
                push(
                    diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    "attributes",
                    format!(
                        "derived attribute '{attr_id}' min/max requires at least one attribute"
                    ),
                );
            }
        }
        DerivedFormula::Clamp { min, max, .. } => {
            if !min.is_finite() || !max.is_finite() || min > max {
                push(
                    diags,
                    &codes::ABL_INVALID_ATTRIBUTE_BOUNDS,
                    "min",
                    format!(
                        "derived attribute '{attr_id}' clamp bounds [{min}, {max}] are invalid"
                    ),
                );
            }
        }
    }
}

fn validate_magnitude(
    spec: &MagnitudeSpec,
    span: &str,
    attributes: &BTreeMap<String, AttributeDef>,
    curves: &BTreeMap<String, CurveDef>,
    diags: &mut Vec<Diagnostic>,
    asset: Option<&str>,
) {
    let push =
        |diags: &mut Vec<Diagnostic>, code: &'static codes::CodeInfo, sub: &str, msg: String| {
            let full_span = if sub.is_empty() {
                span.to_string()
            } else {
                format!("{span}.{sub}")
            };
            let mut d = Diagnostic::new(code, msg).with_span(full_span);
            if let Some(a) = asset {
                d = d.with_asset(a);
            }
            diags.push(d);
        };

    match spec {
        MagnitudeSpec::ScalableFloat { value, curve } => {
            if !value.is_finite() {
                push(
                    diags,
                    &codes::ABL_INVALID_MODIFIER,
                    "value",
                    "scalable_float value must be finite".to_string(),
                );
            }
            if let Some(cid) = curve {
                if !curves.contains_key(cid) {
                    push(
                        diags,
                        &codes::ABL_INVALID_MODIFIER,
                        "curve",
                        format!("unknown curve id '{cid}'"),
                    );
                }
            }
        }
        MagnitudeSpec::AttributeBased {
            capture,
            coefficient,
            pre_multiply_add,
            post_multiply_add,
            curve,
        } => {
            if !attributes.contains_key(&capture.attribute) {
                push(
                    diags,
                    &codes::ABL_UNKNOWN_ATTRIBUTE,
                    "capture.attribute",
                    format!(
                        "attribute_based magnitude references undeclared attribute '{}'",
                        capture.attribute
                    ),
                );
            }
            if !coefficient.is_finite()
                || !pre_multiply_add.is_finite()
                || !post_multiply_add.is_finite()
            {
                push(
                    diags,
                    &codes::ABL_INVALID_MODIFIER,
                    "coefficient",
                    "attribute_based magnitude coefficients must be finite".to_string(),
                );
            }
            if let Some(cid) = curve {
                if !curves.contains_key(cid) {
                    push(
                        diags,
                        &codes::ABL_INVALID_MODIFIER,
                        "curve",
                        format!("unknown curve id '{cid}'"),
                    );
                }
            }
        }
        MagnitudeSpec::SetByCaller { key, default } => {
            if key.is_empty() {
                push(
                    diags,
                    &codes::ABL_INVALID_MODIFIER,
                    "key",
                    "set_by_caller key cannot be empty".to_string(),
                );
            }
            if !default.is_finite() {
                push(
                    diags,
                    &codes::ABL_INVALID_MODIFIER,
                    "default",
                    "set_by_caller default must be finite".to_string(),
                );
            }
        }
    }
}

/// Stable identifier validation matching Aether's definition rules (`^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`).
pub fn is_valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.' || *b == b'-')
}
