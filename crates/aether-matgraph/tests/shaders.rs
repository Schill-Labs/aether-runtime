use aether_matgraph::{
    BinaryOp, ColorSpace, CompiledMaterial, Input, MaterialFunction, MaterialGraph,
    MaterialInstance, Node, PbrSlot, TextureParameter, UnaryOp, Value, ValueType,
};

fn validate_shader(material: &CompiledMaterial<'_>) {
    let shader = format!(
        "{}{}",
        material.wgsl(),
        r#"
@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let input = AetherMaterialInputs(
        uv, uv, vec3<f32>(0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0),
        vec3<f32>(0.0, 0.0, 1.0), vec4<f32>(1.0), 0.0,
    );
    let pbr = aether_eval_material(input);
    return vec4<f32>(
        pbr.base_color * pbr.ao + pbr.emissive + pbr.normal_ts * pbr.metallic * pbr.roughness,
        pbr.opacity - pbr.alpha_cutoff,
    );
}
"#
    );
    let module = naga::front::wgsl::parse_str(&shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&shader)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&shader)));
    let bindings: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, var)| var.binding.as_ref().map(|b| (b.group, b.binding)))
        .collect();
    let layout = material.layout();
    let mut reflected: Vec<_> = layout
        .sampler_binding
        .into_iter()
        .chain(layout.uniform_binding)
        .chain(layout.textures.iter().map(|texture| texture.binding))
        .map(|binding| (layout.group, binding))
        .collect();
    reflected.sort_unstable();
    let mut bindings = bindings;
    bindings.sort_unstable();
    assert_eq!(bindings, reflected);
}

fn paint_graph() -> MaterialGraph {
    use Node::*;
    use Value::*;
    use ValueType as Type;
    let mut graph = MaterialGraph::default();
    for (name, color_space) in [
        ("albedo", ColorSpace::Srgb),
        ("mask", ColorSpace::Linear),
        ("spare", ColorSpace::Linear),
    ] {
        graph.textures.insert(
            name.into(),
            TextureParameter {
                asset: format!("asset/{name}"),
                color_space,
            },
        );
    }
    graph.parameters.extend([
        ("tint".into(), Vec3([0.9, 0.8, 0.7])),
        ("scroll".into(), Vec2([0.25, 0.0])),
        ("unused".into(), Float(1.0)),
    ]);
    graph.switches.extend([
        ("textured".into(), false),
        ("cutout".into(), false),
        ("unused".into(), true),
    ]);
    graph.functions.insert(
        "rim".into(),
        MaterialFunction {
            inputs: vec![],
            output_type: Type::Float,
            nodes: [
                (0, Input(aether_matgraph::Input::WorldNormal)),
                (1, Input(aether_matgraph::Input::ViewDirection)),
                (2, Constant(Float(0.04))),
                (3, Constant(Float(5.0))),
                (
                    4,
                    Fresnel {
                        inputs: [0, 1, 2, 3],
                    },
                ),
            ]
            .into(),
            output: 4,
        },
    );
    graph.functions.insert(
        "paint".into(),
        MaterialFunction {
            inputs: vec![Type::Vec3, Type::Vec3, Type::Vec4],
            output_type: Type::Vec3,
            nodes: [
                (0, Argument(0)),
                (1, Argument(1)),
                (2, Argument(2)),
                (
                    3,
                    Binary {
                        op: BinaryOp::Multiply,
                        inputs: [0, 1],
                    },
                ),
                (
                    4,
                    Call {
                        function: "rim".into(),
                        arguments: vec![],
                    },
                ),
                (5, Constant(Float(1.0))),
                (6, Lerp { inputs: [3, 5, 4] }),
            ]
            .into(),
            output: 6,
        },
    );
    graph.nodes = [
        (0, Input(aether_matgraph::Input::Uv0)),
        (1, Input(aether_matgraph::Input::Time)),
        (2, Parameter("scroll".into())),
        (3, Panner { inputs: [0, 2, 1] }),
        (
            4,
            TextureSample {
                texture: "albedo".into(),
                uv: 3,
            },
        ),
        (
            5,
            Swizzle {
                value: 4,
                components: "xyz".into(),
            },
        ),
        (6, Constant(Vec3([0.2, 0.25, 0.4]))),
        (
            7,
            StaticSwitch {
                parameter: "textured".into(),
                branches: [5, 6],
            },
        ),
        (8, Parameter("tint".into())),
        (
            9,
            TextureSample {
                texture: "spare".into(),
                uv: 3,
            },
        ),
        (
            10,
            Call {
                function: "paint".into(),
                arguments: vec![7, 8, 9],
            },
        ),
        (11, Constant(Float(0.125))),
        (12, Constant(Float(2.0))),
        (
            13,
            Binary {
                op: BinaryOp::Multiply,
                inputs: [11, 12],
            },
        ),
        (
            14,
            TextureSample {
                texture: "mask".into(),
                uv: 0,
            },
        ),
        (
            15,
            Swizzle {
                value: 14,
                components: "w".into(),
            },
        ),
        (16, Constant(Float(1.0))),
        (
            17,
            StaticSwitch {
                parameter: "cutout".into(),
                branches: [15, 16],
            },
        ),
        (18, Parameter("unused".into())),
        (
            19,
            StaticSwitch {
                parameter: "unused".into(),
                branches: [18, 13],
            },
        ),
    ]
    .into();
    graph.outputs = [
        (PbrSlot::BaseColor, 10),
        (PbrSlot::Roughness, 13),
        (PbrSlot::Opacity, 17),
    ]
    .into();
    graph
}

