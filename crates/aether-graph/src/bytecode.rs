use crate::validate::{Body, Checked, Input};
use crate::*;
use aether_diag::codes::GR_LIMIT;
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_WORDS: usize = 1_048_576;
const MAX_FRAME_SLOTS: usize = 16_384;
const OPERAND_MASK: u32 = 0x00ff_ffff;

/// A source node's persistent identity within the asset.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeRef {
    pub routine: Arc<str>,
    pub node: NodeId,
}

impl NodeRef {
    pub fn new(routine: impl Into<Arc<str>>, node: NodeId) -> Self {
        Self {
            routine: routine.into(),
            node,
        }
    }
}

/// A node and its macro call sites, from outermost to innermost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub node: NodeRef,
    pub expansion: Arc<[NodeRef]>,
}

/// Immutable compiler output. The instruction layout is internal to this crate.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub(crate) words: Vec<u32>,
    pub(crate) constants: Vec<Value>,
    pub(crate) globals: Vec<(Arc<str>, Value)>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) locations: Vec<Location>,
    pub(crate) externals: Vec<External>,
    pub(crate) math_sites: BTreeMap<usize, NodeRef>,
}

impl Program {
    /// Instruction stream size in bytes, excluding pools and debug metadata.
    pub fn bytecode_bytes(&self) -> usize {
        self.words.len() * size_of::<u32>()
    }

    /// Events that can be dispatched, in name order, and their argument signatures.
    pub fn events(&self) -> impl Iterator<Item = (&str, &[Parameter])> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == RoutineKind::Event)
            .map(|entry| (&*entry.name, entry.parameters.as_slice()))
    }

    pub(crate) fn instruction(&self, pc: usize) -> (Opcode, usize) {
        let word = self.words[pc];
        (
            OPCODES[(word >> 24) as usize],
            (word & OPERAND_MASK) as usize,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub(crate) name: Arc<str>,
    pub(crate) kind: RoutineKind,
    pub(crate) parameters: Vec<Parameter>,
    pub(crate) locals: Vec<(Arc<str>, Value)>,
    pub(crate) slots: usize,
    pub(crate) pc: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct External {
    pub(crate) name: Arc<str>,
    pub(crate) args: usize,
    pub(crate) result: Option<Type>,
}

macro_rules! instruction_set {
    ($($op:ident),+ $(,)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Opcode { $($op),+ }
        const OPCODES: &[Opcode] = &[$(Opcode::$op),+];
    };
}

instruction_set!(
    Mark,
    Push,
    LoadGlobal,
    StoreGlobal,
    LoadLocal,
    StoreLocal,
    LoadTemp,
    StoreTemp,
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
    Not,
    Jump,
    JumpFalse,
    Call,
    Return,
    Emit,
    Delay,
    Await,
);

impl From<BinaryOp> for Opcode {
    fn from(op: BinaryOp) -> Self {
        match op {
            BinaryOp::Add => Self::Add,
            BinaryOp::Subtract => Self::Subtract,
            BinaryOp::Multiply => Self::Multiply,
            BinaryOp::Divide => Self::Divide,
            BinaryOp::Remainder => Self::Remainder,
            BinaryOp::Min => Self::Min,
            BinaryOp::Max => Self::Max,
            BinaryOp::Equal => Self::Equal,
            BinaryOp::Less => Self::Less,
            BinaryOp::And => Self::And,
            BinaryOp::Or => Self::Or,
        }
    }
}

/// Validates and lowers a source graph to deterministic wordcode.
pub fn compile(graph: &Graph) -> Result<Program, GraphError> {
    let checked = Checked::new(graph)?;
    let globals = checked
        .globals
        .iter()
        .map(|(&name, &value)| (Arc::from(name), value.clone()))
        .collect();
    let bodies: Vec<_> = checked
        .bodies
        .values()
        .filter(|body| body.routine.kind != RoutineKind::Macro)
        .collect();
    let entry_ids = bodies
        .iter()
        .enumerate()
        .map(|(index, body)| (body.routine.name.as_str(), index))
        .collect();
    let mut compiler = Compiler {
        checked: &checked,
        entry_ids,
        global_ids: checked
            .globals
            .keys()
            .enumerate()
            .map(|(index, &name)| (name, index))
            .collect(),
        constant_ids: BTreeMap::new(),
        program: Program {
            words: Vec::new(),
            constants: Vec::new(),
            globals,
            entries: Vec::new(),
            locations: Vec::new(),
            externals: Vec::new(),
            math_sites: BTreeMap::new(),
        },
    };
    for body in bodies {
        let mut slots = 0;
        let layout = Layout::allocate(body, &mut slots)?;
        let pc = compiler.body(body, &layout, &[], Exit::Frame, &mut slots)?;
        compiler.program.entries.push(Entry {
            name: Arc::from(body.routine.name.as_str()),
            kind: body.routine.kind,
            parameters: body.routine.parameters.clone(),
            locals: body
                .locals
                .iter()
                .map(|(&name, &value)| (Arc::from(name), value.clone()))
                .collect(),
            slots,
            pc,
        });
    }
    Ok(compiler.program)
}

struct Compiler<'a> {
    checked: &'a Checked<'a>,
    entry_ids: BTreeMap<&'a str, usize>,
    global_ids: BTreeMap<&'a str, usize>,
    constant_ids: BTreeMap<ConstantKey, usize>,
    program: Program,
}

struct Layout<'a> {
    params: usize,
    locals: BTreeMap<&'a str, usize>,
    results: BTreeMap<usize, usize>,
}

