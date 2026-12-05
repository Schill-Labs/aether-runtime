//! Interest-managed replicated entities (`net.replication`, `net.relevancy`, `net.dormancy`).
//!
//! A `ReplEntity` is the replicated form of any scene entity: a mesh, a prop, an animated
//! character. Clients load the same cooked scene, so an entity with `def_id == 0` only needs its
//! transform and state sent; the client moves its own real scene entity (real mesh, material,
//! scripts). Entities the server spawns at runtime carry a `def_id` into a shared mesh table.
//!
//! The server side is a [`ReplicationGraph`]:
//! * a spatial hash grid answers "which entities are inside this client's interest radius" in
//!   time proportional to the nearby cells, not the world size;
//! * the automatic change log of the entity [`TrackedMap`] drives the work: an idle (dormant)
//!   entity costs nothing per tick, and a changed one is queued only for clients that can see it;
//! * a per-client priority accumulator under a byte budget keeps bandwidth bounded and
//!   starvation-free (a skipped entity gets more urgent every tick).

use super::tracked::TrackedMap;
use super::{decode_zigzag_i64, encode_zigzag_i64, read_varint_u64, write_varint_u64};
use glam::{Quat, Vec3};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// Entity is replicated to every client regardless of distance.
pub const ENT_FLAG_ALWAYS_RELEVANT: u8 = 0x01;
/// Entity is only replicated to clients on the same `team`.
pub const ENT_FLAG_TEAM_ONLY: u8 = 0x02;
/// Entity exists but should not be drawn.
pub const ENT_FLAG_HIDDEN: u8 = 0x04;

/// Replicated state of one scene entity. Integer-quantized so equality and hashing are exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplEntity {
    pub id: u32,
    /// 0 = the client already has a scene entity with this id; otherwise `mesh_table[def_id-1]`.
    pub def_id: u16,
    pub owner_client: u32,
    pub flags: u8,
    pub team: u8,
    pub pos_mm: [i32; 3],
    /// Smallest-three packed unit quaternion (see [`pack_quat`]).
    pub rot_q: u32,
    /// Uniform scale in thousandths (1000 = 1.0).
    pub scale_milli: u16,
    /// Game-defined animation/state id.
    pub anim: u16,
    /// Per-entity cull distance in metres; 0 uses the server default.
    pub cull_m: u16,
    /// Base replication priority in sixteenths; 0 means 1.0.
    pub priority: u8,
}

impl ReplEntity {
    pub fn new(id: u32, def_id: u16, pos_m: Vec3) -> Self {
        Self {
            id,
            def_id,
            owner_client: 0,
            flags: 0,
            team: 0,
            pos_mm: [
                (pos_m.x * 1000.0).round() as i32,
                (pos_m.y * 1000.0).round() as i32,
                (pos_m.z * 1000.0).round() as i32,
            ],
            rot_q: pack_quat(Quat::IDENTITY),
            scale_milli: 1000,
            anim: 0,
            cull_m: 0,
            priority: 0,
        }
    }

    pub fn pos_m(&self) -> Vec3 {
        Vec3::new(
            self.pos_mm[0] as f32 / 1000.0,
            self.pos_mm[1] as f32 / 1000.0,
            self.pos_mm[2] as f32 / 1000.0,
        )
    }

    pub fn rot(&self) -> Quat {
        unpack_quat(self.rot_q)
    }

    pub fn set_pos_m(&mut self, p: Vec3) {
        self.pos_mm = [
            (p.x * 1000.0).round() as i32,
            (p.y * 1000.0).round() as i32,
            (p.z * 1000.0).round() as i32,
        ];
    }

    pub fn set_rot(&mut self, q: Quat) {
        self.rot_q = pack_quat(q);
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.scale_milli) / 1000.0
    }

    pub fn base_priority(&self) -> f32 {
        if self.priority == 0 {
            1.0
        } else {
            f32::from(self.priority) / 16.0
        }
    }

    /// Fields that rarely change; a change forces a full (spawn-style) record.
    fn static_key(&self) -> u64 {
        u64::from(self.def_id)
            | (u64::from(self.owner_client) << 16)
            | (u64::from(self.team) << 48)
            | (u64::from(self.scale_milli) << 32)
            | (u64::from(self.cull_m) << 8)
            ^ (u64::from(self.priority) << 56)
    }
}

/// Pack a quaternion into 32 bits: 2 bits for the largest component's index and 10 bits for each
/// of the other three (range +-1/sqrt(2)). Max angular error is well under 0.2 degrees.
pub fn pack_quat(q: Quat) -> u32 {
    let q = if q.is_finite() && q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    };
    let c = [q.x, q.y, q.z, q.w];
    let mut largest = 0usize;
    for i in 1..4 {
        if c[i].abs() > c[largest].abs() {
            largest = i;
        }
    }
    let sign = if c[largest] < 0.0 { -1.0 } else { 1.0 };
    let mut out = largest as u32;
    let mut shift = 2;
    for (i, v) in c.iter().enumerate() {
        if i == largest {
            continue;
        }
        let n = (v * sign) * std::f32::consts::SQRT_2; // [-1, 1]
        let u = ((n * 511.0).round().clamp(-511.0, 511.0) + 512.0) as u32;
        out |= u << shift;
        shift += 10;
    }
    out
}

