//! Sequencer and cinematic camera evaluation for AetherEngine.
//!
//! Provides physical cinema lens math, Catmull-Rom / cubic Hermite camera
//! keyframe interpolation, multi-camera cut tracks, audio/VFX/FACS cue
//! evaluation, and ready-to-use sequence presets.

use serde::{Deserialize, Serialize};

/// Physical cinema camera lens configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CineLensConfig {
    /// Lens focal length in millimeters (e.g., 35.0, 50.0, 85.0).
    pub focal_length_mm: f32,
    /// Aperture f-number (e.g., 1.4, 2.8, 5.6).
    pub f_stop: f32,
    /// Focus plane distance in meters.
    pub focus_distance_m: f32,
    /// Horizontal sensor gate width in millimeters (36.0 for full-frame 35mm).
    pub sensor_width_mm: f32,
}

impl Default for CineLensConfig {
    fn default() -> Self {
        Self {
            focal_length_mm: 50.0,
            f_stop: 2.8,
            focus_distance_m: 5.0,
            sensor_width_mm: 36.0,
        }
    }
}

impl CineLensConfig {
    /// Computes vertical field of view in degrees for the given width/height aspect ratio.
    pub fn compute_fovy_deg(&self, aspect: f32) -> f32 {
        let safe_aspect = aspect.max(1e-4);
        let safe_focal = self.focal_length_mm.max(1e-3);
        let sensor_height_mm = self.sensor_width_mm.max(1e-3) / safe_aspect;
        let fovy_rad = 2.0 * (sensor_height_mm / (2.0 * safe_focal)).atan();
        fovy_rad.to_degrees()
    }

    /// Computes thin-lens circle of confusion diameter in millimeters at `subject_dist_m`.
    pub fn circle_of_confusion_mm(&self, subject_dist_m: f32) -> f32 {
        let focal_mm = self.focal_length_mm.max(1e-3);
        let f_number = self.f_stop.max(0.5);
        let focus_mm = self.focus_distance_m.max(1e-3) * 1000.0;
        let subject_mm = subject_dist_m.max(1e-3) * 1000.0;
        let denom = (focus_mm - focal_mm).abs().max(1e-3);
        ((subject_mm - focus_mm).abs() / subject_mm) * ((focal_mm * focal_mm) / (f_number * denom))
    }
}

/// Single keyframe along a cinematic camera track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CineCameraKeyframe {
    pub time_s: f32,
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub roll_deg: f32,
    pub focal_length_mm: f32,
    pub focus_distance_m: f32,
}

/// Interpolated camera state returned by [`CineCameraTrack::sample`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CineCameraSample {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub roll_deg: f32,
    pub focal_length_mm: f32,
    pub focus_distance_m: f32,
}

/// Named camera track with physical lens settings and spline keyframes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CineCameraTrack {
    pub name: String,
    pub lens: CineLensConfig,
    pub keyframes: Vec<CineCameraKeyframe>,
}

