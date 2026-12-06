//! Scripts attached to entities, run through the real fixed-step sim: lifecycle, timers, events,
//! spawning and pooling, overlap callbacks from the physics world, queries, errors, hot reload
//! and system ordering.

use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::scene::LogicAction;
use aether_core::sim::{step_sim_tick, SimInput, SimRuntimeState, SimStepReport, FIXED_DT};
use aether_core::world_doc::{
    EntityId, GameVarValue, PhysicsComponentRef, PrefabDef, PrefabEntitySpec, ScriptComponentRef,
    Transform, UnifiedScene,
};
use aether_core::script_api::{SystemContext, SystemPhase};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

struct Harness {
    scene: UnifiedScene,
    parry: ParryPhysicsWorld,
    rt: SimRuntimeState,
    input: SimInput,
}

impl Harness {
    fn new() -> Self {
        let mut rt = SimRuntimeState::new(7);
        rt.gameplay.state.quiet_errors = true;
        Self {
            scene: UnifiedScene::new("gameplay_test"),
            parry: ParryPhysicsWorld::new([0.0, -9.81, 0.0]),
            rt,
            input: SimInput::default(),
        }
    }

    fn source(&mut self, path: &str, text: &str) {
        self.rt.gameplay.add_source(path, text).unwrap();
    }

    fn entity(&mut self, name: &str, script: Option<&str>) -> EntityId {
        let id = self.scene.spawn(name);
        if let Some(script) = script {
            self.scene.get_mut(id).unwrap().script = Some(ScriptComponentRef {
                script_id: script.to_owned(),
                source_path: Some(script.to_owned()),
                ..ScriptComponentRef::default()
            });
        }
        id
    }

    fn tick(&mut self) -> SimStepReport {
        step_sim_tick(
            &mut self.scene,
            &mut self.parry,
            &[],
            &mut self.rt,
            &self.input,
            FIXED_DT,
        )
        .expect("a script problem must never fail the tick")
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.tick();
        }
    }

    fn number(&self, key: &str) -> f64 {
        match self.scene.game_vars.get(key) {
            Some(GameVarValue::Number(n)) => f64::from(*n),
            Some(GameVarValue::Bool(b)) => f64::from(u8::from(*b)),
            other => panic!("game var {key} is {other:?}"),
        }
    }

    fn text(&self, key: &str) -> String {
        match self.scene.game_vars.get(key) {
            Some(GameVarValue::Str(s)) => s.clone(),
            other => panic!("game var {key} is {other:?}"),
        }
    }

    fn has(&self, key: &str) -> bool {
        self.scene.game_vars.contains_key(key)
    }
}

fn physics_box(half: f32, trigger: bool) -> PhysicsComponentRef {
    PhysicsComponentRef {
        body_type: "Static".into(),
        collider_shape: "Box".into(),
        half_extents: [half; 3],
        is_trigger: trigger,
        ..PhysicsComponentRef::default()
    }
}

const LIFECYCLE: &str = r#"
local m = { state = { ticks = 0 } }
function m.on_start()
    aether.set_game_var("started", (aether.get_game_var("started") or 0) + 1)
end
function m.on_tick(dt)
    m.state.ticks += 1
    aether.set_game_var("ticks", m.state.ticks)
    aether.set_game_var("dt", dt)
end
function m.on_destroy()
    aether.set_game_var("destroyed", (aether.get_game_var("destroyed") or 0) + 1)
end
return m
"#;