pub fn unpack_quat(bits: u32) -> Quat {
    let largest = (bits & 3) as usize;
    let mut c = [0.0f32; 4];
    let mut shift = 2;
    let mut sum_sq = 0.0;
    for (i, slot) in c.iter_mut().enumerate() {
        if i == largest {
            continue;
        }
        let u = ((bits >> shift) & 1023) as f32;
        let n = ((u - 512.0) / 511.0) / std::f32::consts::SQRT_2;
        *slot = n;
        sum_sq += n * n;
        shift += 10;
    }
    c[largest] = (1.0 - sum_sq).max(0.0).sqrt();
    Quat::from_xyzw(c[0], c[1], c[2], c[3]).normalize()
}

// ---------------------------------------------------------------------------
// Spatial hash grid
// ---------------------------------------------------------------------------

type Cell = (i32, i32);

/// Uniform XZ spatial hash. Insert/move/remove are O(cell occupancy); a radius query touches only
/// the cells the circle overlaps.
#[derive(Clone, Debug)]
pub struct InterestGrid<K: Copy + Eq + std::hash::Hash = u32> {
    cell_m: f32,
    cells: HashMap<Cell, Vec<K>>,
    loc: HashMap<K, Cell>,
}

impl<K: Copy + Eq + std::hash::Hash> InterestGrid<K> {
    pub fn new(cell_m: f32) -> Self {
        Self {
            cell_m: cell_m.max(1.0),
            cells: HashMap::new(),
            loc: HashMap::new(),
        }
    }

    pub fn cell_of(&self, p: Vec3) -> Cell {
        (
            (p.x / self.cell_m).floor() as i32,
            (p.z / self.cell_m).floor() as i32,
        )
    }

    pub fn len(&self) -> usize {
        self.loc.len()
    }

    pub fn is_empty(&self) -> bool {
        self.loc.is_empty()
    }

    pub fn upsert(&mut self, id: K, p: Vec3) {
        let cell = self.cell_of(p);
        match self.loc.get(&id).copied() {
            Some(old) if old == cell => {}
            Some(old) => {
                self.remove_from_cell(id, old);
                self.cells.entry(cell).or_default().push(id);
                self.loc.insert(id, cell);
            }
            None => {
                self.cells.entry(cell).or_default().push(id);
                self.loc.insert(id, cell);
            }
        }
    }

    pub fn remove(&mut self, id: K) {
        if let Some(old) = self.loc.remove(&id) {
            self.remove_from_cell(id, old);
        }
    }

    fn remove_from_cell(&mut self, id: K, cell: Cell) {
        if let Some(v) = self.cells.get_mut(&cell) {
            if let Some(i) = v.iter().position(|&x| x == id) {
                v.swap_remove(i);
            }
            if v.is_empty() {
                self.cells.remove(&cell);
            }
        }
    }

