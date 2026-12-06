use aether_matgraph::{
    BinaryOp, Input, MaterialFunction, MaterialGraph, Node, PbrSlot, Value, ValueType,
};

#[test]
fn infers_splats_and_validates_named_function_signatures() {
    let mut graph = MaterialGraph::default();
    graph.functions.insert(
        "paint".into(),
        MaterialFunction {
            inputs: vec![ValueType::Vec3, ValueType::Float],
            output_type: ValueType::Vec3,
            nodes: [
                (0, Node::Argument(0)),
                (1, Node::Argument(1)),
                (
                    2,
                    Node::Binary {
                        op: BinaryOp::Multiply,
                        inputs: [0, 1],
                    },
                ),
            ]
            .into(),
            output: 2,
        },
    );
    graph.nodes = [
        (7, Node::Input(Input::WorldPosition)),
        (9, Node::Constant(Value::Float(0.5))),
        (
            1,
            Node::Call {
                function: "paint".into(),
                arguments: vec![7, 9],
            },
        ),
    ]
    .into();
    graph.outputs.insert(PbrSlot::BaseColor, 1);
    let validated = graph.validate().unwrap();
    assert_eq!(validated.node_type(1), Some(ValueType::Vec3));
    assert_eq!(
        validated.function_node_type("paint", 2),
        Some(ValueType::Vec3)
    );
    assert_eq!(validated.node_type(100), None);

    graph.outputs.insert(PbrSlot::Opacity, 1);
    let error = graph.validate().unwrap_err();
    assert_eq!(error.diagnostic().code, "AE-MG-0003");
    assert_eq!(error.diagnostic().span.as_deref(), Some("outputs.opacity"));
}

#[test]
fn validates_inactive_nodes_and_reports_cycles_and_missing_edges() {
    let mut graph = MaterialGraph::default();
    graph.nodes.insert(0, Node::Compose(vec![1, 1]));
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0001"
    );
    graph.nodes.insert(
        1,
        Node::Swizzle {
            value: 0,
            components: "x".into(),
        },
    );
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0002"
    );
    graph
        .nodes
        .insert(1, Node::Constant(Value::Float(f32::INFINITY)));
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0004"
    );
    graph.nodes.insert(1, Node::Constant(Value::Float(0.0)));
    graph.nodes.insert(
        2,
        Node::Swizzle {
            value: 0,
            components: "z".into(),
        },
    );
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0004"
    );
}

#[test]
fn rejects_recursive_calls_in_unreferenced_functions() {
    let mut graph = MaterialGraph::default();
    for (name, callee) in [("paint", "blend"), ("blend", "paint")] {
        graph.functions.insert(
            name.into(),
            MaterialFunction {
                inputs: vec![],
                output_type: ValueType::Float,
                nodes: [(
                    0,
                    Node::Call {
                        function: callee.into(),
                        arguments: vec![],
                    },
                )]
                .into(),
                output: 0,
            },
        );
    }
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0002"
    );
}

#[test]
fn rejects_invalid_function_arguments_and_static_branches() {
    let mut graph = MaterialGraph {
        functions: [(
            "id".into(),
            MaterialFunction {
                inputs: vec![ValueType::Float],
                output_type: ValueType::Float,
                nodes: [(0, Node::Argument(0))].into(),
                output: 0,
            },
        )]
        .into(),
        nodes: [
            (0, Node::Constant(Value::Vec2([0.0; 2]))),
            (1, Node::Constant(Value::Float(1.0))),
            (
                2,
                Node::Call {
                    function: "id".into(),
                    arguments: vec![],
                },
            ),
        ]
        .into(),
        switches: [("enabled".into(), false)].into(),
        ..Default::default()
    };
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0003"
    );
    graph.nodes.insert(
        2,
        Node::Call {
            function: "id".into(),
            arguments: vec![0],
        },
    );
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0003"
    );
    graph.nodes.insert(
        2,
        Node::StaticSwitch {
            parameter: "enabled".into(),
            branches: [0, 1],
        },
    );
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0003"
    );
    graph.nodes.insert(
        2,
        Node::StaticSwitch {
            parameter: "missing".into(),
            branches: [1, 1],
        },
    );
    assert_eq!(
        graph.validate().unwrap_err().diagnostic().code,
        "AE-MG-0001"
    );
    graph.nodes.remove(&2);
    graph
        .functions
        .get_mut("id")
        .unwrap()
        .nodes
        .insert(0, Node::Argument(1));
    let error = graph.validate().unwrap_err();
    assert_eq!(error.diagnostic().code, "AE-MG-0001");
    assert_eq!(
        error.diagnostic().span.as_deref(),
        Some("functions.id.nodes[0]")
    );
}
