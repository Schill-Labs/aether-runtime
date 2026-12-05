//! End-to-end proofs for interest-managed game-state replication over ETAS: real scene entities
//! and characters on remote clients (no cube placeholders, no object cap), relevancy and
//! dormancy, snapshot interpolation, automatic prediction with rollback, and typed RPCs.
//!
//! Every test runs over `InMemoryNetwork` and is driven by explicit simulated ticks: no sleeps,
//! no wall-clock waits, and no dependence on the order in which clients join.

use aether_core::etas_net::{
    make_etas_world_object, EtasClient, EtasClientConfig, EtasFrameInput, EtasRuntimeHook,
    EtasServer, EtasServerConfig, EtasTransport, InMemoryNetwork, InMemoryTransport,
};
use aether_core::net_crypto::random_bytes_32;
use aether_core::net_replication::{
    ComponentReplicationDef, CustomComponentEntry, PlayerInputCmd, ReplEntity, RpcChannel,
    RpcDef, RpcDirection, RpcFieldType, RpcValue, ENT_FLAG_ALWAYS_RELEVANT,
};
use aether_core::world_doc::{EntityId, NetworkReplicationComponent, UnifiedScene};
use glam::{Mat4, Vec3};

const DT: f32 = 1.0 / 60.0;

fn client_cfg(key: [u8; 32], name: &str) -> EtasClientConfig {
    EtasClientConfig {
        session_key: key,
        expected_server_pub: None,
        player_name: name.to_string(),
        resume_token: None,
    }
}

/// A server and N clients on one in-memory network.
struct Sim {
    server: EtasServer<InMemoryTransport>,
    clients: Vec<EtasClient<InMemoryTransport>>,
}

impl Sim {
    fn new(n_clients: usize) -> Self {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let st = net.add_endpoint();
        let server_peer = EtasTransport::local_peer_id(&st);
        let server = EtasServer::new(st, EtasServerConfig::dedicated(key));
        let clients = (0..n_clients)
            .map(|i| {
                EtasClient::connect(
                    net.add_endpoint(),
                    server_peer,
                    client_cfg(key, &format!("p{i}")),
                )
            })
            .collect();
        Self { server, clients }
    }

    /// Complete every handshake and the join snapshot (counted loops only).
    fn join_all(&mut self) {
        for _ in 0..400 {
            self.server.pump_network_only();
            for c in &mut self.clients {
                c.poll();
            }
            if self.clients.iter().all(EtasClient::is_connected) && self.server.all_clients_idle()
            {
                break;
            }
        }
        assert!(
            self.clients.iter().all(EtasClient::is_connected),
            "every client must finish the handshake and join snapshot"
        );
        // One more settle so the server has seen each SnapshotComplete.
        for _ in 0..10 {
            self.server.pump_network_only();
            for c in &mut self.clients {
                c.poll();
            }
        }
    }

    /// One 60 Hz server tick, then every client drains its socket and renders one frame.
    fn step(&mut self) {
        self.server.tick_once();
        for c in &mut self.clients {
            c.poll();
            c.poll();
            c.advance_view(DT);
        }
    }

    fn run(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.step();
        }
    }
}

fn ent_at(id: u32, x: f32, z: f32) -> ReplEntity {
    ReplEntity::new(id, 0, Vec3::new(x, 0.0, z))
}

// ---------------------------------------------------------------------------
// Replication of real scene entities, no cap
// ---------------------------------------------------------------------------

fn build_scene(n: u32) -> UnifiedScene {
    let mut scene = UnifiedScene::new("W");
    for i in 0..n {
        let id = scene.spawn(format!("Prop_{i}"));
        let ent = scene.entities.get_mut(&id).unwrap();
        ent.network = Some(NetworkReplicationComponent {
            replicated: true,
            ..Default::default()
        });
        let p = Vec3::new((i % 40) as f32 * 4.0 - 80.0, 0.0, (i / 40) as f32 * 4.0 - 80.0);
        ent.transform.translation = [p.x, p.y, p.z];
        ent.world_matrix = Mat4::from_translation(p).to_cols_array_2d();
    }
    scene
}

