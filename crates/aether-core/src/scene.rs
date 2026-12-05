//! Scene hierarchy, prefabs, object pooling, editor undo/redo, declarative visual scripting
//! (`LogicGraph`), unified input with DualSense haptics, and accessible UI layout engine.

use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

// ============================================================================
// 1. SceneGraph, Prefabs, ObjectPool, UndoStack
// ============================================================================

#[derive(Clone, Debug)]
pub struct EntityNode {
    pub id: u32,
    pub name: String,
    pub parent: Option<u32>,
    pub children: Vec<u32>,
    pub local_pos: Vec3,
    pub local_rot: Quat,
    pub local_scale: Vec3,
    pub world_matrix: Mat4,
    pub visible: bool,
    pub tags: Vec<String>,
    pub prefab_source: Option<String>,
    pub material_preset: String,
}

impl EntityNode {
    pub fn new(id: u32, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parent: None,
            children: Vec::new(),
            local_pos: Vec3::ZERO,
            local_rot: Quat::IDENTITY,
            local_scale: Vec3::ONE,
            world_matrix: Mat4::IDENTITY,
            visible: true,
            tags: Vec::new(),
            prefab_source: None,
            material_preset: "default".to_string(),
        }
    }

    pub fn local_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.local_scale,
            self.local_rot.normalize(),
            self.local_pos,
        )
    }
}

#[derive(Clone, Debug)]
pub struct PrefabNodeSpec {
    pub name: String,
    pub parent_index: Option<usize>,
    pub local_pos: Vec3,
    pub local_rot: Quat,
    pub local_scale: Vec3,
    pub tags: Vec<String>,
    pub material_preset: String,
}

#[derive(Clone, Debug)]
pub struct PrefabDef {
    pub name: String,
    pub nodes: Vec<PrefabNodeSpec>,
}

#[derive(Clone, Debug, Default)]
pub struct PrefabOverride {
    pub root_pos: Option<Vec3>,
    pub root_rot: Option<Quat>,
    pub root_scale: Option<Vec3>,
    pub material_overrides: HashMap<String, String>,
    pub extra_tags: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SceneGraph {
    nodes: HashMap<u32, EntityNode>,
    next_id: u32,
}

impl SceneGraph {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            next_id: 1,
        }
    }

    pub fn spawn(&mut self, name: impl Into<String>) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let node = EntityNode::new(id, name);
        self.nodes.insert(id, node);
        id
    }

    pub fn insert_node(&mut self, mut node: EntityNode) -> u32 {
        if node.id == 0 {
            node.id = self.next_id;
            self.next_id += 1;
        } else if node.id >= self.next_id {
            self.next_id = node.id + 1;
        }
        let id = node.id;
        let parent = node.parent;
        self.nodes.insert(id, node);
        if let Some(pid) = parent {
            if let Some(p) = self.nodes.get_mut(&pid) {
                if !p.children.contains(&id) {
                    p.children.push(id);
                }
            }
        }
        id
    }

    pub fn delete(&mut self, id: u32) -> Option<EntityNode> {
        let node = self.nodes.remove(&id)?;
        if let Some(pid) = node.parent {
            if let Some(p) = self.nodes.get_mut(&pid) {
                p.children.retain(|&c| c != id);
            }
        }
        for &cid in &node.children {
            if let Some(c) = self.nodes.get_mut(&cid) {
                c.parent = None;
            }
        }
        Some(node)
    }

    pub fn get(&self, id: u32) -> Option<&EntityNode> {
        self.nodes.get(&id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut EntityNode> {
        self.nodes.get_mut(&id)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn nodes_iter(&self) -> impl Iterator<Item = &EntityNode> {
        self.nodes.values()
    }

    pub fn set_local_transform(&mut self, id: u32, pos: Vec3, rot: Quat, scale: Vec3) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        node.local_pos = pos;
        node.local_rot = rot.normalize();
        node.local_scale = scale;
        true
    }

    /// Cycle-safe reparenting: rejects self-parenting or parenting under a descendant.
    pub fn reparent(&mut self, child: u32, new_parent: Option<u32>) -> bool {
        if !self.nodes.contains_key(&child) {
            return false;
        }
        if let Some(np) = new_parent {
            if np == child || !self.nodes.contains_key(&np) {
                return false;
            }
            // Walk ancestors of new_parent to guarantee no cycle.
            let mut cur = Some(np);
            let mut visited = 0usize;
            while let Some(anc) = cur {
                if anc == child {
                    return false;
                }
                visited += 1;
                if visited > self.nodes.len() {
                    return false;
                }
                cur = self.nodes.get(&anc).and_then(|n| n.parent);
            }
        }

        let old_parent = self.nodes.get(&child).and_then(|n| n.parent);
        if old_parent == new_parent {
            return true;
        }
        if let Some(op) = old_parent {
            if let Some(p) = self.nodes.get_mut(&op) {
                p.children.retain(|&c| c != child);
            }
        }
        if let Some(c) = self.nodes.get_mut(&child) {
            c.parent = new_parent;
        }
        if let Some(np) = new_parent {
            if let Some(p) = self.nodes.get_mut(&np) {
                if !p.children.contains(&child) {
                    p.children.push(child);
                }
            }
        }
        true
    }

    /// Propagate world transforms top-down from all root nodes.
    pub fn propagate_transforms(&mut self) {
        let roots: Vec<u32> = self
            .nodes
            .values()
            .filter(|n| n.parent.is_none())
            .map(|n| n.id)
            .collect();
        let mut stack: Vec<(u32, Mat4)> = roots.into_iter().map(|r| (r, Mat4::IDENTITY)).collect();
        let mut visited = HashSet::with_capacity(self.nodes.len());
        while let Some((id, parent_world)) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let (world, children) = match self.nodes.get_mut(&id) {
                Some(node) => {
                    let w = parent_world * node.local_matrix();
                    node.world_matrix = w;
                    (w, node.children.clone())
                }
                None => continue,
            };
            for cid in children {
                stack.push((cid, world));
            }
        }
    }

    /// Instantiate a `PrefabDef` with optional overrides, returning all spawned entity IDs.
    pub fn spawn_prefab(&mut self, prefab: &PrefabDef, overrides: &PrefabOverride) -> Vec<u32> {
        let mut ids = Vec::with_capacity(prefab.nodes.len());
        for (idx, spec) in prefab.nodes.iter().enumerate() {
            let id = self.spawn(spec.name.clone());
            if let Some(node) = self.nodes.get_mut(&id) {
                node.local_pos = if idx == 0 {
                    overrides.root_pos.unwrap_or(spec.local_pos)
                } else {
                    spec.local_pos
                };
                node.local_rot = if idx == 0 {
                    overrides.root_rot.unwrap_or(spec.local_rot)
                } else {
                    spec.local_rot
                }
                .normalize();
                node.local_scale = if idx == 0 {
                    overrides.root_scale.unwrap_or(spec.local_scale)
                } else {
                    spec.local_scale
                };
                node.tags = spec.tags.clone();
                if idx == 0 {
                    node.tags.extend(overrides.extra_tags.iter().cloned());
                }
                node.prefab_source = Some(prefab.name.clone());
                node.material_preset = overrides
                    .material_overrides
                    .get(&spec.name)
                    .cloned()
                    .unwrap_or_else(|| spec.material_preset.clone());
            }
            ids.push(id);
        }
        for (idx, spec) in prefab.nodes.iter().enumerate() {
            if let Some(pidx) = spec.parent_index {
                if let (Some(&child_id), Some(&parent_id)) = (ids.get(idx), ids.get(pidx)) {
                    self.reparent(child_id, Some(parent_id));
                }
            }
        }
        self.propagate_transforms();
        ids
    }
}

/// Reusable fixed-overhead pool for projectiles, VFX particles, decals, and transient actors.
#[derive(Clone, Debug)]
pub struct ObjectPool<T> {
    items: Vec<Option<T>>,
    free_list: Vec<usize>,
}

impl<T> ObjectPool<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
            free_list: Vec::with_capacity(capacity),
        }
    }

    pub fn acquire(&mut self, value: T) -> usize {
        if let Some(idx) = self.free_list.pop() {
            self.items[idx] = Some(value);
            idx
        } else {
            let idx = self.items.len();
            self.items.push(Some(value));
            idx
        }
    }

    pub fn release(&mut self, handle: usize) -> Option<T> {
        let slot = self.items.get_mut(handle)?;
        let val = slot.take()?;
        self.free_list.push(handle);
        Some(val)
    }

    pub fn get(&self, handle: usize) -> Option<&T> {
        self.items.get(handle).and_then(|o| o.as_ref())
    }

    pub fn get_mut(&mut self, handle: usize) -> Option<&mut T> {
        self.items.get_mut(handle).and_then(|o| o.as_mut())
    }

    pub fn active_count(&self) -> usize {
        self.items.len() - self.free_list.len()
    }

    pub fn capacity(&self) -> usize {
        self.items.len()
    }
}

#[derive(Clone, Debug)]
pub enum EditorCommand {
    Spawn {
        node: EntityNode,
    },
    Delete {
        node: EntityNode,
        former_children: Vec<u32>,
    },
    SetTransform {
        entity: u32,
        old_pos: Vec3,
        old_rot: Quat,
        old_scale: Vec3,
        new_pos: Vec3,
        new_rot: Quat,
        new_scale: Vec3,
    },
    Reparent {
        entity: u32,
        old_parent: Option<u32>,
        new_parent: Option<u32>,
    },
}

#[derive(Clone, Debug, Default)]
pub struct UndoStack {
    undo_buf: Vec<EditorCommand>,
    redo_buf: Vec<EditorCommand>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn execute(&mut self, scene: &mut SceneGraph, cmd: EditorCommand) {
        Self::apply_forward(scene, &cmd);
        self.undo_buf.push(cmd);
        self.redo_buf.clear();
    }

