//! Headless evidence runs.
//!
//! 1. A five-step quest played by a scripted pair (plus a late joiner), saved twice and resumed
//!    each time in a new operating-system process, compared with an uninterrupted run.
//! 2. A Director run over a simulated night, every spawn decision re-checked with an independent
//!    line-of-sight test.
//! 3. A generic player that finishes every quest of a definition set, used for the engine
//!    examples and, when `AETHER_GAME_CONTENT_DIR` is set, for game data outside the repository.
//!
//! Set `AETHER_EVIDENCE_DIR` to write the records of 1 and 2.

mod quest_support;

use aether_core::quest_world::defs::{Credit, Goal};
use aether_core::quest_world::{
    read_section_file, write_section_file, DirectorConfig, DirectorNotice, GameplayEvent,
    InstanceStatus, PlayerSnapshot, QuestLibrary, QuestNotice, QuestWorld, SaveSection, Scope,
    SimWorld, StateValue, TensionState, WatchedFiles,
};
use quest_support::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const CAMP: &str = "example.outpost";
const PARTY: Scope = Scope::Party(1);
const DT: f32 = 0.5;
const SEED: u64 = 4242;

fn scenario_queries() -> SimWorld {
    let mut s = sim(&[
        (1, [0.0, 0.0, 0.0]),
        (2, [3.0, 0.0, 1.0]),
        (3, [-2.0, 0.0, 2.0]),
    ]);
    s.occluders = broken_ring(25.0, 24, 2.0);
    s.conditions = vec!["dark".into()];
    s
}

fn bot(world: &QuestWorld) -> Vec<GameplayEvent> {
    let Some(i) = world.quests().instance(CAMP, PARTY) else {
        return vec![join(1, 1), join(2, 1)];
    };
    if i.status != InstanceStatus::Active {
        return Vec::new();
    }
    let at = |seconds: f32| i.step_us == (seconds * 1e6) as u64;
    let mut out = Vec::new();
    match i.step.as_str() {
        "arrive" if at(4.0) => out.push(interact(1, "gate.main", 100)),
        "gather" => {
            if at(2.0) {
                out.push(join(3, 1));
            }
            if at(6.0) {
                out.push(interact(2, "locker", 101));
            }
            if at(9.0) {
                out.push(collect(1, "part", 2));
            }
            if at(12.0) {
                out.push(collect(3, "plank", 3));
            }
            if at(18.0) {
                out.push(collect(3, "plank", 2));
            }
        }
        "build" => {
            if at(10.0) {
                out.push(build(1, "platform", 2));
            }
            if at(15.0) || at(20.0) {
                out.push(build(2, "barrier", 2));
            }
            if at(30.0) {
                out.push(build(3, "beacon", 1));
            }
            if at(35.0) {
                out.push(interact(2, "beacon.switch", 102));
                out.push(custom("perimeter.closed", Some(2)));
            }
        }
        // One attacker falls every four seconds once the group has had time to react.
        "defend" if i.step_us >= 20_000_000 && i.step_us % 4_000_000 == 0 => {
            if let Some(a) = world.director().and_then(|d| d.state().agents.first()) {
                out.push(GameplayEvent::Killed {
                    player: Some(1),
                    archetype: a.archetype.clone(),
                    agent: Some(a.id),
                });
            }
        }
        _ => {}
    }
    out
}

fn notice_line(t: f64, n: &QuestNotice) -> Value {
    json!({ "t": t, "quest": serde_json::to_value(n).unwrap() })
}

/// Play until `stop` says so. Returns the simulated seconds that passed.
fn play(
    world: &mut QuestWorld,
    queries: &SimWorld,
    log: &mut Vec<Value>,
    start: f64,
    stop: impl Fn(&QuestWorld) -> bool,
) -> f64 {
    let mut t = start;
    for _ in 0..4000 {
        if stop(world) {
            return t;
        }
        let events = bot(world);
        let report = world.step(DT, &events, queries);
        assert_clean(&report);
        t += f64::from(DT);
        for n in &report.quests {
            log.push(notice_line(t, n));
        }
        for n in &report.director {
            if !matches!(n, DirectorNotice::StateChanged { .. }) {
                log.push(json!({ "t": t, "director": serde_json::to_value(n).unwrap() }));
            }
        }
    }
    panic!(
        "the scenario stalled in step '{}'",
        step_of(world, CAMP, PARTY)
    );
}

fn in_hold(w: &QuestWorld) -> bool {
    w.quests()
        .instance(CAMP, PARTY)
        .is_some_and(|i| i.step == "hold" && i.step_us >= 30_000_000)
}

