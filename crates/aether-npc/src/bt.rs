//! Deterministic AAA Behavior Tree runtime with Unreal-style observer aborts,
//! action/condition registry, and structured execution tracing.

use crate::blackboard::{Blackboard, BlackboardCondition, BlackboardKeyDecl};
use crate::math::{DeterministicRng, TraceHasher};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Floating-point tolerance for deterministic duration comparisons (`elapsed + EPS >= duration`).
const TIME_EPS: f64 = 1e-6;

/// Stable pre-order index of a node inside a compiled [`BehaviorTree`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct NodeId(pub usize);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Execution result returned by ticking a behavior tree node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    /// Node finished successfully.
    Success,
    /// Node failed or was rejected by a guard/cooldown/timeout.
    Failure,
    /// Node is still in progress and will resume on subsequent ticks.
    Running,
}

impl fmt::Display for NodeStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Running => "running",
        })
    }
}

/// Unreal-style observer abort policy for guard and condition decorators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbortMode {
    /// Evaluate only when entering the branch; never interrupt running nodes.
    #[default]
    None,
    /// While this subtree is running, abort it immediately if the condition becomes false.
    SelfBranch,
    /// While a lower-priority (right-hand) sibling is running, abort it and enter this branch
    /// when this guard becomes true (in a Selector) or fail the Sequence if an earlier guard
    /// becomes false.
    LowerPriority,
    /// Combine both [`Self::SelfBranch`] and [`Self::LowerPriority`].
    Both,
}

impl AbortMode {
    /// True when this mode aborts its own running subtree on condition failure.
    pub const fn aborts_self(self) -> bool {
        matches!(self, Self::SelfBranch | Self::Both)
    }

    /// True when this mode can preempt lower-priority sibling branches.
    pub const fn aborts_lower_priority(self) -> bool {
        matches!(self, Self::LowerPriority | Self::Both)
    }
}

impl fmt::Display for AbortMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::SelfBranch => "self_branch",
            Self::LowerPriority => "lower_priority",
            Self::Both => "both",
        })
    }
}

/// Completion policy for a [`BtNodeDef::Parallel`] composite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ParallelPolicy {
    /// Succeed when all children succeed; fail immediately when any child fails.
    #[default]
    RequireAll,
    /// Succeed immediately when any child succeeds; fail when all children fail.
    RequireOne,
    /// Succeed at `success_threshold` successes; fail at `failure_threshold` failures
    /// (or when remaining children can no longer reach `success_threshold`).
    Threshold {
        /// Minimum number of succeeding children required.
        success_threshold: usize,
        /// Number of failing children that immediately fails the parallel node.
        failure_threshold: usize,
    },
}

/// When a [`BtNodeDef::Cooldown`] decorator starts its lockout timer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CooldownTrigger {
    /// Start cooldown only when the child finishes with [`NodeStatus::Success`].
    #[default]
    OnSuccess,
    /// Start cooldown whenever the child finishes with either Success or Failure.
    OnFinish,
}

fn default_true() -> bool {
    true
}

fn default_params() -> serde_json::Value {
    serde_json::Value::Null
}

/// Serializable declarative behavior tree node definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BtNodeDef {
    /// Executes children left-to-right until one fails or all succeed.
    Sequence {
        /// Optional human-readable label for traces and dumps.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Ordered child nodes.
        children: Vec<BtNodeDef>,
    },
    /// Executes children left-to-right until one succeeds or all fail.
    Selector {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Ordered child nodes (leftmost = highest priority).
        children: Vec<BtNodeDef>,
    },
    /// Executes all children concurrently within each deterministic tick.
    Parallel {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Completion threshold policy.
        #[serde(default)]
        policy: ParallelPolicy,
        /// Child branches.
        children: Vec<BtNodeDef>,
    },
    /// Flips [`NodeStatus::Success`] and [`NodeStatus::Failure`]; preserves [`NodeStatus::Running`].
    Inverter {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Decorated child node.
        child: Box<BtNodeDef>,
    },
    /// Repeats its child `count` times (`None` = repeat until failure or abort),
    /// advancing at most one completed iteration per tick to guarantee bounded work.
    Repeater {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Number of iterations (`None` for infinite repeat). Must be `>= 1` when `Some`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count: Option<u32>,
        /// When true (default), a child Failure immediately fails the repeater.
        #[serde(default = "default_true")]
        stop_on_failure: bool,
        /// Decorated child node.
        child: Box<BtNodeDef>,
    },
    /// Prevents re-entry for `duration_secs` of simulation time after the child finishes.
    Cooldown {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Lockout duration in simulation seconds (must be finite and `> 0`).
        duration_secs: f32,
        /// Whether cooldown starts on success only or any terminal status.
        #[serde(default)]
        trigger: CooldownTrigger,
        /// Decorated child node.
        child: Box<BtNodeDef>,
    },
    /// Aborts a running child and returns [`NodeStatus::Failure`] if it exceeds `duration_secs`.
    Timeout {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Maximum allowed running duration in simulation seconds (must be finite and `> 0`).
        duration_secs: f32,
        /// Decorated child node.
        child: Box<BtNodeDef>,
    },
    /// Guard decorator evaluating a registered predicate from [`ActionRegistry`].
    Condition {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Name of the registered condition predicate.
        predicate: String,
        /// Optional JSON parameters passed to the predicate.
        #[serde(default = "default_params")]
        params: serde_json::Value,
        /// Observer abort mode.
        #[serde(default)]
        abort: AbortMode,
        /// Guarded child subtree.
        child: Box<BtNodeDef>,
    },
    /// Guard decorator evaluating a typed [`BlackboardCondition`] with observer abort support.
    BlackboardGuard {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Typed blackboard predicate.
        condition: BlackboardCondition,
        /// Observer abort mode.
        #[serde(default)]
        abort: AbortMode,
        /// Guarded child subtree.
        child: Box<BtNodeDef>,
    },
    /// Leaf invoking a registered action handler from [`ActionRegistry`].
    Action {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Action name in the registry.
        action: String,
        /// Optional JSON parameters forwarded to the action handler.
        #[serde(default = "default_params")]
        params: serde_json::Value,
    },
    /// Leaf checking a [`BlackboardCondition`] without wrapping a child.
    CheckBlackboard {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Typed blackboard predicate.
        condition: BlackboardCondition,
    },
    /// Leaf checking a registered condition predicate without wrapping a child.
    CheckCondition {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Registered predicate name.
        predicate: String,
        /// Optional JSON parameters.
        #[serde(default = "default_params")]
        params: serde_json::Value,
    },
    /// Built-in deterministic leaf that stays [`NodeStatus::Running`] for `duration_secs`,
    /// then returns [`NodeStatus::Success`].
    Wait {
        /// Optional human-readable label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Wait duration in simulation seconds (must be finite and `> 0`).
        duration_secs: f32,
    },
}

