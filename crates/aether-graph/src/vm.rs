use crate::bytecode::{Entry, Opcode};
use crate::*;
use aether_diag::codes::{GR_ARITHMETIC, GR_LIMIT, GR_RELOAD, GR_RUNTIME};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_ACTIVATIONS: usize = 256;
const MAX_CALL_DEPTH: usize = 64;
const MAX_LIVE_SLOTS: usize = 262_144;

/// A live event invocation in one VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActivationId(u64);

/// A completion token scoped to its originating VM. Never reused within that VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId {
    pub activation: ActivationId,
    serial: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AsyncRequest {
    pub id: RequestId,
    pub operation: Arc<str>,
    pub arguments: Vec<Value>,
    pub result: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    Finished,
    Budget,
    Breakpoint(Location),
    Stepped(Location),
    Sleeping {
        until: u64,
    },
    Requested(AsyncRequest),
    Waiting(RequestId),
    Emitted {
        event: Arc<str>,
        payload: Option<Value>,
    },
}

/// A runtime call frame, with values in signature and local-name order.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameView {
    pub routine: Arc<str>,
    pub location: Option<Location>,
    pub parameters: Vec<(String, Value)>,
    pub locals: Vec<(Arc<str>, Value)>,
}

/// The host owns dispatch order, time, event delivery, and async completion.
pub struct Vm {
    program: Arc<Program>,
    globals: BTreeMap<Arc<str>, Value>,
    tick: u64,
    serial: u64,
    live_slots: usize,
    activations: BTreeMap<ActivationId, Activation>,
    breakpoints: BTreeSet<NodeRef>,
}

struct Activation {
    program: Arc<Program>,
    pc: usize,
    frames: Vec<Frame>,
    operands: Vec<Value>,
    temps: Vec<Value>,
    wait: Wait,
    paused: Option<usize>,
}

enum Wait {
    Ready,
    Tick(u64),
    Request { id: RequestId, result: Type },
    Failed(GraphError),
}

struct Frame {
    entry: usize,
    return_pc: usize,
    mark: Option<usize>,
    slots: Vec<Option<Value>>,
}

impl Frame {
    fn new(
        entry_id: usize,
        entry: &Entry,
        args: impl IntoIterator<Item = Value>,
        return_pc: usize,
    ) -> Self {
        let mut slots = Vec::with_capacity(entry.slots);
        slots.extend(args.into_iter().map(Some));
        slots.extend(entry.locals.iter().map(|(_, value)| Some(value.clone())));
        slots.resize(entry.slots, None);
        Self {
            entry: entry_id,
            return_pc,
            mark: None,
            slots,
        }
    }
}

