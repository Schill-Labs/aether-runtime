//! Audio bus + asset/clip registries for native ToolRuntime (no DAC / no glTF decode).
//!
//! Agent motion recipes + PoseSeal (not AnimBP): clip graphs, 1D blends, joint
//! tokens, and digests that feed `world_hash` for verify loops.


use crate::catalog::{CLIPS, MATERIALS};
use crate::pose_seal::PoseSkeleton;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const SOUNDS: &[&str] = &["blip", "thump", "chime"];

#[derive(Debug, Clone)]
pub struct AudioBus {
    pub master: f32,
    pub sfx: f32,
    pub ui: f32,
    pub music: f32,
    pub ambience: f32,
    pub listener: [f32; 3],
}

impl Default for AudioBus {
    fn default() -> Self {
        Self {
            master: 1.0,
            sfx: 1.0,
            ui: 0.8,
            music: 0.6,
            ambience: 0.5,
            listener: [0.0, 0.0, 0.0],
        }
    }
}

impl AudioBus {
    pub fn set_gain(&mut self, channel: &str, value: f32) -> Result<(), String> {
        let v = value.clamp(0.0, 1.0);
        match channel {
            "master" => self.master = v,
            "sfx" => self.sfx = v,
            "ui" => self.ui = v,
            "music" => self.music = v,
            "ambience" => self.ambience = v,
            other => return Err(format!("unknown bus channel: {other}")),
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Value {
        json!({
            "master": self.master,
            "sfx": self.sfx,
            "ui": self.ui,
            "music": self.music,
            "ambience": self.ambience,
            "listener": {
                "x": self.listener[0],
                "y": self.listener[1],
                "z": self.listener[2],
            },
        })
    }
}

#[derive(Debug, Clone)]
pub struct AnimState {
    pub clip: String,
    pub speed: f32,
}

/// 1D blend between two clips driven by a named param (agent-set, not a visual tree).
#[derive(Debug, Clone)]
pub struct ClipBlend {
    pub a: String,
    pub b: String,
    pub param: String,
}

#[derive(Debug, Clone)]
pub struct ClipNode {
    pub name: String,
    pub clip: String,
    pub loop_: bool,
    pub speed: f32,
    pub blend: Option<ClipBlend>,
}

#[derive(Debug, Clone)]
pub struct ClipEdge {
    pub from: String,
    pub to: String,
    pub fade: f32,
    pub when_param: Option<String>,
    pub when_gte: Option<f32>,
    pub when_lte: Option<f32>,
}

impl ClipEdge {
    pub fn gate_ok(&self, params: &BTreeMap<String, f32>) -> bool {
        let Some(ref p) = self.when_param else {
            return true;
        };
        let v = params.get(p).copied().unwrap_or(0.0);
        if let Some(gte) = self.when_gte {
            if v < gte {
                return false;
            }
        }
        if let Some(lte) = self.when_lte {
            if v > lte {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClipGraph {
    pub entity_id: i32,
    pub nodes: BTreeMap<String, ClipNode>,
    pub edges: Vec<ClipEdge>,
    pub current: Option<String>,
    pub playing_clip: Option<String>,
    pub playing_b: Option<String>,
    pub blend_weight: f32,
    pub params: BTreeMap<String, f32>,
    pub last_fade: f32,
}

impl ClipGraph {
    pub fn define(&mut self, nodes: Vec<ClipNode>, edges: Vec<ClipEdge>) {
        self.nodes.clear();
        for n in nodes {
            self.nodes.insert(n.name.clone(), n);
        }
        self.edges = edges;
        self.current = None;
        self.playing_clip = None;
        self.playing_b = None;
        self.blend_weight = 0.0;
        self.params.clear();
        self.last_fade = 0.0;
    }

    pub fn set_param(&mut self, name: &str, value: f32) {
        let v = value.clamp(0.0, 1.0);
        self.params.insert(name.to_string(), v);
        self.sync_blend_from_params();
    }

    pub fn set_params(&mut self, pairs: &[(String, f32)]) {
        for (k, v) in pairs {
            self.params.insert(k.clone(), v.clamp(0.0, 1.0));
        }
        self.sync_blend_from_params();
    }

    fn sync_blend_from_params(&mut self) {
        let Some(cur) = self.current.clone() else {
            return;
        };
        let Some(node) = self.nodes.get(&cur) else {
            return;
        };
        if let Some(ref b) = node.blend {
            self.blend_weight = self.params.get(&b.param).copied().unwrap_or(0.0);
            self.playing_clip = Some(b.a.clone());
            self.playing_b = Some(b.b.clone());
        }
    }

    pub fn start(&mut self, node_name: &str, available: &[String]) -> bool {
        self.transition(node_name, available, 0.0)
    }

    pub fn go(&mut self, node_name: &str, force: bool, available: &[String]) -> bool {
        self.play_node(node_name, force, None, available)
    }

    pub fn play_node(
        &mut self,
        node_name: &str,
        force: bool,
        fade: Option<f32>,
        available: &[String],
    ) -> bool {
        if self.current.is_none() {
            return self.transition(node_name, available, fade.unwrap_or(0.0));
        }
        if self.current.as_deref() == Some(node_name) {
            if let Some(f) = fade {
                self.last_fade = f;
            }
            return true;
        }
        let edge = self.edges.iter().find(|e| {
            e.from == self.current.as_deref().unwrap_or("") && e.to == node_name
        });
        if edge.is_none() && !force {
            return false;
        }
        if let Some(e) = edge {
            if !force && !e.gate_ok(&self.params) {
                return false;
            }
        }
        let fade_v = fade
            .or_else(|| edge.map(|e| e.fade))
            .unwrap_or(0.25);
        self.transition(node_name, available, fade_v)
    }

    /// Play a raw clip name (outside or through graph). Updates playing state for hash.
    pub fn play_clip(&mut self, clip: &str, fade: f32, available: &[String]) -> bool {
        if !available.iter().any(|c| c == clip) {
            return false;
        }
        self.playing_clip = Some(clip.to_string());
        self.playing_b = None;
        self.blend_weight = 0.0;
        self.last_fade = fade;
        // If a node owns this clip as primary, mark current.
        if let Some((name, _)) = self.nodes.iter().find(|(_, n)| n.clip == clip) {
            self.current = Some(name.clone());
        }
        true
    }

    fn transition(&mut self, node_name: &str, available: &[String], fade: f32) -> bool {
        let Some(node) = self.nodes.get(node_name).cloned() else {
            return false;
        };
        if let Some(ref b) = node.blend {
            if !available.iter().any(|c| c == &b.a) || !available.iter().any(|c| c == &b.b) {
                return false;
            }
            self.blend_weight = self.params.get(&b.param).copied().unwrap_or(0.0);
            self.playing_clip = Some(b.a.clone());
            self.playing_b = Some(b.b.clone());
        } else {
            if !available.iter().any(|c| c == &node.clip) {
                return false;
            }
            self.playing_clip = Some(node.clip.clone());
            self.playing_b = None;
            self.blend_weight = 0.0;
        }
        self.current = Some(node_name.to_string());
        self.last_fade = fade;
        true
    }

    pub fn state(&self) -> Value {
        let blend_param = self.current.as_ref().and_then(|c| {
            self.nodes
                .get(c)
                .and_then(|n| n.blend.as_ref().map(|b| b.param.clone()))
        });
        json!({
            "entityId": self.entity_id,
            "current": self.current,
            "nodes": self.nodes.keys().cloned().collect::<Vec<_>>(),
            "edges": self.edges.iter().map(|e| format!("{}->{}", e.from, e.to)).collect::<Vec<_>>(),
            "playing": self.playing_clip,
            "playing_b": self.playing_b,
            "blend": self.blend_weight,
            "blend_param": blend_param,
            "params": self.params,
            "fade": self.last_fade,
        })
    }

    /// Compact digest for world_hash (stable key order).
    pub fn digest(&self) -> String {
        let mut parts = Vec::new();
        parts.push(format!("{}", self.entity_id));
        parts.push(self.current.clone().unwrap_or_else(|| "-".into()));
        parts.push(self.playing_clip.clone().unwrap_or_else(|| "-".into()));
        if let Some(ref b) = self.playing_b {
            parts.push(format!("b={b}"));
            parts.push(format!("w={:.2}", self.blend_weight));
        }
        for (k, v) in &self.params {
            parts.push(format!("{k}={v:.2}"));
        }
        parts.join(":")
    }
}

#[derive(Debug, Default)]
pub struct AssetStore {
    pub audio: AudioBus,
    pub materials: BTreeMap<i32, String>,
    pub anims: BTreeMap<i32, AnimState>,
    pub gltf_urls: BTreeMap<i32, String>,
    pub gltf_clips: BTreeMap<i32, Vec<String>>,
    pub gltf_playing: BTreeMap<i32, String>,
    pub clip_graphs: BTreeMap<i32, ClipGraph>,
    pub poses: BTreeMap<i32, PoseSkeleton>,
}

impl AssetStore {
    pub fn scrub_id(&mut self, id: i32) {
        self.materials.remove(&id);
        self.anims.remove(&id);
        self.gltf_urls.remove(&id);
        self.gltf_clips.remove(&id);
        self.gltf_playing.remove(&id);
        self.clip_graphs.remove(&id);
        self.poses.remove(&id);
    }

    pub fn scrub_ids(&mut self, ids: &[i32]) {
        for id in ids {
            self.scrub_id(*id);
        }
    }

    pub fn clear_all(&mut self) {
        self.materials.clear();
        self.anims.clear();
        self.gltf_urls.clear();
        self.gltf_clips.clear();
        self.gltf_playing.clear();
        self.clip_graphs.clear();
        self.poses.clear();
    }

    /// Sorted motion digests for hash feed (empty → no hash contribution).
    pub fn motion_digest(&self) -> String {
        let mut lines: Vec<String> = self
            .clip_graphs
            .values()
            .map(|g| g.digest())
            .collect();
        for (id, clip) in &self.gltf_playing {
            if !self.clip_graphs.contains_key(id) {
                lines.push(format!("{id}:play:{clip}"));
            }
        }
        for (id, a) in &self.anims {
            lines.push(format!("{id}:anim:{}:{:.2}", a.clip, a.speed));
        }
        for sk in self.poses.values() {
            lines.push(sk.motion_line());
        }
        lines.sort();
        lines.join("|")
    }
}

pub fn known_sound(name: &str) -> bool {
    SOUNDS.contains(&name)
}

pub fn known_material(name: &str) -> bool {
    MATERIALS.contains(&name)
}

pub fn known_anim_clip(name: &str) -> bool {
    CLIPS.contains(&name)
}

pub fn valid_gltf_url(url: &str) -> bool {
    url.starts_with("stub://")
        || url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with('/')
}

/// `stub://idle,walk` → placeholder clip names for native agent loops (no decoder).
pub fn clips_for_url(url: &str) -> Vec<String> {
    if let Some(rest) = url.strip_prefix("stub://") {
        return rest
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    Vec::new()
}
