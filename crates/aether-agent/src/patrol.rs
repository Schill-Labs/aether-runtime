//! Waypoint patrol — legs via PathFollower with straight-line fallback.
//! `attach_patrol` A↔B; `patrol_route` N waypoints (agent-native vs Unity NavMeshAgent).

use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    NeedLeg,
    EnRoute,
    Waiting,
}

#[derive(Debug, Clone)]
pub struct PatrolRoute {
    pub id: i32,
    pub waypoints: Vec<(f32, f32)>,
    pub wait: f32,
    pub speed: f32,
    pub looped: bool,
    pub idx: usize,
    phase: Phase,
    wait_until: Option<f32>,
    pub done: bool,
}

impl PatrolRoute {
    pub fn two_point(id: i32, ax: f32, az: f32, bx: f32, bz: f32, wait: f32) -> Self {
        Self {
            id,
            waypoints: vec![(ax, az), (bx, bz)],
            wait: wait.clamp(0.0, 30.0),
            speed: 3.5,
            looped: true,
            idx: 0,
            phase: Phase::NeedLeg,
            wait_until: None,
            done: false,
        }
    }

    pub fn from_waypoints(
        id: i32,
        waypoints: Vec<(f32, f32)>,
        wait: f32,
        speed: f32,
        looped: bool,
    ) -> Result<Self, String> {
        if waypoints.len() < 2 {
            return Err("patrol_route needs ≥2 waypoints".into());
        }
        if waypoints.len() > 64 {
            return Err("patrol_route max 64 waypoints".into());
        }
        Ok(Self {
            id,
            waypoints,
            wait: wait.clamp(0.0, 30.0),
            speed: speed.clamp(0.1, 40.0),
            looped,
            idx: 0,
            phase: Phase::NeedLeg,
            wait_until: None,
            done: false,
        })
    }

    pub fn target(&self) -> Option<(f32, f32)> {
        self.waypoints.get(self.idx).copied()
    }
}

#[derive(Debug)]
pub enum PatrolAction {
    StartLeg {
        id: i32,
        fx: f32,
        fz: f32,
        tx: f32,
        tz: f32,
        speed: f32,
    },
}

#[derive(Debug, Default)]
pub struct PatrolSystem {
    routes: BTreeMap<i32, PatrolRoute>,
}

impl PatrolSystem {
    pub fn attach(&mut self, route: PatrolRoute) -> Value {
        let id = route.id;
        let n = route.waypoints.len();
        let wait = route.wait;
        let speed = route.speed;
        let looped = route.looped;
        self.routes.insert(id, route);
        json!({
            "ok": true,
            "id": id,
            "waypoints": n,
            "wait": wait,
            "speed": speed,
            "loop": looped,
        })
    }

    pub fn clear(&mut self) {
        self.routes.clear();
    }

    pub fn retain_existing(&mut self, world: &World) {
        self.routes.retain(|id, _| world.get(*id).is_some());
    }

    pub fn tick(
        &mut self,
        dt: f32,
        time: f32,
        world: &mut World,
        following: &dyn Fn(i32) -> bool,
    ) -> Vec<PatrolAction> {
        let mut actions = Vec::new();
        if dt < 0.0 {
            return actions;
        }
        let ids: Vec<i32> = self.routes.keys().copied().collect();
        for id in ids {
            let Some(route) = self.routes.get_mut(&id) else {
                continue;
            };
            if route.done {
                continue;
            }
            let Some((ex, ez)) = world.get(id).map(|e| (e.x, e.z)) else {
                self.routes.remove(&id);
                continue;
            };
            let Some((tx, tz)) = route.target() else {
                continue;
            };

            match route.phase {
                Phase::Waiting => {
                    if let Some(until) = route.wait_until {
                        if time < until {
                            continue;
                        }
                    }
                    route.wait_until = None;
                    route.phase = Phase::NeedLeg;
                }
                Phase::EnRoute => {
                    if following(id) {
                        continue;
                    }
                    let dx = tx - ex;
                    let dz = tz - ez;
                    let dist = (dx * dx + dz * dz).sqrt();
                    if dist < 0.4 {
                        if let Some(ent) = world.get_mut(id) {
                            ent.x = tx;
                            ent.z = tz;
                        }
                        self.advance_waypoint(id, time);
                    } else {
                        let step = (route.speed * dt).min(dist);
                        let inv = 1.0 / dist;
                        if let Some(ent) = world.get_mut(id) {
                            ent.x += dx * inv * step;
                            ent.z += dz * inv * step;
                            ent.yaw = dx.atan2(dz);
                        }
                        if dist - step < 0.4 {
                            self.advance_waypoint(id, time);
                        }
                    }
                }
                Phase::NeedLeg => {
                    let dx = tx - ex;
                    let dz = tz - ez;
                    if (dx * dx + dz * dz).sqrt() < 0.4 {
                        self.advance_waypoint(id, time);
                        continue;
                    }
                    route.phase = Phase::EnRoute;
                    actions.push(PatrolAction::StartLeg {
                        id,
                        fx: ex,
                        fz: ez,
                        tx,
                        tz,
                        speed: route.speed,
                    });
                }
            }
        }
        actions
    }

    fn advance_waypoint(&mut self, id: i32, time: f32) {
        let Some(route) = self.routes.get_mut(&id) else {
            return;
        };
        let next = route.idx + 1;
        if next >= route.waypoints.len() {
            if route.looped {
                route.idx = 0;
            } else {
                route.done = true;
                route.phase = Phase::Waiting;
                return;
            }
        } else {
            route.idx = next;
        }
        if route.wait > 0.0 {
            route.phase = Phase::Waiting;
            route.wait_until = Some(time + route.wait);
        } else {
            route.phase = Phase::NeedLeg;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn need_leg_emits_start() {
        let mut sys = PatrolSystem::default();
        let mut world = World::new();
        let id = world.spawn("drone", ["drone".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        sys.attach(PatrolRoute::two_point(id, 5.0, 0.0, -5.0, 0.0, 0.0));
        let actions = sys.tick(1.0 / 60.0, 0.0, &mut world, &|_| false);
        assert_eq!(actions.len(), 1);
    }
}
