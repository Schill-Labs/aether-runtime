//! Pack state and shared tactics; world entities retain their own health and locomotion.

use super::archetype::PackTuning;
use crate::world_doc::EntityId;
use glam::{Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Lead,
    FlankLeft,
    FlankRight,
    RearLeft,
    RearRight,
}

const ROLES: [Role; 5] = [
    Role::Lead,
    Role::FlankLeft,
    Role::FlankRight,
    Role::RearLeft,
    Role::RearRight,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PackState {
    #[default]
    Idle,
    Encircle,
    Windup,
    Attack,
    Broken,
    Regroup,
}

#[derive(Clone, Copy, Debug)]
pub struct FearStimulus {
    pub position: Vec3,
    pub radius: f32,
    pub duration: f32,
}

impl FearStimulus {
    pub(super) fn is_valid(self) -> bool {
        self.position.is_finite()
            && self.radius.is_finite()
            && self.radius > 0.0
            && self.duration.is_finite()
            && self.duration > 0.0
    }

    pub fn contains(self, position: Vec3) -> bool {
        self.position.distance_squared(position) < self.radius * self.radius
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intent {
    Idle,
    Investigate(Vec3),
    Flank(Vec3),
    Windup(Vec3),
    Attack(Vec3),
    Scatter(Vec3),
    Regroup(Vec3),
}

impl Intent {
    pub fn destination(self) -> Option<Vec3> {
        match self {
            Self::Idle | Self::Windup(_) => None,
            Self::Investigate(p)
            | Self::Flank(p)
            | Self::Attack(p)
            | Self::Scatter(p)
            | Self::Regroup(p) => Some(p),
        }
    }
}

pub(super) struct Pack {
    pub members: Vec<EntityId>,
    pub tuning: PackTuning,
    pub state: PackState,
    pub focus: Vec3,
    pub approach: Vec3,
    pub target: Option<EntityId>,
    pub known: Vec3,
    pub regroup: Vec3,
    timer: f32,
    previous_health: f32,
    morale_armed: bool,
}

pub(super) struct PackSample {
    pub center: Vec3,
    pub target: Option<(EntityId, Vec3)>,
    pub nearest: f32,
    pub health_fraction: f32,
}

impl Pack {
    pub fn new(seed: u64, mut members: Vec<EntityId>, tuning: PackTuning) -> Self {
        members.sort_unstable();
        let mixed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let leader = ((mixed ^ (mixed >> 32)) % members.len() as u64) as usize;
        members.rotate_left(leader);
        Self {
            members,
            tuning,
            state: PackState::Idle,
            focus: Vec3::ZERO,
            approach: Vec3::Z,
            target: None,
            known: Vec3::ZERO,
            regroup: Vec3::ZERO,
            timer: 0.0,
            previous_health: 1.0,
            morale_armed: true,
        }
    }

    pub fn role(&self, index: usize) -> Role {
        ROLES[index]
    }

    pub fn step(&mut self, dt: f32, sample: PackSample) {
        let PackSample {
            center,
            target,
            nearest,
            health_fraction,
        } = sample;
        let hurt = health_fraction < self.previous_health - 1e-5;
        self.previous_health = health_fraction;
        if health_fraction > self.tuning.morale_break {
            self.morale_armed = true;
        }
        if self.morale_armed && hurt && health_fraction <= self.tuning.morale_break {
            self.morale_armed = false;
            self.state = PackState::Broken;
            let away = flat_direction(center - self.known, -self.approach);
            self.regroup = center + away * self.tuning.flee_distance;
            self.timer = self.tuning.regroup_seconds;
        }
        self.timer = (self.timer - dt).max(0.0);
        match self.state {
            PackState::Broken if self.timer == 0.0 => {
                self.state = PackState::Regroup;
                self.timer = self.tuning.regroup_seconds;
                return;
            }
            PackState::Broken => return,
            PackState::Regroup if self.timer > 0.0 => return,
            _ => {}
        }

        let Some((entity, point)) = target else {
            self.state = PackState::Idle;
            self.target = None;
            return;
        };
        if self.target != Some(entity) || matches!(self.state, PackState::Idle | PackState::Regroup)
        {
            self.approach = flat_direction(center - point, Vec3::Z);
            self.state = PackState::Encircle;
            self.timer = self.tuning.encircle_seconds;
        }
        self.target = Some(entity);
        self.known = point;
        self.focus = point;
        match self.state {
            PackState::Encircle
                if nearest <= self.tuning.rush_distance || hurt || self.timer == 0.0 =>
            {
                self.state = PackState::Windup;
                self.timer = self.tuning.windup_seconds;
            }
            PackState::Windup if self.timer == 0.0 => self.state = PackState::Attack,
            _ => {}
        }
    }

    pub fn intent(&self, index: usize, position: Vec3, fear: Option<FearStimulus>) -> Intent {
        let angle: f32 = match self.role(index) {
            Role::Lead => 0.0,
            Role::FlankLeft => -105.0,
            Role::FlankRight => 105.0,
            Role::RearLeft => -155.0,
            Role::RearRight => 155.0,
        };
        let radial = Quat::from_rotation_y(angle.to_radians()) * self.approach;
        if let Some(fear) = fear {
            let away = flat_direction(position - fear.position, radial);
            let fan = Quat::from_rotation_y(angle.to_radians() * 0.18) * away;
            return Intent::Scatter(position + fan * self.tuning.flee_distance);
        }
        match self.state {
            PackState::Idle => Intent::Idle,
            PackState::Encircle => Intent::Flank(self.focus + radial * self.tuning.circle_radius),
            PackState::Windup => Intent::Windup(self.focus),
            PackState::Attack => {
                Intent::Attack(self.focus + radial * self.tuning.attack_range * 0.65)
            }
            PackState::Broken => Intent::Scatter(self.regroup + radial * 1.5),
            PackState::Regroup => Intent::Regroup(self.regroup + radial * 1.5),
        }
    }
}

fn flat_direction(vector: Vec3, fallback: Vec3) -> Vec3 {
    let unit = Vec3::new(vector.x, 0.0, vector.z).normalize_or_zero();
    if unit == Vec3::ZERO {
        fallback
    } else {
        unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_ai::archetype::{load_archetypes, EXAMPLE_ARCHETYPES};

    #[test]
    fn stationary_target_eventually_triggers_rush_outside_attack_range() {
        let tune = load_archetypes(EXAMPLE_ARCHETYPES).unwrap()["example_quadruped"].pack;
        let mut pack = Pack::new(0, vec![EntityId(1), EntityId(2), EntityId(3)], tune);
        let sample = || PackSample {
            center: Vec3::X * tune.circle_radius,
            target: Some((EntityId(99), Vec3::ZERO)),
            nearest: tune.circle_radius,
            health_fraction: 1.0,
        };
        pack.step(0.05, sample());
        assert_eq!(pack.state, PackState::Encircle);
        pack.step(tune.encircle_seconds, sample());
        assert_eq!(pack.state, PackState::Windup);
        pack.step(tune.windup_seconds, sample());
        assert_eq!(pack.state, PackState::Attack);
    }

    #[test]
    fn pack_roles_time_a_rush_and_injury_breaks_morale_once() {
        let tune = load_archetypes(EXAMPLE_ARCHETYPES).unwrap()["example_quadruped"].pack;
        let ids = (0..4).map(EntityId).collect();
        let mut pack = Pack::new(11, ids, tune);
        let sample = |nearest, health| PackSample {
            center: Vec3::X * nearest,
            target: Some((EntityId(99), Vec3::ZERO)),
            nearest,
            health_fraction: health,
        };
        pack.step(0.05, sample(9.0, 1.0));
        assert_eq!(pack.state, PackState::Encircle);
        assert_ne!(
            pack.intent(1, Vec3::ZERO, None),
            pack.intent(2, Vec3::ZERO, None)
        );
        pack.step(0.05, sample(3.0, 1.0));
        assert_eq!(pack.state, PackState::Windup);
        pack.step(0.05, sample(3.0, 1.0));
        assert_eq!(pack.state, PackState::Windup);
        pack.step(tune.windup_seconds, sample(3.0, 1.0));
        assert_eq!(pack.state, PackState::Attack);
        pack.step(0.05, sample(3.0, 0.5));
        assert_eq!(pack.state, PackState::Broken);
        pack.step(tune.regroup_seconds, sample(3.0, 0.5));
        assert_eq!(pack.state, PackState::Regroup);
        pack.step(tune.regroup_seconds, sample(3.0, 0.5));
        assert_eq!(pack.state, PackState::Windup);
        let fear = FearStimulus {
            position: Vec3::ZERO,
            radius: 5.0,
            duration: 2.0,
        };
        let position = Vec3::X;
        assert!(fear.contains(position));
        assert!(!fear.contains(Vec3::X * 6.0));
        assert!(
            matches!(pack.intent(0, position, Some(fear)), Intent::Scatter(p) if p.x > position.x)
        );
    }
}
