//! Interest-managed entity replication, snapshot interpolation, automatic prediction, typed RPC
//! transport and scene projection for the ETAS session (`net.replication`, `net.relevancy`,
//! `net.dormancy`, `net.interpolation`, `net.network_prediction`, `net.rpcs`).
//!
//! This is a child module of `etas_session` so it can use the session's private link and client
//! state directly; the wire framing, encryption and reliable channels are the session's own.

use super::*;
use crate::net_replication::{
    read_id_list, read_spawn, read_update, write_id_list, write_spawn, write_update,
    ClientEntityView, ClientPlan, ErrorSmoother, GraphConfig, InboundRpc, InterestGrid,
    InterpBuffer, PredictStepFn, PredictedRegistry, PredictedStates, ReplEntity,
    ReplicationGraph, RpcCallContext, RpcChannel, RpcDirection, RpcRateLimiter, RpcRegistry,
    TrackedMap, ViewClock, ENT_FLAG_HIDDEN,
};
use crate::net_replication::{read_varint_u64, write_varint_u64};
use crate::world_doc::SmartAnimComponent;
use glam::{Mat4, Quat};

pub(super) const MSG_ENTITY_SPAWN: u8 = 10;
pub(super) const MSG_ENTITY_UPDATE: u8 = 11;
pub(super) const MSG_ENTITY_REMOVE: u8 = 12;
pub(super) const MSG_ENTITY_DORMANT: u8 = 13;
pub(super) const MSG_MESH_TABLE: u8 = 14;
pub(super) const MSG_PREDICTED_STATE: u8 = 15;
pub(super) const MSG_CUSTOM_RPC: u8 = 16;

/// Largest entity message body; keeps every datagram under the MTU after framing + AEAD.
const ENTITY_MSG_BODY_MAX: usize = 880;
/// Reliable backlog (messages) above which a client gets no new entity data this tick.
const ENTITY_BACKLOG_LIMIT: usize = 96;
/// Legacy world objects closer than this to the local actor get a scene node.
pub const OBJECT_VIEW_RADIUS_M: f32 = 300.0;

// ===========================================================================
// Server
// ===========================================================================

/// Per-server replication state (entity graph, RPC registry, prediction registry).
pub struct ServerRepl {
    pub graph: ReplicationGraph,
    pub rpc_registry: RpcRegistry,
    pub predicted: PredictedRegistry,
    pub(super) rpc_limiter: RpcRateLimiter,
    pub(super) inbound: Vec<InboundRpc>,
    pub(super) mesh_table: Vec<String>,
    pub(super) published: BTreeSet<u32>,
    /// Entity bytes queued to clients (payload, before framing) since start.
    pub entity_bytes_sent: u64,
    pub rpc_rejected: u64,
}

impl Default for ServerRepl {
    fn default() -> Self {
        Self {
            graph: ReplicationGraph::new(GraphConfig::default()),
            rpc_registry: RpcRegistry::default(),
            predicted: PredictedRegistry::default(),
            rpc_limiter: RpcRateLimiter::default(),
            inbound: Vec::new(),
            mesh_table: Vec::new(),
            published: BTreeSet::new(),
            entity_bytes_sent: 0,
            rpc_rejected: 0,
        }
    }
}

/// Replication bookkeeping kept per connected client.
#[derive(Default)]
pub(super) struct PerClientRepl {
    pub ready: bool,
    pub predicted_dirty: bool,
    pub actor_sent_stamp: HashMap<u32, u64>,
}

fn entity_msg(tag: u8, tick: u32, count: usize, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(body.len() + 8);
    m.push(tag);
    m.extend_from_slice(&tick.to_le_bytes());
    write_varint_u64(&mut m, count as u64);
    m.extend_from_slice(body);
    m
}

/// Serialize one client's plan into reliable messages no larger than `ENTITY_MSG_BODY_MAX`.
pub(super) fn encode_entity_plan(
    tick: u32,
    plan: &ClientPlan,
    entities: &TrackedMap<u32, ReplEntity>,
) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (tag, ids) in [
        (MSG_ENTITY_SPAWN, &plan.spawns),
        (MSG_ENTITY_UPDATE, &plan.updates),
    ] {
        let mut body = Vec::new();
        let mut count = 0usize;
        for id in ids {
            let Some(e) = entities.get(id) else { continue };
            if tag == MSG_ENTITY_SPAWN {
                write_spawn(&mut body, e);
            } else {
                write_update(&mut body, e);
            }
            count += 1;
            if body.len() >= ENTITY_MSG_BODY_MAX {
                out.push(entity_msg(tag, tick, count, &body));
                body.clear();
                count = 0;
            }
        }
        if count > 0 {
            out.push(entity_msg(tag, tick, count, &body));
        }
    }
    for (tag, ids) in [
        (MSG_ENTITY_REMOVE, &plan.despawns),
        (MSG_ENTITY_DORMANT, &plan.dormant),
    ] {
        for chunk in ids.chunks(128) {
            let mut m = vec![tag];
            m.extend_from_slice(&tick.to_le_bytes());
            write_id_list(&mut m, chunk);
            out.push(m);
        }
    }
    out
}

