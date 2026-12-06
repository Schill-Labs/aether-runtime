//! Registered `AE-*` codes. Add a row here, then regenerate `docs/diag/codes.json`.

use std::fmt;

use crate::Severity;

/// One registered diagnostic code.
///
/// Construct diagnostics with [`crate::Diagnostic::new`]. Do not invent ids outside this table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CodeInfo {
    /// Stable id, `AE-IMP-0001`.
    pub code: &'static str,
    /// Severity stamped onto every diagnostic of this code.
    pub severity: Severity,
    /// One-line catalog summary.
    pub summary: &'static str,
    /// Catalog anchor, `docs/diag/codes.json#AE-IMP-0001`.
    pub docs: &'static str,
    /// [`crate::Fix::kind`] when this code carries a hint.
    pub fix_kind: Option<&'static str>,
    /// The hint is safe to apply without asking a person.
    pub fix_auto: bool,
    /// Reserved for a later package. The import path does not emit it.
    pub reserved: bool,
}

impl CodeInfo {
    /// `IMP`, `VAL`, `COOK`, `GEN`, `REF`, `LVL`, or `SND`.
    pub fn area(self) -> &'static str {
        match self.code.split('-').nth(1) {
            Some("IMP") => "IMP",
            Some("VAL") => "VAL",
            Some("COOK") => "COOK",
            Some("GEN") => "GEN",
            Some("REF") => "REF",
            Some("LVL") => "LVL",
            Some("SND") => "SND",
            _ => "UNK",
        }
    }
}

/// `code` is not in [`CODES`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnknownCode {
    /// The rejected id.
    pub code: String,
}

impl fmt::Display for UnknownCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unregistered diagnostic code or fix kind {}", self.code)
    }
}

impl std::error::Error for UnknownCode {}

macro_rules! codes {
    ($slice:ident; $(($name:ident, $code:literal, $sev:expr, $summary:literal, $fix:expr, $auto:literal, $reserved:literal),)+) => {
        $(
            #[doc = $summary]
            pub const $name: CodeInfo = CodeInfo {
                code: $code,
                severity: $sev,
                summary: $summary,
                docs: concat!("docs/diag/codes.json#", $code),
                fix_kind: $fix,
                fix_auto: $auto,
                reserved: $reserved,
            };
        )+
        #[doc = "Codes registered in this block."]
        pub const $slice: &[CodeInfo] = &[$($name),+];
    };
}

