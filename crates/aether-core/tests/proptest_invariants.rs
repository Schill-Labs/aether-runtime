//! Property-based simulation invariants (`P13`) across `SoaStore`, `UnifiedScene`,
//! `NarrativeState`/`QuestGraph`/`DialogueRunner`, and `NavMesh3D`.

use aether_core::narrative::{NarrativeState, QuestGraph, QuestStatus};
use aether_core::nav::{DynamicObstacle3D, NavMesh3D, RecastConfig};
use aether_core::world_doc::{EntityId, Transform, UnifiedScene};
use aether_core::SoaStore;
use glam::{Quat, Vec3};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

// ============================================================================
// 1. SoaStore Invariants
// ============================================================================

#[derive(Clone, Debug)]
enum SoaOp {
    Alloc {
        id: i32,
        x: f32,
        y: f32,
        z: f32,
        radius: f32,
        mass: f32,
    },
    Free {
        id: i32,
    },
    Impulse {
        id: i32,
        ix: f32,
        iy: f32,
        iz: f32,
    },
}

fn arb_soa_op() -> impl Strategy<Value = SoaOp> {
    prop_oneof![
        (
            1i32..=64,
            -20.0f32..=20.0,
            0.5f32..=12.0,
            -20.0f32..=20.0,
            0.15f32..=1.5,
            prop_oneof![Just(0.0f32), 0.25f32..=25.0],
        )
            .prop_map(|(id, x, y, z, radius, mass)| SoaOp::Alloc {
                id,
                x,
                y,
                z,
                radius,
                mass,
            }),
        (1i32..=64).prop_map(|id| SoaOp::Free { id }),
        (
            1i32..=64,
            -15.0f32..=15.0,
            -15.0f32..=15.0,
            -15.0f32..=15.0,
        )
            .prop_map(|(id, ix, iy, iz)| SoaOp::Impulse { id, ix, iy, iz }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn soa_alloc_free_alive_count_and_id_consistency(
        ops in prop::collection::vec(arb_soa_op(), 1..80)
    ) {
        let mut store = SoaStore::new();
        let mut live_ids: BTreeMap<i32, f32> = BTreeMap::new();

        for op in ops {
            match op {
                SoaOp::Alloc { id, x, y, z, radius, mass } => {
                    // Only alloc when id is not already live so entity_id -> slot stays 1:1
                    if let std::collections::btree_map::Entry::Vacant(entry) = live_ids.entry(id) {
                        let expected_inv = if mass > 0.0 { 1.0 / mass } else { 0.0 };
                        let res = store.alloc(id, Vec3::new(x, y, z), radius, mass);
                        prop_assert!(res.is_ok());
                        entry.insert(expected_inv);
                    }
                }
                SoaOp::Free { id } => {
                    store.free_entity(id);
                    live_ids.remove(&id);
                }
                SoaOp::Impulse { id, ix, iy, iz } => {
                    let applied = store.impulse(id, ix, iy, iz);
                    let expected_dynamic = live_ids.get(&id).is_some_and(|&im| im > 0.0);
                    prop_assert_eq!(applied, expected_dynamic);
                }
            }

            prop_assert_eq!(store.alive_count(), live_ids.len());
            let mut visited = BTreeSet::new();
            store.for_each_alive(|eid, px, py, pz| {
                visited.insert(eid);
                assert!(px.is_finite() && py.is_finite() && pz.is_finite());
            });
            let expected_set: BTreeSet<i32> = live_ids.keys().copied().collect();
            prop_assert_eq!(visited, expected_set);

            for (&id, &expected_inv) in &live_ids {
                prop_assert!(store.pos_of(id).is_some());
                let im = store.inv_mass_of(id).expect("live entity inv_mass");
                prop_assert!((im - expected_inv).abs() <= 1e-6);
            }
        }
    }

    #[test]
    fn soa_step_is_deterministic_and_finite(
        bodies in prop::collection::vec(
            (
                -25.0f32..=25.0,
                0.5f32..=15.0,
                -25.0f32..=25.0,
                0.15f32..=1.0,
                0.5f32..=10.0,
                -10.0f32..=10.0,
                -10.0f32..=10.0,
                -10.0f32..=10.0,
            ),
            1..48
        ),
        dt in 0.002f32..=0.033,
        steps in 1usize..=8,
    ) {
        let mut s1 = SoaStore::new();
        let mut s2 = SoaStore::new();

        for (idx, &(x, y, z, r, m, ix, iy, iz)) in bodies.iter().enumerate() {
            let eid = (idx + 1) as i32;
            let pos = Vec3::new(x, y, z);
            s1.alloc(eid, pos, r, m).unwrap();
            s2.alloc(eid, pos, r, m).unwrap();
            s1.impulse(eid, ix, iy, iz);
            s2.impulse(eid, ix, iy, iz);
        }

        for _ in 0..steps {
            let c1 = s1.step(dt, -9.81, 0.35, 0.12, 2.5);
            let c2 = s2.step(dt, -9.81, 0.35, 0.12, 2.5);
            prop_assert_eq!(c1, c2);
        }

        for (idx, &(_, _, _, r, _, _, _, _)) in bodies.iter().enumerate() {
            let eid = (idx + 1) as i32;
            let p1 = s1.pos_of(eid).unwrap();
            let p2 = s2.pos_of(eid).unwrap();
            prop_assert_eq!(
                [p1.x.to_bits(), p1.y.to_bits(), p1.z.to_bits()],
                [p2.x.to_bits(), p2.y.to_bits(), p2.z.to_bits()]
            );
            prop_assert!(p1.x.is_finite() && p1.y.is_finite() && p1.z.is_finite());
            prop_assert!(p1.y >= r - 1e-4, "body fell below ground: y={} r={}", p1.y, r);
        }
    }
}

// ============================================================================
// 2. UnifiedScene & .aether Serialization Invariants
// ============================================================================

fn arb_transform() -> impl Strategy<Value = Transform> {
    (
        (-50.0f32..=50.0, -50.0f32..=50.0, -50.0f32..=50.0),
        (
            -std::f32::consts::PI..=std::f32::consts::PI,
            -std::f32::consts::PI..=std::f32::consts::PI,
            -std::f32::consts::PI..=std::f32::consts::PI,
        ),
        (0.1f32..=5.0, 0.1f32..=5.0, 0.1f32..=5.0),
    )
        .prop_map(|((tx, ty, tz), (rx, ry, rz), (sx, sy, sz))| {
            let q = Quat::from_euler(glam::EulerRot::YXZ, ry, rx, rz).normalize();
            Transform::from_trs(Vec3::new(tx, ty, tz), q, Vec3::new(sx, sy, sz))
        })
}

fn check_scene_acyclic_and_symmetric(scene: &UnifiedScene) -> Result<(), TestCaseError> {
    let n = scene.entities.len();
    for (&eid, ent) in &scene.entities {
        // Walk parent links to verify no cycles
        let mut cur = ent.parent;
        let mut hops = 0usize;
        while let Some(pid) = cur {
            prop_assert!(scene.entities.contains_key(&pid), "dangling parent {:?}", pid);
            prop_assert_ne!(pid, eid, "self/ancestor cycle at {:?}", eid);
            hops += 1;
            prop_assert!(hops <= n, "cycle detected in parent chain for {:?}", eid);
            cur = scene.entities.get(&pid).and_then(|p| p.parent);
        }
        // Check parent -> child symmetry
        if let Some(pid) = ent.parent {
            let parent = scene.entities.get(&pid).unwrap();
            prop_assert!(parent.children.contains(&eid));
        }
        for &cid in &ent.children {
            let child = scene.entities.get(&cid).expect("dangling child");
            prop_assert_eq!(child.parent, Some(eid));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn unified_scene_aether_roundtrip_preserves_hash_and_finite_transforms(
        specs in prop::collection::vec(
            ("[a-zA-Z][a-zA-Z0-9_]{0,12}", arb_transform(), any::<bool>()),
            1..20
        ),
        parent_choices in prop::collection::vec((0usize..20, prop::option::of(0usize..20)), 0..24),
    ) {
        let mut scene = UnifiedScene::new("ProptestWorld");
        let mat = scene.alloc_material("matte_stone");
        let mut ids: Vec<EntityId> = Vec::with_capacity(specs.len());

        for (name, xform, visible) in specs {
            let id = scene.spawn(name);
            if let Some(ent) = scene.get_mut(id) {
                ent.transform = xform;
                ent.visible = visible;
                ent.material = Some(mat);
            }
            ids.push(id);
        }

        for (ci, pi_opt) in parent_choices {
            let c = ids[ci % ids.len()];
            let p = pi_opt.map(|pi| ids[pi % ids.len()]);
            let _ = scene.reparent(c, p);
        }

        scene.propagate_transforms();
        check_scene_acyclic_and_symmetric(&scene)?;

        for ent in scene.entities.values() {
            for col in &ent.world_matrix {
                for &val in col {
                    prop_assert!(val.is_finite(), "non-finite world_matrix entry: {}", val);
                }
            }
        }

        let hash_before = scene.deterministic_world_hash();
        let text = scene.to_aether_text();
        let parsed = UnifiedScene::from_aether_text(&text)
            .map_err(|e| TestCaseError::fail(format!("from_aether_text failed: {e}")))?;

        prop_assert_eq!(parsed.len(), scene.len());
        prop_assert_eq!(parsed.materials.len(), scene.materials.len());
        prop_assert_eq!(parsed.deterministic_world_hash(), hash_before);
        check_scene_acyclic_and_symmetric(&parsed)?;
    }

    #[test]
    fn unified_scene_reparent_never_creates_cycles(
        count in 2usize..=16,
        pairs in prop::collection::vec((0usize..16, prop::option::of(0usize..16)), 1..60),
    ) {
        let mut scene = UnifiedScene::new("CycleSafety");
        let mut ids = Vec::with_capacity(count);
        for i in 0..count {
            ids.push(scene.spawn(format!("ent_{i}")));
        }
        for (ci, pi_opt) in pairs {
            let c = ids[ci % count];
            let p = pi_opt.map(|pi| ids[pi % count]);
            let ok = scene.reparent(c, p);
            if Some(c) == p {
                prop_assert!(!ok, "self-parenting must be rejected");
            }
            check_scene_acyclic_and_symmetric(&scene)?;
        }
    }

    #[test]
    fn unified_scene_tx_rollback_and_undo_redo_preserve_world_hash(
        initial_transforms in prop::collection::vec(arb_transform(), 1..10),
        edit_transforms in prop::collection::vec(arb_transform(), 1..10),
    ) {
        let mut scene = UnifiedScene::new("TxScene");
        let mut ids = Vec::new();
        for (i, xf) in initial_transforms.iter().enumerate() {
            let id = scene.spawn(format!("node_{i}"));
            scene.get_mut(id).unwrap().transform = *xf;
            ids.push(id);
        }
        scene.propagate_transforms();
        let hash_base = scene.deterministic_world_hash();

        // Rollback restores exact pre-tx world hash
        let tx_rb = scene.begin_tx("abort_edit");
        let extra = scene.spawn("temp_entity");
        for (idx, xf) in edit_transforms.iter().enumerate() {
            let id = ids[idx % ids.len()];
            scene.get_mut(id).unwrap().transform = *xf;
        }
        if ids.len() >= 2 {
            let _ = scene.reparent(ids[1], Some(ids[0]));
        }
        scene.delete(extra);
        scene.rollback(tx_rb).unwrap();
        prop_assert_eq!(scene.deterministic_world_hash(), hash_base.clone());

        // Commit -> Undo -> Redo round-trip preserves world hash
        let tx_ok = scene.begin_tx("commit_edit");
        for (idx, xf) in edit_transforms.iter().enumerate() {
            let id = ids[idx % ids.len()];
            scene.get_mut(id).unwrap().transform = *xf;
        }
        let spawned = scene.spawn("committed_child");
        let _ = scene.reparent(spawned, Some(ids[0]));
        scene.commit(tx_ok).unwrap();
        let hash_after = scene.deterministic_world_hash();

        if scene.undo() {
            prop_assert_eq!(scene.deterministic_world_hash(), hash_base);
            prop_assert!(scene.redo());
            prop_assert_eq!(scene.deterministic_world_hash(), hash_after);
        }
    }
}

// ============================================================================
// 3. NarrativeState / QuestGraph / DialogueRunner Invariants
// ============================================================================

fn sample_ink_story() -> &'static str {
    r##"{
      "inkVersion": 21,
      "root": [
        [{"^->": "start"}, "\n", "done"],
        "done",
        {
          "start": [
            "#speaker:Guide",
            "#quest:q_main:active",
            "^Choose a path.",
            "\n",
            ["ev", "str", "^Alpha", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "branch_a"}, {"#f": 5}]}],
            ["ev", "str", "^Beta", "/str", "/ev", {"*": ".^.c-1", "flg": 20}, {"c-1": ["\n", {"->": "branch_b"}, {"#f": 5}]}],
            {"#f": 5}
          ],
          "branch_a": [
            "#speaker:Guide",
            "#quest:q_main:completed",
            "^Path Alpha taken.",
            "\n",
            ["ev", "str", "^Finish", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "end_node"}, {"#f": 5}]}],
            {"#f": 5}
          ],
          "branch_b": [
            "#speaker:Guide",
            "#quest:q_side:active",
            "^Path Beta taken.",
            "\n",
            "done"
          ],
          "end_node": [
            "#speaker:Guide",
            "^Story finished.",
            "\n",
            "done"
          ]
        }
      ],
      "listDefs": {}
    }"##
}