#[test]
fn pbr_variants_match_golden_wgsl_and_validate_as_fragment_shaders() {
    let graph = paint_graph();
    let validated = graph.validate().unwrap();
    let default = MaterialInstance::default();
    let textured = MaterialInstance {
        switches: [("textured".into(), true), ("cutout".into(), true)].into(),
        ..default.clone()
    };
    let flat = validated.compile(&default).unwrap();
    let textured = validated.compile(&textured).unwrap();
    validate_shader(&flat);
    validate_shader(&textured);
    let goldens = [
        (
            "paint_flat.wgsl",
            flat.wgsl(),
            include_str!("golden/paint_flat.wgsl"),
        ),
        (
            "paint_textured.wgsl",
            textured.wgsl(),
            include_str!("golden/paint_textured.wgsl"),
        ),
    ];
    for (name, actual, expected) in goldens {
        assert_eq!(actual, expected.replace("\r\n", "\n"), "{name}");
    }
    assert!(flat.layout().textures.is_empty());
    assert_eq!(flat.layout().parameters.len(), 1);
    assert_eq!(
        textured
            .layout()
            .textures
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["albedo", "mask"]
    );
    assert_eq!(
        textured
            .layout()
            .parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["scroll", "tint"]
    );
    assert_ne!(flat.key(), textured.key());
}

#[test]
fn instances_rebind_defaults_and_dynamic_overrides_without_recompiling() {
    let graph = paint_graph();
    let mut instance = MaterialInstance {
        switches: [("textured".into(), true)].into(),
        ..MaterialInstance::default()
    };
    let material = graph.compile(&instance).unwrap();
    let baseline = material.bind_instance(&instance).unwrap();
    assert_eq!(
        baseline.uniform_rows,
        [[0.25, 0.0, 0.0, 0.0], [0.9, 0.8, 0.7, 0.0]]
    );
    assert_eq!(baseline.texture_assets, ["asset/albedo"]);
    instance
        .parameters
        .insert("tint".into(), Value::Vec3([0.4; 3]));
    instance
        .textures
        .insert("albedo".into(), "asset/new".into());
    instance.switches.insert("unused".into(), false);
    let rebound = material.bind_instance(&instance).unwrap();
    assert_eq!(
        rebound.uniform_rows,
        [[0.25, 0.0, 0.0, 0.0], [0.4, 0.4, 0.4, 0.0]]
    );
    assert_eq!(rebound.texture_assets, ["asset/new"]);
    let recompiled = graph.compile(&instance).unwrap();
    assert_eq!(material.key(), recompiled.key());
    assert_eq!(material.wgsl(), recompiled.wgsl());
    instance.switches.insert("cutout".into(), true);
    assert_eq!(
        material
            .bind_instance(&instance)
            .unwrap_err()
            .diagnostic()
            .code,
        "AE-MG-0007"
    );
    assert_ne!(material.key(), graph.compile(&instance).unwrap().key());
}