impl CineCameraTrack {
    /// Evaluates the camera track at `time_s` using Catmull-Rom cubic Hermite interpolation.
    pub fn sample(&self, time_s: f32) -> CineCameraSample {
        let len = self.keyframes.len();
        if len == 0 {
            return CineCameraSample {
                position: [0.0, 1.6, 5.0],
                target: [0.0, 1.0, 0.0],
                roll_deg: 0.0,
                focal_length_mm: self.lens.focal_length_mm,
                focus_distance_m: self.lens.focus_distance_m,
            };
        }

        if len == 1 || time_s <= self.keyframes[0].time_s {
            return sample_from_keyframe(&self.keyframes[0]);
        }

        if time_s >= self.keyframes[len - 1].time_s {
            return sample_from_keyframe(&self.keyframes[len - 1]);
        }

        let mut seg = 0;
        for idx in 0..(len - 1) {
            if time_s <= self.keyframes[idx + 1].time_s {
                seg = idx;
                break;
            }
        }

        let k1 = &self.keyframes[seg];
        let k2 = &self.keyframes[seg + 1];
        let dt = k2.time_s - k1.time_s;
        if dt <= 1e-6 {
            return sample_from_keyframe(k2);
        }

        let u = ((time_s - k1.time_s) / dt).clamp(0.0, 1.0);
        let k0 = if seg > 0 {
            Some(&self.keyframes[seg - 1])
        } else {
            None
        };
        let k3 = if seg + 2 < len {
            Some(&self.keyframes[seg + 2])
        } else {
            None
        };

        let position = [
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.position[0])),
                (k1.time_s, k1.position[0]),
                (k2.time_s, k2.position[0]),
                k3.map(|k| (k.time_s, k.position[0])),
                u,
            ),
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.position[1])),
                (k1.time_s, k1.position[1]),
                (k2.time_s, k2.position[1]),
                k3.map(|k| (k.time_s, k.position[1])),
                u,
            ),
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.position[2])),
                (k1.time_s, k1.position[2]),
                (k2.time_s, k2.position[2]),
                k3.map(|k| (k.time_s, k.position[2])),
                u,
            ),
        ];

        let target = [
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.target[0])),
                (k1.time_s, k1.target[0]),
                (k2.time_s, k2.target[0]),
                k3.map(|k| (k.time_s, k.target[0])),
                u,
            ),
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.target[1])),
                (k1.time_s, k1.target[1]),
                (k2.time_s, k2.target[1]),
                k3.map(|k| (k.time_s, k.target[1])),
                u,
            ),
            catmull_rom_hermite(
                k0.map(|k| (k.time_s, k.target[2])),
                (k1.time_s, k1.target[2]),
                (k2.time_s, k2.target[2]),
                k3.map(|k| (k.time_s, k.target[2])),
                u,
            ),
        ];

        let roll_deg = catmull_rom_hermite(
            k0.map(|k| (k.time_s, k.roll_deg)),
            (k1.time_s, k1.roll_deg),
            (k2.time_s, k2.roll_deg),
            k3.map(|k| (k.time_s, k.roll_deg)),
            u,
        );

        let focal_length_mm = catmull_rom_hermite(
            k0.map(|k| (k.time_s, k.focal_length_mm)),
            (k1.time_s, k1.focal_length_mm),
            (k2.time_s, k2.focal_length_mm),
            k3.map(|k| (k.time_s, k.focal_length_mm)),
            u,
        )
        .max(1.0);

        let focus_distance_m = catmull_rom_hermite(
            k0.map(|k| (k.time_s, k.focus_distance_m)),
            (k1.time_s, k1.focus_distance_m),
            (k2.time_s, k2.focus_distance_m),
            k3.map(|k| (k.time_s, k.focus_distance_m)),
            u,
        )
        .max(0.05);

        CineCameraSample {
            position,
            target,
            roll_deg,
            focal_length_mm,
            focus_distance_m,
        }
    }
}

fn sample_from_keyframe(kf: &CineCameraKeyframe) -> CineCameraSample {
    CineCameraSample {
        position: kf.position,
        target: kf.target,
        roll_deg: kf.roll_deg,
        focal_length_mm: kf.focal_length_mm,
        focus_distance_m: kf.focus_distance_m,
    }
}

/// Non-uniform Catmull-Rom cubic Hermite interpolation on `[0, 1]`.
fn catmull_rom_hermite(
    p0: Option<(f32, f32)>,
    p1: (f32, f32),
    p2: (f32, f32),
    p3: Option<(f32, f32)>,
    u: f32,
) -> f32 {
    let dt = (p2.0 - p1.0).max(1e-5);
    let m1 = match p0 {
        Some((t0, v0)) => ((p2.1 - v0) / (p2.0 - t0).max(1e-5)) * dt,
        None => p2.1 - p1.1,
    };
    let m2 = match p3 {
        Some((t3, v3)) => ((v3 - p1.1) / (t3 - p1.0).max(1e-5)) * dt,
        None => p2.1 - p1.1,
    };

    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;

    h00 * p1.1 + h10 * m1 + h01 * p2.1 + h11 * m2
}

