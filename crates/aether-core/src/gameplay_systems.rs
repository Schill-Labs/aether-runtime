//! Gameplay systems for AetherEngine:
//! - Gameplay Ability System (GAS) with hierarchical tags, attributes, effects, and cooldowns
//! - Visual StateTree / Behavior Tree graph evaluation with presets
//! - Mass 100k+ Crowd Structure-of-Arrays (SoA) ECS powered by Rayon with 3-tier distance LOD

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

// ============================================================================
// 1. Gameplay Ability System (GAS)
// ============================================================================

/// Hierarchical dot-delimited gameplay tag (e.g. `"State.Debuff.Stunned"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GameplayTag(pub String);

impl GameplayTag {
    /// Creates a new `GameplayTag` from any string-like value.
    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    /// Returns the underlying tag string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns `true` if this tag equals `prefix` or belongs to the dot-delimited hierarchy under `prefix`.
    ///
    /// For example, `"State.Debuff.Stunned"` matches `"State"`, `"State.Debuff"`,
    /// `"State.Debuff."`, and `"State.Debuff.Stunned"`, but does not match `"State.Deb"`.
    pub fn matches_prefix(&self, prefix: &str) -> bool {
        if prefix.is_empty() {
            return true;
        }
        let normalized = prefix.trim_end_matches('.');
        if normalized.is_empty() {
            return true;
        }
        if self.0 == normalized {
            return true;
        }
        self.0
            .strip_prefix(normalized)
            .is_some_and(|rest| rest.starts_with('.'))
    }
}

/// Core and extensible numeric gameplay attributes for an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttributeSet {
    pub health: f32,
    pub max_health: f32,
    pub stamina: f32,
    pub max_stamina: f32,
    pub mana: f32,
    pub max_mana: f32,
    pub move_speed: f32,
    pub damage_mult: f32,
    pub custom: BTreeMap<String, f32>,
}

impl Default for AttributeSet {
    fn default() -> Self {
        Self {
            health: 100.0,
            max_health: 100.0,
            stamina: 100.0,
            max_stamina: 100.0,
            mana: 100.0,
            max_mana: 100.0,
            move_speed: 6.0,
            damage_mult: 1.0,
            custom: BTreeMap::new(),
        }
    }
}

impl AttributeSet {
    /// Reads a built-in or custom attribute by name.
    pub fn get(&self, attribute: &str) -> Option<f32> {
        match attribute {
            "health" => Some(self.health),
            "max_health" => Some(self.max_health),
            "stamina" => Some(self.stamina),
            "max_stamina" => Some(self.max_stamina),
            "mana" => Some(self.mana),
            "max_mana" => Some(self.max_mana),
            "move_speed" => Some(self.move_speed),
            "damage_mult" => Some(self.damage_mult),
            other => self.custom.get(other).copied(),
        }
    }

    /// Applies an additive or multiplicative modifier and clamps bounded vital attributes.
    pub fn apply_modifier(&mut self, modifier: &AttributeModifier) {
        let apply = |current: f32| -> f32 {
            if modifier.is_multiplier {
                current * modifier.delta
            } else {
                current + modifier.delta
            }
        };

        match modifier.attribute.as_str() {
            "health" => {
                self.health = apply(self.health).clamp(0.0, self.max_health.max(0.0));
            }
            "max_health" => {
                self.max_health = apply(self.max_health).max(1.0);
                self.health = self.health.clamp(0.0, self.max_health);
            }
            "stamina" => {
                self.stamina = apply(self.stamina).clamp(0.0, self.max_stamina.max(0.0));
            }
            "max_stamina" => {
                self.max_stamina = apply(self.max_stamina).max(0.0);
                self.stamina = self.stamina.clamp(0.0, self.max_stamina);
            }
            "mana" => {
                self.mana = apply(self.mana).clamp(0.0, self.max_mana.max(0.0));
            }
            "max_mana" => {
                self.max_mana = apply(self.max_mana).max(0.0);
                self.mana = self.mana.clamp(0.0, self.max_mana);
            }
            "move_speed" => {
                self.move_speed = apply(self.move_speed).max(0.0);
            }
            "damage_mult" => {
                self.damage_mult = apply(self.damage_mult).max(0.0);
            }
            other => {
                let entry = self.custom.entry(other.to_string()).or_insert(0.0);
                *entry = apply(*entry);
            }
        }
    }
}

/// A single attribute mutation carried by a [`GameplayEffect`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttributeModifier {
    pub attribute: String,
    pub delta: f32,
    pub is_multiplier: bool,
}

/// Instant, duration-based, or periodic gameplay effect granting modifiers and tags.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameplayEffect {
    pub id: String,
    pub duration_s: f32,
    pub period_s: f32,
    pub modifiers: Vec<AttributeModifier>,
    pub granted_tags: Vec<GameplayTag>,
}

/// Runtime instance of a [`GameplayEffect`] currently ticking on an [`AbilitySystemComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveGameplayEffect {
    pub effect: GameplayEffect,
    pub remaining_s: f32,
    pub next_tick_s: f32,
}

