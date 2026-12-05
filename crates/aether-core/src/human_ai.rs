//! Lifelike Human Autonomy, Physiology, Sensory Attention, Social Callouts & Live Skeletal Pose Driver.
//!
//! Designed for photorealistic survival and tactical-shooter worlds where NPCs and squadmates
//! breathe, blink, turn toward gunshots/voices, shiver in storms, seek shelter or campfire warmth,
//! coordinate via callouts, flinch from near-misses, rescue wounded allies, and drive real glTF
//! skeletons smoothly every frame.

use crate::animation::{JointPose, Skeleton};
use crate::character_ai::{
    AiPerception, Blackboard, Consideration, ResponseCurve, SensorConfig, UnifiedAiAgent,
    UtilityAction, UtilitySelector,
};
use crate::nav::recast3d::NavMesh3D;
use glam::{Quat, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanPhysiology {
    /// Heart rate in beats per minute (`65.0..=185.0`).
    pub heart_rate_bpm: f32,
    /// Acute fight-or-flight adrenaline (`0.0..=1.0`).
    pub adrenaline: f32,
    /// Accumulated physical exhaustion (`0.0..=1.0`).
    pub fatigue: f32,
    /// Continuous breathing cycle phase in radians.
    pub breath_phase_rad: f32,
    /// Chest expansion amplitude (`0.0..=1.0`).
    pub breath_depth: f32,
    /// Core body temperature in Celsius (`34.0..=39.5`).
    pub core_temp_c: f32,
    /// Cold-induced involuntary shivering (`0.0..=1.0`).
    pub shiver_intensity: f32,
    /// Exertion/heat skin perspiration (`0.0..=1.0`).
    pub sweat_wetness: f32,
    /// Incoming-fire combat suppression (`0.0..=1.0`).
    pub suppression: f32,
    /// Short-lived flinch impulse from near misses / explosions (`0.0..=1.0`).
    pub flinch_impulse: f32,
    /// Vital health (`0.0..=100.0`).
    pub health: f32,
}

impl Default for HumanPhysiology {
    fn default() -> Self {
        Self {
            heart_rate_bpm: 72.0,
            adrenaline: 0.05,
            fatigue: 0.05,
            breath_phase_rad: 0.0,
            breath_depth: 0.28,
            core_temp_c: 37.0,
            shiver_intensity: 0.0,
            sweat_wetness: 0.0,
            suppression: 0.0,
            flinch_impulse: 0.0,
            health: 100.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundStimulusKind {
    Gunshot,
    Explosion,
    Footstep,
    VoiceCallout,
    Thunder,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundStimulus {
    pub position: Vec3,
    pub loudness: f32,
    pub kind: SoundStimulusKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HumanBehaviorState {
    IdleObserving,
    Patrolling,
    SeekingShelter,
    WarmingAtFire,
    TakingCover,
    CornerPeeking,
    EngagingTarget,
    BoundingOverwatch,
    RevivingAlly,
    Flinching,
    Wounded,
}

impl HumanBehaviorState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::IdleObserving => "idle_observing",
            Self::Patrolling => "patrolling",
            Self::SeekingShelter => "seeking_shelter",
            Self::WarmingAtFire => "warming_at_fire",
            Self::TakingCover => "taking_cover",
            Self::CornerPeeking => "corner_peeking",
            Self::EngagingTarget => "engaging_target",
            Self::BoundingOverwatch => "bounding_overwatch",
            Self::RevivingAlly => "reviving_ally",
            Self::Flinching => "flinching",
            Self::Wounded => "wounded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocialCalloutKind {
    ContactBearing,
    ReloadingCoverMe,
    SeekingShelter,
    WarmingUp,
    MedicNeeded,
    CoveringYou,
    AllClear,
}

impl SocialCalloutKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ContactBearing => "contact_bearing",
            Self::ReloadingCoverMe => "reloading_cover_me",
            Self::SeekingShelter => "seeking_shelter",
            Self::WarmingUp => "warming_up",
            Self::MedicNeeded => "medic_needed",
            Self::CoveringYou => "covering_you",
            Self::AllClear => "all_clear",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SocialCallout {
    pub speaker_id: u32,
    pub kind: SocialCalloutKind,
    pub target_pos: Option<Vec3>,
    pub timestamp_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanAttention {
    pub look_target: Vec3,
    pub head_yaw_rad: f32,
    pub head_pitch_rad: f32,
    pub saccade_offset: [f32; 2],
    pub blink_timer_s: f32,
    pub blink_weight: f32,
    pub last_acoustic_pos: Option<Vec3>,
    pub alertness: f32,
}

impl Default for HumanAttention {
    fn default() -> Self {
        Self {
            look_target: Vec3::new(0.0, 1.6, 5.0),
            head_yaw_rad: 0.0,
            head_pitch_rad: 0.0,
            saccade_offset: [0.0, 0.0],
            blink_timer_s: 2.6,
            blink_weight: 0.0,
            last_acoustic_pos: None,
            alertness: 0.25,
        }
    }
}

/// Real-time procedural skeletal bone offsets layered cleanly onto any humanoid glTF rig.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HumanPoseDriver {
    pub hip_drop_m: f32,
    pub spine_pitch_rad: f32,
    pub spine_yaw_rad: f32,
    pub chest_breath_scale: f32,
    pub head_yaw_rad: f32,
    pub head_pitch_rad: f32,
    pub aim_pitch_rad: f32,
    pub right_arm_raise_rad: f32,
    pub left_arm_support_rad: f32,
    pub recoil_kick_rad: f32,
    pub shiver_jitter_rad: f32,
    pub blink_weight: f32,
}

#[derive(Clone, Debug)]
pub struct HumanAgent {
    pub id: u32,
    pub name: String,
    pub team: u8,
    pub position: Vec3,
    pub velocity: Vec3,
    pub facing_yaw_rad: f32,
    pub move_target: Option<Vec3>,
    pub physiology: HumanPhysiology,
    pub attention: HumanAttention,
    pub behavior: HumanBehaviorState,
    pub pose: HumanPoseDriver,
    pub callout_cooldown_s: f32,
    pub peek_phase_s: f32,
    pub recoil_kick_rad: f32,
}

impl HumanAgent {
    pub fn new(id: u32, name: impl Into<String>, team: u8, position: Vec3, facing_yaw_rad: f32) -> Self {
        let forward = Vec3::new(facing_yaw_rad.sin(), 0.0, facing_yaw_rad.cos());
        let attention = HumanAttention {
            look_target: position + Vec3::new(0.0, 1.55, 0.0) + forward * 6.0,
            // Stagger initial blink timers deterministically by agent id so people never blink in lockstep.
            blink_timer_s: 1.8 + ((id.wrapping_mul(73) % 100) as f32) * 0.032,
            ..HumanAttention::default()
        };
        Self {
            id,
            name: name.into(),
            team,
            position,
            velocity: Vec3::ZERO,
            facing_yaw_rad,
            move_target: None,
            physiology: HumanPhysiology {
                breath_phase_rad: (id as f32) * 1.17,
                ..HumanPhysiology::default()
            },
            attention,
            behavior: HumanBehaviorState::IdleObserving,
            pose: HumanPoseDriver::default(),
            callout_cooldown_s: 0.0,
            peek_phase_s: (id as f32) * 0.85,
            recoil_kick_rad: 0.0,
        }
    }

    pub fn inject_flinch(&mut self, intensity: f32) {
        self.physiology.flinch_impulse = (self.physiology.flinch_impulse + intensity.max(0.0)).clamp(0.0, 1.0);
        self.physiology.adrenaline = (self.physiology.adrenaline + intensity * 0.45).clamp(0.0, 1.0);
        self.physiology.suppression = (self.physiology.suppression + intensity * 0.5).clamp(0.0, 1.0);
    }

    pub fn inject_recoil(&mut self, kick_rad: f32) {
        self.recoil_kick_rad = (self.recoil_kick_rad + kick_rad.max(0.0)).clamp(0.0, 0.35);
    }

    pub fn apply_damage(&mut self, dmg: f32) {
        self.physiology.health = (self.physiology.health - dmg.max(0.0)).clamp(0.0, 100.0);
        self.inject_flinch(0.75);
        if self.physiology.health <= 30.0 {
            self.behavior = HumanBehaviorState::Wounded;
        }
    }
}

impl UnifiedAiAgent for HumanAgent {
    fn agent_id(&self) -> u32 {
        self.id
    }

    fn position(&self) -> Vec3 {
        self.position
    }

    fn forward(&self) -> Vec3 {
        Vec3::new(self.facing_yaw_rad.sin(), 0.0, self.facing_yaw_rad.cos())
    }

    fn write_blackboard(&self, bb: &mut Blackboard) {
        bb.floats.insert("health".into(), self.physiology.health);
        bb.floats.insert("adrenaline".into(), self.physiology.adrenaline);
        bb.floats.insert("suppression".into(), self.physiology.suppression);
        bb.floats.insert("flinch".into(), self.physiology.flinch_impulse);
        bb.floats.insert("core_temp_c".into(), self.physiology.core_temp_c);
    }

    fn apply_decision(&mut self, action: &str, bb: &Blackboard) {
        match action {
            "wounded" => {
                self.behavior = HumanBehaviorState::Wounded;
                self.move_target = None;
            }
            "flinch" => {
                self.behavior = HumanBehaviorState::Flinching;
            }
            "revive_ally" => {
                self.behavior = HumanBehaviorState::RevivingAlly;
                if let Some(&pos) = bb.vec3s.get("wounded_ally_pos") {
                    self.move_target = Some(pos);
                }
            }
            "take_cover" => {
                self.behavior = HumanBehaviorState::TakingCover;
                if let Some(&pos) = bb.vec3s.get("nearest_cover_pos") {
                    self.move_target = Some(pos);
                }
            }
            "corner_peek" => {
                self.behavior = HumanBehaviorState::CornerPeeking;
            }
            "engage" => {
                self.behavior = HumanBehaviorState::EngagingTarget;
                if let Some(&pos) = bb.vec3s.get("nearest_threat_pos") {
                    self.move_target = Some(pos);
                }
            }
            "bound_overwatch" => {
                self.behavior = HumanBehaviorState::BoundingOverwatch;
                if let Some(&pos) = bb.vec3s.get("nearest_cover_pos") {
                    self.move_target = Some(pos);
                }
            }
            "seek_shelter" => {
                self.behavior = HumanBehaviorState::SeekingShelter;
                if let Some(&pos) = bb.vec3s.get("nearest_shelter_pos") {
                    self.move_target = Some(pos);
                }
            }
            "warm_at_fire" => {
                self.behavior = HumanBehaviorState::WarmingAtFire;
                if let Some(&pos) = bb.vec3s.get("nearest_fire_pos") {
                    self.move_target = Some(pos);
                }
            }
            _ => {
                self.behavior = HumanBehaviorState::IdleObserving;
                self.move_target = None;
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HumanAutonomySystem {
    pub agents: Vec<HumanAgent>,
    pub sim_time_s: f32,
    perceptions: HashMap<u32, AiPerception>,
}

impl HumanAutonomySystem {
    pub fn new() -> Self {
        Self {
            agents: Vec::new(),
            sim_time_s: 0.0,
            perceptions: HashMap::new(),
        }
    }

    pub fn agent_perception(&self, agent_id: u32) -> Option<&AiPerception> {
        self.perceptions.get(&agent_id)
    }

    pub fn add_agent(&mut self, agent: HumanAgent) -> usize {
        let idx = self.agents.len();
        self.agents.push(agent);
        idx
    }

    /// Advance all lifelike human agents by `dt_s` seconds and return any emitted vocal callouts.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt_s: f32,
        weather_rain: f32,
        weather_snow: f32,
        ambient_temp_c: f32,
        shelter_positions: &[Vec3],
        campfire_positions: &[Vec3],
        cover_positions: &[Vec3],
        threats: &[Vec3],
        sounds: &[SoundStimulus],
    ) -> Vec<SocialCallout> {
        let dt = dt_s.clamp(1.0e-4, 0.25);
        self.sim_time_s += dt;
        let rain = weather_rain.clamp(0.0, 1.0);
        let snow = weather_snow.clamp(0.0, 1.0);
        let harsh_weather = (rain * 0.85 + snow).clamp(0.0, 1.0);

        // Snapshot wounded teammates so healthy allies can detect and rescue them without borrow conflicts.
        let wounded_allies: Vec<(u32, u8, Vec3)> = self
            .agents
            .iter()
            .filter(|a| a.physiology.health > 0.0 && a.physiology.health <= 30.0)
            .map(|a| (a.id, a.team, a.position))
            .collect();

        let mut callouts = Vec::new();
        let sim_t = self.sim_time_s;

        for agent in &mut self.agents {
            agent.callout_cooldown_s = (agent.callout_cooldown_s - dt).max(0.0);
            agent.peek_phase_s += dt;
            agent.recoil_kick_rad *= (-dt * 12.0).exp();

            // 1. Acoustic localization & flinch reaction.
            let mut strongest_sound: Option<(f32, SoundStimulus)> = None;
            for &s in sounds {
                let dist = agent.position.distance(s.position).max(0.25);
                let perceived = s.loudness / (1.0 + dist * 0.14);
                if perceived > 0.18 {
                    let is_better = strongest_sound.is_none_or(|(best, _)| perceived > best);
                    if is_better {
                        strongest_sound = Some((perceived, s));
                    }
                    if matches!(s.kind, SoundStimulusKind::Gunshot | SoundStimulusKind::Explosion)
                        && dist < 12.0
                    {
                        let shock = ((1.0 - dist / 12.0) * s.loudness * 0.45).clamp(0.0, 0.85);
                        agent.physiology.adrenaline =
                            (agent.physiology.adrenaline + shock * dt * 3.5).clamp(0.0, 1.0);
                        agent.physiology.suppression =
                            (agent.physiology.suppression + shock * dt * 2.5).clamp(0.0, 1.0);
                        if dist < 5.5 && s.loudness >= 0.7 {
                            agent.physiology.flinch_impulse =
                                agent.physiology.flinch_impulse.max((shock * 0.9).clamp(0.2, 0.95));
                        }
                    }
                }
            }
            if let Some((strength, stim)) = strongest_sound {
                agent.attention.last_acoustic_pos = Some(stim.position);
                agent.attention.alertness =
                    (agent.attention.alertness + strength * dt * 2.0).clamp(0.0, 1.0);
            } else {
                agent.attention.alertness = (agent.attention.alertness - dt * 0.12).clamp(0.15, 1.0);
            }

            // 2. Nearest shelter, campfire, cover, threat, and wounded ally.
            let nearest_shelter = nearest_point(agent.position, shelter_positions);
            let nearest_fire = nearest_point(agent.position, campfire_positions);
            let nearest_cover = nearest_point(agent.position, cover_positions);
            let nearest_threat = nearest_point(agent.position, threats);
            let nearest_wounded_ally = wounded_allies
                .iter()
                .filter(|&&(wid, team, _)| wid != agent.id && team == agent.team)
                .min_by(|a, b| {
                    agent
                        .position
                        .distance_squared(a.2)
                        .total_cmp(&agent.position.distance_squared(b.2))
                })
                .map(|&(wid, _, pos)| (wid, pos, agent.position.distance(pos)));

            let in_shelter = nearest_shelter.is_some_and(|(_, d)| d <= 2.4);
            let near_fire = nearest_fire.is_some_and(|(_, d)| d <= 2.8);

            // 3. Context-sensitive lifelike behavior selection.
            let prev_behavior = agent.behavior;
            if agent.physiology.health <= 30.0 {
                agent.behavior = HumanBehaviorState::Wounded;
                agent.move_target = None;
                if agent.callout_cooldown_s <= 0.0 {
                    callouts.push(SocialCallout {
                        speaker_id: agent.id,
                        kind: SocialCalloutKind::MedicNeeded,
                        target_pos: Some(agent.position),
                        timestamp_s: sim_t,
                    });
                    agent.callout_cooldown_s = 5.0;
                }
            } else if agent.physiology.flinch_impulse > 0.45 {
                agent.behavior = HumanBehaviorState::Flinching;
            } else if let Some((_, ally_pos, ally_dist)) = nearest_wounded_ally {
                agent.behavior = HumanBehaviorState::RevivingAlly;
                agent.move_target = if ally_dist > 1.1 { Some(ally_pos) } else { None };
                if prev_behavior != HumanBehaviorState::RevivingAlly && agent.callout_cooldown_s <= 0.0 {
                    callouts.push(SocialCallout {
                        speaker_id: agent.id,
                        kind: SocialCalloutKind::MedicNeeded,
                        target_pos: Some(ally_pos),
                        timestamp_s: sim_t,
                    });
                    agent.callout_cooldown_s = 4.5;
                }
            } else if let Some((threat_pos, threat_dist)) = nearest_threat {
                if threat_dist < 42.0 {
                    agent.physiology.adrenaline =
                        (agent.physiology.adrenaline + dt * 0.55).clamp(0.0, 1.0);
                    if agent.physiology.suppression > 0.55 {
                        agent.behavior = HumanBehaviorState::TakingCover;
                        agent.move_target = nearest_cover.map(|(p, _)| p);
                    } else if nearest_cover.is_some_and(|(_, d)| d < 2.2) {
                        let peek_wave = (agent.peek_phase_s * 1.15).sin();
                        agent.behavior = if peek_wave > 0.15 {
                            HumanBehaviorState::EngagingTarget
                        } else {
                            HumanBehaviorState::CornerPeeking
                        };
                        agent.move_target = None;
                    } else if threat_dist > 16.0 && (agent.id % 2 == 0) {
                        agent.behavior = HumanBehaviorState::BoundingOverwatch;
                        agent.move_target = nearest_cover.map(|(p, _)| p);
                    } else {
                        agent.behavior = HumanBehaviorState::EngagingTarget;
                        agent.move_target = None;
                    }
                    if !matches!(
                        prev_behavior,
                        HumanBehaviorState::EngagingTarget
                            | HumanBehaviorState::CornerPeeking
                            | HumanBehaviorState::TakingCover
                            | HumanBehaviorState::BoundingOverwatch
                    ) && agent.callout_cooldown_s <= 0.0
                    {
                        callouts.push(SocialCallout {
                            speaker_id: agent.id,
                            kind: SocialCalloutKind::ContactBearing,
                            target_pos: Some(threat_pos),
                            timestamp_s: sim_t,
                        });
                        agent.callout_cooldown_s = 4.0;
                    }
                } else {
                    agent.behavior = HumanBehaviorState::IdleObserving;
                }
            } else if harsh_weather > 0.45 || ambient_temp_c < 4.0 {
                if near_fire {
                    agent.behavior = HumanBehaviorState::WarmingAtFire;
                    agent.move_target = None;
                    if prev_behavior != HumanBehaviorState::WarmingAtFire && agent.callout_cooldown_s <= 0.0 {
                        callouts.push(SocialCallout {
                            speaker_id: agent.id,
                            kind: SocialCalloutKind::WarmingUp,
                            target_pos: nearest_fire.map(|(p, _)| p),
                            timestamp_s: sim_t,
                        });
                        agent.callout_cooldown_s = 6.0;
                    }
                } else if !in_shelter {
                    if let Some((shelter_pos, _)) = nearest_shelter {
                        agent.behavior = HumanBehaviorState::SeekingShelter;
                        agent.move_target = Some(shelter_pos);
                        if prev_behavior != HumanBehaviorState::SeekingShelter && agent.callout_cooldown_s <= 0.0 {
                            callouts.push(SocialCallout {
                                speaker_id: agent.id,
                                kind: SocialCalloutKind::SeekingShelter,
                                target_pos: Some(shelter_pos),
                                timestamp_s: sim_t,
                            });
                            agent.callout_cooldown_s = 6.0;
                        }
                    } else if let Some((fire_pos, _)) = nearest_fire {
                        agent.behavior = HumanBehaviorState::WarmingAtFire;
                        agent.move_target = Some(fire_pos);
                    } else {
                        agent.behavior = HumanBehaviorState::IdleObserving;
                    }
                } else {
                    agent.behavior = HumanBehaviorState::IdleObserving;
                    agent.move_target = None;
                }
            } else {
                agent.behavior = HumanBehaviorState::IdleObserving;
                agent.move_target = None;
            }

            // 4. Locomotion steering toward move_target.
            let mut move_speed = 0.0f32;
            if let Some(target) = agent.move_target {
                let to_target = Vec3::new(target.x - agent.position.x, 0.0, target.z - agent.position.z);
                let dist = to_target.length();
                if dist > 0.35 {
                    let desired_speed = match agent.behavior {
                        HumanBehaviorState::TakingCover
                        | HumanBehaviorState::BoundingOverwatch
                        | HumanBehaviorState::RevivingAlly => 3.6,
                        HumanBehaviorState::SeekingShelter => 2.4,
                        _ => 1.5,
                    };
                    let dir = to_target / dist;
                    let step_len = (desired_speed * dt).min(dist);
                    agent.velocity = dir * (step_len / dt);
                    agent.position += dir * step_len;
                    move_speed = desired_speed;
                    let target_yaw = dir.x.atan2(dir.z);
                    agent.facing_yaw_rad = lerp_angle(agent.facing_yaw_rad, target_yaw, (dt * 6.0).clamp(0.0, 1.0));
                } else {
                    agent.velocity = Vec3::ZERO;
                }
            } else {
                agent.velocity = Vec3::ZERO;
            }

            // 5. Physiology: heart rate, breathing, thermoregulation, suppression/flinch decay.
            let combat_stress = if matches!(
                agent.behavior,
                HumanBehaviorState::EngagingTarget
                    | HumanBehaviorState::TakingCover
                    | HumanBehaviorState::CornerPeeking
                    | HumanBehaviorState::BoundingOverwatch
                    | HumanBehaviorState::Flinching
            ) {
                0.75
            } else {
                0.0
            };
            let target_adrenaline = (combat_stress + agent.physiology.suppression * 0.45).clamp(0.0, 1.0);
            let adren_rate = if target_adrenaline > agent.physiology.adrenaline { 2.4 } else { 0.35 };
            agent.physiology.adrenaline += (target_adrenaline - agent.physiology.adrenaline) * (dt * adren_rate).clamp(0.0, 1.0);

            let exertion = (move_speed / 4.0).clamp(0.0, 1.0);
            agent.physiology.fatigue = (agent.physiology.fatigue + (exertion * 0.06 - 0.025) * dt).clamp(0.0, 1.0);

            let target_hr = (68.0
                + agent.physiology.adrenaline * 82.0
                + exertion * 28.0
                + agent.physiology.fatigue * 14.0)
                .clamp(65.0, 185.0);
            let hr_rate = if target_hr > agent.physiology.heart_rate_bpm { 1.8 } else { 0.45 };
            agent.physiology.heart_rate_bpm = (agent.physiology.heart_rate_bpm
                + (target_hr - agent.physiology.heart_rate_bpm) * (dt * hr_rate).clamp(0.0, 1.0))
                .clamp(65.0, 185.0);

            // Breath frequency scales naturally with heart rate (14 -> 38 breaths/min).
            let breaths_per_sec = 0.23 + ((agent.physiology.heart_rate_bpm - 65.0) / 120.0) * 0.40;
            agent.physiology.breath_phase_rad =
                (agent.physiology.breath_phase_rad + dt * breaths_per_sec * std::f32::consts::TAU)
                    .rem_euclid(std::f32::consts::TAU);
            agent.physiology.breath_depth =
                (0.25 + ((agent.physiology.heart_rate_bpm - 65.0) / 120.0) * 0.65).clamp(0.2, 1.0);

            // Thermoregulation: cold rain/snow chills unless sheltered or warming by fire.
            let exposure = if in_shelter { 0.15 } else { 1.0 };
            let fire_warmth = if near_fire { 16.0 } else { 0.0 };
            let effective_temp = ambient_temp_c + fire_warmth - (rain * 6.0 + snow * 9.0) * exposure;
            let temp_delta = if effective_temp < 10.0 {
                -(10.0 - effective_temp) * 0.012
            } else if effective_temp > 26.0 {
                (effective_temp - 26.0) * 0.008
            } else {
                (37.0 - agent.physiology.core_temp_c) * 0.08
            };
            agent.physiology.core_temp_c =
                (agent.physiology.core_temp_c + temp_delta * dt).clamp(34.0, 39.5);

            let cold_drive = ((10.0 - effective_temp) / 18.0).clamp(0.0, 1.0);
            let target_shiver = if near_fire || in_shelter {
                0.0
            } else {
                (cold_drive * 0.85 + ((36.7 - agent.physiology.core_temp_c).max(0.0) * 0.6)).clamp(0.0, 1.0)
            };
            agent.physiology.shiver_intensity +=
                (target_shiver - agent.physiology.shiver_intensity) * (dt * 1.5).clamp(0.0, 1.0);
            agent.physiology.sweat_wetness = ((effective_temp - 24.0) / 16.0 + exertion * 0.45).clamp(0.0, 1.0);

            agent.physiology.suppression = (agent.physiology.suppression - dt * 0.35).clamp(0.0, 1.0);
            agent.physiology.flinch_impulse = (agent.physiology.flinch_impulse - dt * 2.4).clamp(0.0, 1.0);

            // 6. Attention, gaze look-at, saccades, and natural blinking.
            let eye_pos = agent.position + Vec3::new(0.0, 1.58, 0.0);
            let desired_look = if let Some((t_pos, _)) = nearest_threat {
                t_pos + Vec3::new(0.0, 1.35, 0.0)
            } else if let Some(acoustic) = agent.attention.last_acoustic_pos {
                acoustic + Vec3::new(0.0, 1.2, 0.0)
            } else if let Some((fire_pos, _)) = nearest_fire.filter(|_| near_fire) {
                fire_pos + Vec3::new(0.0, 0.35, 0.0)
            } else {
                let fwd = Vec3::new(agent.facing_yaw_rad.sin(), 0.0, agent.facing_yaw_rad.cos());
                eye_pos + fwd * 6.0
            };
            agent.attention.look_target = agent
                .attention
                .look_target
                .lerp(desired_look, (dt * 6.5).clamp(0.0, 1.0));

            let to_look = (agent.attention.look_target - eye_pos).normalize_or_zero();
            let world_look_yaw = to_look.x.atan2(to_look.z);
            let rel_yaw = wrap_angle(world_look_yaw - agent.facing_yaw_rad).clamp(-1.05, 1.05);
            let rel_pitch = to_look.y.clamp(-0.65, 0.65).asin().clamp(-0.55, 0.55);
            agent.attention.head_yaw_rad +=
                (rel_yaw - agent.attention.head_yaw_rad) * (dt * 8.0).clamp(0.0, 1.0);
            agent.attention.head_pitch_rad +=
                (rel_pitch - agent.attention.head_pitch_rad) * (dt * 8.0).clamp(0.0, 1.0);

            // Subtle micro-saccades + periodic natural blinking (~0.14s blink every ~3.4s).
            agent.attention.saccade_offset = [
                (sim_t * 2.7 + agent.id as f32).sin() * 0.035,
                (sim_t * 1.9 + agent.id as f32 * 1.7).cos() * 0.02,
            ];
            agent.attention.blink_timer_s -= dt;
            if agent.attention.blink_timer_s <= 0.0 {
                // Blink duration 0.14s, then schedule next blink 3.0..4.8s later.
                let next_interval = 3.0 + (((agent.id as f32 * 1.37 + sim_t).sin() * 0.5 + 0.5) * 1.8);
                agent.attention.blink_timer_s = next_interval;
                agent.attention.blink_weight = 1.0;
            } else {
                agent.attention.blink_weight = (agent.attention.blink_weight - dt * 7.5).clamp(0.0, 1.0);
            }

            // 7. Compute smooth HumanPoseDriver for live skeletal animation.
            let breath_wave = agent.physiology.breath_phase_rad.sin();
            let crouch_target = match agent.behavior {
                HumanBehaviorState::TakingCover | HumanBehaviorState::RevivingAlly => 0.34,
                HumanBehaviorState::CornerPeeking => 0.22,
                HumanBehaviorState::Wounded => 0.52,
                HumanBehaviorState::Flinching => 0.16,
                _ => 0.0,
            };
            let aim_active = matches!(
                agent.behavior,
                HumanBehaviorState::EngagingTarget
                    | HumanBehaviorState::CornerPeeking
                    | HumanBehaviorState::BoundingOverwatch
            );
            let shiver = if agent.physiology.shiver_intensity > 0.05 {
                (sim_t * 36.0 + agent.id as f32 * 2.1).sin() * 0.032 * agent.physiology.shiver_intensity
            } else {
                0.0
            };
            let target_spine_pitch = match agent.behavior {
                HumanBehaviorState::TakingCover => 0.28,
                HumanBehaviorState::WarmingAtFire => 0.18,
                HumanBehaviorState::Flinching => -0.14 * agent.physiology.flinch_impulse,
                HumanBehaviorState::Wounded => 0.38,
                HumanBehaviorState::EngagingTarget => 0.08,
                _ => 0.02,
            } + breath_wave * 0.025 * agent.physiology.breath_depth
                - agent.recoil_kick_rad * 0.45;
            let target_spine_yaw = if agent.behavior == HumanBehaviorState::CornerPeeking {
                0.24 * (agent.peek_phase_s * 1.15).sin()
            } else {
                agent.attention.head_yaw_rad * 0.32
            };

            let smooth = (dt * 10.0).clamp(0.0, 1.0);
            agent.pose.hip_drop_m += (crouch_target - agent.pose.hip_drop_m) * smooth;
            agent.pose.spine_pitch_rad += (target_spine_pitch - agent.pose.spine_pitch_rad) * smooth;
            agent.pose.spine_yaw_rad += (target_spine_yaw - agent.pose.spine_yaw_rad) * smooth;
            agent.pose.chest_breath_scale = 1.0 + breath_wave * 0.032 * agent.physiology.breath_depth;
            agent.pose.head_yaw_rad = agent.attention.head_yaw_rad * 0.68;
            agent.pose.head_pitch_rad = agent.attention.head_pitch_rad + shiver * 0.5;
            agent.pose.aim_pitch_rad = if aim_active { agent.attention.head_pitch_rad } else { 0.0 };
            let target_r_arm = if aim_active { 1.15 } else if agent.behavior == HumanBehaviorState::WarmingAtFire { 0.65 } else { 0.0 };
            let target_l_arm = if aim_active { 1.05 } else if agent.behavior == HumanBehaviorState::WarmingAtFire { 0.65 } else { 0.0 };
            agent.pose.right_arm_raise_rad += (target_r_arm - agent.pose.right_arm_raise_rad) * smooth;
            agent.pose.left_arm_support_rad += (target_l_arm - agent.pose.left_arm_support_rad) * smooth;
            agent.pose.recoil_kick_rad = agent.recoil_kick_rad;
            agent.pose.shiver_jitter_rad = shiver;
            agent.pose.blink_weight = agent.attention.blink_weight;
        }

        callouts
    }

    /// Build the default Utility AI brain scoring combat cover, ally rescue, shelter, warmth, and engagement.
    pub fn default_utility_brain() -> UtilitySelector {
        UtilitySelector::new(vec![
            UtilityAction::new(
                "wounded",
                2.5,
                vec![Consideration::new("health", 30.0, 31.0, ResponseCurve::Step(0.5), true)],
            ),
            UtilityAction::new(
                "flinch",
                2.2,
                vec![Consideration::new("flinch", 0.44, 0.45, ResponseCurve::Step(0.95), false)],
            ),
            UtilityAction::new(
                "revive_ally",
                1.8,
                vec![
                    Consideration::new("has_wounded_ally", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                    Consideration::new("wounded_ally_dist", 0.0, 25.0, ResponseCurve::Linear, true),
                ],
            ),
            UtilityAction::new(
                "take_cover",
                1.6,
                vec![
                    Consideration::new("has_cover", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                    Consideration::new("suppression", 0.25, 0.9, ResponseCurve::Linear, false),
                ],
            ),
            UtilityAction::new(
                "engage",
                1.35,
                vec![
                    Consideration::new("enemy_visible", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                    Consideration::new("suppression", 0.0, 0.85, ResponseCurve::Linear, true),
                ],
            ),
            UtilityAction::new(
                "seek_shelter",
                1.25,
                vec![
                    Consideration::new("harsh_weather", 0.35, 1.0, ResponseCurve::Linear, false),
                    Consideration::new("in_shelter", 0.0, 1.0, ResponseCurve::Step(0.5), true),
                    Consideration::new("has_shelter", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                ],
            ),
            UtilityAction::new(
                "warm_at_fire",
                1.15,
                vec![
                    Consideration::new("temperature_c", -5.0, 18.0, ResponseCurve::Linear, true),
                    Consideration::new("has_fire", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                ],
            ),
            UtilityAction::new("idle", 0.15, vec![]),
        ])
    }

    /// Unified autonomy step wiring [`AiPerception`] (with optional LOS callback),
    /// [`UtilitySelector`], and 3D [`NavMesh3D`] pathing (plus `rayon` physiology batching).
    #[allow(clippy::too_many_arguments)]
    pub fn step_unified(
        &mut self,
        dt_s: f32,
        weather_rain: f32,
        weather_snow: f32,
        ambient_temp_c: f32,
        shelter_positions: &[Vec3],
        campfire_positions: &[Vec3],
        cover_positions: &[Vec3],
        threats: &[Vec3],
        sounds: &[SoundStimulus],
        nav: Option<&NavMesh3D>,
        los: Option<&dyn Fn(Vec3, Vec3) -> bool>,
    ) -> Vec<SocialCallout> {
        let dt = dt_s.clamp(1.0e-4, 0.25);
        self.sim_time_s += dt;
        let rain = weather_rain.clamp(0.0, 1.0);
        let snow = weather_snow.clamp(0.0, 1.0);
        let harsh_weather = (rain * 0.85 + snow).clamp(0.0, 1.0);
        let sim_t = self.sim_time_s;

        let wounded_allies: Vec<(u32, u8, Vec3)> = self
            .agents
            .iter()
            .filter(|a| a.physiology.health > 0.0 && a.physiology.health <= 30.0)
            .map(|a| (a.id, a.team, a.position))
            .collect();

        let threat_candidates: Vec<(u32, Vec3)> = threats
            .iter()
            .enumerate()
            .map(|(i, &p)| (10_000 + i as u32, p))
            .collect();
        let sound_tuples: Vec<(u32, Vec3, f32)> = sounds
            .iter()
            .enumerate()
            .map(|(i, s)| (20_000 + i as u32, s.position, s.loudness))
            .collect();

        let mut callouts = Vec::new();
        let mut brain = Self::default_utility_brain();

        for agent in &mut self.agents {
            agent.callout_cooldown_s = (agent.callout_cooldown_s - dt).max(0.0);
            agent.peek_phase_s += dt;
            agent.recoil_kick_rad *= (-dt * 12.0).exp();

            let perc = self.perceptions.entry(agent.id).or_insert_with(|| {
                AiPerception::new(SensorConfig {
                    fov_deg: 130.0,
                    view_dist: 35.0,
                    hearing_dist: 24.0,
                    memory_sec: 4.0,
                })
            });
            let eye = agent.position + Vec3::new(0.0, 1.55, 0.0);
            let fwd = agent.forward();
            perc.update_with_los(eye, fwd, &threat_candidates, &sound_tuples, dt, |a, b| {
                los.is_none_or(|f| f(a, b + Vec3::new(0.0, 1.2, 0.0)))
            });

            let mut bb = Blackboard {
                clock: sim_t,
                ..Default::default()
            };
            perc.sync_to_blackboard(agent.position, &mut bb);
            agent.write_blackboard(&mut bb);
            bb.floats.insert("harsh_weather".into(), harsh_weather);
            bb.floats.insert("temperature_c".into(), ambient_temp_c);

            let nearest_shelter = nearest_point(agent.position, shelter_positions);
            let nearest_fire = nearest_point(agent.position, campfire_positions);
            let nearest_cover = nearest_point(agent.position, cover_positions);
            let in_shelter = nearest_shelter.is_some_and(|(_, d)| d <= 2.4);
            let _near_fire = nearest_fire.is_some_and(|(_, d)| d <= 2.8);

            bb.bools.insert("in_shelter".into(), in_shelter);
            bb.bools.insert("has_shelter".into(), nearest_shelter.is_some());
            bb.bools.insert("has_fire".into(), nearest_fire.is_some());
            bb.bools.insert("has_cover".into(), nearest_cover.is_some());
            if let Some((sp, _)) = nearest_shelter {
                bb.vec3s.insert("nearest_shelter_pos".into(), sp);
            }
            if let Some((fp, _)) = nearest_fire {
                bb.vec3s.insert("nearest_fire_pos".into(), fp);
            }
            if let Some((cp, _)) = nearest_cover {
                bb.vec3s.insert("nearest_cover_pos".into(), cp);
            }

            if let Some((_, pos, dist)) = wounded_allies
                .iter()
                .filter(|&&(wid, team, _)| wid != agent.id && team == agent.team)
                .min_by(|a, b| {
                    agent
                        .position
                        .distance_squared(a.2)
                        .total_cmp(&agent.position.distance_squared(b.2))
                })
                .map(|&(wid, _, pos)| (wid, pos, agent.position.distance(pos)))
            {
                bb.bools.insert("has_wounded_ally".into(), true);
                bb.vec3s.insert("wounded_ally_pos".into(), pos);
                bb.floats.insert("wounded_ally_dist".into(), dist);
            } else {
                bb.bools.insert("has_wounded_ally".into(), false);
            }

            let prev_behavior = agent.behavior;
            if let Some(action) = brain.select(&bb) {
                agent.apply_decision(&action, &bb);
            }

            if agent.behavior != prev_behavior && agent.callout_cooldown_s <= 0.0 {
                let kind = match agent.behavior {
                    HumanBehaviorState::Wounded => Some(SocialCalloutKind::MedicNeeded),
                    HumanBehaviorState::EngagingTarget => Some(SocialCalloutKind::ContactBearing),
                    HumanBehaviorState::TakingCover => Some(SocialCalloutKind::ReloadingCoverMe),
                    HumanBehaviorState::RevivingAlly => Some(SocialCalloutKind::CoveringYou),
                    HumanBehaviorState::SeekingShelter => Some(SocialCalloutKind::SeekingShelter),
                    _ => None,
                };
                if let Some(k) = kind {
                    callouts.push(SocialCallout {
                        speaker_id: agent.id,
                        kind: k,
                        target_pos: agent.move_target,
                        timestamp_s: sim_t,
                    });
                    agent.callout_cooldown_s = 3.5;
                }
            }

            // Navigate via 3D Recast NavMesh when provided
            let steer_goal = agent.move_target.map(|goal| {
                if let Some(nav3d) = nav {
                    if let Some(path) = nav3d.find_path(agent.position, goal, Vec3::new(2.0, 2.5, 2.0)) {
                        for &wp in &path.waypoints {
                            if agent.position.distance(wp) > 0.4 {
                                return wp;
                            }
                        }
                    }
                }
                goal
            });

            if let Some(target) = steer_goal {
                let to_t = Vec3::new(target.x - agent.position.x, 0.0, target.z - agent.position.z);
                let dist = to_t.length();
                if dist > 0.35 {
                    let speed = 3.2;
                    let dir = to_t / dist;
                    let step_len = (speed * dt).min(dist);
                    agent.velocity = dir * (step_len / dt);
                    agent.position += dir * step_len;
                    if (target.y - agent.position.y).abs() < 2.0 {
                        agent.position.y += (target.y - agent.position.y) * (dt * 6.0).clamp(0.0, 1.0);
                    }
                    let target_yaw = dir.x.atan2(dir.z);
                    agent.facing_yaw_rad =
                        lerp_angle(agent.facing_yaw_rad, target_yaw, (dt * 6.0).clamp(0.0, 1.0));
                } else {
                    agent.velocity = Vec3::ZERO;
                }
            } else {
                agent.velocity = Vec3::ZERO;
            }
        }

        // Parallel physiology update above batch threshold
        let update_phys = |agent: &mut HumanAgent| {
            let breaths_per_sec = 0.23 + ((agent.physiology.heart_rate_bpm - 65.0) / 120.0) * 0.40;
            agent.physiology.breath_phase_rad =
                (agent.physiology.breath_phase_rad + dt * breaths_per_sec * std::f32::consts::TAU)
                    .rem_euclid(std::f32::consts::TAU);
            agent.physiology.suppression = (agent.physiology.suppression - dt * 0.35).clamp(0.0, 1.0);
            agent.physiology.flinch_impulse = (agent.physiology.flinch_impulse - dt * 2.4).clamp(0.0, 1.0);
            agent.pose.chest_breath_scale =
                1.0 + agent.physiology.breath_phase_rad.sin() * 0.032 * agent.physiology.breath_depth;
        };
        if self.agents.len() >= 64 {
            self.agents.par_iter_mut().for_each(update_phys);
        } else {
            self.agents.iter_mut().for_each(update_phys);
        }

        callouts
    }
}

/// Layer live `HumanPoseDriver` overrides (breathing, head look-at, crouch, recoil, shiver, aiming)
/// onto a sampled `Skeleton`'s local `JointPose` array. Matches standard Mixamo / Ready Player Me /
/// humanoid glTF joint names case-insensitively and preserves normalized quaternions.
pub fn apply_human_pose_overrides(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    driver: &HumanPoseDriver,
) {
    let count = skeleton.joints.len().min(poses.len());
    for (i, p) in poses.iter_mut().enumerate().take(count) {
        let name = skeleton.joints[i].name.to_ascii_lowercase();
        if name.contains("hips") || name == "pelvis" {
            p.translation.y -= driver.hip_drop_m;
        } else if name.contains("spine2") || name.contains("chest") || name.contains("upperchest") {
            let delta = Quat::from_euler(
                glam::EulerRot::YXZ,
                driver.spine_yaw_rad * 0.55,
                driver.spine_pitch_rad * 0.55 + driver.shiver_jitter_rad,
                0.0,
            );
            p.rotation = (p.rotation * delta).normalize();
            let b = driver.chest_breath_scale.clamp(0.95, 1.06);
            p.scale = Vec3::new(p.scale.x * b, p.scale.y, p.scale.z * b);
        } else if name.contains("spine") {
            let delta = Quat::from_euler(
                glam::EulerRot::YXZ,
                driver.spine_yaw_rad * 0.45,
                driver.spine_pitch_rad * 0.45,
                0.0,
            );
            p.rotation = (p.rotation * delta).normalize();
        } else if name.contains("neck") {
            let delta = Quat::from_euler(
                glam::EulerRot::YXZ,
                driver.head_yaw_rad * 0.35,
                driver.head_pitch_rad * 0.35,
                0.0,
            );
            p.rotation = (p.rotation * delta).normalize();
        } else if name.contains("head") && !name.contains("end") && !name.contains("top") {
            let delta = Quat::from_euler(
                glam::EulerRot::YXZ,
                driver.head_yaw_rad * 0.65,
                driver.head_pitch_rad * 0.65,
                driver.shiver_jitter_rad * 0.5,
            );
            p.rotation = (p.rotation * delta).normalize();
        } else if (name.contains("rightarm") || name.contains("right_arm") || name.contains("upperarm_r"))
            && !name.contains("fore")
        {
            if driver.right_arm_raise_rad.abs() > 1.0e-3 || driver.recoil_kick_rad.abs() > 1.0e-3 {
                let delta = Quat::from_euler(
                    glam::EulerRot::XYZ,
                    -(driver.right_arm_raise_rad * 0.45 + driver.recoil_kick_rad),
                    driver.aim_pitch_rad * 0.35,
                    driver.shiver_jitter_rad,
                );
                p.rotation = (p.rotation * delta).normalize();
            }
        } else if (name.contains("leftarm") || name.contains("left_arm") || name.contains("upperarm_l"))
            && !name.contains("fore")
        {
            if driver.left_arm_support_rad.abs() > 1.0e-3 {
                let delta = Quat::from_euler(
                    glam::EulerRot::XYZ,
                    -(driver.left_arm_support_rad * 0.42 + driver.recoil_kick_rad * 0.7),
                    -driver.aim_pitch_rad * 0.25,
                    -driver.shiver_jitter_rad,
                );
                p.rotation = (p.rotation * delta).normalize();
            }
        } else if name.contains("upleg") || name.contains("thigh") {
            if driver.hip_drop_m > 0.02 {
                let bend = (driver.hip_drop_m * 1.65).clamp(0.0, 0.85);
                let delta = Quat::from_rotation_x(-bend);
                p.rotation = (p.rotation * delta).normalize();
            }
        } else if (name.contains("leg") || name.contains("calf") || name.contains("shin"))
            && !name.contains("up")
            && driver.hip_drop_m > 0.02
        {
            let bend = (driver.hip_drop_m * 2.2).clamp(0.0, 1.15);
            let delta = Quat::from_rotation_x(bend);
            p.rotation = (p.rotation * delta).normalize();
        }
    }
}

fn nearest_point(origin: Vec3, pts: &[Vec3]) -> Option<(Vec3, f32)> {
    pts.iter()
        .map(|&p| (p, origin.distance(p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    wrap_angle(a + wrap_angle(b - a) * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Joint;
    use glam::Mat4;

    fn sample_humanoid_skeleton() -> Skeleton {
        let names = [
            ("mixamorig:Hips", None),
            ("mixamorig:Spine", Some(0)),
            ("mixamorig:Spine2", Some(1)),
            ("mixamorig:Neck", Some(2)),
            ("mixamorig:Head", Some(3)),
            ("mixamorig:RightArm", Some(2)),
            ("mixamorig:LeftArm", Some(2)),
            ("mixamorig:LeftUpLeg", Some(0)),
            ("mixamorig:LeftLeg", Some(7)),
        ];
        let joints = names
            .iter()
            .enumerate()
            .map(|(i, &(name, parent))| Joint {
                name: name.to_string(),
                parent,
                rest_translation: Vec3::new(0.0, if i == 0 { 1.0 } else { 0.2 }, 0.0),
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            })
            .collect();
        Skeleton {
            joints,
            inverse_bind_matrices: vec![Mat4::IDENTITY; names.len()],
        }
    }

    #[test]
    fn heart_rate_and_breathing_escalate_under_gunfire_then_recover() {
        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(1, "Avery", 0, Vec3::ZERO, 0.0));
        let start_hr = sys.agents[0].physiology.heart_rate_bpm;

        let gunshot = [SoundStimulus {
            position: Vec3::new(4.0, 1.5, 4.0),
            loudness: 1.0,
            kind: SoundStimulusKind::Gunshot,
        }];
        let threats = [Vec3::new(10.0, 0.0, 8.0)];
        for _ in 0..40 {
            sys.step(0.05, 0.0, 0.0, 18.0, &[], &[], &[], &threats, &gunshot);
        }
        let combat_hr = sys.agents[0].physiology.heart_rate_bpm;
        let combat_breath = sys.agents[0].physiology.breath_depth;
        assert!(combat_hr > start_hr + 25.0, "combat_hr={combat_hr} start={start_hr}");
        assert!(combat_breath > 0.45, "combat_breath={combat_breath}");

        // Calm down with no threats or sounds.
        for _ in 0..120 {
            sys.step(0.1, 0.0, 0.0, 18.0, &[], &[], &[], &[], &[]);
        }
        assert!(
            sys.agents[0].physiology.heart_rate_bpm < combat_hr - 15.0,
            "heart rate should recover when safe"
        );
    }

    #[test]
    fn acoustic_gunshot_turns_head_and_blinks_naturally() {
        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(2, "Jordan", 0, Vec3::ZERO, 0.0));
        let sound_right = [SoundStimulus {
            position: Vec3::new(6.0, 1.6, 2.0),
            loudness: 0.9,
            kind: SoundStimulusKind::Gunshot,
        }];
        let mut saw_blink = false;
        for _ in 0..90 {
            sys.step(0.05, 0.0, 0.0, 18.0, &[], &[], &[], &[], &sound_right);
            if sys.agents[0].attention.blink_weight > 0.5 {
                saw_blink = true;
            }
        }
        assert!(
            sys.agents[0].attention.head_yaw_rad > 0.35,
            "head should turn toward gunshot on +X: yaw={}",
            sys.agents[0].attention.head_yaw_rad
        );
        assert!(saw_blink, "human should blink spontaneously over 4.5s");
    }

    #[test]
    fn storm_triggers_shelter_seeking_and_cold_shivering() {
        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(3, "Riley", 0, Vec3::ZERO, 0.0));
        let shelters = [Vec3::new(8.0, 0.0, 0.0)];
        let mut emitted_shelter_callout = false;
        for _ in 0..20 {
            let callouts = sys.step(0.1, 0.95, 0.4, -4.0, &shelters, &[], &[], &[], &[]);
            if callouts.iter().any(|c| c.kind == SocialCalloutKind::SeekingShelter) {
                emitted_shelter_callout = true;
            }
        }
        assert!(emitted_shelter_callout);
        assert_eq!(sys.agents[0].behavior, HumanBehaviorState::SeekingShelter);
        assert!(sys.agents[0].position.x > 1.5, "should move toward shelter");
        assert!(sys.agents[0].physiology.shiver_intensity > 0.2, "should shiver in -4C storm");
    }

    #[test]
    fn wounded_squadmate_triggers_revive_and_medic_callout() {
        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(10, "Medic", 1, Vec3::ZERO, 0.0));
        let mut wounded = HumanAgent::new(11, "Downed", 1, Vec3::new(4.0, 0.0, 0.0), 0.0);
        wounded.apply_damage(80.0);
        sys.add_agent(wounded);

        let callouts = sys.step(0.1, 0.0, 0.0, 16.0, &[], &[], &[], &[], &[]);
        assert_eq!(sys.agents[0].behavior, HumanBehaviorState::RevivingAlly);
        assert_eq!(sys.agents[1].behavior, HumanBehaviorState::Wounded);
        assert!(callouts.iter().any(|c| c.kind == SocialCalloutKind::MedicNeeded));
    }

    #[test]
    fn apply_human_pose_overrides_produces_valid_normalized_joints() {
        let skel = sample_humanoid_skeleton();
        let mut poses = skel.rest_poses();
        let driver = HumanPoseDriver {
            hip_drop_m: 0.25,
            spine_pitch_rad: 0.15,
            spine_yaw_rad: 0.20,
            chest_breath_scale: 1.03,
            head_yaw_rad: 0.45,
            head_pitch_rad: -0.10,
            aim_pitch_rad: 0.05,
            right_arm_raise_rad: 1.1,
            left_arm_support_rad: 1.0,
            recoil_kick_rad: 0.08,
            shiver_jitter_rad: 0.01,
            blink_weight: 0.5,
        };
        apply_human_pose_overrides(&skel, &mut poses, &driver);
        assert!((poses[0].translation.y - 0.75).abs() < 1e-4);
        assert!(poses[2].scale.x > 1.01);
        assert!(poses[4].rotation.angle_between(Quat::IDENTITY) > 0.1);
        for p in &poses {
            assert!(p.rotation.is_normalized());
            assert!(p.translation.is_finite());
            assert!(p.scale.is_finite());
        }
    }

    #[test]
    fn multi_step_simulation_stays_bounded_and_finite() {
        let mut sys = HumanAutonomySystem::new();
        for i in 0..4 {
            sys.add_agent(HumanAgent::new(
                i,
                format!("Survivor_{i}"),
                0,
                Vec3::new(i as f32 * 2.0, 0.0, 0.0),
                0.0,
            ));
        }
        let fire = [Vec3::new(1.0, 0.0, 2.0)];
        let cover = [Vec3::new(-3.0, 0.0, 0.0)];
        for step_i in 0..100 {
            let threats = if step_i % 30 < 15 {
                vec![Vec3::new(12.0, 0.0, 0.0)]
            } else {
                Vec::new()
            };
            sys.step(0.05, 0.8, 0.0, 5.0, &[], &fire, &cover, &threats, &[]);
        }
        for a in &sys.agents {
            assert!(a.position.is_finite());
            assert!((65.0..=185.0).contains(&a.physiology.heart_rate_bpm));
            assert!((0.0..=1.0).contains(&a.physiology.adrenaline));
            assert!((34.0..=39.5).contains(&a.physiology.core_temp_c));
            assert!(a.pose.head_yaw_rad.is_finite());
        }
    }

    #[test]
    fn human_autonomy_unified_utility_los_and_navmesh3d() {
        use crate::nav::recast3d::RecastConfig;
        let floor = [
            [Vec3::new(-10.0, 0.0, -10.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(10.0, 0.0, -10.0)],
            [Vec3::new(-10.0, 0.0, -10.0), Vec3::new(-10.0, 0.0, 10.0), Vec3::new(10.0, 0.0, 10.0)],
        ];
        let nav = NavMesh3D::build(
            RecastConfig {
                bounds_min: Vec3::new(-10.0, -1.0, -10.0),
                bounds_max: Vec3::new(10.0, 4.0, 10.0),
                cell_size: 0.5,
                cell_height: 0.2,
                tile_size: 20,
                ..RecastConfig::default()
            },
            &floor,
        );

        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(1, "Scout", 0, Vec3::ZERO, 0.0));
        let threat = [Vec3::new(0.0, 0.0, 8.0)];

        // Blocked LOS -> does not engage
        sys.step_unified(
            0.1,
            0.0,
            0.0,
            20.0,
            &[],
            &[],
            &[],
            &threat,
            &[],
            Some(&nav),
            Some(&|_, _| false),
        );
        assert_ne!(sys.agents[0].behavior, HumanBehaviorState::EngagingTarget);

        // Clear LOS -> engages threat and steers along NavMesh3D
        let callouts = sys.step_unified(
            0.1,
            0.0,
            0.0,
            20.0,
            &[],
            &[],
            &[],
            &threat,
            &[],
            Some(&nav),
            Some(&|_, _| true),
        );
        assert_eq!(sys.agents[0].behavior, HumanBehaviorState::EngagingTarget);
        assert!(callouts.iter().any(|c| c.kind == SocialCalloutKind::ContactBearing));
        assert!(sys.agents[0].position.z > 0.1);
    }

    #[test]
    fn step_unified_persists_perception_awareness_and_memory_across_ticks() {
        let mut sys = HumanAutonomySystem::new();
        sys.add_agent(HumanAgent::new(7, "Watcher", 0, Vec3::ZERO, 0.0));
        let threat = [Vec3::new(0.0, 0.0, 10.0)];

        // Tick 1: initial awareness = dt * 2.0 = 0.2
        sys.step_unified(0.1, 0.0, 0.0, 20.0, &[], &[], &[], &threat, &[], None, Some(&|_, _| true));
        let a1 = sys.agent_perception(7).unwrap().targets[&10_000].awareness;
        assert!((a1 - 0.2).abs() < 1e-4, "a1={a1}");

        // Ticks 2..=5: awareness accumulates across ticks to 1.0
        for _ in 0..4 {
            sys.step_unified(0.1, 0.0, 0.0, 20.0, &[], &[], &[], &threat, &[], None, Some(&|_, _| true));
        }
        let p_seen = sys.agent_perception(7).unwrap();
        assert!(p_seen.targets[&10_000].seen);
        assert!((p_seen.targets[&10_000].awareness - 1.0).abs() < 1e-4);

        // Occlude LOS for 1.5s (< memory_sec = 4.0s): target remains retained in memory
        for _ in 0..15 {
            sys.step_unified(0.1, 0.0, 0.0, 20.0, &[], &[], &[], &threat, &[], None, Some(&|_, _| false));
        }
        let p_mem = sys.agent_perception(7).unwrap();
        let remembered = p_mem.targets.get(&10_000).expect("occluded target must persist in memory");
        assert!(!remembered.seen);
        assert!(remembered.time_since_seen >= 1.4 && remembered.time_since_seen <= 1.6);

        // Occlude LOS for another 3.0s (total 4.5s > memory_sec = 4.0s): target expires
        for _ in 0..30 {
            sys.step_unified(0.1, 0.0, 0.0, 20.0, &[], &[], &[], &threat, &[], None, Some(&|_, _| false));
        }
        let p_expired = sys.agent_perception(7).unwrap();
        assert!(
            !p_expired.targets.contains_key(&10_000),
            "target must expire after memory_sec elapses"
        );
    }
}
