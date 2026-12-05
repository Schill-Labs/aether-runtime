use super::*;
use crate::anim_clip::{detect_foot_markers, AuthoredClip, SyncMarker};
use crate::anim_gltf::{load_gltf_character, GltfCharacter, ProceduralClip, ProceduralGlb};
use crate::anim_pose_search::{PoseSearchDb, PoseSearchSchema};
use crate::control_rig::ControlRigDef;
use serde_json::json;
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;

fn clip(name: &str, times: &[f32], hips: &[[f32; 3]]) -> ProceduralClip {
    ProceduralClip { name: name.into(), times: times.to_vec(), translations: vec![(0, hips.to_vec())], rotations: vec![], morph_weights: None, extras: None }
}

fn rot_z(deg: f32) -> [f32; 4] {
    let q = Quat::from_rotation_z(deg.to_radians());
    [q.x, q.y, q.z, q.w]
}

fn character() -> (GltfCharacter, Vec<AuthoredClip>) {
    let mut g = ProceduralGlb::humanoid(1.0);
    g.morph_names = vec!["jawOpen".into(), "customSmile".into()];
    let t3 = [0.0, 0.5, 1.0];
    g.clips.push(clip("idle", &t3, &[[0.0, 1.0, 0.0]; 3]));
    g.clips.push(clip("walk", &t3, &[[0.0, 1.1, 0.0], [0.0, 1.1, 0.75], [0.0, 1.1, 1.5]]));
    g.clips.push(clip("run", &t3, &[[0.0, 0.9, 0.0], [0.0, 0.9, 2.0], [0.0, 0.9, 4.0]]));
    // half-speed cycle (2 s) walking clip for sync tests
    g.clips.push(clip("walk_slow", &[0.0, 1.0, 2.0], &[[0.0, 1.0, 0.0], [0.0, 1.0, 0.8], [0.0, 1.0, 1.6]]));
    g.clips.push(ProceduralClip {
        name: "wave".into(),
        times: t3.to_vec(),
        translations: vec![(0, vec![[0.0, 1.3, 0.0]; 3])],
        rotations: vec![(11, vec![rot_z(80.0); 3])],
        morph_weights: None,
        extras: None,
    });
    g.clips.push(ProceduralClip {
        name: "lean".into(),
        times: t3.to_vec(),
        translations: vec![(0, vec![[0.0, 1.0, 0.0]; 3])],
        rotations: vec![(1, vec![rot_z(30.0); 3])],
        morph_weights: None,
        extras: None,
    });
    g.clips.push(ProceduralClip {
        name: "attack".into(),
        times: vec![0.0, 1.0, 2.0, 3.0],
        translations: vec![(0, vec![[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [0.0, 1.0, 2.0], [0.0, 1.0, 3.0]])],
        rotations: vec![(1, vec![rot_z(0.0), rot_z(20.0), rot_z(40.0), rot_z(0.0)])],
        morph_weights: None,
        extras: Some(json!({"aether_notifies":[
            {"time":0.5,"name":"hit","payload":"light"},
            {"time":1.0,"duration":0.5,"name":"combo_window"}
        ]})),
    });
    g.clips.push(ProceduralClip {
        name: "face".into(),
        times: vec![0.0, 1.0],
        translations: vec![(0, vec![[0.0, 1.0, 0.0]; 2])],
        rotations: vec![],
        morph_weights: Some(vec![vec![0.0, 0.0], vec![1.0, 0.5]]),
        extras: Some(json!({"aether_curves":[{"name":"glow","times":[0.0,1.0],"values":[0.0,10.0]}]})),
    });
    let ch = load_gltf_character(&g.to_glb(), &|_| None).unwrap();
    let clips = AuthoredClip::library_from_gltf(&ch);
    (ch, clips)
}

fn float(name: &str) -> ParamDef {
    ParamDef { name: name.into(), kind: ParamKind::Float, default: [0.0; 3] }
}
fn vec3(name: &str) -> ParamDef {
    ParamDef { name: name.into(), kind: ParamKind::Vec3, default: [0.0; 3] }
}
fn clip_node(name: &str) -> NodeDef {
    NodeDef::Clip { clip: name.into(), rate: 1.0, rate_param: None, looping: true, sync: None, root_motion: false, start_normalized: 0.0 }
}
fn clip_node_rm(name: &str) -> NodeDef {
    NodeDef::Clip { clip: name.into(), rate: 1.0, rate_param: None, looping: true, sync: None, root_motion: true, start_normalized: 0.0 }
}
fn asset(params: Vec<ParamDef>, nodes: Vec<NodeDef>, root: usize) -> AnimGraphAsset {
    AnimGraphAsset { name: "t".into(), version: 1, params, nodes, root, montages: vec![], pose_assets: vec![], additive_clips: vec![], linked_layers: vec![], bindings: vec![], motion_databases: vec![] }
}
fn build(a: &AnimGraphAsset) -> Result<Arc<CompiledGraph>, String> {
    let (ch, clips) = character();
    compile_graph(a, &CompileInputs { skeleton: &ch.skeleton, clips: &clips, search_dbs: vec![] }).map(Arc::new)
}
fn inst(a: &AnimGraphAsset) -> AnimGraphInstance {
    AnimGraphInstance::new(build(a).unwrap())
}
fn run(i: &mut AnimGraphInstance, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        i.tick(DT);
    }
}

fn locomotion_sm(mode: TransitionMode) -> AnimGraphAsset {
    asset(
        vec![float("speed")],
        vec![
            clip_node("idle"),
            clip_node("walk"),
            NodeDef::StateMachine(StateMachineDef {
                states: vec![StateDef { name: "idle".into(), node: Some(0) }, StateDef { name: "walk".into(), node: Some(1) }],
                transitions: vec![
                    TransitionDef { from: Some("idle".into()), to: "walk".into(), conditions: vec![Condition::Param { name: "speed".into(), op: CmpOp::Gt, value: 0.5 }], duration: 0.4, mode, priority: 0, exit_time: None },
                    TransitionDef { from: Some("walk".into()), to: "idle".into(), conditions: vec![Condition::Param { name: "speed".into(), op: CmpOp::Le, value: 0.5 }], duration: 0.4, mode, priority: 0, exit_time: None },
                ],
                entry: "idle".into(),
            }),
        ],
        2,
    )
}

fn max_hips_step(a: &AnimGraphAsset, secs_before: f32, secs_after: f32) -> f32 {
    let mut i = inst(a);
    run(&mut i, secs_before);
    i.set_float("speed", 1.0);
    let mut prev = i.pose().t[0].y;
    let mut worst = 0.0f32;
    for _ in 0..(secs_after / DT) as usize {
        i.tick(DT);
        worst = worst.max((i.pose().t[0].y - prev).abs());
        prev = i.pose().t[0].y;
    }
    worst
}

