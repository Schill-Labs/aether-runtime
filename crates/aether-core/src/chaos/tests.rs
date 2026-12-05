//! Behavioural tests for the chaos destruction stack.

use super::fields::MASK_DEBRIS;
use super::*;
use crate::physics_parry::ParryPhysicsWorld;
use glam::{Quat, Vec3};
use std::sync::Arc;

fn ground_world() -> ParryPhysicsWorld {
    let mut w = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
    w.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();
    w
}

fn tower_asset(material: MaterialPreset) -> Arc<FractureAsset> {
    Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [0.5, 2.0, 0.5],
            pattern: Pattern::Slice { nx: 1, ny: 8, nz: 1, jitter: 0.0 },
            material,
            ..Default::default()
        })
        .unwrap(),
    )
}

fn wall_asset(cluster_levels: Vec<usize>) -> Arc<FractureAsset> {
    Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [3.0, 1.5, 0.15],
            pattern: Pattern::Brick { size: [0.4, 0.2, 0.3] },
            cluster_levels,
            material: MaterialPreset::Brick,
            ..Default::default()
        })
        .unwrap(),
    )
}

fn run(scene: &mut ChaosScene, world: &mut ParryPhysicsWorld, steps: usize) {
    for _ in 0..steps {
        scene.step_fixed(world);
        world.step(scene.cfg.fixed_dt);
    }
}

/// Bond joining the two slabs around height `y` (local to the tower asset).
fn bond_at_height(asset: &FractureAsset, y: f32) -> usize {
    asset
        .bonds
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (a.1.center[1] - y)
                .abs()
                .partial_cmp(&(b.1.center[1] - y).abs())
                .unwrap()
        })
        .unwrap()
        .0
}

#[test]
fn unsupported_pieces_fall_and_anchored_stay() {
    let asset = tower_asset(MaterialPreset::Concrete);
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 2.0, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    // Cut the tower in the middle.
    let b = bond_at_height(&asset, 0.0);
    assert!(scene.break_bond(h, b).unwrap());
    run(&mut scene, &mut world, 4);
    let d = scene.destructible(h).unwrap();
    assert!(d.verify_support_invariant());
    let lower_attached = (0..8).filter(|i| d.leaf_state(*i) == Some(LeafState::Attached)).count();
    let upper_gone = (0..8).filter(|i| matches!(d.leaf_state(*i), Some(LeafState::Body) | Some(LeafState::Unsupported))).count();
    assert_eq!(lower_attached, 4, "anchored lower half must stay");
    assert_eq!(upper_gone, 4, "unsupported upper half must fall");
    // Record where an anchored slab is, run on, make sure it never moved.
    let before = d.leaf_transform(0, &scene.rigid).unwrap().0;
    run(&mut scene, &mut world, 240);
    let d = scene.destructible(h).unwrap();
    assert_eq!(d.leaf_transform(0, &scene.rigid).unwrap().0, before);
    // Fallen slabs: above the ground and not exploding.
    for leaf in 0..8 {
        if d.leaf_state(leaf) == Some(LeafState::Body) {
            let (p, _) = d.leaf_transform(leaf, &scene.rigid).unwrap();
            assert!(p.y > 0.0 && p.y < 6.0, "slab {leaf} at {p:?}");
        }
    }
    for (_, b) in scene.rigid.bodies.iter() {
        assert!(b.lin_vel.length() < 25.0, "speed exploded: {}", b.lin_vel.length());
    }
}

#[test]
fn debris_settles_and_energy_does_not_explode() {
    let asset = wall_asset(vec![4, 16]);
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    // Remove all support: the whole wall falls and shatters on the floor.
    let d = scene.destructible_mut(h).unwrap();
    d.remove_support(Vec3::new(0.0, 0.0, 0.0), 10.0);
    let mut peak: f32 = 0.0;
    for _ in 0..600 {
        scene.step_fixed(&mut world);
        world.step(scene.cfg.fixed_dt);
        for (_, b) in scene.rigid.bodies.iter() {
            peak = peak.max(b.lin_vel.length());
        }
    }
    // Free fall of a few cm only (wall base already at the floor), so speeds stay small.
    assert!(peak < 12.0, "peak speed {peak}");
    let st = scene.stats();
    assert!(st.bodies > 0);
    assert!(
        st.bodies_sleeping as f32 >= st.bodies as f32 * 0.5,
        "most debris should be asleep after 10 s: {st:?}"
    );
    for (_, b) in scene.rigid.bodies.iter() {
        assert!(b.pos.y > -0.05, "body fell through the floor: {:?}", b.pos);
    }
}

