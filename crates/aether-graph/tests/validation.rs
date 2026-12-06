use aether_graph::*;

fn wire(from: (u32, u16), to: (u32, u16)) -> Wire {
    Wire {
        from: Port {
            node: from.0,
            pin: from.1,
        },
        to: Port {
            node: to.0,
            pin: to.1,
        },
    }
}

fn event(nodes: Vec<Node>, wires: Vec<Wire>) -> Graph {
    let mut routine = Routine::new("tick", RoutineKind::Event);
    routine.nodes = nodes;
    routine.wires = wires;
    Graph {
        routines: vec![routine],
        ..Graph::default()
    }
}

fn invalid(graph: &Graph, code: &str) -> GraphError {
    let error = graph.validate().unwrap_err();
    assert_eq!(error.diagnostic().code, code, "{error}");
    error
}

#[test]
fn json_and_editor_pin_metadata_round_trip() {
    let graph = event(
        vec![
            Node::new(42, NodeKind::Entry {}),
            Node::new(
                19,
                NodeKind::Constant {
                    value: Value::Float(1.0000000000000002),
                },
            ),
            Node::new(
                5,
                NodeKind::Emit {
                    event: "draw".into(),
                    payload: Some(Type::Float),
                },
            ),
        ],
        vec![wire((42, 0), (5, 0)), wire((19, 0), (5, 1))],
    );
    let pins = graph.pins("tick", 5).unwrap();
    assert_eq!(pins.inputs[0].kind, PinKind::Exec);
    assert_eq!(pins.inputs[1].kind, PinKind::Data(Type::Float));
    let json = graph.to_json().unwrap();
    assert_eq!(Graph::from_json(&json).unwrap(), graph);
    for invalid in [
        json.replace("aether.graph.v1", "aether.graph.v2"),
        json.replace("\"op\": \"entry\"", "\"op\": \"entry\", \"unknown\": true"),
        json.replace("\"id\": 42", "\"id\": 42, \"id\": 43"),
    ] {
        assert_eq!(
            Graph::from_json(&invalid).unwrap_err().diagnostic().code,
            "AE-GR-0001"
        );
    }
    assert_eq!(
        Graph::from_json(&" ".repeat(MAX_JSON_BYTES + 1))
            .unwrap_err()
            .diagnostic()
            .code,
        "AE-GR-0005"
    );
}

#[test]
fn detects_bad_wires_and_missing_inputs_with_pin_locations() {
    let mut graph = event(
        vec![
            Node::new(0, NodeKind::Entry {}),
            Node::new(1, NodeKind::Branch {}),
            Node::new(
                2,
                NodeKind::Constant {
                    value: Value::Int(10),
                },
            ),
        ],
        vec![wire((0, 0), (1, 0)), wire((2, 0), (1, 1))],
    );
    let error = invalid(&graph, "AE-GR-0003");
    assert_eq!(
        error.diagnostic().span.as_deref(),
        Some("routines[\"tick\"].nodes[1].pins[1]")
    );
    graph.routines[0].wires.pop();
    assert!(invalid(&graph, "AE-GR-0003")
        .to_string()
        .contains("needs a wire"));
    graph.routines[0].nodes[1].defaults.push(DefaultInput {
        pin: 1,
        value: Value::Bool(true),
    });
    graph.validate().unwrap();
    graph.routines[0].wires.push(wire((0, 0), (1, 0)));
    assert!(invalid(&graph, "AE-GR-0003")
        .to_string()
        .contains("already has a target"));
    graph.routines[0].wires[1].from.node = 99;
    assert!(invalid(&graph, "AE-GR-0003")
        .to_string()
        .contains("unknown source node"));
}

#[test]
fn detects_pure_cycle_even_when_unused_and_accepts_exec_loops() {
    let nodes = vec![
        Node::new(1, NodeKind::Entry {}),
        Node::new(2, NodeKind::Pass {}),
        Node::new(3, NodeKind::Not {}),
        Node::new(4, NodeKind::Not {}),
    ];
    let mut graph = event(
        nodes,
        vec![
            wire((1, 0), (2, 0)),
            wire((2, 0), (2, 0)),
            wire((3, 0), (4, 0)),
            wire((4, 0), (3, 0)),
        ],
    );
    assert!(invalid(&graph, "AE-GR-0004")
        .to_string()
        .contains("data cycle"));
    graph.routines[0].nodes.truncate(2);
    graph.routines[0].wires.truncate(2);
    graph.validate().unwrap();
}

#[test]
fn rejects_undominated_async_result_across_branch_join() {
    let mut branch = Node::new(1, NodeKind::Branch {});
    branch.defaults.push(DefaultInput {
        pin: 1,
        value: Value::Bool(true),
    });
    let mut graph = event(
        vec![
            Node::new(0, NodeKind::Entry {}),
            branch,
            Node::new(
                2,
                NodeKind::Await {
                    operation: "load".into(),
                    parameters: vec![],
                    result: Type::Int,
                },
            ),
            Node::new(
                3,
                NodeKind::Emit {
                    event: "output".into(),
                    payload: Some(Type::Int),
                },
            ),
        ],
        vec![
            wire((0, 0), (1, 0)),
            wire((1, 0), (2, 0)),
            wire((2, 0), (3, 0)),
            wire((1, 1), (3, 0)),
            wire((2, 1), (3, 1)),
        ],
    );
    assert!(invalid(&graph, "AE-GR-0004")
        .to_string()
        .contains("every incoming path"));
    graph.routines[0].wires.remove(3);
    graph.validate().unwrap();
}

#[test]
fn typed_catalog_is_current() {
    assert_eq!(
        aether_diag::catalog_pretty(),
        include_str!("../../../docs/diag/codes.json").replace("\r\n", "\n")
    );
}

#[test]
fn json_write_stops_at_the_same_size_limit_as_read() {
    let text = Value::Text("x".repeat(MAX_TEXT_BYTES).into());
    let mut nodes = vec![Node::new(0, NodeKind::Entry {})];
    nodes.extend((1..=128).map(|id| {
        Node::new(
            id,
            NodeKind::Constant {
                value: text.clone(),
            },
        )
    }));
    let source = event(nodes, vec![]);
    source.validate().unwrap();
    assert_eq!(
        source.to_json().unwrap_err().diagnostic().code,
        "AE-GR-0005"
    );
}

#[test]
fn value_routines_cannot_exit_without_a_result() {
    let mut graph = event(vec![Node::new(1, NodeKind::Entry {})], vec![]);
    graph.routines[0].kind = RoutineKind::Function;
    graph.routines[0].result = Some(Type::Float);
    assert!(invalid(&graph, "AE-GR-0004")
        .to_string()
        .contains("without a return value"));
    graph.routines[0].nodes.push(Node {
        id: 2,
        kind: NodeKind::Return {},
        defaults: vec![DefaultInput {
            pin: 1,
            value: Value::Float(f64::NAN),
        }],
    });
    graph.routines[0].wires.push(wire((1, 0), (2, 0)));
    invalid(&graph, "AE-GR-0003");
    graph.routines[0].nodes[1].defaults[0].value = Value::Float(7.0);
    graph.validate().unwrap();
}
