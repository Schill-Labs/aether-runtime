# Visual scripting

`aether-graph` compiles typed event, function, and macro graphs to wordcode. A `Program` is immutable and can be shared across instances. Each `Vm` owns its variables and activations. The host owns simulation time, routes gameplay events, and supplies async results.

## Author a graph

The persisted format is UTF-8 JSON with schema `aether.graph.v1`. A graph has global variables and named routines. Each routine declares its kind, parameters in signature order, an optional result, local variables, nodes, and wires. A variable's initial value declares its type. Routines use unique names within the asset, and nodes use unique unsigned 32-bit IDs within their routine. Save IDs across edits to retain breakpoints.

This graph waits two simulation ticks after `begin_play` and emits `door_ready` with an entity ID. Each wire connects a zero-based output index to a zero-based input index. Exec and data pins share the index space on their respective side of a node.

```json
{
  "schema": "aether.graph.v1",
  "routines": [
    {
      "name": "begin_play",
      "kind": "event",
      "parameters": [{"name": "door", "ty": "entity"}],
      "nodes": [
        {"id": 10, "kind": {"op": "entry"}},
        {"id": 20, "kind": {"op": "delay"}, "defaults": [
          {"pin": 1, "value": {"type": "int", "value": 2}}
        ]},
        {"id": 30, "kind": {"op": "emit", "event": "door_ready", "payload": "entity"}},
        {"id": 40, "kind": {"op": "parameter", "index": 0}}
      ],
      "wires": [
        {"from": {"node": 10, "pin": 0}, "to": {"node": 20, "pin": 0}},
        {"from": {"node": 20, "pin": 0}, "to": {"node": 30, "pin": 0}},
        {"from": {"node": 40, "pin": 0}, "to": {"node": 30, "pin": 1}}
      ]
    }
  ]
}
```

Save the example as `door.graph.json`. This Rust function parses the source and drives it from the same tick counter a gameplay host would supply.

```rust
use aether_graph::{compile, Graph, GraphError, Stop, Value, Vm};

fn run_door_graph(source: &str) -> Result<(), GraphError> {
    let graph = Graph::from_json(source)?;
    let program = compile(&graph)?;
    let mut vm = Vm::new(program);
    vm.advance_to(100)?;
    let event = vm.start("begin_play", &[Value::Entity(42)])?;
    assert_eq!(vm.run(event, 256)?, Stop::Sleeping { until: 102 });
    vm.advance_to(102)?;
    assert_eq!(
        vm.run(event, 256)?,
        Stop::Emitted { event: "door_ready".into(), payload: Some(Value::Entity(42)) }
    );
    assert_eq!(vm.run(event, 256)?, Stop::Finished);
    Ok(())
}
```

## Nodes and wiring

`Graph::pins(routine, node_id)` supplies the ordered, typed pin metadata for tooling. Data types are `bool`, `int` (signed 64-bit), `float` (finite binary64), `text`, `vec3` (three finite binary64 components), and `entity` (unsigned 64-bit host handle). Types match exactly. Asset tools written in JavaScript need a lossless JSON codec for integers outside the safe integer range.

| Category | Nodes | Behavior |
| --- | --- | --- |
| Entry and flow | `entry`, `pass`, `branch`, `return` | Every routine has one entry. Branch output indices 0 and 1 mean true and false. Exec wires can merge or loop. |
| Pure data | `constant`, `parameter`, `get`, `binary`, `not` | The VM evaluates dependencies only when their consumer executes. |
| Math and logic | `binary` | Supports add, subtract, multiply, divide, remainder, min, max, and less-than for integers and floats. Add and subtract also support vectors. Equality supports every type, and boolean AND and OR evaluate both inputs. |
| Variables | `get`, `set` | Global variables belong to the VM. Events, function calls, and macro invocations initialize their own locals. |
| Functions | `call` | Invokes a named function with typed parameters and an optional result. Calls have independent frames and bounded recursion. |
| Macros | `expand` | Inlines a named graph at each use. Each expansion has typed parameters, an optional result, a distinct local slot range, and a source map back to its definition and call sites. |
| Events | `emit` and event routines | The host dispatches named events with ordered arguments. Emit returns a named outbound event with an optional typed payload for the host to route. |
| Latent and async | `delay`, `await` | Delay waits for simulation ticks. Await yields a named request with typed arguments and resumes when the host provides a typed result. Both can appear in events and macros used by events. |

Exec outputs have one destination at most. Data outputs can feed any number of matching data inputs. Each data input accepts one wire and can declare a typed default, which is used when the wire is absent. An unconnected exec output ends a void path. A routine that declares a result must use a value return on every exiting path.

Validation checks declarations, pin directions and types, reachability of exec nodes, pure data cycles, and recursive macro expansion. Call, macro, and await result nodes must run on every path into a consumer before that consumer can read their results. Validation also rejects functions that reach a latent node through a macro. Each error carries an `AE-GR-*` code, and node or pin errors carry a source span. [Diagnostic catalog](../diag/codes.json)

Each exec node evaluates its pure dependency DAG once in input order, reusing shared intermediates during that node. A later consumer evaluates the DAG again and observes writes that have happened since. Checked integer overflow, division by zero, and non-finite math results fault the activation at the producing node. Effects already delivered or committed before a fault stay committed.

## Drive, debug, and reload

Use `Program::events` to discover dispatch signatures. `Vm::start` creates an independent activation. `Vm::ready` iterates runnable IDs in creation order, including paused debug activations. The host chooses which IDs to drive and can impose a budget for each simulation update. The same ordered host inputs, ticks, and drive schedule produce the same script state and outputs. Intentional interleaving can change which values an activation reads from globals shared by the VM.

