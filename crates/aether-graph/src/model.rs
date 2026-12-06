use crate::GraphError;
use aether_diag::codes::{GR_DECLARATION, GR_FORMAT, GR_LIMIT};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::sync::Arc;

pub const SCHEMA: &str = "aether.graph.v1";
pub const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_PARAMS: usize = 64;

pub type NodeId = u32;
pub type PinIndex = u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Bool,
    Int,
    Float,
    Text,
    Vec3,
    Entity,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Arc<str>),
    Vec3([f64; 3]),
    Entity(u64),
}

impl Value {
    pub fn ty(&self) -> Type {
        match self {
            Self::Bool(_) => Type::Bool,
            Self::Int(_) => Type::Int,
            Self::Float(_) => Type::Float,
            Self::Text(_) => Type::Text,
            Self::Vec3(_) => Type::Vec3,
            Self::Entity(_) => Type::Entity,
        }
    }

    /// Checks the value domain used at both asset and runtime boundaries.
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Float(value) => value.is_finite(),
            Self::Vec3(value) => value.iter().all(|component| component.is_finite()),
            Self::Text(value) => value.len() <= MAX_TEXT_BYTES,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    pub name: String,
    pub initial: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    pub ty: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineKind {
    Event,
    Function,
    Macro,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routine {
    pub name: String,
    pub kind: RoutineKind,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    #[serde(default)]
    pub result: Option<Type>,
    #[serde(default)]
    pub locals: Vec<Variable>,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

impl Routine {
    pub fn new(name: impl Into<String>, kind: RoutineKind) -> Self {
        Self {
            name: name.into(),
            kind,
            parameters: Vec::new(),
            result: None,
            locals: Vec::new(),
            nodes: Vec::new(),
            wires: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub schema: String,
    #[serde(default)]
    pub globals: Vec<Variable>,
    pub routines: Vec<Routine>,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            schema: SCHEMA.into(),
            globals: Vec::new(),
            routines: Vec::new(),
        }
    }
}

impl Graph {
    /// Parses the v1 source format. Use `validate` or `compile` to check graph semantics.
    pub fn from_json(json: &str) -> Result<Self, GraphError> {
        if json.len() > MAX_JSON_BYTES {
            return Err(GraphError::new(&GR_LIMIT, "graph JSON exceeds 8 MiB"));
        }
        let graph: Self = serde_json::from_str(json)
            .map_err(|error| GraphError::new(&GR_FORMAT, error.to_string()))?;
        graph.check_schema()?;
        Ok(graph)
    }

    /// Serializes source in authoring order. Validates graph semantics before writing.
    pub fn to_json(&self) -> Result<String, GraphError> {
        self.validate()?;
        let mut json = GraphJson(Vec::new());
        serde_json::to_writer_pretty(&mut json, self).map_err(|error| {
            let code = if error.is_io() { &GR_LIMIT } else { &GR_FORMAT };
            GraphError::new(code, error.to_string())
        })?;
        String::from_utf8(json.0).map_err(|error| GraphError::new(&GR_FORMAT, error.to_string()))
    }

    pub(crate) fn check_schema(&self) -> Result<(), GraphError> {
        if self.schema != SCHEMA {
            return Err(GraphError::new(
                &GR_FORMAT,
                "expected schema aether.graph.v1",
            ));
        }
        Ok(())
    }

    /// Returns the authoritative ordered pins for an authored node.
    pub fn pins(&self, routine: &str, id: NodeId) -> Result<Pins, GraphError> {
        let routine = self
            .routines
            .iter()
            .find(|body| body.name == routine)
            .ok_or_else(|| {
                GraphError::new(&GR_DECLARATION, format!("unknown routine {routine:?}"))
            })?;
        let node = routine
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| GraphError::new(&GR_DECLARATION, format!("unknown node {id}")))?;
        node.kind
            .pins(
                routine,
                |name| self.routines.iter().find(|target| target.name == name),
                |scope, name| {
                    let vars = match scope {
                        Scope::Global => &self.globals,
                        Scope::Local => &routine.locals,
                    };
                    vars.iter()
                        .find(|var| var.name == name)
                        .map(|var| var.initial.ty())
                },
            )
            .map_err(|error| error.at(node_span(&routine.name, id)))
    }
}

struct GraphJson(Vec<u8>);

impl Write for GraphJson {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_JSON_BYTES - self.0.len() {
            return Err(io::Error::other("graph JSON exceeds 8 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    #[serde(default)]
    pub defaults: Vec<DefaultInput>,
}

impl Node {
    pub fn new(id: NodeId, kind: NodeKind) -> Self {
        Self {
            id,
            kind,
            defaults: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefaultInput {
    pub pin: PinIndex,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub node: NodeId,
    pub pin: PinIndex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub from: Port,
    pub to: Port,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Global,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Min,
    Max,
    Equal,
    Less,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeKind {
    Entry {},
    Pass {},
    Branch {},
    Return {},
    Constant {
        value: Value,
    },
    Parameter {
        index: u16,
    },
    Get {
        scope: Scope,
        name: String,
    },
    Set {
        scope: Scope,
        name: String,
    },
    Binary {
        operator: BinaryOp,
        ty: Type,
    },
    Not {},
    Call {
        routine: String,
    },
    Expand {
        routine: String,
    },
    Emit {
        event: String,
        payload: Option<Type>,
    },
    Delay {},
    Await {
        operation: String,
        parameters: Vec<Parameter>,
        result: Type,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinKind {
    Exec,
    Data(Type),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    pub kind: PinKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins {
    pub inputs: Vec<Pin>,
    pub outputs: Vec<Pin>,
}

impl NodeKind {
    pub(crate) fn pins<'a>(
        &self,
        body: &Routine,
        lookup: impl Fn(&str) -> Option<&'a Routine>,
        variable: impl Fn(Scope, &str) -> Option<Type>,
    ) -> Result<Pins, GraphError> {
        use NodeKind::*;
        use PinKind::{Data, Exec};
        let pin = |name: &str, kind| Pin {
            name: name.into(),
            kind,
        };
        let exec = || pin("in", Exec);
        let then = || pin("then", Exec);
        let input = |ty| pin("value", Data(ty));
        let output = |ty| pin("value", Data(ty));
        let parameters = |params: &[self::Parameter]| {
            params
                .iter()
                .map(|param| pin(&param.name, Data(param.ty)))
                .collect::<Vec<_>>()
        };
        let bad = |message| GraphError::new(&GR_DECLARATION, message);
        let (inputs, outputs) = match self {
            Entry {} => (vec![], vec![then()]),
            Pass {} => (vec![exec()], vec![then()]),
            Branch {} => (
                vec![exec(), pin("condition", Data(Type::Bool))],
                vec![pin("true", Exec), pin("false", Exec)],
            ),
            Return {} => {
                let mut inputs = vec![exec()];
                inputs.extend(body.result.map(input));
                (inputs, vec![])
            }
            Constant { value } => (vec![], vec![output(value.ty())]),
            Parameter { index } => {
                let param = body
                    .parameters
                    .get(usize::from(*index))
                    .ok_or_else(|| bad(format!("parameter index {index} is out of range")))?;
                (vec![], vec![pin(&param.name, Data(param.ty))])
            }
            Get { scope, name } | Set { scope, name } => {
                let ty = variable(*scope, name)
                    .ok_or_else(|| bad(format!("unknown {scope:?} variable {name:?}")))?;
                if matches!(self, Get { .. }) {
                    (vec![], vec![output(ty)])
                } else {
                    (vec![exec(), input(ty)], vec![then()])
                }
            }
            Binary { operator, ty } => {
                let result = operator
                    .result(*ty)
                    .ok_or_else(|| bad(format!("{operator:?} does not accept {ty:?}")))?;
                (
                    vec![pin("left", Data(*ty)), pin("right", Data(*ty))],
                    vec![output(result)],
                )
            }
            Not {} => (vec![input(Type::Bool)], vec![output(Type::Bool)]),
            Call { routine } | Expand { routine } => {
                let kind = if matches!(self, Call { .. }) {
                    RoutineKind::Function
                } else {
                    RoutineKind::Macro
                };
                let target = lookup(routine)
                    .filter(|target| target.kind == kind)
                    .ok_or_else(|| bad(format!("unknown {kind:?} {routine:?}")))?;
                let mut inputs = vec![exec()];
                inputs.extend(parameters(&target.parameters));
                let mut outputs = vec![then()];
                outputs.extend(target.result.map(|ty| pin("result", Data(ty))));
                (inputs, outputs)
            }
            Emit { payload, .. } => {
                let mut inputs = vec![exec()];
                inputs.extend(payload.map(|ty| pin("payload", Data(ty))));
                (inputs, vec![then()])
            }
            Delay {} => (vec![exec(), pin("ticks", Data(Type::Int))], vec![then()]),
            Await {
                parameters: params,
                result,
                ..
            } => {
                let mut inputs = vec![exec()];
                inputs.extend(parameters(params));
                (inputs, vec![then(), pin("result", Data(*result))])
            }
        };
        Ok(Pins { inputs, outputs })
    }
}

impl BinaryOp {
    pub(crate) fn result(self, ty: Type) -> Option<Type> {
        match (self, ty) {
            (Self::Equal, _) => Some(Type::Bool),
            (Self::And | Self::Or, Type::Bool) => Some(Type::Bool),
            (Self::Less, Type::Int | Type::Float) => Some(Type::Bool),
            (Self::Add | Self::Subtract, Type::Vec3) => Some(ty),
            (
                Self::Add
                | Self::Subtract
                | Self::Multiply
                | Self::Divide
                | Self::Remainder
                | Self::Min
                | Self::Max,
                Type::Int | Type::Float,
            ) => Some(ty),
            _ => None,
        }
    }
}

pub(crate) fn node_span(routine: &str, id: NodeId) -> String {
    format!("routines[{routine:?}].nodes[{id}]")
}