#[test]
fn lifecycle_start_once_tick_every_frame_destroy_on_despawn() {
    let mut h = Harness::new();
    h.source("life.luau", LIFECYCLE);
    h.source(
        "reaper.luau",
        r#"return { on_tick = function()
            if aether.get_game_var("kill") then aether.despawn(aether.find_entity("victim")) end
        end }"#,
    );
    let victim = h.entity("victim", Some("life.luau"));
    h.entity("reaper", Some("reaper.luau"));
    let report = h.tick();
    assert_eq!(report.script_errors, 0);
    assert_eq!(report.luau_scripts_ticked, 2);
    h.ticks(2);
    assert_eq!(h.number("started"), 1.0);
    assert_eq!(h.number("ticks"), 3.0);
    assert!((h.number("dt") - f64::from(FIXED_DT)).abs() < 1e-6);
    assert!(!h.has("destroyed"));
    h.scene
        .game_vars
        .insert("kill".into(), GameVarValue::Bool(true));
    h.tick();
    assert_eq!(h.number("destroyed"), 1.0);
    assert!(h.scene.get(victim).is_none(), "despawn removes the entity");
    h.ticks(3);
    // The victim sorts before the reaper, so it ticked once more in the tick it was despawned.
    assert_eq!(h.number("ticks"), 4.0, "a destroyed script no longer ticks");
    assert_eq!(h.number("destroyed"), 1.0, "on_destroy runs exactly once");
}

#[test]
fn timers_fire_in_ticks_repeat_cancel_and_die_with_their_owner() {
    let mut h = Harness::new();
    h.source(
        "timers.luau",
        r#"
local m = { state = { rep_count = 0 } }
function m.on_start()
    aether.set_timer(4, false, "once")
    m.state.rep = aether.set_timer(2, true, "rep")
    aether.set_timer(100, false, "late")
end
function m.on_event(name, payload)
    if name == "once" then aether.set_game_var("once", (aether.get_game_var("once") or 0) + 1) end
    if name == "rep" then
        m.state.rep_count += 1
        aether.set_game_var("rep", m.state.rep_count)
        if m.state.rep_count == 3 then assert(aether.cancel_timer(m.state.rep)) end
    end
end
return m
"#,
    );
    let owner = h.entity("owner", Some("timers.luau"));
    h.ticks(1);
    assert!(!h.has("once") && !h.has("rep"));
    // start at tick 1: rep fires on ticks 3, 5, 7; once fires on tick 5.
    h.ticks(2);
    assert_eq!(h.number("rep"), 1.0);
    h.ticks(2);
    assert_eq!((h.number("once"), h.number("rep")), (1.0, 2.0));
    h.ticks(10);
    assert_eq!(h.number("rep"), 3.0, "cancelled after the third firing");
    assert_eq!(h.number("once"), 1.0);
    assert_eq!(h.rt.gameplay.state.live_timers(), 1, "only the far timer is left");
    h.scene.delete(owner);
    h.ticks(1);
    assert_eq!(h.rt.gameplay.state.live_timers(), 0, "timers are cleared with their owner");
}

#[test]
fn events_reach_listeners_in_entity_order_with_payloads_and_cascades_are_bounded() {
    let mut h = Harness::new();
    let listener = |tag: &str| {
        format!(
            r#"return {{
            on_start = function() aether.listen("ping") aether.listen("loop") end,
            on_event = function(name, payload)
                if name == "ping" then
                    aether.set_game_var("order", (aether.get_game_var("order") or "") .. "{tag}")
                    aether.set_game_var("{tag}_amount", payload.amount)
                    aether.set_game_var("{tag}_from", payload.from.id)
                end
            end,
        }}"#
        )
    };
    h.source("a.luau", &listener("A"));
    h.source("b.luau", &listener("B"));
    h.source(
        "emitter.luau",
        r#"local m = { state = { n = 0 } }
        function m.on_tick()
            m.state.n += 1
            if m.state.n == 2 then
                aether.emit_event("ping", { amount = 41 + 1, from = aether.self() })
            end
        end
        return m"#,
    );
    h.source(
        "looper.luau",
        r#"local m = { state = { n = 0 } }
        function m.on_start() aether.listen("loop") end
        function m.on_event(name)
            if name == "loop" then
                m.state.n += 1
                aether.set_game_var("loops", m.state.n)
                aether.emit_event("loop", nil)
            end
        end
        function m.on_tick() if m.state.n == 0 then aether.emit_event("loop", nil) end end
        return m"#,
    );
    let first = h.entity("a", Some("a.luau"));
    h.entity("b", Some("b.luau"));
    h.entity("emitter", Some("emitter.luau"));
    h.ticks(3);
    assert_eq!(h.text("order"), "AB", "listeners are served in entity id order");
    assert_eq!(h.number("A_amount"), 42.0);
    assert_eq!(h.text("A_from"), (first.0 + 2).to_string());

    h.entity("looper", Some("looper.luau"));
    h.tick();
    assert_eq!(
        h.number("loops"),
        8.0,
        "a self-feeding event runs one bounded batch of rounds per tick"
    );
    assert!(h.rt.gameplay.state.pending_events() > 0);
    h.tick();
    assert_eq!(h.number("loops"), 16.0);
}

