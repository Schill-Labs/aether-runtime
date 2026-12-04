//! Built-in starter content vault: PBR/Substrate material presets, procedural
//! multi-part indexed triangle meshes, and playable genre scene templates.

use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// PBR / Substrate material preset bundled in the starter content vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultMaterialPreset {
    pub id: String,
    pub name: String,
    pub category: String,
    pub base_color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub clearcoat: f32,
    pub subsurface: f32,
    pub emissive: [f32; 3],
}

/// Returns all 12 built-in PBR/Substrate material presets.
pub fn builtin_material_presets() -> Vec<VaultMaterialPreset> {
    vec![
        VaultMaterialPreset {
            id: "brushed_steel".to_string(),
            name: "Brushed Steel".to_string(),
            category: "Metal".to_string(),
            base_color: [0.72, 0.75, 0.78],
            roughness: 0.32,
            metallic: 0.96,
            clearcoat: 0.05,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "polished_gold".to_string(),
            name: "Polished Gold".to_string(),
            category: "Metal".to_string(),
            base_color: [0.95, 0.77, 0.34],
            roughness: 0.14,
            metallic: 1.0,
            clearcoat: 0.1,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "red_car_paint".to_string(),
            name: "Red Car Paint".to_string(),
            category: "Coating".to_string(),
            base_color: [0.78, 0.06, 0.08],
            roughness: 0.18,
            metallic: 0.35,
            clearcoat: 0.95,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "aged_concrete".to_string(),
            name: "Aged Concrete".to_string(),
            category: "Stone".to_string(),
            base_color: [0.48, 0.47, 0.44],
            roughness: 0.86,
            metallic: 0.0,
            clearcoat: 0.0,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "oak_wood".to_string(),
            name: "Oak Wood".to_string(),
            category: "Wood".to_string(),
            base_color: [0.45, 0.29, 0.16],
            roughness: 0.64,
            metallic: 0.0,
            clearcoat: 0.12,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "terracotta_brick".to_string(),
            name: "Terracotta Brick".to_string(),
            category: "Masonry".to_string(),
            base_color: [0.62, 0.27, 0.18],
            roughness: 0.82,
            metallic: 0.0,
            clearcoat: 0.0,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "wet_asphalt".to_string(),
            name: "Wet Asphalt".to_string(),
            category: "Surface".to_string(),
            base_color: [0.14, 0.15, 0.16],
            roughness: 0.24,
            metallic: 0.0,
            clearcoat: 0.72,
            subsurface: 0.0,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "frosted_glass".to_string(),
            name: "Frosted Glass".to_string(),
            category: "Glass".to_string(),
            base_color: [0.84, 0.91, 0.94],
            roughness: 0.28,
            metallic: 0.0,
            clearcoat: 0.65,
            subsurface: 0.45,
            emissive: [0.02, 0.04, 0.05],
        },
        VaultMaterialPreset {
            id: "human_skin".to_string(),
            name: "Human Skin".to_string(),
            category: "Organic".to_string(),
            base_color: [0.76, 0.56, 0.45],
            roughness: 0.48,
            metallic: 0.0,
            clearcoat: 0.08,
            subsurface: 0.72,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "velvet_fabric".to_string(),
            name: "Velvet Fabric".to_string(),
            category: "Fabric".to_string(),
            base_color: [0.26, 0.09, 0.22],
            roughness: 0.91,
            metallic: 0.0,
            clearcoat: 0.0,
            subsurface: 0.18,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "alpine_snow".to_string(),
            name: "Alpine Snow".to_string(),
            category: "Nature".to_string(),
            base_color: [0.92, 0.95, 0.98],
            roughness: 0.58,
            metallic: 0.0,
            clearcoat: 0.15,
            subsurface: 0.64,
            emissive: [0.0, 0.0, 0.0],
        },
        VaultMaterialPreset {
            id: "mossy_rock".to_string(),
            name: "Mossy Rock".to_string(),
            category: "Nature".to_string(),
            base_color: [0.31, 0.38, 0.26],
            roughness: 0.88,
            metallic: 0.0,
            clearcoat: 0.0,
            subsurface: 0.05,
            emissive: [0.0, 0.0, 0.0],
        },
    ]
}

/// Built-in procedural mesh archetypes available in the starter vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProceduralMeshKind {
    RiggedMannequin,
    SciFiCrate,
    ExplosiveBarrel,
    ClassicalPillar,
    StoneArchway,
    SportsCarChassis,
    PineTree,
    RockBoulder,
    StreetLamp,
    ModularWall,
}

impl ProceduralMeshKind {
    pub const ALL: [ProceduralMeshKind; 10] = [
        ProceduralMeshKind::RiggedMannequin,
        ProceduralMeshKind::SciFiCrate,
        ProceduralMeshKind::ExplosiveBarrel,
        ProceduralMeshKind::ClassicalPillar,
        ProceduralMeshKind::StoneArchway,
        ProceduralMeshKind::SportsCarChassis,
        ProceduralMeshKind::PineTree,
        ProceduralMeshKind::RockBoulder,
        ProceduralMeshKind::StreetLamp,
        ProceduralMeshKind::ModularWall,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::RiggedMannequin => "rigged_mannequin",
            Self::SciFiCrate => "sci_fi_crate",
            Self::ExplosiveBarrel => "explosive_barrel",
            Self::ClassicalPillar => "classical_pillar",
            Self::StoneArchway => "stone_archway",
            Self::SportsCarChassis => "sports_car_chassis",
            Self::PineTree => "pine_tree",
            Self::RockBoulder => "rock_boulder",
            Self::StreetLamp => "street_lamp",
            Self::ModularWall => "modular_wall",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RiggedMannequin => "Rigged Mannequin",
            Self::SciFiCrate => "Sci-Fi Crate",
            Self::ExplosiveBarrel => "Explosive Barrel",
            Self::ClassicalPillar => "Classical Pillar",
            Self::StoneArchway => "Stone Archway",
            Self::SportsCarChassis => "Sports Car Chassis",
            Self::PineTree => "Pine Tree",
            Self::RockBoulder => "Rock Boulder",
            Self::StreetLamp => "Street Lamp",
            Self::ModularWall => "Modular Wall",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        let normalized: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        match normalized.as_str() {
            "riggedmannequin" | "mannequin" | "character" => Self::RiggedMannequin,
            "scificrate" | "crate" | "box" => Self::SciFiCrate,
            "explosivebarrel" | "barrel" => Self::ExplosiveBarrel,
            "classicalpillar" | "pillar" | "column" => Self::ClassicalPillar,
            "stonearchway" | "archway" | "arch" => Self::StoneArchway,
            "sportscarchassis" | "sportscar" | "car" | "vehicle" => Self::SportsCarChassis,
            "pinetree" | "pine" | "tree" => Self::PineTree,
            "rockboulder" | "boulder" | "rock" => Self::RockBoulder,
            "streetlamp" | "lamp" | "lamppost" => Self::StreetLamp,
            "modularwall" | "wall" => Self::ModularWall,
            _ => Self::RiggedMannequin,
        }
    }
}

