//! CPU picking against entity bounds, used by box selection and by agents without a GPU.

use crate::math::{world_aabb, world_matrix};
use aether_core::world_doc::{EntityId, UnifiedScene};
use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewCamera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for ViewCamera {
    fn default() -> Self {
        Self {
            eye: [6.0, 4.0, 8.0],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 1000.0,
            width: 1280.0,
            height: 720.0,
        }
    }
}

impl ViewCamera {
    pub fn view_proj(&self) -> Mat4 {
        let view = glam::camera::rh::view::look_at_mat4(
            Vec3::from_array(self.eye),
            Vec3::from_array(self.target),
            Vec3::from_array(self.up),
        );
        let proj = glam::camera::rh::proj::directx::perspective(
            self.fovy_deg.to_radians(),
            (self.width / self.height).max(0.01),
            self.znear,
            self.zfar,
        );
        proj * view
    }

    /// `(origin, direction)` of the ray through pixel `(x, y)`, origin top-left.
    pub fn ray(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        let inv = self.view_proj().inverse();
        let nx = 2.0 * x / self.width - 1.0;
        let ny = 1.0 - 2.0 * y / self.height;
        let far = inv * Vec4::new(nx, ny, 1.0, 1.0);
        let far = far.truncate() / far.w;
        let eye = Vec3::from_array(self.eye);
        (eye, (far - eye).normalize_or_zero())
    }

    fn project(&self, vp: Mat4, p: Vec3) -> Option<[f32; 2]> {
        let c = vp * p.extend(1.0);
        if c.w <= self.znear * 0.5 {
            return None;
        }
        Some([
            (c.x / c.w * 0.5 + 0.5) * self.width,
            (0.5 - c.y / c.w * 0.5) * self.height,
        ])
    }
}

fn ray_box(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let inv = dir.recip();
    let t0 = (min - origin) * inv;
    let t1 = (max - origin) * inv;
    let near = t0.min(t1).max_element();
    let far = t0.max(t1).min_element();
    (far >= near.max(0.0)).then_some(near.max(0.0))
}

fn pickable(scene: &UnifiedScene, id: EntityId) -> bool {
    scene
        .entities
        .get(&id)
        .is_some_and(|e| e.visible && !e.tags.contains("root"))
}

/// Nearest visible entity under the pixel.
pub fn pick_point(
    scene: &UnifiedScene,
    cam: &ViewCamera,
    x: f32,
    y: f32,
) -> Option<(EntityId, f32)> {
    let (o, d) = cam.ray(x, y);
    scene
        .entities
        .values()
        .filter(|e| pickable(scene, e.id))
        .filter_map(|e| {
            let (lo, hi) = world_aabb(e, world_matrix(scene, e.id));
            ray_box(o, d, lo, hi).map(|t| (e.id, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Every visible entity whose projected bounds intersect the screen rectangle.
pub fn pick_box(scene: &UnifiedScene, cam: &ViewCamera, rect: [f32; 4]) -> Vec<EntityId> {
    let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
    let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
    let vp = cam.view_proj();
    let mut out = Vec::new();
    for e in scene.entities.values() {
        if !pickable(scene, e.id) {
            continue;
        }
        let (lo, hi) = world_aabb(e, world_matrix(scene, e.id));
        let mut sx = [f32::INFINITY, f32::NEG_INFINITY];
        let mut sy = [f32::INFINITY, f32::NEG_INFINITY];
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            );
            if let Some(p) = cam.project(vp, corner) {
                sx = [sx[0].min(p[0]), sx[1].max(p[0])];
                sy = [sy[0].min(p[1]), sy[1].max(p[1])];
            }
        }
        if sx[0] <= x1 && sx[1] >= x0 && sy[0] <= y1 && sy[1] >= y0 {
            out.push(e.id);
        }
    }
    out
}
