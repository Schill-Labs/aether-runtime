use aether_graph::*;

fn routine(name: &str, kind: RoutineKind) -> Routine {
    let mut body = Routine::new(name, kind);
    body.nodes.push(Node::new(0, NodeKind::Entry {}));
    body
}

trait Build {
    fn node(&mut self, id: NodeId, kind: NodeKind) -> &mut Self;
    fn wire(&mut self, from: (NodeId, PinIndex), to: (NodeId, PinIndex)) -> &mut Self;
    fn input(&mut self, node: NodeId, pin: PinIndex, value: Value) -> &mut Self;
}

impl Build for Routine {
    fn node(&mut self, id: NodeId, kind: NodeKind) -> &mut Self {
        self.nodes.push(Node::new(id, kind));
        self
    }

    fn wire(&mut self, from: (NodeId, PinIndex), to: (NodeId, PinIndex)) -> &mut Self {
        self.wires.push(Wire {
            from: Port {
                node: from.0,
                pin: from.1,
            },
            to: Port {
                node: to.0,
                pin: to.1,
            },
        });
        self
    }

    fn input(&mut self, node: NodeId, pin: PinIndex, value: Value) -> &mut Self {
        self.nodes
            .iter_mut()
            .find(|source| source.id == node)
            .unwrap()
            .defaults
            .push(DefaultInput { pin, value });
        self
    }
}

fn graph(routines: Vec<Routine>) -> Graph {
    Graph {
        routines,
        ..Graph::default()
    }
}

fn param(name: &str, ty: Type) -> Parameter {
    Parameter {
        name: name.into(),
        ty,
    }
}

fn var(name: &str, initial: Value) -> Variable {
    Variable {
        name: name.into(),
        initial,
    }
}

fn arithmetic(operator: BinaryOp, ty: Type) -> NodeKind {
    NodeKind::Binary { operator, ty }
}

fn emit(event: &str, payload: Option<Type>) -> NodeKind {
    NodeKind::Emit {
        event: event.into(),
        payload,
    }
}

fn emitted(event: &str, payload: Value) -> Stop {
    Stop::Emitted {
        event: event.into(),
        payload: Some(payload),
    }
}

fn stepped(stop: Stop) -> Location {
    let Stop::Stepped(location) = stop else {
        panic!("expected step, got {stop:?}")
    };
    location
}

fn requested(stop: Stop) -> AsyncRequest {
    let Stop::Requested(request) = stop else {
        panic!("expected request, got {stop:?}")
    };
    request
}

#[test]
fn documented_graph_runs_on_explicit_ticks() {
    let guide = include_str!("../../../docs/scripting/visual-scripting.md").replace("\r\n", "\n");
    let source = guide
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0;
    let mut vm = Vm::new(compile(&Graph::from_json(source).unwrap()).unwrap());
    vm.advance_to(100).unwrap();
    let event = vm.start("begin_play", &[Value::Entity(42)]).unwrap();
    assert_eq!(vm.run(event, 256).unwrap(), Stop::Sleeping { until: 102 });
    vm.advance_to(102).unwrap();
    assert_eq!(
        vm.run(event, 256).unwrap(),
        emitted("door_ready", Value::Entity(42))
    );
    assert_eq!(vm.run(event, 256).unwrap(), Stop::Finished);
}

fn counter() -> Graph {
    let mut event = routine("increment", RoutineKind::Event);
    event.parameters.push(param("limit", Type::Int));
    event
        .node(1, NodeKind::Branch {})
        .node(
            2,
            NodeKind::Get {
                scope: Scope::Global,
                name: "count".into(),
            },
        )
        .node(3, NodeKind::Parameter { index: 0 })
        .node(4, arithmetic(BinaryOp::Less, Type::Int))
        .node(5, arithmetic(BinaryOp::Add, Type::Int))
        .node(
            6,
            NodeKind::Set {
                scope: Scope::Global,
                name: "count".into(),
            },
        )
        .node(7, emit("counted", Some(Type::Int)))
        .input(5, 1, Value::Int(1))
        .wire((0, 0), (1, 0))
        .wire((1, 0), (6, 0))
        .wire((6, 0), (1, 0))
        .wire((1, 1), (7, 0))
        .wire((2, 0), (4, 0))
        .wire((3, 0), (4, 1))
        .wire((4, 0), (1, 1))
        .wire((2, 0), (5, 0))
        .wire((5, 0), (6, 1))
        .wire((2, 0), (7, 1));
    let mut graph = graph(vec![event, routine("unused", RoutineKind::Event)]);
    graph.globals = vec![
        var("count", Value::Int(0)),
        var("enabled", Value::Bool(true)),
    ];
    graph
}

