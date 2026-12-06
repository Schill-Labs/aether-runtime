# Material graph

`aether-matgraph` compiles a typed graph into a WGSL fragment evaluator for Aether's Standard PBR path. The evaluator produces surface values for the renderer's lighting passes. The crate runs on the CPU and has no renderer or GPU dependency.

## Author a graph

Each node produces one scalar or vector of 32-bit floats. Node IDs are local to a graph body. A function declares its argument types, its result type, and the node that returns its result. Functions can call other functions and use the parent material's parameters, switches, textures, and fragment inputs.

| Node | Inputs and result |
| --- | --- |
| Constant, Parameter, Argument | A literal, a named uniform, or a positional function input. |
| Input | UV0 and UV1, world position, world normal, world tangent, view direction, vertex color, or time. |
| TextureSample | Named filterable 2D texture and `Vec2` UV. Returns `Vec4` using implicit fragment LOD. |
| Unary | Negate, absolute value, floor, fract, saturate, and vector normalize. Normalize returns zero for a zero vector. |
| Binary | Add, subtract, multiply, divide, min, max, power, dot, and cross. Componentwise operations broadcast scalars. Dot requires same-width vectors. Cross takes two `Vec3` values. |
| Lerp | Endpoints of equal width or a scalar and a vector. Weight is scalar or the inferred result width. Values outside [0, 1] extrapolate. |
| Fresnel | World-space normal and surface-to-camera direction, both `Vec3`, plus scalar base reflectance and power. The scalar result uses `f0 + (1 - f0) * pow(1 - cos, power)`. The node clamps cosine and base reflectance to [0, 1] and floors the exponent at 0.0001. |
| Panner | `Vec2` UV plus `Vec2` velocity multiplied by scalar time in seconds. Use Fract to wrap coordinates explicitly, or configure the material sampler. |
| Swizzle, Compose | Select, reorder, or repeat `xyzw` components, or construct a vector from two to four scalars. |
| Call, StaticSwitch | Call a named function with exact argument types, or choose between two same-type branches listed in true, false order. |

Use `TextureParameter::color_space` to choose the view encoding. The GPU decodes RGB for an sRGB view and leaves alpha linear. Bind normal, roughness, metallic, and other data maps as linear textures. Decode tangent-space normal RGB from [0, 1] to [-1, 1] with math nodes. Use swizzles to unpack channels from packed data maps.

`validate()` checks every node, including disconnected nodes and unselected switch branches. It rejects missing references, cycles in graphs or function calls, bad swizzles, wrong arity, incompatible pins, and non-finite literals. Its result exposes root and function pin types and can compile multiple instances of the same graph. Errors expose an `aether.diag.v1` diagnostic, with a span such as `functions.paint.nodes[7]` or `outputs.roughness`. The code registry lists `AE-MG-0001` through `AE-MG-0007`. [Diagnostic catalog](../diag/codes.json)

## Compile and bind

```rust
use aether_matgraph::{MaterialGraph, MaterialInstance, Node, PbrSlot, Value};

let graph = MaterialGraph {
    parameters: [("tint".into(), Value::Vec3([0.8, 0.4, 0.2]))].into(),
    nodes: [(7, Node::Parameter("tint".into()))].into(),
    outputs: [(PbrSlot::BaseColor, 7)].into(),
    ..Default::default()
};

let mut instance = MaterialInstance::default();
let shader = graph.compile(&instance).expect("valid material");

instance.parameters.insert("tint".into(), Value::Vec3([0.1, 0.5, 0.8]));
let bindings = shader.bind_instance(&instance).expect("compatible instance");
assert_eq!(bindings.uniform_rows, [[0.1, 0.5, 0.8, 0.0]]);
```

Compilation specializes the static switches and inlines the function inputs that feed the chosen result. Pure expressions with finite constant results fold across function boundaries. Power, normalization, and Fresnel use shader backend precision. Division by zero and invalid power operands follow WGSL runtime semantics. A final traversal starts at the PBR outputs and emits only the surviving instructions and resource bindings. Each graph node is evaluated once per inline call site. The compiler bounds specialization at 65,536 visited node instances.

Instances inherit defaults and can override numeric parameters, texture asset IDs, and static switches by name. Overrides are validated even when their declarations are inactive. `bind_instance()` packs numeric rows and resolves asset IDs in reflection order. A change to a switch consulted during specialization returns `AE-MG-0007` so the caller can compile the requested variant. Numeric overrides and texture asset substitutions reuse the compiled shader.

`key()` identifies specialized WGSL and its binding ABI with a versioned SHA-256 digest. The digest includes the live binding names and texture encodings. Numeric defaults and values, texture asset IDs, and disconnected nodes are outside the shader digest. The same source and ABI can share a GPU shader artifact even across graph assets with different defaults. Use the material key as one component of the pipeline cache key, alongside the renderer entry point, render state, target formats, and backend identity.