/// Definition of an activatable gameplay ability with costs, cooldown, tag gates, and effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameplayAbility {
    pub id: String,
    pub cost_mana: f32,
    pub cost_stamina: f32,
    pub cooldown_s: f32,
    pub required_tags: Vec<GameplayTag>,
    pub blocked_tags: Vec<GameplayTag>,
    pub granted_effects: Vec<GameplayEffect>,
}

/// Outcome report returned when an ability is activated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbilityActivationReport {
    pub ability_id: String,
    pub activated: bool,
    pub remaining_mana: f32,
    pub remaining_stamina: f32,
    pub cooldown_until_s: f32,
    pub active_tags: Vec<String>,
}

/// Gameplay Ability System component managing attributes, abilities, active effects, tags, and cooldowns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AbilitySystemComponent {
    pub attributes: AttributeSet,
    pub abilities: BTreeMap<String, GameplayAbility>,
    pub active_effects: Vec<ActiveGameplayEffect>,
    pub owned_tags: BTreeSet<GameplayTag>,
    pub cooldowns: BTreeMap<String, f32>,
}

impl AbilitySystemComponent {
    /// Creates an action-RPG hero preset with `Fireball`, `Dash`, `IronSkin`, and `HealPulse`.
    pub fn preset_action_rpg_hero() -> Self {
        let mut attributes = AttributeSet {
            health: 120.0,
            max_health: 120.0,
            stamina: 100.0,
            max_stamina: 100.0,
            mana: 100.0,
            max_mana: 100.0,
            move_speed: 6.5,
            damage_mult: 1.0,
            custom: BTreeMap::new(),
        };
        attributes.custom.insert("armor".to_string(), 15.0);

        let mut owned_tags = BTreeSet::new();
        owned_tags.insert(GameplayTag::new("Class.Hero"));
        owned_tags.insert(GameplayTag::new("State.Alive"));

        let abilities_list = [
            GameplayAbility {
                id: "Fireball".to_string(),
                cost_mana: 25.0,
                cost_stamina: 0.0,
                cooldown_s: 3.0,
                required_tags: vec![GameplayTag::new("State.Alive")],
                blocked_tags: vec![
                    GameplayTag::new("State.Silenced"),
                    GameplayTag::new("State.Stunned"),
                ],
                granted_effects: vec![GameplayEffect {
                    id: "Effect.PyromancySurge".to_string(),
                    duration_s: 4.0,
                    period_s: 0.0,
                    modifiers: vec![AttributeModifier {
                        attribute: "damage_mult".to_string(),
                        delta: 1.15,
                        is_multiplier: true,
                    }],
                    granted_tags: vec![GameplayTag::new("State.Casting.Fire")],
                }],
            },
            GameplayAbility {
                id: "Dash".to_string(),
                cost_mana: 0.0,
                cost_stamina: 20.0,
                cooldown_s: 2.0,
                required_tags: vec![GameplayTag::new("State.Alive")],
                blocked_tags: vec![
                    GameplayTag::new("State.Rooted"),
                    GameplayTag::new("State.Stunned"),
                ],
                granted_effects: vec![GameplayEffect {
                    id: "Effect.DashBurst".to_string(),
                    duration_s: 0.5,
                    period_s: 0.0,
                    modifiers: vec![AttributeModifier {
                        attribute: "move_speed".to_string(),
                        delta: 1.6,
                        is_multiplier: true,
                    }],
                    granted_tags: vec![
                        GameplayTag::new("State.Dashing"),
                        GameplayTag::new("State.Invulnerable"),
                    ],
                }],
            },
            GameplayAbility {
                id: "IronSkin".to_string(),
                cost_mana: 15.0,
                cost_stamina: 10.0,
                cooldown_s: 10.0,
                required_tags: vec![GameplayTag::new("State.Alive")],
                blocked_tags: vec![GameplayTag::new("State.Stunned")],
                granted_effects: vec![GameplayEffect {
                    id: "Effect.IronSkin".to_string(),
                    duration_s: 8.0,
                    period_s: 0.0,
                    modifiers: vec![
                        AttributeModifier {
                            attribute: "armor".to_string(),
                            delta: 50.0,
                            is_multiplier: false,
                        },
                        AttributeModifier {
                            attribute: "move_speed".to_string(),
                            delta: 0.9,
                            is_multiplier: true,
                        },
                    ],
                    granted_tags: vec![GameplayTag::new("Buff.IronSkin")],
                }],
            },
            GameplayAbility {
                id: "HealPulse".to_string(),
                cost_mana: 30.0,
                cost_stamina: 0.0,
                cooldown_s: 8.0,
                required_tags: vec![GameplayTag::new("State.Alive")],
                blocked_tags: vec![
                    GameplayTag::new("State.Silenced"),
                    GameplayTag::new("State.Stunned"),
                ],
                granted_effects: vec![GameplayEffect {
                    id: "Effect.HealPulse".to_string(),
                    duration_s: 5.0,
                    period_s: 1.0,
                    modifiers: vec![AttributeModifier {
                        attribute: "health".to_string(),
                        delta: 10.0,
                        is_multiplier: false,
                    }],
                    granted_tags: vec![GameplayTag::new("Buff.Regenerating")],
                }],
            },
        ];

        let abilities = abilities_list
            .into_iter()
            .map(|ability| (ability.id.clone(), ability))
            .collect();

        Self {
            attributes,
            abilities,
            active_effects: Vec::new(),
            owned_tags,
            cooldowns: BTreeMap::new(),
        }
    }

