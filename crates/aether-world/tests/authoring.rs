use aether_world::actor::{ActorRecord, ActorStore};
use aether_world::grid::{Cell, FloatingOrigin, Grid};
use aether_world::instance::{LevelInstance, LevelLibrary, LevelTemplate, Placement};
use aether_world::WorldPos;
use serde_json::json;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn placement(x: f64, y: f64, z: f64) -> Placement {
    Placement {
        translation: WorldPos::new(x, y, z),
        ..Placement::IDENTITY
    }
}

fn actor(n: u128) -> ActorRecord {
    ActorRecord {
        id: id(n),
        placement: placement(3.25, 2.0, -0.125),
        layer: Some(id(42)),
        payload: json!({"mesh":"cabin", "enabled":true}),
    }
}

#[test]
fn signed_grid_and_large_origin_keep_global_identity() {
    let grid = Grid::new(10.1).unwrap();
    let edge = Cell { x: -7, z: 9 };
    let [[x, z], [next_x, _]] = grid.bounds(edge).unwrap();
    assert_eq!(grid.cell_at(WorldPos::new(x, 0.0, z)).unwrap(), edge);
    assert_eq!(grid.cell_at(WorldPos::new(next_x, 4.0, z)).unwrap().x, -6);
    assert_eq!(
        grid.cell_at(WorldPos::new(next_x.next_down(), 4.0, z))
            .unwrap(),
        edge
    );
    assert_eq!(grid.cell_at(WorldPos::new(-0.001, 8.0, 0.0)).unwrap().x, -1);
    assert!(grid.cell_at(WorldPos::new(f64::NAN, 0.0, 0.0)).is_err());
    assert!(grid.bounds(Cell { x: i64::MAX, z: 0 }).is_err());
    assert!(Grid::new(0.0).is_err());

    let pos = WorldPos::new(10_000_000_000.125, 20.0, -10_000_000_000.25);
    let key = grid.cell_at(pos).unwrap();
    let mut origin = FloatingOrigin::new(512.0, 64.0).unwrap();
    let shift = origin.update(pos).unwrap().unwrap();
    assert_eq!(shift.previous, WorldPos::ZERO);
    assert_eq!(
        shift.local_delta,
        [-10_000_000_000.0, 0.0, 10_000_000_000.0]
    );
    let local = origin.to_local(pos).unwrap();
    assert_eq!(local, [0.125, 20.0, -0.25]);
    assert_eq!(origin.to_global(local).unwrap(), pos);
    assert_eq!(grid.cell_at(origin.to_global(local).unwrap()).unwrap(), key);
    assert_eq!(origin.update(pos).unwrap(), None);
    assert!(FloatingOrigin::new(16.0, 64.0).is_err());
    assert!(origin.to_local(WorldPos::new(f64::MAX, 0.0, 0.0)).is_err());
}

#[test]
fn actor_files_are_independent_atomic_and_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let store = ActorStore::new(temp.path(), 4096).unwrap();
    let mut primary = actor(1);
    let secondary = actor(2);
    assert!(store.list().unwrap().is_empty());
    std::thread::scope(|scope| {
        scope.spawn(|| store.save(&secondary).unwrap());
        scope.spawn(|| store.save(&primary).unwrap());
    });
    let primary_path = store.path(primary.id).unwrap();
    let secondary_path = store.path(secondary.id).unwrap();
    let secondary_bytes = std::fs::read(&secondary_path).unwrap();
    let original = std::fs::read(&primary_path).unwrap();
    store.save(&primary).unwrap();
    assert_eq!(std::fs::read(&primary_path).unwrap(), original);
    assert_eq!(store.list().unwrap(), vec![id(1), id(2)]);

    primary.layer = None;
    primary.placement.translation = WorldPos::new(40_000_000.001, 0.0, -40_000_000.003);
    store.save(&primary).unwrap();
    assert_eq!(store.load(primary.id).unwrap(), primary);
    assert_eq!(store.path(primary.id).unwrap(), primary_path);
    assert_eq!(std::fs::read(&secondary_path).unwrap(), secondary_bytes);
    let before = std::fs::read(&primary_path).unwrap();
    let limited = ActorStore::new(temp.path(), 64).unwrap();
    assert_eq!(limited.save(&primary).unwrap_err().code(), "AE-WP-0004");
    assert_eq!(limited.load(primary.id).unwrap_err().code(), "AE-WP-0004");
    assert_eq!(std::fs::read(&primary_path).unwrap(), before);

    std::fs::copy(secondary_path, primary_path).unwrap();
    assert_eq!(store.load(primary.id).unwrap_err().code(), "AE-WP-0004");
    assert_eq!(store.load(id(15)).unwrap_err().code(), "AE-WP-0005");
    assert!(store.path(Uuid::nil()).is_err());
}

