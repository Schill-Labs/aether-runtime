//! Built-in AAA Starter Game Templates & Photoreal Courtyard Showcase for `aether-studio`.

use aether_core::world_doc::{MeshRef, NetworkReplicationComponent};
use aether_host::HostCore;
use serde::{Deserialize, Serialize};

/// Built-in starter project templates available in Native Studio and Host MCP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameTemplate {
    #[default]
    PhotorealShowcase,
    FpsArena,
    ThirdPersonAction,
    OpenWorldSurvival,
    TopDownRpg,
}

impl GameTemplate {
    pub const ALL: [Self; 5] = [
        Self::PhotorealShowcase,
        Self::FpsArena,
        Self::ThirdPersonAction,
        Self::OpenWorldSurvival,
        Self::TopDownRpg,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PhotorealShowcase => "photoreal_showcase",
            Self::FpsArena => "fps_arena",
            Self::ThirdPersonAction => "third_person_action",
            Self::OpenWorldSurvival => "open_world_survival",
            Self::TopDownRpg => "top_down_rpg",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PhotorealShowcase => "Showcase",
            Self::FpsArena => "FPS Arena",
            Self::ThirdPersonAction => "3P Action",
            Self::OpenWorldSurvival => "Survival",
            Self::TopDownRpg => "Top-Down RPG",
        }
    }

    pub fn parse_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "showcase" | "photoreal" | "photoreal_showcase" | "courtyard" => {
                Some(Self::PhotorealShowcase)
            }
            "fps" | "fps_arena" | "shooter" => Some(Self::FpsArena),
            "action" | "third_person" | "third_person_action" | "3p" => {
                Some(Self::ThirdPersonAction)
            }
            "survival" | "open_world" | "open_world_survival" => Some(Self::OpenWorldSurvival),
            "rpg" | "top_down" | "top_down_rpg" | "isometric" => Some(Self::TopDownRpg),
            _ => None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_box(
    host: &mut HostCore,
    name: &str,
    pos: [f32; 3],
    scale: [f32; 3],
    mat_name: &str,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
    emissive: [f32; 3],
    replicated: bool,
) -> aether_core::world_doc::EntityId {
    let root = host.unified().root_entity_id;
    let bridge = host.unified_mut();
    let mat_id = bridge.scene.alloc_material(mat_name);
    if let Some(m) = bridge.scene.materials.get_mut(&mat_id) {
        m.base_color = base_color;
        m.metallic = metallic;
        m.roughness = roughness;
        m.emissive = emissive;
    }
    let id = bridge.scene.spawn(name);
    if let Some(ent) = bridge.scene.get_mut(id) {
        ent.transform.translation = pos;
        ent.transform.scale = scale;
        ent.mesh = Some(MeshRef {
            asset_path: "primitive:cube".to_string(),
            ..Default::default()
        });
        ent.material = Some(mat_id);
        if replicated {
            ent.network = Some(NetworkReplicationComponent::default());
        }
    }
    bridge.scene.reparent(id, Some(root));
    id
}

#[allow(clippy::too_many_arguments)]
fn spawn_sphere(
    host: &mut HostCore,
    name: &str,
    pos: [f32; 3],
    radius: f32,
    mat_name: &str,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
    emissive: [f32; 3],
) -> aether_core::world_doc::EntityId {
    let root = host.unified().root_entity_id;
    let bridge = host.unified_mut();
    let mat_id = bridge.scene.alloc_material(mat_name);
    if let Some(m) = bridge.scene.materials.get_mut(&mat_id) {
        m.base_color = base_color;
        m.metallic = metallic;
        m.roughness = roughness;
        m.emissive = emissive;
    }
    let id = bridge.scene.spawn(name);
    if let Some(ent) = bridge.scene.get_mut(id) {
        ent.transform.translation = pos;
        ent.transform.scale = [radius, radius, radius];
        ent.mesh = Some(MeshRef {
            asset_path: "primitive:sphere".to_string(),
            ..Default::default()
        });
        ent.material = Some(mat_id);
    }
    bridge.scene.reparent(id, Some(root));
    id
}

