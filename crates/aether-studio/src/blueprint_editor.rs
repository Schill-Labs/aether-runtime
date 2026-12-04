use crate::subsystems::{BlueprintEditorState, EditorSubsystem, StudioTab, SubsystemContext};
use crate::ui::{PanelId, Rect, UiBuilder};
use crate::ui_renderer::UiDrawList;
use aether_core::scene::{
    LogicAction, LogicContext, LogicGraph, LogicNodeKind, LogicTrigger,
};
use aether_core::scripting::{
    ast_to_logic_graph, ast_to_source, logic_graph_to_ast, parse_script_source, CompiledScript,
    HotReloadReport, LogicContextHost,
};
use std::any::Any;
use std::collections::BTreeMap;
use std::time::Instant;

/// Bidirectional Visual Blueprints <-> Clean Code Scripting Editor (`M4.2-F6a`).
pub struct BlueprintSubsystem {
    pub graph: LogicGraph,
    pub compiled: Option<CompiledScript>,
    pub node_positions: BTreeMap<u32, [f32; 2]>,
    pub selected_node: Option<u32>,
    pub code_focused: bool,
    pub last_hot_reload: Option<HotReloadReport>,
    pub last_actions: Vec<LogicAction>,
    pub status_note: String,
    initialized: bool,
}

impl Default for BlueprintSubsystem {
    fn default() -> Self {
        Self::new()
    }
}

impl BlueprintSubsystem {
    pub fn new() -> Self {
        let mut graph = LogicGraph::new();
        graph.add_node(1, LogicNodeKind::OnBeginPlay);
        graph.add_node(2, LogicNodeKind::SetVar("score".to_string(), 10.0));
        graph.add_node(3, LogicNodeKind::EmitEvent("bp_ready".to_string()));
        graph.add_edge(1, 2, None);
        graph.add_edge(2, 3, None);

        graph.add_node(4, LogicNodeKind::OnTick);
        graph.add_node(
            5,
            LogicNodeKind::SetTransform {
                entity: 0,
                delta_pos: [0.0, 0.01, 0.0],
            },
        );
        graph.add_edge(4, 5, None);

        let mut s = Self {
            graph,
            compiled: None,
            node_positions: BTreeMap::new(),
            selected_node: Some(1),
            code_focused: false,
            last_hot_reload: None,
            last_actions: Vec::new(),
            status_note: "Blueprint ready".to_string(),
            initialized: false,
        };
        s.relayout_nodes();
        s
    }

    pub fn ensure_initialized(&mut self, state: &mut BlueprintEditorState) {
        if self.initialized && !state.source_buffer.trim().is_empty() {
            return;
        }
        self.initialized = true;
        if state.active_script_id.is_none() {
            state.active_script_id = Some("main_blueprint".to_string());
        }
        if state.source_buffer.trim().is_empty() {
            let _ = self.sync_graph_to_code(state);
        } else {
            let _ = self.compile_and_hot_reload(state);
        }
    }

    pub fn relayout_nodes(&mut self) {
        self.node_positions.clear();
        for (idx, node) in self.graph.nodes.iter().enumerate() {
            let col = (idx % 2) as f32;
            let row = (idx / 2) as f32;
            self.node_positions
                .insert(node.id, [16.0 + col * 165.0, 12.0 + row * 48.0]);
        }
    }

    /// Transpile `self.graph` -> AST -> clean source string, update `state.source_buffer`,
    /// and hot-reload into `CompiledScript` (`<100 ms`).
    pub fn sync_graph_to_code(&mut self, state: &mut BlueprintEditorState) -> Result<(), String> {
        let t0 = Instant::now();
        let ast = logic_graph_to_ast(&self.graph).map_err(|e| {
            let msg = format!("{}:{}: {}", e.line, e.col, e.message);
            state.last_diagnostics = vec![msg.clone()];
            msg
        })?;
        let src = ast_to_source(&ast);
        state.source_buffer = src.clone();
        state.dirty = false;
        let report = self.compile_internal(&src, state, t0)?;
        self.last_hot_reload = Some(report);
        self.status_note = format!(
            "Graph -> Code ({:.3} ms, {} nodes)",
            state.last_compile_ms,
            self.graph.nodes.len()
        );
        Ok(())
    }