/// Time range assigning a camera track to the active sequencer cut track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraCutSegment {
    pub start_s: f32,
    pub end_s: f32,
    pub camera_track_index: usize,
}

/// Timed audio cue triggered along a cinematic sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioTrackCue {
    pub time_s: f32,
    pub clip_id: String,
    pub gain_db: f32,
}

/// Timed visual effects cue triggered at a world-space position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxTrackCue {
    pub time_s: f32,
    pub vfx_preset: String,
    pub position: [f32; 3],
}

/// Timed facial action coding system (FACS) expression weight cue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FacsTrackCue {
    pub time_s: f32,
    pub actor_name: String,
    pub expression: String,
    pub weight: f32,
}

/// Fully evaluated cinematic state at a specific timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluatedCinematicFrame {
    pub time_s: f32,
    pub active_camera_index: usize,
    pub camera_pos: [f32; 3],
    pub camera_target: [f32; 3],
    pub roll_deg: f32,
    pub fovy_deg: f32,
    pub focus_distance_m: f32,
    pub f_stop: f32,
    pub triggered_audio: Vec<String>,
    pub triggered_vfx: Vec<String>,
    pub active_facs: Vec<(String, String, f32)>,
}

/// Complete multi-track cinematic sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CinematicSequence {
    pub name: String,
    pub duration_s: f32,
    pub aspect_ratio: f32,
    pub camera_tracks: Vec<CineCameraTrack>,
    pub camera_cuts: Vec<CameraCutSegment>,
    pub audio_cues: Vec<AudioTrackCue>,
    pub vfx_cues: Vec<VfxTrackCue>,
    pub facs_cues: Vec<FacsTrackCue>,
}

impl Default for CinematicSequence {
    fn default() -> Self {
        Self {
            name: String::from("untitled_sequence"),
            duration_s: 0.0,
            aspect_ratio: 16.0 / 9.0,
            camera_tracks: Vec::new(),
            camera_cuts: Vec::new(),
            audio_cues: Vec::new(),
            vfx_cues: Vec::new(),
            facs_cues: Vec::new(),
        }
    }
}

