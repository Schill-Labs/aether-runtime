use crate::*;
use aether_diag::codes::{GR_DECLARATION, GR_FLOW, GR_LIMIT, GR_PIN};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_ROUTINES: usize = 1024;
const MAX_NODES: usize = 65_536;
const MAX_WIRES: usize = 262_144;
const MAX_VARIABLES: usize = 4096;
const MAX_EVALUATIONS: usize = 1_000_000;
const MAX_NODE_EVALUATIONS: usize = 4096;
const MAX_EXPANSION_DEPTH: usize = 32;

#[derive(Clone, Copy)]
pub(crate) enum Input<'a> {
    Literal(&'a Value),
    Node(usize),
}

pub(crate) struct CheckedNode<'a> {
    pub(crate) source: &'a Node,
    pub(crate) inputs: Vec<Input<'a>>,
    pub(crate) next: Vec<Option<usize>>,
    pub(crate) evaluation: Vec<usize>,
    pub(crate) exec: bool,
    pub(crate) has_result: bool,
}

pub(crate) struct Body<'a> {
    pub(crate) routine: &'a Routine,
    pub(crate) nodes: Vec<CheckedNode<'a>>,
    pub(crate) execution: Vec<usize>,
    pub(crate) entry: usize,
    pub(crate) locals: BTreeMap<&'a str, &'a Value>,
}

pub(crate) struct Checked<'a> {
    pub(crate) bodies: BTreeMap<&'a str, Body<'a>>,
    pub(crate) globals: BTreeMap<&'a str, &'a Value>,
}

impl Graph {
    pub fn validate(&self) -> Result<(), GraphError> {
        Checked::new(self).map(|_| ())
    }
}

impl<'a> Checked<'a> {
    pub(crate) fn new(graph: &'a Graph) -> Result<Self, GraphError> {
        graph.check_schema()?;
        let mut nodes = 0usize;
        let mut wires = 0usize;
        if graph.routines.len() > MAX_ROUTINES
            || graph.routines.iter().any(|body| {
                nodes = nodes.saturating_add(body.nodes.len());
                wires = wires.saturating_add(body.wires.len());
                nodes > MAX_NODES || wires > MAX_WIRES
            })
        {
            return Err(GraphError::new(
                &GR_LIMIT,
                "graph exceeds routine, node, or wire limit",
            ));
        }
        let globals = variables(&graph.globals)?;
        let mut routines = BTreeMap::new();
        for routine in &graph.routines {
            if !valid_name(&routine.name)
                || routines.insert(routine.name.as_str(), routine).is_some()
            {
                return Err(GraphError::new(
                    &GR_DECLARATION,
                    format!("invalid or duplicate routine {:?}", routine.name),
                ));
            }
        }

        let mut bodies = BTreeMap::new();
        let mut evaluations = MAX_EVALUATIONS;
        for (&name, &routine) in &routines {
            let body =
                Body::new(routine, &routines, &globals, &mut evaluations).map_err(|error| {
                    if error.diagnostic().span.is_some() {
                        error
                    } else {
                        error.at(routine_span(name))
                    }
                })?;
            bodies.insert(name, body);
        }
        check_macros(&bodies)?;
        Ok(Self { bodies, globals })
    }
}