/// Indexed triangle mesh generated by the starter vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultMeshData {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

/// Generates a composed, multi-part indexed triangle mesh for `kind`.
pub fn generate_mesh(kind: ProceduralMeshKind) -> VaultMeshData {
    let mut b = MeshBuilder::default();
    match kind {
        ProceduralMeshKind::RiggedMannequin => build_rigged_mannequin(&mut b),
        ProceduralMeshKind::SciFiCrate => build_sci_fi_crate(&mut b),
        ProceduralMeshKind::ExplosiveBarrel => build_explosive_barrel(&mut b),
        ProceduralMeshKind::ClassicalPillar => build_classical_pillar(&mut b),
        ProceduralMeshKind::StoneArchway => build_stone_archway(&mut b),
        ProceduralMeshKind::SportsCarChassis => build_sports_car_chassis(&mut b),
        ProceduralMeshKind::PineTree => build_pine_tree(&mut b),
        ProceduralMeshKind::RockBoulder => build_rock_boulder(&mut b),
        ProceduralMeshKind::StreetLamp => build_street_lamp(&mut b),
        ProceduralMeshKind::ModularWall => build_modular_wall(&mut b),
    }
    b.build(kind.id())
}

/// Playable genre scene templates bundled in the starter vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GenreTemplateKind {
    FpsArena,
    ThirdPersonAction,
    OpenWorldVehicle,
    VrShowcase,
    CinematicStudio,
}

impl GenreTemplateKind {
    pub const ALL: [GenreTemplateKind; 5] = [
        GenreTemplateKind::FpsArena,
        GenreTemplateKind::ThirdPersonAction,
        GenreTemplateKind::OpenWorldVehicle,
        GenreTemplateKind::VrShowcase,
        GenreTemplateKind::CinematicStudio,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::FpsArena => "fps_arena",
            Self::ThirdPersonAction => "third_person_action",
            Self::OpenWorldVehicle => "open_world_vehicle",
            Self::VrShowcase => "vr_showcase",
            Self::CinematicStudio => "cinematic_studio",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FpsArena => "FPS Arena",
            Self::ThirdPersonAction => "Third-Person Action",
            Self::OpenWorldVehicle => "Open-World Vehicle",
            Self::VrShowcase => "VR Showcase",
            Self::CinematicStudio => "Cinematic Studio",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        let normalized: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        match normalized.as_str() {
            "fpsarena" | "fps" | "arena" | "shooter" => Self::FpsArena,
            "thirdpersonaction" | "thirdperson" | "action" | "tps" => Self::ThirdPersonAction,
            "openworldvehicle" | "openworld" | "vehicle" | "driving" => Self::OpenWorldVehicle,
            "vrshowcase" | "vr" | "xr" => Self::VrShowcase,
            "cinematicstudio" | "cinematic" | "studio" => Self::CinematicStudio,
            _ => Self::FpsArena,
        }
    }
}

/// Entity placement blueprint inside a genre template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateEntityBlueprint {
    pub name: String,
    pub mesh_kind: ProceduralMeshKind,
    pub material_id: String,
    pub position: [f32; 3],
    pub scale: [f32; 3],
}

/// Complete genre scene blueprint ready to instantiate in a world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenreTemplateBlueprint {
    pub kind: GenreTemplateKind,
    pub name: String,
    pub description: String,
    pub entities: Vec<TemplateEntityBlueprint>,
    pub recommended_preset: String,
    pub water_enabled: bool,
    pub pcg_preset: Option<String>,
}