    pub fn undo(&mut self, scene: &mut SceneGraph) -> bool {
        let Some(cmd) = self.undo_buf.pop() else {
            return false;
        };
        Self::apply_inverse(scene, &cmd);
        self.redo_buf.push(cmd);
        true
    }

    pub fn redo(&mut self, scene: &mut SceneGraph) -> bool {
        let Some(cmd) = self.redo_buf.pop() else {
            return false;
        };
        Self::apply_forward(scene, &cmd);
        self.undo_buf.push(cmd);
        true
    }

    pub fn undo_len(&self) -> usize {
        self.undo_buf.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_buf.len()
    }

    fn apply_forward(scene: &mut SceneGraph, cmd: &EditorCommand) {
        match cmd {
            EditorCommand::Spawn { node } => {
                scene.insert_node(node.clone());
            }
            EditorCommand::Delete { node, .. } => {
                scene.delete(node.id);
            }
            EditorCommand::SetTransform {
                entity,
                new_pos,
                new_rot,
                new_scale,
                ..
            } => {
                scene.set_local_transform(*entity, *new_pos, *new_rot, *new_scale);
            }
            EditorCommand::Reparent {
                entity, new_parent, ..
            } => {
                scene.reparent(*entity, *new_parent);
            }
        }
        scene.propagate_transforms();
    }

    fn apply_inverse(scene: &mut SceneGraph, cmd: &EditorCommand) {
        match cmd {
            EditorCommand::Spawn { node } => {
                scene.delete(node.id);
            }
            EditorCommand::Delete {
                node,
                former_children,
            } => {
                let mut restored = node.clone();
                restored.children.clear();
                scene.insert_node(restored);
                for &cid in former_children {
                    scene.reparent(cid, Some(node.id));
                }
            }
            EditorCommand::SetTransform {
                entity,
                old_pos,
                old_rot,
                old_scale,
                ..
            } => {
                scene.set_local_transform(*entity, *old_pos, *old_rot, *old_scale);
            }
            EditorCommand::Reparent {
                entity, old_parent, ..
            } => {
                scene.reparent(*entity, *old_parent);
            }
        }
        scene.propagate_transforms();
    }
}

