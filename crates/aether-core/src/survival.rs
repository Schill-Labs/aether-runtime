//! AAA Open-World Survival Simulation Subsystems.
//!
//! Covers:
//! - Biometrics & weather-coupled thermoregulation (`VitalStats`, `ClothingLoadout`, `HeatSource`)
//!   driven directly by [`WeatherSystem`].
//! - 2D Spatial Grid Inventory (`InventoryGrid` with item rotation, weight/encumbrance,
//!   durability & temperature-coupled spoilage) + multi-tier [`CraftingQueue`].
//! - 3D Socket-Snapping [`BuildingGrid`] with BFS structural-stability propagation and
//!   automatic collapse cascades when supports are destroyed.
//! - Depletable & regrowing [`ResourceNode`]s.
//! - Predator/prey [`WildlifeAgent`] ecosystem FSM.
//! - Compact binary [`ChunkDelta`] persistence round-trip (`to_bytes` / `from_bytes`).

use crate::weather::WeatherSystem;
use glam::Vec3;
use std::collections::{HashMap, VecDeque};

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

        // Radiant heat from nearby active campfires/forges.
        let mut radiant_c = 0.0_f32;
        for h in heat_sources {
            radiant_c += h.radiant_boost_c(player_pos);
        }

        // Wetness accumulation from rain/snow vs drying from heat/shelter.
        let precip = (weather.rain_intensity + weather.snow_intensity * 0.45).clamp(0.0, 1.0);
        let soak_rate = precip * (1.0 - shelter) * (1.0 - clothing.waterproofness.clamp(0.0, 0.95)) * 0.14;
        let dry_rate = (0.015 + radiant_c * 0.008 + shelter * 0.02) * (1.0 - precip * (1.0 - shelter));
        self.wetness = (self.wetness + (soak_rate - dry_rate) * dt).clamp(0.0, 1.0);

        // Effective wind chill + clothing insulation + wetness penalty + radiant heat.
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

        // Core body temperature drifts gently toward homeostatic equilibrium (37.0 C).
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

        // Metabolic drain (cold increases hunger; heat/sprinting increases thirst).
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

        // Health effects from bleeding, extreme thermal stress, starvation, or dehydration.
        let mut hp_drain = self.bleeding_rate;
        if matches!(self.condition, ThermalCondition::Hypothermic | ThermalCondition::Hyperthermic) {
            hp_drain += 0.85;
        }
        if self.hunger <= 0.0 {
            hp_drain += 0.45;
        }
        if self.thirst <= 0.0 {
            hp_drain += 0.65;
        }
        self.health = (self.health - hp_drain * dt).clamp(0.0, 100.0);
    }
}

// ============================================================================
// 2. 2D Spatial Grid Inventory & Crafting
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

