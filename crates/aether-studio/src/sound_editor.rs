//! Sound editor panel: author sound cues (random / sequence / layer / modulate / delay trees),
//! edit procedural (MetaSound) graphs on a node canvas, watch the bus mixer with live meters, and
//! audition everything through the very same mixer the player ships. The panel edits an
//! [`AudioProject`] (one JSON document) and re-applies it to its private audition runtime.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::game_audio::clip::{AudioError, ClipData};
use aether_core::game_audio::cue::{AudioProject, CueChild, CueNode, SoundCue};
use aether_core::game_audio::{AudioDebugReport, GameAudioRuntime, PlayRequest};
use aether_core::metasounds::{
    BiquadMode, MetaSoundEdge, MetaSoundGraph, MetaSoundNode, MetaSoundNodeKind, OscWaveform,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoundEditorTab {
    #[default]
    Cues,
    Graph,
    Mixer,
    Debug,
}

impl SoundEditorTab {
    pub const ALL: [Self; 4] = [Self::Cues, Self::Graph, Self::Mixer, Self::Debug];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cues => "Cues",
            Self::Graph => "Graph",
            Self::Mixer => "Mixer",
            Self::Debug => "Debug",
        }
    }
}

/// Result of the last audition, drawn as a waveform.
#[derive(Clone, Debug, Default)]
pub struct AuditionResult {
    pub peak_db: f32,
    pub rms_db: f32,
    /// Min/max envelope of the mono mix, 128 columns.
    pub envelope: Vec<(f32, f32)>,
}

pub struct SoundEditor {
    pub tab: SoundEditorTab,
    pub project: AudioProject,
    pub runtime: GameAudioRuntime,
    pub selected_cue: usize,
    pub selected_graph: usize,
    pub selected_node: Option<u32>,
    pub connect_from: Option<u32>,
    pub status: String,
    pub last_audition: Option<AuditionResult>,
    next_node_id: u32,
    next_cue: u32,
}

impl Default for SoundEditor {
    fn default() -> Self {
        Self::new()
    }
}

fn tone(freq: f32, sr: u32, secs: f32) -> Vec<f32> {
    let n = (sr as f32 * secs) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            (std::f32::consts::TAU * freq * t).sin() * (1.0 - i as f32 / n as f32) * 0.5
        })
        .collect()
}

impl SoundEditor {
    pub fn new() -> Self {
        let mut runtime = GameAudioRuntime::new(48_000);
        // Built-in demo clips so a fresh project can be auditioned before any file is imported.
        runtime.register_clip(ClipData::from_mono("demo_low", tone(220.0, 48_000, 0.4), 48_000));
        runtime.register_clip(ClipData::from_mono("demo_high", tone(660.0, 48_000, 0.4), 48_000));
        let mut project = AudioProject::default();
        project.cues.push(SoundCue::new(
            "demo_blip",
            CueNode::Random {
                children: vec![
                    CueChild { node: CueNode::Clip { clip: "demo_low".into() }, weight: 1.0 },
                    CueChild { node: CueNode::Clip { clip: "demo_high".into() }, weight: 1.0 },
                ],
                no_repeat: true,
            },
        ));
        project.graphs.push(MetaSoundGraph::preset_sci_fi_laser());
        let mut ed = Self {
            tab: SoundEditorTab::Cues,
            project,
            runtime,
            selected_cue: 0,
            selected_graph: 0,
            selected_node: None,
            connect_from: None,
            status: "Sound editor ready".into(),
            last_audition: None,
            next_node_id: 1000,
            next_cue: 1,
        };
        ed.apply();
        ed
    }

    /// Push the edited project into the audition runtime.
    pub fn apply(&mut self) {
        match self.runtime.apply_project(&self.project) {
            Ok(missing) if missing.is_empty() => {}
            Ok(missing) => self.status = format!("Missing clips: {}", missing.join(", ")),
            Err(e) => self.status = format!("Project rejected: {e}"),
        }
    }

    pub fn import_clip(&mut self, name: &str, bytes: &[u8], ext: Option<&str>) -> Result<(), AudioError> {
        self.runtime.import_clip(name, bytes, ext)?;
        self.status = format!("Imported clip '{name}'");
        Ok(())
    }

