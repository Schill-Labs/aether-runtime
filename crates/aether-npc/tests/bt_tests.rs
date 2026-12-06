//! Comprehensive tests for Behavior Trees, Blackboard typed keys, composites, decorators,
//! and Unreal-style observer abort / interrupt semantics.

use aether_npc::{
    AbortMode, AbortReason, ActionHandler, ActionRegistry, BehaviorTree, Blackboard,
    BlackboardCondition, BlackboardError, BlackboardType, BlackboardValue, BtNodeDef,
    CooldownTrigger, NodeStatus, ParallelPolicy, TickContext, TraceEventKind, TypedKey, Vec3,
};
use serde_json::json;

#[derive(Default)]
struct TraceWorld {
    log: Vec<String>,
    remaining_ticks: std::collections::BTreeMap<String, u32>,
}

struct LoggedAction {
    label: String,
    ticks_to_finish: Option<u32>,
    finish_status: NodeStatus,
}

impl ActionHandler<TraceWorld> for LoggedAction {
    fn on_enter(&self, ctx: &mut TickContext<'_, TraceWorld>, _params: &serde_json::Value) {
        ctx.world.log.push(format!("enter:{}", self.label));
        if let Some(n) = self.ticks_to_finish {
            ctx.world.remaining_ticks.insert(self.label.clone(), n);
        }
    }

    fn tick(
        &self,
        ctx: &mut TickContext<'_, TraceWorld>,
        _params: &serde_json::Value,
    ) -> NodeStatus {
        ctx.world.log.push(format!("tick:{}", self.label));
        match self.ticks_to_finish {
            None => NodeStatus::Running,
            Some(_) => {
                let rem = ctx
                    .world
                    .remaining_ticks
                    .entry(self.label.clone())
                    .or_insert(1);
                if *rem <= 1 {
                    *rem = 0;
                    self.finish_status
                } else {
                    *rem -= 1;
                    NodeStatus::Running
                }
            }
        }
    }

    fn on_abort(&self, ctx: &mut TickContext<'_, TraceWorld>, _params: &serde_json::Value) {
        ctx.world.log.push(format!("abort:{}", self.label));
    }

    fn on_exit(
        &self,
        ctx: &mut TickContext<'_, TraceWorld>,
        _params: &serde_json::Value,
        status: NodeStatus,
    ) {
        ctx.world.log.push(format!("exit:{}:{status}", self.label));
    }
}

fn action_node(name: &str) -> BtNodeDef {
    BtNodeDef::Action {
        name: Some(name.to_string()),
        action: name.to_string(),
        params: json!(null),
    }
}

#[test]
fn blackboard_typed_keys_schema_and_revisions() {
    const HP: TypedKey<f32> = TypedKey::new("hp");
    const ALERTED: TypedKey<bool> = TypedKey::new("alerted");
    const POS: TypedKey<Vec3> = TypedKey::new("pos");

    let mut bb = Blackboard::new();
    bb.declare_typed(HP, Some(100.0)).unwrap();
    bb.declare_typed(ALERTED, Some(false)).unwrap();
    bb.declare_typed(POS, None).unwrap();

    assert_eq!(bb.get_typed(HP), Some(100.0));
    assert_eq!(bb.get_typed(ALERTED), Some(false));
    assert_eq!(bb.get_typed(POS), None);

    // Enforces declared type
    let err = bb
        .set("hp", BlackboardValue::String("full".into()))
        .unwrap_err();
    assert_eq!(
        err,
        BlackboardError::TypeMismatch {
            key: "hp".into(),
            expected: BlackboardType::Float,
            found: BlackboardType::String,
        }
    );

    // Rejects NaN / Inf
    assert!(matches!(
        bb.set_typed(HP, f32::NAN),
        Err(BlackboardError::NonFiniteValue { .. })
    ));
    assert!(matches!(
        bb.set_typed(POS, Vec3::new(0.0, f32::INFINITY, 0.0)),
        Err(BlackboardError::NonFiniteValue { .. })
    ));

    let r0 = bb.revision();
    // Setting identical value does not bump revision
    bb.set_typed(HP, 100.0).unwrap();
    assert_eq!(bb.revision(), r0);

    bb.set_typed(POS, Vec3::new(3.0, 0.0, 4.0)).unwrap();
    bb.set_typed(ALERTED, true).unwrap();
    assert_eq!(bb.changed_keys_since(r0), vec!["alerted", "pos"]);

    let dump = bb.dump_text();
    assert!(dump.contains("alerted (bool"));
    assert!(dump.contains("pos (vec3"));
}

