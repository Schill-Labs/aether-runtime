//! Scene hierarchy, prefabs, object pooling, editor undo/redo, declarative visual scripting
//! (`LogicGraph`), unified input with DualSense haptics, and accessible UI layout engine.

use glam::{Mat4, Quat, Vec2, Vec3};
use std::collections::{HashMap, HashSet};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathOpKind {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

#[derive(Clone, Debug, PartialEq)]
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
    EmitEvent(String),
}

#[derive(Clone, Debug)]
pub struct LogicNode {
    pub id: u32,
    pub kind: LogicNodeKind,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug, Default)]
pub struct LogicGraph {
    pub nodes: Vec<LogicNode>,
    pub edges: Vec<LogicEdge>,
}

impl LogicGraph {
    pub fn new() -> Self {
        Self::default()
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

    pub fn execute_event(&self, trigger: &LogicTrigger, ctx: &mut LogicContext) -> usize {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamepadKind {
    Xbox,
    DualSense,
    SwitchPro,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DualSenseHaptics {
    pub left_trigger_resistance: f32,
    pub right_trigger_resistance: f32,
    pub low_freq_rumble: f32,
    pub high_freq_rumble: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputSource {
    Key(String),
    MouseButton(u8),
    GamepadButton(String),
    GamepadAxis(String),
}

#[derive(Clone, Debug)]
pub struct InputBinding {
    pub action: String,
    pub source: InputSource,
    pub scale: f32,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug, Default)]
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

    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.current_locale = locale.into();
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
}

#[derive(Clone, Debug)]
pub struct UiLayoutEngine {
    pub nodes: Vec<UiNode>,
    pub focused_id: Option<u32>,
    pub locale: LocaleTable,
    pub colorblind_mode: ColorblindMode,
    pub font_scale: f32,
}

impl Default for UiLayoutEngine {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            focused_id: None,
            locale: LocaleTable::new("en-US"),
            colorblind_mode: ColorblindMode::None,
            font_scale: 1.0,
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
                    let gap = 4.0;
                    for r in 0..*rows {
                        for c in 0..*cols {
                            quads.push(UiQuad {
                                node_id: node.id,
                                x: x + c as f32 * (*slot_px + gap),
                                y: y + r as f32 * (*slot_px + gap),
                                w: *slot_px,
                                h: *slot_px,
                                color,
                                text: None,
                                font_size: 0.0,
                                focused,
                            });
                        }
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
}
