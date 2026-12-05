//! Typed import results. [`import_asset`](super::import_asset) is unchanged.

use super::{import_asset, ImportOptions, ImportedScene, MAX_IMAGE_DIM};
use aether_diag::codes::{self, CodeInfo};
pub use aether_diag::{Diagnostic, Report, Severity};
use aether_render::IndexedMesh;
use glam::Vec3;
use std::path::Path;

/// Map a legacy importer string onto a registered code. First match wins.
pub fn classify_import_error(message: &str) -> CodeInfo {
    let hit = |pat: &str| message.contains(pat);
    if message.starts_with("AE-IMP-0304") || hit("import setting") {
        return codes::BAD_IMPORT_SETTING;
    }
    if message.starts_with("AE-IMP-0301") || hit("reimport kept override") {
        return codes::IMPORT_OVERRIDE;
    }
    // The unsupported-extension sentence lists every legal suffix, so it must win
    // before any format token that sentence also contains.
    if hit("refused encrypted") {
        return codes::DRM;
    }
    if hit("unsupported extension") {
        return codes::UNKNOWN_EXT;
    }
    if hit("Blender binary not found") {
        return codes::BLENDER_MISSING;
    }
    if hit("blender_export_headless.py not found") {
        return codes::BLENDER_SCRIPT;
    }
    if hit("failed to launch Blender") || (hit("Blender") && hit("export failed")) {
        return codes::BLENDER_FAILED;
    }
    if hit("file is empty") || hit("(0 bytes") || hit("zero bytes") || hit("invalid empty") {
        return codes::EMPTY_FILE;
    }
    if hit("exceed max") || hit("exceeds cap") {
        return codes::OVERSIZED_TEXTURE;
    }
    if hit("read image ") {
        return codes::MISSING_TEXTURE;
    }
    // When the optional glTF validator is installed it reports a missing
    // external file before the importer does, in its own wording.
    if hit("IO_ERROR") && hit("Resource not found") {
        return if hit(".bin)") {
            codes::MISSING_BUFFER
        } else {
            codes::MISSING_TEXTURE
        };
    }
    if hit("read glTF buffer") {
        return codes::MISSING_BUFFER;
    }
    if hit("accessor") && (hit("out of bounds") || hit("must be a non-negative")) {
        return codes::BAD_ACCESSOR;
    }
    if hit("empty meshes") || hit("no primitive with POSITION") || hit("no triangle meshes found") {
        return codes::NO_MESH;
    }
    if hit("URI")
        || hit("base64")
        || hit("backslash not allowed")
        || hit("absolute path denied")
        || hit("path traversal")
        || hit("null byte")
    {
        return codes::BAD_URI;
    }
    if hit("meshopt") || hit("EXT_meshopt") {
        return codes::MESHOPT;
    }
    if hit("MAX_INSTANCES") {
        return codes::TOO_MANY_PRIMS;
    }
    if hit("no legal meshes") {
        return codes::EMPTY_PACK;
    }
    if hit("audio") {
        return codes::AUDIO;
    }
    if hit("OBJ ") || hit("read MTL") || hit("MTL ") {
        return codes::OBJ;
    }
    if message.starts_with(codes::FBX_TRUNCATED.code) {
        return codes::FBX_TRUNCATED;
    }
    if message.starts_with(codes::FBX_CORRUPT.code) {
        return codes::FBX_CORRUPT;
    }
    if message.starts_with(codes::FBX_UNSUPPORTED.code) {
        return codes::FBX_UNSUPPORTED;
    }
    if message.starts_with(codes::FBX_INFLATE.code) {
        return codes::FBX_INFLATE;
    }
    if hit("FBX") || hit("Geometry blocks") {
        return codes::FBX;
    }
    if hit("from STL") || hit("read STL") {
        return codes::STL;
    }
    if hit("read PLY") || hit("valid PLY") || hit("PLY '") {
        return codes::PLY;
    }
    if hit("TrenchBroom") || hit("LDtk") || hit("Tiled") {
        return codes::LEVEL;
    }
    if hit("invalid glTF JSON") || hit("JSON chunk") {
        return codes::GLTF_JSON;
    }
    if hit("invalid GLB") || hit("truncated header") || hit("first chunk is not JSON") {
        return codes::GLTF_CONTAINER;
    }
    if hit("out of bounds") {
        return codes::GLTF_INDEX;
    }
    if hit("invalid glTF") || hit("parse glTF") || hit("parse decoded") {
        return codes::GLTF_CONTAINER;
    }
    if hit("decode error")
        || hit("unsupported image")
        || hit("unsupported PNG")
        || hit("unsupported TGA")
        || hit("unsupported BMP")
        || hit("TGA header")
        || hit("invalid BMP")
        || hit("KTX2")
        || hit("WebP")
        || hit("OpenEXR")
        || hit("HDR decode")
    {
        return codes::IMAGE_DECODE;
    }
    if hit("does not exist") || hit("not found") || hit("directory not found") {
        return codes::MISSING_PATH;
    }
    if hit("read ") {
        return codes::READ_FAILED;
    }
    codes::OTHER
}

