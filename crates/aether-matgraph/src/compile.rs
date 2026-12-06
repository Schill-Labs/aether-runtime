use crate::wgsl::{self, BindingLayout};
use crate::{
    MaterialError, MaterialGraph, Node, NodeId, PbrSlot, Result, ValidatedGraph, Value, ValueType,
};
use aether_diag::codes::{MG_LIMIT, MG_OVERRIDE, MG_PERMUTATION};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

// Bound expansion of nested reusable subgraphs, including alias-only nodes.
const MAX_SPECIALIZED_NODES: usize = 65_536;

/// Overrides for a validated material graph. Missing entries inherit their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialInstance {
    pub parameters: BTreeMap<String, Value>,
    pub textures: BTreeMap<String, String>,
    pub switches: BTreeMap<String, bool>,
}

impl MaterialInstance {
    fn validate(&self, graph: &MaterialGraph) -> Result<()> {
        for (name, value) in &self.parameters {
            if !value.finite()
                || !graph
                    .parameters
                    .get(name)
                    .is_some_and(|default| default.value_type() == value.value_type())
            {
                return Err(MaterialError::new(
                    &MG_OVERRIDE,
                    format!("instance.parameters.{name}"),
                    "Expected a finite value of the declared parameter type",
                ));
            }
        }
        for (name, asset) in &self.textures {
            if !graph.textures.contains_key(name) || asset.trim().is_empty() {
                return Err(MaterialError::new(
                    &MG_OVERRIDE,
                    format!("instance.textures.{name}"),
                    "Expected a texture asset ID for a declared texture",
                ));
            }
        }
        for name in self.switches.keys() {
            if !graph.switches.contains_key(name) {
                return Err(MaterialError::new(
                    &MG_OVERRIDE,
                    format!("instance.switches.{name}"),
                    "Unknown static parameter",
                ));
            }
        }
        Ok(())
    }

    fn switch(&self, graph: &MaterialGraph, name: &str) -> bool {
        self.switches
            .get(name)
            .copied()
            .unwrap_or_else(|| graph.switches[name])
    }
}

/// SHA-256 identity of the specialized WGSL and its public resource ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PermutationKey([u8; 32]);

impl PermutationKey {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for PermutationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Fragment evaluator source and reflection for a graph specialization.
#[derive(Debug)]
pub struct CompiledMaterial<'a> {
    graph: &'a MaterialGraph,
    wgsl: String,
    layout: BindingLayout,
    key: PermutationKey,
    switches: BTreeMap<&'a str, bool>,
}

/// Bindings in layout order, ready for the renderer to upload and resolve.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceBindings {
    /// One aligned 16-byte row per live numeric parameter with unused lanes set to zero.
    pub uniform_rows: Vec<[f32; 4]>,
    /// Opaque asset IDs in the order of the live texture bindings.
    pub texture_assets: Vec<String>,
}

impl CompiledMaterial<'_> {
    pub fn wgsl(&self) -> &str {
        &self.wgsl
    }

    pub fn layout(&self) -> &BindingLayout {
        &self.layout
    }

    pub fn key(&self) -> PermutationKey {
        self.key
    }

    /// Resolve inherited and overridden bindings without re-emitting or rebuilding the shader.
    pub fn bind_instance(&self, instance: &MaterialInstance) -> Result<InstanceBindings> {
        instance.validate(self.graph)?;
        for (&name, &enabled) in &self.switches {
            if instance.switch(self.graph, name) != enabled {
                return Err(MaterialError::new(
                    &MG_PERMUTATION,
                    format!("instance.switches.{name}"),
                    "Compile the instance with its new static parameter value",
                ));
            }
        }
        Ok(InstanceBindings {
            uniform_rows: self
                .layout
                .parameters
                .iter()
                .map(|binding| {
                    let name = &binding.name;
                    let value = instance
                        .parameters
                        .get(name)
                        .unwrap_or(&self.graph.parameters[name]);
                    let lanes = value.lanes();
                    let mut row = [0.0; 4];
                    row[..lanes.len()].copy_from_slice(lanes);
                    row
                })
                .collect(),
            texture_assets: self
                .layout
                .textures
                .iter()
                .map(|binding| {
                    instance
                        .textures
                        .get(&binding.name)
                        .unwrap_or(&self.graph.textures[&binding.name].asset)
                        .clone()
                })
                .collect(),
        })
    }
}

impl MaterialGraph {
    /// Validate and compile a single requested specialization.
    pub fn compile(&self, instance: &MaterialInstance) -> Result<CompiledMaterial<'_>> {
        self.validate()?.compile(instance)
    }
}