    /// Parse `state.source_buffer` -> AST -> `LogicGraph` AND compile/hot-reload bytecode.
    /// Always runs `ScriptVm::hot_reload` first so live `vm.vars` survive `<100 ms` reloads
    /// even when `ast_to_logic_graph` emits a partial-lowering diagnostic (e.g. `while` loops).
    pub fn compile_and_hot_reload(
        &mut self,
        state: &mut BlueprintEditorState,
    ) -> Result<HotReloadReport, String> {
        let t0 = Instant::now();
        state.last_diagnostics.clear();
        let src_owned = state.source_buffer.clone();
        let report = self.compile_internal(&src_owned, state, t0)?;
        self.last_hot_reload = Some(report);
        state.dirty = false;

        match parse_script_source(&state.source_buffer).and_then(|ast| ast_to_logic_graph(&ast)) {
            Ok(new_graph) => {
                self.graph = new_graph;
                self.relayout_nodes();
                self.status_note = format!(
                    "Hot-reloaded ({:.3} ms, {} vars preserved)",
                    state.last_compile_ms, report.preserved_vars
                );
            }
            Err(lower_err) => {
                let diag = format!(
                    "Graph lowering note ({}:{}: {}): bytecode hot-reload active",
                    lower_err.line, lower_err.col, lower_err.message
                );
                state.last_diagnostics.push(diag);
                self.status_note = format!(
                    "Bytecode hot-reloaded ({:.3} ms, graph partial)",
                    state.last_compile_ms
                );
            }
        }
        Ok(report)
    }

    fn compile_internal(
        &mut self,
        source: &str,
        state: &mut BlueprintEditorState,
        t0: Instant,
    ) -> Result<HotReloadReport, String> {
        if let Some(compiled) = &mut self.compiled {
            match compiled.hot_reload(source) {
                Ok(report) => {
                    let measured_ms = (report.compile_us as f64 / 1000.0)
                        .max(t0.elapsed().as_secs_f64() * 1000.0);
                    state.last_compile_ms = measured_ms;
                    Ok(report)
                }
                Err(err) => {
                    let msg = format!("{}:{}: {}", err.line, err.col, err.message);
                    state.last_diagnostics = vec![msg.clone()];
                    self.status_note = format!("Compile error: {}", err.message);
                    Err(msg)
                }
            }
        } else {
            match CompiledScript::from_source(source) {
                Ok(compiled) => {
                    let elapsed_us = t0.elapsed().as_micros() as u64;
                    let report = HotReloadReport {
                        compile_us: elapsed_us,
                        prev_hash: 0,
                        new_hash: compiled.bytecode.source_hash,
                        preserved_vars: compiled.vm.vars.len(),
                    };
                    state.last_compile_ms = (elapsed_us as f64 / 1000.0).max(0.001);
                    self.compiled = Some(compiled);
                    Ok(report)
                }
                Err(err) => {
                    let msg = format!("{}:{}: {}", err.line, err.col, err.message);
                    state.last_diagnostics = vec![msg.clone()];
                    self.status_note = format!("Compile error: {}", err.message);
                    Err(msg)
                }
            }
        }
    }

    pub fn add_node_and_sync(
        &mut self,
        kind: LogicNodeKind,
        connect_from: Option<u32>,
        branch_match: Option<bool>,
        state: &mut BlueprintEditorState,
    ) -> Result<u32, String> {
        let next_id = self
            .graph
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.graph.add_node(next_id, kind);
        if let Some(from) = connect_from {
            self.graph.add_edge(from, next_id, branch_match);
        }
        self.selected_node = Some(next_id);
        self.relayout_nodes();
        self.sync_graph_to_code(state)?;
        Ok(next_id)
    }

    pub fn execute_trigger(&mut self, trigger: &LogicTrigger) -> Result<Vec<LogicAction>, String> {
        let Some(compiled) = &mut self.compiled else {
            return Err("no compiled blueprint script".to_string());
        };
        let mut lctx = LogicContext::default();
        let mut host = LogicContextHost::new(&mut lctx);
        compiled
            .run_trigger(trigger, &mut host)
            .map_err(|e| e.to_string())?;
        self.last_actions = lctx.actions.clone();
        self.status_note = format!("Trigger {:?} -> {} actions", trigger, self.last_actions.len());
        Ok(lctx.actions)
    }
}