codes! {
    BASE_CODES;
    (DRM, "AE-IMP-0001", Severity::Error, "Refused a DRM or editor-native package. Export glTF, FBX, OBJ, or images from the official editor.", Some("export_legal"), false, false),
    (MISSING_PATH, "AE-IMP-0002", Severity::Error, "The import path or pack directory does not exist.", Some("check_path"), false, false),
    (UNKNOWN_EXT, "AE-IMP-0003", Severity::Error, "The file extension is not a legal import. Convert it to glTF or another supported export.", Some("convert_to_gltf"), false, false),
    (EMPTY_FILE, "AE-IMP-0004", Severity::Error, "The file is empty, so there is nothing to import.", Some("check_path"), false, false),
    (READ_FAILED, "AE-IMP-0005", Severity::Error, "The file could not be read.", Some("check_path"), false, false),
    (EMPTY_PACK, "AE-IMP-0006", Severity::Error, "The pack directory has no legal mesh or texture.", Some("check_path"), false, false),
    (BLENDER_MISSING, "AE-IMP-0101", Severity::Error, "Binary FBX or USD needs Blender, and the Blender executable was not found.", Some("install_blender"), false, false),
    (BLENDER_SCRIPT, "AE-IMP-0102", Severity::Error, "The headless Blender export script is missing.", Some("install_blender"), false, false),
    (BLENDER_FAILED, "AE-IMP-0103", Severity::Error, "Blender failed to transcode this file. Re-export glTF from the DCC instead.", Some("install_blender"), false, false),
    (GLTF_CONTAINER, "AE-IMP-0201", Severity::Error, "The glTF or GLB container is truncated or not a glTF document.", Some("reexport_gltf"), false, false),
    (GLTF_JSON, "AE-IMP-0202", Severity::Error, "The glTF JSON could not be parsed.", Some("reexport_gltf"), false, false),
    (BAD_ACCESSOR, "AE-IMP-0203", Severity::Error, "A glTF accessor index is missing or out of range.", Some("reexport_gltf"), false, false),
    (NO_MESH, "AE-IMP-0204", Severity::Error, "The glTF has no triangle mesh.", Some("reexport_gltf"), false, false),
    (BAD_URI, "AE-IMP-0205", Severity::Error, "An external glTF URI is empty, absolute, or escapes the asset directory.", Some("reexport_gltf"), false, false),
    (MISSING_TEXTURE, "AE-IMP-0206", Severity::Error, "A referenced texture file is missing or unreadable.", Some("restore_texture"), false, false),
    (MESHOPT, "AE-IMP-0207", Severity::Error, "EXT_meshopt_compression could not be decoded.", Some("reexport_gltf"), false, false),
    (TOO_MANY_PRIMS, "AE-IMP-0208", Severity::Error, "The glTF has more primitives than the importer can instance.", Some("reexport_gltf"), false, false),
    (GLTF_INDEX, "AE-IMP-0209", Severity::Error, "A glTF index other than an accessor is out of range.", Some("reexport_gltf"), false, false),
    (MISSING_BUFFER, "AE-IMP-0210", Severity::Error, "A glTF buffer file is missing or unreadable.", Some("check_path"), false, false),
    (IMPORT_OVERRIDE, "AE-IMP-0301", Severity::Warning, "A reimport override hid a changed source value. The override was kept.", Some("keep_override"), false, false),
    (OVERSIZED_TEXTURE, "AE-IMP-0302", Severity::Error, "A texture is larger than the decoder cap. Resize it and reimport.", Some("resize_texture"), true, false),
    (IMAGE_DECODE, "AE-IMP-0310", Severity::Error, "A texture could not be decoded.", Some("reexport_image"), false, false),
    (NAN_NORMALS, "AE-IMP-0401", Severity::Error, "A mesh has non-finite normals. Recompute them.", Some("recompute_normals"), true, false),
    (ZERO_AREA_TRIS, "AE-IMP-0402", Severity::Error, "A mesh has zero-area triangles. Drop them.", Some("drop_degenerate_tris"), true, false),
    (NPOT_BC_TARGET, "AE-IMP-0403", Severity::Warning, "The BC texture target is not a power of two. Cook still encodes it, padding each side up to a multiple of 4.", Some("set_texture_dim_pot"), true, false),
    (BC_TARGET_OVERFLOW, "AE-IMP-0404", Severity::Error, "The BC texture target overflows cook's 4-pixel pad or the padded RGBA byte count.", Some("set_texture_dim_pot"), false, false),
    (AUDIO, "AE-IMP-0501", Severity::Error, "The audio file could not be decoded.", Some("reexport_audio"), false, false),
    (OBJ, "AE-IMP-0601", Severity::Error, "The OBJ or MTL file could not be parsed.", Some("reexport_mesh"), false, false),
    (FBX, "AE-IMP-0602", Severity::Error, "The FBX file could not be parsed.", Some("reexport_mesh"), false, false),
    (STL, "AE-IMP-0603", Severity::Error, "The STL file could not be parsed.", Some("reexport_mesh"), false, false),
    (PLY, "AE-IMP-0604", Severity::Error, "The PLY file could not be parsed.", Some("reexport_mesh"), false, false),
    (LEVEL, "AE-IMP-0605", Severity::Error, "The map, LDtk, or Tiled file could not be parsed.", Some("reexport_level"), false, false),
    (OTHER, "AE-IMP-0900", Severity::Error, "The importer failed with a message that has no finer code yet.", Some("inspect_message"), false, false),
    (VAL_TRI_BUDGET, "AE-VAL-0201", Severity::Error, "A mesh exceeds its triangle budget.", Some("decimate_to_budget"), true, false),
    (COOK_FAILED, "AE-COOK-0001", Severity::Error, "Reserved for cook failures until the cook path adopts aether-diag.", None, false, true),
    (REF_MISSING, "AE-REF-0001", Severity::Error, "An asset reference does not resolve.", Some("restore_reference"), false, false),
}