// ============================================================================
// 2. LogicGraph (Blueprint-familiar, AI-agent-first declarative visual scripting)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MathOpKind {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LogicNodeKind {
    OnTick,
    OnBeginPlay,
    OnInputAction(String),
    OnOverlap(u32),
    Branch,
    Compare { op: CompareOp, rhs: f32 },
    MathOp { op: MathOpKind, rhs: f32 },
    SetTransform { entity: u32, delta_pos: [f32; 3] },
    ApplyImpulse { entity: u32, impulse: [f32; 3] },
    SpawnPrefab { prefab: String, pos: [f32; 3] },
    PlaySound { preset: String },
    SetWeather { preset: String },
    SetVar(String, f32),
    GetVar(String),
    SetAcc(f32),
    EmitEvent(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogicNode {
    pub id: u32,
    pub kind: LogicNodeKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogicEdge {
    pub from: u32,
    pub to: u32,
    /// Optional branch condition: `Some(true)` = true branch, `Some(false)` = false branch, `None` = unconditional.
    pub branch_match: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LogicAction {
    SetTransform { entity: u32, delta_pos: [f32; 3] },
    ApplyImpulse { entity: u32, impulse: [f32; 3] },
    SpawnPrefab { prefab: String, pos: [f32; 3] },
    PlaySound { preset: String },
    SetWeather { preset: String },
    EmitEvent(String),
}

#[derive(Clone, Debug, Default)]
pub struct LogicContext {
    pub vars: HashMap<String, f32>,
    pub actions: Vec<LogicAction>,
    pub events: Vec<String>,
    pub accumulator: f32,
    pub condition: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogicTrigger {
    Tick,
    BeginPlay,
    InputAction(String),
    Overlap(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogicGraph {
    pub nodes: Vec<LogicNode>,
    pub edges: Vec<LogicEdge>,
    #[serde(default)]
    pub(crate) default_vars: std::collections::BTreeMap<String, f32>,
}

impl LogicGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty() && self.default_vars.is_empty()
    }

    pub fn add_node(&mut self, id: u32, kind: LogicNodeKind) {
        if let Some(existing) = self.nodes.iter_mut().find(|n| n.id == id) {
            existing.kind = kind;
        } else {
            self.nodes.push(LogicNode { id, kind });
        }
    }

    pub fn add_edge(&mut self, from: u32, to: u32, branch_match: Option<bool>) {
        self.edges.push(LogicEdge {
            from,
            to,
            branch_match,
        });
    }

    /// Hot-reload a node's behavior in-place without tearing down graph edges or context state.
    pub fn hot_reload_node(&mut self, id: u32, new_kind: LogicNodeKind) -> bool {
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.kind = new_kind;
            true
        } else {
            false
        }
    }

    /// Transpile this [`LogicGraph`] to clean readable script source.
    pub fn to_script_source(&self) -> Result<String, crate::scripting::ScriptError> {
        let ast = crate::scripting::logic_graph_to_ast(self)?;
        Ok(crate::scripting::ast_to_source(&ast))
    }

    /// Parse and lower readable script source into a [`LogicGraph`].
    pub fn from_script_source(src: &str) -> Result<Self, crate::scripting::ScriptError> {
        let ast = crate::scripting::parse_script_source(src)?;
        crate::scripting::ast_to_logic_graph(&ast)
    }

    /// Compile this [`LogicGraph`] directly into stack bytecode for [`crate::scripting::ScriptVm`].
    pub fn compile_bytecode(
        &self,
    ) -> Result<crate::scripting::ScriptBytecode, crate::scripting::ScriptError> {
        let ast = crate::scripting::logic_graph_to_ast(self)?;
        crate::scripting::ScriptCompiler::compile(&ast)
    }

    pub fn execute_event(&self, trigger: &LogicTrigger, ctx: &mut LogicContext) -> usize {
        for (name, val) in &self.default_vars {
            ctx.vars.entry(name.clone()).or_insert(*val);
        }
        let mut queue: Vec<u32> = self
            .nodes
            .iter()
            .filter(|n| match (&n.kind, trigger) {
                (LogicNodeKind::OnTick, LogicTrigger::Tick) => true,
                (LogicNodeKind::OnBeginPlay, LogicTrigger::BeginPlay) => true,
                (LogicNodeKind::OnInputAction(a), LogicTrigger::InputAction(b)) => a == b,
                (LogicNodeKind::OnOverlap(a), LogicTrigger::Overlap(b)) => a == b,
                _ => false,
            })
            .map(|n| n.id)
            .collect();

        let mut executed = 0usize;
        let max_steps = self.nodes.len().saturating_mul(8).max(16);

        while let Some(node_id) = queue.first().copied() {
            queue.remove(0);
            if executed >= max_steps {
                break;
            }
            let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
                continue;
            };
            executed += 1;

            let is_branch = matches!(node.kind, LogicNodeKind::Branch);
            match &node.kind {
                LogicNodeKind::OnTick
                | LogicNodeKind::OnBeginPlay
                | LogicNodeKind::OnInputAction(_)
                | LogicNodeKind::OnOverlap(_)
                | LogicNodeKind::Branch => {}
                LogicNodeKind::GetVar(name) => {
                    ctx.accumulator = ctx.vars.get(name).copied().unwrap_or(0.0);
                }
                LogicNodeKind::SetVar(name, val) => {
                    ctx.vars.insert(name.clone(), *val);
                    ctx.accumulator = *val;
                }
                LogicNodeKind::SetAcc(val) => {
                    ctx.accumulator = *val;
                }
                LogicNodeKind::MathOp { op, rhs } => {
                    ctx.accumulator = match op {
                        MathOpKind::Add => ctx.accumulator + *rhs,
                        MathOpKind::Sub => ctx.accumulator - *rhs,
                        MathOpKind::Mul => ctx.accumulator * *rhs,
                        MathOpKind::Div => {
                            if rhs.abs() > 1e-6 {
                                ctx.accumulator / *rhs
                            } else {
                                ctx.accumulator
                            }
                        }
                        MathOpKind::Min => ctx.accumulator.min(*rhs),
                        MathOpKind::Max => ctx.accumulator.max(*rhs),
                    };
                }
                LogicNodeKind::Compare { op, rhs } => {
                    ctx.condition = match op {
                        CompareOp::Eq => (ctx.accumulator - *rhs).abs() < 1e-5,
                        CompareOp::Ne => (ctx.accumulator - *rhs).abs() >= 1e-5,
                        CompareOp::Lt => ctx.accumulator < *rhs,
                        CompareOp::Le => ctx.accumulator <= *rhs,
                        CompareOp::Gt => ctx.accumulator > *rhs,
                        CompareOp::Ge => ctx.accumulator >= *rhs,
                    };
                }
                LogicNodeKind::SetTransform { entity, delta_pos } => {
                    ctx.actions.push(LogicAction::SetTransform {
                        entity: *entity,
                        delta_pos: *delta_pos,
                    });
                }
                LogicNodeKind::ApplyImpulse { entity, impulse } => {
                    ctx.actions.push(LogicAction::ApplyImpulse {
                        entity: *entity,
                        impulse: *impulse,
                    });
                }
                LogicNodeKind::SpawnPrefab { prefab, pos } => {
                    ctx.actions.push(LogicAction::SpawnPrefab {
                        prefab: prefab.clone(),
                        pos: *pos,
                    });
                }
                LogicNodeKind::PlaySound { preset } => {
                    ctx.actions.push(LogicAction::PlaySound {
                        preset: preset.clone(),
                    });
                }
                LogicNodeKind::SetWeather { preset } => {
                    ctx.actions.push(LogicAction::SetWeather {
                        preset: preset.clone(),
                    });
                }
                LogicNodeKind::EmitEvent(ev) => {
                    ctx.events.push(ev.clone());
                    ctx.actions.push(LogicAction::EmitEvent(ev.clone()));
                }
            }

            for edge in &self.edges {
                if edge.from != node_id {
                    continue;
                }
                if is_branch {
                    if edge.branch_match.is_none_or(|m| m == ctx.condition) {
                        queue.push(edge.to);
                    }
                } else if edge.branch_match.is_none() {
                    queue.push(edge.to);
                }
            }
        }
        executed
    }
}

// ============================================================================
// 3. InputSystem (Keyboard/Mouse + Gamepad + DualSense Haptics + Context Stack)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GamepadKind {
    Xbox,
    DualSense,
    SwitchPro,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DualSenseHaptics {
    pub left_trigger_resistance: f32,
    pub right_trigger_resistance: f32,
    pub low_freq_rumble: f32,
    pub high_freq_rumble: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputSource {
    Key(String),
    MouseButton(u8),
    GamepadButton(String),
    GamepadAxis(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputBinding {
    pub action: String,
    pub source: InputSource,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputContext {
    pub name: String,
    pub bindings: Vec<InputBinding>,
    /// If true, lower contexts on the stack do not receive input while this context is active.
    pub blocks_lower: bool,
}

#[derive(Clone, Debug)]
pub struct InputSystem {
    pub gamepad_kind: GamepadKind,
    pub haptics: DualSenseHaptics,
    pub deadzone: f32,
    pub response_power: f32,
    context_stack: Vec<InputContext>,
    current_values: HashMap<InputSource, f32>,
    prev_values: HashMap<InputSource, f32>,
}

impl Default for InputSystem {
    fn default() -> Self {
        Self::new(GamepadKind::DualSense)
    }
}

impl InputSystem {
    pub fn new(gamepad_kind: GamepadKind) -> Self {
        Self {
            gamepad_kind,
            haptics: DualSenseHaptics::default(),
            deadzone: 0.15,
            response_power: 1.5,
            context_stack: Vec::new(),
            current_values: HashMap::new(),
            prev_values: HashMap::new(),
        }
    }

    pub fn push_context(&mut self, ctx: InputContext) {
        self.context_stack.push(ctx);
    }

    pub fn pop_context(&mut self) -> Option<InputContext> {
        self.context_stack.pop()
    }

    pub fn contexts(&self) -> &[InputContext] {
        &self.context_stack
    }

    pub fn replace_contexts(&mut self, contexts: Vec<InputContext>) {
        self.context_stack = contexts;
    }

    pub fn rebind_action(
        &mut self,
        context_name: &str,
        action: &str,
        new_source: InputSource,
    ) -> bool {
        let Some(ctx) = self
            .context_stack
            .iter_mut()
            .rev()
            .find(|c| c.name == context_name)
        else {
            return false;
        };
        if let Some(binding) = ctx.bindings.iter_mut().find(|b| b.action == action) {
            binding.source = new_source;
            true
        } else {
            ctx.bindings.push(InputBinding {
                action: action.to_string(),
                source: new_source,
                scale: 1.0,
            });
            true
        }
    }

    pub fn begin_frame(&mut self) {
        self.prev_values = self.current_values.clone();
    }

    pub fn set_source_value(&mut self, source: InputSource, value: f32) {
        self.current_values.insert(source, value);
    }

    /// Radial deadzone + power response curve for analog sticks.
    pub fn apply_radial_deadzone(&self, raw: Vec2) -> Vec2 {
        let len = raw.length();
        let dz = self.deadzone.clamp(0.0, 0.95);
        if len <= dz {
            return Vec2::ZERO;
        }
        let norm = ((len - dz) / (1.0 - dz)).clamp(0.0, 1.0);
        let curved = norm.powf(self.response_power.max(0.1));
        (raw / len) * curved
    }

    pub fn set_dualsense_haptics(&mut self, haptics: DualSenseHaptics) {
        self.haptics = DualSenseHaptics {
            left_trigger_resistance: haptics.left_trigger_resistance.clamp(0.0, 1.0),
            right_trigger_resistance: haptics.right_trigger_resistance.clamp(0.0, 1.0),
            low_freq_rumble: haptics.low_freq_rumble.clamp(0.0, 1.0),
            high_freq_rumble: haptics.high_freq_rumble.clamp(0.0, 1.0),
        };
    }

    fn resolve_action(&self, action: &str, values: &HashMap<InputSource, f32>) -> f32 {
        let mut accum = 0.0f32;
        for ctx in self.context_stack.iter().rev() {
            let mut found_in_ctx = false;
            for b in &ctx.bindings {
                if b.action == action {
                    let raw = values.get(&b.source).copied().unwrap_or(0.0);
                    let v = if matches!(b.source, InputSource::GamepadAxis(_)) {
                        let mag = raw.abs();
                        let dz = self.deadzone.clamp(0.0, 0.95);
                        if mag <= dz {
                            0.0
                        } else {
                            let n = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
                            raw.signum() * n.powf(self.response_power.max(0.1))
                        }
                    } else {
                        raw
                    };
                    accum += v * b.scale;
                    found_in_ctx = true;
                }
            }
            if found_in_ctx || ctx.blocks_lower {
                break;
            }
        }
        accum.clamp(-1.0, 1.0)
    }

    pub fn action_value(&self, action: &str) -> f32 {
        self.resolve_action(action, &self.current_values)
    }

    pub fn action_just_pressed(&self, action: &str) -> bool {
        let cur = self.resolve_action(action, &self.current_values);
        let prev = self.resolve_action(action, &self.prev_values);
        cur > 0.5 && prev <= 0.5
    }
}

// ============================================================================
// 4. UiLayoutEngine (Anchors, Focus Navigation, Localization, Accessibility)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusDir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorblindMode {
    None,
    Protanopia,
    Deuteranopia,
    Tritanopia,
}

pub fn apply_colorblind_filter(rgba: [f32; 4], mode: ColorblindMode) -> [f32; 4] {
    let [r, g, b, a] = rgba;
    let (nr, ng, nb) = match mode {
        ColorblindMode::None => (r, g, b),
        ColorblindMode::Protanopia => (
            0.56667 * r + 0.43333 * g,
            0.55833 * r + 0.44167 * g,
            0.24167 * g + 0.75833 * b,
        ),
        ColorblindMode::Deuteranopia => (
            0.625 * r + 0.375 * g,
            0.700 * r + 0.300 * g,
            0.300 * g + 0.700 * b,
        ),
        ColorblindMode::Tritanopia => (
            0.950 * r + 0.050 * g,
            0.43333 * g + 0.56667 * b,
            0.475 * g + 0.525 * b,
        ),
    };
    [
        nr.clamp(0.0, 1.0),
        ng.clamp(0.0, 1.0),
        nb.clamp(0.0, 1.0),
        a.clamp(0.0, 1.0),
    ]
}

#[derive(Clone, Debug)]
pub enum UiNodeKind {
    Panel,
    Text { key: String, font_size: f32 },
    ProgressBar { value: f32 },
    Button { label_key: String },
    InventoryGrid { cols: u32, rows: u32, slot_px: f32 },
    Subtitle { key: String, font_size: f32 },
    HudStat {
        label_key: String,
        value: f32,
        max_value: f32,
        icon_key: Option<String>,
    },
    MenuList {
        title_key: String,
        item_keys: Vec<String>,
        selected_index: usize,
        item_height: f32,
    },
    DialogueBox {
        speaker_key: String,
        body_key: String,
        font_size: f32,
    },
    ChoiceList {
        choice_keys: Vec<String>,
        selected_index: usize,
        row_height: f32,
    },
}

/// Declarative widget kind inside a [`HudDocument`].
#[derive(Clone, Debug, PartialEq)]
pub enum HudWidgetKind {
    StatBar {
        label_key: String,
        value: f32,
        max_value: f32,
        icon_key: Option<String>,
    },
    ObjectiveText {
        key: String,
        font_size: f32,
    },
    MinimapPanel,
    HotbarGrid {
        cols: u32,
        rows: u32,
        slot_px: f32,
    },
}

/// Positioned widget inside a declarative [`HudDocument`].
#[derive(Clone, Debug, PartialEq)]
pub struct HudWidgetSpec {
    pub id: u32,
    pub kind: HudWidgetKind,
    pub anchor: Anchor,
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub visible: bool,
}

/// Declarative Game HUD document compiling to [`UiLayoutEngine`] nodes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudDocument {
    pub name: String,
    pub widgets: Vec<HudWidgetSpec>,
}

/// Entry kind inside a [`MenuScreenSpec`].
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItemKind {
    Button,
    Toggle { checked: bool },
    Slider { value: f32, min: f32, max: f32 },
}

/// Menu item specification inside a [`MenuScreenSpec`].
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItemSpec {
    pub id: String,
    pub label_key: String,
    pub kind: MenuItemKind,
    pub enabled: bool,
}

/// Declarative Menu screen layout specification.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuScreenSpec {
    pub node_id: u32,
    pub title_key: String,
    pub anchor: Anchor,
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub item_height: f32,
    pub color: [f32; 4],
    pub items: Vec<MenuItemSpec>,
    pub selected_index: usize,
}

/// Per-slot state for an [`InventoryLayoutSpec`] or [`UiNodeKind::InventoryGrid`].
#[derive(Clone, Debug, PartialEq)]
pub struct InventorySlotState {
    pub col: u32,
    pub row: u32,
    pub item_id: String,
    pub quantity: u32,
    pub icon_key: String,
    pub rarity_color: [f32; 4],
}

/// Declarative Inventory grid layout specification.
#[derive(Clone, Debug, PartialEq)]
pub struct InventoryLayoutSpec {
    pub node_id: u32,
    pub anchor: Anchor,
    pub offset: [f32; 2],
    pub cols: u32,
    pub rows: u32,
    pub slot_px: f32,
    pub gap_px: f32,
    pub background_color: [f32; 4],
    pub slots: Vec<InventorySlotState>,
    pub selected_slot: Option<(u32, u32)>,
}

/// Single dialogue response option with optional variable gate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueChoiceSpec {
    pub id: String,
    pub text_key: String,
    pub next_node: Option<String>,
    pub required_var: Option<String>,
    pub min_value: f32,
}

/// Single node inside a branching [`DialogueTree`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueNodeSpec {
    pub id: String,
    pub speaker_key: String,
    pub body_key: String,
    pub choices: Vec<DialogueChoiceSpec>,
}

/// Declarative branching dialogue graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DialogueTree {
    pub root_node: String,
    pub nodes: HashMap<String, DialogueNodeSpec>,
}

