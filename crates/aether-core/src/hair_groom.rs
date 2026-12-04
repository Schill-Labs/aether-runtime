//! GPU-Ready Strand Hair & Fur Groom Simulation (Fibonacci scalp roots, Cosserat/XPBD
//! inextensible distance + shape-matching stiffness + wind + head-sphere collision).

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Built-in Hair & Fur Groom presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HairGroomPreset {
    #[default]
    ShortTactical,
    LongWavy,
    Ponytail,
    WolfFur,
    BeardStubble,
}

impl HairGroomPreset {
    pub const ALL: [Self; 5] = [
        Self::ShortTactical,
        Self::LongWavy,
        Self::Ponytail,
        Self::WolfFur,
        Self::BeardStubble,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ShortTactical => "Short",
            Self::LongWavy => "Wavy",
            Self::Ponytail => "Ponytail",
            Self::WolfFur => "Fur",
            Self::BeardStubble => "Beard",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "wavy" | "long" | "long_wavy" => Self::LongWavy,
            "ponytail" | "tail" => Self::Ponytail,
            "fur" | "wolf" | "wolf_fur" => Self::WolfFur,
            "beard" | "stubble" | "beard_stubble" => Self::BeardStubble,
            _ => Self::ShortTactical,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HairGroomConfig {
    pub preset: HairGroomPreset,
    pub guide_strands: usize,
    pub vertices_per_strand: usize,
    pub strand_length: f32,
    pub root_radius: f32,
    pub tip_radius: f32,
    pub stiffness: f32,
    pub curl_amplitude: f32,
    pub curl_frequency: f32,
    pub wind: [f32; 3],
    pub gravity: f32,
    pub melanin: f32,
    pub child_strands_per_guide: u32,
}

impl HairGroomConfig {
    pub fn from_preset(preset: HairGroomPreset) -> Self {
        match preset {
            HairGroomPreset::ShortTactical => Self {
                preset,
                guide_strands: 96,
                vertices_per_strand: 6,
                strand_length: 0.06,
                root_radius: 0.0018,
                tip_radius: 0.0005,
                stiffness: 0.85,
                curl_amplitude: 0.004,
                curl_frequency: 2.0,
                wind: [0.6, 0.0, 0.2],
                gravity: -9.81,
                melanin: 0.72,
                child_strands_per_guide: 48,
            },
            HairGroomPreset::LongWavy => Self {
                preset,
                guide_strands: 128,
                vertices_per_strand: 10,
                strand_length: 0.36,
                root_radius: 0.0015,
                tip_radius: 0.0004,
                stiffness: 0.35,
                curl_amplitude: 0.022,
                curl_frequency: 4.5,
                wind: [1.4, 0.0, 0.5],
                gravity: -9.81,
                melanin: 0.45,
                child_strands_per_guide: 64,
            },
            HairGroomPreset::Ponytail => Self {
                preset,
                guide_strands: 64,
                vertices_per_strand: 10,
                strand_length: 0.32,
                root_radius: 0.0016,
                tip_radius: 0.0004,
                stiffness: 0.28,
                curl_amplitude: 0.012,
                curl_frequency: 3.0,
                wind: [1.8, 0.0, 0.4],
                gravity: -9.81,
                melanin: 0.65,
                child_strands_per_guide: 80,
            },
            HairGroomPreset::WolfFur => Self {
                preset,
                guide_strands: 160,
                vertices_per_strand: 5,
                strand_length: 0.08,
                root_radius: 0.0024,
                tip_radius: 0.0004,
                stiffness: 0.78,
                curl_amplitude: 0.006,
                curl_frequency: 2.2,
                wind: [0.9, 0.0, 0.3],
                gravity: -9.81,
                melanin: 0.52,
                child_strands_per_guide: 96,
            },
            HairGroomPreset::BeardStubble => Self {
                preset,
                guide_strands: 80,
                vertices_per_strand: 4,
                strand_length: 0.035,
                root_radius: 0.0022,
                tip_radius: 0.0008,
                stiffness: 0.92,
                curl_amplitude: 0.005,
                curl_frequency: 3.5,
                wind: [0.3, 0.0, 0.1],
                gravity: -9.81,
                melanin: 0.78,
                child_strands_per_guide: 36,
            },
        }
    }
}

impl Default for HairGroomConfig {
    fn default() -> Self {
        Self::from_preset(HairGroomPreset::LongWavy)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HairStrand {
    pub root_local: [f32; 3],
    pub root_normal: [f32; 3],
    pub positions: Vec<[f32; 3]>,
    pub prev_positions: Vec<[f32; 3]>,
    pub rest_local_positions: Vec<[f32; 3]>,
    pub seg_len: f32,
}

/// Real-time Hair & Fur Groom guide-strand simulator with scalp collision & length locking.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HairGroomSim {
    pub cfg: HairGroomConfig,
    pub head_radius: f32,
    pub head_center: [f32; 3],
    pub strands: Vec<HairStrand>,
    pub steps_executed: u64,
}

impl Default for HairGroomSim {
    fn default() -> Self {
        Self::from_preset(HairGroomPreset::LongWavy)
    }
}

impl HairGroomSim {
    pub fn from_preset(preset: HairGroomPreset) -> Self {
        Self::new(HairGroomConfig::from_preset(preset), [0.0, 1.66, 0.0], 0.105)
    }

    pub fn new(mut cfg: HairGroomConfig, head_center: [f32; 3], head_radius: f32) -> Self {
        cfg.guide_strands = cfg.guide_strands.clamp(8, 512);
        cfg.vertices_per_strand = cfg.vertices_per_strand.clamp(3, 24);
        let head_r = head_radius.max(0.05);
        let hc = Vec3::from_array(head_center);
        let seg_len = (cfg.strand_length.max(0.01) / (cfg.vertices_per_strand - 1) as f32).max(0.004);

        let golden_angle = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        let mut strands = Vec::with_capacity(cfg.guide_strands);
        for i in 0..cfg.guide_strands {
            let frac = (i as f32 + 0.5) / cfg.guide_strands as f32;
            // Distribute roots over upper scalp hemisphere (or lower chin for BeardStubble)
            let y_norm = if cfg.preset == HairGroomPreset::BeardStubble {
                -0.85 + frac * 0.65
            } else if cfg.preset == HairGroomPreset::Ponytail {
                0.25 + frac * 0.25
            } else {
                0.15 + frac * 0.82
            };
            let ring_r = (1.0 - y_norm * y_norm).max(0.0).sqrt();
            let theta = if cfg.preset == HairGroomPreset::Ponytail {
                std::f32::consts::PI + (frac - 0.5) * 0.65
            } else {
                i as f32 * golden_angle
            };
            let normal = Vec3::new(theta.cos() * ring_r, y_norm, theta.sin() * ring_r).normalize_or_zero();
            let root_local = normal * (head_r + 0.002);
            let tangent = normal.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);

            let mut rest_local_positions = Vec::with_capacity(cfg.vertices_per_strand);
            let mut positions = Vec::with_capacity(cfg.vertices_per_strand);
            for v in 0..cfg.vertices_per_strand {
                let u = v as f32 / (cfg.vertices_per_strand - 1) as f32;
                let dir = (normal * (1.0 - 0.6 * u) + Vec3::new(0.0, -0.6 * u, 0.0)).normalize_or_zero();
                let curl = tangent * ((u * cfg.curl_frequency * TAU + i as f32).sin() * cfg.curl_amplitude * u);
                let mut local = root_local + dir * (v as f32 * seg_len) + curl;
                if local.length() < head_r + 0.002 {
                    local = local.normalize_or_zero() * (head_r + 0.002);
                }
                rest_local_positions.push(local.to_array());
                positions.push((hc + local).to_array());
            }

            strands.push(HairStrand {
                root_local: root_local.to_array(),
                root_normal: normal.to_array(),
                prev_positions: positions.clone(),
                positions,
                rest_local_positions,
                seg_len,
            });
        }

        Self {
            cfg,
            head_radius: head_r,
            head_center,
            strands,
            steps_executed: 0,
        }
    }

    pub fn step(&mut self, dt: f32, head_pos: [f32; 3], head_vel: [f32; 3]) {
        let dt = dt.clamp(1.0e-4, 0.05);
        self.head_center = head_pos;
        let hc = Vec3::from_array(head_pos);
        let hv = Vec3::from_array(head_vel);
        let wind = Vec3::from_array(self.cfg.wind) - hv * 0.45;
        let gravity = Vec3::new(0.0, self.cfg.gravity, 0.0);
        let min_r = self.head_radius + 0.002;
        let stiff = self.cfg.stiffness.clamp(0.0, 1.0);

        for s in &mut self.strands {
            let n = s.positions.len();
            if n < 2 {
                continue;
            }
            // Pin root vertex to scalp
            s.positions[0] = (hc + Vec3::from_array(s.root_local)).to_array();
            s.prev_positions[0] = s.positions[0];

            // Verlet integration + local shape-matching stiffness
            for i in 1..n {
                let p = Vec3::from_array(s.positions[i]);
                let prev = Vec3::from_array(s.prev_positions[i]);
                let vel = (p - prev) * 0.94;
                let target = hc + Vec3::from_array(s.rest_local_positions[i]);
                let mut next = p + vel + (gravity + wind) * (dt * dt);
                next = next.lerp(target, stiff * (12.0 * dt).min(0.65));
                s.prev_positions[i] = s.positions[i];
                s.positions[i] = next.to_array();
            }

            // Follow-the-leader inextensible distance projection + head-sphere collision (2 passes)
            for _ in 0..2 {
                for i in 1..n {
                    let prev_p = Vec3::from_array(s.positions[i - 1]);
                    let mut cur_p = Vec3::from_array(s.positions[i]);
                    let diff = cur_p - prev_p;
                    let len = diff.length();
                    if len > 1.0e-6 {
                        cur_p = prev_p + (diff / len) * s.seg_len;
                    }
                    // Project outside scalp sphere
                    let rel = cur_p - hc;
                    let r = rel.length();
                    if r < min_r && r > 1.0e-6 {
                        cur_p = hc + (rel / r) * min_r;
                        // Re-enforce segment length after collision push
                        let d2 = cur_p - prev_p;
                        let l2 = d2.length();
                        if l2 > 1.0e-6 {
                            cur_p = prev_p + (d2 / l2) * s.seg_len;
                        }
                    }
                    s.positions[i] = cur_p.to_array();
                }
            }
        }
        self.steps_executed += 1;
    }

    pub fn total_rendered_strands(&self) -> usize {
        self.strands.len() * (self.cfg.child_strands_per_guide.max(1) as usize)
    }

    pub fn max_tip_displacement(&self) -> f32 {
        let hc = Vec3::from_array(self.head_center);
        let mut max_d = 0.0f32;
        for s in &self.strands {
            if let (Some(&tip), Some(&rest)) = (s.positions.last(), s.rest_local_positions.last()) {
                let d = Vec3::from_array(tip).distance(hc + Vec3::from_array(rest));
                max_d = max_d.max(d);
            }
        }
        max_d
    }

    pub fn avg_segment_length_error(&self) -> f32 {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for s in &self.strands {
            for w in s.positions.windows(2) {
                let d = Vec3::from_array(w[0]).distance(Vec3::from_array(w[1]));
                sum += (d - s.seg_len).abs();
                count += 1;
            }
        }
        if count > 0 { sum / count as f32 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_groom_presets_simulate_without_scalp_penetration() {
        for preset in HairGroomPreset::ALL {
            let mut sim = HairGroomSim::from_preset(preset);
            for step in 0..20 {
                let x = (step as f32 * 0.15).sin() * 0.08;
                sim.step(1.0 / 60.0, [x, 1.66, 0.0], [0.5, 0.0, 0.0]);
            }
            assert!(sim.total_rendered_strands() >= sim.strands.len());
            assert!(sim.avg_segment_length_error() < 0.02, "segment length drifted for {preset:?}");
            let hc = Vec3::from_array(sim.head_center);
            for s in &sim.strands {
                for &p in &s.positions {
                    assert!(
                        Vec3::from_array(p).distance(hc) >= sim.head_radius - 0.008,
                        "hair vertex penetrated scalp"
                    );
                }
            }
        }
    }
}
