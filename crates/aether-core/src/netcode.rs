//! Authoritative multiplayer netcode (quantized delta compression, client-side prediction &
//! server rollback/replay, lag-compensation history rewind, spatial interest management) and
//! cinematic Sequencer (Catmull-Rom camera rail, transform tracks, weather/audio/event cues).

use glam::{Quat, Vec3};
use std::collections::{HashMap, VecDeque};

// ============================================================================
// 1. NetSession (Replication, Delta Compression, Prediction/Reconcile, Lag Comp)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReplicatedEntity {
    pub id: u32,
    pub pos: Vec3,
    pub vel: Vec3,
    pub rot_yaw: f32,
    pub health: f32,
}

/// Fixed-point quantized entity delta (millimeter pos, cm/s vel, 1/100 rad yaw, 1/10 HP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuantizedDelta {
    pub id: u32,
    pub dpos: [i16; 3],
    pub dvel: [i16; 3],
    pub dyaw: i16,
    pub dhealth: i16,
}

impl QuantizedDelta {
    pub fn encode(prev: &ReplicatedEntity, cur: &ReplicatedEntity) -> Self {
        let q = |v: f32, scale: f32| -> i16 {
            (v * scale).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
        };
        let dp = cur.pos - prev.pos;
        let dv = cur.vel - prev.vel;
        Self {
            id: cur.id,
            dpos: [q(dp.x, 100.0), q(dp.y, 100.0), q(dp.z, 100.0)],
            dvel: [q(dv.x, 100.0), q(dv.y, 100.0), q(dv.z, 100.0)],
            dyaw: q(cur.rot_yaw - prev.rot_yaw, 1000.0),
            dhealth: q(cur.health - prev.health, 10.0),
        }
    }