    /// Append every id whose *cell* overlaps the circle (callers do the exact distance test).
    pub fn query_cells(&self, center: Vec3, radius_m: f32, out: &mut Vec<K>) {
        let (cx0, cz0) = self.cell_of(center - Vec3::new(radius_m, 0.0, radius_m));
        let (cx1, cz1) = self.cell_of(center + Vec3::new(radius_m, 0.0, radius_m));
        let span = (i64::from(cx1) - i64::from(cx0) + 1) * (i64::from(cz1) - i64::from(cz0) + 1);
        if span as usize > self.cells.len() {
            // A huge radius: scanning occupied cells is cheaper than enumerating empty ones.
            for ids in self.cells.values() {
                out.extend_from_slice(ids);
            }
            return;
        }
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                if let Some(ids) = self.cells.get(&(cx, cz)) {
                    out.extend_from_slice(ids);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Server-side replication graph
// ---------------------------------------------------------------------------

/// Tunables of a [`ReplicationGraph`].
#[derive(Clone, Copy, Debug)]
pub struct GraphConfig {
    pub cell_m: f32,
    /// Cull distance for entities with `cull_m == 0`.
    pub default_cull_m: f32,
    /// Entity bytes a single client may be sent per snapshot tick (priority-ordered).
    pub bytes_per_client_tick: usize,
    /// Snapshot ticks without a change before an entity goes dormant.
    pub dormancy_ticks: u32,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            cell_m: 64.0,
            default_cull_m: 200.0,
            bytes_per_client_tick: 1400,
            dormancy_ticks: 90,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct ClientView {
    team: u8,
    observer: Vec3,
    last_cell: Option<Cell>,
    /// id -> (stamp last sent, static key last sent)
    known: HashMap<u32, (u64, u64)>,
    /// id -> accumulated priority
    pending: HashMap<u32, f32>,
    removals: Vec<u32>,
    /// Entity bytes this client may be sent on the current tick (0 = hold: link is backed up).
    budget: usize,
}

/// What to put on the wire for one client this tick.
#[derive(Clone, Debug, Default)]
pub struct ClientPlan {
    /// Full records (new to the client, or static fields changed).
    pub spawns: Vec<u32>,
    /// Transform/state records for entities the client already knows.
    pub updates: Vec<u32>,
    pub despawns: Vec<u32>,
    /// Entities that just went dormant and that this client knows.
    pub dormant: Vec<u32>,
}

/// Counters for tests and the benchmark.
#[derive(Clone, Copy, Debug, Default)]
pub struct GraphStats {
    pub entities: usize,
    pub dormant: usize,
    pub changes_consumed: u64,
    pub candidates_evaluated: u64,
    pub records_planned: u64,
    pub deferred_by_budget: u64,
}

/// Approximate wire cost used for budgeting (exact for typical values).
const SPAWN_COST: usize = 30;
const UPDATE_COST: usize = 20;

pub struct ReplicationGraph {
    pub cfg: GraphConfig,
    grid: InterestGrid,
    always: HashSet<u32>,
    cursor: u64,
    clients: HashMap<u32, ClientView>,
    /// (tick, change seq at the end of that tick) for dormancy aging.
    marks: VecDeque<(u32, u64)>,
    dormancy_cursor: u64,
    dormant: HashSet<u32>,
    newly_dormant: Vec<u32>,
    max_entity_cull: f32,
    pub stats: GraphStats,
}

impl ReplicationGraph {
    pub fn new(cfg: GraphConfig) -> Self {
        Self {
            cfg,
            grid: InterestGrid::new(cfg.cell_m),
            always: HashSet::new(),
            cursor: 0,
            clients: HashMap::new(),
            marks: VecDeque::new(),
            dormancy_cursor: 0,
            dormant: HashSet::new(),
            newly_dormant: Vec::new(),
            max_entity_cull: 0.0,
            stats: GraphStats::default(),
        }
    }

    pub fn add_client(&mut self, client_id: u32, team: u8) {
        self.clients.insert(
            client_id,
            ClientView {
                team,
                ..Default::default()
            },
        );
    }

    pub fn remove_client(&mut self, client_id: u32) {
        self.clients.remove(&client_id);
    }

    pub fn set_client_team(&mut self, client_id: u32, team: u8) {
        if let Some(c) = self.clients.get_mut(&client_id) {
            c.team = team;
        }
    }

    pub fn is_dormant(&self, id: u32) -> bool {
        self.dormant.contains(&id)
    }

    pub fn dormant_count(&self) -> usize {
        self.dormant.len()
    }

    pub fn known_count(&self, client_id: u32) -> usize {
        self.clients.get(&client_id).map_or(0, |c| c.known.len())
    }

    pub fn is_known(&self, client_id: u32, id: u32) -> bool {
        self.clients
            .get(&client_id)
            .is_some_and(|c| c.known.contains_key(&id))
    }

    /// Highest change stamp the graph has consumed; tombstones at or below it can be pruned.
    pub fn consumed_stamp(&self) -> u64 {
        self.cursor
    }

    pub fn pending_count(&self, client_id: u32) -> usize {
        self.clients.get(&client_id).map_or(0, |c| c.pending.len())
    }

    /// Distance beyond an entity's cull radius at which it stops being sent. The slack is what
    /// lets a client move inside its grid cell without re-querying: everything within the cull
    /// distance is guaranteed to be known, a little more than that may be.
    fn slack(&self) -> f32 {
        self.cfg.cell_m * 1.5
    }

    fn cull_of(&self, e: &ReplEntity) -> f32 {
        if e.cull_m == 0 {
            self.cfg.default_cull_m
        } else {
            f32::from(e.cull_m)
        }
    }

    fn relevant_to(&self, e: &ReplEntity, client_id: u32, view: &ClientView) -> bool {
        if e.owner_client == client_id && client_id != 0 {
            return true;
        }
        if e.flags & ENT_FLAG_TEAM_ONLY != 0 && e.team != view.team {
            return false;
        }
        if e.flags & ENT_FLAG_ALWAYS_RELEVANT != 0 {
            return true;
        }
        let r = self.cull_of(e) + self.slack();
        (e.pos_m() - view.observer).length_squared() <= r * r
    }

    fn priority_of(&self, e: &ReplEntity, view: &ClientView) -> f32 {
        let dist = (e.pos_m() - view.observer).length();
        let cull = self.cull_of(e).max(1.0);
        e.base_priority() * (1.0 - dist / cull).clamp(0.1, 1.0)
    }

    /// Advance one snapshot tick and produce a send plan per client.
    ///
    /// `observers` gives each connected client's current view position and byte budget for this
    /// tick (a backed-up link passes 0 and keeps accumulating priority). Work done is proportional
    /// to the number of entities that changed plus the number of clients that crossed a grid cell.
    pub fn plan_tick(
        &mut self,
        tick: u32,
        entities: &TrackedMap<u32, ReplEntity>,
        observers: &[(u32, Vec3, usize)],
    ) -> HashMap<u32, ClientPlan> {
        for &(cid, pos, budget) in observers {
            if let Some(c) = self.clients.get_mut(&cid) {
                c.observer = pos;
                c.budget = budget.min(self.cfg.bytes_per_client_tick);
            }
        }
        let client_ids: Vec<u32> = self.clients.keys().copied().collect();

        // 1. Consume the change log: only entities that changed this interval are looked at.
        let changes: Vec<(u64, u32)> = entities.changed_since(self.cursor).collect();
        self.stats.changes_consumed += changes.len() as u64;
        for &(stamp, id) in &changes {
            self.cursor = self.cursor.max(stamp);
            let Some(e) = entities.get(&id) else {
                self.grid.remove(id);
                self.always.remove(&id);
                self.dormant.remove(&id);
                for c in self.clients.values_mut() {
                    c.pending.remove(&id);
                    if c.known.remove(&id).is_some() {
                        c.removals.push(id);
                    }
                }
                continue;
            };
            self.dormant.remove(&id); // wake on change
            self.max_entity_cull = self.max_entity_cull.max(self.cull_of(e));
            if e.flags & ENT_FLAG_ALWAYS_RELEVANT != 0 {
                self.always.insert(id);
            } else {
                self.always.remove(&id);
            }
            self.grid.upsert(id, e.pos_m());
            for &cid in &client_ids {
                self.stats.candidates_evaluated += 1;
                let (rel, prio) = {
                    let view = &self.clients[&cid];
                    (self.relevant_to(e, cid, view), self.priority_of(e, view))
                };
                let view = self.clients.get_mut(&cid).expect("client present");
                if rel {
                    *view.pending.entry(id).or_insert(0.0) += prio;
                } else {
                    view.pending.remove(&id);
                    if view.known.remove(&id).is_some() {
                        view.removals.push(id);
                    }
                }
            }
        }
        self.marks.push_back((tick, entities.seq()));

        // 2. Clients that crossed a grid cell: entities enter and leave their interest set.
        let mut scratch: Vec<u32> = Vec::new();
        for &cid in &client_ids {
            let (cell, observer) = {
                let v = &self.clients[&cid];
                (self.grid.cell_of(v.observer), v.observer)
            };
            if self.clients[&cid].last_cell == Some(cell) {
                continue;
            }
            let radius = self.cfg.default_cull_m.max(self.max_entity_cull) + self.slack();
            scratch.clear();
            self.grid.query_cells(observer, radius, &mut scratch);
            scratch.extend(self.always.iter().copied());
            let view = self.clients[&cid].clone();
            let mut enter: Vec<(u32, f32)> = Vec::new();
            for &id in &scratch {
                let Some(e) = entities.get(&id) else { continue };
                if view.known.contains_key(&id) || view.pending.contains_key(&id) {
                    continue;
                }
                self.stats.candidates_evaluated += 1;
                if self.relevant_to(e, cid, &view) {
                    enter.push((id, self.priority_of(e, &view)));
                }
            }
            let mut leave: Vec<u32> = Vec::new();
            for &id in view.known.keys() {
                match entities.get(&id) {
                    Some(e) if self.relevant_to(e, cid, &view) => {}
                    _ => leave.push(id),
                }
            }
            let v = self.clients.get_mut(&cid).expect("client present");
            v.last_cell = Some(cell);
            for (id, p) in enter {
                v.pending.insert(id, p.max(0.01));
            }
            for id in leave {
                v.known.remove(&id);
                v.pending.remove(&id);
                v.removals.push(id);
            }
        }

        // 3. Dormancy: anything unchanged for `dormancy_ticks` stops costing anything.
        let horizon_tick = tick.saturating_sub(self.cfg.dormancy_ticks);
        let mut horizon_seq = None;
        while let Some(&(t, s)) = self.marks.front() {
            if t <= horizon_tick {
                horizon_seq = Some(s);
                self.marks.pop_front();
            } else {
                break;
            }
        }
        if let Some(h) = horizon_seq {
            let aged: Vec<u32> = entities
                .changed_since(self.dormancy_cursor)
                .take_while(|(s, _)| *s <= h)
                .map(|(_, k)| k)
                .collect();
            self.dormancy_cursor = self.dormancy_cursor.max(h);
            for id in aged {
                if entities.contains_key(&id) && self.dormant.insert(id) {
                    self.newly_dormant.push(id);
                }
            }
        }

        // 4. Per-client send plan under the byte budget, highest accumulated priority first.
        let mut plans: HashMap<u32, ClientPlan> = HashMap::with_capacity(client_ids.len());
        let newly_dormant = std::mem::take(&mut self.newly_dormant);
        for &cid in &client_ids {
            let mut plan = ClientPlan::default();
            let view = self.clients.get_mut(&cid).expect("client present");
            plan.despawns = std::mem::take(&mut view.removals);
            let mut order: Vec<(u32, f32)> = view.pending.iter().map(|(&i, &p)| (i, p)).collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let mut budget = view.budget;
            let mut sent: Vec<u32> = Vec::new();
            for (id, _) in &order {
                let Some(e) = entities.get(id) else {
                    sent.push(*id);
                    continue;
                };
                let key = e.static_key();
                let is_spawn = view.known.get(id).is_none_or(|&(_, k)| k != key);
                let cost = if is_spawn { SPAWN_COST } else { UPDATE_COST };
                if cost > budget {
                    break;
                }
                budget -= cost;
                if is_spawn {
                    plan.spawns.push(*id);
                } else {
                    plan.updates.push(*id);
                }
                view.known
                    .insert(*id, (entities.stamp_of(id).unwrap_or(0), key));
                sent.push(*id);
            }
            self.stats.deferred_by_budget += (order.len() - sent.len()) as u64;
            self.stats.records_planned += (plan.spawns.len() + plan.updates.len()) as u64;
            for id in &sent {
                view.pending.remove(id);
            }
            // Starvation-free: everything still pending becomes more urgent next tick.
            for p in view.pending.values_mut() {
                *p = *p * 1.25 + 0.05;
            }
            for id in &newly_dormant {
                if view.known.contains_key(id) && !view.pending.contains_key(id) {
                    plan.dormant.push(*id);
                }
            }
            plans.insert(cid, plan);
        }
        self.stats.entities = entities.len();
        self.stats.dormant = self.dormant.len();
        plans
    }
}

// ---------------------------------------------------------------------------
// Wire codec
// ---------------------------------------------------------------------------

fn put_zz(out: &mut Vec<u8>, v: i32) {
    write_varint_u64(out, encode_zigzag_i64(i64::from(v)));
}

fn get_zz(buf: &[u8], pos: &mut usize) -> Result<i32, &'static str> {
    let v = decode_zigzag_i64(read_varint_u64(buf, pos)?);
    i32::try_from(v).map_err(|_| "entity coordinate out of range")
}

fn get_u8(buf: &[u8], pos: &mut usize) -> Result<u8, &'static str> {
    let b = *buf.get(*pos).ok_or("EOF u8")?;
    *pos += 1;
    Ok(b)
}

fn get_u32(buf: &[u8], pos: &mut usize) -> Result<u32, &'static str> {
    let s = buf.get(*pos..*pos + 4).ok_or("EOF u32")?;
    *pos += 4;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn get_var_u16(buf: &[u8], pos: &mut usize) -> Result<u16, &'static str> {
    u16::try_from(read_varint_u64(buf, pos)?).map_err(|_| "varint exceeds u16")
}

/// Full record (new to a client, or static fields changed).
pub fn write_spawn(out: &mut Vec<u8>, e: &ReplEntity) {
    write_varint_u64(out, u64::from(e.id));
    write_varint_u64(out, u64::from(e.def_id));
    write_varint_u64(out, u64::from(e.owner_client));
    out.push(e.flags);
    out.push(e.team);
    for v in e.pos_mm {
        put_zz(out, v);
    }
    out.extend_from_slice(&e.rot_q.to_le_bytes());
    write_varint_u64(out, u64::from(e.scale_milli));
    write_varint_u64(out, u64::from(e.anim));
    write_varint_u64(out, u64::from(e.cull_m));
    out.push(e.priority);
}

pub fn read_spawn(buf: &[u8], pos: &mut usize) -> Result<ReplEntity, &'static str> {
    let id = u32::try_from(read_varint_u64(buf, pos)?).map_err(|_| "entity id")?;
    let def_id = get_var_u16(buf, pos)?;
    let owner_client = u32::try_from(read_varint_u64(buf, pos)?).map_err(|_| "owner")?;
    let flags = get_u8(buf, pos)?;
    let team = get_u8(buf, pos)?;
    let pos_mm = [get_zz(buf, pos)?, get_zz(buf, pos)?, get_zz(buf, pos)?];
    let rot_q = get_u32(buf, pos)?;
    let scale_milli = get_var_u16(buf, pos)?;
    let anim = get_var_u16(buf, pos)?;
    let cull_m = get_var_u16(buf, pos)?;
    let priority = get_u8(buf, pos)?;
    Ok(ReplEntity {
        id,
        def_id,
        owner_client,
        flags,
        team,
        pos_mm,
        rot_q,
        scale_milli,
        anim,
        cull_m,
        priority,
    })
}

