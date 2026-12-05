//! ETAS v12 whole-game-state replication payloads: quantized deltas, columnar `lz4_flex`
//! compression, data-driven replicated component schema, relevancy/priority scheduler,
//! authoritative RPCs, deterministic SHA-256 world hashing, and 200 ms lag-compensation rewind.

use glam::Vec3;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, VecDeque};

mod entities;
mod predict;
mod rpc;
mod tracked;

pub use entities::*;
pub use predict::*;
pub use rpc::*;
pub use tracked::TrackedMap;

/// Hard cap on server lag-compensation rewind in milliseconds.
pub const MAX_LAG_COMP_REWIND_MS: f32 = 200.0;

/// Maximum stack count per inventory slot (anti-overflow / anti-cheat guard).
pub const MAX_ITEM_STACK: u32 = 9_999;

// ============================================================================
// 1. Varint, ZigZag, and lz4_flex Block Compressor
// ============================================================================

pub fn write_varint_u64(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

pub fn read_varint_u64(buf: &[u8], pos: &mut usize) -> Result<u64, &'static str> {
    let mut out = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let b = *buf.get(*pos).ok_or("varint EOF")?;
        *pos += 1;
        out |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(out);
        }
        shift += 7;
    }
    Err("varint overflow")
}

#[inline]
pub fn encode_zigzag_i64(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

#[inline]
pub fn decode_zigzag_i64(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

/// Compress `input` with standard LZ4 block compression (`lz4_flex`), prefixed by raw u32 length.
pub fn lz4_compress(input: &[u8]) -> Vec<u8> {
    let compressed = lz4_flex::block::compress(input);
    let mut out = Vec::with_capacity(4 + compressed.len());
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    out
}

/// Bounds-checked LZ4 block decompression (`lz4_flex`) that enforces `max_output_bytes`
/// BEFORE allocating output memory.
pub fn lz4_decompress(input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, &'static str> {
    if input.len() < 4 {
        return Err("lz4 input too short");
    }
    let raw_len = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if raw_len > max_output_bytes {
        return Err("lz4 output exceeds safety limit");
    }
    if raw_len == 0 {
        return if input.len() == 4 {
            Ok(Vec::new())
        } else {
            Err("lz4 non-empty payload for zero-length header")
        };
    }
    let decoded = lz4_flex::block::decompress(&input[4..], raw_len)
        .map_err(|_| "lz4 block decompression failed")?;
    if decoded.len() != raw_len {
        return Err("lz4 decompressed length mismatch");
    }
    Ok(decoded)
}

// ============================================================================
// 2. Data-Driven Replicated Component Schema
// ============================================================================

/// Data-driven replication policy for a game-defined component type.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentReplicationDef {
    pub type_id: u16,
    pub name: String,
    pub update_rate_hz: u16,
    pub base_priority: f32,
    pub relevancy_radius_m: f32,
    pub owner_only: bool,
    pub reliable: bool,
}

/// Registry of game-supplied replicated component definitions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplicationSchema {
    pub components: BTreeMap<u16, ComponentReplicationDef>,
}

impl ReplicationSchema {
    pub fn register(&mut self, def: ComponentReplicationDef) {
        self.components.insert(def.type_id, def);
    }

    pub fn get(&self, type_id: u16) -> Option<&ComponentReplicationDef> {
        self.components.get(&type_id)
    }
}

/// Replicated game-defined custom component instance attached to an entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomComponentEntry {
    pub entity_id: u32,
    pub type_id: u16,
    pub owner_client: u32,
    pub revision: u32,
    pub payload: Vec<u8>,
}

// ============================================================================
// 3. Canonical Quantized Game-State Domains
// ============================================================================

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorKind {
    Player = 0,
    Ai = 1,
    DynamicProp = 2,
}

impl ActorKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Player),
            1 => Some(Self::Ai),
            2 => Some(Self::DynamicProp),
            _ => None,
        }
    }
}

/// Client movement input for a single fixed simulation tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerInputCmd {
    pub tick: u32,
    pub move_x: f32,
    pub move_z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub sprint: bool,
    /// Client-estimated simulation time in milliseconds when this input was generated.
    pub claimed_time_ms: u64,
}

impl PlayerInputCmd {
    /// Sanitize untrusted client input (anti-cheat / finite guard).
    pub fn sanitized(self) -> Option<Self> {
        if !self.move_x.is_finite()
            || !self.move_z.is_finite()
            || !self.yaw.is_finite()
            || !self.pitch.is_finite()
        {
            return None;
        }
        let mut mx = self.move_x.clamp(-1.0, 1.0);
        let mut mz = self.move_z.clamp(-1.0, 1.0);
        let len_sq = mx * mx + mz * mz;
        if len_sq > 1.0 {
            let inv = len_sq.sqrt().recip();
            mx *= inv;
            mz *= inv;
        }
        Some(Self {
            tick: self.tick,
            move_x: mx,
            move_z: mz,
            yaw: self.yaw.rem_euclid(std::f32::consts::TAU),
            pitch: self.pitch.clamp(-1.5, 1.5),
            jump: self.jump,
            sprint: self.sprint,
            claimed_time_ms: self.claimed_time_ms,
        })
    }
}

/// Canonical integer-quantized dynamic actor (player, AI body, dynamic prop).
/// Positions are in millimeters (`pos_mm`), velocities in mm/s (`vel_mms`), angles in milliradians.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplicatedActor {
    pub entity_id: u32,
    pub owner_client: u32,
    pub kind: ActorKind,
    pub pos_mm: [i32; 3],
    pub vel_mms: [i32; 3],
    pub yaw_mrad: i16,
    pub pitch_mrad: i16,
    pub hp_tenths: u16,
    pub max_hp_tenths: u16,
    pub flags: u8,
    pub vehicle_id: u32,
    pub seat_index: u8,
    pub revision: u32,
}

impl ReplicatedActor {
    pub fn new_player(entity_id: u32, owner_client: u32, pos_m: Vec3) -> Self {
        Self {
            entity_id,
            owner_client,
            kind: ActorKind::Player,
            pos_mm: meters_to_mm(pos_m),
            vel_mms: [0, 0, 0],
            yaw_mrad: 0,
            pitch_mrad: 0,
            hp_tenths: 1000,
            max_hp_tenths: 1000,
            flags: 0,
            vehicle_id: 0,
            seat_index: 0,
            revision: 1,
        }
    }

    pub fn pos_m(&self) -> Vec3 {
        mm_to_meters(self.pos_mm)
    }

    pub fn vel_mps(&self) -> Vec3 {
        mm_to_meters(self.vel_mms)
    }

    pub fn yaw_rad(&self) -> f32 {
        f32::from(self.yaw_mrad) / 1000.0
    }
}

#[inline]
pub fn meters_to_mm(v: Vec3) -> [i32; 3] {
    [
        (v.x * 1000.0).round().clamp(i32::MIN as f32, i32::MAX as f32) as i32,
        (v.y * 1000.0).round().clamp(i32::MIN as f32, i32::MAX as f32) as i32,
        (v.z * 1000.0).round().clamp(i32::MIN as f32, i32::MAX as f32) as i32,
    ]
}

#[inline]
pub fn mm_to_meters(v: [i32; 3]) -> Vec3 {
    Vec3::new(v[0] as f32 / 1000.0, v[1] as f32 / 1000.0, v[2] as f32 / 1000.0)
}

/// Deterministic player movement step shared identically by server authority and client prediction.
pub fn step_player_kinematics(
    actor: &mut ReplicatedActor,
    input: &PlayerInputCmd,
    dt_s: f32,
    base_speed_mps: f32,
) {
    if actor.vehicle_id != 0 {
        return;
    }
    let speed = if input.sprint {
        base_speed_mps * 1.5
    } else {
        base_speed_mps
    };
    let mut pos = actor.pos_m();
    let mut vel = actor.vel_mps();
    vel.x = input.move_x * speed;
    vel.z = input.move_z * speed;
    if input.jump && pos.y <= 0.01 {
        vel.y = 6.5;
    }
    vel.y -= 9.81 * dt_s;
    pos += vel * dt_s;
    if pos.y < 0.0 {
        pos.y = 0.0;
        vel.y = 0.0;
    }
    actor.pos_mm = meters_to_mm(pos);
    actor.vel_mms = meters_to_mm(vel);
    actor.yaw_mrad = (input.yaw * 1000.0)
        .round()
        .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    actor.pitch_mrad = (input.pitch * 1000.0)
        .round()
        .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
}

/// Quantized delta between two [`ReplicatedActor`] states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorDelta {
    pub entity_id: u32,
    pub dirty_mask: u8,
    pub pos_full: bool,
    pub pos_delta: [i32; 3],
    pub vel_full: bool,
    pub vel_delta: [i32; 3],
    pub yaw_mrad: i16,
    pub pitch_mrad: i16,
    pub hp_tenths: u16,
    pub flags: u8,
    pub vehicle_id: u32,
    pub seat_index: u8,
    pub revision: u32,
}

const DIRTY_POS: u8 = 0x01;
const DIRTY_VEL: u8 = 0x02;
const DIRTY_ROT: u8 = 0x04;
const DIRTY_HP: u8 = 0x08;
const DIRTY_FLAGS: u8 = 0x10;
const DIRTY_VEHICLE: u8 = 0x20;

impl ActorDelta {
    pub fn encode_diff(prev: &ReplicatedActor, cur: &ReplicatedActor) -> Option<Self> {
        let mut mask = 0u8;
        let dp = [
            cur.pos_mm[0].wrapping_sub(prev.pos_mm[0]),
            cur.pos_mm[1].wrapping_sub(prev.pos_mm[1]),
            cur.pos_mm[2].wrapping_sub(prev.pos_mm[2]),
        ];
        let pos_full = dp.iter().any(|&d| d < i32::from(i16::MIN) || d > i32::from(i16::MAX));
        if dp != [0, 0, 0] {
            mask |= DIRTY_POS;
        }
        let dv = [
            cur.vel_mms[0].wrapping_sub(prev.vel_mms[0]),
            cur.vel_mms[1].wrapping_sub(prev.vel_mms[1]),
            cur.vel_mms[2].wrapping_sub(prev.vel_mms[2]),
        ];
        let vel_full = dv.iter().any(|&d| d < i32::from(i16::MIN) || d > i32::from(i16::MAX));
        if dv != [0, 0, 0] {
            mask |= DIRTY_VEL;
        }
        if cur.yaw_mrad != prev.yaw_mrad || cur.pitch_mrad != prev.pitch_mrad {
            mask |= DIRTY_ROT;
        }
        if cur.hp_tenths != prev.hp_tenths {
            mask |= DIRTY_HP;
        }
        if cur.flags != prev.flags {
            mask |= DIRTY_FLAGS;
        }
        if cur.vehicle_id != prev.vehicle_id || cur.seat_index != prev.seat_index {
            mask |= DIRTY_VEHICLE;
        }
        if mask == 0 && cur.revision == prev.revision {
            return None;
        }
        Some(Self {
            entity_id: cur.entity_id,
            dirty_mask: mask,
            pos_full,
            pos_delta: if pos_full { cur.pos_mm } else { dp },
            vel_full,
            vel_delta: if vel_full { cur.vel_mms } else { dv },
            yaw_mrad: cur.yaw_mrad,
            pitch_mrad: cur.pitch_mrad,
            hp_tenths: cur.hp_tenths,
            flags: cur.flags,
            vehicle_id: cur.vehicle_id,
            seat_index: cur.seat_index,
            revision: cur.revision,
        })
    }

    pub fn apply(&self, base: &ReplicatedActor) -> ReplicatedActor {
        let mut out = *base;
        if (self.dirty_mask & DIRTY_POS) != 0 {
            if self.pos_full {
                out.pos_mm = self.pos_delta;
            } else {
                out.pos_mm = [
                    base.pos_mm[0].wrapping_add(self.pos_delta[0]),
                    base.pos_mm[1].wrapping_add(self.pos_delta[1]),
                    base.pos_mm[2].wrapping_add(self.pos_delta[2]),
                ];
            }
        }
        if (self.dirty_mask & DIRTY_VEL) != 0 {
            if self.vel_full {
                out.vel_mms = self.vel_delta;
            } else {
                out.vel_mms = [
                    base.vel_mms[0].wrapping_add(self.vel_delta[0]),
                    base.vel_mms[1].wrapping_add(self.vel_delta[1]),
                    base.vel_mms[2].wrapping_add(self.vel_delta[2]),
                ];
            }
        }
        if (self.dirty_mask & DIRTY_ROT) != 0 {
            out.yaw_mrad = self.yaw_mrad;
            out.pitch_mrad = self.pitch_mrad;
        }
        if (self.dirty_mask & DIRTY_HP) != 0 {
            out.hp_tenths = self.hp_tenths;
        }
        if (self.dirty_mask & DIRTY_FLAGS) != 0 {
            out.flags = self.flags;
        }
        if (self.dirty_mask & DIRTY_VEHICLE) != 0 {
            out.vehicle_id = self.vehicle_id;
            out.seat_index = self.seat_index;
        }
        out.revision = self.revision;
        out
    }

    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.entity_id.to_le_bytes());
        let mut wire_mask = self.dirty_mask;
        if self.pos_full {
            wire_mask |= 0x40;
        }
        if self.vel_full {
            wire_mask |= 0x80;
        }
        out.push(wire_mask);
        out.extend_from_slice(&self.revision.to_le_bytes());
        if (self.dirty_mask & DIRTY_POS) != 0 {
            if self.pos_full {
                for v in self.pos_delta {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            } else {
                for v in self.pos_delta {
                    out.extend_from_slice(&(v as i16).to_le_bytes());
                }
            }
        }
        if (self.dirty_mask & DIRTY_VEL) != 0 {
            if self.vel_full {
                for v in self.vel_delta {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            } else {
                for v in self.vel_delta {
                    out.extend_from_slice(&(v as i16).to_le_bytes());
                }
            }
        }
        if (self.dirty_mask & DIRTY_ROT) != 0 {
            out.extend_from_slice(&self.yaw_mrad.to_le_bytes());
            out.extend_from_slice(&self.pitch_mrad.to_le_bytes());
        }
        if (self.dirty_mask & DIRTY_HP) != 0 {
            out.extend_from_slice(&self.hp_tenths.to_le_bytes());
        }
        if (self.dirty_mask & DIRTY_FLAGS) != 0 {
            out.push(self.flags);
        }
        if (self.dirty_mask & DIRTY_VEHICLE) != 0 {
            out.extend_from_slice(&self.vehicle_id.to_le_bytes());
            out.push(self.seat_index);
        }
    }

    pub fn read_from(buf: &[u8], pos: &mut usize) -> Result<Self, &'static str> {
        let entity_id = read_u32(buf, pos)?;
        let wire_mask = read_u8(buf, pos)?;
        let revision = read_u32(buf, pos)?;
        let dirty_mask = wire_mask & 0x3f;
        let pos_full = (wire_mask & 0x40) != 0;
        let vel_full = (wire_mask & 0x80) != 0;
        let pos_delta = if (dirty_mask & DIRTY_POS) != 0 {
            if pos_full {
                [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?]
            } else {
                [
                    i32::from(read_i16(buf, pos)?),
                    i32::from(read_i16(buf, pos)?),
                    i32::from(read_i16(buf, pos)?),
                ]
            }
        } else {
            [0; 3]
        };
        let vel_delta = if (dirty_mask & DIRTY_VEL) != 0 {
            if vel_full {
                [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?]
            } else {
                [
                    i32::from(read_i16(buf, pos)?),
                    i32::from(read_i16(buf, pos)?),
                    i32::from(read_i16(buf, pos)?),
                ]
            }
        } else {
            [0; 3]
        };
        let (yaw_mrad, pitch_mrad) = if (dirty_mask & DIRTY_ROT) != 0 {
            (read_i16(buf, pos)?, read_i16(buf, pos)?)
        } else {
            (0, 0)
        };
        let hp_tenths = if (dirty_mask & DIRTY_HP) != 0 {
            read_u16(buf, pos)?
        } else {
            0
        };
        let flags = if (dirty_mask & DIRTY_FLAGS) != 0 {
            read_u8(buf, pos)?
        } else {
            0
        };
        let (vehicle_id, seat_index) = if (dirty_mask & DIRTY_VEHICLE) != 0 {
            (read_u32(buf, pos)?, read_u8(buf, pos)?)
        } else {
            (0, 0)
        };
        Ok(Self {
            entity_id,
            dirty_mask,
            pos_full,
            pos_delta,
            vel_full,
            vel_delta,
            yaw_mrad,
            pitch_mrad,
            hp_tenths,
            flags,
            vehicle_id,
            seat_index,
            revision,
        })
    }
}

