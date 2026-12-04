//! MetaHuman-Class Parametric Character & Facial DNA Creator.
//!
//! Synthesizes 24-bone humanoid skeletons, anthropometric body proportions,
//! facial morphology DNA, optical skin/SSS genetics, and 52-channel ARKit/FACS expressions.

use serde::{Deserialize, Serialize};

/// Built-in parametric character archetypes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CharacterArchetype {
    #[default]
    TacticalOperator,
    CyberpunkRunner,
    HeroicKnight,
    SciFiPilot,
    StylizedExplorer,
    ElderSage,
}

impl CharacterArchetype {
    pub const ALL: [Self; 6] = [
        Self::TacticalOperator,
        Self::CyberpunkRunner,
        Self::HeroicKnight,
        Self::SciFiPilot,
        Self::StylizedExplorer,
        Self::ElderSage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TacticalOperator => "Operator",
            Self::CyberpunkRunner => "Cyber",
            Self::HeroicKnight => "Knight",
            Self::SciFiPilot => "Pilot",
            Self::StylizedExplorer => "Explorer",
            Self::ElderSage => "Elder",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "cyber" | "cyberpunk" | "cyberpunk_runner" => Self::CyberpunkRunner,
            "knight" | "heroic" | "heroic_knight" => Self::HeroicKnight,
            "pilot" | "scifi" | "scifi_pilot" => Self::SciFiPilot,
            "explorer" | "stylized" | "stylized_explorer" => Self::StylizedExplorer,
            "elder" | "sage" | "elder_sage" => Self::ElderSage,
            _ => Self::TacticalOperator,
        }
    }
}

/// Live 52-channel FACS facial expression presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FacialExpressionPreset {
    #[default]
    Neutral,
    Smile,
    Angry,
    Surprised,
    SpeakA,
    SpeakO,
    Blink,
}

impl FacialExpressionPreset {
    pub const ALL: [Self; 7] = [
        Self::Neutral,
        Self::Smile,
        Self::Angry,
        Self::Surprised,
        Self::SpeakA,
        Self::SpeakO,
        Self::Blink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral => "Neutral",
            Self::Smile => "Smile",
            Self::Angry => "Angry",
            Self::Surprised => "Surprise",
            Self::SpeakA => "SpeakA",
            Self::SpeakO => "SpeakO",
            Self::Blink => "Blink",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "smile" | "happy" => Self::Smile,
            "angry" | "frown" => Self::Angry,
            "surprised" | "surprise" => Self::Surprised,
            "speaka" | "speak_a" | "ah" => Self::SpeakA,
            "speako" | "speak_o" | "oh" => Self::SpeakO,
            "blink" => Self::Blink,
            _ => Self::Neutral,
        }
    }
}

/// Parametric anthropometric, facial morphology, and optical skin/eye/hair DNA.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterDna {
    // Anthropometric body proportions
    pub height_cm: f32,
    pub muscle_mass: f32,
    pub body_fat: f32,
    pub shoulder_width: f32,
    pub hip_width: f32,
    pub arm_length_ratio: f32,
    pub leg_length_ratio: f32,
    // Facial morphology sliders (0..1)
    pub jaw_width: f32,
    pub cheekbone_height: f32,
    pub nose_bridge: f32,
    pub nose_tip: f32,
    pub eye_spacing: f32,
    pub eye_tilt: f32,
    pub brow_ridge: f32,
    pub lip_fullness: f32,
    pub chin_prominence: f32,
    pub ear_size: f32,
    pub age_years: f32,
    // Optical skin, eye & hair genetics
    pub melanin: f32,
    pub hemoglobin_redness: f32,
    pub freckles: f32,
    pub pore_roughness: f32,
    pub iris_color_rgb: [f32; 3],
    pub hair_color_rgb: [f32; 3],
    pub hair_melanin: f32,
}

impl Default for CharacterDna {
    fn default() -> Self {
        Self::from_archetype(CharacterArchetype::TacticalOperator)
    }
}