#[test]
fn sequence_resumes_running_child_without_rerunning_completed_prefix() {
    let root = BtNodeDef::Sequence {
        name: Some("Seq".into()),
        children: vec![
            action_node("step1"),
            action_node("step2"),
            action_node("step3"),
        ],
    };
    let tree = BehaviorTree::from_root("seq_test", &root);
    let mut inst = tree.instantiate(1);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::new();
    reg.register_action(
        "step1",
        LoggedAction {
            label: "step1".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Success,
        },
    );
    reg.register_action(
        "step2",
        LoggedAction {
            label: "step2".into(),
            ticks_to_finish: Some(2),
            finish_status: NodeStatus::Success,
        },
    );
    reg.register_action(
        "step3",
        LoggedAction {
            label: "step3".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Success,
        },
    );

    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Success
    );

    // step1 ran only once, step2 ran twice without re-entering, step3 ran once.
    assert_eq!(
        world.log,
        vec![
            "enter:step1",
            "tick:step1",
            "exit:step1:success",
            "enter:step2",
            "tick:step2",
            "tick:step2",
            "exit:step2:success",
            "enter:step3",
            "tick:step3",
            "exit:step3:success",
        ]
    );
}

#[test]
fn parallel_aborts_remaining_running_children_on_policy_completion() {
    let root = BtNodeDef::Parallel {
        name: Some("Par".into()),
        policy: ParallelPolicy::RequireOne,
        children: vec![action_node("forever"), action_node("fast_win")],
    };
    let tree = BehaviorTree::from_root("par_test", &root);
    let mut inst = tree.instantiate(2);
    inst.set_tracing(true);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::new();
    reg.register_action(
        "forever",
        LoggedAction {
            label: "forever".into(),
            ticks_to_finish: None,
            finish_status: NodeStatus::Running,
        },
    );
    reg.register_action(
        "fast_win",
        LoggedAction {
            label: "fast_win".into(),
            ticks_to_finish: Some(2),
            finish_status: NodeStatus::Success,
        },
    );

    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Success
    );
    assert!(world.log.contains(&"abort:forever".to_string()));
    assert!(inst.trace().events().iter().any(|e| matches!(
        e.kind,
        TraceEventKind::Aborted {
            reason: AbortReason::ParallelFinished
        }
    )));
}

#[test]
fn parallel_threshold_fails_when_success_impossible_and_aborts_running() {
    let root = BtNodeDef::Parallel {
        name: Some("ParThresh".into()),
        policy: ParallelPolicy::Threshold {
            success_threshold: 2,
            failure_threshold: 2,
        },
        children: vec![
            action_node("long"),
            action_node("fail1"),
            action_node("fail2"),
        ],
    };
    let tree = BehaviorTree::from_root("par_thresh", &root);
    let mut inst = tree.instantiate(3);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::new();
    reg.register_action(
        "long",
        LoggedAction {
            label: "long".into(),
            ticks_to_finish: None,
            finish_status: NodeStatus::Running,
        },
    );
    reg.register_action(
        "fail1",
        LoggedAction {
            label: "fail1".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Failure,
        },
    );
    reg.register_action(
        "fail2",
        LoggedAction {
            label: "fail2".into(),
            ticks_to_finish: Some(2),
            finish_status: NodeStatus::Failure,
        },
    );

    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Failure
    );
    assert!(world.log.contains(&"abort:long".to_string()));
}