/// Context passed to registered condition predicates (read-only world/blackboard).
pub struct ConditionContext<'a, C = ()> {
    /// Node currently evaluating the condition.
    pub node_id: NodeId,
    /// Current tick counter (1-based).
    pub tick: u64,
    /// Accumulated deterministic simulation time in seconds.
    pub time_secs: f64,
    /// Read-only blackboard view.
    pub blackboard: &'a Blackboard,
    /// Read-only caller-supplied world/NPC context.
    pub world: &'a C,
}

/// Context passed to registered leaf action handlers.
pub struct TickContext<'a, C = ()> {
    /// Node currently executing.
    pub node_id: NodeId,
    /// Current tick counter (1-based).
    pub tick: u64,
    /// Fixed/step delta time in seconds for this tick.
    pub dt: f32,
    /// Accumulated deterministic simulation time in seconds.
    pub time_secs: f64,
    /// Simulation seconds elapsed since this node entered its current running activation.
    pub node_elapsed_secs: f64,
    /// Mutable blackboard.
    pub blackboard: &'a mut Blackboard,
    /// Mutable caller-supplied world/NPC context.
    pub world: &'a mut C,
    /// Deterministic seeded RNG belonging to this [`BtInstance`].
    pub rng: &'a mut DeterministicRng,
}