#[test]
fn state_machine_transitions_and_reports_active_state() {
    let a = locomotion_sm(TransitionMode::Inertial);
    let mut i = inst(&a);
    run(&mut i, 0.2);
    assert_eq!(i.active_states()[0].1, "idle");
    i.set_float("speed", 2.0);
    run(&mut i, 0.1);
    assert_eq!(i.active_states()[0].1, "walk");
    i.set_float("speed", 0.0);
    run(&mut i, 0.1);
    assert_eq!(i.active_states()[0].1, "idle");
}

#[test]
fn inertial_transition_is_smooth_where_a_cut_pops() {
    let cut = max_hips_step(&locomotion_sm(TransitionMode::Cut), 0.2, 0.6);
    let inertial = max_hips_step(&locomotion_sm(TransitionMode::Inertial), 0.2, 0.6);
    let cross = max_hips_step(&locomotion_sm(TransitionMode::Crossfade), 0.2, 0.6);
    assert!(cut > 0.09, "cut should pop by the 0.1 pose difference, got {cut}");
    assert!(inertial < 0.04, "inertialized step {inertial}");
    assert!(cross < 0.04, "crossfade step {cross}");
    // and the inertial blend converges to the target pose
    let mut i = inst(&locomotion_sm(TransitionMode::Inertial));
    run(&mut i, 0.2);
    i.set_float("speed", 1.0);
    run(&mut i, 1.5);
    assert!((i.pose().t[0].y - 1.1).abs() < 0.005, "converged to {}", i.pose().t[0].y);
}

#[test]
fn transition_priority_exit_time_and_conduit() {
    let mut a = locomotion_sm(TransitionMode::Cut);
    if let NodeDef::StateMachine(sm) = &mut a.nodes[2] {
        sm.states.push(StateDef { name: "hub".into(), node: None });
        sm.states.push(StateDef { name: "run".into(), node: Some(0) });
        // idle -> hub (speed>0.5) ; hub -> walk (speed<3) prio 0 ; hub -> run (speed>=3) prio 1
        sm.transitions.clear();
        let c = |op, v| vec![Condition::Param { name: "speed".into(), op, value: v }];
        sm.transitions.push(TransitionDef { from: Some("idle".into()), to: "hub".into(), conditions: c(CmpOp::Gt, 0.5), duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None });
        sm.transitions.push(TransitionDef { from: Some("hub".into()), to: "walk".into(), conditions: c(CmpOp::Lt, 3.0), duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None });
        sm.transitions.push(TransitionDef { from: Some("hub".into()), to: "run".into(), conditions: c(CmpOp::Ge, 3.0), duration: 0.0, mode: TransitionMode::Cut, priority: 1, exit_time: None });
        sm.transitions.push(TransitionDef { from: Some("run".into()), to: "idle".into(), conditions: c(CmpOp::Lt, 0.5), duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: Some(0.5) });
    }
    // the run state reuses node 0, which a tree must not share: give it its own clip node
    a.nodes.push(clip_node("run"));
    if let NodeDef::StateMachine(sm) = &mut a.nodes[2] {
        sm.states[3].node = Some(3);
    }
    let mut i = inst(&a);
    i.set_float("speed", 4.0);
    i.tick(DT);
    assert_eq!(i.active_states()[0].1, "run", "conduit passes straight through to the higher priority state");
    i.set_float("speed", 0.0);
    i.tick(DT);
    assert_eq!(i.active_states()[0].1, "run", "exit time not reached yet");
    run(&mut i, 1.1);
    assert_eq!(i.active_states()[0].1, "idle");
}

#[test]
fn nested_state_machine_and_trigger_and_notify_conditions() {
    let inner = NodeDef::StateMachine(StateMachineDef {
        states: vec![StateDef { name: "ready".into(), node: Some(0) }, StateDef { name: "swing".into(), node: Some(1) }],
        transitions: vec![
            TransitionDef { from: Some("ready".into()), to: "swing".into(), conditions: vec![Condition::Trigger { name: "attack".into() }], duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None },
            TransitionDef { from: Some("swing".into()), to: "ready".into(), conditions: vec![Condition::Notify { name: "hit".into() }], duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None },
        ],
        entry: "ready".into(),
    });
    let outer = NodeDef::StateMachine(StateMachineDef {
        states: vec![StateDef { name: "base".into(), node: Some(2) }, StateDef { name: "combat".into(), node: Some(3) }],
        transitions: vec![TransitionDef { from: Some("base".into()), to: "combat".into(), conditions: vec![Condition::Flag { name: "in_combat".into(), value: true }], duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None }],
        entry: "base".into(),
    });
    let a = asset(
        vec![ParamDef { name: "in_combat".into(), kind: ParamKind::Bool, default: [0.0; 3] }, ParamDef { name: "attack".into(), kind: ParamKind::Trigger, default: [0.0; 3] }],
        vec![clip_node("idle"), clip_node("attack"), clip_node("idle"), inner, outer],
        4,
    );
    let mut i = inst(&a);
    run(&mut i, 0.1);
    assert_eq!(i.active_states()[0].1, "base");
    i.set_bool("in_combat", true);
    run(&mut i, 0.1);
    let st = i.active_states();
    assert!(st.iter().any(|s| s.1 == "combat") && st.iter().any(|s| s.1 == "ready"), "{st:?}");
    i.set_trigger("attack");
    i.tick(DT);
    assert!(i.active_states().iter().any(|s| s.1 == "swing"));
    // the attack clip fires "hit" at t=0.5 -> back to ready shortly after
    run(&mut i, 0.7);
    assert!(i.active_states().iter().any(|s| s.1 == "ready"), "notify condition must return to ready: {:?}", i.active_states());
}

#[test]
fn blend_space_1d_blends_root_motion_and_pose() {
    let a = asset(
        vec![float("speed")],
        vec![NodeDef::BlendSpace1D {
            param: "speed".into(),
            samples: vec![Sample1D { pos: 0.0, clip: "idle".into() }, Sample1D { pos: 1.5, clip: "walk".into() }, Sample1D { pos: 4.0, clip: "run".into() }],
            smoothing: 0.0,
            sync: None,
            root_motion: true,
        }],
        0,
    );
    for speed in [0.0f32, 0.75, 1.5, 2.75, 4.0] {
        let mut i = inst(&a);
        i.set_float("speed", speed);
        run(&mut i, 1.0);
        let rm = i.take_root_motion();
        assert!((rm.t.z - speed).abs() < 0.06 * speed.max(0.5), "speed {speed}: root motion {}", rm.t.z);
    }
    let mut i = inst(&a);
    i.set_float("speed", 0.75);
    i.tick(DT);
    assert!((i.pose().t[0].y - 1.05).abs() < 0.01);
}

