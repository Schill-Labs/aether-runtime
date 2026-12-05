use crate::compile::{Expr, Lowered};
use crate::{
    BinaryOp, ColorSpace, Input, MaterialError, MaterialGraph, Node, PbrSlot, Result, UnaryOp,
    Value, ValueType,
};
use aether_diag::codes::MG_LIMIT;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Material-local bind group for the generated fragment evaluator.
pub const MATERIAL_GROUP: u32 = 1;
const SAMPLER_BINDING: u32 = 0;
const UNIFORM_BINDING: u32 = 1;
const FIRST_TEXTURE_BINDING: u32 = 2;
const MAX_TEXTURES: usize = 16;
const MAX_UNIFORM_ROWS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterBinding {
    pub name: String,
    pub value_type: ValueType,
    pub row: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureBinding {
    pub name: String,
    pub binding: u32,
    pub color_space: ColorSpace,
}

/// Group, binding numbers and parameter packing for a specialized shader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingLayout {
    pub group: u32,
    pub sampler_binding: Option<u32>,
    pub uniform_binding: Option<u32>,
    pub parameters: Vec<ParameterBinding>,
    pub textures: Vec<TextureBinding>,
}

pub(crate) fn emit(
    graph: &MaterialGraph,
    lowered: &Lowered<'_>,
) -> Result<(String, BindingLayout)> {
    let expressions = &lowered.expressions;
    let order = live_order(lowered);
    let mut parameters = BTreeMap::new();
    let mut textures = BTreeSet::new();
    let mut normalize = BTreeSet::new();
    let mut fresnel = false;
    for &id in &order {
        let expr = &expressions[id];
        if expr.constant.is_some() {
            continue;
        }
        match expr.node {
            Node::Parameter(name) => {
                parameters.insert(name, expr.ty);
            }
            Node::TextureSample { texture, .. } => {
                textures.insert(texture);
            }
            Node::Unary {
                op: UnaryOp::Normalize,
                ..
            } => {
                normalize.insert(expr.ty.lanes());
            }
            Node::Fresnel { .. } => {
                fresnel = true;
                normalize.insert(3);
            }
            _ => {}
        }
    }
    if textures.len() > MAX_TEXTURES || parameters.len() > MAX_UNIFORM_ROWS {
        return Err(MaterialError::new(&MG_LIMIT, "material.bindings", format!(
            "Permutation uses {} textures and {} parameter rows; limits are {MAX_TEXTURES} and {MAX_UNIFORM_ROWS}",
            textures.len(), parameters.len()
        )));
    }
    let layout = BindingLayout {
        group: MATERIAL_GROUP,
        sampler_binding: (!textures.is_empty()).then_some(SAMPLER_BINDING),
        uniform_binding: (!parameters.is_empty()).then_some(UNIFORM_BINDING),
        parameters: parameters
            .into_iter()
            .enumerate()
            .map(|(row, (name, value_type))| ParameterBinding {
                name: name.clone(),
                row,
                value_type,
            })
            .collect(),
        textures: textures
            .into_iter()
            .enumerate()
            .map(|(index, name)| TextureBinding {
                name: name.clone(),
                binding: FIRST_TEXTURE_BINDING + index as u32,
                color_space: graph.textures[name].color_space,
            })
            .collect(),
    };

    let mut wgsl = String::from("struct AetherMaterialInputs {\n");
    for input in Input::ALL {
        let (name, ty) = input.info();
        writeln!(wgsl, "    {name}: {},", ty.wgsl()).unwrap();
    }
    wgsl.push_str("}\n\nstruct AetherPbrOutput {\n");
    for slot in PbrSlot::ALL {
        writeln!(
            wgsl,
            "    {}: {},",
            slot.name(),
            slot.default_value().value_type().wgsl()
        )
        .unwrap();
    }
    wgsl.push_str("}\n\n");
    if let Some(binding) = layout.uniform_binding {
        let count = layout.parameters.len();
        writeln!(
            wgsl,
            "struct AetherMaterialParams {{\n    values: array<vec4<f32>, {count}>,\n}}"
        )
        .unwrap();
        writeln!(wgsl, "@group({MATERIAL_GROUP}) @binding({binding}) var<uniform> mg_params: AetherMaterialParams;\n").unwrap();
    }
    if let Some(binding) = layout.sampler_binding {
        writeln!(
            wgsl,
            "@group({MATERIAL_GROUP}) @binding({binding}) var mg_sampler: sampler;"
        )
        .unwrap();
        for (index, texture) in layout.textures.iter().enumerate() {
            let binding = texture.binding;
            writeln!(
                wgsl,
                "@group({MATERIAL_GROUP}) @binding({binding}) var mg_tex{index}: texture_2d<f32>;"
            )
            .unwrap();
        }
        wgsl.push('\n');
    }
    for lanes in normalize {
        let abs = "xyzw"
            .chars()
            .take(lanes)
            .map(|component| format!("abs(v.{component})"));
        let scale = abs.reduce(|a, b| format!("max({a}, {b})")).unwrap();
        writeln!(
            wgsl,
            "fn mg_unit{lanes}(v: vec{lanes}<f32>) -> vec{lanes}<f32> {{"
        )
        .unwrap();
        writeln!(wgsl, "    let scale = {scale};").unwrap();
        writeln!(wgsl, "    if scale > 0.0 {{\n        return normalize(v / scale);\n    }}\n    return vec{lanes}<f32>(0.0);\n}}\n").unwrap();
    }
    if fresnel {
        wgsl.push_str(concat!(
            "fn mg_fresnel(normal: vec3<f32>, view: vec3<f32>, f0: f32, power: f32) -> f32 {\n",
            "    let cosine = clamp(dot(mg_unit3(normal), mg_unit3(view)), 0.0, 1.0);\n",
            "    let base = clamp(f0, 0.0, 1.0);\n",
            "    return base + (1.0 - base) * pow(1.0 - cosine, max(power, 0.0001));\n",
            "}\n\n",
        ));
    }
    wgsl.push_str("fn aether_eval_material(surface: AetherMaterialInputs) -> AetherPbrOutput {\n");
    let mut numbers = vec![0; expressions.len()];
    for (index, &id) in order.iter().enumerate() {
        let expression = &expressions[id];
        let rhs = expression_wgsl(expression, expressions, &numbers, &layout);
        let ty = expression.ty.wgsl();
        writeln!(wgsl, "    let v{index}: {ty} = {rhs};").unwrap();
        numbers[id] = index;
    }
    wgsl.push_str("    return AetherPbrOutput(\n");
    for slot in PbrSlot::ALL {
        let value = match lowered.outputs.get(&slot) {
            Some(&id) => format!("v{}", numbers[id]),
            None => literal(slot.default_value()),
        };
        let rhs = match slot {
            PbrSlot::Metallic | PbrSlot::Ao | PbrSlot::Opacity | PbrSlot::AlphaCutoff => {
                format!("clamp({value}, 0.0, 1.0)")
            }
            PbrSlot::Roughness => format!("clamp({value}, 0.04, 1.0)"),
            PbrSlot::Emissive => format!("max({value}, vec3<f32>(0.0))"),
            PbrSlot::BaseColor | PbrSlot::NormalTs => value,
        };
        writeln!(wgsl, "        {rhs}, // {}", slot.name()).unwrap();
    }
    wgsl.push_str("    );\n}\n");
    Ok((wgsl, layout))
}