/// Builds a playable genre scene blueprint for `kind`.
pub fn generate_genre_template(kind: GenreTemplateKind) -> GenreTemplateBlueprint {
    match kind {
        GenreTemplateKind::FpsArena => GenreTemplateBlueprint {
            kind,
            name: kind.label().to_string(),
            description: "Symmetrical tactical combat arena with cover walls, sci-fi crates, and hazard barrels.".to_string(),
            entities: vec![
                entity("Arena_North_Wall", ProceduralMeshKind::ModularWall, "aged_concrete", [0.0, 0.0, -14.0], [4.0, 1.4, 1.0]),
                entity("Arena_South_Wall", ProceduralMeshKind::ModularWall, "aged_concrete", [0.0, 0.0, 14.0], [4.0, 1.4, 1.0]),
                entity("Cover_Crate_West", ProceduralMeshKind::SciFiCrate, "brushed_steel", [-5.5, 0.0, -2.0], [1.2, 1.2, 1.2]),
                entity("Cover_Crate_East", ProceduralMeshKind::SciFiCrate, "brushed_steel", [5.5, 0.0, 2.0], [1.2, 1.2, 1.2]),
                entity("Hazard_Barrel_A", ProceduralMeshKind::ExplosiveBarrel, "red_car_paint", [-2.5, 0.0, 4.0], [1.0, 1.0, 1.0]),
                entity("Hazard_Barrel_B", ProceduralMeshKind::ExplosiveBarrel, "red_car_paint", [2.5, 0.0, -4.0], [1.0, 1.0, 1.0]),
                entity("Arena_Lamp_NW", ProceduralMeshKind::StreetLamp, "brushed_steel", [-10.0, 0.0, -10.0], [1.0, 1.0, 1.0]),
                entity("Target_Dummy", ProceduralMeshKind::RiggedMannequin, "human_skin", [0.0, 0.0, -6.0], [1.0, 1.0, 1.0]),
            ],
            recommended_preset: "high_fps_competitive".to_string(),
            water_enabled: false,
            pcg_preset: None,
        },
        GenreTemplateKind::ThirdPersonAction => GenreTemplateBlueprint {
            kind,
            name: kind.label().to_string(),
            description: "Ancient stone courtyard with classical pillars, archway threshold, and hero mannequin.".to_string(),
            entities: vec![
                entity("Hero_Mannequin", ProceduralMeshKind::RiggedMannequin, "human_skin", [0.0, 0.0, 3.0], [1.0, 1.0, 1.0]),
                entity("Sanctum_Archway", ProceduralMeshKind::StoneArchway, "aged_concrete", [0.0, 0.0, -6.0], [1.3, 1.3, 1.3]),
                entity("Pillar_Left", ProceduralMeshKind::ClassicalPillar, "terracotta_brick", [-5.0, 0.0, -3.0], [1.0, 1.1, 1.0]),
                entity("Pillar_Right", ProceduralMeshKind::ClassicalPillar, "terracotta_brick", [5.0, 0.0, -3.0], [1.0, 1.1, 1.0]),
                entity("Courtyard_Boulder", ProceduralMeshKind::RockBoulder, "mossy_rock", [-7.5, 0.0, 4.0], [1.6, 1.2, 1.4]),
                entity("Courtyard_Pine", ProceduralMeshKind::PineTree, "mossy_rock", [8.0, 0.0, -8.0], [1.2, 1.3, 1.2]),
                entity("Supply_Crate", ProceduralMeshKind::SciFiCrate, "oak_wood", [4.2, 0.0, 2.5], [1.0, 1.0, 1.0]),
            ],
            recommended_preset: "cinematic_action".to_string(),
            water_enabled: true,
            pcg_preset: Some("ancient_ruins_scatter".to_string()),
        },
        GenreTemplateKind::OpenWorldVehicle => GenreTemplateBlueprint {
            kind,
            name: kind.label().to_string(),
            description: "Coastal highway stretch with sports car chassis, street lighting, boulders, and pine biome.".to_string(),
            entities: vec![
                entity("Player_SportsCar", ProceduralMeshKind::SportsCarChassis, "red_car_paint", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                entity("Highway_Lamp_01", ProceduralMeshKind::StreetLamp, "brushed_steel", [-6.5, 0.0, -10.0], [1.1, 1.1, 1.1]),
                entity("Highway_Lamp_02", ProceduralMeshKind::StreetLamp, "brushed_steel", [6.5, 0.0, 10.0], [1.1, 1.1, 1.1]),
                entity("Roadside_Pine_01", ProceduralMeshKind::PineTree, "mossy_rock", [-12.0, 0.0, -4.0], [1.4, 1.5, 1.4]),
                entity("Roadside_Pine_02", ProceduralMeshKind::PineTree, "mossy_rock", [14.0, 0.0, -16.0], [1.6, 1.7, 1.6]),
                entity("Cliff_Boulder_01", ProceduralMeshKind::RockBoulder, "mossy_rock", [-15.0, 0.0, 8.0], [2.4, 1.9, 2.2]),
                entity("Checkpoint_Arch", ProceduralMeshKind::StoneArchway, "wet_asphalt", [0.0, 0.0, -24.0], [2.0, 1.6, 1.4]),
            ],
            recommended_preset: "open_world_streaming".to_string(),
            water_enabled: true,
            pcg_preset: Some("alpine_forest_highway".to_string()),
        },
        GenreTemplateKind::VrShowcase => GenreTemplateBlueprint {
            kind,
            name: kind.label().to_string(),
            description: "Room-scale material and scale-reference gallery tuned for 90Hz stereo comfort.".to_string(),
            entities: vec![
                entity("Scale_Mannequin", ProceduralMeshKind::RiggedMannequin, "human_skin", [0.0, 0.0, -2.5], [1.0, 1.0, 1.0]),
                entity("Pedestal_Gold_Crate", ProceduralMeshKind::SciFiCrate, "polished_gold", [-2.2, 0.0, -2.0], [0.7, 0.7, 0.7]),
                entity("Pedestal_Glass_Crate", ProceduralMeshKind::SciFiCrate, "frosted_glass", [2.2, 0.0, -2.0], [0.7, 0.7, 0.7]),
                entity("Gallery_Pillar_L", ProceduralMeshKind::ClassicalPillar, "alpine_snow", [-3.8, 0.0, -4.0], [0.85, 0.9, 0.85]),
                entity("Gallery_Pillar_R", ProceduralMeshKind::ClassicalPillar, "velvet_fabric", [3.8, 0.0, -4.0], [0.85, 0.9, 0.85]),
                entity("Gallery_Backdrop", ProceduralMeshKind::ModularWall, "aged_concrete", [0.0, 0.0, -5.5], [2.5, 1.1, 1.0]),
            ],
            recommended_preset: "vr_90hz_forward".to_string(),
            water_enabled: false,
            pcg_preset: None,
        },
        GenreTemplateKind::CinematicStudio => GenreTemplateBlueprint {
            kind,
            name: kind.label().to_string(),
            description: "Look-dev turntable stage with studio cyclorama wall, hero vehicle, and material spheres/props.".to_string(),
            entities: vec![
                entity("Studio_Backdrop_Wall", ProceduralMeshKind::ModularWall, "velvet_fabric", [0.0, 0.0, -8.0], [3.5, 1.6, 1.0]),
                entity("Hero_Vehicle", ProceduralMeshKind::SportsCarChassis, "red_car_paint", [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
                entity("Studio_Mannequin", ProceduralMeshKind::RiggedMannequin, "human_skin", [-3.2, 0.0, -1.2], [1.0, 1.0, 1.0]),
                entity("LookDev_Pillar_Gold", ProceduralMeshKind::ClassicalPillar, "polished_gold", [3.6, 0.0, -2.5], [0.8, 0.9, 0.8]),
                entity("LookDev_Crate_Glass", ProceduralMeshKind::SciFiCrate, "frosted_glass", [-4.5, 0.0, 1.5], [0.9, 0.9, 0.9]),
                entity("Studio_Key_Lamp", ProceduralMeshKind::StreetLamp, "brushed_steel", [5.0, 0.0, 2.5], [1.0, 1.0, 1.0]),
            ],
            recommended_preset: "path_traced_studio".to_string(),
            water_enabled: false,
            pcg_preset: None,
        },
    }
}

/// Top-level catalog of built-in starter materials, procedural meshes, and genre templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StarterContentVault {
    pub materials: Vec<VaultMaterialPreset>,
    pub meshes: Vec<ProceduralMeshKind>,
    pub templates: Vec<GenreTemplateKind>,
}

impl Default for StarterContentVault {
    fn default() -> Self {
        Self {
            materials: builtin_material_presets(),
            meshes: ProceduralMeshKind::ALL.to_vec(),
            templates: GenreTemplateKind::ALL.to_vec(),
        }
    }
}

impl StarterContentVault {
    /// Creates a new starter vault populated with all built-in assets.
    pub fn new() -> Self {
        Self::default()
    }

    /// Case-insensitive search across material `id`, `name`, and `category`.
    pub fn search_materials(&self, query: &str) -> Vec<&VaultMaterialPreset> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.materials.iter().collect();
        }
        self.materials
            .iter()
            .filter(|m| {
                m.id.to_ascii_lowercase().contains(&q)
                    || m.name.to_ascii_lowercase().contains(&q)
                    || m.category.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Looks up a built-in material preset by exact `id`.
    pub fn material_by_id(&self, id: &str) -> Option<&VaultMaterialPreset> {
        self.materials.iter().find(|m| m.id == id)
    }

    /// Generates a procedural mesh for `kind`.
    pub fn generate_mesh(kind: ProceduralMeshKind) -> VaultMeshData {
        generate_mesh(kind)
    }

    /// Generates a genre scene template blueprint for `kind`.
    pub fn generate_genre_template(kind: GenreTemplateKind) -> GenreTemplateBlueprint {
        generate_genre_template(kind)
    }
}

fn entity(
    name: &str,
    mesh_kind: ProceduralMeshKind,
    material_id: &str,
    position: [f32; 3],
    scale: [f32; 3],
) -> TemplateEntityBlueprint {
    TemplateEntityBlueprint {
        name: name.to_string(),
        mesh_kind,
        material_id: material_id.to_string(),
        position,
        scale,
    }
}

// ---------------------------------------------------------------------------
// Procedural geometry builder
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn push_vertex(&mut self, pos: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> u32 {
        let idx = self.positions.len() as u32;
        self.positions.push(pos);
        self.normals.push(normalize3(normal));
        self.uvs.push(uv);
        idx
    }

    fn push_tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push(a);
        self.indices.push(b);
        self.indices.push(c);
    }

    fn push_quad(&mut self, p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], n: [f32; 3]) {
        let i0 = self.push_vertex(p0, n, [0.0, 0.0]);
        let i1 = self.push_vertex(p1, n, [1.0, 0.0]);
        let i2 = self.push_vertex(p2, n, [1.0, 1.0]);
        let i3 = self.push_vertex(p3, n, [0.0, 1.0]);
        self.push_tri(i0, i1, i2);
        self.push_tri(i0, i2, i3);
    }

    /// Adds an axis-aligned box centered at `center` with `half_extents`.
    fn add_box(&mut self, center: [f32; 3], half: [f32; 3]) {
        let [cx, cy, cz] = center;
        let [hx, hy, hz] = half;
        let x0 = cx - hx;
        let x1 = cx + hx;
        let y0 = cy - hy;
        let y1 = cy + hy;
        let z0 = cz - hz;
        let z1 = cz + hz;

        // +Z front
        self.push_quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], [0.0, 0.0, 1.0]);
        // -Z back
        self.push_quad([x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [0.0, 0.0, -1.0]);
        // +X right
        self.push_quad([x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [1.0, 0.0, 0.0]);
        // -X left
        self.push_quad([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0], [-1.0, 0.0, 0.0]);
        // +Y top
        self.push_quad([x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0], [0.0, 1.0, 0.0]);
        // -Y bottom
        self.push_quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], [0.0, -1.0, 0.0]);
    }

    /// Adds a vertical cylinder or frustum/cone starting at `base_center` along +Y.
    fn add_cylinder_y(
        &mut self,
        base_center: [f32; 3],
        radius_bottom: f32,
        radius_top: f32,
        height: f32,
        segments: u32,
    ) {
        let segs = segments.max(3);
        let [cx, cy, cz] = base_center;
        let slope_y = radius_bottom - radius_top;

        let side_start = self.positions.len() as u32;
        for i in 0..=segs {
            let u = i as f32 / segs as f32;
            let theta = u * TAU;
            let (st, ct) = theta.sin_cos();
            let n = normalize3([ct * height, slope_y, st * height]);

            let pb = [cx + ct * radius_bottom, cy, cz + st * radius_bottom];
            let pt = [cx + ct * radius_top, cy + height, cz + st * radius_top];
            self.push_vertex(pb, n, [u, 0.0]);
            self.push_vertex(pt, n, [u, 1.0]);
        }
        for i in 0..segs {
            let a = side_start + i * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            self.push_tri(a, c, d);
            self.push_tri(a, d, b);
        }

        // Bottom cap
        if radius_bottom > 1e-5 {
            let center_idx = self.push_vertex([cx, cy, cz], [0.0, -1.0, 0.0], [0.5, 0.5]);
            let ring_start = self.positions.len() as u32;
            for i in 0..=segs {
                let theta = (i as f32 / segs as f32) * TAU;
                let (st, ct) = theta.sin_cos();
                self.push_vertex(
                    [cx + ct * radius_bottom, cy, cz + st * radius_bottom],
                    [0.0, -1.0, 0.0],
                    [0.5 + 0.5 * ct, 0.5 + 0.5 * st],
                );
            }
            for i in 0..segs {
                self.push_tri(center_idx, ring_start + i + 1, ring_start + i);
            }
        }

        // Top cap
        if radius_top > 1e-5 {
            let center_idx = self.push_vertex([cx, cy + height, cz], [0.0, 1.0, 0.0], [0.5, 0.5]);
            let ring_start = self.positions.len() as u32;
            for i in 0..=segs {
                let theta = (i as f32 / segs as f32) * TAU;
                let (st, ct) = theta.sin_cos();
                self.push_vertex(
                    [cx + ct * radius_top, cy + height, cz + st * radius_top],
                    [0.0, 1.0, 0.0],
                    [0.5 + 0.5 * ct, 0.5 + 0.5 * st],
                );
            }
            for i in 0..segs {
                self.push_tri(center_idx, ring_start + i, ring_start + i + 1);
            }
        }
    }

    /// Adds a horizontal wheel/axle cylinder centered at `center` along the X axis.
    fn add_cylinder_x(&mut self, center: [f32; 3], radius: f32, width: f32, segments: u32) {
        let segs = segments.max(3);
        let [cx, cy, cz] = center;
        let x0 = cx - width * 0.5;
        let x1 = cx + width * 0.5;

        let side_start = self.positions.len() as u32;
        for i in 0..=segs {
            let u = i as f32 / segs as f32;
            let theta = u * TAU;
            let (st, ct) = theta.sin_cos();
            let n = [0.0, ct, st];
            self.push_vertex([x0, cy + ct * radius, cz + st * radius], n, [0.0, u]);
            self.push_vertex([x1, cy + ct * radius, cz + st * radius], n, [1.0, u]);
        }
        for i in 0..segs {
            let a = side_start + i * 2;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            self.push_tri(a, b, d);
            self.push_tri(a, d, c);
        }

        // Left (-X) cap
        let left_center = self.push_vertex([x0, cy, cz], [-1.0, 0.0, 0.0], [0.5, 0.5]);
        let left_ring = self.positions.len() as u32;
        for i in 0..=segs {
            let theta = (i as f32 / segs as f32) * TAU;
            let (st, ct) = theta.sin_cos();
            self.push_vertex(
                [x0, cy + ct * radius, cz + st * radius],
                [-1.0, 0.0, 0.0],
                [0.5 + 0.5 * ct, 0.5 + 0.5 * st],
            );
        }
        for i in 0..segs {
            self.push_tri(left_center, left_ring + i + 1, left_ring + i);
        }

        // Right (+X) cap
        let right_center = self.push_vertex([x1, cy, cz], [1.0, 0.0, 0.0], [0.5, 0.5]);
        let right_ring = self.positions.len() as u32;
        for i in 0..=segs {
            let theta = (i as f32 / segs as f32) * TAU;
            let (st, ct) = theta.sin_cos();
            self.push_vertex(
                [x1, cy + ct * radius, cz + st * radius],
                [1.0, 0.0, 0.0],
                [0.5 + 0.5 * ct, 0.5 + 0.5 * st],
            );
        }
        for i in 0..segs {
            self.push_tri(right_center, right_ring + i, right_ring + i + 1);
        }
    }

    /// Adds a UV ellipsoid/sphere centered at `center` with per-axis `radii`.
    fn add_ellipsoid(&mut self, center: [f32; 3], radii: [f32; 3], rings: u32, sectors: u32) {
        let rings = rings.max(2);
        let sectors = sectors.max(3);
        let [cx, cy, cz] = center;
        let [rx, ry, rz] = radii;
        let start = self.positions.len() as u32;

        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let phi = v * PI;
            let (sp, cp) = phi.sin_cos();
            for s in 0..=sectors {
                let u = s as f32 / sectors as f32;
                let theta = u * TAU;
                let (st, ct) = theta.sin_cos();

                let dx = sp * ct;
                let dy = cp;
                let dz = sp * st;

                let pos = [cx + dx * rx, cy + dy * ry, cz + dz * rz];
                let normal = normalize3([dx / rx.max(1e-5), dy / ry.max(1e-5), dz / rz.max(1e-5)]);
                self.push_vertex(pos, normal, [u, v]);
            }
        }

        let stride = sectors + 1;
        for r in 0..rings {
            for s in 0..sectors {
                let a = start + r * stride + s;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                self.push_tri(a, c, d);
                self.push_tri(a, d, b);
            }
        }
    }

    /// Adds a semicircular stone arch in the XY plane with thickness along Z.
    fn add_arch_xy(
        &mut self,
        center: [f32; 3],
        inner_r: f32,
        outer_r: f32,
        depth: f32,
        segments: u32,
    ) {
        let segs = segments.max(4);
        let [cx, cy, cz] = center;
        let hz = depth * 0.5;
        let z0 = cz - hz;
        let z1 = cz + hz;

        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * PI;
            let a1 = ((i + 1) as f32 / segs as f32) * PI;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();

            let in0_f = [cx + c0 * inner_r, cy + s0 * inner_r, z1];
            let out0_f = [cx + c0 * outer_r, cy + s0 * outer_r, z1];
            let out1_f = [cx + c1 * outer_r, cy + s1 * outer_r, z1];
            let in1_f = [cx + c1 * inner_r, cy + s1 * inner_r, z1];

            let in0_b = [cx + c0 * inner_r, cy + s0 * inner_r, z0];
            let out0_b = [cx + c0 * outer_r, cy + s0 * outer_r, z0];
            let out1_b = [cx + c1 * outer_r, cy + s1 * outer_r, z0];
            let in1_b = [cx + c1 * inner_r, cy + s1 * inner_r, z0];

            // Front (+Z) & back (-Z) faces
            self.push_quad(in0_f, out0_f, out1_f, in1_f, [0.0, 0.0, 1.0]);
            self.push_quad(out0_b, in0_b, in1_b, out1_b, [0.0, 0.0, -1.0]);

            // Outer & inner curved faces
            let mid = 0.5 * (a0 + a1);
            let (sm, cm) = mid.sin_cos();
            self.push_quad(out0_f, out0_b, out1_b, out1_f, [cm, sm, 0.0]);
            self.push_quad(in0_b, in0_f, in1_f, in1_b, [-cm, -sm, 0.0]);
        }
    }

    /// Adds a faceted organic rock mass with deterministic surface displacement.
    fn add_faceted_rock(&mut self, center: [f32; 3], radii: [f32; 3], seed: f32) {
        let rings: u32 = 8;
        let sectors: u32 = 12;
        let [cx, cy, cz] = center;
        let [rx, ry, rz] = radii;

        let sample = |r: u32, s: u32| -> ([f32; 3], [f32; 2]) {
            let v = r as f32 / rings as f32;
            let u = s as f32 / sectors as f32;
            let phi = v * PI;
            let theta = u * TAU;
            let (sp, cp) = phi.sin_cos();
            let (st, ct) = theta.sin_cos();
            let dx = sp * ct;
            let dy = cp;
            let dz = sp * st;
            let wobble = 1.0
                + 0.14 * (dx * 3.1 + seed).sin() * (dz * 2.7 - seed).cos()
                + 0.09 * (dy * 4.3 + dx * 2.2 + seed).cos();
            let pos = [
                cx + dx * rx * wobble,
                cy + dy * ry * wobble,
                cz + dz * rz * wobble,
            ];
            (pos, [u, v])
        };

        for r in 0..rings {
            for s in 0..sectors {
                let (p00, uv00) = sample(r, s);
                let (p01, uv01) = sample(r, s + 1);
                let (p10, uv10) = sample(r + 1, s);
                let (p11, uv11) = sample(r + 1, s + 1);

                if r > 0 {
                    let n = triangle_normal(p00, p10, p01);
                    let a = self.push_vertex(p00, n, uv00);
                    let b = self.push_vertex(p10, n, uv10);
                    let c = self.push_vertex(p01, n, uv01);
                    self.push_tri(a, b, c);
                }
                if r + 1 < rings {
                    let n = triangle_normal(p01, p10, p11);
                    let a = self.push_vertex(p01, n, uv01);
                    let b = self.push_vertex(p10, n, uv10);
                    let c = self.push_vertex(p11, n, uv11);
                    self.push_tri(a, b, c);
                }
            }
        }
    }

    fn build(self, name: impl Into<String>) -> VaultMeshData {
        let (bounds_min, bounds_max) = if self.positions.is_empty() {
            ([0.0; 3], [0.0; 3])
        } else {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for p in &self.positions {
                for axis in 0..3 {
                    if p[axis] < min[axis] {
                        min[axis] = p[axis];
                    }
                    if p[axis] > max[axis] {
                        max[axis] = p[axis];
                    }
                }
            }
            (min, max)
        };

        VaultMeshData {
            name: name.into(),
            positions: self.positions,
            normals: self.normals,
            uvs: self.uvs,
            indices: self.indices,
            bounds_min,
            bounds_max,
        }
    }
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len_sq > 1e-12 && len_sq.is_finite() {
        let inv = len_sq.sqrt().recip();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn triangle_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    normalize3(cross)
}

