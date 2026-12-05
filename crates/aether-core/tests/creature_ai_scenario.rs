use aether_core::creature_ai::archetype::{load_archetypes, EXAMPLE_ARCHETYPES};
use aether_core::creature_ai::locomotion::LocomotionState;
use aether_core::creature_ai::pack::{FearStimulus, Intent, PackState};
use aether_core::creature_ai::perception::{
    Awareness, NoiseEvent, NoiseKind, SightTarget, SoundOcclusion, VisibilityProvider,
};
use aether_core::creature_ai::world::{
    AiWorld, AnimationSink, AttackEvent, CarveSource, SpawnMember, StepStats, TickBudget,
    WorldQueries,
};
use aether_core::nav::sectors::{
    Area, CarveEvent, LinkKind, SectorGeometry, SectorGrid, SectorNav, StructureBounds, Surface,
    TraversalLink,
};
use aether_core::world_doc::EntityId;
use aether_core::world_partition::CellCoord;
use glam::Vec3;
use std::cell::{Cell, RefCell};
use std::time::Instant;

const DT: f32 = 0.05;
const PACK: u64 = 8;
const TARGET: EntityId = EntityId(100);
const MEMBERS: [EntityId; 4] = [EntityId(1), EntityId(2), EntityId(3), EntityId(4)];
const BREAKABLE: u64 = 5;

struct Hut {
    targets: [SightTarget; 1],
    walls: RefCell<Vec<(u64, StructureBounds)>>,
    events: RefCell<Vec<CarveEvent>>,
    poses: Cell<usize>,
}

impl VisibilityProvider for Hut {
    fn light_level(&self, _: Vec3) -> f32 {
        0.1
    }

    fn visibility_between(&self, from: Vec3, to: Vec3) -> f32 {
        if self
            .walls
            .borrow()
            .iter()
            .any(|(_, bounds)| blocks(from, to, *bounds))
        {
            0.0
        } else {
            30.0
        }
    }
}

impl SoundOcclusion for Hut {
    fn sound_transmission(&self, from: Vec3, to: Vec3) -> f32 {
        self.walls
            .borrow()
            .iter()
            .filter(|(_, bounds)| blocks(from, to, *bounds))
            .fold(1.0, |factor, _| factor * 0.6)
    }
}

impl CarveSource for Hut {
    fn take_carve_events(&self) -> Vec<CarveEvent> {
        self.events.take()
    }
}

impl AnimationSink for Hut {
    fn locomotion(&self, _: EntityId, position: Vec3, forward: Vec3, state: LocomotionState) {
        assert!(position.is_finite() && forward.is_normalized() && state.velocity.is_finite());
        self.poses.set(self.poses.get() + 1);
    }
}

impl WorldQueries for Hut {
    fn sight_targets(&self) -> &[SightTarget] {
        &self.targets
    }
}