    pub fn load_json(&mut self, json: &str) -> Result<(), AudioError> {
        self.project = AudioProject::from_json(json)?;
        self.selected_cue = 0;
        self.selected_graph = 0;
        self.selected_node = None;
        self.apply();
        Ok(())
    }

    pub fn to_json(&self) -> Result<String, AudioError> {
        self.project.to_json()
    }

    // ---- cue editing --------------------------------------------------------------------------

    pub fn add_cue(&mut self) -> usize {
        let name = format!("cue_{}", self.next_cue);
        self.next_cue += 1;
        self.project.cues.push(SoundCue::new(&name, CueNode::Mix { children: Vec::new() }));
        self.selected_cue = self.project.cues.len() - 1;
        self.apply();
        self.selected_cue
    }

    pub fn remove_cue(&mut self) {
        if self.selected_cue < self.project.cues.len() {
            self.project.cues.remove(self.selected_cue);
            self.selected_cue = self.selected_cue.saturating_sub(1);
            self.apply();
        }
    }

    /// Append a node of `kind` ("clip", "random", "sequence", "mix", "loop", "delay", "modulator")
    /// to the root of the selected cue (the root becomes a Mix when it is a single clip).
    pub fn add_cue_node(&mut self, kind: &str, clip: &str) {
        let Some(cue) = self.project.cues.get_mut(self.selected_cue) else { return };
        let node = match kind {
            "clip" => CueNode::Clip { clip: clip.to_string() },
            "random" => CueNode::Random { children: vec![CueChild { node: CueNode::Clip { clip: clip.to_string() }, weight: 1.0 }], no_repeat: true },
            "sequence" => CueNode::Sequence { children: vec![CueNode::Clip { clip: clip.to_string() }] },
            "loop" => CueNode::Loop { child: Box::new(CueNode::Clip { clip: clip.to_string() }) },
            "delay" => CueNode::Delay { child: Box::new(CueNode::Clip { clip: clip.to_string() }), seconds: 0.25 },
            "modulator" => CueNode::Modulator {
                child: Box::new(CueNode::Clip { clip: clip.to_string() }),
                volume_db: (-3.0, 0.0),
                pitch: (0.95, 1.05),
            },
            _ => return,
        };
        match &mut cue.root {
            CueNode::Mix { children } => children.push(node),
            other => {
                let old = std::mem::replace(other, CueNode::Mix { children: Vec::new() });
                if let CueNode::Mix { children } = other {
                    children.push(old);
                    children.push(node);
                }
            }
        }
        self.apply();
    }

    /// Trigger the selected cue and render `seconds` of the master output offline.
    pub fn audition_cue(&mut self, seconds: f32) -> Result<AuditionResult, AudioError> {
        let name = self.project.cues.get(self.selected_cue).map(|c| c.name.clone()).ok_or_else(|| AudioError::UnknownCue("(none selected)".into()))?;
        self.runtime.play_cue(&name, None)?;
        let r = self.render_envelope(seconds);
        self.last_audition = Some(r.clone());
        self.status = format!("Auditioned '{name}': peak {:.1} dBFS, RMS {:.1} dBFS", r.peak_db, r.rms_db);
        Ok(r)
    }

    fn render_envelope(&mut self, seconds: f32) -> AuditionResult {
        let frames = (self.runtime.mixer_sample_rate() as f32 * seconds.max(0.05)) as usize;
        let pcm = self.runtime.mix_stereo(frames);
        let peak = pcm.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
        let cols = 128usize;
        let per = (frames / cols).max(1);
        let envelope = (0..cols)
            .map(|c| {
                let seg = &pcm[(c * per * 2).min(pcm.len())..((c + 1) * per * 2).min(pcm.len())];
                seg.iter().fold((0.0f32, 0.0f32), |(lo, hi), &s| (lo.min(s), hi.max(s)))
            })
            .collect();
        AuditionResult { peak_db: 20.0 * peak.max(1e-9).log10(), rms_db: 20.0 * rms.max(1e-9).log10(), envelope }
    }

    // ---- graph editing ------------------------------------------------------------------------

    pub fn graph(&self) -> Option<&MetaSoundGraph> {
        self.project.graphs.get(self.selected_graph)
    }