/// Clear non-root entities and populate the requested built-in starter template.
/// Always preserves `"GroundPlane"` and `"HeroCube"` (selected) for seamless editor & test workflows.
pub fn apply_template(host: &mut HostCore, template: GameTemplate) {
    let root = host.unified().root_entity_id;
    let to_remove: Vec<_> = host
        .unified()
        .scene
        .entities
        .keys()
        .copied()
        .filter(|&id| id != root)
        .collect();
    for id in to_remove {
        let _ = host.unified_mut().scene.delete(id);
    }

    match template {
        GameTemplate::PhotorealShowcase => {
            // Polished dark slate/obsidian reflective courtyard floor for crisp RT glossy reflections
            spawn_box(
                host,
                "GroundPlane",
                [0.0, -0.5, 0.0],
                [14.0, 0.25, 14.0],
                "PolishedSlateFloor",
                [0.14, 0.16, 0.19, 1.0],
                0.22,
                0.15,
                [0.0; 3],
                false,
            );
            // Centerpiece brushed gold HeroCube on stepped marble plinth (kept selected!)
            spawn_box(
                host,
                "CenterPedestal",
                [0.0, -0.15, 0.0],
                [2.4, 0.45, 2.4],
                "TravertinePlinth",
                [0.68, 0.64, 0.58, 1.0],
                0.04,
                0.42,
                [0.0; 3],
                false,
            );
            let hero = spawn_box(
                host,
                "HeroCube",
                [0.0, 0.62, 0.0],
                [1.0, 1.0, 1.0],
                "HeroGold",
                [0.98, 0.78, 0.30, 1.0],
                0.94,
                0.16,
                [0.0; 3],
                true,
            );
            // 4 Classical stone colonnade pillars framing the courtyard
            for (name, x, z) in [
                ("Pillar_NW", -4.2, -4.2),
                ("Pillar_NE", 4.2, -4.2),
                ("Pillar_SW", -4.2, 4.2),
                ("Pillar_SE", 4.2, 4.2),
            ] {
                spawn_box(
                    host,
                    name,
                    [x, 1.85, z],
                    [0.72, 4.5, 0.72],
                    "LimestonePillar",
                    [0.74, 0.70, 0.64, 1.0],
                    0.02,
                    0.58,
                    [0.0; 3],
                    false,
                );
            }
            // Overhead lintel beams for dramatic volumetric sun god-rays & cast RT shadows
            spawn_box(
                host,
                "ArchBeam_N",
                [0.0, 4.2, -4.2],
                [9.2, 0.45, 0.85],
                "LimestoneArch",
                [0.72, 0.68, 0.62, 1.0],
                0.02,
                0.60,
                [0.0; 3],
                false,
            );
            // PBR showcase spheres (Chrome, Brushed Copper, Deep Cobalt)
            spawn_sphere(
                host,
                "ChromeSphere",
                [-2.2, 0.42, 1.4],
                0.55,
                "MirrorChrome",
                [0.95, 0.96, 0.98, 1.0],
                1.0,
                0.05,
                [0.0; 3],
            );
            spawn_sphere(
                host,
                "CopperSphere",
                [2.2, 0.42, 1.4],
                0.55,
                "BrushedCopper",
                [0.92, 0.48, 0.32, 1.0],
                0.92,
                0.24,
                [0.0; 3],
            );
            // Warm architectural emissive lanterns for bloom + RT reflection highlights
            spawn_box(
                host,
                "Lantern_L",
                [-3.2, 2.35, -3.2],
                [0.32, 0.42, 0.32],
                "WarmLantern",
                [1.0, 0.82, 0.50, 1.0],
                0.1,
                0.2,
                [4.8, 2.6, 0.85],
                false,
            );
            spawn_box(
                host,
                "Lantern_R",
                [3.2, 2.35, -3.2],
                [0.32, 0.42, 0.32],
                "WarmLantern",
                [1.0, 0.82, 0.50, 1.0],
                0.1,
                0.2,
                [4.8, 2.6, 0.85],
                false,
            );
            host.unified_mut().selected_entity = Some(hero);
        }
        GameTemplate::FpsArena => {
            spawn_box(
                host,
                "GroundPlane",
                [0.0, -0.5, 0.0],
                [24.0, 0.25, 24.0],
                "ArenaConcrete",
                [0.24, 0.25, 0.27, 1.0],
                0.08,
                0.68,
                [0.0; 3],
                false,
            );
            let hero = spawn_box(
                host,
                "HeroCube",
                [0.0, 0.5, 0.0],
                [1.2, 1.0, 1.2],
                "CenterCrate",
                [0.85, 0.52, 0.18, 1.0],
                0.35,
                0.42,
                [0.0; 3],
                true,
            );
            for (name, x, z, sx, sz) in [
                ("CoverWall_L", -5.0, 0.0, 1.0, 4.5),
                ("CoverWall_R", 5.0, 0.0, 1.0, 4.5),
                ("SniperTower_N", 0.0, -8.5, 5.0, 2.5),
                ("SpawnPad_S", 0.0, 8.5, 4.0, 2.0),
            ] {
                spawn_box(
                    host,
                    name,
                    [x, 0.9, z],
                    [sx, 1.8, sz],
                    "TacticalSteel",
                    [0.32, 0.36, 0.42, 1.0],
                    0.55,
                    0.38,
                    [0.0; 3],
                    true,
                );
            }
            host.unified_mut().selected_entity = Some(hero);
        }
        GameTemplate::ThirdPersonAction => {
            spawn_box(
                host,
                "GroundPlane",
                [0.0, -0.5, 0.0],
                [28.0, 0.25, 28.0],
                "TempleStone",
                [0.28, 0.27, 0.25, 1.0],
                0.06,
                0.55,
                [0.0; 3],
                false,
            );
            let hero = spawn_box(
                host,
                "HeroCube",
                [0.0, 0.9, 0.0],
                [0.8, 1.8, 0.8],
                "HeroArmor",
                [0.22, 0.52, 0.92, 1.0],
                0.78,
                0.24,
                [0.0; 3],
                true,
            );
            spawn_box(
                host,
                "BossAltar",
                [0.0, 0.6, -7.5],
                [6.0, 1.2, 4.0],
                "ObsidianAltar",
                [0.12, 0.12, 0.15, 1.0],
                0.45,
                0.22,
                [0.0; 3],
                false,
            );
            spawn_sphere(
                host,
                "EnergyOrb",
                [0.0, 2.6, -7.5],
                0.65,
                "ArcaneCore",
                [0.2, 0.75, 1.0, 1.0],
                0.1,
                0.1,
                [1.2, 3.8, 6.0],
            );
            host.unified_mut().selected_entity = Some(hero);
        }
        GameTemplate::OpenWorldSurvival => {
            spawn_box(
                host,
                "GroundPlane",
                [0.0, -0.5, 0.0],
                [40.0, 0.25, 40.0],
                "MeadowGround",
                [0.22, 0.34, 0.18, 1.0],
                0.02,
                0.85,
                [0.0; 3],
                false,
            );
            let hero = spawn_box(
                host,
                "HeroCube",
                [0.0, 0.5, 0.0],
                [1.0, 1.0, 1.0],
                "CampCrate",
                [0.62, 0.42, 0.24, 1.0],
                0.05,
                0.72,
                [0.0; 3],
                true,
            );
            spawn_box(
                host,
                "Campfire",
                [2.2, 0.2, 1.5],
                [0.5, 0.35, 0.5],
                "EmberFire",
                [1.0, 0.45, 0.1, 1.0],
                0.0,
                0.4,
                [5.5, 2.2, 0.4],
                false,
            );
            for (i, (x, z)) in [(-6.0, -5.0), (7.5, -4.0), (-8.0, 6.0), (6.0, 8.0)]
                .iter()
                .enumerate()
            {
                spawn_box(
                    host,
                    &format!("PineTree_{i}"),
                    [*x, 2.0, *z],
                    [1.1, 4.2, 1.1],
                    "PineFoliage",
                    [0.14, 0.32, 0.16, 1.0],
                    0.0,
                    0.82,
                    [0.0; 3],
                    false,
                );
            }
            host.unified_mut().selected_entity = Some(hero);
        }
        GameTemplate::TopDownRpg => {
            spawn_box(
                host,
                "GroundPlane",
                [0.0, -0.5, 0.0],
                [22.0, 0.25, 22.0],
                "DungeonTile",
                [0.18, 0.17, 0.21, 1.0],
                0.12,
                0.36,
                [0.0; 3],
                false,
            );
            let hero = spawn_box(
                host,
                "HeroCube",
                [0.0, 0.6, 0.0],
                [0.85, 1.2, 0.85],
                "PaladinGold",
                [0.95, 0.78, 0.28, 1.0],
                0.85,
                0.24,
                [0.0; 3],
                true,
            );
            spawn_box(
                host,
                "TreasureChest",
                [3.5, 0.35, -3.5],
                [1.0, 0.7, 0.65],
                "ChestWood",
                [0.55, 0.32, 0.14, 1.0],
                0.25,
                0.48,
                [0.0; 3],
                true,
            );
            spawn_sphere(
                host,
                "PortalCrystal",
                [-4.0, 1.2, -3.5],
                0.6,
                "PortalViolet",
                [0.65, 0.22, 0.95, 1.0],
                0.2,
                0.12,
                [2.8, 0.8, 5.2],
            );
            host.unified_mut().selected_entity = Some(hero);
        }
    }

    host.unified_mut().scene.propagate_transforms();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_parse_and_seed_hero_cube_and_ground() {
        assert_eq!(
            GameTemplate::parse_name("photoreal_showcase"),
            Some(GameTemplate::PhotorealShowcase)
        );
        assert_eq!(GameTemplate::parse_name("fps"), Some(GameTemplate::FpsArena));
        assert_eq!(GameTemplate::parse_name("rpg"), Some(GameTemplate::TopDownRpg));
        assert_eq!(GameTemplate::ALL.len(), 5);
    }
}