#[test]
fn incremental_support_matches_full_recompute() {
    let asset = wall_asset(vec![]);
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    let mut rng = super::pool::Rng::new(99);
    let nb = asset.bonds.len();
    for round in 0..40 {
        for _ in 0..12 {
            let b = (rng.next_u64() % nb as u64) as usize;
            scene.break_bond(h, b).unwrap();
        }
        assert!(scene.destructible(h).unwrap().verify_support_invariant(), "round {round}");
        run(&mut scene, &mut world, 2);
    }
}

#[test]
fn replication_roundtrip_reproduces_structure() {
    let asset = wall_asset(vec![3]);
    let mut world = ground_world();
    let mut a = ChaosScene::new(ChaosConfig::default());
    let ha = a
        .add_destructible(asset.clone(), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    a.apply_damage(
        ha,
        &DamageSpec {
            shape: DamageShape::Radial { center: [0.5, 2.0, 0.0], radius: 0.8 },
            amount: 1.0e6,
            falloff: Falloff::Linear,
        },
    )
    .unwrap();
    run(&mut a, &mut world, 30);
    let bytes = a.encode_destruction(ha).unwrap();
    let broken = a.destructible(ha).unwrap().broken_bonds();
    assert!(!broken.is_empty());
    assert!(bytes.len() < 16 + broken.len() * 3, "payload {} bytes for {} bonds", bytes.len(), broken.len());

    let mut b = ChaosScene::new(ChaosConfig::default());
    let hb = b
        .add_destructible(asset.clone(), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    let n = b.apply_destruction(hb, &bytes).unwrap();
    assert_eq!(n, broken.len());
    assert_eq!(b.destructible(hb).unwrap().broken_bonds(), broken);
    // Support state matches too: same attached count.
    let mut world2 = ground_world();
    run(&mut b, &mut world2, 1);
    let sa = a.destructible(ha).unwrap();
    let sb = b.destructible(hb).unwrap();
    let na = (0..sa.leaf_count()).filter(|i| sa.leaf_state(*i) == Some(LeafState::Attached)).count();
    let nb2 = (0..sb.leaf_count()).filter(|i| sb.leaf_state(*i) == Some(LeafState::Attached)).count();
    assert_eq!(na, nb2);
    // Hostile payloads are rejected.
    assert!(b.apply_destruction(hb, b"CDS1").is_err());
    assert!(b.apply_destruction(hb, &[]).is_err());
    let mut bad = bytes.clone();
    bad[5] ^= 0xff;
    assert!(b.apply_destruction(hb, &bad).is_err());
}

fn collapse_hash(seed_shift: f32) -> (u64, u32) {
    let asset = wall_asset(vec![4, 20]);
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset, Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    scene
        .apply_damage(
            h,
            &DamageSpec {
                shape: DamageShape::Radial { center: [seed_shift, 1.0, 0.0], radius: 1.2 },
                amount: 5.0e5,
                falloff: Falloff::Quadratic,
            },
        )
        .unwrap();
    run(&mut scene, &mut world, 300);
    (scene.state_hash(), scene.stats().bodies)
}

#[test]
fn simulation_is_bit_deterministic() {
    let (h1, n1) = collapse_hash(0.2);
    let (h2, n2) = collapse_hash(0.2);
    assert_eq!(h1, h2, "same inputs must give the same state hash");
    assert_eq!(n1, n2);
    assert!(n1 > 0, "scenario must actually break things");
    let (h3, _) = collapse_hash(0.9);
    assert_ne!(h1, h3, "different inputs must change the hash");
}

#[test]
fn break_budget_spreads_a_collapse_over_frames() {
    let asset = wall_asset(vec![]);
    let mut world = ground_world();
    let cfg = ChaosConfig {
        max_breaks_per_step: 20,
        max_spawns_per_step: 10,
        ..Default::default()
    };
    let mut scene = ChaosScene::new(cfg);
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    scene
        .apply_damage(
            h,
            &DamageSpec {
                shape: DamageShape::Radial { center: [0.0, 1.5, 0.0], radius: 10.0 },
                amount: 1.0e7,
                falloff: Falloff::None,
            },
        )
        .unwrap();
    let mut max_breaks = 0;
    let mut frames_with_breaks = 0;
    for _ in 0..120 {
        scene.step_fixed(&mut world);
        world.step(scene.cfg.fixed_dt);
        let b = scene.stats().breaks_last_step;
        max_breaks = max_breaks.max(b);
        if b > 0 {
            frames_with_breaks += 1;
        }
    }
    assert!(max_breaks <= 20, "budget exceeded: {max_breaks}");
    assert!(frames_with_breaks >= 5, "collapse should span several frames");
    assert!(scene.stats().bodies_spawned_last_step <= 10);
}

#[test]
fn tiny_fragments_become_particles() {
    let asset = Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [0.5, 0.5, 0.5],
            pattern: Pattern::Uniform { count: 40 },
            material: MaterialPreset::Glass,
            anchor: AnchorRule::None,
            seed: 11,
            ..Default::default()
        })
        .unwrap(),
    );
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let got = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let g2 = got.clone();
    scene.set_particle_sink(move |_p| {
        g2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    let cfg = DestructibleConfig { min_body_volume_frac: 0.9, ..Default::default() };
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, cfg)
        .unwrap();
    assert!(scene.destructible(h).unwrap().is_free());
    run(&mut scene, &mut world, 240);
    assert!(scene.stats().bodies > 0);
    assert!(got.load(std::sync::atomic::Ordering::Relaxed) > 0, "glass shards below the threshold should be handed to the callback");
}

