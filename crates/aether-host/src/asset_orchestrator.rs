//! 1-Click AI Asset-to-Scene Orchestrator with 16 GB VRAM Guard.
//!
//! Chains asset acquisition (`file` | `greybox` | `forge3d_local` | `comfyui_local`) ->
//! optional headless Blender 5.2 normalization -> Khronos `glTF-Validator` + structural
//! check -> `meshopt` LOD0-LOD3 cooking -> persistent `.aether.meta` UUID + Steam/USCO
//! `AiProvenance` sidecar -> transactional `UnifiedScene` import + `parry3d` collider
//! registration, while pausing heavy RT passes under `LOCAL_GPU_JOB_LOCK` and
//! unconditionally restoring them on exit.

use aether_core::asset_meta::{AiProvenance, AssetRegistry};
use aether_core::greybox::{build_greybox_mesh, export_greybox_glb, GreyboxBrush, GreyboxShape};
use aether_render::Renderer;
use serde::{Deserialize, Serialize};

/// Snapshot of heavy ray-tracing toggles paused while a local GPU AI job runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VramGuardSnapshot {
    pub prev_rt_gi: bool,
    pub prev_skylight_samples: u32,
    pub prev_reflection_samples: u32,
    pub paused: bool,
}

/// Pause heavy RT features before running a local GPU generation workload on 16 GB VRAM.
pub fn pause_heavy_rt_for_local_gpu(renderer: &mut Renderer) -> VramGuardSnapshot {
    let prev_rt_gi = renderer.ray_traced_gi();
    let prev_skylight_samples = renderer.ray_traced_skylight_samples();
    let prev_reflection_samples = renderer.ray_traced_reflection_samples();
    let mut paused = false;
    if prev_rt_gi {
        let _ = renderer.set_ray_traced_gi(false);
        paused = true;
    }
    if prev_skylight_samples > 0 {
        let _ = renderer.set_ray_traced_skylight_samples(0);
        paused = true;
    }
    if prev_reflection_samples > 0 {
        let _ = renderer.set_ray_traced_reflections(0);
        paused = true;
    }
    VramGuardSnapshot {
        prev_rt_gi,
        prev_skylight_samples,
        prev_reflection_samples,
        paused,
    }
}

/// Unconditionally restore previously paused RT features after a local GPU job finishes or fails.
pub fn restore_heavy_rt(renderer: &mut Renderer, snap: VramGuardSnapshot) {
    if snap.prev_rt_gi {
        let _ = renderer.set_ray_traced_gi(true);
    }
    if snap.prev_skylight_samples > 0 {
        let _ = renderer.set_ray_traced_skylight_samples(snap.prev_skylight_samples);
    }
    if snap.prev_reflection_samples > 0 {
        let _ = renderer.set_ray_traced_reflections(snap.prev_reflection_samples);
    }
}

/// Key in the provenance record naming a licence restriction on the asset.
pub const LICENSE_RESTRICTION_KEY: &str = "license_restriction";
/// Value of [`LICENSE_RESTRICTION_KEY`] for assets that may not ship commercially.
pub const LICENSE_NON_COMMERCIAL: &str = "non_commercial";

/// True when the provenance record marks the asset as non-commercial.
pub fn provenance_is_non_commercial(p: &AiProvenance) -> bool {
    p.extra.get(LICENSE_RESTRICTION_KEY).and_then(|v| v.as_str()) == Some(LICENSE_NON_COMMERCIAL)
}