fn hash_dna(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn rand01(seed: u64) -> f32 {
    ((hash_dna(seed) >> 40) as f32) * (1.0 / 16_777_215.0)
}

impl CharacterDna {
    pub fn from_archetype(arch: CharacterArchetype) -> Self {
        match arch {
            CharacterArchetype::TacticalOperator => Self {
                height_cm: 183.0,
                muscle_mass: 0.72,
                body_fat: 0.22,
                shoulder_width: 0.68,
                hip_width: 0.48,
                arm_length_ratio: 1.0,
                leg_length_ratio: 1.0,
                jaw_width: 0.66,
                cheekbone_height: 0.52,
                nose_bridge: 0.58,
                nose_tip: 0.48,
                eye_spacing: 0.50,
                eye_tilt: 0.46,
                brow_ridge: 0.65,
                lip_fullness: 0.42,
                chin_prominence: 0.62,
                ear_size: 0.50,
                age_years: 34.0,
                melanin: 0.36,
                hemoglobin_redness: 0.48,
                freckles: 0.12,
                pore_roughness: 0.42,
                iris_color_rgb: [0.22, 0.38, 0.54],
                hair_color_rgb: [0.16, 0.12, 0.09],
                hair_melanin: 0.72,
            },
            CharacterArchetype::CyberpunkRunner => Self {
                height_cm: 171.0,
                muscle_mass: 0.48,
                body_fat: 0.18,
                shoulder_width: 0.46,
                hip_width: 0.52,
                arm_length_ratio: 1.02,
                leg_length_ratio: 1.04,
                jaw_width: 0.42,
                cheekbone_height: 0.72,
                nose_bridge: 0.46,
                nose_tip: 0.55,
                eye_spacing: 0.54,
                eye_tilt: 0.62,
                brow_ridge: 0.36,
                lip_fullness: 0.64,
                chin_prominence: 0.44,
                ear_size: 0.45,
                age_years: 24.0,
                melanin: 0.28,
                hemoglobin_redness: 0.52,
                freckles: 0.24,
                pore_roughness: 0.34,
                iris_color_rgb: [0.15, 0.85, 0.92],
                hair_color_rgb: [0.82, 0.16, 0.56],
                hair_melanin: 0.22,
            },
            CharacterArchetype::HeroicKnight => Self {
                height_cm: 192.0,
                muscle_mass: 0.88,
                body_fat: 0.20,
                shoulder_width: 0.82,
                hip_width: 0.52,
                arm_length_ratio: 1.03,
                leg_length_ratio: 1.02,
                jaw_width: 0.78,
                cheekbone_height: 0.58,
                nose_bridge: 0.68,
                nose_tip: 0.52,
                eye_spacing: 0.50,
                eye_tilt: 0.44,
                brow_ridge: 0.74,
                lip_fullness: 0.46,
                chin_prominence: 0.76,
                ear_size: 0.52,
                age_years: 38.0,
                melanin: 0.42,
                hemoglobin_redness: 0.55,
                freckles: 0.08,
                pore_roughness: 0.46,
                iris_color_rgb: [0.46, 0.34, 0.16],
                hair_color_rgb: [0.34, 0.22, 0.10],
                hair_melanin: 0.58,
            },
            CharacterArchetype::SciFiPilot => Self {
                height_cm: 176.0,
                muscle_mass: 0.56,
                body_fat: 0.20,
                shoulder_width: 0.54,
                hip_width: 0.50,
                arm_length_ratio: 1.0,
                leg_length_ratio: 1.0,
                jaw_width: 0.52,
                cheekbone_height: 0.62,
                nose_bridge: 0.52,
                nose_tip: 0.50,
                eye_spacing: 0.52,
                eye_tilt: 0.52,
                brow_ridge: 0.48,
                lip_fullness: 0.54,
                chin_prominence: 0.52,
                ear_size: 0.48,
                age_years: 29.0,
                melanin: 0.58,
                hemoglobin_redness: 0.45,
                freckles: 0.06,
                pore_roughness: 0.38,
                iris_color_rgb: [0.24, 0.18, 0.12],
                hair_color_rgb: [0.08, 0.07, 0.07],
                hair_melanin: 0.88,
            },
            CharacterArchetype::StylizedExplorer => Self {
                height_cm: 168.0,
                muscle_mass: 0.42,
                body_fat: 0.24,
                shoulder_width: 0.48,
                hip_width: 0.50,
                arm_length_ratio: 1.04,
                leg_length_ratio: 1.05,
                jaw_width: 0.44,
                cheekbone_height: 0.66,
                nose_bridge: 0.40,
                nose_tip: 0.62,
                eye_spacing: 0.58,
                eye_tilt: 0.56,
                brow_ridge: 0.32,
                lip_fullness: 0.58,
                chin_prominence: 0.42,
                ear_size: 0.56,
                age_years: 21.0,
                melanin: 0.32,
                hemoglobin_redness: 0.60,
                freckles: 0.52,
                pore_roughness: 0.32,
                iris_color_rgb: [0.18, 0.62, 0.34],
                hair_color_rgb: [0.68, 0.28, 0.12],
                hair_melanin: 0.35,
            },
            CharacterArchetype::ElderSage => Self {
                height_cm: 174.0,
                muscle_mass: 0.34,
                body_fat: 0.28,
                shoulder_width: 0.52,
                hip_width: 0.54,
                arm_length_ratio: 0.98,
                leg_length_ratio: 0.97,
                jaw_width: 0.56,
                cheekbone_height: 0.64,
                nose_bridge: 0.62,
                nose_tip: 0.58,
                eye_spacing: 0.48,
                eye_tilt: 0.42,
                brow_ridge: 0.68,
                lip_fullness: 0.36,
                chin_prominence: 0.58,
                ear_size: 0.62,
                age_years: 74.0,
                melanin: 0.46,
                hemoglobin_redness: 0.38,
                freckles: 0.30,
                pore_roughness: 0.58,
                iris_color_rgb: [0.52, 0.58, 0.64],
                hair_color_rgb: [0.84, 0.85, 0.88],
                hair_melanin: 0.08,
            },
        }
    }

    /// Linearly blend two `CharacterDna` profiles (`t` in `[0, 1]`).
    pub fn blend(a: &Self, b: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let l = |x: f32, y: f32| x + (y - x) * t;
        let l3 = |x: [f32; 3], y: [f32; 3]| [l(x[0], y[0]), l(x[1], y[1]), l(x[2], y[2])];
        Self {
            height_cm: l(a.height_cm, b.height_cm),
            muscle_mass: l(a.muscle_mass, b.muscle_mass),
            body_fat: l(a.body_fat, b.body_fat),
            shoulder_width: l(a.shoulder_width, b.shoulder_width),
            hip_width: l(a.hip_width, b.hip_width),
            arm_length_ratio: l(a.arm_length_ratio, b.arm_length_ratio),
            leg_length_ratio: l(a.leg_length_ratio, b.leg_length_ratio),
            jaw_width: l(a.jaw_width, b.jaw_width),
            cheekbone_height: l(a.cheekbone_height, b.cheekbone_height),
            nose_bridge: l(a.nose_bridge, b.nose_bridge),
            nose_tip: l(a.nose_tip, b.nose_tip),
            eye_spacing: l(a.eye_spacing, b.eye_spacing),
            eye_tilt: l(a.eye_tilt, b.eye_tilt),
            brow_ridge: l(a.brow_ridge, b.brow_ridge),
            lip_fullness: l(a.lip_fullness, b.lip_fullness),
            chin_prominence: l(a.chin_prominence, b.chin_prominence),
            ear_size: l(a.ear_size, b.ear_size),
            age_years: l(a.age_years, b.age_years),
            melanin: l(a.melanin, b.melanin),
            hemoglobin_redness: l(a.hemoglobin_redness, b.hemoglobin_redness),
            freckles: l(a.freckles, b.freckles),
            pore_roughness: l(a.pore_roughness, b.pore_roughness),
            iris_color_rgb: l3(a.iris_color_rgb, b.iris_color_rgb),
            hair_color_rgb: l3(a.hair_color_rgb, b.hair_color_rgb),
            hair_melanin: l(a.hair_melanin, b.hair_melanin),
        }
    }

    pub fn randomized(seed: u64) -> Self {
        let a = CharacterArchetype::ALL[(hash_dna(seed) as usize) % CharacterArchetype::ALL.len()];
        let b = CharacterArchetype::ALL[(hash_dna(seed.wrapping_add(17)) as usize) % CharacterArchetype::ALL.len()];
        Self::blend(&Self::from_archetype(a), &Self::from_archetype(b), rand01(seed.wrapping_add(31)))
    }
}

/// Standard humanoid skeleton bone generated from `CharacterDna`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HumanoidBone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_pos: [f32; 3],
}

