//! Open-world survival simulation subsystems.
//!
//! Covers:
//! - Biometrics & weather-coupled thermoregulation (`VitalStats`, `VitalRules`, `ClothingLoadout`,
//!   `HeatSource`) driven by [`WeatherSystem`]. Hunger, thirst, and cold death timers are OFF by
//!   default and controlled by definition data (`VitalRules`).
//! - Legacy 2D grid inventory (`InventoryGrid`) & [`CraftingQueue`] with both item-loss bugs fixed
//!   (transactional multi-stack insert and buffered `pending_outputs` when full). Prefer
//!   [`crate::inventory::InventoryStore`] for new transactional slot inventories.
//! - Lattice base building via [`crate::building::BuildingWorld`] (replacing the old cube-cell grid).
//! - Depletable & regrowing [`ResourceNode`]s and [`WildlifeAgent`] FSM.
//! - Versioned [`ChunkDelta`] persistence storing string definition IDs.

use crate::building::{BuildingPieceInstance, BuildingWorld};
use crate::defs::DefRegistry;
use crate::weather::WeatherSystem;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

// ============================================================================
// 1. Biometrics & Weather-Coupled Thermoregulation
// ============================================================================

/// Instantaneous weather telemetry snapshot for survival thermoregulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherSnapshot {
    pub ambient_temp_c: f32,
    pub wind_speed_mps: f32,
    pub rain_intensity: f32,
    pub snow_intensity: f32,
    pub humidity: f32,
}