impl<'a> ValidatedGraph<'a> {
    /// Compile a single specialization with cached graph validation and pin inference.
    pub fn compile(&self, instance: &MaterialInstance) -> Result<CompiledMaterial<'a>> {
        instance.validate(self.graph)?;
        let lowered = lower(self, instance)?;
        let (wgsl, layout) = wgsl::emit(self.graph, &lowered)?;
        let mut hash = Sha256::new();
        hash.update(b"aether.matgraph.wgsl.v1\0");
        hash_text(&mut hash, &wgsl);
        hash.update((layout.parameters.len() as u64).to_le_bytes());
        for binding in &layout.parameters {
            hash_text(&mut hash, &binding.name);
        }
        hash.update((layout.textures.len() as u64).to_le_bytes());
        for binding in &layout.textures {
            hash_text(&mut hash, &binding.name);
            hash.update([u8::from(binding.color_space == crate::ColorSpace::Srgb)]);
        }
        Ok(CompiledMaterial {
            graph: self.graph,
            wgsl,
            layout,
            key: PermutationKey(hash.finalize().into()),
            switches: lowered.switches,
        })
    }
}

fn hash_text(hash: &mut Sha256, text: &str) {
    hash.update((text.len() as u64).to_le_bytes());
    hash.update(text.as_bytes());
}

pub(crate) struct Expr<'a> {
    pub node: &'a Node,
    pub ty: ValueType,
    pub inputs: Vec<usize>,
    pub constant: Option<Value>,
}

pub(crate) struct Lowered<'a> {
    pub expressions: Vec<Expr<'a>>,
    pub outputs: BTreeMap<PbrSlot, usize>,
    switches: BTreeMap<&'a str, bool>,
}

type NodeRef = (usize, NodeId);

#[derive(Default)]
struct Frame<'a> {
    function: Option<&'a str>,
    caller: Option<(usize, &'a [NodeId])>,
    values: BTreeMap<NodeId, usize>,
}

enum Work {
    Visit(NodeRef),
    Alias(NodeRef, NodeRef),
    Emit(NodeRef),
}

fn lower<'a>(compiled: &ValidatedGraph<'a>, instance: &MaterialInstance) -> Result<Lowered<'a>> {
    let graph = compiled.graph;
    let mut lowered = Lowered {
        expressions: Vec::new(),
        outputs: BTreeMap::new(),
        switches: BTreeMap::new(),
    };
    let mut frames = vec![Frame::default()];
    let mut steps = 0;
    let mut work = Vec::new();
    for (&slot, &root) in &graph.outputs {
        work.push(Work::Visit((0, root)));
        while let Some(task) = work.pop() {
            let (frame, id) = match task {
                Work::Visit(node) | Work::Alias(node, _) | Work::Emit(node) => node,
            };
            let scope = frames[frame].function;
            let node = match scope {
                Some(name) => &graph.functions[name].nodes[&id],
                None => &graph.nodes[&id],
            };
            match task {
                Work::Visit(_) => {
                    if frames[frame].values.contains_key(&id) {
                        continue;
                    }
                    steps += 1;
                    if steps > MAX_SPECIALIZED_NODES {
                        return Err(MaterialError::new(
                            &MG_LIMIT,
                            "material",
                            format!(
                            "Static specialization exceeds {MAX_SPECIALIZED_NODES} expanded nodes"
                        ),
                        ));
                    }
                    let target = match node {
                        Node::Argument(index) => {
                            let (caller, args) = frames[frame].caller.expect("validated argument");
                            (caller, args[*index])
                        }
                        Node::StaticSwitch {
                            parameter,
                            branches,
                        } => {
                            let enabled = instance.switch(graph, parameter);
                            lowered.switches.insert(parameter, enabled);
                            (frame, branches[usize::from(!enabled)])
                        }
                        Node::Call {
                            function,
                            arguments,
                        } => {
                            let child = frames.len();
                            frames.push(Frame {
                                function: Some(function),
                                caller: Some((frame, arguments)),
                                values: BTreeMap::new(),
                            });
                            (child, graph.functions[function].output)
                        }
                        _ => {
                            work.push(Work::Emit((frame, id)));
                            work.extend(
                                node.dependencies()
                                    .iter()
                                    .rev()
                                    .map(|&input| Work::Visit((frame, input))),
                            );
                            continue;
                        }
                    };
                    work.push(Work::Alias((frame, id), target));
                    work.push(Work::Visit(target));
                }
                Work::Alias(_, (target_frame, target_id)) => {
                    let value = frames[target_frame].values[&target_id];
                    frames[frame].values.insert(id, value);
                }
                Work::Emit(_) => {
                    let ty = match scope {
                        Some(name) => compiled.function_types[name][&id],
                        None => compiled.root_types[&id],
                    };
                    let mut inputs: Vec<_> = node
                        .dependencies()
                        .iter()
                        .map(|input| frames[frame].values[input])
                        .collect();
                    let constant = crate::fold::fold(node, ty, &inputs, &lowered.expressions);
                    if constant.is_some() {
                        inputs.clear();
                    }
                    frames[frame].values.insert(id, lowered.expressions.len());
                    lowered.expressions.push(Expr {
                        node,
                        ty,
                        inputs,
                        constant,
                    });
                }
            }
        }
        lowered.outputs.insert(slot, frames[0].values[&root]);
    }
    Ok(lowered)
}