impl DialogueTree {
    pub fn available_choices<'a>(
        &'a self,
        node_id: &str,
        vars: &HashMap<String, f32>,
    ) -> Vec<&'a DialogueChoiceSpec> {
        let Some(node) = self.nodes.get(node_id) else {
            return Vec::new();
        };
        node.choices
            .iter()
            .filter(|c| match &c.required_var {
                Some(vname) => vars.get(vname).copied().unwrap_or(0.0) >= c.min_value,
                None => true,
            })
            .collect()
    }
}

/// Outcome of activating the currently focused UI element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiActivationResult {
    ButtonClicked {
        node_id: u32,
        label_key: String,
    },
    MenuItemActivated {
        node_id: u32,
        index: usize,
        item_key: String,
    },
    DialogueChoiceSelected {
        node_id: u32,
        index: usize,
        choice_key: String,
    },
    InventorySlotSelected {
        node_id: u32,
        col: u32,
        row: u32,
    },
}

#[derive(Clone, Debug)]
pub struct UiNode {
    pub id: u32,
    pub kind: UiNodeKind,
    pub anchor: Anchor,
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub focusable: bool,
    pub visible: bool,
}

#[derive(Clone, Debug)]
pub struct UiQuad {
    pub node_id: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: [f32; 4],
    pub text: Option<String>,
    pub font_size: f32,
    pub focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocaleTable {
    current_locale: String,
    tables: HashMap<String, HashMap<String, String>>,
}

impl LocaleTable {
    pub fn new(default_locale: impl Into<String>) -> Self {
        Self {
            current_locale: default_locale.into(),
            tables: HashMap::new(),
        }
    }

    pub fn current_locale(&self) -> &str {
        &self.current_locale
    }

    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.current_locale = locale.into();
    }

    pub fn locales(&self) -> Vec<String> {
        let mut locs: Vec<String> = self.tables.keys().cloned().collect();
        locs.sort();
        locs
    }

    pub fn entries_for(&self, locale: &str) -> Option<&HashMap<String, String>> {
        self.tables.get(locale)
    }

    pub fn insert(&mut self, locale: impl Into<String>, key: impl Into<String>, text: impl Into<String>) {
        self.tables
            .entry(locale.into())
            .or_default()
            .insert(key.into(), text.into());
    }

    pub fn translate<'a>(&'a self, key: &'a str) -> &'a str {
        self.tables
            .get(&self.current_locale)
            .and_then(|m| m.get(key))
            .map(String::as_str)
            .unwrap_or(key)
    }

    fn resolve_target_locales(&self, locale: Option<&str>) -> Vec<String> {
        match locale {
            Some(req) => {
                if self.tables.contains_key(req) {
                    vec![req.to_string()]
                } else if !self.current_locale.is_empty()
                    && self.tables.contains_key(&self.current_locale)
                {
                    vec![self.current_locale.clone()]
                } else if let Some(first) = self.locales().into_iter().next() {
                    vec![first]
                } else {
                    Vec::new()
                }
            }
            None => self.locales(),
        }
    }

    /// Export localization entries as RFC 4180 CSV (`locale,key,text`).
    /// If `locale` is `Some(req)` and missing, gracefully falls back to `current_locale`
    /// or the first available locale (or header-only if empty).
    pub fn to_csv(&self, locale: Option<&str>) -> String {
        let mut out = String::from("locale,key,text\n");
        let target_locales = self.resolve_target_locales(locale);
        for loc in target_locales {
            if let Some(entries) = self.tables.get(&loc) {
                let mut keys: Vec<&String> = entries.keys().collect();
                keys.sort();
                for k in keys {
                    if let Some(v) = entries.get(k) {
                        out.push_str(&csv_escape(&loc));
                        out.push(',');
                        out.push_str(&csv_escape(k));
                        out.push(',');
                        out.push_str(&csv_escape(v));
                        out.push('\n');
                    }
                }
            }
        }
        out
    }

    /// Import localization entries from RFC 4180 CSV (`locale,key,text`).
    pub fn from_csv(&mut self, csv: &str) -> Result<usize, String> {
        let trimmed = csv.trim_start_matches('\u{feff}');
        if trimmed.trim().is_empty() {
            return Err("empty CSV input".to_string());
        }
        let rows = parse_csv_rows(trimmed)?;
        let Some(header) = rows.first() else {
            return Err("missing CSV header".to_string());
        };
        if header.len() != 3
            || !header[0].trim().eq_ignore_ascii_case("locale")
            || !header[1].trim().eq_ignore_ascii_case("key")
            || !header[2].trim().eq_ignore_ascii_case("text")
        {
            return Err(format!(
                "expected CSV header 'locale,key,text', got {:?}",
                header
            ));
        }
        let mut count = 0usize;
        for (row_idx, row) in rows.iter().enumerate().skip(1) {
            if row.len() == 1 && row[0].is_empty() {
                continue;
            }
            if row.len() != 3 {
                return Err(format!(
                    "CSV row {} expected 3 columns (locale,key,text), got {}",
                    row_idx + 1,
                    row.len()
                ));
            }
            let loc = row[0].trim();
            let key = &row[1];
            let text = &row[2];
            if loc.is_empty() {
                return Err(format!("CSV row {} has empty locale", row_idx + 1));
            }
            if self.current_locale.is_empty() {
                self.current_locale = loc.to_string();
            }
            self.insert(loc.to_string(), key.clone(), text.clone());
            count += 1;
        }
        Ok(count)
    }

    /// Export localization entries as deterministic sorted JSON.
    pub fn to_json_value(&self, locale: Option<&str>) -> serde_json::Value {
        let target_locales = self.resolve_target_locales(locale);
        let mut locales_map = serde_json::Map::new();
        for loc in target_locales {
            if let Some(entries) = self.tables.get(&loc) {
                let sorted: BTreeMap<&String, &String> = entries.iter().collect();
                let mut inner = serde_json::Map::new();
                for (k, v) in sorted {
                    inner.insert(k.clone(), serde_json::Value::String(v.clone()));
                }
                locales_map.insert(loc, serde_json::Value::Object(inner));
            }
        }
        let mut root = serde_json::Map::new();
        root.insert(
            "current_locale".to_string(),
            serde_json::Value::String(self.current_locale.clone()),
        );
        root.insert(
            "locales".to_string(),
            serde_json::Value::Object(locales_map),
        );
        if let Some(req) = locale {
            if !self.tables.contains_key(req) {
                root.insert(
                    "requested_locale_missing".to_string(),
                    serde_json::Value::String(req.to_string()),
                );
            }
        }
        serde_json::Value::Object(root)
    }

    /// Import localization entries from JSON produced by [`LocaleTable::to_json_value`],
    /// a flat `{ "<locale>": { "<key>": "<text>" } }` object, or a row array
    /// `[{ "locale": "...", "key": "...", "text": "..." }]`.
    pub fn from_json_value(&mut self, val: &serde_json::Value) -> Result<usize, String> {
        let mut count = 0usize;
        match val {
            serde_json::Value::Object(obj) => {
                if let Some(cur) = obj.get("current_locale").and_then(|v| v.as_str()) {
                    if !cur.is_empty() {
                        self.current_locale = cur.to_string();
                    }
                }
                let locales_obj = if let Some(inner) = obj.get("locales") {
                    inner
                        .as_object()
                        .ok_or_else(|| "'locales' must be a JSON object".to_string())?
                } else {
                    obj
                };
                for (loc, entries_val) in locales_obj {
                    if loc == "current_locale" || loc == "requested_locale_missing" {
                        continue;
                    }
                    let entries = entries_val.as_object().ok_or_else(|| {
                        format!("locale '{loc}' entries must be a JSON object")
                    })?;
                    if self.current_locale.is_empty() {
                        self.current_locale = loc.clone();
                    }
                    for (k, v) in entries {
                        let text = v.as_str().ok_or_else(|| {
                            format!("locale '{loc}' key '{k}' value must be a string")
                        })?;
                        self.insert(loc.clone(), k.clone(), text.to_string());
                        count += 1;
                    }
                }
            }
            serde_json::Value::Array(arr) => {
                for (idx, item) in arr.iter().enumerate() {
                    let row = item.as_object().ok_or_else(|| {
                        format!("locale array item {idx} must be an object")
                    })?;
                    let loc = row
                        .get("locale")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("locale array item {idx} missing 'locale'"))?;
                    let key = row
                        .get("key")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("locale array item {idx} missing 'key'"))?;
                    let text = row
                        .get("text")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| format!("locale array item {idx} missing 'text'"))?;
                    if self.current_locale.is_empty() {
                        self.current_locale = loc.to_string();
                    }
                    self.insert(loc.to_string(), key.to_string(), text.to_string());
                    count += 1;
                }
            }
            _ => return Err("locale JSON must be an object or array".to_string()),
        }
        Ok(count)
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let mut out = String::with_capacity(field.len() + 2);
        out.push('"');
        for ch in field.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
        out
    } else {
        field.to_string()
    }
}