fn shuffle<T>(items: &mut [T], seed: &mut u64) {
    for index in (1..items.len()).rev() {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        items.swap(index, (*seed >> 32) as usize % (index + 1));
    }
}

#[test]
fn deterministic_compilation_and_replay_across_order_and_fuel() {
    let graph = counter();
    let baseline = compile(&graph).unwrap();
    assert!(baseline.bytecode_bytes() > 0);
    assert_eq!(baseline.bytecode_bytes() % 4, 0);
    assert_eq!(
        baseline.events().map(|(name, _)| name).collect::<Vec<_>>(),
        ["increment", "unused"]
    );
    let mut seed = 446_u64;
    for fuel in [1, 2, 3, 5, 13, 512] {
        let mut shuffled = graph.clone();
        shuffle(&mut shuffled.routines, &mut seed);
        shuffle(&mut shuffled.globals, &mut seed);
        for body in &mut shuffled.routines {
            shuffle(&mut body.nodes, &mut seed);
            shuffle(&mut body.wires, &mut seed);
        }
        let program = compile(&Graph::from_json(&shuffled.to_json().unwrap()).unwrap()).unwrap();
        assert_eq!(baseline, program);
        let mut vm = Vm::new(program);
        let id = vm.start("increment", &[Value::Int(11)]).unwrap();
        let mut trace = Vec::new();
        for _ in 0..1000 {
            match vm.run(id, fuel).unwrap() {
                Stop::Budget => {}
                Stop::Finished => {
                    trace.push(Stop::Finished);
                    break;
                }
                stop => trace.push(stop),
            }
        }
        assert_eq!(trace, [emitted("counted", Value::Int(11)), Stop::Finished]);
        assert_eq!(vm.global("count"), Some(&Value::Int(11)));
        assert!(vm.ready().next().is_none());
    }
}

#[test]
fn breakpoints_repeat_on_loop_and_steps_survive_fuel_boundaries() {
    let mut vm = Vm::new(compile(&counter()).unwrap());
    let id = vm.start("increment", &[Value::Int(2)]).unwrap();
    let branch = NodeRef::new("increment", 1);
    vm.set_breakpoint(branch.clone(), true);
    assert_eq!(vm.location(id).unwrap().node.node, 0);
    assert_eq!(stepped(vm.step(id, 100).unwrap()).node, branch);
    let point = Stop::Breakpoint(vm.location(id).unwrap().clone());
    assert_eq!(vm.run(id, 100).unwrap(), point);
    assert_eq!(vm.run(id, 0).unwrap(), Stop::Budget);
    assert_eq!(vm.step(id, 1).unwrap(), Stop::Budget);
    assert_eq!(stepped(vm.step(id, 100).unwrap()).node.node, 6);
    assert_eq!(vm.run(id, 100).unwrap(), point);
    assert_eq!(vm.global("count"), Some(&Value::Int(1)));
    assert_eq!(vm.run(id, 100).unwrap(), point);
    assert_eq!(vm.global("count"), Some(&Value::Int(2)));
    vm.set_breakpoint(branch, false);
    assert_eq!(vm.run(id, 100).unwrap(), emitted("counted", Value::Int(2)));
    assert_eq!(vm.run(id, 100).unwrap(), Stop::Finished);
}