    /// Adds a persistent tag directly to the component.
    pub fn add_tag(&mut self, tag: GameplayTag) {
        self.owned_tags.insert(tag);
    }

    /// Removes a persistent tag from the component.
    pub fn remove_tag(&mut self, tag: &str) -> bool {
        self.owned_tags.remove(&GameplayTag(tag.to_string()))
    }

    /// Returns `true` if any owned tag or active effect tag matches `tag` (exact or hierarchical prefix).
    pub fn has_tag(&self, tag: &str) -> bool {
        if self.owned_tags.iter().any(|t| t.matches_prefix(tag)) {
            return true;
        }
        self.active_effects
            .iter()
            .flat_map(|active| active.effect.granted_tags.iter())
            .any(|t| t.matches_prefix(tag))
    }

    /// Collects all currently active tags (owned + effect-granted) in sorted order.
    pub fn active_tags(&self) -> Vec<String> {
        let mut set: BTreeSet<String> = self.owned_tags.iter().map(|t| t.0.clone()).collect();
        for active in &self.active_effects {
            for tag in &active.effect.granted_tags {
                set.insert(tag.0.clone());
            }
        }
        set.into_iter().collect()
    }

    /// Applies a [`GameplayEffect`] immediately or registers it as an active duration/periodic effect.
    pub fn apply_effect(&mut self, effect: GameplayEffect) {
        if effect.duration_s <= 0.0 {
            for modifier in &effect.modifiers {
                self.attributes.apply_modifier(modifier);
            }
            return;
        }

        if effect.period_s <= 0.0 {
            for modifier in &effect.modifiers {
                self.attributes.apply_modifier(modifier);
            }
            self.active_effects.push(ActiveGameplayEffect {
                remaining_s: effect.duration_s,
                next_tick_s: 0.0,
                effect,
            });
        } else {
            let next_tick_s = effect.period_s;
            self.active_effects.push(ActiveGameplayEffect {
                remaining_s: effect.duration_s,
                next_tick_s,
                effect,
            });
        }
    }

    /// Attempts to activate the ability identified by `id` at simulation time `now_s`.
    pub fn try_activate_ability(
        &mut self,
        id: &str,
        now_s: f32,
    ) -> Result<AbilityActivationReport, String> {
        let ability = self
            .abilities
            .get(id)
            .cloned()
            .ok_or_else(|| format!("unknown ability '{id}'"))?;

        if let Some(&cooldown_until) = self
            .cooldowns
            .get(id)
            .filter(|&&until| until > now_s)
        {
            return Err(format!(
                "ability '{id}' is on cooldown until {cooldown_until:.2}s"
            ));
        }

        for required in &ability.required_tags {
            if !self.has_tag(required.as_str()) {
                return Err(format!(
                    "ability '{id}' missing required tag '{}'",
                    required.as_str()
                ));
            }
        }

        for blocked in &ability.blocked_tags {
            if self.has_tag(blocked.as_str()) {
                return Err(format!(
                    "ability '{id}' blocked by tag '{}'",
                    blocked.as_str()
                ));
            }
        }

        if self.attributes.mana < ability.cost_mana {
            return Err(format!(
                "ability '{id}' requires {:.1} mana (have {:.1})",
                ability.cost_mana, self.attributes.mana
            ));
        }

        if self.attributes.stamina < ability.cost_stamina {
            return Err(format!(
                "ability '{id}' requires {:.1} stamina (have {:.1})",
                ability.cost_stamina, self.attributes.stamina
            ));
        }

        self.attributes.mana = (self.attributes.mana - ability.cost_mana).max(0.0);
        self.attributes.stamina = (self.attributes.stamina - ability.cost_stamina).max(0.0);

        let cooldown_until_s = now_s + ability.cooldown_s.max(0.0);
        self.cooldowns.insert(ability.id.clone(), cooldown_until_s);

        for effect in ability.granted_effects {
            self.apply_effect(effect);
        }

        Ok(AbilityActivationReport {
            ability_id: ability.id,
            activated: true,
            remaining_mana: self.attributes.mana,
            remaining_stamina: self.attributes.stamina,
            cooldown_until_s,
            active_tags: self.active_tags(),
        })
    }