// C2 aether-validate. Keep AE-VAL-* and AE-REF-0001 here so C4 can add AE-IMP-03xx in BASE_CODES.
codes! {
    VALIDATE_CODES;
    (VAL_PARSE, "AE-VAL-0001", Severity::Error, "An asset could not be parsed for validation.", Some("inspect_message"), false, false),
    (VAL_NAMING, "AE-VAL-0101", Severity::Error, "An asset name does not match the project pattern.", Some("rename_asset"), false, false),
    (VAL_TEX_BUDGET, "AE-VAL-0202", Severity::Error, "A texture exceeds its maximum dimension.", Some("resize_texture"), true, false),
    (VAL_MAT_BUDGET, "AE-VAL-0203", Severity::Error, "A mesh uses more materials than its budget.", Some("merge_materials"), false, false),
    (VAL_ALBEDO_DARK, "AE-VAL-0301", Severity::Warning, "Albedo is darker than the sRGB range.", Some("adjust_albedo_levels"), true, false),
    (VAL_ALBEDO_BRIGHT, "AE-VAL-0302", Severity::Warning, "Albedo is brighter than the sRGB range.", Some("adjust_albedo_levels"), true, false),
    (VAL_METAL, "AE-VAL-0303", Severity::Warning, "Metalness is not near 0 or 1.", Some("snap_metalness"), true, false),
    (VAL_ROUGHNESS, "AE-VAL-0304", Severity::Warning, "Roughness is flat.", Some("vary_roughness"), false, false),
    (VAL_BAKED, "AE-VAL-0305", Severity::Warning, "Albedo luminance tracks the surface normal, which usually means baked lighting.", Some("delight_albedo"), false, false),
    (VAL_MANIFOLD, "AE-VAL-0401", Severity::Warning, "A mesh has non-manifold edges.", Some("close_mesh"), false, false),
    (VAL_DEGENERATE, "AE-VAL-0402", Severity::Error, "A mesh has degenerate triangles.", Some("drop_degenerate_tris"), true, false),
    (VAL_SCALE, "AE-VAL-0403", Severity::Error, "A mesh extent is outside the project scale range.", Some("rescale_to_meters"), true, false),
    (VAL_UP_AXIS, "AE-VAL-0404", Severity::Warning, "A mesh's dominant axis is not the project up axis.", Some("rotate_up_axis"), true, false),
    (VAL_LODS, "AE-VAL-0405", Severity::Warning, "A mesh has fewer LOD levels than the budget.", Some("generate_lods"), true, false),
    (VAL_UNUSED, "AE-VAL-0501", Severity::Warning, "A texture or material is not referenced.", Some("review_unused"), false, false),
}

const CODE_COUNT: usize = BASE_CODES.len() + VALIDATE_CODES.len();

const fn concat_codes() -> [CodeInfo; CODE_COUNT] {
    let mut out = [BASE_CODES[0]; CODE_COUNT];
    let mut i = 0;
    while i < BASE_CODES.len() {
        out[i] = BASE_CODES[i];
        i += 1;
    }
    let mut j = 0;
    while j < VALIDATE_CODES.len() {
        out[i] = VALIDATE_CODES[j];
        i += 1;
        j += 1;
    }
    out
}

const CODE_TABLE: [CodeInfo; CODE_COUNT] = concat_codes();

/// Every code the pipeline may emit, in catalog order.
pub const CODES: &[CodeInfo] = &CODE_TABLE;

/// Catalog document id written to `docs/diag/codes.json`.
pub const CATALOG_SCHEMA: &str = "aether.diag.catalog.v1";

/// C4 import presets and reimport. Kept out of the `codes!` table so AE-VAL rows can land beside it.
pub const UNKNOWN_PRESET: CodeInfo = CodeInfo {
    code: "AE-IMP-0303",
    severity: Severity::Warning,
    summary: "The named import preset is not in the catalog. The type default was used.",
    docs: "docs/diag/codes.json#AE-IMP-0303",
    fix_kind: Some("pick_import_preset"),
    fix_auto: false,
    reserved: false,
};

/// An import setting had the wrong type or an out-of-range value.
pub const BAD_IMPORT_SETTING: CodeInfo = CodeInfo {
    code: "AE-IMP-0304",
    severity: Severity::Error,
    summary: "An import setting has the wrong type or an out-of-range value.",
    docs: "docs/diag/codes.json#AE-IMP-0304",
    fix_kind: Some("reset_import_setting"),
    fix_auto: false,
    reserved: false,
};

/// A v1 sidecar was migrated. The asset id and cook keys were kept.
pub const META_MIGRATED: CodeInfo = CodeInfo {
    code: "AE-IMP-0305",
    severity: Severity::Info,
    summary: "An older .aether.meta schema was migrated. The asset id, settings, and editor overrides were kept.",
    docs: "docs/diag/codes.json#AE-IMP-0305",
    fix_kind: None,
    fix_auto: false,
    reserved: false,
};