impl WeatherSnapshot {
    pub fn from_weather(weather: &WeatherSystem) -> Self {
        Self {
            ambient_temp_c: weather.current.temperature_c,
            wind_speed_mps: weather.wind.speed,
            rain_intensity: weather.current.rain_intensity,
            snow_intensity: weather.current.snow_intensity,
            humidity: weather.current.humidity,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClothingLoadout {
    /// Thermal insulation in `clo` units (`0.0` = naked, `1.0` = jacket, `2.8` = arctic parka).
    pub insulation_clo: f32,
    /// Rain protection `[0.0, 1.0]`.
    pub waterproofness: f32,
    /// Wind blocking `[0.0, 1.0]`.
    pub wind_resistance: f32,
}

impl Default for ClothingLoadout {
    fn default() -> Self {
        Self {
            insulation_clo: 0.85,
            waterproofness: 0.35,
            wind_resistance: 0.45,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatSource {
    pub id: u32,
    pub position: Vec3,
    pub radius_m: f32,
    pub peak_temp_boost_c: f32,
    pub fuel_remaining_s: f32,
    pub active: bool,
}

impl HeatSource {
    pub fn campfire(id: u32, position: Vec3) -> Self {
        Self {
            id,
            position,
            radius_m: 6.5,
            peak_temp_boost_c: 42.0,
            fuel_remaining_s: 600.0,
            active: true,
        }
    }

    pub fn radiant_boost_c(&self, listener_pos: Vec3) -> f32 {
        if !self.active || self.fuel_remaining_s <= 0.0 || self.radius_m <= 0.0 {
            return 0.0;
        }
        let d = listener_pos.distance(self.position);
        if d >= self.radius_m {
            return 0.0;
        }
        let atten = 1.0 - (d / self.radius_m);
        self.peak_temp_boost_c * atten * atten
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalCondition {
    Hypothermic,
    Cold,
    Comfortable,
    Warm,
    Hyperthermic,
}

/// Data-driven survival rule toggles. All lethal timers default to `false`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VitalRules {
    pub hunger_death_enabled: bool,
    pub thirst_death_enabled: bool,
    pub cold_death_enabled: bool,
    pub heat_death_enabled: bool,
}

impl VitalRules {
    pub fn from_defs(defs: &DefRegistry) -> Self {
        Self {
            hunger_death_enabled: defs.tunable_bool("survival.hunger_death_enabled", false),
            thirst_death_enabled: defs.tunable_bool("survival.thirst_death_enabled", false),
            cold_death_enabled: defs.tunable_bool("survival.cold_death_enabled", false),
            heat_death_enabled: defs.tunable_bool("survival.heat_death_enabled", false),
        }
    }
}

/// Player physiological & thermal state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VitalStats {
    pub health: f32,
    pub hunger: f32,
    pub thirst: f32,
    pub stamina: f32,
    pub bleeding_rate: f32,
    pub core_temp_c: f32,
    pub wetness: f32,
    pub shelter_factor: f32,
    pub feels_like_c: f32,
    pub condition: ThermalCondition,
    pub rules: VitalRules,
}

impl Default for VitalStats {
    fn default() -> Self {
        Self {
            health: 100.0,
            hunger: 100.0,
            thirst: 100.0,
            stamina: 100.0,
            bleeding_rate: 0.0,
            core_temp_c: 37.0,
            wetness: 0.0,
            shelter_factor: 0.0,
            feels_like_c: 20.0,
            condition: ThermalCondition::Comfortable,
            rules: VitalRules::default(),
        }
    }
}

impl VitalStats {
    /// Step physiology & thermoregulation against weather, clothing, shelter, and radiant heat sources.
    pub fn step(
        &mut self,
        dt_s: f32,
        player_pos: Vec3,
        sprinting: bool,
        weather: WeatherSnapshot,
        clothing: ClothingLoadout,
        heat_sources: &[HeatSource],
    ) {
        let dt = dt_s.clamp(0.0, 10.0);
        let shelter = self.shelter_factor.clamp(0.0, 1.0);

        let mut radiant_c = 0.0_f32;
        for h in heat_sources {
            radiant_c += h.radiant_boost_c(player_pos);
        }

        let precip = (weather.rain_intensity + weather.snow_intensity * 0.45).clamp(0.0, 1.0);
        let soak_rate = precip * (1.0 - shelter) * (1.0 - clothing.waterproofness.clamp(0.0, 0.95)) * 0.14;
        let dry_rate = (0.015 + radiant_c * 0.008 + shelter * 0.02) * (1.0 - precip * (1.0 - shelter));
        self.wetness = (self.wetness + (soak_rate - dry_rate) * dt).clamp(0.0, 1.0);

        let eff_wind = weather.wind_speed_mps * (1.0 - shelter) * (1.0 - clothing.wind_resistance.clamp(0.0, 0.95));
        let wind_chill = if weather.ambient_temp_c < 15.0 {
            eff_wind * 0.42
        } else {
            eff_wind * 0.10
        };
        let wet_insul_penalty = 1.0 - self.wetness * 0.65;
        let clothing_warmth = clothing.insulation_clo * 7.5 * wet_insul_penalty;
        let wet_evap_chill = self.wetness * (4.5 + eff_wind * 0.35);

        self.feels_like_c = weather.ambient_temp_c - wind_chill - wet_evap_chill + clothing_warmth + radiant_c;

        let thermal_stress = if self.feels_like_c < 12.0 {
            -(12.0 - self.feels_like_c) * 0.0045
        } else if self.feels_like_c > 34.0 {
            (self.feels_like_c - 34.0) * 0.0045
        } else {
            (37.0 - self.core_temp_c) * 0.04
        };
        self.core_temp_c = (self.core_temp_c + thermal_stress * dt).clamp(32.0, 42.0);

        self.condition = if self.core_temp_c < 35.2 {
            ThermalCondition::Hypothermic
        } else if self.core_temp_c < 36.4 {
            ThermalCondition::Cold
        } else if self.core_temp_c > 39.2 {
            ThermalCondition::Hyperthermic
        } else if self.core_temp_c > 37.8 {
            ThermalCondition::Warm
        } else {
            ThermalCondition::Comfortable
        };

        let cold_mult = if self.core_temp_c < 36.4 { 1.8 } else { 1.0 };
        let heat_mult = if self.core_temp_c > 37.8 { 1.9 } else { 1.0 };
        let sprint_mult = if sprinting { 2.2 } else { 1.0 };
        self.hunger = (self.hunger - 0.025 * cold_mult * sprint_mult * dt).clamp(0.0, 100.0);
        self.thirst = (self.thirst - 0.038 * heat_mult * sprint_mult * dt).clamp(0.0, 100.0);

        if sprinting {
            self.stamina = (self.stamina - 14.0 * dt).clamp(0.0, 100.0);
        } else {
            let regen = if self.hunger > 20.0 && self.thirst > 20.0 { 11.0 } else { 4.0 };
            self.stamina = (self.stamina + regen * dt).clamp(0.0, 100.0);
        }

        // Only bleeding drains health by default; hunger/thirst/thermal death timers are gated by VitalRules.
        let mut hp_drain = self.bleeding_rate;
        if self.rules.cold_death_enabled && matches!(self.condition, ThermalCondition::Hypothermic) {
            hp_drain += 0.85;
        }
        if self.rules.heat_death_enabled && matches!(self.condition, ThermalCondition::Hyperthermic) {
            hp_drain += 0.85;
        }
        if self.rules.hunger_death_enabled && self.hunger <= 0.0 {
            hp_drain += 0.45;
        }
        if self.rules.thirst_death_enabled && self.thirst <= 0.0 {
            hp_drain += 0.65;
        }
        self.health = (self.health - hp_drain * dt).clamp(0.0, 100.0);
    }
}

// ============================================================================
// 2. Legacy 2D Spatial Grid Inventory & Crafting (item-loss bugs fixed)
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct ItemDef {
    pub id: u32,
    pub name: &'static str,
    pub width: u8,
    pub height: u8,
    pub weight_kg: f32,
    pub max_stack: u16,
    pub spoil_rate_per_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemInstance {
    pub instance_id: u64,
    pub item_id: u32,
    pub x: u8,
    pub y: u8,
    pub width: u8,
    pub height: u8,
    pub rotated: bool,
    pub stack: u16,
    pub unit_weight_kg: f32,
    pub durability: f32,
    pub freshness: f32,
    pub spoil_rate_per_s: f32,
}

impl ItemInstance {
    pub fn footprint(&self) -> (u8, u8) {
        if self.rotated {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// 2D spatial grid inventory with transactional multi-stack insertion (no silent overflow truncation).
#[derive(Clone, Debug)]
pub struct InventoryGrid {
    pub cols: u8,
    pub rows: u8,
    pub max_weight_kg: f32,
    pub items: Vec<ItemInstance>,
    next_instance_id: u64,
}

impl InventoryGrid {
    pub fn new(cols: u8, rows: u8, max_weight_kg: f32) -> Self {
        Self {
            cols: cols.max(1),
            rows: rows.max(1),
            max_weight_kg: max_weight_kg.max(1.0),
            items: Vec::new(),
            next_instance_id: 1,
        }
    }

    pub fn can_place(&self, x: u8, y: u8, w: u8, h: u8, ignore_instance: Option<u64>) -> bool {
        if w == 0 || h == 0 || x.saturating_add(w) > self.cols || y.saturating_add(h) > self.rows {
            return false;
        }
        for item in &self.items {
            if Some(item.instance_id) == ignore_instance {
                continue;
            }
            let (iw, ih) = item.footprint();
            let overlap_x = x < item.x + iw && x + w > item.x;
            let overlap_y = y < item.y + ih && y + h > item.y;
            if overlap_x && overlap_y {
                return false;
            }
        }
        true
    }

    /// Transactionally stack or place ALL `count` units across partial stacks and open slots.
    /// Returns `None` with ZERO state change if even 1 unit cannot fit (never truncates overflow).
    pub fn auto_insert(&mut self, def: &ItemDef, count: u16) -> Option<u64> {
        if count == 0 {
            return None;
        }
        let max_stack = def.max_stack.max(1);
        let mut staged = self.clone();
        let mut remaining = count;
        let mut first_touched_id: Option<u64> = None;

        if max_stack > 1 {
            for item in &mut staged.items {
                if remaining == 0 {
                    break;
                }
                if item.item_id == def.id && item.stack < max_stack {
                    let add = (max_stack - item.stack).min(remaining);
                    item.stack += add;
                    remaining -= add;
                    if first_touched_id.is_none() {
                        first_touched_id = Some(item.instance_id);
                    }
                }
            }
        }

        while remaining > 0 {
            let chunk = remaining.min(max_stack);
            let mut placed = false;
            'search: for rotated in [false, true] {
                let (w, h) = if rotated { (def.height, def.width) } else { (def.width, def.height) };
                for y in 0..staged.rows {
                    for x in 0..staged.cols {
                        if staged.can_place(x, y, w, h, None) {
                            let id = staged.next_instance_id;
                            staged.next_instance_id += 1;
                            staged.items.push(ItemInstance {
                                instance_id: id,
                                item_id: def.id,
                                x,
                                y,
                                width: def.width,
                                height: def.height,
                                rotated,
                                stack: chunk,
                                unit_weight_kg: def.weight_kg,
                                durability: 100.0,
                                freshness: 1.0,
                                spoil_rate_per_s: def.spoil_rate_per_s,
                            });
                            if first_touched_id.is_none() {
                                first_touched_id = Some(id);
                            }
                            remaining -= chunk;
                            placed = true;
                            break 'search;
                        }
                    }
                }
            }
            if !placed {
                return None;
            }
        }

        *self = staged;
        first_touched_id
    }

    pub fn rotate_item(&mut self, instance_id: u64) -> bool {
        let Some(idx) = self.items.iter().position(|i| i.instance_id == instance_id) else {
            return false;
        };
        let item = self.items[idx];
        let new_rot = !item.rotated;
        let (w, h) = if new_rot { (item.height, item.width) } else { (item.width, item.height) };
        if self.can_place(item.x, item.y, w, h, Some(instance_id)) {
            self.items[idx].rotated = new_rot;
            true
        } else {
            false
        }
    }

    pub fn count_item(&self, item_id: u32) -> u32 {
        self.items.iter().filter(|i| i.item_id == item_id).map(|i| i.stack as u32).sum()
    }

    pub fn consume_item(&mut self, item_id: u32, mut amount: u16) -> bool {
        if self.count_item(item_id) < amount as u32 {
            return false;
        }
        for item in &mut self.items {
            if item.item_id == item_id && amount > 0 {
                let take = item.stack.min(amount);
                item.stack -= take;
                amount -= take;
            }
        }
        self.items.retain(|i| i.stack > 0);
        true
    }

    pub fn total_weight_kg(&self) -> f32 {
        self.items.iter().map(|i| i.unit_weight_kg * i.stack as f32).sum()
    }

    pub fn encumbrance_ratio(&self) -> f32 {
        self.total_weight_kg() / self.max_weight_kg
    }

    pub fn tick_spoilage(&mut self, dt_s: f32, ambient_temp_c: f32) {
        let temp_mult = (0.3 + ((ambient_temp_c + 10.0) / 30.0).max(0.0)).clamp(0.25, 2.5);
        for item in &mut self.items {
            if item.spoil_rate_per_s > 0.0 {
                item.freshness = (item.freshness - item.spoil_rate_per_s * temp_mult * dt_s.max(0.0)).max(0.0);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct CraftingRecipe {
    pub id: u32,
    pub name: &'static str,
    pub ingredients: Vec<(u32, u16)>,
    pub output_item: ItemDef,
    pub output_count: u16,
    pub craft_time_s: f32,
}

#[derive(Clone, Debug)]
pub struct ActiveCraft {
    pub recipe: CraftingRecipe,
    pub remaining_s: f32,
}

#[derive(Clone, Debug, Default)]
pub struct CraftingQueue {
    pub queue: VecDeque<ActiveCraft>,
    /// Completed craft outputs buffered when inventory is full — never discarded.
    pub pending_outputs: Vec<(ItemDef, u16)>,
    pub completed_count: u32,
}

impl CraftingQueue {
    pub fn enqueue(&mut self, recipe: CraftingRecipe, inv: &mut InventoryGrid) -> bool {
        for &(item_id, qty) in &recipe.ingredients {
            if inv.count_item(item_id) < qty as u32 {
                return false;
            }
        }
        for &(item_id, qty) in &recipe.ingredients {
            inv.consume_item(item_id, qty);
        }
        let t = recipe.craft_time_s;
        self.queue.push_back(ActiveCraft {
            recipe,
            remaining_s: t,
        });
        true
    }

    pub fn collect_pending_outputs(&mut self, inv: &mut InventoryGrid) -> u32 {
        let pending = std::mem::take(&mut self.pending_outputs);
        let mut remaining = Vec::new();
        let mut delivered = 0u32;
        for (item, count) in pending {
            if inv.auto_insert(&item, count).is_some() {
                delivered += 1;
            } else {
                remaining.push((item, count));
            }
        }
        self.pending_outputs = remaining;
        delivered
    }

    pub fn step(&mut self, dt_s: f32, inv: &mut InventoryGrid) -> u32 {
        let _ = self.collect_pending_outputs(inv);
        let mut finished = 0;
        let mut budget = dt_s.max(0.0);
        while budget > 0.0 {
            let Some(front) = self.queue.front_mut() else {
                break;
            };
            if front.remaining_s <= budget {
                budget -= front.remaining_s;
                let done = self.queue.pop_front().unwrap();
                if inv
                    .auto_insert(&done.recipe.output_item, done.recipe.output_count)
                    .is_none()
                {
                    self.pending_outputs
                        .push((done.recipe.output_item, done.recipe.output_count));
                }
                self.completed_count += 1;
                finished += 1;
            } else {
                front.remaining_s -= budget;
                budget = 0.0;
            }
        }
        finished
    }
}

// ============================================================================
// 3. Resource Nodes & Wildlife Ecosystem AI
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum ResourceKind {
    Tree = 0,
    StoneBoulder = 1,
    IronOre = 2,
    BerryBush = 3,
}

impl ResourceKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Tree,
            1 => Self::StoneBoulder,
            2 => Self::IronOre,
            _ => Self::BerryBush,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResourceNode {
    pub id: u32,
    pub kind: ResourceKind,
    pub position: Vec3,
    pub remaining: u16,
    pub max_amount: u16,
    pub regrow_timer_s: f32,
    pub regrow_delay_s: f32,
}

impl ResourceNode {
    pub fn new(id: u32, kind: ResourceKind, position: Vec3, max_amount: u16) -> Self {
        Self {
            id,
            kind,
            position,
            remaining: max_amount,
            max_amount,
            regrow_timer_s: 0.0,
            regrow_delay_s: 120.0,
        }
    }

    pub fn harvest(&mut self, amount: u16) -> u16 {
        let taken = self.remaining.min(amount);
        self.remaining -= taken;
        if self.remaining == 0 {
            self.regrow_timer_s = self.regrow_delay_s;
        }
        taken
    }

    pub fn tick(&mut self, dt_s: f32) {
        if self.remaining == 0 && self.regrow_timer_s > 0.0 {
            self.regrow_timer_s = (self.regrow_timer_s - dt_s.max(0.0)).max(0.0);
            if self.regrow_timer_s == 0.0 {
                self.remaining = self.max_amount;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WildlifeSpecies {
    Deer,
    Wolf,
    Bear,
    Boar,
}

impl WildlifeSpecies {
    pub fn is_predator(self) -> bool {
        matches!(self, Self::Wolf | Self::Bear)
    }

    pub fn move_speed_mps(self) -> f32 {
        match self {
            Self::Deer => 8.5,
            Self::Wolf => 9.2,
            Self::Bear => 7.4,
            Self::Boar => 6.8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WildlifeState {
    Grazing,
    Alert,
    Fleeing,
    Stalking,
    Attacking,
}

#[derive(Clone, Copy, Debug)]
pub struct WildlifeAgent {
    pub id: u32,
    pub species: WildlifeSpecies,
    pub position: Vec3,
    pub home: Vec3,
    pub state: WildlifeState,
    pub hp: f32,
}

impl WildlifeAgent {
    pub fn new(id: u32, species: WildlifeSpecies, position: Vec3) -> Self {
        Self {
            id,
            species,
            position,
            home: position,
            state: WildlifeState::Grazing,
            hp: if species == WildlifeSpecies::Bear { 220.0 } else { 80.0 },
        }
    }

    pub fn step(&mut self, dt_s: f32, player_pos: Vec3) -> f32 {
        if self.hp <= 0.0 {
            return 0.0;
        }
        let dt = dt_s.clamp(0.0, 0.25);
        let to_player = player_pos - self.position;
        let dist = to_player.length();
        let dir = if dist > 1.0e-4 { to_player / dist } else { Vec3::X };

        let mut damage_dealt = 0.0;
        if self.species.is_predator() {
            if dist < 2.2 {
                self.state = WildlifeState::Attacking;
                damage_dealt = if self.species == WildlifeSpecies::Bear { 22.0 } else { 12.0 } * dt;
            } else if dist < 18.0 {
                self.state = WildlifeState::Stalking;
                self.position += Vec3::new(dir.x, 0.0, dir.z) * (self.species.move_speed_mps() * dt);
            } else {
                self.state = WildlifeState::Grazing;
                let home_delta = self.home - self.position;
                if home_delta.length() > 1.0 {
                    self.position += home_delta.normalize_or_zero() * (2.5 * dt);
                }
            }
        } else if dist < 12.0 {
            self.state = WildlifeState::Fleeing;
            self.position -= Vec3::new(dir.x, 0.0, dir.z) * (self.species.move_speed_mps() * dt);
        } else if dist < 20.0 {
            self.state = WildlifeState::Alert;
        } else {
            self.state = WildlifeState::Grazing;
        }
        damage_dealt
    }
}

// ============================================================================
// 4. Versioned Chunk Persistence (String IDs, never numeric indices)
// ============================================================================

const CHUNK_DELTA_MAGIC: [u8; 4] = *b"ACHK";
const CHUNK_DELTA_VERSION: u16 = 2;

/// Persistent open-world survival chunk delta storing string-ID building pieces and resource nodes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChunkDelta {
    pub chunk_coord: [i32; 2],
    pub pieces: Vec<BuildingPieceInstance>,
    pub resources: Vec<ResourceNode>,
}

impl ChunkDelta {
    pub fn to_bytes(&self) -> Vec<u8> {
        let json_bytes = serde_json::to_vec(self).unwrap_or_default();
        let mut out = Vec::with_capacity(6 + json_bytes.len());
        out.extend_from_slice(&CHUNK_DELTA_MAGIC);
        out.extend_from_slice(&CHUNK_DELTA_VERSION.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < 6 || bytes[0..4] != CHUNK_DELTA_MAGIC {
            return Err("invalid chunk delta magic");
        }
        let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
        if ver != CHUNK_DELTA_VERSION {
            return Err("unsupported chunk delta version");
        }
        serde_json::from_slice(&bytes[6..]).map_err(|_| "corrupt chunk delta payload")
    }
}

// ============================================================================
// 5. Survival simulation
// ============================================================================

#[derive(Clone, Debug)]
pub struct SurvivalWorld {
    pub vitals: VitalStats,
    pub clothing: ClothingLoadout,
    pub inventory: InventoryGrid,
    pub crafting: CraftingQueue,
    pub heat_sources: Vec<HeatSource>,
    pub resources: Vec<ResourceNode>,
    pub wildlife: Vec<WildlifeAgent>,
}

impl Default for SurvivalWorld {
    fn default() -> Self {
        Self {
            vitals: VitalStats::default(),
            clothing: ClothingLoadout::default(),
            inventory: InventoryGrid::new(10, 8, 45.0),
            crafting: CraftingQueue::default(),
            heat_sources: vec![HeatSource::campfire(1, Vec3::new(2.0, 0.0, 2.0))],
            resources: vec![
                ResourceNode::new(1, ResourceKind::Tree, Vec3::new(-8.0, 0.0, -5.0), 100),
                ResourceNode::new(2, ResourceKind::StoneBoulder, Vec3::new(9.0, 0.0, -6.0), 120),
                ResourceNode::new(3, ResourceKind::IronOre, Vec3::new(12.0, 0.0, 4.0), 80),
                ResourceNode::new(4, ResourceKind::BerryBush, Vec3::new(-5.0, 0.0, 7.0), 40),
            ],
            wildlife: vec![
                WildlifeAgent::new(1, WildlifeSpecies::Deer, Vec3::new(-18.0, 0.0, -14.0)),
                WildlifeAgent::new(2, WildlifeSpecies::Wolf, Vec3::new(22.0, 0.0, -20.0)),
            ],
        }
    }
}

impl SurvivalWorld {
    pub fn step(
        &mut self,
        dt_s: f32,
        player_pos: Vec3,
        sprinting: bool,
        weather: &WeatherSystem,
        shelter_factor: f32,
    ) {
        let dt = dt_s.clamp(0.0, 10.0);
        for h in &mut self.heat_sources {
            if h.active && h.fuel_remaining_s > 0.0 {
                h.fuel_remaining_s = (h.fuel_remaining_s - dt).max(0.0);
                if h.fuel_remaining_s == 0.0 {
                    h.active = false;
                }
            }
        }
        self.vitals.shelter_factor = shelter_factor;
        let snap = WeatherSnapshot::from_weather(weather);
        self.vitals
            .step(dt, player_pos, sprinting, snap, self.clothing, &self.heat_sources);
        self.inventory.tick_spoilage(dt, snap.ambient_temp_c);
        self.crafting.step(dt, &mut self.inventory);
        for r in &mut self.resources {
            r.tick(dt);
        }
        let mut bite_dmg = 0.0;
        for w in &mut self.wildlife {
            bite_dmg += w.step(dt, player_pos);
        }
        if bite_dmg > 0.0 {
            self.vitals.health = (self.vitals.health - bite_dmg).max(0.0);
        }
    }

    pub fn export_chunk_delta(&self, chunk_coord: [i32; 2], building: &BuildingWorld) -> ChunkDelta {
        ChunkDelta {
            chunk_coord,
            pieces: building.pieces.values().cloned().collect(),
            resources: self.resources.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::{EdgeSide, PlaceRequest};
    use crate::inventory::{ContainerKind, InventoryStore};
    use crate::weather::WeatherPreset;

    #[test]
    fn thermoregulation_cools_in_blizzard_and_warms_by_campfire_without_death_timer() {
        let blizzard = WeatherSystem::from_preset(WeatherPreset::Blizzard);
        let snap = WeatherSnapshot::from_weather(&blizzard);
        let mut vitals = VitalStats {
            hunger: 0.0,
            thirst: 0.0,
            ..Default::default()
        };
        let light_cloth = ClothingLoadout {
            insulation_clo: 0.3,
            waterproofness: 0.1,
            wind_resistance: 0.1,
        };

        // Even with hunger=0, thirst=0, and blizzard cold for 200 seconds, default rules NEVER kill on a timer!
        for _ in 0..200 {
            vitals.step(1.0, Vec3::ZERO, false, snap, light_cloth, &[]);
        }
        assert!(vitals.core_temp_c < 36.2, "blizzard must drop core temp: {}", vitals.core_temp_c);
        assert!(
            (vitals.health - 100.0).abs() < 1e-4,
            "hunger/thirst/cold must not drain health under default rules, got {}",
            vitals.health
        );
        let cold_temp = vitals.core_temp_c;

        vitals.shelter_factor = 0.9;
        let fire = [HeatSource::campfire(1, Vec3::new(1.0, 0.0, 0.0))];
        for _ in 0..120 {
            vitals.step(1.0, Vec3::ZERO, false, snap, light_cloth, &fire);
        }
        assert!(vitals.core_temp_c > cold_temp, "campfire + shelter must warm player");
    }

    #[test]
    fn inventory_grid_auto_insert_conserves_overflow_and_rejects_full_atomically() {
        let mut inv = InventoryGrid::new(2, 1, 50.0);
        let item = ItemDef {
            id: 1,
            name: "Plank",
            width: 1,
            height: 1,
            weight_kg: 1.0,
            max_stack: 5,
            spoil_rate_per_s: 0.0,
        };
        // Inserting 8 items across 2 slots (max_stack 5) splits into 5 + 3 with zero loss!
        assert!(inv.auto_insert(&item, 8).is_some());
        assert_eq!(inv.count_item(1), 8);

        // Inserting 5 more only has room for 2 -> must fail atomically with count still 8!
        assert!(inv.auto_insert(&item, 5).is_none());
        assert_eq!(inv.count_item(1), 8);
    }

    #[test]
    fn crafting_queue_preserves_output_when_inventory_is_full() {
        let mut inv = InventoryGrid::new(1, 1, 30.0);
        let wood = ItemDef {
            id: 10,
            name: "Plank",
            width: 1,
            height: 1,
            weight_kg: 0.5,
            max_stack: 50,
            spoil_rate_per_s: 0.0,
        };
        let tool = ItemDef {
            id: 20,
            name: "Tool",
            width: 1,
            height: 1,
            weight_kg: 2.0,
            max_stack: 1,
            spoil_rate_per_s: 0.0,
        };
        inv.auto_insert(&wood, 10);

        let recipe = CraftingRecipe {
            id: 1,
            name: "Tool",
            ingredients: vec![(10, 4)],
            output_item: tool,
            output_count: 1,
            craft_time_s: 2.0,
        };
        let mut q = CraftingQueue::default();
        assert!(q.enqueue(recipe, &mut inv));
        assert_eq!(inv.count_item(10), 6); // 1x1 slot still occupied by remaining 6 planks!
        assert_eq!(q.step(3.0, &mut inv), 1);
        // Output could not fit in 1x1 grid -> buffered in pending_outputs, NOT discarded!
        assert_eq!(q.pending_outputs.len(), 1);
        assert!(inv.consume_item(10, 6));
        assert_eq!(q.collect_pending_outputs(&mut inv), 1);
        assert_eq!(inv.count_item(20), 1);
    }

    #[test]
    fn wildlife_predator_stalks_and_prey_flees() {
        let mut deer = WildlifeAgent::new(1, WildlifeSpecies::Deer, Vec3::new(6.0, 0.0, 0.0));
        let mut wolf = WildlifeAgent::new(2, WildlifeSpecies::Wolf, Vec3::new(10.0, 0.0, 0.0));

        deer.step(0.5, Vec3::ZERO);
        wolf.step(0.5, Vec3::ZERO);

        assert_eq!(deer.state, WildlifeState::Fleeing);
        assert!(deer.position.x > 6.0);
        assert_eq!(wolf.state, WildlifeState::Stalking);
        assert!(wolf.position.x < 10.0);
    }

    #[test]
    fn chunk_delta_round_trip_preserves_string_id_lattice_pieces() {
        let mut world = SurvivalWorld::default();
        let defs = DefRegistry::sample_neutral_pack();
        let mut inventories = InventoryStore::new();
        inventories
            .create_container("builder", ContainerKind::Player, [0.0; 3], 4, None, false)
            .unwrap();
        inventories.insert_items("builder", "plank", 32, &defs).unwrap();
        let actors = vec!["builder".to_string()];
        let mut building = BuildingWorld::new();
        for request in [
            PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]),
            PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::North, 0),
        ] {
            building.place(&request, &mut inventories, &actors, &defs).unwrap();
        }
        world.resources[0].harvest(40);
        let delta = world.export_chunk_delta([3, -7], &building);
        let bytes = delta.to_bytes();
        let decoded = ChunkDelta::from_bytes(&bytes).expect("decode chunk delta");
        assert_eq!(decoded.chunk_coord, [3, -7]);
        let ids: Vec<_> = decoded.pieces.iter().map(|p| p.piece_def_id.as_str()).collect();
        assert_eq!(ids, ["foundation_t1", "full_wall_t1"]);
        assert_eq!(decoded.resources, delta.resources);
    }
}