impl CinematicSequence {
    /// Evaluates the sequence at `time_s`, selecting the active cut camera and cues.
    pub fn evaluate(&self, time_s: f32) -> EvaluatedCinematicFrame {
        let clamped_time = if self.duration_s > 0.0 {
            time_s.clamp(0.0, self.duration_s)
        } else {
            time_s.max(0.0)
        };

        let active_camera_index = self.resolve_camera_index(clamped_time);
        let (sample, lens) = if let Some(track) = self.camera_tracks.get(active_camera_index) {
            (track.sample(clamped_time), track.lens)
        } else {
            let default_lens = CineLensConfig::default();
            (
                CineCameraSample {
                    position: [0.0, 1.6, 5.0],
                    target: [0.0, 1.0, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: default_lens.focal_length_mm,
                    focus_distance_m: default_lens.focus_distance_m,
                },
                default_lens,
            )
        };

        let effective_lens = CineLensConfig {
            focal_length_mm: sample.focal_length_mm,
            f_stop: lens.f_stop,
            focus_distance_m: sample.focus_distance_m,
            sensor_width_mm: lens.sensor_width_mm,
        };
        let fovy_deg = effective_lens.compute_fovy_deg(self.aspect_ratio);

        let triggered_audio = self
            .audio_cues
            .iter()
            .filter(|cue| cue.time_s <= clamped_time)
            .map(|cue| cue.clip_id.clone())
            .collect();

        let triggered_vfx = self
            .vfx_cues
            .iter()
            .filter(|cue| cue.time_s <= clamped_time)
            .map(|cue| cue.vfx_preset.clone())
            .collect();

        let mut active_facs: Vec<(String, String, f32)> = Vec::new();
        for cue in self
            .facs_cues
            .iter()
            .filter(|cue| cue.time_s <= clamped_time)
        {
            if let Some(existing) = active_facs
                .iter_mut()
                .find(|(actor, expr, _)| actor == &cue.actor_name && expr == &cue.expression)
            {
                existing.2 = cue.weight.clamp(0.0, 1.0);
            } else {
                active_facs.push((
                    cue.actor_name.clone(),
                    cue.expression.clone(),
                    cue.weight.clamp(0.0, 1.0),
                ));
            }
        }

        EvaluatedCinematicFrame {
            time_s: clamped_time,
            active_camera_index,
            camera_pos: sample.position,
            camera_target: sample.target,
            roll_deg: sample.roll_deg,
            fovy_deg,
            focus_distance_m: sample.focus_distance_m,
            f_stop: lens.f_stop,
            triggered_audio,
            triggered_vfx,
            active_facs,
        }
    }

    fn resolve_camera_index(&self, time_s: f32) -> usize {
        if self.camera_tracks.is_empty() {
            return 0;
        }
        let max_idx = self.camera_tracks.len() - 1;

        if let Some(seg) = self
            .camera_cuts
            .iter()
            .find(|seg| time_s >= seg.start_s && time_s < seg.end_s)
        {
            return seg.camera_track_index.min(max_idx);
        }

        if let Some(seg) = self
            .camera_cuts
            .iter()
            .rev()
            .find(|seg| time_s >= seg.start_s && time_s <= seg.end_s)
        {
            return seg.camera_track_index.min(max_idx);
        }

        0
    }

    /// Hero reveal preset: sweeping crane establishing shot cutting to a shallow-DOF close-up.
    pub fn preset_hero_reveal() -> Self {
        let crane_cam = CineCameraTrack {
            name: String::from("crane_establish"),
            lens: CineLensConfig {
                focal_length_mm: 35.0,
                f_stop: 2.8,
                focus_distance_m: 8.0,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 0.0,
                    position: [-6.0, 1.2, 10.0],
                    target: [0.0, 1.6, 0.0],
                    roll_deg: -2.0,
                    focal_length_mm: 35.0,
                    focus_distance_m: 11.5,
                },
                CineCameraKeyframe {
                    time_s: 2.5,
                    position: [-1.5, 2.4, 6.2],
                    target: [0.0, 1.7, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 42.0,
                    focus_distance_m: 6.4,
                },
                CineCameraKeyframe {
                    time_s: 5.0,
                    position: [0.5, 2.8, 3.8],
                    target: [0.0, 1.75, 0.0],
                    roll_deg: 1.0,
                    focal_length_mm: 50.0,
                    focus_distance_m: 3.9,
                },
            ],
        };

        let hero_closeup = CineCameraTrack {
            name: String::from("hero_low_closeup"),
            lens: CineLensConfig {
                focal_length_mm: 85.0,
                f_stop: 1.8,
                focus_distance_m: 1.8,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 5.0,
                    position: [0.4, 1.45, 2.0],
                    target: [0.0, 1.72, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 85.0,
                    focus_distance_m: 2.05,
                },
                CineCameraKeyframe {
                    time_s: 8.0,
                    position: [0.15, 1.62, 1.55],
                    target: [0.0, 1.75, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 95.0,
                    focus_distance_m: 1.58,
                },
            ],
        };

        Self {
            name: String::from("hero_reveal"),
            duration_s: 8.0,
            aspect_ratio: 2.39,
            camera_tracks: vec![crane_cam, hero_closeup],
            camera_cuts: vec![
                CameraCutSegment {
                    start_s: 0.0,
                    end_s: 5.0,
                    camera_track_index: 0,
                },
                CameraCutSegment {
                    start_s: 5.0,
                    end_s: 8.0,
                    camera_track_index: 1,
                },
            ],
            audio_cues: vec![
                AudioTrackCue {
                    time_s: 0.0,
                    clip_id: String::from("ambience_wind_low"),
                    gain_db: -8.0,
                },
                AudioTrackCue {
                    time_s: 4.8,
                    clip_id: String::from("brass_swell_hero"),
                    gain_db: -2.0,
                },
            ],
            vfx_cues: vec![
                VfxTrackCue {
                    time_s: 0.5,
                    vfx_preset: String::from("volumetric_dust_motes"),
                    position: [0.0, 1.5, 0.0],
                },
                VfxTrackCue {
                    time_s: 5.0,
                    vfx_preset: String::from("anamorphic_rim_flare"),
                    position: [0.0, 2.1, -1.5],
                },
            ],
            facs_cues: vec![
                FacsTrackCue {
                    time_s: 5.0,
                    actor_name: String::from("Hero"),
                    expression: String::from("brow_lowerer"),
                    weight: 0.35,
                },
                FacsTrackCue {
                    time_s: 6.2,
                    actor_name: String::from("Hero"),
                    expression: String::from("chin_raiser"),
                    weight: 0.55,
                },
            ],
        }
    }

    /// Car chase preset: fast three-camera action sequence with engine audio and spark VFX.
    pub fn preset_car_chase() -> Self {
        let bumper_cam = CineCameraTrack {
            name: String::from("bumper_chase"),
            lens: CineLensConfig {
                focal_length_mm: 24.0,
                f_stop: 4.0,
                focus_distance_m: 4.5,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 0.0,
                    position: [-1.2, 0.55, -3.5],
                    target: [0.0, 0.85, 6.0],
                    roll_deg: -3.5,
                    focal_length_mm: 24.0,
                    focus_distance_m: 5.0,
                },
                CineCameraKeyframe {
                    time_s: 2.0,
                    position: [-0.9, 0.5, 18.0],
                    target: [0.4, 0.85, 28.0],
                    roll_deg: 2.5,
                    focal_length_mm: 26.0,
                    focus_distance_m: 4.5,
                },
                CineCameraKeyframe {
                    time_s: 4.0,
                    position: [0.8, 0.58, 42.0],
                    target: [1.5, 0.9, 54.0],
                    roll_deg: -4.0,
                    focal_length_mm: 24.0,
                    focus_distance_m: 4.2,
                },
            ],
        };

        let drone_cam = CineCameraTrack {
            name: String::from("overhead_pursuit_drone"),
            lens: CineLensConfig {
                focal_length_mm: 35.0,
                f_stop: 5.6,
                focus_distance_m: 18.0,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 3.0,
                    position: [8.0, 12.0, 32.0],
                    target: [1.0, 0.9, 44.0],
                    roll_deg: 5.0,
                    focal_length_mm: 35.0,
                    focus_distance_m: 16.5,
                },
                CineCameraKeyframe {
                    time_s: 6.0,
                    position: [-6.0, 10.5, 68.0],
                    target: [0.5, 0.9, 80.0],
                    roll_deg: -4.5,
                    focal_length_mm: 40.0,
                    focus_distance_m: 15.0,
                },
            ],
        };

        let interior_cam = CineCameraTrack {
            name: String::from("driver_interior"),
            lens: CineLensConfig {
                focal_length_mm: 50.0,
                f_stop: 2.0,
                focus_distance_m: 0.9,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 6.0,
                    position: [0.35, 1.15, 79.4],
                    target: [-0.3, 1.12, 78.6],
                    roll_deg: 1.5,
                    focal_length_mm: 50.0,
                    focus_distance_m: 0.95,
                },
                CineCameraKeyframe {
                    time_s: 8.5,
                    position: [0.32, 1.16, 104.4],
                    target: [-0.3, 1.12, 103.6],
                    roll_deg: -2.0,
                    focal_length_mm: 55.0,
                    focus_distance_m: 0.9,
                },
            ],
        };