fn bullet_prefab(scene: &mut UnifiedScene, tags: &[&str]) {
    scene.prefabs.insert(
        "bullet".into(),
        PrefabDef {
            name: "bullet".into(),
            entities: vec![PrefabEntitySpec {
                name: "bullet".into(),
                parent_index: None,
                transform: Transform::default(),
                tags: tags.iter().map(|t| (*t).to_owned()).collect::<BTreeSet<_>>(),
                mesh: None,
                material: None,
                light: None,
                physics: Some(physics_box(0.1, false)),
            }],
        },
    );
}

const BULLET: &str = r#"
local m = { state = { age = 0 } }
function m.on_start() aether.set_game_var("bullets_started", (aether.get_game_var("bullets_started") or 0) + 1) end
function m.on_tick()
    m.state.age += 1
    aether.translate(aether.self(), vector.create(1, 0, 0))
    if m.state.age >= 3 then aether.despawn(aether.self()) end
end
return m
"#;

const SHOOTER: &str = r#"
return { on_tick = function()
    if aether.get_game_var("fire") then
        aether.set_game_var("fire", nil)
        local t = aether.get_transform(aether.self())
        t.translation = vector.create(10, 0, 0)
        local bullet = aether.spawn_prefab("bullet", t)
        aether.set_game_var("last_bullet", bullet.id)
        aether.set_game_var("exists_after_spawn", aether.entity_exists(bullet))
    end
end }
"#;

#[test]
fn spawned_prefab_gets_its_script_this_tick_and_pooled_prefabs_are_recycled() {
    let mut h = Harness::new();
    bullet_prefab(&mut h.scene, &["script:bullet.luau", "pooled"]);
    h.source("bullet.luau", BULLET);
    h.source("shooter.luau", SHOOTER);
    h.entity("shooter", Some("shooter.luau"));
    h.tick();
    let base = h.scene.entities.len();
    h.scene
        .game_vars
        .insert("fire".into(), GameVarValue::Bool(true));
    h.tick();
    assert_eq!(h.number("bullets_started"), 1.0, "on_start runs in the spawning tick");
    assert_eq!(h.number("exists_after_spawn"), 1.0);
    let first_id: u64 = h.text("last_bullet").parse().unwrap();
    assert_eq!(h.scene.entities.len(), base + 1);
    let bullet = h.scene.get(EntityId(first_id)).unwrap();
    assert_eq!(bullet.transform.translation[0], 10.0, "spawned at the requested transform");
    assert!(
        h.parry.bodies().iter().any(|b| b.entity_id == Some(first_id)),
        "the prefab's physics component gets a collider"
    );
    h.ticks(3);
    // age 3 -> despawned and returned to the pool: entity stays but is inactive.
    assert!(!h.scene.get(EntityId(first_id)).unwrap().visible);
    assert!(h.parry.bodies().iter().all(|b| b.entity_id != Some(first_id)));
    assert_eq!(h.rt.gameplay.state.free_pool_entities(), 1);
    assert_eq!(h.scene.entities.len(), base + 1);
    assert_eq!(h.rt.gameplay.script_count(), 1, "only the shooter keeps a script instance");

    h.scene
        .game_vars
        .insert("fire".into(), GameVarValue::Bool(true));
    h.tick();
    let second_id: u64 = h.text("last_bullet").parse().unwrap();
    assert_eq!(second_id, first_id, "the pooled entity is reused");
    assert_eq!(h.scene.entities.len(), base + 1, "no new entity was created");
    assert_eq!(h.rt.gameplay.state.stats.pool_reuses, 1);
    assert_eq!(h.number("bullets_started"), 2.0);
    let reused = h.scene.get(EntityId(first_id)).unwrap();
    assert!(reused.visible);
    assert_eq!(reused.transform.translation[0], 10.0, "state is reset on reuse");
}