// ============================================================================
// 4. Inventories & Authoritative Atomic Transactions
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemStack {
    pub item_def_id: u32,
    pub count: u32,
    pub durability_q: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplicatedInventory {
    pub container_id: u32,
    /// `0` = shared world container; non-zero = owned by client_id.
    pub owner_client: u32,
    /// When `true`, only `owner_client` receives replication or may mutate this container.
    pub private: bool,
    pub max_slots: u16,
    pub revision: u32,
    pub slots: BTreeMap<u16, ItemStack>,
}

impl ReplicatedInventory {
    pub fn new_shared(container_id: u32, max_slots: u16) -> Self {
        Self {
            container_id,
            owner_client: 0,
            private: false,
            max_slots,
            revision: 1,
            slots: BTreeMap::new(),
        }
    }

    pub fn new_private(container_id: u32, owner_client: u32, max_slots: u16) -> Self {
        Self {
            container_id,
            owner_client,
            private: true,
            max_slots,
            revision: 1,
            slots: BTreeMap::new(),
        }
    }

    pub fn total_item_count(&self, item_def_id: u32) -> u64 {
        self.slots
            .values()
            .filter(|s| s.item_def_id == item_def_id)
            .map(|s| u64::from(s.count))
            .sum()
    }
}

/// Authoritative inventory transaction requested by a client or host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InventoryTx {
    MoveItem {
        src_container: u32,
        src_slot: u16,
        dst_container: u32,
        dst_slot: u16,
        count: u32,
    },
    AddItem {
        container_id: u32,
        slot: u16,
        item_def_id: u32,
        count: u32,
        durability_q: u16,
    },
    RemoveItem {
        container_id: u32,
        slot: u16,
        count: u32,
    },
}

/// Compact delta emitted by the server after a validated inventory transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryDelta {
    pub container_id: u32,
    pub owner_client: u32,
    pub private: bool,
    pub max_slots: u16,
    pub revision: u32,
    pub changed_slots: Vec<(u16, Option<ItemStack>)>,
}

// ============================================================================
// 5. Static-But-Changing World Objects (Building Pieces, Cut/Regrown Trees)
// ============================================================================

pub const WORLD_OBJ_FLAG_ALIVE: u8 = 0x01;
pub const WORLD_OBJ_FLAG_BLUEPRINT: u8 = 0x02;
pub const WORLD_OBJ_FLAG_DAMAGED: u8 = 0x04;
pub const WORLD_OBJ_FLAG_REGROWING: u8 = 0x08;
pub const WORLD_OBJ_FLAG_OPEN: u8 = 0x10;

/// Compact record for a static-but-changing world object (building piece, tree, door, node).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldObjectRecord {
    pub object_id: u64,
    pub sector_id: u16,
    pub kind_id: u16,
    pub tier: u8,
    pub flags: u8,
    pub pos_mm: [i32; 3],
    pub rot_yaw_q: u16,
    pub hp_q: u16,
    pub owner_client: u32,
    pub revision: u32,
}

/// Compact reliable delta operation on a static world object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldObjectOp {
    Upsert(WorldObjectRecord),
    Destroy { object_id: u64, revision: u32 },
    PatchHpFlags { object_id: u64, hp_q: u16, flags: u8, revision: u32 },
}

/// Columnar delta-encode a sorted map of [`WorldObjectRecord`]s for high LZ4 compression ratio.
pub fn encode_world_objects_columnar(objects: &BTreeMap<u64, WorldObjectRecord>) -> Vec<u8> {
    let mut out = Vec::with_capacity(objects.len() * 16 + 8);
    write_varint_u64(&mut out, objects.len() as u64);

    // Column 1: delta-coded sorted object_ids.
    let mut prev_id = 0u64;
    for &id in objects.keys() {
        write_varint_u64(&mut out, id - prev_id);
        prev_id = id;
    }
    // Column 2: sector_ids.
    for obj in objects.values() {
        out.extend_from_slice(&obj.sector_id.to_le_bytes());
    }
    // Column 3: kind_ids.
    for obj in objects.values() {
        out.extend_from_slice(&obj.kind_id.to_le_bytes());
    }
    // Column 4: tiers.
    for obj in objects.values() {
        out.push(obj.tier);
    }
    // Column 5: flags.
    for obj in objects.values() {
        out.push(obj.flags);
    }
    // Column 6..8: delta-coded zigzag pos_mm x, y, z.
    for axis in 0..3 {
        let mut prev = 0i64;
        for obj in objects.values() {
            let cur = i64::from(obj.pos_mm[axis]);
            write_varint_u64(&mut out, encode_zigzag_i64(cur - prev));
            prev = cur;
        }
    }
    // Column 9: rot_yaw_q.
    for obj in objects.values() {
        out.extend_from_slice(&obj.rot_yaw_q.to_le_bytes());
    }
    // Column 10: hp_q.
    for obj in objects.values() {
        out.extend_from_slice(&obj.hp_q.to_le_bytes());
    }
    // Column 11: owner_client (varint).
    for obj in objects.values() {
        write_varint_u64(&mut out, u64::from(obj.owner_client));
    }
    // Column 12: revision (varint).
    for obj in objects.values() {
        write_varint_u64(&mut out, u64::from(obj.revision));
    }
    out
}

pub fn decode_world_objects_columnar(
    buf: &[u8],
    pos: &mut usize,
) -> Result<BTreeMap<u64, WorldObjectRecord>, &'static str> {
    let count = read_varint_u64(buf, pos)? as usize;
    let remaining = buf.len().saturating_sub(*pos);
    // Minimum encoded bytes per world object record: 1 (id) + 2 (sector) + 2 (kind) + 1 (tier)
    // + 1 (flags) + 3 (3x pos varint) + 2 (rot) + 2 (hp) + 1 (owner) + 1 (rev) = 16 bytes.
    if count > 500_000 || count.saturating_mul(16) > remaining {
        return Err("excessive world object count");
    }
    let mut ids = Vec::with_capacity(count);
    let mut prev_id = 0u64;
    for _ in 0..count {
        let d = read_varint_u64(buf, pos)?;
        prev_id = prev_id.checked_add(d).ok_or("object_id overflow")?;
        ids.push(prev_id);
    }
    let mut sectors = Vec::with_capacity(count);
    for _ in 0..count {
        sectors.push(read_u16(buf, pos)?);
    }
    let mut kinds = Vec::with_capacity(count);
    for _ in 0..count {
        kinds.push(read_u16(buf, pos)?);
    }
    let mut tiers = Vec::with_capacity(count);
    for _ in 0..count {
        tiers.push(read_u8(buf, pos)?);
    }
    let mut flags = Vec::with_capacity(count);
    for _ in 0..count {
        flags.push(read_u8(buf, pos)?);
    }
    let mut pos_axes = [
        Vec::with_capacity(count),
        Vec::with_capacity(count),
        Vec::with_capacity(count),
    ];
    for axis in &mut pos_axes {
        let mut prev = 0i64;
        for _ in 0..count {
            let d = decode_zigzag_i64(read_varint_u64(buf, pos)?);
            prev = prev.checked_add(d).ok_or("world object pos delta overflow")?;
            let coord = i32::try_from(prev).map_err(|_| "world object pos i32 overflow")?;
            axis.push(coord);
        }
    }
    let mut rots = Vec::with_capacity(count);
    for _ in 0..count {
        rots.push(read_u16(buf, pos)?);
    }
    let mut hps = Vec::with_capacity(count);
    for _ in 0..count {
        hps.push(read_u16(buf, pos)?);
    }
    let mut owners = Vec::with_capacity(count);
    for _ in 0..count {
        owners.push(read_varint_u64(buf, pos)? as u32);
    }
    let mut revs = Vec::with_capacity(count);
    for _ in 0..count {
        revs.push(read_varint_u64(buf, pos)? as u32);
    }

    let mut map = BTreeMap::new();
    for i in 0..count {
        map.insert(
            ids[i],
            WorldObjectRecord {
                object_id: ids[i],
                sector_id: sectors[i],
                kind_id: kinds[i],
                tier: tiers[i],
                flags: flags[i],
                pos_mm: [pos_axes[0][i], pos_axes[1][i], pos_axes[2][i]],
                rot_yaw_q: rots[i],
                hp_q: hps[i],
                owner_client: owners[i],
                revision: revs[i],
            },
        );
    }
    Ok(map)
}

// ============================================================================
// 6. World Flags, Quest State, Weather & Clock, Vehicles, AI
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagValue {
    Bool(bool),
    Int(i64),
    FloatMillies(i64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuestReplicaState {
    pub stage: u16,
    pub status: u8,
    pub progress: u32,
    pub target: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldFlagsState {
    pub flags: BTreeMap<String, FlagValue>,
    pub quests: BTreeMap<String, QuestReplicaState>,
}

/// Quantized weather and world clock replicated across all clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplicatedWeatherClock {
    pub world_time_ms: u64,
    pub day_length_s: u32,
    pub preset_id: u8,
    pub target_preset_id: u8,
    pub transition_q: u16,
    pub wind_dir_mrad: i16,
    pub wind_speed_cms: u16,
    pub rain_q: u16,
    pub fog_q: u16,
    pub temp_tenths_c: i16,
    pub weather_seed: u64,
    pub revision: u32,
}

impl Default for ReplicatedWeatherClock {
    fn default() -> Self {
        Self {
            world_time_ms: 0,
            day_length_s: 1_200,
            preset_id: 0,
            target_preset_id: 0,
            transition_q: 10_000,
            wind_dir_mrad: 0,
            wind_speed_cms: 250,
            rain_q: 0,
            fog_q: 20,
            temp_tenths_c: 200,
            weather_seed: 1,
            revision: 1,
        }
    }
}

/// Replicated vehicle with multi-seat passenger occupancy (seat 0 = driver).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplicatedVehicle {
    pub vehicle_id: u32,
    pub def_id: u16,
    pub pos_mm: [i32; 3],
    pub vel_mms: [i32; 3],
    pub yaw_mrad: i16,
    pub throttle_q: i16,
    pub steer_q: i16,
    pub fuel_q: u16,
    pub hp_q: u16,
    /// `0` = vacant seat, otherwise occupant `entity_id`.
    pub seats: Vec<u32>,
    pub seat_offsets_mm: Vec<[i32; 3]>,
    pub revision: u32,
}

impl ReplicatedVehicle {
    pub fn new(vehicle_id: u32, def_id: u16, pos_m: Vec3, seat_count: usize) -> Self {
        let seats = vec![0u32; seat_count.max(1)];
        let seat_offsets_mm = (0..seats.len())
            .map(|i| {
                let side = if i % 2 == 0 { -600 } else { 600 };
                let row = if i < 2 { 400 } else { -700 };
                [side, 700, row]
            })
            .collect();
        Self {
            vehicle_id,
            def_id,
            pos_mm: meters_to_mm(pos_m),
            vel_mms: [0; 3],
            yaw_mrad: 0,
            throttle_q: 0,
            steer_q: 0,
            fuel_q: 10_000,
            hp_q: 10_000,
            seats,
            seat_offsets_mm,
            revision: 1,
        }
    }

    pub fn driver_entity_id(&self) -> Option<u32> {
        self.seats.first().copied().filter(|&id| id != 0)
    }

    pub fn seat_world_pos_mm(&self, seat_index: usize) -> [i32; 3] {
        let off = self
            .seat_offsets_mm
            .get(seat_index)
            .copied()
            .unwrap_or([0, 700, 0]);
        let yaw = f32::from(self.yaw_mrad) / 1000.0;
        let (s, c) = yaw.sin_cos();
        let rx = (off[0] as f32 * c + off[2] as f32 * s).round() as i32;
        let rz = (-off[0] as f32 * s + off[2] as f32 * c).round() as i32;
        [
            self.pos_mm[0].wrapping_add(rx),
            self.pos_mm[1].wrapping_add(off[1]),
            self.pos_mm[2].wrapping_add(rz),
        ]
    }
}

/// Deterministic vehicle kinematic step driven by driver input.
pub fn step_vehicle_kinematics(v: &mut ReplicatedVehicle, throttle: f32, steer: f32, dt_s: f32) {
    let t = throttle.clamp(-1.0, 1.0);
    let s = steer.clamp(-1.0, 1.0);
    v.throttle_q = (t * 1000.0).round() as i16;
    v.steer_q = (s * 1000.0).round() as i16;

    let mut yaw = f32::from(v.yaw_mrad) / 1000.0;
    let mut pos = mm_to_meters(v.pos_mm);
    let mut vel = mm_to_meters(v.vel_mms);

    let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
    let mut speed = vel.dot(forward);
    speed += t * 14.0 * dt_s;
    speed *= (1.0 - 1.5 * dt_s).clamp(0.0, 1.0);
    speed = speed.clamp(-8.0, 22.0);
    if speed.abs() > 0.1 {
        yaw += s * 1.4 * dt_s * speed.signum();
    }
    let next_fwd = Vec3::new(yaw.sin(), 0.0, yaw.cos());
    vel = next_fwd * speed;
    pos += vel * dt_s;
    pos.y = pos.y.max(0.0);

    v.pos_mm = meters_to_mm(pos);
    v.vel_mms = meters_to_mm(vel);
    let wrapped_yaw = yaw.rem_euclid(std::f32::consts::TAU);
    v.yaw_mrad = (wrapped_yaw * 1000.0).round().clamp(0.0, 6283.0) as i16;
    v.revision = v.revision.wrapping_add(1);
}

/// Replicated AI entity state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplicatedAi {
    pub ai_id: u32,
    pub archetype_id: u16,
    pub pos_mm: [i32; 3],
    pub vel_mms: [i32; 3],
    pub yaw_mrad: i16,
    pub hp_tenths: u16,
    /// 0=Idle, 1=Patrol, 2=Alert, 3=Chase, 4=Attack, 5=Dead.
    pub state: u8,
    pub target_entity_id: u32,
    pub alertness_q: u8,
    pub revision: u32,
}

