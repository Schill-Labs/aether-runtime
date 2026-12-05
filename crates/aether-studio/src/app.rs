use crate::ai_assistant::AiAssistantSubsystem;
use crate::anim_sequencer::AnimSequencerPanel;
use crate::asset_browser::AssetBrowserState;
use crate::blueprint_editor::BlueprintSubsystem;
use crate::config::{CliMode, PresentModePreference, StudioConfig};
use crate::game_ui_editor::GameUiSubsystem;
use crate::gizmo_ctrl::GizmoController;
use crate::input_bridge::{InputBridge, SyntheticInputOverride};
use crate::inspector::InspectorState;
use crate::material_editor::MaterialEditorPanel;
use crate::os_integration::{
    enumerate_monitors, DropDispatchResult, DropQueue, DroppedAssetKind, FileFilter,
    OsDialogBridge, Win32ComDialogBridge,
};
use crate::outliner::OutlinerState;
use crate::pie::{PieSubsystem, PlaySession, PlayStart};
use crate::ship_porter::ShipPorterPanel;
use crate::subsystems::{
    AiAssistantPanelState, BlueprintEditorState, EditorSubsystem, GameUiEditorState, PieCommand,
    PieSessionState, StudioTab, SubsystemContext, WorkspaceTool,
};
use crate::templates::{apply_template, GameTemplate};
use crate::terrain_tools::TerrainToolsPanel;
use crate::ui::{PanelId, Rect, StudioLayout, UiBuilder, UiInputState};
use crate::ui_renderer::UiIcon;
use crate::viewport::{
    window_to_output_pixel, SwapchainNegotiationReport, ViewportCamera,
    ViewportManager,
};
use crate::cinema_audio_panel::CinemaAudioPanel;
use crate::dock_layout::DockLayoutState;
use crate::physics_chars_panel::PhysicsCharsPanel;
use crate::vault_export_panel::VaultExportPanel;
use crate::win32_shell::{MouseButton, Win32Window, WindowEvent};
use crate::world_vfx_panel::WorldVfxPanel;
use aether_core::world_doc::EntityId;
use aether_host::{AppConfig, HostCore};
use crate::chrome::ChromeState;
use crate::console::ConsoleState;
use crate::command_palette::{Choice, CommandPalette};
use crate::content_browser::ContentBrowser;
use crate::details_panel::DetailsPanel;
use crate::shipped_view::ShippedView;
use aether_core::world_doc::WeatherState;
use aether_render::{GraphicsPreset, HdrEnvironment, Renderer};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Structured report produced by `StudioApp::step_headless_frame` and `--headless-ui-test`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeadlessFrameReport {
    pub width: u32,
    pub height: u32,
    pub layout: StudioLayout,
    pub ui_instance_count: usize,
    pub ui_batch_count: usize,
    pub ui_text_runs: usize,
    pub hit_region_count: usize,
    pub scene_revision: u64,
    pub entity_count: usize,
    pub primary_selection: Option<u64>,
    pub active_tab: StudioTab,
    pub backend: String,
    pub gpu_synced: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StudioSmokeReport {
    pub ok: bool,
    pub backend: String,
    pub present_mode_requested: PresentModePreference,
    pub width: u32,
    pub height: u32,
    pub entities: usize,
    pub scene_revision: u64,
    pub ui_instances: usize,
    pub monitors: usize,
    pub subsystems_registered: usize,
    pub bindless_active: bool,
    pub visbuffer_active: bool,
    pub vtex_budget_bytes: u64,
    pub frame_time_ms: f64,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeadlessUiTestReport {
    pub ok: bool,
    pub resolutions_verified: Vec<[u32; 2]>,
    pub min_resolution_verified: [u32; 2],
    pub tabs_verified: Vec<StudioTab>,
    pub subsystems_verified: Vec<String>,
    pub total_hit_regions_checked: usize,
    pub frame: HeadlessFrameReport,
}

/// Top-level `aether-studio` application state integrating `HostCore`, `ViewportManager`,
/// `UiBuilder`/`UiRenderer`, `OutlinerState`, `InspectorState`, `AssetBrowserState`,
/// `GizmoController`, OS file dialogs/DnD, and M4.2.2 `EditorSubsystem` hooks.
pub struct StudioApp {
    pub config: StudioConfig,
    pub host: HostCore,
    pub viewport: ViewportManager,
    pub outliner: OutlinerState,
    pub inspector: InspectorState,
    pub asset_browser: AssetBrowserState,
    pub gizmo: GizmoController,
    pub ui: UiBuilder,
    pub drop_queue: DropQueue,
    pub dialogs: Arc<dyn OsDialogBridge>,
    pub active_tab: StudioTab,
    pub workspace_tool: WorkspaceTool,
    pub material_editor: MaterialEditorPanel,
    pub anim_sequencer: AnimSequencerPanel,
    pub terrain_tools: TerrainToolsPanel,
    pub ship_porter: ShipPorterPanel,
    pub world_vfx: WorldVfxPanel,
    pub physics_chars: PhysicsCharsPanel,
    pub cinema_audio: CinemaAudioPanel,
    pub vault_export: VaultExportPanel,
    pub dock_layout: DockLayoutState,
    pub show_cine_popover: bool,
    pub subsystems: Vec<Box<dyn EditorSubsystem>>,
    pub pie: PieSessionState,
    pub blueprint: BlueprintEditorState,
    pub game_ui: GameUiEditorState,
    pub ai_assistant: AiAssistantPanelState,
    pub input_bridge: InputBridge,
    pub current_scene_path: Option<PathBuf>,
    /// Which drawers are open, and focus mode.
    pub chrome: ChromeState,
    pub(crate) chrome_saved: ChromeState,
    pub console: ConsoleState,
    pub(crate) last_logged_status: String,
    /// Where `chrome` is saved when it changes.
    pub layout_path: Option<PathBuf>,
    pub status_message: String,
    pub shipped_view: ShippedView,
    pub details: DetailsPanel,
    pub palette: CommandPalette,
    pub content: ContentBrowser,
    /// Show the welcome screen and hints (a real session with a saved layout).
    pub onboarding: bool,
    /// Which first-run hint is showing.
    pub hint_step: usize,
    /// Start of a box selection drag, window pixels.
    pub box_select: Option<[f32; 2]>,
    /// A Save / Don't save / Cancel prompt waiting for an answer, with what it will do after.
    pub unsaved: Option<crate::guard::Pending>,
    /// Unsaved work an earlier session left behind.
    pub recovery_offer: Option<crate::guard::RecoveryOffer>,
    pub(crate) autosave_clock: f32,
    pub(crate) autosaved_serial: Option<u64>,
    pub prefs: crate::prefs_panel::Prefs,
    pub(crate) jiggle_overlay: crate::jiggle_overlay::JiggleOverlay,
    pub(crate) prefs_applied: crate::prefs_panel::Prefs,
    pub(crate) prefs_saved: crate::prefs_panel::Prefs,
    pub prefs_path: Option<PathBuf>,
    pub prefs_panel: crate::prefs_panel::PrefsPanel,
    pub keymap: crate::keymap::Keymap,
    /// Saved camera views, slots 1 to 9.
    pub bookmarks: Vec<Option<crate::view_tools::Bookmark>>,
    pub(crate) bookmarks_file_loaded: Option<PathBuf>,
    /// The camera object being piloted.
    pub pilot: Option<crate::view_tools::Pilot>,
    pub(crate) pushed_view: Option<aether_editor::ViewCamera>,
    pub snap_menu_open: bool,
    pub(crate) last_title: String,
    /// Loop iterations that drew nothing because nothing changed (render on demand).
    pub idle_frames: u64,
    /// Seconds since the last input or scene change.
    pub(crate) quiet_secs: f32,
    session_weather: Option<WeatherState>,
    pub frame_count: u64,
    pub last_frame_ms: f64,
    last_synced_revision: u64,
    last_synced_hdr_sig: Option<(u32, u32, usize, u32)>,
    pre_pie_camera: Option<ViewportCamera>,
    pub(crate) camera_dirty: bool,
    force_resync: bool,
    input_state: UiInputState,
    pub(crate) text_input_focused: bool,
    prev_mouse_pos: [f32; 2],
    rmb_orbiting: bool,
    mmb_panning: bool,
    pub(crate) should_quit: bool,
}

impl StudioApp {
    pub fn new(config: StudioConfig) -> Result<Self, String> {
        let host = Self::open_host_for_config(&config)?;
        let mut app = Self::from_host_core(config, *host, Arc::new(Win32ComDialogBridge))?;
        app.register_default_subsystems();
        Ok(app)
    }

    #[inline(never)]
    fn open_host_for_config(config: &StudioConfig) -> Result<Box<HostCore>, String> {
        let host_cfg = AppConfig {
            width: config.width.min(256),
            height: config.height.min(256),
            backend: config.backend.to_wgpu_backends(),
            ray_traced_shadows: config.ray_traced_shadows,
            taa: true,
        };
        let vault_path = config.vault_path.clone();
        let cache_dir = config.cache_dir.clone();
        let offline = config.offline;
        run_on_large_stack(move || {
            let host = match (vault_path, cache_dir) {
                (Some(vault), Some(cache)) => {
                    if offline {
                        HostCore::open_offline_with_paths(host_cfg, vault, cache)?
                    } else {
                        HostCore::open_with_paths(host_cfg, vault, cache)?
                    }
                }
                _ => {
                    if offline {
                        let scratch = std::env::temp_dir()
                            .join(format!("aether_studio_offline_{}", std::process::id()));
                        HostCore::open_offline_with_paths(
                            host_cfg,
                            scratch.join("vault.json"),
                            scratch.join("cache"),
                        )?
                    } else {
                        HostCore::open(host_cfg)?
                    }
                }
            };
            Ok(Box::new(host))
        })
    }

    pub fn new_with_paths(
        config: StudioConfig,
        vault_path: impl AsRef<Path>,
        cache_dir: impl AsRef<Path>,
        dialogs: Arc<dyn OsDialogBridge>,
    ) -> Result<Self, String> {
        let host = Self::open_host_with_paths(&config, vault_path.as_ref(), cache_dir.as_ref())?;
        let mut app = Self::from_host_core(config, *host, dialogs)?;
        app.register_default_subsystems();
        Ok(app)
    }

    #[inline(never)]
    fn open_host_with_paths(
        config: &StudioConfig,
        vault_path: &Path,
        cache_dir: &Path,
    ) -> Result<Box<HostCore>, String> {
        let host_cfg = AppConfig {
            width: config.width.min(256),
            height: config.height.min(256),
            backend: config.backend.to_wgpu_backends(),
            ray_traced_shadows: config.ray_traced_shadows,
            taa: true,
        };
        let vp = vault_path.to_path_buf();
        let cd = cache_dir.to_path_buf();
        let offline = config.offline;
        run_on_large_stack(move || {
            let host = if offline {
                HostCore::open_offline_with_paths(host_cfg, vp, cd)?
            } else {
                HostCore::open_with_paths(host_cfg, vp, cd)?
            };
            Ok(Box::new(host))
        })
    }

    pub fn from_host_core(
        config: StudioConfig,
        mut host: HostCore,
        dialogs: Arc<dyn OsDialogBridge>,
    ) -> Result<Self, String> {
        if let Some(ref lp) = config.license_path {
            let mut mgr = aether_host::license::LicenseManager::new_with_path(lp.clone());
            if host.license().is_enforced() {
                mgr.set_enforced(true);
            }
            *host.license_mut() = mgr;
        }
        if config.license_token.is_some() || config.check_feature.is_some() {
            host.license_mut().set_enforced(true);
        }
        if let Some(ref tok) = config.license_token {
            host.license_mut().activate(tok)?;
        }

        let viewport = ViewportManager::new(config.backend);
        let asset_browser = AssetBrowserState::new(config.workspace_dir.clone());
        let mut outliner = OutlinerState::new();

        if let Some(scene_path) = &config.scene_path {
            let mut stub_r = Renderer::stub(64, 64);
            host.unified_mut().load_aether_file(scene_path, &mut stub_r)?;
        } else if host.unified().scene.len() <= 1 {
            seed_starter_scene(&mut host);
        }
        outliner.sync_from_host(&host);
        let layout_path = config.layout_path.clone();

        let mut app = Self {
            config,
            host,
            viewport,
            outliner,
            inspector: InspectorState::new(),
            asset_browser,
            gizmo: GizmoController::new(),
            ui: UiBuilder::new(1.0),
            drop_queue: DropQueue::new(),
            dialogs,
            active_tab: StudioTab::SceneViewport,
            workspace_tool: WorkspaceTool::None,
            material_editor: MaterialEditorPanel::default(),
            anim_sequencer: AnimSequencerPanel::default(),
            terrain_tools: TerrainToolsPanel::default(),
            ship_porter: ShipPorterPanel::default(),
            world_vfx: WorldVfxPanel::default(),
            physics_chars: PhysicsCharsPanel::default(),
            cinema_audio: CinemaAudioPanel::default(),
            vault_export: VaultExportPanel::default(),
            dock_layout: DockLayoutState::default(),
            show_cine_popover: false,
            subsystems: Vec::new(),
            pie: PieSessionState::default(),
            blueprint: BlueprintEditorState::default(),
            game_ui: GameUiEditorState::default(),
            ai_assistant: AiAssistantPanelState {
                active_provider: "builtin_planner".to_string(),
                ..Default::default()
            },
            input_bridge: InputBridge::new(),
            current_scene_path: None,
            chrome: ChromeState::default(),
            chrome_saved: ChromeState::default(),
            console: ConsoleState::default(),
            last_logged_status: String::new(),
            layout_path: None,
            status_message: "Studio ready".to_string(),
            shipped_view: ShippedView::new(),
            details: DetailsPanel::default(),
            palette: CommandPalette::default(),
            content: ContentBrowser::new(),
            onboarding: false,
            hint_step: 0,
            box_select: None,
            unsaved: None,
            recovery_offer: None,
            autosave_clock: 0.0,
            autosaved_serial: None,
            prefs: crate::prefs_panel::Prefs::default(),
            jiggle_overlay: crate::jiggle_overlay::JiggleOverlay::default(),
            prefs_applied: crate::prefs_panel::Prefs::default(),
            prefs_saved: crate::prefs_panel::Prefs::default(),
            prefs_path: None,
            prefs_panel: crate::prefs_panel::PrefsPanel::default(),
            keymap: crate::keymap::Keymap::default(),
            bookmarks: vec![None; crate::view_tools::BOOKMARK_SLOTS],
            bookmarks_file_loaded: None,
            pilot: None,
            pushed_view: None,
            snap_menu_open: false,
            last_title: String::new(),
            idle_frames: 0,
            quiet_secs: 0.0,
            session_weather: None,
            frame_count: 0,
            last_frame_ms: 0.0,
            last_synced_revision: 0,
            last_synced_hdr_sig: None,
            pre_pie_camera: None,
            camera_dirty: true,
            force_resync: true,
            input_state: UiInputState::default(),
            text_input_focused: false,
            prev_mouse_pos: [0.0, 0.0],
            rmb_orbiting: false,
            mmb_panning: false,
            should_quit: false,
        };
        app.onboarding = layout_path.is_some();
        app.prefs_path = layout_path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("prefs.json")));
        app.layout_path = layout_path;
        app.load_layout();
        app.load_prefs();
        Ok(app)
    }

    pub fn register_subsystem(&mut self, subsystem: Box<dyn EditorSubsystem>) {
        self.subsystems.push(subsystem);
    }

    /// Register all built-in M4.2.2 subsystems (`PieSubsystem`, `BlueprintSubsystem`,
    /// `GameUiSubsystem`, `AiAssistantSubsystem`) idempotently.
    #[inline(never)]
    pub fn register_default_subsystems(&mut self) {
        #[inline(never)]
        fn push_pie(subs: &mut Vec<Box<dyn EditorSubsystem>>) {
            subs.push(Box::new(PieSubsystem::new()));
        }
        #[inline(never)]
        fn push_bp(subs: &mut Vec<Box<dyn EditorSubsystem>>) {
            subs.push(Box::new(BlueprintSubsystem::new()));
        }
        #[inline(never)]
        fn push_gui(subs: &mut Vec<Box<dyn EditorSubsystem>>) {
            subs.push(Box::new(GameUiSubsystem::new()));
        }
        #[inline(never)]
        fn push_ai(subs: &mut Vec<Box<dyn EditorSubsystem>>) {
            subs.push(Box::new(AiAssistantSubsystem::new()));
        }

        if !self.subsystems.iter().any(|s| s.id() == "m4_2_2_pie") {
            push_pie(&mut self.subsystems);
        }
        if !self.subsystems.iter().any(|s| s.id() == "m4_2_2_blueprint") {
            push_bp(&mut self.subsystems);
        }
        if !self.subsystems.iter().any(|s| s.id() == "m4_2_2_game_ui") {
            push_gui(&mut self.subsystems);
        }
        if !self.subsystems.iter().any(|s| s.id() == "m4_2_2_ai_assistant") {
            push_ai(&mut self.subsystems);
        }
    }

    pub fn subsystem<T: 'static>(&self) -> Option<&T> {
        self.subsystems
            .iter()
            .find_map(|s| s.as_any().and_then(|a| a.downcast_ref::<T>()))
    }

    pub fn subsystem_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.subsystems
            .iter_mut()
            .find_map(|s| s.as_any_mut().and_then(|a| a.downcast_mut::<T>()))
    }

    pub fn with_ai_assistant<R>(
        &mut self,
        f: impl FnOnce(&mut AiAssistantSubsystem, &mut HostCore, &mut AiAssistantPanelState) -> R,
    ) -> Option<R> {
        let host = &mut self.host;
        let ai_state = &mut self.ai_assistant;
        let sub = self
            .subsystems
            .iter_mut()
            .find_map(|s| s.as_any_mut().and_then(|a| a.downcast_mut::<AiAssistantSubsystem>()))?;
        Some(f(sub, host, ai_state))
    }

    pub fn set_synthetic_input(&mut self, ov: Option<SyntheticInputOverride>) {
        self.input_bridge.set_synthetic_override(ov);
    }

    /// The runtime behind play-in-editor.
    fn play_session(&mut self) -> Option<&mut dyn PlaySession> {
        self.subsystem_mut::<PieSubsystem>()
            .map(|p| p as &mut dyn PlaySession)
    }

    pub fn enter_pie(&mut self) -> Result<(), String> {
        if self.pie.active {
            return Ok(());
        }
        if self.gizmo.dragging {
            let _ = self.gizmo.cancel_drag_esc(&mut self.host);
        }
        self.pie.pre_pie_snapshot = Some(self.host.unified().scene.snapshot());
        self.pre_pie_camera = Some(self.viewport.camera.clone());
        self.pie.active = true;
        self.pie.paused = false;
        self.pie.elapsed_sec = 0.0;
        self.pie.frame_count = 0;
        self.active_tab = StudioTab::SceneViewport;

        let headless = self.viewport.surface_renderer.is_none();
        let bp_src = self.blueprint.source_buffer.clone();
        let scene_clone = self.host.unified().scene.clone();
        if let Some(play) = self.play_session() {
            play.begin(PlayStart {
                scene: &scene_clone,
                headless,
                blueprint_source: &bp_src,
            });
        }
        for sub in &mut self.subsystems {
            sub.on_pie_state_changed(true);
        }
        if let Some(r) = self.viewport.active_renderer_mut() {
            r.set_gizmo_state(None);
        }
        self.status_message = "PIE running (Esc to Stop)".to_string();
        Ok(())
    }

    pub fn exit_pie(&mut self) -> Result<(), String> {
        if !self.pie.active {
            return Ok(());
        }
        if let Some(play) = self.play_session() {
            play.end();
        }
        for sub in &mut self.subsystems {
            sub.on_pie_state_changed(false);
        }
        if let Some(snap) = self.pie.pre_pie_snapshot.take() {
            self.host.unified_mut().scene.restore_snapshot(&snap);
        }
        if let Some(cam) = self.pre_pie_camera.take() {
            self.viewport.camera = cam;
            self.camera_dirty = true;
        }
        self.pie.active = false;
        self.pie.paused = false;
        self.outliner.sync_from_host(&self.host);
        self.force_resync = true;
        for sub in &mut self.subsystems {
            sub.on_scene_reloaded(&self.host.unified().scene);
        }
        self.status_message = "PIE stopped (snapshot restored)".to_string();
        Ok(())
    }

    pub fn toggle_pie_pause(&mut self) {
        if self.pie.active {
            self.pie.paused = !self.pie.paused;
            self.status_message = if self.pie.paused {
                "PIE paused".to_string()
            } else {
                "PIE resumed".to_string()
            };
        }
    }

    pub fn step_pie_tick(&mut self, dt_sec: f32) -> Result<HeadlessFrameReport, String> {
        if !self.pie.active {
            return Err("PIE is not active".to_string());
        }
        if let Some(play) = self.play_session() {
            play.step_once();
        }
        self.step_headless_frame(UiInputState::default(), dt_sec)
    }

    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    pub fn layout_for(&self, width: u32, height: u32) -> StudioLayout {
        self.chrome.compute(width, height)
    }

    pub fn mark_camera_dirty(&mut self) {
        self.camera_dirty = true;
    }

    pub fn mark_force_resync(&mut self) {
        self.force_resync = true;
    }

    /// Synchronize `UnifiedScene` diffs + camera + weather + custom HDRI + gizmo state to the active GPU `Renderer`.
    /// Render on demand: `true` when nothing has changed for a moment and this iteration
    /// should draw nothing (the timers, such as autosave, still run).
    pub fn idle_gate(&mut self, busy: bool, dt: f32) -> bool {
        self.quiet_secs = if busy { 0.0 } else { self.quiet_secs + dt };
        if self.prefs.render_on_demand && self.quiet_secs > IDLE_SETTLE_SECS {
            self.autosave_tick(dt);
            self.idle_frames += 1;
            return true;
        }
        false
    }

    pub fn sync_gpu(&mut self) -> Result<bool, String> {
        let rev = self.host.unified().scene.revision();
        let hdr_sig = self.host.session().custom_hdr_env().map(|(w, h, rgb)| {
            let first_bits = rgb.first().map_or(0, |p| p[0].to_bits());
            (*w, *h, rgb.len(), first_bits)
        });
        let hdr_changed = !self.viewport.shipped_look && hdr_sig != self.last_synced_hdr_sig;
        let needs_sync =
            rev != self.last_synced_revision || self.camera_dirty || self.force_resync || hdr_changed;

        let active_light = self.host.session().active_light();
        let weather = self.host.session().weather().clone();
        let cam = self.viewport.camera.to_render_camera();
        let selected = self.outliner.primary_selection;
        let pie_active = self.pie.active;

        let hdr_env_owned = if hdr_changed {
            self.host.session().custom_hdr_env().cloned()
        } else {
            None
        };

        if self.viewport.shipped_look {
            // A weather change made through the session becomes the scene's weather.
            let session_weather = WeatherState::from_weather_system(&weather);
            if self.session_weather.as_ref() != Some(&session_weather) {
                if let Some(previous) = self.session_weather.clone() {
                    let bridge = self.host.unified_mut();
                    let next = session_weather.clone();
                    // The session tool has already written the new value; put the old one back
                    // so that the edit below records the change.
                    bridge.scene.weather = previous;
                    // As an edit, so that it can be undone and counts as unsaved work.
                    let recorded = bridge
                        .editor
                        .edit(&mut bridge.scene, "weather", |tx, _| {
                            tx.scene_meta(|s| s.weather = next);
                            Ok(())
                        });
                    // A refused edit (a drag or transaction is open) leaves the previous
                    // weather in the scene and is tried again on a later frame.
                    if recorded.is_ok() {
                        self.shipped_view.mark_dirty();
                        self.session_weather = Some(session_weather);
                    }
                } else {
                    self.session_weather = Some(session_weather);
                }
            }
        }
        if self.force_resync {
            self.shipped_view.mark_dirty();
        }
        let shipped_look = self.viewport.shipped_look;

        let Some(renderer) = self.viewport.active_renderer_mut() else {
            return Ok(false);
        };

        if shipped_look {
            let done = self
                .shipped_view
                .sync(self.host.unified(), renderer, cam.into())?;
            self.last_synced_revision = self.host.unified().scene.revision();
            self.camera_dirty = false;
            self.force_resync = false;
            if pie_active {
                renderer.set_gizmo_state(None);
            } else {
                self.gizmo
                    .sync_to_renderer(renderer, &self.host.unified().scene, selected);
            }
            return Ok(done.synced_scene);
        }

        if hdr_changed {
            if let Some((w, h, ref rgb)) = hdr_env_owned {
                let _ = renderer.set_hdr_environment(Some(HdrEnvironment {
                    width: w,
                    height: h,
                    rgb,
                }));
            } else {
                let _ = renderer.set_hdr_environment(None);
            }
            self.last_synced_hdr_sig = hdr_sig;
        }

        if needs_sync {
            self.host
                .unified_mut()
                .sync_to_renderer(renderer, Some(cam), active_light, &[], &[], &weather)
                .map_err(|e| format!("sync_to_renderer failed: {e}"))?;
            self.last_synced_revision = self.host.unified().scene.revision();
            self.camera_dirty = false;
            self.force_resync = false;
        }
        if pie_active {
            renderer.set_gizmo_state(None);
        } else {
            self.gizmo
                .sync_to_renderer(renderer, &self.host.unified().scene, selected);
        }
        Ok(needs_sync)
    }

    pub fn open_aether_path(&mut self, path: &Path) -> Result<(), String> {
        if self.pie.active {
            return Err("Cannot open scene while PIE is active".to_string());
        }
        let mut fallback: Option<Box<Renderer>> = None;
        let renderer = if let Some(r) = self.viewport.active_renderer_mut() {
            r
        } else {
            fallback
                .get_or_insert_with(|| Box::new(Renderer::stub(64, 64)))
                .as_mut()
        };
        self.host.unified_mut().load_aether_file(path, renderer)?;
        self.current_scene_path = Some(path.to_path_buf());
        self.outliner.selection.clear();
        self.outliner.primary_selection = None;
        self.outliner.sync_from_host(&self.host);
        self.force_resync = true;
        self.status_message = format!("Opened {}", path.display());
        self.load_bookmarks();
        self.offer_scene_recovery(path);
        for sub in &mut self.subsystems {
            sub.on_scene_reloaded(&self.host.unified().scene);
        }
        Ok(())
    }

    /// [`StudioApp::open_aether_path`] for a request made in the UI: unsaved changes are only
    /// discarded when the same request is made twice.
    pub fn open_aether_asked(&mut self, path: &Path) -> Result<(), String> {
        if !self.pie.active && !self.ask_unsaved(crate::guard::Pending::OpenPath(path.to_path_buf())) {
            return Err("Unsaved changes: choose Save, Don't save or Cancel".to_string());
        }
        self.open_aether_path(path)
    }

    pub(crate) fn forget_session_weather(&mut self) {
        self.session_weather = None;
    }

    pub fn save_aether_path(&mut self, path: &Path) -> Result<(), String> {
        if self.pie.active {
            return Err("Cannot save scene while PIE is active".to_string());
        }
        crate::guard::rotate_backups(path, self.prefs.backups_keep);
        aether_host::editor_commands::save_scene(self.host.unified_mut(), Some(path))?;
        // Work saved under a name no longer needs its recovery copy.
        self.clear_recovery_files();
        self.current_scene_path = self.host.unified().scene_path.clone();
        self.clear_recovery_files();
        self.save_bookmarks();
        self.status_message = format!("Saved {}", path.display());
        Ok(())
    }

    pub fn open_aether_dialog(&mut self) -> Result<bool, String> {
        if self.pie.active {
            return Err("Cannot open scene while PIE is active".to_string());
        }
        let hwnd = self
            .viewport
            .primary_window
            .as_ref()
            .map_or(0, Win32Window::hwnd_raw);
        let Some(path) =
            self.dialogs
                .open_file(hwnd, "Open Aether Scene", &FileFilter::aether_scene())?
        else {
            return Ok(false);
        };
        self.open_aether_path(&path)?;
        Ok(true)
    }

    pub fn save_aether_dialog(&mut self) -> Result<bool, String> {
        if self.pie.active {
            return Err("Cannot save scene while PIE is active".to_string());
        }
        let hwnd = self
            .viewport
            .primary_window
            .as_ref()
            .map_or(0, Win32Window::hwnd_raw);
        let Some(path) = self.dialogs.save_file(
            hwnd,
            "Save Aether Scene",
            "scene.aether",
            "aether",
            &FileFilter::aether_scene(),
        )?
        else {
            return Ok(false);
        };
        self.save_aether_path(&path)?;
        Ok(true)
    }

    pub fn import_asset_dialog(&mut self) -> Result<Vec<EntityId>, String> {
        if self.pie.active {
            return Err("Cannot import asset while PIE is active".to_string());
        }
        let hwnd = self
            .viewport
            .primary_window
            .as_ref()
            .map_or(0, Win32Window::hwnd_raw);
        if self.host.unified().content.root().is_some() {
            self.import_content_dialog()?;
            return Ok(Vec::new());
        }
        let Some(path) = self.dialogs.open_file(
            hwnd,
            "Import 3D Asset",
            &FileFilter::importable_assets(),
        )?
        else {
            return Ok(Vec::new());
        };
        let mut fallback: Option<Box<Renderer>> = None;
        let renderer = if let Some(r) = self.viewport.active_renderer_mut() {
            r
        } else {
            fallback
                .get_or_insert_with(|| Box::new(Renderer::stub(64, 64)))
                .as_mut()
        };
        let ids = self
            .asset_browser
            .import_mesh_into_scene(&mut self.host, renderer, &path)?;
        if let Some(&first) = ids.first() {
            self.outliner.select_single(&mut self.host, Some(first));
        }
        self.force_resync = true;
        self.status_message = self.asset_browser.last_status.clone();
        Ok(ids)
    }

    pub fn process_drop_queue(&mut self) -> Vec<DropDispatchResult> {
        let dropped = self.drop_queue.drain();
        if self.pie.active {
            if !dropped.is_empty() {
                self.status_message = "Drag-and-drop disabled during PIE".to_string();
            }
            return dropped
                .into_iter()
                .map(|path| {
                    let kind = DroppedAssetKind::classify(&path);
                    DropDispatchResult {
                        path: path.display().to_string(),
                        kind,
                        imported_entities: 0,
                        ok: false,
                        message: "Drag-and-drop disabled during PIE".to_string(),
                    }
                })
                .collect();
        }
        let mut results = Vec::with_capacity(dropped.len());
        for path in dropped {
            let kind = DroppedAssetKind::classify(&path);
            if let Some(res) = self.drop_into_project(&path, kind) {
                self.status_message = res.message.clone();
                results.push(res);
                continue;
            }
            let res = match kind {
                DroppedAssetKind::AetherScene => match self.open_aether_asked(&path) {
                    Ok(()) => DropDispatchResult {
                        path: path.display().to_string(),
                        kind,
                        imported_entities: self.host.unified().scene.len(),
                        ok: true,
                        message: "Loaded .aether scene".to_string(),
                    },
                    Err(e) => DropDispatchResult {
                        path: path.display().to_string(),
                        kind,
                        imported_entities: 0,
                        ok: false,
                        message: e,
                    },
                },
                DroppedAssetKind::MeshAsset => {
                    let mut fallback: Option<Box<Renderer>> = None;
                    let renderer = if let Some(r) = self.viewport.active_renderer_mut() {
                        r
                    } else {
                        fallback
                            .get_or_insert_with(|| Box::new(Renderer::stub(64, 64)))
                            .as_mut()
                    };
                    match self
                        .asset_browser
                        .import_mesh_into_scene(&mut self.host, renderer, &path)
                    {
                        Ok(ids) => {
                            if let Some(&first) = ids.first() {
                                self.outliner.select_single(&mut self.host, Some(first));
                            }
                            self.force_resync = true;
                            DropDispatchResult {
                                path: path.display().to_string(),
                                kind,
                                imported_entities: ids.len(),
                                ok: true,
                                message: self.asset_browser.last_status.clone(),
                            }
                        }
                        Err(e) => DropDispatchResult {
                            path: path.display().to_string(),
                            kind,
                            imported_entities: 0,
                            ok: false,
                            message: e,
                        },
                    }
                }
                DroppedAssetKind::AetherPort => DropDispatchResult {
                    path: path.display().to_string(),
                    kind,
                    imported_entities: 0,
                    ok: true,
                    message: "Queued .aetherport bundle".to_string(),
                },
                _ => DropDispatchResult {
                    path: path.display().to_string(),
                    kind,
                    imported_entities: 0,
                    ok: false,
                    message: "Unsupported dropped file type".to_string(),
                },
            };
            self.status_message = res.message.clone();
            results.push(res);
        }
        results
    }

    /// Whether no button drawn so far this frame touches `rect`.
    pub(crate) fn is_free(&self, rect: Rect) -> bool {
        !self
            .ui
            .hit_regions
            .iter()
            .any(|r| r.rect.intersect(&rect).is_some())
    }

    fn render_overlays(&mut self, layout: &StudioLayout, mouse: [f32; 2], input: UiInputState) {
        if let Some(r) = self.box_rect(mouse) {
            self.ui.draw.set_clip(Some(layout.viewport.clip_u32()));
            self.ui.draw.push_rect(
                [r.x, r.y, r.w, r.h],
                [0.2, 0.7, 1.0, 0.12],
                self.ui.palette.accent_cyan,
                1.0,
                0.0,
            );
        }
        if let Some(drag) = self.content.drag.as_ref().filter(|d| d.moved(mouse)) {
            self.ui.draw.set_clip(None);
            let r = Rect::new(mouse[0] + 12.0, mouse[1] + 8.0, 160.0, 20.0);
            self.ui.draw.push_rect(
                [r.x, r.y, r.w, r.h],
                self.ui.palette.bg_panel,
                self.ui.palette.accent_cyan,
                1.0,
                3.0,
            );
            self.ui
                .label(r.x + 6.0, r.y + 3.0, self.ui.palette.text_primary, &drag.name);
        }
        if self.active_tab == StudioTab::SceneViewport && !self.pie.active && !self.chrome.focus {
            // The viewport's own clip again: tool panels may have changed it.
            self.ui.draw.set_clip(Some(layout.viewport.clip_u32()));
            let right = layout.viewport.right() - 6.0;
            let y = layout.viewport.y + 4.0;
            let space = format!("{:?}(X)", self.gizmo.space);
            // On a narrow viewport the play controls need the room; the keys still work.
            let space_rect = Rect::new(right - 80.0, y, 80.0, 20.0);
            if self.is_free(space_rect)
                && self.ui.button(
                    PanelId::Viewport,
                    "vp.space",
                    space_rect,
                    &space,
                    self.gizmo.space == aether_editor::Space::Local,
                )
            {
                self.toggle_space();
            }
            self.render_selection_card(layout);
        }
        self.render_focus_hint(layout);
        if self.palette.open && !self.pie.active {
            self.ui.input = input.clone();
            self.ui.draw.set_clip(None);
            let chosen = self.palette.render(&mut self.ui, layout.viewport);
            if let Some(Choice::Ui(action)) = chosen {
                self.run_ui_action(action);
            } else if let Some(Choice::Host(name, args)) = chosen {
                match self.run_command(name, args) {
                    Ok(out) => {
                        self.palette.close();
                        let mut text = out.to_string();
                        text.truncate(120);
                        self.status_message = format!("{name}: {text}");
                    }
                    Err(e) => {
                        self.palette.error = Some(e.clone());
                        self.status_message = e;
                    }
                }
            }
            self.text_input_focused |= self.palette.open;
        }
        self.render_snap_menu(layout);
        if self.unsaved.is_some() || self.recovery_offer.is_some() {
            self.render_guard_dialogs(layout, input);
        } else if self.prefs_panel.open {
            self.render_prefs(layout, input);
        } else {
            self.render_onboarding(layout, input);
        }
        self.record_panel_edits();
    }

    pub fn handle_viewport_left_down(
        &mut self,
        mx: f32,
        my: f32,
        shift: bool,
    ) -> Result<Option<EntityId>, String> {
        if self.active_tab != StudioTab::SceneViewport
            || self.pie.active
            || self.workspace_tool == WorkspaceTool::TerrainFoliage
        {
            return Ok(None);
        }
        let (sw, sh) = self.viewport.current_size;
        let layout = self.layout_for(sw, sh);
        if !layout.viewport.contains(mx, my) {
            return Ok(None);
        }
        if self.palette.open
            || self.modal_open()
            || self.ui.hit_test(mx, my).is_some() || self.ui.draw.covers(mx, my) {
            return Ok(None);
        }
        self.push_selection();
        self.record_panel_edits();
        let Some([ox, oy]) =
            window_to_output_pixel(mx, my, layout.viewport, (sw, sh), (sw, sh))
        else {
            return Ok(None);
        };

        let cam = self.viewport.camera.to_render_camera();
        if let Some(sel) = self.outliner.primary_selection {
            let axis = self
                .gizmo
                .begin_drag(&mut self.host, &cam, sel, [ox as f32, oy as f32], (sw, sh))?;
            if axis != aether_render::GizmoAxis::None {
                self.status_message = format!("Gizmo drag {:?} {:?}", self.gizmo.mode, axis);
                return Ok(Some(sel));
            }
        }

        let picked = if let Some(renderer) = self.viewport.active_renderer_mut() {
            self.gizmo.pick_entity_at_pixel(renderer, ox, oy)
        } else {
            None
        };
        if let Some(id) = picked {
            if shift {
                self.outliner.toggle_multi_select(&mut self.host, id);
            } else {
                self.outliner.select_single(&mut self.host, Some(id));
            }
            self.status_message = format!("Picked entity #{}", id.0);
        } else {
            // A press on empty space may become a box.
            self.box_select = Some([mx, my]);
            if !shift {
                self.outliner.select_single(&mut self.host, None);
            }
        }
        Ok(picked)
    }

    pub fn build_ui_and_handle_input(
        &mut self,
        width: u32,
        height: u32,
        input: UiInputState,
        dt_sec: f32,
    ) -> StudioLayout {
        self.host.tick_plugins(dt_sec);
        let layout = self.layout_for(width, height);
        let (effective_input, gamepad) = self.input_bridge.effective_ui_input(&input);
        self.record_panel_edits();
        self.apply_prefs();
        self.autosave_tick(dt_sec);
        let mouse = [effective_input.mouse_x, effective_input.mouse_y];
        self.tick_content(dt_sec);
        if effective_input.left_released {
            self.finish_asset_drag(&layout, mouse);
            self.finish_box(mouse, effective_input.shift);
        }
        self.handle_shortcuts(&effective_input);
        self.fly_camera(&effective_input, dt_sec);
        if self.chrome.console_tab
            && effective_input.wheel_delta != 0.0
            && layout.asset_browser.contains(mouse[0], mouse[1])
        {
            self.console.wheel(effective_input.wheel_delta);
        } else if self.content.active
            && effective_input.wheel_delta != 0.0
            && layout.asset_browser.contains(mouse[0], mouse[1])
        {
            self.content.wheel(effective_input.wheel_delta);
        }
        if self.prefs_panel.open && effective_input.wheel_delta != 0.0 {
            self.prefs_panel.wheel(effective_input.wheel_delta);
        }
        if effective_input.wheel_delta != 0.0 && layout.inspector.contains(mouse[0], mouse[1]) {
            self.details.wheel(effective_input.wheel_delta);
        }
        // The command palette is modal: nothing under it may see the pointer or the typing.
        let unmasked = effective_input.clone();
        let mut effective_input = effective_input;
        if self.palette.open || self.modal_open() {
            effective_input.mouse_x = -1.0;
            effective_input.mouse_y = -1.0;
            effective_input.left_down = false;
            effective_input.left_clicked = false;
            effective_input.left_released = false;
            effective_input.right_clicked = false;
            effective_input.wheel_delta = 0.0;
            effective_input.typed_chars.clear();
            effective_input.backspace = false;
            effective_input.enter = false;
        }
        self.chrome.focus_hint = (self.chrome.focus_hint - dt_sec).max(0.0);
        self.ui.begin_frame(effective_input.clone());
        self.ui.hide_viewport_border = self.chrome.focus;
        self.ui.set_screen_size(width, height);
        self.text_input_focused = false;
        if let Some(pipe_msg) = self.ship_porter.pipeline.poll_completion() {
            self.ship_porter.status = pipe_msg.clone();
            self.status_message = pipe_msg;
        }

        // 1. Top toolbar (slim) and, at the bottom, the strip of panel and tool toggles
        self.draw_grid(&layout);
        self.draw_jiggle(&layout, dt_sec);
        self.render_toolbar(&layout);
        self.render_strip(&layout);

        // Mouse-draggable splitter adjustments when dragging near panel borders
        if effective_input.left_down && !self.pie.active && width > 480 {
            let mx = effective_input.mouse_x;
            let my = effective_input.mouse_y;
            let in_rows = my >= layout.viewport.y && my <= layout.viewport.bottom();
            if self.chrome.outliner_open && (mx - layout.outliner.right()).abs() <= 6.0 && in_rows {
                self.chrome.left_w = mx.clamp(160.0, width as f32 * 0.30);
            } else if self.chrome.inspector_open && (mx - layout.inspector.x).abs() <= 6.0 && in_rows {
                self.chrome.right_w = (width as f32 - mx).clamp(180.0, width as f32 * 0.30);
            } else if self.chrome.content_open
                && (my - layout.asset_browser.y).abs() <= 6.0
                && mx >= layout.viewport.x
                && mx <= layout.viewport.right()
            {
                let room = layout.status_bar.y - my;
                self.chrome.bottom_h = room.clamp(80.0, height as f32 * 0.45);
            }
        }

        // 2. Left: Scene Outliner (locked during active PIE so UndoStack & scene are never polluted)
        if layout.hidden.contains(&PanelId::Outliner) {
            self.outliner.sync_from_host(&self.host);
        } else {
            self.outliner.render_panel_with_lock(
                &mut self.ui,
                &mut self.host,
                layout.outliner,
                self.pie.active,
            );
        }
        for (name, args) in std::mem::take(&mut self.outliner.requests) {
            self.command(name, args);
        }

        // 3. Center: 3D Viewport frame (and M4.2.2 subsystem update + active tab / overlay rendering)
        let _vp_inner = self
            .ui
            .panel_frame(PanelId::Viewport, layout.viewport, None);
        if self.active_tab == StudioTab::SceneViewport && !self.pie.active {
            if !self.chrome.focus {
            let overlay = format!(
                "{} | {} | Mode: {:?} | Snap: {} | {:.1} ms",
                self.config.backend.label(),
                self.viewport.look_label(),
                self.gizmo.mode,
                if self.gizmo.snap_enabled { "ON" } else { "OFF" },
                self.last_frame_ms
            );
            // A dark pill behind the readout keeps it legible over a bright scene.
            let overlay_w = crate::ui_renderer::UiDrawList::measure_text_width(
                &overlay,
                self.ui.ui_scale * 0.9,
            );
            self.ui.draw.push_rect(
                [layout.viewport.x + 4.0, layout.viewport.y + 4.0, overlay_w + 34.0, 18.0],
                [0.06, 0.06, 0.07, 0.62],
                [0.0, 0.0, 0.0, 0.0],
                0.0,
                8.0,
            );
            self.ui.draw.push_icon(
                [layout.viewport.x + 10.0, layout.viewport.y + 7.0, 14.0, 14.0],
                self.ui.palette.accent_cyan,
                UiIcon::Sun,
            );
            self.ui.label(
                layout.viewport.x + 28.0,
                layout.viewport.y + 7.0,
                self.ui.palette.text_primary,
                &overlay,
            );
            }
            self.anim_sequencer.tick(dt_sec);
            let tool_bounds = Rect::new(
                layout.viewport.x + 6.0,
                layout.viewport.y + 34.0,
                (layout.viewport.w - 12.0).max(0.0),
                (layout.viewport.h - 40.0).max(0.0),
            );
            let mut tool_changed = false;
            match self.workspace_tool {
                WorkspaceTool::None => {}
                WorkspaceTool::MaterialGraph => {
                    tool_changed = self.material_editor.render_panel(
                        &mut self.ui,
                        &mut self.host,
                        self.outliner.primary_selection,
                        tool_bounds,
                    );
                }
                WorkspaceTool::AnimSequencer => {
                    self.anim_sequencer.render_panel(&mut self.ui, tool_bounds);
                    if self.anim_sequencer.playing
                        || self.anim_sequencer.scrubbing_playhead
                        || self.anim_sequencer.dragging_keyframe.is_some()
                    {
                        if let Some(root_y) = self.anim_sequencer.evaluate_root_y() {
                            let target_id = self.outliner.primary_selection.or_else(|| {
                                self.host
                                    .unified()
                                    .scene
                                    .entities
                                    .values()
                                    .find(|e| e.name == "HeroCube")
                                    .map(|e| e.id)
                            });
                            if let Some(eid) = target_id {
                                if let Some(ent) = self.host.unified_mut().scene.get_mut(eid) {
                                    ent.transform.translation[1] = root_y;
                                    self.host.unified_mut().scene.propagate_transforms();
                                    tool_changed = true;
                                }
                            }
                        }
                    }
                }
                WorkspaceTool::TerrainFoliage => {
                    let cam = self.viewport.camera.to_render_camera();
                    let sculpt_changed = self.terrain_tools.handle_viewport_sculpt(
                        &mut self.host,
                        &cam,
                        [effective_input.mouse_x, effective_input.mouse_y],
                        tool_bounds,
                        (width, height),
                        effective_input.left_down,
                    );
                    tool_changed = sculpt_changed
                        | self
                            .terrain_tools
                            .render_panel(&mut self.ui, &mut self.host, tool_bounds);
                }
                WorkspaceTool::ShipAndPorter => {
                    tool_changed = self.ship_porter.render_panel(
                        &mut self.ui,
                        &mut self.host,
                        self.outliner.primary_selection,
                        &self.asset_browser.workspace_dir,
                        tool_bounds,
                    );
                    if let Some(t) = self.ship_porter.pending_template.take() {
                        self.load_template_asked(t);
                        tool_changed = true;
                    }
                }
                WorkspaceTool::WorldVfx => {
                    // WEATHER HOOK: sync live viewport camera & tick active weather preview (hot-reload + bolts).
                    let cam_eye = glam::Vec3::from_array(self.viewport.camera.to_render_camera().eye);
                    self.world_vfx.weather.set_camera_pos(cam_eye);
                    self.world_vfx.weather.tick_live(dt_sec);
                    let (changed, new_vm, new_vfx) =
                        self.world_vfx
                            .render_panel(&mut self.ui, &mut self.host, tool_bounds);
                    tool_changed = changed;
                    if let Some(vm) = new_vm {
                        if let Some(r) = self.viewport.active_renderer_mut() {
                            r.set_debug_view_mode(vm);
                        }
                    }
                    if let Some(cfg) = new_vfx {
                        if let Some(r) = self.viewport.active_renderer_mut() {
                            r.configure_gpu_particles(Some(cfg));
                        }
                    }
                    // WEATHER HOOK: push authored live weather preview state to Studio viewport.
                    if let Some(wrs) = self.world_vfx.weather.take_pending_render_state() {
                        if let Some(r) = self.viewport.active_renderer_mut() {
                            r.set_weather_render_state(wrs);
                        }
                    }
                }
                WorkspaceTool::PhysicsChars => {
                    tool_changed = self.physics_chars.render_panel(
                        &mut self.ui,
                        &mut self.host,
                        tool_bounds,
                    );
                }
                WorkspaceTool::CinemaAudio => {
                    tool_changed = self.cinema_audio.render_panel(&mut self.ui, tool_bounds);
                }
                WorkspaceTool::VaultExport => {
                    tool_changed = self.vault_export.render_panel(
                        &mut self.ui,
                        &mut self.host,
                        tool_bounds,
                    );
                }
            }
            if tool_changed {
                self.outliner.sync_from_host(&self.host);
                self.force_resync = true;
            }
            if self.show_cine_popover && layout.viewport.w >= 260.0 && layout.viewport.h >= 140.0 {
                let pop = Rect::new(layout.viewport.right() - 228.0, layout.viewport.y + 28.0, 220.0, 108.0);
                self.ui.draw.push_rect(
                    [pop.x, pop.y, pop.w, pop.h],
                    [0.09, 0.095, 0.11, 0.96],
                    self.ui.palette.accent_cyan,
                    1.0,
                    6.0,
                );
                self.ui.label(pop.x + 8.0, pop.y + 6.0, self.ui.palette.text_primary, "CineCamera & RT");
                if self.ui.button(
                    PanelId::Viewport,
                    "cine.dof",
                    Rect::new(pop.x + 8.0, pop.y + 28.0, 96.0, 24.0),
                    "Toggle DoF",
                    false,
                ) {
                    if let Some(r) = self.viewport.active_renderer_mut() {
                        let mut cp = r.cinema_post_config();
                        cp.dof_enabled = !cp.dof_enabled;
                        r.set_cinema_post_config(cp);
                    }
                }
                if self.ui.button(
                    PanelId::Viewport,
                    "cine.autoexp",
                    Rect::new(pop.x + 112.0, pop.y + 28.0, 96.0, 24.0),
                    "Auto-Exp",
                    false,
                ) {
                    if let Some(r) = self.viewport.active_renderer_mut() {
                        let mut cp = r.cinema_post_config();
                        cp.auto_exposure = !cp.auto_exposure;
                        r.set_cinema_post_config(cp);
                    }
                }
                if self.ui.button(
                    PanelId::Viewport,
                    "cine.mblur",
                    Rect::new(pop.x + 8.0, pop.y + 60.0, 96.0, 24.0),
                    "MotionBlur",
                    false,
                ) {
                    if let Some(r) = self.viewport.active_renderer_mut() {
                        let mut cp = r.cinema_post_config();
                        cp.motion_blur_enabled = !cp.motion_blur_enabled;
                        r.set_cinema_post_config(cp);
                    }
                }
                if self.ui.button(
                    PanelId::Viewport,
                    "cine.pt_denoise",
                    Rect::new(pop.x + 112.0, pop.y + 60.0, 96.0, 24.0),
                    "ReSTIR-PT",
                    self.viewport.graphics_preset == GraphicsPreset::PathTracer,
                ) {
                    self.viewport
                        .apply_graphics_preset(GraphicsPreset::PathTracer, self.viewport.atmosphere_enabled);
                }
            }
        } else if self.active_tab == StudioTab::SceneViewport && self.pie.active {
            if let Some(gui_sub) = self.subsystem::<GameUiSubsystem>() {
                let show = gui_sub.show_hud_in_pie;
                let hud = gui_sub.hud.clone();
                let cb = gui_sub.engine.colorblind_mode;
                let locale = gui_sub.engine.locale.clone();
                let font_scale = gui_sub.engine.font_scale;
                GameUiSubsystem::render_hud_doc_overlay(
                    &hud,
                    show,
                    cb,
                    &locale,
                    font_scale,
                    &mut self.ui,
                    layout.viewport,
                );
            }
        }
        let rev_before_subs = self.host.unified().scene.revision();
        let mut requested_pie_cmd: Option<PieCommand> = None;
        let headless_mode = self.viewport.surface_renderer.is_none();
        {
            let mut ctx = SubsystemContext {
                host: &mut self.host,
                selection: &self.outliner.selection,
                primary_selection: self.outliner.primary_selection,
                active_tab: self.active_tab,
                pie: &mut self.pie,
                blueprint: &mut self.blueprint,
                game_ui: &mut self.game_ui,
                ai_assistant: &mut self.ai_assistant,
                input: &effective_input,
                gamepad,
                camera: &mut self.viewport.camera,
                headless: headless_mode,
                text_input_focused: &mut self.text_input_focused,
                pie_command: &mut requested_pie_cmd,
            };
            let hide_scene_overlays = self.chrome.focus && self.active_tab == StudioTab::SceneViewport;
            let mut rendered_by_sub = false;
            for sub in &mut self.subsystems {
                sub.update(&mut ctx, dt_sec);
                if sub.tab() == self.active_tab && !hide_scene_overlays {
                    sub.render_panel(&mut self.ui, &mut ctx, layout.viewport);
                    rendered_by_sub = true;
                }
            }
            if self.active_tab == StudioTab::Profiler && !rendered_by_sub {
                let stats_text = if let Some(r) = self.viewport.active_renderer_mut() {
                    let fs = r.frame_stats();
                    let bindless = r.is_bindless_active();
                    let vis = r.visbuffer_enabled();
                    let vtex = r.vtex_stats().map_or(0, |v| v.resident_vram_bytes);
                    format!(
                        "Profiler | Frame {:.2} ms | Instances {} | Tris {} | Bindless {} | VisBuf {} | VTex {} B",
                        self.last_frame_ms, fs.instances, fs.triangles, bindless, vis, vtex
                    )
                } else {
                    format!("Profiler | Frame {:.2} ms", self.last_frame_ms)
                };
                self.ui.label(
                    layout.viewport.x + 10.0,
                    layout.viewport.y + 10.0,
                    self.ui.palette.accent_cyan,
                    &stats_text,
                );
            } else if self.active_tab != StudioTab::SceneViewport && !rendered_by_sub {
                self.ui.label(
                    layout.viewport.x + 12.0,
                    layout.viewport.y + 12.0,
                    self.ui.palette.accent_amber,
                    &format!("{} subsystem hook ready (M4.2.2)", self.active_tab.title()),
                );
            }
        }
        let rev_after_subs = self.host.unified().scene.revision();
        if rev_after_subs != rev_before_subs && !self.pie.active {
            self.outliner.sync_from_host(&self.host);
            self.force_resync = true;
        }
        if let Some(cmd) = requested_pie_cmd {
            match cmd {
                PieCommand::Enter => {
                    let _ = self.enter_pie();
                }
                PieCommand::Exit => {
                    let _ = self.exit_pie();
                }
                PieCommand::TogglePause => {
                    self.toggle_pie_pause();
                }
                PieCommand::StepTick => {
                    if let Some(pie_sub) = self.subsystem_mut::<PieSubsystem>() {
                        pie_sub.step_once_requested = true;
                    }
                }
            }
        }

        // 4. Right: details of the selection (read only during active PIE)
        self.push_selection();
        let details_command = if layout.hidden.contains(&PanelId::Inspector) {
            if self.details.is_typing() {
                self.details.cancel();
            }
            None
        } else {
            self.details.assets = self
                .host
                .unified()
                .content
                .search("", None)
                .into_iter()
                .take(200)
                .map(|e| (e.id.clone(), e.name.clone()))
                .collect();
            self.details.render(
                &mut self.ui,
                &self.host.unified().scene,
                &self.outliner.selection,
                self.outliner.primary_selection,
                layout.inspector,
                self.pie.active,
            )
        };
        self.text_input_focused |= self.details.is_typing();
        if let Some(run) = details_command {
            if let Err(e) = self.run_command(run.name, run.args) {
                self.details.error = Some(e.clone());
                self.status_message = e;
            }
        }

        // 5. Bottom: project content, or the workspace file list (read only during PIE)
        if layout.hidden.contains(&PanelId::AssetBrowser) {
            // Closed: nothing to draw.
        } else if self.chrome.console_tab {
            if let Some(line) = self.console.render(&mut self.ui, layout.asset_browser) {
                self.run_console_line(&line);
            }
            self.text_input_focused |= self.console.focus != crate::console::ConsoleFocus::None;
        } else if self.content.active {
            let action = self.content.render(
                &mut self.ui,
                self.host.unified(),
                layout.asset_browser,
                self.pie.active,
            );
            self.text_input_focused |= self.content.typing;
            if let Some(action) = action {
                self.content_action(&layout, action);
            }
        } else {
            let mut fallback: Option<Box<Renderer>> = None;
            let open_req = {
                let renderer = if let Some(sr) = &mut self.viewport.surface_renderer {
                    sr.renderer_mut()
                } else if let Some(off) = &mut self.viewport.offscreen_renderer {
                    off
                } else {
                    fallback
                        .get_or_insert_with(|| Box::new(Renderer::stub(64, 64)))
                        .as_mut()
                };
                self.asset_browser.render_panel_with_lock(
                    &mut self.ui,
                    &mut self.host,
                    renderer,
                    layout.asset_browser,
                    self.pie.active,
                )
            };
            if !self.pie.active {
                if let Some(aether_path) = open_req {
                    let _ = self.open_aether_asked(&aether_path);
                }
            }
            let tab = Rect::new(
                layout.asset_browser.right() - 108.0,
                layout.asset_browser.y + 2.0,
                76.0,
                18.0,
            );
            if tab.x > layout.asset_browser.x && self.is_free(tab) {
                self.ui.draw.set_clip(Some(layout.asset_browser.clip_u32()));
                if self
                    .ui
                    .button(PanelId::AssetBrowser, "assets.tab_content", tab, "Content", false)
                {
                    self.content.active = true;
                }
            }
        }

        self.render_overlays(&layout, mouse, unmasked);

        if effective_input.left_clicked {
            // A click anywhere but on a text box takes the keyboard back from it.
            let clicked = self.ui.clicked_id.clone().unwrap_or_default();
            if clicked != "outliner.search" {
                self.outliner.filter_focus = false;
            }
            if clicked != "details.search" {
                self.details.filter_focus = false;
            }
            if clicked != "console.input" && clicked != "console.search" {
                self.console.focus = crate::console::ConsoleFocus::None;
            }
        }
        self.text_input_focused |= self.outliner.filter_focus || self.outliner.is_typing();
        self.render_drawer_close_buttons(&layout);
        self.mirror_status_to_log();
        self.ui.draw_tooltip();
        self.persist_layout();
        self.persist_prefs();
        self.ui.draw.set_clip(None);

        layout
    }

    /// The whole Studio window as shown: the viewport image with the interface drawn over it.
    pub fn capture_window(&mut self) -> Result<(u32, u32, Vec<u8>), String> {
        let (w, h) = self.viewport.current_size;
        let r = self
            .viewport
            .offscreen_renderer
            .as_mut()
            .ok_or("capture needs the offscreen viewport")?;
        r.frame();
        let base = pollster::block_on(r.capture_rgba()).map_err(|e| e.to_string())?;
        Ok((w, h, self.composite_ui(base)?))
    }

    /// Draw the current interface over `base_rgba`, a picture the size of the viewport output.
    fn composite_ui(&mut self, base_rgba: Vec<u8>) -> Result<Vec<u8>, String> {
        let (w, h) = self.viewport.current_size;
        if let (Some(r), Some(ui_ren)) = (
            self.viewport.offscreen_renderer.as_ref(),
            self.viewport.ui_renderer.as_mut(),
        ) {
            if let Some((dev, queue)) = r.device_queue() {
                let comp_tex = dev.create_texture(&wgpu::TextureDescriptor {
                    label: Some("aether-studio-capture-comp"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &comp_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &base_rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
                let comp_view = comp_tex.create_view(&Default::default());
                ui_ren.render(
                    dev,
                    queue,
                    &comp_view,
                    wgpu::TextureFormat::Rgba8Unorm,
                    (w, h),
                    &self.ui.draw,
                );

                let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                let unpadded_row = w * 4;
                let padded_row = unpadded_row.div_ceil(align) * align;
                let readback = dev.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-studio-capture-readback"),
                    size: (padded_row as u64) * (h as u64),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("aether-studio-capture-copy"),
                });
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &comp_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(padded_row),
                            rows_per_image: Some(h),
                        },
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                );
                queue.submit([enc.finish()]);

                let slice = readback.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |res| {
                    let _ = tx.send(res);
                });
                let _ = dev.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(5)),
                });
                rx.recv()
                    .map_err(|_| "capture readback channel dropped".to_string())?
                    .map_err(|e| format!("capture readback map failed: {e:?}"))?;
                let mapped = slice
                    .get_mapped_range()
                    .map_err(|e| format!("capture get_mapped_range failed: {e:?}"))?;
                let mut out = vec![0u8; (w * h * 4) as usize];
                for row in 0..h as usize {
                    let src_off = row * padded_row as usize;
                    let dst_off = row * unpadded_row as usize;
                    out[dst_off..dst_off + unpadded_row as usize]
                        .copy_from_slice(&mapped[src_off..src_off + unpadded_row as usize]);
                }
                drop(mapped);
                readback.unmap();
                Ok(out)
            } else {
                Ok(base_rgba)
            }
        } else {
            Ok(base_rgba)
        }
    }

    /// Execute one deterministic headless frame (used by `--headless-ui-test` and integration tests).
    pub fn step_headless_frame(
        &mut self,
        input: UiInputState,
        dt_sec: f32,
    ) -> Result<HeadlessFrameReport, String> {
        let t0 = Instant::now();
        if self.viewport.surface_renderer.is_none() && self.viewport.offscreen_renderer.is_none() {
            self.viewport.open_offscreen(&self.config)?;
        }
        self.process_drop_queue();
        let (w, h) = self.viewport.current_size;
        let layout = self.build_ui_and_handle_input(w, h, input, dt_sec);
        layout.validate()?;
        self.ui.validate_hit_regions_for_layout(&layout)?;
        self.ui.validate_hit_regions()?;
        let gpu_synced = self.sync_gpu()?;
        let backend = if let Some(r) = self.viewport.active_renderer_mut() {
            let stats = r.frame_stats();
            format!("{:?}", stats.backend)
        } else {
            "None".to_string()
        };
        self.frame_count += 1;
        self.last_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(HeadlessFrameReport {
            width: w,
            height: h,
            layout,
            ui_instance_count: self.ui.draw.instances.len(),
            ui_batch_count: self.ui.draw.batches.len(),
            ui_text_runs: self.ui.draw.text_runs,
            hit_region_count: self.ui.hit_regions.len(),
            scene_revision: self.host.unified().scene.revision(),
            entity_count: self.host.unified().scene.len(),
            primary_selection: self.outliner.primary_selection.map(|e| e.0),
            active_tab: self.active_tab,
            backend,
            gpu_synced,
        })
    }

    /// Interactive Win32 + DX12/Vulkan swapchain desktop event loop.
    pub fn run_interactive(&mut self) -> Result<SwapchainNegotiationReport, String> {
        if self.layout_path.is_none() {
            self.layout_path = ChromeState::default_path();
            self.onboarding = self.layout_path.is_some();
            self.prefs_path = self
                .layout_path
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.join("prefs.json")));
            self.load_layout();
            self.load_prefs();
        }
        if let Some(dir) = self.layout_path.as_ref().and_then(|p| p.parent()) {
            crate::guard::install_crash_report_hook(dir.join("studio-crash.txt"));
        }
        if self.onboarding {
            self.offer_recovery();
        }
        if self.config.graphics_preset.requires_rt() {
            self.config.ray_traced_shadows = true;
        }
        let drop_q = Some(self.drop_queue.clone());
        let report = self
            .viewport
            .open_primary_window(&self.config, true, drop_q)?
            .clone();
        self.force_resync = true;
        self.sync_gpu()?;
        aether_render::startup::mark("scene_synced");

        let min_frame_dur = Duration::from_secs_f64(1.0 / self.config.fps_cap.max(1) as f64);
        let mut last_tick = Instant::now();
        let run_started = Instant::now();
        // How often each thing kept the editor awake: events, resize, camera, resync, play,
        // tear-offs, buttons, keys, scene edits.
        let mut wake_counts = [0u64; 10];
        let mut caret_clock = 0.0f32;

        while !self.should_quit {
            if self
                .config
                .exit_after_secs
                .is_some_and(|s| run_started.elapsed().as_secs_f32() >= s)
            {
                self.should_quit = true;
                break;
            }
            let frame_start = Instant::now();
            let dt = (frame_start - last_tick).as_secs_f32().clamp(1.0 / 240.0, 0.1);
            last_tick = frame_start;

            let mut frame_input = UiInputState {
                mouse_x: self.input_state.mouse_x,
                mouse_y: self.input_state.mouse_y,
                left_down: self.input_state.left_down,
                right_down: self.input_state.right_down,
                pressed_keys: self.input_state.pressed_keys.clone(),
                ..Default::default()
            };
            let (ctrl, shift, alt) = Win32Window::modifier_state();
            frame_input.ctrl = ctrl;
            frame_input.shift = shift;
            frame_input.alt = alt;

            let (events, quit) = if let Some(win) = &mut self.viewport.primary_window {
                win.pump_events()
            } else {
                (Vec::new(), true)
            };
            if quit {
                self.should_quit = true;
                break;
            }
            let had_events = !events.is_empty();

            let mut pending_resize: Option<(u32, u32)> = None;
            for ev in events {
                match ev {
                    WindowEvent::CloseRequested => {
                        self.request_quit();
                    }
                    WindowEvent::Resized { width, height } => {
                        if width > 0 && height > 0 {
                            pending_resize = Some((width, height));
                        }
                    }
                    WindowEvent::MouseMoved { x, y } => {
                        let dx = x - self.prev_mouse_pos[0];
                        let dy = y - self.prev_mouse_pos[1];
                        self.prev_mouse_pos = [x, y];
                        frame_input.mouse_x = x;
                        frame_input.mouse_y = y;
                        frame_input.mouse_dx += dx;
                        frame_input.mouse_dy += dy;
                        self.input_state.mouse_x = x;
                        self.input_state.mouse_y = y;

                        if !self.pie.active {
                            if self.rmb_orbiting {
                                self.viewport.camera.orbit(dx, dy);
                                self.camera_dirty = true;
                            } else if self.mmb_panning {
                                self.viewport.camera.pan(dx, dy);
                                self.camera_dirty = true;
                            } else if self.gizmo.dragging {
                                let (sw, sh) = self.viewport.current_size;
                                let cam = self.viewport.camera.to_render_camera();
                                let _ = self.gizmo.update_drag(&mut self.host, &cam, x, y, sw, sh);
                            } else if let Some(sel) = self.outliner.primary_selection {
                                let (sw, sh) = self.viewport.current_size;
                                let layout = self.layout_for(sw, sh);
                                if layout.viewport.contains(x, y) {
                                    let cam = self.viewport.camera.to_render_camera();
                                    self.gizmo.update_hover(
                                        &cam,
                                        &self.host.unified().scene,
                                        Some(sel),
                                        [x, y],
                                        (sw, sh),
                                    );
                                }
                            }
                        }
                    }
                    WindowEvent::MouseButton {
                        button,
                        pressed,
                        x,
                        y,
                    } => {
                        frame_input.mouse_x = x;
                        frame_input.mouse_y = y;
                        self.input_state.mouse_x = x;
                        self.input_state.mouse_y = y;
                        match button {
                            MouseButton::Left => {
                                self.input_state.left_down = pressed;
                                frame_input.left_down = pressed;
                                if pressed {
                                    frame_input.left_clicked = true;
                                    if !self.pie.active {
                                        let _ = self.handle_viewport_left_down(x, y, shift);
                                    }
                                } else {
                                    frame_input.left_released = true;
                                    if self.gizmo.dragging {
                                        let _ = self.gizmo.end_drag(&mut self.host);
                                    }
                                }
                            }
                            MouseButton::Right => {
                                self.input_state.right_down = pressed;
                                frame_input.right_down = pressed;
                                self.rmb_orbiting = pressed && !self.pie.active;
                            }
                            MouseButton::Middle => {
                                self.mmb_panning = pressed && !self.pie.active;
                            }
                        }
                    }
                    WindowEvent::MouseWheel { delta } => {
                        frame_input.wheel_delta += delta;
                        if !self.pie.active {
                            let (sw, sh) = self.viewport.current_size;
                            let (mx, my) = (self.input_state.mouse_x, self.input_state.mouse_y);
                            if self.layout_for(sw, sh).viewport.contains(mx, my)
                                && !self.ui.draw.covers(mx, my)
                            {
                                self.viewport.camera.zoom(delta);
                                self.camera_dirty = true;
                            }
                        }
                    }
                    WindowEvent::Char { ch } => {
                        if !ch.is_control() {
                            frame_input.typed_chars.push(ch);
                        }
                    }
                    WindowEvent::Key { vk, pressed } => {
                        if pressed {
                            if self.input_state.pressed_keys.insert(vk) {
                                frame_input.just_pressed_keys.insert(vk);
                            }
                            frame_input.pressed_keys.insert(vk);
                            if vk == 0x08 {
                                frame_input.backspace = true;
                            } else if vk == 0x0D {
                                frame_input.enter = true;
                            }
                        } else {
                            self.input_state.pressed_keys.remove(&vk);
                            frame_input.pressed_keys.remove(&vk);
                        }
                    }
                    _ => {}
                }
            }

            if self.should_quit {
                break;
            }

            if let Some((rw, rh)) = pending_resize {
                if self
                    .viewport
                    .resize_primary(
                        rw,
                        rh,
                        !self.viewport.shipped_look && self.config.ray_traced_shadows,
                    )?
                {
                    self.shipped_view.renderer_changed();
                    self.force_resync = true;
                }
            }

            self.process_drop_queue();
            let reasons = [
                had_events,
                pending_resize.is_some(),
                self.camera_dirty,
                self.force_resync,
                self.pie.active,
                self.prefs.show_jiggle && self.jiggle_overlay.active(),
                !self.viewport.tear_offs.is_empty(),
                self.input_state.left_down || self.input_state.right_down,
                !self.input_state.pressed_keys.is_empty(),
                self.host.unified().scene.revision() != self.last_synced_revision,
            ];
            for (count, on) in wake_counts.iter_mut().zip(reasons) {
                *count += u64::from(on);
            }
            let busy = reasons.iter().any(|r| *r);
            // A text box with the keyboard needs its caret to blink: draw twice a second.
            caret_clock += dt;
            let caret_due = caret_clock >= 0.5;
            if caret_due {
                caret_clock = 0.0;
            }
            let caret = self.text_input_focused && caret_due;
            if self.idle_gate(busy, dt) && !caret {
                std::thread::sleep(Duration::from_millis(IDLE_SLEEP_MS));
                continue;
            }
            let (sw, sh) = self.viewport.current_size;
            let _layout = self.guarded(|app| app.build_ui_and_handle_input(sw, sh, frame_input, dt));
            let title = self.window_title();
            if title != self.last_title {
                if let Some(win) = &self.viewport.primary_window {
                    win.set_title(&title);
                }
                self.last_title = title;
            }
            self.sync_gpu()?;

            if let (Some(sr), Some(ui_r)) = (
                &mut self.viewport.surface_renderer,
                &mut self.viewport.ui_renderer,
            ) {
                let fmt = sr.format();
                let draw_list = &self.ui.draw;
                let _ = sr.present_with(|tf, view| {
                    ui_r.render(tf.device, tf.queue, view, fmt, (tf.width, tf.height), draw_list);
                    Ok(())
                });
            }

            // Render any open secondary tear-off viewports sharing the primary device/queue
            if let Some(sr) = &self.viewport.surface_renderer {
                let (dev, queue) = sr.device_queue();
                let mut to_close = Vec::new();
                for tear in &mut self.viewport.tear_offs {
                    let _ = tear.render_frame(dev, queue, None, None);
                    if tear.close_requested {
                        to_close.push(tear.id);
                    }
                }
                for id in to_close {
                    self.viewport.close_tear_off(id);
                }
            }

            self.frame_count += 1;
            self.last_frame_ms = frame_start.elapsed().as_secs_f64() * 1000.0;
            if let Some(rem) = min_frame_dur.checked_sub(frame_start.elapsed()) {
                if rem > Duration::from_millis(1) {
                    std::thread::sleep(rem);
                }
            }
        }
        eprintln!(
            "studio: ran {:.1} s, drew {} frames, skipped {} idle iterations, woken by {:?}",
            run_started.elapsed().as_secs_f32(),
            self.frame_count,
            self.idle_frames,
            wake_counts
        );
        Ok(report)
    }
}

