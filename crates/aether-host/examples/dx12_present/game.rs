use aether_host::{orb_rush::OrbRushScene, studio::StudioScene};
use aether_render::{
    reflection_scene, Camera, ClearColor, IndexedMesh, Light, MeshInstance, TemporalInstance,
    Vertex,
};
use serde_json::{json, Value};

pub const MOVEMENT_KEYS: [&str; 4] = ["KeyW", "KeyA", "KeyS", "KeyD"];

pub enum Scene {
    Reflection(Vec<TemporalInstance>),
    OrbRush(Box<OrbRush>),
    #[allow(dead_code)]
    Studio(Box<StudioScene>, [TemporalInstance; 2]),
}

pub struct OrbRush {
    scene: OrbRushScene,
    geometry: OrbRushGeometry,
    held: u8,
    goal: Value,
}

pub struct OrbRushGeometry {
    pub meshes: Vec<IndexedMesh>,
    pub clear: ClearColor,
    pub light: Light,
    sha256: String,
    triangles: usize,
    instances: Vec<TemporalInstance>,
}

impl OrbRushGeometry {
    fn load(scene: &OrbRushScene) -> Result<Self, String> {
        let mut pack: Value = serde_json::from_str(include_str!("orb-rush-meshes.json"))
            .map_err(|e| format!("Orb Rush geometry: {e}"))?;
        if pack["name"] != "agent_demo" || pack["localTransforms"] != true {
            return Err("Orb Rush geometry must be exported in object space".into());
        }
        let [r, g, b] = fields(pack["background"].take())?;
        let [red, green, blue, intensity] = fields(pack["sun"].take())?;
        let sha256 = serde_json::from_value(pack["sha256"].take()).map_err(|e| e.to_string())?;
        let mut geometry = Self {
            meshes: Vec::new(),
            clear: ClearColor {
                r: r.into(),
                g: g.into(),
                b: b.into(),
                a: 1.0,
            },
            light: Light {
                direction: [18.0, 28.0, 10.0],
                color: [red, green, blue],
                intensity,
            },
            sha256,
            triangles: 0,
            instances: Vec::new(),
        };
        let world = &scene.runtime().world;
        let objects = pack["objects"]
            .as_array_mut()
            .ok_or("Orb Rush geometry has no objects")?;
        for object in objects {
            let name = object["name"]
                .as_str()
                .ok_or("Orb Rush mesh has no entity name")?;
            let entity_id = if name == "ground" {
                0
            } else {
                world
                    .values()
                    .find(|entity| entity.name == name)
                    .ok_or_else(|| format!("Orb Rush geometry missing entity {name}"))?
                    .id as u64
            };
            let parts = object["meshes"]
                .as_array_mut()
                .ok_or("Orb Rush object has no mesh parts")?;
            for part in parts {
                let [r, g, b, roughness] = fields(part["color"].take())?;
                let [er, eg, eb, metallic] = fields(part["emission"].take())?;
                let vertices: Vec<f32> =
                    serde_json::from_value(part["vertices"].take()).map_err(|e| e.to_string())?;
                let indices: Vec<u32> =
                    serde_json::from_value(part["indices"].take()).map_err(|e| e.to_string())?;
                if !vertices.len().is_multiple_of(6) || vertices.iter().any(|v| !v.is_finite()) {
                    return Err(
                        "Orb Rush vertex data must contain finite position and normal triples"
                            .into(),
                    );
                }
                let vertices = vertices
                    .as_chunks::<6>()
                    .0
                    .iter()
                    .map(|v| Vertex {
                        position: [v[0], v[1], v[2]],
                        normal: [v[3], v[4], v[5]],
                    })
                    .collect();
                geometry.triangles += indices.len() / 3;
                geometry.instances.push(TemporalInstance {
                    id: (entity_id << 32) | geometry.meshes.len() as u64,
                    mesh: MeshInstance {
                        position: [0.0; 3],
                        scale: 1.0,
                        yaw: 0.0,
                        albedo: [r, g, b],
                        metallic,
                        roughness,
                    },
                });
                geometry.meshes.push(IndexedMesh {
                    vertices,
                    indices,
                    emission: [er, eg, eb],
                });
            }
        }
        geometry.update_poses(scene)?;
        Ok(geometry)
    }

    fn update_poses(&mut self, scene: &OrbRushScene) -> Result<(), String> {
        let world = &scene.runtime().world;
        for part in &mut self.instances {
            let id = (part.id >> 32) as i32;
            if id != 0 {
                let pose = world
                    .get(id)
                    .ok_or_else(|| format!("Orb Rush entity {id} disappeared"))?;
                part.mesh.position = [pose.x, pose.y, pose.z];
                part.mesh.yaw = pose.yaw;
                part.mesh.scale = pose.scale;
            }
        }
        Ok(())
    }
}