## Fragment and binding ABI

Compose `shader.wgsl()` with the renderer's fragment entry point. The entry point calls `aether_eval_material(surface: AetherMaterialInputs) -> AetherPbrOutput` in uniform control flow when implicit-LOD sampling is present. Pass interpolated UVs and linear vertex color, world-space position, normal and tangent, a surface-to-camera vector, and time in seconds. The shader returns a tangent-space normal. The renderer transforms it into the shading basis, performs lighting, and applies alpha testing or blending for the pass.

| PBR output | Type | Default | Evaluator treatment |
| --- | --- | --- | --- |
| `base_color` | `vec3<f32>` | (0.8, 0.8, 0.8) | Linear color. |
| `metallic` | `f32` | 0 | Clamp to [0, 1]. |
| `roughness` | `f32` | 0.5 | Clamp perceptual roughness to [0.04, 1]. |
| `normal_ts` | `vec3<f32>` | (0, 0, 1) | Tangent-space normal. |
| `emissive` | `vec3<f32>` | (0, 0, 0) | Linear HDR, clamped to nonnegative values. |
| `ao` | `f32` | 1 | Clamp to [0, 1]. |
| `opacity` | `f32` | 1 | Clamp to [0, 1]. |
| `alpha_cutoff` | `f32` | 0 | Clamp to [0, 1]. |

Use `shader.layout()` as the source of truth for material bind group 1. Binding 0 is a shared filtering sampler when textures are present. Binding 1 is the uniform buffer when numeric parameters are present. Each numeric row is four consecutive floats at a 16-byte stride, with unused components set to zero. Live textures start at binding 2. Parameters and textures each use ascending name order. The compiler accepts up to 16 live textures and 1,024 live uniform rows per specialization. The renderer checks combined limits across the whole pipeline.

The evaluator's output fields and defaults match Aether's existing Standard PBR graph path. A renderer adapter can map the output to the renderer's surface struct and use the reflected bind group to upload instance data. Studio and the cooker currently use the existing renderer graph API. An integration pass can connect this compiler to those entry points and retain the existing specialized shading models. [Renderer graph API](../../crates/aether-render/src/mat_graph.rs)

## Design references

- Unreal Material Instances let scalar and vector values be changed independently of shader code. Epic's Static Switch Parameter specializes only used combinations and discards the inactive branch. Aether uses the same distinction for instance binding and on-demand specialization. [Epic material instances](https://dev.epicgames.com/documentation/en-us/unreal-engine/creating-and-using-material-instances-in-unreal-engine), [Epic parameter expressions](https://dev.epicgames.com/documentation/en-us/unreal-engine/material-parameter-expressions-in-unreal-engine)
- Unity Shader Graph packages reusable logic as Sub Graphs with explicit inputs and outputs. Aether uses typed function signatures and specializes the function body with its caller. [Unity Shader Graph Sub Graphs](https://docs.unity3d.com/Packages/com.unity.shadergraph@17.0/manual/Sub-graph.html)
- Frostbite's PBR migration defines explicit material-model inputs for the lighting path. Aether exposes linear base color, metallic, and perceptual roughness at a typed surface boundary and keeps the existing renderer's specular response. [Lagarde and de Rousiers, Moving Frostbite to Physically Based Rendering](https://seblagarde.wordpress.com/2015/07/14/siggraph-2014-moving-frostbite-to-physically-based-rendering/)
- Decima's deferred texturing separates visibility and analysis from material shading. Aether applies that separation at the interface by passing explicit surface inputs to a callable evaluator and letting the render pass own visibility and lighting. [McLaren, Adventures with Deferred Texturing in Horizon Forbidden West](https://www.gdcvault.com/play/1027553/Adventures-with-Deferr)
- id Tech 6's DOOM renderer discusses assigning work to different execution frequencies. Aether resolves static decisions at specialization time, packs numeric values per material instance, and evaluates surface-dependent work per fragment. [Sousa and Geffroy, The Devil Is in the Details](https://advances.realtimerendering.com/s2016/index.html)
- Godot VisualShaders expose a graph-backed shader and its generated source. Aether provides the generated WGSL, pin types, and registered diagnostics for editor inspection. [Godot VisualShaders](https://docs.godotengine.org/en/stable/tutorials/shaders/visual_shaders.html)
- Wegman and Zadeck propagate constants along executable paths. Aether applies this idea to DAGs by choosing static branches before folding and tracing surviving output dependencies. The Fresnel node uses Schlick's approximation with an adjustable exponent that reproduces the standard curve at five. [Constant Propagation with Conditional Branches](https://doi.org/10.1145/103135.103136), [An Inexpensive BRDF Model for Physically-based Rendering](https://doi.org/10.1111/1467-8659.1330233)