/// Transform/state record for an entity the client already has.
pub fn write_update(out: &mut Vec<u8>, e: &ReplEntity) {
    write_varint_u64(out, u64::from(e.id));
    out.push(e.flags);
    for v in e.pos_mm {
        put_zz(out, v);
    }
    out.extend_from_slice(&e.rot_q.to_le_bytes());
    write_varint_u64(out, u64::from(e.anim));
}

/// Apply an update record onto `base`, returning the new state.
pub fn read_update(
    buf: &[u8],
    pos: &mut usize,
    lookup: impl Fn(u32) -> Option<ReplEntity>,
) -> Result<Option<ReplEntity>, &'static str> {
    let id = u32::try_from(read_varint_u64(buf, pos)?).map_err(|_| "entity id")?;
    let flags = get_u8(buf, pos)?;
    let pos_mm = [get_zz(buf, pos)?, get_zz(buf, pos)?, get_zz(buf, pos)?];
    let rot_q = get_u32(buf, pos)?;
    let anim = get_var_u16(buf, pos)?;
    Ok(lookup(id).map(|mut e| {
        e.flags = flags;
        e.pos_mm = pos_mm;
        e.rot_q = rot_q;
        e.anim = anim;
        e
    }))
}

pub fn write_id_list(out: &mut Vec<u8>, ids: &[u32]) {
    write_varint_u64(out, ids.len() as u64);
    for &id in ids {
        write_varint_u64(out, u64::from(id));
    }
}

