//! Audio bus + asset/clip registries for native ToolRuntime (no DAC / no glTF decode).

use crate::catalog::{CLIPS, MATERIALS};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const SOUNDS: &[&str] = &["blip", "thump", "chime"];

#[derive(Debug, Clone)]
pub struct AudioBus {
    pub master: f32,
    pub sfx: f32,
    pub ui: f32,
    pub music: f32,
    pub listener: [f32; 3],
}

impl Default for AudioBus {
    fn default() -> Self {
        Self {
            master: 1.0,
            sfx: 1.0,
            ui: 0.8,
            music: 0.6,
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

#[derive(Debug, Clone)]
pub struct ClipNode {
    pub name: String,
    pub clip: String,
    pub loop_: bool,
    pub speed: f32,
}

#[derive(Debug, Clone)]
pub struct ClipEdge {
    pub from: String,
    pub to: String,
    pub fade: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ClipGraph {
    pub entity_id: i32,
    pub nodes: BTreeMap<String, ClipNode>,
    pub edges: Vec<ClipEdge>,
    pub current: Option<String>,
    pub playing_clip: Option<String>,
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
    }

    pub fn start(&mut self, node_name: &str, available: &[String]) -> bool {
        self.transition(node_name, available)
    }

    pub fn go(&mut self, node_name: &str, force: bool, available: &[String]) -> bool {
        if self.current.is_none() {
            return self.start(node_name, available);
        }
        if self.current.as_deref() == Some(node_name) {
            return true;
        }
        let edge_ok = self
            .edges
            .iter()
            .any(|e| e.from == self.current.as_deref().unwrap_or("") && e.to == node_name);
        if !edge_ok && !force {
            return false;
        }
        self.transition(node_name, available)
    }

    fn transition(&mut self, node_name: &str, available: &[String]) -> bool {
        let Some(node) = self.nodes.get(node_name) else {
            return false;
        };
        if !available.iter().any(|c| c == &node.clip) {
            return false;
        }
        self.playing_clip = Some(node.clip.clone());
        self.current = Some(node_name.to_string());
        true
    }

    pub fn state(&self) -> Value {
        json!({
            "entityId": self.entity_id,
            "current": self.current,
            "nodes": self.nodes.keys().cloned().collect::<Vec<_>>(),
            "edges": self.edges.iter().map(|e| format!("{}->{}", e.from, e.to)).collect::<Vec<_>>(),
            "playing": self.playing_clip,
        })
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
}

impl AssetStore {
    pub fn scrub_id(&mut self, id: i32) {
        self.materials.remove(&id);
        self.anims.remove(&id);
        self.gltf_urls.remove(&id);
        self.gltf_clips.remove(&id);
        self.gltf_playing.remove(&id);
        self.clip_graphs.remove(&id);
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
