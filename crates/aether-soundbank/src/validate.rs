//! Comprehensive validation for sound banks, bank dependency graphs, mix bus graphs,
//! and adaptive music systems, emitting coded `aether-diag` (`AE-SND-*`) diagnostics.

use crate::bank::{
    AttenuationCurve, ContainerKind, EventAction, NodeRef, SoundBankManifest, StopTarget,
    StreamingMode, DEFAULT_MAX_REAL_VOICES, SOUNDBANK_SCHEMA, SOUNDBANK_SCHEMA_VERSION,
};
use crate::mixer::{MixBusGraph, MASTER_BUS_ID};
use crate::music::{
    AdaptiveMusicSystem, Quantization, ADAPTIVE_MUSIC_SCHEMA, ADAPTIVE_MUSIC_SCHEMA_VERSION,
};
use aether_diag::{codes, Diagnostic, Report};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// Abstraction over available audio asset files so validation works identically in headless
/// unit tests (in-memory catalog) and against real project directories on disk.
pub trait AssetCatalog {
    /// Returns `true` if the project-relative audio asset path exists.
    fn asset_exists(&self, rel_path: &str) -> bool;

    /// Optional known frame count for `rel_path` (used to validate loop points when the
    /// manifest omits `total_frames`).
    fn asset_total_frames(&self, _rel_path: &str) -> Option<u64> {
        None
    }
}

/// Deterministic in-memory [`AssetCatalog`] for headless tests and cooked index checks.
#[derive(Clone, Debug, Default)]
pub struct MemoryAssetCatalog {
    assets: HashMap<String, Option<u64>>,
}

impl MemoryAssetCatalog {
    /// Create an empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an existing asset path with unknown frame count.
    pub fn add_asset(&mut self, rel_path: impl Into<String>) -> &mut Self {
        self.assets
            .insert(normalize_rel_path(&rel_path.into()), None);
        self
    }

    /// Register an existing asset path along with its exact PCM frame count.
    pub fn add_asset_with_frames(
        &mut self,
        rel_path: impl Into<String>,
        total_frames: u64,
    ) -> &mut Self {
        self.assets
            .insert(normalize_rel_path(&rel_path.into()), Some(total_frames));
        self
    }
}

impl AssetCatalog for MemoryAssetCatalog {
    fn asset_exists(&self, rel_path: &str) -> bool {
        self.assets.contains_key(&normalize_rel_path(rel_path))
    }

    fn asset_total_frames(&self, rel_path: &str) -> Option<u64> {
        self.assets
            .get(&normalize_rel_path(rel_path))
            .copied()
            .flatten()
    }
}

/// Filesystem-backed [`AssetCatalog`] checking files under a project root directory.
#[derive(Clone, Debug)]
pub struct FsAssetCatalog {
    root: PathBuf,
}

impl FsAssetCatalog {
    /// Construct a catalog rooted at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl AssetCatalog for FsAssetCatalog {
    fn asset_exists(&self, rel_path: &str) -> bool {
        if !is_safe_relative_path(rel_path) {
            return false;
        }
        self.root.join(rel_path).is_file()
    }
}

fn normalize_rel_path(path: &str) -> String {
    path.trim().replace('\\', "/")
}

fn is_safe_relative_path(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        return false;
    }
    for comp in p.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    true
}