impl<T: EtasTransport> EtasServer<T> {
    /// Mirror the scene's replicated entities into the interest-managed entity set. Only entities
    /// whose state actually changed are re-stamped, so a resting scene costs nothing per tick.
    /// Returns the number of replicated entities.
    pub fn publish_scene(&mut self, scene: &UnifiedScene) -> usize {
        let mut live: BTreeSet<u32> = BTreeSet::new();
        for ent in scene.entities.values() {
            let replicated = ent.network.as_ref().is_some_and(|n| n.replicated);
            let dynamic_body = ent
                .physics
                .as_ref()
                .is_some_and(|p| p.body_type.eq_ignore_ascii_case("dynamic"));
            if !(replicated || dynamic_body) {
                continue;
            }
            let Ok(id) = u32::try_from(ent.id.0) else {
                continue;
            };
            if id == 0 {
                continue;
            }
            live.insert(id);
            let m = Mat4::from_cols_array_2d(&ent.world_matrix);
            let (scale, rot, pos) = m.to_scale_rotation_translation();
            let mut e = ReplEntity::new(id, 0, pos);
            e.set_rot(rot);
            e.scale_milli = ((scale.x + scale.y + scale.z) / 3.0 * 1000.0)
                .round()
                .clamp(1.0, 65_000.0) as u16;
            e.owner_client = ent.network.as_ref().map_or(0, |n| n.owner_peer);
            if !ent.visible {
                e.flags |= ENT_FLAG_HIDDEN;
            }
            self.world.entities.insert_if_changed(id, e);
        }
        let gone: Vec<u32> = self.repl.published.difference(&live).copied().collect();
        for id in gone {
            self.world.entities.remove(&id);
        }
        self.repl.published = live;
        self.repl.published.len()
    }

    /// Register a mesh asset path clients can instantiate for server-spawned entities.
    /// Returns the `def_id` to put in [`ReplEntity::def_id`].
    pub fn register_mesh(&mut self, asset_path: &str) -> u16 {
        if let Some(i) = self.repl.mesh_table.iter().position(|p| p == asset_path) {
            return (i + 1) as u16;
        }
        self.repl.mesh_table.push(asset_path.to_string());
        let idx = self.repl.mesh_table.len() - 1;
        let msg = encode_mesh_chunk(idx, &self.repl.mesh_table[idx..=idx]);
        for c in self.clients.values_mut() {
            if c.repl.ready {
                let _ = c.link.queue_reliable_ordered(msg.clone());
            }
        }
        (idx + 1) as u16
    }

    /// Declare a replicated component as predicted: clients step it automatically on input and
    /// roll back when the server disagrees. Predicted components are owner-only by construction.
    pub fn register_predicted(
        &mut self,
        mut def: crate::net_replication::ComponentReplicationDef,
        step: PredictStepFn,
    ) {
        def.owner_only = true;
        self.repl.predicted.register(def.type_id, step);
        self.world.schema.register(def);
    }

    /// Validated RPC calls waiting for game code (drains the queue).
    pub fn take_inbound_rpcs(&mut self) -> Vec<InboundRpc> {
        std::mem::take(&mut self.repl.inbound)
    }

