//! Cinematic Sequencer (Catmull-Rom camera rail, transform tracks, weather/audio/event cues).

use glam::{Quat, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct CameraKeyframe {
    pub time: f32,
    pub pos: Vec3,
    pub target: Vec3,
    pub fov_deg: f32,
    pub aperture: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TransformKeyframe {
    pub time: f32,
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

#[derive(Clone, Debug)]
pub struct TransformTrack {
    pub entity_id: u32,
    pub keyframes: Vec<TransformKeyframe>,
}

#[derive(Clone, Debug)]
pub struct WeatherCue {
    pub time: f32,
    pub preset: String,
}

#[derive(Clone, Debug)]
pub struct AudioCue {
    pub time: f32,
    pub clip: String,
    pub volume: f32,
}

#[derive(Clone, Debug)]
pub struct EventCue {
    pub time: f32,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct SequencerFrame {
    pub time: f32,
    pub camera_pos: Vec3,
    pub camera_target: Vec3,
    pub fov_deg: f32,
    pub aperture: f32,
    pub transforms: Vec<(u32, Vec3, Quat, Vec3)>,
    pub active_weather: Option<String>,
    pub audio_cues: Vec<String>,
    pub events: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Sequencer {
    pub camera_keys: Vec<CameraKeyframe>,
    pub transform_tracks: Vec<TransformTrack>,
    pub weather_cues: Vec<WeatherCue>,
    pub audio_cues: Vec<AudioCue>,
    pub event_cues: Vec<EventCue>,
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

impl Sequencer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate(&self, time: f32) -> SequencerFrame {
        let (camera_pos, camera_target, fov_deg, aperture) = self.eval_camera(time);

        let mut transforms = Vec::with_capacity(self.transform_tracks.len());
        for track in &self.transform_tracks {
            if track.keyframes.is_empty() {
                continue;
            }
            if track.keyframes.len() == 1 || time <= track.keyframes[0].time {
                let k = track.keyframes[0];
                transforms.push((track.entity_id, k.pos, k.rot, k.scale));
            } else if time >= track.keyframes.last().unwrap().time {
                let k = *track.keyframes.last().unwrap();
                transforms.push((track.entity_id, k.pos, k.rot, k.scale));
            } else {
                for w in track.keyframes.windows(2) {
                    if time >= w[0].time && time <= w[1].time {
                        let span = (w[1].time - w[0].time).max(1e-5);
                        let a = ((time - w[0].time) / span).clamp(0.0, 1.0);
                        transforms.push((
                            track.entity_id,
                            w[0].pos.lerp(w[1].pos, a),
                            w[0].rot.normalize().slerp(w[1].rot.normalize(), a),
                            w[0].scale.lerp(w[1].scale, a),
                        ));
                        break;
                    }
                }
            }
        }

        let active_weather = self
            .weather_cues
            .iter()
            .filter(|c| c.time <= time)
            .max_by(|a, b| a.time.total_cmp(&b.time))
            .map(|c| c.preset.clone());

        let audio_cues = self
            .audio_cues
            .iter()
            .filter(|c| (time - c.time).abs() <= 0.05)
            .map(|c| c.clip.clone())
            .collect();

        let events = self
            .event_cues
            .iter()
            .filter(|c| (time - c.time).abs() <= 0.05)
            .map(|c| c.name.clone())
            .collect();

        SequencerFrame {
            time,
            camera_pos,
            camera_target,
            fov_deg,
            aperture,
            transforms,
            active_weather,
            audio_cues,
            events,
        }
    }

    fn eval_camera(&self, time: f32) -> (Vec3, Vec3, f32, f32) {
        let keys = &self.camera_keys;
        if keys.is_empty() {
            return (Vec3::ZERO, Vec3::NEG_Z, 60.0, 2.8);
        }
        if keys.len() == 1 || time <= keys[0].time {
            let k = keys[0];
            return (k.pos, k.target, k.fov_deg, k.aperture);
        }
        let last = keys.len() - 1;
        if time >= keys[last].time {
            let k = keys[last];
            return (k.pos, k.target, k.fov_deg, k.aperture);
        }
        let mut seg = 0usize;
        for i in 0..last {
            if time >= keys[i].time && time <= keys[i + 1].time {
                seg = i;
                break;
            }
        }
        let k0 = keys[seg.saturating_sub(1)];
        let k1 = keys[seg];
        let k2 = keys[(seg + 1).min(last)];
        let k3 = keys[(seg + 2).min(last)];
        let span = (k2.time - k1.time).max(1e-5);
        let t = ((time - k1.time) / span).clamp(0.0, 1.0);

        let pos = catmull_rom(k0.pos, k1.pos, k2.pos, k3.pos, t);
        let target = catmull_rom(k0.target, k1.target, k2.target, k3.target, t);
        let fov = k1.fov_deg + (k2.fov_deg - k1.fov_deg) * t;
        let aperture = k1.aperture + (k2.aperture - k1.aperture) * t;
        (pos, target, fov, aperture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequencer_catmull_rom_camera_tracks_and_cues() {
        let mut seq = Sequencer::new();
        seq.camera_keys = vec![
            CameraKeyframe {
                time: 0.0,
                pos: Vec3::new(0.0, 2.0, 0.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 60.0,
                aperture: 2.8,
            },
            CameraKeyframe {
                time: 1.0,
                pos: Vec3::new(5.0, 3.0, 5.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 45.0,
                aperture: 1.8,
            },
            CameraKeyframe {
                time: 2.0,
                pos: Vec3::new(10.0, 2.0, 0.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 35.0,
                aperture: 1.4,
            },
        ];
        seq.transform_tracks.push(TransformTrack {
            entity_id: 7,
            keyframes: vec![
                TransformKeyframe {
                    time: 0.0,
                    pos: Vec3::ZERO,
                    rot: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                TransformKeyframe {
                    time: 2.0,
                    pos: Vec3::new(0.0, 4.0, 0.0),
                    rot: Quat::from_rotation_y(1.0),
                    scale: Vec3::splat(2.0),
                },
            ],
        });
        seq.weather_cues.push(WeatherCue {
            time: 0.5,
            preset: "Rain".into(),
        });
        seq.audio_cues.push(AudioCue {
            time: 1.0,
            clip: "thunder.wav".into(),
            volume: 0.9,
        });
        seq.event_cues.push(EventCue {
            time: 1.0,
            name: "cutscene_peak".into(),
        });

        let frame = seq.evaluate(1.0);
        assert!((frame.camera_pos.x - 5.0).abs() < 0.01);
        assert!((frame.fov_deg - 45.0).abs() < 0.01);
        assert_eq!(frame.transforms.len(), 1);
        assert!((frame.transforms[0].1.y - 2.0).abs() < 0.01);
        assert_eq!(frame.active_weather.as_deref(), Some("Rain"));
        assert_eq!(frame.audio_cues, vec!["thunder.wav"]);
        assert_eq!(frame.events, vec!["cutscene_peak"]);
    }
}