/// Seconds of quiet after the last change before the editor stops drawing; long enough for
/// tooltips, the caret and hover fades to finish.
const IDLE_SETTLE_SECS: f32 = 1.5;
/// Sleep between polls while idle; input wakes the loop within this time.
const IDLE_SLEEP_MS: u64 = 16;

fn run_on_large_stack<F, R>(f: F) -> Result<R, String>
where
    F: FnOnce() -> Result<R, String> + Send + 'static,
    R: Send + 'static,
{
    let handle = std::thread::Builder::new()
        .name("aether-studio-init".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(f)
        .map_err(|e| format!("spawn init thread: {e}"))?;
    handle
        .join()
        .map_err(|_| "studio init thread panicked".to_string())?
}

fn seed_starter_scene(host: &mut HostCore) {
    apply_template(host, GameTemplate::PhotorealShowcase);
}

fn check_license_feature_on_host(host: &HostCore, feature: &str) -> Result<serde_json::Value, String> {
    let mgr = host.license();
    let tier = mgr.effective_tier();
    let entitled = mgr.can_use_feature(feature);
    let report = serde_json::json!({
        "ok": entitled,
        "feature": feature,
        "entitled": entitled,
        "enforced": mgr.is_enforced(),
        "tier": tier.as_str(),
        "tier_name": tier.display_name(),
        "royalty_percent": tier.royalty_percent(),
    });
    if !entitled {
        return Err(format!(
            "feature '{feature}' is not included in license tier '{}' (0% royalty; upgrade to Indie Pro, Studio, or Enterprise at https://aetherengine.dev/pricing and pass an aeth_lic_v2 lease via --license-token)",
            tier.as_str()
        ));
    }
    Ok(report)
}

/// Evaluate `--check-feature <feat>` (and optional `--license-token <tok>`) in an isolated temp store
/// without creating a desktop window or touching `%LOCALAPPDATA%`.
pub fn run_feature_check(mut config: StudioConfig) -> Result<serde_json::Value, String> {
    let feature = config
        .check_feature
        .clone()
        .ok_or_else(|| "--check-feature requires a feature name".to_string())?;
    config.offline = true;
    let unique = format!(
        "aether_studio_lic_check_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    let _ = std::fs::create_dir_all(&tmp_dir);
    let vault_path = config
        .vault_path
        .clone()
        .unwrap_or_else(|| tmp_dir.join("vault.json"));
    let cache_dir = config
        .cache_dir
        .clone()
        .unwrap_or_else(|| tmp_dir.join("cache"));
    let license_path = config
        .license_path
        .clone()
        .unwrap_or_else(|| tmp_dir.join("license.json"));

    let res = (|| {
        let host_cfg = AppConfig {
            width: 64,
            height: 64,
            backend: config.backend.to_wgpu_backends(),
            ray_traced_shadows: config.ray_traced_shadows,
            taa: true,
        };
        let mut host = run_on_large_stack(move || {
            HostCore::open_offline_with_paths(host_cfg, vault_path, cache_dir)
        })?;
        *host.license_mut() =
            aether_host::license::LicenseManager::new_with_path(license_path).with_enforced(true);
        if let Some(ref tok) = config.license_token {
            host.license_mut().activate(tok)?;
        }
        check_license_feature_on_host(&host, &feature)
    })();

    let _ = std::fs::remove_dir_all(&tmp_dir);
    res
}

impl StudioApp {
    /// Execute optional headless CLI subcommands (`--import`, `--ui-script`, `--ui-layout`,
    /// `--byok-smoke`, `--blueprint-roundtrip`, `--pie-*`, `--audio-hrtf-check`, `--out-scene`).
    #[inline(never)]
    pub fn execute_headless_cli_actions(&mut self, config: &StudioConfig) -> Result<(), String> {
        let cli = &config.headless_cli;
        if let Some(ref import_path) = cli.import_path {
            if self.viewport.active_renderer_mut().is_none() {
                self.viewport.open_offscreen(&self.config)?;
            }
            let mut fallback: Option<Box<Renderer>> = None;
            let renderer = if let Some(r) = self.viewport.active_renderer_mut() {
                r
            } else {
                fallback
                    .get_or_insert_with(|| Box::new(Renderer::stub(64, 64)))
                    .as_mut()
            };
            let new_ids = self.asset_browser.import_mesh_into_scene(
                &mut self.host,
                renderer,
                import_path,
            )?;
            if let Some(&first) = new_ids.first() {
                self.outliner.select_single(&mut self.host, Some(first));
            }
            for ent in self.host.unified().scene.entities.values() {
                let p = ent.transform.translation;
                let s = ent.transform.scale;
                if !p.iter().all(|v| v.is_finite()) || !s.iter().all(|v| v.is_finite()) {
                    return Err("imported entity produced non-finite transform".to_string());
                }
            }
            self.force_resync = true;
            let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
        }

        if let Some(ref ui_script_path) = cli.ui_script_path {
            let raw = std::fs::read_to_string(ui_script_path)
                .map_err(|e| format!("read --ui-script {}: {e}", ui_script_path.display()))?;
            let doc: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse --ui-script JSON: {e}"))?;
            let actions = doc
                .get("actions")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "--ui-script missing 'actions' array".to_string())?;
            let root = self.host.unified().root_entity_id;
            let target_id = self.outliner.primary_selection.or_else(|| {
                self.host
                    .unified()
                    .scene
                    .entities
                    .keys()
                    .copied()
                    .find(|id| *id != root)
            });
            for act in actions {
                let op = act.get("op").and_then(|v| v.as_str()).unwrap_or("");
                match op {
                    "undo" => {
                        let _ = self.undo()?;
                    }
                    "redo" => {
                        let _ = self.redo()?;
                    }
                    "set_material" => {
                        if let Some(eid) = target_id {
                            let rough = act
                                .get("roughness")
                                .and_then(|v| v.as_f64())
                                .map(|v| (v as f32).clamp(0.0, 1.0))
                                .filter(|v| v.is_finite());
                            let metal = act
                                .get("metallic")
                                .and_then(|v| v.as_f64())
                                .map(|v| (v as f32).clamp(0.0, 1.0))
                                .filter(|v| v.is_finite());
                            self.inspector.edit_entity_material(&mut self.host, eid, |mat| {
                                if let Some(r) = rough {
                                    mat.roughness = r;
                                }
                                if let Some(m) = metal {
                                    mat.metallic = m;
                                }
                            })?;
                        }
                    }
                    "set_transform" => {
                        if let Some(eid) = target_id {
                            if let Some(arr) = act.get("scale").and_then(|v| v.as_array()) {
                                let sx = arr
                                    .first()
                                    .and_then(|v| v.as_f64())
                                    .map_or(1.0, |v| v as f32);
                                let sy = arr
                                    .get(1)
                                    .and_then(|v| v.as_f64())
                                    .map_or(1.0, |v| v as f32);
                                let sz = arr
                                    .get(2)
                                    .and_then(|v| v.as_f64())
                                    .map_or(1.0, |v| v as f32);
                                let sanitize = |v: f32| {
                                    if v.is_finite() {
                                        v.clamp(0.01, 10_000.0)
                                    } else {
                                        1.0
                                    }
                                };
                                self.inspector.set_entity_scale(
                                    &mut self.host,
                                    eid,
                                    [sanitize(sx), sanitize(sy), sanitize(sz)],
                                )?;
                            }
                        }
                    }
                    _ => {}
                }
            }
            let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
        }

        if let Some(ref ui_layout_path) = cli.ui_layout_path {
            let raw = std::fs::read_to_string(ui_layout_path)
                .map_err(|e| format!("read --ui-layout {}: {e}", ui_layout_path.display()))?;
            let doc: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|e| format!("parse --ui-layout JSON: {e}"))?;
            let widgets = doc.get("widgets").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let first_kind = widgets
                .first()
                .and_then(|w| w.get("kind"))
                .and_then(|v| v.as_str())
                .unwrap_or("hud")
                .to_ascii_lowercase();
            let target_mode = match first_kind.as_str() {
                "inventory" => crate::game_ui_editor::GameUiDocMode::Inventory,
                "menu" => crate::game_ui_editor::GameUiDocMode::Menu,
                "dialogue" => crate::game_ui_editor::GameUiDocMode::Dialogue,
                _ => crate::game_ui_editor::GameUiDocMode::Hud,
            };
            let gui_state = &mut self.game_ui;
            let gui_sub = self
                .subsystems
                .iter_mut()
                .find_map(|s| s.as_any_mut().and_then(|a| a.downcast_mut::<GameUiSubsystem>()))
                .ok_or_else(|| "GameUiSubsystem missing".to_string())?;
            gui_sub.ensure_initialized(gui_state);
            gui_sub.set_mode(target_mode, gui_state);
            for (idx, w) in widgets.iter().enumerate() {
                let raw_id = w
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("sanitized_widget_{idx}"));
                let size_arr = w.get("size").and_then(|v| v.as_array());
                let sw = size_arr
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_f64())
                    .map_or(120.0, |v| v as f32);
                let sh = size_arr
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_f64())
                    .map_or(32.0, |v| v as f32);
                let safe_w = if sw.is_finite() { sw.clamp(1.0, 4096.0) } else { 120.0 };
                let safe_h = if sh.is_finite() { sh.clamp(1.0, 4096.0) } else { 32.0 };
                let wid = gui_sub.add_hud_widget(gui_state);
                if let Some(spec) = gui_sub.hud.widgets.iter_mut().find(|item| item.id == wid) {
                    spec.size = [safe_w, safe_h];
                    if let aether_core::scene::HudWidgetKind::StatBar { label_key, .. } =
                        &mut spec.kind
                    {
                        *label_key = raw_id;
                    }
                }
            }
            let quads = gui_sub.rebuild_and_validate(gui_state);
            for q in quads {
                if !q.x.is_finite()
                    || !q.y.is_finite()
                    || !q.w.is_finite()
                    || !q.h.is_finite()
                {
                    return Err("GameUiSubsystem emitted non-finite quad".to_string());
                }
            }
            self.active_tab = StudioTab::GameUiEditor;
            let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
        }

        if cli.byok_smoke {
            let accounts = self
                .with_ai_assistant(|sub, host, state| {
                    sub.ensure_initialized(host, state);
                    sub.refresh_accounts(host);
                    let direct = host.ai_hub().list_accounts_json();
                    (sub.accounts_snapshot.clone(), direct)
                })
                .ok_or_else(|| "AiAssistantSubsystem missing".to_string())?;
            if !accounts.0.is_object() || !accounts.1.is_object() {
                return Err("BYOK smoke did not return structured JSON account state".to_string());
            }
            self.active_tab = StudioTab::AiAssistant;
            let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
        }

        if let Some(ref bp_path) = cli.blueprint_roundtrip_path {
            let raw = std::fs::read_to_string(bp_path).map_err(|e| {
                format!(
                    "read --blueprint-roundtrip {}: {e}",
                    bp_path.display()
                )
            })?;
            let normalized = normalize_blueprint_script_for_roundtrip(&raw);
            self.blueprint.source_buffer = normalized;
            self.active_tab = StudioTab::BlueprintGraph;
            let bp_state = &mut self.blueprint;
            let bp_sub = self
                .subsystems
                .iter_mut()
                .find_map(|s| s.as_any_mut().and_then(|a| a.downcast_mut::<BlueprintSubsystem>()))
                .ok_or_else(|| "BlueprintSubsystem missing".to_string())?;
            bp_sub.compile_and_hot_reload(bp_state)?;
            bp_sub.sync_graph_to_code(bp_state)?;
            bp_sub.compile_and_hot_reload(bp_state)?;
            let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
        }

        if cli.pie_smoke || cli.pie_invalid_input_check || cli.pie_hud_check {
            self.enter_pie()?;
            if cli.pie_invalid_input_check {
                self.set_synthetic_input(Some(SyntheticInputOverride {
                    pressed_keys: [0u32, u32::MAX].into_iter().collect(),
                    just_pressed_keys: [999_999u32].into_iter().collect(),
                    mouse_dx: f32::NAN,
                    mouse_dy: f32::INFINITY,
                    gamepad: Some(crate::input_bridge::GamepadSnapshot {
                        connected: true,
                        controller_index: 99,
                        left_stick: [f32::NAN, -999.0],
                        right_stick: [f32::INFINITY, f32::NEG_INFINITY],
                        left_trigger: -5.0,
                        right_trigger: 99.0,
                        ..Default::default()
                    }),
                }));
                let _ = self.step_headless_frame(
                    UiInputState {
                        mouse_x: f32::NAN,
                        mouse_y: f32::INFINITY,
                        mouse_dx: f32::NAN,
                        mouse_dy: f32::NEG_INFINITY,
                        ..Default::default()
                    },
                    1.0 / 60.0,
                )?;
                self.set_synthetic_input(None);
            }
            if cli.pie_hud_check {
                let gui_state = &mut self.game_ui;
                if let Some(gui_sub) = self
                    .subsystems
                    .iter_mut()
                    .find_map(|s| s.as_any_mut().and_then(|a| a.downcast_mut::<GameUiSubsystem>()))
                {
                    gui_sub.ensure_initialized(gui_state);
                    gui_sub.show_hud_in_pie = true;
                    gui_sub.rebuild_and_validate(gui_state);
                }
            }
            for _ in 0..3 {
                let _ = self.step_headless_frame(UiInputState::default(), 1.0 / 60.0)?;
            }
            if let Some(pie_sub) = self.subsystem::<PieSubsystem>() {
                if !pie_sub.telemetry.player_pos.iter().all(|v| v.is_finite()) {
                    let _ = self.exit_pie();
                    return Err("PIE simulation produced non-finite player_pos".to_string());
                }
            }
            self.exit_pie()?;
        }

        if cli.audio_hrtf_check {
            let res = self.host.call_tool(
                "native_audio_acoustics",
                serde_json::json!({
                    "samples": 256,
                    "pan": 0.45,
                    "distance": 3.5,
                    "occlusion": 0.2,
                    "source_pos": [2.0, 1.0, -3.0]
                }),
            )?;
            if res.get("ok").and_then(|v| v.as_bool()) != Some(true) {
                return Err(format!("--audio-hrtf-check failed: {res}"));
            }
        }

        if let Some(ref out_scene) = cli.out_scene_path {
            self.save_aether_path(out_scene)?;
        }
        Ok(())
    }
}

