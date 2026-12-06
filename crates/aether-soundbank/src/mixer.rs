//! Hierarchical mix bus graph, pre/post-fader sends, sidechain ducking envelopes,
//! mix snapshots with smooth transitions, and LUFS loudness compliance checking.

use crate::math::{db_to_linear, FadeShape, SILENCE_FLOOR_DB};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Canonical root bus identifier.
pub const MASTER_BUS_ID: &str = "master";

/// Tap point for an auxiliary bus send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendTap {
    /// Taps the source bus before its local fader, snapshot offset, and ducking attenuation.
    PreFader,
    /// Taps the source bus after its local fader, snapshot offset, and ducking attenuation.
    #[default]
    PostFader,
}

/// Auxiliary send connection from a source bus to another bus (e.g. `sfx -> reverb_aux`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusSend {
    /// Destination bus id (typically an aux/return bus).
    pub target_bus: String,
    /// Send level in dB (e.g. `-12.0`).
    pub gain_db: f32,
    /// Pre-fader vs. post-fader tap point.
    #[serde(default)]
    pub tap: SendTap,
    /// Temporarily disable this send without removing it.
    #[serde(default)]
    pub muted: bool,
}

/// One node in the hierarchical [`MixBusGraph`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixBusDef {
    /// Unique bus id (`"master"`, `"music"`, `"sfx"`, `"voice"`, `"ambience"`, `"ui"`, etc.).
    pub id: String,
    /// Parent bus id (`None` only for `"master"`).
    #[serde(default)]
    pub parent: Option<String>,
    /// Default fader gain in dB (`0.0` = unity).
    #[serde(default)]
    pub gain_db: f32,
    /// Optional default low-pass filter cutoff in Hz (`None` = unfiltered).
    #[serde(default)]
    pub lpf_hz: Option<f32>,
    /// Initial mute state.
    #[serde(default)]
    pub muted: bool,
    /// Initial solo state.
    #[serde(default)]
    pub solo: bool,
    /// Optional per-bus simultaneous real-voice limit.
    #[serde(default)]
    pub max_voices: Option<usize>,
    /// Auxiliary sends originating from this bus.
    #[serde(default)]
    pub sends: Vec<BusSend>,
    /// Optional bus-specific loudness target overriding the platform default.
    #[serde(default)]
    pub loudness_target: Option<LoudnessTarget>,
}

/// How multiple active [`DuckRule`]s targeting the same bus combine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuckCombineMode {
    /// Take the deepest attenuation (most negative dB; matches `aether_core::game_audio`).
    #[default]
    MaxAttenuation,
    /// Sum attenuations in dB (clamped at [`SILENCE_FLOOR_DB`]; Wwise additive auto-ducking).
    Sum,
}

/// Sidechain ducking rule attenuating `target_bus` whenever `trigger_bus` exceeds `threshold_db`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DuckRule {
    /// Stable rule identifier (e.g. `"duck_vo_music"`).
    pub id: String,
    /// Sidechain detector bus id (e.g. `"voice"`).
    pub trigger_bus: String,
    /// Attenuated destination bus id (e.g. `"music"`).
    pub target_bus: String,
    /// Trigger threshold in dBFS (e.g. `-34.0` dB ≈ `0.02` RMS).
    pub threshold_db: f32,
    /// Target attenuation in dB (must be `<= 0.0`, e.g. `-6.0`).
    pub duck_db: f32,
    /// Exponential attack time constant in seconds (`>= 0.0`).
    pub attack_s: f64,
    /// Hold duration in seconds after trigger falls below threshold before release begins (`>= 0.0`).
    #[serde(default)]
    pub hold_s: f64,
    /// Exponential release time constant in seconds (`>= 0.0`).
    pub release_s: f64,
}

/// Per-bus parameter deltas applied by a [`MixSnapshot`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BusOverride {
    /// Additive gain trim in dB (e.g. `-8.0`).
    #[serde(default)]
    pub gain_db_offset: f32,
    /// Optional low-pass filter cutoff override in Hz.
    #[serde(default)]
    pub lpf_hz: Option<f32>,
    /// Optional mute override.
    #[serde(default)]
    pub muted: Option<bool>,
    /// Additive send level offsets in dB keyed by `target_bus`.
    #[serde(default)]
    pub send_gain_offsets_db: BTreeMap<String, f32>,
}

/// Named mix state (Wwise State / FMOD Snapshot) with smooth transition timing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixSnapshot {
    /// Unique snapshot id (e.g. `"gameplay_default"`, `"pause_menu"`, `"stealth_focus"`).
    pub id: String,
    /// Default crossfade time in seconds when activating this snapshot.
    #[serde(default)]
    pub default_transition_s: f64,
    /// Interpolation curve applied across the transition.
    #[serde(default)]
    pub fade_shape: FadeShape,
    /// Bus-level overrides keyed by bus id.
    #[serde(default)]
    pub bus_overrides: BTreeMap<String, BusOverride>,
}