/// Synthesized MetaHuman-class character rig with 24 bones, optical skin SSS, and 52 FACS channels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SynthesizedCharacter {
    pub name: String,
    pub dna: CharacterDna,
    pub bones: Vec<HumanoidBone>,
    pub facs_weights: Vec<f32>,
    pub active_expression: FacialExpressionPreset,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub bounds_height_m: f32,
    pub skin_base_rgb: [f32; 3],
    pub skin_sss_rgb: [f32; 3],
    pub skin_roughness: f32,
}

impl Default for SynthesizedCharacter {
    fn default() -> Self {
        Self::from_dna("AetherMetaHuman", CharacterDna::default())
    }
}

impl SynthesizedCharacter {
    pub fn from_dna(name: impl Into<String>, dna: CharacterDna) -> Self {
        let h = (dna.height_cm.clamp(120.0, 230.0)) * 0.01;
        let s = h / 1.80;
        let sh = (0.16 + dna.shoulder_width * 0.08) * s;
        let hip = (0.09 + dna.hip_width * 0.05) * s;
        let arm = dna.arm_length_ratio.clamp(0.85, 1.2) * s;
        let leg = dna.leg_length_ratio.clamp(0.85, 1.2) * s;

        let bones = vec![
            HumanoidBone { name: "Pelvis".into(), parent: None, rest_pos: [0.0, 0.94 * leg, 0.0] },
            HumanoidBone { name: "Spine01".into(), parent: Some(0), rest_pos: [0.0, 1.08 * s, 0.0] },
            HumanoidBone { name: "Spine02".into(), parent: Some(1), rest_pos: [0.0, 1.24 * s, 0.0] },
            HumanoidBone { name: "Spine03".into(), parent: Some(2), rest_pos: [0.0, 1.40 * s, 0.0] },
            HumanoidBone { name: "Neck".into(), parent: Some(3), rest_pos: [0.0, 1.54 * s, 0.0] },
            HumanoidBone { name: "Head".into(), parent: Some(4), rest_pos: [0.0, 1.66 * s, 0.0] },
            // Left arm (6..9)
            HumanoidBone { name: "Clavicle_L".into(), parent: Some(3), rest_pos: [-sh * 0.5, 1.47 * s, 0.0] },
            HumanoidBone { name: "UpperArm_L".into(), parent: Some(6), rest_pos: [-sh, 1.45 * s, 0.0] },
            HumanoidBone { name: "LowerArm_L".into(), parent: Some(7), rest_pos: [-sh - 0.28 * arm, 1.45 * s, 0.0] },
            HumanoidBone { name: "Hand_L".into(), parent: Some(8), rest_pos: [-sh - 0.54 * arm, 1.45 * s, 0.0] },
            // Right arm (10..13)
            HumanoidBone { name: "Clavicle_R".into(), parent: Some(3), rest_pos: [sh * 0.5, 1.47 * s, 0.0] },
            HumanoidBone { name: "UpperArm_R".into(), parent: Some(10), rest_pos: [sh, 1.45 * s, 0.0] },
            HumanoidBone { name: "LowerArm_R".into(), parent: Some(11), rest_pos: [sh + 0.28 * arm, 1.45 * s, 0.0] },
            HumanoidBone { name: "Hand_R".into(), parent: Some(12), rest_pos: [sh + 0.54 * arm, 1.45 * s, 0.0] },
            // Left leg (14..18)
            HumanoidBone { name: "Thigh_L".into(), parent: Some(0), rest_pos: [-hip, 0.90 * leg, 0.0] },
            HumanoidBone { name: "Calf_L".into(), parent: Some(14), rest_pos: [-hip, 0.48 * leg, 0.0] },
            HumanoidBone { name: "Foot_L".into(), parent: Some(15), rest_pos: [-hip, 0.08 * leg, 0.0] },
            HumanoidBone { name: "Toe_L".into(), parent: Some(16), rest_pos: [-hip, 0.02 * leg, 0.14 * s] },
            // Right leg (18..21) + Eye_L / Eye_R / Jaw (22..23 -> total 24 bones)
            HumanoidBone { name: "Thigh_R".into(), parent: Some(0), rest_pos: [hip, 0.90 * leg, 0.0] },
            HumanoidBone { name: "Calf_R".into(), parent: Some(18), rest_pos: [hip, 0.48 * leg, 0.0] },
            HumanoidBone { name: "Foot_R".into(), parent: Some(19), rest_pos: [hip, 0.08 * leg, 0.0] },
            HumanoidBone { name: "Toe_R".into(), parent: Some(20), rest_pos: [hip, 0.02 * leg, 0.14 * s] },
            HumanoidBone { name: "Jaw".into(), parent: Some(5), rest_pos: [0.0, 1.60 * s, 0.06 * s] },
            HumanoidBone { name: "EyeRoot".into(), parent: Some(5), rest_pos: [0.0, 1.69 * s, 0.08 * s] },
        ];

        // Physically-motivated melanin + hemoglobin skin reflectance
        let m = dna.melanin.clamp(0.0, 1.0);
        let red = dna.hemoglobin_redness.clamp(0.0, 1.0);
        let skin_base_rgb = [
            (0.92 - 0.62 * m + 0.04 * red).clamp(0.08, 0.98),
            (0.76 - 0.56 * m - 0.04 * red).clamp(0.05, 0.92),
            (0.64 - 0.50 * m - 0.05 * red).clamp(0.04, 0.85),
        ];
        let skin_sss_rgb = [0.92, (0.28 - 0.12 * m).max(0.08), 0.14];
        let skin_roughness = (dna.pore_roughness + (dna.age_years - 25.0).max(0.0) * 0.003).clamp(0.22, 0.72);

        Self {
            name: name.into(),
            dna,
            bones,
            facs_weights: vec![0.0; 52],
            active_expression: FacialExpressionPreset::Neutral,
            vertex_count: 28_420,
            triangle_count: 55_900,
            bounds_height_m: h,
            skin_base_rgb,
            skin_sss_rgb,
            skin_roughness,
        }
    }

