use aether_core::world_doc::{EntityId, Transform, UnifiedScene};
use aether_host::HostCore;
use aether_render::gizmo::{camera_ray_from_pixel, ray_hit_axis, snap_value};
use aether_render::{Camera, GizmoAxis, GizmoDrawState, GizmoMode, Renderer};
use glam::{Quat, Vec3};

/// Interactive 3D gizmo & GPU Object-ID picking controller (`W`/`E`/`R`, snap, `begin_tx`/`commit`/`rollback`).
#[derive(Clone, Debug)]
pub struct GizmoController {
    pub mode: GizmoMode,
    pub snap_enabled: bool,
    pub translate_snap: f32,
    pub rotate_snap_deg: f32,
    pub scale_snap: f32,
    pub hovered_axis: GizmoAxis,
    pub active_axis: GizmoAxis,
    pub dragging: bool,
    active_tx: Option<u64>,
    drag_entity: Option<EntityId>,
    drag_start_transform: Option<Transform>,
    drag_start_pixel: [f32; 2],
    drag_start_ray: ([f32; 3], [f32; 3]),
}

impl Default for GizmoController {
    fn default() -> Self {
        Self {
            mode: GizmoMode::Translate,
            snap_enabled: false,
            translate_snap: 0.25,
            rotate_snap_deg: 15.0,
            scale_snap: 0.1,
            hovered_axis: GizmoAxis::None,
            active_axis: GizmoAxis::None,
            dragging: false,
            active_tx: None,
            drag_entity: None,
            drag_start_transform: None,
            drag_start_pixel: [0.0, 0.0],
            drag_start_ray: ([0.0; 3], [0.0, 0.0, -1.0]),
        }
    }
}