    pub fn add_graph_node(&mut self, kind: &str) -> Option<u32> {
        let id = self.next_node_id;
        let n = {
            let g = self.project.graphs.get(self.selected_graph)?;
            g.nodes.len() as f32
        };
        let (name, k) = match kind {
            "osc" => ("Oscillator", MetaSoundNodeKind::Oscillator { waveform: OscWaveform::Sine, freq_hz: 440.0, gain: 0.5 }),
            "filter" => ("Filter", MetaSoundNodeKind::BiquadFilter { mode: BiquadMode::LowPass, cutoff_hz: 2_000.0, q: 0.7 }),
            "gain" => ("Gain", MetaSoundNodeKind::Gain { db: -6.0 }),
            "delay" => ("Delay", MetaSoundNodeKind::Delay { time_ms: 250.0, feedback: 0.35, mix: 0.3 }),
            "reverb" => ("Reverb", MetaSoundNodeKind::SchroederReverb { room_size: 0.6, damping: 0.4, wet: 0.3 }),
            "wave" => ("Wave Player", MetaSoundNodeKind::WavePlayer { clip: "demo_low".into(), gain: 1.0, pitch: 1.0, looping: false }),
            "pan" => ("Pan", MetaSoundNodeKind::Pan { pan: 0.0 }),
            "mix" => ("Mix", MetaSoundNodeKind::Mix),
            "output" => ("Output", MetaSoundNodeKind::Output),
            _ => return None,
        };
        self.next_node_id += 1;
        let g = self.project.graphs.get_mut(self.selected_graph)?;
        g.nodes.push(MetaSoundNode { id, name: name.into(), kind: k, ui_pos: [20.0 + (n % 4.0) * 130.0, 20.0 + (n / 4.0).floor() * 70.0] });
        self.selected_node = Some(id);
        self.apply();
        Some(id)
    }

    /// Connect `from -> to`; refuses edges that would make the graph cyclic.
    pub fn connect(&mut self, from: u32, to: u32) -> Result<(), String> {
        let g = self.project.graphs.get_mut(self.selected_graph).ok_or("no graph selected")?;
        if from == to {
            return Err("a node cannot connect to itself".into());
        }
        if g.edges.iter().any(|e| e.from == from && e.to == to) {
            return Ok(());
        }
        g.edges.push(MetaSoundEdge { from, to });
        if let Err(e) = g.topological_order() {
            g.edges.pop();
            return Err(e);
        }
        self.apply();
        Ok(())
    }

    pub fn delete_selected_node(&mut self) {
        let Some(id) = self.selected_node.take() else { return };
        if let Some(g) = self.project.graphs.get_mut(self.selected_graph) {
            g.nodes.retain(|n| n.id != id);
            g.edges.retain(|e| e.from != id && e.to != id);
        }
        self.apply();
    }

    /// Compile and render the selected graph (the same program the player runs).
    pub fn audition_graph(&mut self, seconds: f32) -> Result<AuditionResult, String> {
        let g = self.graph().ok_or("no graph")?.clone();
        let buf = g.render_stereo_with(48_000, seconds, &self.runtime.clips).map_err(|e| e.to_string())?;
        let frames = buf.left.len();
        let cols = 128usize;
        let per = (frames / cols).max(1);
        let envelope = (0..cols)
            .map(|c| {
                let a = (c * per).min(frames);
                let b = ((c + 1) * per).min(frames);
                buf.left[a..b].iter().fold((0.0f32, 0.0f32), |(lo, hi), &s| (lo.min(s), hi.max(s)))
            })
            .collect();
        let r = AuditionResult { peak_db: buf.peak_db, rms_db: buf.rms_db, envelope };
        self.status = format!("Rendered '{}': peak {:.1} dBFS, RMS {:.1} dBFS", g.name, r.peak_db, r.rms_db);
        self.last_audition = Some(r.clone());
        Ok(r)
    }

    pub fn debug_report(&self) -> AudioDebugReport {
        self.runtime.debug_report()
    }

    // ---- rendering ----------------------------------------------------------------------------

