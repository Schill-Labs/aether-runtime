//! `aether.levelbrief.v1`.

use aether_diag::codes::LVL_PARSE;
use aether_diag::Diagnostic;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BRIEF_SCHEMA: &str = "aether.levelbrief.v1";

#[derive(Clone, Debug, PartialEq)]
pub enum BriefError {
    Usage(String),
    Invalid(Vec<Diagnostic>),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LevelBrief {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default = "default_snap")]
    pub snap: f32,
    #[serde(default)]
    pub pillars: Vec<String>,
    #[serde(default)]
    pub player_fantasy: String,
    #[serde(default)]
    pub metrics: PlayerMetrics,
    #[serde(default)]
    pub spaces: Vec<Space>,
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub beats: Vec<Beat>,
    #[serde(default)]
    pub sightlines: Sightlines,
    #[serde(default)]
    pub cover_density: f32,
    #[serde(default)]
    pub cover_spacing: CoverSpacing,
    #[serde(default)]
    pub paths: Paths,
    #[serde(default)]
    pub landmarks: Vec<Marker>,
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    #[serde(default)]
    pub objectives: Vec<Marker>,
    #[serde(default)]
    pub time_to_traverse: TimeTarget,
    /// When true, the generator drops a chest-high slab on each player/enemy sightline.
    #[serde(default = "default_true")]
    pub block_spawn_los: bool,
}

fn default_seed() -> u64 {
    1
}
fn default_snap() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlayerMetrics {
    #[serde(default)]
    pub capsule_height: f32,
    #[serde(default)]
    pub capsule_radius: f32,
    #[serde(default)]
    pub jump_height: f32,
    #[serde(default)]
    pub jump_distance: f32,
    #[serde(default)]
    pub walk_speed: f32,
    #[serde(default)]
    pub sprint_speed: f32,
    #[serde(default)]
    pub step_height: f32,
    #[serde(default)]
    pub max_slope_deg: f32,
    #[serde(default)]
    pub crouch_height: f32,
}