impl Vm {
    pub fn new(program: impl Into<Arc<Program>>) -> Self {
        let program = program.into();
        Self {
            globals: program.globals.iter().cloned().collect(),
            program,
            tick: 0,
            serial: 0,
            live_slots: 0,
            activations: BTreeMap::new(),
            breakpoints: BTreeSet::new(),
        }
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Advances simulation time. Equal ticks are allowed.
    pub fn advance_to(&mut self, tick: u64) -> Result<(), GraphError> {
        if tick < self.tick {
            return Err(GraphError::new(
                &GR_RUNTIME,
                "simulation tick cannot go backwards",
            ));
        }
        self.tick = tick;
        Ok(())
    }

    pub fn global(&self, name: &str) -> Option<&Value> {
        self.globals.get(name)
    }

    /// Begins a separate activation with fresh parameters and locals.
    pub fn start(&mut self, event: &str, args: &[Value]) -> Result<ActivationId, GraphError> {
        let index = self
            .program
            .entries
            .binary_search_by(|entry| entry.name.as_ref().cmp(event))
            .ok()
            .filter(|&index| self.program.entries[index].kind == RoutineKind::Event)
            .ok_or_else(|| GraphError::new(&GR_RUNTIME, format!("unknown event {event:?}")))?;
        let entry = &self.program.entries[index];
        if args.len() != entry.parameters.len()
            || !args
                .iter()
                .zip(&entry.parameters)
                .all(|(value, param)| value.ty() == param.ty && value.is_valid())
        {
            return Err(GraphError::new(
                &GR_RUNTIME,
                format!("arguments do not match event {event:?}"),
            ));
        }
        if self.activations.len() >= MAX_ACTIVATIONS
            || self.live_slots + entry.slots > MAX_LIVE_SLOTS
        {
            return Err(GraphError::new(
                &GR_LIMIT,
                "VM activation or frame slot limit reached",
            ));
        }
        let pc = entry.pc;
        let slots = entry.slots;
        let frame = Frame::new(index, entry, args.iter().cloned(), 0);
        let id = ActivationId(self.next_serial()?);
        self.activations.insert(
            id,
            Activation {
                program: self.program.clone(),
                pc,
                frames: vec![frame],
                operands: Vec::new(),
                temps: Vec::new(),
                wait: Wait::Ready,
                paused: None,
            },
        );
        self.live_slots += slots;
        Ok(id)
    }

    /// Runnable activations in creation order. Debug-paused activations are included.
    pub fn ready(&self) -> impl Iterator<Item = ActivationId> + '_ {
        self.activations
            .iter()
            .filter_map(|(&id, activation)| match activation.wait {
                Wait::Ready | Wait::Failed(_) => Some(id),
                Wait::Tick(until) if until <= self.tick => Some(id),
                _ => None,
            })
    }

    /// Discards an activation and invalidates its pending request. Host work is cancelled by the host.
    pub fn cancel(&mut self, id: ActivationId) -> bool {
        if let Some(activation) = self.activations.remove(&id) {
            self.release_slots(&activation);
            return true;
        }
        false
    }

    /// Supplies an async result. A rejected completion leaves the request pending.
    pub fn complete(&mut self, id: RequestId, value: Value) -> Result<(), GraphError> {
        let (activation, result) = self.request(id)?;
        if value.ty() != result || !value.is_valid() {
            return Err(GraphError::new(
                &GR_RUNTIME,
                format!("invalid async result, expected {result:?}"),
            ));
        }
        activation.operands.push(value);
        activation.wait = Wait::Ready;
        Ok(())
    }

    /// Records a host failure. The next drive reports it at the await node and ends the activation.
    pub fn fail_request(&mut self, id: RequestId, message: &str) -> Result<(), GraphError> {
        let (activation, _) = self.request(id)?;
        activation.wait = Wait::Failed(activation.at_source(GraphError::new(&GR_RUNTIME, message)));
        Ok(())
    }

    pub fn set_breakpoint(&mut self, node: NodeRef, enabled: bool) {
        if enabled {
            self.breakpoints.insert(node);
        } else {
            self.breakpoints.remove(&node);
        }
    }

    /// The next source node at a boundary, or the node currently in flight.
    pub fn location(&self, id: ActivationId) -> Option<&Location> {
        self.activations.get(&id)?.location()
    }

    /// Snapshots frames from outermost to innermost.
    pub fn stack(&self, id: ActivationId) -> Option<Vec<FrameView>> {
        let activation = self.activations.get(&id)?;
        let program = &activation.program;
        let top = activation.frames.len() - 1;
        Some(
            activation
                .frames
                .iter()
                .enumerate()
                .map(|(index, frame)| {
                    let entry = &program.entries[frame.entry];
                    let location = if index == top {
                        activation.location()
                    } else {
                        frame.mark.map(|mark| &program.locations[mark])
                    };
                    let mut values = frame.slots.iter();
                    let parameters = entry
                        .parameters
                        .iter()
                        .zip(&mut values)
                        .map(|(param, value)| (param.name.clone(), value.as_ref().unwrap().clone()))
                        .collect();
                    let locals = entry
                        .locals
                        .iter()
                        .zip(values)
                        .map(|((name, _), value)| (name.clone(), value.as_ref().unwrap().clone()))
                        .collect();
                    FrameView {
                        routine: entry.name.clone(),
                        location: location.cloned(),
                        parameters,
                        locals,
                    }
                })
                .collect(),
        )
    }