pub fn read_id_list(buf: &[u8], pos: &mut usize) -> Result<Vec<u32>, &'static str> {
    let n = read_varint_u64(buf, pos)? as usize;
    if n > 4096 {
        return Err("id list too long");
    }
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        v.push(u32::try_from(read_varint_u64(buf, pos)?).map_err(|_| "entity id")?);
    }
    Ok(v)
}

// ---------------------------------------------------------------------------
// Client-side snapshot interpolation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct PoseSample {
    t_ms: f64,
    pos: Vec3,
    rot: Quat,
}

/// Buffer of timestamped poses for one remote entity.
#[derive(Clone, Debug, Default)]
pub struct InterpBuffer {
    samples: VecDeque<PoseSample>,
}

/// Jumps larger than this between consecutive samples are teleports and are never blended.
pub const TELEPORT_SNAP_M: f32 = 20.0;
/// How long a starved entity keeps moving along its last velocity.
pub const MAX_EXTRAPOLATION_MS: f64 = 200.0;
const MAX_INTERP_SAMPLES: usize = 32;

impl InterpBuffer {
    pub fn push(&mut self, t_ms: f64, pos: Vec3, rot: Quat) {
        if let Some(last) = self.samples.back() {
            if t_ms <= last.t_ms {
                return; // late or duplicate datagram
            }
        }
        if self.samples.len() >= MAX_INTERP_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(PoseSample { t_ms, pos, rot });
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn last_time_ms(&self) -> Option<f64> {
        self.samples.back().map(|s| s.t_ms)
    }

    /// Pose at `view_ms`: interpolated between the bracketing samples, extrapolated (bounded)
    /// along the last velocity when the buffer ran dry, and held at the oldest sample before it.
    pub fn sample(&self, view_ms: f64) -> Option<(Vec3, Quat)> {
        let first = self.samples.front()?;
        let last = self.samples.back()?;
        if view_ms <= first.t_ms {
            return Some((first.pos, first.rot));
        }
        if view_ms >= last.t_ms {
            if self.samples.len() >= 2 {
                let prev = self.samples[self.samples.len() - 2];
                let dt = (last.t_ms - prev.t_ms).max(1e-3);
                let jump = (last.pos - prev.pos).length();
                if jump <= TELEPORT_SNAP_M {
                    let ahead = (view_ms - last.t_ms).min(MAX_EXTRAPOLATION_MS);
                    let vel = (last.pos - prev.pos) / dt as f32;
                    return Some((last.pos + vel * ahead as f32, last.rot));
                }
            }
            return Some((last.pos, last.rot));
        }
        let idx = self.samples.partition_point(|s| s.t_ms <= view_ms);
        let a = self.samples[idx - 1];
        let b = self.samples[idx];
        if (b.pos - a.pos).length() > TELEPORT_SNAP_M {
            return Some((b.pos, b.rot));
        }
        let t = ((view_ms - a.t_ms) / (b.t_ms - a.t_ms)) as f32;
        Some((a.pos.lerp(b.pos, t), a.rot.slerp(b.rot, t)))
    }
}

/// Client playback clock: renders `delay_ms` behind the newest server time and eases toward it.
#[derive(Clone, Copy, Debug)]
pub struct ViewClock {
    pub view_ms: f64,
    pub delay_ms: f64,
    primed: bool,
}

impl ViewClock {
    pub fn new(delay_ms: f64) -> Self {
        Self {
            view_ms: 0.0,
            delay_ms,
            primed: false,
        }
    }

