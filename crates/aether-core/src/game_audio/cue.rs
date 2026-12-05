//! Sound cues (authored trees of clips with random / sequence / layer / modulate / delay nodes) and
//! the [`AudioProject`] asset that bundles the bus layout, cues, parameter bindings, music states,
//! soundscapes, procedural graphs and concurrency groups. Everything serialises to JSON so the
//! studio's sound editor and the shipped player read the same file.

use super::bus::BusGraphDesc;
use super::clip::AudioError;
use super::mixer::ConcurrencyRule;
use super::modulation::BindingDesc;
use super::soundscape::Soundscape;
use super::spatial::AttenuationProfile;
use super::{GameAudioRuntime, PlayRequest, StemSpec};
use crate::metasounds::MetaSoundGraph;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CueChild {
    pub node: CueNode,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueNode {
    /// Play one clip.
    Clip { clip: String },
    /// Pick one child by weight; `no_repeat` avoids the previous pick.
    Random { children: Vec<CueChild>, no_repeat: bool },
    /// Each trigger plays the next child in order, wrapping around.
    Sequence { children: Vec<CueNode> },
    /// Play every child together (layers).
    Mix { children: Vec<CueNode> },
    /// Randomise volume (dB) and pitch (ratio) within the ranges for the child.
    Modulator { child: Box<CueNode>, volume_db: (f32, f32), pitch: (f32, f32) },
    /// Start the child `seconds` after the trigger (sample-accurate on the audio timeline).
    Delay { child: Box<CueNode>, seconds: f32 },
    /// Make the child loop until stopped.
    Loop { child: Box<CueNode> },
    /// Run a named procedural graph from the project.
    MetaSound { graph: String },
}

impl CueNode {
    /// Every clip name the node can play (for validation, packaging and the editor).
    pub fn clip_names(&self, out: &mut Vec<String>) {
        match self {
            Self::Clip { clip } => out.push(clip.clone()),
            Self::Random { children, .. } => children.iter().for_each(|c| c.node.clip_names(out)),
            Self::Sequence { children } | Self::Mix { children } => children.iter().for_each(|c| c.clip_names(out)),
            Self::Modulator { child, .. } | Self::Delay { child, .. } | Self::Loop { child } => child.clip_names(out),
            Self::MetaSound { .. } => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupRule {
    PreventNew,
    StopOldest,
    StopQuietest,
    StopFarthest,
    StopLowestPriority,
}

impl From<GroupRule> for ConcurrencyRule {
    fn from(r: GroupRule) -> Self {
        match r {
            GroupRule::PreventNew => Self::PreventNew,
            GroupRule::StopOldest => Self::StopOldest,
            GroupRule::StopQuietest => Self::StopQuietest,
            GroupRule::StopFarthest => Self::StopFarthest,
            GroupRule::StopLowestPriority => Self::StopLowestPriority,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConcurrencyDesc {
    pub group: u16,
    pub max: u16,
    pub rule: GroupRule,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundCue {
    pub name: String,
    pub root: CueNode,
    pub bus: String,
    pub priority: u8,
    /// Concurrency group (0 = none).
    pub group: u16,
    pub tag: u16,
    pub volume_db: f32,
    pub pitch: f32,
    pub spatial: bool,
    pub attenuation: AttenuationProfile,
    pub base_db_spl: f32,
}

impl SoundCue {
    pub fn new(name: &str, root: CueNode) -> Self {
        Self {
            name: name.to_string(),
            root,
            bus: "sfx".into(),
            priority: 5,
            group: 0,
            tag: 0,
            volume_db: 0.0,
            pitch: 1.0,
            spatial: true,
            attenuation: AttenuationProfile::new(1.5, 60.0),
            base_db_spl: 80.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicStateDesc {
    pub index: u16,
    pub name: String,
    pub stems: Vec<StemSpec>,
}

/// Everything the audio engine needs from content, in one JSON document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioProject {
    pub version: u32,
    pub buses: BusGraphDesc,
    pub cues: Vec<SoundCue>,
    pub bindings: Vec<BindingDesc>,
    pub music_states: Vec<MusicStateDesc>,
    pub soundscapes: Vec<Soundscape>,
    pub graphs: Vec<MetaSoundGraph>,
    pub concurrency: Vec<ConcurrencyDesc>,
}

impl Default for AudioProject {
    fn default() -> Self {
        Self {
            version: 1,
            buses: BusGraphDesc::default_game_graph(),
            cues: Vec::new(),
            bindings: Vec::new(),
            music_states: Vec::new(),
            soundscapes: Vec::new(),
            graphs: Vec::new(),
            concurrency: Vec::new(),
        }
    }
}

impl AudioProject {
    pub fn to_json(&self) -> Result<String, AudioError> {
        serde_json::to_string_pretty(self).map_err(|e| AudioError::InvalidGraph(e.to_string()))
    }

    pub fn from_json(s: &str) -> Result<Self, AudioError> {
        serde_json::from_str(s).map_err(|e| AudioError::InvalidGraph(format!("audio project: {e}")))
    }

    /// Clips the project references that are not in `have` (used before packaging and on load).
    pub fn missing_clips(&self, have: &dyn Fn(&str) -> bool) -> Vec<String> {
        let mut names = Vec::new();
        for c in &self.cues {
            c.root.clip_names(&mut names);
        }
        for m in &self.music_states {
            names.extend(m.stems.iter().map(|s| s.clip.clone()));
        }
        for s in &self.soundscapes {
            names.extend(s.referenced_clips());
        }
        names.sort();
        names.dedup();
        names.retain(|n| !have(n));
        names
    }
}

// ---------------------------------------------------------------------------------------------
// Cue evaluation
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum PlannedSource {
    Clip(String),
    Graph(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedVoice {
    pub source: PlannedSource,
    pub volume_db: f32,
    pub pitch: f32,
    pub delay_s: f32,
    pub looping: bool,
}

/// Per-cue memory between triggers (sequence position, last random pick, RNG state).
#[derive(Clone, Debug, Default)]
pub struct CueState {
    rng: u32,
    positions: HashMap<String, usize>,
    last_pick: HashMap<String, usize>,
}

impl CueState {
    pub fn new(seed: u32) -> Self {
        Self { rng: seed.max(1), ..Self::default() }
    }

    fn unit(&mut self) -> f32 {
        // xorshift32: deterministic across platforms
        let mut x = self.rng.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }
}

#[derive(Clone, Copy)]
struct Ctx {
    volume_db: f32,
    pitch: f32,
    delay_s: f32,
    looping: bool,
}

fn plan_node(node: &CueNode, path: &str, st: &mut CueState, ctx: Ctx, out: &mut Vec<PlannedVoice>) {
    match node {
        CueNode::Clip { clip } => out.push(PlannedVoice {
            source: PlannedSource::Clip(clip.clone()),
            volume_db: ctx.volume_db,
            pitch: ctx.pitch,
            delay_s: ctx.delay_s,
            looping: ctx.looping,
        }),
        CueNode::MetaSound { graph } => out.push(PlannedVoice {
            source: PlannedSource::Graph(graph.clone()),
            volume_db: ctx.volume_db,
            pitch: ctx.pitch,
            delay_s: ctx.delay_s,
            looping: ctx.looping,
        }),
        CueNode::Random { children, no_repeat } => {
            let total: f32 = children.iter().map(|c| c.weight.max(0.0)).sum();
            if children.is_empty() || total <= 0.0 {
                return;
            }
            let last = st.last_pick.get(path).copied();
            let mut pick = 0usize;
            for attempt in 0..8 {
                let mut r = st.unit() * total;
                pick = children.len() - 1;
                for (i, c) in children.iter().enumerate() {
                    r -= c.weight.max(0.0);
                    if r <= 0.0 {
                        pick = i;
                        break;
                    }
                }
                if !*no_repeat || children.len() < 2 || Some(pick) != last || attempt == 7 {
                    break;
                }
            }
            if *no_repeat && children.len() > 1 && Some(pick) == last {
                pick = (pick + 1) % children.len();
            }
            st.last_pick.insert(path.to_string(), pick);
            plan_node(&children[pick].node, &format!("{path}.{pick}"), st, ctx, out);
        }
        CueNode::Sequence { children } => {
            if children.is_empty() {
                return;
            }
            let pos = st.positions.entry(path.to_string()).or_insert(0);
            let i = *pos % children.len();
            *pos = (i + 1) % children.len();
            plan_node(&children[i], &format!("{path}.{i}"), st, ctx, out);
        }
        CueNode::Mix { children } => {
            for (i, c) in children.iter().enumerate() {
                plan_node(c, &format!("{path}.{i}"), st, ctx, out);
            }
        }
        CueNode::Modulator { child, volume_db, pitch } => {
            let v = volume_db.0 + (volume_db.1 - volume_db.0) * st.unit();
            let p = pitch.0 + (pitch.1 - pitch.0) * st.unit();
            let c = Ctx { volume_db: ctx.volume_db + v, pitch: ctx.pitch * p.max(0.05), ..ctx };
            plan_node(child, &format!("{path}.m"), st, c, out);
        }
        CueNode::Delay { child, seconds } => {
            let c = Ctx { delay_s: ctx.delay_s + seconds.max(0.0), ..ctx };
            plan_node(child, &format!("{path}.d"), st, c, out);
        }
        CueNode::Loop { child } => {
            let c = Ctx { looping: true, ..ctx };
            plan_node(child, &format!("{path}.l"), st, c, out);
        }
    }
}

/// Resolve one trigger of `cue` to the voices it starts.
pub fn plan_cue(cue: &SoundCue, st: &mut CueState) -> Vec<PlannedVoice> {
    let mut out = Vec::new();
    plan_node(
        &cue.root,
        "r",
        st,
        Ctx { volume_db: cue.volume_db, pitch: cue.pitch, delay_s: 0.0, looping: false },
        &mut out,
    );
    out
}

fn seed_for(name: &str) -> u32 {
    let mut h = 2166136261u32;
    for b in name.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    h.max(1)
}

// ---------------------------------------------------------------------------------------------
// Runtime integration
// ---------------------------------------------------------------------------------------------

impl GameAudioRuntime {
    /// Register (or replace) a cue.
    pub fn define_cue(&mut self, cue: SoundCue) {
        self.cue_state.insert(cue.name.clone(), CueState::new(seed_for(&cue.name)));
        self.cues.insert(cue.name.clone(), cue);
    }

    pub fn cue_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.cues.keys().cloned().collect();
        v.sort();
        v
    }

    /// Trigger a cue. `position` places spatial cues in the world (None = 2D). Returns the ids of
    /// the voices started; unknown clips and graphs are reported errors.
    pub fn play_cue(&mut self, name: &str, position: Option<[f32; 3]>) -> Result<Vec<u32>, AudioError> {
        let cue = self.cues.get(name).cloned().ok_or_else(|| AudioError::UnknownCue(name.to_string()))?;
        let st = self.cue_state.entry(name.to_string()).or_insert_with(|| CueState::new(seed_for(name)));
        let planned = plan_cue(&cue, st);
        let now = self.handle.shared.frames_rendered.load(std::sync::atomic::Ordering::Relaxed);
        let rate = self.mixer_rate as f64;
        let mut ids = Vec::with_capacity(planned.len());
        let mut first_err = None;
        for p in planned {
            let start = if p.delay_s > 0.0 {
                super::mixer::Quantize::AtFrame(now + (f64::from(p.delay_s) * rate) as u64 + 256)
            } else {
                super::mixer::Quantize::Immediate
            };
            let spatial = cue.spatial && position.is_some();
            let req = PlayRequest {
                clip: match &p.source {
                    PlannedSource::Clip(c) => c.clone(),
                    PlannedSource::Graph(g) => g.clone(),
                },
                bus: cue.bus.clone(),
                priority: cue.priority,
                group: cue.group,
                tag: cue.tag,
                looping: p.looping,
                volume_db: p.volume_db,
                pitch: p.pitch,
                spatial,
                position: position.unwrap_or([0.0; 3]),
                profile: cue.attenuation,
                start,
                base_db_spl: cue.base_db_spl,
                ..PlayRequest::default()
            };
            let res = match &p.source {
                PlannedSource::Clip(_) => self.play(req),
                PlannedSource::Graph(g) => match self.graphs.get(g).cloned() {
                    Some(graph) => self.play_metasound(&graph, req),
                    None => Err(AudioError::InvalidGraph(format!("cue '{name}' references unknown procedural graph '{g}'"))),
                },
            };
            match res {
                Ok(id) => ids.push(id),
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        match (ids.is_empty(), first_err) {
            (true, Some(e)) => {
                self.record_error(e.clone());
                Err(e)
            }
            _ => Ok(ids),
        }
    }

    /// Install a whole project: bus graph, cues, graphs, bindings, music states, soundscapes and
    /// concurrency groups. Clips must already be imported; missing ones are returned.
    pub fn apply_project(&mut self, project: &AudioProject) -> Result<Vec<String>, AudioError> {
        self.set_bus_graph(project.buses.clone())?;
        self.graphs = project.graphs.iter().map(|g| (g.name.clone(), g.clone())).collect();
        self.cues.clear();
        self.cue_state.clear();
        for c in &project.cues {
            self.define_cue(c.clone());
        }
        self.clear_bindings();
        for b in &project.bindings {
            self.add_binding(b.clone())?;
        }
        for c in &project.concurrency {
            self.set_concurrency(c.group, c.max, c.rule.into());
        }
        let missing = project.missing_clips(&|n| self.clips.get(n).is_some());
        for m in &project.music_states {
            if m.stems.iter().all(|s| self.clips.get(&s.clip).is_some()) {
                self.define_music_state(m.index, &m.stems)?;
            }
        }
        self.soundscape_set_all(project.soundscapes.clone());
        self.project = project.clone();
        for m in &missing {
            self.record_error(AudioError::UnknownClip(m.clone()));
        }
        Ok(missing)
    }

    /// The project last applied (the sound editor edits a clone and re-applies it).
    pub fn project(&self) -> &AudioProject {
        &self.project
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(n: &str) -> CueNode {
        CueNode::Clip { clip: n.into() }
    }

    #[test]
    fn random_never_repeats_when_asked_and_follows_weights() {
        let cue = SoundCue::new(
            "steps",
            CueNode::Random {
                children: vec![
                    CueChild { node: clip("a"), weight: 1.0 },
                    CueChild { node: clip("b"), weight: 1.0 },
                    CueChild { node: clip("c"), weight: 1.0 },
                ],
                no_repeat: true,
            },
        );
        let mut st = CueState::new(7);
        let mut last = String::new();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..60 {
            let p = plan_cue(&cue, &mut st);
            let PlannedSource::Clip(n) = &p[0].source else { panic!() };
            assert_ne!(*n, last, "no_repeat violated");
            last = n.clone();
            seen.insert(n.clone());
        }
        assert_eq!(seen.len(), 3);

        let weighted = SoundCue::new(
            "w",
            CueNode::Random {
                children: vec![CueChild { node: clip("rare"), weight: 1.0 }, CueChild { node: clip("common"), weight: 9.0 }],
                no_repeat: false,
            },
        );
        let mut st = CueState::new(99);
        let common = (0..2000)
            .filter(|_| matches!(&plan_cue(&weighted, &mut st)[0].source, PlannedSource::Clip(n) if n == "common"))
            .count();
        assert!((1700..1900).contains(&common), "weight 9:1 gave {common}/2000");
    }

    #[test]
    fn sequence_cycles_mix_layers_and_delay_and_modulator_compose() {
        let seq = SoundCue::new("s", CueNode::Sequence { children: vec![clip("1"), clip("2"), clip("3")] });
        let mut st = CueState::new(1);
        let names: Vec<String> = (0..5)
            .map(|_| match &plan_cue(&seq, &mut st)[0].source {
                PlannedSource::Clip(n) => n.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(names, ["1", "2", "3", "1", "2"]);

        let layered = SoundCue::new(
            "l",
            CueNode::Mix {
                children: vec![
                    clip("body"),
                    CueNode::Delay { child: Box::new(CueNode::Modulator { child: Box::new(clip("tail")), volume_db: (-6.0, -6.0), pitch: (0.5, 0.5) }), seconds: 0.25 },
                ],
            },
        );
        let mut st = CueState::new(1);
        let p = plan_cue(&layered, &mut st);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].delay_s, 0.0);
        assert!((p[1].delay_s - 0.25).abs() < 1e-6 && (p[1].volume_db + 6.0).abs() < 1e-6 && (p[1].pitch - 0.5).abs() < 1e-6);
    }

    #[test]
    fn project_round_trips_through_json_and_reports_missing_clips() {
        let mut p = AudioProject::default();
        p.cues.push(SoundCue::new("boom", CueNode::Loop { child: Box::new(clip("explosion")) }));
        p.music_states.push(MusicStateDesc {
            index: 0,
            name: "calm".into(),
            stems: vec![StemSpec { clip: "pad".into(), bus: "music".into(), gain_db: 0.0, min_intensity: 0.0, fade_width: 0.2 }],
        });
        let json = p.to_json().unwrap();
        let back = AudioProject::from_json(&json).unwrap();
        assert_eq!(back, p);
        let missing = back.missing_clips(&|n| n == "pad");
        assert_eq!(missing, vec!["explosion".to_string()]);
        assert!(AudioProject::from_json("{").is_err());
    }
}