/// Lifecycle trait implemented by leaf actions registered in [`ActionRegistry`].
pub trait ActionHandler<C = ()> {
    /// Called once when the action transitions from inactive to active.
    fn on_enter(&self, _ctx: &mut TickContext<'_, C>, _params: &serde_json::Value) {}

    /// Called on every tick while this action executes.
    fn tick(&self, ctx: &mut TickContext<'_, C>, params: &serde_json::Value) -> NodeStatus;

    /// Called when an active running action is interrupted by an observer abort,
    /// timeout, or parent parallel completion.
    fn on_abort(&self, _ctx: &mut TickContext<'_, C>, _params: &serde_json::Value) {}

    /// Called once when the action completes normally with `Success` or `Failure`.
    fn on_exit(
        &self,
        _ctx: &mut TickContext<'_, C>,
        _params: &serde_json::Value,
        _status: NodeStatus,
    ) {
    }
}

/// Predicate trait for [`BtNodeDef::Condition`] and [`BtNodeDef::CheckCondition`].
pub trait ConditionHandler<C = ()> {
    /// Evaluate the condition without mutating world state.
    fn evaluate(&self, ctx: &ConditionContext<'_, C>, params: &serde_json::Value) -> bool;
}

struct FnActionHandler<F>(F);

impl<C, F> ActionHandler<C> for FnActionHandler<F>
where
    F: Fn(&mut TickContext<'_, C>, &serde_json::Value) -> NodeStatus,
{
    fn tick(&self, ctx: &mut TickContext<'_, C>, params: &serde_json::Value) -> NodeStatus {
        (self.0)(ctx, params)
    }
}

struct FnConditionHandler<F>(F);

impl<C, F> ConditionHandler<C> for FnConditionHandler<F>
where
    F: Fn(&ConditionContext<'_, C>, &serde_json::Value) -> bool,
{
    fn evaluate(&self, ctx: &ConditionContext<'_, C>, params: &serde_json::Value) -> bool {
        (self.0)(ctx, params)
    }
}

/// Registry mapping symbolic action and condition names to Rust implementations.
pub struct ActionRegistry<C = ()> {
    actions: BTreeMap<String, Box<dyn ActionHandler<C>>>,
    conditions: BTreeMap<String, Box<dyn ConditionHandler<C>>>,
}

impl<C> Default for ActionRegistry<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> ActionRegistry<C> {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            actions: BTreeMap::new(),
            conditions: BTreeMap::new(),
        }
    }

    /// Register a full lifecycle [`ActionHandler`].
    pub fn register_action<H>(&mut self, name: impl Into<String>, handler: H)
    where
        H: ActionHandler<C> + 'static,
    {
        self.actions.insert(name.into(), Box::new(handler));
    }

    /// Register a closure-based action handler.
    pub fn register_action_fn<F>(&mut self, name: impl Into<String>, f: F)
    where
        F: Fn(&mut TickContext<'_, C>, &serde_json::Value) -> NodeStatus + 'static,
    {
        self.actions
            .insert(name.into(), Box::new(FnActionHandler(f)));
    }

    /// Register a [`ConditionHandler`].
    pub fn register_condition<H>(&mut self, name: impl Into<String>, handler: H)
    where
        H: ConditionHandler<C> + 'static,
    {
        self.conditions.insert(name.into(), Box::new(handler));
    }

    /// Register a closure-based condition predicate.
    pub fn register_condition_fn<F>(&mut self, name: impl Into<String>, f: F)
    where
        F: Fn(&ConditionContext<'_, C>, &serde_json::Value) -> bool + 'static,
    {
        self.conditions
            .insert(name.into(), Box::new(FnConditionHandler(f)));
    }

    /// True if an action with `name` is registered.
    pub fn has_action(&self, name: &str) -> bool {
        self.actions.contains_key(name)
    }

    /// True if a condition predicate with `name` is registered.
    pub fn has_condition(&self, name: &str) -> bool {
        self.conditions.contains_key(name)
    }

    /// Registered action names in deterministic sorted order.
    pub fn action_names(&self) -> Vec<&str> {
        self.actions.keys().map(String::as_str).collect()
    }

    /// Registered condition names in deterministic sorted order.
    pub fn condition_names(&self) -> Vec<&str> {
        self.conditions.keys().map(String::as_str).collect()
    }
}

/// Internal compiled node kind stored inside [`BehaviorTree`].
#[derive(Clone, Debug)]
enum CompiledKind {
    Sequence {
        children: Vec<NodeId>,
    },
    Selector {
        children: Vec<NodeId>,
    },
    Parallel {
        policy: ParallelPolicy,
        children: Vec<NodeId>,
    },
    Inverter {
        child: NodeId,
    },
    Repeater {
        count: Option<u32>,
        stop_on_failure: bool,
        child: NodeId,
    },
    Cooldown {
        duration_secs: f32,
        trigger: CooldownTrigger,
        child: NodeId,
    },
    Timeout {
        duration_secs: f32,
        child: NodeId,
    },
    Condition {
        predicate: String,
        params: serde_json::Value,
        abort: AbortMode,
        child: NodeId,
    },
    BlackboardGuard {
        condition: BlackboardCondition,
        abort: AbortMode,
        child: NodeId,
    },
    Action {
        action: String,
        params: serde_json::Value,
    },
    CheckBlackboard {
        condition: BlackboardCondition,
    },
    CheckCondition {
        predicate: String,
        params: serde_json::Value,
    },
    Wait {
        duration_secs: f32,
    },
}

#[derive(Clone, Debug)]
struct CompiledNode {
    id: NodeId,
    name: String,
    kind: CompiledKind,
}

impl CompiledNode {
    fn kind_label(&self) -> &'static str {
        match &self.kind {
            CompiledKind::Sequence { .. } => "sequence",
            CompiledKind::Selector { .. } => "selector",
            CompiledKind::Parallel { .. } => "parallel",
            CompiledKind::Inverter { .. } => "inverter",
            CompiledKind::Repeater { .. } => "repeater",
            CompiledKind::Cooldown { .. } => "cooldown",
            CompiledKind::Timeout { .. } => "timeout",
            CompiledKind::Condition { .. } => "condition",
            CompiledKind::BlackboardGuard { .. } => "blackboard_guard",
            CompiledKind::Action { .. } => "action",
            CompiledKind::CheckBlackboard { .. } => "check_blackboard",
            CompiledKind::CheckCondition { .. } => "check_condition",
            CompiledKind::Wait { .. } => "wait",
        }
    }
}

/// Immutable compiled behavior tree shareable across any number of [`BtInstance`] runtimes.
#[derive(Clone, Debug)]
pub struct BehaviorTree {
    name: String,
    blackboard_schema: Vec<BlackboardKeyDecl>,
    nodes: Vec<CompiledNode>,
    root: NodeId,
}

impl BehaviorTree {
    /// Compile a [`BtNodeDef`] into a flat pre-order arena.
    pub fn from_root(name: impl Into<String>, root: &BtNodeDef) -> Self {
        Self::from_parts(name, Vec::new(), root)
    }

    /// Compile a tree together with declared blackboard key schemas.
    pub fn from_parts(
        name: impl Into<String>,
        blackboard_schema: Vec<BlackboardKeyDecl>,
        root_def: &BtNodeDef,
    ) -> Self {
        let mut nodes = Vec::new();
        let root = compile_rec(root_def, &mut nodes);
        Self {
            name: name.into(),
            blackboard_schema,
            nodes,
            root,
        }
    }

    /// Tree name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Declared blackboard keys attached to this tree.
    pub fn blackboard_schema(&self) -> &[BlackboardKeyDecl] {
        &self.blackboard_schema
    }

    /// Total compiled node count.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Root node id (always `NodeId(0)`).
    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Create a fresh [`BtInstance`] sized for this tree with the given RNG seed.
    pub fn instantiate(&self, seed: u64) -> BtInstance {
        BtInstance::new(self, seed)
    }

    /// Create a [`Blackboard`] initialized from this tree's declared key schemas.
    pub fn create_blackboard(&self) -> Result<Blackboard, crate::blackboard::BlackboardError> {
        Blackboard::from_declarations(&self.blackboard_schema)
    }

    /// Dump the static tree topology as indented text for debugger tools.
    pub fn dump_text(&self) -> String {
        let mut out = format!(
            "BehaviorTree {:?} ({} nodes)\n",
            self.name,
            self.nodes.len()
        );
        self.dump_node(self.root, None, 0, &mut out);
        out
    }

    /// Dump the tree topology annotated with live [`BtInstance`] runtime state.
    pub fn dump_text_with_state(&self, instance: &BtInstance) -> String {
        let mut out = format!(
            "BehaviorTree {:?} (tick={}, t={:.2}s, {} nodes)\n",
            self.name,
            instance.tick_count(),
            instance.time_secs(),
            self.nodes.len()
        );
        self.dump_node(self.root, Some(instance), 0, &mut out);
        out
    }

    fn dump_node(&self, id: NodeId, instance: Option<&BtInstance>, depth: usize, out: &mut String) {
        let node = &self.nodes[id.0];
        for _ in 0..depth {
            out.push_str("  ");
        }
        out.push_str(&format!(
            "[{}] {} {:?}",
            node.id,
            node.kind_label(),
            node.name
        ));
        match &node.kind {
            CompiledKind::Parallel { policy, .. } => {
                out.push_str(&format!(" policy={policy:?}"));
            }
            CompiledKind::Repeater {
                count,
                stop_on_failure,
                ..
            } => {
                out.push_str(&format!(
                    " count={count:?} stop_on_failure={stop_on_failure}"
                ));
            }
            CompiledKind::Cooldown {
                duration_secs,
                trigger,
                ..
            } => {
                out.push_str(&format!(
                    " duration={duration_secs:.2}s trigger={trigger:?}"
                ));
            }
            CompiledKind::Timeout { duration_secs, .. } => {
                out.push_str(&format!(" duration={duration_secs:.2}s"));
            }
            CompiledKind::Condition {
                predicate, abort, ..
            } => {
                out.push_str(&format!(" pred={predicate:?} abort={abort}"));
            }
            CompiledKind::BlackboardGuard {
                condition, abort, ..
            } => {
                out.push_str(&format!(" cond=({condition}) abort={abort}"));
            }
            CompiledKind::Action { action, .. } => {
                out.push_str(&format!(" action={action:?}"));
            }
            CompiledKind::CheckBlackboard { condition } => {
                out.push_str(&format!(" cond=({condition})"));
            }
            CompiledKind::CheckCondition { predicate, .. } => {
                out.push_str(&format!(" pred={predicate:?}"));
            }
            CompiledKind::Wait { duration_secs } => {
                out.push_str(&format!(" duration={duration_secs:.2}s"));
            }
            CompiledKind::Sequence { .. }
            | CompiledKind::Selector { .. }
            | CompiledKind::Inverter { .. } => {}
        }

        if let Some(inst) = instance {
            if let Some(st) = inst.states.get(id.0) {
                if st.active {
                    out.push_str(" [RUNNING]");
                } else if let Some(last) = st.last_status {
                    out.push_str(&format!(" [last={last}]"));
                }
                if let Some(until) = st.cooldown_until {
                    let rem = (until - inst.time_secs).max(0.0);
                    if rem > TIME_EPS {
                        out.push_str(&format!(" [cd={rem:.2}s]"));
                    }
                }
            }
        }
        out.push('\n');

        match &node.kind {
            CompiledKind::Sequence { children }
            | CompiledKind::Selector { children }
            | CompiledKind::Parallel { children, .. } => {
                for &child in children {
                    self.dump_node(child, instance, depth + 1, out);
                }
            }
            CompiledKind::Inverter { child }
            | CompiledKind::Repeater { child, .. }
            | CompiledKind::Cooldown { child, .. }
            | CompiledKind::Timeout { child, .. }
            | CompiledKind::Condition { child, .. }
            | CompiledKind::BlackboardGuard { child, .. } => {
                self.dump_node(*child, instance, depth + 1, out);
            }
            CompiledKind::Action { .. }
            | CompiledKind::CheckBlackboard { .. }
            | CompiledKind::CheckCondition { .. }
            | CompiledKind::Wait { .. } => {}
        }
    }
}

fn compile_rec(def: &BtNodeDef, nodes: &mut Vec<CompiledNode>) -> NodeId {
    let id = NodeId(nodes.len());
    // Push placeholder to preserve pre-order DFS numbering (left-to-right priority == increasing NodeId).
    nodes.push(CompiledNode {
        id,
        name: String::new(),
        kind: CompiledKind::Wait { duration_secs: 0.0 },
    });

    let (name, kind) = match def {
        BtNodeDef::Sequence { name, children } => {
            let compiled = children.iter().map(|c| compile_rec(c, nodes)).collect();
            (
                name.clone().unwrap_or_else(|| format!("sequence_{}", id.0)),
                CompiledKind::Sequence { children: compiled },
            )
        }
        BtNodeDef::Selector { name, children } => {
            let compiled = children.iter().map(|c| compile_rec(c, nodes)).collect();
            (
                name.clone().unwrap_or_else(|| format!("selector_{}", id.0)),
                CompiledKind::Selector { children: compiled },
            )
        }
        BtNodeDef::Parallel {
            name,
            policy,
            children,
        } => {
            let compiled = children.iter().map(|c| compile_rec(c, nodes)).collect();
            (
                name.clone().unwrap_or_else(|| format!("parallel_{}", id.0)),
                CompiledKind::Parallel {
                    policy: *policy,
                    children: compiled,
                },
            )
        }
        BtNodeDef::Inverter { name, child } => {
            let c = compile_rec(child, nodes);
            (
                name.clone().unwrap_or_else(|| format!("inverter_{}", id.0)),
                CompiledKind::Inverter { child: c },
            )
        }
        BtNodeDef::Repeater {
            name,
            count,
            stop_on_failure,
            child,
        } => {
            let c = compile_rec(child, nodes);
            (
                name.clone().unwrap_or_else(|| format!("repeater_{}", id.0)),
                CompiledKind::Repeater {
                    count: *count,
                    stop_on_failure: *stop_on_failure,
                    child: c,
                },
            )
        }
        BtNodeDef::Cooldown {
            name,
            duration_secs,
            trigger,
            child,
        } => {
            let c = compile_rec(child, nodes);
            (
                name.clone().unwrap_or_else(|| format!("cooldown_{}", id.0)),
                CompiledKind::Cooldown {
                    duration_secs: *duration_secs,
                    trigger: *trigger,
                    child: c,
                },
            )
        }
        BtNodeDef::Timeout {
            name,
            duration_secs,
            child,
        } => {
            let c = compile_rec(child, nodes);
            (
                name.clone().unwrap_or_else(|| format!("timeout_{}", id.0)),
                CompiledKind::Timeout {
                    duration_secs: *duration_secs,
                    child: c,
                },
            )
        }
        BtNodeDef::Condition {
            name,
            predicate,
            params,
            abort,
            child,
        } => {
            let c = compile_rec(child, nodes);
            (
                name.clone()
                    .unwrap_or_else(|| format!("cond_{predicate}_{}", id.0)),
                CompiledKind::Condition {
                    predicate: predicate.clone(),
                    params: params.clone(),
                    abort: *abort,
                    child: c,
                },
            )
        }
        BtNodeDef::BlackboardGuard {
            name,
            condition,
            abort,
            child,
        } => {
            let c = compile_rec(child, nodes);
            (
                name.clone()
                    .unwrap_or_else(|| format!("guard_{}_{}", condition.key(), id.0)),
                CompiledKind::BlackboardGuard {
                    condition: condition.clone(),
                    abort: *abort,
                    child: c,
                },
            )
        }
        BtNodeDef::Action {
            name,
            action,
            params,
        } => (
            name.clone().unwrap_or_else(|| action.clone()),
            CompiledKind::Action {
                action: action.clone(),
                params: params.clone(),
            },
        ),
        BtNodeDef::CheckBlackboard { name, condition } => (
            name.clone()
                .unwrap_or_else(|| format!("check_{}_{}", condition.key(), id.0)),
            CompiledKind::CheckBlackboard {
                condition: condition.clone(),
            },
        ),
        BtNodeDef::CheckCondition {
            name,
            predicate,
            params,
        } => (
            name.clone().unwrap_or_else(|| predicate.clone()),
            CompiledKind::CheckCondition {
                predicate: predicate.clone(),
                params: params.clone(),
            },
        ),
        BtNodeDef::Wait {
            name,
            duration_secs,
        } => (
            name.clone().unwrap_or_else(|| format!("wait_{}", id.0)),
            CompiledKind::Wait {
                duration_secs: *duration_secs,
            },
        ),
    };

    nodes[id.0] = CompiledNode { id, name, kind };
    id
}

/// Cause recorded whenever a running node or subtree is aborted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum AbortReason {
    /// A guard with `SelfBranch` or `Both` became false while running.
    ObserverSelf,
    /// A higher-priority sibling guard with `LowerPriority` or `Both` preempted this branch.
    ObserverLowerPriority {
        /// Higher-priority node that triggered the preemption.
        by_node: NodeId,
    },
    /// An enclosing [`BtNodeDef::Timeout`] expired.
    Timeout,
    /// An enclosing [`BtNodeDef::Parallel`] reached a terminal policy result.
    ParallelFinished,
    /// Caller explicitly invoked [`BtInstance::abort_all`].
    Manual,
}

impl fmt::Display for AbortReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ObserverSelf => write!(f, "observer_self"),
            Self::ObserverLowerPriority { by_node } => {
                write!(f, "observer_lower_priority(by={by_node})")
            }
            Self::Timeout => write!(f, "timeout"),
            Self::ParallelFinished => write!(f, "parallel_finished"),
            Self::Manual => write!(f, "manual"),
        }
    }
}

/// Detailed trace event emitted during deterministic BT execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TraceEventKind {
    /// Node entered a fresh execution.
    Entered,
    /// Node completed a tick with `status`.
    Ticked {
        /// Status produced on this tick.
        status: NodeStatus,
    },
    /// Node finished normally (`Success` or `Failure`).
    Exited {
        /// Terminal status.
        status: NodeStatus,
    },
    /// Node was interrupted while running.
    Aborted {
        /// Cause of interruption.
        reason: AbortReason,
    },
    /// Guard/condition evaluated during entry or observer re-evaluation.
    GuardChecked {
        /// Evaluation result.
        passed: bool,
        /// Configured abort mode.
        abort: AbortMode,
    },
    /// A running branch was preempted by a higher-priority sibling.
    Preempted {
        /// Sibling branch taking over execution.
        by_node: NodeId,
    },
}