// ---------------------------------------------------------------------------
// Composed multi-part mesh builders
// ---------------------------------------------------------------------------

fn build_rigged_mannequin(b: &mut MeshBuilder) {
    // Feet
    b.add_box([-0.11, 0.04, 0.04], [0.055, 0.04, 0.11]);
    b.add_box([0.11, 0.04, 0.04], [0.055, 0.04, 0.11]);
    // Lower legs & knees
    b.add_cylinder_y([-0.11, 0.08, 0.0], 0.048, 0.06, 0.42, 12);
    b.add_cylinder_y([0.11, 0.08, 0.0], 0.048, 0.06, 0.42, 12);
    b.add_ellipsoid([-0.11, 0.50, 0.0], [0.062, 0.062, 0.062], 6, 10);
    b.add_ellipsoid([0.11, 0.50, 0.0], [0.062, 0.062, 0.062], 6, 10);
    // Upper legs
    b.add_cylinder_y([-0.11, 0.50, 0.0], 0.062, 0.078, 0.42, 12);
    b.add_cylinder_y([0.11, 0.50, 0.0], 0.062, 0.078, 0.42, 12);
    // Pelvis & torso
    b.add_box([0.0, 0.96, 0.0], [0.16, 0.09, 0.10]);
    b.add_box([0.0, 1.24, 0.0], [0.19, 0.21, 0.11]);
    // Shoulders, arms, forearms, hands
    for side in [-1.0_f32, 1.0_f32] {
        let sx = side * 0.25;
        b.add_ellipsoid([sx, 1.40, 0.0], [0.065, 0.065, 0.065], 6, 10);
        b.add_cylinder_y([sx, 1.12, 0.0], 0.046, 0.055, 0.28, 10);
        b.add_ellipsoid([sx, 1.12, 0.0], [0.048, 0.048, 0.048], 6, 10);
        b.add_cylinder_y([sx, 0.86, 0.0], 0.038, 0.046, 0.26, 10);
        b.add_box([sx, 0.81, 0.0], [0.04, 0.055, 0.03]);
    }
    // Neck & head
    b.add_cylinder_y([0.0, 1.45, 0.0], 0.055, 0.05, 0.09, 10);
    b.add_ellipsoid([0.0, 1.65, 0.0], [0.105, 0.125, 0.115], 8, 14);
}