/// Validate a single [`SoundBankManifest`].
///
/// If `assets` is `Some`, verifies every sound's `asset_path` exists and cross-checks
/// `loop_points` against the catalog's known frame count when available.
/// If `bus_graph` is `Some` (or embedded on `bank.bus_graph`), validates sound/container/event bus references.
pub fn validate_bank(
    bank: &SoundBankManifest,
    assets: Option<&dyn AssetCatalog>,
    external_bus_graph: Option<&MixBusGraph>,
) -> Report {
    let mut diags = Vec::new();
    let asset_label = if bank.id.is_empty() {
        "<unnamed_bank>"
    } else {
        bank.id.as_str()
    };

    // 1. Schema and version.
    if bank.schema != SOUNDBANK_SCHEMA || bank.schema_version != SOUNDBANK_SCHEMA_VERSION {
        diags.push(
            Diagnostic::new(
                &codes::SND_UNSUPPORTED_VERSION,
                format!(
                    "sound bank '{}' has unsupported schema '{}' v{} (expected '{}' v{})",
                    asset_label,
                    bank.schema,
                    bank.schema_version,
                    SOUNDBANK_SCHEMA,
                    SOUNDBANK_SCHEMA_VERSION
                ),
            )
            .with_asset(asset_label)
            .with_span("schema_version"),
        );
    }

    if let Some(max_v) = bank.max_voices {
        if max_v == 0 || max_v > DEFAULT_MAX_REAL_VOICES * 4 {
            diags.push(
                Diagnostic::new(
                    &codes::SND_VOICE_BUDGET,
                    format!(
                        "sound bank '{asset_label}' max_voices={max_v} is outside recommended 1..={}",
                        DEFAULT_MAX_REAL_VOICES * 4
                    ),
                )
                .with_asset(asset_label)
                .with_span("max_voices"),
            );
        }
    }

    // 2. Collect unique ids and detect duplicates.
    let mut profile_ids = HashSet::new();
    for (idx, p) in bank.attenuation_profiles.iter().enumerate() {
        if p.id.trim().is_empty() || !profile_ids.insert(p.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty attenuation profile id '{}'", p.id),
                )
                .with_asset(asset_label)
                .with_span(format!("attenuation_profiles[{idx}]")),
            );
        }
        validate_spatial(
            &p.spatial,
            asset_label,
            &format!("attenuation_profiles[{}].spatial", p.id),
            &mut diags,
        );
    }

    let mut sound_ids = HashSet::new();
    for (idx, s) in bank.sounds.iter().enumerate() {
        if s.id.trim().is_empty() || !sound_ids.insert(s.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty sound id '{}'", s.id),
                )
                .with_asset(asset_label)
                .with_span(format!("sounds[{idx}]")),
            );
        }
    }

    let mut container_ids = HashSet::new();
    for (idx, c) in bank.containers.iter().enumerate() {
        if c.id.trim().is_empty() || !container_ids.insert(c.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty container id '{}'", c.id),
                )
                .with_asset(asset_label)
                .with_span(format!("containers[{idx}]")),
            );
        }
    }

    let mut event_ids = HashSet::new();
    for (idx, e) in bank.events.iter().enumerate() {
        if e.id.trim().is_empty() || !event_ids.insert(e.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty event id '{}'", e.id),
                )
                .with_asset(asset_label)
                .with_span(format!("events[{idx}]")),
            );
        }
    }

    // 3. Validate embedded bus graph if present.
    let bus_graph = bank.bus_graph.as_ref().or(external_bus_graph);
    if let Some(bg) = bank.bus_graph.as_ref() {
        let bus_report = validate_bus_graph(bg);
        diags.extend(bus_report.diagnostics);
    }
    let known_buses: Option<HashSet<&str>> =
        bus_graph.map(|bg| bg.buses.iter().map(|b| b.id.as_str()).collect());
    let known_snapshots: Option<HashSet<&str>> =
        bus_graph.map(|bg| bg.snapshots.iter().map(|s| s.id.as_str()).collect());

    // 4. Validate each sound.
    for s in &bank.sounds {
        let span_prefix = format!("sounds[{}]", s.id);
        if !is_safe_relative_path(&s.asset_path) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_MISSING_ASSET,
                    format!(
                        "sound '{}' has empty, absolute, or escaping asset path '{}'",
                        s.id, s.asset_path
                    ),
                )
                .with_asset(asset_label)
                .with_span(format!("{span_prefix}.asset_path")),
            );
        } else if let Some(catalog) = assets {
            if !catalog.asset_exists(&s.asset_path) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_MISSING_ASSET,
                        format!(
                            "sound '{}' references missing audio file '{}'",
                            s.id, s.asset_path
                        ),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.asset_path")),
                );
            }
        }

        if let Some(buses) = &known_buses {
            if !buses.contains(s.bus.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("sound '{}' routes to unknown bus '{}'", s.id, s.bus),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.bus")),
                );
            }
        }

        if s.sample_rate_hz == 0 || s.channels == 0 {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "sound '{}' has invalid sample_rate_hz={} or channels={}",
                        s.id, s.sample_rate_hz, s.channels
                    ),
                )
                .with_asset(asset_label)
                .with_span(format!("{span_prefix}.sample_rate_hz")),
            );
        }

        if !s.volume_db.is_finite()
            || !s.pitch_semitones.is_finite()
            || !s.volume_random_db.is_valid()
            || !s.pitch_random_semitones.is_valid()
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "sound '{}' has non-finite or inverted gain/pitch randomization range",
                        s.id
                    ),
                )
                .with_asset(asset_label)
                .with_span(format!("{span_prefix}.volume_random_db")),
            );
        }

        if let StreamingMode::ZeroLatencyStream { prefetch_ms } = s.streaming {
            if prefetch_ms == 0 {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_INVALID_RANGE,
                        format!(
                            "sound '{}' zero_latency_stream requires prefetch_ms > 0",
                            s.id
                        ),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.streaming")),
                );
            }
        }

        // Loop points validation against manifest `total_frames` or catalog frame count.
        if let Some(lp) = s.loop_points {
            let total_frames = s
                .total_frames
                .or_else(|| assets.and_then(|cat| cat.asset_total_frames(&s.asset_path)));
            if lp.start_frame >= lp.end_frame {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_LOOP_OUT_OF_RANGE,
                        format!(
                            "sound '{}' loop start_frame ({}) must be strictly less than end_frame ({})",
                            s.id, lp.start_frame, lp.end_frame
                        ),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.loop_points")),
                );
            } else if let Some(total) = total_frames {
                if lp.end_frame > total {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_LOOP_OUT_OF_RANGE,
                            format!(
                                "sound '{}' loop end_frame ({}) exceeds total_frames ({total})",
                                s.id, lp.end_frame
                            ),
                        )
                        .with_asset(asset_label)
                        .with_span(format!("{span_prefix}.loop_points")),
                    );
                }
            }
        }

        if let Some(profile_id) = &s.attenuation_profile {
            if !profile_ids.contains(profile_id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "sound '{}' references unknown attenuation_profile '{profile_id}'",
                            s.id
                        ),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.attenuation_profile")),
                );
            }
        }

        if let Some(spatial) = &s.spatial {
            validate_spatial(
                spatial,
                asset_label,
                &format!("{span_prefix}.spatial"),
                &mut diags,
            );
        }

        validate_voice_rules(
            &s.voice_rules,
            asset_label,
            &format!("{span_prefix}.voice_rules"),
            &mut diags,
        );
    }

    // 5. Validate containers (ranges, references, non-empty, and circular container graph).
    for c in &bank.containers {
        let span_prefix = format!("containers[{}]", c.id);
        if let (Some(buses), Some(bus_ov)) = (&known_buses, &c.bus_override) {
            if !buses.contains(bus_ov.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "container '{}' bus_override references unknown bus '{bus_ov}'",
                            c.id
                        ),
                    )
                    .with_asset(asset_label)
                    .with_span(format!("{span_prefix}.bus_override")),
                );
            }
        }
        if !c.volume_db.is_finite()
            || !c.pitch_semitones.is_finite()
            || !c.volume_random_db.is_valid()
            || !c.pitch_random_semitones.is_valid()
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "container '{}' has non-finite or inverted gain/pitch randomization range",
                        c.id
                    ),
                )
                .with_asset(asset_label)
                .with_span(format!("{span_prefix}.volume_random_db")),
            );
        }
        if let Some(vr) = &c.voice_rules_override {
            validate_voice_rules(
                vr,
                asset_label,
                &format!("{span_prefix}.voice_rules_override"),
                &mut diags,
            );
        }

        match &c.kind {
            ContainerKind::Random { children, .. } => {
                if children.is_empty() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_EMPTY_CONTAINER,
                            format!("random container '{}' has no children", c.id),
                        )
                        .with_asset(asset_label)
                        .with_span(&span_prefix),
                    );
                }
                let mut total_positive = 0usize;
                for (i, ch) in children.iter().enumerate() {
                    check_node_ref(
                        &ch.target,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &format!("{span_prefix}.children[{i}]"),
                        &mut diags,
                    );
                    if !ch.weight.is_finite()
                        || ch.weight < 0.0
                        || !ch.volume_offset_db.is_finite()
                        || !ch.pitch_offset_semitones.is_finite()
                    {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!(
                                    "random container '{}' child[{i}] has negative/non-finite weight or offset",
                                    c.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(format!("{span_prefix}.children[{i}].weight")),
                        );
                    } else if ch.weight > 0.0 {
                        total_positive += 1;
                    }
                }
                if !children.is_empty() && total_positive == 0 {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_EMPTY_CONTAINER,
                            format!(
                                "random container '{}' has no positive-weight children",
                                c.id
                            ),
                        )
                        .with_asset(asset_label)
                        .with_span(&span_prefix),
                    );
                }
            }
            ContainerKind::Sequence {
                children,
                reset_after_s,
                ..
            } => {
                if children.is_empty() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_EMPTY_CONTAINER,
                            format!("sequence container '{}' has no children", c.id),
                        )
                        .with_asset(asset_label)
                        .with_span(&span_prefix),
                    );
                }
                if let Some(timeout) = reset_after_s {
                    if !timeout.is_finite() || *timeout < 0.0 {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!(
                                    "sequence container '{}' reset_after_s ({timeout}) must be finite and >= 0",
                                    c.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(format!("{span_prefix}.reset_after_s")),
                        );
                    }
                }
                for (i, ch) in children.iter().enumerate() {
                    check_node_ref(
                        &ch.target,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &format!("{span_prefix}.children[{i}]"),
                        &mut diags,
                    );
                    if !ch.delay_s.is_finite()
                        || ch.delay_s < 0.0
                        || !ch.volume_offset_db.is_finite()
                        || !ch.pitch_offset_semitones.is_finite()
                    {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!(
                                    "sequence container '{}' child[{i}] has negative/non-finite delay or offset",
                                    c.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(format!("{span_prefix}.children[{i}]")),
                        );
                    }
                }
            }
            ContainerKind::Switch {
                switch_group,
                branches,
                default_target,
            } => {
                if switch_group.trim().is_empty() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_INVALID_RANGE,
                            format!("switch container '{}' has an empty switch_group", c.id),
                        )
                        .with_asset(asset_label)
                        .with_span(format!("{span_prefix}.switch_group")),
                    );
                }
                if branches.is_empty() && default_target.is_none() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_EMPTY_CONTAINER,
                            format!(
                                "switch container '{}' has no branches and no default_target",
                                c.id
                            ),
                        )
                        .with_asset(asset_label)
                        .with_span(&span_prefix),
                    );
                }
                for (val, target) in branches {
                    check_node_ref(
                        target,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &format!("{span_prefix}.branches[{val}]"),
                        &mut diags,
                    );
                }
                if let Some(def) = default_target {
                    check_node_ref(
                        def,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &format!("{span_prefix}.default_target"),
                        &mut diags,
                    );
                }
            }
            ContainerKind::Blend {
                parameter,
                default_value,
                tracks,
            } => {
                if parameter.trim().is_empty() || !default_value.is_finite() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_INVALID_RANGE,
                            format!(
                                "blend container '{}' has empty parameter name or non-finite default",
                                c.id
                            ),
                        )
                        .with_asset(asset_label)
                        .with_span(format!("{span_prefix}.parameter")),
                    );
                }
                if tracks.is_empty() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_EMPTY_CONTAINER,
                            format!("blend container '{}' has no tracks", c.id),
                        )
                        .with_asset(asset_label)
                        .with_span(&span_prefix),
                    );
                }
                for (i, tr) in tracks.iter().enumerate() {
                    check_node_ref(
                        &tr.target,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &format!("{span_prefix}.tracks[{i}]"),
                        &mut diags,
                    );
                    if !tr.gain_curve.is_valid() {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_CURVE,
                                format!(
                                    "blend container '{}' track[{i}] gain_curve is empty, non-finite, or unsorted",
                                    c.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(format!("{span_prefix}.tracks[{i}].gain_curve")),
                        );
                    }
                }
            }
        }
    }

    // 6. Detect circular container references (3-color DFS).
    detect_container_cycles(bank, asset_label, &mut diags);

    // 7. Validate events.
    for e in &bank.events {
        let span_prefix = format!("events[{}]", e.id);
        if !e.cooldown_s.is_finite()
            || e.cooldown_s < 0.0
            || !e.probability.is_finite()
            || !(0.0..=1.0).contains(&e.probability)
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "event '{}' has invalid cooldown_s ({}) or probability ({})",
                        e.id, e.cooldown_s, e.probability
                    ),
                )
                .with_asset(asset_label)
                .with_span(&span_prefix),
            );
        }
        for (i, act) in e.actions.iter().enumerate() {
            let act_span = format!("{span_prefix}.actions[{i}]");
            match act {
                EventAction::Play {
                    target,
                    delay_s,
                    fade_in_s,
                    bus_override,
                    volume_offset_db,
                    pitch_offset_semitones,
                } => {
                    check_node_ref(
                        target,
                        &sound_ids,
                        &container_ids,
                        asset_label,
                        &act_span,
                        &mut diags,
                    );
                    if !delay_s.is_finite()
                        || *delay_s < 0.0
                        || !fade_in_s.is_finite()
                        || *fade_in_s < 0.0
                        || !volume_offset_db.is_finite()
                        || !pitch_offset_semitones.is_finite()
                    {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!(
                                    "event '{}' action[{i}] has invalid delay/fade/offset",
                                    e.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(&act_span),
                        );
                    }
                    if let (Some(buses), Some(bus_ov)) = (&known_buses, bus_override) {
                        if !buses.contains(bus_ov.as_str()) {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_UNRESOLVED_REF,
                                    format!(
                                        "event '{}' action[{i}] bus_override references unknown bus '{bus_ov}'",
                                        e.id
                                    ),
                                )
                                .with_asset(asset_label)
                                .with_span(&act_span),
                            );
                        }
                    }
                }
                EventAction::Stop { target, fade_out_s } => {
                    if !fade_out_s.is_finite() || *fade_out_s < 0.0 {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!(
                                    "event '{}' action[{i}] fade_out_s must be finite >= 0",
                                    e.id
                                ),
                            )
                            .with_asset(asset_label)
                            .with_span(&act_span),
                        );
                    }
                    match target {
                        StopTarget::Bus(b) => {
                            if let Some(buses) = &known_buses {
                                if !buses.contains(b.as_str()) {
                                    diags.push(
                                        Diagnostic::new(
                                            &codes::SND_UNRESOLVED_REF,
                                            format!(
                                                "event '{}' stop target references unknown bus '{b}'",
                                                e.id
                                            ),
                                        )
                                        .with_asset(asset_label)
                                        .with_span(&act_span),
                                    );
                                }
                            }
                        }
                        StopTarget::Sound(s) => {
                            if !sound_ids.contains(s.as_str()) {
                                diags.push(
                                    Diagnostic::new(
                                        &codes::SND_UNRESOLVED_REF,
                                        format!(
                                            "event '{}' stop target references unknown sound '{s}'",
                                            e.id
                                        ),
                                    )
                                    .with_asset(asset_label)
                                    .with_span(&act_span),
                                );
                            }
                        }
                        StopTarget::Event(ev) => {
                            if !event_ids.contains(ev.as_str()) {
                                diags.push(
                                    Diagnostic::new(
                                        &codes::SND_UNRESOLVED_REF,
                                        format!(
                                            "event '{}' stop target references unknown event '{ev}'",
                                            e.id
                                        ),
                                    )
                                    .with_asset(asset_label)
                                    .with_span(&act_span),
                                );
                            }
                        }
                        StopTarget::All => {}
                    }
                }
                EventAction::SetMixSnapshot {
                    snapshot,
                    transition_s,
                } => {
                    if let Some(snaps) = &known_snapshots {
                        if !snaps.contains(snapshot.as_str()) {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_UNRESOLVED_REF,
                                    format!(
                                        "event '{}' references unknown mix snapshot '{snapshot}'",
                                        e.id
                                    ),
                                )
                                .with_asset(asset_label)
                                .with_span(&act_span),
                            );
                        }
                    }
                    if let Some(tr) = transition_s {
                        if !tr.is_finite() || *tr < 0.0 {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_INVALID_RANGE,
                                    format!(
                                        "event '{}' snapshot transition_s must be finite >= 0",
                                        e.id
                                    ),
                                )
                                .with_asset(asset_label)
                                .with_span(&act_span),
                            );
                        }
                    }
                }
                EventAction::SetRtpc { value, .. } => {
                    if !value.is_finite() {
                        diags.push(
                            Diagnostic::new(
                                &codes::SND_INVALID_RANGE,
                                format!("event '{}' SetRtpc value must be finite", e.id),
                            )
                            .with_asset(asset_label)
                            .with_span(&act_span),
                        );
                    }
                }
                EventAction::SetSwitch { .. }
                | EventAction::SetMusicState { .. }
                | EventAction::TriggerStinger { .. } => {}
            }
        }
    }

    Report::from_diagnostics(diags)
}