/// Published AAA / broadcast loudness specification preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoudnessStandard {
    /// Sony ASWG-R001 home console standard: `-24 LUFS ±2 LU`, `-1 dBTP` max.
    #[default]
    SonyAswgR001Console,
    /// Sony ASWG-R001 portable/handheld standard: `-18 LUFS ±2 LU`, `-1 dBTP` max.
    SonyAswgR001Portable,
    /// Microsoft Xbox XR-004 aligned console target: `-24 LUFS ±2 LU`, `-1 dBTP` max.
    XboxXr004,
    /// European Broadcast Union EBU R128: `-23 LUFS ±1 LU`, `-1 dBTP` max.
    EbuR128Broadcast,
    /// ATSC A/85 (CALM Act) broadcast target: `-24 LUFS ±2 LU`, `-2 dBTP` max.
    AtscA85,
    /// Modern stereo streaming/trailer target: `-14 LUFS ±1.5 LU`, `-1 dBTP` max.
    StreamingStereo,
}

/// Loudness compliance window (ITU-R BS.1770-4 / EBU R128 / ASWG-R001 metrics).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoudnessTarget {
    /// Target integrated loudness in LUFS / LKFS.
    pub target_lufs: f32,
    /// Symmetric tolerance window in LU (acceptable `[target - tol, target + tol]`).
    pub tolerance_lu: f32,
    /// Maximum allowed true peak ceiling in dBTP (e.g. `-1.0` or `-2.0`).
    pub max_true_peak_dbtp: f32,
    /// Optional maximum loudness range (LRA) in LU.
    #[serde(default)]
    pub max_lra_lu: Option<f32>,
}

impl LoudnessStandard {
    /// Reference specification table for this standard.
    pub const fn target(self) -> LoudnessTarget {
        match self {
            Self::SonyAswgR001Console | Self::XboxXr004 => LoudnessTarget {
                target_lufs: -24.0,
                tolerance_lu: 2.0,
                max_true_peak_dbtp: -1.0,
                max_lra_lu: Some(18.0),
            },
            Self::SonyAswgR001Portable => LoudnessTarget {
                target_lufs: -18.0,
                tolerance_lu: 2.0,
                max_true_peak_dbtp: -1.0,
                max_lra_lu: Some(12.0),
            },
            Self::EbuR128Broadcast => LoudnessTarget {
                target_lufs: -23.0,
                tolerance_lu: 1.0,
                max_true_peak_dbtp: -1.0,
                max_lra_lu: Some(15.0),
            },
            Self::AtscA85 => LoudnessTarget {
                target_lufs: -24.0,
                tolerance_lu: 2.0,
                max_true_peak_dbtp: -2.0,
                max_lra_lu: Some(18.0),
            },
            Self::StreamingStereo => LoudnessTarget {
                target_lufs: -14.0,
                tolerance_lu: 1.5,
                max_true_peak_dbtp: -1.0,
                max_lra_lu: Some(12.0),
            },
        }
    }

    /// Standard relative per-bus loudness targets anchored on `self` (AAA dialogue-anchored mix).
    pub fn default_bus_targets(self) -> BTreeMap<String, LoudnessTarget> {
        let base = self.target();
        let make = |offset_lu: f32, tol_lu: f32, peak: f32, lra: Option<f32>| LoudnessTarget {
            target_lufs: base.target_lufs + offset_lu,
            tolerance_lu: tol_lu,
            max_true_peak_dbtp: peak,
            max_lra_lu: lra,
        };
        let mut table = BTreeMap::new();
        table.insert(MASTER_BUS_ID.to_string(), base);
        // Dialogue anchor sits slightly above integrated master loudness for intelligibility.
        table.insert(
            "voice".to_string(),
            make(4.0, 2.0, base.max_true_peak_dbtp - 1.0, Some(10.0)),
        );
        table.insert(
            "sfx".to_string(),
            make(0.0, 3.0, base.max_true_peak_dbtp, Some(18.0)),
        );
        table.insert(
            "music".to_string(),
            make(-2.0, 2.5, base.max_true_peak_dbtp - 1.0, Some(14.0)),
        );
        table.insert(
            "ambience".to_string(),
            make(-8.0, 3.0, base.max_true_peak_dbtp - 3.0, Some(10.0)),
        );
        table.insert(
            "ui".to_string(),
            make(2.0, 2.5, base.max_true_peak_dbtp - 1.0, Some(8.0)),
        );
        table
    }
}

/// Measured loudness metadata supplied by a mastering tool, cook pass, or offline meter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoudnessMetadata {
    /// ITU-R BS.1770-4 integrated loudness in LUFS / LKFS.
    pub integrated_lufs: f32,
    /// Optional maximum 3-second short-term loudness in LUFS.
    #[serde(default)]
    pub short_term_max_lufs: Option<f32>,
    /// True peak level in dBTP (4x oversampled peak).
    pub true_peak_dbtp: f32,
    /// Optional EBU Tech 3342 loudness range (LRA) in LU.
    #[serde(default)]
    pub loudness_range_lu: Option<f32>,
}

