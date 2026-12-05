//! Native `aether-studio` World & VFX Workstation Panel (Wave 1):
//! Water/Buoyancy, PCG Node Graph, World Partition HLOD, Substrate BSDFs & Debug Viewmodes,
//! and Niagara GPU VFX + Eulerian Smoke/Fire Fluid Solver.

use crate::ui::{PanelId, Rect, UiBuilder};
use crate::weather_panel::WeatherFrontPanel; // WEATHER HOOK
use aether_core::pcg::{PcgContext, PcgEvalResult, PcgGraph};
use aether_core::water::{BuoyancyBody, RiverSpline, SeaStatePreset, WaterWorld};
use aether_core::world_doc::MeshRef;
use aether_core::world_partition::{
    CellCoord, CellHlodBundle, CellStreamState, DataLayerState, HlodClusterBaker, HlodInputMesh,
    StreamingWorldPartition,
};
use aether_host::HostCore;
use aether_render::{
    DebugViewMode, FluidGridSolver, FluidSimStats, GpuParticleConfig, SubstrateMaterial, VfxSystem,
    WaterRenderConfig,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorldVfxSubTab {
    #[default]
    Water,
    Pcg,
    Partition,
    Substrate,
    Niagara,
    Weather, // WEATHER HOOK
}

impl WorldVfxSubTab {
    pub const ALL: [Self; 6] = [
        Self::Water,
        Self::Pcg,
        Self::Partition,
        Self::Substrate,
        Self::Niagara,
        Self::Weather,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Water => "Water",
            Self::Pcg => "PCG",
            Self::Partition => "Partition",
            Self::Substrate => "Substrate",
            Self::Niagara => "Niagara",
            Self::Weather => "Weather",
        }
    }
}

pub struct WorldVfxPanel {
    pub sub_tab: WorldVfxSubTab,
    pub sea_preset: SeaStatePreset,
    pub water_world: WaterWorld,
    pub water_render: WaterRenderConfig,
    pub buoyancy_body: BuoyancyBody,
    pub sim_time_s: f32,
    pub pcg_preset_idx: usize,
    pub pcg_seed: u64,
    pub pcg_graph: PcgGraph,
    pub last_pcg: Option<PcgEvalResult>,
    pub partition: StreamingWorldPartition,
    pub last_hlod: Option<CellHlodBundle>,
    pub substrate_preset_idx: usize,
    pub substrate_mat: SubstrateMaterial,
    pub debug_view_mode: DebugViewMode,
    pub vfx_preset_idx: usize,
    pub vfx_system: VfxSystem,
    pub fluid_solver: FluidGridSolver,
    pub last_fluid_stats: FluidSimStats,
    pub weather: WeatherFrontPanel, // WEATHER HOOK
    pub status: String,
}

impl Default for WorldVfxPanel {
    fn default() -> Self {
        let mut partition = StreamingWorldPartition::new(32.0, 48.0, 72.0, 140.0, 9);
        let mut eid = 100u32;
        for gz in -2..=2 {
            for gx in -2..=2 {
                let pos = [gx as f32 * 32.0 + 16.0, 0.0, gz as f32 * 32.0 + 16.0];
                let layer = if (gx + gz) % 2 == 0 { "Base" } else { "Gameplay" };
                partition.register_actor(eid, pos, layer, b"cell_prop");
                eid += 1;
            }
        }
        partition.update_with_velocity([0.0, 0.0, 0.0], [0.0; 3], 0.0);

        Self {
            sub_tab: WorldVfxSubTab::Water,
            sea_preset: SeaStatePreset::CoastalSwell,
            water_world: WaterWorld::with_ocean(SeaStatePreset::CoastalSwell),
            water_render: WaterRenderConfig::default(),
            buoyancy_body: BuoyancyBody::default_boat([0.0, 0.8, 0.0]),
            sim_time_s: 0.0,
            pcg_preset_idx: 0,
            pcg_seed: 42,
            pcg_graph: PcgGraph::preset_alpine_forest(42),
            last_pcg: None,
            partition,
            last_hlod: None,
            substrate_preset_idx: 0,
            substrate_mat: SubstrateMaterial::car_paint_clearcoat(),
            debug_view_mode: DebugViewMode::Lit,
            vfx_preset_idx: 0,
            vfx_system: VfxSystem::campfire_and_embers(),
            fluid_solver: FluidGridSolver::default(),
            last_fluid_stats: FluidSimStats::default(),
            weather: WeatherFrontPanel::default(), // WEATHER HOOK
            status: "World & VFX ready (Water / PCG / Partition / Substrate / Niagara / Weather)".to_string(),
        }
    }
}