#[test]
fn blend_space_2d_is_delaunay_barycentric_and_clamps_outside() {
    let pts = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0), Vec2::new(0.5, 0.5)];
    let mut a = asset(vec![float("x"), float("y")], vec![], 0);
    a.nodes.push(NodeDef::BlendSpace2D {
        x_param: "x".into(),
        y_param: "y".into(),
        samples: ["idle", "walk", "run", "wave", "lean"].iter().zip(pts).map(|(c, p)| Sample2D { x: p.x, y: p.y, clip: (*c).into() }).collect(),
        smoothing: 0.0,
        sync: None,
        root_motion: false,
    });
    let bs = build(&a).unwrap();
    let CNode::Bs2 { tri, clips, .. } = &bs.nodes[0] else { panic!() };
    assert!(tri.tris.len() >= 4, "5 points in a square with a centre triangulate into 4 triangles");
    let mut w = Vec::new();
    for (k, p) in pts.iter().enumerate() {
        bs2_weights(tri, *p, clips.len(), &mut w);
        assert!((w[k] - 1.0).abs() < 1e-4, "sample {k} weight {}", w[k]);
    }
    bs2_weights(tri, Vec2::new(0.25, 0.5), clips.len(), &mut w);
    assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    assert!(w[4] > 0.3 && w[0] > 0.1 && w[2] > 0.1, "{w:?}");
    // barycentric interpolation reproduces the query position (linear precision)
    let reproduced: Vec2 = w.iter().zip(pts).map(|(wk, p)| p * *wk).sum();
    assert!((reproduced - Vec2::new(0.25, 0.5)).length() < 1e-4);
    // outside the hull clamps to the nearest vertex
    bs2_weights(tri, Vec2::new(3.0, 3.0), clips.len(), &mut w);
    assert!((w[3] - 1.0).abs() < 1e-4);
}

#[test]
fn layered_blend_masks_upper_body_only() {
    let a = asset(
        vec![float("w")],
        vec![
            clip_node("idle"),
            clip_node("wave"),
            NodeDef::Layered { base: 0, layers: vec![LayerDef { input: 1, mask: MaskDef { include: vec!["Spine".into()], exclude: vec![], feather: 0 }, weight: 1.0, weight_param: Some("w".into()), additive: false }] },
        ],
        2,
    );
    let mut i = inst(&a);
    i.set_float("w", 1.0);
    i.tick(DT);
    let p = i.pose();
    assert!((p.t[0].y - 1.0).abs() < 1e-4, "hips (outside mask) must stay on the base layer");
    assert!(p.r[11].angle_between(Quat::IDENTITY) > 1.0, "left arm under Spine takes the layer");
    i.set_float("w", 0.0);
    i.tick(DT);
    assert!(i.pose().r[11].angle_between(Quat::IDENTITY) < 0.05);
}

#[test]
fn additive_clip_adds_delta_on_top_of_base() {
    let mut a = asset(
        vec![float("amount")],
        vec![clip_node("walk"), clip_node("lean_add"), NodeDef::Additive { base: 0, add: 1, weight: 1.0, weight_param: Some("amount".into()) }],
        2,
    );
    a.additive_clips.push(AdditiveClipDef { name: "lean_add".into(), source: "lean".into(), reference: Some("idle".into()), ref_time: 0.0, mesh_space: false });
    let mut i = inst(&a);
    i.set_float("amount", 1.0);
    i.tick(DT);
    let spine = i.pose().r[1];
    assert!((spine.angle_between(Quat::IDENTITY) - 30f32.to_radians()).abs() < 0.02, "full additive weight adds the 30 degree lean");
    assert!((i.pose().t[0].y - 1.1).abs() < 1e-3, "translation delta of lean vs idle is zero: base walk height kept");
    i.set_float("amount", 0.5);
    i.tick(DT);
    assert!((i.pose().r[1].angle_between(Quat::IDENTITY) - 15f32.to_radians()).abs() < 0.02);
    // mesh-space additive of a rotation on a root-level chain matches the local-space result
    let mut b = a.clone();
    b.additive_clips[0].mesh_space = true;
    b.nodes[2] = NodeDef::Additive { base: 0, add: 1, weight: 1.0, weight_param: None };
    let mut j = inst(&b);
    j.tick(DT);
    assert!((j.pose().r[1].angle_between(Quat::IDENTITY) - 30f32.to_radians()).abs() < 0.03);
}

#[test]
fn montage_sections_branching_notifies_events_and_root_motion() {
    let mut a = asset(vec![], vec![clip_node("idle"), NodeDef::Slot { name: "Full".into(), input: 0, mask: None }], 1);
    a.montages.push(MontageDef {
        name: "combo".into(),
        clip: "attack".into(),
        slot: "Full".into(),
        blend_in: 0.1,
        blend_out: 0.2,
        rate: 1.0,
        root_motion: true,
        sections: vec![MontageSection { name: "windup".into(), start: 0.0 }, MontageSection { name: "loop".into(), start: 1.0 }, MontageSection { name: "recover".into(), start: 2.0 }],
        links: vec![("loop".into(), "loop".into())],
        notifies: vec![],
    });
    let mut i = inst(&a);
    run(&mut i, 0.3);
    assert!(!i.is_montage_playing("combo"));
    assert!(i.play_montage("combo", 1.0));
    assert!(!i.play_montage("nope", 1.0));
    let mut events = Vec::new();
    for _ in 0..(2.6 / DT) as usize {
        i.tick(DT);
        events.extend(i.drain_events());
    }
    assert_eq!(i.montage_section("combo"), Some("loop"), "branching keeps looping");
    let loops = events.iter().filter(|e| e.kind == AnimEventKind::SectionStarted && e.name == "loop").count();
    assert!(loops >= 2, "loop section re-entered: {loops}");
    assert!(i.pose().r[1].angle_between(Quat::IDENTITY) > 0.0, "slot blends the montage pose over the graph pose");
    assert!(i.set_next_section("combo", "loop", "recover"));
    for _ in 0..(1.6 / DT) as usize {
        i.tick(DT);
        events.extend(i.drain_events());
    }
    assert!(events.iter().any(|e| e.kind == AnimEventKind::SectionStarted && e.name == "recover"));
    for _ in 0..(1.0 / DT) as usize {
        i.tick(DT);
        events.extend(i.drain_events());
    }
    assert!(events.iter().any(|e| e.kind == AnimEventKind::MontageEnded && e.name == "combo"), "montage end event");
    assert!(!i.is_montage_playing("combo"));
    assert!(events.iter().filter(|e| e.kind == AnimEventKind::Notify && e.name == "hit").count() >= 1);
    assert!(events.iter().any(|e| e.kind == AnimEventKind::StateBegin && e.name == "combo_window"));
    assert!(events.iter().any(|e| e.kind == AnimEventKind::StateEnd && e.name == "combo_window"));
    let rm = i.take_root_motion();
    assert!(rm.t.z > 1.5, "montage root motion reaches the mover: {}", rm.t.z);
}