/// Result of checking [`LoudnessMetadata`] against a [`LoudnessTarget`].
#[derive(Clone, Debug, PartialEq)]
pub struct LoudnessCheckResult {
    /// `true` when integrated loudness, true peak, and LRA all satisfy the target.
    pub passed: bool,
    /// Target specification checked against.
    pub target: LoudnessTarget,
    /// Measured input metadata.
    pub measured: LoudnessMetadata,
    /// `measured.integrated_lufs - target.target_lufs` in LU (`> 0` means too loud).
    pub loudness_delta_lu: f32,
    /// Suggested static makeup/trim gain in dB to center integrated loudness on target.
    pub recommended_trim_db: f32,
    /// `target.max_true_peak_dbtp - measured.true_peak_dbtp` in dB (`< 0` means ceiling exceeded).
    pub true_peak_margin_db: f32,
    /// Structured `aether-diag` report containing any `AE-SND-03xx` findings.
    pub report: Report,
}

/// Check measured loudness metadata against `target` and emit coded `aether-diag` diagnostics.
pub fn check_loudness(
    subject: &str,
    measured: &LoudnessMetadata,
    target: &LoudnessTarget,
) -> LoudnessCheckResult {
    let mut diagnostics = Vec::new();
    let delta_lu = measured.integrated_lufs - target.target_lufs;
    let recommended_trim_db = -delta_lu;
    let true_peak_margin_db = target.max_true_peak_dbtp - measured.true_peak_dbtp;

    if !measured.integrated_lufs.is_finite()
        || !measured.true_peak_dbtp.is_finite()
        || measured.loudness_range_lu.is_some_and(|v| !v.is_finite())
        || measured.short_term_max_lufs.is_some_and(|v| !v.is_finite())
    {
        diagnostics.push(
            Diagnostic::new(
                &codes::SND_INVALID_RANGE,
                format!("loudness metadata for '{subject}' contains non-finite values"),
            )
            .with_asset(subject),
        );
    } else {
        if delta_lu.abs() > target.tolerance_lu {
            diagnostics.push(
                Diagnostic::new(
                    &codes::SND_LOUDNESS_OUT_OF_RANGE,
                    format!(
                        "'{subject}' integrated loudness {:.1} LUFS is outside target {:.1} +/- {:.1} LUFS (trim {:+.1} dB)",
                        measured.integrated_lufs,
                        target.target_lufs,
                        target.tolerance_lu,
                        recommended_trim_db
                    ),
                )
                .with_asset(subject)
                .with_span("loudness.integrated_lufs")
                .with_fix_args(serde_json::json!({
                    "recommended_trim_db": recommended_trim_db,
                    "target_lufs": target.target_lufs,
                })),
            );
        }

        if measured.true_peak_dbtp > target.max_true_peak_dbtp {
            diagnostics.push(
                Diagnostic::new(
                    &codes::SND_TRUE_PEAK_EXCEEDED,
                    format!(
                        "'{subject}' true peak {:.2} dBTP exceeds ceiling {:.2} dBTP by {:.2} dB",
                        measured.true_peak_dbtp,
                        target.max_true_peak_dbtp,
                        measured.true_peak_dbtp - target.max_true_peak_dbtp
                    ),
                )
                .with_asset(subject)
                .with_span("loudness.true_peak_dbtp")
                .with_fix_args(serde_json::json!({
                    "max_true_peak_dbtp": target.max_true_peak_dbtp,
                })),
            );
        }

        if let (Some(lra), Some(max_lra)) = (measured.loudness_range_lu, target.max_lra_lu) {
            if lra > max_lra {
                diagnostics.push(
                    Diagnostic::new(
                        &codes::SND_LRA_EXCEEDED,
                        format!(
                            "'{subject}' loudness range {lra:.1} LU exceeds budget {max_lra:.1} LU"
                        ),
                    )
                    .with_asset(subject)
                    .with_span("loudness.loudness_range_lu")
                    .with_fix_args(serde_json::json!({
                        "max_lra_lu": max_lra,
                    })),
                );
            }
        }
    }

    let passed = diagnostics.is_empty();
    LoudnessCheckResult {
        passed,
        target: *target,
        measured: *measured,
        loudness_delta_lu: delta_lu,
        recommended_trim_db,
        true_peak_margin_db,
        report: Report::from_diagnostics(diagnostics),
    }
}

/// Complete hierarchical mix bus graph, sidechain ducking rules, snapshots, and loudness target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixBusGraph {
    /// Bus definitions forming a tree rooted at `"master"`.
    pub buses: Vec<MixBusDef>,
    /// Sidechain ducking rules between buses.
    #[serde(default)]
    pub duck_rules: Vec<DuckRule>,
    /// Policy for combining multiple simultaneous duck rules on the same target bus.
    #[serde(default)]
    pub duck_combine_mode: DuckCombineMode,
    /// Named mix snapshots (e.g. `"gameplay_default"`, `"pause_menu"`).
    #[serde(default)]
    pub snapshots: Vec<MixSnapshot>,
    /// Active platform loudness standard used when checking bus/master loudness metadata.
    #[serde(default)]
    pub loudness_standard: LoudnessStandard,
}

impl Default for MixBusGraph {
    fn default() -> Self {
        Self::standard_aaa()
    }
}

