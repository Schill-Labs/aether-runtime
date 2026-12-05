//! Reciprocal collision avoidance in the horizontal plane.

use super::sectors::PathStep;
use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct AvoidanceAgent {
    pub id: u64,
    pub position: Vec3,
    pub velocity: Vec2,
    pub preferred: Vec2,
    pub radius: f32,
    pub height: f32,
    pub max_speed: f32,
}

#[derive(Clone, Copy)]
struct Line {
    point: Vec2,
    direction: Vec2,
}

impl Line {
    fn violation(self, velocity: Vec2) -> f32 {
        self.direction.perp_dot(self.point - velocity)
    }
}

const EPSILON: f32 = 1e-5;
const HORIZON: f32 = 1.5;

/// ORCA velocities, in input order. Agents must have distinct IDs and valid finite inputs.
/// The caller should submit the same position/velocity snapshot for every agent.
pub fn solve(agents: &[AvoidanceAgent], dt: f32, output: &mut Vec<Vec2>) {
    let mut constraints = Vec::with_capacity(agents.len());
    let mut projected = Vec::with_capacity(agents.len());
    output.clear();
    for agent in agents {
        constraints.clear();
        let heading = agent.preferred.normalize_or_zero();
        let mut passing_bias = 0.0_f32;
        for other in agents {
            if other.id == agent.id
                || agent.position.y + agent.height <= other.position.y
                || other.position.y + other.height <= agent.position.y
            {
                continue;
            }

            let offset = horizontal(other.position - agent.position);
            let radius = agent.radius + other.radius;
            let reach = radius + (agent.max_speed + other.max_speed) * HORIZON;
            if offset.length_squared() > reach * reach {
                continue;
            }

            // Break the symmetric head-on deadlock with a consistent passing side.
            let along = heading.dot(offset);
            if along > 0.0 && heading.dot(other.preferred) < 0.0 {
                let lateral = heading.perp_dot(offset).abs();
                passing_bias = passing_bias.max((1.0 - lateral / (2.0 * radius)).max(0.0));
            }
            let relative = agent.velocity - other.velocity;
            let d2 = offset.length_squared();
            let r2 = radius * radius;
            let (direction, correction);
            if d2 > r2 {
                let w = relative - offset / HORIZON;
                let dot = w.dot(offset);
                if dot < 0.0 && dot * dot > r2 * w.length_squared() {
                    let unit = w.normalize_or_zero();
                    direction = -unit.perp();
                    correction = (radius / HORIZON - w.length()) * unit;
                } else {
                    let leg = (d2 - r2).sqrt();
                    direction = if offset.perp_dot(w) > 0.0 {
                        (offset * leg + offset.perp() * radius) / d2
                    } else {
                        (-offset * leg + offset.perp() * radius) / d2
                    };
                    correction = relative.dot(direction) * direction - relative;
                }
            } else {
                let dt = dt.max(EPSILON);
                let w = relative - offset / dt;
                let unit = if w.length_squared() > EPSILON * EPSILON {
                    w.normalize()
                } else if offset.length_squared() > EPSILON * EPSILON {
                    -offset.normalize()
                } else if agent.id < other.id {
                    Vec2::X
                } else {
                    -Vec2::X
                };
                direction = -unit.perp();
                correction = (radius / dt - w.length()) * unit;
            }
            let share = if other.max_speed == 0.0 { 1.0 } else { 0.5 };
            constraints.push(Line {
                point: agent.velocity + share * correction,
                direction,
            });
        }

        let preferred = agent.preferred + heading.perp() * (0.3 * agent.max_speed * passing_bias);
        let (failed, mut velocity) = solve_lines(&constraints, agent.max_speed, preferred, false);
        let mut violation = 0.0;
        for (i, &line) in constraints.iter().enumerate().skip(failed) {
            if line.violation(velocity) <= violation {
                continue;
            }
            projected.clear();
            for other in &constraints[..i] {
                let determinant = line.direction.perp_dot(other.direction);
                let point = if determinant.abs() <= EPSILON {
                    if line.direction.dot(other.direction) > 0.0 {
                        continue;
                    }
                    (line.point + other.point) * 0.5
                } else {
                    line.point
                        + line.direction
                            * (other.direction.perp_dot(line.point - other.point) / determinant)
                };
                projected.push(Line {
                    point,
                    direction: (other.direction - line.direction).normalize_or_zero(),
                });
            }
            let (failed, candidate) =
                solve_lines(&projected, agent.max_speed, line.direction.perp(), true);
            if failed == projected.len() {
                velocity = candidate;
            }
            violation = line.violation(velocity);
        }
        output.push(velocity.clamp_length_max(agent.max_speed));
    }
}