impl<'a> Body<'a> {
    fn new(
        routine: &'a Routine,
        routines: &BTreeMap<&str, &'a Routine>,
        globals: &BTreeMap<&str, &Value>,
        evaluations: &mut usize,
    ) -> Result<Self, GraphError> {
        check_parameters(&routine.parameters)?;
        if routine.kind == RoutineKind::Event && routine.result.is_some() {
            return Err(GraphError::new(
                &GR_DECLARATION,
                "event cannot declare a return value",
            ));
        }
        let locals = variables(&routine.locals)?;
        let mut sources = routine.nodes.iter().collect::<Vec<_>>();
        sources.sort_unstable_by_key(|node| node.id);
        if let Some(pair) = sources.windows(2).find(|pair| pair[0].id == pair[1].id) {
            return Err(GraphError::new(&GR_DECLARATION, "duplicate node id")
                .at(node_span(&routine.name, pair[0].id)));
        }
        let mut entry = None;
        let mut pins = Vec::with_capacity(sources.len());
        for (index, node) in sources.iter().enumerate() {
            let at = |error: GraphError| error.at(node_span(&routine.name, node.id));
            match &node.kind {
                NodeKind::Entry {} if entry.replace(index).is_some() => {
                    return Err(at(GraphError::new(&GR_DECLARATION, "multiple entry nodes")));
                }
                NodeKind::Constant { value } if !value.is_valid() => {
                    return Err(at(GraphError::new(
                        &GR_DECLARATION,
                        "constant is outside its value domain",
                    )));
                }
                NodeKind::Emit { event, .. } if !valid_name(event) => {
                    return Err(at(GraphError::new(
                        &GR_DECLARATION,
                        "invalid emitted event name",
                    )));
                }
                NodeKind::Await {
                    operation,
                    parameters,
                    ..
                } => {
                    if !valid_name(operation) {
                        return Err(at(GraphError::new(
                            &GR_DECLARATION,
                            "invalid async operation name",
                        )));
                    }
                    check_parameters(parameters).map_err(at)?;
                }
                _ => {}
            }
            pins.push(
                node.kind
                    .pins(
                        routine,
                        |name| routines.get(name).copied(),
                        |scope, name| {
                            match scope {
                                Scope::Global => globals.get(name),
                                Scope::Local => locals.get(name),
                            }
                            .map(|value| value.ty())
                        },
                    )
                    .map_err(at)?,
            );
        }
        let entry = entry.ok_or_else(|| GraphError::new(&GR_DECLARATION, "missing entry node"))?;

        let mut bindings: Vec<_> = pins
            .iter()
            .map(|pins| vec![None; pins.inputs.len()])
            .collect();
        let mut next: Vec<_> = pins
            .iter()
            .map(|pins| {
                vec![
                    None;
                    pins.outputs
                        .iter()
                        .take_while(|pin| pin.kind == PinKind::Exec)
                        .count()
                ]
            })
            .collect();
        for (index, node) in sources.iter().enumerate() {
            if node.defaults.len() > pins[index].inputs.len() {
                return Err(pin_error(
                    routine,
                    Port {
                        node: node.id,
                        pin: 0,
                    },
                    "too many input defaults",
                ));
            }
            let mut ordered = node.defaults.iter().collect::<Vec<_>>();
            ordered.sort_by_key(|input| input.pin);
            for default in ordered {
                let pin = usize::from(default.pin);
                let port = Port {
                    node: node.id,
                    pin: default.pin,
                };
                if pins[index].inputs.get(pin).map(|pin| pin.kind)
                    != Some(PinKind::Data(default.value.ty()))
                    || !default.value.is_valid()
                {
                    return Err(pin_error(
                        routine,
                        port,
                        "default must be a valid value of the data input type",
                    ));
                }
                if bindings[index][pin]
                    .replace(Input::Literal(&default.value))
                    .is_some()
                {
                    return Err(pin_error(routine, port, "duplicate default"));
                }
            }
        }
        let mut wires = routine.wires.clone();
        wires.sort_unstable();
        for Wire { from, to } in wires {
            let from_index = sources
                .binary_search_by_key(&from.node, |node| node.id)
                .map_err(|_| pin_error(routine, from, "unknown source node"))?;
            let to_index = sources
                .binary_search_by_key(&to.node, |node| node.id)
                .map_err(|_| pin_error(routine, to, "unknown destination node"))?;
            let output = usize::from(from.pin);
            let input = usize::from(to.pin);
            let source = pins[from_index]
                .outputs
                .get(output)
                .ok_or_else(|| pin_error(routine, from, "unknown output pin"))?;
            let target = pins[to_index]
                .inputs
                .get(input)
                .ok_or_else(|| pin_error(routine, to, "unknown input pin"))?;
            if source.kind != target.kind {
                return Err(pin_error(
                    routine,
                    to,
                    format!("expected {:?}, got {:?}", target.kind, source.kind),
                ));
            }
            match source.kind {
                PinKind::Exec => {
                    if next[from_index][output].replace(to_index).is_some() {
                        return Err(pin_error(
                            routine,
                            from,
                            "execution output already has a target",
                        ));
                    }
                }
                PinKind::Data(_) => {
                    let binding = &mut bindings[to_index][input];
                    if matches!(binding, Some(Input::Node(_))) {
                        return Err(pin_error(routine, to, "data input already has a source"));
                    }
                    *binding = Some(Input::Node(from_index));
                }
            }
        }

        let mut nodes = Vec::with_capacity(sources.len());
        for (index, ((source, pins), (bindings, next))) in sources
            .into_iter()
            .zip(pins)
            .zip(bindings.into_iter().zip(next))
            .enumerate()
        {
            let exec = index == entry
                || pins
                    .inputs
                    .first()
                    .is_some_and(|pin| pin.kind == PinKind::Exec);
            let mut inputs = Vec::new();
            for (pin, (info, binding)) in pins.inputs.into_iter().zip(bindings).enumerate() {
                if let PinKind::Data(_) = info.kind {
                    inputs.push(binding.ok_or_else(|| {
                        pin_error(
                            routine,
                            Port {
                                node: source.id,
                                pin: pin as PinIndex,
                            },
                            format!("input {:?} needs a wire or default", info.name),
                        )
                    })?);
                }
            }
            if routine.result.is_some() && next.iter().any(Option::is_none) {
                return Err(GraphError::new(
                    &GR_FLOW,
                    "value routine has a path without a return value",
                )
                .at(node_span(&routine.name, source.id)));
            }
            nodes.push(CheckedNode {
                source,
                inputs,
                next,
                evaluation: Vec::new(),
                exec,
                has_result: exec
                    && pins
                        .outputs
                        .iter()
                        .any(|pin| matches!(pin.kind, PinKind::Data(_))),
            });
        }

        let execution = nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| node.exec.then_some(index))
            .collect();
        let mut body = Self {
            routine,
            nodes,
            execution,
            entry,
            locals,
        };
        body.check_data_cycles()?;
        body.plan_evaluation(evaluations)?;
        Ok(body)
    }

    fn check_data_cycles(&self) -> Result<(), GraphError> {
        let mut incoming = vec![0; self.nodes.len()];
        let mut users = vec![Vec::new(); self.nodes.len()];
        for (index, node) in self.nodes.iter().enumerate().filter(|(_, node)| !node.exec) {
            for &input in &node.inputs {
                if let Input::Node(source) = input {
                    if !self.nodes[source].exec {
                        incoming[index] += 1;
                        users[source].push(index);
                    }
                }
            }
        }
        let mut ready: VecDeque<_> = (0..self.nodes.len())
            .filter(|&index| incoming[index] == 0)
            .collect();
        while let Some(source) = ready.pop_front() {
            for &user in &users[source] {
                incoming[user] -= 1;
                if incoming[user] == 0 {
                    ready.push_back(user);
                }
            }
        }
        if let Some(index) = incoming.iter().position(|&count| count > 0) {
            return Err(self.flow_error(index, "data cycle blocks pure evaluation"));
        }
        Ok(())
    }

    fn plan_evaluation(&mut self, remaining: &mut usize) -> Result<(), GraphError> {
        let mut postorder = Vec::new();
        let mut seen = vec![false; self.nodes.len()];
        let mut work = vec![(self.entry, false)];
        let mut predecessors = vec![Vec::new(); self.nodes.len()];
        while let Some((index, exit)) = work.pop() {
            if exit {
                postorder.push(index);
            } else if !std::mem::replace(&mut seen[index], true) {
                work.push((index, true));
                for &next in self.nodes[index].next.iter().flatten().rev() {
                    predecessors[next].push(index);
                    work.push((next, false));
                }
            }
        }
        for &index in &self.execution {
            if !seen[index] {
                return Err(self.flow_error(index, "execution node is unreachable from entry"));
            }
        }
        postorder.reverse();
        let dominance = dominance_intervals(&postorder, &predecessors, self.nodes.len());
        let mut visited = vec![usize::MAX; self.nodes.len()];
        for &consumer in &postorder {
            let mut evaluation = Vec::new();
            work.clear();
            work.push((consumer, false));
            while let Some((index, exit)) = work.pop() {
                if exit {
                    evaluation.push(index);
                    if evaluation.len() > MAX_NODE_EVALUATIONS {
                        return Err(GraphError::new(
                            &GR_LIMIT,
                            "node exceeds 4096 pure dependencies",
                        )
                        .at(node_span(
                            &self.routine.name,
                            self.nodes[consumer].source.id,
                        )));
                    }
                    continue;
                }
                if std::mem::replace(&mut visited[index], consumer) == consumer {
                    continue;
                }
                *remaining = remaining.checked_sub(1).ok_or_else(|| {
                    GraphError::new(&GR_LIMIT, "graph exceeds data evaluation schedule limit")
                })?;
                if index != consumer {
                    if self.nodes[index].exec {
                        let (start, end) = dominance[index];
                        if !(start < dominance[consumer].0 && dominance[consumer].0 < end) {
                            return Err(self.result_error(consumer, index));
                        }
                        continue;
                    }
                    work.push((index, true));
                }
                for &input in self.nodes[index].inputs.iter().rev() {
                    if let Input::Node(source) = input {
                        if source == consumer {
                            return Err(self.result_error(consumer, source));
                        }
                        work.push((source, false));
                    }
                }
            }
            self.nodes[consumer].evaluation = evaluation;
        }
        Ok(())
    }

    fn flow_error(&self, index: usize, message: impl Into<String>) -> GraphError {
        GraphError::new(&GR_FLOW, message)
            .at(node_span(&self.routine.name, self.nodes[index].source.id))
    }

    fn result_error(&self, consumer: usize, producer: usize) -> GraphError {
        self.flow_error(
            consumer,
            format!(
                "node {} result is not available on every incoming path",
                self.nodes[producer].source.id
            ),
        )
    }
}

