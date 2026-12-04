//! Animation Editor & Cinematics Sequencer panel for native `aether-studio`.
//!
//! Provides keyframe timeline playback, camera/transform tracks, IK rig toggles,
//! and 52-FACS facial blendshape controls backed by `aether_core::anim_editor`.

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
            status: "Sequencer ready (52 FACS + IK)".to_string(),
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
        self.status = format!(
            "Added {track} keyframe @ {:.2}s ({} total)",
            self.playhead_sec,
            self.keyframes.len()
        );
    }

    pub fn render_panel(&mut self, ui: &mut UiBuilder, bounds: Rect) {
        ui.draw.set_clip(Some(bounds.clip_u32()));
        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            [0.09, 0.095, 0.105, 0.96],
            ui.palette.border,
            1.0,
            0.0,
        );

        let pad = 10.0;
        let mut y = bounds.y + pad;
        ui.label(
            bounds.x + pad,
            y,
            ui.palette.text_primary,
            &format!(
                "Animation & Cinematics Sequencer  |  {:.2}s / {:.1}s  |  {}",
                self.playhead_sec, self.duration_sec, self.status
            ),
        );
        y += 24.0;

        // Transport bar
        let mut tx = bounds.x + pad;
        let transport = [
            ("anim.play", if self.playing { "Pause" } else { "Play" }, self.playing),
            ("anim.stop", "Stop", false),
            ("anim.loop", "Loop", self.looping),
            ("anim.key", "+Key", false),
            ("anim.ik_foot", "FootIK", self.ik_foot_lock),
            ("anim.ik_hand", "HandIK", self.ik_hand_aim),
        ];
        for (id, label, active) in transport {
            let bw = 64.0;
            if tx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(PanelId::Viewport, id, Rect::new(tx, y, bw, 24.0), label, active) {
                match id {
                    "anim.play" => self.playing = !self.playing,
                    "anim.stop" => {
                        self.playing = false;
                        self.playhead_sec = 0.0;
                    }
                    "anim.loop" => self.looping = !self.looping,
                    "anim.key" => self.add_keyframe("Camera", [0.0, 2.0, 6.0]),
                    "anim.ik_foot" => self.ik_foot_lock = !self.ik_foot_lock,
                    "anim.ik_hand" => self.ik_hand_aim = !self.ik_hand_aim,
                    _ => {}
                }
            }
            tx += bw + 4.0;
        }
        y += 32.0;

        // Timeline tracks area
        let tl_h = ((bounds.bottom() - y) * 0.55).clamp(64.0, 180.0);
        let tl = Rect::new(bounds.x + pad, y, (bounds.w - 2.0 * pad).max(40.0), tl_h);
        ui.draw.push_rect(
            [tl.x, tl.y, tl.w, tl.h],
            [0.065, 0.068, 0.075, 1.0],
            ui.palette.border,
            1.0,
            4.0,
        );
        let tracks = ["Root Transform", "Camera Cut", "IK Targets", "52 FACS Rig"];
        let row_h = (tl.h / tracks.len() as f32).max(16.0);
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
            ui.label(tl.x + 8.0, ry + 3.0, ui.palette.text_muted, tname);
        }
        // Keyframe diamonds & playhead line
        let track_x0 = tl.x + 124.0;
        let track_w = (tl.w - 132.0).max(20.0);
        for kf in &self.keyframes {
            let frac = (kf.time_sec / self.duration_sec.max(0.1)).clamp(0.0, 1.0);
            let kx = track_x0 + frac * track_w;
            ui.draw.push_rect(
                [kx - 4.0, tl.y + 6.0, 8.0, 8.0],
                ui.palette.accent_amber,
                ui.palette.text_primary,
                1.0,
                2.0,
            );
        }
        let ph_x = track_x0 + (self.playhead_sec / self.duration_sec.max(0.1)).clamp(0.0, 1.0) * track_w;
        ui.draw.push_rect(
            [ph_x, tl.y, 2.0, tl.h],
            ui.palette.accent_cyan,
            [0.0; 4],
            0.0,
            0.0,
        );
        y += tl_h + 10.0;

        // 52 FACS Facial Blendshape quick controls
        if y + 26.0 <= bounds.bottom() - pad {
            let mut fx = bounds.x + pad;
            for i in 0..self.facs_values.len() {
                let (fname, val) = self.facs_values[i];
                let bw = 96.0;
                if fx + bw > bounds.right() - pad {
                    break;
                }
                if ui.button(
                    PanelId::Viewport,
                    &format!("anim.facs.{fname}"),
                    Rect::new(fx, y, bw, 24.0),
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
}