/// Validate a set of [`SoundBankManifest`]s together, checking individual banks PLUS
/// cross-bank dependency existence, version compatibility, and dependency cycles.
pub fn validate_bank_set(
    banks: &[SoundBankManifest],
    assets: Option<&dyn AssetCatalog>,
    external_bus_graph: Option<&MixBusGraph>,
) -> Report {
    let mut diags = Vec::new();
    let mut by_id: HashMap<&str, &SoundBankManifest> = HashMap::new();

    for bank in banks {
        if bank.id.trim().is_empty() || by_id.insert(bank.id.as_str(), bank).is_some() {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty sound bank id '{}'", bank.id),
                )
                .with_asset(&bank.id),
            );
        }
        let report = validate_bank(bank, assets, external_bus_graph);
        diags.extend(report.diagnostics);
    }

    // Check bank dependencies and version pins.
    for bank in banks {
        for (i, dep) in bank.dependencies.iter().enumerate() {
            match by_id.get(dep.bank_id.as_str()) {
                None if dep.required => {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_MISSING_DEPENDENCY,
                            format!(
                                "sound bank '{}' requires missing dependency bank '{}'",
                                bank.id, dep.bank_id
                            ),
                        )
                        .with_asset(&bank.id)
                        .with_span(format!("dependencies[{i}]")),
                    );
                }
                Some(target) if target.version < dep.min_version => {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_MISSING_DEPENDENCY,
                            format!(
                                "sound bank '{}' requires '{}' >= v{}, found v{}",
                                bank.id, dep.bank_id, dep.min_version, target.version
                            ),
                        )
                        .with_asset(&bank.id)
                        .with_span(format!("dependencies[{i}]")),
                    );
                }
                _ => {}
            }
        }
    }

    // Detect circular bank dependencies (3-color DFS).
    let mut state: HashMap<&str, u8> = HashMap::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut reported_cycles: HashSet<String> = HashSet::new();

    for bank in banks {
        dfs_bank_cycles(
            bank.id.as_str(),
            &by_id,
            &mut state,
            &mut stack,
            &mut reported_cycles,
            &mut diags,
        );
    }

    Report::from_diagnostics(diags)
}