fn build_sci_fi_crate(b: &mut MeshBuilder) {
    // Core armored container
    b.add_box([0.0, 0.50, 0.0], [0.46, 0.46, 0.46]);
    // Recessed top lid & bottom skid plate
    b.add_box([0.0, 0.98, 0.0], [0.42, 0.04, 0.42]);
    b.add_box([0.0, 0.03, 0.0], [0.50, 0.03, 0.50]);
    // 4 reinforced corner bumpers
    for sx in [-1.0_f32, 1.0_f32] {
        for sz in [-1.0_f32, 1.0_f32] {
            b.add_box([sx * 0.46, 0.50, sz * 0.46], [0.06, 0.50, 0.06]);
        }
    }
    // Side latch bars
    b.add_box([-0.50, 0.52, 0.0], [0.03, 0.07, 0.22]);
    b.add_box([0.50, 0.52, 0.0], [0.03, 0.07, 0.22]);
}

fn build_explosive_barrel(b: &mut MeshBuilder) {
    // Main drum body
    b.add_cylinder_y([0.0, 0.02, 0.0], 0.30, 0.30, 0.90, 20);
    // Bottom & top rolled chimes
    b.add_cylinder_y([0.0, 0.0, 0.0], 0.315, 0.315, 0.035, 20);
    b.add_cylinder_y([0.0, 0.90, 0.0], 0.315, 0.315, 0.035, 20);
    // Two mid-body reinforcing ribs
    b.add_cylinder_y([0.0, 0.30, 0.0], 0.32, 0.32, 0.03, 20);
    b.add_cylinder_y([0.0, 0.62, 0.0], 0.32, 0.32, 0.03, 20);
    // Top bung cap
    b.add_cylinder_y([0.14, 0.935, 0.0], 0.035, 0.035, 0.03, 10);
}