#[derive(Clone, Debug)]
enum NarrativeAction {
    Choose(isize),
    AdvanceQuest(u8, QuestStatus),
    AddEdge(u8, u8),
}

fn arb_quest_status() -> impl Strategy<Value = QuestStatus> {
    prop_oneof![
        Just(QuestStatus::Locked),
        Just(QuestStatus::Active),
        Just(QuestStatus::Completed),
        Just(QuestStatus::Failed),
    ]
}

fn arb_narrative_action() -> impl Strategy<Value = NarrativeAction> {
    prop_oneof![
        (-3isize..=6).prop_map(NarrativeAction::Choose),
        (0u8..5, arb_quest_status()).prop_map(|(q, s)| NarrativeAction::AdvanceQuest(q, s)),
        (0u8..5, 0u8..5).prop_map(|(a, b)| NarrativeAction::AddEdge(a, b)),
    ]
}

fn quest_name(idx: u8) -> &'static str {
    match idx % 5 {
        0 => "q_main",
        1 => "q_side",
        2 => "q_relay",
        3 => "q_vault",
        _ => "q_unknown",
    }
}

fn quest_graph_has_cycle(graph: &QuestGraph) -> bool {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        Gray,
        Black,
    }
    let mut color: BTreeMap<&str, Color> = BTreeMap::new();
    for start in graph.quests.keys() {
        if color.contains_key(start.as_str()) {
            continue;
        }
        let mut stack: Vec<(&str, usize)> = vec![(start.as_str(), 0)];
        color.insert(start.as_str(), Color::Gray);
        while let Some((node, next_i)) = stack.pop() {
            let neighbors: Vec<&str> = graph
                .edges
                .get(node)
                .map(|s| s.iter().map(String::as_str).collect())
                .unwrap_or_default();
            if next_i < neighbors.len() {
                stack.push((node, next_i + 1));
                let nb = neighbors[next_i];
                match color.get(nb).copied() {
                    Some(Color::Gray) => return true,
                    Some(Color::Black) => {}
                    None => {
                        color.insert(nb, Color::Gray);
                        stack.push((nb, 0));
                    }
                }
            } else {
                color.insert(node, Color::Black);
            }
        }
    }
    false
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn narrative_state_deterministic_and_rejects_invalid_actions_cleanly(
        actions in prop::collection::vec(arb_narrative_action(), 1..40),
    ) {
        let mut n1 = NarrativeState::default();
        let mut n2 = NarrativeState::default();
        n1.load_ink_str(sample_ink_story(), Some("start")).unwrap();
        n2.load_ink_str(sample_ink_story(), Some("start")).unwrap();
        n1.quests.add_quest("q_side", "Side", vec![], QuestStatus::Locked).unwrap();
        n2.quests.add_quest("q_side", "Side", vec![], QuestStatus::Locked).unwrap();
        n1.quests.add_quest("q_relay", "Relay", vec![], QuestStatus::Locked).unwrap();
        n2.quests.add_quest("q_relay", "Relay", vec![], QuestStatus::Locked).unwrap();
        n1.quests.add_quest("q_vault", "Vault", vec![], QuestStatus::Locked).unwrap();
        n2.quests.add_quest("q_vault", "Vault", vec![], QuestStatus::Locked).unwrap();

        prop_assert_eq!(n1.deterministic_hash(), n2.deterministic_hash());

        for act in actions {
            let h_before = n1.deterministic_hash();
            match act {
                NarrativeAction::Choose(idx) => {
                    let r1 = n1.choose(idx);
                    let r2 = n2.choose(idx);
                    prop_assert_eq!(r1.is_ok(), r2.is_ok());
                    if r1.is_err() {
                        prop_assert_eq!(n1.deterministic_hash(), h_before);
                    }
                }
                NarrativeAction::AdvanceQuest(q, st) => {
                    let qid = quest_name(q);
                    let r1 = n1.advance_quest(qid, st);
                    let r2 = n2.advance_quest(qid, st);
                    prop_assert_eq!(r1.is_ok(), r2.is_ok());
                    if r1.is_err() {
                        prop_assert_eq!(n1.deterministic_hash(), h_before);
                    }
                }
                NarrativeAction::AddEdge(a, b) => {
                    let fa = quest_name(a);
                    let tb = quest_name(b);
                    let r1 = n1.add_quest_edge(fa, tb);
                    let r2 = n2.add_quest_edge(fa, tb);
                    prop_assert_eq!(r1.is_ok(), r2.is_ok());
                    if r1.is_err() {
                        prop_assert_eq!(n1.deterministic_hash(), h_before);
                    }
                    prop_assert!(!quest_graph_has_cycle(&n1.quests));
                }
            }
            prop_assert_eq!(n1.deterministic_hash(), n2.deterministic_hash());
        }
    }

    #[test]
    fn quest_graph_terminal_states_and_acyclic_edges(
        edges in prop::collection::vec((0u8..6, 0u8..6), 1..30),
        transitions in prop::collection::vec((0u8..6, arb_quest_status()), 1..40),
    ) {
        let names = ["q0", "q1", "q2", "q3", "q4", "q5"];
        let mut g = QuestGraph::default();
        for &n in &names {
            g.add_quest(n, n, vec![], QuestStatus::Locked).unwrap();
        }
        for (a, b) in edges {
            let fa = names[(a as usize) % names.len()];
            let tb = names[(b as usize) % names.len()];
            let h_before = g.deterministic_hash();
            if g.add_edge(fa, tb).is_err() {
                prop_assert_eq!(g.deterministic_hash(), h_before);
            }
            prop_assert!(!quest_graph_has_cycle(&g));
        }

        for (q, target) in transitions {
            let qid = names[(q as usize) % names.len()];
            let prev = g.quests[qid].status;
            let h_before = g.deterministic_hash();
            let res = g.advance(qid, target);
            if matches!(prev, QuestStatus::Completed | QuestStatus::Failed) && target != prev {
                prop_assert!(res.is_err(), "terminal state {:?} must not transition to {:?}", prev, target);
                prop_assert_eq!(g.deterministic_hash(), h_before);
            }
            if res.is_err() {
                prop_assert_eq!(g.deterministic_hash(), h_before);
            }
        }
    }
}