/// A project preset file could not be read. The built-in preset was used.
pub const PRESET_UNREADABLE: CodeInfo = CodeInfo {
    code: "AE-IMP-0306",
    severity: Severity::Warning,
    summary: "A project import preset file could not be read. The built-in preset was used.",
    docs: "docs/diag/codes.json#AE-IMP-0306",
    fix_kind: Some("fix_preset_json"),
    fix_auto: false,
    reserved: false,
};

/// C4 codes, in catalog order. [`iter_codes`] yields [`CODES`] and then this block.
pub const IMPORT_PRESET_CODES: &[CodeInfo] = &[
    UNKNOWN_PRESET,
    BAD_IMPORT_SETTING,
    META_MIGRATED,
    PRESET_UNREADABLE,
];

// C5 game-ready gate. Own block so AE-GEN stays out of BASE_CODES and VALIDATE_CODES.
codes! {
    GAMEREADY_CODES;
    (GEN_SCALE, "AE-GEN-0101", Severity::Error, "A mesh is outside its class size range.", Some("normalize_mesh"), true, false),
    (GEN_UP, "AE-GEN-0102", Severity::Warning, "A mesh up axis is not the project up axis.", Some("rotate_up_axis"), true, false),
    (GEN_PIVOT, "AE-GEN-0103", Severity::Warning, "A mesh pivot is not at the base center.", Some("recenter_pivot"), true, false),
    (GEN_DEGENERATE, "AE-GEN-0201", Severity::Error, "Game-ready topology found degenerate or zero-area triangles.", Some("drop_degenerate_tris"), true, false),
    (GEN_NONMANIFOLD, "AE-GEN-0202", Severity::Warning, "Game-ready topology found non-manifold edges.", Some("close_mesh"), false, false),
    (GEN_FLIPPED, "AE-GEN-0203", Severity::Warning, "A mesh has a high flipped-normal ratio.", Some("recompute_normals"), true, false),
    (GEN_TRI_BUDGET, "AE-GEN-0204", Severity::Error, "A mesh exceeds its class triangle budget.", Some("generate_lods"), true, false),
    (GEN_COLLISION, "AE-GEN-0301", Severity::Warning, "A mesh has no convex collision hull.", Some("build_collision"), true, false),
    (GEN_UV2, "AE-GEN-0410", Severity::Error, "Lightmap UV quality is below the ship threshold.", Some("rebuild_uv2"), false, false),
    (GEN_BAKED, "AE-GEN-0501", Severity::Warning, "Albedo luminance tracks the surface normal, which usually means baked lighting.", Some("delight_albedo"), false, false),
    (GEN_BONES, "AE-GEN-0601", Severity::Warning, "A rig bone count is outside the character budget.", Some("review_rig"), false, false),
    (GEN_HUMANOID, "AE-GEN-0602", Severity::Warning, "Humanoid bone-map coverage is below 0.95.", Some("map_humanoid"), false, false),
    (GEN_ZERO_WEIGHT, "AE-GEN-0603", Severity::Warning, "A rig has vertices with zero skin weights.", Some("paint_weights"), false, false),
}

// Level greybox. Own block so AE-LVL stays out of the asset-pipeline tables.
codes! {
    LEVEL_CODES;
    (LVL_PARSE, "AE-LVL-0001", Severity::Error, "The level brief failed schema or field checks.", Some("inspect_message"), false, false),
    (LVL_OBJECTIVE, "AE-LVL-0002", Severity::Error, "An objective is not reachable from the player spawn.", Some("connect_space"), false, false),
    (LVL_UNREACHABLE, "AE-LVL-0003", Severity::Error, "A space is not reachable from the player spawn.", Some("connect_space"), false, false),
    (LVL_TIME, "AE-LVL-0004", Severity::Error, "The critical path time is outside the traverse target.", Some("adjust_critical_path"), false, false),
    (LVL_DOOR, "AE-LVL-0005", Severity::Error, "A doorway is tighter than the player capsule.", Some("widen_doorway"), false, false),
    (LVL_CORRIDOR, "AE-LVL-0006", Severity::Error, "A corridor or choke is tighter than the player capsule.", Some("widen_corridor"), false, false),
    (LVL_CEILING, "AE-LVL-0007", Severity::Error, "A ceiling is lower than the player can stand or crouch.", Some("raise_ceiling"), false, false),
    (LVL_COVER, "AE-LVL-0008", Severity::Warning, "Cover pieces are closer or farther apart than the spacing band.", Some("space_cover"), false, false),
    (LVL_SIGHT, "AE-LVL-0009", Severity::Warning, "A space sightline is longer than the brief allows.", Some("break_sightline"), false, false),
    (LVL_SPAWN, "AE-LVL-0010", Severity::Error, "A spawn has line of sight to another spawn.", Some("block_spawn_sightline"), false, false),
    (LVL_PACING, "AE-LVL-0011", Severity::Warning, "Encounter intensity jumps between adjacent beats.", Some("ease_pacing"), false, false),
}