    pub fn apply_expression(&mut self, preset: FacialExpressionPreset) {
        self.facs_weights.fill(0.0);
        self.active_expression = preset;
        match preset {
            FacialExpressionPreset::Neutral => {}
            FacialExpressionPreset::Smile => {
                // CheekSquint + MouthSmileLeft/Right
                self.set_facs_channel(10, 0.55);
                self.set_facs_channel(11, 0.55);
                self.set_facs_channel(23, 0.88);
                self.set_facs_channel(24, 0.88);
            }
            FacialExpressionPreset::Angry => {
                // BrowDown + NoseSneer + MouthFrown
                self.set_facs_channel(0, 0.85);
                self.set_facs_channel(1, 0.85);
                self.set_facs_channel(25, 0.72);
                self.set_facs_channel(26, 0.72);
                self.set_facs_channel(35, 0.65);
            }
            FacialExpressionPreset::Surprised => {
                // BrowInnerUp + EyeWide + JawOpen
                self.set_facs_channel(2, 0.90);
                self.set_facs_channel(14, 0.85);
                self.set_facs_channel(15, 0.85);
                self.set_facs_channel(17, 0.78);
            }
            FacialExpressionPreset::SpeakA => {
                self.set_facs_channel(17, 0.68);
                self.set_facs_channel(29, 0.35);
            }
            FacialExpressionPreset::SpeakO => {
                self.set_facs_channel(17, 0.42);
                self.set_facs_channel(31, 0.85);
            }
            FacialExpressionPreset::Blink => {
                self.set_facs_channel(8, 1.0);
                self.set_facs_channel(9, 1.0);
            }
        }
    }