// Cooper–Harvey–Kennedy immediate dominators, then preorder intervals for constant-time queries.
fn dominance_intervals(
    order: &[usize],
    predecessors: &[Vec<usize>],
    size: usize,
) -> Vec<(usize, usize)> {
    let mut rank = vec![0; size];
    let mut parent = vec![None; size];
    let root = order[0];
    parent[root] = Some(root);
    for (position, &node) in order.iter().enumerate() {
        rank[node] = position;
    }
    loop {
        let mut changed = false;
        for &node in &order[1..] {
            let mut known = predecessors[node]
                .iter()
                .copied()
                .filter(|&pred| parent[pred].is_some());
            let mut common = known.next().expect("DFS predecessor is already visited");
            for mut pred in known {
                while pred != common {
                    while rank[pred] > rank[common] {
                        pred = parent[pred].unwrap();
                    }
                    while rank[common] > rank[pred] {
                        common = parent[common].unwrap();
                    }
                }
            }
            changed |= parent[node].replace(common) != Some(common);
        }
        if !changed {
            break;
        }
    }
    let mut children = vec![Vec::new(); size];
    for &node in &order[1..] {
        children[parent[node].unwrap()].push(node);
    }
    let mut intervals = vec![(0, 0); size];
    let mut visit = 0;
    let mut work = vec![(root, false)];
    while let Some((node, exit)) = work.pop() {
        if exit {
            intervals[node].1 = visit;
        } else {
            intervals[node].0 = visit;
            visit += 1;
            work.push((node, true));
            work.extend(children[node].iter().map(|&child| (child, false)));
        }
    }
    intervals
}