#[test]
fn material_behaviours_differ() {
    let make = |m: MaterialPreset| {
        let asset = Arc::new(
            FractureAsset::author(&FractureParams {
                half_extents: [1.0, 1.0, 0.1],
                pattern: Pattern::Slice { nx: 6, ny: 6, nz: 1, jitter: 0.0 },
                material: m,
                ..Default::default()
            })
            .unwrap(),
        );
        let mut scene = ChaosScene::new(ChaosConfig::default());
        let h = scene
            .add_destructible(asset, Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, DestructibleConfig::default())
            .unwrap();
        (scene, h)
    };
    let hit = |scene: &mut ChaosScene, h: Handle, amount: f32| {
        scene
            .apply_damage(
                h,
                &DamageSpec {
                    shape: DamageShape::Radial { center: [0.0, 1.5, 0.0], radius: 0.35 },
                    amount,
                    falloff: Falloff::None,
                },
            )
            .unwrap();
        let mut world = ground_world();
        for _ in 0..10 {
            scene.step_fixed(&mut world);
        }
        scene.destructible(h).unwrap().broken_bonds().len()
    };
    // The same moderate hit: glass fractures far more than concrete or metal.
    let (mut sg, hg) = make(MaterialPreset::Glass);
    let (mut sc, hc) = make(MaterialPreset::Concrete);
    let (mut sm, hm) = make(MaterialPreset::Metal);
    let glass = hit(&mut sg, hg, 150.0);
    let concrete = hit(&mut sc, hc, 150.0);
    let metal = hit(&mut sm, hm, 150.0);
    assert!(glass > concrete, "glass {glass} concrete {concrete}");
    assert_eq!(metal, 0, "metal should survive a moderate hit");
    // ...but the metal is permanently bent (plastic strain) after a hit above its yield.
    let hit_metal = |scene: &mut ChaosScene, h: Handle| hit(scene, h, 4000.0);
    let _ = hit_metal(&mut sm, hm);
    let d = sm.destructible(hm).unwrap();
    let plastic: f32 = (0..d.bond_count()).map(|b| d.bond_plastic(b)).sum();
    assert!(plastic > 0.0, "metal must accumulate plastic strain");
    let bend: f32 = (0..d.leaf_count()).map(|l| d.leaf_bend(l).length()).sum();
    assert!(bend > 0.0, "plastic strain bends pieces");
    // Keep hammering: metal eventually breaks.
    let mut broke = false;
    for _ in 0..40 {
        if hit(&mut sm, hm, 9000.0) > 0 {
            broke = true;
            break;
        }
    }
    assert!(broke, "ductile metal breaks after enough plastic strain");
}

#[test]
fn wood_splinters_along_the_grain() {
    let asset = Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [0.6, 0.6, 0.6],
            pattern: Pattern::Slice { nx: 5, ny: 5, nz: 5, jitter: 0.0 },
            material: MaterialPreset::Wood,
            anchor: AnchorRule::None,
            ..Default::default()
        })
        .unwrap(),
    );
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset.clone(), Vec3::new(0.0, 5.0, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    let d = scene.destructible(h).unwrap();
    // Grain axis is Y: bonds whose normal is Y are the strong ones.
    let mut weak = 0.0;
    let mut strong = 0.0;
    let (mut nw, mut ns) = (0, 0);
    for (i, b) in asset.bonds.iter().enumerate() {
        if b.normal[1].abs() > 0.5 {
            strong += d.bond_capacity(i) / b.area;
            ns += 1;
        } else {
            weak += d.bond_capacity(i) / b.area;
            nw += 1;
        }
    }
    assert!(strong / ns as f32 > 2.0 * weak / nw as f32, "cross-grain faces must be markedly stronger");
}