impl ReplicatedAi {
    pub fn new(ai_id: u32, archetype_id: u16, pos_m: Vec3) -> Self {
        Self {
            ai_id,
            archetype_id,
            pos_mm: meters_to_mm(pos_m),
            vel_mms: [0; 3],
            yaw_mrad: 0,
            hp_tenths: 1000,
            state: 1,
            target_entity_id: 0,
            alertness_q: 0,
            revision: 1,
        }
    }
}

// ============================================================================
// 7. Complete ReplicatedWorldState, Snapshot Codec, Authority & World Hash
// ============================================================================

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReplicatedWorldState {
    pub world_seed: u64,
    pub schema: ReplicationSchema,
    pub actors: TrackedMap<u32, ReplicatedActor>,
    pub inventories: BTreeMap<u32, ReplicatedInventory>,
    pub world_objects: TrackedMap<u64, WorldObjectRecord>,
    pub world_flags: WorldFlagsState,
    pub weather: ReplicatedWeatherClock,
    pub vehicles: TrackedMap<u32, ReplicatedVehicle>,
    pub ai_entities: TrackedMap<u32, ReplicatedAi>,
    pub custom_components: BTreeMap<(u32, u16), CustomComponentEntry>,
    /// Interest-managed scene entities. Each client holds only the subset inside its interest
    /// set, so this map is deliberately excluded from the shared world hash and the join snapshot.
    pub entities: TrackedMap<u32, ReplEntity>,
}

impl ReplicatedWorldState {
    pub fn new(world_seed: u64) -> Self {
        Self {
            world_seed,
            ..Default::default()
        }
    }

