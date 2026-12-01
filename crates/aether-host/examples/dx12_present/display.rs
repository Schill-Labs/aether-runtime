use wgpu::*;

pub struct Display {
    pipeline: RenderPipeline,
    inputs: BindGroup,
}

impl Display {
    pub fn new(device: &Device, format: TextureFormat, source: &Texture) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Native HDR display conversion"),
            source: ShaderSource::Wgsl(DISPLAY_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Native HDR SDR preview"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let view = source.create_view(&Default::default());
        let inputs = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Native HDR source"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            }],
        });
        Self { pipeline, inputs }
    }

    pub fn draw(&self, device: &Device, queue: &Queue, surface: &TextureView) {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Display native HDR frame"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: surface,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.inputs, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}

const DISPLAY_SHADER: &str = r#"
@group(0) @binding(0) var upscaled : texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let vertices = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(vertices[index], 0.0, 1.0);
}

@fragment fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let hdr = max(textureLoad(upscaled, vec2<i32>(position.xy), 0).rgb, vec3(0.0));
    let mapped = hdr * (2.51 * hdr + 0.03) / (hdr * (2.43 * hdr + 0.59) + 0.14);
    return vec4(clamp(mapped, vec3(0.0), vec3(1.0)), 1.0);
}
"#;
