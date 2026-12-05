use crate::pso::PsoDeviceExt;
use crate::pbr::Camera;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GizmoAxis {
    None,
    X,
    Y,
    Z,
    XY,
    XZ,
    YZ,
    XYZ,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoDrawState {
    pub mode: GizmoMode,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: f32,
    pub active_axis: GizmoAxis,
    pub snap_increment: Option<f32>,
}

impl Default for GizmoDrawState {
    fn default() -> Self {
        Self {
            mode: GizmoMode::Translate,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            active_axis: GizmoAxis::None,
            snap_increment: None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GizmoVertex {
    pub pos: [f32; 3],
    pub color: [f32; 4],
}

pub(crate) struct GizmoGpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    camera_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    vertex_buf: wgpu::Buffer,
    vertex_capacity: usize,
    scratch: Vec<GizmoVertex>,
}

impl GizmoGpu {
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-gizmo-camera"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-gizmo-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-gizmo-bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buf.as_entire_binding(),
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-gizmo-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-gizmo-shader"),
            source: wgpu::ShaderSource::Wgsl(GIZMO_WGSL.into()),
        });
        let attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
        ];
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-gizmo-pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GizmoVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: output_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let vertex_capacity = 4096usize;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-gizmo-vb"),
            size: (vertex_capacity * std::mem::size_of::<GizmoVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bgl,
            camera_buf,
            bind_group,
            vertex_buf,
            vertex_capacity,
            scratch: Vec::with_capacity(2048),
        }
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        (self.vertex_capacity * std::mem::size_of::<GizmoVertex>()) as u64 + 64
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        view_proj: Mat4,
        camera_pos: [f32; 3],
        state: &GizmoDrawState,
    ) {
        self.scratch.clear();
        build_gizmo_vertices(state, camera_pos, &mut self.scratch);
        if self.scratch.is_empty() {
            return;
        }
        if self.scratch.len() > self.vertex_capacity {
            let new_cap = self.scratch.len().next_power_of_two();
            self.vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-gizmo-vb"),
                size: (new_cap * std::mem::size_of::<GizmoVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_capacity = new_cap;
        }
        let vp = view_proj.to_cols_array_2d();
        queue.write_buffer(&self.camera_buf, 0, bytes_of(&vp));
        queue.write_buffer(&self.vertex_buf, 0, cast_slice(&self.scratch));
        let _ = &self.bgl;

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-gizmo-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.draw(0..self.scratch.len() as u32, 0..1);
    }
}

pub fn effective_gizmo_scale(gizmo: &GizmoDrawState, camera_pos: [f32; 3]) -> f32 {
    if gizmo.scale > 0.0 && gizmo.scale.is_finite() {
        gizmo.scale
    } else {
        let dist = (Vec3::from_array(camera_pos) - Vec3::from_array(gizmo.position)).length();
        dist.max(0.5) * 0.16
    }
}

fn gizmo_rotation(q: [f32; 4]) -> Quat {
    let raw = Quat::from_xyzw(q[0], q[1], q[2], q[3]);
    if raw.length_squared() > 1.0e-6 && raw.is_finite() {
        raw.normalize()
    } else {
        Quat::IDENTITY
    }
}

pub fn snap_value(value: f32, increment: Option<f32>) -> f32 {
    match increment {
        Some(inc) if inc.is_finite() && inc > 0.0 => (value / inc).round() * inc,
        _ => value,
    }
}

pub fn camera_ray_from_pixel(
    camera: &Camera,
    pixel_x: f32,
    pixel_y: f32,
    width: u32,
    height: u32,
) -> ([f32; 3], [f32; 3]) {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let aspect = w / h;
    let (vp, eye) = camera.view_proj(aspect);
    let inv_vp = vp.inverse();
    let ndc_x = ((pixel_x + 0.5) / w) * 2.0 - 1.0;
    let ndc_y = 1.0 - ((pixel_y + 0.5) / h) * 2.0;

    let near_clip = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
    let far_clip = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let near_pt = near_clip.truncate() / near_clip.w.max(1.0e-6);
    let far_pt = far_clip.truncate() / far_clip.w.max(1.0e-6);
    let dir = (far_pt - near_pt).normalize_or_zero();
    (eye.to_array(), dir.to_array())
}