    /// Advances active gameplay effects by `dt` seconds and clears cooldowns expired by `now_s`.
    pub fn tick(&mut self, dt: f32, now_s: f32) {
        self.cooldowns.retain(|_, &mut until| until > now_s);

        if !dt.is_finite() || dt <= 0.0 {
            return;
        }

        let mut periodic_modifiers = Vec::new();
        for active in &mut self.active_effects {
            let period = active.effect.period_s;
            if period > 0.0 {
                let effective_dt = dt.min(active.remaining_s.max(0.0));
                active.next_tick_s -= effective_dt;
                while active.next_tick_s <= 1e-6 {
                    periodic_modifiers.extend(active.effect.modifiers.iter().cloned());
                    active.next_tick_s += period;
                }
            }
            active.remaining_s -= dt;
        }

        for modifier in &periodic_modifiers {
            self.attributes.apply_modifier(modifier);
        }

        self.active_effects.retain(|active| active.remaining_s > 0.0);
    }
}

// ============================================================================
// 2. Visual StateTree / Behavior Tree Graph
// ============================================================================

/// Node type in a visual StateTree / Behavior Tree graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StateTreeNodeKind {
    Root,
    Selector,
    Sequence,
    Parallel,
    Task,
    Condition,
}

/// Evaluation result for a StateTree node or full tree pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StateTreeStatus {
    Success,
    Failure,
    Running,
}

/// Single node inside a [`StateTreeGraph`] with optional tag gate and 2D editor coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateTreeNode {
    pub id: u32,
    pub name: String,
    pub kind: StateTreeNodeKind,
    pub required_tag: Option<String>,
    pub children: Vec<u32>,
    pub ui_pos: [f32; 2],
}

/// Summary produced by evaluating a [`StateTreeGraph`] against a set of active gameplay tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateTreeExecutionReport {
    pub tree_name: String,
    pub active_task: Option<String>,
    pub visited_nodes: usize,
    pub status: StateTreeStatus,
}

/// Directed acyclic visual StateTree / Behavior Tree graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateTreeGraph {
    pub name: String,
    pub root_id: u32,
    pub nodes: BTreeMap<u32, StateTreeNode>,
}

impl StateTreeGraph {
    /// Evaluates the graph starting at `root_id` against `active_tags`.
    pub fn evaluate(&self, active_tags: &[String]) -> StateTreeExecutionReport {
        let mut visited_nodes = 0usize;
        let mut active_task: Option<String> = None;
        let mut recursion_guard = BTreeSet::new();

        let status = self.eval_node(
            self.root_id,
            active_tags,
            &mut visited_nodes,
            &mut active_task,
            &mut recursion_guard,
        );

        StateTreeExecutionReport {
            tree_name: self.name.clone(),
            active_task,
            visited_nodes,
            status,
        }
    }

    fn eval_node(
        &self,
        node_id: u32,
        active_tags: &[String],
        visited_nodes: &mut usize,
        active_task: &mut Option<String>,
        recursion_guard: &mut BTreeSet<u32>,
    ) -> StateTreeStatus {
        if !recursion_guard.insert(node_id) {
            return StateTreeStatus::Failure;
        }

        let Some(node) = self.nodes.get(&node_id) else {
            recursion_guard.remove(&node_id);
            return StateTreeStatus::Failure;
        };

        *visited_nodes += 1;

        if let Some(req) = &node.required_tag {
            let satisfied = active_tags
                .iter()
                .any(|tag| GameplayTag(tag.clone()).matches_prefix(req));
            if !satisfied {
                recursion_guard.remove(&node_id);
                return StateTreeStatus::Failure;
            }
        }

        let status = match node.kind {
            StateTreeNodeKind::Root | StateTreeNodeKind::Selector => {
                if node.children.is_empty() {
                    StateTreeStatus::Success
                } else {
                    let mut result = StateTreeStatus::Failure;
                    for &child_id in &node.children {
                        let child_status = self.eval_node(
                            child_id,
                            active_tags,
                            visited_nodes,
                            active_task,
                            recursion_guard,
                        );
                        if child_status != StateTreeStatus::Failure {
                            result = child_status;
                            break;
                        }
                    }
                    result
                }
            }
            StateTreeNodeKind::Sequence => {
                let mut result = StateTreeStatus::Success;
                for &child_id in &node.children {
                    let child_status = self.eval_node(
                        child_id,
                        active_tags,
                        visited_nodes,
                        active_task,
                        recursion_guard,
                    );
                    if child_status != StateTreeStatus::Success {
                        result = child_status;
                        break;
                    }
                }
                result
            }
            StateTreeNodeKind::Parallel => {
                if node.children.is_empty() {
                    StateTreeStatus::Success
                } else {
                    let mut any_failed = false;
                    let mut any_running = false;
                    for &child_id in &node.children {
                        let child_status = self.eval_node(
                            child_id,
                            active_tags,
                            visited_nodes,
                            active_task,
                            recursion_guard,
                        );
                        match child_status {
                            StateTreeStatus::Failure => any_failed = true,
                            StateTreeStatus::Running => any_running = true,
                            StateTreeStatus::Success => {}
                        }
                    }
                    if any_failed {
                        StateTreeStatus::Failure
                    } else if any_running {
                        StateTreeStatus::Running
                    } else {
                        StateTreeStatus::Success
                    }
                }
            }
            StateTreeNodeKind::Condition => {
                let mut result = StateTreeStatus::Success;
                for &child_id in &node.children {
                    let child_status = self.eval_node(
                        child_id,
                        active_tags,
                        visited_nodes,
                        active_task,
                        recursion_guard,
                    );
                    if child_status != StateTreeStatus::Success {
                        result = child_status;
                        break;
                    }
                }
                result
            }
            StateTreeNodeKind::Task => {
                *active_task = Some(node.name.clone());
                StateTreeStatus::Running
            }
        };

        recursion_guard.remove(&node_id);
        status
    }