/// Validate a [`MixBusGraph`] (master root, parent references, parent/send acyclicity,
/// ducking rules, and snapshot bus references).
pub fn validate_bus_graph(graph: &MixBusGraph) -> Report {
    let mut diags = Vec::new();

    let mut bus_ids: HashSet<&str> = HashSet::new();
    let mut bus_map: HashMap<&str, &crate::mixer::MixBusDef> = HashMap::new();
    for (idx, b) in graph.buses.iter().enumerate() {
        if b.id.trim().is_empty() || !bus_ids.insert(b.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty mix bus id '{}'", b.id),
                )
                .with_span(format!("buses[{idx}]")),
            );
        } else {
            bus_map.insert(b.id.as_str(), b);
        }
        if !b.gain_db.is_finite()
            || b.lpf_hz
                .is_some_and(|hz| !hz.is_finite() || !(20.0..=24_000.0).contains(&hz))
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!("mix bus '{}' has invalid gain_db or lpf_hz", b.id),
                )
                .with_span(format!("buses[{}]", b.id)),
            );
        }
        if let Some(mv) = b.max_voices {
            if mv == 0 {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_VOICE_BUDGET,
                        format!("mix bus '{}' max_voices must be >= 1", b.id),
                    )
                    .with_span(format!("buses[{}].max_voices", b.id)),
                );
            }
        }
    }

    // Master bus check.
    match bus_map.get(MASTER_BUS_ID) {
        None => {
            diags.push(
                Diagnostic::new(
                    &codes::SND_MISSING_MASTER_BUS,
                    "mix bus graph is missing the required root 'master' bus",
                )
                .with_span("buses"),
            );
        }
        Some(master) if master.parent.is_some() => {
            diags.push(
                Diagnostic::new(
                    &codes::SND_BUS_CYCLE,
                    "root 'master' bus must not declare a parent bus",
                )
                .with_span("buses[master].parent"),
            );
        }
        _ => {}
    }

    // Parent and send reference checks.
    for b in &graph.buses {
        if b.id != MASTER_BUS_ID {
            match &b.parent {
                None => {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_MISSING_MASTER_BUS,
                            format!("non-master bus '{}' must specify a parent bus", b.id),
                        )
                        .with_span(format!("buses[{}].parent", b.id)),
                    );
                }
                Some(p) if !bus_ids.contains(p.as_str()) => {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_MISSING_MASTER_BUS,
                            format!("bus '{}' references missing parent bus '{p}'", b.id),
                        )
                        .with_span(format!("buses[{}].parent", b.id)),
                    );
                }
                _ => {}
            }
        }
        for (si, send) in b.sends.iter().enumerate() {
            if !bus_ids.contains(send.target_bus.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "bus '{}' send[{si}] targets unknown bus '{}'",
                            b.id, send.target_bus
                        ),
                    )
                    .with_span(format!("buses[{}].sends[{si}]", b.id)),
                );
            }
            if !send.gain_db.is_finite() {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_INVALID_RANGE,
                        format!("bus '{}' send[{si}] gain_db must be finite", b.id),
                    )
                    .with_span(format!("buses[{}].sends[{si}].gain_db", b.id)),
                );
            }
        }
    }

    // Combined parent + send routing cycle detection (audio signal flows child -> parent and source -> send.target).
    let mut color: HashMap<&str, u8> = HashMap::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut reported: HashSet<String> = HashSet::new();
    for b in &graph.buses {
        dfs_bus_cycles(
            b.id.as_str(),
            &bus_map,
            &mut color,
            &mut stack,
            &mut reported,
            &mut diags,
        );
    }

    // Duck rules validation.
    let mut duck_ids = HashSet::new();
    for (i, r) in graph.duck_rules.iter().enumerate() {
        let span = format!("duck_rules[{i}]");
        if r.id.trim().is_empty() || !duck_ids.insert(r.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty duck rule id '{}'", r.id),
                )
                .with_span(&span),
            );
        }
        if !bus_ids.contains(r.trigger_bus.as_str()) || !bus_ids.contains(r.target_bus.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_DUCK_RULE,
                    format!(
                        "duck rule '{}' references unknown trigger '{}' or target '{}'",
                        r.id, r.trigger_bus, r.target_bus
                    ),
                )
                .with_span(&span),
            );
        } else if r.trigger_bus == r.target_bus {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_DUCK_RULE,
                    format!(
                        "duck rule '{}' cannot self-duck bus '{}'",
                        r.id, r.trigger_bus
                    ),
                )
                .with_span(&span),
            );
        }
        if !r.threshold_db.is_finite()
            || !r.duck_db.is_finite()
            || r.duck_db > 0.0
            || !r.attack_s.is_finite()
            || r.attack_s < 0.0
            || !r.hold_s.is_finite()
            || r.hold_s < 0.0
            || !r.release_s.is_finite()
            || r.release_s < 0.0
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_DUCK_RULE,
                    format!(
                        "duck rule '{}' has positive duck_db or negative/non-finite envelope times",
                        r.id
                    ),
                )
                .with_span(&span),
            );
        }
    }

    // Snapshots validation.
    let mut snap_ids = HashSet::new();
    for (i, s) in graph.snapshots.iter().enumerate() {
        let span = format!("snapshots[{i}]");
        if s.id.trim().is_empty() || !snap_ids.insert(s.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty mix snapshot id '{}'", s.id),
                )
                .with_span(&span),
            );
        }
        if !s.default_transition_s.is_finite() || s.default_transition_s < 0.0 {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "mix snapshot '{}' default_transition_s must be finite >= 0",
                        s.id
                    ),
                )
                .with_span(format!("{span}.default_transition_s")),
            );
        }
        for (bus_id, ov) in &s.bus_overrides {
            if !bus_ids.contains(bus_id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("mix snapshot '{}' overrides unknown bus '{bus_id}'", s.id),
                    )
                    .with_span(format!("{span}.bus_overrides[{bus_id}]")),
                );
            }
            if !ov.gain_db_offset.is_finite()
                || ov
                    .lpf_hz
                    .is_some_and(|hz| !hz.is_finite() || !(20.0..=24_000.0).contains(&hz))
            {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_INVALID_RANGE,
                        format!(
                            "mix snapshot '{}' bus '{bus_id}' has invalid gain_db_offset or lpf_hz",
                            s.id
                        ),
                    )
                    .with_span(format!("{span}.bus_overrides[{bus_id}]")),
                );
            }
        }
    }

    Report::from_diagnostics(diags)
}