#[test]
fn montage_interrupt_jump_and_replication_snapshot() {
    let mut a = asset(vec![], vec![clip_node("idle"), NodeDef::Slot { name: "Full".into(), input: 0, mask: None }], 1);
    for n in ["a", "b"] {
        a.montages.push(MontageDef {
            name: n.into(),
            clip: "attack".into(),
            slot: "Full".into(),
            blend_in: 0.1,
            blend_out: 0.1,
            rate: 1.0,
            root_motion: false,
            sections: vec![MontageSection { name: "one".into(), start: 0.0 }, MontageSection { name: "two".into(), start: 1.5 }],
            links: vec![],
            notifies: vec![],
        });
    }
    let mut i = inst(&a);
    i.play_montage("a", 1.0);
    run(&mut i, 0.3);
    assert!(i.jump_to_section("a", "two"));
    assert_eq!(i.montage_section("a"), Some("two"));
    i.play_montage("b", 1.0);
    let mut ev = Vec::new();
    run(&mut i, 0.5);
    ev.extend(i.drain_events());
    assert!(ev.iter().any(|e| e.kind == AnimEventKind::MontageInterrupted && e.name == "a"), "same-slot montage interrupts the old one");
    run(&mut i, 0.2);
    let snaps = i.montage_snapshots();
    let mut remote = inst(&a);
    remote.apply_montage_snapshots(&snaps, 0.05);
    let rs = remote.montage_snapshots();
    let want = snaps.iter().find(|s| s.montage == "b").unwrap();
    let got = rs.iter().find(|s| s.montage == "b").unwrap();
    assert!((want.time - got.time).abs() < 0.06 && want.section == got.section);
}

fn clip_phase(i: &AnimGraphInstance, id: usize) -> f32 {
    let g = i.graph();
    let CNode::Clip { clip, .. } = &g.nodes[id] else { panic!() };
    match &i.rt[id] {
        NodeRt::Clip(rt) => rt.time / g.clips[*clip].duration,
        _ => panic!(),
    }
}

#[test]
fn sync_group_follower_tracks_leader_phase() {
    let sync = |role| Some(SyncRef { group: "locomotion".into(), role });
    let a = asset(
        vec![float("alpha")],
        vec![
            NodeDef::Clip { clip: "walk".into(), rate: 1.0, rate_param: None, looping: true, sync: sync(SyncRole::Either), root_motion: false, start_normalized: 0.0 },
            NodeDef::Clip { clip: "walk_slow".into(), rate: 1.0, rate_param: None, looping: true, sync: sync(SyncRole::Either), root_motion: false, start_normalized: 0.6 },
            NodeDef::Blend { a: 0, b: 1, alpha: 0.0, alpha_param: Some("alpha".into()) },
        ],
        2,
    );
    let mut i = inst(&a);
    i.set_float("alpha", 0.8);
    run(&mut i, 1.3);
    let (p0, p1) = (clip_phase(&i, 0), clip_phase(&i, 1));
    let d = (p0 - p1).abs().min(1.0 - (p0 - p1).abs());
    assert!(d < 0.02, "phases {p0} {p1}");
    // control: without sync the 1 s and 2 s clips drift apart
    let mut b = a.clone();
    for n in &mut b.nodes {
        if let NodeDef::Clip { sync, .. } = n {
            *sync = None;
        }
    }
    let mut j = inst(&b);
    j.set_float("alpha", 0.8);
    run(&mut j, 0.7);
    let (q0, q1) = (clip_phase(&j, 0), clip_phase(&j, 1));
    let dj = (q0 - q1).abs().min(1.0 - (q0 - q1).abs());
    assert!(dj > 0.1, "control: unsynced clips must drift ({dj})");
}

#[test]
fn sync_markers_align_foot_contacts() {
    let (ch, mut clips) = character();
    let mut c0 = clips.iter().find(|c| c.name == "walk").unwrap().clone();
    c0.name = "m0".into();
    c0.markers = vec![SyncMarker { time: 0.0, name: "l".into() }, SyncMarker { time: 0.5, name: "r".into() }];
    let mut c1 = clips.iter().find(|c| c.name == "walk_slow").unwrap().clone();
    c1.name = "m1".into();
    c1.markers = vec![SyncMarker { time: 0.0, name: "l".into() }, SyncMarker { time: 1.5, name: "r".into() }];
    clips.push(c0);
    clips.push(c1);
    let sync = |role| Some(SyncRef { group: "g".into(), role });
    let a = asset(
        vec![],
        vec![
            NodeDef::Clip { clip: "m0".into(), rate: 1.0, rate_param: None, looping: true, sync: sync(SyncRole::Leader), root_motion: false, start_normalized: 0.0 },
            NodeDef::Clip { clip: "m1".into(), rate: 1.0, rate_param: None, looping: true, sync: sync(SyncRole::Follower), root_motion: false, start_normalized: 0.0 },
            NodeDef::Blend { a: 0, b: 1, alpha: 0.5, alpha_param: None },
        ],
        2,
    );
    let g = Arc::new(compile_graph(&a, &CompileInputs { skeleton: &ch.skeleton, clips: &clips, search_dbs: vec![] }).unwrap());
    let mut i = AnimGraphInstance::new(g.clone());
    run(&mut i, 0.9);
    let t0 = match &i.rt[0] {
        NodeRt::Clip(r) => r.time,
        _ => panic!(),
    };
    let t1 = match &i.rt[1] {
        NodeRt::Clip(r) => r.time,
        _ => panic!(),
    };
    let (p0, p1) = (marker_phase(&g.clips[0], t0).unwrap(), marker_phase(&g.clips[1], t1).unwrap());
    assert!((p0 - p1).abs() < 0.02, "marker phases {p0} {p1} at times {t0} {t1}");
    assert!(t1 > 1.5, "follower mapped into its own second marker interval, t1={t1}");
}

#[test]
fn foot_contact_markers_detected_from_motion() {
    let mut g = ProceduralGlb::humanoid(1.0);
    g.clips.push(ProceduralClip {
        name: "step".into(),
        times: vec![0.0, 0.25, 0.5, 1.0],
        translations: vec![(7, vec![[0.0, -0.45, 0.0], [0.0, -0.25, 0.2], [0.0, -0.45, 0.4], [0.0, -0.45, 0.4]])],
        rotations: vec![],
        morph_weights: None,
        extras: None,
    });
    let ch = load_gltf_character(&g.to_glb(), &|_| None).unwrap();
    let clips = AuthoredClip::library_from_gltf(&ch);
    let m = detect_foot_markers(&clips[0], &ch.skeleton, 7, "foot_l", 0.03, 0.08);
    assert!(!m.is_empty() && m[0].name == "foot_l_down");
}