- `Budget` saves the instruction pointer and temporary state. `run` and `step` consume at most the supplied fuel, measured in wordcode instructions.
- `Sleeping` holds until `advance_to` reaches the reported tick. Zero delay continues immediately. Negative delay and tick overflow are errors.
- `Requested` delivers a host operation once. Later drives return `Waiting` with the same request ID until `complete` supplies a valid value or `fail_request` records a host error. Cancelled, completed, and superseded tokens are rejected. The host owns cancellation of its external work.
- `Emitted` delivers an outbound event and leaves the continuation available. To feed it back into the same VM, route it through `start` in explicit host order.
- `Breakpoint` stops before an exec node. Breakpoints use `NodeRef` and apply to each use of a macro definition. Resuming passes the current breakpoint once, including on a loop that later hits the same node. `step` runs to the next exec boundary, including into a call or expansion. `location` includes the macro call sites, and `stack` exposes function and event frames with named arguments and locals. Pure nodes execute within their consuming node's step.
- `Finished`, an execution fault, and `cancel` release the activation. Host input errors such as a completion with the wrong type leave the affected activation available for a valid completion.

`Vm::reload` compiles and installs a source revision. `Vm::install` accepts an already compiled program so multiple VMs can share it. Both preserve global values with matching names and types, seed new globals, and retain breakpoint identities. New activations use the new revision. Existing activations finish on the revision they started with and share compatible globals with the new revision. A revision that removes or retypes a global declared by any live revision is rejected atomically. Drain or cancel those activations before installing the incompatible revision.

## Representation and limits

Each instruction occupies one 32-bit word with an 8-bit opcode and a 24-bit operand. Indexed pools carry literals, event and async descriptors, and source locations. Branches and calls use resolved indices. Compilation orders name-based and ID-based tables consistently so reordering declarations, nodes, wires, or defaults yields the same program. JSON preserves authoring order and is the durable format. The instruction layout is internal to the crate.

The asset limits are 8 MiB of JSON, 1,024 routines, 65,536 nodes, 262,144 wires, 64 parameters per signature, 4,096 variables per scope, and 64 KiB per text value. Validation allows up to 4,096 pure dependencies per execution node and one million scheduled execution/data visits per asset. Compilation caps macro nesting at 32, code at 1,048,576 words, and a compiled frame at 16,384 slots. A VM allows up to 256 live activations, 64 frames per activation, and 262,144 live frame slots across activations.

The crate ships a headless runtime and authoring data model. Studio graph editing, the `ScriptWorld` adapter for gameplay effects, and engine asset registration require integration by their owners. Live frames retain their original code through reload. Editor debugging currently inspects event and function locals, with source locations for macro expansions. Cross-platform replay equivalence and comparative performance are unmeasured.

## Design references

- Unreal's Blueprint compiler schedules graph nodes, expands authored nodes, and emits script VM bytecode. Aether adopts graph validation and expansion before lowering, separate execution and data dependencies, and source-level debugging. [Blueprint Compiler Overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/blueprint-compiler-overview?application_version=4.27) · [Blueprint Debugging Example](https://dev.epicgames.com/documentation/unreal-engine/blueprint-debugging-example-in-unreal-engine)
- Unity Visual Scripting distinguishes control ports from typed value ports and exposes boundaries for reusable subgraphs. Aether uses explicit exec and data pins with signature-derived call and expansion pins. [Unity Visual Scripting units](https://docs.unity.cn/Packages/com.unity.visualscripting@1.6/manual/vs-understanding-units.html) · [Subgraphs and State Units](https://docs.unity.cn/Packages/com.unity.visualscripting@1.7/manual/vs-nesting-subgraphs-state-units.html)
- DICE used Frostbite Schematics to drive parameterized AutoPlayer objectives for Battlefield V testing. Aether adopts parameterized entry points that a harness can drive with synthetic inputs, including objectives that loop or await host work. [Gillberg, AI for Testing](https://media.gdcvault.com/gdc2019/presentations/Gillberg_Jonas_AIForTesting.pdf#page=16)
- Guerrilla describes Decima's text graph assets, event handlers, semantic analysis, and separate generated runtime code. Aether adopts text source, a validated lowering pass, and a runtime artifact that can be swapped while the engine is running. [Keiren, Nodes and Native](https://d3d3g8mu99pzk9.cloudfront.net/BryanKeiren/Bryan_Keiren_Nodes-and-Native.pdf#page=23)
- id Tech 4's Doom 3 script threads pause and calculate a wake time from the game clock. Aether adopts a saved continuation with an explicit wake tick supplied by the simulation. [Doom 3 script thread source](https://github.com/id-Software/DOOM-3/blob/master/neo/game/script/Script_Thread.cpp)
- Godot 3 VisualScript shows sequence wires converging at exec inputs and data wires fanning out. Aether uses those same cardinalities and supports the unconnected void exit convention. [Godot 3 VisualScript nodes and terminology](https://docs.godotengine.org/en/3.0/getting_started/scripting/visual_script/nodes_purposes.html)
- Cooper, Harvey, and Kennedy's reverse-postorder dominator algorithm drives the check that a result exists on all paths to a consumer. Hicks and Nettles' work on type-safe dynamic updates informs Aether's explicit compatibility check for shared state at installation. [A Simple, Fast Dominance Algorithm](https://www.cs.tufts.edu/comp/150FP/archive/keith-cooper/dom14.pdf) · [Dynamic Software Updating](https://www.cs.umd.edu/~mwh/papers/HicksNettles03.html)