impl MixBusGraph {
    /// Canonical AAA mix bus graph aligned with `aether-core/src/game_audio.rs` and `docs/studio/budgets.json`.
    pub fn standard_aaa() -> Self {
        let standard = LoudnessStandard::SonyAswgR001Console;
        let targets = standard.default_bus_targets();

        let bus = |id: &str,
                   parent: Option<&str>,
                   gain_db: f32,
                   max_voices: Option<usize>,
                   sends: Vec<BusSend>| MixBusDef {
            id: id.to_string(),
            parent: parent.map(str::to_string),
            gain_db,
            lpf_hz: None,
            muted: false,
            solo: false,
            max_voices,
            sends,
            loudness_target: targets.get(id).copied(),
        };

        let mut pause_overrides = BTreeMap::new();
        pause_overrides.insert(
            "sfx".to_string(),
            BusOverride {
                gain_db_offset: -18.0,
                lpf_hz: Some(800.0),
                muted: None,
                send_gain_offsets_db: BTreeMap::new(),
            },
        );
        pause_overrides.insert(
            "ambience".to_string(),
            BusOverride {
                gain_db_offset: -12.0,
                lpf_hz: Some(1200.0),
                muted: None,
                send_gain_offsets_db: BTreeMap::new(),
            },
        );
        pause_overrides.insert(
            "music".to_string(),
            BusOverride {
                gain_db_offset: -6.0,
                lpf_hz: Some(2400.0),
                muted: None,
                send_gain_offsets_db: BTreeMap::new(),
            },
        );

        let mut stealth_overrides = BTreeMap::new();
        stealth_overrides.insert(
            "music".to_string(),
            BusOverride {
                gain_db_offset: -4.0,
                lpf_hz: None,
                muted: None,
                send_gain_offsets_db: BTreeMap::new(),
            },
        );
        stealth_overrides.insert(
            "ambience".to_string(),
            BusOverride {
                gain_db_offset: 2.0,
                lpf_hz: None,
                muted: None,
                send_gain_offsets_db: BTreeMap::new(),
            },
        );

        Self {
            buses: vec![
                bus(MASTER_BUS_ID, None, 0.0, Some(64), Vec::new()),
                bus("music", Some(MASTER_BUS_ID), -6.0, Some(16), Vec::new()),
                bus(
                    "sfx",
                    Some(MASTER_BUS_ID),
                    0.0,
                    Some(40),
                    vec![BusSend {
                        target_bus: "reverb_aux".to_string(),
                        gain_db: -14.0,
                        tap: SendTap::PostFader,
                        muted: false,
                    }],
                ),
                bus("player", Some("sfx"), 0.0, Some(16), Vec::new()),
                bus("world", Some("sfx"), -1.5, Some(28), Vec::new()),
                bus("voice", Some(MASTER_BUS_ID), 0.0, Some(8), Vec::new()),
                bus(
                    "ambience",
                    Some(MASTER_BUS_ID),
                    -6.0,
                    Some(12),
                    vec![BusSend {
                        target_bus: "reverb_aux".to_string(),
                        gain_db: -12.0,
                        tap: SendTap::PostFader,
                        muted: false,
                    }],
                ),
                bus("ui", Some(MASTER_BUS_ID), -3.0, Some(8), Vec::new()),
                bus("reverb_aux", Some(MASTER_BUS_ID), 0.0, None, Vec::new()),
            ],
            duck_rules: vec![
                DuckRule {
                    id: "duck_voice_music".to_string(),
                    trigger_bus: "voice".to_string(),
                    target_bus: "music".to_string(),
                    threshold_db: -34.0,
                    duck_db: -6.0,
                    attack_s: 0.04,
                    hold_s: 0.15,
                    release_s: 0.25,
                },
                DuckRule {
                    id: "duck_voice_ambience".to_string(),
                    trigger_bus: "voice".to_string(),
                    target_bus: "ambience".to_string(),
                    threshold_db: -34.0,
                    duck_db: -4.0,
                    attack_s: 0.05,
                    hold_s: 0.15,
                    release_s: 0.25,
                },
                DuckRule {
                    id: "duck_sfx_ambience".to_string(),
                    trigger_bus: "sfx".to_string(),
                    target_bus: "ambience".to_string(),
                    threshold_db: -26.0,
                    duck_db: -2.5,
                    attack_s: 0.04,
                    hold_s: 0.10,
                    release_s: 0.20,
                },
            ],
            duck_combine_mode: DuckCombineMode::MaxAttenuation,
            snapshots: vec![
                MixSnapshot {
                    id: "gameplay_default".to_string(),
                    default_transition_s: 0.35,
                    fade_shape: FadeShape::SCurve,
                    bus_overrides: BTreeMap::new(),
                },
                MixSnapshot {
                    id: "pause_menu".to_string(),
                    default_transition_s: 0.25,
                    fade_shape: FadeShape::SCurve,
                    bus_overrides: pause_overrides,
                },
                MixSnapshot {
                    id: "stealth_focus".to_string(),
                    default_transition_s: 0.6,
                    fade_shape: FadeShape::EqualPower,
                    bus_overrides: stealth_overrides,
                },
            ],
            loudness_standard: standard,
        }
    }

