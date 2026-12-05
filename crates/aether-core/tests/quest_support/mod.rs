//! Shared helpers for the quest, flag and Director tests.
#![allow(dead_code)]

use aether_core::quest_world::{
    DirectorConfig, GameplayEvent, InstanceStatus, Occluder, PlayerSnapshot, QuestLibrary,
    QuestWorld, Scope, SimWorld, StepReport,
};
use std::path::PathBuf;

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn read(relative: &str) -> String {
    std::fs::read_to_string(repo_root().join(relative))
        .unwrap_or_else(|e| panic!("{relative}: {e}"))
}

pub fn library_from(text: &str) -> QuestLibrary {
    QuestLibrary::from_json(&[("test".to_string(), text.to_string())])
        .unwrap_or_else(|e| panic!("{e:#?}"))
}

pub fn example_library() -> QuestLibrary {
    library_from(&read("assets/quests/example_quests.json"))
}

pub fn example_director() -> DirectorConfig {
    DirectorConfig::from_json("example", &read("assets/director/example_director.json"))
        .unwrap_or_else(|e| panic!("{e:#?}"))
}

pub fn example_world(seed: u64) -> QuestWorld {
    let mut world = QuestWorld::new(seed);
    world.load_quests(example_library()).unwrap();
    world.load_director(example_director()).unwrap();
    world
}

pub fn sim(players: &[(u32, [f32; 3])]) -> SimWorld {
    let mut s = SimWorld::default();
    for (id, p) in players {
        s.put_player(PlayerSnapshot::at(*id, *p));
    }
    s
}

pub fn join(player: u32, party: u32) -> GameplayEvent {
    GameplayEvent::PlayerJoined { player, party }
}

pub fn interact(player: u32, tag: &str, entity: u64) -> GameplayEvent {
    GameplayEvent::Interacted {
        player,
        entity,
        tags: vec![tag.to_string()],
    }
}

pub fn collect(player: u32, item: &str, count: u32) -> GameplayEvent {
    GameplayEvent::ItemCollected {
        player,
        item: item.to_string(),
        count,
    }
}

pub fn build(player: u32, piece: &str, count: u32) -> GameplayEvent {
    GameplayEvent::PieceBuilt {
        player,
        piece: piece.to_string(),
        count,
    }
}

pub fn custom(name: &str, player: Option<u32>) -> GameplayEvent {
    GameplayEvent::Custom {
        name: name.to_string(),
        player,
        amount: 1,
    }
}

pub fn step_of(world: &QuestWorld, quest: &str, owner: Scope) -> String {
    match world.quests().instance(quest, owner) {
        None => "-".to_string(),
        Some(i) => match i.status {
            InstanceStatus::Active => i.step.clone(),
            InstanceStatus::Completed => "completed".to_string(),
            InstanceStatus::Failed => "failed".to_string(),
        },
    }
}

pub fn assert_clean(report: &StepReport) {
    assert!(
        report.rejections().is_empty(),
        "rejected input: {:?}",
        report.rejections()
    );
}

/// A ring of tall walls with gaps: some of the spawn band is hidden from the middle, some is not.
pub fn broken_ring(radius: f32, segments: u32, half_width: f32) -> Vec<Occluder> {
    (0..segments)
        .map(|i| {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            let (x, z) = (a.cos() * radius, a.sin() * radius);
            Occluder {
                min: [x - half_width, -1.0, z - half_width],
                max: [x + half_width, 12.0, z + half_width],
            }
        })
        .collect()
}

/// Line-of-sight check that shares no code with the engine: march the segment in 5 cm steps.
pub fn marched_visible(occluders: &[Occluder], from: [f32; 3], to: [f32; 3]) -> bool {
    let d: Vec<f32> = (0..3).map(|i| to[i] - from[i]).collect();
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let steps = (len / 0.05).ceil() as u32;
    for s in 0..=steps {
        let t = s as f32 / steps.max(1) as f32;
        let p: Vec<f32> = (0..3).map(|i| from[i] + d[i] * t).collect();
        if occluders
            .iter()
            .any(|o| (0..3).all(|i| p[i] >= o.min[i] && p[i] <= o.max[i]))
        {
            return false;
        }
    }
    true
}

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-quest-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