pub fn ray_hit_axis(
    ray_origin: [f32; 3],
    ray_dir: [f32; 3],
    gizmo: &GizmoDrawState,
    camera_pos: [f32; 3],
) -> GizmoAxis {
    let s = effective_gizmo_scale(gizmo, camera_pos);
    let rot = gizmo_rotation(gizmo.rotation);
    let inv_rot = rot.inverse();
    let local_o = inv_rot * (Vec3::from_array(ray_origin) - Vec3::from_array(gizmo.position));
    let local_d = (inv_rot * Vec3::from_array(ray_dir)).normalize_or_zero();
    if local_d.length_squared() < 1.0e-6 {
        return GizmoAxis::None;
    }

    let mut best_t = f32::INFINITY;
    let mut best_axis = GizmoAxis::None;
    let mut consider = |t: f32, axis: GizmoAxis| {
        if t > 0.0 && t < best_t {
            best_t = t;
            best_axis = axis;
        }
    };

    // Center XYZ sphere
    let center_r = 0.16 * s;
    let b = local_o.dot(local_d);
    let c = local_o.length_squared() - center_r * center_r;
    let disc = b * b - c;
    if disc >= 0.0 {
        let t = -b - disc.sqrt();
        if t > 0.0 {
            consider(t, GizmoAxis::XYZ);
        } else if c <= 0.0 {
            consider(0.001, GizmoAxis::XYZ);
        }
    }

    match gizmo.mode {
        GizmoMode::Translate | GizmoMode::Scale => {
            // Planar handles XY, XZ, YZ
            let plane_min = 0.20 * s;
            let plane_max = 0.48 * s;
            let planes = [
                (Vec3::Z, Vec3::X, Vec3::Y, GizmoAxis::XY),
                (Vec3::Y, Vec3::X, Vec3::Z, GizmoAxis::XZ),
                (Vec3::X, Vec3::Y, Vec3::Z, GizmoAxis::YZ),
            ];
            for (n, u_ax, v_ax, axis) in planes {
                let denom = local_d.dot(n);
                if denom.abs() > 1.0e-5 {
                    let t = -local_o.dot(n) / denom;
                    if t > 0.0 {
                        let p = local_o + local_d * t;
                        let u = p.dot(u_ax);
                        let v = p.dot(v_ax);
                        let inside = match gizmo.mode {
                            GizmoMode::Translate => {
                                u >= plane_min && u <= plane_max && v >= plane_min && v <= plane_max
                            }
                            GizmoMode::Scale => {
                                u >= plane_min
                                    && v >= plane_min
                                    && (u + v) <= (plane_min + plane_max)
                            }
                            GizmoMode::Rotate => false,
                        };
                        if inside {
                            consider(t, axis);
                        }
                    }
                }
            }

            // Principal axes X, Y, Z
            let axes = [
                (Vec3::X, GizmoAxis::X),
                (Vec3::Y, GizmoAxis::Y),
                (Vec3::Z, GizmoAxis::Z),
            ];
            let seg_start = 0.12 * s;
            let seg_end = 1.08 * s;
            let hit_rad = 0.11 * s;
            for (dir_ax, axis) in axes {
                if let Some(t_ray) =
                    ray_segment_closest_t(local_o, local_d, dir_ax * seg_start, dir_ax * seg_end, hit_rad)
                {
                    consider(t_ray, axis);
                }
            }
        }
        GizmoMode::Rotate => {
            let ring_r = 0.90 * s;
            let ring_tol = 0.14 * s;
            let rings = [
                (Vec3::X, GizmoAxis::X),
                (Vec3::Y, GizmoAxis::Y),
                (Vec3::Z, GizmoAxis::Z),
            ];
            for (n, axis) in rings {
                let denom = local_d.dot(n);
                if denom.abs() > 1.0e-5 {
                    let t = -local_o.dot(n) / denom;
                    if t > 0.0 {
                        let p = local_o + local_d * t;
                        if (p.length() - ring_r).abs() <= ring_tol {
                            consider(t, axis);
                        }
                    }
                }
            }
        }
    }

    best_axis
}