    /// Runs up to `fuel` instructions. A breakpoint previously reported at the current
    /// instruction is passed once, so resuming a loop can hit the breakpoint again.
    pub fn run(&mut self, id: ActivationId, fuel: u32) -> Result<Stop, GraphError> {
        self.drive(id, fuel, false)
    }

    /// Steps into the next executable source node, including inside functions and macros.
    /// Host interactions and fuel exhaustion can stop the VM before that boundary.
    pub fn step(&mut self, id: ActivationId, fuel: u32) -> Result<Stop, GraphError> {
        self.drive(id, fuel, true)
    }

    /// Atomically installs a new program for future activations. Every live activation
    /// keeps its original program and shares compatible globals with the new program.
    pub fn reload(&mut self, graph: &Graph) -> Result<(), GraphError> {
        self.install(compile(graph)?)
    }

    /// Installs a precompiled revision using the same migration rules as `reload`.
    /// A host can compile once and share the resulting program across instances.
    pub fn install(&mut self, program: impl Into<Arc<Program>>) -> Result<(), GraphError> {
        let next = program.into();
        let mut globals: BTreeMap<_, _> = next.globals.iter().cloned().collect();
        let mut inspected = BTreeSet::new();
        for activation in self.activations.values() {
            if !inspected.insert(Arc::as_ptr(&activation.program)) {
                continue;
            }
            for (name, initial) in &activation.program.globals {
                if globals
                    .get(name)
                    .is_none_or(|value| value.ty() != initial.ty())
                {
                    return Err(GraphError::new(
                        &GR_RELOAD,
                        format!(
                            "live program requires global {name:?} of type {:?}",
                            initial.ty()
                        ),
                    ));
                }
            }
        }
        for (name, value) in &mut globals {
            if let Some(old) = self.globals.get(name).filter(|old| old.ty() == value.ty()) {
                *value = old.clone();
            }
        }
        self.globals = globals;
        self.program = next;
        Ok(())
    }

    fn request(&mut self, id: RequestId) -> Result<(&mut Activation, Type), GraphError> {
        if let Some(activation) = self.activations.get_mut(&id.activation) {
            if let Wait::Request {
                id: pending,
                result,
            } = activation.wait
            {
                if id == pending {
                    return Ok((activation, result));
                }
            }
        }
        Err(GraphError::new(
            &GR_RUNTIME,
            "unknown or stale async request",
        ))
    }

    fn next_serial(&mut self) -> Result<u64, GraphError> {
        self.serial = self
            .serial
            .checked_add(1)
            .ok_or_else(|| GraphError::new(&GR_LIMIT, "VM identity space exhausted"))?;
        Ok(self.serial)
    }

    fn release_slots(&mut self, activation: &Activation) {
        self.live_slots -= activation
            .frames
            .iter()
            .map(|frame| frame.slots.len())
            .sum::<usize>();
    }

    fn drive(&mut self, id: ActivationId, fuel: u32, step: bool) -> Result<Stop, GraphError> {
        let mut activation = self
            .activations
            .remove(&id)
            .ok_or_else(|| GraphError::new(&GR_RUNTIME, "unknown activation"))?;
        let stop = self.execute(id, &mut activation, fuel, step);
        match stop {
            Ok(Stop::Finished) => {}
            Ok(_) => {
                self.activations.insert(id, activation);
            }
            Err(_) => self.release_slots(&activation),
        }
        stop
    }