    /// Draw the panel inside `bounds`. Returns true when the project changed.
    pub fn render_panel(&mut self, ui: &mut UiBuilder, bounds: Rect) -> bool {
        if bounds.w < 160.0 || bounds.h < 110.0 {
            return false;
        }
        let mut changed = false;
        ui.draw.push_rect([bounds.x, bounds.y, bounds.w, bounds.h], [0.085, 0.092, 0.112, 0.95], ui.palette.border, 1.0, 6.0);
        let pad = 8.0;
        let max_x = bounds.right() - pad;
        let mut tx = bounds.x + pad;
        let ty = bounds.y + 6.0;
        for tab in SoundEditorTab::ALL {
            let w = 58.0;
            if tx + w > max_x {
                break;
            }
            if ui.button(PanelId::Viewport, &format!("sound.tab.{}", tab.label()), Rect::new(tx, ty, w, 22.0), tab.label(), self.tab == tab) {
                self.tab = tab;
            }
            tx += w + 4.0;
        }
        let top = ty + 30.0;
        let area = Rect::new(bounds.x + pad, top, bounds.w - 2.0 * pad, (bounds.bottom() - top - 22.0).max(10.0));
        match self.tab {
            SoundEditorTab::Cues => changed |= self.draw_cues(ui, area),
            SoundEditorTab::Graph => changed |= self.draw_graph(ui, area),
            SoundEditorTab::Mixer => self.draw_mixer(ui, area),
            SoundEditorTab::Debug => self.draw_debug(ui, area),
        }
        ui.label(bounds.x + pad, bounds.bottom() - 18.0, ui.palette.text_muted, &self.status);
        changed
    }

    fn draw_waveform(&self, ui: &mut UiBuilder, r: Rect) {
        ui.draw.push_rect([r.x, r.y, r.w, r.h], [0.05, 0.055, 0.07, 1.0], ui.palette.border, 1.0, 3.0);
        if let Some(a) = &self.last_audition {
            let cols = a.envelope.len().max(1) as f32;
            let mid = r.y + r.h * 0.5;
            for (i, (lo, hi)) in a.envelope.iter().enumerate() {
                let x = r.x + 2.0 + (r.w - 4.0) * i as f32 / cols;
                let top = mid - hi.clamp(-1.0, 1.0) * r.h * 0.48;
                let bot = mid - lo.clamp(-1.0, 1.0) * r.h * 0.48;
                ui.draw.push_rect([x, top, ((r.w - 4.0) / cols).max(1.0), (bot - top).max(1.0)], ui.palette.accent_cyan, ui.palette.accent_cyan, 0.0, 0.0);
            }
        }
    }

    fn draw_cues(&mut self, ui: &mut UiBuilder, area: Rect) -> bool {
        let mut changed = false;
        let list_w = 120.0f32.min(area.w * 0.35);
        for (i, c) in self.project.cues.iter().enumerate() {
            let row = Rect::new(area.x, area.y + i as f32 * 24.0, list_w, 22.0);
            if row.bottom() > area.bottom() - 52.0 {
                break;
            }
            if ui.button(PanelId::Viewport, &format!("sound.cue.{i}"), row, &c.name, self.selected_cue == i) {
                self.selected_cue = i;
            }
        }
        let by = area.bottom() - 46.0;
        if ui.button(PanelId::Viewport, "sound.cue.add", Rect::new(area.x, by, 56.0, 22.0), "+ Cue", false) {
            self.add_cue();
            changed = true;
        }
        if ui.button(PanelId::Viewport, "sound.cue.del", Rect::new(area.x + 60.0, by, 56.0, 22.0), "Delete", false) {
            self.remove_cue();
            changed = true;
        }
        let fx = area.x + list_w + 12.0;
        let fw = (area.right() - fx).max(40.0);
        if let Some(cue) = self.project.cues.get(self.selected_cue).cloned() {
            ui.label(fx, area.y, ui.palette.text_primary, &format!("{}  bus={} prio={} group={}", cue.name, cue.bus, cue.priority, cue.group));
            let mut lines = Vec::new();
            describe_node(&cue.root, 0, &mut lines);
            for (i, l) in lines.iter().take(8).enumerate() {
                ui.label(fx, area.y + 20.0 + i as f32 * 14.0, ui.palette.text_muted, l);
            }
            let mut bx = fx;
            for (kind, label) in [("clip", "+Clip"), ("random", "+Rand"), ("sequence", "+Seq"), ("loop", "+Loop"), ("delay", "+Delay"), ("modulator", "+Mod")] {
                if bx + 54.0 > fx + fw {
                    break;
                }
                if ui.button(PanelId::Viewport, &format!("sound.cue.add.{kind}"), Rect::new(bx, area.y + 134.0, 52.0, 20.0), label, false) {
                    let clip = self.runtime.clips.names().first().cloned().unwrap_or_default();
                    self.add_cue_node(kind, &clip);
                    changed = true;
                }
                bx += 56.0;
            }
            if ui.button(PanelId::Viewport, "sound.cue.audition", Rect::new(fx, area.y + 160.0, 80.0, 22.0), "Audition", true) {
                if let Err(e) = self.audition_cue(1.0) {
                    self.status = format!("Audition failed: {e}");
                }
            }
            let wf = Rect::new(fx, area.y + 188.0, fw, (area.bottom() - area.y - 190.0).clamp(20.0, 70.0));
            self.draw_waveform(ui, wf);
        }
        changed
    }