    pub fn apply(&self, base: &ReplicatedEntity) -> ReplicatedEntity {
        ReplicatedEntity {
            id: self.id,
            pos: base.pos
                + Vec3::new(
                    self.dpos[0] as f32 / 100.0,
                    self.dpos[1] as f32 / 100.0,
                    self.dpos[2] as f32 / 100.0,
                ),
            vel: base.vel
                + Vec3::new(
                    self.dvel[0] as f32 / 100.0,
                    self.dvel[1] as f32 / 100.0,
                    self.dvel[2] as f32 / 100.0,
                ),
            rot_yaw: base.rot_yaw + self.dyaw as f32 / 1000.0,
            health: base.health + self.dhealth as f32 / 10.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClientInput {
    pub tick: u32,
    pub move_x: f32,
    pub move_z: f32,
    pub jump: bool,
}

#[derive(Clone, Debug)]
pub struct NetSession {
    pub tick_dt: f32,
    pub move_speed: f32,
    pub local_entity_id: u32,
    pub entities: HashMap<u32, ReplicatedEntity>,
    input_history: VecDeque<ClientInput>,
    entity_history: HashMap<u32, VecDeque<(u32, ReplicatedEntity)>>,
    max_history: usize,
}

impl NetSession {
    pub fn new(local_entity_id: u32, tick_rate_hz: f32) -> Self {
        Self {
            tick_dt: 1.0 / tick_rate_hz.max(10.0),
            move_speed: 6.0,
            local_entity_id,
            entities: HashMap::new(),
            input_history: VecDeque::with_capacity(128),
            entity_history: HashMap::new(),
            max_history: 128,
        }
    }

    pub fn upsert_entity(&mut self, tick: u32, entity: ReplicatedEntity) {
        self.entities.insert(entity.id, entity);
        let hist = self.entity_history.entry(entity.id).or_default();
        hist.push_back((tick, entity));
        while hist.len() > self.max_history {
            hist.pop_front();
        }
    }

    fn simulate_input(pos: &mut Vec3, vel: &mut Vec3, input: &ClientInput, speed: f32, dt: f32) {
        vel.x = input.move_x.clamp(-1.0, 1.0) * speed;
        vel.z = input.move_z.clamp(-1.0, 1.0) * speed;
        if input.jump && pos.y <= 0.01 {
            vel.y = 6.5;
        }
        vel.y -= 9.81 * dt;
        *pos += *vel * dt;
        if pos.y < 0.0 {
            pos.y = 0.0;
            vel.y = 0.0;
        }
    }

    /// Apply local input immediately for zero-latency client-side prediction & record in ring buffer.
    pub fn predict_local_input(&mut self, input: ClientInput) {
        if self.input_history.len() >= self.max_history {
            self.input_history.pop_front();
        }
        self.input_history.push_back(input);
        if let Some(ent) = self.entities.get_mut(&self.local_entity_id) {
            Self::simulate_input(
                &mut ent.pos,
                &mut ent.vel,
                &input,
                self.move_speed,
                self.tick_dt,
            );
            let snap = *ent;
            let hist = self.entity_history.entry(snap.id).or_default();
            hist.push_back((input.tick, snap));
            while hist.len() > self.max_history {
                hist.pop_front();
            }
        }
    }

    /// Reconcile local entity with authoritative server snapshot by rolling back to `auth_tick`
    /// and replaying all unacknowledged inputs. Returns the number of replayed inputs.
    pub fn reconcile_with_server(
        &mut self,
        auth_tick: u32,
        auth_pos: Vec3,
        auth_vel: Vec3,
    ) -> usize {
        while self
            .input_history
            .front()
            .is_some_and(|i| i.tick <= auth_tick)
        {
            self.input_history.pop_front();
        }
        let mut pos = auth_pos;
        let mut vel = auth_vel;
        let mut replayed = 0usize;
        for inp in &self.input_history {
            Self::simulate_input(&mut pos, &mut vel, inp, self.move_speed, self.tick_dt);
            replayed += 1;
        }
        if let Some(ent) = self.entities.get_mut(&self.local_entity_id) {
            ent.pos = pos;
            ent.vel = vel;
        }
        replayed
    }

    /// Lag compensation: rewind any entity to its recorded state closest to `target_tick`.
    pub fn rewind_entity_to_tick(
        &self,
        entity_id: u32,
        target_tick: u32,
    ) -> Option<ReplicatedEntity> {
        let hist = self.entity_history.get(&entity_id)?;
        hist.iter()
            .min_by_key(|(t, _)| t.abs_diff(target_tick))
            .map(|(_, e)| *e)
    }

    /// Spatial interest management: return entity IDs within `radius` of `observer_pos`.
    pub fn relevant_entities(&self, observer_pos: Vec3, radius: f32) -> Vec<u32> {
        let r2 = radius * radius;
        let mut ids: Vec<u32> = self
            .entities
            .values()
            .filter(|e| (e.pos - observer_pos).length_squared() <= r2)
            .map(|e| e.id)
            .collect();
        ids.sort_unstable();
        ids
    }
}

// ============================================================================
// 2. Cinematic Sequencer (Catmull-Rom Camera Rail + Tracks & Cues)
// ============================================================================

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
    fn quantized_delta_prediction_reconciliation_lag_comp_and_interest() {
        let e0 = ReplicatedEntity {
            id: 1,
            pos: Vec3::new(0.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        };
        let e1 = ReplicatedEntity {
            id: 1,
            pos: Vec3::new(1.25, 0.0, -0.5),
            vel: Vec3::new(2.0, 0.0, 0.0),
            rot_yaw: 0.75,
            health: 85.5,
        };
        let delta = QuantizedDelta::encode(&e0, &e1);
        let recon = delta.apply(&e0);
        assert!((recon.pos - e1.pos).length() < 0.02);
        assert!((recon.health - e1.health).abs() < 0.2);

        let mut net = NetSession::new(1, 60.0);
        net.upsert_entity(0, e0);
        net.upsert_entity(
            0,
            ReplicatedEntity {
                id: 2,
                pos: Vec3::new(50.0, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            },
        );
        for tick in 1..=5 {
            net.predict_local_input(ClientInput {
                tick,
                move_x: 1.0,
                move_z: 0.0,
                jump: false,
            });
        }
        // Server corrects tick 2 slightly behind client; ticks 3,4,5 must replay cleanly.
        let replayed = net.reconcile_with_server(2, Vec3::new(0.15, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
        assert_eq!(replayed, 3);
        let cur = net.entities[&1];
        assert!((cur.pos.x - 0.45).abs() < 0.02);

        let rewound = net.rewind_entity_to_tick(1, 2).unwrap();
        assert!(rewound.pos.x < cur.pos.x);

        let near = net.relevant_entities(Vec3::ZERO, 10.0);
        assert_eq!(near, vec![1]);
    }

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
            preset: "storm".into(),
        });
        seq.audio_cues.push(AudioCue {
            time: 1.0,
            clip: "thunder".into(),
            volume: 0.9,
        });
        seq.event_cues.push(EventCue {
            time: 1.0,
            name: "title_card".into(),
        });

        let f = seq.evaluate(1.0);
        assert!((f.camera_pos - Vec3::new(5.0, 3.0, 5.0)).length() < 1e-3);
        assert!((f.fov_deg - 45.0).abs() < 1e-3);
        assert!((f.transforms[0].1.y - 2.0).abs() < 1e-3);
        assert_eq!(f.active_weather.as_deref(), Some("storm"));
        assert_eq!(f.audio_cues, vec!["thunder"]);
        assert_eq!(f.events, vec!["title_card"]);
    }
}
