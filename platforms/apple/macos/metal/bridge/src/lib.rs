use aether_host::orb_rush::OrbRushScene;
use serde_json::json;
use std::ffi::{c_char, CString};
use std::ptr;

const MOVEMENT_KEYS: [&str; 4] = ["KeyW", "KeyA", "KeyS", "KeyD"];

pub struct AetherOrbRush {
    scene: OrbRushScene,
    entities: Vec<(i32, CString)>,
    held: u8,
    distance: f32,
    won: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AetherOrbRushEntity {
    id: i32,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    scale: f32,
}

#[repr(C)]
#[derive(Default)]
pub struct AetherOrbRushFrame {
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    distance: f32,
    player_id: i32,
    goal_id: i32,
    won: bool,
}

impl AetherOrbRush {
    fn load() -> Result<Self, String> {
        let scene = OrbRushScene::load()?;
        let entities = scene
            .runtime()
            .world
            .values()
            .map(|entity| {
                CString::new(entity.name.as_str())
                    .map(|name| (entity.id, name))
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<_, _>>()?;
        let mut session = Self {
            scene,
            entities,
            held: 0,
            distance: 0.0,
            won: false,
        };
        session.check_goal()?;
        Ok(session)
    }

    fn check_goal(&mut self) -> Result<(), String> {
        let goal = self.scene.runtime_mut().call("check_goal", json!({}))?;
        self.distance = goal["dist"].as_f64().ok_or("Goal distance is missing")? as f32;
        self.won = goal["won"].as_bool().ok_or("Goal result is missing")?;
        Ok(())
    }

    fn tick(&mut self, input: u8, seconds: f32, look_x: f32, look_y: f32) -> Result<(), String> {
        let input = if self.won { 0 } else { input };
        let runtime = self.scene.runtime_mut();
        for (index, key) in MOVEMENT_KEYS.iter().enumerate() {
            let bit = 1 << index;
            if (self.held ^ input) & bit != 0 {
                runtime.call("inject_key", json!({ "code": key, "down": input & bit != 0 }))?;
            }
        }
        self.held = input;
        if !self.won {
            if look_x != 0.0 || look_y != 0.0 {
                runtime.call("inject_look", json!({ "dx": look_x, "dy": look_y }))?;
            }
            if seconds > 0.0 {
                runtime.call("sim_step", json!({ "seconds": seconds }))?;
                self.check_goal()?;
            }
        }
        Ok(())
    }

    fn snapshot(
        &self,
        frame: &mut AetherOrbRushFrame,
        entities: &mut [AetherOrbRushEntity],
    ) -> Result<(), String> {
        let world = &self.scene.runtime().world;
        let camera = world.camera;
        *frame = AetherOrbRushFrame {
            x: camera.x,
            y: camera.y,
            z: camera.z,
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: self.distance,
            player_id: self.scene.player_id() as i32,
            goal_id: self.scene.goal_id() as i32,
            won: self.won,
        };
        for ((id, _), output) in self.entities.iter().zip(entities) {
            let entity = world.get(*id).ok_or("Orb Rush entity disappeared")?;
            *output = AetherOrbRushEntity {
                id: *id,
                x: entity.x,
                y: entity.y,
                z: entity.z,
                yaw: entity.yaw,
                scale: entity.scale,
            };
        }
        Ok(())
    }
}

#[no_mangle]
pub extern "C" fn aether_orb_rush_create() -> *mut AetherOrbRush {
    match AetherOrbRush::load() {
        Ok(session) => Box::into_raw(Box::new(session)),
        Err(error) => {
            eprintln!("Could not initialize Orb Rush: {error}");
            ptr::null_mut()
        }
    }
}

#[no_mangle]
/// # Safety
/// A non-null session must be live and returned by this library.
pub unsafe extern "C" fn aether_orb_rush_destroy(session: *mut AetherOrbRush) {
    if !session.is_null() {
        drop(Box::from_raw(session));
    }
}

#[no_mangle]
/// # Safety
/// A non-null session must be live and returned by this library.
pub unsafe extern "C" fn aether_orb_rush_entity_count(session: *const AetherOrbRush) -> usize {
    session.as_ref().map_or(0, |session| session.entities.len())
}

#[no_mangle]
/// # Safety
/// A non-null session must be live. The result is borrowed until session destruction.
pub unsafe extern "C" fn aether_orb_rush_entity_name(
    session: *const AetherOrbRush,
    index: usize,
) -> *const c_char {
    session
        .as_ref()
        .and_then(|session| session.entities.get(index))
        .map_or(ptr::null(), |(_, name)| name.as_ptr())
}

#[no_mangle]
/// # Safety
/// Non-null arguments must be valid, disjoint session and output pointers. The entity
/// output must have room for at least capacity entries. Use the session on one thread.
pub unsafe extern "C" fn aether_orb_rush_step(
    session: *mut AetherOrbRush,
    down: u8,
    seconds: f32,
    look_x: f32,
    look_y: f32,
    frame: *mut AetherOrbRushFrame,
    entities: *mut AetherOrbRushEntity,
    capacity: usize,
) -> bool {
    let (Some(session), Some(frame)) = (session.as_mut(), frame.as_mut()) else {
        return false;
    };
    if entities.is_null()
        || capacity < session.entities.len()
        || !(0.0..=2.0).contains(&seconds)
        || !look_x.is_finite()
        || !look_y.is_finite()
    {
        return false;
    }
    let entities = std::slice::from_raw_parts_mut(entities, session.entities.len());
    match session
        .tick(down, seconds, look_x, look_y)
        .and_then(|()| session.snapshot(frame, entities))
    {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Orb Rush runtime error: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_drives_the_shared_runtime_and_preserves_entity_ids() {
        let session = aether_orb_rush_create();
        assert!(!session.is_null());
        let count = unsafe { aether_orb_rush_entity_count(session) };
        let mut frame = AetherOrbRushFrame::default();
        let mut entities = vec![AetherOrbRushEntity::default(); count];
        let mut step = |keys, dt, length| unsafe {
            aether_orb_rush_step(session, keys, dt, 0.0, 0.0, &mut frame, entities.as_mut_ptr(), length)
                .then(|| {
                    let ids = entities.iter().map(|entity| entity.id).collect::<Vec<_>>();
                    (frame.won, frame.distance, ids)
                })
        };
        assert!(step(0, 0.0, count - 1).is_none());
        let initial = step(0, 0.0, count).unwrap();
        assert!(!initial.0 && initial.1 > 17.0);
        let result = (0..40).find_map(|_| {
            let state = step(1, 0.1, count).unwrap();
            assert_eq!(state.2, initial.2);
            state.0.then_some(state)
        });
        assert!(result.is_some_and(|state| state.1 <= 2.5));
        unsafe { aether_orb_rush_destroy(session) };
    }
}