#[test]
fn thirteen_hundred_scene_entities_and_remote_characters_reach_both_clients() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let st = net.add_endpoint();
    let server_peer = EtasTransport::local_peer_id(&st);
    let mut server = EtasRuntimeHook::dedicated_server_with_transport(st, key, false);
    let mut a = EtasRuntimeHook::client_with_transport(
        net.add_endpoint(),
        server_peer,
        client_cfg(key, "A"),
    );
    let mut b = EtasRuntimeHook::client_with_transport(
        net.add_endpoint(),
        server_peer,
        client_cfg(key, "B"),
    );
    let mut s_scene = build_scene(1300);
    let mut a_scene = build_scene(1300);
    let mut b_scene = build_scene(1300);

    for _ in 0..600 {
        server.tick_scene(DT, EtasFrameInput::default(), &mut s_scene).unwrap();
        a.tick_scene(DT, EtasFrameInput::default(), &mut a_scene).unwrap();
        b.tick_scene(DT, EtasFrameInput::default(), &mut b_scene).unwrap();
    }

    // Scene entities were never moved locally on the clients, so a matching transform can only
    // have come over the wire: every one of the 1,300 (far above the old 256 cap).
    for (scene, name) in [(&a_scene, "A"), (&b_scene, "B")] {
        let mut matched = 0;
        for (id, se) in &s_scene.entities {
            if se.name.starts_with("Prop_") {
                let ce = scene.entities.get(id).unwrap();
                if ce.transform.translation == se.transform.translation && ce.name == se.name {
                    matched += 1;
                }
            }
        }
        assert_eq!(matched, 1300, "client {name} must hold every scene entity");
    }

    // Move one server prop: both clients follow (state changes are tracked automatically).
    let victim = EntityId(5);
    s_scene.entities.get_mut(&victim).unwrap().world_matrix =
        Mat4::from_translation(Vec3::new(30.0, 2.0, 30.0)).to_cols_array_2d();
    for _ in 0..200 {
        server.tick_scene(DT, EtasFrameInput::default(), &mut s_scene).unwrap();
        a.tick_scene(DT, EtasFrameInput::default(), &mut a_scene).unwrap();
        b.tick_scene(DT, EtasFrameInput::default(), &mut b_scene).unwrap();
    }
    for scene in [&a_scene, &b_scene] {
        let t = scene.entities.get(&victim).unwrap().transform.translation;
        assert!((t[0] - 30.0).abs() < 0.01 && (t[2] - 30.0).abs() < 0.01, "moved prop: {t:?}");
    }

    // Remote players are animated characters, not cubes.
    for (scene, own) in [(&a_scene, &a), (&b_scene, &b)] {
        let avatars: Vec<_> = scene
            .entities
            .values()
            .filter(|e| e.name.starts_with("EtasActor_"))
            .collect();
        assert_eq!(avatars.len(), 2, "both players visible in every client scene");
        assert!(own.world().actors.len() == 2);
        for av in avatars {
            assert!(av.mesh.is_none(), "no placeholder mesh on a character");
            let sa = av.smart_anim.as_ref().expect("animated character component");
            assert!(sa.enabled && sa.preset == "biped_shooter");
        }
    }
    assert!(a.take_avatar_change() || b.take_avatar_change());
    for scene in [&a_scene, &b_scene, &s_scene] {
        assert!(
            !scene
                .entities
                .values()
                .any(|e| e.mesh.as_ref().is_some_and(|m| m.asset_path == "primitive:cube")),
            "no cube placeholders anywhere"
        );
    }
}