#[test]
fn curves_drive_morph_weights_and_gameplay_outputs() {
    let mut a = asset(vec![float("w")], vec![clip_node("face")], 0);
    a.bindings.push(CurveBinding { curve: "glow".into(), scale: 0.1, bias: 0.0, output: "material.emissive".into() });
    let mut i = inst(&a);
    run(&mut i, 0.5);
    let jaw = crate::character_ai::FACS_CHANNELS.iter().position(|c| *c == "jawOpen").unwrap();
    assert!((i.morph_weights()[jaw] - 0.5).abs() < 0.03, "{}", i.morph_weights()[jaw]);
    assert!((i.curve("glow").unwrap() - 5.0).abs() < 0.2);
    let out = i.bound_outputs();
    assert_eq!(out[0].0, "material.emissive");
    assert!((out[0].1 - 0.5).abs() < 0.03);
    // the custom (non-ARKit) morph target got a free channel and is driven
    let driven = i.morph_weights().iter().enumerate().filter(|(c, w)| *c != jaw && **w > 0.1).count();
    assert_eq!(driven, 1);
}

#[test]
fn set_curve_and_curve_condition_close_the_loop() {
    // gameplay param -> curve "alert" -> state machine transition on the curve
    let a = asset(
        vec![float("alert_level")],
        vec![
            clip_node("idle"),
            NodeDef::SetCurve { input: 0, curve: "alert".into(), param: "alert_level".into() },
            clip_node("wave"),
            NodeDef::StateMachine(StateMachineDef {
                states: vec![StateDef { name: "calm".into(), node: Some(1) }, StateDef { name: "alarmed".into(), node: Some(2) }],
                transitions: vec![TransitionDef { from: Some("calm".into()), to: "alarmed".into(), conditions: vec![Condition::Curve { name: "alert".into(), op: CmpOp::Gt, value: 0.5 }], duration: 0.0, mode: TransitionMode::Cut, priority: 0, exit_time: None }],
                entry: "calm".into(),
            }),
        ],
        3,
    );
    let mut i = inst(&a);
    run(&mut i, 0.1);
    assert_eq!(i.active_states()[0].1, "calm");
    i.set_float("alert_level", 1.0);
    run(&mut i, 0.1);
    assert_eq!(i.active_states()[0].1, "alarmed");
}

#[test]
fn root_motion_from_clip_node_reaches_mover_and_pose_stays_in_place() {
    let a = asset(vec![], vec![clip_node_rm("walk")], 0);
    let mut i = inst(&a);
    let mut total = Vec3::ZERO;
    for _ in 0..120 {
        i.tick(DT);
        total += i.take_root_motion().t;
        assert!(i.pose().t[0].z.abs() < 1e-4, "pose is root-motion free");
    }
    assert!((total.z - 3.0).abs() < 0.02, "2 s of 1.5 m/s walking: {}", total.z);
    let b = asset(vec![], vec![clip_node("walk")], 0);
    let mut j = inst(&b);
    run(&mut j, 1.0);
    assert!(j.take_root_motion().t.length() < 1e-5);
}

#[test]
fn two_bone_ik_node_reaches_param_target() {
    let a = asset(
        vec![vec3("hand_target")],
        vec![
            clip_node("idle"),
            NodeDef::TwoBoneIk { input: 0, chain: ["LeftArm".into(), "LeftForeArm".into(), "LeftHand".into()], target_param: "hand_target".into(), pole_param: None, weight_param: None, weight: 1.0 },
        ],
        1,
    );
    let mut i = inst(&a);
    i.tick(DT);
    let g = i.graph().clone();
    let start = g.topo.world_pos(i.pose(), 13);
    let target = start + Vec3::new(0.15, 0.2, 0.15);
    i.set_vec3("hand_target", target);
    i.tick(DT);
    let reached = g.topo.world_pos(i.pose(), 13);
    assert!(reached.distance(target) < 0.02, "hand at {reached:?} want {target:?}");
}

#[test]
fn control_rig_node_foot_placement_and_aim() {
    let a = asset(
        vec![vec3("hand_l"), float("ground_l"), float("ground_r"), float("aim_yaw"), float("aim_pitch")],
        vec![
            clip_node("idle"),
            NodeDef::ControlRig { input: 0, rig: ControlRigDef::humanoid(), effectors: vec![("arm_l_ik".into(), "hand_l".into())], poles: vec![], full_body: false, weight: 1.0 },
            NodeDef::FootPlacement { input: 1, pelvis: "Hips".into(), left_leg: ["LeftUpLeg".into(), "LeftLeg".into(), "LeftFoot".into()], right_leg: ["RightUpLeg".into(), "RightLeg".into(), "RightFoot".into()], ground_left: "ground_l".into(), ground_right: "ground_r".into(), foot_height: 0.0, max_pelvis_drop: 0.3, weight: 1.0 },
            NodeDef::AimOffset { input: 2, yaw_param: "aim_yaw".into(), pitch_param: "aim_pitch".into(), bones: vec![("Spine".into(), 1.0), ("Spine2".into(), 1.0), ("Head".into(), 0.5)], max_yaw_deg: 60.0, max_pitch_deg: 40.0, samples: vec![], weight: 1.0 },
        ],
        3,
    );
    let mut i = inst(&a);
    let g = i.graph().clone();
    i.tick(DT);
    let hand0 = g.topo.world_pos(i.pose(), 13);
    let foot0 = g.topo.world_pos(i.pose(), 7).y;
    let tgt = hand0 + Vec3::new(0.1, 0.15, 0.2);
    i.set_vec3("hand_l", tgt);
    i.set_float("ground_l", foot0 - 0.1);
    i.set_float("ground_r", foot0);
    i.set_float("aim_yaw", 40.0);
    i.set_float("aim_pitch", 10.0);
    i.tick(DT);
    let p = i.pose().clone();
    // the hand is carried by the aim rotation and pelvis drop applied after the rig node, so
    // only a loose bound holds on the combined graph; exact reach is checked on the rig alone
    let reach_err = g.topo.world_pos(&p, 13).distance(tgt);
    assert!(reach_err < 0.3, "combined graph reach {reach_err}");
    let rig_only = asset(
        vec![vec3("hand_l")],
        vec![clip_node("idle"), NodeDef::ControlRig { input: 0, rig: ControlRigDef::humanoid(), effectors: vec![("arm_l_ik".into(), "hand_l".into())], poles: vec![], full_body: false, weight: 1.0 }],
        1,
    );
    let mut r = inst(&rig_only);
    r.tick(DT);
    r.set_vec3("hand_l", tgt);
    r.tick(DT);
    assert!(g.topo.world_pos(r.pose(), 13).distance(tgt) < 0.02, "rig node reaches its target");
    assert!((g.topo.world_pos(&p, 7).y - (foot0 - 0.1)).abs() < 0.04, "left foot planted lower");
    assert!(p.r[1].angle_between(Quat::IDENTITY) > 0.1, "aim rotated the spine");
    i.set_float("aim_yaw", 170.0);
    i.tick(DT);
    let ang = i.pose().r[1].angle_between(Quat::IDENTITY) + i.pose().r[2].angle_between(Quat::IDENTITY) + i.pose().r[4].angle_between(Quat::IDENTITY);
    assert!(ang < 1.3, "total aim clamped to 60deg: {ang}");
}

