//! Lean metallic-roughness PBR + GPU instancing (agent-oriented).
//!
//! Cook–Torrance GGX + directional light + ambient. No IBL / SSR / Lumen / Nanite.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

pub const MAX_INSTANCES: u32 = 8192;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// CPU-side instance — converted to a model matrix + MR params on upload.
#[derive(Clone, Copy, Debug)]
pub struct MeshInstance {
    pub position: [f32; 3],
    pub scale: f32,
    pub yaw: f32,
    pub albedo: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl MeshInstance {
    pub fn metal_cube(pos: [f32; 3], scale: f32, albedo: [f32; 3]) -> Self {
        Self {
            position: pos,
            scale,
            yaw: 0.0,
            albedo,
            metallic: 0.85,
            roughness: 0.25,
        }
    }

    pub fn dielectric(pos: [f32; 3], scale: f32, albedo: [f32; 3], roughness: f32) -> Self {
        Self {
            position: pos,
            scale,
            yaw: 0.0,
            albedo,
            metallic: 0.0,
            roughness,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct InstanceGpu {
    pub model: [[f32; 4]; 4],
    /// rgb + metallic
    pub albedo_metallic: [f32; 4],
    /// roughness + pad
    pub roughness_pad: [f32; 4],
}

impl From<&MeshInstance> for InstanceGpu {
    fn from(i: &MeshInstance) -> Self {
        let t = Mat4::from_translation(Vec3::from_array(i.position))
            * Mat4::from_rotation_y(i.yaw)
            * Mat4::from_scale(Vec3::splat(i.scale));
        Self {
            model: t.to_cols_array_2d(),
            albedo_metallic: [i.albedo[0], i.albedo[1], i.albedo[2], i.metallic],
            roughness_pad: [i.roughness, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: [6.0, 5.0, 8.0],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 200.0,
        }
    }
}

impl Camera {
    pub fn view_proj(&self, aspect: f32) -> (Mat4, Vec3) {
        // glam 0.33 deprecates Mat4::look_at_rh / perspective_rh; keep Mat4 math for MSRV 1.87.
        #[allow(deprecated)]
        let view = Mat4::look_at_rh(
            Vec3::from_array(self.eye),
            Vec3::from_array(self.target),
            Vec3::from_array(self.up),
        );
        #[allow(deprecated)]
        let proj = Mat4::perspective_rh(self.fovy_deg.to_radians(), aspect, self.znear, self.zfar);
        (proj * view, Vec3::from_array(self.eye))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Direction toward the light (world space, will be normalized).
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            direction: [0.4, 0.85, 0.35],
            color: [1.0, 0.97, 0.92],
            intensity: 2.5,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub light_dir: [f32; 4],
    pub light_color: [f32; 4],
}

/// Unit cube (−0.5…0.5) with flat face normals. 36 verts (no index buffer — lean).
pub fn unit_cube() -> Vec<Vertex> {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ]),
        ([0.0, 0.0, -1.0], [
            [0.5, -0.5, -0.5],
            [-0.5, -0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [0.5, 0.5, -0.5],
        ]),
        ([0.0, 1.0, 0.0], [
            [-0.5, 0.5, 0.5],
            [0.5, 0.5, 0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
        ]),
        ([0.0, -1.0, 0.0], [
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, -0.5, 0.5],
            [-0.5, -0.5, 0.5],
        ]),
        ([1.0, 0.0, 0.0], [
            [0.5, -0.5, 0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [0.5, 0.5, 0.5],
        ]),
        ([-1.0, 0.0, 0.0], [
            [-0.5, -0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [-0.5, 0.5, 0.5],
            [-0.5, 0.5, -0.5],
        ]),
    ];
    let mut out = Vec::with_capacity(36);
    for (n, q) in faces {
        let tris = [[0, 1, 2], [0, 2, 3]];
        for t in tris {
            for &i in &t {
                out.push(Vertex {
                    position: q[i],
                    normal: n,
                });
            }
        }
    }
    out
}

/// Neon-yard style grid for benches / smoke (N cubes).
pub fn neon_grid(count: u32) -> Vec<MeshInstance> {
    let n = count.max(1);
    let side = (n as f32).sqrt().ceil() as u32;
    let mut out = Vec::with_capacity(n as usize);
    let palette = [
        [0.15, 0.85, 0.65],
        [0.9, 0.35, 0.2],
        [0.85, 0.75, 0.2],
        [0.35, 0.45, 0.95],
        [0.75, 0.75, 0.8],
    ];
    for i in 0..n {
        let x = (i % side) as f32 - side as f32 * 0.5;
        let z = (i / side) as f32 - side as f32 * 0.5;
        let c = palette[(i as usize) % palette.len()];
        let metallic = if i % 3 == 0 { 0.9 } else { 0.05 };
        let roughness = if metallic > 0.5 { 0.2 } else { 0.45 };
        out.push(MeshInstance {
            position: [x * 1.4, 0.5, z * 1.4],
            scale: 0.7,
            yaw: (i as f32) * 0.17,
            albedo: c,
            metallic,
            roughness,
        });
    }
    out
}

pub const PBR_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) i_model0: vec4<f32>,
    @location(3) i_model1: vec4<f32>,
    @location(4) i_model2: vec4<f32>,
    @location(5) i_model3: vec4<f32>,
    @location(6) albedo_metallic: vec4<f32>,
    @location(7) roughness_pad: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo_metallic: vec4<f32>,
    @location(3) roughness: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let model = mat4x4<f32>(in.i_model0, in.i_model1, in.i_model2, in.i_model3);
    let world = model * vec4<f32>(in.position, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);
    out.albedo_metallic = in.albedo_metallic;
    out.roughness = max(in.roughness_pad.x, 0.04);
    return out;
}

const PI: f32 = 3.14159265359;

fn D_GGX(NoH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1e-7);
}

fn G_SchlickGGX(NoV: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    return NoV / (NoV * (1.0 - k) + k + 1e-7);
}

fn G_Smith(NoV: f32, NoL: f32, roughness: f32) -> f32 {
    return G_SchlickGGX(NoV, roughness) * G_SchlickGGX(NoL, roughness);
}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 0.0);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);