// ------------------------------------------------------------------------- cloth + fields

fn cloth_sheet(n: usize, spacing: f32, y: f32, cfg: ClothConfig) -> Cloth {
    let half = n as f32 * spacing * 0.5;
    Cloth::grid(
        n,
        n,
        spacing,
        Vec3::new(-half, y, -half),
        Vec3::X,
        Vec3::Z,
        0.01,
        cfg,
    )
    .unwrap()
}

#[test]
fn cloth_drapes_over_sphere_without_passing_through() {
    let mut world = ground_world();
    world.add_entity_sphere(None, "ball", [0.0, 0.6, 0.0], 0.5, 0.0, true).unwrap();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let cfg = ClothConfig::default();
    let h = scene.add_cloth(cloth_sheet(40, 0.05, 1.6, cfg)).unwrap();
    for _ in 0..360 {
        scene.step_fixed(&mut world);
    }
    let c = scene.cloth(h).unwrap();
    let center = Vec3::new(0.0, 0.6, 0.0);
    let mut min_gap = f32::MAX;
    for p in c.positions() {
        assert!(p.is_finite());
        min_gap = min_gap.min(p.distance(center) - 0.5);
        assert!(p.y > cfg.thickness * 0.5, "cloth below ground: {p:?}");
    }
    assert!(min_gap > cfg.thickness * 0.6, "cloth penetrated the sphere by {}", -min_gap);
    // It actually rests on the ball: the middle particle is above the sphere top.
    let mid = c.positions()[20 * 40 + 20];
    assert!(mid.y > 1.05, "cloth did not drape onto the sphere: {mid:?}");
    assert!(c.stats().max_stretch_ratio < 1.25, "stretch {}", c.stats().max_stretch_ratio);
    assert!(c.stats().max_speed < 1.0, "cloth should have settled, speed {}", c.stats().max_speed);
}

#[test]
fn pinned_cloth_hangs_and_follows_bone() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let mut cloth = Cloth::grid(20, 20, 0.05, Vec3::new(-0.5, 2.0, 0.0), Vec3::X, -Vec3::Y, 0.01, ClothConfig::default()).unwrap();
    for c in 0..20 {
        cloth.pin_to_bone(c, 7, Vec3::new(0.0, 2.0, 0.0), Quat::IDENTITY).unwrap();
    }
    let h = scene.add_cloth(cloth).unwrap();
    for _ in 0..180 {
        scene.step_fixed(&mut world);
    }
    let c = scene.cloth(h).unwrap();
    let hang = c.positions()[19 * 20 + 10];
    assert!(hang.y < 1.2 && hang.y > 0.9, "hanging end at {hang:?}");
    assert!(c.stats().max_stretch_ratio < 1.15, "long-range attachments should limit stretch: {}", c.stats().max_stretch_ratio);
    // Move the bone: pinned row follows, cloth follows.
    for i in 0..120 {
        let x = i as f32 * 0.01;
        scene.cloth_mut(h).unwrap().set_bone_transform(7, Vec3::new(x, 2.0, 0.0), Quat::IDENTITY);
        scene.step_fixed(&mut world);
    }
    let c = scene.cloth(h).unwrap();
    assert!((c.positions()[0].x - (-0.5 + 1.19)).abs() < 0.05, "pin did not follow: {:?}", c.positions()[0]);
    assert!(c.positions()[19 * 20 + 10].x > 0.2, "cloth should be dragged along");
}

#[test]
fn wind_field_billows_cloth_and_noise_varies() {
    let run_with = |wind: bool| {
        let mut world = ground_world();
        let mut scene = ChaosScene::new(ChaosConfig::default());
        let mut cloth = Cloth::grid(20, 20, 0.05, Vec3::new(-0.5, 2.0, 0.0), Vec3::X, -Vec3::Y, 0.01, ClothConfig::default()).unwrap();
        for c in 0..20 {
            cloth.pin_in_place(c).unwrap();
        }
        let h = scene.add_cloth(cloth).unwrap();
        if wind {
            let mut f = Field::new(
                FieldKind::Directional {
                    direction: [0.0, 0.0, 1.0],
                    speed: 12.0,
                    noise: Some(Noise { amplitude: 0.6, frequency: 0.8, speed: 2.0, seed: 3 }),
                },
                FieldShape::Global,
                Vec3::ZERO,
            );
            f.falloff = FieldFalloff::None;
            scene.add_field(f).unwrap();
        }
        for _ in 0..240 {
            scene.step_fixed(&mut world);
        }
        let c = scene.cloth(h).unwrap();
        let mean_z: f32 = c.positions().iter().map(|p| p.z).sum::<f32>() / c.particle_count() as f32;
        (mean_z, scene.state_hash())
    };
    let (calm, _) = run_with(false);
    let (windy, hash_a) = run_with(true);
    let (_, hash_b) = run_with(true);
    assert!(calm.abs() < 0.02, "no wind, no drift: {calm}");
    assert!(windy > 0.15, "wind should push the sheet downwind: {windy}");
    assert_eq!(hash_a, hash_b, "wind noise must be deterministic");
}