fn ray_segment_closest_t(
    ro: Vec3,
    rd: Vec3,
    seg_a: Vec3,
    seg_b: Vec3,
    max_dist: f32,
) -> Option<f32> {
    let u = rd;
    let v = seg_b - seg_a;
    let w = ro - seg_a;
    let a = u.dot(u);
    let b = u.dot(v);
    let c = v.dot(v);
    let d = u.dot(w);
    let e = v.dot(w);
    let denom = a * c - b * b;

    let (sc, tc) = if denom < 1.0e-6 {
        (0.0f32, (e / c.max(1.0e-6)).clamp(0.0, 1.0))
    } else {
        let mut sc = (b * e - c * d) / denom;
        let mut tc = (a * e - b * d) / denom;
        if tc < 0.0 {
            tc = 0.0;
            sc = (-d / a).max(0.0);
        } else if tc > 1.0 {
            tc = 1.0;
            sc = ((b - d) / a).max(0.0);
        }
        (sc.max(0.0), tc)
    };
    if sc <= 0.0 {
        return None;
    }
    let p_ray = ro + u * sc;
    let p_seg = seg_a + v * tc;
    if p_ray.distance(p_seg) <= max_dist {
        Some(sc)
    } else {
        None
    }
}

fn axis_color(axis: GizmoAxis, active: GizmoAxis) -> [f32; 4] {
    if axis == active && active != GizmoAxis::None {
        return [1.0, 0.85, 0.05, 1.0];
    }
    match axis {
        GizmoAxis::X => [0.95, 0.04, 0.04, 1.0],
        GizmoAxis::Y => [0.04, 0.90, 0.06, 1.0],
        GizmoAxis::Z => [0.04, 0.16, 0.96, 1.0],
        GizmoAxis::XY => [0.85, 0.85, 0.05, 0.55],
        GizmoAxis::XZ => [0.85, 0.05, 0.85, 0.55],
        GizmoAxis::YZ => [0.05, 0.85, 0.85, 0.55],
        GizmoAxis::XYZ => [0.92, 0.92, 0.92, 0.95],
        GizmoAxis::None => [0.7, 0.7, 0.7, 1.0],
    }
}

