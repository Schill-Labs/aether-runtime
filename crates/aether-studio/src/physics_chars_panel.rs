//! Native `aether-studio` Physics & Characters Workstation Panel (Wave 2):
//! Chaos Voronoi Destruction, XPBD Cloth & Soft-Body, Pacejka Chaos Vehicles,
//! MetaHuman Parametric DNA & FACS Expressions, and Strand Hair Groom with Control Rig IK.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::chaos_physics::{
    ChaosVehicleSim, SoftBodySim, StructuralMaterialPreset, VehiclePreset, VoronoiDestructible,
    XpbdClothSim,
};
use aether_core::control_rig::{ControlRig, ControlRigPreset, MotionMatchingRig};
use aether_core::hair_groom::{HairGroomPreset, HairGroomSim};
use aether_core::metahuman::{
    CharacterArchetype, CharacterDna, FacialExpressionPreset, SynthesizedCharacter,
};
use aether_core::world_doc::{MeshRef, SmartAnimComponent};
use aether_host::HostCore;
use aether_render::pack_groom_vertices;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhysicsCharsSubTab {
    #[default]
    Chaos,
    Cloth,
    Vehicle,
    MetaHuman,
    GroomIk,
}

impl PhysicsCharsSubTab {
    pub const ALL: [Self; 5] = [
        Self::Chaos,
        Self::Cloth,
        Self::Vehicle,
        Self::MetaHuman,
        Self::GroomIk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chaos => "Chaos",
            Self::Cloth => "Cloth",
            Self::Vehicle => "Vehicle",
            Self::MetaHuman => "MetaHuman",
            Self::GroomIk => "Groom+IK",
        }
    }
}

pub struct PhysicsCharsPanel {
    pub sub_tab: PhysicsCharsSubTab,
    pub material_preset: StructuralMaterialPreset,
    pub wall: VoronoiDestructible,
    pub cloth: XpbdClothSim,
    pub soft_body: SoftBodySim,
    pub vehicle_preset: VehiclePreset,
    pub vehicle: ChaosVehicleSim,
    pub archetype: CharacterArchetype,
    pub character: SynthesizedCharacter,
    pub dna_seed: u64,
    pub groom_preset: HairGroomPreset,
    pub hair_groom: HairGroomSim,
    pub rig_preset: ControlRigPreset,
    pub control_rig: ControlRig,
    pub motion_matcher: MotionMatchingRig,
    pub status: String,
}

impl Default for PhysicsCharsPanel {
    fn default() -> Self {
        let material_preset = StructuralMaterialPreset::Concrete;
        let vehicle_preset = VehiclePreset::SportsCoupe;
        let archetype = CharacterArchetype::TacticalOperator;
        let groom_preset = HairGroomPreset::LongWavy;
        let rig_preset = ControlRigPreset::BipedLocomotion;

        Self {
            sub_tab: PhysicsCharsSubTab::Chaos,
            material_preset,
            wall: VoronoiDestructible::build_wall(
                [0.0, 0.0, 0.0],
                [6.0, 4.0, 0.6],
                24,
                material_preset,
                42,
            ),
            cloth: XpbdClothSim::default(),
            soft_body: SoftBodySim::default(),
            vehicle_preset,
            vehicle: ChaosVehicleSim::from_preset(vehicle_preset),
            archetype,
            character: SynthesizedCharacter::from_dna(
                archetype.label(),
                CharacterDna::from_archetype(archetype),
            ),
            dna_seed: 42,
            groom_preset,
            hair_groom: HairGroomSim::from_preset(groom_preset),
            rig_preset,
            control_rig: ControlRig::from_preset(rig_preset),
            motion_matcher: MotionMatchingRig::default(),
            status: "Physics & Characters ready (Chaos / Cloth / Vehicle / MetaHuman / Groom+IK)"
                .to_string(),
        }
    }
}

impl PhysicsCharsPanel {
    pub fn trigger_impact_and_step(&mut self) {
        let (_, bond_strength, _) = self.material_preset.physical_props();
        let impulse = (bond_strength * 2.5).max(600.0);
        let detached = self.wall.apply_impact([0.0, 1.8, 0.0], 2.8, impulse);
        for _ in 0..20 {
            self.wall.step(1.0 / 60.0, 0.0);
        }
        let st = self.wall.stats();
        self.status = format!(
            "Chaos {} impact: +{detached} detached | intact={}/{} | broken_bonds={} | debris={}",
            self.material_preset.label(),
            st.intact_cells,
            st.total_cells,
            st.broken_bonds,
            st.active_debris + st.sleeping_debris
        );
    }