    /// Call a server-to-client or multicast RPC. `target = None` means every connected client.
    pub fn send_custom_rpc(
        &mut self,
        target: Option<u32>,
        rpc_id: u16,
        payload: &[u8],
    ) -> Result<(), String> {
        let def = self
            .repl
            .rpc_registry
            .validate_outbound_server(rpc_id, payload)?
            .clone();
        if target.is_none() && def.direction == RpcDirection::ServerToClient {
            return Err(format!("rpc '{}' targets a single client", def.name));
        }
        let msg = encode_custom_rpc(rpc_id, 0, payload);
        let peers: Vec<PeerId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.repl.ready && target.is_none_or(|t| t == c.client_id))
            .map(|(p, _)| *p)
            .collect();
        for peer in peers {
            let Some(c) = self.clients.get_mut(&peer) else {
                continue;
            };
            let ok = match def.channel {
                RpcChannel::ReliableOrdered => c.link.queue_reliable_ordered(msg.clone()),
                RpcChannel::ReliableUnordered => c.link.queue_reliable_bulk(msg.clone()),
                RpcChannel::Unreliable => c
                    .link
                    .send_unreliable(&mut self.transport, peer, msg.clone())
                    .is_ok(),
            };
            if !ok {
                c.overflowed = true;
            }
        }
        Ok(())
    }

    pub(super) fn on_client_ready(&mut self, peer: PeerId) {
        let Some(c) = self.clients.get_mut(&peer) else {
            return;
        };
        c.repl.ready = true;
        self.repl.graph.add_client(c.client_id, 0);
        let mut start = 0usize;
        while start < self.repl.mesh_table.len() {
            let mut end = start;
            let mut bytes = 0usize;
            while end < self.repl.mesh_table.len() && bytes + self.repl.mesh_table[end].len() < 800
            {
                bytes += self.repl.mesh_table[end].len() + 2;
                end += 1;
            }
            if end == start {
                end += 1;
            }
            let msg = encode_mesh_chunk(start, &self.repl.mesh_table[start..end]);
            let _ = c.link.queue_reliable_ordered(msg);
            start = end;
        }
    }

    pub(super) fn on_client_removed(&mut self, client_id: u32) {
        self.repl.graph.remove_client(client_id);
        self.repl.rpc_limiter.forget_client(client_id);
    }

    /// Plan and queue this snapshot tick's entity traffic for every ready client.
    pub(super) fn send_entity_updates(&mut self) {
        let mut observers: Vec<(u32, Vec3, usize)> = Vec::with_capacity(self.clients.len());
        for c in self.clients.values() {
            if !c.repl.ready {
                continue;
            }
            let pos = self
                .world
                .actors
                .get(&c.entity_id)
                .map_or(Vec3::ZERO, ReplicatedActor::pos_m);
            let budget = if c.link.ordered.send_queue.len() > ENTITY_BACKLOG_LIMIT {
                0
            } else {
                usize::MAX
            };
            observers.push((c.client_id, pos, budget));
        }
        if observers.is_empty() {
            return;
        }
        let plans = self
            .repl
            .graph
            .plan_tick(self.server_tick, &self.world.entities, &observers);
        let consumed = self.repl.graph.consumed_stamp();
        for c in self.clients.values_mut() {
            let Some(plan) = plans.get(&c.client_id) else {
                continue;
            };
            for msg in encode_entity_plan(self.server_tick, plan, &self.world.entities) {
                self.repl.entity_bytes_sent += msg.len() as u64;
                if !c.link.queue_reliable_ordered(msg) {
                    c.overflowed = true;
                    break;
                }
            }
        }
        self.world.entities.prune_tombstones(consumed);
    }

    /// Run the registered predicted steps for an input the server just accepted.
    pub(super) fn step_predicted_for(&mut self, entity_id: u32, input: &PlayerInputCmd) {
        if self.repl.predicted.is_empty() {
            return;
        }
        let types: Vec<u16> = self.repl.predicted.type_ids().collect();
        let mut stepped = false;
        for t in types {
            if let (Some(step), Some(entry)) = (
                self.repl.predicted.get(t),
                self.world.custom_components.get_mut(&(entity_id, t)),
            ) {
                step(&mut entry.payload, input, self.tick_dt);
                entry.revision = entry.revision.wrapping_add(1);
                stepped = true;
            }
        }
        if stepped {
            for c in self.clients.values_mut() {
                if c.entity_id == entity_id {
                    c.repl.predicted_dirty = true;
                }
            }
        }
    }

    /// Send each owner the authoritative value of its predicted components, tagged with the last
    /// input tick the server applied, so the client can compare against its own prediction.
    pub(super) fn send_predicted_states(&mut self) {
        if self.repl.predicted.is_empty() {
            return;
        }
        let peers: Vec<PeerId> = self
            .clients
            .iter()
            .filter(|(_, c)| c.repl.predicted_dirty && c.repl.ready)
            .map(|(p, _)| *p)
            .collect();
        for peer in peers {
            let Some(c) = self.clients.get_mut(&peer) else {
                continue;
            };
            c.repl.predicted_dirty = false;
            let mut m = vec![MSG_PREDICTED_STATE];
            m.extend_from_slice(&self.server_tick.to_le_bytes());
            m.extend_from_slice(&c.last_input_tick.to_le_bytes());
            let mut entries = 0u8;
            let mut body = Vec::new();
            for t in self.repl.predicted.type_ids() {
                if let Some(e) = self.world.custom_components.get(&(c.entity_id, t)) {
                    body.extend_from_slice(&t.to_le_bytes());
                    body.extend_from_slice(&(e.payload.len() as u16).to_le_bytes());
                    body.extend_from_slice(&e.payload);
                    entries += 1;
                }
            }
            if entries == 0 {
                continue;
            }
            m.push(entries);
            m.extend_from_slice(&body);
            let _ = c.link.send_unreliable(&mut self.transport, peer, m);
        }
    }

    /// Validate and queue an inbound custom RPC call from `peer`.
    pub(super) fn handle_custom_rpc(
        &mut self,
        peer: PeerId,
        rpc_id: u16,
        call_id: u32,
        payload: &[u8],
    ) {
        let Some(c) = self.clients.get(&peer) else {
            return;
        };
        let ctx = RpcCallContext {
            client_id: c.client_id,
            entity_id: c.entity_id,
            privileged: c.privileged,
        };
        let verdict = self
            .repl
            .rpc_registry
            .validate_inbound(&ctx, rpc_id, payload)
            .and_then(|def| {
                if self
                    .repl
                    .rpc_limiter
                    .allow(ctx.client_id, def, self.server_tick)
                {
                    Ok(def.clone())
                } else {
                    Err(format!("rpc '{}' rate limit exceeded", def.name))
                }
            });
        match verdict {
            Ok(def) => {
                let args =
                    crate::net_replication::decode_args(&def.args, payload).unwrap_or_default();
                if self.repl.inbound.len() < 4096 {
                    self.repl.inbound.push(InboundRpc {
                        client_id: ctx.client_id,
                        entity_id: ctx.entity_id,
                        rpc_id,
                        args,
                    });
                }
                if def.channel != RpcChannel::Unreliable {
                    self.queue_custom_ack(peer, call_id, true, String::new());
                }
            }
            Err(reason) => {
                self.repl.rpc_rejected += 1;
                self.cheat_rejections = self.cheat_rejections.saturating_add(1);
                self.queue_custom_ack(peer, call_id, false, reason);
            }
        }
    }

    fn queue_custom_ack(&mut self, peer: PeerId, call_id: u32, accepted: bool, reason: String) {
        if call_id == 0 {
            return;
        }
        if let Some(c) = self.clients.get_mut(&peer) {
            let ack = ServerEvent::RpcAck {
                rpc_id: call_id,
                accepted,
                reason,
            };
            if !c.link.queue_reliable_ordered(encode_server_event_msg(&ack)) {
                c.overflowed = true;
            }
        }
    }

    pub fn entity_graph_stats(&self) -> crate::net_replication::GraphStats {
        self.repl.graph.stats
    }
}