fn solve_lines(lines: &[Line], speed: f32, preferred: Vec2, direction_only: bool) -> (usize, Vec2) {
    let mut result = if direction_only {
        preferred * speed
    } else {
        preferred.clamp_length_max(speed)
    };
    for (i, &line) in lines.iter().enumerate() {
        if line.violation(result) <= EPSILON {
            continue;
        }
        let along = line.point.dot(line.direction);
        let discriminant = along * along + speed * speed - line.point.length_squared();
        if discriminant < 0.0 {
            return (i, result);
        }
        let root = discriminant.sqrt();
        let mut low = -along - root;
        let mut high = -along + root;
        for other in &lines[..i] {
            let denominator = line.direction.perp_dot(other.direction);
            let numerator = other.direction.perp_dot(line.point - other.point);
            if denominator.abs() <= EPSILON {
                if numerator < 0.0 {
                    return (i, result);
                }
                continue;
            }
            let intersection = numerator / denominator;
            if denominator > 0.0 {
                high = high.min(intersection);
            } else {
                low = low.max(intersection);
            }
            if low > high {
                return (i, result);
            }
        }
        let optimum = if direction_only {
            if preferred.dot(line.direction) > 0.0 {
                high
            } else {
                low
            }
        } else {
            line.direction.dot(preferred - line.point).clamp(low, high)
        };
        result = line.point + optimum * line.direction;
    }
    (lines.len(), result)
}

pub(super) fn horizontal(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// Single-agent cursor over the streamed navigation path. Traversal nodes are consumed by locomotion.
#[derive(Clone, Debug, Default)]
pub struct PathCursor {
    steps: Vec<PathStep>,
    index: usize,
}

impl PathCursor {
    pub fn replace(&mut self, path: Vec<PathStep>) {
        self.steps = path;
        self.index = 0;
    }

    pub fn current(&mut self, position: Vec3, tolerance: f32) -> Option<PathStep> {
        while let Some(&step) = self.steps.get(self.index) {
            match step {
                PathStep::Walk(point)
                    if horizontal(point - position).length_squared() <= tolerance * tolerance =>
                {
                    self.advance();
                }
                _ => return Some(step),
            }
        }
        None
    }

    pub fn advance(&mut self) {
        self.index = self.index.saturating_add(1);
    }

    pub fn preferred(position: Vec3, target: Vec3, speed: f32, dt: f32) -> Vec2 {
        horizontal(target - position).clamp_length_max(speed * dt) / dt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn opposing_agents_clear_each_other_and_follow_paths() {
        const DT: f32 = 0.05;
        let mut agents = Vec::new();
        let mut followers = Vec::new();
        let mut goals = Vec::new();
        for lane in 0..40 {
            for side in [-1.0, 1.0] {
                let position = Vec3::new(side * 4.0, 0.0, lane as f32 * 6.0);
                let goal = Vec3::new(-position.x, 0.0, position.z);
                agents.push(AvoidanceAgent {
                    id: agents.len() as u64,
                    position,
                    velocity: Vec2::new(-side * 2.0, 0.0),
                    preferred: Vec2::ZERO,
                    radius: 0.3,
                    height: 1.0,
                    max_speed: 2.0,
                });
                let mut path = PathCursor::default();
                path.replace(vec![PathStep::Walk(position), PathStep::Walk(goal)]);
                followers.push(path);
                goals.push(goal);
            }
        }
        let start = Instant::now();
        let mut velocities = Vec::new();
        let mut closest = f32::INFINITY;
        for _ in 0..160 {
            for (agent, cursor) in agents.iter_mut().zip(&mut followers) {
                agent.preferred = match cursor.current(agent.position, 0.05) {
                    Some(PathStep::Walk(point)) => {
                        PathCursor::preferred(agent.position, point, agent.max_speed, DT)
                    }
                    _ => Vec2::ZERO,
                };
            }
            solve(&agents, DT, &mut velocities);
            for (agent, velocity) in agents.iter_mut().zip(&velocities) {
                agent.velocity = *velocity;
                agent.position += Vec3::new(velocity.x, 0.0, velocity.y) * DT;
            }
            for pair in agents.as_chunks::<2>().0 {
                closest = closest.min(pair[0].position.distance(pair[1].position));
            }
        }
        println!(
            "{} path followers + ORCA: {:.3} ms/tick; closest opposing pair {:.3} m",
            agents.len(),
            start.elapsed().as_secs_f64() * 1000.0 / 160.0,
            closest
        );
        assert!(closest >= 0.595, "closest pair: {closest}");
        for (agent, goal) in agents.iter().zip(goals) {
            assert!(
                agent.position.distance(goal) < 0.10,
                "{agent:?} missed {goal}"
            );
        }
    }

    #[test]
    fn coincident_agents_separate_and_other_floors_do_not_interfere() {
        let a = AvoidanceAgent {
            id: 1,
            position: Vec3::ZERO,
            velocity: Vec2::ZERO,
            preferred: Vec2::ZERO,
            radius: 0.3,
            height: 1.0,
            max_speed: 2.0,
        };
        let b = AvoidanceAgent { id: 2, ..a };
        let c = AvoidanceAgent {
            id: 3,
            position: Vec3::Y,
            preferred: Vec2::Y,
            ..a
        };
        let mut velocities = Vec::new();
        solve(&[a, b, c], 0.05, &mut velocities);
        assert!(velocities[0].x > 0.0 && velocities[1].x < 0.0);
        assert_eq!(velocities[2], Vec2::Y);
    }
}