fn check_macros(bodies: &BTreeMap<&str, Body<'_>>) -> Result<(), GraphError> {
    let mut latent = BTreeMap::new();
    let mut consumers = BTreeMap::<&str, Vec<&str>>::new();
    let mut dependencies = BTreeMap::new();
    for (&name, body) in bodies {
        let mut count = 0;
        let mut suspends = false;
        for node in &body.nodes {
            match &node.source.kind {
                NodeKind::Delay {} | NodeKind::Await { .. } => suspends = true,
                NodeKind::Expand { routine } => {
                    count += 1;
                    consumers.entry(routine).or_default().push(name);
                }
                _ => {}
            }
        }
        latent.insert(name, (suspends, 0));
        dependencies.insert(name, count);
    }
    let mut ready: VecDeque<_> = dependencies
        .iter()
        .filter_map(|(&name, &count)| (count == 0).then_some(name))
        .collect();
    while let Some(name) = ready.pop_front() {
        let (suspends, depth) = latent[name];
        if depth > MAX_EXPANSION_DEPTH {
            return Err(
                GraphError::new(&GR_LIMIT, "macro expansion exceeds 32 levels")
                    .at(routine_span(name)),
            );
        }
        if suspends && bodies[name].routine.kind == RoutineKind::Function {
            return Err(
                GraphError::new(&GR_FLOW, "function can reach a latent node")
                    .at(routine_span(name)),
            );
        }
        if let Some(users) = consumers.get(name) {
            for &user in users {
                let pending = dependencies.get_mut(user).unwrap();
                *pending -= 1;
                let effect = latent.get_mut(user).unwrap();
                effect.0 |= suspends;
                effect.1 = effect.1.max(depth + 1);
                if *pending == 0 {
                    ready.push_back(user);
                }
            }
        }
    }
    if let Some((&name, _)) = dependencies.iter().find(|(_, count)| **count > 0) {
        return Err(
            GraphError::new(&GR_FLOW, "macro expansion depends on a cycle").at(routine_span(name)),
        );
    }
    Ok(())
}