    /// Advance by a real frame `dt_s`, then pull gently toward `latest_server_ms - delay`.
    pub fn advance(&mut self, dt_s: f64, latest_server_ms: f64) {
        let target = latest_server_ms - self.delay_ms;
        if !self.primed {
            self.view_ms = target;
            self.primed = true;
            return;
        }
        self.view_ms += dt_s * 1000.0;
        let err = target - self.view_ms;
        if err.abs() > 250.0 {
            self.view_ms = target;
        } else {
            self.view_ms += err * 0.1;
        }
    }
}

/// Everything a client keeps about replicated entities beyond their latest state.
#[derive(Clone, Debug, Default)]
pub struct ClientEntityView {
    pub interp: HashMap<u32, InterpBuffer>,
    pub dormant: HashSet<u32>,
    /// Mesh asset paths; `def_id` N maps to element N-1.
    pub mesh_table: Vec<String>,
}

impl ClientEntityView {
    pub fn record(&mut self, t_ms: f64, e: &ReplEntity) {
        self.interp
            .entry(e.id)
            .or_default()
            .push(t_ms, e.pos_m(), e.rot());
        self.dormant.remove(&e.id);
    }

    pub fn forget(&mut self, id: u32) {
        self.interp.remove(&id);
        self.dormant.remove(&id);
    }

    pub fn pose(&self, id: u32, view_ms: f64) -> Option<(Vec3, Quat)> {
        self.interp.get(&id)?.sample(view_ms)
    }
}

/// Plain map alias used by tests/benchmarks that only need client-side known state.
pub type EntityMap = BTreeMap<u32, ReplEntity>;

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(id: u32, x: f32, z: f32) -> ReplEntity {
        ReplEntity::new(id, 0, Vec3::new(x, 0.0, z))
    }

    fn obs(id: u32, x: f32, z: f32) -> Vec<(u32, Vec3, usize)> {
        vec![(id, Vec3::new(x, 0.0, z), usize::MAX)]
    }

    #[test]
    fn quaternion_packing_is_accurate_for_any_orientation() {
        for i in 0..200 {
            let a = i as f32 * 0.37;
            let q = Quat::from_euler(glam::EulerRot::YXZ, a, a * 0.5 - 1.0, a * 0.25);
            let r = unpack_quat(pack_quat(q));
            assert!(q.angle_between(r) < 0.004, "angle error too large at {i}");
        }
        assert!(Quat::IDENTITY.angle_between(unpack_quat(pack_quat(Quat::IDENTITY))) < 1e-3);
    }