#[test]
fn inverter_repeater_cooldown_and_timeout_decorators() {
    // 1. Inverter + Repeater
    let rep_tree = BehaviorTree::from_root(
        "rep_inv",
        &BtNodeDef::Inverter {
            name: Some("Inv".into()),
            child: Box::new(BtNodeDef::Repeater {
                name: Some("Rep3".into()),
                count: Some(3),
                stop_on_failure: true,
                child: Box::new(action_node("pulse")),
            }),
        },
    );
    let mut reg = ActionRegistry::<TraceWorld>::new();
    reg.register_action(
        "pulse",
        LoggedAction {
            label: "pulse".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Success,
        },
    );
    reg.register_action(
        "hang",
        LoggedAction {
            label: "hang".into(),
            ticks_to_finish: None,
            finish_status: NodeStatus::Running,
        },
    );

    let mut inst = rep_tree.instantiate(4);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    assert_eq!(
        inst.tick(&rep_tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(
        inst.tick(&rep_tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    // 3rd iteration finishes Repeater -> Success, Inverter flips to Failure.
    assert_eq!(
        inst.tick(&rep_tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Failure
    );
    assert_eq!(
        world
            .log
            .iter()
            .filter(|l| l.as_str() == "tick:pulse")
            .count(),
        3
    );

    // 2. Cooldown (sim-clock based)
    let cd_tree = BehaviorTree::from_root(
        "cd",
        &BtNodeDef::Cooldown {
            name: Some("Cd".into()),
            duration_secs: 2.0,
            trigger: CooldownTrigger::OnSuccess,
            child: Box::new(action_node("pulse")),
        },
    );
    let mut cd_inst = cd_tree.instantiate(5);
    assert_eq!(
        cd_inst.tick(&cd_tree, &reg, &mut bb, &mut world, 0.5),
        NodeStatus::Success
    );
    assert_eq!(
        cd_inst.tick(&cd_tree, &reg, &mut bb, &mut world, 1.0),
        NodeStatus::Failure
    );
    assert_eq!(
        cd_inst.tick(&cd_tree, &reg, &mut bb, &mut world, 0.9),
        NodeStatus::Failure
    );
    // Total elapsed since completion: 2.0s -> ready again
    assert_eq!(
        cd_inst.tick(&cd_tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Success
    );

    // 3. Timeout aborts running child cleanly
    let to_tree = BehaviorTree::from_root(
        "to",
        &BtNodeDef::Timeout {
            name: Some("To".into()),
            duration_secs: 0.5,
            child: Box::new(action_node("hang")),
        },
    );
    let mut to_inst = to_tree.instantiate(6);
    to_inst.set_tracing(true);
    world.log.clear();
    assert_eq!(
        to_inst.tick(&to_tree, &reg, &mut bb, &mut world, 0.2),
        NodeStatus::Running
    );
    assert_eq!(
        to_inst.tick(&to_tree, &reg, &mut bb, &mut world, 0.2),
        NodeStatus::Running
    );
    assert_eq!(
        to_inst.tick(&to_tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Failure
    );
    assert!(world.log.contains(&"abort:hang".to_string()));
    assert!(to_inst.trace().events().iter().any(|e| matches!(
        e.kind,
        TraceEventKind::Aborted {
            reason: AbortReason::Timeout
        }
    )));
}

#[test]
fn observer_abort_modes_none_self_lower_priority_and_both() {
    let make_tree = |mode: AbortMode| {
        BehaviorTree::from_root(
            "observer_test",
            &BtNodeDef::Selector {
                name: Some("Root".into()),
                children: vec![
                    BtNodeDef::BlackboardGuard {
                        name: Some("CombatGuard".into()),
                        condition: BlackboardCondition::IsTrue {
                            key: "alerted".into(),
                        },
                        abort: mode,
                        child: Box::new(action_node("combat")),
                    },
                    action_node("patrol"),
                ],
            },
        )
    };

    let mut reg = ActionRegistry::<TraceWorld>::new();
    for name in ["combat", "patrol"] {
        reg.register_action(
            name,
            LoggedAction {
                label: name.into(),
                ticks_to_finish: None,
                finish_status: NodeStatus::Running,
            },
        );
    }

    // AbortMode::None -> neither preempts patrol nor self-aborts combat
    {
        let tree = make_tree(AbortMode::None);
        let mut inst = tree.instantiate(10);
        let mut bb = Blackboard::new();
        let mut world = TraceWorld::default();
        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert_eq!(world.log.last().unwrap(), "tick:patrol");

        bb.set("alerted", BlackboardValue::Bool(true)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        // Patrol stays running because AbortMode::None does not preempt!
        assert_eq!(world.log.last().unwrap(), "tick:patrol");
        assert!(!world.log.contains(&"abort:patrol".to_string()));
    }

    // AbortMode::SelfBranch -> does NOT preempt patrol, DOES self-abort combat when alerted turns false
    {
        let tree = make_tree(AbortMode::SelfBranch);
        let mut inst = tree.instantiate(11);
        let mut bb = Blackboard::new();
        let mut world = TraceWorld::default();
        bb.set("alerted", BlackboardValue::Bool(true)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert_eq!(world.log.last().unwrap(), "tick:combat");

        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert!(world.log.contains(&"abort:combat".to_string()));
        // Immediately falls through to patrol on the same tick!
        assert_eq!(world.log.last().unwrap(), "tick:patrol");

        // Now alerted turns true again: SelfBranch should NOT preempt patrol
        bb.set("alerted", BlackboardValue::Bool(true)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert_eq!(world.log.last().unwrap(), "tick:patrol");
    }

    // AbortMode::LowerPriority -> preempts patrol when alerted turns true, does NOT self-abort combat
    {
        let tree = make_tree(AbortMode::LowerPriority);
        let mut inst = tree.instantiate(12);
        let mut bb = Blackboard::new();
        let mut world = TraceWorld::default();
        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert_eq!(world.log.last().unwrap(), "tick:patrol");

        bb.set("alerted", BlackboardValue::Bool(true)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert!(world.log.contains(&"abort:patrol".to_string()));
        assert_eq!(world.log.last().unwrap(), "tick:combat");

        // Turning alerted false does NOT self-abort with LowerPriority-only
        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        assert_eq!(
            inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
            NodeStatus::Running
        );
        assert_eq!(world.log.last().unwrap(), "tick:combat");
    }

    // AbortMode::Both -> preempts patrol AND self-aborts combat back to patrol
    {
        let tree = make_tree(AbortMode::Both);
        let mut inst = tree.instantiate(13);
        inst.set_tracing(true);
        let mut bb = Blackboard::new();
        let mut world = TraceWorld::default();
        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1);
        assert_eq!(world.log.last().unwrap(), "tick:patrol");

        bb.set("alerted", BlackboardValue::Bool(true)).unwrap();
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1);
        assert!(world.log.contains(&"abort:patrol".to_string()));
        assert_eq!(world.log.last().unwrap(), "tick:combat");

        bb.set("alerted", BlackboardValue::Bool(false)).unwrap();
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1);
        assert!(world.log.contains(&"abort:combat".to_string()));
        assert_eq!(world.log.last().unwrap(), "tick:patrol");

        let dump = tree.dump_text_with_state(&inst);
        assert!(dump.contains("[RUNNING]"));
        assert!(dump.contains("abort=both"));
    }
}

#[test]
fn sequence_prefix_lower_priority_condition_aborts_later_running_step() {
    let root = BtNodeDef::Sequence {
        name: Some("GuardedSeq".into()),
        children: vec![
            BtNodeDef::Condition {
                name: Some("HasAmmoCond".into()),
                predicate: "has_ammo".into(),
                params: json!(null),
                abort: AbortMode::LowerPriority,
                child: Box::new(action_node("aim")),
            },
            action_node("fire_burst"),
        ],
    };
    let tree = BehaviorTree::from_root("seq_abort", &root);
    let mut inst = tree.instantiate(20);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::<TraceWorld>::new();
    reg.register_condition_fn("has_ammo", |ctx, _| {
        ctx.blackboard.get_int("ammo").unwrap_or(0) > 0
    });
    reg.register_action(
        "aim",
        LoggedAction {
            label: "aim".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Success,
        },
    );
    reg.register_action(
        "fire_burst",
        LoggedAction {
            label: "fire_burst".into(),
            ticks_to_finish: None,
            finish_status: NodeStatus::Running,
        },
    );

    bb.set("ammo", BlackboardValue::Int(5)).unwrap();
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(world.log.last().unwrap(), "tick:fire_burst");

    // Ammo drops to zero while fire_burst is running -> earlier LowerPriority condition aborts it!
    bb.set("ammo", BlackboardValue::Int(0)).unwrap();
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Failure
    );
    assert!(world.log.contains(&"abort:fire_burst".to_string()));
}

#[test]
fn stacked_guard_and_cooldown_do_not_spuriously_abort_patrol() {
    let root = BtNodeDef::Selector {
        name: Some("Root".into()),
        children: vec![
            BtNodeDef::BlackboardGuard {
                name: Some("AlertGuard".into()),
                condition: BlackboardCondition::IsTrue {
                    key: "alert".into(),
                },
                abort: AbortMode::LowerPriority,
                child: Box::new(BtNodeDef::Cooldown {
                    name: Some("BurstCd".into()),
                    duration_secs: 5.0,
                    trigger: CooldownTrigger::OnSuccess,
                    child: Box::new(action_node("burst")),
                }),
            },
            action_node("patrol"),
        ],
    };
    let tree = BehaviorTree::from_root("stacked_cd", &root);
    let mut inst = tree.instantiate(21);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::<TraceWorld>::new();
    reg.register_action(
        "burst",
        LoggedAction {
            label: "burst".into(),
            ticks_to_finish: Some(1),
            finish_status: NodeStatus::Success,
        },
    );
    reg.register_action(
        "patrol",
        LoggedAction {
            label: "patrol".into(),
            ticks_to_finish: None,
            finish_status: NodeStatus::Running,
        },
    );

    // Tick 1: burst runs and enters 5s cooldown.
    bb.set("alert", BlackboardValue::Bool(true)).unwrap();
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Success
    );
    // Tick 2: burst is on cooldown -> falls through to patrol.
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    // Tick 3: still on cooldown -> patrol must NOT be aborted spuriously!
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert!(!world.log.contains(&"abort:patrol".to_string()));
}

#[test]
fn nested_selector_lower_priority_preempts_patrol_and_manual_abort_all_cleans_up() {
    let root = BtNodeDef::Selector {
        name: Some("Root".into()),
        children: vec![
            BtNodeDef::Selector {
                name: Some("CombatSelector".into()),
                children: vec![
                    BtNodeDef::BlackboardGuard {
                        name: Some("MeleeGuard".into()),
                        condition: BlackboardCondition::IsTrue {
                            key: "in_melee".into(),
                        },
                        abort: AbortMode::Both,
                        child: Box::new(action_node("melee")),
                    },
                    BtNodeDef::BlackboardGuard {
                        name: Some("RangedGuard".into()),
                        condition: BlackboardCondition::IsTrue {
                            key: "has_los".into(),
                        },
                        abort: AbortMode::Both,
                        child: Box::new(action_node("ranged")),
                    },
                ],
            },
            action_node("patrol"),
        ],
    };

    let tree = BehaviorTree::from_root("nested_preempt", &root);
    let mut inst = tree.instantiate(99);
    inst.set_tracing(true);
    let mut bb = Blackboard::new();
    let mut world = TraceWorld::default();
    let mut reg = ActionRegistry::<TraceWorld>::new();
    for name in ["melee", "ranged", "patrol"] {
        reg.register_action(
            name,
            LoggedAction {
                label: name.into(),
                ticks_to_finish: None,
                finish_status: NodeStatus::Running,
            },
        );
    }

    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert_eq!(world.log.last().unwrap(), "tick:patrol");

    // Nested RangedGuard inside CombatSelector preempts Patrol!
    bb.set("has_los", BlackboardValue::Bool(true)).unwrap();
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert!(world.log.contains(&"abort:patrol".to_string()));
    assert_eq!(world.log.last().unwrap(), "tick:ranged");

    // Higher-priority MeleeGuard inside CombatSelector preempts Ranged!
    bb.set("in_melee", BlackboardValue::Bool(true)).unwrap();
    assert_eq!(
        inst.tick(&tree, &reg, &mut bb, &mut world, 0.1),
        NodeStatus::Running
    );
    assert!(world.log.contains(&"abort:ranged".to_string()));
    assert_eq!(world.log.last().unwrap(), "tick:melee");

    // Manual abort_all cleanly interrupts active melee action
    inst.abort_all(&tree, &reg, &mut bb, &mut world);
    assert!(world.log.contains(&"abort:melee".to_string()));
    assert!(!inst.is_active(tree.root()));
}