#[test]
fn unpooled_prefab_is_deleted_on_despawn() {
    let mut h = Harness::new();
    bullet_prefab(&mut h.scene, &["script:bullet.luau"]);
    h.source("bullet.luau", BULLET);
    h.source("shooter.luau", SHOOTER);
    h.entity("shooter", Some("shooter.luau"));
    h.tick();
    let base = h.scene.entities.len();
    h.scene
        .game_vars
        .insert("fire".into(), GameVarValue::Bool(true));
    h.ticks(1);
    assert_eq!(h.scene.entities.len(), base + 1);
    h.ticks(3);
    assert_eq!(h.scene.entities.len(), base);
    assert!(h.parry.bodies().iter().all(|b| b.entity_id.is_none() || b.entity_id == Some(1)));
}

#[test]
fn overlap_begin_and_end_come_from_the_physics_world_to_both_sides() {
    let mut h = Harness::new();
    h.source(
        "watcher.luau",
        r#"local m = { state = { begins = 0, ends = 0 } }
        function m.on_event(name, payload)
            if name == "overlap_begin" then
                m.state.begins += 1
                aether.set_game_var("begins", m.state.begins)
                aether.set_game_var("begin_other", payload.other.id)
            elseif name == "overlap_end" then
                m.state.ends += 1
                aether.set_game_var("ends", m.state.ends)
            end
        end
        return m"#,
    );
    h.source(
        "mover.luau",
        r#"local m = { state = {} }
        function m.on_tick()
            aether.translate(aether.self(), vector.create(0.5, 0, 0))
        end
        function m.on_event(name)
            if name == "overlap_begin" then aether.set_game_var("mover_saw_begin", true) end
            if name == "overlap_end" then aether.set_game_var("mover_saw_end", true) end
        end
        return m"#,
    );
    let zone = h.entity("zone", Some("watcher.luau"));
    h.scene.get_mut(zone).unwrap().physics = Some(physics_box(1.0, true));
    let wall = h.entity("wall", None);
    h.scene.get_mut(wall).unwrap().physics = Some(physics_box(0.5, false));
    let mover = h.entity("mover", Some("mover.luau"));
    {
        let m = h.scene.get_mut(mover).unwrap();
        m.physics = Some(physics_box(0.25, false));
        m.transform.translation = [-4.0, 0.0, 0.0];
    }
    let mut events = Vec::new();
    for _ in 0..24 {
        h.tick();
        events.extend(
            h.rt.events
                .iter()
                .filter(|e| e.name.starts_with("trigger_"))
                .map(|e| (e.tick, e.name.clone())),
        );
        h.rt.events.clear();
    }
    assert_eq!(h.number("begins"), 1.0, "a static wall inside the zone is not an actor");
    assert_eq!(h.number("ends"), 1.0);
    assert_eq!(h.text("begin_other"), mover.0.to_string());
    assert!(h.has("mover_saw_begin") && h.has("mover_saw_end"));
    let names: Vec<_> = events.iter().map(|e| e.1.as_str()).collect();
    assert_eq!(names, ["trigger_begin", "trigger_exited"]);
    assert!(events[0].0 < events[1].0);
}