impl<'a> Layout<'a> {
    fn allocate(body: &Body<'a>, slots: &mut usize) -> Result<Self, GraphError> {
        let params = *slots;
        *slots += body.routine.parameters.len();
        let mut slot = || {
            let value = *slots;
            *slots += 1;
            value
        };
        let locals = body.locals.keys().map(|&name| (name, slot())).collect();
        let results = body
            .execution
            .iter()
            .copied()
            .filter(|&index| body.nodes[index].has_result)
            .map(|index| (index, slot()))
            .collect();
        if *slots > MAX_FRAME_SLOTS {
            return Err(GraphError::new(
                &GR_LIMIT,
                "routine with expansions exceeds 16384 frame slots",
            ));
        }
        Ok(Self {
            params,
            locals,
            results,
        })
    }
}

#[derive(Clone, Copy)]
enum Exit {
    Frame,
    Inline { then: usize, result: Option<usize> },
}

impl<'a> Compiler<'a> {
    fn body(
        &mut self,
        body: &Body<'a>,
        layout: &Layout<'a>,
        expansion: &[NodeRef],
        exit: Exit,
        slots: &mut usize,
    ) -> Result<usize, GraphError> {
        let name: Arc<str> = Arc::from(body.routine.name.as_str());
        let expansion = Arc::<[NodeRef]>::from(expansion);
        let mut pcs = BTreeMap::new();
        let mut branches = Vec::new();
        let mut inlines = Vec::new();
        let mut temps = BTreeMap::new();
        for &index in &body.execution {
            let node = &body.nodes[index];
            let node_ref = NodeRef::new(name.clone(), node.source.id);
            pcs.insert(index, self.pc());
            let location = self.program.locations.len();
            self.op(Opcode::Mark, location)?;
            self.program.locations.push(Location {
                node: node_ref.clone(),
                expansion: expansion.clone(),
            });

            temps.clear();
            for (slot, &pure) in node.evaluation.iter().enumerate() {
                let data = &body.nodes[pure];
                self.inputs(&data.inputs, layout, &temps)?;
                match &data.source.kind {
                    NodeKind::Constant { value } => self.push(value)?,
                    NodeKind::Parameter { index } => {
                        self.op(Opcode::LoadLocal, layout.params + usize::from(*index))?
                    }
                    NodeKind::Get { scope, name } => self.variable(*scope, name, layout, false)?,
                    NodeKind::Binary { operator, .. } => {
                        let pc = self.pc();
                        self.op((*operator).into(), 0)?;
                        self.program
                            .math_sites
                            .insert(pc, NodeRef::new(name.clone(), data.source.id));
                    }
                    NodeKind::Not {} => self.op(Opcode::Not, 0)?,
                    _ => unreachable!("checked pure node"),
                }
                self.op(Opcode::StoreTemp, slot)?;
                temps.insert(pure, slot);
            }
            self.inputs(&node.inputs, layout, &temps)?;
            match &node.source.kind {
                NodeKind::Entry {} | NodeKind::Pass {} => {}
                NodeKind::Branch {} => {
                    branches.push((self.pc(), Opcode::JumpFalse, node.next[1]));
                    self.op(Opcode::JumpFalse, 0)?;
                }
                NodeKind::Return {} => {
                    self.end(exit, body.routine.result.is_some())?;
                    continue;
                }
                NodeKind::Set { scope, name } => self.variable(*scope, name, layout, true)?,
                NodeKind::Call { routine } => {
                    self.op(Opcode::Call, self.entry_ids[routine.as_str()])?;
                    if let Some(&slot) = layout.results.get(&index) {
                        self.op(Opcode::StoreLocal, slot)?;
                    }
                }
                NodeKind::Expand { routine } => {
                    let target = &self.checked.bodies[routine.as_str()];
                    let inline = Layout::allocate(target, slots)?;
                    for param in (0..target.routine.parameters.len()).rev() {
                        self.op(Opcode::StoreLocal, inline.params + param)?;
                    }
                    for (&name, value) in &target.locals {
                        self.push(value)?;
                        self.op(Opcode::StoreLocal, inline.locals[name])?;
                    }
                    let jump = self.pc();
                    self.op(Opcode::Jump, 0)?;
                    inlines.push((
                        target,
                        inline,
                        jump,
                        node_ref,
                        Exit::Inline {
                            then: self.pc(),
                            result: layout.results.get(&index).copied(),
                        },
                    ));
                }
                NodeKind::Emit { event, payload } => {
                    self.external(Opcode::Emit, event, usize::from(payload.is_some()), None)?;
                }
                NodeKind::Delay {} => self.op(Opcode::Delay, 0)?,
                NodeKind::Await {
                    operation,
                    parameters,
                    result,
                } => {
                    self.external(Opcode::Await, operation, parameters.len(), Some(*result))?;
                    self.op(Opcode::StoreLocal, layout.results[&index])?;
                }
                _ => unreachable!("checked execution node"),
            }
            branches.push((self.pc(), Opcode::Jump, node.next[0]));
            self.op(Opcode::Jump, 0)?;
        }
        let fallthrough = self.pc();
        if branches.iter().any(|branch| branch.2.is_none()) {
            self.end(exit, false)?;
        }
        for (pc, op, target) in branches {
            self.program.words[pc] = encode(op, target.map_or(fallthrough, |index| pcs[&index]));
        }
        for (target, inline, jump, node_ref, exit) in inlines {
            let mut path = expansion.to_vec();
            path.push(node_ref);
            let entry = self.body(target, &inline, &path, exit, slots)?;
            self.program.words[jump] = encode(Opcode::Jump, entry);
        }
        Ok(pcs[&body.entry])
    }