    pub fn spawn_debris_shards(&mut self, host: &mut HostCore) -> bool {
        let detached: Vec<_> = self
            .wall
            .cells
            .iter()
            .filter(|c| c.detached)
            .take(24)
            .cloned()
            .collect();
        let shards = if detached.is_empty() {
            self.wall.cells.iter().take(24).cloned().collect::<Vec<_>>()
        } else {
            detached
        };

        let mut spawned_n = 0usize;
        let mat_slug = self.material_preset.label().to_ascii_lowercase();
        for cell in &shards {
            let name = format!("ChaosShard_{}_{}", self.material_preset.label(), cell.id);
            let id = host.unified_mut().scene.spawn(name);
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.transform.translation = cell.position;
                ent.transform.scale = [
                    (cell.half_extents[0] * 2.0).clamp(0.1, 4.0),
                    (cell.half_extents[1] * 2.0).clamp(0.1, 4.0),
                    (cell.half_extents[2] * 2.0).clamp(0.1, 4.0),
                ];
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:cube".to_string(),
                    asset_id: Some(format!("chaos_shard_{mat_slug}")),
                    ..Default::default()
                });
                spawned_n += 1;
            }
        }
        if spawned_n > 0 {
            host.unified_mut().scene.propagate_transforms();
        }
        self.status = format!(
            "Spawned {spawned_n} {} Voronoi shard(s) into scene",
            self.material_preset.label()
        );
        spawned_n > 0
    }

    pub fn spawn_metahuman(&mut self, host: &mut HostCore) -> bool {
        let name = format!("MetaHuman_{}_{}", self.archetype.label(), self.dna_seed);
        let id = host.unified_mut().scene.spawn(name);
        if let Some(ent) = host.unified_mut().scene.get_mut(id) {
            let h = self.character.bounds_height_m.clamp(1.2, 2.3);
            // A skinned, animatable procedural humanoid (the engine's synthetic rig) scaled to the
            // DNA height. It is not a MetaHuman; authored glTF characters go through
            // `SmartAnimComponent::anim_model` instead.
            let s = h / 1.8;
            ent.transform.translation = [0.0, 0.0, 0.0];
            ent.transform.scale = [s, s, s];
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:skinned_synthetic_coliseum_rig".to_string(),
                asset_id: Some(format!(
                    "digital_human_{}",
                    self.archetype.label().to_ascii_lowercase()
                )),
                ..Default::default()
            });
            ent.smart_anim = Some(SmartAnimComponent {
                enabled: true,
                preset: "synthetic_coliseum_rig".to_string(),
                archetype: "humanoid".to_string(),
                ..Default::default()
            });
            ent.tags.insert("digital_human".to_string());
            host.unified_mut().scene.propagate_transforms();
            self.status = format!(
                "Spawned {} ({:.0}cm, {} bones, expr={})",
                self.character.name,
                self.character.dna.height_cm,
                self.character.bones.len(),
                self.character.active_expression.label()
            );
            true
        } else {
            false
        }
    }

    /// Render the Physics & Characters workstation overlay inside `bounds`.
    /// Returns `true` if the scene graph was modified.
    pub fn render_panel(&mut self, ui: &mut UiBuilder, host: &mut HostCore, bounds: Rect) -> bool {
        if bounds.w < 120.0 || bounds.h < 90.0 {
            return false;
        }
        let mut scene_changed = false;

        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            [0.085, 0.092, 0.112, 0.95],
            ui.palette.border,
            1.0,
            6.0,
        );

        let pad = 8.0;
        let mut tx = bounds.x + pad;
        let ty = bounds.y + 6.0;
        for tab in PhysicsCharsSubTab::ALL {
            let bw = 76.0f32.min((bounds.w - 2.0 * pad) / 5.0 - 3.0).max(40.0);
            if tx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("pchar.tab.{}", tab.label());
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(tx, ty, bw, 22.0),
                tab.label(),
                self.sub_tab == tab,
            ) {
                self.sub_tab = tab;
            }
            tx += bw + 4.0;
        }

        let content_y = ty + 30.0;
        let avail_w = (bounds.w - 2.0 * pad).max(40.0);
        let x0 = bounds.x + pad;
        let max_x = bounds.right() - pad;

        match self.sub_tab {
            PhysicsCharsSubTab::Chaos => {
                let mut bx = x0;
                for preset in StructuralMaterialPreset::ALL {
                    let bw = 66.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("pchar.chaos.mat.{}", preset.label());
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        preset.label(),
                        self.material_preset == preset,
                    ) {
                        self.material_preset = preset;
                        self.wall = VoronoiDestructible::build_wall(
                            [0.0, 0.0, 0.0],
                            [6.0, 4.0, 0.6],
                            24,
                            preset,
                            42,
                        );
                        self.status = format!(
                            "Voronoi wall rebuilt -> {} ({} cells)",
                            preset.label(),
                            self.wall.cells.len()
                        );
                    }
                    bx += bw + 4.0;
                }

                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    let bw_imp = 74.0;
                    if ax + bw_imp <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.chaos.impact",
                            Rect::new(ax, row2, bw_imp, 22.0),
                            "Impact",
                            true,
                        )
                    {
                        self.trigger_impact_and_step();
                    }
                    ax += bw_imp + 4.0;

                    let bw_step = 62.0;
                    if ax + bw_step <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.chaos.step",
                            Rect::new(ax, row2, bw_step, 22.0),
                            "Step",
                            false,
                        )
                    {
                        for _ in 0..15 {
                            self.wall.step(1.0 / 60.0, 0.0);
                        }
                        let st = self.wall.stats();
                        self.status = format!(
                            "Chaos step: intact={}/{} | active_debris={} | sleeping={}",
                            st.intact_cells, st.total_cells, st.active_debris, st.sleeping_debris
                        );
                    }
                    ax += bw_step + 4.0;

                    let bw_spawn = 104.0;
                    if ax + bw_spawn <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.chaos.spawn",
                            Rect::new(ax, row2, bw_spawn, 22.0),
                            "Spawn Shards",
                            false,
                        )
                    {
                        scene_changed |= self.spawn_debris_shards(host);
                    }
                }
            }
            PhysicsCharsSubTab::Cloth => {
                let mut bx = x0;
                let high_wind = self.cloth.wind[0] > 3.0;
                let bw_wind = 78.0;
                if bx + bw_wind <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "pchar.cloth.wind",
                        Rect::new(bx, content_y, bw_wind, 22.0),
                        if high_wind { "Wind: Gust" } else { "Wind" },
                        high_wind,
                    )
                {
                    self.cloth.wind = if high_wind {
                        [1.2, 0.0, 2.4]
                    } else {
                        [6.5, 0.4, 4.8]
                    };
                    self.status = format!(
                        "XPBD cloth wind -> [{:.1}, {:.1}, {:.1}]",
                        self.cloth.wind[0], self.cloth.wind[1], self.cloth.wind[2]
                    );
                }
                bx += bw_wind + 4.0;

                let bw_tear = 64.0;
                if bx + bw_tear <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "pchar.cloth.tear",
                        Rect::new(bx, content_y, bw_tear, 22.0),
                        "Tear",
                        false,
                    )
                {
                    let mid_idx = self.cloth.cols * (self.cloth.rows / 2) + self.cloth.cols / 2;
                    let newly = self.cloth.tear_at_index(mid_idx, 0.55);
                    self.status = format!(
                        "Cloth torn: +{newly} constraints (total torn={})",
                        self.cloth.torn_count()
                    );
                }
                bx += bw_tear + 4.0;

                let bw_step_c = 88.0;
                if bx + bw_step_c <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "pchar.cloth.step",
                        Rect::new(bx, content_y, bw_step_c, 22.0),
                        "Step Cloth",
                        false,
                    )
                {
                    for _ in 0..10 {
                        self.cloth.step(1.0 / 60.0, 4);
                    }
                    self.status = format!(
                        "XPBD Cloth: strain={:.2}x | torn={}",
                        self.cloth.max_strain(),
                        self.cloth.torn_count()
                    );
                }
                bx += bw_step_c + 4.0;

                let bw_step_sb = 104.0;
                if bx + bw_step_sb <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "pchar.softbody.step",
                        Rect::new(bx, content_y, bw_step_sb, 22.0),
                        "Step SoftBody",
                        false,
                    )
                {
                    for _ in 0..20 {
                        self.soft_body.step(1.0 / 60.0, 0.0);
                    }
                    let com = self.soft_body.center_of_mass();
                    self.status = format!(
                        "SoftBody: CoM y={:.2}m | compression={:.2}x",
                        com[1],
                        self.soft_body.compression_ratio()
                    );
                }
            }
            PhysicsCharsSubTab::Vehicle => {
                let mut bx = x0;
                for preset in VehiclePreset::ALL {
                    let bw = 68.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("pchar.veh.{}", preset.label());
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        preset.label(),
                        self.vehicle_preset == preset,
                    ) {
                        self.vehicle_preset = preset;
                        self.vehicle = ChaosVehicleSim::from_preset(preset);
                        self.status = format!(
                            "Vehicle -> {} ({:.0} kg, {:.0} Nm)",
                            preset.label(),
                            self.vehicle.mass_kg,
                            self.vehicle.max_torque_nm
                        );
                    }
                    bx += bw + 4.0;
                }

                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    let bw_thr = 78.0;
                    if ax + bw_thr <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.veh.throttle",
                            Rect::new(ax, row2, bw_thr, 22.0),
                            "Throttle",
                            true,
                        )
                    {
                        for _ in 0..30 {
                            self.vehicle.step(1.0 / 60.0, 1.0, 0.0, 0.0, false);
                        }
                        let tel = self.vehicle.telemetry();
                        self.status = format!(
                            "Vehicle {}: {:.1} km/h | G{} | {:.0} RPM | slip={:.2}",
                            self.vehicle_preset.label(),
                            tel.speed_kmh,
                            tel.gear,
                            tel.rpm,
                            tel.slip_avg
                        );
                    }
                    ax += bw_thr + 4.0;

                    let bw_drift = 64.0;
                    if ax + bw_drift <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.veh.drift",
                            Rect::new(ax, row2, bw_drift, 22.0),
                            "Drift",
                            false,
                        )
                    {
                        for _ in 0..30 {
                            self.vehicle.step(1.0 / 60.0, 0.85, 0.0, 0.65, true);
                        }
                        let tel = self.vehicle.telemetry();
                        self.status = format!(
                            "Drift {}: {:.1} km/h | yaw={:.2} rad | slip={:.2}",
                            self.vehicle_preset.label(),
                            tel.speed_kmh,
                            self.vehicle.yaw_rad,
                            tel.slip_avg
                        );
                    }
                    ax += bw_drift + 4.0;

                    let bw_step = 62.0;
                    if ax + bw_step <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.veh.step",
                            Rect::new(ax, row2, bw_step, 22.0),
                            "Step",
                            false,
                        )
                    {
                        for _ in 0..15 {
                            self.vehicle.step(1.0 / 60.0, 0.6, 0.0, 0.15, false);
                        }
                        let tel = self.vehicle.telemetry();
                        self.status = format!(
                            "Vehicle step: {:.1} km/h | G{} | susp={:.2}m",
                            tel.speed_kmh, tel.gear, tel.avg_suspension
                        );
                    }
                }
            }
            PhysicsCharsSubTab::MetaHuman => {
                let mut bx = x0;
                for arch in CharacterArchetype::ALL {
                    let bw = 66.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("pchar.mh.arch.{}", arch.label());
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        arch.label(),
                        self.archetype == arch,
                    ) {
                        self.archetype = arch;
                        self.character = SynthesizedCharacter::from_dna(
                            arch.label(),
                            CharacterDna::from_archetype(arch),
                        );
                        self.status = format!(
                            "MetaHuman -> {} ({:.0}cm, {} bones)",
                            arch.label(),
                            self.character.dna.height_cm,
                            self.character.bones.len()
                        );
                    }
                    bx += bw + 4.0;
                }

                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    let bw_blend = 84.0;
                    if ax + bw_blend <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.mh.blend",
                            Rect::new(ax, row2, bw_blend, 22.0),
                            "Blend DNA",
                            false,
                        )
                    {
                        self.dna_seed = self.dna_seed.wrapping_add(1);
                        let partner = CharacterDna::randomized(self.dna_seed);
                        let blended = CharacterDna::blend(&self.character.dna, &partner, 0.5);
                        let expr = self.character.active_expression;
                        self.character = SynthesizedCharacter::from_dna(
                            format!("{}_DNA{}", self.archetype.label(), self.dna_seed),
                            blended,
                        );
                        self.character.apply_expression(expr);
                        self.status = format!(
                            "DNA blended (seed={}): {:.0}cm, melanin={:.2}",
                            self.dna_seed,
                            self.character.dna.height_cm,
                            self.character.dna.melanin
                        );
                    }
                    ax += bw_blend + 4.0;

                    let bw_spawn = 124.0;
                    if ax + bw_spawn <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.mh.spawn",
                            Rect::new(ax, row2, bw_spawn, 22.0),
                            "Spawn MetaHuman",
                            true,
                        )
                    {
                        scene_changed |= self.spawn_metahuman(host);
                    }
                }

                let row3 = row2 + 28.0;
                if row3 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ex = x0;
                    for expr in FacialExpressionPreset::ALL {
                        let bw = 60.0;
                        if ex + bw > max_x {
                            break;
                        }
                        let id = format!("pchar.mh.expr.{}", expr.label());
                        if ui.button(
                            PanelId::Viewport,
                            &id,
                            Rect::new(ex, row3, bw, 22.0),
                            expr.label(),
                            self.character.active_expression == expr,
                        ) {
                            self.character.apply_expression(expr);
                            self.status = format!(
                                "FACS expression -> {} ({} active channels)",
                                expr.label(),
                                self.character.active_facs_count()
                            );
                        }
                        ex += bw + 4.0;
                    }
                }
            }
            PhysicsCharsSubTab::GroomIk => {
                let mut bx = x0;
                for preset in HairGroomPreset::ALL {
                    let bw = 62.0;
                    if bx + bw > max_x {
                        break;
                    }
                    let id = format!("pchar.groom.{}", preset.label());
                    if ui.button(
                        PanelId::Viewport,
                        &id,
                        Rect::new(bx, content_y, bw, 22.0),
                        preset.label(),
                        self.groom_preset == preset,
                    ) {
                        self.groom_preset = preset;
                        self.hair_groom = HairGroomSim::from_preset(preset);
                        let packed_len = pack_groom_vertices(&self.hair_groom).len();
                        self.status = format!(
                            "Hair Groom -> {} ({} GPU verts, {} rendered strands)",
                            preset.label(),
                            packed_len,
                            self.hair_groom.total_rendered_strands()
                        );
                    }
                    bx += bw + 4.0;
                }

                let bw_step_h = 80.0;
                if bx + bw_step_h <= max_x
                    && ui.button(
                        PanelId::Viewport,
                        "pchar.groom.step",
                        Rect::new(bx, content_y, bw_step_h, 22.0),
                        "Step Hair",
                        false,
                    )
                {
                    for s in 0..10 {
                        let sway = ((self.hair_groom.steps_executed + s) as f32 * 0.15).sin() * 0.06;
                        self.hair_groom
                            .step(1.0 / 60.0, [sway, 1.66, 0.0], [0.4, 0.0, 0.0]);
                    }
                    let packed_len = pack_groom_vertices(&self.hair_groom).len();
                    self.status = format!(
                        "Hair step #{}: {} GPU verts | tip_disp={:.3}m",
                        self.hair_groom.steps_executed,
                        packed_len,
                        self.hair_groom.max_tip_displacement()
                    );
                }

                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut rx = x0;
                    for preset in ControlRigPreset::ALL {
                        let bw = 72.0;
                        if rx + bw > max_x {
                            break;
                        }
                        let id = format!("pchar.rig.{}", preset.label());
                        if ui.button(
                            PanelId::Viewport,
                            &id,
                            Rect::new(rx, row2, bw, 22.0),
                            preset.label(),
                            self.rig_preset == preset,
                        ) {
                            self.rig_preset = preset;
                            self.control_rig = ControlRig::from_preset(preset);
                            self.status = format!(
                                "ControlRig -> {} ({} effectors)",
                                preset.label(),
                                self.control_rig.effectors.len()
                            );
                        }
                        rx += bw + 4.0;
                    }

                    let bw_ik = 70.0;
                    if rx + bw_ik <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.rig.solve",
                            Rect::new(rx, row2, bw_ik, 22.0),
                            "Solve IK",
                            true,
                        )
                    {
                        let rep = self.control_rig.solve_full_body_ik(0.0, 8);
                        self.status = format!(
                            "IK solved ({} iters): err={:.3}m | feet L={} R={}",
                            rep.iterations,
                            rep.max_effector_error_m,
                            rep.foot_locked_left,
                            rep.foot_locked_right
                        );
                    }
                    rx += bw_ik + 4.0;

                    let bw_mm = 96.0;
                    if rx + bw_mm <= max_x
                        && ui.button(
                            PanelId::Viewport,
                            "pchar.rig.mm",
                            Rect::new(rx, row2, bw_mm, 22.0),
                            "Motion Match",
                            false,
                        )
                    {
                        let m = self.motion_matcher.query_best_pose([0.0, 4.2], 0.0, 0.0);
                        self.status = format!(
                            "MotionMatch -> {} @ {:.2}s (cost={:.2})",
                            m.clip.label(),
                            m.frame_time_s,
                            m.cost
                        );
                    }
                }

                let row3 = row2 + 28.0;
                if row3 + 18.0 < bounds.bottom() - 22.0 && avail_w > 120.0 {
                    let packed_verts = pack_groom_vertices(&self.hair_groom).len();
                    let readout = format!(
                        "Groom GPU: {} verts ({} guides x {} child = {} strands) | Rig: {}",
                        packed_verts,
                        self.hair_groom.strands.len(),
                        self.hair_groom.cfg.child_strands_per_guide,
                        self.hair_groom.total_rendered_strands(),
                        self.rig_preset.label()
                    );
                    ui.label(x0, row3, ui.palette.text_muted, &readout);
                }
            }
        }

        let status_y = bounds.bottom() - 18.0;
        if status_y > content_y + 18.0 && avail_w > 60.0 {
            ui.label(x0, status_y, ui.palette.text_muted, &self.status);
        }

        scene_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_host::AppConfig;

    #[test]
    fn physics_chars_panel_exercises_all_five_subtabs() {
        let mut panel = PhysicsCharsPanel::default();

        // Exercise Chaos destruction
        panel.trigger_impact_and_step();
        let st = panel.wall.stats();
        assert!(st.broken_bonds > 0 && st.intact_cells < st.total_cells);

        // Exercise Cloth & SoftBody
        panel.cloth.step(1.0 / 60.0, 4);
        let torn = panel.cloth.tear_at_index(panel.cloth.cols * 3 + 5, 0.6);
        assert!(torn > 0 && panel.cloth.torn_count() >= torn);
        panel.soft_body.step(1.0 / 60.0, 0.0);
        assert!(panel.soft_body.compression_ratio() > 0.05);

        // Exercise Vehicle
        for _ in 0..30 {
            panel.vehicle.step(1.0 / 60.0, 1.0, 0.0, 0.2, false);
        }
        assert!(panel.vehicle.telemetry().speed_kmh > 1.0);

        // Exercise Groom & ControlRig / MotionMatching
        panel.hair_groom.step(1.0 / 60.0, [0.02, 1.66, 0.0], [0.3, 0.0, 0.0]);
        assert!(!pack_groom_vertices(&panel.hair_groom).is_empty());
        let ik = panel.control_rig.solve_full_body_ik(0.0, 6);
        assert!(ik.max_effector_error_m.is_finite());
        let mm = panel.motion_matcher.query_best_pose([0.0, 5.0], 0.0, 0.0);
        assert!(mm.cost.is_finite());

        // Exercise scene spawning via offline HostCore
        let tmp = std::env::temp_dir().join("aether_physics_chars_panel_test");
        let mut host = HostCore::open_offline_with_paths(
            AppConfig::default(),
            tmp.join("vault.json"),
            tmp.join("cache"),
        )
        .expect("offline host");

        let before = host.unified().scene.entities.len();
        assert!(panel.spawn_debris_shards(&mut host));
        let after_shards = host.unified().scene.entities.len();
        assert!(after_shards > before);

        assert!(panel.spawn_metahuman(&mut host));
        assert!(host.unified().scene.entities.len() > after_shards);

        // Verify tiny bounds short-circuit cleanly
        let mut tiny_ui = UiBuilder::new(1.0);
        assert!(!panel.render_panel(&mut tiny_ui, &mut host, Rect::new(0.0, 0.0, 80.0, 60.0)));

        // Render every sub-tab cleanly at both desktop (640x240) and compact (180x110) bounds
        for tab in PhysicsCharsSubTab::ALL {
            panel.sub_tab = tab;
            let mut ui = UiBuilder::new(1.0);
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 640.0, 240.0));
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 180.0, 110.0));
        }
    }
}