#[test]
fn input_raycast_and_overlap_queries_read_the_live_world() {
    let mut h = Harness::new();
    h.source(
        "probe.luau",
        r#"return { on_tick = function()
            aether.set_game_var("jump", aether.input_action("jump"))
            aether.set_game_var("key_e", aether.input_action("KeyE"))
            aether.set_game_var("axis_x", aether.input_action("move_x"))
            local hit = aether.raycast(vector.create(0, 5, 0), vector.create(0, -1, 0), 20)
            aether.set_game_var("ray_hit", hit ~= nil)
            if hit then
                aether.set_game_var("ray_distance", hit.distance)
                aether.set_game_var("ray_entity", hit.entity.id)
            end
            local miss = aether.raycast(vector.create(0, 5, 0), vector.create(0, 1, 0), 20)
            aether.set_game_var("ray_miss", miss == nil)
            local near = aether.overlap(vector.create(0, 0, 0), 2)
            aether.set_game_var("near", #near)
            aether.set_game_var("found", aether.find_entity("floor").id)
            aether.set_game_var("tagged", #aether.entities_with_tag("target"))
        end }"#,
    );
    let floor = h.entity("floor", None);
    {
        let f = h.scene.get_mut(floor).unwrap();
        f.physics = Some(physics_box(0.5, false));
        f.transform.translation = [0.0, 1.0, 0.0];
        f.tags.insert("target".into());
    }
    let ghost = h.entity("ghost", None);
    {
        let g = h.scene.get_mut(ghost).unwrap();
        g.physics = Some(physics_box(0.2, false));
        g.transform.translation = [5.0, 0.0, 0.0];
    }
    h.entity("probe", Some("probe.luau"));
    h.input.keys.insert("KeyE".into());
    h.input.jump = true;
    h.input.move_axis = Some([0.5, 0.0]);
    let report = h.tick();
    assert_eq!(report.script_errors, 0, "{:?}", h.rt.gameplay.state.diagnostics);
    assert_eq!(h.number("jump"), 1.0);
    assert_eq!(h.number("key_e"), 1.0);
    assert_eq!(h.number("axis_x"), 0.5);
    assert_eq!(h.number("ray_hit"), 1.0);
    assert!((h.number("ray_distance") - 3.5).abs() < 1e-3, "{}", h.number("ray_distance"));
    assert_eq!(h.text("ray_entity"), floor.0.to_string());
    assert_eq!(h.number("ray_miss"), 1.0);
    assert_eq!(h.number("near"), 1.0, "only the floor box is within 2 of the origin");
    assert_eq!(h.text("found"), floor.0.to_string());
    assert_eq!(h.number("tagged"), 1.0);
}

#[test]
fn script_errors_are_located_parked_and_never_fail_the_tick() {
    let mut h = Harness::new();
    h.source(
        "bad.luau",
        "local m = {}\nfunction m.on_tick()\n    error('boom')\nend\nreturn m",
    );
    h.source("good.luau", LIFECYCLE);
    h.source("broken_start.luau", "return { on_start = function()\n local x = nil\n return x.field end }");
    let bad = h.entity("bad", Some("bad.luau"));
    h.entity("good", Some("good.luau"));
    h.entity("broken", Some("broken_start.luau"));
    h.entity("missing", Some("does_not_exist.luau"));
    let report = h.tick();
    assert_eq!(report.script_errors, 3);
    let diagnostics = &h.rt.gameplay.state.diagnostics;
    let tick_error = diagnostics.iter().find(|d| d.source == "bad.luau").unwrap();
    assert_eq!((tick_error.line, tick_error.entity), (3, Some(bad)));
    assert!(tick_error.message.contains("boom"));
    let start_error = diagnostics.iter().find(|d| d.source == "broken_start.luau").unwrap();
    assert_eq!(start_error.line, 3);
    assert!(diagnostics.iter().any(|d| d.source == "does_not_exist.luau"));
    assert!(h.rt.events.iter().any(|e| e.name == "script_error"));
    // The faulting instance is parked: no error spam, healthy scripts keep running.
    let report = h.tick();
    assert_eq!(report.script_errors, 0);
    assert_eq!(h.number("ticks"), 2.0);
    assert!(h.rt.gameplay.is_faulted(bad));
    // Fixing the file restages the parked instance.
    h.source(
        "bad.luau",
        "local m = {}\nfunction m.on_tick()\n    aether.set_game_var('fixed', true)\nend\nreturn m",
    );
    h.tick();
    assert!(!h.rt.gameplay.is_faulted(bad));
    h.tick();
    assert_eq!(h.number("fixed"), 1.0);
}

#[test]
fn runaway_script_is_stopped_by_the_budget_without_hurting_neighbours() {
    let mut h = Harness::new();
    h.source("spin.luau", "return { on_tick = function()\n while true do end\n end }");
    h.source("good.luau", LIFECYCLE);
    h.entity("spin", Some("spin.luau"));
    h.entity("good", Some("good.luau"));
    let report = h.tick();
    assert_eq!(report.script_errors, 1);
    let d = &h.rt.gameplay.state.diagnostics[0];
    assert_eq!((d.source.as_str(), d.line, d.kind.as_str()), ("spin.luau", 2, "InstructionBudget"));
    h.ticks(2);
    assert_eq!(h.number("ticks"), 3.0);
}

#[test]
fn editing_a_script_file_hot_reloads_it_and_keeps_state() {
    let dir = std::env::temp_dir().join(format!("aether_gameplay_reload_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/step.luau"), "return { amount = 1 }").unwrap();
    let entry = |marker: &str| {
        format!(
            r#"local step = require("lib/step")
            local m = {{ state = {{ total = 0 }} }}
            function m.on_tick()
                m.state.total += step.amount
                aether.set_game_var("total", m.state.total)
                aether.set_game_var("version", "{marker}")
            end
            return m"#
        )
    };
    std::fs::write(dir.join("walker.luau"), entry("v1")).unwrap();

    let mut h = Harness::new();
    h.rt.gameplay.set_script_root(&dir);
    h.rt.gameplay.reload_poll_ticks = 1;
    h.entity("walker", Some("walker.luau"));
    h.ticks(3);
    assert_eq!((h.number("total"), h.text("version").as_str()), (3.0, "v1"));

    // Edit the required module: every instance that loaded it restages with state preserved.
    std::fs::write(dir.join("lib/step.luau"), "return { amount = 10 }").unwrap();
    h.tick();
    assert_eq!(h.number("total"), 13.0, "state is kept; the new module value is used");

    // Edit the entry script itself.
    std::fs::write(dir.join("walker.luau"), entry("version-two")).unwrap();
    h.tick();
    assert_eq!(h.text("version"), "version-two");
    assert_eq!(h.number("total"), 23.0);
    let record = h.rt.gameplay.reloads.last().unwrap().clone();
    assert!(record.error.is_none() && record.instances == 1 && record.preserved_state == 1);
    eprintln!("hot reload of one script file took {} us", record.micros);

    // A broken edit is reported with its location and the old code keeps running.
    std::fs::write(dir.join("walker.luau"), "\nreturn {").unwrap();
    h.tick();
    assert_eq!(h.text("version"), "version-two");
    assert_eq!(h.number("total"), 33.0);
    let diagnostic = h.rt.gameplay.state.diagnostics.back().unwrap();
    assert_eq!((diagnostic.source.as_str(), diagnostic.line), ("walker.luau", 2));
    assert!(h.rt.gameplay.reloads.last().unwrap().error.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn script_missing_at_start_attaches_once_the_file_appears() {
    let dir = std::env::temp_dir().join(format!("aether_gameplay_late_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Harness::new();
    h.rt.gameplay.set_script_root(&dir);
    h.rt.gameplay.reload_poll_ticks = 1;
    h.entity("late", Some("late.luau"));
    h.ticks(2);
    assert_eq!(h.rt.gameplay.script_count(), 0);
    std::fs::write(
        dir.join("late.luau"),
        "return { on_tick = function() aether.set_game_var('late_ran', true) end }",
    )
    .unwrap();
    h.ticks(3);
    assert_eq!(h.number("late_ran"), 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn systems_run_in_phase_then_order_then_registration_order_around_scripts() {
    let mut h = Harness::new();
    h.source(
        "marker.luau",
        "return { on_tick = function() aether.set_game_var('script_ran', true) end }",
    );
    h.entity("marker", Some("marker.luau"));
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let add = |h: &mut Harness, name: &'static str, phase: SystemPhase, order: i32| {
        let log = Arc::clone(&log);
        h.rt.gameplay
            .register_system(name, phase, order, move |ctx: &mut SystemContext<'_>| {
                let script_ran = ctx.scene.game_vars.contains_key("script_ran");
                log.lock().unwrap().push(format!("{name}:{script_ran}:{:?}", ctx.phase));
                Ok(())
            })
            .unwrap();
    };
    add(&mut h, "late_b", SystemPhase::Late, 0);
    add(&mut h, "post_phys", SystemPhase::PostPhysics, 0);
    add(&mut h, "post_script_9", SystemPhase::PostScripts, 9);
    add(&mut h, "pre_a", SystemPhase::PreScripts, 0);
    add(&mut h, "post_script_1", SystemPhase::PostScripts, 1);
    add(&mut h, "pre_first", SystemPhase::PreScripts, -5);
    add(&mut h, "late_a", SystemPhase::Late, 0);
    assert!(h
        .rt
        .gameplay
        .register_system("pre_a", SystemPhase::Late, 0, |_: &mut SystemContext<'_>| Ok(()))
        .is_err());
    h.tick();
    let got = log.lock().unwrap().clone();
    assert_eq!(
        got,
        [
            "pre_first:false:PreScripts",
            "pre_a:false:PreScripts",
            "post_script_1:true:PostScripts",
            "post_script_9:true:PostScripts",
            "post_phys:true:PostPhysics",
            "late_b:true:Late",
            "late_a:true:Late",
        ]
    );
    assert_eq!(h.rt.gameplay.system_order().len(), 7);
    // Order survives a reset of the simulation state.
    h.rt.reset(9);
    assert_eq!(h.rt.gameplay.system_order().len(), 7);
}

#[test]
fn a_failing_system_is_reported_and_does_not_stop_the_tick_or_other_systems() {
    let mut h = Harness::new();
    let ran = Arc::new(Mutex::new(0u32));
    h.rt.gameplay
        .register_system("fails", SystemPhase::PostScripts, 0, |_: &mut SystemContext<'_>| {
            Err("system exploded".to_owned())
        })
        .unwrap();
    let counter = Arc::clone(&ran);
    h.rt.gameplay
        .register_system("after", SystemPhase::PostScripts, 1, move |_: &mut SystemContext<'_>| {
            *counter.lock().unwrap() += 1;
            Ok(())
        })
        .unwrap();
    let report = h.tick();
    assert_eq!(report.script_errors, 1);
    assert_eq!(*ran.lock().unwrap(), 1);
    let d = &h.rt.gameplay.state.diagnostics[0];
    assert_eq!((d.source.as_str(), d.kind.as_str()), ("fails", "System"));
}

#[test]
fn systems_spawn_and_despawn_through_the_same_world_as_scripts() {
    let mut h = Harness::new();
    bullet_prefab(&mut h.scene, &["script:bullet.luau"]);
    h.source("bullet.luau", BULLET);
    h.rt.gameplay
        .register_system("spawner", SystemPhase::PostScripts, 0, |ctx: &mut SystemContext<'_>| {
            if ctx.state.tick == 1 {
                use aether_core::script_api::{DefinitionKind, ScriptWorld};
                let mut world = ctx.world();
                world
                    .spawn(DefinitionKind::Prefab, "bullet", Transform::default())
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .unwrap();
    h.tick();
    assert_eq!(h.number("bullets_started"), 1.0);
    h.ticks(4);
    assert!(h.scene.entities.values().all(|e| e.name != "bullet"));
}

#[test]
fn legacy_spawn_prefab_actions_are_no_longer_dropped() {
    let mut h = Harness::new();
    bullet_prefab(&mut h.scene, &[]);
    h.scene.scripts.push(aether_core::world_doc::SceneScript {
        id: "legacy".into(),
        source: "on begin_play { spawn_prefab(\"bullet\", 1, 2, 3); }".into(),
        enabled: true,
        vars: Default::default(),
        begin_play_ran: false,
    });
    let report = h.tick();
    let spawned: Vec<_> = h.scene.entities.values().filter(|e| e.name == "bullet").collect();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].transform.translation, [1.0, 2.0, 3.0]);
    assert!(report
        .emitted_actions
        .iter()
        .any(|a| matches!(a, LogicAction::SpawnPrefab { .. })));
}

#[test]
fn play_sound_and_set_weather_reach_the_host_through_the_step_report() {
    let mut h = Harness::new();
    h.source(
        "fx.luau",
        "return { on_tick = function() aether.play_sound('chime') aether.set_weather('Storm') end }",
    );
    h.entity("fx", Some("fx.luau"));
    let report = h.tick();
    let sound = report
        .emitted_actions
        .iter()
        .any(|a| matches!(a, LogicAction::PlaySound { preset } if preset == "chime"));
    let weather = report
        .emitted_actions
        .iter()
        .any(|a| matches!(a, LogicAction::SetWeather { preset } if preset == "Storm"));
    assert!(sound && weather);
}

fn fingerprint(h: &Harness) -> String {
    let vars: Vec<_> = h.scene.game_vars.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
    let spots: Vec<_> = h
        .scene
        .entities
        .values()
        .map(|e| format!("{}:{:?}:{}", e.id.0, e.transform.translation, e.visible))
        .collect();
    format!("{vars:?}|{spots:?}|{:?}", h.rt.events.iter().map(|e| (&e.name, e.tick)).collect::<Vec<_>>())
}

fn busy_scene() -> Harness {
    let mut h = Harness::new();
    bullet_prefab(&mut h.scene, &["script:bullet.luau", "pooled"]);
    h.source("bullet.luau", BULLET);
    h.source(
        "wander.luau",
        r#"local m = { state = { n = 0 } }
        function m.on_start() aether.set_timer(5, true, "shoot") aether.listen("shoot") end
        function m.on_tick()
            m.state.n += 1
            local r = aether.random()
            aether.translate(aether.self(), vector.create(r, 0, 0))
        end
        function m.on_event(name)
            if name == "shoot" then
                aether.spawn_prefab("bullet", aether.get_transform(aether.self()))
            end
        end
        return m"#,
    );
    for i in 0..20 {
        h.entity(&format!("wanderer{i}"), Some("wander.luau"));
    }
    h
}

#[test]
fn identical_runs_produce_identical_worlds() {
    let run = || {
        let mut h = busy_scene();
        h.ticks(120);
        (fingerprint(&h), h.rt.gameplay.state.stats)
    };
    let (first, stats) = run();
    let (second, _) = run();
    assert_eq!(first, second);
    assert!(stats.spawned > 0 && stats.pool_reuses > 0 && stats.timers_fired > 0, "{stats:?}");
}
