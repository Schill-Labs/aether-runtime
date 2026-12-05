//! Gameplay quadruped movement and the animation handoff.

use super::archetype::Movement;
use crate::nav::avoidance::AvoidanceAgent;
use crate::nav::sectors::{AgentClass, LinkKind, PathStep};
use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gait {
    #[default]
    Idle,
    Walk,
    Trot,
    Run,
    Airborne,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocomotionState {
    pub velocity: Vec3,
    /// Signed yaw rate in radians per second.
    pub turn_rate: f32,
    pub gait: Gait,
    /// Normalized progress along an airborne link.
    pub leap_phase: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct GroundContact {
    pub position: Vec3,
    pub normal: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct Traversal {
    kind: LinkKind,
    start: Vec3,
    end: Vec3,
    duration: f32,
    elapsed: f32,
}

#[derive(Clone, Debug)]
pub struct Locomotion {
    position: Vec3,
    yaw: f32,
    state: LocomotionState,
    movement: Movement,
    class: AgentClass,
    traversal: Option<Traversal>,
}

impl Locomotion {
    pub fn new(position: Vec3, yaw: f32, movement: Movement, class: AgentClass) -> Self {
        Self {
            position,
            yaw,
            movement,
            class,
            state: LocomotionState::default(),
            traversal: None,
        }
    }

    pub fn position(&self) -> Vec3 {
        self.position
    }

    pub fn forward(&self) -> Vec3 {
        let (x, z) = self.yaw.sin_cos();
        Vec3::new(x, 0.0, z)
    }

    pub fn state(&self) -> LocomotionState {
        self.state
    }

    pub fn traversing(&self) -> bool {
        self.traversal.is_some()
    }

    pub(super) fn crossing_door(&self) -> bool {
        self.traversal
            .is_some_and(|travel| travel.kind == LinkKind::Door)
    }

    pub(super) fn cancel_door(&mut self) {
        if let Some(travel) = self
            .traversal
            .filter(|travel| travel.kind == LinkKind::Door)
        {
            self.position = travel.start;
            self.traversal = None;
        }
    }

    pub fn avoidance_sample(&self, id: u64, preferred: Vec2, max_speed: f32) -> AvoidanceAgent {
        AvoidanceAgent {
            id,
            position: self.position,
            velocity: Vec2::new(self.state.velocity.x, self.state.velocity.z),
            preferred,
            radius: self.class.radius,
            height: self.class.height,
            max_speed,
        }
    }

    /// Accept a typed nav link once its entry is reached and the body is facing along it.
    pub fn begin_traversal(&mut self, step: PathStep) -> bool {
        let PathStep::Traverse { kind, start, end } = step else {
            return false;
        };
        let delta = end - start;
        if self.traversing()
            || self.position.distance(start) > 0.08
            || !start.is_finite()
            || !end.is_finite()
            || (kind == LinkKind::Leap && delta.length() > self.class.leap_distance + 1e-4)
            || (kind == LinkKind::Drop && delta.y >= 0.0)
        {
            return false;
        }
        let horizontal = Vec3::new(delta.x, 0.0, delta.z);
        if kind == LinkKind::Door
            && delta.y.abs()
                > self.class.climb
                    + horizontal.length() * self.class.slope_degrees.to_radians().tan()
        {
            return false;
        }
        let horizontal = horizontal.normalize_or_zero();
        if horizontal != Vec3::ZERO && self.forward().dot(horizontal) < 0.999 {
            return false;
        }
        let speed = if kind == LinkKind::Door {
            self.movement.walk_speed
        } else {
            self.movement.run_speed
        };
        let duration = (delta.length() / speed).max(0.12);
        self.traversal = Some(Traversal {
            kind,
            start: self.position,
            end,
            duration,
            elapsed: 0.0,
        });
        true
    }

    /// Advance from the selected velocity, asking the world to constrain grounded motion.
    /// For a ground move, query must test the whole segment against terrain and static blockers.
    pub fn step(
        &mut self,
        dt: f32,
        velocity: Vec2,
        face: Option<Vec3>,
        ground: impl FnOnce(Vec3, Vec3) -> Option<GroundContact>,
    ) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let from = self.position;
        self.state = LocomotionState::default();
        if let Some(traversal) = &mut self.traversal {
            traversal.elapsed += dt;
            let phase = (traversal.elapsed / traversal.duration).min(1.0);
            self.position = traversal.start.lerp(traversal.end, phase);
            match traversal.kind {
                LinkKind::Leap => {
                    self.position.y += 4.0 * self.movement.leap_arc_height * phase * (1.0 - phase)
                }
                LinkKind::Drop => {
                    self.position.y =
                        traversal.start.y + (traversal.end.y - traversal.start.y) * phase * phase
                }
                LinkKind::Door => {}
            }
            if traversal.kind == LinkKind::Door {
                if let Some(contact) = ground(from, self.position) {
                    self.position = contact.position;
                    self.state.gait = Gait::Walk;
                } else {
                    self.position = from;
                    self.traversal = None;
                    return;
                }
            } else {
                self.state.gait = Gait::Airborne;
                self.state.leap_phase = Some(phase);
            }
            if phase == 1.0 {
                self.traversal = None;
            }
        } else {
            let desired = if velocity.length_squared() > 1e-8 {
                velocity
            } else {
                face.map_or(Vec2::ZERO, |target| {
                    Vec2::new(target.x - from.x, target.z - from.z)
                })
            };
            let error = if desired.length_squared() > 1e-8 {
                let difference = desired.x.atan2(desired.y) - self.yaw;
                difference.sin().atan2(difference.cos())
            } else {
                0.0
            };
            let turn_limit = self.movement.turn_degrees_per_second.to_radians() * dt;
            let turn = error.clamp(-turn_limit, turn_limit);
            self.yaw += turn;
            self.state.turn_rate = turn / dt;
            if velocity.length_squared() > 1e-8 && (error - turn).abs() < 1e-4 {
                let displacement = velocity.clamp_length_max(self.movement.run_speed) * dt;
                let to = from + Vec3::new(displacement.x, 0.0, displacement.y);
                if let Some(contact) = ground(from, to) {
                    if contact.position.is_finite()
                        && contact.normal.y >= self.class.slope_degrees.to_radians().cos()
                    {
                        self.position = contact.position;
                        let speed = displacement.length() / dt;
                        self.state.gait = if speed <= self.movement.walk_speed + 1e-4 {
                            Gait::Walk
                        } else if speed <= self.movement.trot_speed + 1e-4 {
                            Gait::Trot
                        } else {
                            Gait::Run
                        };
                    }
                }
            }
        }
        self.state.velocity = (self.position - from) / dt;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_ai::archetype::{load_archetypes, EXAMPLE_ARCHETYPES};

    fn controller(yaw: f32) -> Locomotion {
        let archetypes = load_archetypes(EXAMPLE_ARCHETYPES).unwrap();
        let def = &archetypes["example_quadruped"];
        Locomotion::new(Vec3::ZERO, yaw, def.movement, def.navigation)
    }

    #[test]
    fn limits_speed_turn_and_ground_slope() {
        let mut mover = controller(0.0);
        let dt = 0.1;
        let flat = |_, position| {
            Some(GroundContact {
                position,
                normal: Vec3::Y,
            })
        };
        mover.step(dt, Vec2::X * 100.0, None, flat);
        assert!(
            (mover.state.turn_rate - mover.movement.turn_degrees_per_second.to_radians()).abs()
                < 1e-4
        );
        assert_eq!(mover.position(), Vec3::ZERO);
        for _ in 0..9 {
            mover.step(dt, Vec2::X * 100.0, None, flat);
        }
        assert!((mover.state.velocity.length() - mover.movement.run_speed).abs() < 1e-4);
        assert_eq!(mover.state.gait, Gait::Run);
        let before = mover.position();
        mover.step(dt, Vec2::X, None, |_, position| {
            Some(GroundContact {
                position,
                normal: Vec3::X,
            })
        });
        assert_eq!(mover.position(), before);
        assert_eq!(mover.state.gait, Gait::Idle);
    }

    #[test]
    fn follows_six_metre_link_and_reports_midair_phase() {
        let mut mover = controller(std::f32::consts::FRAC_PI_2);
        let leap = |distance| PathStep::Traverse {
            kind: LinkKind::Leap,
            start: Vec3::ZERO,
            end: Vec3::X * distance,
        };
        assert!(!mover.begin_traversal(leap(6.1)));
        assert!(mover.begin_traversal(leap(6.0)));
        let no_ground = |_, _| panic!("leaps should not query ground midair");
        mover.step(0.4, Vec2::ZERO, None, no_ground);
        assert_eq!(mover.state.gait, Gait::Airborne);
        assert!(mover.position().y > 0.8 && mover.position().x > 2.0);
        assert!(mover.state.leap_phase.unwrap() < 0.5);
        mover.step(0.6, Vec2::ZERO, None, no_ground);
        assert_eq!(mover.state.leap_phase, Some(1.0));
        assert_eq!(mover.position(), Vec3::X * 6.0);
        assert!(!mover.traversing());
    }
}