impl WorldVfxPanel {
    pub fn step_buoyancy(&mut self, steps: u32) {
        let dt = 1.0 / 60.0;
        for _ in 0..steps {
            self.sim_time_s += dt;
            self.buoyancy_body.step(&self.water_world, self.sim_time_s, dt);
        }
        self.status = format!(
            "Buoyancy y={:.2}m | sub={:.0}% | waves={}",
            self.buoyancy_body.position[1],
            self.buoyancy_body.submerged_fraction * 100.0,
            self.sea_preset.label()
        );
    }

    pub fn run_pcg_and_spawn(&mut self, host: &mut HostCore, max_spawn: usize) -> bool {
        let ctx = PcgContext::default();
        match self.pcg_graph.evaluate(&ctx) {
            Ok(res) => {
                let cap = max_spawn.min(64);
                let mut spawned_n = 0usize;
                for (i, pt) in res.spawned.iter().take(cap).enumerate() {
                    let name = format!("PCG_{}_{i}", pt.asset_id);
                    let id = host.unified_mut().scene.spawn(name);
                    if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                        ent.transform.translation = pt.position;
                        ent.transform.scale = [
                            pt.scale[0].clamp(0.25, 16.0),
                            pt.scale[1].clamp(0.25, 40.0),
                            pt.scale[2].clamp(0.25, 16.0),
                        ];
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:cube".to_string(),
                            asset_id: Some(pt.asset_id.clone()),
                            ..Default::default()
                        });
                        spawned_n += 1;
                    }
                }
                host.unified_mut().scene.propagate_transforms();
                self.status = format!(
                    "PCG '{}' -> {} pts ({spawned_n} spawned) in {:.2} ms",
                    self.pcg_graph.name,
                    res.spawned.len(),
                    res.eval_ms
                );
                self.last_pcg = Some(res);
                spawned_n > 0
            }
            Err(err) => {
                self.status = format!("PCG error: {err}");
                false
            }
        }
    }

    pub fn bake_sample_cell_hlod(&mut self) {
        let side = 12usize;
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut indices = Vec::new();
        for z in 0..=side {
            for x in 0..=side {
                positions.push([x as f32 * 2.0, ((x * z) as f32 * 0.05).sin() * 1.2, z as f32 * 2.0]);
                normals.push([0.0, 1.0, 0.0]);
                uvs.push([x as f32 / side as f32, z as f32 / side as f32]);
            }
        }
        let st = (side + 1) as u32;
        for z in 0..side as u32 {
            for x in 0..side as u32 {
                let i = z * st + x;
                indices.extend_from_slice(&[i, i + st, i + 1, i + 1, i + st, i + st + 1]);
            }
        }
        let bundle = HlodClusterBaker::bake_cell_hlod(
            CellCoord { x: 0, z: 0 },
            &[HlodInputMesh { positions, normals, uvs, indices }],
        );
        let orig = bundle.total_original_triangles;
        let lod3 = bundle.tiers.last().map_or(0, |t| t.reduced_triangles);
        self.partition.register_hlod_bundle(bundle.clone());
        self.last_hlod = Some(bundle);
        self.status = format!("HLOD baked cell (0,0): {orig} -> {lod3} tris (3 tiers)");
    }

    pub fn step_fluid_plume(&mut self, steps: u32) {
        self.fluid_solver.inject_source([12.0, 3.0, 0.0], 2.8, 2.2, 2.8, [0.0, 1.4, 0.0]);
        for _ in 0..steps {
            self.fluid_solver.step(1.0 / 60.0);
        }
        let st = self.fluid_solver.stats();
        self.last_fluid_stats = st;
        self.status = format!(
            "Fluid step #{}: smoke={:.1} maxT={:.2} active={}",
            st.steps_executed, st.total_smoke, st.max_temperature, st.active_cells
        );
    }

    /// Render the World & VFX workstation overlay inside `bounds`.
    /// Returns `(scene_changed, optional_new_debug_viewmode, optional_new_gpu_particles)`.
    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        bounds: Rect,
    ) -> (bool, Option<DebugViewMode>, Option<GpuParticleConfig>) {
        if bounds.w < 120.0 || bounds.h < 90.0 {
            return (false, None, None);
        }
        let mut scene_changed = false;
        let mut new_viewmode = None;
        let mut new_particles = None;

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
        for tab in WorldVfxSubTab::ALL {
            let bw = 72.0f32.min((bounds.w - 2.0 * pad) / 5.0 - 3.0).max(40.0);
            if tx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("wvfx.tab.{}", tab.label());
            if ui.button(PanelId::Viewport, &id, Rect::new(tx, ty, bw, 22.0), tab.label(), self.sub_tab == tab) {
                self.sub_tab = tab;
            }
            tx += bw + 4.0;
        }

        let content_y = ty + 30.0;
        let avail_w = (bounds.w - 2.0 * pad).max(40.0);
        let x0 = bounds.x + pad;

        match self.sub_tab {
            WorldVfxSubTab::Water => {
                let mut bx = x0;
                for preset in SeaStatePreset::ALL {
                    let bw = 66.0;
                    if bx + bw > bounds.right() - pad {
                        break;
                    }
                    let id = format!("wvfx.water.{}", preset.label());
                    if ui.button(PanelId::Viewport, &id, Rect::new(bx, content_y, bw, 22.0), preset.label(), self.sea_preset == preset) {
                        self.sea_preset = preset;
                        self.water_world.ocean = Some(aether_core::water::OceanConfig::from_preset(preset));
                        self.status = format!("Ocean sea state -> {}", preset.label());
                    }
                    bx += bw + 4.0;
                }
                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    let river_on = !self.water_world.rivers.is_empty();
                    if ax + 96.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.water.river", Rect::new(ax, row2, 96.0, 22.0), if river_on { "River: ON" } else { "Add River" }, river_on)
                    {
                        if river_on {
                            self.water_world.rivers.clear();
                        } else {
                            self.water_world.rivers.push(RiverSpline::default_winding_river());
                        }
                        self.status = format!("Rivers active: {}", self.water_world.rivers.len());
                    }
                    ax += 100.0;
                    if ax + 104.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.water.buoy", Rect::new(ax, row2, 104.0, 22.0), "Step Buoyancy", false)
                    {
                        self.step_buoyancy(30);
                    }
                    ax += 108.0;
                    if ax + 98.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.water.spawn", Rect::new(ax, row2, 98.0, 22.0), "Spawn Ocean", false)
                    {
                        let id = host.unified_mut().scene.spawn("AetherOcean");
                        if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                            ent.transform.translation = [0.0, 0.0, 0.0];
                            ent.transform.scale = [64.0, 0.1, 64.0];
                            ent.mesh = Some(MeshRef {
                                asset_path: "primitive:cube".to_string(),
                                asset_id: Some("water_ocean_plane".to_string()),
                                ..Default::default()
                            });
                            host.unified_mut().scene.propagate_transforms();
                            scene_changed = true;
                            self.status = "Spawned AetherOcean water surface in scene".to_string();
                        }
                    }
                }
            }
            WorldVfxSubTab::Pcg => {
                let presets = ["Forest", "Highway", "City"];
                let mut bx = x0;
                for (i, label) in presets.iter().enumerate() {
                    let bw = 72.0;
                    if bx + bw > bounds.right() - pad {
                        break;
                    }
                    let id = format!("wvfx.pcg.p{i}");
                    if ui.button(PanelId::Viewport, &id, Rect::new(bx, content_y, bw, 22.0), label, self.pcg_preset_idx == i) {
                        self.pcg_preset_idx = i;
                        self.pcg_graph = match i {
                            1 => PcgGraph::preset_spline_highway(self.pcg_seed),
                            2 => PcgGraph::preset_city_district(self.pcg_seed),
                            _ => PcgGraph::preset_alpine_forest(self.pcg_seed),
                        };
                        self.status = format!("PCG graph loaded: {}", self.pcg_graph.name);
                    }
                    bx += bw + 4.0;
                }
                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    if ax + 84.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.pcg.seed", Rect::new(ax, row2, 84.0, 22.0), "Next Seed", false)
                    {
                        self.pcg_seed = self.pcg_seed.wrapping_add(1);
                        self.pcg_graph.seed = self.pcg_seed;
                        self.status = format!("PCG seed -> {}", self.pcg_seed);
                    }
                    ax += 88.0;
                    if ax + 124.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.pcg.run", Rect::new(ax, row2, 124.0, 22.0), "Run & Spawn PCG", true)
                    {
                        scene_changed |= self.run_pcg_and_spawn(host, 24);
                    }
                }
            }
            WorldVfxSubTab::Partition => {
                let layers = ["Base", "Gameplay", "NightLighting", "Destruction"];
                let mut bx = x0;
                for layer in layers {
                    let bw = 78.0;
                    if bx + bw > bounds.right() - pad {
                        break;
                    }
                    let active = self.partition.is_layer_active(layer);
                    let id = format!("wvfx.wp.layer.{layer}");
                    if ui.button(PanelId::Viewport, &id, Rect::new(bx, content_y, bw, 22.0), layer, active) {
                        let next = if active { DataLayerState::Unloaded } else { DataLayerState::Activated };
                        self.partition.set_data_layer_state(layer, next);
                        self.status = format!("DataLayer '{layer}' -> {next:?}");
                    }
                    bx += bw + 4.0;
                }
                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    if ax + 108.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.wp.hlod", Rect::new(ax, row2, 108.0, 22.0), "Bake Cell HLOD", false)
                    {
                        self.bake_sample_cell_hlod();
                    }
                    ax += 112.0;
                    // Draw compact 5x5 cell minimap if space allows
                    let map_size = 5.0 * 10.0;
                    if ax + map_size <= bounds.right() - pad && row2 + map_size <= bounds.bottom() - 20.0 {
                        for gz in -2..=2 {
                            for gx in -2..=2 {
                                let st = self.partition.cell_state(CellCoord { x: gx, z: gz });
                                let col = match st {
                                    CellStreamState::Loaded => [0.16, 0.82, 0.42, 0.95],
                                    CellStreamState::HlodProxy => [0.88, 0.68, 0.16, 0.95],
                                    CellStreamState::Loading => [0.20, 0.65, 0.95, 0.95],
                                    CellStreamState::Unloaded => [0.22, 0.24, 0.28, 0.85],
                                };
                                let cx = ax + (gx + 2) as f32 * 10.0;
                                let cy = row2 + (gz + 2) as f32 * 10.0;
                                ui.draw.push_rect([cx, cy, 8.0, 8.0], col, [0.0; 4], 0.0, 1.0);
                            }
                        }
                    }
                }
            }
            WorldVfxSubTab::Substrate => {
                let presets = [
                    ("Clearcoat", "clearcoat"),
                    ("Skin SSS", "skin"),
                    ("Hair", "hair"),
                    ("Velvet", "velvet"),
                    ("Aniso", "aniso"),
                    ("Iridesc", "iridescent"),
                ];
                let mut bx = x0;
                for (i, (label, key)) in presets.iter().enumerate() {
                    let bw = 64.0;
                    if bx + bw > bounds.right() - pad {
                        break;
                    }
                    let id = format!("wvfx.sub.p{i}");
                    if ui.button(PanelId::Viewport, &id, Rect::new(bx, content_y, bw, 22.0), label, self.substrate_preset_idx == i) {
                        self.substrate_preset_idx = i;
                        self.substrate_mat = SubstrateMaterial::from_preset_name(key);
                        self.status = format!("Substrate slab -> {} ({})", self.substrate_mat.name, self.substrate_mat.base.model.label());
                    }
                    bx += bw + 4.0;
                }
                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut vx = x0;
                    for mode in [
                        DebugViewMode::Lit,
                        DebugViewMode::WorldNormals,
                        DebugViewMode::Roughness,
                        DebugViewMode::ShaderComplexity,
                        DebugViewMode::Meshlets,
                        DebugViewMode::RayTracedShadows,
                        DebugViewMode::ReStirGi,
                        DebugViewMode::WorldPartitionCells,
                    ] {
                        let bw = 48.0;
                        if vx + bw > bounds.right() - pad {
                            break;
                        }
                        let id = format!("wvfx.vm.{}", mode.as_str());
                        if ui.button(PanelId::Viewport, &id, Rect::new(vx, row2, bw, 22.0), mode.short_label(), self.debug_view_mode == mode) {
                            self.debug_view_mode = mode;
                            new_viewmode = Some(mode);
                            self.status = format!("Debug ViewMode -> {}", mode.as_str());
                        }
                        vx += bw + 3.0;
                    }
                }
            }
            WorldVfxSubTab::Niagara => {
                let presets = [
                    ("Campfire", "campfire"),
                    ("Explosion", "explosion"),
                    ("Waterfall", "waterfall"),
                    ("Portal", "portal"),
                    ("Rain", "rain"),
                    ("Muzzle", "muzzle"),
                ];
                let mut bx = x0;
                for (i, (label, key)) in presets.iter().enumerate() {
                    let bw = 66.0;
                    if bx + bw > bounds.right() - pad {
                        break;
                    }
                    let id = format!("wvfx.vfx.p{i}");
                    if ui.button(PanelId::Viewport, &id, Rect::new(bx, content_y, bw, 22.0), label, self.vfx_preset_idx == i) {
                        self.vfx_preset_idx = i;
                        self.vfx_system = VfxSystem::from_preset_name(key);
                        self.status = format!("Niagara VFX -> {}", self.vfx_system.name);
                    }
                    bx += bw + 4.0;
                }
                let row2 = content_y + 28.0;
                if row2 + 24.0 < bounds.bottom() - 22.0 {
                    let mut ax = x0;
                    if ax + 112.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.vfx.apply", Rect::new(ax, row2, 112.0, 22.0), "Apply GPU VFX", true)
                    {
                        let cfg = self.vfx_system.to_gpu_particle_config();
                        self.status = format!("Applied '{}' ({} GPU particles)", self.vfx_system.name, cfg.count);
                        new_particles = Some(cfg);
                    }
                    ax += 116.0;
                    if ax + 108.0 <= bounds.right() - pad
                        && ui.button(PanelId::Viewport, "wvfx.vfx.fluid", Rect::new(ax, row2, 108.0, 22.0), "Step Fluid Sim", false)
                    {
                        self.step_fluid_plume(12);
                    }
                }
            }
            WorldVfxSubTab::Weather => {
                // WEATHER HOOK
                let sub_bounds = Rect::new(
                    bounds.x,
                    content_y,
                    bounds.w,
                    (bounds.bottom() - content_y).max(24.0),
                );
                let cam_pos = self.weather.camera_pos();
                if self.weather.render_panel(ui, sub_bounds, cam_pos) {
                    self.status = self.weather.status.clone();
                }
            }
        }

        // Bottom status strip
        let status_y = bounds.bottom() - 18.0;
        if status_y > content_y + 18.0 && avail_w > 60.0 {
            ui.label(x0, status_y, ui.palette.text_muted, &self.status);
        }

        (scene_changed, new_viewmode, new_particles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_host::AppConfig;

    #[test]
    fn world_vfx_panel_exercises_all_five_subsystems() {
        let mut panel = WorldVfxPanel::default();
        panel.step_buoyancy(60);
        assert!(panel.buoyancy_body.submerged_fraction > 0.0);

        panel.bake_sample_cell_hlod();
        assert!(panel.last_hlod.is_some());

        panel.step_fluid_plume(10);
        assert!(panel.last_fluid_stats.total_smoke > 0.05);

        let tmp = std::env::temp_dir().join("aether_wave1_panel_test");
        let mut host = HostCore::open_offline_with_paths(
            AppConfig::default(),
            tmp.join("vault.json"),
            tmp.join("cache"),
        )
        .expect("offline host");
        let before = host.unified().scene.entities.len();
        assert!(panel.run_pcg_and_spawn(&mut host, 12));
        assert!(host.unified().scene.entities.len() > before);

        // Render every sub-tab cleanly at both desktop and compact resolutions
        for tab in WorldVfxSubTab::ALL {
            panel.sub_tab = tab;
            let mut ui = UiBuilder::new(1.0);
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 640.0, 240.0));
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 180.0, 110.0));
        }
    }
}