impl GizmoController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_mode(&mut self, mode: GizmoMode) {
        if !self.dragging {
            self.mode = mode;
        }
    }

    pub fn toggle_snap(&mut self) -> bool {
        self.snap_enabled = !self.snap_enabled;
        self.snap_enabled
    }

    pub fn active_snap_increment(&self) -> Option<f32> {
        if !self.snap_enabled {
            return None;
        }
        Some(match self.mode {
            GizmoMode::Translate => self.translate_snap,
            GizmoMode::Rotate => self.rotate_snap_deg,
            GizmoMode::Scale => self.scale_snap,
        })
    }

    pub fn to_draw_state(
        &self,
        scene: &UnifiedScene,
        selected: Option<EntityId>,
    ) -> Option<GizmoDrawState> {
        let id = selected?;
        let ent = scene.entities.get(&id)?;
        let pos = [
            ent.world_matrix[3][0],
            ent.world_matrix[3][1],
            ent.world_matrix[3][2],
        ];
        let raw_rot = Quat::from_array(ent.transform.rotation);
        let safe_rot = if raw_rot.is_finite() && raw_rot.length_squared() > 1e-12 {
            raw_rot.normalize().to_array()
        } else {
            Quat::IDENTITY.to_array()
        };
        Some(GizmoDrawState {
            mode: self.mode,
            position: pos,
            rotation: safe_rot,
            scale: -1.0, // auto camera-distance scale in `aether_render::gizmo`
            active_axis: if self.dragging {
                self.active_axis
            } else {
                self.hovered_axis
            },
            snap_increment: self.active_snap_increment(),
        })
    }

    pub fn sync_to_renderer(
        &self,
        renderer: &mut Renderer,
        scene: &UnifiedScene,
        selected: Option<EntityId>,
    ) {
        renderer.set_gizmo_state(self.to_draw_state(scene, selected));
    }

    /// Perform GPU Object-ID click picking via `Renderer::pick_object_id`.
    pub fn pick_entity_at_pixel(
        &self,
        renderer: &mut Renderer,
        output_x: u32,
        output_y: u32,
    ) -> Option<EntityId> {
        renderer.pick_object_id(output_x, output_y).map(EntityId)
    }

    pub fn hit_test_pixel(
        &self,
        camera: &Camera,
        scene: &UnifiedScene,
        selected: Option<EntityId>,
        pixel: [f32; 2],
        viewport_size: (u32, u32),
    ) -> GizmoAxis {
        let Some(draw_state) = self.to_draw_state(scene, selected) else {
            return GizmoAxis::None;
        };
        let (ray_o, ray_d) =
            camera_ray_from_pixel(camera, pixel[0], pixel[1], viewport_size.0, viewport_size.1);
        ray_hit_axis(ray_o, ray_d, &draw_state, camera.eye)
    }

    pub fn update_hover(
        &mut self,
        camera: &Camera,
        scene: &UnifiedScene,
        selected: Option<EntityId>,
        pixel: [f32; 2],
        viewport_size: (u32, u32),
    ) -> GizmoAxis {
        if self.dragging {
            return self.active_axis;
        }
        self.hovered_axis = self.hit_test_pixel(camera, scene, selected, pixel, viewport_size);
        self.hovered_axis
    }

    /// Begin an interactive gizmo drag if the cursor hits an axis on `entity_id`.
    pub fn begin_drag(
        &mut self,
        host: &mut HostCore,
        camera: &Camera,
        entity_id: EntityId,
        pixel: [f32; 2],
        viewport_size: (u32, u32),
    ) -> Result<GizmoAxis, String> {
        let axis = self.hit_test_pixel(
            camera,
            &host.unified().scene,
            Some(entity_id),
            pixel,
            viewport_size,
        );
        if axis == GizmoAxis::None {
            return Ok(GizmoAxis::None);
        }
        self.begin_drag_on_axis(host, camera, entity_id, axis, pixel, viewport_size)
    }

    /// Begin a gizmo drag on an explicit [`GizmoAxis`] (also used by deterministic drag tests).
    pub fn begin_drag_on_axis(
        &mut self,
        host: &mut HostCore,
        camera: &Camera,
        entity_id: EntityId,
        axis: GizmoAxis,
        pixel: [f32; 2],
        viewport_size: (u32, u32),
    ) -> Result<GizmoAxis, String> {
        if axis == GizmoAxis::None {
            return Ok(GizmoAxis::None);
        }
        if self.dragging || self.active_tx.is_some() {
            if let Some(prev_tx) = self.active_tx.take() {
                let _ = host.rollback_tx(prev_tx);
            }
            self.clear_drag_fields();
        }
        let start_transform = host
            .unified()
            .scene
            .get(entity_id)
            .map(|e| e.transform)
            .ok_or_else(|| format!("entity {} not found for gizmo drag", entity_id.0))?;

        let label = format!("gizmo_{:?}_{:?}", self.mode, axis);
        let tx = host.begin_tx(&label)?;

        self.active_tx = Some(tx);
        self.dragging = true;
        self.active_axis = axis;
        self.drag_entity = Some(entity_id);
        self.drag_start_transform = Some(start_transform);
        self.drag_start_pixel = pixel;
        self.drag_start_ray =
            camera_ray_from_pixel(camera, pixel[0], pixel[1], viewport_size.0, viewport_size.1);
        Ok(axis)
    }

    pub fn update_drag(
        &mut self,
        host: &mut HostCore,
        camera: &Camera,
        pixel_x: f32,
        pixel_y: f32,
        width: u32,
        height: u32,
    ) -> Result<bool, String> {
        if !self.dragging {
            return Ok(false);
        }
        let (Some(entity_id), Some(start)) = (self.drag_entity, self.drag_start_transform) else {
            return Ok(false);
        };

        let (ray_o, ray_d) = camera_ray_from_pixel(camera, pixel_x, pixel_y, width, height);
        let origin = Vec3::from_array(start.translation);
        let cam_dist = (Vec3::from_array(camera.eye) - origin).length().max(1.0);
        let dx = pixel_x - self.drag_start_pixel[0];
        let dy = pixel_y - self.drag_start_pixel[1];

        let mut next = start;
        match self.mode {
            GizmoMode::Translate => {
                let start_pt = closest_point_on_plane_from_cam(
                    Vec3::from_array(self.drag_start_ray.0),
                    Vec3::from_array(self.drag_start_ray.1),
                    origin,
                    Vec3::from_array(camera.eye),
                    self.active_axis,
                );
                let cur_pt = closest_point_on_plane_from_cam(
                    Vec3::from_array(ray_o),
                    Vec3::from_array(ray_d),
                    origin,
                    Vec3::from_array(camera.eye),
                    self.active_axis,
                );
                let raw_delta = match (start_pt, cur_pt) {
                    (Some(a), Some(b)) => b - a,
                    _ => Vec3::new(dx * cam_dist * 0.002, -dy * cam_dist * 0.002, 0.0),
                };
                let masked = mask_delta_to_axis(raw_delta, self.active_axis);
                let snap = self.active_snap_increment();
                next.translation = [
                    snap_value(start.translation[0] + masked.x, snap),
                    snap_value(start.translation[1] + masked.y, snap),
                    snap_value(start.translation[2] + masked.z, snap),
                ];
            }
            GizmoMode::Rotate => {
                let raw_deg = (dx - dy) * 0.5;
                let snapped_deg = snap_value(raw_deg, self.active_snap_increment());
                let rad = snapped_deg.to_radians();
                let axis_vec = match self.active_axis {
                    GizmoAxis::X => Vec3::X,
                    GizmoAxis::Y => Vec3::Y,
                    GizmoAxis::Z => Vec3::Z,
                    _ => Vec3::Y,
                };
                let delta_q = Quat::from_axis_angle(axis_vec, rad);
                let raw_q = Quat::from_array(start.rotation);
                let base_q = if raw_q.is_finite() && raw_q.length_squared() > 1e-12 {
                    raw_q.normalize()
                } else {
                    Quat::IDENTITY
                };
                let combined = delta_q * base_q;
                next.rotation = if combined.is_finite() && combined.length_squared() > 1e-12 {
                    combined.normalize().to_array()
                } else {
                    Quat::IDENTITY.to_array()
                };
            }
            GizmoMode::Scale => {
                let raw_factor = 1.0 + (dx - dy) * 0.006;
                let snapped_factor = snap_value(raw_factor, self.active_snap_increment()).max(0.05);
                let mut s = start.scale;
                match self.active_axis {
                    GizmoAxis::X => s[0] = (start.scale[0] * snapped_factor).max(0.02),
                    GizmoAxis::Y => s[1] = (start.scale[1] * snapped_factor).max(0.02),
                    GizmoAxis::Z => s[2] = (start.scale[2] * snapped_factor).max(0.02),
                    GizmoAxis::XY => {
                        s[0] = (start.scale[0] * snapped_factor).max(0.02);
                        s[1] = (start.scale[1] * snapped_factor).max(0.02);
                    }
                    GizmoAxis::XZ => {
                        s[0] = (start.scale[0] * snapped_factor).max(0.02);
                        s[2] = (start.scale[2] * snapped_factor).max(0.02);
                    }
                    GizmoAxis::YZ => {
                        s[1] = (start.scale[1] * snapped_factor).max(0.02);
                        s[2] = (start.scale[2] * snapped_factor).max(0.02);
                    }
                    _ => {
                        s[0] = (start.scale[0] * snapped_factor).max(0.02);
                        s[1] = (start.scale[1] * snapped_factor).max(0.02);
                        s[2] = (start.scale[2] * snapped_factor).max(0.02);
                    }
                }
                next.scale = s;
            }
        }

        if let Some(ent) = host.unified_mut().scene.get_mut(entity_id) {
            ent.transform = next;
        }
        host.unified_mut().scene.propagate_transforms();
        Ok(true)
    }

    pub fn end_drag(&mut self, host: &mut HostCore) -> Result<bool, String> {
        if !self.dragging && self.active_tx.is_none() {
            return Ok(false);
        }
        let tx = self.active_tx.take();
        self.clear_drag_fields();
        if let Some(tx_id) = tx {
            host.commit_tx(tx_id)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn cancel_drag_esc(&mut self, host: &mut HostCore) -> Result<bool, String> {
        if !self.dragging && self.active_tx.is_none() {
            return Ok(false);
        }
        let tx = self.active_tx.take();
        self.clear_drag_fields();
        if let Some(tx_id) = tx {
            host.rollback_tx(tx_id)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn clear_drag_fields(&mut self) {
        self.dragging = false;
        self.active_axis = GizmoAxis::None;
        self.drag_entity = None;
        self.drag_start_transform = None;
    }
}

fn mask_delta_to_axis(d: Vec3, axis: GizmoAxis) -> Vec3 {
    match axis {
        GizmoAxis::X => Vec3::new(d.x, 0.0, 0.0),
        GizmoAxis::Y => Vec3::new(0.0, d.y, 0.0),
        GizmoAxis::Z => Vec3::new(0.0, 0.0, d.z),
        GizmoAxis::XY => Vec3::new(d.x, d.y, 0.0),
        GizmoAxis::XZ => Vec3::new(d.x, 0.0, d.z),
        GizmoAxis::YZ => Vec3::new(0.0, d.y, d.z),
        GizmoAxis::XYZ => d,
        GizmoAxis::None => Vec3::ZERO,
    }
}

fn closest_point_on_plane_from_cam(
    ray_o: Vec3,
    ray_d: Vec3,
    origin: Vec3,
    camera_eye: Vec3,
    axis: GizmoAxis,
) -> Option<Vec3> {
    let view_n = (camera_eye - origin).normalize_or_zero();
    let plane_n = match axis {
        GizmoAxis::XY => Vec3::Z,
        GizmoAxis::XZ => Vec3::Y,
        GizmoAxis::YZ => Vec3::X,
        GizmoAxis::X => {
            let perp = view_n - Vec3::X * view_n.dot(Vec3::X);
            if perp.length_squared() > 1e-4 {
                perp.normalize()
            } else {
                Vec3::Z
            }
        }
        GizmoAxis::Y => {
            let perp = view_n - Vec3::Y * view_n.dot(Vec3::Y);
            if perp.length_squared() > 1e-4 {
                perp.normalize()
            } else {
                Vec3::Z
            }
        }
        GizmoAxis::Z => {
            let perp = view_n - Vec3::Z * view_n.dot(Vec3::Z);
            if perp.length_squared() > 1e-4 {
                perp.normalize()
            } else {
                Vec3::Y
            }
        }
        GizmoAxis::XYZ => view_n,
        GizmoAxis::None => return None,
    };
    let denom = ray_d.dot(plane_n);
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = (origin - ray_o).dot(plane_n) / denom;
    if t <= 0.0 {
        return None;
    }
    Some(ray_o + ray_d * t)
}