    /// Server-authoritative atomic inventory transaction with privacy/ownership validation.
    pub fn apply_inventory_tx(
        &mut self,
        caller_client_id: u32,
        is_privileged: bool,
        tx: &InventoryTx,
    ) -> Result<Vec<InventoryDelta>, &'static str> {
        match *tx {
            InventoryTx::AddItem {
                container_id,
                slot,
                item_def_id,
                count,
                durability_q,
            } => {
                // Clients must never conjure items out of thin air; only server/host authority
                // may grant or spawn new items. Clients move, split, or consume existing items.
                if !is_privileged {
                    return Err("AddItem requires server authority");
                }
                if count == 0 || count > MAX_ITEM_STACK {
                    return Err("invalid item count");
                }
                let inv = self
                    .inventories
                    .get_mut(&container_id)
                    .ok_or("container not found")?;
                // Removing/destroying items from a container requires either server privilege
                // or container ownership (prevents unprivileged clients from grief-deleting items
                // out of shared world containers; clients use MoveItem for shared chests).
                if !is_privileged && inv.owner_client != caller_client_id {
                    return Err("permission denied: RemoveItem requires container ownership or server authority");
                }
                if slot >= inv.max_slots {
                    return Err("slot out of bounds");
                }
                if let Some(existing) = inv.slots.get_mut(&slot) {
                    if existing.item_def_id != item_def_id {
                        return Err("slot occupied by different item");
                    }
                    let new_count = existing
                        .count
                        .checked_add(count)
                        .ok_or("item count overflow")?;
                    if new_count > MAX_ITEM_STACK {
                        return Err("stack limit exceeded");
                    }
                    existing.count = new_count;
                } else {
                    inv.slots.insert(
                        slot,
                        ItemStack {
                            item_def_id,
                            count,
                            durability_q,
                        },
                    );
                }
                inv.revision = inv.revision.wrapping_add(1);
                let updated = inv.slots.get(&slot).copied();
                Ok(vec![InventoryDelta {
                    container_id: inv.container_id,
                    owner_client: inv.owner_client,
                    private: inv.private,
                    max_slots: inv.max_slots,
                    revision: inv.revision,
                    changed_slots: vec![(slot, updated)],
                }])
            }
            InventoryTx::RemoveItem {
                container_id,
                slot,
                count,
            } => {
                if count == 0 {
                    return Err("invalid remove count");
                }
                let inv = self
                    .inventories
                    .get_mut(&container_id)
                    .ok_or("container not found")?;
                // Removing/destroying items from a container requires either server privilege
                // or container ownership (prevents unprivileged clients from grief-deleting items
                // out of shared world containers; clients use MoveItem for shared chests).
                if !is_privileged && inv.owner_client != caller_client_id {
                    return Err("permission denied: RemoveItem requires container ownership or server authority");
                }
                let cur = inv.slots.get(&slot).copied().ok_or("slot empty")?;
                if cur.count < count {
                    return Err("insufficient quantity");
                }
                let next_stack = if cur.count == count {
                    inv.slots.remove(&slot);
                    None
                } else {
                    let updated = ItemStack {
                        count: cur.count - count,
                        ..cur
                    };
                    inv.slots.insert(slot, updated);
                    Some(updated)
                };
                inv.revision = inv.revision.wrapping_add(1);
                Ok(vec![InventoryDelta {
                    container_id: inv.container_id,
                    owner_client: inv.owner_client,
                    private: inv.private,
                    max_slots: inv.max_slots,
                    revision: inv.revision,
                    changed_slots: vec![(slot, next_stack)],
                }])
            }
            InventoryTx::MoveItem {
                src_container,
                src_slot,
                dst_container,
                dst_slot,
                count,
            } => {
                if count == 0 || count > MAX_ITEM_STACK {
                    return Err("invalid move count");
                }
                if src_container == dst_container && src_slot == dst_slot {
                    return Err("source and destination slots identical");
                }
                // Validate both containers before mutating either (atomic).
                let src_stack = {
                    let src = self
                        .inventories
                        .get(&src_container)
                        .ok_or("source container not found")?;
                    if src.private && src.owner_client != caller_client_id && !is_privileged {
                        return Err("permission denied on source container");
                    }
                    let s = src.slots.get(&src_slot).copied().ok_or("source slot empty")?;
                    if s.count < count {
                        return Err("insufficient source quantity");
                    }
                    s
                };
                {
                    let dst = self
                        .inventories
                        .get(&dst_container)
                        .ok_or("destination container not found")?;
                    if dst.private && dst.owner_client != caller_client_id && !is_privileged {
                        return Err("permission denied on destination container");
                    }
                    if dst_slot >= dst.max_slots {
                        return Err("destination slot out of bounds");
                    }
                    if let Some(existing) = dst.slots.get(&dst_slot) {
                        if existing.item_def_id != src_stack.item_def_id {
                            return Err("destination slot holds different item");
                        }
                        if existing.count.saturating_add(count) > MAX_ITEM_STACK {
                            return Err("destination stack limit exceeded");
                        }
                    }
                }

                // Commit atomically.
                let mut deltas = Vec::with_capacity(2);
                if src_container == dst_container {
                    let inv = self.inventories.get_mut(&src_container).unwrap();
                    let next_src = if src_stack.count == count {
                        inv.slots.remove(&src_slot);
                        None
                    } else {
                        let s = ItemStack {
                            count: src_stack.count - count,
                            ..src_stack
                        };
                        inv.slots.insert(src_slot, s);
                        Some(s)
                    };
                    let next_dst = if let Some(d) = inv.slots.get_mut(&dst_slot) {
                        d.count += count;
                        *d
                    } else {
                        let s = ItemStack { count, ..src_stack };
                        inv.slots.insert(dst_slot, s);
                        s
                    };
                    inv.revision = inv.revision.wrapping_add(1);
                    deltas.push(InventoryDelta {
                        container_id: inv.container_id,
                        owner_client: inv.owner_client,
                        private: inv.private,
                        max_slots: inv.max_slots,
                        revision: inv.revision,
                        changed_slots: vec![(src_slot, next_src), (dst_slot, Some(next_dst))],
                    });
                } else {
                    let src = self.inventories.get_mut(&src_container).unwrap();
                    let next_src = if src_stack.count == count {
                        src.slots.remove(&src_slot);
                        None
                    } else {
                        let s = ItemStack {
                            count: src_stack.count - count,
                            ..src_stack
                        };
                        src.slots.insert(src_slot, s);
                        Some(s)
                    };
                    src.revision = src.revision.wrapping_add(1);
                    deltas.push(InventoryDelta {
                        container_id: src.container_id,
                        owner_client: src.owner_client,
                        private: src.private,
                        max_slots: src.max_slots,
                        revision: src.revision,
                        changed_slots: vec![(src_slot, next_src)],
                    });

                    let dst = self.inventories.get_mut(&dst_container).unwrap();
                    let next_dst = if let Some(d) = dst.slots.get_mut(&dst_slot) {
                        d.count += count;
                        *d
                    } else {
                        let s = ItemStack { count, ..src_stack };
                        dst.slots.insert(dst_slot, s);
                        s
                    };
                    dst.revision = dst.revision.wrapping_add(1);
                    deltas.push(InventoryDelta {
                        container_id: dst.container_id,
                        owner_client: dst.owner_client,
                        private: dst.private,
                        max_slots: dst.max_slots,
                        revision: dst.revision,
                        changed_slots: vec![(dst_slot, Some(next_dst))],
                    });
                }
                Ok(deltas)
            }
        }
    }

    /// Apply a replicated [`InventoryDelta`] on a client.
    pub fn apply_inventory_delta(&mut self, delta: &InventoryDelta) {
        let inv = self
            .inventories
            .entry(delta.container_id)
            .or_insert_with(|| ReplicatedInventory {
                container_id: delta.container_id,
                owner_client: delta.owner_client,
                private: delta.private,
                max_slots: delta.max_slots,
                revision: 0,
                slots: BTreeMap::new(),
            });
        inv.owner_client = delta.owner_client;
        inv.private = delta.private;
        inv.max_slots = delta.max_slots;
        inv.revision = delta.revision;
        for &(slot, stack) in &delta.changed_slots {
            if let Some(s) = stack {
                inv.slots.insert(slot, s);
            } else {
                inv.slots.remove(&slot);
            }
        }
    }

    /// Apply a [`WorldObjectOp`] (upsert, destroy, or hp/flags patch).
    pub fn apply_world_object_op(&mut self, op: WorldObjectOp) {
        match op {
            WorldObjectOp::Upsert(rec) => {
                self.world_objects.insert(rec.object_id, rec);
            }
            WorldObjectOp::Destroy { object_id, .. } => {
                self.world_objects.remove(&object_id);
            }
            WorldObjectOp::PatchHpFlags {
                object_id,
                hp_q,
                flags,
                revision,
            } => {
                if let Some(rec) = self.world_objects.get_mut(&object_id) {
                    rec.hp_q = hp_q;
                    rec.flags = flags;
                    rec.revision = revision;
                }
            }
        }
    }

    /// Authoritative vehicle seat entry (enforces proximity reach check to prevent teleporting).
    pub fn enter_vehicle_seat(
        &mut self,
        entity_id: u32,
        vehicle_id: u32,
        seat_index: u8,
    ) -> Result<(), &'static str> {
        const MAX_VEHICLE_ENTER_DIST_M: f32 = 4.0;
        let actor = self.actors.get(&entity_id).ok_or("actor not found")?;
        if actor.vehicle_id != 0 {
            return Err("actor already in a vehicle");
        }
        let actor_pos = actor.pos_m();
        let v = self
            .vehicles
            .get_mut(&vehicle_id)
            .ok_or("vehicle not found")?;
        if (actor_pos - mm_to_meters(v.pos_mm)).length() > MAX_VEHICLE_ENTER_DIST_M {
            return Err("vehicle out of reach");
        }
        let idx = usize::from(seat_index);
        if idx >= v.seats.len() {
            return Err("seat index out of range");
        }
        if v.seats[idx] != 0 {
            return Err("seat already occupied");
        }
        v.seats[idx] = entity_id;
        v.revision = v.revision.wrapping_add(1);
        let seat_pos = v.seat_world_pos_mm(idx);
        if let Some(a) = self.actors.get_mut(&entity_id) {
            a.vehicle_id = vehicle_id;
            a.seat_index = seat_index;
            a.pos_mm = seat_pos;
            a.vel_mms = v.vel_mms;
            a.revision = a.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Authoritative vehicle seat exit.
    pub fn exit_vehicle_seat(&mut self, entity_id: u32) -> Option<(u32, u8)> {
        let (vid, seat_idx) = {
            let a = self.actors.get(&entity_id)?;
            if a.vehicle_id == 0 {
                return None;
            }
            (a.vehicle_id, a.seat_index)
        };
        if let Some(v) = self.vehicles.get_mut(&vid) {
            if let Some(slot) = v.seats.get_mut(usize::from(seat_idx)) {
                if *slot == entity_id {
                    *slot = 0;
                    v.revision = v.revision.wrapping_add(1);
                }
            }
        }
        if let Some(a) = self.actors.get_mut(&entity_id) {
            a.vehicle_id = 0;
            a.seat_index = 0;
            a.pos_mm[0] = a.pos_mm[0].wrapping_add(1500);
            a.revision = a.revision.wrapping_add(1);
        }
        Some((vid, seat_idx))
    }

    /// Sync all seated passengers' positions to their vehicles' current transforms.
    pub fn sync_vehicle_passengers(&mut self) {
        let updates: Vec<(u32, [i32; 3], [i32; 3], i16)> = self
            .vehicles
            .values()
            .flat_map(|v| {
                v.seats.iter().enumerate().filter_map(move |(idx, &eid)| {
                    if eid != 0 {
                        Some((eid, v.seat_world_pos_mm(idx), v.vel_mms, v.yaw_mrad))
                    } else {
                        None
                    }
                })
            })
            .collect();
        for (eid, pos_mm, vel_mms, yaw_mrad) in updates {
            if let Some(a) = self.actors.get_mut(&eid) {
                a.pos_mm = pos_mm;
                a.vel_mms = vel_mms;
                a.yaw_mrad = yaw_mrad;
            }
        }
    }

    /// Step all AI entities deterministically on the authoritative server tick.
    pub fn step_ai(&mut self, dt_s: f32) {
        let player_positions: Vec<(u32, Vec3)> = self
            .actors
            .values()
            .filter(|a| a.kind == ActorKind::Player)
            .map(|a| (a.entity_id, a.pos_m()))
            .collect();

        for ai in self.ai_entities.values_mut() {
            if ai.state == 5 || ai.hp_tenths == 0 {
                ai.state = 5;
                ai.vel_mms = [0; 3];
                continue;
            }
            let pos = mm_to_meters(ai.pos_mm);
            let nearest = player_positions
                .iter()
                .map(|&(pid, ppos)| (pid, ppos, (ppos - pos).length()))
                .min_by(|a, b| a.2.total_cmp(&b.2));

            let (desired_vel, next_state, target_id, alertness) = match nearest {
                Some((pid, _ppos, dist)) if dist <= 3.0 => (Vec3::ZERO, 4u8, pid, 255u8),
                Some((pid, ppos, dist)) if dist <= 25.0 => {
                    let dir = (ppos - pos).normalize_or_zero();
                    (Vec3::new(dir.x, 0.0, dir.z) * 3.5, 3u8, pid, 220u8)
                }
                _ => {
                    let phase = (ai.revision as f32) * 0.05 + (ai.ai_id as f32);
                    let dir = Vec3::new(phase.cos(), 0.0, phase.sin());
                    (dir * 1.2, 1u8, 0u32, 30u8)
                }
            };
            let next_pos = pos + desired_vel * dt_s;
            ai.pos_mm = meters_to_mm(next_pos);
            ai.vel_mms = meters_to_mm(desired_vel);
            if desired_vel.length_squared() > 1e-4 {
                let yaw = desired_vel.x.atan2(desired_vel.z).rem_euclid(std::f32::consts::TAU);
                ai.yaw_mrad = (yaw * 1000.0).round().clamp(0.0, 6283.0) as i16;
            }
            ai.state = next_state;
            ai.target_entity_id = target_id;
            ai.alertness_q = alertness;
            ai.revision = ai.revision.wrapping_add(1);
        }
    }

    /// Encode full replicated state for `for_client_id` (excluding other clients' private
    /// containers and owner-only custom components), then compress with columnar delta + LZ4.
    /// Returns `(raw_len, compressed_bytes)`.
    pub fn encode_compressed_snapshot(&self, for_client_id: u32) -> (usize, Vec<u8>) {
        let mut raw = Vec::with_capacity(1024 + self.world_objects.len() * 16);
        raw.extend_from_slice(&self.world_seed.to_le_bytes());

        // Actors
        write_varint_u64(&mut raw, self.actors.len() as u64);
        for a in self.actors.values() {
            write_actor(&mut raw, a);
        }

        // Inventories (respecting privacy)
        let visible_invs: Vec<&ReplicatedInventory> = self
            .inventories
            .values()
            .filter(|inv| !inv.private || inv.owner_client == for_client_id || for_client_id == 0)
            .collect();
        write_varint_u64(&mut raw, visible_invs.len() as u64);
        for inv in visible_invs {
            raw.extend_from_slice(&inv.container_id.to_le_bytes());
            raw.extend_from_slice(&inv.owner_client.to_le_bytes());
            raw.push(u8::from(inv.private));
            raw.extend_from_slice(&inv.max_slots.to_le_bytes());
            raw.extend_from_slice(&inv.revision.to_le_bytes());
            write_varint_u64(&mut raw, inv.slots.len() as u64);
            for (&slot, stack) in &inv.slots {
                raw.extend_from_slice(&slot.to_le_bytes());
                raw.extend_from_slice(&stack.item_def_id.to_le_bytes());
                raw.extend_from_slice(&stack.count.to_le_bytes());
                raw.extend_from_slice(&stack.durability_q.to_le_bytes());
            }
        }

        // Static world objects (columnar delta-coded)
        let obj_bytes = encode_world_objects_columnar(&self.world_objects);
        raw.extend_from_slice(&obj_bytes);

        // World flags
        write_varint_u64(&mut raw, self.world_flags.flags.len() as u64);
        for (k, v) in &self.world_flags.flags {
            write_str(&mut raw, k);
            write_flag_value(&mut raw, v);
        }
        // Quests
        write_varint_u64(&mut raw, self.world_flags.quests.len() as u64);
        for (k, q) in &self.world_flags.quests {
            write_str(&mut raw, k);
            raw.extend_from_slice(&q.stage.to_le_bytes());
            raw.push(q.status);
            raw.extend_from_slice(&q.progress.to_le_bytes());
            raw.extend_from_slice(&q.target.to_le_bytes());
        }

        // Weather & clock
        write_weather(&mut raw, &self.weather);

        // Vehicles
        write_varint_u64(&mut raw, self.vehicles.len() as u64);
        for v in self.vehicles.values() {
            write_vehicle(&mut raw, v);
        }

        // AI entities
        write_varint_u64(&mut raw, self.ai_entities.len() as u64);
        for ai in self.ai_entities.values() {
            write_ai(&mut raw, ai);
        }

        // Custom components (respecting owner_only)
        let visible_custom: Vec<&CustomComponentEntry> = self
            .custom_components
            .values()
            .filter(|c| {
                let owner_only = self
                    .schema
                    .get(c.type_id)
                    .is_some_and(|def| def.owner_only);
                !owner_only || c.owner_client == for_client_id || for_client_id == 0
            })
            .collect();
        write_varint_u64(&mut raw, visible_custom.len() as u64);
        for c in visible_custom {
            raw.extend_from_slice(&c.entity_id.to_le_bytes());
            raw.extend_from_slice(&c.type_id.to_le_bytes());
            raw.extend_from_slice(&c.owner_client.to_le_bytes());
            raw.extend_from_slice(&c.revision.to_le_bytes());
            write_varint_u64(&mut raw, c.payload.len() as u64);
            raw.extend_from_slice(&c.payload);
        }

        let raw_len = raw.len();
        let compressed = lz4_compress(&raw);
        (raw_len, compressed)
    }

    /// Decode a compressed snapshot into a [`ReplicatedWorldState`].
    pub fn decode_compressed_snapshot(compressed: &[u8]) -> Result<Self, &'static str> {
        let raw = lz4_decompress(compressed, 32 * 1024 * 1024)?;
        let mut pos = 0usize;
        let world_seed = read_u64(&raw, &mut pos)?;

        let actor_count = read_varint_u64(&raw, &mut pos)? as usize;
        if actor_count > 65_536 {
            return Err("excessive actor count");
        }
        let mut actors = BTreeMap::new();
        for _ in 0..actor_count {
            let a = read_actor(&raw, &mut pos)?;
            actors.insert(a.entity_id, a);
        }

        let inv_count = read_varint_u64(&raw, &mut pos)? as usize;
        if inv_count > 65_536 {
            return Err("excessive inventory count");
        }
        let mut inventories = BTreeMap::new();
        for _ in 0..inv_count {
            let container_id = read_u32(&raw, &mut pos)?;
            let owner_client = read_u32(&raw, &mut pos)?;
            let private = read_u8(&raw, &mut pos)? != 0;
            let max_slots = read_u16(&raw, &mut pos)?;
            let revision = read_u32(&raw, &mut pos)?;
            let slot_count = read_varint_u64(&raw, &mut pos)? as usize;
            let mut slots = BTreeMap::new();
            for _ in 0..slot_count {
                let slot = read_u16(&raw, &mut pos)?;
                let item_def_id = read_u32(&raw, &mut pos)?;
                let count = read_u32(&raw, &mut pos)?;
                let durability_q = read_u16(&raw, &mut pos)?;
                slots.insert(
                    slot,
                    ItemStack {
                        item_def_id,
                        count,
                        durability_q,
                    },
                );
            }
            inventories.insert(
                container_id,
                ReplicatedInventory {
                    container_id,
                    owner_client,
                    private,
                    max_slots,
                    revision,
                    slots,
                },
            );
        }

        let world_objects = decode_world_objects_columnar(&raw, &mut pos)?;

        let flag_count = read_varint_u64(&raw, &mut pos)? as usize;
        let mut flags = BTreeMap::new();
        for _ in 0..flag_count {
            let k = read_str(&raw, &mut pos)?;
            let v = read_flag_value(&raw, &mut pos)?;
            flags.insert(k, v);
        }
        let quest_count = read_varint_u64(&raw, &mut pos)? as usize;
        let mut quests = BTreeMap::new();
        for _ in 0..quest_count {
            let k = read_str(&raw, &mut pos)?;
            let stage = read_u16(&raw, &mut pos)?;
            let status = read_u8(&raw, &mut pos)?;
            let progress = read_u32(&raw, &mut pos)?;
            let target = read_u32(&raw, &mut pos)?;
            quests.insert(
                k,
                QuestReplicaState {
                    stage,
                    status,
                    progress,
                    target,
                },
            );
        }

        let weather = read_weather(&raw, &mut pos)?;

        let veh_count = read_varint_u64(&raw, &mut pos)? as usize;
        let mut vehicles = BTreeMap::new();
        for _ in 0..veh_count {
            let v = read_vehicle(&raw, &mut pos)?;
            vehicles.insert(v.vehicle_id, v);
        }

        let ai_count = read_varint_u64(&raw, &mut pos)? as usize;
        let mut ai_entities = BTreeMap::new();
        for _ in 0..ai_count {
            let ai = read_ai(&raw, &mut pos)?;
            ai_entities.insert(ai.ai_id, ai);
        }

        let custom_count = read_varint_u64(&raw, &mut pos)? as usize;
        let mut custom_components = BTreeMap::new();
        for _ in 0..custom_count {
            let entity_id = read_u32(&raw, &mut pos)?;
            let type_id = read_u16(&raw, &mut pos)?;
            let owner_client = read_u32(&raw, &mut pos)?;
            let revision = read_u32(&raw, &mut pos)?;
            let plen = read_varint_u64(&raw, &mut pos)? as usize;
            if pos + plen > raw.len() {
                return Err("custom component payload EOF");
            }
            let payload = raw[pos..pos + plen].to_vec();
            pos += plen;
            custom_components.insert(
                (entity_id, type_id),
                CustomComponentEntry {
                    entity_id,
                    type_id,
                    owner_client,
                    revision,
                    payload,
                },
            );
        }

        Ok(Self {
            world_seed,
            schema: ReplicationSchema::default(),
            actors: actors.into_iter().collect(),
            inventories,
            world_objects: world_objects.into_iter().collect(),
            world_flags: WorldFlagsState { flags, quests },
            weather,
            vehicles: vehicles.into_iter().collect(),
            ai_entities: ai_entities.into_iter().collect(),
            custom_components,
            entities: TrackedMap::default(),
        })
    }

    /// Canonical SHA-256 hash of all shared world state (identical across server and all synced clients).
    pub fn world_hash(&self) -> [u8; 32] {
        self.hash_internal(None)
    }

    /// Hex-encoded canonical SHA-256 world hash.
    pub fn world_hash_hex(&self) -> String {
        self.world_hash()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Canonical SHA-256 hash including private containers owned by `client_id`.
    pub fn client_full_hash(&self, client_id: u32) -> [u8; 32] {
        self.hash_internal(Some(client_id))
    }

    fn hash_internal(&self, include_private_for: Option<u32>) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"AETHER_WORLD_HASH_V2");
        h.update(self.world_seed.to_le_bytes());

        // Actors
        h.update((self.actors.len() as u64).to_le_bytes());
        for a in self.actors.values() {
            h.update(a.entity_id.to_le_bytes());
            h.update(a.owner_client.to_le_bytes());
            h.update([a.kind as u8]);
            for v in a.pos_mm {
                h.update(v.to_le_bytes());
            }
            for v in a.vel_mms {
                h.update(v.to_le_bytes());
            }
            h.update(a.yaw_mrad.to_le_bytes());
            h.update(a.pitch_mrad.to_le_bytes());
            h.update(a.hp_tenths.to_le_bytes());
            h.update(a.max_hp_tenths.to_le_bytes());
            h.update([a.flags]);
            h.update(a.vehicle_id.to_le_bytes());
            h.update([a.seat_index]);
        }

        // Inventories (shared always; private only when requested for matching client)
        let invs: Vec<&ReplicatedInventory> = self
            .inventories
            .values()
            .filter(|inv| {
                !inv.private || include_private_for.is_some_and(|cid| cid == inv.owner_client)
            })
            .collect();
        h.update((invs.len() as u64).to_le_bytes());
        for inv in invs {
            h.update(inv.container_id.to_le_bytes());
            h.update(inv.owner_client.to_le_bytes());
            h.update([u8::from(inv.private)]);
            h.update(inv.max_slots.to_le_bytes());
            h.update((inv.slots.len() as u64).to_le_bytes());
            for (&slot, stack) in &inv.slots {
                h.update(slot.to_le_bytes());
                h.update(stack.item_def_id.to_le_bytes());
                h.update(stack.count.to_le_bytes());
                h.update(stack.durability_q.to_le_bytes());
            }
        }

        // World objects
        h.update((self.world_objects.len() as u64).to_le_bytes());
        for obj in self.world_objects.values() {
            h.update(obj.object_id.to_le_bytes());
            h.update(obj.sector_id.to_le_bytes());
            h.update(obj.kind_id.to_le_bytes());
            h.update([obj.tier, obj.flags]);
            for v in obj.pos_mm {
                h.update(v.to_le_bytes());
            }
            h.update(obj.rot_yaw_q.to_le_bytes());
            h.update(obj.hp_q.to_le_bytes());
            h.update(obj.owner_client.to_le_bytes());
        }

        // World flags & quests
        h.update((self.world_flags.flags.len() as u64).to_le_bytes());
        for (k, v) in &self.world_flags.flags {
            h.update((k.len() as u32).to_le_bytes());
            h.update(k.as_bytes());
            let mut tmp = Vec::new();
            write_flag_value(&mut tmp, v);
            h.update(&tmp);
        }
        h.update((self.world_flags.quests.len() as u64).to_le_bytes());
        for (k, q) in &self.world_flags.quests {
            h.update((k.len() as u32).to_le_bytes());
            h.update(k.as_bytes());
            h.update(q.stage.to_le_bytes());
            h.update([q.status]);
            h.update(q.progress.to_le_bytes());
            h.update(q.target.to_le_bytes());
        }

        // Weather & clock
        let mut wbuf = Vec::with_capacity(48);
        write_weather(&mut wbuf, &self.weather);
        h.update(&wbuf);

        // Vehicles
        h.update((self.vehicles.len() as u64).to_le_bytes());
        for v in self.vehicles.values() {
            h.update(v.vehicle_id.to_le_bytes());
            h.update(v.def_id.to_le_bytes());
            for p in v.pos_mm {
                h.update(p.to_le_bytes());
            }
            for vel in v.vel_mms {
                h.update(vel.to_le_bytes());
            }
            h.update(v.yaw_mrad.to_le_bytes());
            h.update(v.fuel_q.to_le_bytes());
            h.update(v.hp_q.to_le_bytes());
            h.update((v.seats.len() as u32).to_le_bytes());
            for &occ in &v.seats {
                h.update(occ.to_le_bytes());
            }
        }

        // AI entities
        h.update((self.ai_entities.len() as u64).to_le_bytes());
        for ai in self.ai_entities.values() {
            h.update(ai.ai_id.to_le_bytes());
            h.update(ai.archetype_id.to_le_bytes());
            for p in ai.pos_mm {
                h.update(p.to_le_bytes());
            }
            for vel in ai.vel_mms {
                h.update(vel.to_le_bytes());
            }
            h.update(ai.yaw_mrad.to_le_bytes());
            h.update(ai.hp_tenths.to_le_bytes());
            h.update([ai.state, ai.alertness_q]);
            h.update(ai.target_entity_id.to_le_bytes());
        }

        // Shared custom components
        let shared_custom: Vec<&CustomComponentEntry> = self
            .custom_components
            .values()
            .filter(|c| {
                let owner_only = self
                    .schema
                    .get(c.type_id)
                    .is_some_and(|def| def.owner_only);
                !owner_only || include_private_for.is_some_and(|cid| cid == c.owner_client)
            })
            .collect();
        h.update((shared_custom.len() as u64).to_le_bytes());
        for c in shared_custom {
            h.update(c.entity_id.to_le_bytes());
            h.update(c.type_id.to_le_bytes());
            h.update(c.owner_client.to_le_bytes());
            h.update((c.payload.len() as u32).to_le_bytes());
            h.update(&c.payload);
        }

        let digest = h.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    }
}