#[test]
fn cloth_tears_when_overstretched() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let cfg = ClothConfig { tear_strain: 1.4, use_long_range: false, ..Default::default() };
    let mut cloth = Cloth::grid(20, 10, 0.05, Vec3::new(0.0, 3.0, 0.0), Vec3::X, -Vec3::Y, 0.01, cfg).unwrap();
    for r in [0usize, 9] {
        for c in [0usize, 19] {
            cloth.pin_to_bone(r * 20 + c, (c / 19) as u32 + 1, Vec3::ZERO, Quat::IDENTITY).ok();
        }
    }
    // Re-pin properly: left pins on bone 1 at origin, right pins on bone 2.
    let h = scene.add_cloth(cloth).unwrap();
    for i in 0..90 {
        let pull = i as f32 * 0.05;
        let c = scene.cloth_mut(h).unwrap();
        c.set_bone_transform(2, Vec3::new(pull, 0.0, 0.0), Quat::IDENTITY);
        scene.step_fixed(&mut world);
    }
    let c = scene.cloth(h).unwrap();
    assert!(c.stats().torn > 0, "overstretched cloth must tear");
    let dead = (0..c.triangles().len()).filter(|t| !c.triangle_alive(*t)).count();
    assert!(dead > 0);
    for p in c.positions() {
        assert!(p.is_finite());
    }
}

#[test]
fn cloth_self_collision_keeps_layers_apart() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let cfg = ClothConfig { self_collision: true, self_radius: 0.03, bend_compliance: 1.0e-2, ..Default::default() };
    let mut cloth = Cloth::grid(30, 30, 0.04, Vec3::new(0.0, 0.5, 0.0), Vec3::X, Vec3::Z, 0.01, cfg).unwrap();
    // Fold the sheet in half: rows 15..30 are mirrored above rows 0..15 at 8 mm clearance.
    for r in 15..30 {
        for c in 0..30 {
            let src = (29 - r) * 30 + c;
            let base = cloth.positions()[src];
            cloth.set_particle(r * 30 + c, Vec3::new(base.x, base.y + 0.008, base.z));
        }
    }
    let h = scene.add_cloth(cloth).unwrap();
    for _ in 0..120 {
        scene.step_fixed(&mut world);
    }
    let c = scene.cloth(h).unwrap();
    assert!(c.stats().self_pairs > 0, "self collision should be active");
    // Non-neighbouring particles (different parts of the folded sheet) keep their distance.
    let pos = c.positions();
    let mut min_d = f32::MAX;
    for i in 0..pos.len() {
        for j in (i + 1)..pos.len() {
            let (ri, ci) = ((i / 30) as i32, (i % 30) as i32);
            let (rj, cj) = ((j / 30) as i32, (j % 30) as i32);
            if (ri - rj).abs() <= 2 && (ci - cj).abs() <= 2 {
                continue;
            }
            min_d = min_d.min(pos[i].distance(pos[j]));
        }
    }
    assert!(min_d > 0.045, "layers interpenetrate: closest non-neighbour pair {min_d} m (self diameter 0.06)");
}

#[test]
fn radial_impulse_field_launches_debris_and_masks_apply() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let a = scene
        .spawn_debris_box(Vec3::new(1.0, 0.3, 0.0), Quat::IDENTITY, Vec3::splat(0.2), MaterialPreset::Concrete, Vec3::ZERO)
        .unwrap();
    let b = scene
        .spawn_debris_box(Vec3::new(-1.0, 0.3, 0.0), Quat::IDENTITY, Vec3::splat(0.2), MaterialPreset::Concrete, Vec3::ZERO)
        .unwrap();
    let mut f = Field::new(
        FieldKind::Radial { strength: 12.0, impulse: true },
        FieldShape::Sphere { radius: 5.0 },
        Vec3::new(0.0, 0.3, 0.0),
    );
    f.mask = MASK_DEBRIS;
    f.lifetime = Some(0.1);
    scene.add_field(f).unwrap();
    for _ in 0..20 {
        scene.step_fixed(&mut world);
        world.step(scene.cfg.fixed_dt);
    }
    let pa = scene.rigid.bodies.get(a).unwrap().pos;
    let pb = scene.rigid.bodies.get(b).unwrap().pos;
    assert!(pa.x > 1.5, "body on +x pushed away: {pa:?}");
    assert!(pb.x < -1.5, "body on -x pushed away: {pb:?}");
    assert_eq!(scene.fields.len(), 0, "lifetime expired the field");
}

