use aether_world::hlod::{self, ImpostorSettings, MaterialSection, MeshInput, Vertex};
use aether_world::instance::Placement;
use aether_world::WorldPos;
use glam::DVec3;
use uuid::Uuid;

const ANCHOR: WorldPos = WorldPos::new(100_000_000_000.125, 4.0, -100_000_000_000.25);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn triangle() -> [Vertex; 3] {
    [
        ([0.0, 0.0, 0.0], [0.0, 0.0]),
        ([1.0, 0.0, 0.0], [1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 1.0]),
    ]
    .map(|(position, uv)| Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
        uv,
    })
}

fn settings() -> ImpostorSettings {
    ImpostorSettings {
        views_per_axis: 4,
        tile_pixels: 64,
        gutter_pixels: 2,
    }
}

fn primitive(vertices: &[Vertex]) -> MeshInput<'_> {
    MeshInput {
        instance_path: &[],
        actor: id(1),
        primitive: 0,
        material: id(2),
        placement: Placement {
            translation: ANCHOR,
            ..Placement::IDENTITY
        },
        vertices,
        indices: &[0, 1, 2],
    }
}

#[test]
fn merges_instances_by_material_with_precise_positions_and_reflected_winding() {
    let vertices = triangle();
    let bake = |reverse: bool| {
        let path_a = [id(11)];
        let path_b = [id(12)];
        let identity = primitive(&vertices);
        let a = MeshInput {
            instance_path: &path_a,
            placement: Placement {
                translation: WorldPos::new(ANCHOR.0[0] + 0.125, 4.5, ANCHOR.0[2] - 0.25),
                basis: [[-2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 0.5]],
            },
            ..identity
        };
        let b = MeshInput {
            instance_path: &path_b,
            ..identity
        };
        let c = MeshInput {
            material: id(1),
            primitive: 1,
            ..identity
        };
        let mut meshes = vec![b, a, c];
        if reverse {
            meshes.reverse();
        }
        hlod::build(ANCHOR, meshes, settings()).unwrap()
    };
    let baked = bake(false);
    assert_eq!(baked, bake(true));
    assert_eq!(
        serde_json::to_vec(&baked).unwrap(),
        serde_json::to_vec(&bake(true)).unwrap()
    );
    let mesh = baked.mesh;
    assert_eq!(
        mesh.sections,
        [
            MaterialSection {
                material: id(1),
                indices: 0..3
            },
            MaterialSection {
                material: id(2),
                indices: 3..9
            },
        ]
    );
    assert_eq!(mesh.indices, [0, 1, 2, 3, 5, 4, 6, 7, 8]);
    assert_eq!(mesh.vertices[3].position, [0.125, 0.5, -0.25]);
    assert_eq!(mesh.vertices[4].position, [-1.875, 0.5, -0.25]);
    assert_eq!(mesh.vertices[4].normal, [0.0, 0.0, 1.0]);
    assert_eq!(mesh.vertices[4].uv, [1.0, 0.0]);
    assert_eq!(mesh.bounds, [[-1.875, 0.0, -0.25], [1.0, 3.5, 0.0]]);
}

#[test]
fn atlas_cameras_cover_both_hemispheres_and_bound_every_vertex() {
    let vertices = triangle();
    let baked = hlod::build(ANCHOR, vec![primitive(&vertices)], settings()).unwrap();
    let atlas = baked.impostor;
    assert_eq!(atlas.atlas_pixels, [256, 256]);
    assert_eq!(atlas.views().len(), 16);
    assert_eq!(atlas.views()[0].viewport, [2, 2, 60, 60]);
    assert_eq!(atlas.views()[15].viewport, [194, 194, 60, 60]);
    assert!(atlas.views().iter().any(|view| view.direction[1] < 0.0));
    assert!(atlas.views().iter().any(|view| view.direction[1] > 0.0));
    let center = DVec3::from_array(atlas.center);
    for (index, view) in atlas.views().iter().enumerate() {
        let direction = DVec3::from_array(view.direction);
        let up = DVec3::from_array(view.up);
        let right = up.cross(direction);
        assert!((direction.length() - 1.0).abs() < 1e-12);
        assert!((up.length() - 1.0).abs() < 1e-12);
        assert!(up.dot(direction).abs() < 1e-12);
        assert_eq!(
            atlas
                .select_view((direction * f64::MAX).to_array())
                .unwrap(),
            index
        );
        for vertex in vertices {
            let relative = DVec3::from(vertex.position.map(f64::from)) - center;
            assert!(relative.dot(up).abs() < atlas.half_extent);
            assert!(relative.dot(right).abs() < atlas.half_extent);
            let depth = atlas.eye_distance - relative.dot(direction);
            assert!((atlas.near..atlas.far).contains(&depth));
        }
    }
    assert!(atlas.select_view([0.0; 3]).is_err());
    assert!(atlas.select_view([0.0, f64::NAN, 0.0]).is_err());
}