impl EditorSubsystem for BlueprintSubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_blueprint"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::BlueprintGraph
    }

    fn update(&mut self, ctx: &mut SubsystemContext<'_>, _dt_sec: f32) {
        self.ensure_initialized(ctx.blueprint);
        if ctx.active_tab == StudioTab::BlueprintGraph && self.code_focused {
            *ctx.text_input_focused = true;
            let mut edited = false;
            for &ch in &ctx.input.typed_chars {
                if !ch.is_control() {
                    ctx.blueprint.source_buffer.push(ch);
                    edited = true;
                }
            }
            if ctx.input.backspace {
                ctx.blueprint.source_buffer.pop();
                edited = true;
            }
            if ctx.input.enter {
                ctx.blueprint.source_buffer.push('\n');
                edited = true;
            }
            if edited {
                ctx.blueprint.dirty = true;
            }
        }
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        self.ensure_initialized(ctx.blueprint);
        let pad = 6.0;
        let bar_y = bounds.y + pad;
        let btn_h = 20.0;
        if bar_y + btn_h > bounds.bottom() {
            return;
        }

        let mut bx = bounds.x + pad;
        let actions = [
            ("bp.compile", "Compile+Reload", 104.0, false),
            ("bp.sync_to_code", "Graph->Code", 88.0, false),
            ("bp.sync_to_graph", "Code->Graph", 88.0, false),
            ("bp.add_event", "+Event", 64.0, false),
            ("bp.focus_code", "Edit Code", 76.0, self.code_focused),
            ("bp.run_begin", "Test BeginPlay", 102.0, false),
        ];
        for (id, label, bw, active) in actions {
            if bx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                id,
                Rect::new(bx, bar_y, bw, btn_h),
                label,
                active,
            ) {
                match id {
                    "bp.compile" => {
                        let _ = self.compile_and_hot_reload(ctx.blueprint);
                    }
                    "bp.sync_to_code" => {
                        let _ = self.sync_graph_to_code(ctx.blueprint);
                    }
                    "bp.sync_to_graph" => {
                        let _ = self.compile_and_hot_reload(ctx.blueprint);
                    }
                    "bp.add_event" => {
                        let tail = self.graph.nodes.last().map(|n| n.id);
                        let _ = self.add_node_and_sync(
                            LogicNodeKind::EmitEvent("custom_bp_event".to_string()),
                            tail,
                            None,
                            ctx.blueprint,
                        );
                    }
                    "bp.focus_code" => {
                        self.code_focused = !self.code_focused;
                    }
                    "bp.run_begin" => {
                        let _ = self.execute_trigger(&LogicTrigger::BeginPlay);
                    }
                    _ => {}
                }
            }
            bx += bw + 4.0;
        }

        let body_y = bar_y + btn_h + 6.0;
        let body_h = bounds.bottom() - body_y - pad;
        if body_h < 28.0 || bounds.w < 120.0 {
            return;
        }

        let split_w = (bounds.w - pad * 3.0) * 0.48;
        let graph_rect = Rect::new(bounds.x + pad, body_y, split_w, body_h);
        let code_rect = Rect::new(graph_rect.right() + pad, body_y, split_w, body_h);

        ui.draw.push_rect(
            [graph_rect.x, graph_rect.y, graph_rect.w, graph_rect.h],
            ui.palette.bg_panel,
            ui.palette.border,
            1.0,
            4.0,
        );
        ui.label(
            graph_rect.x + 6.0,
            graph_rect.y + 4.0,
            ui.palette.accent_cyan,
            &format!(
                "LogicGraph ({} nodes, {} edges)",
                self.graph.nodes.len(),
                self.graph.edges.len()
            ),
        );

        let mut ny = graph_rect.y + 22.0;
        for node in &self.graph.nodes {
            if ny + 20.0 > graph_rect.bottom() - 4.0 {
                break;
            }
            let selected = self.selected_node == Some(node.id);
            let bg = if selected {
                ui.palette.bg_button_active
            } else {
                ui.palette.bg_panel_alt
            };
            ui.draw.push_rect(
                [graph_rect.x + 6.0, ny, (graph_rect.w - 12.0).max(16.0), 18.0],
                bg,
                ui.palette.border,
                1.0,
                3.0,
            );
            let desc = format!("#{} {}", node.id, node_kind_label(&node.kind));
            let max_chars = ((graph_rect.w - 18.0) / 7.2).max(4.0) as usize;
            let clipped: String = desc.chars().take(max_chars).collect();
            ui.label(
                graph_rect.x + 10.0,
                ny + 2.0,
                ui.palette.text_primary,
                &clipped,
            );
            ny += 22.0;
        }

        // Right pane: clean script source + diagnostics + compile latency
        let code_border = if self.code_focused {
            ui.palette.accent_cyan
        } else {
            ui.palette.border
        };
        ui.draw.push_rect(
            [code_rect.x, code_rect.y, code_rect.w, code_rect.h],
            [0.05, 0.06, 0.09, 0.96],
            code_border,
            1.0,
            4.0,
        );
        let header = format!(
            "Script ({:.2} ms){} | {}",
            ctx.blueprint.last_compile_ms,
            if ctx.blueprint.dirty { "*" } else { "" },
            self.status_note
        );
        let hdr_chars = ((code_rect.w - 12.0) / 7.2).max(6.0) as usize;
        ui.label(
            code_rect.x + 6.0,
            code_rect.y + 4.0,
            ui.palette.accent_amber,
            &header.chars().take(hdr_chars).collect::<String>(),
        );

        let mut cy = code_rect.y + 22.0;
        let line_h = 15.0 * ui.ui_scale;
        let max_code_chars = ((code_rect.w - 14.0) / (7.5 * ui.ui_scale)).max(6.0) as usize;
        for (lno, line) in ctx.blueprint.source_buffer.lines().enumerate() {
            if cy + line_h > code_rect.bottom() - 24.0 {
                break;
            }
            let formatted = format!("{:>2}: {}", lno + 1, line);
            let clipped: String = formatted.chars().take(max_code_chars).collect();
            ui.draw.push_text(
                code_rect.x + 6.0,
                cy,
                ui.ui_scale * 0.85,
                ui.palette.text_primary,
                &clipped,
            );
            cy += line_h;
        }

        if let Some(diag) = ctx.blueprint.last_diagnostics.first() {
            if code_rect.bottom() - 20.0 > code_rect.y + 24.0 {
                let d_clip: String = diag.chars().take(max_code_chars).collect();
                let col = if d_clip.contains("note") {
                    ui.palette.accent_amber
                } else {
                    [0.98, 0.35, 0.35, 1.0]
                };
                ui.label(code_rect.x + 6.0, code_rect.bottom() - 18.0, col, &d_clip);
            }
        } else if UiDrawList::measure_text_width("OK", ui.ui_scale) > 0.0
            && code_rect.bottom() - 20.0 > code_rect.y + 24.0
        {
            ui.label(
                code_rect.x + 6.0,
                code_rect.bottom() - 18.0,
                [0.35, 0.90, 0.45, 1.0],
                "Diagnostics: 0 errors",
            );
        }
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

