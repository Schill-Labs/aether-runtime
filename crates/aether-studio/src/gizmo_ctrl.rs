use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::{SnapSettings, Space, TransformOp};
use aether_host::HostCore;
use aether_render::gizmo::{camera_ray_from_pixel, ray_hit_axis};
use aether_render::{Camera, GizmoAxis, GizmoDrawState, GizmoMode, Renderer};
use glam::{Mat4, Quat, Vec3};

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
    /// Whether the axes follow the world or the primary selection.
    pub space: Space,
    /// World position and orientation of the gizmo when the drag began.
    drag_frame: Option<(Vec3, Quat)>,
    drag_start_pixel: [f32; 2],
    drag_start_ray: ([f32; 3], [f32; 3]),
    /// The editor snap settings as of the last drag; a difference means a command changed them.
    seen_snap: SnapSettings,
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
            space: Space::World,
            drag_frame: None,
            drag_start_pixel: [0.0, 0.0],
            drag_start_ray: ([0.0; 3], [0.0, 0.0, -1.0]),
            seen_snap: SnapSettings::default(),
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

    /// Orientation of the gizmo's axes on an object.
    fn axes(&self, world_matrix: [[f32; 4]; 4]) -> Quat {
        if self.space == Space::World {
            return Quat::IDENTITY;
        }
        let (_, rotation, _) = Mat4::from_cols_array_2d(&world_matrix).to_scale_rotation_translation();
        if rotation.is_finite() && rotation.length_squared() > 1e-12 {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        }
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
        let safe_rot = self.axes(ent.world_matrix).to_array();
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
        if self.dragging {
            self.cancel_drag_esc(host)?;
        }
        let set = host.unified().editor.snap;
        if set != self.seen_snap {
            self.snap_enabled = set.enabled;
            self.translate_snap = set.translate_m;
            self.rotate_snap_deg = set.rotate_deg;
            self.scale_snap = set.scale;
        }
        let snapping = SnapSettings {
            enabled: self.snap_enabled,
            translate_m: self.translate_snap,
            rotate_deg: self.rotate_snap_deg,
            scale: self.scale_snap,
        };
        let label = format!("gizmo {:?} {:?}", self.mode, axis);
        let bridge = host.unified_mut();
        let world = bridge
            .scene
            .get(entity_id)
            .map(|e| e.world_matrix)
            .ok_or_else(|| format!("entity {} not found for gizmo drag", entity_id.0))?;
        // The dragged object is the primary selection; the rest of the selection comes along.
        let mut ids = std::mem::take(&mut bridge.editor.selection);
        if ids.contains(&entity_id) {
            ids.retain(|&id| id != entity_id);
        } else {
            ids.clear();
        }
        ids.push(entity_id);
        bridge.editor.selection = ids.clone();
        bridge.editor.snap = snapping;
        self.seen_snap = snapping;
        bridge.editor.begin_drag(&bridge.scene, &ids, &label)?;

        self.dragging = true;
        self.active_axis = axis;
        self.drag_frame = Some((
            Vec3::new(world[3][0], world[3][1], world[3][2]),
            self.axes(world),
        ));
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
        let Some((origin, axes)) = self.drag_frame.filter(|_| self.dragging) else {
            return Ok(false);
        };
        let dx = pixel_x - self.drag_start_pixel[0];
        let dy = pixel_y - self.drag_start_pixel[1];
        let axis_vector = |axis: GizmoAxis| match axis {
            GizmoAxis::X => Vec3::X,
            GizmoAxis::Z => Vec3::Z,
            _ => Vec3::Y,
        };
        let op = match self.mode {
            GizmoMode::Translate => {
                // Solve in the gizmo's own frame so the axis masks follow it.
                let into = axes.inverse();
                let local = |p: Vec3| origin + into * (p - origin);
                let eye = local(Vec3::from_array(camera.eye));
                let (ray_o, ray_d) =
                    camera_ray_from_pixel(camera, pixel_x, pixel_y, width, height);
                let hit = |o: [f32; 3], d: [f32; 3]| {
                    closest_point_on_plane_from_cam(
                        local(Vec3::from_array(o)),
                        into * Vec3::from_array(d),
                        origin,
                        eye,
                        self.active_axis,
                    )
                };
                let raw = match (
                    hit(self.drag_start_ray.0, self.drag_start_ray.1),
                    hit(ray_o, ray_d),
                ) {
                    (Some(a), Some(b)) => b - a,
                    _ => {
                        let reach = (Vec3::from_array(camera.eye) - origin).length().max(1.0);
                        Vec3::new(dx * reach * 0.002, -dy * reach * 0.002, 0.0)
                    }
                };
                TransformOp::Translate(mask_delta_to_axis(raw, self.active_axis))
            }
            GizmoMode::Rotate => TransformOp::Rotate {
                axis: axis_vector(self.active_axis),
                degrees: (dx - dy) * 0.5,
            },
            GizmoMode::Scale => {
                let factor = (1.0 + (dx - dy) * 0.006).max(0.05);
                let mask = match self.active_axis {
                    GizmoAxis::X => [true, false, false],
                    GizmoAxis::Y => [false, true, false],
                    GizmoAxis::Z => [false, false, true],
                    GizmoAxis::XY => [true, true, false],
                    GizmoAxis::XZ => [true, false, true],
                    GizmoAxis::YZ => [false, true, true],
                    _ => [true; 3],
                };
                TransformOp::Scale(Vec3::from_array(mask.map(|on| if on { factor } else { 1.0 })))
            }
        };
        let bridge = host.unified_mut();
        bridge.editor.update_drag(&mut bridge.scene, op, self.space)?;
        Ok(true)
    }

    pub fn end_drag(&mut self, host: &mut HostCore) -> Result<bool, String> {
        if !self.dragging {
            return Ok(false);
        }
        self.clear_drag_fields();
        let bridge = host.unified_mut();
        Ok(bridge.editor.end_drag(&mut bridge.scene))
    }

    pub fn cancel_drag_esc(&mut self, host: &mut HostCore) -> Result<bool, String> {
        if !self.dragging {
            return Ok(false);
        }
        self.clear_drag_fields();
        let bridge = host.unified_mut();
        Ok(bridge.editor.cancel_drag(&mut bridge.scene))
    }

    fn clear_drag_fields(&mut self) {
        self.dragging = false;
        self.active_axis = GizmoAxis::None;
        self.drag_frame = None;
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