/// A parsed scene, when the legacy importer produced one, plus every diagnostic.
///
/// `report.ok` is false when any diagnostic is an error. Warnings are included on success.
#[derive(Clone, Debug)]
pub struct ImportDiag {
    /// `None` when [`import_asset`](super::import_asset) returned an error string.
    pub scene: Option<ImportedScene>,
    /// Always set. Empty and `ok` when the import is clean.
    pub report: Report,
}

/// Import `path` and classify every failure and warning.
///
/// The legacy importer's string errors become the report and leave `scene` empty.
/// When that importer returns a scene, this still audits it and returns the scene
/// with those diagnostics. `asset` is the path that was passed in.
pub fn import_asset_diag(path: &Path, options: &ImportOptions) -> ImportDiag {
    match import_asset(path, options) {
        Err(message) => {
            // Import presets refuse an out-of-range texture cap before any scene
            // exists. When that cap is one cook cannot encode at all, report the
            // specific BC-target code with its suggested size, not the generic
            // bad-setting code.
            let asset = path.display().to_string();
            let specific = bc_target_diagnostic(options.max_texture_dim, &asset)
                .filter(|d| d.severity == Severity::Error);
            ImportDiag {
                scene: None,
                report: Report::single(
                    specific.unwrap_or_else(|| diagnose_message(path, &message)),
                ),
            }
        }
        Ok(scene) => {
            let diagnostics = audit_scene(path, options, &scene);
            ImportDiag {
                scene: Some(scene),
                report: Report::from_diagnostics(diagnostics),
            }
        }
    }
}

fn diagnose_message(path: &Path, message: &str) -> Diagnostic {
    let info = classify_import_error(message);
    let mut diagnostic = Diagnostic::new(&info, message).with_asset(path.display().to_string());
    if let Some(span) = span_of(message) {
        if info.code == codes::MISSING_TEXTURE.code {
            diagnostic = diagnostic.with_fix_args(serde_json::json!({ "path": span }));
        }
        diagnostic = diagnostic.with_span(span);
    }
    if info.code == codes::OVERSIZED_TEXTURE.code {
        diagnostic = diagnostic.with_fix_args(serde_json::json!({ "max_px": MAX_IMAGE_DIM }));
    }
    diagnostic
}

/// shortcut: splits on ": ", so a path that itself contains ": " loses its span.
fn span_of(message: &str) -> Option<String> {
    if let Some(rest) = message.strip_prefix("read image ") {
        return nonempty(rest.split(':').next()?.trim());
    }
    // glTF validator wording: "... IO_ERROR: Resource not found (missing.png)."
    if let Some((_, rest)) = message.split_once("Resource not found (") {
        return nonempty(rest.split(')').next()?.trim());
    }
    if message.contains("exceed max") || message.contains("exceeds cap") {
        if let Some((head, _)) = message.split_once(" (") {
            return nonempty(head.trim());
        }
    }
    if message.contains("accessor") {
        if let Some(rest) = message.split(": ").nth(1) {
            return nonempty(rest.split(" index").next()?.trim());
        }
    }
    None
}