impl Default for PlayerMetrics {
    fn default() -> Self {
        Self {
            capsule_height: 0.0,
            capsule_radius: 0.0,
            jump_height: 0.0,
            jump_distance: 0.0,
            walk_speed: 0.0,
            sprint_speed: 0.0,
            step_height: 0.0,
            max_slope_deg: 0.0,
            crouch_height: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpaceKind {
    Arena,
    Corridor,
    Hub,
    Vertical,
    Choke,
}

impl SpaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arena => "arena",
            Self::Corridor => "corridor",
            Self::Hub => "hub",
            Self::Vertical => "vertical",
            Self::Choke => "choke",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Space {
    #[serde(default)]
    pub id: String,
    #[serde(default = "default_kind")]
    pub kind: SpaceKind,
    #[serde(default)]
    pub size: [f32; 3],
    /// Floor height in meters. Unset rooms inherit a height from layout.
    #[serde(default)]
    pub floor: Option<f32>,
    #[serde(default)]
    pub crouch: bool,
}

fn default_kind() -> SpaceKind {
    SpaceKind::Arena
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    #[default]
    Door,
    Stairs,
    Ramp,
    Jump,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::Stairs => "stairs",
            Self::Ramp => "ramp",
            Self::Jump => "jump",
        }
    }

    pub fn stacks(self) -> bool {
        matches!(self, Self::Stairs | Self::Ramp)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Connection {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub kind: LinkKind,
    /// Unset widths and heights are derived from the capsule.
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Beat {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub space: String,
    #[serde(default)]
    pub intensity: f32,
    #[serde(default)]
    pub encounter: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Sightlines {
    #[serde(default = "default_sight")]
    pub max_m: f32,
}

impl Default for Sightlines {
    fn default() -> Self {
        Self {
            max_m: default_sight(),
        }
    }
}

fn default_sight() -> f32 {
    40.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CoverSpacing {
    #[serde(default = "default_cover_min")]
    pub min: f32,
    #[serde(default = "default_cover_max")]
    pub max: f32,
}

impl Default for CoverSpacing {
    fn default() -> Self {
        Self {
            min: default_cover_min(),
            max: default_cover_max(),
        }
    }
}

fn default_cover_min() -> f32 {
    1.25
}
fn default_cover_max() -> f32 {
    18.0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Paths {
    #[serde(default)]
    pub critical: Vec<String>,
    #[serde(default)]
    pub optional: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Marker {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub space: String,
    /// Normalized interior position, `[u, v]` in 0..1. Unset uses a role default.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Spawn {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub space: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub at: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TravelSpeed {
    #[default]
    Walk,
    Sprint,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TimeTarget {
    #[serde(default)]
    pub critical_s: f32,
    #[serde(default)]
    pub min_s: Option<f32>,
    #[serde(default)]
    pub speed: TravelSpeed,
}

impl Default for TimeTarget {
    fn default() -> Self {
        Self {
            critical_s: 0.0,
            min_s: None,
            speed: TravelSpeed::Walk,
        }
    }
}

pub fn brief_from_str(text: &str) -> Result<LevelBrief, BriefError> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| BriefError::Usage(format!("brief json: {e}")))?;
    brief_from_value(&value)
}

pub fn brief_from_value(value: &Value) -> Result<LevelBrief, BriefError> {
    let brief: LevelBrief = serde_json::from_value(value.clone())
        .map_err(|e| BriefError::Usage(format!("brief json: {e}")))?;
    let diags = lint(&brief);
    if diags.is_empty() {
        Ok(brief)
    } else {
        Err(BriefError::Invalid(diags))
    }
}

fn lint(brief: &LevelBrief) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut bad = |msg: String| out.push(Diagnostic::new(&LVL_PARSE, msg));
    if brief.schema != BRIEF_SCHEMA {
        bad(format!(
            "schema must be {BRIEF_SCHEMA}, got '{}'",
            brief.schema
        ));
    }
    if brief.name.trim().is_empty() {
        bad("name is empty".into());
    }
    if brief.pillars.is_empty() || brief.pillars.iter().all(|p| p.trim().is_empty()) {
        bad("pillars need at least one line".into());
    }
    if brief.player_fantasy.trim().is_empty() {
        bad("player_fantasy is empty".into());
    }
    if !(brief.snap.is_finite() && brief.snap >= 0.0) {
        bad("snap must be a non-negative finite number".into());
    }
    let m = &brief.metrics;
    for (label, v) in [
        ("capsule_height", m.capsule_height),
        ("capsule_radius", m.capsule_radius),
        ("jump_height", m.jump_height),
        ("jump_distance", m.jump_distance),
        ("walk_speed", m.walk_speed),
        ("sprint_speed", m.sprint_speed),
        ("step_height", m.step_height),
        ("crouch_height", m.crouch_height),
    ] {
        if !(v.is_finite() && v > 0.0) {
            bad(format!("metrics.{label} must be finite and > 0"));
        }
    }
    if !(m.max_slope_deg.is_finite() && m.max_slope_deg > 0.0 && m.max_slope_deg < 89.0) {
        bad("metrics.max_slope_deg must be between 0 and 89".into());
    }
    if m.crouch_height > m.capsule_height && m.capsule_height > 0.0 {
        bad("metrics.crouch_height cannot exceed capsule_height".into());
    }
    if !(brief.cover_density.is_finite() && (0.0..=1.0).contains(&brief.cover_density)) {
        bad("cover_density must be between 0 and 1".into());
    }
    if !(brief.cover_spacing.min.is_finite()
        && brief.cover_spacing.max.is_finite()
        && brief.cover_spacing.min > 0.0
        && brief.cover_spacing.max >= brief.cover_spacing.min)
    {
        bad("cover_spacing min/max must be finite and max >= min > 0".into());
    }
    if !(brief.sightlines.max_m.is_finite() && brief.sightlines.max_m > 0.0) {
        bad("sightlines.max_m must be finite and > 0".into());
    }
    if !(brief.time_to_traverse.critical_s.is_finite() && brief.time_to_traverse.critical_s > 0.0) {
        bad("time_to_traverse.critical_s must be finite and > 0".into());
    }
    if let Some(min_s) = brief.time_to_traverse.min_s {
        if !(min_s.is_finite() && min_s >= 0.0) {
            bad("time_to_traverse.min_s must be finite and >= 0".into());
        }
    }
    if brief.spaces.is_empty() {
        bad("spaces is empty".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for space in &brief.spaces {
        if !id_ok(&space.id) {
            bad(format!(
                "space id '{}' must be 1-64 ascii letters, digits, or _",
                space.id
            ));
        } else if !seen.insert(space.id.as_str()) {
            bad(format!("duplicate space id '{}'", space.id));
        }
        if space.size.iter().any(|v| !(v.is_finite() && *v > 0.05)) {
            bad(format!(
                "space '{}' size must be finite and > 0.05 m",
                space.id
            ));
        }
        if let Some(y) = space.floor {
            if !y.is_finite() {
                bad(format!("space '{}' floor is not finite", space.id));
            }
        }
    }
    let known = |id: &str| brief.spaces.iter().any(|s| s.id == id);
    for conn in &brief.connections {
        if !known(&conn.from) || !known(&conn.to) {
            bad(format!(
                "connection {}→{} references an unknown space",
                conn.from, conn.to
            ));
        }
        if conn.from == conn.to {
            bad(format!("connection '{}' loops", conn.from));
        }
        for (label, v) in [("width", conn.width), ("height", conn.height)] {
            if let Some(v) = v {
                if !(v.is_finite() && v > 0.0) {
                    bad(format!(
                        "connection {}→{} {label} must be finite and > 0",
                        conn.from, conn.to
                    ));
                }
            }
        }
    }
    if brief.paths.critical.is_empty() {
        bad("paths.critical is empty".into());
    }
    for id in brief
        .paths
        .critical
        .iter()
        .chain(brief.paths.optional.iter().flatten())
    {
        if !known(id) {
            bad(format!("path references unknown space '{id}'"));
        }
    }
    if !brief.spawns.iter().any(|s| s.role == "player") {
        bad("spawns need a role \"player\"".into());
    }
    for spawn in &brief.spawns {
        if !id_ok(&spawn.id) {
            bad(format!("spawn id '{}' is not a stable id", spawn.id));
        }
        if !known(&spawn.space) {
            bad(format!("spawn '{}' space is unknown", spawn.id));
        }
        if spawn.role.trim().is_empty() {
            bad(format!("spawn '{}' role is empty", spawn.id));
        }
        check_at(&spawn.at, &spawn.id, &mut bad);
    }
    if brief.objectives.is_empty() {
        bad("objectives is empty".into());
    }
    for marker in brief.objectives.iter().chain(brief.landmarks.iter()) {
        if !id_ok(&marker.id) {
            bad(format!("marker id '{}' is not a stable id", marker.id));
        }
        if !known(&marker.space) {
            bad(format!("marker '{}' space is unknown", marker.id));
        }
        check_at(&marker.at, &marker.id, &mut bad);
    }
    for beat in &brief.beats {
        if !id_ok(&beat.id) {
            bad(format!("beat id '{}' is not a stable id", beat.id));
        }
        if !known(&beat.space) {
            bad(format!("beat '{}' space is unknown", beat.id));
        }
        if !(beat.intensity.is_finite() && (0.0..=1.0).contains(&beat.intensity)) {
            bad(format!(
                "beat '{}' intensity must be between 0 and 1",
                beat.id
            ));
        }
    }
    out
}

fn check_at(at: &Option<[f32; 2]>, id: &str, bad: &mut impl FnMut(String)) {
    if let Some([u, v]) = at {
        if !u.is_finite() || !v.is_finite() || !(0.0..=1.0).contains(u) || !(0.0..=1.0).contains(v)
        {
            bad(format!("'{id}' at must be finite and inside 0..1"));
        }
    }
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