#[test]
fn legacy_world_objects_beyond_256_are_projected_within_view_radius_only() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let st = net.add_endpoint();
    let server_peer = EtasTransport::local_peer_id(&st);
    let mut server = EtasRuntimeHook::dedicated_server_with_transport(st, key, false);
    // 1,000 objects near the spawn point, 500 more a kilometre away.
    for i in 0..1000u64 {
        let p = Vec3::new((i % 40) as f32 * 3.0 - 60.0, 0.0, (i / 40) as f32 * 3.0 - 20.0);
        server_world_insert(&mut server, make_etas_world_object(1 + i, 0, 1, 1, p));
    }
    for i in 0..500u64 {
        let p = Vec3::new(1000.0 + (i % 25) as f32, 0.0, (i / 25) as f32);
        server_world_insert(&mut server, make_etas_world_object(5000 + i, 0, 1, 1, p));
    }
    let mut client = EtasRuntimeHook::client_with_transport(
        net.add_endpoint(),
        server_peer,
        client_cfg(key, "A"),
    );
    let mut s_scene = UnifiedScene::new("S");
    let mut c_scene = UnifiedScene::new("C");
    for _ in 0..200 {
        server.tick_scene(DT, EtasFrameInput::default(), &mut s_scene).unwrap();
        client.tick_scene(DT, EtasFrameInput::default(), &mut c_scene).unwrap();
    }
    assert_eq!(client.world().world_objects.len(), 1500, "all objects replicated");
    let nodes = c_scene
        .entities
        .values()
        .filter(|e| e.name.starts_with("EtasObject_"))
        .count();
    assert_eq!(nodes, 1000, "only objects inside the view radius get scene nodes");
    assert_eq!(client.entity_projection_count(), 1000);
}

fn server_world_insert(
    hook: &mut EtasRuntimeHook<InMemoryTransport>,
    rec: aether_core::net_replication::WorldObjectRecord,
) {
    hook.server_mut()
        .expect("server role")
        .world
        .world_objects
        .insert(rec.object_id, rec);
}

// ---------------------------------------------------------------------------
// Relevancy, dormancy, join-order independence
// ---------------------------------------------------------------------------

