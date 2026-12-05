//! Transactional slot inventory system with stack limits, carry weight, multi-container crafting,
//! and strict item-conservation guarantees.
//!
//! Every mutating operation (`insert_items`, `remove_items`, `move_slot`, `split_stack`,
//! `merge_stacks`, `transfer_items`, `drop_to_pile`, `pickup_from_pile`, `consume_across_containers`,
//! `craft_immediate`, `enqueue_craft`, `cancel_craft`) executes on staged container copies and
//! commits atomically only when every precondition succeeds. Nothing is ever silently truncated,
//! lost, or duplicated.
//!
//! Saves store stable string `item_id`s, never numeric indices.

use crate::defs::{DefRegistry, ItemStackSpec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

fn default_freshness() -> f32 {
    1.0
}

/// Entity category owning an [`InventoryComponent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContainerKind {
    Player,
    Crate,
    Station,
    Vehicle,
    DropBag,
    Pile,
}

impl ContainerKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "player" => Some(Self::Player),
            "crate" | "locker" | "container" => Some(Self::Crate),
            "station" | "core" => Some(Self::Station),
            "vehicle" | "trunk" => Some(Self::Vehicle),
            "drop_bag" | "death_bag" | "bag" => Some(Self::DropBag),
            "pile" | "material_pile" => Some(Self::Pile),
            _ => None,
        }
    }
}

/// A stack of identical items stored in a single inventory slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemStack {
    pub item_id: String,
    pub count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durability: Option<u32>,
    #[serde(default = "default_freshness")]
    pub freshness: f32,
}

impl ItemStack {
    pub fn can_stack_with(&self, other: &Self) -> bool {
        self.item_id == other.item_id
            && self.durability == other.durability
            && (self.freshness - other.freshness).abs() < 1e-4
    }
}

/// Slot-based inventory component attachable to any entity (player, crate, station, vehicle, drop bag).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InventoryComponent {
    pub container_id: String,
    pub owner_kind: ContainerKind,
    pub position: [f32; 3],
    pub slot_capacity: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_weight_kg: Option<f32>,
    /// When `true`, inserts/transfers that exceed `max_weight_kg` are rejected atomically.
    /// When `false`, weight is tracked for encumbrance penalties without blocking carry.
    #[serde(default)]
    pub enforce_weight_cap: bool,
    pub slots: Vec<Option<ItemStack>>,
}

impl InventoryComponent {
    pub fn new(
        container_id: impl Into<String>,
        owner_kind: ContainerKind,
        position: [f32; 3],
        slot_capacity: usize,
        max_weight_kg: Option<f32>,
        enforce_weight_cap: bool,
    ) -> Self {
        let cap = slot_capacity.max(1);
        Self {
            container_id: container_id.into(),
            owner_kind,
            position,
            slot_capacity: cap,
            max_weight_kg,
            enforce_weight_cap,
            slots: vec![None; cap],
        }
    }