// ============================================================================
// 8. Iris-Style Relevancy & Priority Accumulator Scheduler
// ============================================================================

/// Candidate entity evaluated for replication to a specific client on a tick.
#[derive(Clone, Copy, Debug)]
pub struct ReplicationCandidate {
    pub entity_id: u32,
    pub pos_m: Vec3,
    pub owner_client: u32,
    pub owner_only: bool,
    pub relevancy_radius_m: f32,
    pub base_priority: f32,
    pub dirty: bool,
}

/// Per-client starvation-free priority accumulator and distance/owner relevancy filter.
#[derive(Clone, Debug, Default)]
pub struct RelevancyScheduler {
    accumulators: HashMap<u32, f32>,
}

impl RelevancyScheduler {
    pub fn select_for_tick(
        &mut self,
        client_id: u32,
        observer_pos: Vec3,
        candidates: &[ReplicationCandidate],
        max_count: usize,
    ) -> Vec<u32> {
        let mut scored: Vec<(u32, f32)> = Vec::with_capacity(candidates.len());
        for c in candidates {
            if c.owner_only && c.owner_client != client_id {
                continue;
            }
            let dist = (c.pos_m - observer_pos).length();
            if c.owner_client != client_id && dist > c.relevancy_radius_m {
                continue;
            }
            let dist_factor = if c.owner_client == client_id {
                4.0
            } else {
                (1.0 - (dist / c.relevancy_radius_m.max(1.0))).clamp(0.15, 1.0)
            };
            let dirty_boost = if c.dirty { 2.0 } else { 0.25 };
            let entry = self.accumulators.entry(c.entity_id).or_insert(0.0);
            *entry += c.base_priority * dist_factor * dirty_boost;
            if c.dirty || *entry >= 1.0 {
                scored.push((c.entity_id, *entry));
            }
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let take = scored.len().min(max_count);
        let mut selected = Vec::with_capacity(take);
        for &(eid, _) in &scored[..take] {
            self.accumulators.insert(eid, 0.0);
            selected.push(eid);
        }
        selected
    }
}

// ============================================================================
// 9. Lag Compensation History (Up to 200 ms Rewind)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct HitboxSnapshot {
    pub entity_id: u32,
    pub center_m: Vec3,
    pub radius_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LagCompHit {
    pub target_id: u32,
    pub hit_pos_m: Vec3,
    pub distance_m: f32,
    pub rewound_ms: f32,
    pub target_pos_then_m: Vec3,
}

/// Ring buffer of authoritative hitbox snapshots supporting interpolated rewind up to 200 ms.
#[derive(Clone, Debug)]
pub struct LagCompHistory {
    frames: VecDeque<(u32, u64, Vec<HitboxSnapshot>)>,
    max_frames: usize,
}

impl Default for LagCompHistory {
    fn default() -> Self {
        Self::new(32)
    }
}

impl LagCompHistory {
    pub fn new(max_frames: usize) -> Self {
        Self {
            frames: VecDeque::with_capacity(max_frames),
            max_frames: max_frames.max(4),
        }
    }

    pub fn record(&mut self, server_tick: u32, time_ms: u64, world: &ReplicatedWorldState) {
        let mut snaps = Vec::with_capacity(world.actors.len() + world.ai_entities.len());
        for a in world.actors.values() {
            snaps.push(HitboxSnapshot {
                entity_id: a.entity_id,
                center_m: a.pos_m() + Vec3::new(0.0, 0.9, 0.0),
                radius_m: 0.65,
            });
        }
        for ai in world.ai_entities.values() {
            if ai.state != 5 {
                snaps.push(HitboxSnapshot {
                    entity_id: ai.ai_id,
                    center_m: mm_to_meters(ai.pos_mm) + Vec3::new(0.0, 0.85, 0.0),
                    radius_m: 0.70,
                });
            }
        }
        if self.frames.len() >= self.max_frames {
            self.frames.pop_front();
        }
        self.frames.push_back((server_tick, time_ms, snaps));
    }

    /// Rewind world hitboxes by `requested_rewind_ms` (clamped to `[0, 200]` ms) and raycast.
    pub fn raycast_rewound(
        &self,
        shooter_entity_id: u32,
        origin_m: Vec3,
        dir: Vec3,
        max_range_m: f32,
        current_time_ms: u64,
        requested_rewind_ms: f32,
    ) -> Option<LagCompHit> {
        let dir_norm = dir.try_normalize()?;
        let clamped_rewind_ms = requested_rewind_ms.clamp(0.0, MAX_LAG_COMP_REWIND_MS);
        let target_time_ms = current_time_ms.saturating_sub(clamped_rewind_ms.round() as u64);

        if self.frames.is_empty() {
            return None;
        }
        // Find bracketing frames around target_time_ms.
        let mut older = &self.frames[0];
        let mut newer = self.frames.back().unwrap();
        for frame in &self.frames {
            if frame.1 <= target_time_ms {
                older = frame;
            }
            if frame.1 >= target_time_ms {
                newer = frame;
                break;
            }
        }

        let alpha = if newer.1 > older.1 {
            ((target_time_ms.saturating_sub(older.1)) as f32 / (newer.1 - older.1) as f32)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };

        let newer_map: HashMap<u32, HitboxSnapshot> =
            newer.2.iter().map(|s| (s.entity_id, *s)).collect();

        let mut best: Option<LagCompHit> = None;
        for snap_a in &older.2 {
            if snap_a.entity_id == shooter_entity_id {
                continue;
            }
            let center = if let Some(snap_b) = newer_map.get(&snap_a.entity_id) {
                snap_a.center_m.lerp(snap_b.center_m, alpha)
            } else {
                snap_a.center_m
            };
            if let Some(t) = ray_sphere_hit(origin_m, dir_norm, center, snap_a.radius_m) {
                if t >= 0.0 && t <= max_range_m && best.is_none_or(|b| t < b.distance_m) {
                    best = Some(LagCompHit {
                        target_id: snap_a.entity_id,
                        hit_pos_m: origin_m + dir_norm * t,
                        distance_m: t,
                        rewound_ms: clamped_rewind_ms,
                        target_pos_then_m: center,
                    });
                }
            }
        }
        best
    }
}

fn ray_sphere_hit(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let oc = origin - center;
    let b = oc.dot(dir);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let t0 = -b - sqrt_d;
    if t0 >= 0.0 {
        Some(t0)
    } else {
        let t1 = -b + sqrt_d;
        if t1 >= 0.0 {
            Some(t1)
        } else {
            None
        }
    }
}

// ============================================================================
// 10. Reliable RPCs & Authoritative Server Events
// ============================================================================

/// Reliable client-to-server RPC request (authority-checked by server).
#[derive(Clone, Debug, PartialEq)]
pub enum ClientRpc {
    PlaceWorldObject(WorldObjectRecord),
    DestroyWorldObject { object_id: u64 },
    DamageWorldObject { object_id: u64, damage_q: u16 },
    InventoryTransaction(InventoryTx),
    SetWorldFlag { key: String, value: FlagValue },
    UpdateQuest { quest_id: String, state: QuestReplicaState },
    SetWeather { preset_id: u8, rain_q: u16, fog_q: u16, wind_speed_cms: u16, weather_seed: u64 },
    EnterVehicle { vehicle_id: u32, seat_index: u8 },
    ExitVehicle,
    VehicleDrive { vehicle_id: u32, throttle: f32, steer: f32 },
    WeaponFire { origin_m: [f32; 3], dir: [f32; 3], max_range_m: f32, claimed_rewind_ms: f32 },
    SetCustomComponent { entity_id: u32, type_id: u16, payload: Vec<u8> },
}

/// Reliable server-to-client authoritative event.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    RpcAck { rpc_id: u32, accepted: bool, reason: String },
    WorldObjectBatch { server_tick: u32, ops: Vec<WorldObjectOp> },
    InventoryDelta { server_tick: u32, delta: InventoryDelta },
    WorldFlagSet { server_tick: u32, key: String, value: FlagValue },
    QuestUpdated { server_tick: u32, quest_id: String, state: QuestReplicaState },
    WeatherClockUpdate { server_tick: u32, state: ReplicatedWeatherClock },
    VehicleState { server_tick: u32, vehicle: ReplicatedVehicle },
    AiBatch { server_tick: u32, entities: Vec<ReplicatedAi> },
    ActorSpawn { server_tick: u32, actor: ReplicatedActor },
    ActorDespawn { server_tick: u32, entity_ids: Vec<u32> },
    HitConfirmed { server_tick: u32, shooter_id: u32, target_id: u32, rewound_ms: f32, damage_tenths: u16 },
    CustomComponentUpdate { server_tick: u32, entry: CustomComponentEntry },
}

// ============================================================================
// Binary Wire Helpers (Internal + Shared with etas_session)
// ============================================================================

fn read_u8(buf: &[u8], pos: &mut usize) -> Result<u8, &'static str> {
    let b = *buf.get(*pos).ok_or("EOF u8")?;
    *pos += 1;
    Ok(b)
}

fn read_u16(buf: &[u8], pos: &mut usize) -> Result<u16, &'static str> {
    let s = buf.get(*pos..*pos + 2).ok_or("EOF u16")?;
    *pos += 2;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_i16(buf: &[u8], pos: &mut usize) -> Result<i16, &'static str> {
    let s = buf.get(*pos..*pos + 2).ok_or("EOF i16")?;
    *pos += 2;
    Ok(i16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(buf: &[u8], pos: &mut usize) -> Result<u32, &'static str> {
    let s = buf.get(*pos..*pos + 4).ok_or("EOF u32")?;
    *pos += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i32(buf: &[u8], pos: &mut usize) -> Result<i32, &'static str> {
    let s = buf.get(*pos..*pos + 4).ok_or("EOF i32")?;
    *pos += 4;
    Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(buf: &[u8], pos: &mut usize) -> Result<u64, &'static str> {
    let s = buf.get(*pos..*pos + 8).ok_or("EOF u64")?;
    *pos += 8;
    Ok(u64::from_le_bytes(s.try_into().unwrap()))
}

fn read_i64(buf: &[u8], pos: &mut usize) -> Result<i64, &'static str> {
    let s = buf.get(*pos..*pos + 8).ok_or("EOF i64")?;
    *pos += 8;
    Ok(i64::from_le_bytes(s.try_into().unwrap()))
}