fn node_kind_label(kind: &LogicNodeKind) -> String {
    match kind {
        LogicNodeKind::OnBeginPlay => "OnBeginPlay".to_string(),
        LogicNodeKind::OnTick => "OnTick".to_string(),
        LogicNodeKind::OnInputAction(a) => format!("OnInput({a})"),
        LogicNodeKind::OnOverlap(id) => format!("OnOverlap({id})"),
        LogicNodeKind::Branch => "Branch".to_string(),
        LogicNodeKind::Compare { op, rhs } => format!("Compare({op:?} {rhs})"),
        LogicNodeKind::MathOp { op, rhs } => format!("Math({op:?} {rhs})"),
        LogicNodeKind::SetTransform { entity, delta_pos } => {
            format!("SetTransform(#{entity} {delta_pos:?})")
        }
        LogicNodeKind::ApplyImpulse { entity, impulse } => {
            format!("ApplyImpulse(#{entity} {impulse:?})")
        }
        LogicNodeKind::SpawnPrefab { prefab, .. } => format!("Spawn({prefab})"),
        LogicNodeKind::PlaySound { preset } => format!("PlaySound({preset})"),
        LogicNodeKind::SetWeather { preset } => format!("SetWeather({preset})"),
        LogicNodeKind::SetVar(k, v) => format!("SetVar({k}={v})"),
        LogicNodeKind::GetVar(k) => format!("GetVar({k})"),
        LogicNodeKind::SetAcc(v) => format!("SetAcc({v})"),
        LogicNodeKind::EmitEvent(ev) => format!("Emit({ev})"),
    }
}
