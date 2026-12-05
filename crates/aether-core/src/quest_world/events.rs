//! Gameplay events in, world questions out, and the seam to whatever owns AI agents.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type PlayerId = u32;

fn one() -> u32 {
    1
}

/// Something that happened in the game. The host (server) is the only producer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum GameplayEvent {
    /// Also used to move a connected player to another party.
    PlayerJoined {
        player: PlayerId,
        #[serde(default = "one")]
        party: u32,
    },
    PlayerLeft {
        player: PlayerId,
    },
    AreaEntered {
        player: PlayerId,
        area: String,
    },
    Interacted {
        player: PlayerId,
        entity: u64,
        #[serde(default)]
        tags: Vec<String>,
    },
    ItemCollected {
        player: PlayerId,
        item: String,
        #[serde(default = "one")]
        count: u32,
    },
    PieceBuilt {
        player: PlayerId,
        piece: String,
        #[serde(default = "one")]
        count: u32,
    },
    PieceRemoved {
        player: PlayerId,
        piece: String,
        #[serde(default = "one")]
        count: u32,
    },
    Killed {
        #[serde(default)]
        player: Option<PlayerId>,
        archetype: String,
        /// Director agent id, when the victim was spawned by the Director.
        #[serde(default)]
        agent: Option<u64>,
    },
    /// Game-defined event. Without a player it concerns every quest.
    Custom {
        name: String,
        #[serde(default)]
        player: Option<PlayerId>,
        #[serde(default = "one")]
        amount: u32,
    },
    ShotFired {
        player: PlayerId,
        #[serde(default = "one")]
        count: u32,
        #[serde(default)]
        suppressed: bool,
    },
    Explosion {
        position: [f32; 3],
    },
    Noise {
        position: [f32; 3],
        loudness: f32,
    },
    DamageTaken {
        player: PlayerId,
        amount: f32,
    },
    PlayerDowned {
        player: PlayerId,
    },
}

impl GameplayEvent {
    /// The player the event is about, when it names one.
    pub fn player(&self) -> Option<PlayerId> {
        use GameplayEvent as E;
        match self {
            E::PlayerJoined { player, .. }
            | E::PlayerLeft { player }
            | E::AreaEntered { player, .. }
            | E::Interacted { player, .. }
            | E::ItemCollected { player, .. }
            | E::PieceBuilt { player, .. }
            | E::PieceRemoved { player, .. }
            | E::ShotFired { player, .. }
            | E::DamageTaken { player, .. }
            | E::PlayerDowned { player } => Some(*player),
            E::Killed { player, .. } | E::Custom { player, .. } => *player,
            E::Explosion { .. } | E::Noise { .. } => None,
        }
    }
}

fn eye_default() -> f32 {
    1.7
}

fn full() -> f32 {
    1.0
}

/// What the quest runtime and the Director need to know about a player right now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayerSnapshot {
    pub id: PlayerId,
    pub position: [f32; 3],
    #[serde(default = "eye_default")]
    pub eye_height: f32,
    /// 0..=1 of maximum.
    #[serde(default = "full")]
    pub health: f32,
    /// 0..=1 of a normal ammunition load.
    #[serde(default = "full")]
    pub ammo: f32,
    #[serde(default)]
    pub downed: bool,
    #[serde(default)]
    pub sheltered: bool,
}

impl PlayerSnapshot {
    pub fn at(id: PlayerId, position: [f32; 3]) -> Self {
        Self {
            id,
            position,
            eye_height: eye_default(),
            health: 1.0,
            ammo: 1.0,
            downed: false,
            sheltered: false,
        }
    }

    pub fn eye(&self) -> [f32; 3] {
        [
            self.position[0],
            self.position[1] + self.eye_height,
            self.position[2],
        ]
    }
}

/// A hostile that the Director did not spawn (it still counts against caps and tension).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnemySnapshot {
    pub position: [f32; 3],
    #[serde(default)]
    pub aware: bool,
}

/// Questions the systems ask the game. The game implements this over its physics and navigation.
pub trait WorldQueries {
    fn player(&self, id: PlayerId) -> Option<PlayerSnapshot>;

    /// True when nothing solid blocks the straight segment from `from` to `to`.
    fn line_of_sight(&self, from: [f32; 3], to: [f32; 3]) -> bool;

    /// Snap a candidate spawn position onto a walkable `surface`; `None` rejects it.
    fn ground_point(&self, position: [f32; 3], surface: &str) -> Option<[f32; 3]> {
        (surface == "ground").then_some(position)
    }

    /// Authored or navigation-sampled spawn points. `None` lets the planner sample rings.
    fn spawn_candidates(&self, _surface: &str) -> Option<Vec<[f32; 3]>> {
        None
    }

    /// How many of `item` the player holds (used by objectives with `count_held`).
    fn item_count(&self, _player: PlayerId, _item: &str) -> u32 {
        0
    }

    /// Active condition tags such as time of day or weather.
    fn conditions(&self) -> Vec<String> {
        Vec::new()
    }

    /// Region name used to pick event weights.
    fn region(&self, _players: &[PlayerId]) -> Option<String> {
        None
    }

    /// Game-computed level for a Director input rule or meter of signal `world`.
    fn signal(&self, _name: &str, _players: &[PlayerId]) -> f32 {
        0.0
    }

    fn other_enemies(&self) -> Vec<EnemySnapshot> {
        Vec::new()
    }
}