    fn execute(
        &mut self,
        id: ActivationId,
        state: &mut Activation,
        mut fuel: u32,
        step: bool,
    ) -> Result<Stop, GraphError> {
        match std::mem::replace(&mut state.wait, Wait::Ready) {
            Wait::Failed(error) => return Err(error),
            wait @ Wait::Request { id, .. } => {
                state.wait = wait;
                return Ok(Stop::Waiting(id));
            }
            wait @ Wait::Tick(until) if until > self.tick => {
                state.wait = wait;
                return Ok(Stop::Sleeping { until });
            }
            _ => {}
        }
        let program = state.program.clone();
        let mut stepped = program.instruction(state.pc).0 != Opcode::Mark;
        loop {
            let pc = state.pc;
            let (op, arg) = program.instruction(pc);
            if step && stepped && op == Opcode::Mark {
                return Ok(Stop::Stepped(program.locations[arg].clone()));
            }
            if fuel == 0 {
                return Ok(Stop::Budget);
            }
            if op == Opcode::Mark {
                let location = &program.locations[arg];
                if !step && state.paused != Some(pc) && self.breakpoints.contains(&location.node) {
                    state.paused = Some(pc);
                    return Ok(Stop::Breakpoint(location.clone()));
                }
                state.paused = None;
            }
            fuel -= 1;
            state.pc += 1;
            stepped = true;
            let frame = state.frames.last_mut().unwrap();
            match op {
                Opcode::Mark => {
                    frame.mark = Some(arg);
                    state.temps.clear();
                }
                Opcode::Push => state.operands.push(program.constants[arg].clone()),
                Opcode::LoadGlobal => state
                    .operands
                    .push(self.globals[&program.globals[arg].0].clone()),
                Opcode::StoreGlobal => {
                    *self.globals.get_mut(&program.globals[arg].0).unwrap() =
                        pop(&mut state.operands)
                }
                Opcode::LoadLocal => state
                    .operands
                    .push(frame.slots[arg].as_ref().unwrap().clone()),
                Opcode::StoreLocal => frame.slots[arg] = Some(pop(&mut state.operands)),
                Opcode::LoadTemp => state.operands.push(state.temps[arg].clone()),
                Opcode::StoreTemp => {
                    debug_assert_eq!(state.temps.len(), arg);
                    state.temps.push(pop(&mut state.operands));
                }
                Opcode::Add
                | Opcode::Subtract
                | Opcode::Multiply
                | Opcode::Divide
                | Opcode::Remainder
                | Opcode::Min
                | Opcode::Max
                | Opcode::Equal
                | Opcode::Less
                | Opcode::And
                | Opcode::Or => {
                    let right = pop(&mut state.operands);
                    let left = pop(&mut state.operands);
                    let value = binary(op, left, right).ok_or_else(|| {
                        let source = &program.math_sites[&pc];
                        state.at_node(
                            source,
                            GraphError::new(&GR_ARITHMETIC, format!("{op:?} failed")),
                        )
                    })?;
                    state.operands.push(value);
                }
                Opcode::Not => {
                    let value = boolean(&mut state.operands);
                    state.operands.push(Value::Bool(!value));
                }
                Opcode::Jump => state.pc = arg,
                Opcode::JumpFalse => {
                    if !boolean(&mut state.operands) {
                        state.pc = arg;
                    }
                }
                Opcode::Call => {
                    let entry = &program.entries[arg];
                    if state.frames.len() >= MAX_CALL_DEPTH
                        || self.live_slots + entry.slots > MAX_LIVE_SLOTS
                    {
                        return Err(state.at_source(GraphError::new(
                            &GR_LIMIT,
                            "VM call depth or frame slot limit reached",
                        )));
                    }
                    let first = state.operands.len() - entry.parameters.len();
                    state.frames.push(Frame::new(
                        arg,
                        entry,
                        state.operands.drain(first..),
                        state.pc,
                    ));
                    self.live_slots += entry.slots;
                    state.pc = entry.pc;
                }
                Opcode::Return => {
                    let frame = state.frames.pop().unwrap();
                    self.live_slots -= frame.slots.len();
                    if state.frames.is_empty() {
                        return Ok(Stop::Finished);
                    }
                    debug_assert_eq!(state.operands.len(), arg);
                    state.pc = frame.return_pc;
                }
                Opcode::Emit => {
                    let external = &program.externals[arg];
                    let payload = (external.args != 0).then(|| pop(&mut state.operands));
                    return Ok(Stop::Emitted {
                        event: external.name.clone(),
                        payload,
                    });
                }
                Opcode::Delay => {
                    let Value::Int(ticks) = pop(&mut state.operands) else {
                        unreachable!("checked delay input")
                    };
                    let until = u64::try_from(ticks)
                        .ok()
                        .and_then(|ticks| self.tick.checked_add(ticks))
                        .ok_or_else(|| {
                            state.at_source(GraphError::new(
                                &GR_ARITHMETIC,
                                "negative delay or wake tick overflow",
                            ))
                        })?;
                    if until > self.tick {
                        state.wait = Wait::Tick(until);
                        return Ok(Stop::Sleeping { until });
                    }
                }
                Opcode::Await => {
                    let external = &program.externals[arg];
                    let request = RequestId {
                        activation: id,
                        serial: self.next_serial()?,
                    };
                    let result = external.result.unwrap();
                    let first = state.operands.len() - external.args;
                    let arguments = state.operands.drain(first..).collect();
                    state.wait = Wait::Request {
                        id: request,
                        result,
                    };
                    return Ok(Stop::Requested(AsyncRequest {
                        id: request,
                        operation: external.name.clone(),
                        arguments,
                        result,
                    }));
                }
            }
        }
    }
}