#[test]
fn nested_macros_and_function_calls_have_independent_locals_and_debug_sites() {
    let mut function = routine("score", RoutineKind::Function);
    function.parameters.push(param("input", Type::Int));
    function.locals.push(var("offset", Value::Int(4)));
    function.result = Some(Type::Int);
    function
        .node(1, NodeKind::Return {})
        .node(2, NodeKind::Parameter { index: 0 })
        .node(
            3,
            NodeKind::Get {
                scope: Scope::Local,
                name: "offset".into(),
            },
        )
        .node(4, arithmetic(BinaryOp::Add, Type::Int))
        .wire((0, 0), (1, 0))
        .wire((2, 0), (4, 0))
        .wire((3, 0), (4, 1))
        .wire((4, 0), (1, 1));
    let mut inner = routine("adjust", RoutineKind::Macro);
    inner.parameters.push(param("value", Type::Int));
    inner.locals.push(var("value", Value::Int(100)));
    inner.result = Some(Type::Int);
    inner
        .node(
            1,
            NodeKind::Set {
                scope: Scope::Local,
                name: "value".into(),
            },
        )
        .node(
            2,
            NodeKind::Call {
                routine: "score".into(),
            },
        )
        .node(3, NodeKind::Return {})
        .node(
            4,
            NodeKind::Get {
                scope: Scope::Local,
                name: "value".into(),
            },
        )
        .node(5, NodeKind::Parameter { index: 0 })
        .node(6, arithmetic(BinaryOp::Add, Type::Int))
        .wire((0, 0), (1, 0))
        .wire((1, 0), (2, 0))
        .wire((2, 0), (3, 0))
        .wire((2, 1), (3, 1))
        .wire((4, 0), (2, 1))
        .wire((4, 0), (6, 0))
        .wire((5, 0), (6, 1))
        .wire((6, 0), (1, 1));
    let mut outer = routine("reward", RoutineKind::Macro);
    outer.parameters.push(param("bonus", Type::Int));
    outer.result = Some(Type::Int);
    outer
        .node(
            1,
            NodeKind::Expand {
                routine: "adjust".into(),
            },
        )
        .node(2, NodeKind::Return {})
        .node(3, NodeKind::Parameter { index: 0 })
        .wire((0, 0), (1, 0))
        .wire((1, 0), (2, 0))
        .wire((1, 1), (2, 1))
        .wire((3, 0), (1, 1));
    let mut event = routine("battle", RoutineKind::Event);
    event
        .node(
            10,
            NodeKind::Expand {
                routine: "reward".into(),
            },
        )
        .node(
            20,
            NodeKind::Expand {
                routine: "reward".into(),
            },
        )
        .node(30, emit("score", Some(Type::Int)))
        .node(40, arithmetic(BinaryOp::Add, Type::Int))
        .input(10, 1, Value::Int(2))
        .input(20, 1, Value::Int(3))
        .wire((0, 0), (10, 0))
        .wire((10, 0), (20, 0))
        .wire((20, 0), (30, 0))
        .wire((10, 1), (40, 0))
        .wire((20, 1), (40, 1))
        .wire((40, 0), (30, 1));
    let mut vm = Vm::new(compile(&graph(vec![function, inner, outer, event])).unwrap());
    let id = vm.start("battle", &[]).unwrap();
    vm.set_breakpoint(NodeRef::new("adjust", 2), true);
    for (site, input) in [(10, 102), (20, 103)] {
        let Stop::Breakpoint(location) = vm.run(id, 1000).unwrap() else {
            panic!("missing macro breakpoint")
        };
        assert_eq!(
            location.expansion.as_ref(),
            [NodeRef::new("battle", site), NodeRef::new("reward", 1)]
        );
        assert_eq!(
            stepped(vm.step(id, 100).unwrap()).node,
            NodeRef::new("score", 0)
        );
        let stack = vm.stack(id).unwrap();
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].location.as_ref().unwrap(), &location);
        assert_eq!(stack[1].parameters, [("input".into(), Value::Int(input))]);
        assert_eq!(stack[1].locals, [("offset".into(), Value::Int(4))]);
    }
    assert_eq!(vm.run(id, 1000).unwrap(), emitted("score", Value::Int(213)));
    assert_eq!(vm.run(id, 1000).unwrap(), Stop::Finished);
}

fn latent() -> Graph {
    let mut body = routine("fetch", RoutineKind::Macro);
    body.parameters.push(param("actor", Type::Entity));
    body.result = Some(Type::Text);
    body.node(1, NodeKind::Delay {})
        .node(
            2,
            NodeKind::Await {
                operation: "inventory".into(),
                parameters: vec![param("entity", Type::Entity)],
                result: Type::Text,
            },
        )
        .node(3, NodeKind::Return {})
        .node(4, NodeKind::Parameter { index: 0 })
        .input(1, 1, Value::Int(3))
        .wire((0, 0), (1, 0))
        .wire((1, 0), (2, 0))
        .wire((2, 0), (3, 0))
        .wire((2, 1), (3, 1))
        .wire((4, 0), (2, 1));
    let mut event = routine("loot", RoutineKind::Event);
    event.parameters.push(param("actor", Type::Entity));
    event
        .node(
            1,
            NodeKind::Expand {
                routine: "fetch".into(),
            },
        )
        .node(2, emit("received", Some(Type::Text)))
        .node(3, NodeKind::Parameter { index: 0 })
        .node(
            4,
            NodeKind::Await {
                operation: "commit".into(),
                parameters: vec![],
                result: Type::Bool,
            },
        )
        .wire((0, 0), (1, 0))
        .wire((1, 0), (2, 0))
        .wire((1, 1), (2, 1))
        .wire((3, 0), (1, 1))
        .wire((2, 0), (4, 0));
    graph(vec![body, event])
}

