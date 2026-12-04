//! Native `aether-studio` Vault, Insights, Docking & Export Panel:
//! Frame Insights flamegraph profiler, binary-tree Docking workspace presets,
//! Starter Content Vault procedural meshes, Genre Scene Templates, and
//! Cross-Platform Export staging.

use crate::dock_layout::{DockLayoutState, DockPaneKind, DockWorkspacePreset};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::MeshRef;
use aether_core::{
    ExportConfig, ExportTargetPlatform, GenreTemplateKind, InsightsProfiler, PlatformExportReport,
    PlatformExporter, ProceduralMeshKind, StarterContentVault,
};
use aether_host::HostCore;
use std::path::PathBuf;

/// Sub-tabs inside [`VaultExportPanel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VaultExportSubTab {
    #[default]
    Insights,
    DockLayout,
    StarterVault,
    Templates,
    Export,
}

impl VaultExportSubTab {
    /// All sub-tabs in display order.
    pub const ALL: [Self; 5] = [
        Self::Insights,
        Self::DockLayout,
        Self::StarterVault,
        Self::Templates,
        Self::Export,
    ];

    /// Short tab bar label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Insights => "Insights",
            Self::DockLayout => "Dock",
            Self::StarterVault => "Vault",
            Self::Templates => "Tmpl",
            Self::Export => "Export",
        }
    }
}

/// Interactive Studio panel unifying Insights profiling, Docking presets,
/// Starter Content Vault spawning, Genre Templates, and Platform Export.
pub struct VaultExportPanel {
    pub sub_tab: VaultExportSubTab,
    pub profiler: InsightsProfiler,
    pub dock_layout: DockLayoutState,
    pub vault: StarterContentVault,
    pub selected_mesh_idx: usize,
    pub selected_template_idx: usize,
    pub selected_target: ExportTargetPlatform,
    pub last_export_summary: String,
    pub status: String,
}

impl Default for VaultExportPanel {
    fn default() -> Self {
        let mut profiler = InsightsProfiler::new();
        profiler.record_synthetic_frame(1, 64, DockWorkspacePreset::DefaultIde.label());
        Self {
            sub_tab: VaultExportSubTab::Insights,
            profiler,
            dock_layout: DockLayoutState::default(),
            vault: StarterContentVault::default(),
            selected_mesh_idx: 0,
            selected_template_idx: 0,
            selected_target: ExportTargetPlatform::WindowsX64,
            last_export_summary: String::new(),
            status: "Vault & Export ready (Insights / Dock / Vault / Tmpl / Export)".to_string(),
        }
    }
}

impl VaultExportPanel {
    /// Captures a new synthetic frame insight sample using the current scene entity count.
    pub fn capture_frame(&mut self, entity_count: usize) {
        let next_idx = self.profiler.latest().map_or(1, |f| f.frame_index + 1);
        self.profiler
            .record_synthetic_frame(next_idx, entity_count, self.dock_layout.preset.label());
        let summary = self.profiler.summary();
        self.status = format!(
            "Frame #{next_idx}: {:.1} FPS | CPU {:.2}ms | GPU {:.2}ms | VRAM {:.0}MB",
            summary.avg_fps, summary.avg_cpu_ms, summary.avg_gpu_ms, summary.peak_vram_mb
        );
    }