pub(crate) fn build_gizmo_vertices(
    state: &GizmoDrawState,
    camera_pos: [f32; 3],
    out: &mut Vec<GizmoVertex>,
) {
    let s = effective_gizmo_scale(state, camera_pos);
    let rot = gizmo_rotation(state.rotation);
    let pos = Vec3::from_array(state.position);
    let xform = |local: Vec3| -> [f32; 3] { (pos + rot * local).to_array() };

    let active = state.active_axis;
    let center_color = axis_color(GizmoAxis::XYZ, active);
    let center_r = if active == GizmoAxis::XYZ {
        0.13 * s
    } else {
        0.10 * s
    };
    push_box(out, &xform, Vec3::ZERO, Vec3::splat(center_r), center_color);

    let has_snap = state.snap_increment.is_some_and(|v| v.is_finite() && v > 0.0);

    match state.mode {
        GizmoMode::Translate => {
            let axes = [
                (Vec3::X, Vec3::Y, Vec3::Z, GizmoAxis::X),
                (Vec3::Y, Vec3::Z, Vec3::X, GizmoAxis::Y),
                (Vec3::Z, Vec3::X, Vec3::Y, GizmoAxis::Z),
            ];
            for (dir, t1, t2, ax) in axes {
                let col = axis_color(ax, active);
                let thick = if active == ax { 0.040 * s } else { 0.026 * s };
                push_prism(
                    out,
                    &xform,
                    dir * (0.12 * s),
                    dir * (0.84 * s),
                    t1,
                    t2,
                    thick,
                    col,
                );
                push_cone(
                    out,
                    &xform,
                    dir * (0.82 * s),
                    dir * (1.06 * s),
                    t1,
                    t2,
                    thick * 2.4,
                    col,
                );
                if has_snap {
                    for frac in [0.32f32, 0.52, 0.72] {
                        let p = dir * (frac * s);
                        push_prism(
                            out,
                            &xform,
                            p - t1 * (0.06 * s),
                            p + t1 * (0.06 * s),
                            dir,
                            t2,
                            0.012 * s,
                            [1.0, 1.0, 1.0, 0.9],
                        );
                    }
                }
            }
            // Planar handle quads XY, XZ, YZ
            let planes = [
                (Vec3::X, Vec3::Y, GizmoAxis::XY),
                (Vec3::X, Vec3::Z, GizmoAxis::XZ),
                (Vec3::Y, Vec3::Z, GizmoAxis::YZ),
            ];
            let p0 = 0.22 * s;
            let p1 = 0.44 * s;
            for (u, v, ax) in planes {
                let col = axis_color(ax, active);
                push_quad(
                    out,
                    &xform,
                    u * p0 + v * p0,
                    u * p1 + v * p0,
                    u * p1 + v * p1,
                    u * p0 + v * p1,
                    col,
                );
            }
        }
        GizmoMode::Scale => {
            let axes = [
                (Vec3::X, Vec3::Y, Vec3::Z, GizmoAxis::X),
                (Vec3::Y, Vec3::Z, Vec3::X, GizmoAxis::Y),
                (Vec3::Z, Vec3::X, Vec3::Y, GizmoAxis::Z),
            ];
            for (dir, t1, t2, ax) in axes {
                let col = axis_color(ax, active);
                let thick = if active == ax { 0.040 * s } else { 0.026 * s };
                push_prism(
                    out,
                    &xform,
                    dir * (0.12 * s),
                    dir * (0.86 * s),
                    t1,
                    t2,
                    thick,
                    col,
                );
                let box_r = thick * 2.1;
                push_box(out, &xform, dir * (0.94 * s), Vec3::splat(box_r), col);
                if has_snap {
                    for frac in [0.32f32, 0.52, 0.72] {
                        let p = dir * (frac * s);
                        push_prism(
                            out,
                            &xform,
                            p - t1 * (0.06 * s),
                            p + t1 * (0.06 * s),
                            dir,
                            t2,
                            0.012 * s,
                            [1.0, 1.0, 1.0, 0.9],
                        );
                    }
                }
            }
            let planes = [
                (Vec3::X, Vec3::Y, GizmoAxis::XY),
                (Vec3::X, Vec3::Z, GizmoAxis::XZ),
                (Vec3::Y, Vec3::Z, GizmoAxis::YZ),
            ];
            let p0 = 0.20 * s;
            let p1 = 0.45 * s;
            for (u, v, ax) in planes {
                let col = axis_color(ax, active);
                out.push(GizmoVertex {
                    pos: xform(u * p0 + v * p0),
                    color: col,
                });
                out.push(GizmoVertex {
                    pos: xform(u * p1 + v * p0),
                    color: col,
                });
                out.push(GizmoVertex {
                    pos: xform(u * p0 + v * p1),
                    color: col,
                });
            }
        }
        GizmoMode::Rotate => {
            let rings = [
                (Vec3::Y, Vec3::Z, Vec3::X, GizmoAxis::X),
                (Vec3::X, Vec3::Z, Vec3::Y, GizmoAxis::Y),
                (Vec3::X, Vec3::Y, Vec3::Z, GizmoAxis::Z),
            ];
            let ring_r = 0.90 * s;
            let segs = 32usize;
            for (u, v, n, ax) in rings {
                let col = axis_color(ax, active);
                let thick = if active == ax { 0.045 * s } else { 0.028 * s };
                for i in 0..segs {
                    let a0 = (i as f32 / segs as f32) * TAU;
                    let a1 = ((i + 1) as f32 / segs as f32) * TAU;
                    let d0 = u * a0.cos() + v * a0.sin();
                    let d1 = u * a1.cos() + v * a1.sin();
                    let p0 = d0 * ring_r;
                    let p1 = d1 * ring_r;
                    // Ribbon quad in radial + normal directions
                    push_quad(
                        out,
                        &xform,
                        p0 - d0 * thick,
                        p0 + d0 * thick,
                        p1 + d1 * thick,
                        p1 - d1 * thick,
                        col,
                    );
                    push_quad(
                        out,
                        &xform,
                        p0 - n * thick,
                        p0 + n * thick,
                        p1 + n * thick,
                        p1 - n * thick,
                        col,
                    );
                    if has_snap && i % 4 == 0 {
                        push_prism(
                            out,
                            &xform,
                            d0 * (ring_r - 0.07 * s),
                            d0 * (ring_r + 0.07 * s),
                            n,
                            u * -a0.sin() + v * a0.cos(),
                            0.012 * s,
                            [1.0, 1.0, 1.0, 0.9],
                        );
                    }
                }
            }
        }
    }
}