fn build_classical_pillar(b: &mut MeshBuilder) {
    // Square plinth & stepped base moldings
    b.add_box([0.0, 0.12, 0.0], [0.46, 0.12, 0.46]);
    b.add_cylinder_y([0.0, 0.24, 0.0], 0.40, 0.36, 0.12, 20);
    // Tapered shaft
    b.add_cylinder_y([0.0, 0.36, 0.0], 0.32, 0.27, 2.70, 20);
    // Astragal collar & echinus
    b.add_cylinder_y([0.0, 3.06, 0.0], 0.29, 0.39, 0.16, 20);
    // Square abacus capital
    b.add_box([0.0, 3.32, 0.0], [0.46, 0.10, 0.46]);
}

fn build_stone_archway(b: &mut MeshBuilder) {
    // Left & right plinths
    b.add_box([-1.45, 0.15, 0.0], [0.42, 0.15, 0.46]);
    b.add_box([1.45, 0.15, 0.0], [0.42, 0.15, 0.46]);
    // Left & right piers
    b.add_box([-1.45, 1.30, 0.0], [0.35, 1.00, 0.38]);
    b.add_box([1.45, 1.30, 0.0], [0.35, 1.00, 0.38]);
    // Impost capitals
    b.add_box([-1.45, 2.38, 0.0], [0.44, 0.08, 0.46]);
    b.add_box([1.45, 2.38, 0.0], [0.44, 0.08, 0.46]);
    // Semicircular arch span
    b.add_arch_xy([0.0, 2.46, 0.0], 1.10, 1.80, 0.76, 16);
    // Crown keystone
    b.add_box([0.0, 3.92, 0.0], [0.22, 0.42, 0.44]);
}