    /// Exports captured profiler frames to a Chrome Trace Event JSON file in temp storage.
    pub fn export_trace(&mut self) -> Result<PathBuf, String> {
        let dir = std::env::temp_dir().join("aether_studio_traces");
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("Failed to create trace dir: {err}"))?;
        let path = dir.join("insights_trace.json");
        let json = self.profiler.export_chrome_trace_json();
        std::fs::write(&path, json.as_bytes())
            .map_err(|err| format!("Failed to write trace JSON: {err}"))?;
        self.status = format!(
            "Exported trace ({} frames, {} bytes) -> {}",
            self.profiler.frames().len(),
            json.len(),
            path.display()
        );
        Ok(path)
    }

    /// Returns the currently selected procedural mesh kind.
    pub fn selected_mesh_kind(&self) -> ProceduralMeshKind {
        ProceduralMeshKind::ALL[self.selected_mesh_idx % ProceduralMeshKind::ALL.len()]
    }

    /// Returns the currently selected genre template kind.
    pub fn selected_template_kind(&self) -> GenreTemplateKind {
        GenreTemplateKind::ALL[self.selected_template_idx % GenreTemplateKind::ALL.len()]
    }

    /// Spawns the currently selected starter vault mesh into the active scene.
    pub fn spawn_selected_mesh(&mut self, host: &mut HostCore) -> bool {
        let kind = self.selected_mesh_kind();
        let mesh_data = StarterContentVault::generate_mesh(kind);
        let name = format!("Vault_{}", kind.id());
        let id = host.unified_mut().scene.spawn(name);
        if let Some(ent) = host.unified_mut().scene.get_mut(id) {
            ent.transform.translation = [0.0, 0.0, 0.0];
            ent.transform.scale = [1.0, 1.0, 1.0];
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                asset_id: Some(format!("vault:{}", kind.id())),
                ..Default::default()
            });
            host.unified_mut().scene.propagate_transforms();
            self.status = format!(
                "Spawned {} ({} verts, {} tris)",
                kind.label(),
                mesh_data.positions.len(),
                mesh_data.indices.len() / 3
            );
            true
        } else {
            self.status = format!("Failed to spawn {}", kind.label());
            false
        }
    }

    /// Loads the currently selected genre template, spawning all its blueprint entities into the scene.
    pub fn load_selected_template(&mut self, host: &mut HostCore) -> bool {
        let kind = self.selected_template_kind();
        let blueprint = StarterContentVault::generate_genre_template(kind);
        let mut spawned = 0usize;
        for item in &blueprint.entities {
            let id = host.unified_mut().scene.spawn(item.name.clone());
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.transform.translation = item.position;
                ent.transform.scale = item.scale;
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:cube".to_string(),
                    asset_id: Some(format!("vault:{}", item.mesh_kind.id())),
                    ..Default::default()
                });
                spawned += 1;
            }
        }
        host.unified_mut().scene.propagate_transforms();
        self.status = format!(
            "Loaded template '{}' ({spawned} entities, preset={})",
            blueprint.name, blueprint.recommended_preset
        );
        spawned > 0
    }

    /// Stages a cross-platform export for [`Self::selected_target`] into the temp export directory.
    pub fn stage_selected_export(&mut self) -> Result<PlatformExportReport, String> {
        let target = self.selected_target;
        let output_dir = std::env::temp_dir()
            .join("aether_studio_exports")
            .join(target.id());
        let cfg = ExportConfig {
            target,
            output_dir,
            ..Default::default()
        };
        match PlatformExporter::stage_export(&cfg) {
            Ok(report) => {
                let summary = format!(
                    "{}: {} artifacts ({} bytes)",
                    report.target.id(),
                    report.artifacts.len(),
                    report.total_bytes
                );
                self.last_export_summary = summary.clone();
                self.status = format!("Staged export {summary}");
                Ok(report)
            }
            Err(err) => {
                self.status = format!("Export failed: {err}");
                Err(err)
            }
        }
    }

    /// Renders the Vault & Export panel inside `bounds`.
    /// Returns `true` if the active scene was mutated during this frame.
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
        for tab in VaultExportSubTab::ALL {
            let bw = 72.0_f32
                .min((bounds.w - 2.0 * pad) / 5.0 - 3.0)
                .max(32.0);
            if tx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("vexp.tab.{}", tab.label());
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
        let status_y = bounds.bottom() - 18.0;

        match self.sub_tab {
            VaultExportSubTab::Insights => {
                self.render_insights_tab(ui, host, bounds, x0, content_y, avail_w, pad, status_y);
            }
            VaultExportSubTab::DockLayout => {
                self.render_dock_tab(ui, bounds, x0, content_y, avail_w, pad, status_y);
            }
            VaultExportSubTab::StarterVault => {
                scene_changed |=
                    self.render_vault_tab(ui, host, bounds, x0, content_y, pad, status_y);
            }
            VaultExportSubTab::Templates => {
                scene_changed |=
                    self.render_templates_tab(ui, host, bounds, x0, content_y, pad, status_y);
            }
            VaultExportSubTab::Export => {
                self.render_export_tab(ui, bounds, x0, content_y, pad, status_y);
            }
        }

        if status_y > content_y + 18.0 && avail_w > 60.0 {
            ui.label(x0, status_y, ui.palette.text_muted, &self.status);
        }

        scene_changed
    }

    #[allow(clippy::too_many_arguments)]
    fn render_insights_tab(
        &mut self,
        ui: &mut UiBuilder,
        host: &HostCore,
        bounds: Rect,
        x0: f32,
        content_y: f32,
        avail_w: f32,
        pad: f32,
        status_y: f32,
    ) {
        let mut bx = x0;
        let cap_w = 104.0;
        if bx + cap_w <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "vexp.insights.capture",
                Rect::new(bx, content_y, cap_w, 22.0),
                "Capture Frame",
                true,
            )
        {
            self.capture_frame(host.unified().scene.entities.len());
        }
        bx += cap_w + 4.0;

        let exp_w = 96.0;
        if bx + exp_w <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "vexp.insights.trace",
                Rect::new(bx, content_y, exp_w, 22.0),
                "Export Trace",
                false,
            )
        {
            let _ = self.export_trace();
        }

        // Live horizontal flamegraph CPU / GPU / VRAM bars
        let Some(latest) = self.profiler.latest() else {
            return;
        };
        let bar_w = avail_w.min(bounds.right() - pad - x0);
        if bar_w < 24.0 {
            return;
        }

        let bar_h = 12.0;
        let bar_gap = 6.0;
        let bg = [0.14, 0.16, 0.20, 0.92];
        let border = [0.24, 0.28, 0.36, 0.90];

        // 1. CPU flamegraph bar (segmented by depth-1 scopes over a 16.67 ms budget)
        let cpu_y = content_y + 30.0;
        if cpu_y + bar_h <= status_y - 4.0 {
            ui.draw
                .push_rect([x0, cpu_y, bar_w, bar_h], bg, border, 1.0, 2.0);
            let scope_colors = [
                [0.24, 0.72, 0.96, 0.95],
                [0.26, 0.84, 0.56, 0.95],
                [0.95, 0.68, 0.22, 0.95],
                [0.78, 0.44, 0.96, 0.95],
            ];
            let budget_us = 16_667.0_f64;
            let mut cursor_x = x0;
            let mut drawn_any = false;
            for (idx, scope) in latest
                .cpu_scopes
                .iter()
                .filter(|s| s.depth > 0)
                .enumerate()
            {
                let frac = (scope.duration_us / budget_us).clamp(0.0, 1.0) as f32;
                let seg_w = (bar_w * frac).min((x0 + bar_w) - cursor_x).max(0.0);
                if seg_w > 0.5 {
                    ui.draw.push_rect(
                        [cursor_x, cpu_y, seg_w, bar_h],
                        scope_colors[idx % scope_colors.len()],
                        [0.0; 4],
                        0.0,
                        1.0,
                    );
                    cursor_x += seg_w;
                    drawn_any = true;
                }
            }
            if !drawn_any {
                let fill_w = (bar_w * (latest.cpu_ms / 16.67).clamp(0.0, 1.0)).max(0.0);
                if fill_w > 0.5 {
                    ui.draw.push_rect(
                        [x0, cpu_y, fill_w, bar_h],
                        scope_colors[0],
                        [0.0; 4],
                        0.0,
                        1.0,
                    );
                }
            }
        }

        // 2. GPU render-pass flamegraph bar
        let gpu_y = cpu_y + bar_h + bar_gap;
        if gpu_y + bar_h <= status_y - 4.0 {
            ui.draw
                .push_rect([x0, gpu_y, bar_w, bar_h], bg, border, 1.0, 2.0);
            let pass_colors = [
                [0.92, 0.36, 0.32, 0.95],
                [0.96, 0.58, 0.22, 0.95],
                [0.94, 0.82, 0.26, 0.95],
                [0.54, 0.86, 0.34, 0.95],
                [0.32, 0.74, 0.92, 0.95],
            ];
            let mut cursor_x = x0;
            for (idx, pass) in latest.gpu_passes.iter().enumerate() {
                let frac = (pass.duration_ms / 16.67).clamp(0.0, 1.0);
                let seg_w = (bar_w * frac).min((x0 + bar_w) - cursor_x).max(0.0);
                if seg_w > 0.5 {
                    ui.draw.push_rect(
                        [cursor_x, gpu_y, seg_w, bar_h],
                        pass_colors[idx % pass_colors.len()],
                        [0.0; 4],
                        0.0,
                        1.0,
                    );
                    cursor_x += seg_w;
                }
            }
        }

        // 3. VRAM utilization bar
        let vram_y = gpu_y + bar_h + bar_gap;
        if vram_y + bar_h <= status_y - 4.0 {
            ui.draw
                .push_rect([x0, vram_y, bar_w, bar_h], bg, border, 1.0, 2.0);
            let frac = (latest.vram.utilization_pct() / 100.0).clamp(0.0, 1.0);
            let fill_w = (bar_w * frac).max(0.0);
            if fill_w > 0.5 {
                let col = if frac > 0.85 {
                    [0.94, 0.28, 0.28, 0.95]
                } else {
                    [0.46, 0.62, 0.96, 0.95]
                };
                ui.draw
                    .push_rect([x0, vram_y, fill_w, bar_h], col, [0.0; 4], 0.0, 1.0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_dock_tab(
        &mut self,
        ui: &mut UiBuilder,
        bounds: Rect,
        x0: f32,
        content_y: f32,
        avail_w: f32,
        pad: f32,
        status_y: f32,
    ) {
        let mut bx = x0;
        for preset in DockWorkspacePreset::ALL {
            let short_label = match preset {
                DockWorkspacePreset::DefaultIde => "Default",
                DockWorkspacePreset::LevelDesign => "Level",
                DockWorkspacePreset::Cinematics => "Cinema",
                DockWorkspacePreset::WorldBuilding => "World",
                DockWorkspacePreset::PerformanceProfiling => "Profile",
            };
            let bw = 64.0;
            if bx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("vexp.dock.{short_label}");
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(bx, content_y, bw, 22.0),
                short_label,
                self.dock_layout.preset == preset,
            ) {
                self.dock_layout.set_preset(preset);
                self.status = format!("Dock preset -> {}", preset.label());
            }
            bx += bw + 4.0;
        }

        // Mini split-tree preview rectangles
        let preview_y = content_y + 28.0;
        let preview_h = (status_y - preview_y - 6.0).min(110.0);
        let preview_w = avail_w.min(260.0).min(bounds.right() - pad - x0);
        if preview_w >= 40.0 && preview_h >= 24.0 {
            let preview_bounds = Rect::new(x0, preview_y, preview_w, preview_h);
            ui.draw.push_rect(
                [
                    preview_bounds.x,
                    preview_bounds.y,
                    preview_bounds.w,
                    preview_bounds.h,
                ],
                [0.10, 0.12, 0.16, 0.95],
                ui.palette.border,
                1.0,
                3.0,
            );
            for (kind, pane_rect) in self.dock_layout.compute_pane_rects(preview_bounds) {
                let inset = 1.5;
                let rw = (pane_rect.w - 2.0 * inset).max(1.0);
                let rh = (pane_rect.h - 2.0 * inset).max(1.0);
                ui.draw.push_rect(
                    [pane_rect.x + inset, pane_rect.y + inset, rw, rh],
                    pane_preview_color(kind),
                    [0.08, 0.10, 0.14, 0.95],
                    1.0,
                    2.0,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_vault_tab(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        bounds: Rect,
        x0: f32,
        content_y: f32,
        pad: f32,
        status_y: f32,
    ) -> bool {
        let mut scene_changed = false;
        let total_meshes = ProceduralMeshKind::ALL.len();
        let mut bx = x0;

        let nav_w = 46.0;
        if bx + nav_w <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "vexp.vault.prev",
                Rect::new(bx, content_y, nav_w, 22.0),
                "Prev",
                false,
            )
        {
            self.selected_mesh_idx = (self.selected_mesh_idx + total_meshes - 1) % total_meshes;
            self.status = format!("Vault mesh -> {}", self.selected_mesh_kind().label());
        }
        bx += nav_w + 4.0;

        if bx + nav_w <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "vexp.vault.next",
                Rect::new(bx, content_y, nav_w, 22.0),
                "Next",
                false,
            )
        {
            self.selected_mesh_idx = (self.selected_mesh_idx + 1) % total_meshes;
            self.status = format!("Vault mesh -> {}", self.selected_mesh_kind().label());
        }
        bx += nav_w + 4.0;

        for (idx, kind) in ProceduralMeshKind::ALL.iter().enumerate() {
            let short = match kind {
                ProceduralMeshKind::RiggedMannequin => "Mannequin",
                ProceduralMeshKind::SciFiCrate => "Crate",
                ProceduralMeshKind::ExplosiveBarrel => "Barrel",
                ProceduralMeshKind::ClassicalPillar => "Pillar",
                ProceduralMeshKind::StoneArchway => "Arch",
                ProceduralMeshKind::SportsCarChassis => "Car",
                ProceduralMeshKind::PineTree => "Tree",
                ProceduralMeshKind::RockBoulder => "Rock",
                ProceduralMeshKind::StreetLamp => "Lamp",
                ProceduralMeshKind::ModularWall => "Wall",
            };
            let bw = 58.0;
            if bx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("vexp.vault.m{idx}");
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(bx, content_y, bw, 22.0),
                short,
                self.selected_mesh_idx % total_meshes == idx,
            ) {
                self.selected_mesh_idx = idx;
                self.status = format!("Vault mesh -> {}", kind.label());
            }
            bx += bw + 4.0;
        }

        let row2 = content_y + 28.0;
        if row2 + 22.0 <= status_y - 2.0 {
            let spawn_w = 128.0;
            if x0 + spawn_w <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "vexp.vault.spawn",
                    Rect::new(x0, row2, spawn_w, 22.0),
                    "Spawn Vault Mesh",
                    true,
                )
            {
                scene_changed |= self.spawn_selected_mesh(host);
            }
        }

        scene_changed
    }

    #[allow(clippy::too_many_arguments)]
    fn render_templates_tab(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        bounds: Rect,
        x0: f32,
        content_y: f32,
        pad: f32,
        status_y: f32,
    ) -> bool {
        let mut scene_changed = false;
        let total = GenreTemplateKind::ALL.len();
        let mut bx = x0;

        for (idx, kind) in GenreTemplateKind::ALL.iter().enumerate() {
            let short = match kind {
                GenreTemplateKind::FpsArena => "FPS Arena",
                GenreTemplateKind::ThirdPersonAction => "3P Action",
                GenreTemplateKind::OpenWorldVehicle => "Vehicle",
                GenreTemplateKind::VrShowcase => "VR Show",
                GenreTemplateKind::CinematicStudio => "Cinematic",
            };
            let bw = 74.0;
            if bx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("vexp.tmpl.t{idx}");
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(bx, content_y, bw, 22.0),
                short,
                self.selected_template_idx % total == idx,
            ) {
                self.selected_template_idx = idx;
                self.status = format!("Template selected -> {}", kind.label());
            }
            bx += bw + 4.0;
        }

        let row2 = content_y + 28.0;
        if row2 + 22.0 <= status_y - 2.0 {
            let load_w = 144.0;
            if x0 + load_w <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "vexp.tmpl.load",
                    Rect::new(x0, row2, load_w, 22.0),
                    "Load Genre Template",
                    true,
                )
            {
                scene_changed |= self.load_selected_template(host);
            }
        }

        scene_changed
    }

    #[allow(clippy::too_many_arguments)]
    fn render_export_tab(
        &mut self,
        ui: &mut UiBuilder,
        bounds: Rect,
        x0: f32,
        content_y: f32,
        pad: f32,
        status_y: f32,
    ) {
        let mut bx = x0;
        for target in ExportTargetPlatform::ALL {
            let short = match target {
                ExportTargetPlatform::WindowsX64 => "Win64",
                ExportTargetPlatform::LinuxX64 => "Linux",
                ExportTargetPlatform::MacOsArm64 => "macOS",
                ExportTargetPlatform::WebGpuWasm => "WebGPU",
                ExportTargetPlatform::AndroidArm64 => "Android",
                ExportTargetPlatform::IosArm64 => "iOS",
            };
            let bw = 62.0;
            if bx + bw > bounds.right() - pad {
                break;
            }
            let id = format!("vexp.exp.{}", target.id());
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(bx, content_y, bw, 22.0),
                short,
                self.selected_target == target,
            ) {
                self.selected_target = target;
                self.status = format!(
                    "Export target -> {} ({})",
                    target.display_name(),
                    target.gpu_api()
                );
            }
            bx += bw + 4.0;
        }

        let row2 = content_y + 28.0;
        if row2 + 22.0 <= status_y - 2.0 {
            let stage_w = 108.0;
            if x0 + stage_w <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "vexp.exp.stage",
                    Rect::new(x0, row2, stage_w, 22.0),
                    "Stage Export",
                    true,
                )
            {
                let _ = self.stage_selected_export();
            }
        }
    }
}

