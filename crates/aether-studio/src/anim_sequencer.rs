//! Animation Editor & Cinematics Sequencer panel for native `aether-studio`.
//!
//! Docks in the bottom strip of the viewport so the 3D scene remains visible while
//! scrubbing the playhead or dragging keyframe diamonds in real time.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::anim_editor::AnimNotify;

#[derive(Clone, Debug)]
pub struct SequencerKeyframe {
    pub time_sec: f32,
    pub track: &'static str,
    pub value: [f32; 3],
}

pub struct AnimSequencerPanel {
    pub notifies: Vec<AnimNotify>,
    pub playing: bool,
    pub looping: bool,
    pub playhead_sec: f32,
    pub duration_sec: f32,
    pub ik_foot_lock: bool,
    pub ik_hand_aim: bool,
    pub facs_values: [(&'static str, f32); 6],
    pub keyframes: Vec<SequencerKeyframe>,
    pub selected_keyframe: Option<usize>,
    pub dragging_keyframe: Option<usize>,
    pub scrubbing_playhead: bool,
    pub status: String,
}

impl Default for AnimSequencerPanel {
    fn default() -> Self {
        Self {
            notifies: Vec::new(),
            playing: false,
            looping: true,
            playhead_sec: 0.0,
            duration_sec: 5.0,
            ik_foot_lock: true,
            ik_hand_aim: false,
            facs_values: [
                ("Blink", 0.0),
                ("Smile", 0.25),
                ("BrowUp", 0.10),
                ("JawOpen", 0.0),
                ("Squint", 0.05),
                ("Smirk", 0.15),
            ],
            keyframes: vec![
                SequencerKeyframe {
                    time_sec: 0.0,
                    track: "Root",
                    value: [0.0, 0.5, 0.0],
                },
                SequencerKeyframe {
                    time_sec: 2.5,
                    track: "Root",
                    value: [0.0, 1.4, 0.0],
                },
                SequencerKeyframe {
                    time_sec: 5.0,
                    track: "Root",
                    value: [0.0, 0.5, 0.0],
                },
            ],
            selected_keyframe: Some(1),
            dragging_keyframe: None,
            scrubbing_playhead: false,
            status: "Drag timeline or keyframes to scrub".to_string(),
        }
    }
}

impl AnimSequencerPanel {
    pub fn tick(&mut self, dt_sec: f32) {
        if self.playing {
            self.playhead_sec += dt_sec;
            if self.playhead_sec > self.duration_sec {
                if self.looping {
                    self.playhead_sec = 0.0;
                } else {
                    self.playhead_sec = self.duration_sec;
                    self.playing = false;
                }
            }
        }
    }

    pub fn add_keyframe(&mut self, track: &'static str, value: [f32; 3]) {
        self.keyframes.push(SequencerKeyframe {
            time_sec: self.playhead_sec,
            track,
            value,
        });
        self.selected_keyframe = Some(self.keyframes.len() - 1);
        self.status = format!(
            "Added {track} keyframe @ {:.2}s ({} total)",
            self.playhead_sec,
            self.keyframes.len()
        );
    }

    pub fn remove_selected_keyframe(&mut self) -> bool {
        if let Some(idx) = self.selected_keyframe {
            if idx < self.keyframes.len() && self.keyframes.len() > 1 {
                self.keyframes.remove(idx);
                self.selected_keyframe = None;
                self.dragging_keyframe = None;
                self.status = format!("Deleted keyframe ({} left)", self.keyframes.len());
                return true;
            }
        }
        false
    }

    /// Evaluate interpolated Root track Y position at the current `playhead_sec`.
    pub fn evaluate_root_y(&self) -> Option<f32> {
        let mut pts: Vec<(f32, f32)> = self
            .keyframes
            .iter()
            .filter(|k| k.track == "Root")
            .map(|k| (k.time_sec, k.value[1]))
            .collect();
        if pts.is_empty() {
            return None;
        }
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let t = self.playhead_sec;
        if t <= pts[0].0 {
            return Some(pts[0].1);
        }
        for win in pts.windows(2) {
            let (t0, y0) = win[0];
            let (t1, y1) = win[1];
            if t <= t1 {
                let span = (t1 - t0).max(1e-4);
                let alpha = ((t - t0) / span).clamp(0.0, 1.0);
                return Some(y0 + (y1 - y0) * alpha);
            }
        }
        Some(pts[pts.len() - 1].1)
    }

    pub fn render_panel(&mut self, ui: &mut UiBuilder, bounds: Rect) {
        let dock_h = 210.0_f32.min(bounds.h);
        let dock = Rect::new(bounds.x, bounds.bottom() - dock_h, bounds.w, dock_h);
        let mx = ui.input.mouse_x;
        let my = ui.input.mouse_y;
        let left_down = ui.input.left_down;
        let left_clicked = ui.input.left_clicked;

        ui.draw.set_clip(Some(dock.clip_u32()));
        ui.draw.push_rect(
            [dock.x, dock.y, dock.w, dock.h],
            [0.09, 0.095, 0.105, 0.96],
            ui.palette.accent_cyan,
            1.0,
            4.0,
        );

        let pad = 10.0;
        let mut y = dock.y + 8.0;
        ui.label(
            dock.x + pad,
            y,
            ui.palette.text_primary,
            &format!(
                "Sequencer  |  {:.2}s / {:.1}s  |  {}",
                self.playhead_sec, self.duration_sec, self.status
            ),
        );
        y += 22.0;

        // Transport bar
        let mut tx = dock.x + pad;
        let transport = [
            ("anim.play", if self.playing { "Pause" } else { "Play" }, self.playing),
            ("anim.stop", "Stop", false),
            ("anim.loop", "Loop", self.looping),
            ("anim.key", "+Key", false),
            ("anim.delkey", "-Key", false),
            ("anim.ik_foot", "FootIK", self.ik_foot_lock),
            ("anim.ik_hand", "HandIK", self.ik_hand_aim),
        ];
        for (id, label, active) in transport {
            let bw = 60.0;
            if tx + bw > dock.right() - pad {
                break;
            }
            if ui.button(PanelId::Viewport, id, Rect::new(tx, y, bw, 22.0), label, active) {
                match id {
                    "anim.play" => self.playing = !self.playing,
                    "anim.stop" => {
                        self.playing = false;
                        self.playhead_sec = 0.0;
                    }
                    "anim.loop" => self.looping = !self.looping,
                    "anim.key" => {
                        let cur_y = self.evaluate_root_y().unwrap_or(0.9);
                        self.add_keyframe("Root", [0.0, cur_y, 0.0]);
                    }
                    "anim.delkey" => {
                        self.remove_selected_keyframe();
                    }
                    "anim.ik_foot" => self.ik_foot_lock = !self.ik_foot_lock,
                    "anim.ik_hand" => self.ik_hand_aim = !self.ik_hand_aim,
                    _ => {}
                }
            }
            tx += bw + 4.0;
        }
        y += 28.0;

        // Timeline tracks area
        let tl_h = (dock.bottom() - y - 36.0).clamp(56.0, 120.0);
        let tl = Rect::new(dock.x + pad, y, (dock.w - 2.0 * pad).max(40.0), tl_h);
        ui.draw.push_rect(
            [tl.x, tl.y, tl.w, tl.h],
            [0.065, 0.068, 0.075, 1.0],
            ui.palette.border,
            1.0,
            4.0,
        );
        let tracks = ["Root Transform", "Camera Cut", "IK Targets", "52 FACS Rig"];
        let row_h = (tl.h / tracks.len() as f32).max(14.0);
        for (idx, tname) in tracks.iter().enumerate() {
            let ry = tl.y + idx as f32 * row_h;
            ui.draw.push_rect(
                [tl.x + 1.0, ry, tl.w - 2.0, row_h - 1.0],
                if idx % 2 == 0 {
                    [0.085, 0.09, 0.10, 0.85]
                } else {
                    [0.072, 0.076, 0.085, 0.85]
                },
                [0.0; 4],
                0.0,
                0.0,
            );
            ui.label(tl.x + 8.0, ry + 2.0, ui.palette.text_muted, tname);
        }

        let track_x0 = tl.x + 124.0;
        let track_w = (tl.w - 132.0).max(20.0);
        let track_rect = Rect::new(track_x0, tl.y, track_w, tl.h);

        // Handle active keyframe drag or playhead scrub
        if !left_down {
            self.dragging_keyframe = None;
            self.scrubbing_playhead = false;
        } else if let Some(kidx) = self.dragging_keyframe {
            if let Some(kf) = self.keyframes.get_mut(kidx) {
                let frac = ((mx - track_x0) / track_w).clamp(0.0, 1.0);
                kf.time_sec = frac * self.duration_sec;
                self.playhead_sec = kf.time_sec;
                self.status = format!("Moved {} key @ {:.2}s", kf.track, kf.time_sec);
            }
        } else if self.scrubbing_playhead {
            let frac = ((mx - track_x0) / track_w).clamp(0.0, 1.0);
            self.playhead_sec = frac * self.duration_sec;
        }

        // Hit-test & draw keyframe diamonds
        let mut hit_kf = false;
        for (idx, kf) in self.keyframes.iter().enumerate() {
            let frac = (kf.time_sec / self.duration_sec.max(0.1)).clamp(0.0, 1.0);
            let kx = track_x0 + frac * track_w;
            let row_idx = match kf.track {
                "Root" => 0,
                "Camera" => 1,
                "IK" => 2,
                _ => 3,
            };
            let ky = tl.y + row_idx as f32 * row_h + row_h * 0.5;
            let hit_rect = Rect::new(kx - 7.0, ky - 7.0, 14.0, 14.0);
            if left_clicked && hit_rect.contains(mx, my) {
                self.selected_keyframe = Some(idx);
                self.dragging_keyframe = Some(idx);
                self.playing = false;
                hit_kf = true;
            }
            let selected = self.selected_keyframe == Some(idx);
            ui.draw.push_rect(
                [kx - 4.5, ky - 4.5, 9.0, 9.0],
                if selected {
                    ui.palette.accent_cyan
                } else {
                    ui.palette.accent_amber
                },
                ui.palette.text_primary,
                if selected { 1.5 } else { 1.0 },
                2.0,
            );
        }

        if left_clicked && !hit_kf && track_rect.contains(mx, my) {
            self.playing = false;
            self.scrubbing_playhead = true;
            let frac = ((mx - track_x0) / track_w).clamp(0.0, 1.0);
            self.playhead_sec = frac * self.duration_sec;
        }

        // Playhead line
        let ph_x = track_x0
            + (self.playhead_sec / self.duration_sec.max(0.1)).clamp(0.0, 1.0) * track_w;
        ui.draw.push_rect(
            [ph_x, tl.y, 2.0, tl.h],
            ui.palette.accent_cyan,
            [0.0; 4],
            0.0,
            0.0,
        );
        y += tl_h + 6.0;

        // 52 FACS Facial Blendshape quick controls
        if y + 22.0 <= dock.bottom() - 4.0 {
            let mut fx = dock.x + pad;
            for i in 0..self.facs_values.len() {
                let (fname, val) = self.facs_values[i];
                let bw = 92.0;
                if fx + bw > dock.right() - pad {
                    break;
                }
                if ui.button(
                    PanelId::Viewport,
                    &format!("anim.facs.{fname}"),
                    Rect::new(fx, y, bw, 22.0),
                    &format!("{fname}:{val:.1}"),
                    val > 0.01,
                ) {
                    let next = if val >= 0.95 { 0.0 } else { (val + 0.25).min(1.0) };
                    self.facs_values[i].1 = next;
                }
                fx += bw + 4.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiInputState;

    #[test]
    fn sequencer_ticks_loops_and_records_keyframes() {
        let mut seq = AnimSequencerPanel {
            playing: true,
            ..Default::default()
        };
        seq.tick(2.5);
        assert!((seq.playhead_sec - 2.5).abs() < 1e-4);
        seq.add_keyframe("Camera", [1.0, 2.0, 3.0]);
        assert_eq!(seq.keyframes.len(), 4);
        seq.tick(3.0);
        assert_eq!(seq.playhead_sec, 0.0, "looping sequencer wraps to 0");
    }

    #[test]
    fn sequencer_drags_playhead_and_keyframes_and_interpolates_pose() {
        let mut seq = AnimSequencerPanel::default();
        let mut ui = UiBuilder::new(1.0);
        let bounds = Rect::new(0.0, 0.0, 640.0, 400.0);

        // Dock starts at y = 190, timeline starts at y = 190 + 8 + 22 + 28 = 248, track_x0 = 134, track_w = 488
        // Scrub playhead to 50% (t = 2.5s) where Root keyframe Y = 1.4
        ui.begin_frame(UiInputState {
            mouse_x: 134.0 + 244.0,
            mouse_y: 280.0,
            left_down: true,
            left_clicked: true,
            ..Default::default()
        });
        seq.render_panel(&mut ui, bounds);
        assert!(seq.scrubbing_playhead);
        assert!((seq.playhead_sec - 2.5).abs() < 0.15);
        let y_mid = seq.evaluate_root_y().expect("interpolated root Y");
        assert!(y_mid > 1.25, "expected peak Y near 1.4, got {y_mid}");

        // Release, then click and drag keyframe 1 (at t=2.5s, row 0) to 75% (t=3.75s)
        ui.begin_frame(UiInputState::default());
        seq.render_panel(&mut ui, bounds);
        assert!(!seq.scrubbing_playhead);

        let kf1_x = 134.0 + (seq.keyframes[1].time_sec / seq.duration_sec) * 488.0;
        ui.begin_frame(UiInputState {
            mouse_x: kf1_x,
            mouse_y: 248.0 + 14.0,
            left_down: true,
            left_clicked: true,
            ..Default::default()
        });
        seq.render_panel(&mut ui, bounds);
        assert_eq!(seq.dragging_keyframe, Some(1));

        ui.begin_frame(UiInputState {
            mouse_x: 134.0 + 488.0 * 0.75,
            mouse_y: 248.0 + 14.0,
            left_down: true,
            ..Default::default()
        });
        seq.render_panel(&mut ui, bounds);
        assert!((seq.keyframes[1].time_sec - 3.75).abs() < 0.1);
    }
}