    /// Tactical soldier AI preset: prioritize cover when low health, engage visible enemies, else patrol.
    pub fn preset_tactical_soldier_tree() -> Self {
        let nodes = [
            StateTreeNode {
                id: 0,
                name: "SoldierRoot".to_string(),
                kind: StateTreeNodeKind::Root,
                required_tag: None,
                children: vec![1],
                ui_pos: [0.0, 0.0],
            },
            StateTreeNode {
                id: 1,
                name: "TacticalSelector".to_string(),
                kind: StateTreeNodeKind::Selector,
                required_tag: None,
                children: vec![2, 5, 8],
                ui_pos: [0.0, 120.0],
            },
            StateTreeNode {
                id: 2,
                name: "TakeCoverBranch".to_string(),
                kind: StateTreeNodeKind::Sequence,
                required_tag: None,
                children: vec![3, 4],
                ui_pos: [-240.0, 260.0],
            },
            StateTreeNode {
                id: 3,
                name: "CheckLowHealth".to_string(),
                kind: StateTreeNodeKind::Condition,
                required_tag: Some("State.LowHealth".to_string()),
                children: Vec::new(),
                ui_pos: [-320.0, 400.0],
            },
            StateTreeNode {
                id: 4,
                name: "SeekCover".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [-160.0, 400.0],
            },
            StateTreeNode {
                id: 5,
                name: "CombatBranch".to_string(),
                kind: StateTreeNodeKind::Sequence,
                required_tag: None,
                children: vec![6, 7],
                ui_pos: [0.0, 260.0],
            },
            StateTreeNode {
                id: 6,
                name: "CheckEnemyVisible".to_string(),
                kind: StateTreeNodeKind::Condition,
                required_tag: Some("Perception.EnemyVisible".to_string()),
                children: Vec::new(),
                ui_pos: [-60.0, 400.0],
            },
            StateTreeNode {
                id: 7,
                name: "SuppressiveFire".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [80.0, 400.0],
            },
            StateTreeNode {
                id: 8,
                name: "PatrolWaypoint".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [240.0, 260.0],
            },
        ]
        .into_iter()
        .map(|node| (node.id, node))
        .collect();

        Self {
            name: "TacticalSoldier".to_string(),
            root_id: 0,
            nodes,
        }
    }

    /// Multi-phase boss AI preset with Phase 3 parallel enrage assault, Phase 2 shield, and Phase 1 melee.
    pub fn preset_boss_phase_tree() -> Self {
        let nodes = [
            StateTreeNode {
                id: 0,
                name: "BossRoot".to_string(),
                kind: StateTreeNodeKind::Root,
                required_tag: None,
                children: vec![1],
                ui_pos: [0.0, 0.0],
            },
            StateTreeNode {
                id: 1,
                name: "PhaseSelector".to_string(),
                kind: StateTreeNodeKind::Selector,
                required_tag: None,
                children: vec![2, 7, 10],
                ui_pos: [0.0, 120.0],
            },
            StateTreeNode {
                id: 2,
                name: "Phase3Enrage".to_string(),
                kind: StateTreeNodeKind::Sequence,
                required_tag: None,
                children: vec![3, 4],
                ui_pos: [-260.0, 260.0],
            },
            StateTreeNode {
                id: 3,
                name: "IsPhase3".to_string(),
                kind: StateTreeNodeKind::Condition,
                required_tag: Some("Boss.Phase3".to_string()),
                children: Vec::new(),
                ui_pos: [-360.0, 400.0],
            },
            StateTreeNode {
                id: 4,
                name: "EnrageParallel".to_string(),
                kind: StateTreeNodeKind::Parallel,
                required_tag: None,
                children: vec![5, 6],
                ui_pos: [-180.0, 400.0],
            },
            StateTreeNode {
                id: 5,
                name: "SummonMinions".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [-240.0, 540.0],
            },
            StateTreeNode {
                id: 6,
                name: "MeteorBarrage".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [-100.0, 540.0],
            },
            StateTreeNode {
                id: 7,
                name: "Phase2Shield".to_string(),
                kind: StateTreeNodeKind::Sequence,
                required_tag: None,
                children: vec![8, 9],
                ui_pos: [40.0, 260.0],
            },
            StateTreeNode {
                id: 8,
                name: "IsPhase2".to_string(),
                kind: StateTreeNodeKind::Condition,
                required_tag: Some("Boss.Phase2".to_string()),
                children: Vec::new(),
                ui_pos: [-10.0, 400.0],
            },
            StateTreeNode {
                id: 9,
                name: "AegisBarrier".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [120.0, 400.0],
            },
            StateTreeNode {
                id: 10,
                name: "CleaveCombo".to_string(),
                kind: StateTreeNodeKind::Task,
                required_tag: None,
                children: Vec::new(),
                ui_pos: [280.0, 260.0],
            },
        ]
        .into_iter()
        .map(|node| (node.id, node))
        .collect();

        Self {
            name: "BossPhaseTree".to_string(),
            root_id: 0,
            nodes,
        }
    }
}