/// Single timestamped entry inside [`BtTrace`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtTraceEvent {
    /// 1-based simulation tick number.
    pub tick: u64,
    /// Quantized simulation time in milliseconds for deterministic cross-platform equality.
    pub time_ms: u64,
    /// Node identifier.
    pub node_id: NodeId,
    /// Node display name.
    pub node_name: String,
    /// Node kind label.
    pub node_kind: String,
    /// Event payload.
    pub kind: TraceEventKind,
}

/// Deterministic debugger execution trace for a [`BtInstance`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtTrace {
    events: Vec<BtTraceEvent>,
}

impl BtTrace {
    /// Empty trace buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Recorded events in exact deterministic execution order.
    pub fn events(&self) -> &[BtTraceEvent] {
        &self.events
    }

    /// Clear all recorded events.
    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// Record an event directly (used internally by [`BtInstance`]).
    fn push(&mut self, event: BtTraceEvent) {
        self.events.push(event);
    }

    /// Deterministic 64-bit FNV-1a hash of the full trace history.
    pub fn hash(&self) -> u64 {
        let mut h = TraceHasher::new();
        h.feed_u64(self.events.len() as u64);
        for ev in &self.events {
            h.feed_u64(ev.tick);
            h.feed_u64(ev.time_ms);
            h.feed_u64(ev.node_id.0 as u64);
            h.feed_str(&ev.node_name);
            h.feed_str(&ev.node_kind);
            match &ev.kind {
                TraceEventKind::Entered => h.feed_u8(1),
                TraceEventKind::Ticked { status } => {
                    h.feed_u8(2);
                    h.feed_u8(status_tag(*status));
                }
                TraceEventKind::Exited { status } => {
                    h.feed_u8(3);
                    h.feed_u8(status_tag(*status));
                }
                TraceEventKind::Aborted { reason } => {
                    h.feed_u8(4);
                    feed_abort_reason(&mut h, *reason);
                }
                TraceEventKind::GuardChecked { passed, abort } => {
                    h.feed_u8(5);
                    h.feed_u8(u8::from(*passed));
                    h.feed_u8(abort_mode_tag(*abort));
                }
                TraceEventKind::Preempted { by_node } => {
                    h.feed_u8(6);
                    h.feed_u64(by_node.0 as u64);
                }
            }
        }
        h.finish()
    }