fn entity_set_hash(c: &EtasClient<InMemoryTransport>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (id, e) in c.world.entities.iter() {
        for v in [u64::from(*id), e.pos_mm[0] as u64, e.pos_mm[2] as u64] {
            h = (h ^ v).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[test]
fn relevancy_follows_the_player_and_never_sends_distant_entities() {
    let mut sim = Sim::new(1);
    // A west cluster (near spawn) and an east cluster 3 km away.
    for i in 0..200u32 {
        let e = ent_at(1000 + i, (i % 20) as f32 * 3.0, (i / 20) as f32 * 3.0);
        sim.server.world.entities.insert(e.id, e);
        let f = ent_at(2000 + i, 3000.0 + (i % 20) as f32 * 3.0, (i / 20) as f32 * 3.0);
        sim.server.world.entities.insert(f.id, f);
    }
    sim.join_all();
    sim.run(180);
    let known: Vec<u32> = sim.clients[0].world.entities.keys().copied().collect();
    assert_eq!(known.len(), 200);
    assert!(known.iter().all(|id| (1000..1200).contains(id)));

    // Teleport the player east: the east cluster arrives and the west one is despawned.
    let eid = sim.clients[0].local_entity_id;
    sim.server.respawn_actor(eid, Vec3::new(3010.0, 0.0, 10.0)).unwrap();
    sim.run(240);
    let known: Vec<u32> = sim.clients[0].world.entities.keys().copied().collect();
    assert_eq!(known.len(), 200, "{known:?}");
    assert!(known.iter().all(|id| (2000..2200).contains(id)));
}

#[test]
fn dormant_entities_cost_nothing_and_wake_when_touched() {
    let mut sim = Sim::new(2);
    sim.server.repl.graph.cfg.dormancy_ticks = 30;
    for i in 0..300u32 {
        let e = ent_at(1 + i, (i % 20) as f32 * 2.0, (i / 20) as f32 * 2.0);
        sim.server.world.entities.insert(e.id, e);
    }
    sim.join_all();
    sim.run(240);
    assert_eq!(sim.server.repl.graph.dormant_count(), 300);
    for c in &sim.clients {
        assert_eq!(c.world.entities.len(), 300);
        assert_eq!(c.repl.view.dormant.len(), 300, "clients are told once");
    }
    let before = sim.server.entity_graph_stats().candidates_evaluated;
    sim.run(120);
    assert_eq!(
        sim.server.entity_graph_stats().candidates_evaluated,
        before,
        "300 idle entities cost zero per-tick replication work"
    );

    // Touch one: it wakes, replicates, and clients stop treating it as dormant.
    sim.server.world.entities.get_mut(&17).unwrap().anim = 9;
    sim.run(30);
    assert_eq!(sim.server.repl.graph.dormant_count(), 299);
    for c in &sim.clients {
        assert_eq!(c.world.entities[&17].anim, 9);
        assert!(!c.repl.view.dormant.contains(&17));
    }
}

#[test]
fn views_are_identical_regardless_of_join_order() {
    let run = |order: &[usize]| -> Vec<u64> {
        let key = random_bytes_32();
        let net = InMemoryNetwork::new();
        let st = net.add_endpoint();
        let server_peer = EtasTransport::local_peer_id(&st);
        let mut server = EtasServer::new(st, EtasServerConfig::dedicated(key));
        for i in 0..400u32 {
            let e = ent_at(1 + i, (i % 20) as f32 * 3.0 - 30.0, (i / 20) as f32 * 3.0 - 30.0);
            server.world.entities.insert(e.id, e);
        }
        let mut clients: Vec<Option<EtasClient<InMemoryTransport>>> =
            (0..3).map(|_| None).collect();
        for &slot in order {
            clients[slot] = Some(EtasClient::connect(
                net.add_endpoint(),
                server_peer,
                client_cfg(key, &format!("p{slot}")),
            ));
            for _ in 0..100 {
                server.pump_network_only();
                for c in clients.iter_mut().flatten() {
                    c.poll();
                }
            }
        }
        let mut cs: Vec<EtasClient<InMemoryTransport>> = clients.into_iter().flatten().collect();
        for _ in 0..300 {
            server.tick_once();
            for c in &mut cs {
                c.poll();
                c.poll();
            }
        }
        cs.iter().map(entity_set_hash).collect()
    };
    let forward = run(&[0, 1, 2]);
    let reverse = run(&[2, 1, 0]);
    assert!(forward.windows(2).all(|w| w[0] == w[1]), "all clients agree");
    assert_eq!(forward[0], reverse[0], "join order does not change what clients see");
}

// ---------------------------------------------------------------------------
// Interpolation
// ---------------------------------------------------------------------------

#[test]
fn remote_entity_motion_is_smooth_between_30hz_snapshots() {
    let mut sim = Sim::new(1);
    let mut e = ent_at(1, 0.0, 10.0);
    e.flags = ENT_FLAG_ALWAYS_RELEVANT;
    sim.server.world.entities.insert(1, e);
    sim.join_all();
    // The entity runs along +x at 12 m/s.
    let speed = 12.0f32;
    let mut xs: Vec<f32> = Vec::new();
    for tick in 0..300u32 {
        let x = tick as f32 * DT * speed;
        sim.server.world.entities.get_mut(&1).unwrap().pos_mm[0] = (x * 1000.0) as i32;
        sim.step();
        if tick > 60 {
            xs.push(sim.clients[0].entity_pose(1).unwrap().0.x);
        }
    }
    let per_frame = speed * DT;
    for w in xs.windows(2) {
        let step = w[1] - w[0];
        assert!(step >= 0.0, "never moves backwards");
        assert!(
            (step - per_frame).abs() < per_frame * 0.5,
            "frame step {step} should be near {per_frame} (no 30 Hz stutter)"
        );
    }
    // The raw replicated state only changes at snapshot cadence: interpolation is doing the work.
    let raw = sim.clients[0].world.entities[&1].pos_m().x;
    let shown = *xs.last().unwrap();
    assert!(raw > shown, "view trails the newest snapshot");
}

#[test]
fn remote_player_is_interpolated_and_the_local_player_is_not() {
    let mut sim = Sim::new(2);
    sim.join_all();
    let remote = sim.clients[1].local_entity_id;
    let mut seen = Vec::new();
    for tick in 1..=240u32 {
        let inp = PlayerInputCmd {
            tick,
            move_x: 1.0,
            ..Default::default()
        };
        sim.clients[1].send_input(inp);
        sim.step();
        if tick > 90 {
            if let Some((p, _)) = sim.clients[0].actor_pose(remote) {
                seen.push(p.x);
            }
        }
    }
    assert!(seen.len() > 100);
    assert!(seen.windows(2).all(|w| w[1] >= w[0]));
    let max_step = seen.windows(2).map(|w| w[1] - w[0]).fold(0.0f32, f32::max);
    assert!(max_step < 0.2, "remote walk is smooth, largest frame step {max_step}");
    assert!(sim.clients[0].actor_pose(sim.clients[0].local_entity_id).is_none());
}

// ---------------------------------------------------------------------------
// Prediction
// ---------------------------------------------------------------------------

const STAMINA: u16 = 401;

fn stamina_step(state: &mut Vec<u8>, input: &PlayerInputCmd, _dt: f32) {
    let mut v = i32::from_le_bytes(state[..4].try_into().unwrap());
    v += if input.sprint { -3 } else { 1 };
    v = v.clamp(0, 1000);
    *state = v.to_le_bytes().to_vec();
}

fn stamina(bytes: &[u8]) -> i32 {
    i32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn predicted_sim() -> Sim {
    let mut sim = Sim::new(1);
    sim.server.register_predicted(
        ComponentReplicationDef {
            type_id: STAMINA,
            name: "stamina".into(),
            update_rate_hz: 30,
            base_priority: 1.0,
            relevancy_radius_m: 100.0,
            owner_only: false,
            reliable: false,
        },
        stamina_step,
    );
    sim.clients[0].register_predicted(STAMINA, stamina_step);
    sim.join_all();
    // The server creates the component for the player; the client has it from the next sync.
    let eid = sim.clients[0].local_entity_id;
    let entry = CustomComponentEntry {
        entity_id: eid,
        type_id: STAMINA,
        owner_client: sim.clients[0].client_id,
        revision: 1,
        payload: 500i32.to_le_bytes().to_vec(),
    };
    sim.server.world.custom_components.insert((eid, STAMINA), entry.clone());
    sim.clients[0].world.custom_components.insert((eid, STAMINA), entry);
    sim
}

#[test]
fn predicted_component_matches_the_server_without_any_rollback() {
    let mut sim = predicted_sim();
    for tick in 1..=180u32 {
        sim.clients[0].send_input(PlayerInputCmd {
            tick,
            sprint: tick % 40 < 15,
            move_x: 0.5,
            ..Default::default()
        });
        sim.step();
    }
    let eid = sim.clients[0].local_entity_id;
    let server_v = stamina(&sim.server.world.custom_components[&(eid, STAMINA)].payload);
    let client_v = stamina(sim.clients[0].predicted_component(STAMINA).unwrap());
    assert_eq!(client_v, server_v, "same step function, same inputs, same result");
    let stats = sim.clients[0].prediction_stats();
    assert!(stats.confirmed > 0, "server confirmations arrived");
    assert_eq!(stats.rollbacks, 0, "a deterministic game never rolls back");
}

#[test]
fn server_correction_rolls_the_component_back_and_replays_inputs() {
    let mut sim = predicted_sim();
    let eid = sim.clients[0].local_entity_id;
    for tick in 1..=120u32 {
        sim.clients[0].send_input(PlayerInputCmd {
            tick,
            move_x: 0.25,
            ..Default::default()
        });
        if tick == 60 {
            // A server-side event (a hit drains stamina) the client could not predict.
            sim.server
                .world
                .custom_components
                .get_mut(&(eid, STAMINA))
                .unwrap()
                .payload = 100i32.to_le_bytes().to_vec();
        }
        sim.step();
    }
    let stats = sim.clients[0].prediction_stats();
    assert!(stats.rollbacks >= 1, "disagreement forces a rollback");
    let server_v = stamina(&sim.server.world.custom_components[&(eid, STAMINA)].payload);
    let client_v = stamina(sim.clients[0].predicted_component(STAMINA).unwrap());
    assert_eq!(client_v, server_v, "after reconciliation the client agrees again");
    assert!(server_v < 200, "the correction actually landed: {server_v}");
}

#[test]
fn actor_misprediction_is_smoothed_instead_of_popping() {
    let mut sim = Sim::new(1);
    sim.join_all();
    let eid = sim.clients[0].local_entity_id;
    for tick in 1..=60u32 {
        sim.clients[0].send_input(PlayerInputCmd {
            tick,
            move_x: 1.0,
            ..Default::default()
        });
        sim.step();
    }
    // The server knocks the player 0.4 m sideways; the client's prediction did not know.
    sim.server.world.actors.get_mut(&eid).unwrap().pos_mm[2] += 400;
    let mut first_visual_error = None;
    for tick in 61..=140u32 {
        sim.clients[0].send_input(PlayerInputCmd {
            tick,
            move_x: 1.0,
            ..Default::default()
        });
        sim.step();
        let sim_pos = sim.clients[0].world.actors[&eid].pos_m();
        let visual = sim.clients[0].local_visual_pos().unwrap();
        if first_visual_error.is_none() && (visual - sim_pos).length() > 0.01 {
            first_visual_error = Some((visual - sim_pos).length());
        }
    }
    let stats = sim.clients[0].prediction_stats();
    assert!(stats.max_actor_error_mm >= 300.0, "{stats:?}");
    assert_eq!(stats.snaps, 0, "a 0.4 m error is blended, not snapped");
    assert!(first_visual_error.is_some(), "the correction was introduced as a visual offset");
    // After the blend the visual position equals the simulated one again.
    let sim_pos = sim.clients[0].world.actors[&eid].pos_m();
    let visual = sim.clients[0].local_visual_pos().unwrap();
    assert!((visual - sim_pos).length() < 0.01);
}

// ---------------------------------------------------------------------------
// Typed RPCs
// ---------------------------------------------------------------------------

fn emote_ok(_ctx: &aether_core::net_replication::RpcCallContext, a: &[RpcValue]) -> Result<(), String> {
    match a.first() {
        Some(RpcValue::U8(e)) if *e < 8 => Ok(()),
        _ => Err("emote id out of range".into()),
    }
}

fn rpc_sim(n: usize) -> Sim {
    let mut sim = Sim::new(n);
    let defs = || {
        vec![
            RpcDef::new(
                1,
                "emote",
                RpcDirection::ClientToServer,
                RpcChannel::ReliableOrdered,
                vec![RpcFieldType::U8],
            )
            .with_validator(emote_ok)
            .with_rate(3),
            RpcDef::new(
                2,
                "announce",
                RpcDirection::Multicast,
                RpcChannel::ReliableOrdered,
                vec![RpcFieldType::Str, RpcFieldType::F32],
            ),
            RpcDef::new(
                3,
                "ping_fx",
                RpcDirection::Multicast,
                RpcChannel::Unreliable,
                vec![RpcFieldType::U32],
            ),
            RpcDef::new(
                4,
                "private",
                RpcDirection::ServerToClient,
                RpcChannel::ReliableUnordered,
                vec![RpcFieldType::I32],
            ),
        ]
    };
    for d in defs() {
        sim.server.repl.rpc_registry.register(d.clone()).unwrap();
        for c in &mut sim.clients {
            c.repl.rpc_registry.register(d.clone()).unwrap();
        }
    }
    sim.join_all();
    sim
}

#[test]
fn client_rpc_is_validated_rate_limited_and_acknowledged() {
    let mut sim = rpc_sim(1);
    let good = aether_core::net_replication::encode_args(&[RpcValue::U8(3)]);
    let call = sim.clients[0].send_custom_rpc(1, &good).unwrap();
    sim.run(5);
    let inbound = sim.server.take_inbound_rpcs();
    assert_eq!(inbound.len(), 1);
    assert_eq!(inbound[0].rpc_id, 1);
    assert_eq!(inbound[0].args, vec![RpcValue::U8(3)]);
    assert_eq!(inbound[0].entity_id, sim.clients[0].local_entity_id);
    assert_eq!(sim.clients[0].rpc_results.get(&call), Some(&(true, String::new())));

    // Validator rejection comes back to the caller with the reason.
    let bad = aether_core::net_replication::encode_args(&[RpcValue::U8(200)]);
    let call = sim.clients[0].send_custom_rpc(1, &bad).unwrap();
    sim.run(5);
    assert!(sim.server.take_inbound_rpcs().is_empty());
    let (ok, why) = sim.clients[0].rpc_results.get(&call).cloned().unwrap();
    assert!(!ok && why.contains("out of range"), "{why}");

    // Rate limit: 3/s, so a burst of ten in one tick lets only a few through.
    sim.run(60);
    for _ in 0..10 {
        sim.clients[0].send_custom_rpc(1, &good).unwrap();
    }
    sim.run(5);
    let n = sim.server.take_inbound_rpcs().len();
    assert!((1..=4).contains(&n), "rate limited to the bucket size, got {n}");

    // Wrong direction, unknown id and oversize are refused locally by the caller.
    assert!(sim.clients[0].send_custom_rpc(2, &[0]).is_err());
    assert!(sim.clients[0].send_custom_rpc(99, &[]).is_err());
}

#[test]
fn malicious_rpc_bytes_are_rejected_by_the_server_and_counted() {
    let mut sim = rpc_sim(1);
    // A client that bypasses its own checks: register a looser local definition of id 1.
    sim.clients[0].repl.rpc_registry = Default::default();
    sim.clients[0]
        .repl
        .rpc_registry
        .register(RpcDef::new(
            1,
            "emote",
            RpcDirection::ClientToServer,
            RpcChannel::ReliableOrdered,
            vec![RpcFieldType::Bytes],
        ))
        .unwrap();
    let junk = aether_core::net_replication::encode_args(&[RpcValue::Bytes(vec![1, 2, 3, 4, 5])]);
    let call = sim.clients[0].send_custom_rpc(1, &junk).unwrap();
    sim.run(5);
    assert!(sim.server.take_inbound_rpcs().is_empty());
    assert!(!sim.clients[0].rpc_results[&call].0);
    assert!(sim.server.repl.rpc_rejected >= 1);
}

#[test]
fn server_multicast_and_targeted_rpcs_reach_the_right_clients() {
    let mut sim = rpc_sim(3);
    let msg = aether_core::net_replication::encode_args(&[
        RpcValue::Str("round starts".into()),
        RpcValue::F32(3.0),
    ]);
    sim.server.send_custom_rpc(None, 2, &msg).unwrap();
    let fx = aether_core::net_replication::encode_args(&[RpcValue::U32(77)]);
    sim.server.send_custom_rpc(None, 3, &fx).unwrap();
    let target = sim.clients[1].client_id;
    let secret = aether_core::net_replication::encode_args(&[RpcValue::I32(-5)]);
    sim.server.send_custom_rpc(Some(target), 4, &secret).unwrap();
    sim.run(5);
    for (i, c) in sim.clients.iter_mut().enumerate() {
        let got = c.take_inbound_rpcs();
        let ids: Vec<u16> = got.iter().map(|r| r.rpc_id).collect();
        assert!(ids.contains(&2), "client {i} gets the multicast");
        assert!(ids.contains(&3), "client {i} gets the unreliable multicast");
        assert_eq!(ids.contains(&4), i == 1, "only the target gets the private call");
    }
    // Server-side direction and schema checks.
    assert!(sim.server.send_custom_rpc(None, 1, &[1]).is_err());
    assert!(sim.server.send_custom_rpc(None, 2, &[1, 2]).is_err());
    assert!(sim.server.send_custom_rpc(None, 4, &secret).is_err(), "targeted rpc needs a target");
}

// ---------------------------------------------------------------------------
// Automatic dirty tracking
// ---------------------------------------------------------------------------

#[test]
fn any_mutation_of_replicated_state_is_picked_up_without_a_dirty_call() {
    let mut sim = Sim::new(1);
    sim.join_all();
    sim.run(30);
    let eid = sim.clients[0].local_entity_id;
    // Mutate through the ordinary mutable accessors; nothing marks anything dirty by hand.
    sim.server.world.actors.get_mut(&eid).unwrap().hp_tenths = 321;
    sim.run(60);
    assert_eq!(sim.clients[0].world.actors[&eid].hp_tenths, 321);
}