/// Validate an [`AdaptiveMusicSystem`] (schema, RTPC bounds, segment timing & curves,
/// state playlists, transition rules, stingers, and optional sound bank cross-references).
pub fn validate_music_system(
    music: &AdaptiveMusicSystem,
    bank: Option<&SoundBankManifest>,
) -> Report {
    let mut diags = Vec::new();
    let label = if music.id.is_empty() {
        "<unnamed_music>"
    } else {
        music.id.as_str()
    };

    if music.schema != ADAPTIVE_MUSIC_SCHEMA
        || music.schema_version != ADAPTIVE_MUSIC_SCHEMA_VERSION
    {
        diags.push(
            Diagnostic::new(
                &codes::SND_UNSUPPORTED_VERSION,
                format!(
                    "music system '{label}' has unsupported schema '{}' v{}",
                    music.schema, music.schema_version
                ),
            )
            .with_asset(label)
            .with_span("schema_version"),
        );
    }

    let mut rtpc_ids = HashSet::new();
    for (i, p) in music.rtpcs.iter().enumerate() {
        if p.id.trim().is_empty() || !rtpc_ids.insert(p.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty RTPC parameter id '{}'", p.id),
                )
                .with_asset(label)
                .with_span(format!("rtpcs[{i}]")),
            );
        }
        if !p.min.is_finite()
            || !p.max.is_finite()
            || !p.default.is_finite()
            || p.min > p.max
            || p.default < p.min
            || p.default > p.max
            || p.slew_rate_per_s
                .is_some_and(|r| !r.is_finite() || r <= 0.0)
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "RTPC '{}' has invalid bounds [{}..{}], default {}, or slew_rate",
                        p.id, p.min, p.max, p.default
                    ),
                )
                .with_asset(label)
                .with_span(format!("rtpcs[{}]", p.id)),
            );
        }
    }

    let mut seg_ids = HashSet::new();
    for (i, seg) in music.segments.iter().enumerate() {
        let span = format!("segments[{}]", seg.id);
        if seg.id.trim().is_empty() || !seg_ids.insert(seg.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty music segment id '{}'", seg.id),
                )
                .with_asset(label)
                .with_span(format!("segments[{i}]")),
            );
        }
        let valid_beat_unit = matches!(seg.time_signature.beat_unit, 1 | 2 | 4 | 8 | 16);
        if !seg.tempo_bpm.is_finite()
            || seg.tempo_bpm <= 0.0
            || seg.bars == 0
            || seg.time_signature.beats_per_bar == 0
            || !valid_beat_unit
            || !seg.entry_beat.is_finite()
            || seg.entry_beat < 0.0
            || seg
                .exit_beat
                .is_some_and(|eb| !eb.is_finite() || eb <= seg.entry_beat)
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_TIMING,
                    format!(
                        "segment '{}' has invalid tempo ({}), time signature ({}/{}), bars ({}), or entry/exit cues",
                        seg.id,
                        seg.tempo_bpm,
                        seg.time_signature.beats_per_bar,
                        seg.time_signature.beat_unit,
                        seg.bars
                    ),
                )
                .with_asset(label)
                .with_span(&span),
            );
        }

        let mut stem_ids = HashSet::new();
        for (si, stem) in seg.stems.iter().enumerate() {
            if stem.id.trim().is_empty() || !stem_ids.insert(stem.id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_DUPLICATE_ID,
                        format!(
                            "segment '{}' has duplicate or empty stem id '{}'",
                            seg.id, stem.id
                        ),
                    )
                    .with_asset(label)
                    .with_span(format!("{span}.stems[{si}]")),
                );
            }
            if let Some(b) = bank {
                if b.sound(&stem.sound_id).is_none() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_UNRESOLVED_REF,
                            format!(
                                "segment '{}' stem '{}' references unknown sound '{}'",
                                seg.id, stem.id, stem.sound_id
                            ),
                        )
                        .with_asset(label)
                        .with_span(format!("{span}.stems[{}].sound_id", stem.id)),
                    );
                }
            }
            for (ci, rc) in stem.rtpc_curves.iter().enumerate() {
                if !rtpc_ids.contains(rc.parameter.as_str()) {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_UNRESOLVED_REF,
                            format!(
                                "segment '{}' stem '{}' curve[{ci}] references undeclared RTPC '{}'",
                                seg.id, stem.id, rc.parameter
                            ),
                        )
                        .with_asset(label)
                        .with_span(format!("{span}.stems[{}].rtpc_curves[{ci}]", stem.id)),
                    );
                }
                if !rc.curve.is_valid() {
                    diags.push(
                        Diagnostic::new(
                            &codes::SND_INVALID_CURVE,
                            format!(
                                "segment '{}' stem '{}' curve[{ci}] is empty, non-finite, or unsorted",
                                seg.id, stem.id
                            ),
                        )
                        .with_asset(label)
                        .with_span(format!("{span}.stems[{}].rtpc_curves[{ci}]", stem.id)),
                    );
                }
            }
        }
    }

    let mut state_ids = HashSet::new();
    for (i, st) in music.states.iter().enumerate() {
        let span = format!("states[{}]", st.id);
        if st.id.trim().is_empty() || !state_ids.insert(st.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty music state id '{}'", st.id),
                )
                .with_asset(label)
                .with_span(format!("states[{i}]")),
            );
        }
        if st.segments.is_empty() {
            diags.push(
                Diagnostic::new(
                    &codes::SND_EMPTY_CONTAINER,
                    format!("music state '{}' has no segments", st.id),
                )
                .with_asset(label)
                .with_span(&span),
            );
        }
        for seg_id in &st.segments {
            if !seg_ids.contains(seg_id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "music state '{}' references unknown segment '{seg_id}'",
                            st.id
                        ),
                    )
                    .with_asset(label)
                    .with_span(&span),
                );
            }
        }
    }

    if let Some(def) = &music.default_state {
        if !state_ids.contains(def.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_UNRESOLVED_REF,
                    format!("default_state '{def}' is not in music states"),
                )
                .with_asset(label)
                .with_span("default_state"),
            );
        }
    }

    for (i, tr) in music.transitions.iter().enumerate() {
        let span = format!("transitions[{i}]");
        if let Some(f) = &tr.from_state {
            if !state_ids.contains(f.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("transition '{}' references unknown from_state '{f}'", tr.id),
                    )
                    .with_asset(label)
                    .with_span(&span),
                );
            }
        }
        if let Some(t) = &tr.to_state {
            if !state_ids.contains(t.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("transition '{}' references unknown to_state '{t}'", tr.id),
                    )
                    .with_asset(label)
                    .with_span(&span),
                );
            }
        }
        if let Some(bridge) = &tr.transition_segment {
            if !seg_ids.contains(bridge.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "transition '{}' references unknown transition_segment '{bridge}'",
                            tr.id
                        ),
                    )
                    .with_asset(label)
                    .with_span(&span),
                );
            }
        }
        if !tr.fade_in.duration_s.is_finite()
            || tr.fade_in.duration_s < 0.0
            || !tr.fade_out.duration_s.is_finite()
            || tr.fade_out.duration_s < 0.0
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!("transition '{}' fade durations must be finite >= 0", tr.id),
                )
                .with_asset(label)
                .with_span(&span),
            );
        }
        validate_quantization(&tr.sync_at, label, &format!("{span}.sync_at"), &mut diags);
    }

    let mut stinger_ids = HashSet::new();
    for (i, sg) in music.stingers.iter().enumerate() {
        let span = format!("stingers[{}]", sg.id);
        if sg.id.trim().is_empty() || !stinger_ids.insert(sg.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::SND_DUPLICATE_ID,
                    format!("duplicate or empty stinger id '{}'", sg.id),
                )
                .with_asset(label)
                .with_span(format!("stingers[{i}]")),
            );
        }
        if !sg.duration_s.is_finite()
            || sg.duration_s <= 0.0
            || !sg.gain_db.is_finite()
            || sg.duck_music_db.is_some_and(|d| !d.is_finite() || d > 0.0)
        {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!(
                        "stinger '{}' has invalid duration_s, gain_db, or positive duck_music_db",
                        sg.id
                    ),
                )
                .with_asset(label)
                .with_span(&span),
            );
        }
        if let Some(b) = bank {
            if b.sound(&sg.sound_id).is_none() {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!(
                            "stinger '{}' references unknown sound '{}'",
                            sg.id, sg.sound_id
                        ),
                    )
                    .with_asset(label)
                    .with_span(format!("{span}.sound_id")),
                );
            }
        }
        validate_quantization(&sg.sync_at, label, &format!("{span}.sync_at"), &mut diags);
    }

    Report::from_diagnostics(diags)
}