    /// 16-character lowercase hexadecimal digest of [`Self::hash`].
    pub fn hash_hex(&self) -> String {
        format!("{:016x}", self.hash())
    }

    /// Render a readable multi-line execution log for debugging and test inspection.
    pub fn dump_text(&self) -> String {
        let mut out = String::new();
        for ev in &self.events {
            out.push_str(&format!(
                "t{:04} ({:>6}ms) [{}] {}:{} -> ",
                ev.tick, ev.time_ms, ev.node_id, ev.node_kind, ev.node_name
            ));
            match &ev.kind {
                TraceEventKind::Entered => out.push_str("ENTER"),
                TraceEventKind::Ticked { status } => out.push_str(&format!("TICK({status})")),
                TraceEventKind::Exited { status } => out.push_str(&format!("EXIT({status})")),
                TraceEventKind::Aborted { reason } => out.push_str(&format!("ABORT({reason})")),
                TraceEventKind::GuardChecked { passed, abort } => {
                    out.push_str(&format!("GUARD(passed={passed}, abort={abort})"));
                }
                TraceEventKind::Preempted { by_node } => {
                    out.push_str(&format!("PREEMPTED(by={by_node})"));
                }
            }
            out.push('\n');
        }
        out
    }
}

fn status_tag(status: NodeStatus) -> u8 {
    match status {
        NodeStatus::Success => 1,
        NodeStatus::Failure => 2,
        NodeStatus::Running => 3,
    }
}

fn abort_mode_tag(mode: AbortMode) -> u8 {
    match mode {
        AbortMode::None => 0,
        AbortMode::SelfBranch => 1,
        AbortMode::LowerPriority => 2,
        AbortMode::Both => 3,
    }
}

fn feed_abort_reason(h: &mut TraceHasher, reason: AbortReason) {
    match reason {
        AbortReason::ObserverSelf => h.feed_u8(1),
        AbortReason::ObserverLowerPriority { by_node } => {
            h.feed_u8(2);
            h.feed_u64(by_node.0 as u64);
        }
        AbortReason::Timeout => h.feed_u8(3),
        AbortReason::ParallelFinished => h.feed_u8(4),
        AbortReason::Manual => h.feed_u8(5),
    }
}

#[derive(Clone, Debug, Default)]
struct NodeRuntime {
    active: bool,
    elapsed_secs: f64,
    running_child: Option<usize>,
    parallel_statuses: Vec<Option<NodeStatus>>,
    repeat_count: u32,
    cooldown_until: Option<f64>,
    last_status: Option<NodeStatus>,
}

/// Per-NPC execution state for a compiled [`BehaviorTree`].
#[derive(Clone, Debug)]
pub struct BtInstance {
    states: Vec<NodeRuntime>,
    tick_count: u64,
    time_secs: f64,
    rng: DeterministicRng,
    trace_enabled: bool,
    trace: BtTrace,
}

impl BtInstance {
    /// Allocate execution state for `tree` using a fixed deterministic RNG `seed`.
    pub fn new(tree: &BehaviorTree, seed: u64) -> Self {
        Self {
            states: vec![NodeRuntime::default(); tree.node_count()],
            tick_count: 0,
            time_secs: 0.0,
            rng: DeterministicRng::new(seed),
            trace_enabled: false,
            trace: BtTrace::new(),
        }
    }

    /// Enable or disable execution trace recording.
    pub fn set_tracing(&mut self, enabled: bool) {
        self.trace_enabled = enabled;
    }

    /// Inspect recorded execution trace.
    pub fn trace(&self) -> &BtTrace {
        &self.trace
    }

    /// Clear recorded trace events while preserving runtime execution state.
    pub fn clear_trace(&mut self) {
        self.trace.clear();
    }

    /// Number of completed ticks.
    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    /// Accumulated deterministic simulation time in seconds.
    pub fn time_secs(&self) -> f64 {
        self.time_secs
    }

    /// True if `node_id` is currently running.
    pub fn is_active(&self, node_id: NodeId) -> bool {
        self.states.get(node_id.0).is_some_and(|s| s.active)
    }

    /// Advance the tree by one deterministic tick of `dt` seconds.
    ///
    /// Non-finite or negative `dt` is clamped to `0.0`.
    pub fn tick<C>(
        &mut self,
        tree: &BehaviorTree,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        if self.states.len() != tree.node_count() {
            self.states = vec![NodeRuntime::default(); tree.node_count()];
        }
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.tick_count = self.tick_count.saturating_add(1);
        self.time_secs += f64::from(dt);
        self.tick_node(tree, tree.root(), registry, blackboard, world, dt)
    }

    /// Explicitly abort any currently running nodes in the tree.
    pub fn abort_all<C>(
        &mut self,
        tree: &BehaviorTree,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
    ) {
        if self.states.len() == tree.node_count() {
            self.abort_subtree(
                tree,
                tree.root(),
                AbortReason::Manual,
                registry,
                blackboard,
                world,
            );
        }
    }