    /// Look up a bus definition by id.
    pub fn bus(&self, id: &str) -> Option<&MixBusDef> {
        self.buses.iter().find(|b| b.id == id)
    }

    /// Look up a mix snapshot by id.
    pub fn snapshot(&self, id: &str) -> Option<&MixSnapshot> {
        self.snapshots.iter().find(|s| s.id == id)
    }

    /// Resolve effective loudness target for `bus_id` (explicit bus target > standard table > master target).
    pub fn loudness_target_for_bus(&self, bus_id: &str) -> LoudnessTarget {
        if let Some(bus) = self.bus(bus_id) {
            if let Some(explicit) = bus.loudness_target {
                return explicit;
            }
        }
        let defaults = self.loudness_standard.default_bus_targets();
        defaults
            .get(bus_id)
            .copied()
            .unwrap_or_else(|| self.loudness_standard.target())
    }

    /// Check provided loudness metadata for a named bus against this graph's loudness table.
    pub fn check_bus_loudness(
        &self,
        bus_id: &str,
        measured: &LoudnessMetadata,
    ) -> LoudnessCheckResult {
        let target = self.loudness_target_for_bus(bus_id);
        check_loudness(bus_id, measured, &target)
    }
}

/// Snapshot of one bus's resolved runtime gain and filter parameters at a point in time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvaluatedBus {
    /// Bus identifier.
    pub id: String,
    /// Local gain in dB (base + user trim + snapshot offset + sidechain ducking).
    pub local_gain_db: f32,
    /// Current sidechain ducking attenuation in dB (`<= 0.0`).
    pub duck_db: f32,
    /// Current interpolated snapshot gain offset in dB.
    pub snapshot_offset_db: f32,
    /// Cumulative hierarchical gain in dB from this bus through its ancestors to `master`.
    pub effective_gain_db: f32,
    /// Cumulative linear gain (`0.0` when muted or excluded by solo).
    pub effective_gain_linear: f32,
    /// Effective low-pass cutoff in Hz (minimum cutoff along ancestor chain, if any).
    pub lpf_hz: Option<f32>,
    /// `false` if muted directly, muted via an ancestor, or excluded by another bus's solo flag.
    pub audible: bool,
}

/// Snapshot of one auxiliary send's resolved effective gain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvaluatedSend {
    /// Source bus id.
    pub source_bus: String,
    /// Target (aux/return) bus id.
    pub target_bus: String,
    /// Pre-fader vs. post-fader tap.
    pub tap: SendTap,
    /// Send trim in dB (base send + snapshot send offset).
    pub send_gain_db: f32,
    /// Effective linear gain from source signal into target bus output (including target chain).
    pub effective_gain_linear: f32,
}

/// Complete deterministic mix evaluation at a simulation step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvaluatedMix {
    /// Simulation timestamp in seconds.
    pub time_s: f64,
    /// Currently active (or target) snapshot id, if any.
    pub active_snapshot: Option<String>,
    /// Snapshot transition progress in `[0.0, 1.0]`.
    pub snapshot_progress: f32,
    /// Resolved state of every bus keyed by bus id.
    pub buses: BTreeMap<String, EvaluatedBus>,
    /// Resolved auxiliary sends.
    pub sends: Vec<EvaluatedSend>,
}

#[derive(Clone, Debug)]
struct DuckState {
    envelope_db: f32,
    hold_remaining_s: f64,
}

#[derive(Clone, Debug, Default)]
struct InterpBusOverride {
    gain_db_offset: f32,
    lpf_hz: Option<f32>,
    muted: Option<bool>,
    send_gain_offsets_db: BTreeMap<String, f32>,
}

#[derive(Clone, Debug)]
struct SnapshotTransition {
    target_id: String,
    from: BTreeMap<String, InterpBusOverride>,
    to: BTreeMap<String, InterpBusOverride>,
    elapsed_s: f64,
    duration_s: f64,
    fade_shape: FadeShape,
}

/// Deterministic, headless mix runtime evaluating bus hierarchies, sends, ducking envelopes,
/// and mix snapshot transitions.
#[derive(Clone, Debug)]
pub struct MixRuntime {
    graph: MixBusGraph,
    time_s: f64,
    user_trim_db: HashMap<String, f32>,
    muted: HashMap<String, bool>,
    solo: HashMap<String, bool>,
    duck_states: Vec<DuckState>,
    current_overrides: BTreeMap<String, InterpBusOverride>,
    active_snapshot: Option<String>,
    transition: Option<SnapshotTransition>,
}

impl MixRuntime {
    /// Initialize a deterministic mix runtime from a [`MixBusGraph`].
    pub fn new(graph: MixBusGraph) -> Self {
        let mut muted = HashMap::new();
        let mut solo = HashMap::new();
        for bus in &graph.buses {
            muted.insert(bus.id.clone(), bus.muted);
            solo.insert(bus.id.clone(), bus.solo);
        }
        let duck_states = graph
            .duck_rules
            .iter()
            .map(|_| DuckState {
                envelope_db: 0.0,
                hold_remaining_s: 0.0,
            })
            .collect();
        Self {
            graph,
            time_s: 0.0,
            user_trim_db: HashMap::new(),
            muted,
            solo,
            duck_states,
            current_overrides: BTreeMap::new(),
            active_snapshot: None,
            transition: None,
        }
    }