#[test]
fn aim_offset_from_authored_additive_poses() {
    let mut a = asset(
        vec![float("yaw"), float("pitch")],
        vec![
            clip_node("idle"),
            NodeDef::AimOffset {
                input: 0,
                yaw_param: "yaw".into(),
                pitch_param: "pitch".into(),
                bones: vec![],
                max_yaw_deg: 90.0,
                max_pitch_deg: 90.0,
                weight: 1.0,
                samples: vec![
                    Sample2D { x: -90.0, y: 0.0, clip: "aim_left".into() },
                    Sample2D { x: 0.0, y: 0.0, clip: "aim_centre".into() },
                    Sample2D { x: 90.0, y: 0.0, clip: "aim_right".into() },
                    Sample2D { x: 0.0, y: 60.0, clip: "aim_up".into() },
                ],
            },
        ],
        1,
    );
    for (n, src) in [("aim_left", "lean"), ("aim_centre", "idle"), ("aim_right", "lean"), ("aim_up", "lean")] {
        a.additive_clips.push(AdditiveClipDef { name: n.into(), source: src.into(), reference: Some("idle".into()), ref_time: 0.0, mesh_space: false });
    }
    let mut i = inst(&a);
    i.set_float("yaw", 90.0);
    i.tick(DT);
    assert!((i.pose().r[1].angle_between(Quat::IDENTITY) - 30f32.to_radians()).abs() < 0.03, "right aim pose applied additively");
    i.set_float("yaw", 0.0);
    i.tick(DT);
    assert!(i.pose().r[1].angle_between(Quat::IDENTITY) < 0.02, "centre pose is neutral");
}

#[test]
fn linked_layer_swap_is_inertialized() {
    let mut a = asset(vec![], vec![clip_node("idle"), clip_node("wave"), NodeDef::Linked { layer: "weapon".into(), default: 0 }], 2);
    a.linked_layers.push(LinkedLayerDef { layer: "weapon".into(), options: vec![("none".into(), 0), ("rifle".into(), 1)] });
    let mut i = inst(&a);
    run(&mut i, 0.2);
    let before = i.pose().t[0].y;
    assert!((before - 1.0).abs() < 1e-3);
    assert!(i.set_linked_layer("weapon", "rifle"));
    assert!(!i.set_linked_layer("weapon", "bazooka"));
    i.tick(DT);
    let step = (i.pose().t[0].y - before).abs();
    assert!(step < 0.1, "swap from 1.0 to 1.3 is hidden by inertialization: first step {step}");
    run(&mut i, 1.0);
    assert!((i.pose().t[0].y - 1.3).abs() < 0.01);
}

#[test]
fn pose_asset_weights_driven_by_param() {
    let mut a = asset(vec![float("smile")], vec![clip_node("idle"), NodeDef::PoseAsset { input: 0, asset: "poses".into(), drivers: vec![("lean_pose".into(), "smile".into())] }], 1);
    a.pose_assets.push(PoseAssetDef {
        name: "poses".into(),
        poses: vec![PoseDef { name: "lean_pose".into(), clip: "lean".into(), time: 0.0 }],
        additive_base: Some(PoseDef { name: "base".into(), clip: "idle".into(), time: 0.0 }),
    });
    let mut i = inst(&a);
    i.set_float("smile", 0.5);
    i.tick(DT);
    assert!((i.pose().r[1].angle_between(Quat::IDENTITY) - 15f32.to_radians()).abs() < 0.02);
}

#[test]
fn compile_errors_name_the_problem() {
    let e = build(&asset(vec![], vec![clip_node("nope")], 0)).err().unwrap();
    assert!(e.contains("clip 'nope' not found"), "{e}");
    let e = build(&asset(vec![], vec![NodeDef::Blend { a: 0, b: 1, alpha: 0.0, alpha_param: Some("missing".into()) }, clip_node("idle")], 0)).err().unwrap();
    assert!(e.contains("parameter 'missing'"), "{e}");
    let e = build(&asset(vec![], vec![clip_node("idle"), NodeDef::Blend { a: 0, b: 0, alpha: 0.5, alpha_param: None }], 1)).err().unwrap();
    assert!(e.contains("trees"), "{e}");
    let e = build(&asset(vec![], vec![NodeDef::Blend { a: 5, b: 0, alpha: 0.5, alpha_param: None }], 0)).err().unwrap();
    assert!(e.contains("out of range"), "{e}");
    let e = build(&asset(vec![vec3("x")], vec![NodeDef::TwoBoneIk { input: 1, chain: ["Hips".into(), "Head".into(), "LeftHand".into()], target_param: "x".into(), pole_param: None, weight_param: None, weight: 1.0 }, clip_node("idle")], 0)).err().unwrap();
    assert!(e.contains("parent chain"), "{e}");
}

#[test]
fn asset_json_roundtrip_and_version_gate() {
    let a = locomotion_sm(TransitionMode::Inertial);
    let s = a.to_json().unwrap();
    assert_eq!(AnimGraphAsset::from_json(&s).unwrap(), a);
    let mut v: serde_json::Value = serde_json::from_str(&s).unwrap();
    v["version"] = json!(99);
    assert!(AnimGraphAsset::from_json(&v.to_string()).is_err());
    assert!(AnimGraphAsset::from_json("{").is_err());
}

#[test]
fn parallel_batch_matches_sequential_exactly() {
    let a = locomotion_sm(TransitionMode::Inertial);
    let g = build(&a).unwrap();
    let mut seq: Vec<AnimGraphInstance> = (0..64).map(|_| AnimGraphInstance::new(g.clone())).collect();
    let mut par: Vec<AnimGraphInstance> = (0..64).map(|_| AnimGraphInstance::new(g.clone())).collect();
    for (k, (s, p)) in seq.iter_mut().zip(par.iter_mut()).enumerate() {
        s.set_float("speed", (k % 5) as f32 * 0.5);
        p.set_float("speed", (k % 5) as f32 * 0.5);
    }
    for _ in 0..90 {
        for s in &mut seq {
            s.tick(DT);
        }
        tick_batch(&mut par, DT);
    }
    for (s, p) in seq.iter().zip(&par) {
        assert_eq!(s.skin_matrices(), p.skin_matrices());
    }
}