    pub fn count_item(&self, item_id: &str) -> u64 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item_id == item_id)
            .map(|s| u64::from(s.count))
            .sum()
    }

    pub fn item_totals(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        for stack in self.slots.iter().flatten() {
            *out.entry(stack.item_id.clone()).or_insert(0) += u64::from(stack.count);
        }
        out
    }

    pub fn total_weight_kg(&self, defs: &DefRegistry) -> f32 {
        self.slots
            .iter()
            .flatten()
            .map(|s| {
                let unit = defs.items.get(&s.item_id).map(|d| d.weight_kg).unwrap_or(0.0);
                unit * (s.count as f32)
            })
            .sum()
    }

    pub fn encumbrance_ratio(&self, defs: &DefRegistry) -> f32 {
        match self.max_weight_kg {
            Some(cap) if cap > 0.0 => self.total_weight_kg(defs) / cap,
            _ => 0.0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    fn check_weight(&self, defs: &DefRegistry) -> Result<(), InventoryError> {
        if self.enforce_weight_cap {
            if let Some(cap) = self.max_weight_kg {
                let w = self.total_weight_kg(defs);
                if w > cap + 1e-4 {
                    return Err(InventoryError::WeightLimitExceeded {
                        container_id: self.container_id.clone(),
                        current_kg: w,
                        max_kg: cap,
                    });
                }
            }
        }
        Ok(())
    }

    fn insert_staged(
        &mut self,
        item_id: &str,
        mut count: u32,
        durability: Option<u32>,
        freshness: f32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        if count == 0 {
            return Err(InventoryError::ZeroCount);
        }
        let def = defs
            .items
            .get(item_id)
            .ok_or_else(|| InventoryError::UnknownItem(item_id.to_string()))?;
        let max_stack = def.max_stack.max(1);
        let probe = ItemStack {
            item_id: item_id.to_string(),
            count: 1,
            durability,
            freshness,
        };

        // 1. Fill existing compatible partial stacks.
        for slot in &mut self.slots {
            if count == 0 {
                break;
            }
            if let Some(existing) = slot.as_mut() {
                if existing.can_stack_with(&probe) && existing.count < max_stack {
                    let space = max_stack - existing.count;
                    let add = space.min(count);
                    existing.count += add;
                    count -= add;
                }
            }
        }

        // 2. Fill empty slots.
        for slot in &mut self.slots {
            if count == 0 {
                break;
            }
            if slot.is_none() {
                let add = max_stack.min(count);
                *slot = Some(ItemStack {
                    item_id: item_id.to_string(),
                    count: add,
                    durability,
                    freshness,
                });
                count -= add;
            }
        }

        if count > 0 {
            return Err(InventoryError::InsufficientSpace {
                container_id: self.container_id.clone(),
                item_id: item_id.to_string(),
                unplaced: count,
            });
        }
        self.check_weight(defs)
    }

    fn remove_staged(&mut self, item_id: &str, mut count: u32) -> Result<(), InventoryError> {
        if count == 0 {
            return Err(InventoryError::ZeroCount);
        }
        let have = self.count_item(item_id);
        if have < u64::from(count) {
            return Err(InventoryError::InsufficientItems {
                item_id: item_id.to_string(),
                needed: count,
                available: have,
            });
        }
        for slot in &mut self.slots {
            if count == 0 {
                break;
            }
            if let Some(existing) = slot.as_mut() {
                if existing.item_id == item_id {
                    let take = existing.count.min(count);
                    existing.count -= take;
                    count -= take;
                    if existing.count == 0 {
                        *slot = None;
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueuedCraft {
    pub recipe_id: String,
    pub output_item_id: String,
    pub output_count: u32,
    pub reserved_inputs: Vec<ItemStackSpec>,
    pub output_container: String,
    pub remaining_s: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StationCraftQueue {
    pub queue: VecDeque<QueuedCraft>,
    /// Completed craft outputs waiting for inventory space — never discarded!
    pub ready_outputs: Vec<ItemStackSpec>,
    pub completed_count: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CraftOutcome {
    pub recipe_id: String,
    pub output_item_id: String,
    pub output_count: u32,
    pub consumed_from: Vec<(String, String, u32)>,
    pub output_container: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum InventoryError {
    ContainerNotFound(String),
    ContainerAlreadyExists(String),
    UnknownItem(String),
    UnknownRecipe(String),
    InvalidSlot { container_id: String, slot: usize, capacity: usize },
    EmptySlot { container_id: String, slot: usize },
    ZeroCount,
    InvalidSplitAmount { amount: u32, stack_count: u32 },
    ItemMismatch { src: String, dst: String },
    InsufficientSpace { container_id: String, item_id: String, unplaced: u32 },
    InsufficientItems { item_id: String, needed: u32, available: u64 },
    WeightLimitExceeded { container_id: String, current_kg: f32, max_kg: f32 },
    CraftQueueEmpty(String),
    InvalidValue(String),
    StationRequired { recipe_id: String, station_id: String, allowed: Vec<String> },
    UnlockLevelRequired { recipe_id: String, required: u32, current: u32 },
}

impl fmt::Display for InventoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContainerNotFound(id) => write!(f, "container not found: '{id}'"),
            Self::ContainerAlreadyExists(id) => write!(f, "container already exists: '{id}'"),
            Self::UnknownItem(id) => write!(f, "unknown item definition: '{id}'"),
            Self::UnknownRecipe(id) => write!(f, "unknown recipe definition: '{id}'"),
            Self::InvalidSlot { container_id, slot, capacity } => {
                write!(f, "slot {slot} out of range for '{container_id}' (capacity {capacity})")
            }
            Self::EmptySlot { container_id, slot } => {
                write!(f, "slot {slot} in '{container_id}' is empty")
            }
            Self::ZeroCount => write!(f, "item count must be >= 1"),
            Self::InvalidSplitAmount { amount, stack_count } => {
                write!(f, "invalid split amount {amount} for stack of size {stack_count}")
            }
            Self::ItemMismatch { src, dst } => {
                write!(f, "cannot merge different items: '{src}' into '{dst}'")
            }
            Self::InsufficientSpace { container_id, item_id, unplaced } => {
                write!(f, "insufficient space in '{container_id}' for {unplaced}x '{item_id}'")
            }
            Self::InsufficientItems { item_id, needed, available } => {
                write!(f, "insufficient '{item_id}': need {needed}, have {available}")
            }
            Self::WeightLimitExceeded { container_id, current_kg, max_kg } => {
                write!(f, "weight limit exceeded in '{container_id}': {current_kg:.2} kg > {max_kg:.2} kg")
            }
            Self::CraftQueueEmpty(id) => write!(f, "craft queue for '{id}' is empty"),
            Self::InvalidValue(msg) => write!(f, "invalid value: {msg}"),
            Self::StationRequired { recipe_id, station_id, allowed } => {
                write!(
                    f,
                    "recipe '{recipe_id}' cannot be crafted at station '{station_id}' (requires one of: {:?})",
                    allowed
                )
            }
            Self::UnlockLevelRequired { recipe_id, required, current } => {
                write!(
                    f,
                    "recipe '{recipe_id}' requires level {required} (actor level {current})"
                )
            }
        }
    }
}

impl std::error::Error for InventoryError {}

/// Component storage for all inventories, drop piles, and station craft queues.
///
/// === INTEGRATION POINT (`ag/oneworld`) ===
/// - Entity component storage: keyed by stable `container_id` (`BTreeMap` for determinism).
/// - Save/load hooks: [`InventoryStore::to_save_json`] / [`InventoryStore::from_save_json`].
/// - Tick hook: [`InventoryStore::tick`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InventoryStore {
    pub containers: BTreeMap<String, InventoryComponent>,
    pub craft_queues: BTreeMap<String, StationCraftQueue>,
    pub next_pile_seq: u64,
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Deduplicate container IDs while preserving first-seen order.
pub fn dedup_container_ids(ids: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.as_str()) {
            out.push(id.clone());
        }
    }
    out
}

fn validate_finite_pos(pos: [f32; 3], label: &str) -> Result<(), InventoryError> {
    if pos.iter().any(|v| !v.is_finite()) {
        return Err(InventoryError::InvalidValue(format!(
            "{label} must contain finite coordinates"
        )));
    }
    Ok(())
}

impl InventoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_free_pile_id(&self) -> (u64, String) {
        let mut seq = self.next_pile_seq.saturating_add(1);
        let mut pile_id = format!("pile_{seq}");
        while self.containers.contains_key(&pile_id) {
            seq = seq.saturating_add(1);
            pile_id = format!("pile_{seq}");
        }
        (seq, pile_id)
    }

    pub fn create_container(
        &mut self,
        container_id: impl Into<String>,
        owner_kind: ContainerKind,
        position: [f32; 3],
        slot_capacity: usize,
        max_weight_kg: Option<f32>,
        enforce_weight_cap: bool,
    ) -> Result<&InventoryComponent, InventoryError> {
        validate_finite_pos(position, "container position")?;
        if let Some(w) = max_weight_kg {
            if !w.is_finite() || w < 0.0 {
                return Err(InventoryError::InvalidValue(
                    "max_weight_kg must be finite and >= 0".into(),
                ));
            }
        }
        let id = container_id.into();
        if self.containers.contains_key(&id) {
            return Err(InventoryError::ContainerAlreadyExists(id));
        }
        let comp = InventoryComponent::new(
            id.clone(),
            owner_kind,
            position,
            slot_capacity,
            max_weight_kg,
            enforce_weight_cap,
        );
        self.containers.insert(id.clone(), comp);
        Ok(&self.containers[&id])
    }

    pub fn get(&self, container_id: &str) -> Result<&InventoryComponent, InventoryError> {
        self.containers
            .get(container_id)
            .ok_or_else(|| InventoryError::ContainerNotFound(container_id.to_string()))
    }

    /// Atomically insert `count` units of `item_id` into `container_id`.
    pub fn insert_items(
        &mut self,
        container_id: &str,
        item_id: &str,
        count: u32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        let mut staged = self.get(container_id)?.clone();
        let dur = defs.items.get(item_id).and_then(|d| d.durability_max);
        staged.insert_staged(item_id, count, dur, 1.0, defs)?;
        self.containers.insert(container_id.to_string(), staged);
        Ok(())
    }

    /// Atomically remove `count` units of `item_id` from `container_id`.
    pub fn remove_items(
        &mut self,
        container_id: &str,
        item_id: &str,
        count: u32,
    ) -> Result<(), InventoryError> {
        let mut staged = self.get(container_id)?.clone();
        staged.remove_staged(item_id, count)?;
        self.containers.insert(container_id.to_string(), staged);
        Ok(())
    }

    /// Atomically move, merge, or swap between two slots (within the same or across two containers).
    pub fn move_slot(
        &mut self,
        src_cid: &str,
        src_slot: usize,
        dst_cid: &str,
        dst_slot: usize,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        if src_cid == dst_cid && src_slot == dst_slot {
            let c = self.get(src_cid)?;
            if src_slot >= c.slots.len() {
                return Err(InventoryError::InvalidSlot {
                    container_id: src_cid.to_string(),
                    slot: src_slot,
                    capacity: c.slots.len(),
                });
            }
            return Ok(());
        }

        if src_cid == dst_cid {
            let mut c = self.get(src_cid)?.clone();
            let cap = c.slots.len();
            if src_slot >= cap {
                return Err(InventoryError::InvalidSlot {
                    container_id: src_cid.to_string(),
                    slot: src_slot,
                    capacity: cap,
                });
            }
            if dst_slot >= cap {
                return Err(InventoryError::InvalidSlot {
                    container_id: dst_cid.to_string(),
                    slot: dst_slot,
                    capacity: cap,
                });
            }
            let src_stack = c.slots[src_slot].clone().ok_or_else(|| InventoryError::EmptySlot {
                container_id: src_cid.to_string(),
                slot: src_slot,
            })?;
            match c.slots[dst_slot].as_mut() {
                None => {
                    c.slots[dst_slot] = c.slots[src_slot].take();
                }
                Some(dst_stack) if dst_stack.can_stack_with(&src_stack) => {
                    let max_stack = defs
                        .items
                        .get(&src_stack.item_id)
                        .map(|d| d.max_stack.max(1))
                        .unwrap_or(1);
                    let space = max_stack.saturating_sub(dst_stack.count);
                    let moved = space.min(src_stack.count);
                    if moved > 0 {
                        dst_stack.count += moved;
                        let rem = src_stack.count - moved;
                        if rem == 0 {
                            c.slots[src_slot] = None;
                        } else if let Some(s) = c.slots[src_slot].as_mut() {
                            s.count = rem;
                        }
                    } else {
                        c.slots.swap(src_slot, dst_slot);
                    }
                }
                Some(_) => {
                    c.slots.swap(src_slot, dst_slot);
                }
            }
            self.containers.insert(src_cid.to_string(), c);
            return Ok(());
        }

        let mut src = self.get(src_cid)?.clone();
        let mut dst = self.get(dst_cid)?.clone();
        if src_slot >= src.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: src_cid.to_string(),
                slot: src_slot,
                capacity: src.slots.len(),
            });
        }
        if dst_slot >= dst.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: dst_cid.to_string(),
                slot: dst_slot,
                capacity: dst.slots.len(),
            });
        }
        let src_stack = src.slots[src_slot].clone().ok_or_else(|| InventoryError::EmptySlot {
            container_id: src_cid.to_string(),
            slot: src_slot,
        })?;

        match dst.slots[dst_slot].as_mut() {
            None => {
                dst.slots[dst_slot] = src.slots[src_slot].take();
            }
            Some(dst_stack) if dst_stack.can_stack_with(&src_stack) => {
                let max_stack = defs
                    .items
                    .get(&src_stack.item_id)
                    .map(|d| d.max_stack.max(1))
                    .unwrap_or(1);
                let space = max_stack.saturating_sub(dst_stack.count);
                let moved = space.min(src_stack.count);
                if moved > 0 {
                    dst_stack.count += moved;
                    let rem = src_stack.count - moved;
                    if rem == 0 {
                        src.slots[src_slot] = None;
                    } else if let Some(s) = src.slots[src_slot].as_mut() {
                        s.count = rem;
                    }
                } else {
                    std::mem::swap(&mut src.slots[src_slot], &mut dst.slots[dst_slot]);
                }
            }
            Some(_) => {
                std::mem::swap(&mut src.slots[src_slot], &mut dst.slots[dst_slot]);
            }
        }

        src.check_weight(defs)?;
        dst.check_weight(defs)?;
        self.containers.insert(src_cid.to_string(), src);
        self.containers.insert(dst_cid.to_string(), dst);
        Ok(())
    }

    /// Atomically split `amount` items from `(src_cid, src_slot)` into `(dst_cid, dst_slot)`.
    pub fn split_stack(
        &mut self,
        src_cid: &str,
        src_slot: usize,
        dst_cid: &str,
        dst_slot: usize,
        amount: u32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        if src_cid == dst_cid && src_slot == dst_slot {
            return Err(InventoryError::InvalidSplitAmount { amount, stack_count: 0 });
        }
        let mut src = self.get(src_cid)?.clone();
        let mut dst = if src_cid == dst_cid {
            src.clone()
        } else {
            self.get(dst_cid)?.clone()
        };

        if src_slot >= src.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: src_cid.to_string(),
                slot: src_slot,
                capacity: src.slots.len(),
            });
        }
        if dst_slot >= dst.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: dst_cid.to_string(),
                slot: dst_slot,
                capacity: dst.slots.len(),
            });
        }
        let stack = src.slots[src_slot].clone().ok_or_else(|| InventoryError::EmptySlot {
            container_id: src_cid.to_string(),
            slot: src_slot,
        })?;
        if amount == 0 || amount >= stack.count {
            return Err(InventoryError::InvalidSplitAmount {
                amount,
                stack_count: stack.count,
            });
        }
        let max_stack = defs
            .items
            .get(&stack.item_id)
            .map(|d| d.max_stack.max(1))
            .unwrap_or(1);

        let target_ref = if src_cid == dst_cid {
            &mut src.slots[dst_slot]
        } else {
            &mut dst.slots[dst_slot]
        };

        match target_ref {
            None => {
                if amount > max_stack {
                    return Err(InventoryError::InsufficientSpace {
                        container_id: dst_cid.to_string(),
                        item_id: stack.item_id,
                        unplaced: amount - max_stack,
                    });
                }
                *target_ref = Some(ItemStack {
                    item_id: stack.item_id.clone(),
                    count: amount,
                    durability: stack.durability,
                    freshness: stack.freshness,
                });
            }
            Some(existing) => {
                if !existing.can_stack_with(&stack) {
                    return Err(InventoryError::ItemMismatch {
                        src: stack.item_id,
                        dst: existing.item_id.clone(),
                    });
                }
                if existing.count.saturating_add(amount) > max_stack {
                    return Err(InventoryError::InsufficientSpace {
                        container_id: dst_cid.to_string(),
                        item_id: stack.item_id,
                        unplaced: existing.count.saturating_add(amount) - max_stack,
                    });
                }
                existing.count += amount;
            }
        }
        if let Some(s) = src.slots[src_slot].as_mut() {
            s.count -= amount;
        }

        if src_cid == dst_cid {
            src.check_weight(defs)?;
            self.containers.insert(src_cid.to_string(), src);
        } else {
            src.check_weight(defs)?;
            dst.check_weight(defs)?;
            self.containers.insert(src_cid.to_string(), src);
            self.containers.insert(dst_cid.to_string(), dst);
        }
        Ok(())
    }

    /// Atomically merge compatible stacks from `(src_cid, src_slot)` into `(dst_cid, dst_slot)`.
    pub fn merge_stacks(
        &mut self,
        src_cid: &str,
        src_slot: usize,
        dst_cid: &str,
        dst_slot: usize,
        require_full: bool,
        defs: &DefRegistry,
    ) -> Result<u32, InventoryError> {
        if src_cid == dst_cid && src_slot == dst_slot {
            return Ok(0);
        }
        let mut src = self.get(src_cid)?.clone();
        let mut dst = if src_cid == dst_cid {
            src.clone()
        } else {
            self.get(dst_cid)?.clone()
        };
        if src_slot >= src.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: src_cid.to_string(),
                slot: src_slot,
                capacity: src.slots.len(),
            });
        }
        if dst_slot >= dst.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: dst_cid.to_string(),
                slot: dst_slot,
                capacity: dst.slots.len(),
            });
        }
        let src_stack = src.slots[src_slot].clone().ok_or_else(|| InventoryError::EmptySlot {
            container_id: src_cid.to_string(),
            slot: src_slot,
        })?;
        let dst_stack_opt = if src_cid == dst_cid {
            src.slots[dst_slot].as_mut()
        } else {
            dst.slots[dst_slot].as_mut()
        };
        let dst_stack = dst_stack_opt.ok_or_else(|| InventoryError::EmptySlot {
            container_id: dst_cid.to_string(),
            slot: dst_slot,
        })?;
        if !dst_stack.can_stack_with(&src_stack) {
            return Err(InventoryError::ItemMismatch {
                src: src_stack.item_id,
                dst: dst_stack.item_id.clone(),
            });
        }
        let max_stack = defs
            .items
            .get(&src_stack.item_id)
            .map(|d| d.max_stack.max(1))
            .unwrap_or(1);
        let space = max_stack.saturating_sub(dst_stack.count);
        if require_full && space < src_stack.count {
            return Err(InventoryError::InsufficientSpace {
                container_id: dst_cid.to_string(),
                item_id: src_stack.item_id,
                unplaced: src_stack.count - space,
            });
        }
        let moved = space.min(src_stack.count);
        dst_stack.count += moved;
        let rem = src_stack.count - moved;
        if rem == 0 {
            src.slots[src_slot] = None;
        } else if let Some(s) = src.slots[src_slot].as_mut() {
            s.count = rem;
        }

        if src_cid == dst_cid {
            src.check_weight(defs)?;
            self.containers.insert(src_cid.to_string(), src);
        } else {
            src.check_weight(defs)?;
            dst.check_weight(defs)?;
            self.containers.insert(src_cid.to_string(), src);
            self.containers.insert(dst_cid.to_string(), dst);
        }
        Ok(moved)
    }

    /// Atomically transfer `count` units of `item_id` from `src_cid` to `dst_cid`.
    pub fn transfer_items(
        &mut self,
        src_cid: &str,
        dst_cid: &str,
        item_id: &str,
        count: u32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        if count == 0 {
            return Err(InventoryError::ZeroCount);
        }
        if src_cid == dst_cid {
            let c = self.get(src_cid)?;
            if c.count_item(item_id) < u64::from(count) {
                return Err(InventoryError::InsufficientItems {
                    item_id: item_id.to_string(),
                    needed: count,
                    available: c.count_item(item_id),
                });
            }
            return Ok(());
        }
        let mut src = self.get(src_cid)?.clone();
        let mut dst = self.get(dst_cid)?.clone();
        src.remove_staged(item_id, count)?;
        let dur = defs.items.get(item_id).and_then(|d| d.durability_max);
        dst.insert_staged(item_id, count, dur, 1.0, defs)?;
        self.containers.insert(src_cid.to_string(), src);
        self.containers.insert(dst_cid.to_string(), dst);
        Ok(())
    }

    /// Atomically drop `amount` from `(src_cid, src_slot)` into a world `Pile` container at `drop_pos`.
    pub fn drop_to_pile(
        &mut self,
        src_cid: &str,
        src_slot: usize,
        amount: u32,
        drop_pos: [f32; 3],
        defs: &DefRegistry,
    ) -> Result<String, InventoryError> {
        if amount == 0 {
            return Err(InventoryError::ZeroCount);
        }
        validate_finite_pos(drop_pos, "drop position")?;
        let mut src = self.get(src_cid)?.clone();
        if src_slot >= src.slots.len() {
            return Err(InventoryError::InvalidSlot {
                container_id: src_cid.to_string(),
                slot: src_slot,
                capacity: src.slots.len(),
            });
        }
        let stack = src.slots[src_slot].clone().ok_or_else(|| InventoryError::EmptySlot {
            container_id: src_cid.to_string(),
            slot: src_slot,
        })?;
        if amount > stack.count {
            return Err(InventoryError::InsufficientItems {
                item_id: stack.item_id,
                needed: amount,
                available: u64::from(stack.count),
            });
        }

        let (seq, pile_id) = self.next_free_pile_id();
        let max_stack = defs
            .items
            .get(&stack.item_id)
            .map(|d| d.max_stack.max(1))
            .unwrap_or(1);
        let needed_slots = (amount.div_ceil(max_stack) as usize).max(4);
        let mut pile = InventoryComponent::new(
            pile_id.clone(),
            ContainerKind::Pile,
            drop_pos,
            needed_slots,
            None,
            false,
        );
        pile.insert_staged(&stack.item_id, amount, stack.durability, stack.freshness, defs)?;

        if amount == stack.count {
            src.slots[src_slot] = None;
        } else if let Some(s) = src.slots[src_slot].as_mut() {
            s.count -= amount;
        }

        self.next_pile_seq = seq;
        self.containers.insert(src_cid.to_string(), src);
        self.containers.insert(pile_id.clone(), pile);
        Ok(pile_id)
    }

    /// Spawn a world material pile directly (e.g., from a collapsed/destroyed building piece).
    pub fn spawn_pile(
        &mut self,
        position: [f32; 3],
        items: &[ItemStackSpec],
        defs: &DefRegistry,
    ) -> Result<Option<String>, InventoryError> {
        validate_finite_pos(position, "pile position")?;
        let non_empty: Vec<&ItemStackSpec> = items.iter().filter(|s| s.count > 0).collect();
        if non_empty.is_empty() {
            return Ok(None);
        }
        let mut total_slots = 0usize;
        for spec in &non_empty {
            let def = defs
                .items
                .get(&spec.item_id)
                .ok_or_else(|| InventoryError::UnknownItem(spec.item_id.clone()))?;
            total_slots += spec.count.div_ceil(def.max_stack.max(1)) as usize;
        }
        let (seq, pile_id) = self.next_free_pile_id();
        let mut pile = InventoryComponent::new(
            pile_id.clone(),
            ContainerKind::Pile,
            position,
            total_slots.max(4),
            None,
            false,
        );
        for spec in &non_empty {
            let dur = defs.items.get(&spec.item_id).and_then(|d| d.durability_max);
            pile.insert_staged(&spec.item_id, spec.count, dur, 1.0, defs)?;
        }
        self.next_pile_seq = seq;
        self.containers.insert(pile_id.clone(), pile);
        Ok(Some(pile_id))
    }

    /// Atomically pick up `amount` of `item_id` from a pile/drop bag into `dst_cid`.
    /// Removes the pile container if it becomes empty.
    pub fn pickup_from_pile(
        &mut self,
        pile_id: &str,
        dst_cid: &str,
        item_id: &str,
        amount: u32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        self.transfer_items(pile_id, dst_cid, item_id, amount, defs)?;
        if let Some(p) = self.containers.get(pile_id) {
            if matches!(p.owner_kind, ContainerKind::Pile | ContainerKind::DropBag) && p.is_empty() {
                self.containers.remove(pile_id);
            }
        }
        Ok(())
    }

    /// Return container IDs within `radius_m` of `origin` (excluding piles/drop bags unless primary),
    /// sorted deterministically: `primary_first` first (if in range), then by distance, then ID.
    pub fn containers_within_radius(
        &self,
        origin: [f32; 3],
        radius_m: f32,
        primary_first: Option<&str>,
    ) -> Vec<String> {
        let r2 = radius_m.max(0.0) * radius_m.max(0.0);
        let mut list: Vec<(bool, u64, String)> = Vec::new();
        for (id, comp) in &self.containers {
            let is_primary = primary_first == Some(id.as_str());
            if !is_primary && matches!(comp.owner_kind, ContainerKind::Pile | ContainerKind::DropBag) {
                continue;
            }
            let dx = comp.position[0] - origin[0];
            let dy = comp.position[1] - origin[1];
            let dz = comp.position[2] - origin[2];
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 <= r2 + 1e-4 {
                // Quantize distance to micrometers for deterministic sorting.
                let q = (d2 * 1_000_000.0).round() as u64;
                list.push((!is_primary, q, id.clone()));
            }
        }
        list.sort();
        list.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Atomically consume `costs` across multiple containers in order (deduplicated).
    /// If ANY ingredient is short across all unique containers, ZERO items are consumed.
    pub fn consume_across_containers(
        &mut self,
        container_ids: &[String],
        costs: &[ItemStackSpec],
    ) -> Result<Vec<(String, String, u32)>, InventoryError> {
        let unique_ids = dedup_container_ids(container_ids);
        let mut staged: BTreeMap<String, InventoryComponent> = BTreeMap::new();
        for cid in &unique_ids {
            staged.insert(cid.clone(), self.get(cid)?.clone());
        }

        let mut consumed_log = Vec::new();
        for cost in costs {
            if cost.count == 0 {
                continue;
            }
            let mut remaining = cost.count;
            let total_avail: u64 = unique_ids
                .iter()
                .map(|cid| staged[cid].count_item(&cost.item_id))
                .sum();
            if total_avail < u64::from(remaining) {
                return Err(InventoryError::InsufficientItems {
                    item_id: cost.item_id.clone(),
                    needed: remaining,
                    available: total_avail,
                });
            }
            for cid in &unique_ids {
                if remaining == 0 {
                    break;
                }
                let avail = staged[cid].count_item(&cost.item_id) as u32;
                let take = avail.min(remaining);
                if take > 0 {
                    staged.get_mut(cid).unwrap().remove_staged(&cost.item_id, take)?;
                    consumed_log.push((cid.clone(), cost.item_id.clone(), take));
                    remaining -= take;
                }
            }
            if remaining != 0 {
                return Err(InventoryError::InsufficientItems {
                    item_id: cost.item_id.clone(),
                    needed: cost.count,
                    available: u64::from(cost.count - remaining),
                });
            }
        }

        for (cid, comp) in staged {
            self.containers.insert(cid, comp);
        }
        Ok(consumed_log)
    }

    /// Atomically refund `items` into `target_cid`, spilling any overflow into a world `Pile` at
    /// `fallback_pos` so refunded materials are NEVER lost even if the container is full!
    pub fn refund_or_pile(
        &mut self,
        target_cid: Option<&str>,
        fallback_pos: [f32; 3],
        items: &[ItemStackSpec],
        defs: &DefRegistry,
    ) -> Result<Option<String>, InventoryError> {
        let mut overflow = Vec::new();
        for spec in items {
            if spec.count == 0 {
                continue;
            }
            if let Some(cid) = target_cid {
                if self.insert_items(cid, &spec.item_id, spec.count, defs).is_ok() {
                    continue;
                }
            }
            overflow.push(spec.clone());
        }
        if overflow.is_empty() {
            Ok(None)
        } else {
            self.spawn_pile(fallback_pos, &overflow, defs)
        }
    }

    /// Execute a recipe transactionally, drawing ingredients from all containers within `radius_m`
    /// of `station_pos` and delivering output to `output_cid`. Enforces `recipe.stations` and
    /// `recipe.unlock_level` (when `actor_level` is provided). Aborts cleanly if output cannot fit.
    #[allow(clippy::too_many_arguments)]
    pub fn craft_immediate(
        &mut self,
        recipe_id: &str,
        station_def_id: &str,
        actor_level: Option<u32>,
        actor_cid: &str,
        output_cid: &str,
        station_pos: [f32; 3],
        radius_m: f32,
        defs: &DefRegistry,
    ) -> Result<CraftOutcome, InventoryError> {
        validate_finite_pos(station_pos, "station position")?;
        let recipe = defs
            .recipes
            .get(recipe_id)
            .ok_or_else(|| InventoryError::UnknownRecipe(recipe_id.to_string()))?;
        if !recipe.stations.is_empty() && !recipe.stations.iter().any(|s| s == station_def_id) {
            return Err(InventoryError::StationRequired {
                recipe_id: recipe_id.to_string(),
                station_id: station_def_id.to_string(),
                allowed: recipe.stations.clone(),
            });
        }
        if let Some(lv) = actor_level {
            if lv < recipe.unlock_level {
                return Err(InventoryError::UnlockLevelRequired {
                    recipe_id: recipe_id.to_string(),
                    required: recipe.unlock_level,
                    current: lv,
                });
            }
        }
        let mut sources = self.containers_within_radius(station_pos, radius_m, Some(actor_cid));
        if !sources.iter().any(|c| c == actor_cid) && self.containers.contains_key(actor_cid) {
            sources.insert(0, actor_cid.to_string());
        }

        let mut staged_store = self.clone();
        let consumed_from = staged_store.consume_across_containers(&sources, &recipe.inputs)?;
        staged_store.insert_items(output_cid, &recipe.output_item_id, recipe.output_count, defs)?;

        *self = staged_store;
        Ok(CraftOutcome {
            recipe_id: recipe_id.to_string(),
            output_item_id: recipe.output_item_id.clone(),
            output_count: recipe.output_count,
            consumed_from,
            output_container: output_cid.to_string(),
        })
    }

    /// Enqueue a timed craft on `station_key`, reserving ingredients atomically across containers in radius.
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_craft(
        &mut self,
        station_key: &str,
        station_def_id: &str,
        actor_level: Option<u32>,
        recipe_id: &str,
        actor_cid: &str,
        output_cid: &str,
        station_pos: [f32; 3],
        radius_m: f32,
        defs: &DefRegistry,
    ) -> Result<(), InventoryError> {
        validate_finite_pos(station_pos, "station position")?;
        let recipe = defs
            .recipes
            .get(recipe_id)
            .ok_or_else(|| InventoryError::UnknownRecipe(recipe_id.to_string()))?;
        if !recipe.stations.is_empty() && !recipe.stations.iter().any(|s| s == station_def_id) {
            return Err(InventoryError::StationRequired {
                recipe_id: recipe_id.to_string(),
                station_id: station_def_id.to_string(),
                allowed: recipe.stations.clone(),
            });
        }
        if let Some(lv) = actor_level {
            if lv < recipe.unlock_level {
                return Err(InventoryError::UnlockLevelRequired {
                    recipe_id: recipe_id.to_string(),
                    required: recipe.unlock_level,
                    current: lv,
                });
            }
        }
        let mut sources = self.containers_within_radius(station_pos, radius_m, Some(actor_cid));
        if !sources.iter().any(|c| c == actor_cid) && self.containers.contains_key(actor_cid) {
            sources.insert(0, actor_cid.to_string());
        }
        let _ = self.consume_across_containers(&sources, &recipe.inputs)?;
        let q = self.craft_queues.entry(station_key.to_string()).or_default();
        q.queue.push_back(QueuedCraft {
            recipe_id: recipe_id.to_string(),
            output_item_id: recipe.output_item_id.clone(),
            output_count: recipe.output_count,
            reserved_inputs: recipe.inputs.clone(),
            output_container: output_cid.to_string(),
            remaining_s: recipe.craft_time_s,
        });
        Ok(())
    }

    /// Cancel the most recently queued craft on `station_key`, refunding 100% of reserved inputs.
    pub fn cancel_craft(
        &mut self,
        station_key: &str,
        refund_cid: &str,
        fallback_pos: [f32; 3],
        defs: &DefRegistry,
    ) -> Result<Option<String>, InventoryError> {
        let job = self
            .craft_queues
            .get_mut(station_key)
            .and_then(|q| q.queue.pop_back())
            .ok_or_else(|| InventoryError::CraftQueueEmpty(station_key.to_string()))?;
        self.refund_or_pile(Some(refund_cid), fallback_pos, &job.reserved_inputs, defs)
    }

    /// === INTEGRATION POINT (`ag/oneworld` tick hook) ===
    /// Advance timed craft queues and item spoilage. Completed outputs that do not fit into their
    /// target container wait in `ready_outputs` and are NEVER discarded.
    pub fn tick(&mut self, dt_s: f32, ambient_temp_c: f32, defs: &DefRegistry) -> u32 {
        let dt = dt_s.max(0.0);
        // 1. Spoilage
        let temp_mult = (0.3 + ((ambient_temp_c + 10.0) / 30.0).max(0.0)).clamp(0.25, 2.5);
        for comp in self.containers.values_mut() {
            for stack in comp.slots.iter_mut().flatten() {
                let rate = defs
                    .items
                    .get(&stack.item_id)
                    .map(|d| d.spoil_rate_per_s)
                    .unwrap_or(0.0);
                if rate > 0.0 {
                    stack.freshness = (stack.freshness - rate * temp_mult * dt).max(0.0);
                }
            }
        }

        // 2. Timed craft queues
        let mut finished = 0u32;
        let keys: Vec<String> = self.craft_queues.keys().cloned().collect();
        for key in keys {
            // Try flushing previously ready outputs first.
            let ready = {
                let q = self.craft_queues.get_mut(&key).unwrap();
                std::mem::take(&mut q.ready_outputs)
            };
            let mut still_ready = Vec::new();
            let fallback_target = self
                .craft_queues
                .get(&key)
                .and_then(|q| q.queue.front().map(|j| j.output_container.clone()));
            for spec in ready {
                let delivered = fallback_target
                    .as_deref()
                    .is_some_and(|cid| self.insert_items(cid, &spec.item_id, spec.count, defs).is_ok());
                if !delivered {
                    still_ready.push(spec);
                }
            }
            self.craft_queues.get_mut(&key).unwrap().ready_outputs = still_ready;

            let mut budget = dt;
            while budget > 0.0 {
                let maybe_done = {
                    let q = self.craft_queues.get_mut(&key).unwrap();
                    let Some(front) = q.queue.front_mut() else {
                        break;
                    };
                    if front.remaining_s <= budget {
                        budget -= front.remaining_s;
                        q.queue.pop_front()
                    } else {
                        front.remaining_s -= budget;
                        budget = 0.0;
                        None
                    }
                };
                if let Some(done) = maybe_done {
                    if self
                        .insert_items(&done.output_container, &done.output_item_id, done.output_count, defs)
                        .is_err()
                    {
                        self.craft_queues
                            .get_mut(&key)
                            .unwrap()
                            .ready_outputs
                            .push(ItemStackSpec::new(done.output_item_id, done.output_count));
                    }
                    self.craft_queues.get_mut(&key).unwrap().completed_count += 1;
                    finished += 1;
                }
            }
        }
        finished
    }

    /// Collect any buffered `ready_outputs` from a station queue into `dst_cid`.
    pub fn collect_ready_outputs(
        &mut self,
        station_key: &str,
        dst_cid: &str,
        defs: &DefRegistry,
    ) -> Result<u32, InventoryError> {
        let Some(q) = self.craft_queues.get_mut(station_key) else {
            return Ok(0);
        };
        let ready = std::mem::take(&mut q.ready_outputs);
        let mut remaining = Vec::new();
        let mut collected = 0u32;
        for spec in ready {
            if self.insert_items(dst_cid, &spec.item_id, spec.count, defs).is_ok() {
                collected += 1;
            } else {
                remaining.push(spec);
            }
        }
        self.craft_queues.get_mut(station_key).unwrap().ready_outputs = remaining;
        Ok(collected)
    }

    /// Total count of every `item_id` across all containers, piles, reserved craft inputs, and ready outputs.
    pub fn total_item_counts(&self) -> BTreeMap<String, u64> {
        let mut totals = BTreeMap::new();
        for comp in self.containers.values() {
            for stack in comp.slots.iter().flatten() {
                *totals.entry(stack.item_id.clone()).or_insert(0) += u64::from(stack.count);
            }
        }
        for q in self.craft_queues.values() {
            for job in &q.queue {
                for inp in &job.reserved_inputs {
                    *totals.entry(inp.item_id.clone()).or_insert(0) += u64::from(inp.count);
                }
            }
            for out in &q.ready_outputs {
                *totals.entry(out.item_id.clone()).or_insert(0) += u64::from(out.count);
            }
        }
        totals
    }

    /// === INTEGRATION POINT (`ag/oneworld` save hook) ===
    pub fn to_save_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    /// === INTEGRATION POINT (`ag/oneworld` load hook) ===
    pub fn from_save_json(val: &Value) -> Result<Self, String> {
        let store: Self =
            serde_json::from_value(val.clone()).map_err(|e| format!("invalid inventory save data: {e}"))?;
        for (cid, comp) in &store.containers {
            if comp.position.iter().any(|v| !v.is_finite()) {
                return Err(format!("container '{cid}' has non-finite position"));
            }
            if let Some(w) = comp.max_weight_kg {
                if !w.is_finite() || w < 0.0 {
                    return Err(format!("container '{cid}' has invalid max_weight_kg"));
                }
            }
        }
        Ok(store)
    }

    pub fn deterministic_hash(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        hex_encode(&hasher.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn insert_rejects_overflow_atomically_without_truncation() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        // 1 slot, plank max_stack = 30
        store
            .create_container("tiny", ContainerKind::Crate, [0.0; 3], 1, None, false)
            .unwrap();
        let err = store
            .insert_items("tiny", "plank", 35, &defs)
            .expect_err("35 planks cannot fit in 1 slot of max_stack 30");
        assert!(matches!(err, InventoryError::InsufficientSpace { unplaced: 5, .. }));
        // Must have rolled back completely: 0 items inserted!
        assert_eq!(store.get("tiny").unwrap().count_item("plank"), 0);
    }

    #[test]
    fn duplicate_container_ids_cannot_underpay_or_double_count() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("p1", ContainerKind::Player, [0.0; 3], 8, None, false)
            .unwrap();
        store.insert_items("p1", "plank", 4, &defs).unwrap();

        let dup = vec!["p1".to_string(), "p1".to_string()];
        let err = store
            .consume_across_containers(&dup, &[ItemStackSpec::new("plank", 6)])
            .expect_err("duplicate container IDs must NOT count 4 planks twice as 8");
        assert!(matches!(
            err,
            InventoryError::InsufficientItems { needed: 6, available: 4, .. }
        ));
        assert_eq!(store.get("p1").unwrap().count_item("plank"), 4);

        // Exact payment succeeds once and deducts exact amount
        store
            .consume_across_containers(&dup, &[ItemStackSpec::new("plank", 4)])
            .unwrap();
        assert_eq!(store.get("p1").unwrap().count_item("plank"), 0);
    }

    #[test]
    fn spawn_pile_does_not_overwrite_user_container_named_pile_1() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("pile_1", ContainerKind::Crate, [0.0; 3], 4, None, false)
            .unwrap();
        store.insert_items("pile_1", "iron_bar", 7, &defs).unwrap();

        let pid = store
            .spawn_pile([2.0, 0.0, 0.0], &[ItemStackSpec::new("plank", 3)], &defs)
            .unwrap()
            .expect("pile created");
        assert_eq!(pid, "pile_2");
        assert_eq!(store.get("pile_1").unwrap().count_item("iron_bar"), 7);
        assert_eq!(store.get("pile_2").unwrap().count_item("plank"), 3);
    }

    #[test]
    fn non_finite_positions_and_weights_are_rejected() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        assert!(store
            .create_container("bad_pos", ContainerKind::Crate, [f32::NAN, 0.0, 0.0], 4, None, false)
            .is_err());
        assert!(store
            .create_container("bad_w", ContainerKind::Crate, [0.0; 3], 4, Some(f32::INFINITY), false)
            .is_err());
        assert!(store
            .spawn_pile([0.0, f32::NEG_INFINITY, 0.0], &[ItemStackSpec::new("plank", 1)], &defs)
            .is_err());
    }

    #[test]
    fn craft_enforces_station_and_unlock_level() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("p1", ContainerKind::Player, [0.0; 3], 8, None, false)
            .unwrap();
        store.insert_items("p1", "iron_bar", 3, &defs).unwrap();

        // craft_fasteners requires workbench_t1, not hand
        let err = store
            .craft_immediate("craft_fasteners", "hand", Some(5), "p1", "p1", [0.0; 3], 18.0, &defs)
            .expect_err("wrong station must fail");
        assert!(matches!(err, InventoryError::StationRequired { .. }));
        assert_eq!(store.get("p1").unwrap().count_item("iron_bar"), 3);

        // Unlock level 0 < 1 must fail
        let err = store
            .craft_immediate("craft_fasteners", "workbench_t1", Some(0), "p1", "p1", [0.0; 3], 18.0, &defs)
            .expect_err("low level must fail");
        assert!(matches!(err, InventoryError::UnlockLevelRequired { .. }));

        // Correct station and level succeeds
        store
            .craft_immediate("craft_fasteners", "workbench_t1", Some(1), "p1", "p1", [0.0; 3], 18.0, &defs)
            .unwrap();
        assert_eq!(store.get("p1").unwrap().count_item("fastener"), 10);
    }

    #[test]
    fn multi_container_craft_draws_within_radius_and_ignores_distant_crate() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("player", ContainerKind::Player, [0.0, 0.0, 0.0], 4, Some(60.0), false)
            .unwrap();
        store
            .create_container("near_crate", ContainerKind::Crate, [10.0, 0.0, 0.0], 8, None, false)
            .unwrap();
        store
            .create_container("far_crate", ContainerKind::Crate, [40.0, 0.0, 0.0], 8, None, false)
            .unwrap();

        // craft_hearth_kit needs 2 stone_block + 1 plank
        store.insert_items("player", "plank", 1, &defs).unwrap();
        store.insert_items("far_crate", "stone_block", 2, &defs).unwrap();

        // Far crate is 40m > 18m radius -> craft must fail and leave plank untouched!
        let err = store
            .craft_immediate("craft_hearth_kit", "hand", None, "player", "player", [0.0; 3], 18.0, &defs)
            .expect_err("far crate must not be drawn from");
        assert!(matches!(err, InventoryError::InsufficientItems { .. }));
        assert_eq!(store.get("player").unwrap().count_item("plank"), 1);

        // Put stone_block in near_crate (10m <= 18m) -> succeeds atomically!
        store.insert_items("near_crate", "stone_block", 2, &defs).unwrap();
        let out = store
            .craft_immediate("craft_hearth_kit", "hand", None, "player", "player", [0.0; 3], 18.0, &defs)
            .unwrap();
        assert_eq!(out.output_item_id, "hearth_kit");
        assert_eq!(store.get("player").unwrap().count_item("hearth_kit"), 1);
        assert_eq!(store.get("player").unwrap().count_item("plank"), 0);
        assert_eq!(store.get("near_crate").unwrap().count_item("stone_block"), 0);
    }

    #[test]
    fn craft_aborts_atomically_when_output_inventory_is_full() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("player", ContainerKind::Player, [0.0; 3], 1, None, false)
            .unwrap();
        store
            .create_container("crate", ContainerKind::Crate, [2.0, 0.0, 0.0], 4, None, false)
            .unwrap();
        // Fill player's single slot with iron_bar so hearth_kit cannot fit
        store.insert_items("player", "iron_bar", 5, &defs).unwrap();
        store.insert_items("crate", "stone_block", 2, &defs).unwrap();
        store.insert_items("crate", "plank", 1, &defs).unwrap();

        let before = store.total_item_counts();
        let err = store
            .craft_immediate("craft_hearth_kit", "hand", None, "player", "player", [0.0; 3], 18.0, &defs)
            .expect_err("full output inventory must abort craft");
        assert!(matches!(err, InventoryError::InsufficientSpace { .. }));
        assert_eq!(store.total_item_counts(), before);
    }

    #[test]
    fn timed_craft_preserves_output_in_ready_outputs_when_full() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut store = InventoryStore::new();
        store
            .create_container("player", ContainerKind::Player, [0.0; 3], 1, None, false)
            .unwrap();
        store
            .create_container("crate", ContainerKind::Crate, [1.0, 0.0, 0.0], 4, None, false)
            .unwrap();
        store.insert_items("player", "iron_bar", 5, &defs).unwrap();
        store.insert_items("crate", "stone_block", 2, &defs).unwrap();
        store.insert_items("crate", "plank", 1, &defs).unwrap();

        store
            .enqueue_craft("bench_1", "hand", None, "craft_hearth_kit", "player", "player", [0.0; 3], 18.0, &defs)
            .unwrap();
        let done = store.tick(10.0, 20.0, &defs);
        assert_eq!(done, 1);
        // Output could not fit in full player slot -> buffered in ready_outputs, NOT lost!
        assert_eq!(store.total_item_counts().get("hearth_kit").copied(), Some(1));
        assert_eq!(store.collect_ready_outputs("bench_1", "crate", &defs).unwrap(), 1);
        assert_eq!(store.get("crate").unwrap().count_item("hearth_kit"), 1);
    }

    #[derive(Clone, Debug)]
    enum Op {
        Move { src: usize, s_slot: usize, dst: usize, d_slot: usize },
        Split { src: usize, s_slot: usize, dst: usize, d_slot: usize, amt: u32 },
        Merge { src: usize, s_slot: usize, dst: usize, d_slot: usize, full: bool },
        Transfer { src: usize, dst: usize, item: usize, amt: u32 },
        Drop { src: usize, s_slot: usize, amt: u32 },
        Pickup { dst: usize, item: usize, amt: u32 },
        Craft { actor: usize, output: usize },
    }

    fn op_strategy() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0usize..4, 0usize..6, 0usize..4, 0usize..6).prop_map(|(src, s_slot, dst, d_slot)| Op::Move {
                src,
                s_slot,
                dst,
                d_slot
            }),
            (0usize..4, 0usize..6, 0usize..4, 0usize..6, 0u32..15).prop_map(
                |(src, s_slot, dst, d_slot, amt)| Op::Split {
                    src,
                    s_slot,
                    dst,
                    d_slot,
                    amt
                }
            ),
            (0usize..4, 0usize..6, 0usize..4, 0usize..6, any::<bool>()).prop_map(
                |(src, s_slot, dst, d_slot, full)| Op::Merge {
                    src,
                    s_slot,
                    dst,
                    d_slot,
                    full
                }
            ),
            (0usize..4, 0usize..4, 0usize..3, 0u32..12).prop_map(|(src, dst, item, amt)| Op::Transfer {
                src,
                dst,
                item,
                amt
            }),
            (0usize..4, 0usize..6, 0u32..10).prop_map(|(src, s_slot, amt)| Op::Drop {
                src,
                s_slot,
                amt
            }),
            (0usize..4, 0usize..3, 0u32..10).prop_map(|(dst, item, amt)| Op::Pickup {
                dst,
                item,
                amt
            }),
            (0usize..4, 0usize..4).prop_map(|(actor, output)| Op::Craft { actor, output }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]
        #[test]
        fn random_transaction_sequences_strictly_conserve_every_item_id(
            ops in prop::collection::vec(op_strategy(), 15..45)
        ) {
            let defs = DefRegistry::sample_neutral_pack();
            let mut store = InventoryStore::new();
            let cids = ["player", "crate", "vehicle", "stash"];
            let items = ["plank", "stone_block", "iron_bar"];

            store.create_container("player", ContainerKind::Player, [0.0, 0.0, 0.0], 6, Some(80.0), false).unwrap();
            store.create_container("crate", ContainerKind::Crate, [2.0, 0.0, 0.0], 6, Some(120.0), true).unwrap();
            store.create_container("vehicle", ContainerKind::Vehicle, [4.0, 0.0, 0.0], 6, Some(200.0), true).unwrap();
            store.create_container("stash", ContainerKind::Crate, [6.0, 0.0, 0.0], 6, None, false).unwrap();

            store.insert_items("player", "plank", 15, &defs).unwrap();
            store.insert_items("crate", "stone_block", 12, &defs).unwrap();
            store.insert_items("vehicle", "iron_bar", 10, &defs).unwrap();

            let mut expected = store.total_item_counts();

            for op in ops {
                match op {
                    Op::Move { src, s_slot, dst, d_slot } => {
                        let _ = store.move_slot(cids[src], s_slot, cids[dst], d_slot, &defs);
                    }
                    Op::Split { src, s_slot, dst, d_slot, amt } => {
                        let _ = store.split_stack(cids[src], s_slot, cids[dst], d_slot, amt, &defs);
                    }
                    Op::Merge { src, s_slot, dst, d_slot, full } => {
                        let _ = store.merge_stacks(cids[src], s_slot, cids[dst], d_slot, full, &defs);
                    }
                    Op::Transfer { src, dst, item, amt } => {
                        let _ = store.transfer_items(cids[src], cids[dst], items[item], amt, &defs);
                    }
                    Op::Drop { src, s_slot, amt } => {
                        let _ = store.drop_to_pile(cids[src], s_slot, amt, [1.0, 0.0, 1.0], &defs);
                    }
                    Op::Pickup { dst, item, amt } => {
                        let pile_id = store
                            .containers
                            .values()
                            .find(|c| c.owner_kind == ContainerKind::Pile)
                            .map(|c| c.container_id.clone());
                        if let Some(pid) = pile_id {
                            let _ = store.pickup_from_pile(&pid, cids[dst], items[item], amt, &defs);
                        }
                    }
                    Op::Craft { actor, output } => {
                        if store
                            .craft_immediate("craft_hinge_hand", "hand", None, cids[actor], cids[output], [0.0; 3], 18.0, &defs)
                            .is_ok()
                        {
                            *expected.entry("iron_bar".to_string()).or_insert(0) -= 1;
                            *expected.entry("hinge".to_string()).or_insert(0) += 1;
                        }
                    }
                }

                // Filter out zero entries for comparison
                let mut actual = store.total_item_counts();
                actual.retain(|_, v| *v > 0);
                let mut exp_clean = expected.clone();
                exp_clean.retain(|_, v| *v > 0);
                prop_assert_eq!(actual, exp_clean);

                // Every stack must obey 1 <= count <= max_stack
                for comp in store.containers.values() {
                    for stack in comp.slots.iter().flatten() {
                        let max_s = defs.items[&stack.item_id].max_stack;
                        prop_assert!(stack.count >= 1 && stack.count <= max_s);
                    }
                }
            }
        }
    }
}