fn build_sports_car_chassis(b: &mut MeshBuilder) {
    // Lower chassis tub
    b.add_box([0.0, 0.46, 0.0], [0.92, 0.24, 2.15]);
    // Front hood & splitter
    b.add_box([0.0, 0.56, 1.45], [0.88, 0.14, 0.72]);
    b.add_box([0.0, 0.26, 2.18], [0.94, 0.05, 0.12]);
    // Cabin greenhouse
    b.add_box([0.0, 0.92, -0.15], [0.74, 0.24, 0.95]);
    // Rear deck & diffuser
    b.add_box([0.0, 0.62, -1.52], [0.90, 0.16, 0.64]);
    // Rear wing struts & blade
    b.add_box([-0.55, 0.92, -1.96], [0.04, 0.16, 0.10]);
    b.add_box([0.55, 0.92, -1.96], [0.04, 0.16, 0.10]);
    b.add_box([0.0, 1.08, -2.00], [0.92, 0.04, 0.20]);
    // 4 wheels
    for sx in [-0.94_f32, 0.94_f32] {
        for sz in [-1.32_f32, 1.32_f32] {
            b.add_cylinder_x([sx, 0.34, sz], 0.34, 0.26, 16);
        }
    }
}

fn build_pine_tree(b: &mut MeshBuilder) {
    // Tapered trunk
    b.add_cylinder_y([0.0, 0.0, 0.0], 0.24, 0.11, 1.40, 12);
    // 4 layered conical foliage tiers
    b.add_cylinder_y([0.0, 1.05, 0.0], 1.45, 0.0, 1.55, 14);
    b.add_cylinder_y([0.0, 2.00, 0.0], 1.18, 0.0, 1.40, 14);
    b.add_cylinder_y([0.0, 2.90, 0.0], 0.88, 0.0, 1.25, 14);
    b.add_cylinder_y([0.0, 3.70, 0.0], 0.56, 0.0, 1.05, 12);
}

fn build_rock_boulder(b: &mut MeshBuilder) {
    // Primary boulder body + two fused secondary outcrops
    b.add_faceted_rock([0.0, 0.68, 0.0], [0.95, 0.72, 0.85], 0.7);
    b.add_faceted_rock([0.62, 0.38, 0.34], [0.52, 0.40, 0.48], 2.1);
    b.add_faceted_rock([-0.54, 0.34, -0.28], [0.46, 0.36, 0.44], 3.9);
}