// Postorder over the optimized IR keeps names independent of dead expressions and authoring IDs.
fn live_order(lowered: &Lowered<'_>) -> Vec<usize> {
    let mut order = Vec::new();
    let mut seen = vec![false; lowered.expressions.len()];
    let mut stack = Vec::new();
    for &root in lowered.outputs.values() {
        stack.push((root, false));
        while let Some((id, finish)) = stack.pop() {
            if finish {
                order.push(id);
            } else if !seen[id] {
                seen[id] = true;
                stack.push((id, true));
                stack.extend(
                    lowered.expressions[id]
                        .inputs
                        .iter()
                        .rev()
                        .map(|&input| (input, false)),
                );
            }
        }
    }
    order
}

fn expression_wgsl(
    expr: &Expr<'_>,
    expressions: &[Expr<'_>],
    numbers: &[usize],
    layout: &BindingLayout,
) -> String {
    if let Some(value) = expr.constant {
        return literal(value);
    }
    let input = |index: usize| format!("v{}", numbers[expr.inputs[index]]);
    let cast = |index: usize| {
        let value = input(index);
        if expressions[expr.inputs[index]].ty == expr.ty {
            value
        } else {
            format!("{}({value})", expr.ty.wgsl())
        }
    };
    match expr.node {
        Node::Input(builtin) => format!("surface.{}", builtin.info().0),
        Node::Parameter(name) => {
            let row = layout
                .parameters
                .binary_search_by(|p| p.name.cmp(name))
                .unwrap();
            let swizzle = &"xyzw"[..expr.ty.lanes()];
            format!("mg_params.values[{row}].{swizzle}")
        }
        Node::TextureSample { texture, .. } => {
            let index = layout
                .textures
                .binary_search_by(|t| t.name.cmp(texture))
                .unwrap();
            format!("textureSample(mg_tex{index}, mg_sampler, {})", input(0))
        }
        Node::Unary { op, .. } => {
            let x = input(0);
            let ty = expr.ty.wgsl();
            match op {
                UnaryOp::Negate => format!("-{x}"),
                UnaryOp::Abs => format!("abs({x})"),
                UnaryOp::Floor => format!("floor({x})"),
                UnaryOp::Fract => format!("fract({x})"),
                UnaryOp::Saturate => format!("clamp({x}, {ty}(0.0), {ty}(1.0))"),
                UnaryOp::Normalize => format!("mg_unit{}({x})", expr.ty.lanes()),
            }
        }
        Node::Binary {
            op: BinaryOp::Dot, ..
        } => format!("dot({}, {})", input(0), input(1)),
        Node::Binary { op, .. } => {
            let a = cast(0);
            let b = cast(1);
            match op {
                BinaryOp::Add => format!("{a} + {b}"),
                BinaryOp::Subtract => format!("{a} - {b}"),
                BinaryOp::Multiply => format!("{a} * {b}"),
                BinaryOp::Divide => format!("{a} / {b}"),
                BinaryOp::Min => format!("min({a}, {b})"),
                BinaryOp::Max => format!("max({a}, {b})"),
                BinaryOp::Pow => format!("pow({a}, {b})"),
                BinaryOp::Cross => format!("cross({a}, {b})"),
                BinaryOp::Dot => unreachable!("handled above"),
            }
        }
        Node::Lerp { .. } => format!("mix({}, {}, {})", cast(0), cast(1), cast(2)),
        Node::Panner { .. } => format!("{} + {} * {}", input(0), input(1), input(2)),
        Node::Fresnel { .. } => format!(
            "mg_fresnel({}, {}, {}, {})",
            input(0),
            input(1),
            input(2),
            input(3)
        ),
        Node::Swizzle { components, .. } => format!("{}.{components}", input(0)),
        Node::Compose(_) => {
            let components = (0..expr.inputs.len())
                .map(input)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({components})", expr.ty.wgsl())
        }
        _ => unreachable!("constants and aliases are handled during lowering"),
    }
}

fn literal(value: Value) -> String {
    let component = |v: f32| {
        if v.is_subnormal() || v.to_bits() == (-0.0_f32).to_bits() {
            format!("bitcast<f32>(0x{:08x}u)", v.to_bits())
        } else {
            format!("{v:?}f")
        }
    };
    match value {
        Value::Float(v) => component(v),
        vector => {
            let components = vector
                .lanes()
                .iter()
                .copied()
                .map(component)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{}({components})", vector.value_type().wgsl())
        }
    }
}