    fn record(&mut self, node: &CompiledNode, kind: TraceEventKind) {
        if self.trace_enabled {
            let time_ms = (self.time_secs * 1000.0).round().max(0.0) as u64;
            self.trace.push(BtTraceEvent {
                tick: self.tick_count,
                time_ms,
                node_id: node.id,
                node_name: node.name.clone(),
                node_kind: node.kind_label().to_string(),
                kind,
            });
        }
    }

    fn eval_condition<C>(
        &self,
        node_id: NodeId,
        predicate: &str,
        params: &serde_json::Value,
        registry: &ActionRegistry<C>,
        blackboard: &Blackboard,
        world: &C,
    ) -> bool {
        let Some(handler) = registry.conditions.get(predicate) else {
            return false;
        };
        let ctx = ConditionContext {
            node_id,
            tick: self.tick_count,
            time_secs: self.time_secs,
            blackboard,
            world,
        };
        handler.evaluate(&ctx, params)
    }

    /// Returns true if a higher-priority sibling branch in a `Selector` has an active
    /// `LowerPriority`/`Both` guard that now passes and should preempt a running lower-priority branch.
    fn can_preempt_lower_priority<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &Blackboard,
        world: &C,
    ) -> bool {
        let node = &tree.nodes[node_id.0];
        match &node.kind {
            CompiledKind::BlackboardGuard {
                condition,
                abort,
                child,
            } => {
                let passed = condition.evaluate(blackboard);
                if abort.aborts_lower_priority() {
                    self.record(
                        node,
                        TraceEventKind::GuardChecked {
                            passed,
                            abort: *abort,
                        },
                    );
                }
                if !passed {
                    return false;
                }
                if abort.aborts_lower_priority() {
                    self.leading_guards_pass(tree, *child, registry, blackboard, world)
                } else {
                    self.can_preempt_lower_priority(tree, *child, registry, blackboard, world)
                }
            }
            CompiledKind::Condition {
                predicate,
                params,
                abort,
                child,
            } => {
                let passed =
                    self.eval_condition(node_id, predicate, params, registry, blackboard, world);
                if abort.aborts_lower_priority() {
                    self.record(
                        node,
                        TraceEventKind::GuardChecked {
                            passed,
                            abort: *abort,
                        },
                    );
                }
                if !passed {
                    return false;
                }
                if abort.aborts_lower_priority() {
                    self.leading_guards_pass(tree, *child, registry, blackboard, world)
                } else {
                    self.can_preempt_lower_priority(tree, *child, registry, blackboard, world)
                }
            }
            CompiledKind::Cooldown { child, .. } => {
                if self.is_on_cooldown(node_id) {
                    return false;
                }
                self.can_preempt_lower_priority(tree, *child, registry, blackboard, world)
            }
            CompiledKind::Selector { children } => children
                .iter()
                .any(|&c| self.can_preempt_lower_priority(tree, c, registry, blackboard, world)),
            CompiledKind::Sequence { children } => children.first().is_some_and(|&first| {
                self.can_preempt_lower_priority(tree, first, registry, blackboard, world)
            }),
            CompiledKind::Inverter { child }
            | CompiledKind::Repeater { child, .. }
            | CompiledKind::Timeout { child, .. } => {
                self.can_preempt_lower_priority(tree, *child, registry, blackboard, world)
            }
            CompiledKind::Parallel { .. }
            | CompiledKind::Action { .. }
            | CompiledKind::CheckBlackboard { .. }
            | CompiledKind::CheckCondition { .. }
            | CompiledKind::Wait { .. } => false,
        }
    }

    /// Checks stacked leading decorators (guards and cooldowns) beneath a preempting guard so
    /// we do not spuriously abort a running lower-priority sibling when an inner guard or cooldown blocks entry.
    fn leading_guards_pass<C>(
        &self,
        tree: &BehaviorTree,
        node_id: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &Blackboard,
        world: &C,
    ) -> bool {
        let node = &tree.nodes[node_id.0];
        match &node.kind {
            CompiledKind::BlackboardGuard {
                condition, child, ..
            } => {
                condition.evaluate(blackboard)
                    && self.leading_guards_pass(tree, *child, registry, blackboard, world)
            }
            CompiledKind::Condition {
                predicate,
                params,
                child,
                ..
            } => {
                self.eval_condition(node_id, predicate, params, registry, blackboard, world)
                    && self.leading_guards_pass(tree, *child, registry, blackboard, world)
            }
            CompiledKind::Cooldown { child, .. } => {
                !self.is_on_cooldown(node_id)
                    && self.leading_guards_pass(tree, *child, registry, blackboard, world)
            }
            _ => true,
        }
    }

    /// Returns true if an earlier child inside a running `Sequence` has a `LowerPriority`/`Both`
    /// guard whose condition has become false and must abort subsequent sequence steps.
    fn sequence_prefix_guard_failed<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &Blackboard,
        world: &C,
    ) -> bool {
        let node = &tree.nodes[node_id.0];
        match &node.kind {
            CompiledKind::BlackboardGuard {
                condition,
                abort,
                child,
            } => {
                if abort.aborts_lower_priority() {
                    let passed = condition.evaluate(blackboard);
                    self.record(
                        node,
                        TraceEventKind::GuardChecked {
                            passed,
                            abort: *abort,
                        },
                    );
                    if !passed {
                        return true;
                    }
                }
                self.sequence_prefix_guard_failed(tree, *child, registry, blackboard, world)
            }
            CompiledKind::Condition {
                predicate,
                params,
                abort,
                child,
            } => {
                if abort.aborts_lower_priority() {
                    let passed = self
                        .eval_condition(node_id, predicate, params, registry, blackboard, world);
                    self.record(
                        node,
                        TraceEventKind::GuardChecked {
                            passed,
                            abort: *abort,
                        },
                    );
                    if !passed {
                        return true;
                    }
                }
                self.sequence_prefix_guard_failed(tree, *child, registry, blackboard, world)
            }
            _ => false,
        }
    }

    fn is_on_cooldown(&self, node_id: NodeId) -> bool {
        self.states[node_id.0]
            .cooldown_until
            .is_some_and(|until| self.time_secs + TIME_EPS < until)
    }

    fn abort_subtree<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        reason: AbortReason,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
    ) {
        if !self.states[node_id.0].active {
            return;
        }
        let node = &tree.nodes[node_id.0];
        match &node.kind {
            CompiledKind::Sequence { children }
            | CompiledKind::Selector { children }
            | CompiledKind::Parallel { children, .. } => {
                for &child in children {
                    self.abort_subtree(tree, child, reason, registry, blackboard, world);
                }
            }
            CompiledKind::Inverter { child }
            | CompiledKind::Repeater { child, .. }
            | CompiledKind::Cooldown { child, .. }
            | CompiledKind::Timeout { child, .. }
            | CompiledKind::Condition { child, .. }
            | CompiledKind::BlackboardGuard { child, .. } => {
                self.abort_subtree(tree, *child, reason, registry, blackboard, world);
            }
            CompiledKind::Action { action, params } => {
                if let Some(handler) = registry.actions.get(action) {
                    let elapsed = self.states[node_id.0].elapsed_secs;
                    let mut ctx = TickContext {
                        node_id,
                        tick: self.tick_count,
                        dt: 0.0,
                        time_secs: self.time_secs,
                        node_elapsed_secs: elapsed,
                        blackboard,
                        world,
                        rng: &mut self.rng,
                    };
                    handler.on_abort(&mut ctx, params);
                }
            }
            CompiledKind::CheckBlackboard { .. }
            | CompiledKind::CheckCondition { .. }
            | CompiledKind::Wait { .. } => {}
        }

        let st = &mut self.states[node_id.0];
        st.active = false;
        st.elapsed_secs = 0.0;
        st.running_child = None;
        st.parallel_statuses.clear();
        st.repeat_count = 0;
        st.last_status = None;
        self.record(node, TraceEventKind::Aborted { reason });
    }

    fn tick_node<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let node = &tree.nodes[node_id.0];
        let was_active = self.states[node_id.0].active;
        if !was_active {
            self.states[node_id.0].active = true;
            self.states[node_id.0].elapsed_secs = 0.0;
            self.record(node, TraceEventKind::Entered);
        }

        let status = match &node.kind {
            CompiledKind::Sequence { children } => {
                self.tick_sequence(tree, node_id, children, registry, blackboard, world, dt)
            }
            CompiledKind::Selector { children } => {
                self.tick_selector(tree, node_id, children, registry, blackboard, world, dt)
            }
            CompiledKind::Parallel { policy, children } => self.tick_parallel(
                tree, node_id, *policy, children, registry, blackboard, world, dt,
            ),
            CompiledKind::Inverter { child } => {
                match self.tick_node(tree, *child, registry, blackboard, world, dt) {
                    NodeStatus::Success => NodeStatus::Failure,
                    NodeStatus::Failure => NodeStatus::Success,
                    NodeStatus::Running => NodeStatus::Running,
                }
            }
            CompiledKind::Repeater {
                count,
                stop_on_failure,
                child,
            } => self.tick_repeater(
                tree,
                node_id,
                *count,
                *stop_on_failure,
                *child,
                registry,
                blackboard,
                world,
                dt,
            ),
            CompiledKind::Cooldown {
                duration_secs,
                trigger,
                child,
            } => self.tick_cooldown(
                tree,
                node_id,
                was_active,
                *duration_secs,
                *trigger,
                *child,
                registry,
                blackboard,
                world,
                dt,
            ),
            CompiledKind::Timeout {
                duration_secs,
                child,
            } => self.tick_timeout(
                tree,
                node_id,
                *duration_secs,
                *child,
                registry,
                blackboard,
                world,
                dt,
            ),
            CompiledKind::Condition {
                predicate,
                params,
                abort,
                child,
            } => self.tick_guard_condition(
                tree, node_id, was_active, predicate, params, *abort, *child, registry, blackboard,
                world, dt,
            ),
            CompiledKind::BlackboardGuard {
                condition,
                abort,
                child,
            } => self.tick_blackboard_guard(
                tree, node_id, was_active, condition, *abort, *child, registry, blackboard, world,
                dt,
            ),
            CompiledKind::Action { action, params } => self.tick_action(
                node_id, was_active, action, params, registry, blackboard, world, dt,
            ),
            CompiledKind::CheckBlackboard { condition } => {
                if condition.evaluate(blackboard) {
                    NodeStatus::Success
                } else {
                    NodeStatus::Failure
                }
            }
            CompiledKind::CheckCondition { predicate, params } => {
                if self.eval_condition(node_id, predicate, params, registry, blackboard, world) {
                    NodeStatus::Success
                } else {
                    NodeStatus::Failure
                }
            }
            CompiledKind::Wait { duration_secs } => {
                self.states[node_id.0].elapsed_secs += f64::from(dt);
                if self.states[node_id.0].elapsed_secs + TIME_EPS >= f64::from(*duration_secs) {
                    NodeStatus::Success
                } else {
                    NodeStatus::Running
                }
            }
        };

        self.states[node_id.0].last_status = Some(status);
        self.record(node, TraceEventKind::Ticked { status });

        if status != NodeStatus::Running {
            let st = &mut self.states[node_id.0];
            st.active = false;
            st.elapsed_secs = 0.0;
            st.running_child = None;
            st.parallel_statuses.clear();
            st.repeat_count = 0;
            self.record(node, TraceEventKind::Exited { status });
        }

        status
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_sequence<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        children: &[NodeId],
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let start_idx = if let Some(running_idx) = self.states[node_id.0].running_child {
            for &earlier in &children[..running_idx] {
                if self.sequence_prefix_guard_failed(tree, earlier, registry, blackboard, world) {
                    let running_node = children[running_idx];
                    self.record(
                        &tree.nodes[running_node.0],
                        TraceEventKind::Preempted { by_node: earlier },
                    );
                    self.abort_subtree(
                        tree,
                        running_node,
                        AbortReason::ObserverLowerPriority { by_node: earlier },
                        registry,
                        blackboard,
                        world,
                    );
                    self.states[node_id.0].running_child = None;
                    return NodeStatus::Failure;
                }
            }
            running_idx
        } else {
            0
        };

        for (offset, &child) in children[start_idx..].iter().enumerate() {
            let idx = start_idx + offset;
            match self.tick_node(tree, child, registry, blackboard, world, dt) {
                NodeStatus::Success => {}
                NodeStatus::Failure => {
                    self.states[node_id.0].running_child = None;
                    return NodeStatus::Failure;
                }
                NodeStatus::Running => {
                    self.states[node_id.0].running_child = Some(idx);
                    return NodeStatus::Running;
                }
            }
        }
        self.states[node_id.0].running_child = None;
        NodeStatus::Success
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_selector<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        children: &[NodeId],
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let mut start_idx = self.states[node_id.0].running_child.unwrap_or(0);

        if let Some(running_idx) = self.states[node_id.0].running_child {
            for (idx, &higher_sibling) in children[..running_idx].iter().enumerate() {
                if self.can_preempt_lower_priority(
                    tree,
                    higher_sibling,
                    registry,
                    blackboard,
                    world,
                ) {
                    let running_node = children[running_idx];
                    self.record(
                        &tree.nodes[running_node.0],
                        TraceEventKind::Preempted {
                            by_node: higher_sibling,
                        },
                    );
                    self.abort_subtree(
                        tree,
                        running_node,
                        AbortReason::ObserverLowerPriority {
                            by_node: higher_sibling,
                        },
                        registry,
                        blackboard,
                        world,
                    );
                    self.states[node_id.0].running_child = None;
                    start_idx = idx;
                    break;
                }
            }
        }

        for (offset, &child) in children[start_idx..].iter().enumerate() {
            let idx = start_idx + offset;
            match self.tick_node(tree, child, registry, blackboard, world, dt) {
                NodeStatus::Success => {
                    self.states[node_id.0].running_child = None;
                    return NodeStatus::Success;
                }
                NodeStatus::Running => {
                    self.states[node_id.0].running_child = Some(idx);
                    return NodeStatus::Running;
                }
                NodeStatus::Failure => {}
            }
        }
        self.states[node_id.0].running_child = None;
        NodeStatus::Failure
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_parallel<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        policy: ParallelPolicy,
        children: &[NodeId],
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let n = children.len();
        if n == 0 {
            return NodeStatus::Success;
        }
        if self.states[node_id.0].parallel_statuses.len() != n {
            self.states[node_id.0].parallel_statuses = vec![None; n];
        }

        let (succ_needed, fail_needed) = match policy {
            ParallelPolicy::RequireAll => (n, 1),
            ParallelPolicy::RequireOne => (1, n),
            ParallelPolicy::Threshold {
                success_threshold,
                failure_threshold,
            } => (success_threshold, failure_threshold),
        };

        for (idx, &child) in children.iter().enumerate() {
            if self.states[node_id.0].parallel_statuses[idx].is_some() {
                continue;
            }
            let res = self.tick_node(tree, child, registry, blackboard, world, dt);
            if res != NodeStatus::Running {
                self.states[node_id.0].parallel_statuses[idx] = Some(res);
            }

            let succ_count = self.states[node_id.0]
                .parallel_statuses
                .iter()
                .filter(|s| **s == Some(NodeStatus::Success))
                .count();
            let fail_count = self.states[node_id.0]
                .parallel_statuses
                .iter()
                .filter(|s| **s == Some(NodeStatus::Failure))
                .count();

            let decided = if succ_count >= succ_needed {
                Some(NodeStatus::Success)
            } else if fail_count >= fail_needed || (n - fail_count) < succ_needed {
                Some(NodeStatus::Failure)
            } else {
                None
            };

            if let Some(final_status) = decided {
                for &sibling in children {
                    if self.states[sibling.0].active {
                        self.abort_subtree(
                            tree,
                            sibling,
                            AbortReason::ParallelFinished,
                            registry,
                            blackboard,
                            world,
                        );
                    }
                }
                return final_status;
            }
        }

        NodeStatus::Running
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_repeater<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        count: Option<u32>,
        stop_on_failure: bool,
        child: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        match self.tick_node(tree, child, registry, blackboard, world, dt) {
            NodeStatus::Running => NodeStatus::Running,
            NodeStatus::Failure if stop_on_failure => NodeStatus::Failure,
            NodeStatus::Success | NodeStatus::Failure => {
                self.states[node_id.0].repeat_count =
                    self.states[node_id.0].repeat_count.saturating_add(1);
                if let Some(limit) = count {
                    if self.states[node_id.0].repeat_count >= limit {
                        return NodeStatus::Success;
                    }
                }
                NodeStatus::Running
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_cooldown<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        was_active: bool,
        duration_secs: f32,
        trigger: CooldownTrigger,
        child: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        if !was_active && self.is_on_cooldown(node_id) {
            return NodeStatus::Failure;
        }
        let status = self.tick_node(tree, child, registry, blackboard, world, dt);
        let should_lock = matches!(
            (trigger, status),
            (CooldownTrigger::OnSuccess, NodeStatus::Success)
                | (
                    CooldownTrigger::OnFinish,
                    NodeStatus::Success | NodeStatus::Failure
                )
        );
        if should_lock {
            self.states[node_id.0].cooldown_until = Some(self.time_secs + f64::from(duration_secs));
        }
        status
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_timeout<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        duration_secs: f32,
        child: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        self.states[node_id.0].elapsed_secs += f64::from(dt);
        let status = self.tick_node(tree, child, registry, blackboard, world, dt);
        if status == NodeStatus::Running
            && self.states[node_id.0].elapsed_secs + TIME_EPS >= f64::from(duration_secs)
        {
            self.abort_subtree(
                tree,
                child,
                AbortReason::Timeout,
                registry,
                blackboard,
                world,
            );
            return NodeStatus::Failure;
        }
        status
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_guard_condition<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        was_active: bool,
        predicate: &str,
        params: &serde_json::Value,
        abort: AbortMode,
        child: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let should_check = !was_active || abort.aborts_self();
        if should_check {
            let passed =
                self.eval_condition(node_id, predicate, params, registry, blackboard, world);
            self.record(
                &tree.nodes[node_id.0],
                TraceEventKind::GuardChecked { passed, abort },
            );
            if !passed {
                if was_active {
                    self.abort_subtree(
                        tree,
                        child,
                        AbortReason::ObserverSelf,
                        registry,
                        blackboard,
                        world,
                    );
                }
                return NodeStatus::Failure;
            }
        }
        self.tick_node(tree, child, registry, blackboard, world, dt)
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_blackboard_guard<C>(
        &mut self,
        tree: &BehaviorTree,
        node_id: NodeId,
        was_active: bool,
        condition: &BlackboardCondition,
        abort: AbortMode,
        child: NodeId,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let should_check = !was_active || abort.aborts_self();
        if should_check {
            let passed = condition.evaluate(blackboard);
            self.record(
                &tree.nodes[node_id.0],
                TraceEventKind::GuardChecked { passed, abort },
            );
            if !passed {
                if was_active {
                    self.abort_subtree(
                        tree,
                        child,
                        AbortReason::ObserverSelf,
                        registry,
                        blackboard,
                        world,
                    );
                }
                return NodeStatus::Failure;
            }
        }
        self.tick_node(tree, child, registry, blackboard, world, dt)
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_action<C>(
        &mut self,
        node_id: NodeId,
        was_active: bool,
        action: &str,
        params: &serde_json::Value,
        registry: &ActionRegistry<C>,
        blackboard: &mut Blackboard,
        world: &mut C,
        dt: f32,
    ) -> NodeStatus {
        let Some(handler) = registry.actions.get(action) else {
            return NodeStatus::Failure;
        };
        if !was_active {
            let mut enter_ctx = TickContext {
                node_id,
                tick: self.tick_count,
                dt,
                time_secs: self.time_secs,
                node_elapsed_secs: 0.0,
                blackboard,
                world,
                rng: &mut self.rng,
            };
            handler.on_enter(&mut enter_ctx, params);
        }
        self.states[node_id.0].elapsed_secs += f64::from(dt);
        let elapsed = self.states[node_id.0].elapsed_secs;
        let mut ctx = TickContext {
            node_id,
            tick: self.tick_count,
            dt,
            time_secs: self.time_secs,
            node_elapsed_secs: elapsed,
            blackboard,
            world,
            rng: &mut self.rng,
        };
        let status = handler.tick(&mut ctx, params);
        if status != NodeStatus::Running {
            handler.on_exit(&mut ctx, params, status);
        }
        status
    }
}