fn blocks(from: Vec3, to: Vec3, bounds: StructureBounds) -> bool {
    let delta = to - from;
    let mut enter: f32 = 0.0;
    let mut exit: f32 = 1.0;
    for axis in [0, 2] {
        if delta[axis].abs() <= 1e-6 {
            if from[axis] < bounds.min[axis] || from[axis] > bounds.max[axis] {
                return false;
            }
        } else {
            let a = (bounds.min[axis] - from[axis]) / delta[axis];
            let b = (bounds.max[axis] - from[axis]) / delta[axis];
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    enter <= exit
}

fn wall(x0: f32, x1: f32, z0: f32, z1: f32) -> StructureBounds {
    StructureBounds {
        min: Vec3::new(x0, 0.0, z0),
        max: Vec3::new(x1, 2.5, z1),
    }
}

fn setup(seed: u64, budget: TickBudget) -> (AiWorld, Hut) {
    let archetypes = load_archetypes(EXAMPLE_ARCHETYPES).unwrap();
    let mut def = archetypes["example_quadruped"].clone();
    def.pack.circle_radius = 7.0;
    def.pack.rush_distance = 4.0;
    def.senses.decay_per_second = 6.0;
    def.movement.turn_degrees_per_second = 720.0;
    let grid = SectorGrid {
        origin: [0.0, -2.0, 0.0],
        cell_size: 0.25,
        cell_height: 0.25,
        cells_per_sector: 48,
    };
    let mut nav = SectorNav::new(grid, vec![def.navigation]).unwrap();
    let a = [-2.0, 0.0, -2.0];
    let b = [26.0, 0.0, -2.0];
    let c = [26.0, 0.0, 14.0];
    let d = [-2.0, 0.0, 14.0];
    let geometry = SectorGeometry {
        surfaces: vec![
            Surface {
                vertices: [a, c, b],
                area: Area::Ground,
            },
            Surface {
                vertices: [a, d, c],
                area: Area::Ground,
            },
        ],
        links: vec![],
    };
    for x in 0..2 {
        nav.load_tile(
            nav.build_tile(CellCoord { x, z: 0 }, geometry.clone())
                .unwrap(),
        )
        .unwrap();
    }
    let walls = vec![
        (0, wall(11.75, 17.25, 5.5, 5.75)),
        (1, wall(11.75, 17.25, 10.25, 10.50)),
        (2, wall(17.0, 17.25, 5.5, 10.50)),
        (3, wall(11.75, 12.0, 5.5, 6.50)),
        (4, wall(11.75, 12.0, 9.5, 10.50)),
        (BREAKABLE, wall(11.75, 12.0, 6.5, 9.5)),
    ];
    let target = SightTarget {
        entity: TARGET,
        position: Vec3::new(13.6, 0.25, 8.0),
        exposure: 1.0,
    };
    let mut world = AiWorld::new(nav, seed, budget).unwrap();
    let members = MEMBERS.map(|entity| SpawnMember {
        entity,
        position: Vec3::new(
            8.1 + 0.22 * entity.0 as f32,
            0.25,
            5.9 + 0.85 * entity.0 as f32,
        ),
        yaw: std::f32::consts::FRAC_PI_2,
    });
    world.spawn_pack(PACK, &def, 0, &members).unwrap();
    let events = walls
        .iter()
        .map(|&(id, bounds)| CarveEvent::Placed { id, bounds })
        .collect();
    (
        world,
        Hut {
            targets: [target],
            walls: RefCell::new(walls),
            events: RefCell::new(events),
            poses: Cell::new(0),
        },
    )
}

fn hear_target(world: &mut AiWorld, hut: &Hut) {
    assert!(world.emit_noise(NoiseEvent {
        source: TARGET,
        position: hut.targets[0].position,
        radius: 24.0,
        kind: NoiseKind::Impulse
    }));
}

fn positions(world: &AiWorld) -> [Vec3; 4] {
    MEMBERS.map(|id| world.agent(id).unwrap().locomotion.position())
}

fn inside(p: Vec3) -> bool {
    (12.25..16.75).contains(&p.x) && (6.0..10.0).contains(&p.z)
}

#[derive(Debug, PartialEq)]
struct Outcome {
    approach: [Vec3; 4],
    entry_ticks: [u64; 4],
    attacks: Vec<AttackEvent>,
    after_flare: [Vec3; 4],
    pose_count: usize,
}

fn scenario(seed: u64, print: bool) -> Outcome {
    let (mut world, hut) = setup(seed, TickBudget::default());
    hear_target(&mut world, &hut);
    let start = positions(&world);
    let mut seen_flank = false;
    for _ in 0..34 {
        assert_eq!(world.step(DT, &hut).ticks, 1);
        seen_flank |= world.pack_state(PACK) == Some(PackState::Encircle);
        assert!(!positions(&world).iter().copied().any(inside));
    }
    let approach = positions(&world);
    assert!(seen_flank);
    assert!(approach
        .iter()
        .zip(start)
        .any(|(new, old)| new.distance(old) > 0.5));
    assert!(world.take_attacks().is_empty());

    hut.walls.borrow_mut().retain(|(id, _)| *id != BREAKABLE);
    hut.events
        .borrow_mut()
        .push(CarveEvent::Removed { id: BREAKABLE });
    hear_target(&mut world, &hut);
    let carve_start = Instant::now();
    let removal = world.step(DT, &hut);
    let carve_elapsed = carve_start.elapsed();
    assert_eq!(removal.carved_sectors, 2);

    let mut entry_ticks = [0; 4];
    let mut attacks = Vec::new();
    let hunt_start = Instant::now();
    let mut hunt_steps = 0;
    let mut previous = approach;
    for _ in 0..260 {
        world.step(DT, &hut);
        hunt_steps += 1;
        let now = positions(&world);
        for (index, &position) in now.iter().enumerate() {
            if previous[index].x < 12.0 && position.x >= 12.0 {
                assert!(
                    (6.5..9.5).contains(&position.z),
                    "crossed the wall at {position:?}"
                );
            }
            assert!(
                !hut.walls
                    .borrow()
                    .iter()
                    .any(|(_, bounds)| { blocks(previous[index], position, *bounds) }),
                "moved through a standing wall"
            );
            if inside(position) && entry_ticks[index] == 0 {
                entry_ticks[index] = world.tick();
            }
        }
        previous = now;
        attacks.extend(world.take_attacks());
        if entry_ticks.iter().all(|&tick| tick != 0) && !attacks.is_empty() {
            break;
        }
    }
    let hunt_elapsed = hunt_start.elapsed();
    let before_flare = positions(&world);
    assert!(
        entry_ticks.iter().all(|&tick| tick != 0),
        "{entry_ticks:?} {before_flare:?} {:?}",
        world.pack_state(PACK)
    );
    assert!(!attacks.is_empty());
    assert!(attacks
        .iter()
        .all(|attack| attack.target == TARGET && attack.tick >= 35));
    let flare = FearStimulus {
        position: Vec3::new(16.0, 0.25, 8.0),
        radius: 4.7,
        duration: 4.0,
    };
    assert!(before_flare.iter().all(|&p| flare.contains(p)));
    assert!(world.emit_fear(flare));
    world.step(DT, &hut);
    assert!(MEMBERS
        .iter()
        .all(|&id| matches!(world.agent(id).unwrap().intent, Intent::Scatter(_))));
    for _ in 0..44 {
        world.step(DT, &hut);
    }
    let after_flare = positions(&world);
    assert!(world.take_attacks().is_empty());
    assert!(
        after_flare
            .iter()
            .zip(before_flare)
            .filter(|(after, before)| {
                after.distance(flare.position) > before.distance(flare.position) + 0.35
            })
            .count()
            >= 3,
        "{before_flare:?} -> {after_flare:?}"
    );
    assert_eq!(hut.poses.get(), world.tick() as usize * 4);
    if print {
        println!(
            "wall removed across {} sectors in {:.3} ms including the fixed tick",
            removal.carved_sectors,
            carve_elapsed.as_secs_f64() * 1000.0
        );
        println!("hunt: {hunt_steps} fixed ticks, {:.3} ms/tick; entry ticks {entry_ticks:?}; first strike at tick {}", hunt_elapsed.as_secs_f64() * 1000.0 / f64::from(hunt_steps), attacks[0].tick);
        println!("flare: positions before {before_flare:?}; after {after_flare:?}");
    }
    Outcome {
        approach,
        entry_ticks,
        attacks,
        after_flare,
        pose_count: hut.poses.get(),
    }
}

#[test]
fn four_creatures_hunt_through_a_destroyed_hut_wall_then_scatter() {
    let first = scenario(117, true);
    assert_eq!(first, scenario(117, false));
}

#[test]
fn decision_budget_rotates_without_dropping_an_unsampled_noise() {
    let budget = TickBudget {
        step_seconds: DT,
        decisions_per_tick: 1,
        max_steps_per_call: 2,
    };
    let (mut world, hut) = setup(71, budget);
    hear_target(&mut world, &hut);
    assert_eq!(world.step(DT * 0.5, &hut), StepStats::default());
    let first = world.step(DT * 3.5, &hut);
    assert_eq!(first.ticks, 2);
    assert_eq!(first.decisions, 2);
    assert!(first.path_queries <= first.decisions);
    for (index, id) in MEMBERS.into_iter().enumerate() {
        let memory = world.agent(id).unwrap().perception.memory(TARGET);
        assert_eq!(
            memory.state,
            if index < 2 {
                Awareness::Alerted
            } else {
                Awareness::Unaware
            }
        );
    }
    let second = world.step(0.0, &hut);
    assert_eq!(second.ticks, 2);
    assert_eq!(second.decisions, 2);
    assert!(MEMBERS
        .into_iter()
        .all(|id| world.agent(id).unwrap().perception.memory(TARGET).heard));
}

#[test]
fn eighty_world_agents_follow_paths_with_bounded_decisions() {
    let archetypes = load_archetypes(EXAMPLE_ARCHETYPES).unwrap();
    let mut def = archetypes["example_quadruped"].clone();
    def.senses.decay_per_second = 6.0;
    let mut nav = SectorNav::new(
        SectorGrid {
            origin: [0.0, -2.0, 0.0],
            cell_size: 0.3,
            cell_height: 0.25,
            cells_per_sector: 64,
        },
        vec![def.navigation],
    )
    .unwrap();
    let a = [-2.0, 0.0, -2.0];
    let b = [42.0, 0.0, -2.0];
    let c = [42.0, 0.0, 42.0];
    let d = [-2.0, 0.0, 42.0];
    let terrain = SectorGeometry {
        surfaces: vec![
            Surface {
                vertices: [a, c, b],
                area: Area::Ground,
            },
            Surface {
                vertices: [a, d, c],
                area: Area::Ground,
            },
        ],
        links: vec![],
    };
    for x in 0..2 {
        for z in 0..2 {
            nav.load_tile(nav.build_tile(CellCoord { x, z }, terrain.clone()).unwrap())
                .unwrap();
        }
    }
    let mut world = AiWorld::new(nav, 425, TickBudget::default()).unwrap();
    let hut = Hut {
        targets: [SightTarget {
            entity: EntityId(1000),
            position: Vec3::new(19.0, 0.25, 19.0),
            exposure: 1.0,
        }],
        walls: RefCell::new(vec![]),
        events: RefCell::new(vec![]),
        poses: Cell::new(0),
    };
    let mut starts = Vec::new();
    for index in 0..20 {
        let center = Vec3::new(
            2.0 + 7.0 * (index % 5) as f32,
            0.25,
            2.0 + 8.0 * (index / 5) as f32,
        );
        let members = std::array::from_fn::<_, 4, _>(|slot| SpawnMember {
            entity: EntityId(index * 4 + slot as u64 + 1),
            position: center + Vec3::new((slot % 2) as f32, 0.0, (slot / 2) as f32),
            yaw: 0.0,
        });
        world.spawn_pack(index, &def, 0, &members).unwrap();
        starts.extend(members.map(|member| (member.entity, member.position)));
    }
    assert!(world.emit_noise(NoiseEvent {
        source: hut.targets[0].entity,
        position: hut.targets[0].position,
        radius: 50.0,
        kind: NoiseKind::Impulse
    }));
    let mut path_queries = 0;
    let started = Instant::now();
    let mut worst = 0.0_f64;
    for _ in 0..100 {
        let step = Instant::now();
        let stats = world.step(DT, &hut);
        worst = worst.max(step.elapsed().as_secs_f64());
        assert_eq!(stats.decisions, 80);
        assert!(stats.path_queries <= stats.decisions);
        path_queries += stats.path_queries;
    }
    let moved = starts
        .iter()
        .filter(|(id, start)| {
            world
                .agent(*id)
                .unwrap()
                .locomotion
                .position()
                .distance(*start)
                > 0.5
        })
        .count();
    println!("80 full-world agents: {:.3} ms/tick mean, {:.3} ms maximum, {path_queries} path queries, {moved} agents moved > 0.5 m",
        started.elapsed().as_secs_f64() * 10.0, worst * 1000.0);
    assert!(moved >= 70);
    assert!(path_queries >= 80);
    assert_eq!(hut.poses.get(), 8000);
}

fn solo_fixture(
    platforms: &[(f32, f32)],
    links: Vec<TraversalLink>,
    start: Vec3,
    target: Vec3,
) -> (AiWorld, Hut) {
    let definitions = load_archetypes(EXAMPLE_ARCHETYPES).unwrap();
    let mut def = definitions["example_quadruped"].clone();
    def.pack.min_size = 1;
    def.pack.max_size = 1;
    let mut nav = SectorNav::new(
        SectorGrid {
            origin: [0.0, -2.0, 0.0],
            cell_size: 0.25,
            cell_height: 0.25,
            cells_per_sector: 64,
        },
        vec![def.navigation],
    )
    .unwrap();
    let surfaces = platforms
        .iter()
        .flat_map(|&(left, right)| {
            let a = [left, 0.0, -2.0];
            let b = [right, 0.0, -2.0];
            let c = [right, 0.0, 18.0];
            let d = [left, 0.0, 18.0];
            [
                Surface {
                    vertices: [a, c, b],
                    area: Area::Ground,
                },
                Surface {
                    vertices: [a, d, c],
                    area: Area::Ground,
                },
            ]
        })
        .collect();
    nav.load_tile(
        nav.build_tile(CellCoord { x: 0, z: 0 }, SectorGeometry { surfaces, links })
            .unwrap(),
    )
    .unwrap();
    let mut world = AiWorld::new(nav, 51, TickBudget::default()).unwrap();
    world
        .spawn_pack(
            PACK,
            &def,
            0,
            &[SpawnMember {
                entity: MEMBERS[0],
                position: start,
                yaw: std::f32::consts::FRAC_PI_2,
            }],
        )
        .unwrap();
    let hut = Hut {
        targets: [SightTarget {
            entity: TARGET,
            position: target,
            exposure: 1.0,
        }],
        walls: RefCell::new(vec![]),
        events: RefCell::new(vec![]),
        poses: Cell::new(0),
    };
    (world, hut)
}

#[test]
fn closing_a_door_during_crossing_returns_agent_to_entry_then_reopening_allows_passage() {
    let entry = Vec3::new(3.0, 0.25, 8.0);
    let exit = Vec3::new(8.0, 0.25, 8.0);
    let link = TraversalLink {
        id: 22,
        start: entry.to_array(),
        end: exit.to_array(),
        kind: LinkKind::Door,
        bidirectional: true,
    };
    let (mut world, hut) = solo_fixture(
        &[(-2.0, 4.0), (7.0, 18.0)],
        vec![link],
        entry,
        exit + Vec3::X,
    );
    hear_target(&mut world, &hut);
    for _ in 0..60 {
        world.step(DT, &hut);
        if world.agent(MEMBERS[0]).unwrap().locomotion.position().x > 4.2 {
            break;
        }
    }
    assert!(world.agent(MEMBERS[0]).unwrap().locomotion.traversing());
    world.nav.set_door_open(22, false);
    world.step(DT, &hut);
    let motion = &world.agent(MEMBERS[0]).unwrap().locomotion;
    assert!(!motion.traversing());
    assert!(motion.position().distance(entry) < 0.1);
    world.nav.set_door_open(22, true);
    for _ in 0..110 {
        world.step(DT, &hut);
    }
    assert!(world.agent(MEMBERS[0]).unwrap().locomotion.position().x >= exit.x);
}

#[test]
fn cornered_creature_retries_flee_directions_until_it_leaves_flare_radius() {
    let start = Vec3::new(0.8, 0.25, 8.0);
    let (mut world, hut) =
        solo_fixture(&[(-2.0, 18.0)], vec![], start, Vec3::new(14.0, 0.25, 14.0));
    let flare = FearStimulus {
        position: Vec3::new(2.4, 0.25, 8.0),
        radius: 3.0,
        duration: 10.0,
    };
    assert!(world.emit_fear(flare));
    let mut escaped = false;
    for _ in 0..160 {
        world.step(DT, &hut);
        if !flare.contains(world.agent(MEMBERS[0]).unwrap().locomotion.position()) {
            escaped = true;
            break;
        }
    }
    assert!(
        escaped,
        "{:?}",
        world.agent(MEMBERS[0]).unwrap().locomotion.position()
    );
}