fn push_quad(
    out: &mut Vec<GizmoVertex>,
    xform: &impl Fn(Vec3) -> [f32; 3],
    a: Vec3,
    b: Vec3,
    c: Vec3,
    d: Vec3,
    color: [f32; 4],
) {
    let pa = xform(a);
    let pb = xform(b);
    let pc = xform(c);
    let pd = xform(d);
    out.push(GizmoVertex { pos: pa, color });
    out.push(GizmoVertex { pos: pb, color });
    out.push(GizmoVertex { pos: pc, color });
    out.push(GizmoVertex { pos: pa, color });
    out.push(GizmoVertex { pos: pc, color });
    out.push(GizmoVertex { pos: pd, color });
}

#[allow(clippy::too_many_arguments)]
fn push_prism(
    out: &mut Vec<GizmoVertex>,
    xform: &impl Fn(Vec3) -> [f32; 3],
    start: Vec3,
    end: Vec3,
    t1: Vec3,
    t2: Vec3,
    half_w: f32,
    color: [f32; 4],
) {
    let o0 = -t1 * half_w - t2 * half_w;
    let o1 = t1 * half_w - t2 * half_w;
    let o2 = t1 * half_w + t2 * half_w;
    let o3 = -t1 * half_w + t2 * half_w;
    let s = [start + o0, start + o1, start + o2, start + o3];
    let e = [end + o0, end + o1, end + o2, end + o3];
    for i in 0..4 {
        let j = (i + 1) % 4;
        push_quad(out, xform, s[i], s[j], e[j], e[i], color);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_cone(
    out: &mut Vec<GizmoVertex>,
    xform: &impl Fn(Vec3) -> [f32; 3],
    base: Vec3,
    tip: Vec3,
    t1: Vec3,
    t2: Vec3,
    radius: f32,
    color: [f32; 4],
) {
    let sides = 8usize;
    let pt = xform(tip);
    let pb = xform(base);
    for i in 0..sides {
        let a0 = (i as f32 / sides as f32) * TAU;
        let a1 = ((i + 1) as f32 / sides as f32) * TAU;
        let r0 = xform(base + (t1 * a0.cos() + t2 * a0.sin()) * radius);
        let r1 = xform(base + (t1 * a1.cos() + t2 * a1.sin()) * radius);
        out.push(GizmoVertex { pos: r0, color });
        out.push(GizmoVertex { pos: r1, color });
        out.push(GizmoVertex { pos: pt, color });
        out.push(GizmoVertex { pos: pb, color });
        out.push(GizmoVertex { pos: r1, color });
        out.push(GizmoVertex { pos: r0, color });
    }
}

fn push_box(
    out: &mut Vec<GizmoVertex>,
    xform: &impl Fn(Vec3) -> [f32; 3],
    center: Vec3,
    half: Vec3,
    color: [f32; 4],
) {
    let corners = [
        center + Vec3::new(-half.x, -half.y, -half.z),
        center + Vec3::new(half.x, -half.y, -half.z),
        center + Vec3::new(half.x, half.y, -half.z),
        center + Vec3::new(-half.x, half.y, -half.z),
        center + Vec3::new(-half.x, -half.y, half.z),
        center + Vec3::new(half.x, -half.y, half.z),
        center + Vec3::new(half.x, half.y, half.z),
        center + Vec3::new(-half.x, half.y, half.z),
    ];
    let faces = [
        [0, 1, 2, 3],
        [4, 7, 6, 5],
        [0, 4, 5, 1],
        [3, 2, 6, 7],
        [1, 5, 6, 2],
        [0, 3, 7, 4],
    ];
    for f in faces {
        push_quad(
            out,
            xform,
            corners[f[0]],
            corners[f[1]],
            corners[f[2]],
            corners[f[3]],
            color,
        );
    }
}

const GIZMO_WGSL: &str = r#"
struct GizmoCamera {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> cam: GizmoCamera;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = cam.view_proj * vec4<f32>(in.pos, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizmo_snap_value_rounds_cleanly() {
        assert!((snap_value(1.37, Some(0.5)) - 1.5).abs() < 1e-6);
        assert!((snap_value(-1.24, Some(0.5)) - (-1.0)).abs() < 1e-6);
        assert!((snap_value(2.75, Some(0.0)) - 2.75).abs() < 1e-6);
        assert!((snap_value(2.75, None) - 2.75).abs() < 1e-6);
    }

    #[test]
    fn gizmo_ray_hit_axis_all_modes_and_camera_ray() {
        let cam_pos = [3.0, 3.0, 5.0];
        let translate = GizmoDrawState {
            mode: GizmoMode::Translate,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            active_axis: GizmoAxis::None,
            snap_increment: Some(0.5),
        };
        assert_eq!(
            ray_hit_axis([0.0, 0.0, 5.0], [0.0, 0.0, -1.0], &translate, cam_pos),
            GizmoAxis::XYZ
        );
        assert_eq!(
            ray_hit_axis([0.6, 0.0, 5.0], [0.0, 0.0, -1.0], &translate, cam_pos),
            GizmoAxis::X
        );
        assert_eq!(
            ray_hit_axis([0.0, 0.6, 5.0], [0.0, 0.0, -1.0], &translate, cam_pos),
            GizmoAxis::Y
        );
        assert_eq!(
            ray_hit_axis([5.0, 0.0, 0.6], [-1.0, 0.0, 0.0], &translate, cam_pos),
            GizmoAxis::Z
        );
        assert_eq!(
            ray_hit_axis([0.32, 0.32, 5.0], [0.0, 0.0, -1.0], &translate, cam_pos),
            GizmoAxis::XY
        );
        assert_eq!(
            ray_hit_axis([5.0, 5.0, 5.0], [0.0, 1.0, 0.0], &translate, cam_pos),
            GizmoAxis::None
        );

        let scale = GizmoDrawState {
            mode: GizmoMode::Scale,
            ..translate
        };
        assert_eq!(
            ray_hit_axis([0.65, 0.0, 5.0], [0.0, 0.0, -1.0], &scale, cam_pos),
            GizmoAxis::X
        );
        assert_eq!(
            ray_hit_axis([0.28, 0.28, 5.0], [0.0, 0.0, -1.0], &scale, cam_pos),
            GizmoAxis::XY
        );

        let rotate = GizmoDrawState {
            mode: GizmoMode::Rotate,
            ..translate
        };
        assert_eq!(
            ray_hit_axis([0.90, 0.0, 5.0], [0.0, 0.0, -1.0], &rotate, cam_pos),
            GizmoAxis::Z
        );
        assert_eq!(
            ray_hit_axis([0.90, 5.0, 0.0], [0.0, -1.0, 0.0], &rotate, cam_pos),
            GizmoAxis::Y
        );
        assert_eq!(
            ray_hit_axis([5.0, 0.90, 0.0], [-1.0, 0.0, 0.0], &rotate, cam_pos),
            GizmoAxis::X
        );

        let cam = Camera {
            eye: [2.5, 2.0, 5.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let (ro, rd) = camera_ray_from_pixel(&cam, 49.5, 49.5, 100, 100);
        assert_eq!(ray_hit_axis(ro, rd, &translate, cam.eye), GizmoAxis::XYZ);
    }
}