#[test]
fn kill_volume_removes_debris_and_strain_field_breaks_structure() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let a = scene
        .spawn_debris_box(Vec3::new(0.0, 0.3, 0.0), Quat::IDENTITY, Vec3::splat(0.2), MaterialPreset::Wood, Vec3::ZERO)
        .unwrap();
    let k = Field::new(FieldKind::Kill, FieldShape::Sphere { radius: 2.0 }, Vec3::new(0.0, 0.3, 0.0));
    scene.add_field(k).unwrap();
    for _ in 0..120 {
        scene.step_fixed(&mut world);
    }
    assert!(scene.rigid.bodies.get(a).is_none(), "kill volume should remove the body");

    let asset = wall_asset(vec![]);
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset, Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .unwrap();
    let mut s = Field::new(FieldKind::Strain { rate: 4.0e5 }, FieldShape::Sphere { radius: 1.0 }, Vec3::new(0.0, 1.5, 0.0));
    s.falloff = FieldFalloff::None;
    scene.add_field(s).unwrap();
    for _ in 0..30 {
        scene.step_fixed(&mut world);
    }
    assert!(!scene.destructible(h).unwrap().broken_bonds().is_empty(), "strain field must damage the wall");
}

#[test]
fn scene_with_everything_is_deterministic() {
    let run_all = || {
        let mut world = ground_world();
        world.add_entity_sphere(None, "ball", [2.5, 0.5, 0.0], 0.5, 0.0, true).unwrap();
        let mut scene = ChaosScene::new(ChaosConfig::default());
        let h = scene
            .add_destructible(wall_asset(vec![3, 12]), Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, DestructibleConfig::default())
            .unwrap();
        scene.destructible_mut(h).unwrap().remove_support(Vec3::new(0.0, 0.0, 0.0), 1.5);
        scene.add_cloth(cloth_sheet(16, 0.06, 2.5, ClothConfig::default())).unwrap();
        let mut f = Field::new(
            FieldKind::Directional { direction: [1.0, 0.0, 0.0], speed: 5.0, noise: Some(Noise { amplitude: 0.5, frequency: 0.7, speed: 1.0, seed: 1 }) },
            FieldShape::Global,
            Vec3::ZERO,
        );
        f.falloff = FieldFalloff::None;
        scene.add_field(f).unwrap();
        for _ in 0..200 {
            scene.step_fixed(&mut world);
            world.step(scene.cfg.fixed_dt);
        }
        scene.state_hash()
    };
    assert_eq!(run_all(), run_all());
}

// --------------------------------------------------------------------------- soft bodies

#[test]
fn soft_cube_squashes_on_impact_preserves_volume_and_never_inverts() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let body = SoftBody::lattice_box(Vec3::new(0.0, 1.0, 0.0), Vec3::splat(0.3), [4, 4, 4], 300.0, SoftConfig { edge_compliance: 3.0e-5, volume_compliance: 3.0e-5, ..Default::default() }).unwrap();
    let rest = body.volume();
    assert!((rest - 0.216).abs() < 1.0e-3, "lattice volume {rest}");
    let h = scene.add_soft_body(body).unwrap();
    let mut min_h = f32::MAX;
    let mut min_ratio = f32::MAX;
    for _ in 0..240 {
        scene.step_fixed(&mut world);
        let s = scene.soft_body(h).unwrap();
        let ymin = s.positions().iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let ymax = s.positions().iter().map(|p| p.y).fold(f32::MIN, f32::max);
        min_h = min_h.min(ymax - ymin);
        min_ratio = min_ratio.min(s.stats().min_tet_ratio);
    }
    let s = scene.soft_body(h).unwrap();
    assert!(min_h < 0.58, "body should visibly squash on impact (min height {min_h})");
    assert!(min_ratio > 0.0, "no tetrahedron may invert ({min_ratio})");
    let v = s.volume();
    assert!((v - rest).abs() / rest < 0.15, "volume drifted: {v} vs {rest}");
    for p in s.positions() {
        assert!(p.y > -0.001, "soft body below the floor: {p:?}");
    }
    assert!(s.stats().max_speed < 1.0, "should have come to rest");
}