fn validate_quantization(q: &Quantization, asset: &str, span: &str, diags: &mut Vec<Diagnostic>) {
    if let Quantization::NextGrid { subdivision_beats } = q {
        if !subdivision_beats.is_finite() || *subdivision_beats <= 0.0 {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_TIMING,
                    format!("NextGrid subdivision_beats ({subdivision_beats}) must be finite > 0"),
                )
                .with_asset(asset)
                .with_span(span),
            );
        }
    }
}

fn validate_spatial(
    s: &crate::bank::SpatialSettings,
    asset: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if !s.min_distance.is_finite()
        || !s.max_distance.is_finite()
        || s.min_distance <= 0.0
        || s.max_distance <= s.min_distance
        || !s.spread_deg.is_finite()
        || !(0.0..=360.0).contains(&s.spread_deg)
        || !s.occlusion_max_db.is_finite()
        || s.occlusion_max_db < 0.0
        || !s.occlusion_lpf_hz.is_finite()
        || !(20.0..=24_000.0).contains(&s.occlusion_lpf_hz)
        || !s.doppler_scale.is_finite()
        || !(0.0..=4.0).contains(&s.doppler_scale)
    {
        diags.push(
            Diagnostic::new(
                &codes::SND_INVALID_RANGE,
                format!(
                    "invalid spatialization settings at {span} (min_distance={}, max_distance={}, spread_deg={})",
                    s.min_distance, s.max_distance, s.spread_deg
                ),
            )
            .with_asset(asset)
            .with_span(span),
        );
    }
    match &s.attenuation_curve {
        AttenuationCurve::Exponential { power } if !power.is_finite() || *power <= 0.0 => {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_RANGE,
                    format!("exponential attenuation power ({power}) must be finite > 0"),
                )
                .with_asset(asset)
                .with_span(format!("{span}.attenuation_curve")),
            );
        }
        AttenuationCurve::Custom { curve } if !curve.is_valid() => {
            diags.push(
                Diagnostic::new(
                    &codes::SND_INVALID_CURVE,
                    format!("custom attenuation curve at {span} is empty, non-finite, or unsorted"),
                )
                .with_asset(asset)
                .with_span(format!("{span}.attenuation_curve")),
            );
        }
        _ => {}
    }
}