fn check_parameters(params: &[Parameter]) -> Result<(), GraphError> {
    if params.len() > MAX_PARAMS {
        return Err(GraphError::new(
            &GR_LIMIT,
            "signature exceeds 64 parameters",
        ));
    }
    let mut names = BTreeSet::new();
    for param in params {
        if !valid_name(&param.name) || !names.insert(&param.name) {
            return Err(GraphError::new(
                &GR_DECLARATION,
                format!("invalid or duplicate parameter {:?}", param.name),
            ));
        }
    }
    Ok(())
}

fn variables(vars: &[Variable]) -> Result<BTreeMap<&str, &Value>, GraphError> {
    if vars.len() > MAX_VARIABLES {
        return Err(GraphError::new(&GR_LIMIT, "scope exceeds 4096 variables"));
    }
    let mut result = BTreeMap::new();
    for var in vars {
        if !valid_name(&var.name)
            || !var.initial.is_valid()
            || result.insert(var.name.as_str(), &var.initial).is_some()
        {
            return Err(GraphError::new(
                &GR_DECLARATION,
                format!("invalid or duplicate variable {:?}", var.name),
            ));
        }
    }
    Ok(result)
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

fn routine_span(name: &str) -> String {
    format!("routines[{name:?}]")
}

fn pin_error(routine: &Routine, port: Port, message: impl Into<String>) -> GraphError {
    GraphError::new(&GR_PIN, message).at(format!(
        "{}.pins[{}]",
        node_span(&routine.name, port.node),
        port.pin
    ))
}