fn encode_mesh_chunk(start: usize, paths: &[String]) -> Vec<u8> {
    let mut m = vec![MSG_MESH_TABLE];
    write_varint_u64(&mut m, start as u64);
    write_varint_u64(&mut m, paths.len() as u64);
    for p in paths {
        let b = p.as_bytes();
        let n = b.len().min(255);
        m.push(n as u8);
        m.extend_from_slice(&b[..n]);
    }
    m
}

fn encode_custom_rpc(rpc_id: u16, call_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(7 + payload.len());
    m.push(MSG_CUSTOM_RPC);
    m.extend_from_slice(&rpc_id.to_le_bytes());
    m.extend_from_slice(&call_id.to_le_bytes());
    m.extend_from_slice(payload);
    m
}

/// Actor-snapshot interest: whether an actor is inside `observer`'s radius (exact distance test).
pub(super) fn actor_in_range(a: &ReplicatedActor, observer: Vec3, radius_m: f32) -> bool {
    (a.pos_m() - observer).length_squared() <= radius_m * radius_m
}

// ===========================================================================
// Client
// ===========================================================================

/// Per-client replication state: entity view, interpolation, prediction, RPC inbox.
pub struct ClientRepl {
    pub view: ClientEntityView,
    pub clock: ViewClock,
    pub(super) actor_interp: HashMap<u32, InterpBuffer>,
    pub predicted: PredictedStates,
    pub predicted_registry: PredictedRegistry,
    pub smoother: ErrorSmoother,
    pub rpc_registry: RpcRegistry,
    pub(super) inbound: Vec<InboundRpc>,
    pub(super) latest_server_ms: f64,
    pub entity_messages: u64,
}

impl Default for ClientRepl {
    fn default() -> Self {
        Self {
            view: ClientEntityView::default(),
            clock: ViewClock::new(100.0),
            actor_interp: HashMap::new(),
            predicted: PredictedStates::default(),
            predicted_registry: PredictedRegistry::default(),
            smoother: ErrorSmoother::default(),
            rpc_registry: RpcRegistry::default(),
            inbound: Vec::new(),
            latest_server_ms: 0.0,
            entity_messages: 0,
        }
    }
}

impl<T: EtasTransport> EtasClient<T> {
    fn tick_ms(&self, tick: u32) -> f64 {
        f64::from(tick) * f64::from(self.tick_dt) * 1000.0
    }

    /// Mark a component predicted on this client (must match the server's registration).
    pub fn register_predicted(&mut self, type_id: u16, step: PredictStepFn) {
        self.repl.predicted_registry.register(type_id, step);
    }

    /// Advance the interpolation clock by a real frame time. Call once per rendered frame.
    pub fn advance_view(&mut self, dt_s: f32) {
        let latest = self.repl.latest_server_ms;
        self.repl.clock.advance(f64::from(dt_s), latest);
        self.repl.smoother.decay(dt_s);
    }

    /// Interpolated pose of a remote actor at the current view time.
    pub fn actor_pose(&self, id: u32) -> Option<(Vec3, Quat)> {
        self.repl
            .actor_interp
            .get(&id)?
            .sample(self.repl.clock.view_ms)
    }

    /// Interpolated pose of a replicated entity at the current view time.
    pub fn entity_pose(&self, id: u32) -> Option<(Vec3, Quat)> {
        self.repl.view.pose(id, self.repl.clock.view_ms)
    }

    /// Local actor position including the decaying visual correction offset.
    pub fn local_visual_pos(&self) -> Option<Vec3> {
        self.world
            .actors
            .get(&self.local_entity_id)
            .map(|a| a.pos_m() + self.repl.smoother.offset())
    }

    /// Current predicted bytes of a predicted component of the local entity.
    pub fn predicted_component(&self, type_id: u16) -> Option<&Vec<u8>> {
        self.repl.predicted.get(type_id)
    }

    pub fn prediction_stats(&self) -> crate::net_replication::PredictionStats {
        self.repl.predicted.stats
    }

    pub(super) fn record_remote_actor(&mut self, tick: u32, actor: &ReplicatedActor) {
        if actor.entity_id == self.local_entity_id {
            return;
        }
        let t = self.tick_ms(tick);
        self.repl.latest_server_ms = self.repl.latest_server_ms.max(t);
        self.repl
            .actor_interp
            .entry(actor.entity_id)
            .or_default()
            .push(t, actor.pos_m(), Quat::from_rotation_y(actor.yaw_rad()));
    }