fn validate_voice_rules(
    vr: &crate::bank::VoiceRules,
    asset: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if vr.priority > 100
        || !vr.priority_distance_offset.is_finite()
        || !vr.below_threshold_db.is_finite()
    {
        diags.push(
            Diagnostic::new(
                &codes::SND_INVALID_RANGE,
                format!("voice rules at {span} have priority > 100 or non-finite threshold/offset"),
            )
            .with_asset(asset)
            .with_span(span),
        );
    }
    if let Some(max_inst) = vr.max_instances {
        if max_inst == 0 {
            diags.push(
                Diagnostic::new(
                    &codes::SND_VOICE_BUDGET,
                    format!("voice rules at {span} specify max_instances=0"),
                )
                .with_asset(asset)
                .with_span(format!("{span}.max_instances")),
            );
        }
    }
}

fn check_node_ref(
    node: &NodeRef,
    sound_ids: &HashSet<&str>,
    container_ids: &HashSet<&str>,
    asset: &str,
    span: &str,
    diags: &mut Vec<Diagnostic>,
) {
    match node {
        NodeRef::Sound(id) => {
            if !sound_ids.contains(id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("unresolved sound reference '{id}'"),
                    )
                    .with_asset(asset)
                    .with_span(span),
                );
            }
        }
        NodeRef::Container(id) => {
            if !container_ids.contains(id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::SND_UNRESOLVED_REF,
                        format!("unresolved container reference '{id}'"),
                    )
                    .with_asset(asset)
                    .with_span(span),
                );
            }
        }
    }
}