#[test]
fn ticks_and_async_completions_are_explicit_and_stale_tokens_fail() {
    let mut vm = Vm::new(compile(&latent()).unwrap());
    assert!(vm.start("loot", &[Value::Int(1)]).is_err());
    vm.advance_to(10).unwrap();
    let first = vm.start("loot", &[Value::Entity(17)]).unwrap();
    let second = vm.start("loot", &[Value::Entity(19)]).unwrap();
    assert_eq!(vm.ready().collect::<Vec<_>>(), [first, second]);
    for id in [first, second] {
        assert_eq!(vm.run(id, 1000).unwrap(), Stop::Sleeping { until: 13 });
    }
    vm.advance_to(12).unwrap();
    assert!(vm.ready().next().is_none());
    assert_eq!(vm.run(first, 0).unwrap(), Stop::Sleeping { until: 13 });
    assert!(vm.advance_to(11).is_err());
    assert_eq!(vm.tick(), 12);
    vm.advance_to(13).unwrap();
    let a = requested(vm.run(first, 1000).unwrap());
    let b = requested(vm.run(second, 1000).unwrap());
    assert_eq!(a.arguments, [Value::Entity(17)]);
    assert_eq!(b.arguments, [Value::Entity(19)]);
    assert_eq!(a.operation.as_ref(), "inventory");
    assert_eq!(vm.location(first).unwrap().node, NodeRef::new("fetch", 2));
    assert_eq!(vm.run(first, 1000).unwrap(), Stop::Waiting(a.id));
    assert!(vm.complete(a.id, Value::Int(1)).is_err());
    vm.complete(b.id, Value::Text("second".into())).unwrap();
    assert_eq!(vm.ready().collect::<Vec<_>>(), [second]);
    vm.complete(a.id, Value::Text("first".into())).unwrap();
    assert_eq!(vm.ready().collect::<Vec<_>>(), [first, second]);
    for (id, payload) in [(second, "second"), (first, "first")] {
        assert_eq!(
            vm.run(id, 1000).unwrap(),
            emitted("received", Value::Text(payload.into()))
        );
    }
    let commit = requested(vm.run(first, 1000).unwrap());
    assert!(vm.complete(a.id, Value::Text("stale".into())).is_err());
    vm.fail_request(commit.id, "inventory transaction rejected")
        .unwrap();
    assert!(vm.complete(commit.id, Value::Bool(true)).is_err());
    let error = vm.run(first, 0).unwrap_err();
    assert_eq!(
        error.diagnostic().span.as_deref(),
        Some("routines[\"loot\"].nodes[4]")
    );
    let cancelled = requested(vm.run(second, 1000).unwrap());
    assert!(vm.cancel(second));
    assert!(vm.complete(cancelled.id, Value::Bool(true)).is_err());
    assert!(vm.ready().next().is_none());
}