#[test]
fn motion_match_node_selects_clip_for_velocity_and_inertializes_jump() {
    let (ch, clips) = character();
    let names = ["idle", "walk", "run"];
    let sel: Vec<AuthoredClip> = names.iter().map(|n| clips.iter().find(|c| c.name == *n).unwrap().clone()).collect();
    let schema = PoseSearchSchema::locomotion(0, vec![7, 10]);
    let db = Arc::new(PoseSearchDb::build(schema, &ch.skeleton, &sel, &[]).unwrap());
    let a = asset(vec![vec3("vel")], vec![NodeDef::MotionMatch { database: "loco".into(), velocity_param: "vel".into(), facing_param: None, search_interval: 0.05, blend_halflife: 0.1 }], 0);
    let g = Arc::new(compile_graph(&a, &CompileInputs { skeleton: &ch.skeleton, clips: &clips, search_dbs: vec![("loco".into(), db)] }).unwrap());
    let mut i = AnimGraphInstance::new(g);
    i.set_vec3("vel", Vec3::new(0.0, 0.0, 4.0));
    let mut total = Vec3::ZERO;
    let mut worst_step = 0.0f32;
    i.tick(DT);
    let mut prev = i.pose().t[0].y;
    for _ in 0..120 {
        i.tick(DT);
        total += i.take_root_motion().t;
        worst_step = worst_step.max((i.pose().t[0].y - prev).abs());
        prev = i.pose().t[0].y;
    }
    assert!(total.z > 6.0, "running clip selected, travelled {}", total.z);
    assert!(worst_step < 0.05, "clip switches are inertialized: step {worst_step}");
    i.set_vec3("vel", Vec3::ZERO);
    run(&mut i, 1.5);
    i.take_root_motion();
    run(&mut i, 1.0);
    assert!(i.take_root_motion().t.z < 0.3, "idle selected after stopping");
}

/// 1,000 animated characters, graph with state machine + blend space + layered blend.
/// `cargo test --release -p aether-core --lib anim_graph_rt::tests::benchmark_1000 -- --ignored --nocapture`
#[test]
#[ignore]
fn benchmark_1000_characters() {
    let a = asset(
        vec![float("speed")],
        vec![
            clip_node("idle"),
            NodeDef::BlendSpace1D {
                param: "speed".into(),
                samples: vec![Sample1D { pos: 0.0, clip: "idle".into() }, Sample1D { pos: 1.5, clip: "walk".into() }, Sample1D { pos: 4.0, clip: "run".into() }],
                smoothing: 0.1,
                sync: Some(SyncRef { group: "loco".into(), role: SyncRole::Either }),
                root_motion: true,
            },
            NodeDef::StateMachine(StateMachineDef {
                states: vec![StateDef { name: "idle".into(), node: Some(0) }, StateDef { name: "move".into(), node: Some(1) }],
                transitions: vec![
                    TransitionDef { from: Some("idle".into()), to: "move".into(), conditions: vec![Condition::Param { name: "speed".into(), op: CmpOp::Gt, value: 0.2 }], duration: 0.3, mode: TransitionMode::Inertial, priority: 0, exit_time: None },
                    TransitionDef { from: Some("move".into()), to: "idle".into(), conditions: vec![Condition::Param { name: "speed".into(), op: CmpOp::Le, value: 0.2 }], duration: 0.3, mode: TransitionMode::Inertial, priority: 0, exit_time: None },
                ],
                entry: "idle".into(),
            }),
            clip_node("wave"),
            NodeDef::Layered { base: 2, layers: vec![LayerDef { input: 3, mask: MaskDef { include: vec!["Spine".into()], exclude: vec![], feather: 2 }, weight: 0.5, weight_param: None, additive: false }] },
        ],
        4,
    );
    let g = build(&a).unwrap();
    let mut chars: Vec<AnimGraphInstance> = (0..1000).map(|_| AnimGraphInstance::new(g.clone())).collect();
    for (k, c) in chars.iter_mut().enumerate() {
        c.set_float("speed", (k % 40) as f32 * 0.1);
    }
    for _ in 0..30 {
        tick_batch(&mut chars, DT);
    }
    let frames = 200;
    let t0 = std::time::Instant::now();
    for _ in 0..frames {
        tick_batch(&mut chars, DT);
    }
    let par_ms = t0.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    let t1 = std::time::Instant::now();
    for _ in 0..50 {
        for c in &mut chars {
            c.tick(DT);
        }
    }
    let seq_ms = t1.elapsed().as_secs_f64() * 1000.0 / 50.0;
    println!("anim_graph 1000 characters, {} joints: parallel {par_ms:.3} ms/frame, single thread {seq_ms:.3} ms/frame, threads {}", g.joint_count(), rayon::current_num_threads());
}

fn simulate_actor(i: &mut AnimGraphInstance, seconds: f32) -> (Vec3, f32) {
    let (mut pos, mut yaw) = (Vec3::ZERO, 0.0f32);
    for _ in 0..(seconds / DT).round() as usize {
        i.set_actor_transform(pos, yaw);
        i.tick(DT);
        let rm = i.take_root_motion();
        pos += Quat::from_rotation_y(yaw) * rm.t;
        yaw += rm.r.to_euler(glam::EulerRot::YXZ).0;
    }
    (pos, yaw)
}

#[test]
fn motion_warping_lands_root_motion_on_the_target() {
    use crate::anim_clip::ClipNotify;
    use crate::anim_warp::WarpTarget;
    let (ch, mut clips) = character();
    clips.iter_mut().find(|c| c.name == "attack").unwrap().notifies.push(ClipNotify { time: 0.5, duration: 1.5, name: "warp:lunge".into(), payload: String::new() });
    let a = asset(vec![], vec![clip_node_rm("attack")], 0);
    let g = Arc::new(compile_graph(&a, &CompileInputs { skeleton: &ch.skeleton, clips: &clips, search_dbs: vec![] }).unwrap());
    // control: no target registered, the clip's own travel is 2 m straight ahead
    let mut plain = AnimGraphInstance::new(g.clone());
    let (p0, _) = simulate_actor(&mut plain, 2.0);
    assert!((p0 - Vec3::new(0.0, 0.0, 2.0)).length() < 0.05, "unwarped {p0:?}");
    // warped: the window ends exactly on the target and facing
    let mut w = AnimGraphInstance::new(g.clone());
    let target = Vec3::new(0.6, 0.0, 2.6);
    w.set_warp_target("lunge", WarpTarget { position: target, yaw: Some(0.8) });
    let (p, yaw) = simulate_actor(&mut w, 2.0);
    assert!((p - target).length() < 0.03, "warped end {p:?} want {target:?}");
    assert!((yaw - 0.8).abs() < 0.03, "yaw {yaw}");
    // releasing the target restores the authored motion
    let mut r = AnimGraphInstance::new(g);
    r.set_warp_target("lunge", WarpTarget { position: target, yaw: None });
    r.clear_warp_target("lunge");
    let (p2, _) = simulate_actor(&mut r, 2.0);
    assert!((p2 - p0).length() < 1.0e-4);
}

fn move_graph() -> Arc<CompiledGraph> {
    build(&asset(vec![], vec![clip_node_rm("run")], 0)).unwrap()
}