    /// Borrow the underlying [`MixBusGraph`].
    pub fn graph(&self) -> &MixBusGraph {
        &self.graph
    }

    /// Current deterministic runtime clock in seconds.
    pub const fn time_s(&self) -> f64 {
        self.time_s
    }

    /// Apply a runtime fader trim in dB on `bus_id` (e.g. player audio settings slider).
    pub fn set_bus_trim_db(&mut self, bus_id: &str, trim_db: f32) {
        if trim_db.is_finite() {
            self.user_trim_db
                .insert(bus_id.to_string(), trim_db.clamp(SILENCE_FLOOR_DB, 24.0));
        }
    }

    /// Set mute flag on `bus_id`.
    pub fn set_bus_muted(&mut self, bus_id: &str, is_muted: bool) {
        self.muted.insert(bus_id.to_string(), is_muted);
    }

    /// Set solo flag on `bus_id`.
    pub fn set_bus_solo(&mut self, bus_id: &str, is_solo: bool) {
        self.solo.insert(bus_id.to_string(), is_solo);
    }

    /// Begin transitioning to a named [`MixSnapshot`]. Captures current interpolated overrides
    /// as the transition origin so mid-transition retargeting is click-free.
    /// Returns `false` if `snapshot_id` does not exist in the graph.
    pub fn transition_to_snapshot(
        &mut self,
        snapshot_id: &str,
        transition_override_s: Option<f64>,
    ) -> bool {
        let Some(snap) = self.graph.snapshot(snapshot_id).cloned() else {
            return false;
        };
        let duration_s = transition_override_s
            .unwrap_or(snap.default_transition_s)
            .max(0.0);

        let from = self.sampled_overrides();
        let mut to = BTreeMap::new();
        for (bus_id, ov) in &snap.bus_overrides {
            to.insert(
                bus_id.clone(),
                InterpBusOverride {
                    gain_db_offset: ov.gain_db_offset,
                    lpf_hz: ov.lpf_hz,
                    muted: ov.muted,
                    send_gain_offsets_db: ov.send_gain_offsets_db.clone(),
                },
            );
        }

        self.active_snapshot = Some(snap.id.clone());
        if duration_s <= 1e-9 {
            self.current_overrides = to;
            self.transition = None;
        } else {
            self.transition = Some(SnapshotTransition {
                target_id: snap.id,
                from,
                to,
                elapsed_s: 0.0,
                duration_s,
                fade_shape: snap.fade_shape,
            });
        }
        true
    }

    /// Advance snapshot interpolation and sidechain ducking envelopes by `dt_s` seconds,
    /// given the measured RMS/meter levels in dBFS for trigger buses.
    pub fn step(&mut self, dt_s: f64, bus_levels_db: &BTreeMap<String, f32>) -> EvaluatedMix {
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s
        } else {
            0.0
        };
        self.time_s += dt;

        // 1. Advance snapshot transition.
        if let Some(tr) = self.transition.as_mut() {
            tr.elapsed_s += dt;
            if tr.elapsed_s >= tr.duration_s {
                self.current_overrides = tr.to.clone();
                self.transition = None;
            }
        }

        // 2. Update sidechain ducking envelopes (attack -> hold -> release).
        for (rule, state) in self
            .graph
            .duck_rules
            .iter()
            .zip(self.duck_states.iter_mut())
        {
            let trigger_db = bus_levels_db
                .get(&rule.trigger_bus)
                .copied()
                .unwrap_or(SILENCE_FLOOR_DB);
            let target_duck = rule.duck_db.clamp(SILENCE_FLOOR_DB, 0.0);

            if trigger_db > rule.threshold_db {
                state.hold_remaining_s = rule.hold_s.max(0.0);
                if dt > 0.0 {
                    if rule.attack_s <= 1e-6 {
                        state.envelope_db = target_duck;
                    } else {
                        let alpha = (1.0 - (-dt / rule.attack_s).exp()) as f32;
                        state.envelope_db += (target_duck - state.envelope_db) * alpha;
                    }
                }
            } else if dt > 0.0 {
                let mut release_dt = dt;
                if state.hold_remaining_s > 0.0 {
                    if release_dt <= state.hold_remaining_s {
                        state.hold_remaining_s -= release_dt;
                        release_dt = 0.0;
                    } else {
                        release_dt -= state.hold_remaining_s;
                        state.hold_remaining_s = 0.0;
                    }
                }
                if release_dt > 0.0 {
                    if rule.release_s <= 1e-6 {
                        state.envelope_db = 0.0;
                    } else {
                        let alpha = (1.0 - (-release_dt / rule.release_s).exp()) as f32;
                        state.envelope_db += (0.0 - state.envelope_db) * alpha;
                        if state.envelope_db.abs() < 1e-4 {
                            state.envelope_db = 0.0;
                        }
                    }
                }
            }
        }