fn mid_defence(w: &QuestWorld) -> bool {
    w.quests()
        .instance(CAMP, PARTY)
        .is_some_and(|i| i.step == "defend" && i.step_us >= 22_000_000)
}

fn finished(w: &QuestWorld) -> bool {
    step_of(w, CAMP, PARTY) == "completed"
}

/// Save data without the version bookkeeping, which a rejoin legitimately advances.
fn essence(world: &QuestWorld) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(map) => {
                for key in ["version", "changed_version", "epoch", "tombstone_floor"] {
                    map.remove(key);
                }
                map.values_mut().for_each(strip);
            }
            Value::Array(list) => list.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = world.write_section().unwrap();
    strip(&mut v);
    v
}

/// Child-process half of the scenario: load, let the players rejoin, play on.
#[test]
#[ignore = "run by five_step_quest_survives_saves_across_processes"]
fn resume_in_a_fresh_process() {
    let env = |name: &str| PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name}")));
    let load = env("QUEST_RESUME_LOAD");
    let out = env("QUEST_RESUME_OUT");
    let until = std::env::var("QUEST_RESUME_UNTIL").unwrap();
    // A different seed: everything that matters must come from the save.
    let mut world = example_world(1);
    let warnings = read_section_file(&load, &mut world).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let loaded_step = step_of(&world, CAMP, PARTY);
    let loaded_agents = world.spawner().agents.len();
    let queries = scenario_queries();
    let rejoin: Vec<GameplayEvent> = world
        .quests()
        .players()
        .iter()
        .map(|(id, r)| join(*id, r.party))
        .collect();
    let report = world.step(0.0, &rejoin, &queries);
    assert_clean(&report);
    assert_eq!(step_of(&world, CAMP, PARTY), loaded_step);
    let view = world.replication_since(3, 0).unwrap();
    assert!(view
        .quests
        .iter()
        .any(|q| q.quest == CAMP && q.step == loaded_step));
    let mut log = Vec::new();
    play(&mut world, &queries, &mut log, 0.0, |w| {
        match until.as_str() {
            "mid_defence" => mid_defence(w),
            _ => finished(w),
        }
    });
    if until == "mid_defence" {
        write_section_file(&out.with_extension("save"), &world).unwrap();
    }
    std::fs::write(
        &out,
        serde_json::to_string(&json!({
            "pid": std::process::id(),
            "loaded_step": loaded_step,
            "loaded_agents": loaded_agents,
            "log": log,
            "essence": essence(&world),
        }))
        .unwrap(),
    )
    .unwrap();
}

fn resume(load: &Path, out: &Path, until: &str) -> Value {
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "resume_in_a_fresh_process"])
        .env("QUEST_RESUME_LOAD", load)
        .env("QUEST_RESUME_OUT", out)
        .env("QUEST_RESUME_UNTIL", until)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "resume failed:\n{}{}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );
    serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap()
}