// ============================================================================
// 3. Mass 100k+ Crowd SoA ECS
// ============================================================================

/// Telemetry returned by [`MassCrowdWorld::step`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MassCrowdStats {
    pub agent_count: usize,
    pub active_high_lod: usize,
    pub active_med_lod: usize,
    pub active_low_lod: usize,
    pub step_ms: f64,
    pub avg_speed: f32,
}

/// Structure-of-Arrays (SoA) mass crowd simulation world supporting 100k+ agents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MassCrowdWorld {
    pub px: Vec<f32>,
    pub pz: Vec<f32>,
    pub vx: Vec<f32>,
    pub vz: Vec<f32>,
    pub goal_x: Vec<f32>,
    pub goal_z: Vec<f32>,
    pub lod_tier: Vec<u8>,
    pub speed: Vec<f32>,
    pub arena_half_extent: f32,
}

impl MassCrowdWorld {
    /// Distance threshold (in meters) below which agents simulate at High LOD (tier 0).
    pub const HIGH_LOD_DIST_M: f32 = 40.0;
    /// Distance threshold (in meters) below which agents simulate at Medium LOD (tier 1).
    pub const MED_LOD_DIST_M: f32 = 120.0;

    /// Allocates and deterministically initializes `count` crowd agents across `[-arena_half_extent, arena_half_extent]`.
    pub fn new_crowd(count: usize, arena_half_extent: f32, seed: u64) -> Self {
        let extent = arena_half_extent.abs().max(1.0);
        let mut px = Vec::with_capacity(count);
        let mut pz = Vec::with_capacity(count);
        let mut vx = Vec::with_capacity(count);
        let mut vz = Vec::with_capacity(count);
        let mut goal_x = Vec::with_capacity(count);
        let mut goal_z = Vec::with_capacity(count);
        let mut lod_tier = Vec::with_capacity(count);
        let mut speed = Vec::with_capacity(count);

        let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
        for _ in 0..count {
            let x = (next_unit_f32(&mut state) * 2.0 - 1.0) * extent;
            let z = (next_unit_f32(&mut state) * 2.0 - 1.0) * extent;
            let gx = (next_unit_f32(&mut state) * 2.0 - 1.0) * extent;
            let gz = (next_unit_f32(&mut state) * 2.0 - 1.0) * extent;
            let spd = 2.5 + next_unit_f32(&mut state) * 4.0;

            px.push(x);
            pz.push(z);
            vx.push(0.0);
            vz.push(0.0);
            goal_x.push(gx);
            goal_z.push(gz);
            lod_tier.push(2);
            speed.push(spd);
        }

        Self {
            px,
            pz,
            vx,
            vz,
            goal_x,
            goal_z,
            lod_tier,
            speed,
            arena_half_extent: extent,
        }
    }