    let albedo = in.albedo_metallic.xyz;
    let metallic = clamp(in.albedo_metallic.w, 0.0, 1.0);
    let roughness = in.roughness;

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let D = D_GGX(NoH, roughness);
    let G = G_Smith(NoV, NoL, roughness);
    let F = F_Schlick(VoH, f0);
    let spec = (D * G * F) / (4.0 * NoV * NoL + 1e-7);
    let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic);
    let diffuse = kd * albedo / PI;
    let radiance = frame.light_color.xyz * frame.light_dir.w;
    let direct = (diffuse + spec) * radiance * NoL;
    let ambient = albedo * 0.06;
    let color = direct + ambient;
    // Simple Reinhard + sRGB-ish output (target is sRGB texture).
    let mapped = color / (color + vec3<f32>(1.0));
    return vec4<f32>(mapped, 1.0);
}
"#;

const VERTEX_ATTRS: &[wgpu::VertexAttribute] = &[
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32x3,
    },
];

const INSTANCE_ATTRS: &[wgpu::VertexAttribute] = &[
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 2,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 16,
        shader_location: 3,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 32,
        shader_location: 4,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 48,
        shader_location: 5,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 64,
        shader_location: 6,
        format: wgpu::VertexFormat::Float32x4,
    },
    wgpu::VertexAttribute {
        offset: 80,
        shader_location: 7,
        format: wgpu::VertexFormat::Float32x4,
    },
];

pub fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: VERTEX_ATTRS,
    }
}

pub fn instance_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<InstanceGpu>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: INSTANCE_ATTRS,
    }
}