#[test]
fn soft_ball_pressure_inflates_and_rests_on_sphere_without_penetration() {
    let mut world = ground_world();
    world.add_entity_sphere(None, "ball", [0.0, 0.5, 0.0], 0.5, 0.0, true).unwrap();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let cfg = SoftConfig { pressure: 1.4, edge_compliance: 1.0e-4, volume_compliance: 5.0e-3, ..Default::default() };
    let body = SoftBody::lattice_box(Vec3::new(0.0, 1.5, 0.0), Vec3::splat(0.25), [4, 4, 4], 100.0, cfg).unwrap();
    let rest = body.stats().rest_volume.max(body.volume());
    let h = scene.add_soft_body(body).unwrap();
    for _ in 0..300 {
        scene.step_fixed(&mut world);
    }
    let s = scene.soft_body(h).unwrap();
    assert!(s.volume() > rest * 1.05, "pressure should inflate: {} vs rest {rest}", s.volume());
    let c = Vec3::new(0.0, 0.5, 0.0);
    for p in s.positions() {
        assert!(p.distance(c) > 0.5 - 0.005, "particle inside the static sphere: {p:?}");
    }
    assert!(s.stats().min_tet_ratio > 0.0);
}

#[test]
fn soft_body_rejects_bad_input() {
    assert!(SoftBody::lattice_box(Vec3::ZERO, Vec3::splat(0.0), [2, 2, 2], 100.0, SoftConfig::default()).is_err());
    assert!(SoftBody::lattice_box(Vec3::ZERO, Vec3::ONE, [0, 2, 2], 100.0, SoftConfig::default()).is_err());
    assert!(SoftBody::from_tets(&[Vec3::ZERO; 4], &[[0, 1, 2, 3]], 1.0, SoftConfig::default()).is_err());
}

// ------------------------------------------------------------------------------ ragdolls

fn humanoid(at: Vec3) -> Vec<BoneDesc> {
    let b = |name: &str, parent: Option<usize>, s: Vec3, e: Vec3, r: f32, m: f32, j: RagdollJoint| BoneDesc {
        name: name.into(),
        parent,
        start: at + s,
        end: at + e,
        radius: r,
        mass: m,
        joint: j,
    };
    let cone = RagdollJoint::ConeTwist { swing: 0.8, twist: 0.5 };
    let knee = RagdollJoint::Hinge { axis: Vec3::X, min: -2.3, max: 0.0 };
    vec![
        b("pelvis", None, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.2, 0.0), 0.14, 14.0, RagdollJoint::Ball),
        b("spine", Some(0), Vec3::new(0.0, 0.2, 0.0), Vec3::new(0.0, 0.6, 0.0), 0.13, 16.0, cone),
        b("head", Some(1), Vec3::new(0.0, 0.6, 0.0), Vec3::new(0.0, 0.85, 0.0), 0.1, 5.0, RagdollJoint::ConeTwist { swing: 0.6, twist: 0.6 }),
        b("thigh_l", Some(0), Vec3::new(-0.1, 0.0, 0.0), Vec3::new(-0.1, -0.45, 0.0), 0.08, 8.0, cone),
        b("shin_l", Some(3), Vec3::new(-0.1, -0.45, 0.0), Vec3::new(-0.1, -0.9, 0.0), 0.06, 4.0, knee),
        b("thigh_r", Some(0), Vec3::new(0.1, 0.0, 0.0), Vec3::new(0.1, -0.45, 0.0), 0.08, 8.0, cone),
        b("shin_r", Some(5), Vec3::new(0.1, -0.45, 0.0), Vec3::new(0.1, -0.9, 0.0), 0.06, 4.0, knee),
        b("arm_l", Some(1), Vec3::new(-0.15, 0.55, 0.0), Vec3::new(-0.5, 0.55, 0.0), 0.05, 3.0, cone),
        b("arm_r", Some(1), Vec3::new(0.15, 0.55, 0.0), Vec3::new(0.5, 0.55, 0.0), 0.05, 3.0, cone),
    ]
}