    fn draw_graph(&mut self, ui: &mut UiBuilder, area: Rect) -> bool {
        let mut changed = false;
        let mut bx = area.x;
        for (kind, label) in [("osc", "Osc"), ("filter", "Filter"), ("gain", "Gain"), ("delay", "Delay"), ("reverb", "Verb"), ("wave", "Wave"), ("pan", "Pan"), ("mix", "Mix"), ("output", "Out")] {
            if bx + 46.0 > area.right() {
                break;
            }
            if ui.button(PanelId::Viewport, &format!("sound.graph.add.{kind}"), Rect::new(bx, area.y, 44.0, 20.0), label, false) {
                self.add_graph_node(kind);
                changed = true;
            }
            bx += 46.0;
        }
        let canvas = Rect::new(area.x, area.y + 26.0, area.w, (area.h - 54.0).max(20.0));
        ui.draw.push_rect([canvas.x, canvas.y, canvas.w, canvas.h], [0.06, 0.065, 0.08, 1.0], ui.palette.border, 1.0, 3.0);
        if let Some(g) = self.project.graphs.get(self.selected_graph).cloned() {
            // Authored positions can be negative, overlapping or off the canvas. Use them (shifted so the
            // top-left node is inside) when they fit without overlap; otherwise lay the nodes out on a grid.
            let (min_x, min_y) = g.nodes.iter().fold((f32::MAX, f32::MAX), |m, n| (m.0.min(n.ui_pos[0]), m.1.min(n.ui_pos[1])));
            let shifted: Vec<(f32, f32)> = g.nodes.iter().map(|n| (canvas.x + 8.0 + n.ui_pos[0] - min_x, canvas.y + 8.0 + n.ui_pos[1] - min_y)).collect();
            let fits = shifted.iter().all(|&(x, y)| x + 100.0 <= canvas.right() && y + 28.0 <= canvas.bottom())
                && shifted.iter().enumerate().all(|(i, a)| {
                    shifted.iter().skip(i + 1).all(|b| (a.0 - b.0).abs() >= 104.0 || (a.1 - b.1).abs() >= 32.0)
                });
            let cols = (((canvas.w - 8.0) / 108.0).floor() as usize).max(1);
            let slots: Vec<(f32, f32)> = if fits {
                shifted
            } else {
                (0..g.nodes.len()).map(|k| (canvas.x + 8.0 + (k % cols) as f32 * 108.0, canvas.y + 8.0 + (k / cols) as f32 * 36.0)).collect()
            };
            let pos = |id: u32| g.nodes.iter().position(|n| n.id == id).map(|k| slots[k]);
            for e in &g.edges {
                if let (Some((x1, y1)), Some((x2, y2))) = (pos(e.from), pos(e.to)) {
                    let (sx, sy, ex, ey) = (x1 + 100.0, y1 + 14.0, x2, y2 + 14.0);
                    let mid = (sx + ex) * 0.5;
                    ui.draw.push_rect([sx.min(mid), sy - 1.0, (mid - sx).abs().max(1.0), 2.0], ui.palette.accent_amber, ui.palette.accent_amber, 0.0, 0.0);
                    ui.draw.push_rect([mid - 1.0, sy.min(ey), 2.0, (ey - sy).abs().max(1.0)], ui.palette.accent_amber, ui.palette.accent_amber, 0.0, 0.0);
                    ui.draw.push_rect([mid.min(ex), ey - 1.0, (ex - mid).abs().max(1.0), 2.0], ui.palette.accent_amber, ui.palette.accent_amber, 0.0, 0.0);
                }
            }
            for (n, &(nx, ny)) in g.nodes.iter().zip(slots.iter()) {
                let r = Rect::new(nx, ny, 100.0, 28.0);
                if r.right() > canvas.right() || r.bottom() > canvas.bottom() {
                    continue;
                }
                let sel = self.selected_node == Some(n.id);
                if ui.button(PanelId::Viewport, &format!("sound.node.{}", n.id), r, &n.name, sel) {
                    if let Some(from) = self.connect_from.take() {
                        match self.connect(from, n.id) {
                            Ok(()) => changed = true,
                            Err(e) => self.status = format!("Connect refused: {e}"),
                        }
                    }
                    self.selected_node = Some(n.id);
                }
            }
        }
        let by = canvas.bottom() + 4.0;
        if ui.button(PanelId::Viewport, "sound.graph.connect", Rect::new(area.x, by, 70.0, 20.0), "Connect", self.connect_from.is_some()) {
            self.connect_from = self.selected_node;
        }
        if ui.button(PanelId::Viewport, "sound.graph.delete", Rect::new(area.x + 74.0, by, 60.0, 20.0), "Delete", false) {
            self.delete_selected_node();
            changed = true;
        }
        if ui.button(PanelId::Viewport, "sound.graph.render", Rect::new(area.x + 138.0, by, 70.0, 20.0), "Render", true) {
            if let Err(e) = self.audition_graph(1.0) {
                self.status = format!("Render failed: {e}");
            }
        }
        changed
    }