    pub fn set_facs_channel(&mut self, idx: usize, weight: f32) {
        if idx < self.facs_weights.len() {
            self.facs_weights[idx] = weight.clamp(0.0, 1.0);
        }
    }

    pub fn active_facs_count(&self) -> usize {
        self.facs_weights.iter().filter(|&&w| w > 0.01).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metahuman_archetypes_dna_blend_24_bones_and_facs() {
        for arch in CharacterArchetype::ALL {
            let dna = CharacterDna::from_archetype(arch);
            let mut ch = SynthesizedCharacter::from_dna(arch.label(), dna);
            assert_eq!(ch.bones.len(), 24);
            for (i, b) in ch.bones.iter().enumerate() {
                if let Some(p) = b.parent {
                    assert!(p < i, "bone hierarchy must be topologically ordered");
                }
            }
            ch.apply_expression(FacialExpressionPreset::Smile);
            assert!(ch.active_facs_count() >= 4);
        }
        let a = CharacterDna::from_archetype(CharacterArchetype::HeroicKnight);
        let b = CharacterDna::from_archetype(CharacterArchetype::StylizedExplorer);
        let mid = CharacterDna::blend(&a, &b, 0.5);
        assert!((mid.height_cm - (a.height_cm + b.height_cm) * 0.5).abs() < 1.0e-3);
    }
}