    /// Advances the entire crowd in parallel using Rayon with 3-tier camera distance LOD,
    /// smooth goal-seeking, and deterministic swirl separation.
    pub fn step(&mut self, dt: f32, camera_xz: [f32; 2]) -> MassCrowdStats {
        const CHUNK_SIZE: usize = 1024;
        const HIGH_SQ: f32 = MassCrowdWorld::HIGH_LOD_DIST_M * MassCrowdWorld::HIGH_LOD_DIST_M;
        const MED_SQ: f32 = MassCrowdWorld::MED_LOD_DIST_M * MassCrowdWorld::MED_LOD_DIST_M;

        let start = Instant::now();
        let agent_count = self.px.len();
        if agent_count == 0 {
            return MassCrowdStats {
                agent_count: 0,
                active_high_lod: 0,
                active_med_lod: 0,
                active_low_lod: 0,
                step_ms: start.elapsed().as_secs_f64() * 1000.0,
                avg_speed: 0.0,
            };
        }

        let safe_dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let cam_x = camera_xz[0];
        let cam_z = camera_xz[1];
        let extent = self.arena_half_extent;

        let (active_high_lod, active_med_lod, active_low_lod, speed_sum) = self
            .px
            .par_chunks_mut(CHUNK_SIZE)
            .zip(self.pz.par_chunks_mut(CHUNK_SIZE))
            .zip(self.vx.par_chunks_mut(CHUNK_SIZE))
            .zip(self.vz.par_chunks_mut(CHUNK_SIZE))
            .zip(self.goal_x.par_chunks_mut(CHUNK_SIZE))
            .zip(self.goal_z.par_chunks_mut(CHUNK_SIZE))
            .zip(self.lod_tier.par_chunks_mut(CHUNK_SIZE))
            .zip(self.speed.par_chunks(CHUNK_SIZE))
            .enumerate()
            .map(
                |(chunk_idx, (((((((px_c, pz_c), vx_c), vz_c), gx_c), gz_c), lod_c), spd_c))| {
                    let mut local_high = 0usize;
                    let mut local_med = 0usize;
                    let mut local_low = 0usize;
                    let mut local_speed_sum = 0.0_f64;
                    let base_idx = chunk_idx * CHUNK_SIZE;

                    for i in 0..px_c.len() {
                        let agent_id = (base_idx + i) as u64;
                        let x = px_c[i];
                        let z = pz_c[i];

                        // 3-tier camera distance LOD classification
                        let dx_cam = x - cam_x;
                        let dz_cam = z - cam_z;
                        let dist_sq = dx_cam * dx_cam + dz_cam * dz_cam;

                        let (tier, steer_rate, swirl_weight) = if dist_sq < HIGH_SQ {
                            local_high += 1;
                            (0u8, 8.0_f32, 0.35_f32)
                        } else if dist_sq < MED_SQ {
                            local_med += 1;
                            (1u8, 5.0_f32, 0.18_f32)
                        } else {
                            local_low += 1;
                            (2u8, 2.5_f32, 0.05_f32)
                        };
                        lod_c[i] = tier;

                        // Goal arrival & deterministic retargeting
                        let mut gx = gx_c[i];
                        let mut gz = gz_c[i];
                        let mut to_gx = gx - x;
                        let mut to_gz = gz - z;
                        let mut goal_dist_sq = to_gx * to_gx + to_gz * to_gz;

                        if goal_dist_sq < 2.25 {
                            let mut h = splitmix64(
                                agent_id
                                    .wrapping_mul(0xD1B5_4A32_D192_ED03)
                                    .wrapping_add(u64::from(x.to_bits()))
                                    ^ u64::from(z.to_bits()).rotate_left(17),
                            );
                            gx = (next_unit_f32(&mut h) * 2.0 - 1.0) * extent;
                            gz = (next_unit_f32(&mut h) * 2.0 - 1.0) * extent;
                            gx_c[i] = gx;
                            gz_c[i] = gz;
                            to_gx = gx - x;
                            to_gz = gz - z;
                            goal_dist_sq = to_gx * to_gx + to_gz * to_gz;
                        }

                        let inv_goal_dist = if goal_dist_sq > 1e-8 {
                            goal_dist_sq.sqrt().recip()
                        } else {
                            0.0
                        };
                        let dir_x = to_gx * inv_goal_dist;
                        let dir_z = to_gz * inv_goal_dist;

                        // Deterministic swirl separation perpendicular to travel direction
                        let swirl_sign = if (agent_id & 1) == 0 { 1.0_f32 } else { -1.0_f32 };
                        let phase = ((agent_id % 64) as f32) * 0.098_174_77 + (x + z) * 0.05;
                        let swirl_mag = swirl_sign * swirl_weight * phase.sin();
                        let sep_x = -dir_z * swirl_mag;
                        let sep_z = dir_x * swirl_mag;

                        let desired_speed = spd_c[i];
                        let mut steer_x = dir_x + sep_x;
                        let mut steer_z = dir_z + sep_z;
                        let steer_len = steer_x.hypot(steer_z);
                        if steer_len > 1e-6 {
                            let scale = desired_speed / steer_len;
                            steer_x *= scale;
                            steer_z *= scale;
                        }

                        // Smooth velocity steering + position integration
                        let alpha = (steer_rate * safe_dt).min(1.0);
                        let nvx = vx_c[i] + (steer_x - vx_c[i]) * alpha;
                        let nvz = vz_c[i] + (steer_z - vz_c[i]) * alpha;
                        vx_c[i] = nvx;
                        vz_c[i] = nvz;

                        px_c[i] = (x + nvx * safe_dt).clamp(-extent, extent);
                        pz_c[i] = (z + nvz * safe_dt).clamp(-extent, extent);

                        local_speed_sum += f64::from(nvx.hypot(nvz));
                    }

                    (local_high, local_med, local_low, local_speed_sum)
                },
            )
            .reduce(
                || (0usize, 0usize, 0usize, 0.0_f64),
                |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3),
            );

        let step_ms = start.elapsed().as_secs_f64() * 1000.0;
        let avg_speed = (speed_sum / agent_count as f64) as f32;