#[test]
fn ragdoll_falls_settles_respects_limits_and_world() {
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene.add_ragdoll(Ragdoll::from_bones(&humanoid(Vec3::new(0.0, 2.5, 0.0)), RagdollConfig::default()).unwrap()).unwrap();
    let mut settled = false;
    for _ in 0..420 {
        scene.step_fixed(&mut world);
        let r = scene.ragdoll_mut(h).unwrap();
        for e in r.take_events() {
            if e == RagdollEvent::Settled {
                settled = true;
            }
        }
        for i in 0..r.bone_count() {
            let (p, _) = r.bone_transform(i).unwrap();
            assert!(p.is_finite());
        }
    }
    let r = scene.ragdoll(h).unwrap();
    assert!(settled, "ragdoll should come to rest and report it");
    for i in 0..r.bone_count() {
        let (a, b, rad) = r.bone_capsule(i).unwrap();
        assert!(a.y > rad * 0.7 && b.y > rad * 0.7, "bone {i} below the floor: {a:?} {b:?}");
    }
    // Knee hinge stays within its limits (small solver slack).
    let (swing_l, _) = r.joint_angles(4).unwrap();
    assert!(swing_l < 2.3 + 0.2, "knee over-flexed: {swing_l}");
    // Cone-twist swing limit on the thigh.
    for child in [1usize, 3, 5, 7, 8] {
        let (swing, twist) = r.joint_angles(child).unwrap();
        assert!(swing < 0.8 + 0.2, "bone {child} swing {swing}");
        assert!(twist.abs() < 0.6 + 0.25, "bone {child} twist {twist}");
    }
    assert!(r.max_speed() < 0.3);
}

#[test]
fn powered_ragdoll_holds_pose_and_getup_blends_out() {
    let run = |strength: f32| {
        let mut world = ground_world();
        let mut scene = ChaosScene::new(ChaosConfig::default());
        // Standing pose, feet just above the floor.
        let bones = humanoid(Vec3::new(0.0, 0.92, 0.0));
        let pose: Vec<(Vec3, Quat)> = {
            let tmp = Ragdoll::from_bones(&bones, RagdollConfig::default()).unwrap();
            (0..tmp.bone_count()).map(|i| tmp.bone_transform(i).unwrap()).collect()
        };
        let h = scene.add_ragdoll(Ragdoll::from_bones(&bones, RagdollConfig::default()).unwrap()).unwrap();
        let r = scene.ragdoll_mut(h).unwrap();
        r.set_animation_pose(&pose);
        r.set_all_motor_strength(strength);
        let (sp, _) = r.bone_transform(1).unwrap();
        r.apply_impulse(1, Vec3::new(60.0, 0.0, 0.0), sp);
        for _ in 0..150 {
            scene.step_fixed(&mut world);
        }
        let r = scene.ragdoll(h).unwrap();
        // Head height above the pelvis measures how well the pose is held.
        let head = r.bone_transform(2).unwrap().0.y;
        let pelvis = r.bone_transform(0).unwrap().0.y;
        (head - pelvis, scene, h)
    };
    let (limp, _, _) = run(0.0);
    let (strong, mut scene, h) = run(1.0);
    assert!(strong > limp + 0.1, "motors must hold the pose: powered {strong} vs limp {limp}");
    assert!(strong > 0.5, "powered ragdoll stays upright-ish: {strong}");

    // Get-up: blend weight falls monotonically to zero and the finished event fires.
    let mut world = ground_world();
    scene.ragdoll_mut(h).unwrap().start_get_up(0.5);
    let mut last = 1.1;
    let mut finished = false;
    for _ in 0..60 {
        scene.step_fixed(&mut world);
        let r = scene.ragdoll_mut(h).unwrap();
        let b = r.pose_blend();
        assert!(b <= last + 1.0e-6, "blend must not increase");
        last = b;
        if r.take_events().contains(&RagdollEvent::GetUpFinished) {
            finished = true;
        }
    }
    assert!(finished);
    assert_eq!(scene.ragdoll(h).unwrap().mode(), RagdollMode::Kinematic);
    assert_eq!(scene.ragdoll(h).unwrap().pose_blend(), 0.0);
}

#[test]
fn ragdoll_rejects_bad_bones_and_impulse_launches() {
    let mut bones = humanoid(Vec3::ZERO);
    bones[1].parent = Some(5);
    assert!(Ragdoll::from_bones(&bones, RagdollConfig::default()).is_err());
    assert!(Ragdoll::from_bones(&[], RagdollConfig::default()).is_err());
    let mut bad = humanoid(Vec3::ZERO);
    bad[0].mass = -1.0;
    assert!(Ragdoll::from_bones(&bad, RagdollConfig::default()).is_err());
    let mut world = ground_world();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene.add_ragdoll(Ragdoll::from_bones(&humanoid(Vec3::new(0.0, 1.0, 0.0)), RagdollConfig::default()).unwrap()).unwrap();
    let before = scene.ragdoll(h).unwrap().center_of_mass();
    scene.ragdoll_mut(h).unwrap().apply_impulse(1, Vec3::new(400.0, 0.0, 0.0), before);
    for _ in 0..30 {
        scene.step_fixed(&mut world);
    }
    assert!(scene.ragdoll(h).unwrap().center_of_mass().x > before.x + 0.3);
}