fn read_f32_finite(buf: &[u8], pos: &mut usize) -> Result<f32, &'static str> {
    let v = f32::from_le_bytes(read_u32(buf, pos)?.to_le_bytes());
    if !v.is_finite() {
        return Err("non-finite float");
    }
    Ok(v)
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let len = b.len().min(256);
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&b[..len]);
}

fn read_str(buf: &[u8], pos: &mut usize) -> Result<String, &'static str> {
    let len = usize::from(read_u16(buf, pos)?);
    if len > 256 || *pos + len > buf.len() {
        return Err("invalid string length");
    }
    let s = std::str::from_utf8(&buf[*pos..*pos + len])
        .map_err(|_| "invalid utf-8")?
        .to_string();
    *pos += len;
    Ok(s)
}

pub fn write_actor(out: &mut Vec<u8>, a: &ReplicatedActor) {
    out.extend_from_slice(&a.entity_id.to_le_bytes());
    out.extend_from_slice(&a.owner_client.to_le_bytes());
    out.push(a.kind as u8);
    for v in a.pos_mm {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in a.vel_mms {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&a.yaw_mrad.to_le_bytes());
    out.extend_from_slice(&a.pitch_mrad.to_le_bytes());
    out.extend_from_slice(&a.hp_tenths.to_le_bytes());
    out.extend_from_slice(&a.max_hp_tenths.to_le_bytes());
    out.push(a.flags);
    out.extend_from_slice(&a.vehicle_id.to_le_bytes());
    out.push(a.seat_index);
    out.extend_from_slice(&a.revision.to_le_bytes());
}

pub fn read_actor(buf: &[u8], pos: &mut usize) -> Result<ReplicatedActor, &'static str> {
    let entity_id = read_u32(buf, pos)?;
    let owner_client = read_u32(buf, pos)?;
    let kind = ActorKind::from_u8(read_u8(buf, pos)?).ok_or("invalid ActorKind")?;
    let pos_mm = [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?];
    let vel_mms = [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?];
    let yaw_mrad = read_i16(buf, pos)?;
    let pitch_mrad = read_i16(buf, pos)?;
    let hp_tenths = read_u16(buf, pos)?;
    let max_hp_tenths = read_u16(buf, pos)?;
    let flags = read_u8(buf, pos)?;
    let vehicle_id = read_u32(buf, pos)?;
    let seat_index = read_u8(buf, pos)?;
    let revision = read_u32(buf, pos)?;
    Ok(ReplicatedActor {
        entity_id,
        owner_client,
        kind,
        pos_mm,
        vel_mms,
        yaw_mrad,
        pitch_mrad,
        hp_tenths,
        max_hp_tenths,
        flags,
        vehicle_id,
        seat_index,
        revision,
    })
}

fn write_flag_value(out: &mut Vec<u8>, v: &FlagValue) {
    match v {
        FlagValue::Bool(b) => {
            out.push(0);
            out.push(u8::from(*b));
        }
        FlagValue::Int(i) => {
            out.push(1);
            out.extend_from_slice(&i.to_le_bytes());
        }
        FlagValue::FloatMillies(m) => {
            out.push(2);
            out.extend_from_slice(&m.to_le_bytes());
        }
        FlagValue::Text(s) => {
            out.push(3);
            write_str(out, s);
        }
    }
}

fn read_flag_value(buf: &[u8], pos: &mut usize) -> Result<FlagValue, &'static str> {
    match read_u8(buf, pos)? {
        0 => Ok(FlagValue::Bool(read_u8(buf, pos)? != 0)),
        1 => Ok(FlagValue::Int(read_i64(buf, pos)?)),
        2 => Ok(FlagValue::FloatMillies(read_i64(buf, pos)?)),
        3 => Ok(FlagValue::Text(read_str(buf, pos)?)),
        _ => Err("unknown FlagValue tag"),
    }
}

pub fn write_weather(out: &mut Vec<u8>, w: &ReplicatedWeatherClock) {
    out.extend_from_slice(&w.world_time_ms.to_le_bytes());
    out.extend_from_slice(&w.day_length_s.to_le_bytes());
    out.push(w.preset_id);
    out.push(w.target_preset_id);
    out.extend_from_slice(&w.transition_q.to_le_bytes());
    out.extend_from_slice(&w.wind_dir_mrad.to_le_bytes());
    out.extend_from_slice(&w.wind_speed_cms.to_le_bytes());
    out.extend_from_slice(&w.rain_q.to_le_bytes());
    out.extend_from_slice(&w.fog_q.to_le_bytes());
    out.extend_from_slice(&w.temp_tenths_c.to_le_bytes());
    out.extend_from_slice(&w.weather_seed.to_le_bytes());
    out.extend_from_slice(&w.revision.to_le_bytes());
}

pub fn read_weather(buf: &[u8], pos: &mut usize) -> Result<ReplicatedWeatherClock, &'static str> {
    Ok(ReplicatedWeatherClock {
        world_time_ms: read_u64(buf, pos)?,
        day_length_s: read_u32(buf, pos)?,
        preset_id: read_u8(buf, pos)?,
        target_preset_id: read_u8(buf, pos)?,
        transition_q: read_u16(buf, pos)?,
        wind_dir_mrad: read_i16(buf, pos)?,
        wind_speed_cms: read_u16(buf, pos)?,
        rain_q: read_u16(buf, pos)?,
        fog_q: read_u16(buf, pos)?,
        temp_tenths_c: read_i16(buf, pos)?,
        weather_seed: read_u64(buf, pos)?,
        revision: read_u32(buf, pos)?,
    })
}

pub fn write_vehicle(out: &mut Vec<u8>, v: &ReplicatedVehicle) {
    out.extend_from_slice(&v.vehicle_id.to_le_bytes());
    out.extend_from_slice(&v.def_id.to_le_bytes());
    for p in v.pos_mm {
        out.extend_from_slice(&p.to_le_bytes());
    }
    for vel in v.vel_mms {
        out.extend_from_slice(&vel.to_le_bytes());
    }
    out.extend_from_slice(&v.yaw_mrad.to_le_bytes());
    out.extend_from_slice(&v.throttle_q.to_le_bytes());
    out.extend_from_slice(&v.steer_q.to_le_bytes());
    out.extend_from_slice(&v.fuel_q.to_le_bytes());
    out.extend_from_slice(&v.hp_q.to_le_bytes());
    let sc = v.seats.len().min(16);
    out.push(sc as u8);
    for &occ in &v.seats[..sc] {
        out.extend_from_slice(&occ.to_le_bytes());
    }
    for i in 0..sc {
        let off = v.seat_offsets_mm.get(i).copied().unwrap_or([0, 700, 0]);
        for c in off {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out.extend_from_slice(&v.revision.to_le_bytes());
}

pub fn read_vehicle(buf: &[u8], pos: &mut usize) -> Result<ReplicatedVehicle, &'static str> {
    let vehicle_id = read_u32(buf, pos)?;
    let def_id = read_u16(buf, pos)?;
    let pos_mm = [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?];
    let vel_mms = [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?];
    let yaw_mrad = read_i16(buf, pos)?;
    let throttle_q = read_i16(buf, pos)?;
    let steer_q = read_i16(buf, pos)?;
    let fuel_q = read_u16(buf, pos)?;
    let hp_q = read_u16(buf, pos)?;
    let sc = usize::from(read_u8(buf, pos)?);
    if sc > 16 {
        return Err("excessive vehicle seats");
    }
    let mut seats = Vec::with_capacity(sc);
    for _ in 0..sc {
        seats.push(read_u32(buf, pos)?);
    }
    let mut seat_offsets_mm = Vec::with_capacity(sc);
    for _ in 0..sc {
        seat_offsets_mm.push([read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?]);
    }
    let revision = read_u32(buf, pos)?;
    Ok(ReplicatedVehicle {
        vehicle_id,
        def_id,
        pos_mm,
        vel_mms,
        yaw_mrad,
        throttle_q,
        steer_q,
        fuel_q,
        hp_q,
        seats,
        seat_offsets_mm,
        revision,
    })
}

pub fn write_ai(out: &mut Vec<u8>, ai: &ReplicatedAi) {
    out.extend_from_slice(&ai.ai_id.to_le_bytes());
    out.extend_from_slice(&ai.archetype_id.to_le_bytes());
    for p in ai.pos_mm {
        out.extend_from_slice(&p.to_le_bytes());
    }
    for vel in ai.vel_mms {
        out.extend_from_slice(&vel.to_le_bytes());
    }
    out.extend_from_slice(&ai.yaw_mrad.to_le_bytes());
    out.extend_from_slice(&ai.hp_tenths.to_le_bytes());
    out.push(ai.state);
    out.extend_from_slice(&ai.target_entity_id.to_le_bytes());
    out.push(ai.alertness_q);
    out.extend_from_slice(&ai.revision.to_le_bytes());
}

pub fn read_ai(buf: &[u8], pos: &mut usize) -> Result<ReplicatedAi, &'static str> {
    Ok(ReplicatedAi {
        ai_id: read_u32(buf, pos)?,
        archetype_id: read_u16(buf, pos)?,
        pos_mm: [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?],
        vel_mms: [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?],
        yaw_mrad: read_i16(buf, pos)?,
        hp_tenths: read_u16(buf, pos)?,
        state: read_u8(buf, pos)?,
        target_entity_id: read_u32(buf, pos)?,
        alertness_q: read_u8(buf, pos)?,
        revision: read_u32(buf, pos)?,
    })
}

fn write_world_obj_record(out: &mut Vec<u8>, r: &WorldObjectRecord) {
    out.extend_from_slice(&r.object_id.to_le_bytes());
    out.extend_from_slice(&r.sector_id.to_le_bytes());
    out.extend_from_slice(&r.kind_id.to_le_bytes());
    out.push(r.tier);
    out.push(r.flags);
    for p in r.pos_mm {
        out.extend_from_slice(&p.to_le_bytes());
    }
    out.extend_from_slice(&r.rot_yaw_q.to_le_bytes());
    out.extend_from_slice(&r.hp_q.to_le_bytes());
    out.extend_from_slice(&r.owner_client.to_le_bytes());
    out.extend_from_slice(&r.revision.to_le_bytes());
}

fn read_world_obj_record(buf: &[u8], pos: &mut usize) -> Result<WorldObjectRecord, &'static str> {
    Ok(WorldObjectRecord {
        object_id: read_u64(buf, pos)?,
        sector_id: read_u16(buf, pos)?,
        kind_id: read_u16(buf, pos)?,
        tier: read_u8(buf, pos)?,
        flags: read_u8(buf, pos)?,
        pos_mm: [read_i32(buf, pos)?, read_i32(buf, pos)?, read_i32(buf, pos)?],
        rot_yaw_q: read_u16(buf, pos)?,
        hp_q: read_u16(buf, pos)?,
        owner_client: read_u32(buf, pos)?,
        revision: read_u32(buf, pos)?,
    })
}

impl ClientRpc {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        match self {
            Self::PlaceWorldObject(rec) => {
                out.push(1);
                write_world_obj_record(&mut out, rec);
            }
            Self::DestroyWorldObject { object_id } => {
                out.push(2);
                out.extend_from_slice(&object_id.to_le_bytes());
            }
            Self::DamageWorldObject { object_id, damage_q } => {
                out.push(3);
                out.extend_from_slice(&object_id.to_le_bytes());
                out.extend_from_slice(&damage_q.to_le_bytes());
            }
            Self::InventoryTransaction(tx) => {
                out.push(4);
                match tx {
                    InventoryTx::MoveItem {
                        src_container,
                        src_slot,
                        dst_container,
                        dst_slot,
                        count,
                    } => {
                        out.push(0);
                        out.extend_from_slice(&src_container.to_le_bytes());
                        out.extend_from_slice(&src_slot.to_le_bytes());
                        out.extend_from_slice(&dst_container.to_le_bytes());
                        out.extend_from_slice(&dst_slot.to_le_bytes());
                        out.extend_from_slice(&count.to_le_bytes());
                    }
                    InventoryTx::AddItem {
                        container_id,
                        slot,
                        item_def_id,
                        count,
                        durability_q,
                    } => {
                        out.push(1);
                        out.extend_from_slice(&container_id.to_le_bytes());
                        out.extend_from_slice(&slot.to_le_bytes());
                        out.extend_from_slice(&item_def_id.to_le_bytes());
                        out.extend_from_slice(&count.to_le_bytes());
                        out.extend_from_slice(&durability_q.to_le_bytes());
                    }
                    InventoryTx::RemoveItem {
                        container_id,
                        slot,
                        count,
                    } => {
                        out.push(2);
                        out.extend_from_slice(&container_id.to_le_bytes());
                        out.extend_from_slice(&slot.to_le_bytes());
                        out.extend_from_slice(&count.to_le_bytes());
                    }
                }
            }
            Self::SetWorldFlag { key, value } => {
                out.push(5);
                write_str(&mut out, key);
                write_flag_value(&mut out, value);
            }
            Self::UpdateQuest { quest_id, state } => {
                out.push(6);
                write_str(&mut out, quest_id);
                out.extend_from_slice(&state.stage.to_le_bytes());
                out.push(state.status);
                out.extend_from_slice(&state.progress.to_le_bytes());
                out.extend_from_slice(&state.target.to_le_bytes());
            }
            Self::SetWeather {
                preset_id,
                rain_q,
                fog_q,
                wind_speed_cms,
                weather_seed,
            } => {
                out.push(7);
                out.push(*preset_id);
                out.extend_from_slice(&rain_q.to_le_bytes());
                out.extend_from_slice(&fog_q.to_le_bytes());
                out.extend_from_slice(&wind_speed_cms.to_le_bytes());
                out.extend_from_slice(&weather_seed.to_le_bytes());
            }
            Self::EnterVehicle {
                vehicle_id,
                seat_index,
            } => {
                out.push(8);
                out.extend_from_slice(&vehicle_id.to_le_bytes());
                out.push(*seat_index);
            }
            Self::ExitVehicle => {
                out.push(9);
            }
            Self::VehicleDrive {
                vehicle_id,
                throttle,
                steer,
            } => {
                out.push(10);
                out.extend_from_slice(&vehicle_id.to_le_bytes());
                out.extend_from_slice(&throttle.to_le_bytes());
                out.extend_from_slice(&steer.to_le_bytes());
            }
            Self::WeaponFire {
                origin_m,
                dir,
                max_range_m,
                claimed_rewind_ms,
            } => {
                out.push(11);
                for v in origin_m {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                for v in dir {
                    out.extend_from_slice(&v.to_le_bytes());
                }
                out.extend_from_slice(&max_range_m.to_le_bytes());
                out.extend_from_slice(&claimed_rewind_ms.to_le_bytes());
            }
            Self::SetCustomComponent {
                entity_id,
                type_id,
                payload,
            } => {
                out.push(12);
                out.extend_from_slice(&entity_id.to_le_bytes());
                out.extend_from_slice(&type_id.to_le_bytes());
                let len = payload.len().min(512);
                out.extend_from_slice(&(len as u16).to_le_bytes());
                out.extend_from_slice(&payload[..len]);
            }
        }
        out
    }