fn build_street_lamp(b: &mut MeshBuilder) {
    // Base pedestal & collar
    b.add_cylinder_y([0.0, 0.0, 0.0], 0.26, 0.20, 0.45, 12);
    // Tall tapered pole
    b.add_cylinder_y([0.0, 0.45, 0.0], 0.10, 0.065, 4.15, 12);
    // Cantilevered overhang arm
    b.add_box([0.45, 4.56, 0.0], [0.50, 0.055, 0.055]);
    // Luminaire housing & glass diffuser
    b.add_box([0.92, 4.50, 0.0], [0.24, 0.07, 0.15]);
    b.add_ellipsoid([0.92, 4.41, 0.0], [0.18, 0.055, 0.11], 6, 10);
}

fn build_modular_wall(b: &mut MeshBuilder) {
    // Main wall panel (4m wide x 3m tall)
    b.add_box([0.0, 1.50, 0.0], [2.00, 1.50, 0.16]);
    // Baseboard plinth
    b.add_box([0.0, 0.14, 0.0], [2.04, 0.14, 0.22]);
    // Top cornice molding
    b.add_box([0.0, 2.94, 0.0], [2.06, 0.10, 0.24]);
    // Left & right end pilasters
    b.add_box([-1.92, 1.50, 0.0], [0.16, 1.50, 0.22]);
    b.add_box([1.92, 1.50, 0.0], [0.16, 1.50, 0.22]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_12_builtin_materials_are_valid_and_searchable() {
        let vault = StarterContentVault::default();
        assert_eq!(vault.materials.len(), 12);

        let expected_ids = [
            "brushed_steel",
            "polished_gold",
            "red_car_paint",
            "aged_concrete",
            "oak_wood",
            "terracotta_brick",
            "wet_asphalt",
            "frosted_glass",
            "human_skin",
            "velvet_fabric",
            "alpine_snow",
            "mossy_rock",
        ];
        let ids: HashSet<&str> = vault.materials.iter().map(|m| m.id.as_str()).collect();
        for expected in expected_ids {
            assert!(ids.contains(expected), "missing material preset {expected}");
        }

        for m in &vault.materials {
            assert!(!m.name.is_empty());
            assert!(!m.category.is_empty());
            assert!((0.0..=1.0).contains(&m.roughness));
            assert!((0.0..=1.0).contains(&m.metallic));
            assert!((0.0..=1.0).contains(&m.clearcoat));
            assert!((0.0..=1.0).contains(&m.subsurface));
            for c in m.base_color {
                assert!(c.is_finite() && (0.0..=1.0).contains(&c));
            }
            for e in m.emissive {
                assert!(e.is_finite() && e >= 0.0);
            }
        }

        assert_eq!(vault.search_materials("").len(), 12);
        assert_eq!(vault.search_materials("metal").len(), 2);
        assert_eq!(vault.search_materials("GOLD").len(), 1);
        assert!(vault.material_by_id("red_car_paint").is_some());
    }

    #[test]
    fn all_10_procedural_meshes_are_valid_indexed_geometry() {
        assert_eq!(ProceduralMeshKind::ALL.len(), 10);

        for kind in ProceduralMeshKind::ALL {
            assert_eq!(ProceduralMeshKind::from_str_lossy(kind.id()), kind);
            assert_eq!(ProceduralMeshKind::from_str_lossy(kind.label()), kind);

            let mesh = StarterContentVault::generate_mesh(kind);
            assert_eq!(mesh.name, kind.id());
            assert!(!mesh.positions.is_empty(), "empty positions for {kind:?}");
            assert_eq!(mesh.positions.len(), mesh.normals.len());
            assert_eq!(mesh.positions.len(), mesh.uvs.len());
            assert!(!mesh.indices.is_empty(), "empty indices for {kind:?}");
            assert_eq!(
                mesh.indices.len() % 3,
                0,
                "indices not a multiple of 3 for {kind:?}"
            );

            let vert_count = mesh.positions.len() as u32;
            for &idx in &mesh.indices {
                assert!(
                    idx < vert_count,
                    "out-of-bounds index {idx} >= {vert_count} for {kind:?}"
                );
            }

            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for (p, n) in mesh.positions.iter().zip(mesh.normals.iter()) {
                for axis in 0..3 {
                    assert!(p[axis].is_finite(), "non-finite position for {kind:?}");
                    assert!(n[axis].is_finite(), "non-finite normal for {kind:?}");
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!(
                    (len - 1.0).abs() < 1e-3,
                    "non-unit normal (len={len}) for {kind:?}"
                );
            }
            for axis in 0..3 {
                assert!((mesh.bounds_min[axis] - min[axis]).abs() < 1e-5);
                assert!((mesh.bounds_max[axis] - max[axis]).abs() < 1e-5);
                assert!(mesh.bounds_max[axis] > mesh.bounds_min[axis]);
            }
        }
    }

    #[test]
    fn all_5_genre_templates_reference_valid_materials_and_meshes() {
        let vault = StarterContentVault::default();
        assert_eq!(GenreTemplateKind::ALL.len(), 5);
        assert_eq!(vault.templates.len(), 5);

        for kind in GenreTemplateKind::ALL {
            assert_eq!(GenreTemplateKind::from_str_lossy(kind.id()), kind);
            assert_eq!(GenreTemplateKind::from_str_lossy(kind.label()), kind);

            let tpl = StarterContentVault::generate_genre_template(kind);
            assert_eq!(tpl.kind, kind);
            assert!(!tpl.name.is_empty());
            assert!(!tpl.description.is_empty());
            assert!(!tpl.recommended_preset.is_empty());
            assert!(
                !tpl.entities.is_empty(),
                "template {kind:?} should contain entities"
            );

            for e in &tpl.entities {
                assert!(!e.name.is_empty());
                assert!(
                    vault.material_by_id(&e.material_id).is_some(),
                    "template {kind:?} references unknown material {}",
                    e.material_id
                );
                for s in e.scale {
                    assert!(s.is_finite() && s > 0.0);
                }
            }
        }
    }
}