#[test]
fn reload_pins_waiting_code_and_preserves_compatible_globals_atomically() {
    let mut original = latent();
    original.routines.extend(counter().routines);
    original.globals = counter().globals;
    let mut vm = Vm::new(compile(&original).unwrap());
    let counter = vm.start("increment", &[Value::Int(8)]).unwrap();
    assert_eq!(
        vm.run(counter, 1000).unwrap(),
        emitted("counted", Value::Int(8))
    );
    assert_eq!(vm.run(counter, 1000).unwrap(), Stop::Finished);
    let waiting = vm.start("loot", &[Value::Entity(4)]).unwrap();
    assert_eq!(vm.run(waiting, 1000).unwrap(), Stop::Sleeping { until: 3 });
    vm.advance_to(3).unwrap();
    let old_request = requested(vm.run(waiting, 1000).unwrap());

    let mut updated = original.clone();
    updated.globals[0].initial = Value::Int(99);
    updated.globals.push(var("new", Value::Bool(true)));
    updated.routines[1]
        .nodes
        .iter_mut()
        .find(|node| node.id == 2)
        .unwrap()
        .kind = emit("received_v2", Some(Type::Text));
    vm.install(compile(&updated).unwrap()).unwrap();
    assert_eq!(vm.global("count"), Some(&Value::Int(8)));
    assert_eq!(vm.global("new"), Some(&Value::Bool(true)));

    let mut incompatible = updated.clone();
    incompatible
        .globals
        .retain(|variable| variable.name != "count");
    incompatible
        .routines
        .retain(|body| body.name != "increment");
    assert_eq!(
        vm.reload(&incompatible).unwrap_err().diagnostic().code,
        "AE-GR-0008"
    );
    let mut malformed = updated.clone();
    malformed.routines[1].nodes.clear();
    assert!(vm.reload(&malformed).is_err());
    assert_eq!(vm.global("count"), Some(&Value::Int(8)));

    let new = vm.start("loot", &[Value::Entity(5)]).unwrap();
    assert_eq!(vm.run(new, 1000).unwrap(), Stop::Sleeping { until: 6 });
    vm.advance_to(6).unwrap();
    let new_request = requested(vm.run(new, 1000).unwrap());
    for request in [old_request, new_request] {
        vm.complete(request.id, Value::Text("supply".into()))
            .unwrap();
    }
    assert_eq!(
        vm.run(waiting, 1000).unwrap(),
        emitted("received", Value::Text("supply".into()))
    );
    assert_eq!(
        vm.run(new, 1000).unwrap(),
        emitted("received_v2", Value::Text("supply".into()))
    );
    vm.cancel(waiting);
    vm.cancel(new);
    vm.reload(&incompatible).unwrap();
    assert_eq!(vm.global("count"), None);
    assert!(vm.start("increment", &[]).is_err());
}

#[test]
fn arithmetic_errors_are_source_located_and_never_commit_the_failed_node() {
    for (ty, op, left, right) in [
        (
            Type::Int,
            BinaryOp::Add,
            Value::Int(i64::MAX),
            Value::Int(1),
        ),
        (
            Type::Int,
            BinaryOp::Divide,
            Value::Int(i64::MIN),
            Value::Int(-1),
        ),
        (
            Type::Float,
            BinaryOp::Divide,
            Value::Float(1.0),
            Value::Float(-0.0),
        ),
        (
            Type::Vec3,
            BinaryOp::Add,
            Value::Vec3([0.0, f64::MAX, 0.0]),
            Value::Vec3([0.0, f64::MAX, 0.0]),
        ),
    ] {
        let mut body = routine("fault", RoutineKind::Event);
        body.node(
            1,
            NodeKind::Set {
                scope: Scope::Global,
                name: "result".into(),
            },
        )
        .node(2, arithmetic(op, ty))
        .input(2, 0, left.clone())
        .input(2, 1, right)
        .wire((0, 0), (1, 0))
        .wire((2, 0), (1, 1));
        let mut graph = graph(vec![body]);
        graph.globals.push(var("result", left.clone()));
        let mut vm = Vm::new(compile(&graph).unwrap());
        let id = vm.start("fault", &[]).unwrap();
        let error = vm.run(id, 1000).unwrap_err();
        assert_eq!(error.diagnostic().code, "AE-GR-0006");
        assert_eq!(
            error.diagnostic().span.as_deref(),
            Some("routines[\"fault\"].nodes[2]")
        );
        assert_eq!(vm.global("result"), Some(&left));
        assert!(vm.location(id).is_none());
    }
}

#[test]
fn recursion_is_fuel_bounded_and_call_frames_are_released_on_fault() {
    let mut recurse = routine("loop", RoutineKind::Function);
    recurse.locals.push(var("local", Value::Int(0)));
    recurse
        .node(
            1,
            NodeKind::Call {
                routine: "loop".into(),
            },
        )
        .wire((0, 0), (1, 0));
    let mut start = routine("start", RoutineKind::Event);
    start
        .node(
            1,
            NodeKind::Call {
                routine: "loop".into(),
            },
        )
        .wire((0, 0), (1, 0));
    let mut vm = Vm::new(compile(&graph(vec![recurse, start])).unwrap());
    for _ in 0..8 {
        let id = vm.start("start", &[]).unwrap();
        assert_eq!(vm.run(id, 1).unwrap(), Stop::Budget);
        assert_eq!(
            vm.run(id, 1000).unwrap_err().diagnostic().code,
            "AE-GR-0005"
        );
        assert!(vm.stack(id).is_none());
    }
}

