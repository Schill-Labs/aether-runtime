use crate::{BinaryOp, MaterialError, MaterialGraph, Node, NodeId, Result, UnaryOp, ValueType};
use aether_diag::codes::{MG_CYCLE, MG_REFERENCE, MG_TYPE, MG_VALUE};
use aether_diag::CodeInfo;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

type Types = BTreeMap<NodeId, ValueType>;

/// An immutable graph with pin types checked for every node, including inactive branches.
#[derive(Debug)]
pub struct ValidatedGraph<'a> {
    pub(crate) graph: &'a MaterialGraph,
    pub(crate) root_types: Types,
    pub(crate) function_types: BTreeMap<&'a str, Types>,
}

impl ValidatedGraph<'_> {
    pub fn graph(&self) -> &MaterialGraph {
        self.graph
    }

    pub fn node_type(&self, id: NodeId) -> Option<ValueType> {
        self.root_types.get(&id).copied()
    }

    pub fn function_node_type(&self, function: &str, id: NodeId) -> Option<ValueType> {
        self.function_types.get(function)?.get(&id).copied()
    }
}

impl MaterialGraph {
    /// Validate references, function signatures, values and pin types across all variants.
    pub fn validate(&self) -> Result<ValidatedGraph<'_>> {
        for (name, value) in &self.parameters {
            validate_name("parameter", name)?;
            if !value.finite() {
                return Err(MaterialError::new(
                    &MG_VALUE,
                    format!("parameters.{name}"),
                    "Expected finite components",
                ));
            }
        }
        for (name, texture) in &self.textures {
            validate_name("texture", name)?;
            if texture.asset.trim().is_empty() {
                return Err(MaterialError::new(
                    &MG_VALUE,
                    format!("textures.{name}"),
                    "Expected a texture asset ID",
                ));
            }
        }
        for name in self.switches.keys() {
            validate_name("switch", name)?;
        }
        for name in self.functions.keys() {
            validate_name("function", name)?;
        }

        dependency_order(
            self.functions.keys().map(String::as_str),
            "functions",
            |name| {
                let mut calls = BTreeSet::new();
                for (&id, node) in &self.functions[name].nodes {
                    if let Node::Call { function, .. } = node {
                        if !self.functions.contains_key(function) {
                            return Err(MaterialError::new(
                                &MG_REFERENCE,
                                format!("functions.{name}.nodes[{id}]"),
                                format!("Unknown function {function:?}"),
                            ));
                        }
                        calls.insert(function.as_str());
                    }
                }
                Ok(calls.into_iter().collect())
            },
        )?;