#[test]
fn overrides_are_checked_even_for_unbound_declarations() {
    let graph = paint_graph();
    let material = graph.compile(&MaterialInstance::default()).unwrap();
    let instances = [
        MaterialInstance {
            parameters: [("unused".into(), Value::Vec2([0.0; 2]))].into(),
            ..Default::default()
        },
        MaterialInstance {
            parameters: [("unused".into(), Value::Float(f32::NAN))].into(),
            ..Default::default()
        },
        MaterialInstance {
            parameters: [("typo".into(), Value::Float(0.0))].into(),
            ..Default::default()
        },
        MaterialInstance {
            textures: [("spare".into(), " ".into())].into(),
            ..Default::default()
        },
        MaterialInstance {
            textures: [("typo".into(), "asset/new".into())].into(),
            ..Default::default()
        },
        MaterialInstance {
            switches: [("typo".into(), true)].into(),
            ..Default::default()
        },
    ];
    for instance in instances {
        assert_eq!(
            graph.compile(&instance).unwrap_err().diagnostic().code,
            "AE-MG-0005"
        );
        assert_eq!(
            material
                .bind_instance(&instance)
                .unwrap_err()
                .diagnostic()
                .code,
            "AE-MG-0005"
        );
    }
}

#[test]
fn permutations_ignore_authoring_order_defaults_and_unused_graph_edits() {
    let graph = paint_graph();
    let instance = MaterialInstance {
        switches: [("textured".into(), true)].into(),
        ..Default::default()
    };
    let shader = graph.compile(&instance).unwrap();
    let mut shuffled = MaterialGraph {
        nodes: graph
            .nodes
            .iter()
            .rev()
            .map(|(&id, node)| (id, node.clone()))
            .collect(),
        ..graph.clone()
    };
    shuffled
        .nodes
        .insert(50, Node::Constant(Value::Float(15.0)));
    shuffled
        .parameters
        .insert("tint".into(), Value::Vec3([0.2; 3]));
    shuffled.textures.get_mut("albedo").unwrap().asset = "asset/reimport".into();
    let text = serde_json::to_string(&shuffled).unwrap();
    let mut round_trip: MaterialGraph = serde_json::from_str(&text).unwrap();
    assert_eq!(shuffled, round_trip);
    let actual = round_trip.compile(&instance).unwrap();
    assert_eq!(shader.wgsl(), actual.wgsl());
    assert_eq!(shader.key(), actual.key());
    assert_ne!(
        shader.bind_instance(&instance).unwrap(),
        actual.bind_instance(&instance).unwrap()
    );
    round_trip.textures.get_mut("albedo").unwrap().color_space = ColorSpace::Linear;
    let changed = round_trip.compile(&instance).unwrap();
    assert_eq!(shader.wgsl(), changed.wgsl());
    assert_ne!(shader.key(), changed.key());
}

