//! Ambient soundscapes: looping beds plus randomly timed one-shot "spot" emitters scattered around
//! the listener (birds, drips, distant machinery). Deterministic: the same scape and tick sequence
//! always produces the same placement and timing.

use super::spatial::AttenuationProfile;
use super::{GameAudioRuntime, PlayRequest};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BedLayer {
    pub clip: String,
    pub bus: String,
    pub gain_db: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpotEmitter {
    pub clip: String,
    pub bus: String,
    pub min_interval_s: f32,
    pub max_interval_s: f32,
    pub min_radius: f32,
    pub max_radius: f32,
    /// Height above the listener (m).
    pub height: f32,
    pub volume_db: (f32, f32),
    pub pitch: (f32, f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Soundscape {
    pub name: String,
    pub beds: Vec<BedLayer>,
    pub spots: Vec<SpotEmitter>,
    /// Cross-fade time when entering / leaving.
    pub fade_s: f32,
}

impl Soundscape {
    pub fn referenced_clips(&self) -> Vec<String> {
        self.beds.iter().map(|b| b.clip.clone()).chain(self.spots.iter().map(|s| s.clip.clone())).collect()
    }
}

struct Active {
    name: String,
    beds: Vec<u32>,
    timers: Vec<f32>,
    rng: u32,
}

#[derive(Default)]
pub struct ScapeRuntime {
    scapes: HashMap<String, Soundscape>,
    active: Option<Active>,
}

fn next_unit(state: &mut u32) -> f32 {
    let mut x = (*state).max(1);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn lerp(r: (f32, f32), t: f32) -> f32 {
    r.0 + (r.1 - r.0) * t
}

impl GameAudioRuntime {
    pub(crate) fn soundscape_set_all(&mut self, scapes: Vec<Soundscape>) {
        self.scape.scapes = scapes.into_iter().map(|s| (s.name.clone(), s)).collect();
    }

    pub fn soundscape_define(&mut self, scape: Soundscape) {
        self.scape.scapes.insert(scape.name.clone(), scape);
    }

    pub fn soundscape_active(&self) -> Option<&str> {
        self.scape.active.as_ref().map(|a| a.name.as_str())
    }

    /// Fade the current soundscape out and the named one in. Missing clips are reported errors;
    /// the rest of the scape still plays.
    pub fn soundscape_enter(&mut self, name: &str) -> Result<(), super::clip::AudioError> {
        let scape = self
            .scape
            .scapes
            .get(name)
            .cloned()
            .ok_or_else(|| super::clip::AudioError::InvalidGraph(format!("soundscape '{name}' is not defined")))?;
        if self.soundscape_active() == Some(name) {
            return Ok(());
        }
        self.soundscape_exit(scape.fade_s);
        let mut beds = Vec::new();
        for b in &scape.beds {
            let req = PlayRequest {
                clip: b.clip.clone(),
                bus: b.bus.clone(),
                priority: 7,
                looping: true,
                volume_db: b.gain_db,
                fade_in_s: scape.fade_s,
                ..PlayRequest::default()
            };
            match self.play(req) {
                Ok(id) => beds.push(id),
                Err(e) => self.record_error(e),
            }
        }
        let mut rng = 0x9E37_79B9u32 ^ name.bytes().fold(17u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
        let timers = scape.spots.iter().map(|s| lerp((s.min_interval_s, s.max_interval_s), next_unit(&mut rng))).collect();
        self.scape.active = Some(Active { name: name.to_string(), beds, timers, rng });
        Ok(())
    }

    pub fn soundscape_exit(&mut self, fade_s: f32) {
        if let Some(a) = self.scape.active.take() {
            for id in a.beds {
                self.voices.retain(|v| v.id != id);
                self.stop_voice_fade(id, fade_s);
            }
        }
    }

    /// Advance spot timers by `dt` seconds and fire due one-shots around the listener.
    pub(crate) fn soundscape_tick(&mut self, dt: f32) {
        let Some(active) = self.scape.active.as_mut() else { return };
        let Some(scape) = self.scape.scapes.get(&active.name) else { return };
        let lp = Vec3::from_array(super::finite3(self.listener.position));
        let mut fire: Vec<PlayRequest> = Vec::new();
        for (i, spot) in scape.spots.iter().enumerate() {
            let Some(t) = active.timers.get_mut(i) else { continue };
            *t -= dt;
            if *t > 0.0 {
                continue;
            }
            let ang = next_unit(&mut active.rng) * std::f32::consts::TAU;
            let rad = lerp((spot.min_radius, spot.max_radius), next_unit(&mut active.rng));
            let pos = lp + Vec3::new(ang.cos() * rad, spot.height, ang.sin() * rad);
            fire.push(PlayRequest {
                clip: spot.clip.clone(),
                bus: spot.bus.clone(),
                priority: 7,
                volume_db: lerp(spot.volume_db, next_unit(&mut active.rng)),
                pitch: lerp(spot.pitch, next_unit(&mut active.rng)),
                spatial: true,
                position: pos.to_array(),
                profile: AttenuationProfile::new(2.0, (spot.max_radius * 1.5).max(4.0)),
                base_db_spl: 60.0,
                ..PlayRequest::default()
            });
            *t = lerp((spot.min_interval_s.max(0.05), spot.max_interval_s.max(0.1)), next_unit(&mut active.rng));
        }
        for r in fire {
            if let Err(e) = self.play(r) {
                self.record_error(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_audio::clip::ClipData;

    fn scape() -> Soundscape {
        Soundscape {
            name: "forest".into(),
            beds: vec![BedLayer { clip: "wind".into(), bus: "ambience".into(), gain_db: -6.0 }],
            spots: vec![SpotEmitter {
                clip: "bird".into(),
                bus: "ambience".into(),
                min_interval_s: 0.5,
                max_interval_s: 1.0,
                min_radius: 6.0,
                max_radius: 20.0,
                height: 4.0,
                volume_db: (-6.0, 0.0),
                pitch: (0.9, 1.1),
            }],
            fade_s: 0.1,
        }
    }

    fn runtime() -> GameAudioRuntime {
        let mut a = GameAudioRuntime::new(48_000);
        a.register_clip(ClipData::from_mono("wind", vec![0.1; 4800], 48_000));
        a.register_clip(ClipData::from_mono("bird", vec![0.3; 2400], 48_000));
        a.soundscape_define(scape());
        a
    }

    #[test]
    fn entering_starts_the_bed_and_spots_fire_around_the_listener_at_the_authored_radius() {
        let mut a = runtime();
        a.listener.position = [10.0, 0.0, -3.0];
        a.soundscape_enter("forest").unwrap();
        assert_eq!(a.soundscape_active(), Some("forest"));
        let beds = a.voices.len();
        assert_eq!(beds, 1);
        for _ in 0..40 {
            a.soundscape_tick(0.1);
        }
        let spots: Vec<_> = a.voices.iter().filter(|v| v.name == "bird").collect();
        assert!(spots.len() >= 3, "expected several bird one-shots in 4 s, got {}", spots.len());
        for s in spots {
            let d = ((s.position[0] - 10.0).powi(2) + (s.position[2] + 3.0).powi(2)).sqrt();
            assert!((6.0 - 0.01..=20.0 + 0.01).contains(&d), "spot at {d} m");
            assert!((s.position[1] - 4.0).abs() < 1e-3);
        }
    }

    #[test]
    fn the_same_ticks_always_place_the_same_sounds() {
        let place = || {
            let mut a = runtime();
            a.soundscape_enter("forest").unwrap();
            for _ in 0..30 {
                a.soundscape_tick(0.1);
            }
            a.voices.iter().filter(|v| v.name == "bird").map(|v| v.position).collect::<Vec<_>>()
        };
        assert_eq!(place(), place());
    }

    #[test]
    fn unknown_scape_is_an_error_and_missing_clips_are_reported_not_faked() {
        let mut a = runtime();
        assert!(a.soundscape_enter("nope").is_err());
        a.soundscape_define(Soundscape { name: "ghost".into(), beds: vec![BedLayer { clip: "absent".into(), bus: "ambience".into(), gain_db: 0.0 }], spots: vec![], fade_s: 0.0 });
        a.soundscape_enter("ghost").unwrap();
        assert!(a.voices.is_empty());
        assert!(a.take_errors().iter().any(|e| e.to_string().contains("absent")));
    }
}