// ============================================================================
// 4. NavMesh3D Invariants
// ============================================================================

fn flat_floor_tris(half_w: f32, half_d: f32, y: f32) -> Vec<[Vec3; 3]> {
    vec![
        [
            Vec3::new(-half_w, y, -half_d),
            Vec3::new(half_w, y, half_d),
            Vec3::new(half_w, y, -half_d),
        ],
        [
            Vec3::new(-half_w, y, -half_d),
            Vec3::new(-half_w, y, half_d),
            Vec3::new(half_w, y, half_d),
        ],
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn navmesh3d_build_and_find_path_are_finite_and_deterministic(
        half_w in 4.0f32..=12.0,
        half_d in 4.0f32..=12.0,
        y in -1.0f32..=3.0,
        sx in -8.0f32..=8.0,
        sz in -8.0f32..=8.0,
        gx in -8.0f32..=8.0,
        gz in -8.0f32..=8.0,
    ) {
        let tris = flat_floor_tris(half_w, half_d, y);
        let cfg = RecastConfig {
            bounds_min: Vec3::new(-14.0, -3.0, -14.0),
            bounds_max: Vec3::new(14.0, 6.0, 14.0),
            cell_size: 0.5,
            cell_height: 0.25,
            tile_size: 14,
            agent_radius: 0.3,
            agent_height: 1.6,
            agent_climb: 0.4,
            max_slope_deg: 45.0,
        };

        let nav1 = NavMesh3D::build(cfg.clone(), &tris);
        let nav2 = NavMesh3D::build(cfg, &tris);

        prop_assert_eq!(nav1.tile_count(), nav2.tile_count());
        prop_assert_eq!(nav1.poly_count(), nav2.poly_count());
        prop_assert!(nav1.poly_count() >= 1);

        for poly in &nav1.polys {
            prop_assert!(poly.center.is_finite());
            prop_assert!(poly.normal.is_finite());
            for v in &poly.verts {
                prop_assert!(v.is_finite());
            }
        }

        let start = Vec3::new(sx, y + 0.1, sz);
        let goal = Vec3::new(gx, y + 0.1, gz);
        let ext = Vec3::new(1.5, 1.0, 1.5);

        let p1 = nav1.find_path(start, goal, ext);
        let p2 = nav2.find_path(start, goal, ext);
        prop_assert_eq!(p1.is_some(), p2.is_some());

        if let (Some(path1), Some(path2)) = (p1, p2) {
            prop_assert!(!path1.waypoints.is_empty());
            prop_assert!(path1.total_length.is_finite() && path1.total_length >= 0.0);
            prop_assert_eq!(path1.waypoints.len(), path2.waypoints.len());
            for (w1, w2) in path1.waypoints.iter().zip(&path2.waypoints) {
                prop_assert!(w1.is_finite());
                prop_assert!((w1.x - w2.x).abs() <= 1e-5);
                prop_assert!((w1.y - w2.y).abs() <= 1e-5);
                prop_assert!((w1.z - w2.z).abs() <= 1e-5);
            }
        }
    }

    #[test]
    fn navmesh3d_carve_and_uncarve_preserves_finite_polys(
        ox in -4.0f32..=4.0,
        oz in -4.0f32..=4.0,
        half_obs in 0.5f32..=2.0,
    ) {
        let tris = flat_floor_tris(8.0, 8.0, 0.0);
        let cfg = RecastConfig {
            bounds_min: Vec3::new(-10.0, -2.0, -10.0),
            bounds_max: Vec3::new(10.0, 4.0, 10.0),
            cell_size: 0.5,
            cell_height: 0.25,
            tile_size: 10,
            agent_radius: 0.3,
            agent_height: 1.6,
            agent_climb: 0.4,
            max_slope_deg: 45.0,
        };
        let mut nav = NavMesh3D::build(cfg, &tris);
        let orig_polys = nav.poly_count();

        let _rebuilt = nav.carve_obstacle(DynamicObstacle3D::aabb(
            101,
            Vec3::new(ox - half_obs, -0.5, oz - half_obs),
            Vec3::new(ox + half_obs, 2.0, oz + half_obs),
        ));
        for poly in &nav.polys {
            prop_assert!(poly.center.is_finite());
            for v in &poly.verts {
                prop_assert!(v.is_finite());
            }
        }

        let _restored = nav.uncarve_obstacle(101);
        prop_assert_eq!(nav.poly_count(), orig_polys);
    }
}