    fn end(&mut self, exit: Exit, returns_value: bool) -> Result<(), GraphError> {
        match exit {
            Exit::Frame => self.op(Opcode::Return, usize::from(returns_value)),
            Exit::Inline { then, result } => {
                if let Some(slot) = result {
                    self.op(Opcode::StoreLocal, slot)?;
                }
                self.op(Opcode::Jump, then)
            }
        }
    }

    fn variable(
        &mut self,
        scope: Scope,
        name: &str,
        layout: &Layout<'_>,
        store: bool,
    ) -> Result<(), GraphError> {
        match (scope, store) {
            (Scope::Global, false) => self.op(Opcode::LoadGlobal, self.global_ids[name]),
            (Scope::Global, true) => self.op(Opcode::StoreGlobal, self.global_ids[name]),
            (Scope::Local, false) => self.op(Opcode::LoadLocal, layout.locals[name]),
            (Scope::Local, true) => self.op(Opcode::StoreLocal, layout.locals[name]),
        }
    }

    fn inputs(
        &mut self,
        inputs: &[Input<'_>],
        layout: &Layout<'_>,
        temps: &BTreeMap<usize, usize>,
    ) -> Result<(), GraphError> {
        for input in inputs {
            match *input {
                Input::Literal(value) => self.push(value)?,
                Input::Node(index) => {
                    if let Some(&slot) = temps.get(&index) {
                        self.op(Opcode::LoadTemp, slot)?;
                    } else {
                        self.op(Opcode::LoadLocal, layout.results[&index])?;
                    }
                }
            }
        }
        Ok(())
    }

    fn push(&mut self, value: &Value) -> Result<(), GraphError> {
        let slot = *self
            .constant_ids
            .entry(ConstantKey::from(value))
            .or_insert_with(|| {
                let slot = self.program.constants.len();
                self.program.constants.push(value.clone());
                slot
            });
        self.op(Opcode::Push, slot)
    }

    fn external(
        &mut self,
        op: Opcode,
        name: &str,
        args: usize,
        result: Option<Type>,
    ) -> Result<(), GraphError> {
        let slot = self.program.externals.len();
        self.op(op, slot)?;
        self.program.externals.push(External {
            name: Arc::from(name),
            args,
            result,
        });
        Ok(())
    }

    fn pc(&self) -> usize {
        self.program.words.len()
    }

    fn op(&mut self, opcode: Opcode, operand: usize) -> Result<(), GraphError> {
        if self.pc() >= MAX_WORDS || operand > OPERAND_MASK as usize {
            return Err(GraphError::new(
                &GR_LIMIT,
                "compiled graph exceeds wordcode capacity",
            ));
        }
        self.program.words.push(encode(opcode, operand));
        Ok(())
    }
}

fn encode(opcode: Opcode, operand: usize) -> u32 {
    ((opcode as u32) << 24) | operand as u32
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum ConstantKey {
    Bool(bool),
    Int(i64),
    Float(u64),
    Text(Arc<str>),
    Vec3([u64; 3]),
    Entity(u64),
}

impl From<&Value> for ConstantKey {
    fn from(value: &Value) -> Self {
        match value {
            Value::Bool(value) => Self::Bool(*value),
            Value::Int(value) => Self::Int(*value),
            Value::Float(value) => Self::Float(value.to_bits()),
            Value::Text(value) => Self::Text(value.clone()),
            Value::Vec3(value) => Self::Vec3(value.map(f64::to_bits)),
            Value::Entity(value) => Self::Entity(*value),
        }
    }
}