/// 2D spatial grid inventory (Tarkov/DayZ-style) with rotation, weight encumbrance, and spoilage.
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

    /// Automatically stack or find the first open grid slot (trying both unrotated and rotated).
    pub fn auto_insert(&mut self, def: &ItemDef, count: u16) -> Option<u64> {
        if count == 0 {
            return None;
        }
        // Try stacking onto an existing partial stack first.
        if def.max_stack > 1 {
            for item in &mut self.items {
                if item.item_id == def.id && item.stack + count <= def.max_stack {
                    item.stack += count;
                    return Some(item.instance_id);
                }
            }
        }

        for rotated in [false, true] {
            let (w, h) = if rotated { (def.height, def.width) } else { (def.width, def.height) };
            for y in 0..self.rows {
                for x in 0..self.cols {
                    if self.can_place(x, y, w, h, None) {
                        let id = self.next_instance_id;
                        self.next_instance_id += 1;
                        self.items.push(ItemInstance {
                            instance_id: id,
                            item_id: def.id,
                            x,
                            y,
                            width: def.width,
                            height: def.height,
                            rotated,
                            stack: count.min(def.max_stack.max(1)),
                            unit_weight_kg: def.weight_kg,
                            durability: 100.0,
                            freshness: 1.0,
                            spoil_rate_per_s: def.spoil_rate_per_s,
                        });
                        return Some(id);
                    }
                }
            }
        }
        None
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

    pub fn step(&mut self, dt_s: f32, inv: &mut InventoryGrid) -> u32 {
        let mut finished = 0;
        let mut budget = dt_s.max(0.0);
        while budget > 0.0 {
            let Some(front) = self.queue.front_mut() else {
                break;
            };
            if front.remaining_s <= budget {
                budget -= front.remaining_s;
                let done = self.queue.pop_front().unwrap();
                inv.auto_insert(&done.recipe.output_item, done.recipe.output_count);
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
// 3. 3D Socket-Snapping Building Grid & BFS Structural Stability Solver
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BuildTier {
    Thatch = 0,
    Wood = 1,
    Stone = 2,
    Metal = 3,
}

impl BuildTier {
    pub fn max_hp(self) -> f32 {
        match self {
            Self::Thatch => 100.0,
            Self::Wood => 250.0,
            Self::Stone => 500.0,
            Self::Metal => 1000.0,
        }
    }

    /// Stability decay per horizontal cantilever hop.
    pub fn horizontal_decay(self) -> f32 {
        match self {
            Self::Thatch => 0.36,
            Self::Wood => 0.25,
            Self::Stone => 0.16,
            Self::Metal => 0.10,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Thatch,
            1 => Self::Wood,
            2 => Self::Stone,
            _ => Self::Metal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BuildPieceKind {
    Foundation = 0,
    Wall = 1,
    Floor = 2,
    Roof = 3,
    Pillar = 4,
    Doorway = 5,
}

impl BuildPieceKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Foundation,
            1 => Self::Wall,
            2 => Self::Floor,
            3 => Self::Roof,
            4 => Self::Pillar,
            _ => Self::Doorway,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildPiece {
    pub id: u32,
    pub cell: [i32; 3],
    pub kind: BuildPieceKind,
    pub tier: BuildTier,
    pub rotation_90: u8,
    pub hp: f32,
    pub max_hp: f32,
    pub stability: f32,
}

/// 3D socket-snapping base-building grid with BFS structural stability & collapse cascades.
#[derive(Clone, Debug, Default)]
pub struct BuildingGrid {
    pub cell_size_m: f32,
    pub pieces: HashMap<[i32; 3], BuildPiece>,
    next_id: u32,
}

impl BuildingGrid {
    pub fn new(cell_size_m: f32) -> Self {
        Self {
            cell_size_m: cell_size_m.max(1.0),
            pieces: HashMap::new(),
            next_id: 1,
        }
    }

    /// Place a snapped building piece if its socket is valid and unoccupied, then solve stability.
    pub fn place_piece(
        &mut self,
        cell: [i32; 3],
        kind: BuildPieceKind,
        tier: BuildTier,
        rotation_90: u8,
    ) -> Result<u32, &'static str> {
        if self.pieces.contains_key(&cell) {
            return Err("cell already occupied");
        }
        if kind == BuildPieceKind::Foundation {
            if cell[1] != 0 {
                return Err("foundations must snap to ground level y=0");
            }
        } else {
            // Non-foundations require at least one adjacent or underlying support piece.
            let neighbors = [
                [cell[0], cell[1] - 1, cell[2]],
                [cell[0] + 1, cell[1], cell[2]],
                [cell[0] - 1, cell[1], cell[2]],
                [cell[0], cell[1], cell[2] + 1],
                [cell[0], cell[1], cell[2] - 1],
            ];
            if !neighbors.iter().any(|n| self.pieces.contains_key(n)) {
                return Err("no structural socket support");
            }
        }

        let id = self.next_id;
        self.next_id += 1;
        let max_hp = tier.max_hp();
        self.pieces.insert(
            cell,
            BuildPiece {
                id,
                cell,
                kind,
                tier,
                rotation_90: rotation_90 & 3,
                hp: max_hp,
                max_hp,
                stability: 0.0,
            },
        );
        let collapsed = self.recompute_stability_and_collapse();
        if collapsed.contains(&id) {
            return Err("insufficient structural stability");
        }
        Ok(id)
    }

    /// Damage a piece at `cell`; if destroyed, runs BFS stability & returns all collapsed piece IDs.
    pub fn damage_cell(&mut self, cell: [i32; 3], damage: f32) -> Vec<u32> {
        let mut destroyed = Vec::new();
        if let Some(p) = self.pieces.get_mut(&cell) {
            p.hp -= damage.max(0.0);
            if p.hp <= 0.0 {
                let id = p.id;
                self.pieces.remove(&cell);
                destroyed.push(id);
                destroyed.extend(self.recompute_stability_and_collapse());
            }
        }
        destroyed
    }

    /// Breadth-first structural stability solver from all grounded foundations (`stability = 1.0`).
    /// Pieces dropping below `0.15` stability collapse automatically.
    pub fn recompute_stability_and_collapse(&mut self) -> Vec<u32> {
        for p in self.pieces.values_mut() {
            p.stability = 0.0;
        }
        let mut queue = VecDeque::new();
        for (&cell, p) in self.pieces.iter_mut() {
            if p.kind == BuildPieceKind::Foundation && cell[1] == 0 {
                p.stability = 1.0;
                queue.push_back(cell);
            }
        }

        let dirs = [
            ([0, 1, 0], true),
            ([1, 0, 0], false),
            ([-1, 0, 0], false),
            ([0, 0, 1], false),
            ([0, 0, -1], false),
        ];

        while let Some(curr) = queue.pop_front() {
            let curr_stab = self.pieces[&curr].stability;
            for (d, is_up) in dirs {
                let next = [curr[0] + d[0], curr[1] + d[1], curr[2] + d[2]];
                if let Some(np) = self.pieces.get_mut(&next) {
                    let propagated = if is_up {
                        (curr_stab - 0.02).max(0.0)
                    } else {
                        (curr_stab - np.tier.horizontal_decay()).max(0.0)
                    };
                    if propagated > np.stability + 1.0e-4 {
                        np.stability = propagated;
                        queue.push_back(next);
                    }
                }
            }
        }

        let mut collapsed = Vec::new();
        self.pieces.retain(|_, p| {
            if p.stability < 0.15 {
                collapsed.push(p.id);
                false
            } else {
                true
            }
        });
        collapsed
    }

    /// Returns whether `world_pos` is sheltered beneath an intact roof/floor piece.
    pub fn shelter_factor_at(&self, world_pos: Vec3) -> f32 {
        let cx = (world_pos.x / self.cell_size_m).floor() as i32;
        let cz = (world_pos.z / self.cell_size_m).floor() as i32;
        let has_overhead = self
            .pieces
            .values()
            .any(|p| p.cell[0] == cx && p.cell[2] == cz && p.cell[1] >= 1 && matches!(p.kind, BuildPieceKind::Roof | BuildPieceKind::Floor));
        if has_overhead { 0.85 } else { 0.0 }
    }
}

// ============================================================================
// 4. Resource Nodes & Wildlife Ecosystem AI
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq)]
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
// 5. Compact Binary Chunk Persistence (ChunkDelta)
// ============================================================================

const CHUNK_DELTA_MAGIC: [u8; 4] = *b"ACHK";
const CHUNK_DELTA_VERSION: u16 = 1;

/// Compact binary serialization for persistent open-world survival chunk deltas.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkDelta {
    pub chunk_coord: [i32; 2],
    pub pieces: Vec<BuildPiece>,
    pub resources: Vec<ResourceNode>,
}

impl ChunkDelta {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.pieces.len() * 32 + self.resources.len() * 28);
        out.extend_from_slice(&CHUNK_DELTA_MAGIC);
        out.extend_from_slice(&CHUNK_DELTA_VERSION.to_le_bytes());
        out.extend_from_slice(&self.chunk_coord[0].to_le_bytes());
        out.extend_from_slice(&self.chunk_coord[1].to_le_bytes());
        out.extend_from_slice(&(self.pieces.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.resources.len() as u32).to_le_bytes());

        for p in &self.pieces {
            out.extend_from_slice(&p.id.to_le_bytes());
            for c in p.cell {
                out.extend_from_slice(&c.to_le_bytes());
            }
            out.push(p.kind as u8);
            out.push(p.tier as u8);
            out.push(p.rotation_90);
            out.extend_from_slice(&p.hp.to_le_bytes());
            out.extend_from_slice(&p.max_hp.to_le_bytes());
            out.extend_from_slice(&p.stability.to_le_bytes());
        }
        for r in &self.resources {
            out.extend_from_slice(&r.id.to_le_bytes());
            out.push(r.kind as u8);
            for v in r.position.to_array() {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&r.remaining.to_le_bytes());
            out.extend_from_slice(&r.max_amount.to_le_bytes());
            out.extend_from_slice(&r.regrow_timer_s.to_le_bytes());
            out.extend_from_slice(&r.regrow_delay_s.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < 22 || bytes[0..4] != CHUNK_DELTA_MAGIC {
            return Err("invalid chunk delta magic");
        }
        let mut off = 4;
        let read_u16 = |b: &[u8], o: &mut usize| -> Result<u16, &'static str> {
            let s: [u8; 2] = b.get(*o..*o + 2).ok_or("eof")?.try_into().unwrap();
            *o += 2;
            Ok(u16::from_le_bytes(s))
        };
        let read_u32 = |b: &[u8], o: &mut usize| -> Result<u32, &'static str> {
            let s: [u8; 4] = b.get(*o..*o + 4).ok_or("eof")?.try_into().unwrap();
            *o += 4;
            Ok(u32::from_le_bytes(s))
        };
        let read_i32 = |b: &[u8], o: &mut usize| -> Result<i32, &'static str> {
            let s: [u8; 4] = b.get(*o..*o + 4).ok_or("eof")?.try_into().unwrap();
            *o += 4;
            Ok(i32::from_le_bytes(s))
        };
        let read_f32 = |b: &[u8], o: &mut usize| -> Result<f32, &'static str> {
            let s: [u8; 4] = b.get(*o..*o + 4).ok_or("eof")?.try_into().unwrap();
            *o += 4;
            Ok(f32::from_le_bytes(s))
        };

        let ver = read_u16(bytes, &mut off)?;
        if ver != CHUNK_DELTA_VERSION {
            return Err("unsupported chunk delta version");
        }
        let cx = read_i32(bytes, &mut off)?;
        let cz = read_i32(bytes, &mut off)?;
        let np = read_u32(bytes, &mut off)? as usize;
        let nr = read_u32(bytes, &mut off)? as usize;

        let mut pieces = Vec::with_capacity(np);
        for _ in 0..np {
            let id = read_u32(bytes, &mut off)?;
            let cell = [read_i32(bytes, &mut off)?, read_i32(bytes, &mut off)?, read_i32(bytes, &mut off)?];
            let kind = BuildPieceKind::from_u8(*bytes.get(off).ok_or("eof")?);
            off += 1;
            let tier = BuildTier::from_u8(*bytes.get(off).ok_or("eof")?);
            off += 1;
            let rotation_90 = *bytes.get(off).ok_or("eof")?;
            off += 1;
            let hp = read_f32(bytes, &mut off)?;
            let max_hp = read_f32(bytes, &mut off)?;
            let stability = read_f32(bytes, &mut off)?;
            pieces.push(BuildPiece { id, cell, kind, tier, rotation_90, hp, max_hp, stability });
        }

        let mut resources = Vec::with_capacity(nr);
        for _ in 0..nr {
            let id = read_u32(bytes, &mut off)?;
            let kind = ResourceKind::from_u8(*bytes.get(off).ok_or("eof")?);
            off += 1;
            let position = Vec3::new(read_f32(bytes, &mut off)?, read_f32(bytes, &mut off)?, read_f32(bytes, &mut off)?);
            let remaining = read_u16(bytes, &mut off)?;
            let max_amount = read_u16(bytes, &mut off)?;
            let regrow_timer_s = read_f32(bytes, &mut off)?;
            let regrow_delay_s = read_f32(bytes, &mut off)?;
            resources.push(ResourceNode { id, kind, position, remaining, max_amount, regrow_timer_s, regrow_delay_s });
        }

        Ok(Self {
            chunk_coord: [cx, cz],
            pieces,
            resources,
        })
    }
}