    #[test]
    fn records_round_trip() {
        let mut e = ent(70_000, -123.456, 987.654);
        e.def_id = 3;
        e.owner_client = 9;
        e.flags = ENT_FLAG_TEAM_ONLY;
        e.team = 2;
        e.scale_milli = 1500;
        e.anim = 41;
        e.cull_m = 90;
        e.priority = 24;
        e.set_rot(Quat::from_rotation_y(1.0));
        let mut buf = Vec::new();
        write_spawn(&mut buf, &e);
        let mut pos = 0;
        assert_eq!(read_spawn(&buf, &mut pos).unwrap(), e);
        assert_eq!(pos, buf.len());

        let mut moved = e;
        moved.pos_mm = [1, 2, 3];
        moved.anim = 7;
        let mut buf = Vec::new();
        write_update(&mut buf, &moved);
        let mut pos = 0;
        let got = read_update(&buf, &mut pos, |id| (id == e.id).then_some(e))
            .unwrap()
            .unwrap();
        assert_eq!((got.pos_mm, got.anim), ([1, 2, 3], 7));
        assert_eq!(got.def_id, 3, "static fields come from the known copy");
        assert!(buf.len() <= 24, "update record stays small: {}", buf.len());
        assert!(read_spawn(&buf[..3], &mut 0).is_err());
    }

    #[test]
    fn grid_queries_only_nearby_cells() {
        let mut g: InterestGrid = InterestGrid::new(10.0);
        for i in 0..1000u32 {
            g.upsert(i, Vec3::new((i % 100) as f32 * 10.0, 0.0, (i / 100) as f32 * 10.0));
        }
        let mut out = Vec::new();
        g.query_cells(Vec3::new(0.0, 0.0, 0.0), 15.0, &mut out);
        assert!(!out.is_empty() && out.len() < 40, "got {}", out.len());
        g.upsert(0, Vec3::new(5000.0, 0.0, 5000.0));
        out.clear();
        g.query_cells(Vec3::new(0.0, 0.0, 0.0), 15.0, &mut out);
        assert!(!out.contains(&0));
        g.remove(0);
        assert_eq!(g.len(), 999);
    }

    #[test]
    fn graph_spawns_in_range_updates_changes_and_despawns_on_leave() {
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        let mut g = ReplicationGraph::new(GraphConfig::default());
        g.add_client(1, 0);
        ents.insert(1, ent(1, 50.0, 0.0)); // in range
        ents.insert(2, ent(2, 5000.0, 0.0)); // far away
        let p = g.plan_tick(1, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].spawns, vec![1]);
        assert!(g.is_known(1, 1) && !g.is_known(1, 2));

        // Nothing changed: the next tick is empty and costs no candidate evaluations.
        let evaluated = g.stats.candidates_evaluated;
        let p = g.plan_tick(2, &ents, &obs(1, 0.0, 0.0));
        assert!(p[&1].spawns.is_empty() && p[&1].updates.is_empty());
        assert_eq!(g.stats.candidates_evaluated, evaluated);