    pub fn decode(buf: &[u8], pos: &mut usize) -> Result<Self, &'static str> {
        match read_u8(buf, pos)? {
            1 => Ok(Self::PlaceWorldObject(read_world_obj_record(buf, pos)?)),
            2 => Ok(Self::DestroyWorldObject {
                object_id: read_u64(buf, pos)?,
            }),
            3 => Ok(Self::DamageWorldObject {
                object_id: read_u64(buf, pos)?,
                damage_q: read_u16(buf, pos)?,
            }),
            4 => {
                let tx = match read_u8(buf, pos)? {
                    0 => InventoryTx::MoveItem {
                        src_container: read_u32(buf, pos)?,
                        src_slot: read_u16(buf, pos)?,
                        dst_container: read_u32(buf, pos)?,
                        dst_slot: read_u16(buf, pos)?,
                        count: read_u32(buf, pos)?,
                    },
                    1 => InventoryTx::AddItem {
                        container_id: read_u32(buf, pos)?,
                        slot: read_u16(buf, pos)?,
                        item_def_id: read_u32(buf, pos)?,
                        count: read_u32(buf, pos)?,
                        durability_q: read_u16(buf, pos)?,
                    },
                    2 => InventoryTx::RemoveItem {
                        container_id: read_u32(buf, pos)?,
                        slot: read_u16(buf, pos)?,
                        count: read_u32(buf, pos)?,
                    },
                    _ => return Err("unknown InventoryTx tag"),
                };
                Ok(Self::InventoryTransaction(tx))
            }
            5 => Ok(Self::SetWorldFlag {
                key: read_str(buf, pos)?,
                value: read_flag_value(buf, pos)?,
            }),
            6 => Ok(Self::UpdateQuest {
                quest_id: read_str(buf, pos)?,
                state: QuestReplicaState {
                    stage: read_u16(buf, pos)?,
                    status: read_u8(buf, pos)?,
                    progress: read_u32(buf, pos)?,
                    target: read_u32(buf, pos)?,
                },
            }),
            7 => Ok(Self::SetWeather {
                preset_id: read_u8(buf, pos)?,
                rain_q: read_u16(buf, pos)?,
                fog_q: read_u16(buf, pos)?,
                wind_speed_cms: read_u16(buf, pos)?,
                weather_seed: read_u64(buf, pos)?,
            }),
            8 => Ok(Self::EnterVehicle {
                vehicle_id: read_u32(buf, pos)?,
                seat_index: read_u8(buf, pos)?,
            }),
            9 => Ok(Self::ExitVehicle),
            10 => Ok(Self::VehicleDrive {
                vehicle_id: read_u32(buf, pos)?,
                throttle: read_f32_finite(buf, pos)?,
                steer: read_f32_finite(buf, pos)?,
            }),
            11 => Ok(Self::WeaponFire {
                origin_m: [
                    read_f32_finite(buf, pos)?,
                    read_f32_finite(buf, pos)?,
                    read_f32_finite(buf, pos)?,
                ],
                dir: [
                    read_f32_finite(buf, pos)?,
                    read_f32_finite(buf, pos)?,
                    read_f32_finite(buf, pos)?,
                ],
                max_range_m: read_f32_finite(buf, pos)?,
                claimed_rewind_ms: read_f32_finite(buf, pos)?,
            }),
            12 => {
                let entity_id = read_u32(buf, pos)?;
                let type_id = read_u16(buf, pos)?;
                let len = usize::from(read_u16(buf, pos)?);
                if len > 512 || *pos + len > buf.len() {
                    return Err("invalid custom component payload len");
                }
                let payload = buf[*pos..*pos + len].to_vec();
                *pos += len;
                Ok(Self::SetCustomComponent {
                    entity_id,
                    type_id,
                    payload,
                })
            }
            _ => Err("unknown ClientRpc tag"),
        }
    }
}