        self.evaluate()
    }

    /// Evaluate the full bus hierarchy and sends at the current runtime state without advancing time.
    pub fn evaluate(&self) -> EvaluatedMix {
        let overrides = self.sampled_overrides();

        // Combine ducking rules per target bus.
        let mut bus_duck_db: HashMap<String, f32> = HashMap::new();
        for (rule, state) in self.graph.duck_rules.iter().zip(self.duck_states.iter()) {
            let entry = bus_duck_db.entry(rule.target_bus.clone()).or_insert(0.0);
            match self.graph.duck_combine_mode {
                DuckCombineMode::MaxAttenuation => {
                    *entry = entry.min(state.envelope_db);
                }
                DuckCombineMode::Sum => {
                    *entry = (*entry + state.envelope_db).max(SILENCE_FLOOR_DB);
                }
            }
        }

        // Index buses for ancestor traversal.
        let bus_map: HashMap<&str, &MixBusDef> = self
            .graph
            .buses
            .iter()
            .map(|b| (b.id.as_str(), b))
            .collect();

        // Compute solo propagation: if any non-master bus is soloed, audible buses are those
        // on an ancestor/descendant path with a soloed bus (master stays audible).
        let soloed_ids: HashSet<&str> = self
            .graph
            .buses
            .iter()
            .filter(|b| b.id != MASTER_BUS_ID && self.solo.get(&b.id).copied().unwrap_or(false))
            .map(|b| b.id.as_str())
            .collect();
        let any_solo = !soloed_ids.is_empty();

        // Ancestors of soloed buses must also remain audible so soloed children reach master.
        let mut solo_allowed: HashSet<&str> = HashSet::new();
        if any_solo {
            solo_allowed.insert(MASTER_BUS_ID);
            for &sid in &soloed_ids {
                let mut cur = Some(sid);
                let mut guard = 0usize;
                while let Some(id) = cur {
                    if !solo_allowed.insert(id) || guard > self.graph.buses.len() {
                        break;
                    }
                    guard += 1;
                    cur = bus_map.get(id).and_then(|b| b.parent.as_deref());
                }
            }
        }

        // Compute local bus state first.
        let mut local_gain_db: HashMap<&str, f32> = HashMap::new();
        let mut local_muted: HashMap<&str, bool> = HashMap::new();
        let mut local_lpf: HashMap<&str, Option<f32>> = HashMap::new();
        let mut local_duck: HashMap<&str, f32> = HashMap::new();
        let mut local_snap_offset: HashMap<&str, f32> = HashMap::new();

        for bus in &self.graph.buses {
            let ov = overrides.get(&bus.id);
            let snap_off = ov.map(|o| o.gain_db_offset).unwrap_or(0.0);
            let duck = bus_duck_db.get(&bus.id).copied().unwrap_or(0.0);
            let trim = self.user_trim_db.get(&bus.id).copied().unwrap_or(0.0);
            let gain = bus.gain_db + trim + snap_off + duck;
            let is_muted = ov
                .and_then(|o| o.muted)
                .unwrap_or_else(|| self.muted.get(&bus.id).copied().unwrap_or(bus.muted));
            let lpf = ov.and_then(|o| o.lpf_hz).or(bus.lpf_hz);

            local_gain_db.insert(bus.id.as_str(), gain);
            local_muted.insert(bus.id.as_str(), is_muted);
            local_lpf.insert(bus.id.as_str(), lpf);
            local_duck.insert(bus.id.as_str(), duck);
            local_snap_offset.insert(bus.id.as_str(), snap_off);
        }

        // Accumulate hierarchical gain, mute, solo, and LPF up to master.
        let mut evaluated_buses = BTreeMap::new();
        for bus in &self.graph.buses {
            let mut total_gain_db = 0.0f32;
            let mut muted = false;
            let mut min_lpf: Option<f32> = None;
            let mut on_solo_branch = !any_solo || solo_allowed.contains(bus.id.as_str());

            let mut cur = Some(bus.id.as_str());
            let mut visited = HashSet::new();
            while let Some(id) = cur {
                if !visited.insert(id) {
                    break;
                }
                if soloed_ids.contains(id) {
                    on_solo_branch = true;
                }
                total_gain_db += local_gain_db.get(id).copied().unwrap_or(0.0);
                if local_muted.get(id).copied().unwrap_or(false) {
                    muted = true;
                }
                if let Some(hz) = local_lpf.get(id).copied().flatten() {
                    min_lpf = Some(match min_lpf {
                        Some(prev) => prev.min(hz),
                        None => hz,
                    });
                }
                cur = bus_map.get(id).and_then(|b| b.parent.as_deref());
            }

            let audible = !muted && on_solo_branch;
            let effective_gain_linear = if audible {
                db_to_linear(total_gain_db)
            } else {
                0.0
            };

            evaluated_buses.insert(
                bus.id.clone(),
                EvaluatedBus {
                    id: bus.id.clone(),
                    local_gain_db: local_gain_db[bus.id.as_str()],
                    duck_db: local_duck[bus.id.as_str()],
                    snapshot_offset_db: local_snap_offset[bus.id.as_str()],
                    effective_gain_db: if audible {
                        total_gain_db.max(SILENCE_FLOOR_DB)
                    } else {
                        SILENCE_FLOOR_DB
                    },
                    effective_gain_linear,
                    lpf_hz: min_lpf,
                    audible,
                },
            );
        }

        // Evaluate auxiliary sends.
        let mut sends = Vec::new();
        for bus in &self.graph.buses {
            let ov = overrides.get(&bus.id);
            let source_eval = &evaluated_buses[&bus.id];
            for send in &bus.sends {
                let send_off = ov
                    .and_then(|o| o.send_gain_offsets_db.get(&send.target_bus))
                    .copied()
                    .unwrap_or(0.0);
                let send_gain_db = send.gain_db + send_off;
                let target_lin = evaluated_buses
                    .get(&send.target_bus)
                    .map(|t| t.effective_gain_linear)
                    .unwrap_or(0.0);

                let effective_gain_linear = if send.muted || !source_eval.audible {
                    0.0
                } else {
                    let src_tap_lin = match send.tap {
                        SendTap::PreFader => 1.0,
                        SendTap::PostFader => db_to_linear(source_eval.local_gain_db),
                    };
                    src_tap_lin * db_to_linear(send_gain_db) * target_lin
                };

                sends.push(EvaluatedSend {
                    source_bus: bus.id.clone(),
                    target_bus: send.target_bus.clone(),
                    tap: send.tap,
                    send_gain_db,
                    effective_gain_linear,
                });
            }
        }

        let (active_snapshot, snapshot_progress) = match &self.transition {
            Some(tr) => (
                Some(tr.target_id.clone()),
                (tr.elapsed_s / tr.duration_s.max(1e-9)).clamp(0.0, 1.0) as f32,
            ),
            None => (self.active_snapshot.clone(), 1.0),
        };

        EvaluatedMix {
            time_s: self.time_s,
            active_snapshot,
            snapshot_progress,
            buses: evaluated_buses,
            sends,
        }
    }

    fn sampled_overrides(&self) -> BTreeMap<String, InterpBusOverride> {
        let Some(tr) = &self.transition else {
            return self.current_overrides.clone();
        };
        let t = (tr.elapsed_s / tr.duration_s.max(1e-9)).clamp(0.0, 1.0) as f32;
        let mut keys: HashSet<&String> = tr.from.keys().collect();
        keys.extend(tr.to.keys());

        let mut out = BTreeMap::new();
        for key in keys {
            let a = tr.from.get(key);
            let b = tr.to.get(key);
            let gain_a = a.map(|x| x.gain_db_offset).unwrap_or(0.0);
            let gain_b = b.map(|x| x.gain_db_offset).unwrap_or(0.0);
            let gain_db_offset = tr.fade_shape.interpolate(gain_a, gain_b, t);

            // Interpolate LPF cutoff smoothly in log-frequency space when transitioning to/from open (20 kHz).
            let lpf_a = a.and_then(|x| x.lpf_hz);
            let lpf_b = b.and_then(|x| x.lpf_hz);
            let lpf_hz = match (lpf_a, lpf_b) {
                (None, None) => None,
                (Some(fa), Some(fb)) => Some(interp_log_hz(fa, fb, tr.fade_shape.eval_in(t))),
                (None, Some(fb)) => {
                    if t <= 0.0 {
                        None
                    } else {
                        Some(interp_log_hz(20_000.0, fb, tr.fade_shape.eval_in(t)))
                    }
                }
                (Some(fa), None) => {
                    if t >= 1.0 {
                        None
                    } else {
                        Some(interp_log_hz(fa, 20_000.0, tr.fade_shape.eval_in(t)))
                    }
                }
            };

            let muted = if t >= 0.5 {
                b.and_then(|x| x.muted)
            } else {
                a.and_then(|x| x.muted)
            };

            let mut send_keys: HashSet<&String> = HashSet::new();
            if let Some(x) = a {
                send_keys.extend(x.send_gain_offsets_db.keys());
            }
            if let Some(x) = b {
                send_keys.extend(x.send_gain_offsets_db.keys());
            }
            let mut send_gain_offsets_db = BTreeMap::new();
            for sk in send_keys {
                let sa = a
                    .and_then(|x| x.send_gain_offsets_db.get(sk))
                    .copied()
                    .unwrap_or(0.0);
                let sb = b
                    .and_then(|x| x.send_gain_offsets_db.get(sk))
                    .copied()
                    .unwrap_or(0.0);
                send_gain_offsets_db.insert(sk.clone(), tr.fade_shape.interpolate(sa, sb, t));
            }

            out.insert(
                key.clone(),
                InterpBusOverride {
                    gain_db_offset,
                    lpf_hz,
                    muted,
                    send_gain_offsets_db,
                },
            );
        }
        out
    }
}

fn interp_log_hz(from_hz: f32, to_hz: f32, weight: f32) -> f32 {
    let a = from_hz.clamp(20.0, 22_000.0).ln();
    let b = to_hz.clamp(20.0, 22_000.0).ln();
    (a + (b - a) * weight.clamp(0.0, 1.0)).exp()
}
