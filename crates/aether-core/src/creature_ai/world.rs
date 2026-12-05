//! Fixed-rate gameplay AI keyed by canonical world entity IDs.

use super::archetype::Archetype;
use super::locomotion::{GroundContact, Locomotion, LocomotionState};
use super::pack::{FearStimulus, Intent, Pack, PackSample, PackState, Role};
use super::perception::{
    Awareness, ClearSenses, NoiseEvent, Observations, Perception, Senses, SightTarget,
    SoundOcclusion, VisibilityProvider,
};
use crate::nav::avoidance::{solve, PathCursor};
use crate::nav::sectors::{CarveEvent, PathStep, SectorNav};
use crate::world_doc::EntityId;
use glam::{Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub trait AnimationSink {
    fn locomotion(
        &self,
        _entity: EntityId,
        _position: Vec3,
        _forward: Vec3,
        _state: LocomotionState,
    ) {
    }
}

pub trait CarveSource {
    /// Drain structure changes, in world event order.
    fn take_carve_events(&self) -> Vec<CarveEvent> {
        Vec::new()
    }
}

pub trait WorldQueries: VisibilityProvider + SoundOcclusion + AnimationSink + CarveSource {
    fn sight_targets(&self) -> &[SightTarget] {
        &[]
    }
}

impl AnimationSink for ClearSenses {}
impl CarveSource for ClearSenses {}
impl WorldQueries for ClearSenses {}

#[derive(Clone, Copy, Debug)]
pub struct TickBudget {
    pub step_seconds: f32,
    pub decisions_per_tick: usize,
    pub max_steps_per_call: usize,
}

impl Default for TickBudget {
    fn default() -> Self {
        Self {
            step_seconds: 0.05,
            decisions_per_tick: 80,
            max_steps_per_call: 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepStats {
    pub ticks: usize,
    pub decisions: usize,
    pub path_queries: usize,
    pub carved_sectors: usize,
    pub rejected_carves: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackEvent {
    pub attacker: EntityId,
    pub target: EntityId,
    pub tick: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct SpawnMember {
    pub entity: EntityId,
    pub position: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    InvalidArchetype,
    WrongNavClass,
    InvalidPack,
    EntityInUse,
    InvalidTransform,
}

pub struct CreatureAgent {
    pub pack: u64,
    pub role: Role,
    pub health: f32,
    pub intent: Intent,
    pub locomotion: Locomotion,
    pub perception: Perception,
    class: usize,
    max_health: f32,
    speeds: [f32; 3],
    senses: Senses,
    path: PathCursor,
    goal: Option<Vec3>,
    revision: u64,
    planned_mode: u8,
    retry_at: u64,
    path_attempt: usize,
    last_sample: u64,
    attack_after: f32,
    scattered: Option<(Vec3, f32)>,
}

pub struct AiWorld {
    pub nav: SectorNav,
    agents: BTreeMap<EntityId, CreatureAgent>,
    packs: BTreeMap<u64, Pack>,
    seed: u64,
    budget: TickBudget,
    tick: u64,
    carry: f64,
    next_agent: usize,
    noises: VecDeque<(u64, NoiseEvent)>,
    fears: Vec<FearStimulus>,
    attacks: Vec<AttackEvent>,
}

impl AiWorld {
    pub fn new(nav: SectorNav, seed: u64, budget: TickBudget) -> Option<Self> {
        if !(0.001..=1.0).contains(&budget.step_seconds)
            || budget.decisions_per_tick == 0
            || budget.max_steps_per_call == 0
        {
            return None;
        }
        Some(Self {
            nav,
            agents: BTreeMap::new(),
            packs: BTreeMap::new(),
            seed,
            budget,
            tick: 0,
            carry: 0.0,
            next_agent: 0,
            noises: VecDeque::new(),
            fears: Vec::new(),
            attacks: Vec::new(),
        })
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn agent(&self, entity: EntityId) -> Option<&CreatureAgent> {
        self.agents.get(&entity)
    }

    pub fn pack_state(&self, pack: u64) -> Option<PackState> {
        self.packs.get(&pack).map(|pack| pack.state)
    }

    pub fn spawn_pack(
        &mut self,
        id: u64,
        definition: &Archetype,
        class: usize,
        members: &[SpawnMember],
    ) -> Result<(), SpawnError> {
        definition
            .validate()
            .map_err(|_| SpawnError::InvalidArchetype)?;
        if self.nav.class(class) != Some(definition.navigation) {
            return Err(SpawnError::WrongNavClass);
        }
        if self.packs.contains_key(&id)
            || !(definition.pack.min_size..=definition.pack.max_size).contains(&members.len())
        {
            return Err(SpawnError::InvalidPack);
        }
        let mut seen = BTreeSet::new();
        let mut positions = BTreeMap::new();
        for member in members {
            if !seen.insert(member.entity)
                || self
                    .packs
                    .values()
                    .any(|pack| pack.members.contains(&member.entity))
            {
                return Err(SpawnError::EntityInUse);
            }
            let Some(position) =
                self.nav
                    .surface(class, member.position, definition.navigation.height)
            else {
                return Err(SpawnError::InvalidTransform);
            };
            if !member.position.is_finite() || !member.yaw.is_finite() {
                return Err(SpawnError::InvalidTransform);
            }
            positions.insert(member.entity, (position, member.yaw));
        }
        let pack = Pack::new(self.seed ^ id, seen.into_iter().collect(), definition.pack);
        for (index, &entity) in pack.members.iter().enumerate() {
            let (position, yaw) = positions[&entity];
            let movement = definition.movement;
            self.agents.insert(
                entity,
                CreatureAgent {
                    pack: id,
                    role: pack.role(index),
                    health: definition.health,
                    intent: Intent::Idle,
                    locomotion: Locomotion::new(position, yaw, movement, definition.navigation),
                    perception: Perception::default(),
                    class,
                    max_health: definition.health,
                    speeds: [movement.walk_speed, movement.trot_speed, movement.run_speed],
                    senses: definition.senses,
                    path: PathCursor::default(),
                    goal: None,
                    revision: self.nav.revision(),
                    planned_mode: 0,
                    retry_at: 0,
                    path_attempt: 0,
                    last_sample: self.tick,
                    attack_after: 0.0,
                    scattered: None,
                },
            );
        }
        self.packs.insert(id, pack);
        Ok(())
    }

    pub fn damage(&mut self, entity: EntityId, damage: f32) -> bool {
        if !damage.is_finite() || damage <= 0.0 {
            return false;
        }
        let Some(agent) = self.agents.get_mut(&entity) else {
            return false;
        };
        agent.health = (agent.health - damage).max(0.0);
        true
    }

    pub fn despawn(&mut self, entity: EntityId) -> bool {
        let Some(agent) = self.agents.remove(&entity) else {
            return false;
        };
        if !self.packs[&agent.pack]
            .members
            .iter()
            .any(|id| self.agents.contains_key(id))
        {
            self.packs.remove(&agent.pack);
        }
        true
    }

    pub fn emit_noise(&mut self, noise: NoiseEvent) -> bool {
        if !noise.position.is_finite() || !noise.radius.is_finite() || noise.radius <= 0.0 {
            return false;
        }
        self.noises.push_back((self.tick + 1, noise));
        true
    }

    pub fn emit_fear(&mut self, fear: FearStimulus) -> bool {
        if !fear.is_valid() {
            return false;
        }
        self.fears.push(fear);
        true
    }

    pub fn take_attacks(&mut self) -> Vec<AttackEvent> {
        std::mem::take(&mut self.attacks)
    }

    /// Runtime integration point. Call from the authoritative simulation's fixed step.
    /// Excess time stays queued when max_steps_per_call is reached.
    pub fn step(&mut self, dt: f32, queries: &dyn WorldQueries) -> StepStats {
        let mut stats = StepStats::default();
        if !dt.is_finite() || dt < 0.0 {
            return stats;
        }
        self.carry += f64::from(dt);
        let step = f64::from(self.budget.step_seconds);
        while self.carry + step * 1e-6 >= step && stats.ticks < self.budget.max_steps_per_call {
            self.carry = (self.carry - step).max(0.0);
            self.tick += 1;
            stats.ticks += 1;
            self.fixed_step(queries, &mut stats);
        }
        stats
    }

    fn fixed_step(&mut self, queries: &dyn WorldQueries, stats: &mut StepStats) {
        let dt = self.budget.step_seconds;
        for event in queries.take_carve_events() {
            match self.nav.carve(event) {
                Ok(count) => stats.carved_sectors += count,
                Err(_) => stats.rejected_carves += 1,
            }
        }
        let active: Vec<_> = self
            .agents
            .iter()
            .filter_map(|(&id, agent)| (agent.health > 0.0).then_some(id))
            .collect();
        let mut scheduled = Vec::new();
        let targets = queries.sight_targets();
        if !active.is_empty() {
            let decisions = self.budget.decisions_per_tick.min(active.len());
            self.next_agent %= active.len();
            for offset in 0..decisions {
                let id = active[(self.next_agent + offset) % active.len()];
                let agent = self.agents.get_mut(&id).expect("active entity");
                let noises: Vec<_> = self
                    .noises
                    .iter()
                    .filter(|(tick, noise)| *tick > agent.last_sample && noise.source != id)
                    .map(|(_, noise)| *noise)
                    .collect();
                let elapsed = (self.tick - agent.last_sample) as f32 * dt;
                agent.perception.step(
                    elapsed,
                    agent.senses,
                    Observations {
                        origin: agent.locomotion.position(),
                        forward: agent.locomotion.forward(),
                        targets,
                        noises: &noises,
                    },
                    queries,
                );
                agent.last_sample = self.tick;
                scheduled.push(id);
                stats.decisions += 1;
            }
            self.next_agent = (self.next_agent + decisions) % active.len();
        }

        let oldest = active
            .iter()
            .map(|id| self.agents[id].last_sample)
            .min()
            .unwrap_or(self.tick);
        while self.noises.front().is_some_and(|(tick, _)| *tick <= oldest) {
            self.noises.pop_front();
        }

        for pack in self.packs.values_mut() {
            let mut center = Vec3::ZERO;
            let mut live = 0;
            let mut health = 0.0;
            let mut contact = None;
            for id in &pack.members {
                let Some(agent) = self.agents.get(id).filter(|a| a.health > 0.0) else {
                    continue;
                };
                live += 1;
                health += agent.health / agent.max_health;
                center += agent.locomotion.position();
                if let Some((target, memory)) = agent.perception.strongest() {
                    if matches!(memory.state, Awareness::Alerted | Awareness::Searching)
                        && contact.is_none_or(|(_, _, score)| memory.awareness > score)
                    {
                        contact = Some((target, memory.last_known_position, memory.awareness));
                    }
                }
            }
            if live == 0 {
                pack.state = PackState::Idle;
                continue;
            }
            let nearest = contact.map_or(f32::INFINITY, |(_, point, _)| {
                pack.members
                    .iter()
                    .filter_map(|id| self.agents.get(id).filter(|a| a.health > 0.0))
                    .map(|agent| agent.locomotion.position().distance(point))
                    .fold(f32::INFINITY, f32::min)
            });
            pack.step(
                dt,
                PackSample {
                    center: center / live as f32,
                    target: contact.map(|(id, pos, _)| (id, pos)),
                    nearest,
                    health_fraction: health / pack.members.len() as f32,
                },
            );
            for (index, id) in pack.members.iter().enumerate() {
                let Some(agent) = self.agents.get_mut(id).filter(|a| a.health > 0.0) else {
                    continue;
                };
                let position = agent.locomotion.position();
                let fear = self
                    .fears
                    .iter()
                    .copied()
                    .filter(|fear| fear.contains(position))
                    .min_by(|a, b| {
                        position
                            .distance_squared(a.position)
                            .total_cmp(&position.distance_squared(b.position))
                    });
                let intent = pack.intent(index, position, fear);
                if let (Some(_), Intent::Scatter(destination)) = (fear, intent) {
                    let replace = agent
                        .scattered
                        .is_none_or(|(goal, _)| position.distance_squared(goal) < 0.25);
                    if replace {
                        agent.scattered = Some((destination, 0.6));
                    }
                }
                if let Some((goal, remaining)) = &mut agent.scattered {
                    agent.intent = Intent::Scatter(*goal);
                    if fear.is_none() {
                        *remaining -= dt;
                        if *remaining <= 0.0 {
                            agent.scattered = None;
                        }
                    }
                } else if intent == Intent::Idle {
                    agent.intent = agent
                        .perception
                        .strongest()
                        .map_or(Intent::Idle, |(_, memory)| {
                            Intent::Investigate(memory.last_known_position)
                        });
                } else {
                    agent.intent = intent;
                }
            }
        }
        self.fears.retain_mut(|fear| {
            fear.duration -= dt;
            fear.duration > 1e-5
        });

        let revision = self.nav.revision();
        for &id in &active {
            let agent = self.agents.get_mut(&id).expect("active entity");
            let mode = mode(agent.intent);
            if agent.revision != revision {
                agent.locomotion.cancel_door();
            }
            if agent.revision != revision || mode != agent.planned_mode {
                agent.path = PathCursor::default();
                agent.goal = None;
                agent.retry_at = 0;
                agent.path_attempt = 0;
                agent.revision = revision;
                agent.planned_mode = mode;
            }
        }
        // At most one navigation query for each scheduled decision.
        for id in scheduled {
            let agent = self.agents.get_mut(&id).expect("scheduled entity");
            if let Some(destination) = agent.intent.destination() {
                let moved = agent
                    .goal
                    .is_none_or(|goal| goal.distance_squared(destination) > 0.75 * 0.75);
                if self.tick >= agent.retry_at && moved && !agent.locomotion.traversing() {
                    let position = agent.locomotion.position();
                    let candidate = if matches!(agent.intent, Intent::Scatter(_)) {
                        let attempt = agent.path_attempt % 15;
                        agent.path_attempt = (attempt + 1) % 15;
                        let angle = [0.0_f32, 45.0, -45.0, 85.0, -85.0][attempt / 3].to_radians();
                        let offset = glam::Quat::from_rotation_y(angle) * (destination - position);
                        position + offset * [1.0, 0.65, 0.35][attempt % 3]
                    } else {
                        destination
                    };
                    let path = self.nav.path(agent.class, position, candidate);
                    stats.path_queries += 1;
                    if let Some(path) = path {
                        agent.path.replace(path);
                        agent.goal = Some(destination);
                    }
                    agent.retry_at = self.tick + 4;
                }
            }
        }

        let mut avoidance = Vec::with_capacity(active.len());
        let mut facing = Vec::with_capacity(active.len());
        for &id in &active {
            let agent = self.agents.get_mut(&id).expect("active entity");
            let position = agent.locomotion.position();
            let mut velocity = Vec2::ZERO;
            let mut face = match agent.intent {
                Intent::Windup(target) => Some(target),
                _ => None,
            };
            let speed = match agent.intent {
                Intent::Attack(_) | Intent::Scatter(_) => agent.speeds[2],
                Intent::Flank(_) | Intent::Regroup(_) => agent.speeds[1],
                _ => agent.speeds[0],
            };
            if !agent.locomotion.traversing() {
                match agent.path.current(position, 0.035) {
                    Some(PathStep::Walk(point)) => {
                        velocity = PathCursor::preferred(position, point, speed, dt)
                    }
                    Some(step @ PathStep::Traverse { start, end, .. }) => {
                        if position.distance_squared(start) > 0.075 * 0.075 {
                            velocity = PathCursor::preferred(position, start, speed, dt);
                        } else if agent.locomotion.begin_traversal(step) {
                            agent.path.advance();
                        } else {
                            face = Some(end);
                        }
                    }
                    None => {
                        if matches!(agent.intent, Intent::Scatter(_)) {
                            agent.goal = None;
                        }
                    }
                }
            }
            facing.push(face);
            let speed_cap = if agent.locomotion.traversing() || velocity == Vec2::ZERO {
                0.0
            } else {
                speed
            };
            avoidance.push(agent.locomotion.avoidance_sample(id.0, velocity, speed_cap));
        }

        let mut velocities = Vec::new();
        solve(&avoidance, dt, &mut velocities);
        for ((id, face), velocity) in active.into_iter().zip(facing).zip(velocities) {
            let agent = self.agents.get_mut(&id).expect("active entity");
            let door = agent.locomotion.crossing_door();
            agent.locomotion.step(dt, velocity, face, |from, to| {
                if door {
                    self.nav
                        .door_clear(agent.class, from, to)
                        .then_some(GroundContact {
                            position: to,
                            normal: Vec3::Y,
                        })
                } else {
                    self.nav
                        .ground_move(agent.class, from, to)
                        .map(|(position, normal)| GroundContact { position, normal })
                }
            });
            let position = agent.locomotion.position();
            queries.locomotion(
                id,
                position,
                agent.locomotion.forward(),
                agent.locomotion.state(),
            );

            agent.attack_after = (agent.attack_after - dt).max(0.0);
            let pack = &self.packs[&agent.pack];
            if matches!(agent.intent, Intent::Attack(_)) && agent.attack_after == 0.0 {
                if let Some(target) = targets
                    .iter()
                    .find(|target| Some(target.entity) == pack.target)
                {
                    let distance = position.distance(target.position);
                    if distance <= pack.tuning.attack_range
                        && queries.visibility_between(position, target.position)
                            >= distance.max(1e-5)
                    {
                        self.attacks.push(AttackEvent {
                            attacker: id,
                            target: target.entity,
                            tick: self.tick,
                        });
                        agent.attack_after = pack.tuning.attack_interval;
                    }
                }
            }
        }
    }
}

fn mode(intent: Intent) -> u8 {
    match intent {
        Intent::Idle => 0,
        Intent::Investigate(_) => 1,
        Intent::Flank(_) => 2,
        Intent::Windup(_) => 3,
        Intent::Attack(_) => 4,
        Intent::Scatter(_) => 5,
        Intent::Regroup(_) => 6,
    }
}