impl ServerEvent {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        match self {
            Self::RpcAck {
                rpc_id,
                accepted,
                reason,
            } => {
                out.push(1);
                out.extend_from_slice(&rpc_id.to_le_bytes());
                out.push(u8::from(*accepted));
                write_str(&mut out, reason);
            }
            Self::WorldObjectBatch { server_tick, ops } => {
                out.push(2);
                out.extend_from_slice(&server_tick.to_le_bytes());
                let count = ops.len().min(64);
                out.extend_from_slice(&(count as u16).to_le_bytes());
                for op in &ops[..count] {
                    match op {
                        WorldObjectOp::Upsert(rec) => {
                            out.push(0);
                            write_world_obj_record(&mut out, rec);
                        }
                        WorldObjectOp::Destroy {
                            object_id,
                            revision,
                        } => {
                            out.push(1);
                            out.extend_from_slice(&object_id.to_le_bytes());
                            out.extend_from_slice(&revision.to_le_bytes());
                        }
                        WorldObjectOp::PatchHpFlags {
                            object_id,
                            hp_q,
                            flags,
                            revision,
                        } => {
                            out.push(2);
                            out.extend_from_slice(&object_id.to_le_bytes());
                            out.extend_from_slice(&hp_q.to_le_bytes());
                            out.push(*flags);
                            out.extend_from_slice(&revision.to_le_bytes());
                        }
                    }
                }
            }
            Self::InventoryDelta { server_tick, delta } => {
                out.push(3);
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&delta.container_id.to_le_bytes());
                out.extend_from_slice(&delta.owner_client.to_le_bytes());
                out.push(u8::from(delta.private));
                out.extend_from_slice(&delta.max_slots.to_le_bytes());
                out.extend_from_slice(&delta.revision.to_le_bytes());
                let cnt = delta.changed_slots.len().min(64);
                out.extend_from_slice(&(cnt as u16).to_le_bytes());
                for &(slot, stack) in &delta.changed_slots[..cnt] {
                    out.extend_from_slice(&slot.to_le_bytes());
                    if let Some(s) = stack {
                        out.push(1);
                        out.extend_from_slice(&s.item_def_id.to_le_bytes());
                        out.extend_from_slice(&s.count.to_le_bytes());
                        out.extend_from_slice(&s.durability_q.to_le_bytes());
                    } else {
                        out.push(0);
                    }
                }
            }
            Self::WorldFlagSet {
                server_tick,
                key,
                value,
            } => {
                out.push(4);
                out.extend_from_slice(&server_tick.to_le_bytes());
                write_str(&mut out, key);
                write_flag_value(&mut out, value);
            }
            Self::QuestUpdated {
                server_tick,
                quest_id,
                state,
            } => {
                out.push(5);
                out.extend_from_slice(&server_tick.to_le_bytes());
                write_str(&mut out, quest_id);
                out.extend_from_slice(&state.stage.to_le_bytes());
                out.push(state.status);
                out.extend_from_slice(&state.progress.to_le_bytes());
                out.extend_from_slice(&state.target.to_le_bytes());
            }
            Self::WeatherClockUpdate { server_tick, state } => {
                out.push(6);
                out.extend_from_slice(&server_tick.to_le_bytes());
                write_weather(&mut out, state);
            }
            Self::VehicleState {
                server_tick,
                vehicle,
            } => {
                out.push(7);
                out.extend_from_slice(&server_tick.to_le_bytes());
                write_vehicle(&mut out, vehicle);
            }
            Self::AiBatch {
                server_tick,
                entities,
            } => {
                out.push(8);
                out.extend_from_slice(&server_tick.to_le_bytes());
                let cnt = entities.len().min(32);
                out.extend_from_slice(&(cnt as u16).to_le_bytes());
                for ai in &entities[..cnt] {
                    write_ai(&mut out, ai);
                }
            }
            Self::ActorSpawn { server_tick, actor } => {
                out.push(9);
                out.extend_from_slice(&server_tick.to_le_bytes());
                write_actor(&mut out, actor);
            }
            Self::ActorDespawn {
                server_tick,
                entity_ids,
            } => {
                out.push(10);
                out.extend_from_slice(&server_tick.to_le_bytes());
                let cnt = entity_ids.len().min(128);
                out.extend_from_slice(&(cnt as u16).to_le_bytes());
                for &id in &entity_ids[..cnt] {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
            Self::HitConfirmed {
                server_tick,
                shooter_id,
                target_id,
                rewound_ms,
                damage_tenths,
            } => {
                out.push(11);
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&shooter_id.to_le_bytes());
                out.extend_from_slice(&target_id.to_le_bytes());
                out.extend_from_slice(&rewound_ms.to_le_bytes());
                out.extend_from_slice(&damage_tenths.to_le_bytes());
            }
            Self::CustomComponentUpdate { server_tick, entry } => {
                out.push(12);
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&entry.entity_id.to_le_bytes());
                out.extend_from_slice(&entry.type_id.to_le_bytes());
                out.extend_from_slice(&entry.owner_client.to_le_bytes());
                out.extend_from_slice(&entry.revision.to_le_bytes());
                let len = entry.payload.len().min(512);
                out.extend_from_slice(&(len as u16).to_le_bytes());
                out.extend_from_slice(&entry.payload[..len]);
            }
        }
        out
    }

    pub fn decode(buf: &[u8], pos: &mut usize) -> Result<Self, &'static str> {
        match read_u8(buf, pos)? {
            1 => Ok(Self::RpcAck {
                rpc_id: read_u32(buf, pos)?,
                accepted: read_u8(buf, pos)? != 0,
                reason: read_str(buf, pos)?,
            }),
            2 => {
                let server_tick = read_u32(buf, pos)?;
                let count = usize::from(read_u16(buf, pos)?);
                if count > 64 {
                    return Err("excessive world object ops");
                }
                let mut ops = Vec::with_capacity(count);
                for _ in 0..count {
                    let op = match read_u8(buf, pos)? {
                        0 => WorldObjectOp::Upsert(read_world_obj_record(buf, pos)?),
                        1 => WorldObjectOp::Destroy {
                            object_id: read_u64(buf, pos)?,
                            revision: read_u32(buf, pos)?,
                        },
                        2 => WorldObjectOp::PatchHpFlags {
                            object_id: read_u64(buf, pos)?,
                            hp_q: read_u16(buf, pos)?,
                            flags: read_u8(buf, pos)?,
                            revision: read_u32(buf, pos)?,
                        },
                        _ => return Err("unknown WorldObjectOp"),
                    };
                    ops.push(op);
                }
                Ok(Self::WorldObjectBatch { server_tick, ops })
            }
            3 => {
                let server_tick = read_u32(buf, pos)?;
                let container_id = read_u32(buf, pos)?;
                let owner_client = read_u32(buf, pos)?;
                let private = read_u8(buf, pos)? != 0;
                let max_slots = read_u16(buf, pos)?;
                let revision = read_u32(buf, pos)?;
                let cnt = usize::from(read_u16(buf, pos)?);
                if cnt > 64 {
                    return Err("excessive inventory slots in delta");
                }
                let mut changed_slots = Vec::with_capacity(cnt);
                for _ in 0..cnt {
                    let slot = read_u16(buf, pos)?;
                    let present = read_u8(buf, pos)? != 0;
                    let stack = if present {
                        Some(ItemStack {
                            item_def_id: read_u32(buf, pos)?,
                            count: read_u32(buf, pos)?,
                            durability_q: read_u16(buf, pos)?,
                        })
                    } else {
                        None
                    };
                    changed_slots.push((slot, stack));
                }
                Ok(Self::InventoryDelta {
                    server_tick,
                    delta: InventoryDelta {
                        container_id,
                        owner_client,
                        private,
                        max_slots,
                        revision,
                        changed_slots,
                    },
                })
            }
            4 => Ok(Self::WorldFlagSet {
                server_tick: read_u32(buf, pos)?,
                key: read_str(buf, pos)?,
                value: read_flag_value(buf, pos)?,
            }),
            5 => Ok(Self::QuestUpdated {
                server_tick: read_u32(buf, pos)?,
                quest_id: read_str(buf, pos)?,
                state: QuestReplicaState {
                    stage: read_u16(buf, pos)?,
                    status: read_u8(buf, pos)?,
                    progress: read_u32(buf, pos)?,
                    target: read_u32(buf, pos)?,
                },
            }),
            6 => Ok(Self::WeatherClockUpdate {
                server_tick: read_u32(buf, pos)?,
                state: read_weather(buf, pos)?,
            }),
            7 => Ok(Self::VehicleState {
                server_tick: read_u32(buf, pos)?,
                vehicle: read_vehicle(buf, pos)?,
            }),
            8 => {
                let server_tick = read_u32(buf, pos)?;
                let cnt = usize::from(read_u16(buf, pos)?);
                if cnt > 32 {
                    return Err("excessive AI entities in batch");
                }
                let mut entities = Vec::with_capacity(cnt);
                for _ in 0..cnt {
                    entities.push(read_ai(buf, pos)?);
                }
                Ok(Self::AiBatch {
                    server_tick,
                    entities,
                })
            }
            9 => Ok(Self::ActorSpawn {
                server_tick: read_u32(buf, pos)?,
                actor: read_actor(buf, pos)?,
            }),
            10 => {
                let server_tick = read_u32(buf, pos)?;
                let cnt = usize::from(read_u16(buf, pos)?);
                if cnt > 128 {
                    return Err("excessive despawn ids");
                }
                let mut entity_ids = Vec::with_capacity(cnt);
                for _ in 0..cnt {
                    entity_ids.push(read_u32(buf, pos)?);
                }
                Ok(Self::ActorDespawn {
                    server_tick,
                    entity_ids,
                })
            }
            11 => Ok(Self::HitConfirmed {
                server_tick: read_u32(buf, pos)?,
                shooter_id: read_u32(buf, pos)?,
                target_id: read_u32(buf, pos)?,
                rewound_ms: read_f32_finite(buf, pos)?,
                damage_tenths: read_u16(buf, pos)?,
            }),
            12 => {
                let server_tick = read_u32(buf, pos)?;
                let entity_id = read_u32(buf, pos)?;
                let type_id = read_u16(buf, pos)?;
                let owner_client = read_u32(buf, pos)?;
                let revision = read_u32(buf, pos)?;
                let len = usize::from(read_u16(buf, pos)?);
                if len > 512 || *pos + len > buf.len() {
                    return Err("invalid custom component update payload");
                }
                let payload = buf[*pos..*pos + len].to_vec();
                *pos += len;
                Ok(Self::CustomComponentUpdate {
                    server_tick,
                    entry: CustomComponentEntry {
                        entity_id,
                        type_id,
                        owner_client,
                        revision,
                        payload,
                    },
                })
            }
            _ => Err("unknown ServerEvent tag"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_weather_clock_has_a_twenty_minute_day() {
        assert_eq!(ReplicatedWeatherClock::default().day_length_s, 1_200);
    }

    #[test]
    fn columnar_lz4_compresses_10000_objects_and_roundtrips_hash() {
        let mut world = ReplicatedWorldState::new(0x1234_5678);
        for i in 0..10_000u64 {
            let x = ((i % 100) as i32) * 3_000;
            let z = ((i / 100) as i32) * 3_000;
            world.world_objects.insert(
                i + 1,
                WorldObjectRecord {
                    object_id: i + 1,
                    sector_id: (i / 250) as u16,
                    kind_id: (i % 12) as u16,
                    tier: (i % 4) as u8,
                    flags: WORLD_OBJ_FLAG_ALIVE,
                    pos_mm: [x, 0, z],
                    rot_yaw_q: ((i % 4) as u16) * 16_384,
                    hp_q: 1000,
                    owner_client: (i % 4) as u32 + 1,
                    revision: 1,
                },
            );
        }
        let (raw_len, compressed) = world.encode_compressed_snapshot(0);
        let ratio = raw_len as f64 / compressed.len().max(1) as f64;
        assert!(
            ratio >= 3.0,
            "expected >=3.0x compression on 10,000 structured objects, got {ratio:.2}x (raw={raw_len}, cmp={})",
            compressed.len()
        );
        let decoded = ReplicatedWorldState::decode_compressed_snapshot(&compressed)
            .expect("decode 10k snapshot");
        assert_eq!(decoded.world_objects.len(), 10_000);
        assert_eq!(decoded.world_hash(), world.world_hash());
    }

    #[test]
    fn inventory_transactions_are_atomic_and_enforce_privacy() {
        let mut world = ReplicatedWorldState::new(7);
        world
            .inventories
            .insert(1, ReplicatedInventory::new_shared(1, 16));
        world
            .inventories
            .insert(2, ReplicatedInventory::new_private(2, 10, 16));

        // Unprivileged client 10 cannot conjure items out of thin air via AddItem.
        assert!(world
            .apply_inventory_tx(
                10,
                false,
                &InventoryTx::AddItem {
                    container_id: 2,
                    slot: 0,
                    item_def_id: 101,
                    count: 50,
                    durability_q: 1000,
                },
            )
            .is_err());

        // Authoritative server grants 50 wood to Client 10's private container 2.
        world
            .apply_inventory_tx(
                10,
                true,
                &InventoryTx::AddItem {
                    container_id: 2,
                    slot: 0,
                    item_def_id: 101,
                    count: 50,
                    durability_q: 1000,
                },
            )
            .unwrap();

        // Client 20 attempting to steal from Client 10's private container is rejected.
        assert!(world
            .apply_inventory_tx(
                20,
                false,
                &InventoryTx::MoveItem {
                    src_container: 2,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 0,
                    count: 10,
                },
            )
            .is_err());

        // Client 10 moves 20 wood to shared container 1; over-withdrawal of 40 fails atomically.
        world
            .apply_inventory_tx(
                10,
                false,
                &InventoryTx::MoveItem {
                    src_container: 2,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 0,
                    count: 20,
                },
            )
            .unwrap();
        assert!(world
            .apply_inventory_tx(
                10,
                false,
                &InventoryTx::MoveItem {
                    src_container: 2,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 0,
                    count: 40,
                },
            )
            .is_err());

        assert_eq!(world.inventories[&2].total_item_count(101), 30);
        assert_eq!(world.inventories[&1].total_item_count(101), 20);

        // Snapshot for client 20 must NOT contain client 10's private container.
        let (_, snap20) = world.encode_compressed_snapshot(20);
        let dec20 = ReplicatedWorldState::decode_compressed_snapshot(&snap20).unwrap();
        assert!(dec20.inventories.contains_key(&1));
        assert!(!dec20.inventories.contains_key(&2));
    }

    #[test]
    fn vehicle_seats_drive_and_passenger_sync() {
        let mut world = ReplicatedWorldState::new(9);
        world
            .actors
            .insert(1, ReplicatedActor::new_player(1, 1, Vec3::ZERO));
        world
            .actors
            .insert(2, ReplicatedActor::new_player(2, 2, Vec3::new(1.0, 0.0, 0.0)));
        world
            .vehicles
            .insert(100, ReplicatedVehicle::new(100, 1, Vec3::ZERO, 2));

        world.enter_vehicle_seat(1, 100, 0).unwrap();
        world.enter_vehicle_seat(2, 100, 1).unwrap();
        // Occupied seat rejected.
        assert!(world.enter_vehicle_seat(2, 100, 0).is_err());

        for _ in 0..30 {
            step_vehicle_kinematics(world.vehicles.get_mut(&100).unwrap(), 1.0, 0.2, 1.0 / 60.0);
            world.sync_vehicle_passengers();
        }
        assert!(world.vehicles[&100].pos_mm[2] > 1000);
        assert_eq!(
            world.actors[&2].pos_mm,
            world.vehicles[&100].seat_world_pos_mm(1)
        );
        assert_eq!(world.exit_vehicle_seat(2), Some((100, 1)));
        assert_eq!(world.vehicles[&100].seats[1], 0);
    }

    #[test]
    fn relevancy_culls_distant_and_owner_only_without_starvation() {
        let mut sched = RelevancyScheduler::default();
        let candidates = vec![
            ReplicationCandidate {
                entity_id: 1,
                pos_m: Vec3::new(5.0, 0.0, 0.0),
                owner_client: 1,
                owner_only: false,
                relevancy_radius_m: 50.0,
                base_priority: 1.0,
                dirty: true,
            },
            ReplicationCandidate {
                entity_id: 2,
                pos_m: Vec3::new(200.0, 0.0, 0.0),
                owner_client: 2,
                owner_only: false,
                relevancy_radius_m: 50.0,
                base_priority: 1.0,
                dirty: true,
            },
            ReplicationCandidate {
                entity_id: 3,
                pos_m: Vec3::new(2.0, 0.0, 0.0),
                owner_client: 2,
                owner_only: true,
                relevancy_radius_m: 50.0,
                base_priority: 5.0,
                dirty: true,
            },
            ReplicationCandidate {
                entity_id: 4,
                pos_m: Vec3::new(15.0, 0.0, 0.0),
                owner_client: 3,
                owner_only: false,
                relevancy_radius_m: 50.0,
                base_priority: 1.0,
                dirty: true,
            },
        ];

        // Budget of 1 entity per tick: must exclude entity 2 (too far) and 3 (owner_only),
        // and alternate between 1 and 4 via priority accumulation without starving 4.
        let mut seen_4 = false;
        for _ in 0..8 {
            let pick = sched.select_for_tick(1, Vec3::ZERO, &candidates, 1);
            assert!(!pick.contains(&2));
            assert!(!pick.contains(&3));
            if pick.contains(&4) {
                seen_4 = true;
            }
        }
        assert!(seen_4, "priority accumulator must prevent starvation");
    }

    #[test]
    fn lag_compensation_rewinds_up_to_200ms_and_clamps_excess() {
        let mut hist = LagCompHistory::new(32);
        let mut world = ReplicatedWorldState::new(1);
        world
            .actors
            .insert(1, ReplicatedActor::new_player(1, 1, Vec3::new(0.0, 0.0, 0.0)));
        world
            .actors
            .insert(2, ReplicatedActor::new_player(2, 2, Vec3::new(0.0, 0.0, 10.0)));

        // Move target along +X at 10 m/s for 20 ticks (320 ms, 16 ms/tick).
        for tick in 0..=20u32 {
            let time_ms = u64::from(tick) * 16;
            let x = (time_ms as f32 / 1000.0) * 10.0;
            world.actors.get_mut(&2).unwrap().pos_mm = meters_to_mm(Vec3::new(x, 0.0, 10.0));
            hist.record(tick, time_ms, &world);
        }

        // At t=320ms, target is at x=3.2m. Firing straight down +Z at x=1.6m misses at 0ms rewind,
        // hits at 160ms rewind (where target was at x=1.6m), and firing at x=0.0m (320ms ago)
        // misses because rewind is clamped to 200ms!
        let origin = Vec3::new(1.6, 0.9, 0.0);
        assert!(hist
            .raycast_rewound(1, origin, Vec3::Z, 50.0, 320, 0.0)
            .is_none());
        let hit = hist
            .raycast_rewound(1, origin, Vec3::Z, 50.0, 320, 160.0)
            .expect("160ms rewind must hit moving target");
        assert_eq!(hit.target_id, 2);
        assert!((hit.rewound_ms - 160.0).abs() < 1e-3);

        // Requesting 320ms rewind is clamped to 200ms (x=1.2m), so aiming at x=0.0m misses.
        assert!(hist
            .raycast_rewound(1, Vec3::new(0.0, 0.9, 0.0), Vec3::Z, 50.0, 320, 320.0)
            .is_none());
    }

    #[test]
    fn snapshot_decompressor_rejects_random_and_truncated_inputs_without_panic() {
        // Build a valid compressed snapshot to truncate and bit-flip.
        let mut world = ReplicatedWorldState::new(42);
        for i in 1..=64u64 {
            world.world_objects.insert(
                i,
                WorldObjectRecord {
                    object_id: i,
                    sector_id: 0,
                    kind_id: 1,
                    tier: 1,
                    flags: WORLD_OBJ_FLAG_ALIVE,
                    pos_mm: [(i as i32) * 1000, 0, 0],
                    rot_yaw_q: 0,
                    hp_q: 1000,
                    owner_client: 1,
                    revision: 1,
                },
            );
        }
        let (_raw_len, valid) = world.encode_compressed_snapshot(0);

        // 1. Every truncated prefix must return Err and never panic.
        for cut in 0..valid.len() {
            assert!(
                lz4_decompress(&valid[..cut], 4 * 1024 * 1024).is_err(),
                "truncated prefix len={cut} must return Err"
            );
        }

        // 2. Forged huge raw_len header must be rejected before allocation.
        let mut forged_max = valid.clone();
        forged_max[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(lz4_decompress(&forged_max, 1024 * 1024).is_err());

        let mut forged_over = valid.clone();
        forged_over[0..4].copy_from_slice(&(1024u32 * 1024 + 1).to_le_bytes());
        assert!(lz4_decompress(&forged_over, 1024 * 1024).is_err());

        // 3. 320 deterministic pseudo-random byte slices must never panic and must return Err.
        let mut seed: u64 = 0xdead_beef_cafe_babe;
        let mut next_u8 = || -> u8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed & 0xff) as u8
        };
        for case in 0..320usize {
            let len = (case % 96) + 1;
            let mut garbage = vec![0u8; len];
            for b in &mut garbage {
                *b = next_u8();
            }
            let _ = lz4_decompress(&garbage, 64 * 1024);
            assert!(
                ReplicatedWorldState::decode_compressed_snapshot(&garbage).is_err(),
                "random garbage case {case} must not decode as a valid snapshot"
            );
        }

        // 4. Hostile overflowing position delta (two zigzag i64::MAX deltas) must return Err, never panic.
        let mut hostile_col = Vec::new();
        write_varint_u64(&mut hostile_col, 2); // count = 2
        write_varint_u64(&mut hostile_col, 1); // id 1
        write_varint_u64(&mut hostile_col, 1); // id 2
        hostile_col.extend_from_slice(&[0u8; 4]); // 2x sector u16
        hostile_col.extend_from_slice(&[0u8; 4]); // 2x kind u16
        hostile_col.extend_from_slice(&[0u8; 2]); // 2x tier u8
        hostile_col.extend_from_slice(&[0u8; 2]); // 2x flags u8
        write_varint_u64(&mut hostile_col, encode_zigzag_i64(i64::MAX));
        write_varint_u64(&mut hostile_col, encode_zigzag_i64(i64::MAX));
        let mut pos = 0usize;
        assert!(
            decode_world_objects_columnar(&hostile_col, &mut pos).is_err(),
            "overflowing i64 position delta must return Err without panic"
        );

        // 5. Tiny buffer claiming 500,000 objects must be rejected BEFORE any large Vec allocation.
        let mut huge_count_tiny_buf = Vec::new();
        write_varint_u64(&mut huge_count_tiny_buf, 500_000);
        huge_count_tiny_buf.extend_from_slice(&[0u8; 8]);
        let mut pos2 = 0usize;
        assert!(
            decode_world_objects_columnar(&huge_count_tiny_buf, &mut pos2).is_err(),
            "huge count on tiny buffer must be rejected by remaining-bytes cap"
        );

        // 6. Unprivileged RemoveItem on an unowned shared container must be rejected.
        let mut inv_world = ReplicatedWorldState::new(7);
        inv_world
            .inventories
            .insert(1, ReplicatedInventory::new_shared(1, 8));
        inv_world
            .apply_inventory_tx(
                0,
                true,
                &InventoryTx::AddItem {
                    container_id: 1,
                    slot: 0,
                    item_def_id: 42,
                    count: 5,
                    durability_q: 1000,
                },
            )
            .unwrap();
        assert!(inv_world
            .apply_inventory_tx(
                2,
                false,
                &InventoryTx::RemoveItem {
                    container_id: 1,
                    slot: 0,
                    count: 1,
                },
            )
            .is_err());
    }
}