fn nonempty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// Cook encodes BC by padding each side up to a multiple of 4 (`pad_to_multiple_of_4_rgba8`
/// in the cook binary, `div_ceil(4)` in `asset_cook`). It errors only for a zero side or when
/// that pad or the padded RGBA byte count overflows. `max_texture_dim == 0` is "no cap", not a size.
fn bc_target_diagnostic(dim: u32, asset: &str) -> Option<Diagnostic> {
    if dim == 0 {
        return None;
    }
    let args_for =
        |suggested: u32| serde_json::json!({ "suggested": suggested, "texture_dim": dim });
    // A power-of-two side can still overflow the padded RGBA allocation (2^31 and above).
    if cook_rejects_bc_target(dim) {
        return Some(
            Diagnostic::new(
                &codes::BC_TARGET_OVERFLOW,
                format!(
                    "BC texture target {dim} overflows cook's 4-pixel pad or RGBA byte count; use 2048"
                ),
            )
            .with_asset(asset)
            .with_fix_args(args_for(2048)),
        );
    }
    if dim.is_power_of_two() {
        return None;
    }
    let suggested = dim.checked_next_power_of_two().unwrap_or(dim);
    Some(
        Diagnostic::new(
            &codes::NPOT_BC_TARGET,
            format!(
                "BC texture target {dim} is not a power of two; cook can encode it (pad to a multiple of 4). Prefer {suggested}"
            ),
        )
        .with_asset(asset)
        .with_fix_args(args_for(suggested)),
    )
}

/// Same failure conditions as `pad_to_multiple_of_4_rgba8` for a square of side `dim`.
fn cook_rejects_bc_target(dim: u32) -> bool {
    let Some(padded) = dim.max(4).checked_next_multiple_of(4) else {
        return true;
    };
    (padded as usize)
        .checked_mul(padded as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .is_none()
}

fn audit_scene(path: &Path, options: &ImportOptions, scene: &ImportedScene) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let asset = path.display().to_string();
    if let Some(diagnostic) = bc_target_diagnostic(options.max_texture_dim, &asset) {
        out.push(diagnostic);
    }
    for (index, part) in scene.parts.iter().enumerate() {
        if part
            .mesh
            .vertices
            .iter()
            .any(|v| v.normal.iter().any(|c| !c.is_finite()))
        {
            out.push(
                Diagnostic::new(
                    &codes::NAN_NORMALS,
                    format!("non-finite normals on part {index} ({})", part.name),
                )
                .with_asset(asset.clone())
                .with_span(format!("part[{index}].normal")),
            );
        }
        if let Some(tri) = first_degenerate(&part.mesh) {
            out.push(
                Diagnostic::new(
                    &codes::ZERO_AREA_TRIS,
                    format!("zero-area triangles on part {index} ({})", part.name),
                )
                .with_asset(asset.clone())
                .with_span(format!("part[{index}].triangle[{tri}]")),
            );
        }
    }
    out
}