    /// Step predicted components for an input the client is about to send.
    pub(super) fn predict_step(&mut self, input: &PlayerInputCmd) {
        if self.repl.predicted_registry.is_empty() {
            return;
        }
        let ids: Vec<u16> = self.repl.predicted_registry.type_ids().collect();
        for t in ids {
            if let Some(entry) = self.world.custom_components.get(&(self.local_entity_id, t)) {
                self.repl.predicted.adopt_if_missing(t, &entry.payload);
            }
        }
        let reg = self.repl.predicted_registry.clone();
        self.repl.predicted.step_all(&reg, input, self.tick_dt);
    }

    /// Smooth the correction produced when the authoritative actor state replaced the prediction.
    pub(super) fn smooth_actor_correction(&mut self, predicted_before: Vec3, corrected: Vec3) {
        let err = predicted_before - corrected;
        let mm = err.length() * 1000.0;
        let stats = &mut self.repl.predicted.stats;
        if mm > stats.max_actor_error_mm {
            stats.max_actor_error_mm = mm;
        }
        if mm >= 1.0 {
            stats.rollbacks += 1;
            if self.repl.smoother.add_error(err) {
                self.repl.predicted.stats.snaps += 1;
            }
        } else {
            stats.confirmed += 1;
        }
    }

    pub(super) fn handle_repl_message(&mut self, tag: u8, payload: &[u8]) {
        match tag {
            MSG_ENTITY_SPAWN | MSG_ENTITY_UPDATE => {
                if payload.len() < 6 {
                    return;
                }
                let tick = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                let t = self.tick_ms(tick);
                self.repl.latest_server_ms = self.repl.latest_server_ms.max(t);
                let mut pos = 5;
                let Ok(count) = read_varint_u64(payload, &mut pos) else {
                    return;
                };
                self.repl.entity_messages += 1;
                for _ in 0..count.min(512) {
                    if tag == MSG_ENTITY_SPAWN {
                        let Ok(e) = read_spawn(payload, &mut pos) else {
                            return;
                        };
                        self.repl.view.record(t, &e);
                        self.world.entities.insert(e.id, e);
                    } else {
                        let world = &self.world;
                        let Ok(upd) =
                            read_update(payload, &mut pos, |id| world.entities.get(&id).copied())
                        else {
                            return;
                        };
                        if let Some(e) = upd {
                            self.repl.view.record(t, &e);
                            self.world.entities.insert(e.id, e);
                        }
                    }
                }
            }
            MSG_ENTITY_REMOVE => {
                let mut pos = 5;
                if let Ok(ids) = read_id_list(payload, &mut pos) {
                    for id in ids {
                        self.world.entities.remove(&id);
                        self.repl.view.forget(id);
                    }
                }
            }
            MSG_ENTITY_DORMANT => {
                let mut pos = 5;
                if let Ok(ids) = read_id_list(payload, &mut pos) {
                    for id in ids {
                        self.repl.view.dormant.insert(id);
                    }
                }
            }
            MSG_MESH_TABLE => {
                let mut pos = 1;
                let (Ok(start), Ok(n)) = (
                    read_varint_u64(payload, &mut pos),
                    read_varint_u64(payload, &mut pos),
                ) else {
                    return;
                };
                let start = start as usize;
                if start > 4096 || n > 4096 {
                    return;
                }
                let table = &mut self.repl.view.mesh_table;
                if table.len() < start {
                    table.resize(start, String::new());
                }
                for i in 0..n as usize {
                    let Some(&len) = payload.get(pos) else { return };
                    pos += 1;
                    let Some(bytes) = payload.get(pos..pos + usize::from(len)) else {
                        return;
                    };
                    pos += usize::from(len);
                    let s = String::from_utf8_lossy(bytes).into_owned();
                    if start + i < table.len() {
                        table[start + i] = s;
                    } else {
                        table.push(s);
                    }
                }
            }
            MSG_PREDICTED_STATE => {
                if payload.len() < 10 {
                    return;
                }
                let acked = u32::from_le_bytes(payload[5..9].try_into().unwrap());
                let n = usize::from(payload[9]);
                let mut pos = 10;
                let reg = self.repl.predicted_registry.clone();
                for _ in 0..n {
                    let Some(h) = payload.get(pos..pos + 4) else {
                        return;
                    };
                    let type_id = u16::from_le_bytes([h[0], h[1]]);
                    let len = usize::from(u16::from_le_bytes([h[2], h[3]]));
                    pos += 4;
                    let Some(body) = payload.get(pos..pos + len) else {
                        return;
                    };
                    pos += len;
                    self.repl.predicted.adopt_if_missing(type_id, body);
                    self.repl.predicted.reconcile(
                        &reg,
                        type_id,
                        body,
                        acked,
                        &self.unacked_inputs,
                        self.tick_dt,
                    );
                }
            }
            MSG_CUSTOM_RPC => {
                if payload.len() < 7 {
                    return;
                }
                let rpc_id = u16::from_le_bytes([payload[1], payload[2]]);
                let body = &payload[7..];
                let Some(def) = self.repl.rpc_registry.get(rpc_id) else {
                    return;
                };
                if def.direction == RpcDirection::ClientToServer
                    || body.len() > usize::from(def.max_payload)
                {
                    return;
                }
                if let Ok(args) = crate::net_replication::decode_args(&def.args, body) {
                    if self.repl.inbound.len() < 1024 {
                        self.repl.inbound.push(InboundRpc {
                            client_id: self.client_id,
                            entity_id: self.local_entity_id,
                            rpc_id,
                            args,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// Call a client-to-server RPC. Returns the call id for [`EtasClient::rpc_results`].
    pub fn send_custom_rpc(&mut self, rpc_id: u16, payload: &[u8]) -> Result<u32, String> {
        let def = self
            .repl
            .rpc_registry
            .get(rpc_id)
            .ok_or_else(|| format!("unknown rpc {rpc_id}"))?
            .clone();
        if def.direction != RpcDirection::ClientToServer {
            return Err(format!("rpc '{}' is not client-callable", def.name));
        }
        if payload.len() > usize::from(def.max_payload) {
            return Err(format!("rpc '{}' payload too large", def.name));
        }
        crate::net_replication::decode_args(&def.args, payload)?;
        let call_id = self.next_rpc_id;
        self.next_rpc_id = self.next_rpc_id.wrapping_add(1).max(1);
        let msg = encode_custom_rpc(rpc_id, call_id, payload);
        let Some(link) = self.link.as_mut() else {
            return Err("not connected".into());
        };
        let ok = match def.channel {
            RpcChannel::ReliableOrdered => link.queue_reliable_ordered(msg),
            RpcChannel::ReliableUnordered => link.queue_reliable_bulk(msg),
            RpcChannel::Unreliable => link
                .send_unreliable(&mut self.transport, self.server_peer, msg)
                .is_ok(),
        };
        if ok {
            Ok(call_id)
        } else {
            Err("send queue full".into())
        }
    }

    /// RPC calls the server sent to this client (drains the queue).
    pub fn take_inbound_rpcs(&mut self) -> Vec<InboundRpc> {
        std::mem::take(&mut self.repl.inbound)
    }
}

// ===========================================================================
// Scene projection (EtasRuntimeHook)
// ===========================================================================

/// Hook-side projection state: spatial index of legacy world objects, spawned entity nodes.
pub(super) struct HookRepl {
    pub object_grid: InterestGrid<u64>,
    pub object_cursor: u64,
    pub last_observer_cell: Option<(i32, i32)>,
    pub entity_nodes: BTreeMap<u32, EntityId>,
    pub synced_entities: HashMap<u32, ReplEntity>,
    pub avatars_changed: bool,
    pub objects_visible: usize,
}

impl Default for HookRepl {
    fn default() -> Self {
        Self {
            object_grid: InterestGrid::new(64.0),
            object_cursor: 0,
            last_observer_cell: None,
            entity_nodes: BTreeMap::new(),
            synced_entities: HashMap::new(),
            avatars_changed: false,
            objects_visible: 0,
        }
    }
}

fn avatar_material_color(id: u32) -> [f32; 4] {
    // Golden-ratio hue spacing so adjacent player ids are visually distinct.
    let h = (id as f32 * 0.618_034).fract();
    let (r, g, b) = hsv_to_rgb(h, 0.55, 0.9);
    [r, g, b, 1.0]
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn set_pose(ent: &mut crate::world_doc::UnifiedEntity, pos: Vec3, rot: Quat, scale: f32) {
    ent.transform.translation = [pos.x, pos.y, pos.z];
    ent.transform.rotation = [rot.x, rot.y, rot.z, rot.w];
    ent.transform.scale = [scale, scale, scale];
}

fn character_component() -> SmartAnimComponent {
    SmartAnimComponent {
        enabled: true,
        preset: "biped_shooter".to_string(),
        ..Default::default()
    }
}

impl<T: EtasTransport> EtasRuntimeHook<T> {
    /// True once after a remote character appeared or vanished; the player rebuilds its animated
    /// character system when this is set.
    pub fn take_avatar_change(&mut self) -> bool {
        std::mem::take(&mut self.repl.avatars_changed)
    }

    /// Server roles: publish the scene's replicated entities (call once per simulated frame).
    pub fn publish_scene(&mut self, scene: &UnifiedScene) -> usize {
        match &mut self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => s.publish_scene(scene),
            EtasRole::Client(_) => 0,
        }
    }

    /// The authoritative server behind a listen or dedicated hook (seeding, RPC registration).
    pub fn server_mut(&mut self) -> Option<&mut EtasServer<T>> {
        match &mut self.role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => Some(&mut **s),
            EtasRole::Client(_) => None,
        }
    }

    /// The client behind a client hook (prediction and RPC registration, interpolated poses).
    pub fn client_mut(&mut self) -> Option<&mut EtasClient<T>> {
        match &mut self.role {
            EtasRole::Client(c) => Some(&mut **c),
            _ => None,
        }
    }

    /// Scene nodes currently instantiated for replicated entities and legacy world objects.
    pub fn entity_projection_count(&self) -> usize {
        self.repl.entity_nodes.len() + self.repl.objects_visible
    }

    pub(super) fn project_world(&mut self, scene: &mut UnifiedScene) {
        let Self {
            role,
            actor_entities,
            object_entities,
            vehicle_entities,
            ai_entities,
            last_weather_revision,
            repl,
            ..
        } = self;
        let (world, client): (&ReplicatedWorldState, Option<&EtasClient<T>>) = match &*role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => (&s.world, None),
            EtasRole::Client(c) => (&c.world, Some(&**c)),
        };
        let mesh_table: &[String] = match &*role {
            EtasRole::ListenServer(s) | EtasRole::DedicatedServer(s) => &s.repl.mesh_table,
            EtasRole::Client(c) => &c.repl.view.mesh_table,
        };
        let local_actor = match &*role {
            EtasRole::ListenServer(s) => s.host_entity_id(),
            EtasRole::DedicatedServer(_) => None,
            EtasRole::Client(c) => Some(c.local_entity_id),
        };
        let observer = local_actor
            .and_then(|id| world.actors.get(&id))
            .map_or(Vec3::ZERO, ReplicatedActor::pos_m);

        // ---- players / remote actors: real animated characters, interpolated ----
        let stale: Vec<u32> = actor_entities
            .keys()
            .copied()
            .filter(|id| !world.actors.contains_key(id))
            .collect();
        for id in stale {
            if let Some(eid) = actor_entities.remove(&id) {
                scene.delete(eid);
                repl.avatars_changed = true;
            }
        }
        for (&aid, actor) in world.actors.iter() {
            let eid = *actor_entities.entry(aid).or_insert_with(|| {
                let mat = scene.alloc_material(format!("EtasActorMat_{aid}"));
                if let Some(m) = scene.materials.get_mut(&mat) {
                    m.base_color = avatar_material_color(aid);
                    m.roughness = 0.6;
                }
                let e = scene.spawn(format!("EtasActor_{aid}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    ent.material = Some(mat);
                    ent.smart_anim = Some(character_component());
                }
                repl.avatars_changed = true;
                e
            });
            let facing = Quat::from_rotation_y(actor.yaw_rad());
            let (pos, rot) = match client {
                Some(c) if aid == c.local_entity_id => {
                    (c.local_visual_pos().unwrap_or_else(|| actor.pos_m()), facing)
                }
                Some(c) => c.actor_pose(aid).unwrap_or((actor.pos_m(), facing)),
                None => (actor.pos_m(), facing),
            };
            if let Some(ent) = scene.entities.get_mut(&eid) {
                set_pose(ent, pos, rot, 1.0);
            }
        }

        // ---- legacy world objects: spatial index + view radius, no count cap ----
        let mut dirty_objects: BTreeSet<u64> = BTreeSet::new();
        let cursor_before = repl.object_cursor;
        for (stamp, id) in world.world_objects.changed_since(cursor_before) {
            repl.object_cursor = repl.object_cursor.max(stamp);
            match world.world_objects.get(&id) {
                Some(o) => repl.object_grid.upsert(id, mm_to_meters(o.pos_mm)),
                None => repl.object_grid.remove(id),
            }
            dirty_objects.insert(id);
        }
        let cell = repl.object_grid.cell_of(observer);
        let moved = repl.last_observer_cell != Some(cell);
        if moved || !dirty_objects.is_empty() {
            repl.last_observer_cell = Some(cell);
            let mut cand: Vec<u64> = Vec::new();
            repl.object_grid
                .query_cells(observer, OBJECT_VIEW_RADIUS_M, &mut cand);
            let r2 = OBJECT_VIEW_RADIUS_M * OBJECT_VIEW_RADIUS_M;
            let visible: BTreeSet<u64> = cand
                .into_iter()
                .filter(|oid| {
                    world.world_objects.get(oid).is_some_and(|o| {
                        (mm_to_meters(o.pos_mm) - observer).length_squared() <= r2
                    })
                })
                .collect();
            let gone: Vec<u64> = object_entities
                .keys()
                .copied()
                .filter(|id| !visible.contains(id))
                .collect();
            for id in gone {
                if let Some(eid) = object_entities.remove(&id) {
                    scene.delete(eid);
                }
            }
            for &oid in &visible {
                let Some(obj) = world.world_objects.get(&oid) else {
                    continue;
                };
                let is_new = !object_entities.contains_key(&oid);
                if !is_new && !dirty_objects.contains(&oid) {
                    continue;
                }
                let eid = *object_entities.entry(oid).or_insert_with(|| {
                    let e = scene.spawn(format!("EtasObject_{oid}"));
                    if let Some(ent) = scene.entities.get_mut(&e) {
                        // The server's mesh table maps kind ids to cooked assets. A kind the game
                        // never registered has no known mesh, so the unit cube marks it.
                        let path = mesh_table
                            .get(usize::from(obj.kind_id).saturating_sub(1))
                            .filter(|p| !p.is_empty())
                            .cloned()
                            .unwrap_or_else(|| "primitive:cube".to_string());
                        ent.mesh = Some(MeshRef {
                            asset_path: path,
                            ..Default::default()
                        });
                    }
                    e
                });
                if let Some(ent) = scene.entities.get_mut(&eid) {
                    let p = mm_to_meters(obj.pos_mm);
                    let yaw = f32::from(obj.rot_yaw_q) / 65_535.0 * std::f32::consts::TAU;
                    set_pose(ent, p, Quat::from_rotation_y(yaw), 1.0);
                }
            }
            repl.objects_visible = object_entities.len();
        }

        // ---- interest-managed entities: real scene entities or server-spawned meshes ----
        let view_ms = client.map_or(0.0, |c| c.repl.clock.view_ms);
        let stale: Vec<u32> = repl
            .entity_nodes
            .keys()
            .copied()
            .filter(|id| !world.entities.contains_key(id))
            .collect();
        for id in stale {
            if let Some(eid) = repl.entity_nodes.remove(&id) {
                scene.delete(eid);
            }
        }
        repl.synced_entities
            .retain(|id, _| world.entities.contains_key(id));
        for (&id, e) in world.entities.iter() {
            if client.is_none() && e.def_id == 0 {
                continue; // the server's own scene is the source of truth for these
            }
            let dormant = client.is_some_and(|c| c.repl.view.dormant.contains(&id));
            if dormant && repl.synced_entities.get(&id) == Some(e) {
                continue;
            }
            let (pos, rot) = client
                .filter(|_| !dormant)
                .and_then(|c| c.repl.view.pose(id, view_ms))
                .unwrap_or((e.pos_m(), e.rot()));
            let target = if e.def_id == 0 {
                let sid = EntityId(u64::from(id));
                scene.entities.contains_key(&sid).then_some(sid)
            } else {
                None
            };
            let eid = match target {
                Some(t) => t,
                None => match repl.entity_nodes.get(&id) {
                    Some(&n) => n,
                    None => {
                        let path = (e.def_id != 0)
                            .then(|| mesh_table.get(usize::from(e.def_id) - 1))
                            .flatten()
                            .filter(|p| !p.is_empty())
                            .cloned();
                        let n = scene.spawn(format!("EtasEntity_{id}"));
                        if let (Some(ent), Some(path)) = (scene.entities.get_mut(&n), path) {
                            ent.mesh = Some(MeshRef {
                                asset_path: path,
                                ..Default::default()
                            });
                        }
                        repl.entity_nodes.insert(id, n);
                        n
                    }
                },
            };
            if let Some(ent) = scene.entities.get_mut(&eid) {
                set_pose(ent, pos, rot, e.scale());
                ent.visible = e.flags & ENT_FLAG_HIDDEN == 0;
            }
            repl.synced_entities.insert(id, *e);
        }

        // ---- vehicles ----
        let stale: Vec<u32> = vehicle_entities
            .keys()
            .copied()
            .filter(|id| !world.vehicles.contains_key(id))
            .collect();
        for id in stale {
            if let Some(eid) = vehicle_entities.remove(&id) {
                scene.delete(eid);
            }
        }
        for (&vid, v) in world.vehicles.iter() {
            let eid = *vehicle_entities.entry(vid).or_insert_with(|| {
                let e = scene.spawn(format!("EtasVehicle_{vid}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    let path = mesh_table
                        .get(usize::from(v.def_id).saturating_sub(1))
                        .filter(|p| !p.is_empty())
                        .cloned()
                        .unwrap_or_else(|| "primitive:cube".to_string());
                    ent.mesh = Some(MeshRef {
                        asset_path: path,
                        ..Default::default()
                    });
                    ent.transform.scale = [2.0, 1.2, 3.6];
                }
                e
            });
            if let Some(ent) = scene.entities.get_mut(&eid) {
                let p = mm_to_meters(v.pos_mm);
                ent.transform.translation = [p.x, p.y + 0.6, p.z];
                let q = Quat::from_rotation_y(f32::from(v.yaw_mrad) / 1000.0);
                ent.transform.rotation = [q.x, q.y, q.z, q.w];
            }
        }

        // ---- AI bodies: animated characters ----
        let stale: Vec<u32> = ai_entities
            .keys()
            .copied()
            .filter(|id| !world.ai_entities.contains_key(id))
            .collect();
        for id in stale {
            if let Some(eid) = ai_entities.remove(&id) {
                scene.delete(eid);
                repl.avatars_changed = true;
            }
        }
        for (&ai_id, ai) in world.ai_entities.iter() {
            let eid = *ai_entities.entry(ai_id).or_insert_with(|| {
                let e = scene.spawn(format!("EtasAi_{ai_id}"));
                if let Some(ent) = scene.entities.get_mut(&e) {
                    ent.smart_anim = Some(character_component());
                }
                repl.avatars_changed = true;
                e
            });
            if let Some(ent) = scene.entities.get_mut(&eid) {
                let p = mm_to_meters(ai.pos_mm);
                let q = Quat::from_rotation_y(f32::from(ai.yaw_mrad) / 1000.0);
                set_pose(ent, p, q, 1.0);
            }
        }

        // ---- weather ----
        if world.weather.revision != *last_weather_revision {
            *last_weather_revision = world.weather.revision;
            let preset = match world.weather.preset_id {
                0 => WeatherPreset::Clear,
                1 => WeatherPreset::PartlyCloudy,
                2 => WeatherPreset::Overcast,
                3 => WeatherPreset::Rain,
                4 => WeatherPreset::Thunderstorm,
                5 => WeatherPreset::Snow,
                6 => WeatherPreset::Blizzard,
                7 => WeatherPreset::Fog,
                _ => WeatherPreset::Sandstorm,
            };
            let mut ws = scene.weather.to_weather_system();
            ws.target = preset.target_profile();
            ws.current = preset.target_profile();
            scene.weather = WeatherState::from_weather_system(&ws);
        }
    }
}