        MassCrowdStats {
            agent_count,
            active_high_lod,
            active_med_lod,
            active_low_lod,
            step_ms,
            avg_speed,
        }
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline]
fn next_unit_f32(state: &mut u64) -> f32 {
    *state = splitmix64(*state);
    ((*state >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gas_activation_cooldown_mana_cost_tag_blocking_and_periodic_tick() {
        let mut asc = AbilitySystemComponent::preset_action_rpg_hero();
        assert!(asc.has_tag("State"));
        assert!(asc.has_tag("State.Alive"));
        assert!(!asc.has_tag("State.Ali"));

        // Activate Fireball at t=0.0
        let report = asc
            .try_activate_ability("Fireball", 0.0)
            .expect("Fireball should activate");
        assert!(report.activated);
        assert_eq!(report.ability_id, "Fireball");
        assert!((report.remaining_mana - 75.0).abs() < 1e-4);
        assert!((report.cooldown_until_s - 3.0).abs() < 1e-4);
        assert!(asc.has_tag("State.Casting.Fire"));
        assert!((asc.attributes.damage_mult - 1.15).abs() < 1e-4);

        // Cooldown blocks immediate re-activation
        let cd_err = asc.try_activate_ability("Fireball", 1.5).unwrap_err();
        assert!(cd_err.contains("cooldown"));

        // Tag blocking: Stunned blocks Dash
        asc.add_tag(GameplayTag::new("State.Stunned"));
        let stun_err = asc.try_activate_ability("Dash", 1.5).unwrap_err();
        assert!(stun_err.contains("blocked"));
        asc.remove_tag("State.Stunned");

        // Periodic buff tick: damage hero then activate HealPulse (10 HP/s for 5s, costs 30 mana)
        asc.attributes.health = 60.0;
        let heal_report = asc
            .try_activate_ability("HealPulse", 2.0)
            .expect("HealPulse should activate");
        assert!((heal_report.remaining_mana - 45.0).abs() < 1e-4);
        assert!(asc.has_tag("Buff.Regenerating"));

        // Tick 3 seconds in 1s increments -> +30 health (60 -> 90)
        for step in 1..=3 {
            asc.tick(1.0, 2.0 + step as f32);
        }
        assert!((asc.attributes.health - 90.0).abs() < 1e-3);

        // Tick 3 more seconds -> remaining 2 ticks apply (+20 -> 110) and effect expires
        asc.tick(3.0, 8.0);
        assert!((asc.attributes.health - 110.0).abs() < 1e-3);
        assert!(!asc.has_tag("Buff.Regenerating"));

        // Mana exhaustion check: drain mana below Fireball's 25 cost
        asc.attributes.mana = 10.0;
        let mana_err = asc.try_activate_ability("Fireball", 10.0).unwrap_err();
        assert!(mana_err.contains("mana"));
    }

    #[test]
    fn state_tree_tactical_soldier_and_boss_evaluation() {
        let soldier = StateTreeGraph::preset_tactical_soldier_tree();

        // Low health overrides visible enemy
        let report_cover = soldier.evaluate(&[
            "State.LowHealth".to_string(),
            "Perception.EnemyVisible".to_string(),
        ]);
        assert_eq!(report_cover.status, StateTreeStatus::Running);
        assert_eq!(report_cover.active_task.as_deref(), Some("SeekCover"));
        assert!(report_cover.visited_nodes >= 4);

        // Enemy visible with healthy soldier -> SuppressiveFire
        let report_fire = soldier.evaluate(&["Perception.EnemyVisible".to_string()]);
        assert_eq!(report_fire.status, StateTreeStatus::Running);
        assert_eq!(report_fire.active_task.as_deref(), Some("SuppressiveFire"));

        // No tags -> fallback PatrolWaypoint
        let report_patrol = soldier.evaluate(&[]);
        assert_eq!(report_patrol.status, StateTreeStatus::Running);
        assert_eq!(report_patrol.active_task.as_deref(), Some("PatrolWaypoint"));

        // Boss phase tree evaluation
        let boss = StateTreeGraph::preset_boss_phase_tree();

        let p1 = boss.evaluate(&[]);
        assert_eq!(p1.status, StateTreeStatus::Running);
        assert_eq!(p1.active_task.as_deref(), Some("CleaveCombo"));

        let p2 = boss.evaluate(&["Boss.Phase2".to_string()]);
        assert_eq!(p2.status, StateTreeStatus::Running);
        assert_eq!(p2.active_task.as_deref(), Some("AegisBarrier"));

        let p3 = boss.evaluate(&["Boss.Phase3".to_string()]);
        assert_eq!(p3.status, StateTreeStatus::Running);
        assert_eq!(p3.active_task.as_deref(), Some("MeteorBarrage"));
    }

    #[test]
    fn mass_crowd_100k_agents_step_and_lod_distribution() {
        let mut world = MassCrowdWorld::new_crowd(100_000, 200.0, 42);
        let stats = world.step(1.0 / 60.0, [0.0, 0.0]);

        assert_eq!(stats.agent_count, 100_000);
        assert_eq!(
            stats.active_high_lod + stats.active_med_lod + stats.active_low_lod,
            100_000
        );
        assert!(stats.active_high_lod > 0, "expected high-LOD agents near camera");
        assert!(stats.active_med_lod > 0, "expected medium-LOD agents");
        assert!(stats.active_low_lod > 0, "expected low-LOD distant agents");
        assert!(stats.avg_speed.is_finite() && stats.avg_speed > 0.0);
        assert!(stats.step_ms.is_finite() && stats.step_ms >= 0.0);

        assert!(world.px.iter().all(|v| v.is_finite() && v.abs() <= 200.0));
        assert!(world.pz.iter().all(|v| v.is_finite() && v.abs() <= 200.0));
        assert!(world.vx.iter().all(|v| v.is_finite()));
        assert!(world.vz.iter().all(|v| v.is_finite()));
    }
}