// Native binary FBX (7.1–7.7). Own block so these rows stay out of BASE_CODES.
codes! {
    FBX_BINARY_CODES;
    (FBX_TRUNCATED, "AE-IMP-0610", Severity::Error, "A binary FBX file ended before its node table was complete.", Some("reexport_mesh"), false, false),
    (FBX_CORRUPT, "AE-IMP-0611", Severity::Error, "A binary FBX node record or array is inconsistent.", Some("reexport_mesh"), false, false),
    (FBX_UNSUPPORTED, "AE-IMP-0612", Severity::Error, "This binary FBX version is outside 7.1 through 7.7. Import falls back to Blender.", Some("install_blender"), false, false),
    (FBX_INFLATE, "AE-IMP-0613", Severity::Error, "A zlib-compressed FBX array could not be inflated.", Some("reexport_mesh"), false, false),
}

// Asset graph. AE-REF-0001 stays in BASE_CODES; this block is the rest of the area.
codes! {
    REF_CODES;
    (REF_ORPHAN, "AE-REF-0002", Severity::Warning, "An asset has no dependents.", Some("review_unused"), false, false),
    (REF_CYCLE, "AE-REF-0003", Severity::Error, "Asset dependencies form a cycle.", Some("inspect_message"), false, false),
    (REF_DUPLICATE, "AE-REF-0004", Severity::Error, "Two sidecars share one asset id.", Some("inspect_message"), false, false),
    (REF_UNRESOLVED, "AE-REF-0005", Severity::Warning, "A path reference was not given a guid because it does not resolve.", Some("restore_reference"), false, false),
    (REF_ROLLBACK, "AE-REF-0006", Severity::Error, "A move was rolled back after a write failed.", Some("check_path"), false, false),
    (REF_UNKEYED, "AE-REF-0007", Severity::Warning, "A content-library entry has no .aether.meta UUID.", Some("check_path"), false, false),
    (REF_PARSE, "AE-REF-0008", Severity::Warning, "A scene, material, or sidecar could not be parsed.", Some("inspect_message"), false, false),
    (REF_UNKNOWN, "AE-REF-0009", Severity::Error, "The asset id or path is not in the graph.", Some("check_path"), false, false),
}

