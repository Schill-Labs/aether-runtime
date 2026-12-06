//! Deterministic, material-batched proxy meshes and multi-view impostor capture layouts.

use std::ops::Range;

use aether_diag::codes::WP_HLOD;
use glam::{DVec3, Vec2, Vec3};
use serde::Serialize;
use uuid::Uuid;

use crate::instance::Placement;
use crate::{WorldError, WorldPos};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// A fully attributed triangle primitive. Instance path, actor ID and primitive index
/// together identify the source even when the same template is repeated.
pub struct MeshInput<'a> {
    pub instance_path: &'a [Uuid],
    pub actor: Uuid,
    pub primitive: u32,
    pub material: Uuid,
    pub placement: Placement,
    pub vertices: &'a [Vertex],
    pub indices: &'a [u32],
}

impl MeshInput<'_> {
    fn identity(&self) -> (&[Uuid], Uuid, u32) {
        (self.instance_path, self.actor, self.primitive)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaterialSection {
    pub material: Uuid,
    pub indices: Range<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProxyMesh {
    pub anchor: WorldPos,
    /// Axis-aligned bounds relative to the anchor.
    pub bounds: [[f64; 3]; 2],
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub sections: Vec<MaterialSection>,
}

#[derive(Clone, Copy, Debug)]
pub struct ImpostorSettings {
    /// Octahedral view grid resolution, from 4 to 32 on each axis.
    pub views_per_axis: u8,
    pub tile_pixels: u16,
    pub gutter_pixels: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImpostorView {
    /// Unit vector from the proxy toward the capture camera.
    pub direction: [f64; 3],
    pub up: [f64; 3],
    /// Top-left pixel origin and extent of the capture, inside the tile's gutters.
    pub viewport: [u32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Impostor {
    /// Target relative to the proxy anchor.
    pub center: [f64; 3],
    pub half_extent: f64,
    pub eye_distance: f64,
    pub near: f64,
    pub far: f64,
    pub atlas_pixels: [u32; 2],
    views: Vec<ImpostorView>,
}

impl Impostor {
    pub fn views(&self) -> &[ImpostorView] {
        &self.views
    }

    /// Index of the closest capture direction. Exact ties choose the first atlas tile.
    pub fn select_view(&self, direction: [f64; 3]) -> Result<usize, WorldError> {
        let direction = DVec3::from_array(direction);
        let magnitude = direction.abs().max_element();
        if !direction.is_finite() || magnitude == 0.0 {
            return Err(invalid("invalid impostor view direction"));
        }
        let direction = direction / magnitude;
        let mut best = (0, f64::NEG_INFINITY);
        // shortcut: linear search over at most 1024 captures, use a direction LUT for batched CPU selection.
        for (index, view) in self.views.iter().enumerate() {
            let score = DVec3::from_array(view.direction).dot(direction);
            if score > best.1 {
                best = (index, score);
            }
        }
        Ok(best.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hlod {
    pub mesh: ProxyMesh,
    pub impostor: Impostor,
}

/// Merge an already selected static cell/layer cluster in stable material and identity order.
/// The geometry is batched exactly, with no topology simplification or material baking.
pub fn build(
    anchor: WorldPos,
    mut inputs: Vec<MeshInput<'_>>,
    settings: ImpostorSettings,
) -> Result<Hlod, WorldError> {
    if !anchor.is_finite() || inputs.is_empty() {
        return Err(invalid(
            "HLOD needs a finite anchor and at least one primitive",
        ));
    }
    let n = u32::from(settings.views_per_axis);
    let tile = u32::from(settings.tile_pixels);
    let gutter = u32::from(settings.gutter_pixels);
    if !(4..=32).contains(&n) || tile <= 2 * gutter {
        return Err(invalid("invalid impostor view grid or tile/gutter size"));
    }
    inputs.sort_unstable_by(|a, b| a.identity().cmp(&b.identity()));
    if inputs
        .windows(2)
        .any(|pair| pair[0].identity() == pair[1].identity())
    {
        return Err(invalid("duplicate HLOD primitive identity"));
    }
    inputs.sort_by_key(|input| input.material);

    let mut mesh = ProxyMesh {
        anchor,
        bounds: [[0.0; 3]; 2],
        vertices: Vec::new(),
        indices: Vec::new(),
        sections: Vec::new(),
    };
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for input in inputs {
        if input.actor.is_nil()
            || input.material.is_nil()
            || input.instance_path.iter().any(Uuid::is_nil)
            || input.vertices.is_empty()
            || input.indices.is_empty()
            || !input.indices.len().is_multiple_of(3)
        {
            return Err(invalid("invalid HLOD identity or triangle primitive"));
        }
        let fit = |a: usize, b: usize| {
            a.checked_add(b)
                .and_then(|total| u32::try_from(total).ok())
                .ok_or_else(|| invalid("merged geometry exceeds 32-bit ranges"))
        };
        fit(mesh.vertices.len(), input.vertices.len())?;
        let end = fit(mesh.indices.len(), input.indices.len())?;
        let base = mesh.vertices.len() as u32;
        let start = mesh.indices.len() as u32;

        let transform = input.placement.affine(&WP_HLOD)?;
        let offset = transform.translation - anchor.to_dvec3();
        let normals = transform.matrix3.inverse().transpose();
        let mirrored = transform.matrix3.determinant() < 0.0;
        for vertex in input.vertices {
            let position = (transform.matrix3 * Vec3::from_array(vertex.position).as_dvec3()
                + offset)
                .as_vec3();
            let normal = normals * Vec3::from_array(vertex.normal).as_dvec3();
            let scale = normal.abs().max_element();
            if !position.is_finite()
                || !normal.is_finite()
                || scale == 0.0
                || !Vec2::from_array(vertex.uv).is_finite()
            {
                return Err(invalid(format!(
                    "invalid transformed vertex for actor {}",
                    input.actor
                )));
            }
            mesh.vertices.push(Vertex {
                position: position.to_array(),
                normal: (normal / scale).normalize().as_vec3().to_array(),
                uv: vertex.uv,
            });
        }
        for &[a, b, c] in input.indices.as_chunks::<3>().0 {
            if [a, b, c]
                .iter()
                .any(|&index| index as usize >= input.vertices.len())
            {
                return Err(invalid(format!(
                    "out-of-range triangle index for actor {}",
                    input.actor
                )));
            }
            let [a, b, c] = [base + a, base + b, base + c];
            let [pa, pb, pc] = [a, b, c]
                .map(|index| Vec3::from_array(mesh.vertices[index as usize].position).as_dvec3());
            if (pb - pa).cross(pc - pa) == DVec3::ZERO {
                return Err(invalid(format!(
                    "degenerate proxy triangle for actor {}",
                    input.actor
                )));
            }
            min = min.min(pa).min(pb).min(pc);
            max = max.max(pa).max(pb).max(pc);
            let winding = if mirrored { [a, c, b] } else { [a, b, c] };
            mesh.indices.extend_from_slice(&winding);
        }
        match mesh.sections.last_mut() {
            Some(section) if section.material == input.material => section.indices.end = end,
            _ => mesh.sections.push(MaterialSection {
                material: input.material,
                indices: start..end,
            }),
        }
    }
    mesh.bounds = [min.to_array(), max.to_array()];

    let center = (min + max) * 0.5;
    let half_extent = (max - center).length() * 1.02;
    let mut views = Vec::with_capacity((n * n) as usize);
    for row in 0..n {
        for column in 0..n {
            let sample = |i| (2.0 * f64::from(i) + 1.0) / f64::from(n) - 1.0;
            let direction = octahedral_direction(sample(column), sample(row));
            let reference = if direction.y.abs() > 0.99 {
                DVec3::Z
            } else {
                DVec3::Y
            };
            let up = (reference - direction * direction.dot(reference)).normalize();
            views.push(ImpostorView {
                direction: direction.to_array(),
                up: up.to_array(),
                viewport: [
                    column * tile + gutter,
                    row * tile + gutter,
                    tile - 2 * gutter,
                    tile - 2 * gutter,
                ],
            });
        }
    }
    let impostor = Impostor {
        center: center.to_array(),
        half_extent,
        eye_distance: 2.0 * half_extent,
        near: half_extent,
        far: 3.0 * half_extent,
        atlas_pixels: [n * tile; 2],
        views,
    };
    Ok(Hlod { mesh, impostor })
}

fn octahedral_direction(mut x: f64, mut z: f64) -> DVec3 {
    let y = 1.0 - x.abs() - z.abs();
    if y < 0.0 {
        (x, z) = ((1.0 - z.abs()).copysign(x), (1.0 - x.abs()).copysign(z));
    }
    DVec3::new(x, y, z).normalize()
}

fn invalid(message: impl Into<String>) -> WorldError {
    WorldError::new(&WP_HLOD, message)
}