fn parse_csv_rows(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                c => field.push(c),
            }
        } else {
            match ch {
                '"' => {
                    if field.is_empty() {
                        in_quotes = true;
                    } else {
                        return Err("unexpected quote inside unquoted CSV field".to_string());
                    }
                }
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                c => field.push(c),
            }
        }
    }
    if in_quotes {
        return Err("unterminated quoted string in CSV".to_string());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

#[derive(Clone, Debug)]
pub struct UiLayoutEngine {
    pub nodes: Vec<UiNode>,
    pub focused_id: Option<u32>,
    pub locale: LocaleTable,
    pub colorblind_mode: ColorblindMode,
    pub font_scale: f32,
    inventory_slots: HashMap<(u32, u32, u32), InventorySlotState>,
    selected_inventory_slot: HashMap<u32, (u32, u32)>,
    inventory_gaps: HashMap<u32, f32>,
}

impl Default for UiLayoutEngine {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            focused_id: None,
            locale: LocaleTable::new("en-US"),
            colorblind_mode: ColorblindMode::None,
            font_scale: 1.0,
            inventory_slots: HashMap::new(),
            selected_inventory_slot: HashMap::new(),
            inventory_gaps: HashMap::new(),
        }
    }
}

impl UiLayoutEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: UiNode) {
        if self.focused_id.is_none() && node.focusable && node.visible {
            self.focused_id = Some(node.id);
        }
        self.nodes.push(node);
    }

    pub fn upsert_node(&mut self, node: UiNode) {
        if let Some(existing) = self.nodes.iter_mut().find(|n| n.id == node.id) {
            *existing = node;
        } else {
            self.add_node(node);
        }
    }

    /// Compile a declarative [`HudDocument`] into live UI nodes.
    pub fn apply_hud_document(&mut self, doc: &HudDocument) {
        for w in &doc.widgets {
            let (kind, focusable) = match &w.kind {
                HudWidgetKind::StatBar {
                    label_key,
                    value,
                    max_value,
                    icon_key,
                } => (
                    UiNodeKind::HudStat {
                        label_key: label_key.clone(),
                        value: *value,
                        max_value: *max_value,
                        icon_key: icon_key.clone(),
                    },
                    false,
                ),
                HudWidgetKind::ObjectiveText { key, font_size } => (
                    UiNodeKind::Text {
                        key: key.clone(),
                        font_size: *font_size,
                    },
                    false,
                ),
                HudWidgetKind::MinimapPanel => (UiNodeKind::Panel, false),
                HudWidgetKind::HotbarGrid {
                    cols,
                    rows,
                    slot_px,
                } => {
                    self.inventory_gaps.remove(&w.id);
                    (
                        UiNodeKind::InventoryGrid {
                            cols: *cols,
                            rows: *rows,
                            slot_px: *slot_px,
                        },
                        true,
                    )
                }
            };
            self.upsert_node(UiNode {
                id: w.id,
                kind,
                anchor: w.anchor,
                offset: w.offset,
                size: w.size,
                color: w.color,
                focusable,
                visible: w.visible,
            });
        }
    }

    /// Compile a declarative [`MenuScreenSpec`] into a focusable [`UiNodeKind::MenuList`].
    pub fn apply_menu_screen(&mut self, menu: &MenuScreenSpec) {
        let item_keys: Vec<String> = menu.items.iter().map(|i| i.label_key.clone()).collect();
        let selected_index = if item_keys.is_empty() {
            0
        } else {
            menu.selected_index.min(item_keys.len() - 1)
        };
        self.upsert_node(UiNode {
            id: menu.node_id,
            kind: UiNodeKind::MenuList {
                title_key: menu.title_key.clone(),
                item_keys,
                selected_index,
                item_height: menu.item_height.max(18.0),
            },
            anchor: menu.anchor,
            offset: menu.offset,
            size: menu.size,
            color: menu.color,
            focusable: true,
            visible: true,
        });
        self.focused_id = Some(menu.node_id);
    }

    /// Compile a declarative [`InventoryLayoutSpec`] and populate per-slot item states.
    pub fn apply_inventory_layout(&mut self, spec: &InventoryLayoutSpec) {
        let total_w = spec.cols as f32 * (spec.slot_px + spec.gap_px);
        let total_h = spec.rows as f32 * (spec.slot_px + spec.gap_px);
        self.upsert_node(UiNode {
            id: spec.node_id,
            kind: UiNodeKind::InventoryGrid {
                cols: spec.cols,
                rows: spec.rows,
                slot_px: spec.slot_px,
            },
            anchor: spec.anchor,
            offset: spec.offset,
            size: [total_w, total_h],
            color: spec.background_color,
            focusable: true,
            visible: true,
        });
        self.inventory_gaps.insert(spec.node_id, spec.gap_px);
        self.inventory_slots
            .retain(|&(nid, _, _), _| nid != spec.node_id);
        for slot in &spec.slots {
            if slot.col < spec.cols && slot.row < spec.rows {
                self.inventory_slots
                    .insert((spec.node_id, slot.col, slot.row), slot.clone());
            }
        }
        if let Some((c, r)) = spec.selected_slot {
            if c < spec.cols && r < spec.rows {
                self.selected_inventory_slot.insert(spec.node_id, (c, r));
            } else {
                self.selected_inventory_slot.remove(&spec.node_id);
            }
        } else if let Some(&(c, r)) = self.selected_inventory_slot.get(&spec.node_id) {
            if c >= spec.cols || r >= spec.rows {
                self.selected_inventory_slot.remove(&spec.node_id);
            }
        }
    }

    pub fn set_inventory_slot(
        &mut self,
        node_id: u32,
        col: u32,
        row: u32,
        state: InventorySlotState,
    ) {
        self.inventory_slots.insert((node_id, col, row), state);
    }

    pub fn get_inventory_slot(
        &self,
        node_id: u32,
        col: u32,
        row: u32,
    ) -> Option<&InventorySlotState> {
        self.inventory_slots.get(&(node_id, col, row))
    }

    pub fn select_inventory_slot(&mut self, node_id: u32, col: u32, row: u32) -> bool {
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return false;
        };
        if let UiNodeKind::InventoryGrid { cols, rows, .. } = node.kind {
            if col < cols && row < rows {
                self.selected_inventory_slot.insert(node_id, (col, row));
                self.focused_id = Some(node_id);
                return true;
            }
        }
        false
    }

    pub fn selected_inventory_slot(&self, node_id: u32) -> Option<(u32, u32)> {
        self.selected_inventory_slot.get(&node_id).copied()
    }

    /// Populate a dialogue box and filtered choice list from a [`DialogueTree`] node.
    /// Returns the IDs of available choices in presentation order.
    pub fn apply_dialogue_node(
        &mut self,
        box_node_id: u32,
        choice_node_id: u32,
        tree: &DialogueTree,
        tree_node_id: &str,
        vars: &HashMap<String, f32>,
    ) -> Vec<String> {
        let Some(dnode) = tree.nodes.get(tree_node_id) else {
            return Vec::new();
        };
        let available = tree.available_choices(tree_node_id, vars);
        let choice_keys: Vec<String> = available.iter().map(|c| c.text_key.clone()).collect();
        let choice_ids: Vec<String> = available.iter().map(|c| c.id.clone()).collect();

        self.upsert_node(UiNode {
            id: box_node_id,
            kind: UiNodeKind::DialogueBox {
                speaker_key: dnode.speaker_key.clone(),
                body_key: dnode.body_key.clone(),
                font_size: 18.0,
            },
            anchor: Anchor::BottomCenter,
            offset: [0.0, -140.0],
            size: [720.0, 140.0],
            color: [0.08, 0.09, 0.14, 0.92],
            focusable: false,
            visible: true,
        });
        self.upsert_node(UiNode {
            id: choice_node_id,
            kind: UiNodeKind::ChoiceList {
                choice_keys,
                selected_index: 0,
                row_height: 34.0,
            },
            anchor: Anchor::BottomCenter,
            offset: [0.0, -24.0],
            size: [680.0, 108.0],
            color: [0.16, 0.24, 0.36, 0.95],
            focusable: !choice_ids.is_empty(),
            visible: !choice_ids.is_empty(),
        });
        if !choice_ids.is_empty() {
            self.focused_id = Some(choice_node_id);
        }
        choice_ids
    }

    /// Move selection cursor inside a [`UiNodeKind::MenuList`] or [`UiNodeKind::ChoiceList`].
    pub fn step_list_selection(&mut self, node_id: u32, delta: i32) -> Option<usize> {
        let node = self.nodes.iter_mut().find(|n| n.id == node_id)?;
        match &mut node.kind {
            UiNodeKind::MenuList {
                item_keys,
                selected_index,
                ..
            } => {
                if item_keys.is_empty() {
                    return None;
                }
                let len = item_keys.len() as i32;
                let next = ((*selected_index as i32) + delta).rem_euclid(len) as usize;
                *selected_index = next;
                Some(next)
            }
            UiNodeKind::ChoiceList {
                choice_keys,
                selected_index,
                ..
            } => {
                if choice_keys.is_empty() {
                    return None;
                }
                let len = choice_keys.len() as i32;
                let next = ((*selected_index as i32) + delta).rem_euclid(len) as usize;
                *selected_index = next;
                Some(next)
            }
            _ => None,
        }
    }

    /// Deterministic pointer hit-testing returning the top-most visible node ID under `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32, viewport_w: f32, viewport_h: f32) -> Option<u32> {
        let quads = self.layout(viewport_w, viewport_h);
        quads
            .iter()
            .rev()
            .find(|q| x >= q.x && x <= q.x + q.w && y >= q.y && y <= q.y + q.h)
            .map(|q| q.node_id)
    }

    /// Activate the currently focused node (button click, menu item, dialogue choice, or grid slot).
    pub fn activate_focused(&self) -> Option<UiActivationResult> {
        let fid = self.focused_id?;
        let node = self.nodes.iter().find(|n| n.id == fid && n.visible)?;
        match &node.kind {
            UiNodeKind::Button { label_key } => Some(UiActivationResult::ButtonClicked {
                node_id: fid,
                label_key: label_key.clone(),
            }),
            UiNodeKind::MenuList {
                item_keys,
                selected_index,
                ..
            } => item_keys.get(*selected_index).map(|k| UiActivationResult::MenuItemActivated {
                node_id: fid,
                index: *selected_index,
                item_key: k.clone(),
            }),
            UiNodeKind::ChoiceList {
                choice_keys,
                selected_index,
                ..
            } => choice_keys.get(*selected_index).map(|k| {
                UiActivationResult::DialogueChoiceSelected {
                    node_id: fid,
                    index: *selected_index,
                    choice_key: k.clone(),
                }
            }),
            UiNodeKind::InventoryGrid { .. } => {
                let (col, row) = self
                    .selected_inventory_slot
                    .get(&fid)
                    .copied()
                    .unwrap_or((0, 0));
                Some(UiActivationResult::InventorySlotSelected {
                    node_id: fid,
                    col,
                    row,
                })
            }
            _ => None,
        }
    }

    fn anchor_origin(anchor: Anchor, vw: f32, vh: f32, w: f32, h: f32) -> (f32, f32) {
        let ax = match anchor {
            Anchor::TopLeft | Anchor::CenterLeft | Anchor::BottomLeft => 0.0,
            Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter => (vw - w) * 0.5,
            Anchor::TopRight | Anchor::CenterRight | Anchor::BottomRight => vw - w,
        };
        let ay = match anchor {
            Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => 0.0,
            Anchor::CenterLeft | Anchor::Center | Anchor::CenterRight => (vh - h) * 0.5,
            Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => vh - h,
        };
        (ax, ay)
    }

    pub fn layout(&self, viewport_w: f32, viewport_h: f32) -> Vec<UiQuad> {
        let mut quads = Vec::new();
        let scale = self.font_scale.clamp(0.5, 3.0);
        for node in &self.nodes {
            if !node.visible {
                continue;
            }
            let (base_x, base_y) =
                Self::anchor_origin(node.anchor, viewport_w, viewport_h, node.size[0], node.size[1]);
            let x = base_x + node.offset[0];
            let y = base_y + node.offset[1];
            let color = apply_colorblind_filter(node.color, self.colorblind_mode);
            let focused = self.focused_id == Some(node.id);

            match &node.kind {
                UiNodeKind::Panel => {
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: node.size[1],
                        color,
                        text: None,
                        font_size: 0.0,
                        focused,
                    });
                }
                UiNodeKind::Text { key, font_size } | UiNodeKind::Subtitle { key, font_size } => {
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: node.size[1],
                        color,
                        text: Some(self.locale.translate(key).to_string()),
                        font_size: font_size * scale,
                        focused,
                    });
                }
                UiNodeKind::Button { label_key } => {
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: node.size[1],
                        color,
                        text: Some(self.locale.translate(label_key).to_string()),
                        font_size: 16.0 * scale,
                        focused,
                    });
                }
                UiNodeKind::ProgressBar { value } => {
                    // Background track + foreground fill quad.
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: node.size[1],
                        color: apply_colorblind_filter([0.1, 0.1, 0.12, 0.85], self.colorblind_mode),
                        text: None,
                        font_size: 0.0,
                        focused,
                    });
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0] * value.clamp(0.0, 1.0),
                        h: node.size[1],
                        color,
                        text: None,
                        font_size: 0.0,
                        focused,
                    });
                }
                UiNodeKind::InventoryGrid {
                    cols,
                    rows,
                    slot_px,
                } => {
                    let gap = self.inventory_gaps.get(&node.id).copied().unwrap_or(4.0);
                    let selected_slot = self.selected_inventory_slot.get(&node.id).copied();
                    for r in 0..*rows {
                        for c in 0..*cols {
                            let sx = x + c as f32 * (*slot_px + gap);
                            let sy = y + r as f32 * (*slot_px + gap);
                            let slot_state = self.inventory_slots.get(&(node.id, c, r));
                            let slot_color = if let Some(st) = slot_state {
                                apply_colorblind_filter(st.rarity_color, self.colorblind_mode)
                            } else {
                                color
                            };
                            let slot_text = slot_state.map(|st| {
                                if st.quantity > 1 {
                                    format!("{} x{}", self.locale.translate(&st.icon_key), st.quantity)
                                } else {
                                    self.locale.translate(&st.icon_key).to_string()
                                }
                            });
                            let slot_focused = focused || selected_slot == Some((c, r));
                            quads.push(UiQuad {
                                node_id: node.id,
                                x: sx,
                                y: sy,
                                w: *slot_px,
                                h: *slot_px,
                                color: slot_color,
                                text: slot_text,
                                font_size: if slot_state.is_some() {
                                    11.0 * scale
                                } else {
                                    0.0
                                },
                                focused: slot_focused,
                            });
                        }
                    }
                }
                UiNodeKind::HudStat {
                    label_key,
                    value,
                    max_value,
                    icon_key: _,
                } => {
                    let frac = if *max_value > 1e-6 {
                        (value / max_value).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    // Track
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: node.size[1],
                        color: apply_colorblind_filter([0.1, 0.1, 0.14, 0.85], self.colorblind_mode),
                        text: Some(self.locale.translate(label_key).to_string()),
                        font_size: 13.0 * scale,
                        focused,
                    });
                    // Fill
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0] * frac,
                        h: node.size[1],
                        color,
                        text: None,
                        font_size: 0.0,
                        focused,
                    });
                }
                UiNodeKind::MenuList {
                    title_key,
                    item_keys,
                    selected_index,
                    item_height,
                } => {
                    let header_h = (*item_height).max(22.0);
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: header_h,
                        color,
                        text: Some(self.locale.translate(title_key).to_string()),
                        font_size: 18.0 * scale,
                        focused,
                    });
                    for (idx, item_key) in item_keys.iter().enumerate() {
                        let iy = y + header_h + 4.0 + idx as f32 * (*item_height + 4.0);
                        let is_sel = idx == *selected_index;
                        let item_color = if is_sel {
                            apply_colorblind_filter([0.24, 0.54, 0.92, 0.96], self.colorblind_mode)
                        } else {
                            apply_colorblind_filter([0.14, 0.16, 0.22, 0.88], self.colorblind_mode)
                        };
                        quads.push(UiQuad {
                            node_id: node.id,
                            x,
                            y: iy,
                            w: node.size[0],
                            h: *item_height,
                            color: item_color,
                            text: Some(self.locale.translate(item_key).to_string()),
                            font_size: 15.0 * scale,
                            focused: focused && is_sel,
                        });
                    }
                }
                UiNodeKind::DialogueBox {
                    speaker_key,
                    body_key,
                    font_size,
                } => {
                    let speaker_h = (font_size * 1.4).max(24.0);
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y,
                        w: node.size[0],
                        h: speaker_h,
                        color: apply_colorblind_filter([0.14, 0.18, 0.28, 0.95], self.colorblind_mode),
                        text: Some(self.locale.translate(speaker_key).to_string()),
                        font_size: (*font_size * 1.05) * scale,
                        focused,
                    });
                    quads.push(UiQuad {
                        node_id: node.id,
                        x,
                        y: y + speaker_h,
                        w: node.size[0],
                        h: (node.size[1] - speaker_h).max(24.0),
                        color,
                        text: Some(self.locale.translate(body_key).to_string()),
                        font_size: *font_size * scale,
                        focused,
                    });
                }
                UiNodeKind::ChoiceList {
                    choice_keys,
                    selected_index,
                    row_height,
                } => {
                    for (idx, ckey) in choice_keys.iter().enumerate() {
                        let ry = y + idx as f32 * (*row_height + 4.0);
                        let is_sel = idx == *selected_index;
                        let rcol = if is_sel {
                            apply_colorblind_filter([0.28, 0.58, 0.88, 0.98], self.colorblind_mode)
                        } else {
                            color
                        };
                        quads.push(UiQuad {
                            node_id: node.id,
                            x,
                            y: ry,
                            w: node.size[0],
                            h: *row_height,
                            color: rcol,
                            text: Some(self.locale.translate(ckey).to_string()),
                            font_size: 15.0 * scale,
                            focused: focused && is_sel,
                        });
                    }
                }
            }
        }
        quads
    }

    /// Directional focus navigation for gamepad / keyboard accessibility.
    pub fn move_focus(&mut self, dir: FocusDir, viewport_w: f32, viewport_h: f32) -> Option<u32> {
        let quads = self.layout(viewport_w, viewport_h);
        let focusable: Vec<(u32, Vec2)> = self
            .nodes
            .iter()
            .filter(|n| n.focusable && n.visible)
            .filter_map(|n| {
                let q = quads.iter().find(|q| q.node_id == n.id)?;
                Some((n.id, Vec2::new(q.x + q.w * 0.5, q.y + q.h * 0.5)))
            })
            .collect();
        if focusable.is_empty() {
            return None;
        }
        let cur_id = match self.focused_id {
            Some(id) => id,
            None => {
                self.focused_id = Some(focusable[0].0);
                return self.focused_id;
            }
        };
        let Some(&(_, cur_pos)) = focusable.iter().find(|&&(id, _)| id == cur_id) else {
            self.focused_id = Some(focusable[0].0);
            return self.focused_id;
        };
        let dir_vec = match dir {
            FocusDir::Up => Vec2::new(0.0, -1.0),
            FocusDir::Down => Vec2::new(0.0, 1.0),
            FocusDir::Left => Vec2::new(-1.0, 0.0),
            FocusDir::Right => Vec2::new(1.0, 0.0),
        };

        let mut best: Option<(u32, f32)> = None;
        for &(id, pos) in &focusable {
            if id == cur_id {
                continue;
            }
            let delta = pos - cur_pos;
            let primary = delta.dot(dir_vec);
            if primary <= 1.0 {
                continue;
            }
            let perp = (delta - dir_vec * primary).length();
            let score = primary + perp * 2.5;
            if best.is_none_or(|(_, s)| score < s) {
                best = Some((id, score));
            }
        }
        if let Some((next_id, _)) = best {
            self.focused_id = Some(next_id);
        }
        self.focused_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_hierarchy_reparent_cycle_guard_and_prefabs() {
        let mut sg = SceneGraph::new();
        let root = sg.spawn("Root");
        let child = sg.spawn("Child");
        let grand = sg.spawn("Grand");
        assert!(sg.reparent(child, Some(root)));
        assert!(sg.reparent(grand, Some(child)));
        // Cycle must be rejected.
        assert!(!sg.reparent(root, Some(grand)));
        assert!(!sg.reparent(child, Some(child)));

        sg.set_local_transform(root, Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        sg.set_local_transform(child, Vec3::new(0.0, 5.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        sg.set_local_transform(grand, Vec3::new(0.0, 0.0, 3.0), Quat::IDENTITY, Vec3::ONE);
        sg.propagate_transforms();

        let world_p = sg.get(grand).unwrap().world_matrix.transform_point3(Vec3::ZERO);
        assert!((world_p - Vec3::new(10.0, 5.0, 3.0)).length() < 1e-4);

        let prefab = PrefabDef {
            name: "Turret".into(),
            nodes: vec![
                PrefabNodeSpec {
                    name: "Base".into(),
                    parent_index: None,
                    local_pos: Vec3::ZERO,
                    local_rot: Quat::IDENTITY,
                    local_scale: Vec3::ONE,
                    tags: vec!["prop".into()],
                    material_preset: "steel".into(),
                },
                PrefabNodeSpec {
                    name: "Barrel".into(),
                    parent_index: Some(0),
                    local_pos: Vec3::new(0.0, 1.5, 0.0),
                    local_rot: Quat::IDENTITY,
                    local_scale: Vec3::ONE,
                    tags: vec!["weapon".into()],
                    material_preset: "chrome".into(),
                },
            ],
        };
        let mut overrides = PrefabOverride {
            root_pos: Some(Vec3::new(4.0, 0.0, 2.0)),
            ..Default::default()
        };
        overrides.material_overrides.insert("Barrel".into(), "gold".into());
        let spawned = sg.spawn_prefab(&prefab, &overrides);
        assert_eq!(spawned.len(), 2);
        let barrel = sg.get(spawned[1]).unwrap();
        assert_eq!(barrel.material_preset, "gold");
        let b_pos = barrel.world_matrix.transform_point3(Vec3::ZERO);
        assert!((b_pos - Vec3::new(4.0, 1.5, 2.0)).length() < 1e-4);
    }

    #[test]
    fn object_pool_and_undo_redo_stack() {
        let mut pool = ObjectPool::with_capacity(4);
        let h0 = pool.acquire(100u32);
        let h1 = pool.acquire(200u32);
        assert_eq!(pool.active_count(), 2);
        assert_eq!(pool.release(h0), Some(100));
        let h2 = pool.acquire(300u32);
        assert_eq!(h2, h0);
        assert_eq!(*pool.get(h1).unwrap(), 200);

        let mut sg = SceneGraph::new();
        let mut undo = UndoStack::new();
        let n1 = EntityNode::new(1, "Hero");
        undo.execute(&mut sg, EditorCommand::Spawn { node: n1 });
        assert_eq!(sg.len(), 1);
        undo.execute(
            &mut sg,
            EditorCommand::SetTransform {
                entity: 1,
                old_pos: Vec3::ZERO,
                old_rot: Quat::IDENTITY,
                old_scale: Vec3::ONE,
                new_pos: Vec3::new(3.0, 2.0, 1.0),
                new_rot: Quat::IDENTITY,
                new_scale: Vec3::ONE,
            },
        );
        assert_eq!(sg.get(1).unwrap().local_pos, Vec3::new(3.0, 2.0, 1.0));
        assert!(undo.undo(&mut sg));
        assert_eq!(sg.get(1).unwrap().local_pos, Vec3::ZERO);
        assert!(undo.redo(&mut sg));
        assert_eq!(sg.get(1).unwrap().local_pos, Vec3::new(3.0, 2.0, 1.0));
    }

    #[test]
    fn logic_graph_branching_and_hot_reload() {
        let mut g = LogicGraph::new();
        g.add_node(1, LogicNodeKind::OnInputAction("Fire".into()));
        g.add_node(2, LogicNodeKind::GetVar("ammo".into()));
        g.add_node(3, LogicNodeKind::Compare { op: CompareOp::Gt, rhs: 0.0 });
        g.add_node(4, LogicNodeKind::Branch);
        g.add_node(5, LogicNodeKind::PlaySound { preset: "shot".into() });
        g.add_node(6, LogicNodeKind::PlaySound { preset: "dry_click".into() });
        g.add_edge(1, 2, None);
        g.add_edge(2, 3, None);
        g.add_edge(3, 4, None);
        g.add_edge(4, 5, Some(true));
        g.add_edge(4, 6, Some(false));

        let mut ctx = LogicContext::default();
        ctx.vars.insert("ammo".into(), 5.0);
        g.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx);
        assert_eq!(ctx.actions, vec![LogicAction::PlaySound { preset: "shot".into() }]);

        // Hot-reload node 5 to emit an event instead.
        assert!(g.hot_reload_node(5, LogicNodeKind::EmitEvent("gun_fired".into())));
        ctx.actions.clear();
        g.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx);
        assert_eq!(ctx.events, vec!["gun_fired".to_string()]);
    }

    #[test]
    fn input_system_contexts_rebind_deadzone_and_haptics() {
        let mut input = InputSystem::new(GamepadKind::DualSense);
        input.push_context(InputContext {
            name: "gameplay".into(),
            blocks_lower: false,
            bindings: vec![
                InputBinding {
                    action: "jump".into(),
                    source: InputSource::Key("Space".into()),
                    scale: 1.0,
                },
                InputBinding {
                    action: "move_x".into(),
                    source: InputSource::GamepadAxis("LS_X".into()),
                    scale: 1.0,
                },
            ],
        });
        input.begin_frame();
        input.set_source_value(InputSource::Key("Space".into()), 1.0);
        assert!(input.action_just_pressed("jump"));
        input.begin_frame();
        assert!(!input.action_just_pressed("jump"));

        assert!(input.rebind_action("gameplay", "jump", InputSource::GamepadButton("Cross".into())));
        assert_eq!(input.action_value("jump"), 0.0);
        input.set_source_value(InputSource::GamepadButton("Cross".into()), 1.0);
        assert_eq!(input.action_value("jump"), 1.0);

        assert_eq!(input.apply_radial_deadzone(Vec2::new(0.05, 0.05)), Vec2::ZERO);
        let stick = input.apply_radial_deadzone(Vec2::new(1.0, 0.0));
        assert!((stick.x - 1.0).abs() < 1e-4);

        input.set_dualsense_haptics(DualSenseHaptics {
            left_trigger_resistance: 0.4,
            right_trigger_resistance: 1.5,
            low_freq_rumble: 0.8,
            high_freq_rumble: 0.2,
        });
        assert_eq!(input.haptics.right_trigger_resistance, 1.0);
    }

    #[test]
    fn ui_layout_focus_locale_and_colorblind() {
        let mut ui = UiLayoutEngine::new();
        ui.locale.insert("es-ES", "play", "Jugar");
        ui.locale.set_locale("es-ES");
        ui.font_scale = 1.5;
        ui.colorblind_mode = ColorblindMode::Deuteranopia;

        ui.add_node(UiNode {
            id: 1,
            kind: UiNodeKind::Button { label_key: "play".into() },
            anchor: Anchor::TopLeft,
            offset: [100.0, 100.0],
            size: [200.0, 50.0],
            color: [1.0, 0.2, 0.2, 1.0],
            focusable: true,
            visible: true,
        });
        ui.add_node(UiNode {
            id: 2,
            kind: UiNodeKind::Button { label_key: "options".into() },
            anchor: Anchor::TopLeft,
            offset: [100.0, 200.0],
            size: [200.0, 50.0],
            color: [0.2, 0.8, 0.2, 1.0],
            focusable: true,
            visible: true,
        });
        ui.add_node(UiNode {
            id: 3,
            kind: UiNodeKind::InventoryGrid { cols: 2, rows: 2, slot_px: 48.0 },
            anchor: Anchor::BottomRight,
            offset: [-120.0, -120.0],
            size: [100.0, 100.0],
            color: [0.3, 0.3, 0.3, 1.0],
            focusable: false,
            visible: true,
        });

        let quads = ui.layout(1920.0, 1080.0);
        assert_eq!(quads.len(), 6); // 2 buttons + 4 inventory slots
        assert_eq!(quads[0].text.as_deref(), Some("Jugar"));
        assert!((quads[0].font_size - 24.0).abs() < 1e-4);
        assert_ne!(quads[0].color, [1.0, 0.2, 0.2, 1.0]);

        assert_eq!(ui.focused_id, Some(1));
        assert_eq!(ui.move_focus(FocusDir::Down, 1920.0, 1080.0), Some(2));
        assert_eq!(ui.move_focus(FocusDir::Up, 1920.0, 1080.0), Some(1));
    }

    #[test]
    fn declarative_hud_menu_inventory_and_dialogue_layout() {
        let mut ui = UiLayoutEngine::new();
        ui.locale.insert("en-US", "hud.hp", "Health");
        ui.locale.insert("en-US", "menu.title", "Pause");
        ui.locale.insert("en-US", "menu.resume", "Resume");
        ui.locale.insert("en-US", "menu.quit", "Quit");

        let hud = HudDocument {
            name: "GameplayHUD".into(),
            widgets: vec![
                HudWidgetSpec {
                    id: 10,
                    kind: HudWidgetKind::StatBar {
                        label_key: "hud.hp".into(),
                        value: 75.0,
                        max_value: 100.0,
                        icon_key: Some("heart".into()),
                    },
                    anchor: Anchor::TopLeft,
                    offset: [20.0, 20.0],
                    size: [200.0, 24.0],
                    color: [0.9, 0.2, 0.2, 1.0],
                    visible: true,
                },
                HudWidgetSpec {
                    id: 11,
                    kind: HudWidgetKind::ObjectiveText {
                        key: "Reach Extraction".into(),
                        font_size: 16.0,
                    },
                    anchor: Anchor::TopRight,
                    offset: [-20.0, 20.0],
                    size: [240.0, 28.0],
                    color: [1.0, 1.0, 1.0, 1.0],
                    visible: true,
                },
            ],
        };
        ui.apply_hud_document(&hud);

        let inv = InventoryLayoutSpec {
            node_id: 20,
            anchor: Anchor::BottomLeft,
            offset: [24.0, -24.0],
            cols: 3,
            rows: 2,
            slot_px: 48.0,
            gap_px: 4.0,
            background_color: [0.2, 0.2, 0.25, 0.9],
            slots: vec![InventorySlotState {
                col: 1,
                row: 0,
                item_id: "medkit".into(),
                quantity: 3,
                icon_key: "Medkit".into(),
                rarity_color: [0.2, 0.8, 0.4, 1.0],
            }],
            selected_slot: Some((1, 0)),
        };
        ui.apply_inventory_layout(&inv);
        assert_eq!(ui.selected_inventory_slot(20), Some((1, 0)));
        assert_eq!(ui.get_inventory_slot(20, 1, 0).unwrap().quantity, 3);

        let menu = MenuScreenSpec {
            node_id: 30,
            title_key: "menu.title".into(),
            anchor: Anchor::Center,
            offset: [0.0, 0.0],
            size: [280.0, 180.0],
            item_height: 32.0,
            color: [0.1, 0.12, 0.18, 0.95],
            items: vec![
                MenuItemSpec {
                    id: "resume".into(),
                    label_key: "menu.resume".into(),
                    kind: MenuItemKind::Button,
                    enabled: true,
                },
                MenuItemSpec {
                    id: "quit".into(),
                    label_key: "menu.quit".into(),
                    kind: MenuItemKind::Button,
                    enabled: true,
                },
            ],
            selected_index: 0,
        };
        ui.apply_menu_screen(&menu);
        assert_eq!(ui.step_list_selection(30, 1), Some(1));
        assert_eq!(
            ui.activate_focused(),
            Some(UiActivationResult::MenuItemActivated {
                node_id: 30,
                index: 1,
                item_key: "menu.quit".into(),
            })
        );

        let quads = ui.layout(1280.0, 720.0);
        // 2 (HudStat) + 1 (ObjectiveText) + 6 (InventoryGrid) + 3 (MenuList title + 2 items) = 12
        assert_eq!(quads.len(), 12);
        // Hit-test the stat bar in TopLeft
        assert_eq!(ui.hit_test(30.0, 30.0, 1280.0, 720.0), Some(10));

        // Dialogue tree with var gating
        let mut tree = DialogueTree {
            root_node: "intro".into(),
            nodes: HashMap::new(),
        };
        tree.nodes.insert(
            "intro".into(),
            DialogueNodeSpec {
                id: "intro".into(),
                speaker_key: "Commander".into(),
                body_key: "Ready for drop?".into(),
                choices: vec![
                    DialogueChoiceSpec {
                        id: "c_yes".into(),
                        text_key: "Yes".into(),
                        next_node: Some("drop".into()),
                        required_var: None,
                        min_value: 0.0,
                    },
                    DialogueChoiceSpec {
                        id: "c_bribe".into(),
                        text_key: "Bribe".into(),
                        next_node: Some("vip".into()),
                        required_var: Some("credits".into()),
                        min_value: 50.0,
                    },
                ],
            },
        );
        let mut vars = HashMap::new();
        let avail_low = ui.apply_dialogue_node(40, 41, &tree, "intro", &vars);
        assert_eq!(avail_low, vec!["c_yes".to_string()]);
        vars.insert("credits".into(), 100.0);
        let avail_high = ui.apply_dialogue_node(40, 41, &tree, "intro", &vars);
        assert_eq!(avail_high, vec!["c_yes".to_string(), "c_bribe".to_string()]);
        assert_eq!(ui.step_list_selection(41, 1), Some(1));
        assert_eq!(
            ui.activate_focused(),
            Some(UiActivationResult::DialogueChoiceSelected {
                node_id: 41,
                index: 1,
                choice_key: "Bribe".into(),
            })
        );
    }

    #[test]
    fn inventory_layout_uses_gap_px_and_clears_oob_selection_on_shrink() {
        let mut ui = UiLayoutEngine::new();
        ui.apply_inventory_layout(&InventoryLayoutSpec {
            node_id: 20,
            anchor: Anchor::TopLeft,
            offset: [0.0, 0.0],
            cols: 4,
            rows: 3,
            slot_px: 32.0,
            gap_px: 12.0,
            background_color: [0.2, 0.2, 0.2, 1.0],
            slots: vec![],
            selected_slot: Some((3, 2)),
        });
        assert_eq!(ui.selected_inventory_slot(20), Some((3, 2)));
        let quads = ui.layout(1280.0, 720.0);
        // Slot (1, 0) x must be 32.0 + 12.0 = 44.0; slot (0, 1) y must be 44.0
        assert!((quads[1].x - 44.0).abs() < 1e-5, "got x={}", quads[1].x);
        assert!((quads[4].y - 44.0).abs() < 1e-5, "got y={}", quads[4].y);

        // Shrink to 2x2 with selected_slot: None -> stale (3, 2) must be cleared
        ui.apply_inventory_layout(&InventoryLayoutSpec {
            node_id: 20,
            anchor: Anchor::TopLeft,
            offset: [0.0, 0.0],
            cols: 2,
            rows: 2,
            slot_px: 32.0,
            gap_px: 10.0,
            background_color: [0.2, 0.2, 0.2, 1.0],
            slots: vec![],
            selected_slot: None,
        });
        assert_eq!(ui.selected_inventory_slot(20), None);
        let quads_shrunk = ui.layout(1280.0, 720.0);
        assert!((quads_shrunk[1].x - 42.0).abs() < 1e-5);
    }

    #[test]
    fn locale_table_csv_and_json_roundtrip_and_missing_fallback() {
        let mut table = LocaleTable::new("en-US");
        assert_eq!(table.current_locale(), "en-US");
        assert!(table.locales().is_empty());
        assert_eq!(table.to_csv(None), "locale,key,text\n");
        assert_eq!(table.to_csv(Some("xx-MISSING")), "locale,key,text\n");

        table.insert("en-US", "greet", "Hello, \"Traveler\"!\nReady?");
        table.insert("en-US", "farewell", "Safe travels");
        table.insert("es-ES", "greet", "Hola, viajero");
        assert_eq!(table.locales(), vec!["en-US".to_string(), "es-ES".to_string()]);
        assert_eq!(table.entries_for("en-US").unwrap().len(), 2);

        let csv_all = table.to_csv(None);
        let mut parsed_csv = LocaleTable::default();
        let imported = parsed_csv.from_csv(&csv_all).expect("csv roundtrip");
        assert_eq!(imported, 3);
        assert_eq!(parsed_csv.translate("greet"), "Hello, \"Traveler\"!\nReady?");
        parsed_csv.set_locale("es-ES");
        assert_eq!(parsed_csv.translate("greet"), "Hola, viajero");

        // Missing requested locale gracefully falls back to current_locale
        let fallback_csv = table.to_csv(Some("xx-MISSING"));
        assert!(fallback_csv.contains("en-US,farewell,Safe travels"));

        // JSON deterministic round-trip
        let json_val = table.to_json_value(None);
        let mut parsed_json = LocaleTable::default();
        let imported_json = parsed_json.from_json_value(&json_val).expect("json roundtrip");
        assert_eq!(imported_json, 3);
        assert_eq!(parsed_json, table);

        // Missing requested locale in JSON gracefully falls back with diagnostic
        let missing_json = table.to_json_value(Some("xx-MISSING"));
        assert_eq!(missing_json["requested_locale_missing"], "xx-MISSING");
        assert!(missing_json["locales"]["en-US"].is_object());

        // Malformed CSV rejected
        assert!(parsed_csv.from_csv("bad,header\n1,2\n").is_err());
    }

    #[test]
    fn dialogue_tree_serde_roundtrip() {
        let mut tree = DialogueTree {
            root_node: "start".to_string(),
            nodes: HashMap::new(),
        };
        tree.nodes.insert(
            "start".to_string(),
            DialogueNodeSpec {
                id: "start".to_string(),
                speaker_key: "start.speaker".to_string(),
                body_key: "start.body".to_string(),
                choices: vec![DialogueChoiceSpec {
                    id: "c0".to_string(),
                    text_key: "start.choice.c0".to_string(),
                    next_node: Some("end".to_string()),
                    required_var: Some("rep".to_string()),
                    min_value: 1.0,
                }],
            },
        );
        let json = serde_json::to_string(&tree).unwrap();
        let restored: DialogueTree = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, tree);
    }
}