    fn draw_mixer(&mut self, ui: &mut UiBuilder, area: Rect) {
        let report = self.runtime.bus_report();
        let n = report.len().max(1) as f32;
        let w = ((area.w - 4.0) / n).clamp(30.0, 64.0);
        for (i, b) in report.iter().enumerate() {
            let x = area.x + i as f32 * (w + 4.0);
            if x + w > area.right() {
                break;
            }
            let h = (area.h - 40.0).max(20.0);
            ui.draw.push_rect([x, area.y, w, h], [0.05, 0.055, 0.07, 1.0], ui.palette.border, 1.0, 3.0);
            let level = ((b.peak.max(1e-6)).log10() * 20.0 + 60.0).clamp(0.0, 60.0) / 60.0;
            let bar_h = (h - 4.0) * level;
            ui.draw.push_rect([x + 3.0, area.y + h - 2.0 - bar_h, w * 0.5 - 4.0, bar_h.max(1.0)], ui.palette.accent_cyan, ui.palette.accent_cyan, 0.0, 0.0);
            let rms = ((b.rms.max(1e-6)).log10() * 20.0 + 60.0).clamp(0.0, 60.0) / 60.0;
            let rms_h = (h - 4.0) * rms;
            ui.draw.push_rect([x + w * 0.5, area.y + h - 2.0 - rms_h, w * 0.5 - 3.0, rms_h.max(1.0)], ui.palette.accent_amber, ui.palette.accent_amber, 0.0, 0.0);
            ui.label(x, area.y + h + 4.0, ui.palette.text_muted, &b.name.chars().take(6).collect::<String>());
        }
    }

    fn draw_debug(&mut self, ui: &mut UiBuilder, area: Rect) {
        let r = self.runtime.debug_report();
        let lines = [
            format!("voices {} (real {} / virtual {})", r.active_voices, r.real_voices, r.virtual_voices),
            format!("callback mean {:.1} us, max {:.1} us", r.mean_callback_us, r.max_callback_us),
            format!("clips {}  stream underruns {}", r.clips_loaded, r.stream_underruns),
            format!("params {}", r.params.iter().map(|(n, v)| format!("{n}={v:.2}")).collect::<Vec<_>>().join(" ")),
            format!("errors {}", if r.errors.is_empty() { "none".to_string() } else { r.errors.join("; ") }),
        ];
        for (i, l) in lines.iter().enumerate() {
            ui.label(area.x, area.y + i as f32 * 16.0, ui.palette.text_primary, l);
        }
    }
}