#[test]
fn rejects_invalid_attributes_indices_transforms_and_capture_settings() {
    let mut vertices = triangle();
    let rejected = |meshes, settings| {
        assert_eq!(
            hlod::build(ANCHOR, meshes, settings).unwrap_err().code(),
            "AE-WP-0007"
        );
    };
    rejected(vec![], settings());
    rejected(vec![primitive(&vertices), primitive(&vertices)], settings());
    rejected(
        vec![MeshInput {
            indices: &[0, 99, 2],
            ..primitive(&vertices)
        }],
        settings(),
    );
    rejected(
        vec![MeshInput {
            indices: &[0, 1],
            ..primitive(&vertices)
        }],
        settings(),
    );
    rejected(
        vec![MeshInput {
            indices: &[0, 0, 2],
            ..primitive(&vertices)
        }],
        settings(),
    );
    rejected(
        vec![primitive(&vertices)],
        ImpostorSettings {
            gutter_pixels: 32,
            ..settings()
        },
    );
    rejected(
        vec![primitive(&vertices)],
        ImpostorSettings {
            views_per_axis: 2,
            ..settings()
        },
    );
    rejected(
        vec![MeshInput {
            placement: Placement {
                basis: [[0.0; 3]; 3],
                ..Placement::IDENTITY
            },
            ..primitive(&vertices)
        }],
        settings(),
    );
    let mut bad = triangle();
    bad[1].uv[1] = f32::NAN;
    rejected(vec![primitive(&bad)], settings());
    // An anchor too far from a small primitive can collapse its f32 geometry.
    assert!(hlod::build(WorldPos::ZERO, vec![primitive(&vertices)], settings()).is_err());
    vertices[2].normal = [0.0; 3];
    assert!(hlod::build(ANCHOR, vec![primitive(&vertices)], settings()).is_err());
}

#[test]
fn authored_instance_cooks_and_streams_at_a_rebased_origin() {
    use aether_world::actor::{ActorRecord, ActorStore};
    use aether_world::grid::{FloatingOrigin, Grid};
    use aether_world::instance::{LevelInstance, LevelLibrary, LevelTemplate};
    use aether_world::stream::{
        ChunkFiles, ChunkKey, ChunkSpec, LayerState, Representation, SourceTarget, StreamingBudget,
        StreamingSource, ThreadedIo, WorldPartition,
    };

    let project = tempfile::tempdir().unwrap();
    let store = ActorStore::new(project.path(), 4096).unwrap();
    let layer = id(4);
    let actor = ActorRecord {
        id: id(7),
        placement: Placement::IDENTITY,
        layer: Some(layer),
        payload: serde_json::json!({"mesh": "generated triangle"}),
    };
    store.save(&actor).unwrap();
    let mut library = LevelLibrary::default();
    library
        .insert(LevelTemplate {
            id: id(1),
            actors: vec![store.load(actor.id).unwrap()],
            instances: vec![],
        })
        .unwrap();
    let root = LevelInstance {
        id: id(12),
        template: id(1),
        placement: Placement {
            translation: ANCHOR,
            ..Placement::IDENTITY
        },
        layer_override: None,
    };
    let placed = library.expand(&root, 2).unwrap();
    let actor = &placed[0];
    let grid = Grid::new(64.0).unwrap();
    let key = ChunkKey {
        cell: grid.cell_at(actor.placement.translation).unwrap(),
        layer: actor.layer,
        representation: Representation::Proxy,
    };
    let vertices = triangle();
    let proxy = hlod::build(
        ANCHOR,
        vec![MeshInput {
            instance_path: &actor.instance_path,
            actor: actor.source.id,
            placement: actor.placement,
            ..primitive(&vertices)
        }],
        settings(),
    )
    .unwrap();
    let bytes = serde_json::to_vec(&proxy).unwrap();
    let files = ChunkFiles::new(project.path().join("cook"));
    let path = files.path(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, &bytes).unwrap();

    let mut io = ThreadedIo::new(1, 1, move |spec| files.load(spec)).unwrap();
    let mut world = WorldPartition::new(
        grid,
        StreamingBudget {
            resident_bytes: bytes.len(),
            max_in_flight: 1,
            starts_per_tick: 1,
            completions_per_tick: 1,
        },
        [(layer, LayerState::Activated)],
        [ChunkSpec {
            key,
            bytes: bytes.len(),
        }],
    )
    .unwrap();
    let mut origin = FloatingOrigin::new(512.0, 64.0).unwrap();
    origin.update(ANCHOR).unwrap().unwrap();
    let local = origin.to_local(ANCHOR).unwrap();
    let source = StreamingSource {
        position: origin.to_global(local).unwrap(),
        priority: 0,
        target: SourceTarget::Activate,
        load_radius: 0.0,
        retain_radius: 0.0,
        proxy_radius: Some(64.0),
    };
    assert_eq!(world.tick(&[source], &mut io).unwrap().in_flight, 1);
    assert!(io.wait_for_completion());
    assert_eq!(world.tick(&[source], &mut io).unwrap().added, [key]);
    assert_eq!(world.payload(key), Some(bytes.as_slice()));
}