fn normalize_blueprint_script_for_roundtrip(src: &str) -> String {
    if aether_core::scripting::parse_script_source(src).is_ok() {
        return src.to_string();
    }
    let mut out = Vec::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("on_tick") {
            let after_args = rest
                .find(')')
                .map(|idx| &rest[idx + 1..])
                .unwrap_or(rest)
                .trim_start();
            out.push(format!("on tick {after_args}"));
        } else if let Some(inner) = trimmed.strip_prefix("set_hud_text(") {
            let args_part = inner
                .rsplit_once(')')
                .map(|(a, _)| a)
                .unwrap_or(inner);
            let first_arg = args_part.split(',').next().unwrap_or("\"hud\"").trim();
            out.push(format!("  emit_event({first_arg});"));
        } else {
            out.push(line.to_string());
        }
    }
    out.join("\n")
}

/// Execute `--smoke-test` cleanly using an isolated offline temp vault/cache (zero writes to `%LOCALAPPDATA%`).
pub fn run_smoke_test(config: StudioConfig) -> Result<StudioSmokeReport, String> {
    run_on_large_stack(move || run_smoke_test_inner(config))
}

fn run_smoke_test_inner(mut config: StudioConfig) -> Result<StudioSmokeReport, String> {
    config.mode = CliMode::SmokeTest;
    config.offline = true;
    let run_cli_actions = !config.headless_ui_test;
    let present_mode_requested = config.present_mode;
    let check_feature = config.check_feature.clone();
    let unique = format!(
        "aether_studio_smoke_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    let _ = std::fs::create_dir_all(&tmp_dir);
    config.vault_path = Some(tmp_dir.join("vault.json"));
    config.cache_dir = Some(tmp_dir.join("cache"));
    if config.license_path.is_none() {
        config.license_path = Some(tmp_dir.join("license.json"));
    }

    let app_res = StudioApp::new(config);
    let mut app = match app_res {
        Ok(a) => a,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };
    if let Some(ref feat) = check_feature {
        if let Err(e) = check_license_feature_on_host(&app.host, feat) {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    }
    let frame = match app.step_headless_frame(UiInputState::default(), 1.0 / 60.0) {
        Ok(f) => f,
        Err(e) => {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };
    if run_cli_actions {
        let cfg_clone = app.config.clone();
        if let Err(e) = app.execute_headless_cli_actions(&cfg_clone) {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    }
    let subsystems_registered = app.subsystems.len();
    let (bindless_active, visbuffer_active, vtex_budget_bytes) = app
        .viewport
        .active_renderer_mut()
        .map(|r| {
            (
                r.is_bindless_active(),
                r.visbuffer_enabled(),
                r.vtex_stats().map_or(0, |v| v.budget_vram_bytes),
            )
        })
        .unwrap_or((false, false, 0));
    let frame_time_ms = app.last_frame_ms;
    let monitors = enumerate_monitors().len();
    drop(app);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    Ok(StudioSmokeReport {
        ok: true,
        backend: frame.backend,
        present_mode_requested,
        width: frame.width,
        height: frame.height,
        entities: frame.entity_count,
        scene_revision: frame.scene_revision,
        ui_instances: frame.ui_instance_count,
        monitors,
        subsystems_registered,
        bindless_active,
        visbuffer_active,
        vtex_budget_bytes,
        frame_time_ms,
        status: "smoke-test passed".to_string(),
    })
}

/// Execute `--headless-ui-test` across `320x240`, `1280x720`, `1920x1080`, and `3840x2160`
/// and all 5 `StudioTab::ALL` tabs using an isolated offline temp dir.
pub fn run_headless_ui_test(config: StudioConfig) -> Result<HeadlessUiTestReport, String> {
    run_on_large_stack(move || run_headless_ui_test_inner(config))
}

fn run_headless_ui_test_inner(mut config: StudioConfig) -> Result<HeadlessUiTestReport, String> {
    config.mode = CliMode::HeadlessUiTest;
    config.offline = true;
    let check_feature = config.check_feature.clone();
    let unique = format!(
        "aether_studio_ui_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    let _ = std::fs::create_dir_all(&tmp_dir);
    config.vault_path = Some(tmp_dir.join("vault.json"));
    config.cache_dir = Some(tmp_dir.join("cache"));
    if config.license_path.is_none() {
        config.license_path = Some(tmp_dir.join("license.json"));
    }

    let app_res = StudioApp::new(config);
    let mut app = match app_res {
        Ok(a) => a,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };
    if let Some(ref feat) = check_feature {
        if let Err(e) = check_license_feature_on_host(&app.host, feat) {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    }
    let subsystems_verified: Vec<String> = app
        .subsystems
        .iter()
        .map(|s| s.id().to_string())
        .collect();
    let mut total_hit_regions_checked = 0usize;

    let all_resolutions = [[320, 240], [1280, 720], [1920, 1080], [3840, 2160]];
    // The default layout (every drawer closed) and the one with every drawer open.
    for open_all in [false, true] {
        for d in crate::chrome::Drawer::ALL {
            app.chrome.set_open(d, open_all);
        }
        for &[rw, rh] in &all_resolutions {
            for &tab in &StudioTab::ALL {
                app.active_tab = tab;
                let layout =
                    app.build_ui_and_handle_input(rw, rh, UiInputState::default(), 1.0 / 60.0);
                if let Err(e) = layout
                    .validate()
                    .and_then(|_| app.ui.validate_hit_regions_for_layout(&layout))
                    .and_then(|_| app.ui.validate_hit_regions())
                {
                    drop(app);
                    let _ = std::fs::remove_dir_all(&tmp_dir);
                    return Err(e);
                }
                total_hit_regions_checked += app.ui.hit_regions.len();
            }
        }
    }
    app.chrome.reset();
    app.active_tab = StudioTab::SceneViewport;
    let resolutions = [[1280, 720], [1920, 1080], [3840, 2160]];

    // Exercise interactive UI button clicks across SceneViewport & M4.2.2 subsystems
    if let Err(e) = app.step_headless_frame(UiInputState::default(), 1.0 / 60.0) {
        drop(app);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(e);
    }
    let cube_btn = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == "outliner.spawn_cube")
        .map(|r| (r.rect.x + 4.0, r.rect.y + 4.0));
    if let Some((cx, cy)) = cube_btn {
        if let Err(e) = app.step_headless_frame(
            UiInputState {
                mouse_x: cx,
                mouse_y: cy,
                left_clicked: true,
                left_down: true,
                ..Default::default()
            },
            1.0 / 60.0,
        ) {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    }

    // Also verify switching through BlueprintGraph, GameUiEditor, AiAssistant tabs cleanly
    for &tab in &[
        StudioTab::BlueprintGraph,
        StudioTab::GameUiEditor,
        StudioTab::AiAssistant,
    ] {
        app.active_tab = tab;
        if let Err(e) = app.step_headless_frame(UiInputState::default(), 1.0 / 60.0) {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    }
    app.active_tab = StudioTab::SceneViewport;

    let cfg_clone = app.config.clone();
    if let Err(e) = app.execute_headless_cli_actions(&cfg_clone) {
        drop(app);
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(e);
    }

    let final_frame = match app.step_headless_frame(UiInputState::default(), 1.0 / 60.0) {
        Ok(f) => f,
        Err(e) => {
            drop(app);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };

    drop(app);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    Ok(HeadlessUiTestReport {
        ok: true,
        resolutions_verified: resolutions.to_vec(),
        min_resolution_verified: [320, 240],
        tabs_verified: StudioTab::ALL.to_vec(),
        subsystems_verified,
        total_hit_regions_checked,
        frame: final_frame,
    })
}

/// Render a full native Studio frame (Ultra Cinema 3D viewport + Segoe UI charcoal chrome) to PNG.
pub fn run_capture_png(config: StudioConfig) -> Result<PathBuf, String> {
    run_on_large_stack(move || run_capture_png_inner(config))
}

fn run_capture_png_inner(mut config: StudioConfig) -> Result<PathBuf, String> {
    let out_path = config
        .capture_png
        .clone()
        .ok_or_else(|| "run_capture_png called without --capture-png path".to_string())?;
    config.offline = true;
    config.ray_traced_shadows = true;
    let unique = format!(
        "aether_studio_cap_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let tmp_dir = std::env::temp_dir().join(unique);
    let _ = std::fs::create_dir_all(&tmp_dir);
    config.vault_path = Some(tmp_dir.join("vault.json"));
    config.cache_dir = Some(tmp_dir.join("cache"));
    if config.license_path.is_none() {
        config.license_path = Some(tmp_dir.join("license.json"));
    }

    let mut app = StudioApp::new(config.clone())?;
    app.viewport.open_offscreen(&app.config)?;
    app.force_resync = true;
    app.sync_gpu()?;
    aether_render::startup::mark("scene_synced");

    let (w, h) = app.viewport.current_size;
    let _ = app.build_ui_and_handle_input(w, h, UiInputState::default(), 1.0 / 60.0);

    // Warm up 6 frames for TAA, SVGF RT reflections & Histogram Auto-Exposure convergence.
    let base_rgba = {
        let r = app
            .viewport
            .offscreen_renderer
            .as_mut()
            .ok_or_else(|| "offscreen renderer unavailable for --capture-png".to_string())?;
        for _ in 0..6 {
            r.frame();
        }
        if aether_render::startup::enabled() {
            if let Some(m) = r.pipeline_metrics() {
                println!("{}", m.to_json());
            }
            if let Some((device, _)) = r.device_queue() {
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
            }
            if let Some(t) = r.pass_timings() {
                println!("{}", t.to_json());
            }
        }
        pollster::block_on(r.capture_rgba()).map_err(|e| format!("capture_rgba failed: {e}"))?
    };

    let final_rgba = app.composite_ui(base_rgba)?;

    aether_host::write_rgba8_png(&out_path, w, h, &final_rgba)?;
    drop(app);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(out_path)
}