impl Activation {
    fn location(&self) -> Option<&Location> {
        let (op, arg) = self.program.instruction(self.pc);
        if op == Opcode::Mark {
            Some(&self.program.locations[arg])
        } else {
            self.last_location()
        }
    }

    fn last_location(&self) -> Option<&Location> {
        let mark = self.frames.last()?.mark?;
        Some(&self.program.locations[mark])
    }

    fn at_source(&self, error: GraphError) -> GraphError {
        if let Some(location) = self.last_location() {
            return self.at_node(&location.node, error);
        }
        error
    }

    fn at_node(&self, node: &NodeRef, error: GraphError) -> GraphError {
        let mut span = node_span(&node.routine, node.node);
        if let Some(location) = self.last_location() {
            for caller in location.expansion.iter().rev() {
                span.push_str(" via ");
                span.push_str(&node_span(&caller.routine, caller.node));
            }
        }
        error.at(span)
    }
}

fn pop(stack: &mut Vec<Value>) -> Value {
    stack.pop().expect("compiler balances the operand stack")
}

fn boolean(stack: &mut Vec<Value>) -> bool {
    let Value::Bool(value) = pop(stack) else {
        unreachable!("checked bool input")
    };
    value
}

fn binary(op: Opcode, left: Value, right: Value) -> Option<Value> {
    use Opcode::*;
    if op == Equal {
        return Some(Value::Bool(left == right));
    }
    let value = match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => Value::Bool(match op {
            And => a && b,
            Or => a || b,
            _ => unreachable!("checked bool operator"),
        }),
        (Value::Int(a), Value::Int(b)) => Value::Int(match op {
            Add => a.checked_add(b)?,
            Subtract => a.checked_sub(b)?,
            Multiply => a.checked_mul(b)?,
            Divide => a.checked_div(b)?,
            Remainder => a.checked_rem(b)?,
            Min => a.min(b),
            Max => a.max(b),
            Less => return Some(Value::Bool(a < b)),
            _ => unreachable!("checked integer operator"),
        }),
        (Value::Float(a), Value::Float(b)) => Value::Float(match op {
            Add => a + b,
            Subtract => a - b,
            Multiply => a * b,
            Divide => a / b,
            Remainder => a % b,
            Min => a.min(b),
            Max => a.max(b),
            Less => return Some(Value::Bool(a < b)),
            _ => unreachable!("checked float operator"),
        }),
        (Value::Vec3(a), Value::Vec3(b)) => Value::Vec3(std::array::from_fn(|index| match op {
            Add => a[index] + b[index],
            Subtract => a[index] - b[index],
            _ => unreachable!("checked vector operator"),
        })),
        _ => unreachable!("checked operand types"),
    };
    value.is_valid().then_some(value)
}