        let mut function_types = BTreeMap::new();
        for (name, function) in &self.functions {
            let scope = format!("functions.{name}");
            let types = self.infer(&function.nodes, &scope, &function.inputs)?;
            check_output(&types, function.output, function.output_type, || {
                format!("{scope}.output")
            })?;
            function_types.insert(name.as_str(), types);
        }
        let root_types = self.infer(&self.nodes, "material", &[])?;
        for (&slot, &id) in &self.outputs {
            check_output(&root_types, id, slot.default_value().value_type(), || {
                format!("outputs.{}", slot.name())
            })?;
        }
        Ok(ValidatedGraph {
            graph: self,
            root_types,
            function_types,
        })
    }

    fn infer(
        &self,
        nodes: &BTreeMap<NodeId, Node>,
        scope: &str,
        arguments: &[ValueType],
    ) -> Result<Types> {
        use ValueType::{Float, Vec2, Vec3, Vec4};

        let order = dependency_order(nodes.keys().copied(), scope, |id| {
            let dependencies = nodes[&id].dependencies();
            for child in dependencies {
                if !nodes.contains_key(child) {
                    return Err(MaterialError::new(
                        &MG_REFERENCE,
                        format!("{scope}.nodes[{id}]"),
                        format!("Unknown input node {child}"),
                    ));
                }
            }
            Ok(dependencies.to_vec())
        })?;

        let mut types = Types::new();
        for id in order {
            let node = &nodes[&id];
            let error = |code: &CodeInfo, message: String| {
                MaterialError::new(code, format!("{scope}.nodes[{id}]"), message)
            };
            let exact = |input: NodeId, expected: ValueType| {
                let actual = types[&input];
                if actual == expected {
                    Ok(())
                } else {
                    Err(error(
                        &MG_TYPE,
                        format!("Input node {input} is {actual:?}, expected {expected:?}"),
                    ))
                }
            };
            let ty = match node {
                Node::Constant(value) => {
                    if !value.finite() {
                        return Err(error(&MG_VALUE, "Expected finite components".into()));
                    }
                    value.value_type()
                }
                Node::Input(input) => input.info().1,
                Node::Parameter(name) => self
                    .parameters
                    .get(name)
                    .ok_or_else(|| error(&MG_REFERENCE, format!("Unknown parameter {name:?}")))?
                    .value_type(),
                Node::Argument(index) => *arguments.get(*index).ok_or_else(|| {
                    error(&MG_REFERENCE, format!("Unknown function argument {index}"))
                })?,
                Node::Unary { op, value } => {
                    let ty = types[value];
                    if *op == UnaryOp::Normalize && ty == Float {
                        return Err(error(&MG_TYPE, "Normalize requires a vector".into()));
                    }
                    ty
                }
                Node::Binary { op, inputs: [a, b] } => match op {
                    BinaryOp::Cross => {
                        exact(*a, Vec3)?;
                        exact(*b, Vec3)?;
                        Vec3
                    }
                    BinaryOp::Dot => {
                        let ty = types[a];
                        if ty == Float {
                            return Err(error(&MG_TYPE, "Dot requires vectors".into()));
                        }
                        exact(*b, ty)?;
                        Float
                    }
                    _ => common_type(types[a], types[b]).ok_or_else(|| {
                        error(
                            &MG_TYPE,
                            format!(
                                "Incompatible operand types {:?} and {:?}",
                                types[a], types[b]
                            ),
                        )
                    })?,
                },
                Node::Lerp { inputs: [a, b, t] } => {
                    let ty = common_type(types[a], types[b]).ok_or_else(|| {
                        error(
                            &MG_TYPE,
                            format!(
                                "Incompatible Lerp endpoints {:?} and {:?}",
                                types[a], types[b]
                            ),
                        )
                    })?;
                    if types[t] != Float {
                        exact(*t, ty)?;
                    }
                    ty
                }
                Node::Fresnel {
                    inputs: [normal, view, f0, power],
                } => {
                    exact(*normal, Vec3)?;
                    exact(*view, Vec3)?;
                    exact(*f0, Float)?;
                    exact(*power, Float)?;
                    Float
                }
                Node::Panner {
                    inputs: [uv, velocity, time],
                } => {
                    exact(*uv, Vec2)?;
                    exact(*velocity, Vec2)?;
                    exact(*time, Float)?;
                    Vec2
                }
                Node::TextureSample { texture, uv } => {
                    if !self.textures.contains_key(texture) {
                        return Err(error(&MG_REFERENCE, format!("Unknown texture {texture:?}")));
                    }
                    exact(*uv, Vec2)?;
                    Vec4
                }
                Node::Swizzle { value, components } => {
                    let ty = types[value];
                    ValueType::from_lanes(components.len())
                        .filter(|_| {
                            ty != Float
                                && components
                                    .bytes()
                                    .all(|c| channel(c).is_some_and(|lane| lane < ty.lanes()))
                        })
                        .ok_or_else(|| {
                            error(
                                &MG_VALUE,
                                format!("Invalid swizzle {components:?} for {ty:?}"),
                            )
                        })?
                }
                Node::Compose(components) => {
                    for &input in components {
                        exact(input, Float)?;
                    }
                    ValueType::from_lanes(components.len())
                        .filter(|ty| *ty != Float)
                        .ok_or_else(|| {
                            error(&MG_TYPE, "Compose requires two to four scalars".into())
                        })?
                }
                Node::Call {
                    function,
                    arguments,
                } => {
                    let signature = self.functions.get(function).ok_or_else(|| {
                        error(&MG_REFERENCE, format!("Unknown function {function:?}"))
                    })?;
                    if arguments.len() != signature.inputs.len() {
                        return Err(error(
                            &MG_TYPE,
                            format!(
                                "Function {function:?} expects {} arguments, got {}",
                                signature.inputs.len(),
                                arguments.len()
                            ),
                        ));
                    }
                    for (&argument, &expected) in arguments.iter().zip(&signature.inputs) {
                        exact(argument, expected)?;
                    }
                    signature.output_type
                }
                Node::StaticSwitch {
                    parameter,
                    branches: [yes, no],
                } => {
                    if !self.switches.contains_key(parameter) {
                        return Err(error(
                            &MG_REFERENCE,
                            format!("Unknown static parameter {parameter:?}"),
                        ));
                    }
                    exact(*no, types[yes])?;
                    types[yes]
                }
            };
            types.insert(id, ty);
        }
        Ok(types)
    }
}

fn validate_name(kind: &str, name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(MaterialError::new(
            &MG_VALUE,
            kind,
            format!("Invalid {kind} name {name:?}"),
        ));
    }
    Ok(())
}

fn check_output(
    types: &Types,
    id: NodeId,
    expected: ValueType,
    span: impl FnOnce() -> String,
) -> Result<()> {
    match types.get(&id) {
        Some(&actual) if actual == expected => Ok(()),
        Some(actual) => Err(MaterialError::new(
            &MG_TYPE,
            span(),
            format!("Output node {id} is {actual:?}, expected {expected:?}"),
        )),
        None => Err(MaterialError::new(
            &MG_REFERENCE,
            span(),
            format!("Unknown output node {id}"),
        )),
    }
}

fn common_type(a: ValueType, b: ValueType) -> Option<ValueType> {
    match (a, b) {
        (a, b) if a == b || b == ValueType::Float => Some(a),
        (ValueType::Float, b) => Some(b),
        _ => None,
    }
}

pub(crate) fn channel(c: u8) -> Option<usize> {
    b"xyzw".iter().position(|&ch| ch == c)
}

// Iterative DFS keeps even deep authored graphs off the Rust call stack.
fn dependency_order<K: Copy + Ord + Display>(
    roots: impl Iterator<Item = K>,
    scope: &str,
    mut dependencies: impl FnMut(K) -> Result<Vec<K>>,
) -> Result<Vec<K>> {
    let mut state = BTreeMap::new();
    let mut order = Vec::new();
    let mut stack = Vec::new();
    for root in roots {
        stack.push((root, false));
        while let Some((id, finish)) = stack.pop() {
            if finish {
                state.insert(id, true);
                order.push(id);
            } else {
                match state.get(&id) {
                    Some(true) => continue,
                    Some(false) => {
                        return Err(MaterialError::new(
                            &MG_CYCLE,
                            scope,
                            format!("Dependency cycle returns to {id}"),
                        ))
                    }
                    None => {}
                }
                state.insert(id, false);
                stack.push((id, true));
                stack.extend(
                    dependencies(id)?
                        .into_iter()
                        .rev()
                        .map(|child| (child, false)),
                );
            }
        }
    }
    Ok(order)
}