#[test]
fn budgeted_crowd_interpolates_skipped_frames_and_keeps_root_motion() {
    use crate::anim_budget::{BudgetInput, BudgetSettings, BudgetedCrowd};
    let g = move_graph();
    // budget so tight that everything runs at the slowest visible interval
    let mut crowd = BudgetedCrowd::new((0..8).map(|_| AnimGraphInstance::new(g.clone())).collect(), BudgetSettings { budget_ms: 0.001, ..Default::default() });
    crowd.budget.cost_ms = 0.05;
    let mut reference = AnimGraphInstance::new(g.clone());
    let inputs: Vec<BudgetInput> = (0..8).map(|i| BudgetInput { importance: i as f32, visible: true }).collect();
    let (mut crowd_z, mut ref_z) = (0.0f32, 0.0f32);
    let mut evaluated = 0;
    let mut prev_hips = crowd.chars[0].shown_pose().t[0];
    let mut worst_jump = 0.0f32;
    for _ in 0..240 {
        let st = crowd.update(DT, &inputs);
        evaluated += st.evaluated;
        reference.tick(DT);
        ref_z += reference.take_root_motion().t.z;
        crowd_z += crowd.chars[0].take_root_motion().t.z;
        let h = crowd.chars[0].shown_pose().t[0];
        worst_jump = worst_jump.max((h - prev_hips).length());
        prev_hips = h;
    }
    assert!(evaluated <= 8 * 240 / 8 + 8, "evaluations cut to the slowest interval: {evaluated}");
    // root motion is delayed by at most one interval but not lost
    assert!((ref_z - crowd_z).abs() < 4.0 * 8.0 * DT * 4.0, "ref {ref_z} crowd {crowd_z}");
    assert!(crowd_z > 0.8 * ref_z);
    // pose steps stay small because skipped frames are interpolated (no pop at each evaluation)
    assert!(worst_jump < 0.12, "worst hips step {worst_jump}");
}

/// `cargo test --release -p aether-core --lib budgeted_crowd_report -- --ignored --nocapture`
#[test]
#[ignore]
fn budgeted_crowd_report() {
    use crate::anim_budget::{BudgetInput, BudgetSettings, BudgetedCrowd};
    let g = move_graph();
    for budget_ms in [1000.0f32, 2.0, 1.0] {
        let mut crowd = BudgetedCrowd::new((0..1000).map(|_| AnimGraphInstance::new(g.clone())).collect(), BudgetSettings { budget_ms, ..Default::default() });
        let inputs: Vec<BudgetInput> = (0..1000).map(|i| BudgetInput { importance: (1000 - i) as f32, visible: true }).collect();
        for _ in 0..60 {
            crowd.update(DT, &inputs);
        }
        let t0 = std::time::Instant::now();
        let mut ev = 0;
        for _ in 0..200 {
            ev += crowd.update(DT, &inputs).evaluated;
        }
        println!("budget {budget_ms} ms: {:.3} ms/frame wall, {:.0} evaluations/frame of 1000", t0.elapsed().as_secs_f64() * 1000.0 / 200.0, ev as f64 / 200.0);
    }
}

#[test]
fn socket_follows_the_animated_joint() {
    let a = asset(vec![], vec![clip_node("wave")], 0);
    let mut i = inst(&a);
    run(&mut i, 0.2);
    let hand = i.socket_world("LeftHand", Mat4::IDENTITY).unwrap();
    let joint = i.graph().joint_index("LeftHand").unwrap();
    assert!(hand.abs_diff_eq(i.joint_world(joint).unwrap(), 1.0e-6));
    // the raised arm (wave clip) lifts the hand above its rest height, and a local offset is
    // expressed in the joint's own frame
    let rest = i.graph().topo.world_pos(&{
        let mut p = Pose::new(i.graph().joint_count(), 0);
        p.set_rest(&i.graph().rest);
        p
    }, joint);
    assert!(hand.w_axis.truncate().distance(rest) > 0.1, "hand moved with the animation");
    let off = i.socket_world("LeftHand", Mat4::from_translation(Vec3::new(0.0, 0.1, 0.0))).unwrap();
    assert!((off.w_axis.truncate().distance(hand.w_axis.truncate()) - 0.1).abs() < 1.0e-4);
    assert!(i.socket_world("Nope", Mat4::IDENTITY).is_none());
}

#[test]
fn shared_group_serves_many_followers_from_few_leaders() {
    use crate::anim_crowd::{LeaderSpec, SharedAnimGroup};
    let g = build(&locomotion_sm(TransitionMode::Inertial)).unwrap();
    let specs = vec![
        LeaderSpec { params: vec![("speed".into(), 0.0)], warmup_s: 0.0 },
        LeaderSpec { params: vec![("speed".into(), 1.0)], warmup_s: 0.0 },
        LeaderSpec { params: vec![("speed".into(), 1.0)], warmup_s: 0.37 },
    ];
    let mut grp = SharedAnimGroup::new(g.clone(), specs);
    for _ in 0..90 {
        grp.tick(DT);
    }
    // followers asking for a gait land on a leader that plays it, spread over equal leaders
    let idle = grp.pick(&[("speed", 0.0)], 5);
    assert_eq!(idle, 0);
    let walkers: std::collections::BTreeSet<usize> = (0..10).map(|k| grp.pick(&[("speed", 1.0)], k)).collect();
    assert_eq!(walkers, [1usize, 2].into_iter().collect());
    // the two walking leaders are out of phase, so the crowd does not move in lock step
    assert!(grp.skin(1) != grp.skin(2));
    // and a follower's pose is exactly the leader's evaluated pose
    let mut solo = AnimGraphInstance::new(g);
    solo.set_float("speed", 1.0);
    for _ in 0..90 {
        solo.tick(DT);
    }
    assert_eq!(solo.skin_matrices(), grp.skin(1));
}

#[test]
fn vat_bake_matches_skinning_and_quantises_within_bounds() {
    use crate::anim_crowd::bake_vat;
    let (ch, _) = character();
    let mesh = crate::anim_gltf::GltfSkinMesh {
        positions: vec![[0.0, 1.0, 0.0], [0.0, 0.5, 0.0]],
        normals: vec![[0.0, 1.0, 0.0]; 2],
        uvs: vec![[0.0; 2]; 2],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 2],
        indices: vec![0, 1, 0],
        joints: vec![[0, 0, 0, 0], [5, 6, 0, 0]],
        weights: vec![[1.0, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0]],
        morph_deltas: vec![],
    };
    let clip = ch.clips.iter().find(|c| c.clip.name == "walk").unwrap().clip.clone();
    let bake = bake_vat(&ch.skeleton, &mesh, &clip, 30.0);
    assert_eq!(bake.frames, 30);
    // the hips vertex rides the hips: it travels with the walk clip's translation
    let hips_z0 = bake.sample(0, 0.0)[2];
    let hips_z1 = bake.sample(0, 0.5)[2];
    assert!((hips_z1 - hips_z0 - 0.75).abs() < 0.05, "{hips_z0} -> {hips_z1}");
    // 16 bit texels decode to within one quantisation step
    let tex = bake.to_rgba16();
    for (p, t) in bake.positions.iter().zip(&tex) {
        let d = bake.decode_rgba16(*t);
        for a in 0..3 {
            assert!((d[a] - p[a]).abs() <= (bake.bounds_max[a] - bake.bounds_min[a]) / 65535.0 + 1.0e-6);
        }
    }
    assert_eq!(bake.memory_bytes(), 30 * 2 * 8);
}