#[test]
fn invalid_macro_cycles_and_transitive_function_latency_are_rejected() {
    let mut graph = latent();
    graph.routines[1].kind = RoutineKind::Function;
    assert!(compile(&graph).unwrap_err().to_string().contains("latent"));
    graph.routines[1].kind = RoutineKind::Macro;
    let body = &mut graph.routines[0];
    body.node(
        101,
        NodeKind::Expand {
            routine: "loot".into(),
        },
    )
    .wire((101, 0), (1, 0))
    .wire((4, 0), (101, 1));
    body.wires[0].to.node = 101;
    assert!(compile(&graph).unwrap_err().to_string().contains("cycle"));
}

#[test]
fn delay_zero_falls_through_and_negative_or_overflowing_delays_fault() {
    let mut body = routine("timer", RoutineKind::Event);
    body.parameters.push(param("ticks", Type::Int));
    body.node(1, NodeKind::Delay {})
        .node(2, NodeKind::Parameter { index: 0 })
        .wire((0, 0), (1, 0))
        .wire((2, 0), (1, 1));
    let mut vm = Vm::new(compile(&graph(vec![body])).unwrap());
    vm.advance_to(u64::MAX).unwrap();
    let zero = vm.start("timer", &[Value::Int(0)]).unwrap();
    assert_eq!(vm.run(zero, 100).unwrap(), Stop::Finished);
    for ticks in [-1, 1] {
        let id = vm.start("timer", &[Value::Int(ticks)]).unwrap();
        assert_eq!(vm.run(id, 100).unwrap_err().diagnostic().code, "AE-GR-0006");
    }
    assert_eq!(vm.tick(), u64::MAX);
}

#[test]
fn pure_dependencies_are_iterative_and_bounded() {
    let mut body = routine("chain", RoutineKind::Event);
    body.node(1, emit("answer", Some(Type::Bool)))
        .wire((0, 0), (1, 0));
    for node in 2..4098 {
        body.node(node, NodeKind::Not {});
        if node == 2 {
            body.input(node, 0, Value::Bool(true));
        } else {
            body.wire((node - 1, 0), (node, 0));
        }
    }
    body.wire((4097, 0), (1, 1));
    let mut source = graph(vec![body]);
    let mut vm = Vm::new(compile(&source).unwrap());
    let id = vm.start("chain", &[]).unwrap();
    assert_eq!(
        vm.run(id, 20_000).unwrap(),
        emitted("answer", Value::Bool(true))
    );
    let body = &mut source.routines[0];
    body.wires.pop();
    body.node(4098, NodeKind::Not {})
        .wire((4097, 0), (4098, 0))
        .wire((4098, 0), (1, 1));
    assert_eq!(
        compile(&source).unwrap_err().diagnostic().code,
        "AE-GR-0005"
    );
}

#[test]
fn irreducible_control_flow_matches_a_path_cut_oracle() {
    const COUNT: usize = 24;
    let mut seed = 533_u64;
    let mut valid = 0;
    let mut invalid = 0;
    for _ in 0..128 {
        let mut ids: Vec<_> = (1..=COUNT).collect();
        shuffle(&mut ids, &mut seed);
        let (producer, consumer) = (ids[0], ids[1]);
        let mut body = routine("check", RoutineKind::Event);
        let mut edges = vec![vec![1]; COUNT + 1];
        body.wire((0, 0), (1, 0));
        for (id, successors) in edges.iter_mut().enumerate().skip(1) {
            let id_wire = id as NodeId;
            let next = id % COUNT + 1;
            *successors = vec![next];
            body.wire((id_wire, 0), (next as NodeId, 0));
            if id == producer {
                body.node(
                    id_wire,
                    NodeKind::Await {
                        operation: "value".into(),
                        parameters: vec![],
                        result: Type::Int,
                    },
                )
                .wire((id_wire, 1), (consumer as NodeId, 1));
            } else if id == consumer {
                body.node(id_wire, emit("answer", Some(Type::Int)));
            } else {
                let alt = ids[id - 1];
                successors.push(alt);
                body.node(id_wire, NodeKind::Branch {})
                    .input(id_wire, 1, Value::Bool(false))
                    .wire((id_wire, 1), (alt as NodeId, 0));
            }
        }
        let mut work = vec![0];
        let mut seen = [false; COUNT + 1];
        while let Some(id) = work.pop() {
            if id != producer && !std::mem::replace(&mut seen[id], true) {
                work.extend(&edges[id]);
            }
        }
        let compiled = compile(&graph(vec![body]));
        if seen[consumer] {
            invalid += 1;
            assert_eq!(compiled.unwrap_err().diagnostic().code, "AE-GR-0004");
        } else {
            valid += 1;
            compiled.unwrap();
        }
    }
    assert!(valid > 0 && invalid > 0);
}
