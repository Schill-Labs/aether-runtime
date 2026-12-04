use super::{read_asset, srgb_clear, Result};
use aether_render::{IndexedMesh, MeshInstance, PbrTextureSet, RgbaMap, TemporalInstance, Vertex};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{f32::consts::TAU, path::Path};

const VISIBILITY_URL: &str = "/scenes/photoreal-studio/ground-visibility.r8";
const RADIUS: f32 = 80.0;
const SEGMENTS: u32 = 96;

pub struct StudioFloor {
    pub geometry: IndexedMesh,
    pub instance: TemporalInstance,
    texcoords: Vec<[f32; 2]>,
    diffuse_visibility: Vec<u8>,
    resolution: u32,
    digest: String,
}

impl StudioFloor {
    pub(super) fn load(root: &Path, ground: &Value) -> Result<Self> {
        let color = srgb_clear(
            ground["color"]
                .as_str()
                .ok_or("missing studio floor color")?,
        )?;
        let roughness: f32 = serde_json::from_value(ground["roughness"].clone())?;
        if !(0.0..=1.0).contains(&roughness) || ground["metalness"].as_f64() != Some(0.0) {
            return Err("Studio floor requires a dielectric material with valid roughness".into());
        }

        let doc = &ground["occlusion"];
        let resolution: u32 = serde_json::from_value(doc["resolution"].clone())?;
        let repeat: f32 = serde_json::from_value(doc["repeat"].clone())?;
        let offset: [f32; 2] = serde_json::from_value(doc["offset"].clone())?;
        if !(1..=1024).contains(&resolution)
            || !(repeat.is_finite() && repeat > 1.0)
            || !offset.iter().all(|value| value.is_finite())
            || doc["url"] != VISIBILITY_URL
        {
            return Err("Invalid Studio floor visibility descriptor".into());
        }
        let visibility = read_asset(&root.join(VISIBILITY_URL.trim_start_matches('/')))?;
        let digest = format!("{:x}", Sha256::digest(&visibility));
        let size = resolution as usize;
        if visibility.len() != size * size || doc["sha256"].as_str() != Some(digest.as_str()) {
            return Err("Studio floor visibility size or SHA-256 mismatch".into());
        }
        if visibility.chunks_exact(size).enumerate().any(|(y, row)| {
            row[0] != 255
                || row[size - 1] != 255
                || ((y == 0 || y == size - 1) && row.iter().any(|value| *value != 255))
        }) {
            return Err("Studio floor visibility must fade to white at the edge".into());
        }
        let half_extent = RADIUS / repeat;
        let center = offset.map(|offset| (0.5 - offset) * 2.0 * half_extent - RADIUS);
        if center[0].hypot(center[1]) + std::f32::consts::SQRT_2 * half_extent >= RADIUS {
            return Err("Studio floor visibility lies outside the receiver".into());
        }

        let (geometry, texcoords) = receiver(center, half_extent);
        Ok(Self {
            geometry,
            instance: TemporalInstance {
                id: 2,
                mesh: MeshInstance::dielectric(
                    [0.0; 3],
                    1.0,
                    [color.r as f32, color.g as f32, color.b as f32],
                    roughness,
                ),
            },
            texcoords,
            // A dielectric's diffuse term contains albedo. Its specular term uses fixed F0.
            diffuse_visibility: visibility
                .into_iter()
                .flat_map(|value| {
                    let linear = f32::from(value) / 255.0;
                    let srgb = if linear <= 0.0031308 {
                        linear * 12.92
                    } else {
                        1.055 * linear.powf(1.0 / 2.4) - 0.055
                    };
                    let channel = (srgb * 255.0).round() as u8;
                    [channel, channel, channel, 255]
                })
                .collect(),
            resolution,
            digest,
        })
    }

    pub fn material(&self, occluded: bool) -> PbrTextureSet<'_> {
        PbrTextureSet {
            texcoords: &self.texcoords,
            base_color: occluded.then_some(RgbaMap {
                width: self.resolution,
                height: self.resolution,
                rgba: &self.diffuse_visibility,
            }),
            metallic_roughness: None,
            emissive: None,
        }
    }

    pub(super) fn receipt(&self) -> Value {
        json!({
            "radius": RADIUS,
            "segments": SEGMENTS,
            "triangles": self.geometry.indices.len() / 3,
            "visibility_size": [self.resolution, self.resolution],
            "visibility_sha256": self.digest,
        })
    }
}

fn receiver(center: [f32; 2], half_extent: f32) -> (IndexedMesh, Vec<[f32; 2]>) {
    let mut vertices = Vec::with_capacity(1 + 2 * SEGMENTS as usize);
    let mut texcoords = Vec::with_capacity(vertices.capacity());
    let mut indices = Vec::with_capacity(9 * SEGMENTS as usize);
    let mut vertex = |x, y: f32, uv| {
        vertices.push(Vertex {
            position: [x, 0.0, -y],
            normal: [0.0, 1.0, 0.0],
        });
        texcoords.push(uv);
    };
    vertex(center[0], center[1], [0.5; 2]);
    for i in 0..SEGMENTS {
        let (y, x) = (TAU * i as f32 / SEGMENTS as f32).sin_cos();
        let scale = x.abs().max(y.abs()).recip();
        let edge = [x * scale, y * scale];
        let uv = edge.map(|value| (0.5 + 0.5 * value).clamp(0.0, 1.0));
        vertex(
            center[0] + half_extent * edge[0],
            center[1] + half_extent * edge[1],
            uv,
        );
        // Continue the square's edge UV through the outer ring so the repeat sampler sees white.
        vertex(RADIUS * x, RADIUS * y, uv);

        let inner = 1 + 2 * i;
        let outer = inner + 1;
        let next = 1 + 2 * ((i + 1) % SEGMENTS);
        indices.extend_from_slice(&[
            0,
            inner,
            next,
            inner,
            outer,
            next + 1,
            inner,
            next + 1,
            next,
        ]);
    }
    (
        IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        texcoords,
    )
}

#[cfg(test)]
#[test]
fn receiver_preserves_radius_winding_and_bake_uv() {
    use glam::Vec3;
    let (mesh, uv) = receiver([0.0; 2], 7.0);
    assert_eq!(mesh.indices.len(), 9 * SEGMENTS as usize);
    let mut area = 0.0;
    for indices in mesh.indices.as_chunks::<3>().0 {
        let get = |i| Vec3::from_array(mesh.vertices[indices[i] as usize].position);
        let (a, b, c) = (get(0), get(1), get(2));
        let triangle = (b - a).cross(c - a).y * 0.5;
        assert!(triangle > 0.0);
        area += triangle;
    }
    let disk_area = 0.5 * SEGMENTS as f32 * RADIUS * RADIUS * (TAU / SEGMENTS as f32).sin();
    assert!((area - disk_area).abs() < 0.1);
    assert_eq!(uv[1], [1.0, 0.5]);
    assert_eq!(mesh.vertices[1].position, [7.0, 0.0, 0.0]);
    assert_eq!(mesh.vertices[2].position, [80.0, 0.0, 0.0]);
    assert_eq!(uv[1], uv[2]);
}