        Self {
            name: String::from("car_chase"),
            duration_s: 8.5,
            aspect_ratio: 2.39,
            camera_tracks: vec![bumper_cam, drone_cam, interior_cam],
            camera_cuts: vec![
                CameraCutSegment {
                    start_s: 0.0,
                    end_s: 3.0,
                    camera_track_index: 0,
                },
                CameraCutSegment {
                    start_s: 3.0,
                    end_s: 6.0,
                    camera_track_index: 1,
                },
                CameraCutSegment {
                    start_s: 6.0,
                    end_s: 8.5,
                    camera_track_index: 2,
                },
            ],
            audio_cues: vec![
                AudioTrackCue {
                    time_s: 0.0,
                    clip_id: String::from("v8_engine_redline"),
                    gain_db: 0.0,
                },
                AudioTrackCue {
                    time_s: 2.8,
                    clip_id: String::from("tire_screech_apex"),
                    gain_db: -1.5,
                },
                AudioTrackCue {
                    time_s: 6.1,
                    clip_id: String::from("gear_shift_down"),
                    gain_db: -3.0,
                },
            ],
            vfx_cues: vec![
                VfxTrackCue {
                    time_s: 2.9,
                    vfx_preset: String::from("tire_smoke_drift"),
                    position: [1.2, 0.2, 40.0],
                },
                VfxTrackCue {
                    time_s: 4.5,
                    vfx_preset: String::from("chassis_sparks"),
                    position: [0.5, 0.15, 58.0],
                },
            ],
            facs_cues: vec![
                FacsTrackCue {
                    time_s: 6.0,
                    actor_name: String::from("Driver"),
                    expression: String::from("lid_tightener"),
                    weight: 0.7,
                },
                FacsTrackCue {
                    time_s: 6.5,
                    actor_name: String::from("Driver"),
                    expression: String::from("lip_tightener"),
                    weight: 0.6,
                },
            ],
        }
    }

    /// Dialogue close-ups preset: alternating 85mm shot-reverse-shot with FACS beats.
    pub fn preset_dialogue_closeups() -> Self {
        let speaker_a_cam = CineCameraTrack {
            name: String::from("ots_speaker_a"),
            lens: CineLensConfig {
                focal_length_mm: 85.0,
                f_stop: 1.4,
                focus_distance_m: 1.6,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 0.0,
                    position: [0.85, 1.62, 1.35],
                    target: [-0.45, 1.60, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 85.0,
                    focus_distance_m: 1.85,
                },
                CineCameraKeyframe {
                    time_s: 9.0,
                    position: [0.75, 1.63, 1.25],
                    target: [-0.45, 1.60, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 88.0,
                    focus_distance_m: 1.73,
                },
            ],
        };

        let speaker_b_cam = CineCameraTrack {
            name: String::from("ots_speaker_b"),
            lens: CineLensConfig {
                focal_length_mm: 85.0,
                f_stop: 1.4,
                focus_distance_m: 1.6,
                sensor_width_mm: 36.0,
            },
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 0.0,
                    position: [-0.85, 1.58, -1.35],
                    target: [0.45, 1.60, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 85.0,
                    focus_distance_m: 1.85,
                },
                CineCameraKeyframe {
                    time_s: 9.0,
                    position: [-0.78, 1.59, -1.22],
                    target: [0.45, 1.60, 0.0],
                    roll_deg: 0.0,
                    focal_length_mm: 90.0,
                    focus_distance_m: 1.72,
                },
            ],
        };

        Self {
            name: String::from("dialogue_closeups"),
            duration_s: 9.0,
            aspect_ratio: 16.0 / 9.0,
            camera_tracks: vec![speaker_a_cam, speaker_b_cam],
            camera_cuts: vec![
                CameraCutSegment {
                    start_s: 0.0,
                    end_s: 2.5,
                    camera_track_index: 0,
                },
                CameraCutSegment {
                    start_s: 2.5,
                    end_s: 5.0,
                    camera_track_index: 1,
                },
                CameraCutSegment {
                    start_s: 5.0,
                    end_s: 7.0,
                    camera_track_index: 0,
                },
                CameraCutSegment {
                    start_s: 7.0,
                    end_s: 9.0,
                    camera_track_index: 1,
                },
            ],
            audio_cues: vec![
                AudioTrackCue {
                    time_s: 0.2,
                    clip_id: String::from("vo_speaker_a_line01"),
                    gain_db: -3.0,
                },
                AudioTrackCue {
                    time_s: 2.6,
                    clip_id: String::from("vo_speaker_b_line01"),
                    gain_db: -3.0,
                },
                AudioTrackCue {
                    time_s: 5.1,
                    clip_id: String::from("vo_speaker_a_line02"),
                    gain_db: -2.5,
                },
                AudioTrackCue {
                    time_s: 7.1,
                    clip_id: String::from("vo_speaker_b_line02"),
                    gain_db: -2.5,
                },
            ],
            vfx_cues: vec![VfxTrackCue {
                time_s: 0.0,
                vfx_preset: String::from("interior_dust_bokeh"),
                position: [0.0, 1.7, 0.0],
            }],
            facs_cues: vec![
                FacsTrackCue {
                    time_s: 0.2,
                    actor_name: String::from("SpeakerA"),
                    expression: String::from("outer_brow_raiser"),
                    weight: 0.45,
                },
                FacsTrackCue {
                    time_s: 2.6,
                    actor_name: String::from("SpeakerB"),
                    expression: String::from("lip_corner_puller"),
                    weight: 0.6,
                },
                FacsTrackCue {
                    time_s: 5.1,
                    actor_name: String::from("SpeakerA"),
                    expression: String::from("outer_brow_raiser"),
                    weight: 0.2,
                },
                FacsTrackCue {
                    time_s: 7.2,
                    actor_name: String::from("SpeakerB"),
                    expression: String::from("jaw_drop"),
                    weight: 0.4,
                },
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_fovy_and_circle_of_confusion_math() {
        let lens = CineLensConfig {
            focal_length_mm: 50.0,
            f_stop: 2.0,
            focus_distance_m: 4.0,
            sensor_width_mm: 36.0,
        };

        // Full-frame 36x24 (aspect 1.5) with 50mm lens has vertical FOV ~26.99 deg.
        let fovy = lens.compute_fovy_deg(1.5);
        assert!((fovy - 26.991).abs() < 0.05, "unexpected fovy: {fovy}");

        // Wider focal length increases FOV.
        let wide = CineLensConfig {
            focal_length_mm: 24.0,
            ..lens
        };
        assert!(wide.compute_fovy_deg(16.0 / 9.0) > lens.compute_fovy_deg(16.0 / 9.0));

        // At exact focus distance, CoC is 0.
        let coc_focus = lens.circle_of_confusion_mm(4.0);
        assert!(coc_focus.abs() < 1e-6, "expected 0 CoC at focus plane");

        // Away from focus plane, CoC is positive and decreases when stopping down.
        let coc_far_wide = lens.circle_of_confusion_mm(12.0);
        assert!(coc_far_wide > 0.0);
        let stopped_down = CineLensConfig {
            f_stop: 8.0,
            ..lens
        };
        let coc_far_narrow = stopped_down.circle_of_confusion_mm(12.0);
        assert!(coc_far_wide > coc_far_narrow * 3.5);
    }

    #[test]
    fn hermite_camera_interpolation_is_smooth_and_exact_at_knots() {
        let track = CineCameraTrack {
            name: String::from("spline_test"),
            lens: CineLensConfig::default(),
            keyframes: vec![
                CineCameraKeyframe {
                    time_s: 0.0,
                    position: [0.0, 1.0, 0.0],
                    target: [0.0, 1.0, -5.0],
                    roll_deg: 0.0,
                    focal_length_mm: 35.0,
                    focus_distance_m: 5.0,
                },
                CineCameraKeyframe {
                    time_s: 1.0,
                    position: [2.0, 2.0, 0.0],
                    target: [0.0, 1.0, -5.0],
                    roll_deg: 5.0,
                    focal_length_mm: 50.0,
                    focus_distance_m: 4.0,
                },
                CineCameraKeyframe {
                    time_s: 2.0,
                    position: [4.0, 1.0, 0.0],
                    target: [0.0, 1.0, -5.0],
                    roll_deg: 0.0,
                    focal_length_mm: 85.0,
                    focus_distance_m: 3.0,
                },
            ],
        };

        // Exact keyframe reproduction.
        let s0 = track.sample(0.0);
        assert!((s0.position[0] - 0.0).abs() < 1e-5);
        let s1 = track.sample(1.0);
        assert!((s1.position[0] - 2.0).abs() < 1e-5);
        assert!((s1.position[1] - 2.0).abs() < 1e-5);
        let s2 = track.sample(2.0);
        assert!((s2.position[0] - 4.0).abs() < 1e-5);

        // C1 continuity check across interior knot t = 1.0.
        let eps = 1e-3;
        let before = track.sample(1.0 - eps);
        let after = track.sample(1.0 + eps);
        let deriv_left = (s1.position[1] - before.position[1]) / eps;
        let deriv_right = (after.position[1] - s1.position[1]) / eps;
        assert!(
            (deriv_left - deriv_right).abs() < 0.05,
            "discontinuous derivative across knot: left={deriv_left}, right={deriv_right}"
        );
    }

    #[test]
    fn camera_cuts_and_cues_trigger_as_expected() {
        let seq = CinematicSequence::preset_hero_reveal();

        let early = seq.evaluate(1.0);
        assert_eq!(early.active_camera_index, 0);
        assert_eq!(early.triggered_audio, vec!["ambience_wind_low"]);
        assert_eq!(early.triggered_vfx, vec!["volumetric_dust_motes"]);
        assert!(early.active_facs.is_empty());

        let after_cut = seq.evaluate(6.5);
        assert_eq!(after_cut.active_camera_index, 1);
        assert_eq!(
            after_cut.triggered_audio,
            vec!["ambience_wind_low", "brass_swell_hero"]
        );
        assert_eq!(
            after_cut.triggered_vfx,
            vec!["volumetric_dust_motes", "anamorphic_rim_flare"]
        );
        assert_eq!(after_cut.active_facs.len(), 2);
        assert!(after_cut.fovy_deg > 5.0 && after_cut.fovy_deg < 40.0);
    }

    #[test]
    fn all_three_presets_evaluate_cleanly_across_duration() {
        let presets = [
            CinematicSequence::preset_hero_reveal(),
            CinematicSequence::preset_car_chase(),
            CinematicSequence::preset_dialogue_closeups(),
        ];

        for seq in presets {
            assert!(seq.duration_s > 0.0);
            assert!(!seq.camera_tracks.is_empty());
            assert!(!seq.camera_cuts.is_empty());

            for step in 0..=10 {
                let t = seq.duration_s * (step as f32 / 10.0);
                let frame = seq.evaluate(t);
                assert!(frame.active_camera_index < seq.camera_tracks.len());
                assert!(frame.fovy_deg.is_finite() && frame.fovy_deg > 1.0);
                assert!(frame.focus_distance_m.is_finite() && frame.focus_distance_m > 0.0);
                assert!(frame.f_stop.is_finite() && frame.f_stop > 0.0);
                for coord in frame.camera_pos.iter().chain(frame.camera_target.iter()) {
                    assert!(coord.is_finite());
                }
            }
        }
    }

    #[test]
    fn dialogue_preset_updates_facs_weight_over_time() {
        let seq = CinematicSequence::preset_dialogue_closeups();
        let f1 = seq.evaluate(1.0);
        let f2 = seq.evaluate(6.0);

        let w1 = f1
            .active_facs
            .iter()
            .find(|(a, e, _)| a == "SpeakerA" && e == "outer_brow_raiser")
            .map(|(_, _, w)| *w)
            .expect("SpeakerA expression should be active at t=1.0");
        let w2 = f2
            .active_facs
            .iter()
            .find(|(a, e, _)| a == "SpeakerA" && e == "outer_brow_raiser")
            .map(|(_, _, w)| *w)
            .expect("SpeakerA expression should still be tracked at t=6.0");
        assert!((w1 - 0.45).abs() < 1e-5);
        assert!((w2 - 0.20).abs() < 1e-5);
    }
}