fn first_degenerate(mesh: &IndexedMesh) -> Option<usize> {
    // shortcut: absolute area² cutoff, misses huge-world slivers; use a relative epsilon if those false-negative.
    const MIN_AREA2: f32 = 1e-12;
    for (index, tri) in mesh.indices.chunks(3).enumerate() {
        let Ok([i0, i1, i2]) = <[u32; 3]>::try_from(tri) else {
            continue;
        };
        let Some(a) = mesh.vertices.get(i0 as usize) else {
            continue;
        };
        let Some(b) = mesh.vertices.get(i1 as usize) else {
            continue;
        };
        let Some(c) = mesh.vertices.get(i2 as usize) else {
            continue;
        };
        let area2 = (Vec3::from_array(b.position) - Vec3::from_array(a.position))
            .cross(Vec3::from_array(c.position) - Vec3::from_array(a.position))
            .length_squared();
        if area2 <= MIN_AREA2 {
            return Some(index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};

    const AUDIT_ONLY: &[&str] = &["AE-IMP-0401", "AE-IMP-0402", "AE-IMP-0403", "AE-IMP-0404"];

    #[test]
    fn classifier_maps_legacy_strings() {
        let cases = [
            ("refused encrypted/editor-native package 'a.uasset'", "AE-IMP-0001"),
            ("asset path does not exist: hero.stl", "AE-IMP-0002"),
            ("unsupported extension '.abc' for note.abc; supported legal exports: .gltf, .map, .ldtk", "AE-IMP-0003"),
            ("invalid empty glTF/GLB 'a.gltf' (0 bytes, no mesh data)", "AE-IMP-0004"),
            ("read hero.stl: permission denied", "AE-IMP-0005"),
            ("no legal meshes (.gltf/.glb/.obj) or textures found in pack", "AE-IMP-0006"),
            ("Blender binary not found to transcode fbx 'a.fbx'", "AE-IMP-0101"),
            ("scripts/blender_export_headless.py not found for fbx transcode", "AE-IMP-0102"),
            ("Blender fbx export failed for 'a.fbx' (invalid/corrupt fbx)", "AE-IMP-0103"),
            ("invalid GLB 'a.glb': truncated header (10 bytes)", "AE-IMP-0201"),
            ("invalid glTF JSON 'a.gltf': expected value", "AE-IMP-0202"),
            ("invalid glTF 'a.gltf': mesh 0 primitive 0 attribute POSITION accessor index 5 out of bounds (len=0)", "AE-IMP-0203"),
            ("invalid glTF 'a.gltf': empty meshes array (no triangle meshes found)", "AE-IMP-0204"),
            ("backslash not allowed in external URI 'a\\b'", "AE-IMP-0205"),
            ("read image textures/missing.png: No such file or directory (os error 2)", "AE-IMP-0206"),
            ("EXT_meshopt_compression count must be > 0", "AE-IMP-0207"),
            ("imported glTF exceeds MAX_INSTANCES (64) primitives", "AE-IMP-0208"),
            ("invalid glTF 'a.gltf': node 0 mesh index 3 out of bounds (len=1)", "AE-IMP-0209"),
            ("read glTF buffer buffers/a.bin: No such file or directory", "AE-IMP-0210"),
            ("AE-IMP-0301: reimport kept override 'scale'", "AE-IMP-0301"),
            ("PNG decode error: dimensions 100000x100000 exceed max 16384", "AE-IMP-0302"),
            ("JPEG decode error: bad marker", "AE-IMP-0310"),
            ("audio file not found: voice.wav", "AE-IMP-0501"),
            ("OBJ hero.obj contains no faces or vertices", "AE-IMP-0601"),
            ("no valid Geometry blocks found in ASCII FBX hero.fbx", "AE-IMP-0602"),
            ("AE-IMP-0610: binary FBX truncated at 4", "AE-IMP-0610"),
            ("AE-IMP-0611: corrupt binary FBX at 30: node end offset out of range", "AE-IMP-0611"),
            ("AE-IMP-0612: unsupported binary FBX version 6100", "AE-IMP-0612"),
            ("AE-IMP-0613: binary FBX deflate failed at 80: zlib array did not inflate", "AE-IMP-0613"),
            ("no triangles parsed from STL hero.stl", "AE-IMP-0603"),
            ("'hero.ply' is not a valid PLY file", "AE-IMP-0604"),
            ("invalid LDtk JSON level.ldtk: eof", "AE-IMP-0605"),
            ("the importer gave up", "AE-IMP-0900"),
        ];
        for (message, code) in cases {
            assert_eq!(classify_import_error(message).code, code, "{message}");
            assert!(!classify_import_error(message).reserved);
        }
        let covered: std::collections::HashSet<&str> =
            cases.iter().map(|(_, code)| *code).collect();
        for info in aether_diag::CODES {
            // Only import codes come out of the import classifier; validation,
            // cook and generation codes are raised by their own crates.
            if info.reserved || AUDIT_ONLY.contains(&info.code) || !info.code.starts_with("AE-IMP-")
            {
                continue;
            }
            assert!(
                covered.contains(info.code),
                "no legacy sample for {}",
                info.code
            );
        }
    }

    #[test]
    fn import_asset_still_returns_string_errors() {
        let dir = Scratch::new("string_api");
        let path = dir.path().join("pack.uasset");
        fs::write(&path, b"not a legal export").unwrap();
        let err = import_asset(&path, &ImportOptions::default()).unwrap_err();
        assert!(err.contains("refused encrypted"), "{err}");
    }

    #[test]
    fn diag_ok_on_clean_triangle() {
        let dir = Scratch::new("clean");
        let path = dir.path().join("tri.obj");
        fs::write(&path, TRI_OBJ).unwrap();
        let outcome = import_asset_diag(&path, &ImportOptions::default());
        assert!(outcome.report.ok);
        assert!(outcome.report.diagnostics.is_empty());
        assert!(outcome.scene.unwrap().total_triangles >= 1);
    }

    #[test]
    fn broken_fixtures_yield_exact_codes() {
        let dir = Scratch::new("fixtures");

        let drm = dir.path().join("pack.uasset");
        fs::write(&drm, b"drm").unwrap();
        let found = one_finding(
            &drm,
            &ImportOptions::default(),
            "AE-IMP-0001",
            "export_legal",
            Severity::Error,
            false,
        );
        assert!(!found.fix.as_ref().unwrap().auto);

        let unknown = dir.path().join("note.abc");
        fs::write(&unknown, b"abc").unwrap();
        one_finding(
            &unknown,
            &ImportOptions::default(),
            "AE-IMP-0003",
            "convert_to_gltf",
            Severity::Error,
            false,
        );

        let bad = write_bad_accessor(dir.path());
        let found = one_finding(
            &bad,
            &ImportOptions::default(),
            "AE-IMP-0203",
            "reexport_gltf",
            Severity::Error,
            false,
        );
        assert!(
            found.span.as_deref().unwrap().contains("accessor"),
            "{found:?}"
        );

        let missing_dir = dir.path().join("missing_tex");
        fs::create_dir_all(&missing_dir).unwrap();
        let missing = write_triangle_gltf(&missing_dir, Some("missing.png"));
        let found = one_finding(
            &missing,
            &ImportOptions::default(),
            "AE-IMP-0206",
            "restore_texture",
            Severity::Error,
            false,
        );
        assert!(
            found.span.as_deref().unwrap().contains("missing.png"),
            "{found:?}"
        );

        let huge_dir = dir.path().join("huge_tex");
        fs::create_dir_all(&huge_dir).unwrap();
        fs::write(huge_dir.join("huge.png"), oversized_png(16_385, 1)).unwrap();
        let huge = write_triangle_gltf(&huge_dir, Some("huge.png"));
        let found = one_finding(
            &huge,
            &ImportOptions::default(),
            "AE-IMP-0302",
            "resize_texture",
            Severity::Error,
            false,
        );
        assert!(found.fix.as_ref().unwrap().auto);
        assert!(
            found.span.as_deref().unwrap().contains("huge.png"),
            "{found:?}"
        );
        assert_eq!(found.fix.as_ref().unwrap().args["max_px"], MAX_IMAGE_DIM);

        let nan = dir.path().join("nan.obj");
        fs::write(&nan, NAN_OBJ).unwrap();
        let found = one_finding(
            &nan,
            &ImportOptions::default(),
            "AE-IMP-0401",
            "recompute_normals",
            Severity::Error,
            true,
        );
        assert!(found.fix.as_ref().unwrap().auto);
        assert_eq!(found.span.as_deref(), Some("part[0].normal"));

        let flat = dir.path().join("flat.obj");
        fs::write(&flat, ZERO_OBJ).unwrap();
        let found = one_finding(
            &flat,
            &ImportOptions::default(),
            "AE-IMP-0402",
            "drop_degenerate_tris",
            Severity::Error,
            true,
        );
        assert!(found.fix.as_ref().unwrap().auto);
        assert_eq!(found.span.as_deref(), Some("part[0].triangle[0]"));

        let pot = dir.path().join("pot.obj");
        fs::write(&pot, TRI_OBJ).unwrap();
        let opts = ImportOptions {
            max_texture_dim: 1000,
            ..ImportOptions::default()
        };
        let found = one_finding(
            &pot,
            &opts,
            "AE-IMP-0403",
            "set_texture_dim_pot",
            Severity::Warning,
            true,
        );
        assert!(found.fix.as_ref().unwrap().auto);
        assert_eq!(found.fix.as_ref().unwrap().args["suggested"], 1024);
        assert_eq!(found.fix.as_ref().unwrap().args["texture_dim"], 1000);

        let padded = dir.path().join("padded.obj");
        fs::write(&padded, TRI_OBJ).unwrap();
        let opts = ImportOptions {
            max_texture_dim: 1002,
            ..ImportOptions::default()
        };
        let found = one_finding(
            &padded,
            &opts,
            "AE-IMP-0403",
            "set_texture_dim_pot",
            Severity::Warning,
            true,
        );
        assert_eq!(found.fix.as_ref().unwrap().args["suggested"], 1024);

        let overflow = dir.path().join("overflow.obj");
        fs::write(&overflow, TRI_OBJ).unwrap();
        let opts = ImportOptions {
            max_texture_dim: 1 << 31,
            ..ImportOptions::default()
        };
        let found = one_finding(
            &overflow,
            &opts,
            "AE-IMP-0404",
            "set_texture_dim_pot",
            Severity::Error,
            false,
        );
        assert!(!found.fix.as_ref().unwrap().auto);
        assert_eq!(found.fix.as_ref().unwrap().args["suggested"], 2048);
    }

    fn one_finding(
        path: &Path,
        options: &ImportOptions,
        code: &str,
        fix_kind: &str,
        severity: Severity,
        expect_scene: bool,
    ) -> Diagnostic {
        let outcome = import_asset_diag(path, options);
        assert_eq!(outcome.scene.is_some(), expect_scene, "{code}");
        let report = &outcome.report;
        assert_eq!(report.ok, severity != Severity::Error, "{code}: {report}");
        assert_eq!(report.schema, aether_diag::SCHEMA);
        assert_eq!(report.diagnostics.len(), 1, "{code}: {report}");
        let diagnostic = report.diagnostics[0].clone();
        assert_eq!(diagnostic.code, code, "{diagnostic}");
        assert_eq!(diagnostic.severity, severity);
        let asset = path.display().to_string();
        assert_eq!(diagnostic.asset.as_deref(), Some(asset.as_str()));
        assert_eq!(diagnostic.fix.as_ref().map(|fix| fix.kind), Some(fix_kind));
        diagnostic
    }

    fn write_bad_accessor(dir: &Path) -> PathBuf {
        let path = dir.join("bad_accessor.gltf");
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "meshes": [{"primitives": [{"attributes": {"POSITION": 5}}]}],
        });
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        path
    }

    fn write_triangle_gltf(dir: &Path, image_uri: Option<&str>) -> PathBuf {
        let mut bin = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        fs::write(dir.join("tri.bin"), &bin).unwrap();
        let mut doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"uri": "tri.bin", "byteLength": bin.len()}],
            "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0.0, 0.0, 0.0],
                "max": [1.0, 1.0, 0.0]
            }],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        });
        if let Some(uri) = image_uri {
            doc["images"] = serde_json::json!([{ "uri": uri }]);
        }
        let path = dir.join("scene.gltf");
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        path
    }

    fn oversized_png(width: u32, height: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixels = vec![0u8; width as usize * height as usize * 4];
        writer.write_image_data(&pixels).unwrap();
        drop(writer);
        buf
    }

    const TRI_OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 1 0\nf 1//1 2//1 3//1\n";
    const NAN_OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvn NaN NaN NaN\nf 1//1 2//1 3//1\n";
    const ZERO_OBJ: &str = "v 0 0 0\nv 0 0 0\nv 0 0 0\nvn 0 1 0\nf 1//1 2//1 3//1\n";

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("aether_diag_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