#[test]
fn constant_folding_crosses_function_boundaries_and_drops_dead_operands() {
    let mut graph = MaterialGraph::default();
    graph.functions.insert(
        "multiply".into(),
        MaterialFunction {
            inputs: vec![ValueType::Float, ValueType::Float],
            output_type: ValueType::Float,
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
        (0, Node::Constant(Value::Float(0.5))),
        (1, Node::Constant(Value::Float(0.25))),
        (
            2,
            Node::Call {
                function: "multiply".into(),
                arguments: vec![0, 1],
            },
        ),
        (3, Node::Lerp { inputs: [2, 0, 0] }),
    ]
    .into();
    graph.outputs.insert(PbrSlot::Roughness, 3);
    let material = graph.compile(&MaterialInstance::default()).unwrap();
    validate_shader(&material);
    assert!(material.wgsl().contains("let v0: f32 = 0.3125f;"));
    assert_eq!(material.wgsl().matches("let v").count(), 1);
    assert_eq!(material.layout().uniform_binding, None);
}

#[test]
fn generated_wgsl_supports_extreme_floats_and_runtime_math() {
    let nodes = [
        (
            0,
            Node::Constant(Value::Vec3([f32::MAX, -0.0, f32::from_bits(1)])),
        ),
        (1, Node::Constant(Value::Float(f32::MIN))),
        (2, Node::Constant(Value::Float(0.0))),
        (
            3,
            Node::Binary {
                op: BinaryOp::Divide,
                inputs: [1, 2],
            },
        ),
        (4, Node::Input(Input::WorldTangent)),
        (
            5,
            Node::Unary {
                op: UnaryOp::Normalize,
                value: 4,
            },
        ),
        (6, Node::Input(Input::VertexColor)),
        (
            7,
            Node::Swizzle {
                value: 6,
                components: "xyz".into(),
            },
        ),
        (
            8,
            Node::Binary {
                op: BinaryOp::Dot,
                inputs: [5, 7],
            },
        ),
        (
            9,
            Node::Binary {
                op: BinaryOp::Pow,
                inputs: [7, 8],
            },
        ),
        (
            10,
            Node::Binary {
                op: BinaryOp::Cross,
                inputs: [5, 7],
            },
        ),
        (
            11,
            Node::Binary {
                op: BinaryOp::Add,
                inputs: [9, 10],
            },
        ),
        (
            12,
            Node::Unary {
                op: UnaryOp::Saturate,
                value: 11,
            },
        ),
        (
            13,
            Node::Unary {
                op: UnaryOp::Negate,
                value: 8,
            },
        ),
        (
            14,
            Node::Unary {
                op: UnaryOp::Abs,
                value: 13,
            },
        ),
        (
            15,
            Node::Unary {
                op: UnaryOp::Fract,
                value: 14,
            },
        ),
        (
            16,
            Node::Unary {
                op: UnaryOp::Floor,
                value: 14,
            },
        ),
        (
            17,
            Node::Binary {
                op: BinaryOp::Min,
                inputs: [15, 16],
            },
        ),
        (
            18,
            Node::Binary {
                op: BinaryOp::Max,
                inputs: [17, 15],
            },
        ),
        (
            19,
            Node::Binary {
                op: BinaryOp::Subtract,
                inputs: [18, 15],
            },
        ),
        (20, Node::Compose(vec![18, 15, 19])),
    ];
    let graph = MaterialGraph {
        nodes: nodes.into(),
        outputs: [
            (PbrSlot::BaseColor, 20),
            (PbrSlot::Ao, 3),
            (PbrSlot::NormalTs, 12),
            (PbrSlot::Emissive, 0),
            (PbrSlot::Roughness, 19),
            (PbrSlot::Metallic, 8),
        ]
        .into(),
        ..Default::default()
    };
    let shader = graph.compile(&MaterialInstance::default()).unwrap();
    validate_shader(&shader);
    assert!(shader.wgsl().contains("0x80000000u"));
    assert!(shader.wgsl().contains("0x00000001u"));
    assert!(shader.wgsl().contains(" / "));
    assert!(shader.wgsl().contains("pow("));
}

#[test]
fn empty_material_has_defaults_without_bindings() {
    let graph = MaterialGraph::default();
    let instance = MaterialInstance::default();
    let material = graph.compile(&instance).unwrap();
    validate_shader(&material);
    assert_eq!(
        material.bind_instance(&instance).unwrap(),
        Default::default()
    );
    assert!(material
        .wgsl()
        .contains("vec3<f32>(0.8f, 0.8f, 0.8f), // base_color"));
    assert!(material
        .wgsl()
        .contains("clamp(0.5f, 0.04, 1.0), // roughness"));
    assert_eq!(material.key().to_string().len(), 64);
}

#[test]
fn folded_min_and_max_use_the_left_operand_on_signed_zero_ties() {
    let graph = MaterialGraph {
        nodes: [
            (0, Node::Constant(Value::Float(-0.0))),
            (1, Node::Constant(Value::Float(0.0))),
            (
                2,
                Node::Binary {
                    op: BinaryOp::Min,
                    inputs: [0, 1],
                },
            ),
            (
                3,
                Node::Binary {
                    op: BinaryOp::Max,
                    inputs: [1, 0],
                },
            ),
        ]
        .into(),
        outputs: [(PbrSlot::Metallic, 2), (PbrSlot::Roughness, 3)].into(),
        ..Default::default()
    };
    let shader = graph.compile(&MaterialInstance::default()).unwrap();
    validate_shader(&shader);
    assert!(shader
        .wgsl()
        .contains("let v0: f32 = bitcast<f32>(0x80000000u);"));
    assert!(shader.wgsl().contains("let v1: f32 = 0.0f;"));
}

#[test]
fn reflected_uniform_rows_preserve_each_parameter_width() {
    let graph = MaterialGraph {
        parameters: [
            ("z_color".into(), Value::Vec4([0.25, 0.5, 0.75, 1.0])),
            ("a opacity".into(), Value::Float(0.75)),
            ("b_normal".into(), Value::Vec3([0.0, 0.0, 1.0])),
        ]
        .into(),
        nodes: [
            (0, Node::Parameter("z_color".into())),
            (
                1,
                Node::Swizzle {
                    value: 0,
                    components: "xyz".into(),
                },
            ),
            (2, Node::Parameter("a opacity".into())),
            (3, Node::Parameter("b_normal".into())),
        ]
        .into(),
        outputs: [
            (PbrSlot::BaseColor, 1),
            (PbrSlot::Opacity, 2),
            (PbrSlot::NormalTs, 3),
        ]
        .into(),
        ..Default::default()
    };
    let instance = MaterialInstance::default();
    let shader = graph.compile(&instance).unwrap();
    validate_shader(&shader);
    assert_eq!(
        shader
            .layout()
            .parameters
            .iter()
            .map(|p| (p.name.as_str(), p.row, p.value_type))
            .collect::<Vec<_>>(),
        [
            ("a opacity", 0, ValueType::Float),
            ("b_normal", 1, ValueType::Vec3),
            ("z_color", 2, ValueType::Vec4)
        ]
    );
    assert_eq!(
        shader.bind_instance(&instance).unwrap().uniform_rows,
        [
            [0.75, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.25, 0.5, 0.75, 1.0],
        ]
    );
    assert!(!shader.wgsl().contains("a opacity"));
}

#[test]
fn reports_binding_budget_only_for_live_resources() {
    let mut graph = MaterialGraph::default();
    graph.nodes.insert(0, Node::Input(Input::Uv1));
    let mut last = 0;
    for i in 1..=17 {
        let texture = format!("tex{i:02}");
        graph.textures.insert(
            texture.clone(),
            TextureParameter {
                asset: texture.clone(),
                color_space: ColorSpace::Linear,
            },
        );
        let id = i * 3;
        graph
            .nodes
            .insert(id, Node::TextureSample { texture, uv: 0 });
        graph.nodes.insert(
            id + 1,
            Node::Swizzle {
                value: id,
                components: "xyz".into(),
            },
        );
        if i > 1 {
            graph.nodes.insert(
                id + 2,
                Node::Binary {
                    op: BinaryOp::Add,
                    inputs: [last, id + 1],
                },
            );
        }
        last = if i == 1 { id + 1 } else { id + 2 };
    }
    let instance = MaterialInstance::default();
    graph.outputs.insert(PbrSlot::Emissive, 16 * 3 + 2);
    let at_limit = graph.compile(&instance).unwrap();
    validate_shader(&at_limit);
    assert_eq!(at_limit.layout().textures.len(), 16);
    graph.outputs.insert(PbrSlot::Emissive, last);
    let error = graph.compile(&instance).unwrap_err();
    assert_eq!(error.diagnostic().code, "AE-MG-0006");
    assert_eq!(
        error.diagnostic().span.as_deref(),
        Some("material.bindings")
    );
}

#[test]
fn bounds_function_expansion_without_recursive_traversal() {
    let mut graph = MaterialGraph::default();
    graph.functions.insert(
        "f00".into(),
        MaterialFunction {
            inputs: vec![],
            output_type: ValueType::Float,
            nodes: [(0, Node::Constant(Value::Float(0.0)))].into(),
            output: 0,
        },
    );
    for i in 1..=16 {
        let inner = format!("f{:02}", i - 1);
        graph.functions.insert(
            format!("f{i:02}"),
            MaterialFunction {
                inputs: vec![],
                output_type: ValueType::Float,
                nodes: [
                    (
                        0,
                        Node::Call {
                            function: inner.clone(),
                            arguments: vec![],
                        },
                    ),
                    (
                        1,
                        Node::Call {
                            function: inner,
                            arguments: vec![],
                        },
                    ),
                    (
                        2,
                        Node::Binary {
                            op: BinaryOp::Add,
                            inputs: [0, 1],
                        },
                    ),
                ]
                .into(),
                output: 2,
            },
        );
    }
    graph.nodes.insert(
        0,
        Node::Call {
            function: "f16".into(),
            arguments: vec![],
        },
    );
    graph.outputs.insert(PbrSlot::Metallic, 0);
    assert_eq!(
        graph
            .compile(&MaterialInstance::default())
            .unwrap_err()
            .diagnostic()
            .code,
        "AE-MG-0006"
    );
}

#[test]
fn deep_shared_dag_visits_each_dependency_once() {
    let mut graph = MaterialGraph::default();
    graph.nodes.insert(0, Node::Constant(Value::Float(0.0)));
    for i in 1..=12_000 {
        graph.nodes.insert(
            i,
            Node::Binary {
                op: BinaryOp::Add,
                inputs: [i - 1, i - 1],
            },
        );
    }
    graph.outputs.insert(PbrSlot::Metallic, 12_000);
    let material = graph.compile(&MaterialInstance::default()).unwrap();
    validate_shader(&material);
    assert_eq!(material.wgsl().matches("let v").count(), 1);
}

#[test]
fn diagnostics_match_the_public_catalog() {
    let generated = aether_diag::catalog_pretty();
    let checked_in = include_str!("../../../docs/diag/codes.json").replace("\r\n", "\n");
    assert_eq!(generated, checked_in);
    for number in 1..=7 {
        let code = format!("AE-MG-{number:04}");
        assert_eq!(aether_diag::code_info(&code).unwrap().area(), "MG");
    }
}