/// Axis-aligned occluder.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Occluder {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Occluder {
    /// Slab test of the segment `a -> b`.
    pub fn blocks(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for i in 0..3 {
            let d = b[i] - a[i];
            if d.abs() < 1e-6 {
                if a[i] < self.min[i] || a[i] > self.max[i] {
                    return false;
                }
                continue;
            }
            let n = (self.min[i] - a[i]) / d;
            let f = (self.max[i] - a[i]) / d;
            t0 = t0.max(n.min(f));
            t1 = t1.min(n.max(f));
            if t0 > t1 {
                return false;
            }
        }
        true
    }
}

/// A small self-contained [`WorldQueries`]: listed players on flat ground among box occluders.
/// Tests and the agent tools use it; a game replaces it with its physics and navigation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SimWorld {
    pub players: BTreeMap<PlayerId, PlayerSnapshot>,
    pub occluders: Vec<Occluder>,
    #[serde(default)]
    pub enemies: Vec<EnemySnapshot>,
    #[serde(default)]
    pub conditions: Vec<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub signals: BTreeMap<String, f32>,
    /// `(player, item, count)` possession rows.
    #[serde(default)]
    pub items: Vec<(PlayerId, String, u32)>,
}

impl SimWorld {
    pub fn put_player(&mut self, snapshot: PlayerSnapshot) {
        self.players.insert(snapshot.id, snapshot);
    }
}

impl WorldQueries for SimWorld {
    fn player(&self, id: PlayerId) -> Option<PlayerSnapshot> {
        self.players.get(&id).cloned()
    }

    fn line_of_sight(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        !self.occluders.iter().any(|o| o.blocks(from, to))
    }

    /// Flat ground, except inside an occluder.
    fn ground_point(&self, position: [f32; 3], surface: &str) -> Option<[f32; 3]> {
        let body = [position[0], position[1] + 0.5, position[2]];
        let inside = |o: &Occluder| (0..3).all(|i| body[i] >= o.min[i] && body[i] <= o.max[i]);
        (surface == "ground" && !self.occluders.iter().any(inside)).then_some(position)
    }

    fn item_count(&self, player: PlayerId, item: &str) -> u32 {
        self.items
            .iter()
            .filter(|(p, i, _)| *p == player && i == item)
            .map(|(_, _, n)| *n)
            .sum()
    }

    fn conditions(&self) -> Vec<String> {
        self.conditions.clone()
    }

    fn region(&self, _players: &[PlayerId]) -> Option<String> {
        self.region.clone()
    }

    fn signal(&self, name: &str, _players: &[PlayerId]) -> f32 {
        self.signals.get(name).copied().unwrap_or(0.0)
    }

    fn other_enemies(&self) -> Vec<EnemySnapshot> {
        self.enemies.clone()
    }
}

/// One agent the Director wants in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpawnRequest {
    /// Director agent id; report it back in [`GameplayEvent::Killed`].
    pub agent: u64,
    pub event: String,
    pub archetype: String,
    pub position: [f32; 3],
    pub health_scale: f32,
    pub aware: bool,
    /// True when re-creating an agent after a load.
    pub restored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub position: [f32; 3],
    pub alive: bool,
    pub aware: bool,
}

/// The AI system implements this. The Director never moves or thinks for an agent.
pub trait AgentSpawner {
    /// Create an agent and return a handle for it.
    fn spawn(&mut self, request: &SpawnRequest) -> Result<u64, String>;
    fn despawn(&mut self, handle: u64);
    /// The agent died and the Director stops tracking it. A body may remain.
    fn release_dead(&mut self, _handle: u64) {}
    /// `None` when the handle no longer exists.
    fn status(&self, handle: u64) -> Option<AgentStatus>;
}

/// Default spawner: agents are records that stand still until something moves them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRoster {
    pub agents: BTreeMap<u64, (SpawnRequest, AgentStatus)>,
}

impl AgentRoster {
    pub fn status_mut(&mut self, handle: u64) -> Option<&mut AgentStatus> {
        self.agents.get_mut(&handle).map(|(_, s)| s)
    }
}

impl AgentSpawner for AgentRoster {
    fn spawn(&mut self, request: &SpawnRequest) -> Result<u64, String> {
        let status = AgentStatus {
            position: request.position,
            alive: true,
            aware: request.aware,
        };
        self.agents.insert(request.agent, (request.clone(), status));
        Ok(request.agent)
    }

    fn despawn(&mut self, handle: u64) {
        self.agents.remove(&handle);
    }

    fn release_dead(&mut self, handle: u64) {
        self.agents.remove(&handle);
    }

    fn status(&self, handle: u64) -> Option<AgentStatus> {
        self.agents.get(&handle).map(|(_, s)| *s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occluder_blocks_only_segments_that_cross_it() {
        let wall = Occluder {
            min: [-1.0, 0.0, 4.0],
            max: [1.0, 3.0, 5.0],
        };
        assert!(wall.blocks([0.0, 1.0, 0.0], [0.0, 1.0, 10.0]));
        assert!(!wall.blocks([0.0, 1.0, 0.0], [0.0, 1.0, 3.9]));
        assert!(!wall.blocks([0.0, 5.0, 0.0], [0.0, 5.0, 10.0]));
        assert!(!wall.blocks([3.0, 1.0, 0.0], [3.0, 1.0, 10.0]));
        assert!(wall.blocks([-10.0, 1.0, 4.5], [10.0, 1.0, 4.5]));
    }

    #[test]
    fn events_reject_unknown_fields() {
        let ok: GameplayEvent =
            serde_json::from_str(r#"{"type":"item_collected","player":1,"item":"ore"}"#).unwrap();
        assert_eq!(
            ok,
            GameplayEvent::ItemCollected {
                player: 1,
                item: "ore".into(),
                count: 1
            }
        );
        assert!(serde_json::from_str::<GameplayEvent>(
            r#"{"type":"item_collected","player":1,"item":"ore","cuont":4}"#
        )
        .is_err());
    }
}