fn describe_node(n: &CueNode, depth: usize, out: &mut Vec<String>) {
    let pad = "  ".repeat(depth);
    match n {
        CueNode::Clip { clip } => out.push(format!("{pad}clip {clip}")),
        CueNode::MetaSound { graph } => out.push(format!("{pad}graph {graph}")),
        CueNode::Random { children, no_repeat } => {
            out.push(format!("{pad}random{}", if *no_repeat { " (no repeat)" } else { "" }));
            children.iter().for_each(|c| describe_node(&c.node, depth + 1, out));
        }
        CueNode::Sequence { children } => {
            out.push(format!("{pad}sequence"));
            children.iter().for_each(|c| describe_node(c, depth + 1, out));
        }
        CueNode::Mix { children } => {
            out.push(format!("{pad}mix"));
            children.iter().for_each(|c| describe_node(c, depth + 1, out));
        }
        CueNode::Modulator { child, volume_db, pitch } => {
            out.push(format!("{pad}modulate vol {:.1}..{:.1} dB pitch {:.2}..{:.2}", volume_db.0, volume_db.1, pitch.0, pitch.1));
            describe_node(child, depth + 1, out);
        }
        CueNode::Delay { child, seconds } => {
            out.push(format!("{pad}delay {seconds:.2}s"));
            describe_node(child, depth + 1, out);
        }
        CueNode::Loop { child } => {
            out.push(format!("{pad}loop"));
            describe_node(child, depth + 1, out);
        }
    }
}

#[allow(dead_code)]
fn _keep_play_request_in_scope() -> PlayRequest {
    PlayRequest::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiInputState;

    #[test]
    fn a_cue_built_in_the_editor_is_audible_and_survives_a_json_round_trip() {
        let mut ed = SoundEditor::new();
        let r = ed.audition_cue(0.6).unwrap();
        assert!(r.peak_db > -40.0, "demo cue is audible: {:?}", r.peak_db);
        assert_eq!(r.envelope.len(), 128);

        ed.add_cue();
        ed.add_cue_node("clip", "demo_high");
        ed.add_cue_node("delay", "demo_low");
        let r2 = ed.audition_cue(0.8).unwrap();
        assert!(r2.peak_db > -40.0);

        let json = ed.to_json().unwrap();
        let mut fresh = SoundEditor::new();
        fresh.load_json(&json).unwrap();
        assert_eq!(fresh.project, ed.project);
        assert!(fresh.load_json("not json").is_err());
    }

    #[test]
    fn graph_editing_adds_nodes_refuses_cycles_and_renders_what_the_player_plays() {
        let mut ed = SoundEditor::new();
        ed.project.graphs.clear();
        ed.project.graphs.push(MetaSoundGraph { name: "edited".into(), ..Default::default() });
        let osc = ed.add_graph_node("osc").unwrap();
        let gain = ed.add_graph_node("gain").unwrap();
        let out = ed.add_graph_node("output").unwrap();
        ed.connect(osc, gain).unwrap();
        ed.connect(gain, out).unwrap();
        assert!(ed.connect(out, osc).is_err(), "a cycle is refused");
        assert_eq!(ed.graph().unwrap().edges.len(), 2, "the refused edge was rolled back");
        let r = ed.audition_graph(0.5).unwrap();
        assert!(r.peak_db > -30.0 && r.peak_db < 0.5, "{}", r.peak_db);
        ed.selected_node = Some(gain);
        ed.delete_selected_node();
        assert_eq!(ed.graph().unwrap().nodes.len(), 2);
        assert_eq!(ed.graph().unwrap().edges.len(), 0);
    }

    #[test]
    fn every_tab_draws_and_its_hit_regions_are_valid() {
        let mut ed = SoundEditor::new();
        ed.audition_cue(0.3).unwrap();
        for tab in SoundEditorTab::ALL {
            ed.tab = tab;
            let mut ui = UiBuilder::new(1.0);
            ui.begin_frame(UiInputState::default());
            ed.render_panel(&mut ui, Rect::new(0.0, 0.0, 620.0, 360.0));
            assert!(!ui.hit_regions.is_empty(), "{tab:?} drew controls");
            ui.validate_hit_regions().unwrap();
        }
    }

    #[test]
    fn missing_clips_are_reported_in_the_status_not_hidden() {
        let mut ed = SoundEditor::new();
        ed.add_cue();
        ed.add_cue_node("clip", "no_such_clip");
        assert!(ed.status.contains("no_such_clip"), "{}", ed.status);
        assert!(ed.audition_cue(0.2).is_err());
    }
}