fn pane_preview_color(kind: DockPaneKind) -> [f32; 4] {
    match kind {
        DockPaneKind::Viewport => [0.22, 0.52, 0.88, 0.90],
        DockPaneKind::Outliner => [0.24, 0.68, 0.54, 0.90],
        DockPaneKind::Inspector => [0.76, 0.56, 0.24, 0.90],
        DockPaneKind::AssetBrowser => [0.56, 0.38, 0.82, 0.90],
        DockPaneKind::WorldVfx => [0.24, 0.72, 0.78, 0.90],
        DockPaneKind::PhysicsChars => [0.84, 0.36, 0.44, 0.90],
        DockPaneKind::CinemaAudio => [0.82, 0.46, 0.72, 0.90],
        DockPaneKind::VaultExport => [0.36, 0.78, 0.38, 0.90],
        DockPaneKind::Profiler => [0.92, 0.44, 0.24, 0.90],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_host::AppConfig;

    #[test]
    fn vault_export_panel_exercises_all_five_subtabs() {
        let mut panel = VaultExportPanel::default();
        assert_eq!(VaultExportSubTab::ALL.len(), 5);
        assert!(!panel.vault.materials.is_empty());

        let tmp = std::env::temp_dir().join("aether_vault_export_panel_test");
        let mut host = HostCore::open_offline_with_paths(
            AppConfig::default(),
            tmp.join("vault.json"),
            tmp.join("cache"),
        )
        .expect("offline host");

        // 1. Insights: capture frame + export trace
        let frames_before = panel.profiler.frames().len();
        panel.capture_frame(host.unified().scene.entities.len());
        assert_eq!(panel.profiler.frames().len(), frames_before + 1);
        let trace_path = panel.export_trace().expect("export trace json");
        assert!(trace_path.exists());

        // 2. Dock layout presets
        for preset in DockWorkspacePreset::ALL {
            panel.dock_layout.set_preset(preset);
            assert_eq!(panel.dock_layout.preset, preset);
            let rects = panel
                .dock_layout
                .compute_pane_rects(Rect::new(0.0, 0.0, 240.0, 100.0));
            assert!(!rects.is_empty());
        }

        // 3. Starter vault mesh spawning
        let entities_before_mesh = host.unified().scene.entities.len();
        panel.selected_mesh_idx = 3;
        assert!(panel.spawn_selected_mesh(&mut host));
        assert_eq!(host.unified().scene.entities.len(), entities_before_mesh + 1);

        // 4. Genre template loading
        let entities_before_tmpl = host.unified().scene.entities.len();
        panel.selected_template_idx = 1;
        assert!(panel.load_selected_template(&mut host));
        assert!(host.unified().scene.entities.len() > entities_before_tmpl);

        // 5. Cross-platform export staging
        panel.selected_target = ExportTargetPlatform::WebGpuWasm;
        let report = panel.stage_selected_export().expect("stage export");
        assert!(report.ok);
        assert!(!report.artifacts.is_empty());
        assert!(!panel.last_export_summary.is_empty());

        // Render every sub-tab at desktop (640x240), compact (180x110), and undersized bounds
        for tab in VaultExportSubTab::ALL {
            panel.sub_tab = tab;
            let mut ui = UiBuilder::new(1.0);
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 640.0, 240.0));
            let _ = panel.render_panel(&mut ui, &mut host, Rect::new(10.0, 10.0, 180.0, 110.0));
            assert!(!panel.render_panel(&mut ui, &mut host, Rect::new(0.0, 0.0, 100.0, 80.0)));
        }
    }
}