fn fields<const N: usize>(value: Value) -> Result<[f32; N], String> {
    let values: Vec<f32> = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let values: [f32; N] = values
        .try_into()
        .map_err(|_| format!("Orb Rush material requires {N} fields"))?;
    if values.iter().any(|v| !v.is_finite()) {
        return Err("Orb Rush material fields must be finite".into());
    }
    Ok(values)
}

impl Scene {
    pub fn load(orb_rush: bool) -> Result<Self, String> {
        if orb_rush {
            let mut scene = OrbRushScene::load()?;
            let goal = scene.runtime_mut().call("check_goal", json!({}))?;
            let geometry = OrbRushGeometry::load(&scene)?;
            Ok(Self::OrbRush(Box::new(OrbRush {
                scene,
                geometry,
                goal,
                held: 0,
            })))
        } else {
            Ok(Self::Reflection(
                reflection_scene()
                    .into_iter()
                    .enumerate()
                    .map(|(i, mesh)| TemporalInstance { id: i as u64, mesh })
                    .collect(),
            ))
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Reflection(_) => "reflection_scene",
            Self::OrbRush(_) => "agent_demo",
            Self::Studio(..) => "photoreal_studio",
        }
    }

    pub fn camera(&self) -> Camera {
        match self {
            Self::Reflection(_) => Camera {
                eye: [7.5, 4.2, 8.5],
                target: [0.0, 0.4, 0.0],
                ..Camera::default()
            },
            Self::OrbRush(state) => state.scene.camera(),
            Self::Studio(studio, _) => studio.camera,
        }
    }

    pub fn instances(&self) -> &[TemporalInstance] {
        match self {
            Self::Reflection(instances) => instances,
            Self::OrbRush(state) => &state.geometry.instances,
            Self::Studio(_, instances) => instances,
        }
    }

    pub fn geometry(&self) -> Option<&OrbRushGeometry> {
        match self {
            Self::Reflection(_) | Self::Studio(..) => None,
            Self::OrbRush(state) => Some(&state.geometry),
        }
    }

    pub fn geometry_receipt(&self) -> Option<Value> {
        if let Self::Studio(studio, _) = self {
            return Some(studio.geometry_receipt());
        }
        self.geometry().map(|geometry| {
            json!({
                "mesh_parts": geometry.meshes.len(), "triangles": geometry.triangles,
                "authored_scene_sha256": geometry.sha256,
            })
        })
    }

    pub fn goal(&self) -> Option<&Value> {
        match self {
            Self::Reflection(_) | Self::Studio(..) => None,
            Self::OrbRush(state) => Some(&state.goal),
        }
    }

    pub fn update(
        &mut self,
        index: u32,
        animate_fixture: bool,
        held: u8,
        seconds: f64,
    ) -> Result<(), String> {
        match self {
            Self::Studio(..) => {}
            Self::Reflection(instances) => {
                if animate_fixture {
                    if let Some(cube) = instances.first_mut() {
                        cube.mesh.yaw = (index % 360) as f32 * 0.01;
                    }
                }
            }
            Self::OrbRush(state) => {
                let won = state.goal["won"] == true;
                let held = if won { 0 } else { held };
                let runtime = state.scene.runtime_mut();
                for (index, code) in MOVEMENT_KEYS.iter().enumerate() {
                    let bit = 1 << index;
                    if (state.held ^ held) & bit != 0 {
                        runtime.call(
                            "inject_key",
                            json!({ "code": code, "down": held & bit != 0 }),
                        )?;
                    }
                }
                state.held = held;
                if !won {
                    runtime.call("sim_step", json!({ "seconds": seconds }))?;
                    state.goal = runtime.call("check_goal", json!({}))?;
                    state.geometry.update_poses(&state.scene)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_orb_rush_tracks_player_without_changing_part_ids() {
        let mut scene = Scene::load(true).unwrap();
        let geometry = scene.geometry().unwrap();
        assert_eq!(geometry.meshes.len(), 12);
        assert_eq!(geometry.triangles, 6060);
        assert!(geometry
            .meshes
            .iter()
            .all(|mesh| mesh.indices.len() % 3 == 0
                && mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < mesh.vertices.len())));
        let ids: Vec<_> = scene.instances().iter().map(|part| part.id).collect();
        let player = scene
            .instances()
            .iter()
            .position(|part| part.mesh.position == [0.0, 0.0, 10.0])
            .unwrap();
        scene.update(0, false, 1, 1.0 / 60.0).unwrap();
        assert!(scene.instances()[player].mesh.position[2] < 10.0);
        assert!(scene.instances().iter().map(|part| part.id).eq(ids));
    }
}