/// Build an [`AiProvenance`] sidecar record for an orchestrated asset.
pub fn build_orchestrator_provenance(
    source_kind: &str,
    origin_override: Option<&str>,
    tool_override: Option<&str>,
    prompt: Option<&str>,
) -> AiProvenance {
    let origin = origin_override.unwrap_or(match source_kind {
        "forge3d_local" | "comfyui_local" => "ai_generated",
        "greybox" => "human",
        _ => "human",
    });
    let ai_generated = matches!(origin, "ai_generated" | "ai_assisted" | "hybrid");
    let provider = tool_override
        .map(String::from)
        .unwrap_or_else(|| match source_kind {
            "forge3d_local" => "forge3d_trellis2".to_string(),
            "comfyui_local" => "comfyui_local".to_string(),
            "greybox" => "aether_greybox".to_string(),
            _ => "local_file".to_string(),
        });
    let prompt_hash = prompt.map(|p| {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(p.as_bytes());
        format!("{:x}", h.finalize())
    });
    // The local TRELLIS.2 path renders through nvdiffrast, whose licence is
    // non-commercial. Assets from it carry that restriction until the
    // dependency is replaced, so a shipping check can refuse them.
    let mut extra = std::collections::BTreeMap::new();
    if source_kind == "forge3d_local" || provider == "forge3d_trellis2" {
        extra.insert(
            LICENSE_RESTRICTION_KEY.to_string(),
            serde_json::Value::String(LICENSE_NON_COMMERCIAL.to_string()),
        );
        extra.insert(
            "license_restriction_reason".to_string(),
            serde_json::Value::String(
                "generated with a pipeline that depends on nvdiffrast (non-commercial licence)"
                    .to_string(),
            ),
        );
    }
    AiProvenance {
        extra,
        origin: origin.to_string(),
        ai_generated: Some(ai_generated),
        provider: Some(provider.clone()),
        generator: Some(provider),
        human_authored_ratio: Some(if ai_generated { 0.25 } else { 1.0 }),
        disclose_steam: Some(ai_generated),
        notes: Some("orchestrated via native_ai_orchestrate_asset".to_string()),
        model: None,
        prompt_hash,
        human_edits: Vec::new(),
    }
}

/// Write a greybox shape directly to a `.glb` file in `output_dir` for deterministic orchestration.
pub fn materialize_greybox_glb_file(
    name: &str,
    shape: GreyboxShape,
    output_dir: &std::path::Path,
) -> Result<(std::path::PathBuf, usize), String> {
    std::fs::create_dir_all(output_dir)
        .map_err(|e| format!("failed to create orchestrator output dir: {e}"))?;
    let brush = GreyboxBrush {
        id: name.to_string(),
        shape,
        position: [0.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 0.0],
        snap_grid: 0.0,
        uv_scale: 1.0,
        material: "greybox_grid".to_string(),
    };
    let mesh = build_greybox_mesh(&brush)?;
    let tri_count = mesh.triangle_count();
    let glb = export_greybox_glb(name, &mesh)?;
    let safe_stem: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if safe_stem.is_empty() {
        "orchestrated_asset".to_string()
    } else {
        safe_stem
    };
    let out_path = output_dir.join(format!("{stem}.glb"));
    std::fs::write(&out_path, glb)
        .map_err(|e| format!("failed to write orchestrated GLB '{}': {e}", out_path.display()))?;
    Ok((out_path, tri_count))
}

/// Write or update the `.aether.meta` sidecar with provenance metadata for an orchestrated asset.
pub fn stamp_orchestrated_meta(
    asset_path: &std::path::Path,
    kind: &str,
    provenance: AiProvenance,
) -> Result<aether_core::asset_meta::AssetMeta, String> {
    let mut meta = AssetRegistry::load_or_create_meta(asset_path, kind, None)?;
    meta.ai_provenance = Some(provenance);
    let sidecar = AssetRegistry::sidecar_path(asset_path);
    let bytes = serde_json::to_vec_pretty(&meta)
        .map_err(|e| format!("failed to serialize orchestrated meta: {e}"))?;
    std::fs::write(&sidecar, bytes)
        .map_err(|e| format!("failed to write '{}': {e}", sidecar.display()))?;
    Ok(meta)
}

#[cfg(test)]
mod license_tests {
    use super::*;

    #[test]
    fn local_trellis_output_is_marked_non_commercial() {
        let p = build_orchestrator_provenance("forge3d_local", None, None, Some("a crate"));
        assert!(provenance_is_non_commercial(&p));
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["license_restriction"], "non_commercial");
        let back: AiProvenance = serde_json::from_value(json).unwrap();
        assert!(provenance_is_non_commercial(&back));
    }

    #[test]
    fn other_sources_carry_no_restriction() {
        for kind in ["greybox", "comfyui_local", "local_file"] {
            let p = build_orchestrator_provenance(kind, None, None, None);
            assert!(!provenance_is_non_commercial(&p), "{kind}");
        }
    }
}