fn container_child_ids(c: &crate::bank::ContainerDef) -> Vec<&str> {
    let mut out = Vec::new();
    match &c.kind {
        ContainerKind::Random { children, .. } => {
            for ch in children {
                if let NodeRef::Container(id) = &ch.target {
                    out.push(id.as_str());
                }
            }
        }
        ContainerKind::Sequence { children, .. } => {
            for ch in children {
                if let NodeRef::Container(id) = &ch.target {
                    out.push(id.as_str());
                }
            }
        }
        ContainerKind::Switch {
            branches,
            default_target,
            ..
        } => {
            for target in branches.values() {
                if let NodeRef::Container(id) = target {
                    out.push(id.as_str());
                }
            }
            if let Some(NodeRef::Container(id)) = default_target {
                out.push(id.as_str());
            }
        }
        ContainerKind::Blend { tracks, .. } => {
            for tr in tracks {
                if let NodeRef::Container(id) = &tr.target {
                    out.push(id.as_str());
                }
            }
        }
    }
    out
}

fn detect_container_cycles(bank: &SoundBankManifest, asset: &str, diags: &mut Vec<Diagnostic>) {
    let map: HashMap<&str, &crate::bank::ContainerDef> =
        bank.containers.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut color: HashMap<&str, u8> = HashMap::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut reported: HashSet<String> = HashSet::new();

    for c in &bank.containers {
        dfs_container_cycles(
            c.id.as_str(),
            &map,
            &mut color,
            &mut stack,
            &mut reported,
            asset,
            diags,
        );
    }
}

fn dfs_container_cycles<'a>(
    node: &'a str,
    map: &HashMap<&'a str, &'a crate::bank::ContainerDef>,
    color: &mut HashMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
    reported: &mut HashSet<String>,
    asset: &str,
    diags: &mut Vec<Diagnostic>,
) {
    if color.get(node).copied().unwrap_or(0) != 0 {
        return;
    }
    color.insert(node, 1);
    stack.push(node);

    if let Some(container) = map.get(node) {
        for next in container_child_ids(container) {
            if !map.contains_key(next) {
                continue;
            }
            match color.get(next).copied().unwrap_or(0) {
                0 => dfs_container_cycles(next, map, color, stack, reported, asset, diags),
                1 => {
                    if let Some(pos) = stack.iter().position(|&x| x == next) {
                        let mut cycle: Vec<&str> = stack[pos..].to_vec();
                        cycle.push(next);
                        let path = cycle.join(" -> ");
                        if reported.insert(path.clone()) {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_CIRCULAR_CONTAINER,
                                    format!("circular container reference detected: {path}"),
                                )
                                .with_asset(asset)
                                .with_span(format!("containers[{node}]")),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    stack.pop();
    color.insert(node, 2);
}

fn dfs_bank_cycles<'a>(
    bank_id: &'a str,
    by_id: &HashMap<&'a str, &'a SoundBankManifest>,
    color: &mut HashMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
    reported: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    if color.get(bank_id).copied().unwrap_or(0) != 0 {
        return;
    }
    color.insert(bank_id, 1);
    stack.push(bank_id);

    if let Some(bank) = by_id.get(bank_id) {
        for dep in &bank.dependencies {
            let next = dep.bank_id.as_str();
            if !by_id.contains_key(next) {
                continue;
            }
            match color.get(next).copied().unwrap_or(0) {
                0 => dfs_bank_cycles(next, by_id, color, stack, reported, diags),
                1 => {
                    if let Some(pos) = stack.iter().position(|&x| x == next) {
                        let mut cycle: Vec<&str> = stack[pos..].to_vec();
                        cycle.push(next);
                        let path = cycle.join(" -> ");
                        if reported.insert(path.clone()) {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_CIRCULAR_DEPENDENCY,
                                    format!("circular sound bank dependency detected: {path}"),
                                )
                                .with_asset(bank_id)
                                .with_span("dependencies"),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    stack.pop();
    color.insert(bank_id, 2);
}

fn dfs_bus_cycles<'a>(
    bus_id: &'a str,
    bus_map: &HashMap<&'a str, &'a crate::mixer::MixBusDef>,
    color: &mut HashMap<&'a str, u8>,
    stack: &mut Vec<&'a str>,
    reported: &mut HashSet<String>,
    diags: &mut Vec<Diagnostic>,
) {
    if color.get(bus_id).copied().unwrap_or(0) != 0 {
        return;
    }
    color.insert(bus_id, 1);
    stack.push(bus_id);

    if let Some(bus) = bus_map.get(bus_id) {
        let mut next_nodes: Vec<&str> = Vec::new();
        if let Some(p) = bus.parent.as_deref() {
            next_nodes.push(p);
        }
        for send in &bus.sends {
            next_nodes.push(send.target_bus.as_str());
        }
        for next in next_nodes {
            if !bus_map.contains_key(next) {
                continue;
            }
            match color.get(next).copied().unwrap_or(0) {
                0 => dfs_bus_cycles(next, bus_map, color, stack, reported, diags),
                1 => {
                    if let Some(pos) = stack.iter().position(|&x| x == next) {
                        let mut cycle: Vec<&str> = stack[pos..].to_vec();
                        cycle.push(next);
                        let path = cycle.join(" -> ");
                        if reported.insert(path.clone()) {
                            diags.push(
                                Diagnostic::new(
                                    &codes::SND_BUS_CYCLE,
                                    format!("mix bus routing cycle detected: {path}"),
                                )
                                .with_span(format!("buses[{bus_id}]")),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    stack.pop();
    color.insert(bus_id, 2);
}