fn instance(n: u128, template: u128, x: f64) -> LevelInstance {
    LevelInstance {
        id: id(n),
        template: id(template),
        placement: placement(x, 0.0, 0.0),
        layer_override: None,
    }
}

#[test]
fn repeated_levels_compose_placement_and_keep_distinct_stable_identities() {
    let mut library = LevelLibrary::default();
    library
        .insert(LevelTemplate {
            id: id(10),
            actors: vec![actor(2), actor(1)],
            instances: vec![],
        })
        .unwrap();
    library
        .insert(LevelTemplate {
            id: id(20),
            actors: vec![],
            instances: vec![instance(99, 10, 20.0), instance(98, 10, -20.0)],
        })
        .unwrap();
    let mut root = instance(100, 20, 1_000_000_000.0);
    root.placement.basis = [[0.0, 0.0, -2.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
    root.layer_override = Some(id(101));
    let expanded = library.expand(&root, 7).unwrap();
    assert_eq!(expanded, library.expand(&root, 7).unwrap());
    assert_eq!(
        expanded.iter().map(|p| p.source.id).collect::<Vec<_>>(),
        vec![id(1), id(2), id(1), id(2)]
    );
    assert_eq!(expanded[0].instance_path, [id(100), id(98)]);
    assert_eq!(expanded[2].instance_path, [id(100), id(99)]);
    assert_eq!(expanded[0].layer, Some(id(101)));
    assert_eq!(
        expanded[0].placement.translation,
        WorldPos::new(999_999_999.875, 2.0, 33.5)
    );
    assert!(library.expand(&root, 6).is_err());
}

#[test]
fn levels_reject_cycles_missing_members_and_bad_transforms() {
    let mut library = LevelLibrary::default();
    library
        .insert(LevelTemplate {
            id: id(10),
            actors: vec![],
            instances: vec![instance(11, 20, 0.0)],
        })
        .unwrap();
    let root = instance(100, 10, 0.0);
    assert!(library
        .expand(&root, 10)
        .unwrap_err()
        .to_string()
        .contains("missing template"));
    library
        .insert(LevelTemplate {
            id: id(20),
            actors: vec![],
            instances: vec![instance(21, 10, 0.0)],
        })
        .unwrap();
    assert!(library
        .expand(&root, 10)
        .unwrap_err()
        .to_string()
        .contains("cycle"));
    assert!(library
        .insert(LevelTemplate {
            id: id(30),
            actors: vec![actor(1), actor(1)],
            instances: vec![],
        })
        .is_err());
    let mut invalid = root;
    invalid.placement.basis = [[0.0; 3]; 3];
    assert_eq!(
        library.expand(&invalid, 10).unwrap_err().code(),
        "AE-WP-0006"
    );
}

#[test]
fn diagnostic_catalog_matches_registry() {
    let catalog = include_str!("../../../docs/diag/codes.json").replace("\r\n", "\n");
    assert_eq!(catalog, aether_diag::catalog_pretty());
}