// ============================================================================
// 6. Unified Survival World (for MCP Tools & Open-World Mega-Biome Benchmark)
// ============================================================================

#[derive(Clone, Debug)]
pub struct SurvivalWorld {
    pub vitals: VitalStats,
    pub clothing: ClothingLoadout,
    pub inventory: InventoryGrid,
    pub crafting: CraftingQueue,
    pub building: BuildingGrid,
    pub heat_sources: Vec<HeatSource>,
    pub resources: Vec<ResourceNode>,
    pub wildlife: Vec<WildlifeAgent>,
}

impl Default for SurvivalWorld {
    fn default() -> Self {
        let mut world = Self {
            vitals: VitalStats::default(),
            clothing: ClothingLoadout::default(),
            inventory: InventoryGrid::new(10, 8, 45.0),
            crafting: CraftingQueue::default(),
            building: BuildingGrid::new(3.0),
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
        };
        let _ = world.building.place_piece([0, 0, 0], BuildPieceKind::Foundation, BuildTier::Wood, 0);
        world
    }
}

impl SurvivalWorld {
    pub fn step(&mut self, dt_s: f32, player_pos: Vec3, sprinting: bool, weather: &WeatherSystem) {
        let dt = dt_s.clamp(0.0, 10.0);
        for h in &mut self.heat_sources {
            if h.active && h.fuel_remaining_s > 0.0 {
                h.fuel_remaining_s = (h.fuel_remaining_s - dt).max(0.0);
                if h.fuel_remaining_s == 0.0 {
                    h.active = false;
                }
            }
        }
        self.vitals.shelter_factor = self.building.shelter_factor_at(player_pos);
        let snap = WeatherSnapshot::from_weather(weather);
        self.vitals.step(dt, player_pos, sprinting, snap, self.clothing, &self.heat_sources);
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

    pub fn export_chunk_delta(&self, chunk_coord: [i32; 2]) -> ChunkDelta {
        ChunkDelta {
            chunk_coord,
            pieces: self.building.pieces.values().copied().collect(),
            resources: self.resources.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::WeatherPreset;

    #[test]
    fn thermoregulation_cools_in_blizzard_and_warms_by_campfire() {
        let blizzard = WeatherSystem::from_preset(WeatherPreset::Blizzard);
        let snap = WeatherSnapshot::from_weather(&blizzard);
        let mut vitals = VitalStats::default();
        let light_cloth = ClothingLoadout { insulation_clo: 0.3, waterproofness: 0.1, wind_resistance: 0.1 };

        // Exposed to blizzard for 120 seconds -> drops into Cold/Hypothermic.
        for _ in 0..120 {
            vitals.step(1.0, Vec3::ZERO, false, snap, light_cloth, &[]);
        }
        assert!(vitals.core_temp_c < 36.2, "blizzard must drop core temp: {}", vitals.core_temp_c);
        let cold_temp = vitals.core_temp_c;

        // Light a campfire right next to player + shelter -> warms back up.
        vitals.shelter_factor = 0.9;
        let fire = [HeatSource::campfire(1, Vec3::new(1.0, 0.0, 0.0))];
        for _ in 0..120 {
            vitals.step(1.0, Vec3::ZERO, false, snap, light_cloth, &fire);
        }
        assert!(vitals.core_temp_c > cold_temp, "campfire + shelter must warm player: {} -> {}", cold_temp, vitals.core_temp_c);
    }

    #[test]
    fn inventory_grid_auto_rotates_and_tracks_encumbrance_and_spoilage() {
        let mut inv = InventoryGrid::new(4, 3, 20.0);
        let rifle = ItemDef { id: 1, name: "Rifle", width: 4, height: 1, weight_kg: 4.0, max_stack: 1, spoil_rate_per_s: 0.0 };
        let meat = ItemDef { id: 2, name: "Raw Venison", width: 1, height: 2, weight_kg: 1.5, max_stack: 2, spoil_rate_per_s: 0.02 };

        assert!(inv.auto_insert(&rifle, 1).is_some());
        assert!(inv.auto_insert(&rifle, 1).is_some());
        // Only 1 row of 4 cols left -> 1x2 meat must auto-rotate to 2x1 to fit!
        let meat_id = inv.auto_insert(&meat, 2).expect("meat should auto-rotate into remaining 4x1 row");
        let placed = inv.items.iter().find(|i| i.instance_id == meat_id).unwrap();
        assert!(placed.rotated, "1x2 item must auto-rotate to fit 4x1 space");
        assert!((inv.total_weight_kg() - 11.0).abs() < 1e-4);

        inv.tick_spoilage(10.0, 28.0);
        let spoiled = inv.items.iter().find(|i| i.instance_id == meat_id).unwrap();
        assert!(spoiled.freshness < 1.0, "raw meat must spoil in warm air");
    }

    #[test]
    fn crafting_queue_consumes_ingredients_and_outputs_item() {
        let mut inv = InventoryGrid::new(6, 6, 30.0);
        let wood = ItemDef { id: 10, name: "Wood", width: 1, height: 1, weight_kg: 0.5, max_stack: 50, spoil_rate_per_s: 0.0 };
        let stone = ItemDef { id: 11, name: "Stone", width: 1, height: 1, weight_kg: 0.8, max_stack: 50, spoil_rate_per_s: 0.0 };
        let axe = ItemDef { id: 20, name: "Stone Axe", width: 2, height: 1, weight_kg: 2.2, max_stack: 1, spoil_rate_per_s: 0.0 };
        inv.auto_insert(&wood, 10);
        inv.auto_insert(&stone, 5);

        let recipe = CraftingRecipe {
            id: 1,
            name: "Stone Axe",
            ingredients: vec![(10, 4), (11, 2)],
            output_item: axe,
            output_count: 1,
            craft_time_s: 3.0,
        };
        let mut q = CraftingQueue::default();
        assert!(q.enqueue(recipe, &mut inv));
        assert_eq!(inv.count_item(10), 6);
        assert_eq!(q.step(1.5, &mut inv), 0);
        assert_eq!(q.step(2.0, &mut inv), 1);
        assert_eq!(inv.count_item(20), 1);
    }

    #[test]
    fn building_grid_stability_bfs_and_collapse_cascade() {
        let mut grid = BuildingGrid::new(3.0);
        // Foundation -> Wall -> Floor -> Cantilevered Floor
        let f_id = grid.place_piece([0, 0, 0], BuildPieceKind::Foundation, BuildTier::Wood, 0).unwrap();
        let w_id = grid.place_piece([0, 1, 0], BuildPieceKind::Wall, BuildTier::Wood, 0).unwrap();
        let fl1_id = grid.place_piece([0, 2, 0], BuildPieceKind::Floor, BuildTier::Wood, 0).unwrap();
        let fl2_id = grid.place_piece([1, 2, 0], BuildPieceKind::Floor, BuildTier::Wood, 0).unwrap();

        assert!((grid.pieces[&[0, 0, 0]].stability - 1.0).abs() < 1e-4);
        assert!(grid.pieces[&[1, 2, 0]].stability < grid.pieces[&[0, 2, 0]].stability);

        // Destroy the foundation -> entire unsupported superstructure must collapse!
        let collapsed = grid.damage_cell([0, 0, 0], 500.0);
        assert!(collapsed.contains(&f_id));
        assert!(collapsed.contains(&w_id));
        assert!(collapsed.contains(&fl1_id));
        assert!(collapsed.contains(&fl2_id));
        assert!(grid.pieces.is_empty(), "all unsupported pieces must collapse");
    }

    #[test]
    fn wildlife_predator_stalks_and_prey_flees() {
        let mut deer = WildlifeAgent::new(1, WildlifeSpecies::Deer, Vec3::new(6.0, 0.0, 0.0));
        let mut wolf = WildlifeAgent::new(2, WildlifeSpecies::Wolf, Vec3::new(10.0, 0.0, 0.0));

        deer.step(0.5, Vec3::ZERO);
        wolf.step(0.5, Vec3::ZERO);

        assert_eq!(deer.state, WildlifeState::Fleeing);
        assert!(deer.position.x > 6.0, "deer must flee away from player");
        assert_eq!(wolf.state, WildlifeState::Stalking);
        assert!(wolf.position.x < 10.0, "wolf must stalk toward player");
    }

    #[test]
    fn chunk_delta_binary_round_trip_is_lossless() {
        let mut world = SurvivalWorld::default();
        let _ = world.building.place_piece([0, 1, 0], BuildPieceKind::Wall, BuildTier::Stone, 1);
        world.resources[0].harvest(40);
        let delta = world.export_chunk_delta([3, -7]);
        let bytes = delta.to_bytes();
        let decoded = ChunkDelta::from_bytes(&bytes).expect("decode chunk delta");
        assert_eq!(decoded.chunk_coord, [3, -7]);
        assert_eq!(decoded.pieces.len(), delta.pieces.len());
        assert_eq!(decoded.resources, delta.resources);
    }
}