        ents.get_mut(&1).unwrap().pos_mm[0] += 1000;
        let p = g.plan_tick(3, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].updates, vec![1]);

        // The entity walks out of range.
        ents.get_mut(&1).unwrap().pos_mm[0] = 9_000_000;
        let p = g.plan_tick(4, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].despawns, vec![1]);
        assert!(!g.is_known(1, 1));

        // The client walks to the far entity.
        let p = g.plan_tick(5, &ents, &obs(1, 5000.0, 0.0));
        assert!(p[&1].spawns.contains(&2));

        // Removal from the world despawns for the client.
        ents.remove(&2);
        let p = g.plan_tick(6, &ents, &obs(1, 5000.0, 0.0));
        assert_eq!(p[&1].despawns, vec![2]);
    }

    #[test]
    fn per_entity_cull_always_relevant_and_team_rules() {
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        let mut short = ent(1, 300.0, 0.0);
        short.cull_m = 20; // short cull distance: invisible from 300 m
        let mut long = ent(2, 700.0, 0.0);
        long.cull_m = 900;
        let mut always = ent(3, 9000.0, 0.0);
        always.flags = ENT_FLAG_ALWAYS_RELEVANT;
        let mut team_a = ent(4, 10.0, 0.0);
        team_a.flags = ENT_FLAG_TEAM_ONLY;
        team_a.team = 1;
        for e in [short, long, always, team_a] {
            ents.insert(e.id, e);
        }
        let mut g = ReplicationGraph::new(GraphConfig::default());
        g.add_client(1, 0);
        g.add_client(2, 1);
        let observers = vec![(1, Vec3::ZERO, usize::MAX), (2, Vec3::ZERO, usize::MAX)];
        g.plan_tick(1, &ents, &observers);
        assert!(!g.is_known(1, 1), "short cull entity hidden at 300 m");
        assert!(g.is_known(1, 2), "long cull entity visible at 700 m");
        assert!(g.is_known(1, 3), "always relevant entity visible at 9 km");
        assert!(!g.is_known(1, 4), "team-only entity hidden from team 0");
        assert!(g.is_known(2, 4), "team-only entity visible to its own team");
    }

    #[test]
    fn owner_always_gets_its_entity() {
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        let mut e = ent(1, 8000.0, 0.0);
        e.owner_client = 7;
        ents.insert(1, e);
        let mut g = ReplicationGraph::new(GraphConfig::default());
        g.add_client(7, 0);
        g.add_client(8, 0);
        let o = vec![(7, Vec3::ZERO, usize::MAX), (8, Vec3::ZERO, usize::MAX)];
        g.plan_tick(1, &ents, &o);
        assert!(g.is_known(7, 1) && !g.is_known(8, 1));
    }

    #[test]
    fn idle_entities_go_dormant_cost_nothing_and_wake_on_change() {
        let cfg = GraphConfig {
            dormancy_ticks: 10,
            bytes_per_client_tick: 100_000,
            ..Default::default()
        };
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        for i in 1..=50 {
            ents.insert(i, ent(i, i as f32, 0.0));
        }
        let mut g = ReplicationGraph::new(cfg);
        g.add_client(1, 0);
        let p = g.plan_tick(1, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].spawns.len(), 50);
        let mut notified = 0;
        for t in 2..=20 {
            let p = g.plan_tick(t, &ents, &obs(1, 0.0, 0.0));
            notified += p[&1].dormant.len();
        }
        assert_eq!(g.dormant_count(), 50);
        assert_eq!(notified, 50, "the client is told once per entity");
        let evaluated = g.stats.candidates_evaluated;
        for t in 21..=60 {
            g.plan_tick(t, &ents, &obs(1, 0.0, 0.0));
        }
        assert_eq!(g.stats.candidates_evaluated, evaluated, "dormant entities cost nothing");
        ents.get_mut(&7).unwrap().anim = 3;
        let p = g.plan_tick(61, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].updates, vec![7]);
        assert_eq!(g.dormant_count(), 49);
    }

    #[test]
    fn byte_budget_is_respected_and_nothing_starves() {
        let cfg = GraphConfig {
            bytes_per_client_tick: 300,
            ..Default::default()
        };
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        for i in 1..=100 {
            ents.insert(i, ent(i, (i % 10) as f32 * 3.0, (i / 10) as f32 * 3.0));
        }
        let mut g = ReplicationGraph::new(cfg);
        g.add_client(1, 0);
        let mut seen = HashSet::new();
        let mut ticks = 0;
        while seen.len() < 100 && ticks < 200 {
            ticks += 1;
            let p = g.plan_tick(ticks, &ents, &obs(1, 0.0, 0.0));
            let n = p[&1].spawns.len() + p[&1].updates.len();
            assert!(n * 20 <= 300 + 20, "budget exceeded: {n} records");
            seen.extend(p[&1].spawns.iter().copied());
        }
        assert_eq!(seen.len(), 100, "every entity eventually replicates");
        assert!(ticks >= 100 * 30 / 300, "budget actually limited the rate");
        assert!(g.stats.deferred_by_budget > 0);
    }

    #[test]
    fn zero_budget_holds_data_until_the_link_recovers() {
        let mut ents: TrackedMap<u32, ReplEntity> = TrackedMap::default();
        ents.insert(1, ent(1, 1.0, 1.0));
        let mut g = ReplicationGraph::new(GraphConfig::default());
        g.add_client(1, 0);
        let held = vec![(1, Vec3::ZERO, 0usize)];
        let p = g.plan_tick(1, &ents, &held);
        assert!(p[&1].spawns.is_empty() && g.pending_count(1) == 1);
        let p = g.plan_tick(2, &ents, &obs(1, 0.0, 0.0));
        assert_eq!(p[&1].spawns, vec![1]);
    }

    #[test]
    fn interpolation_blends_extrapolates_and_snaps_teleports() {
        let mut b = InterpBuffer::default();
        for i in 0..5 {
            b.push(i as f64 * 100.0, Vec3::new(i as f32 * 10.0, 0.0, 0.0), Quat::IDENTITY);
        }
        // Halfway between samples 1 and 2.
        let (p, _) = b.sample(150.0).unwrap();
        assert!((p.x - 15.0).abs() < 1e-4);
        // Past the newest sample: moves on along the last velocity (100 m/s) but only so far.
        let (p, _) = b.sample(450.0).unwrap();
        assert!((p.x - 45.0).abs() < 1e-3);
        let (p, _) = b.sample(10_000.0).unwrap();
        assert!((p.x - (40.0 + 0.2 * 100.0)).abs() < 1e-3, "extrapolation is bounded: {}", p.x);
        // Before the oldest sample: hold it.
        assert_eq!(b.sample(-5.0).unwrap().0.x, 0.0);
        // Late and duplicate samples are ignored.
        let n = b.len();
        b.push(300.0, Vec3::splat(99.0), Quat::IDENTITY);
        assert_eq!(b.len(), n);
        // A teleport is not blended.
        b.push(500.0, Vec3::new(500.0, 0.0, 0.0), Quat::IDENTITY);
        let (p, _) = b.sample(450.0).unwrap();
        assert_eq!(p.x, 500.0);
    }

    #[test]
    fn view_clock_trails_the_server_and_converges() {
        let mut c = ViewClock::new(100.0);
        let mut server_ms = 1000.0;
        c.advance(0.0, server_ms);
        assert_eq!(c.view_ms, 900.0);
        let mut worst: f64 = 0.0;
        for _ in 0..600 {
            server_ms += 1000.0 / 60.0;
            c.advance(1.0 / 60.0, server_ms);
            worst = worst.max((server_ms - c.view_ms - 100.0).abs());
        }
        assert!(worst < 1.0, "view clock stays locked to the server: {worst}");
        // A 1-second stall in the feed resynchronizes instead of drifting.
        server_ms += 1000.0;
        c.advance(1.0 / 60.0, server_ms);
        assert!((server_ms - c.view_ms - 100.0).abs() < 1e-6);
    }
}
