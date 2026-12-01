use aether_host::orb_rush::OrbRushScene;
use aether_render::{reflection_scene, Camera, TemporalInstance};
use serde_json::{json, Value};
use std::borrow::Cow;

pub const MOVEMENT_KEYS: [&str; 4] = ["KeyW", "KeyA", "KeyS", "KeyD"];

pub enum Scene {
    Reflection(Vec<TemporalInstance>),
    OrbRush(Box<OrbRush>),
}

pub struct OrbRush {
    scene: OrbRushScene,
    held: u8,
    goal: Value,
}

impl Scene {
    pub fn load(orb_rush: bool) -> Result<Self, String> {
        if orb_rush {
            let mut scene = OrbRushScene::load()?;
            let goal = scene.runtime_mut().call("check_goal", json!({}))?;
            Ok(Self::OrbRush(Box::new(OrbRush {
                scene,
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
        }
    }

    pub fn instances(&self) -> Cow<'_, [TemporalInstance]> {
        match self {
            Self::Reflection(instances) => Cow::Borrowed(instances),
            Self::OrbRush(state) => Cow::Owned(state.scene.temporal_instances()),
        }
    }

    pub fn goal(&self) -> Option<&Value> {
        match self {
            Self::Reflection(_) => None,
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
                }
            }
        }
        Ok(())
    }
}