// Sound bank, mix bus, loudness, and adaptive music validation (aether-soundbank).
// Own block so AE-SND stays isolated from earlier areas.
codes! {
    SOUNDBANK_CODES;
    (SND_PARSE, "AE-SND-0001", Severity::Error, "The sound bank, mix bus, or adaptive music JSON could not be parsed.", Some("fix_soundbank_json"), false, false),
    (SND_UNSUPPORTED_VERSION, "AE-SND-0002", Severity::Error, "The sound bank schema version is not supported by this loader.", Some("upgrade_soundbank_schema"), false, false),
    (SND_MISSING_DEPENDENCY, "AE-SND-0003", Severity::Error, "A declared sound bank dependency is missing or below the required version.", Some("restore_bank_dependency"), false, false),
    (SND_CIRCULAR_DEPENDENCY, "AE-SND-0004", Severity::Error, "Sound bank dependencies form a cycle.", Some("break_bank_cycle"), false, false),
    (SND_DUPLICATE_ID, "AE-SND-0005", Severity::Error, "Two audio entries in the same namespace share an id.", Some("deduplicate_audio_id"), false, false),
    (SND_MISSING_ASSET, "AE-SND-0101", Severity::Error, "A referenced audio file is missing or its relative path is invalid.", Some("restore_audio_file"), false, false),
    (SND_LOOP_OUT_OF_RANGE, "AE-SND-0102", Severity::Error, "A sound's loop points are inverted or exceed the asset frame count.", Some("clamp_loop_points"), true, false),
    (SND_CIRCULAR_CONTAINER, "AE-SND-0103", Severity::Error, "Audio container child references form a cycle.", Some("break_container_cycle"), false, false),
    (SND_UNRESOLVED_REF, "AE-SND-0104", Severity::Error, "An audio event, container, sound, snapshot, or music item references an unknown id.", Some("restore_audio_ref"), false, false),
    (SND_INVALID_RANGE, "AE-SND-0105", Severity::Error, "An audio gain, pitch, distance, spread, weight, or timing range is non-finite or invalid.", Some("repair_audio_range"), true, false),
    (SND_EMPTY_CONTAINER, "AE-SND-0106", Severity::Warning, "An audio container has no playable children or no positive-weight variations.", Some("populate_container"), false, false),
    (SND_VOICE_BUDGET, "AE-SND-0107", Severity::Warning, "A configured voice limit is zero or exceeds the studio voice budget.", Some("adjust_voice_limit"), false, false),
    (SND_BUS_CYCLE, "AE-SND-0201", Severity::Error, "Mix bus hierarchy or auxiliary sends form a routing cycle.", Some("break_bus_cycle"), false, false),
    (SND_MISSING_MASTER_BUS, "AE-SND-0202", Severity::Error, "Mix bus graph has no root master bus or contains a bus whose parent is missing.", Some("add_master_bus"), false, false),
    (SND_INVALID_DUCK_RULE, "AE-SND-0203", Severity::Error, "A sidechain ducking rule references an unknown bus, self-ducks, or has invalid envelope timings.", Some("repair_duck_rule"), false, false),
    (SND_LOUDNESS_OUT_OF_RANGE, "AE-SND-0301", Severity::Warning, "Measured integrated loudness (LUFS) is outside the configured target tolerance.", Some("normalize_bus_loudness"), false, false),
    (SND_TRUE_PEAK_EXCEEDED, "AE-SND-0302", Severity::Error, "Measured true peak (dBTP) exceeds the platform ceiling.", Some("limit_true_peak"), false, false),
    (SND_LRA_EXCEEDED, "AE-SND-0303", Severity::Warning, "Measured loudness range (LRA) exceeds the dynamic range budget.", Some("compress_dynamic_range"), false, false),
    (SND_INVALID_TIMING, "AE-SND-0401", Severity::Error, "A music segment or quantization rule has invalid BPM, time signature, bar count, or cue positions.", Some("repair_music_timing"), false, false),
    (SND_INVALID_CURVE, "AE-SND-0402", Severity::Error, "An RTPC, attenuation, or stem volume curve is empty, non-finite, or not monotonically ordered.", Some("repair_rtpc_curve"), true, false),
}

/// Every registered code: the shared table, presets, binary FBX, game-ready, level greybox, asset graph, then soundbank.
pub fn iter_codes() -> impl Iterator<Item = &'static CodeInfo> {
    CODES
        .iter()
        .chain(IMPORT_PRESET_CODES.iter())
        .chain(FBX_BINARY_CODES.iter())
        .chain(GAMEREADY_CODES.iter())
        .chain(LEVEL_CODES.iter())
        .chain(REF_CODES.iter())
        .chain(SOUNDBANK_CODES.iter())
}

/// Look up `code`.
///
/// shortcut: linear scan, fine under a few hundred codes; index if the table grows past that.
pub fn code_info(code: &str) -> Option<&'static CodeInfo> {
    iter_codes().find(|info| info.code == code)
}

/// Look up `code`, or [`UnknownCode`] when it was never registered.
pub fn require_code(code: &str) -> Result<&'static CodeInfo, UnknownCode> {
    code_info(code).ok_or_else(|| UnknownCode {
        code: code.to_string(),
    })
}

/// The `'static` fix kind registered on some code, if `kind` is one of them.
pub fn fix_kind(kind: &str) -> Option<&'static str> {
    iter_codes().find_map(|info| info.fix_kind.filter(|k| *k == kind))
}

/// Pretty JSON catalog. Byte-identical to `docs/diag/codes.json`.
pub fn catalog_pretty() -> String {
    let codes: Vec<serde_json::Value> = iter_codes()
        .map(|info| {
            serde_json::json!({
                "area": info.area(),
                "code": info.code,
                "docs": info.docs,
                "fix_auto": info.fix_auto,
                "fix_kind": info.fix_kind,
                "reserved": info.reserved,
                "severity": info.severity,
                "summary": info.summary,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "codes": codes,
        "schema": CATALOG_SCHEMA,
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("catalog json");
    text.push('\n');
    text
}