fn evidence(name: &str, text: &str) {
    if let Some(dir) = std::env::var_os("AETHER_EVIDENCE_DIR") {
        let dir = PathBuf::from(dir);
        // A relative path is taken from the repository root.
        let dir = if dir.is_relative() {
            repo_root().join(dir)
        } else {
            dir
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }
}

#[test]
fn five_step_quest_survives_saves_across_processes() {
    let queries = scenario_queries();

    // The uninterrupted run.
    let mut straight = example_world(SEED);
    let mut straight_log = Vec::new();
    let total = play(&mut straight, &queries, &mut straight_log, 0.0, finished);

    // The interrupted run: this process, then two more.
    let dir = temp_dir("scenario");
    let mut first = example_world(SEED);
    let mut first_log = Vec::new();
    play(&mut first, &queries, &mut first_log, 0.0, in_hold);
    let hold_save = dir.join("hold.save");
    let bytes = write_section_file(&hold_save, &first).unwrap();
    drop(first);
    let second = resume(&hold_save, &dir.join("second.json"), "mid_defence");
    assert_eq!(second["loaded_step"], "hold");
    assert_ne!(second["pid"], std::process::id());
    let defence_save = dir.join("second.save");
    let third = resume(&defence_save, &dir.join("third.json"), "finished");
    assert_eq!(third["loaded_step"], "defend");
    assert!(
        third["loaded_agents"].as_u64().unwrap() > 0,
        "attackers were saved"
    );
    assert_ne!(third["pid"], second["pid"]);

    // Same flags, quests, Director state and random sequence as never having stopped.
    assert_eq!(third["essence"], essence(&straight));

    assert!(finished(&straight));
    let history = &straight.quests().instance(CAMP, PARTY).unwrap().history;
    assert_eq!(
        history.iter().collect::<Vec<_>>(),
        ["arrive", "gather", "build", "hold", "defend"]
    );
    assert_eq!(
        straight.state().get(Scope::World, "station.opened"),
        Some(StateValue::Flag(true))
    );
    // The chain hands over to the next quest.
    assert_eq!(step_of(&straight, "example.supply_line", PARTY), "choose");
    let all: Vec<Value> = first_log
        .iter()
        .chain(second["log"].as_array().unwrap())
        .chain(third["log"].as_array().unwrap())
        .cloned()
        .collect();
    let spawned = all
        .iter()
        .filter(|l| l["director"]["kind"] == "spawned")
        .count();
    assert!(spawned >= 3);

    evidence(
        "scenario_five_step.json",
        &(serde_json::to_string_pretty(&json!({
            "scenario": "five-step example quest, two players plus a late joiner, saved twice",
            "seed": SEED,
            "dt_s": DT,
            "simulated_s": total,
            "processes": 3,
            "hold_save_bytes": bytes,
            "resumed_from": [second["loaded_step"], third["loaded_step"]],
            "agents_restored_at_second_load": third["loaded_agents"],
            "agents_spawned_total": spawned,
            "final_state_equals_uninterrupted_run": true,
            "completed_steps": history,
            "uninterrupted_log": straight_log,
        }))
        .unwrap()
            + "\n"),
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_simulated_night_is_paced_and_every_spawn_is_hidden() {
    const NIGHT_S: u32 = 2700;
    let config = example_director();
    let tick = config.tick_s;
    let mut world = QuestWorld::new(SEED);
    world.load_director(config.clone()).unwrap();
    let mut queries = sim(&[(1, [0.0, 0.0, 0.0]), (2, [3.0, 0.0, 1.0])]);
    queries.occluders = broken_ring(25.0, 24, 2.0);
    queries.conditions = vec!["dark".into()];
    world.step(0.0, &[join(1, 1), join(2, 1)], &queries);

    let mut csv = String::from("t_s,tension,state,agents,x\n");
    let mut decisions = Vec::new();
    let (mut spawns, mut events, mut relaxes, mut visible_probes) = (0u32, 0u32, 0u32, 0u32);
    let mut age: std::collections::BTreeMap<u64, u32> = Default::default();
    let ticks = (NIGHT_S as f32 / tick) as u32;
    for n in 0..ticks {
        // The pair drifts around the middle of the camp.
        let x = ((n as f32) * 0.07).sin() * 6.0;
        for (id, offset) in [(1, 0.0), (2, 3.0)] {
            queries.put_player(PlayerSnapshot::at(id, [x + offset, 0.0, offset]));
        }
        // Attackers are removed after about 18 seconds.
        let mut input = Vec::new();
        for a in &world.director().unwrap().state().agents {
            let ticks_alive = age.entry(a.id).or_default();
            *ticks_alive += 1;
            if *ticks_alive >= 6 && input.len() < 2 {
                input.push(GameplayEvent::ShotFired {
                    player: 1,
                    count: 3,
                    suppressed: false,
                });
                input.push(GameplayEvent::Killed {
                    player: Some(1),
                    archetype: a.archetype.clone(),
                    agent: Some(a.id),
                });
            }
        }
        let report = world.step(tick, &input, &queries);
        assert_clean(&report);
        let t = (n + 1) as f32 * tick;
        let group = world.director().unwrap().group_of(1).unwrap().clone();
        assert!((0.0..=config.tension.max).contains(&group.tension));
        csv.push_str(&format!(
            "{t},{:.2},{:?},{},{x:.2}\n",
            group.tension,
            group.state,
            world.spawner().agents.len()
        ));
        assert!(world.spawner().agents.len() <= config.spawn.max_active_near as usize);
        for notice in &report.director {
            match notice {
                DirectorNotice::StateChanged {
                    to: TensionState::Relax,
                    ..
                } => relaxes += 1,
                DirectorNotice::EventStarted { event, forced, .. } => {
                    events += 1;
                    let def = config.event(event).unwrap();
                    if !forced {
                        let want = if def.ambient {
                            TensionState::BuildUp
                        } else {
                            TensionState::Peak
                        };
                        assert_eq!(
                            group.state, want,
                            "{event} rolled in the wrong state at {t}"
                        );
                    }
                    decisions.push(json!({ "t": t, "start": event, "tension": group.tension }));
                }
                DirectorNotice::Spawned {
                    agent,
                    archetype,
                    position,
                    nearest_player_m,
                    ..
                } => {
                    spawns += 1;
                    let mut checked = Vec::new();
                    for player in queries.players.values() {
                        let d: f32 = (0..3)
                            .map(|i| (position[i] - player.position[i]).powi(2))
                            .sum::<f32>()
                            .sqrt();
                        assert!(d >= config.spawn.min_distance_m - 0.01, "{d} m at {t}");
                        let seen = config.spawn.sample_heights_m.iter().any(|h| {
                            marched_visible(
                                &queries.occluders,
                                player.eye(),
                                [position[0], position[1] + h, position[2]],
                            )
                        });
                        assert!(!seen, "agent {agent} at {position:?} is visible at {t}");
                        checked
                            .push(json!({ "player": player.id, "distance_m": d, "visible": seen }));
                    }
                    // The same distance in the open is seen: the check can fail.
                    let eye = queries.players[&1].eye();
                    visible_probes += (0..36)
                        .filter(|a| {
                            let a = (*a as f32) * 10f32.to_radians();
                            marched_visible(
                                &queries.occluders,
                                eye,
                                [eye[0] + a.cos() * 50.0, 0.9, eye[2] + a.sin() * 50.0],
                            )
                        })
                        .count() as u32;
                    decisions.push(json!({
                        "t": t, "spawn": archetype, "agent": agent, "position": position,
                        "nearest_player_m": nearest_player_m, "checks": checked
                    }));
                }
                DirectorNotice::SpawnDeferred { reason, .. } => {
                    decisions.push(json!({ "t": t, "deferred": reason }));
                }
                DirectorNotice::EventCancelled { event, reason, .. } => {
                    decisions.push(json!({ "t": t, "cancelled": event, "reason": reason }));
                }
                DirectorNotice::EventEnded { event, outcome, .. } => {
                    decisions.push(json!({ "t": t, "ended": event, "outcome": outcome }));
                }
                _ => {}
            }
        }
    }
    assert!(events >= 8, "{events} events");
    assert!(spawns >= 12, "{spawns} spawns");
    assert!(relaxes >= 2, "{relaxes} relax periods");
    assert!(visible_probes > 0);
    evidence("night_tension.csv", &csv);
    evidence(
        "night_decisions.json",
        &(serde_json::to_string_pretty(&json!({
            "seed": SEED, "simulated_s": NIGHT_S, "tick_s": tick,
            "events": events, "spawns": spawns, "relax_periods": relaxes,
            "visible_control_probes": visible_probes,
            "decisions": decisions,
        }))
        .unwrap()
            + "\n"),
    );
}

/// Finish every quest the way a perfectly obedient group would, using only the definitions.
/// Returns (quests completed, steps completed, simulated seconds).
fn finish_everything(library: QuestLibrary, config: DirectorConfig) -> (usize, usize, u32) {
    let ring = config.spawn.min_distance_m * 0.6;
    let mut world = QuestWorld::new(SEED);
    world.load_quests(library.clone()).unwrap();
    world.load_director(config).unwrap();
    let mut queries = sim(&[(1, [0.0; 3]), (2, [1.0, 0.0, 0.0])]);
    let mut entity = 1000;
    let mut pending = vec![join(1, 1), join(2, 1)];
    for second in 0..30_000u32 {
        let here = queries.players[&1].position;
        queries.occluders = broken_ring(ring, 24, ring * 0.08)
            .into_iter()
            .map(|mut o| {
                for i in [0, 2] {
                    o.min[i] += here[i];
                    o.max[i] += here[i];
                }
                o
            })
            .collect();
        let report = world.step(1.0, &std::mem::take(&mut pending), &queries);
        assert_clean(&report);
        let active: Vec<_> = world
            .quests()
            .instances()
            .filter(|i| i.status == InstanceStatus::Active)
            .cloned()
            .collect();
        assert!(
            world
                .quests()
                .instances()
                .all(|i| i.status != InstanceStatus::Failed),
            "a quest failed"
        );
        if active.is_empty() && second > 0 {
            let done = world.quests().instances().count();
            let steps = world.quests().instances().map(|i| i.history.len()).sum();
            return (done, steps, second);
        }
        // Work on one instance at a time, a few seconds into its step.
        let Some(inst) = active.first() else { continue };
        if inst.step_us < 3_000_000 || inst.step_us % 5_000_000 >= 1_000_000 {
            continue;
        }
        let step = library.quests[&inst.quest].step(&inst.step).unwrap();
        let players = world.quests().members(inst.owner);
        for o in step.objectives.iter().filter(|o| !o.optional) {
            if inst.objectives[&o.id].done {
                continue;
            }
            let who: &[u32] = if o.credit == Credit::EachPlayer {
                &players
            } else {
                &players[..1]
            };
            for &p in who {
                match &o.goal {
                    Goal::ReachArea { area } => {
                        let c = library.areas[area].center;
                        for s in queries.players.values_mut() {
                            s.position = c;
                        }
                    }
                    Goal::Interact { tag, count, .. } => {
                        for _ in 0..*count {
                            entity += 1;
                            pending.push(interact(p, tag, entity));
                        }
                    }
                    Goal::Collect {
                        item,
                        count,
                        count_held,
                    } => {
                        if *count_held {
                            queries.items.push((p, item.clone(), *count));
                        } else {
                            pending.push(collect(p, item, *count));
                        }
                    }
                    Goal::Build { piece, count } => pending.push(build(p, piece, *count)),
                    Goal::Survive { .. } | Goal::Timer { .. } => {}
                    Goal::Kill { archetype, count } => {
                        pending.extend((0..*count).map(|_| GameplayEvent::Killed {
                            player: Some(p),
                            archetype: archetype.clone(),
                            agent: None,
                        }));
                    }
                    Goal::Event { name, count } => {
                        if name.starts_with("encounter.") {
                            let d = world.director().unwrap();
                            pending.extend(d.state().agents.iter().map(|a| {
                                GameplayEvent::Killed {
                                    player: Some(p),
                                    archetype: a.archetype.clone(),
                                    agent: Some(a.id),
                                }
                            }));
                        } else {
                            pending.extend((0..*count).map(|_| custom(name, Some(p))));
                        }
                    }
                    Goal::Flag { test } => {
                        let owner = match test.scope {
                            aether_core::quest_world::ScopeKind::World => Scope::World,
                            _ => inst.owner,
                        };
                        world
                            .set_flag(owner, &test.id, test.value.clone(), &queries)
                            .unwrap();
                    }
                }
            }
            if step.complete_when == aether_core::quest_world::defs::CompleteWhen::Any {
                break;
            }
        }
    }
    let stuck: Vec<String> = world
        .quests()
        .instances()
        .filter(|i| i.status == InstanceStatus::Active)
        .map(|i| format!("{}:{}", i.quest, i.step))
        .collect();
    panic!("quests never finished: {stuck:?}");
}

#[test]
fn every_example_quest_can_be_finished() {
    let (quests, steps, _) = finish_everything(example_library(), example_director());
    // Party camp and power chain, the world quest and one briefing per player.
    assert_eq!(quests, 5);
    assert!(steps >= 11, "{steps}");
}

/// Game data lives outside this repository. Point `AETHER_GAME_CONTENT_DIR` at its content
/// folder (with `quests/*.json` and `director/director.json`) and run with `--ignored`.
#[test]
#[ignore = "needs AETHER_GAME_CONTENT_DIR"]
fn external_game_content_loads_and_can_be_finished() {
    let dir = std::env::var_os("AETHER_GAME_CONTENT_DIR")
        .expect("set AETHER_GAME_CONTENT_DIR to the content folder");
    let root = PathBuf::from(dir);
    let quests = root.join("quests");
    let director = root.join("director").join("director.json");
    assert!(
        quests.is_dir() && director.is_file(),
        "the content folder needs quests/ and director/director.json"
    );
    let sources = WatchedFiles::new(vec![quests]).load().unwrap();
    let library = QuestLibrary::from_json(&sources).unwrap_or_else(|e| panic!("{e:#?}"));
    let text = std::fs::read_to_string(director).unwrap();
    let config =
        DirectorConfig::from_json("director.json", &text).unwrap_or_else(|e| panic!("{e:#?}"));
    let (files, defined, events) = (sources.len(), library.quests.len(), config.events.len());
    let first_steps: usize = library.quests.values().map(|q| q.steps.len()).sum();
    let (done, steps, seconds) = finish_everything(library, config);
    println!(
        "external content: {files} quest file(s), {defined} quests with {first_steps} steps, \
         {events} director events; completed {done} instance(s), {steps} steps in {seconds} \
         simulated seconds"
    );
    assert!(done >= 1 && steps >= 1);
}
