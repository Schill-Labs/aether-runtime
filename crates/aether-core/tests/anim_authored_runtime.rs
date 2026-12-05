//! An authored character (glTF + animation graph) played through the real fixed-step sim:
//! parameters from gameplay and from the entity's own motion, root motion moving the entity,
//! notifies delivered to systems and scripts as `anim.notify`, and GPU-ready skin output.

use aether_core::anim_gltf::{ProceduralClip, ProceduralGlb};
use aether_core::anim_graph::*;
use aether_core::anim_runtime::{AnimRuntime, AuthoredCharacter};
use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::script_api::{SystemContext, SystemPhase, Value};
use aether_core::sim::{step_sim_tick, SimInput, SimRuntimeState, FIXED_DT};
use aether_core::world_doc::{SmartAnimComponent, UnifiedScene};
use serde_json::json;
use std::sync::{Arc, Mutex};

fn glb() -> Vec<u8> {
    let mut g = ProceduralGlb::humanoid(1.0);
    let t3 = vec![0.0, 0.5, 1.0];
    g.clips.push(ProceduralClip { name: "idle".into(), times: t3.clone(), translations: vec![(0, vec![[0.0, 1.0, 0.0]; 3])], rotations: vec![], morph_weights: None, extras: None });
    g.clips.push(ProceduralClip {
        name: "walk".into(),
        times: t3,
        translations: vec![(0, vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.75], [0.0, 1.0, 1.5]])],
        rotations: vec![],
        morph_weights: None,
        extras: Some(json!({"aether_notifies":[{"time":0.25,"name":"footstep","payload":"left"},{"time":0.75,"name":"footstep","payload":"right"}]})),
    });
    g.to_glb()
}

fn graph() -> String {
    let a = AnimGraphAsset {
        name: "hero".into(),
        version: 1,
        params: vec![ParamDef { name: "gait".into(), kind: ParamKind::Float, default: [0.0; 3] }],
        nodes: vec![
            NodeDef::Clip { clip: "idle".into(), rate: 1.0, rate_param: None, looping: true, sync: None, root_motion: false, start_normalized: 0.0 },
            NodeDef::Clip { clip: "walk".into(), rate: 1.0, rate_param: None, looping: true, sync: None, root_motion: true, start_normalized: 0.0 },
            NodeDef::StateMachine(StateMachineDef {
                states: vec![StateDef { name: "idle".into(), node: Some(0) }, StateDef { name: "walk".into(), node: Some(1) }],
                transitions: vec![
                    TransitionDef { from: Some("idle".into()), to: "walk".into(), conditions: vec![Condition::Param { name: "gait".into(), op: CmpOp::Gt, value: 0.5 }], duration: 0.2, mode: TransitionMode::Inertial, priority: 0, exit_time: None },
                    TransitionDef { from: Some("walk".into()), to: "idle".into(), conditions: vec![Condition::Param { name: "gait".into(), op: CmpOp::Le, value: 0.5 }], duration: 0.2, mode: TransitionMode::Inertial, priority: 0, exit_time: None },
                ],
                entry: "idle".into(),
            }),
        ],
        root: 2,
        montages: vec![],
        pose_assets: vec![],
        additive_clips: vec![],
        linked_layers: vec![],
        bindings: vec![],
        motion_databases: vec![],
    };
    a.to_json().unwrap()
}

#[test]
fn authored_character_plays_in_the_sim_with_params_root_motion_and_notifies() {
    let ch = AuthoredCharacter::load("hero", &glb(), &graph(), &|_| None).expect("glb + graph load");
    let mut scene = UnifiedScene::new("anim");
    let id = scene.spawn("Hero");
    scene.get_mut(id).unwrap().smart_anim = Some(SmartAnimComponent { anim_model: Some("hero.glb".into()), anim_graph: Some("hero.anim.json".into()), root_motion: true, ..Default::default() });

    let rt_anim = AnimRuntime::new();
    rt_anim.add_actor(id, ch.graph.clone(), true);
    let mut rt = SimRuntimeState::new(3);
    rt.gameplay.state.quiet_errors = true;
    rt_anim.register(&mut rt.gameplay).unwrap();
    assert!(rt.gameplay.system_order().iter().any(|(p, _, n)| *p == SystemPhase::PostPhysics && n == "anim.authored"));

    // a Late system observes the script-facing events
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    {
        let seen = seen.clone();
        rt.gameplay
            .register_system("test.observer", SystemPhase::Late, 0, move |ctx: &mut SystemContext<'_>| {
                for (n, v) in ctx.state.emitted_this_tick() {
                    if n == "anim.notify" {
                        if let Value::Map(m) = v {
                            if let Some(Value::String(p)) = m.get("payload") {
                                seen.lock().unwrap().push(p.clone());
                            }
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    let mut parry = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
    let input = SimInput::default();
    let mut tick = |scene: &mut UnifiedScene, rt: &mut SimRuntimeState| {
        step_sim_tick(scene, &mut parry, &[], rt, &input, FIXED_DT).unwrap();
    };

    // idle: nothing moves
    for _ in 0..30 {
        tick(&mut scene, &mut rt);
    }
    assert!(scene.entities[&id].transform.translation[2].abs() < 1.0e-4);
    let idle_skin = rt_anim.skin_matrices(id).unwrap();

    // gameplay sets the parameter; the walk clip's root motion moves the entity ~1.5 m/s
    rt_anim.with_actor(id, |i| i.set_float("gait", 1.0)).unwrap();
    for _ in 0..120 {
        tick(&mut scene, &mut rt);
    }
    let z = scene.entities[&id].transform.translation[2];
    assert!(z > 2.4 && z < 3.4, "two seconds of walk root motion moved the entity {z} m");
    assert!(rt_anim.skin_matrices(id).unwrap().len() == idle_skin.len());
    let notes = seen.lock().unwrap().clone();
    assert!(notes.contains(&"left".to_string()) && notes.contains(&"right".to_string()), "footstep notifies reached systems: {notes:?}");
    assert!(notes.len() >= 3);

    // stop: back to idle, entity stops
    rt_anim.with_actor(id, |i| i.set_float("gait", 0.0)).unwrap();
    for _ in 0..60 {
        tick(&mut scene, &mut rt);
    }
    let z1 = scene.entities[&id].transform.translation[2];
    for _ in 0..30 {
        tick(&mut scene, &mut rt);
    }
    assert!((scene.entities[&id].transform.translation[2] - z1).abs() < 0.02);
    assert!(rt_anim.tick_count() >= 240);
}

#[test]
fn bad_graph_or_model_is_a_load_error_not_a_panic() {
    assert!(AuthoredCharacter::load("x", &glb(), "{", &|_| None).is_err());
    assert!(AuthoredCharacter::load("x", b"not a glb", &graph(), &|_| None).is_err());
    let missing = graph().replace("\"walk\"", "\"sprint\"");
    let e = AuthoredCharacter::load("x", &glb(), &missing, &|_| None).err().unwrap();
    assert!(e.contains("sprint"), "{e}");
}
