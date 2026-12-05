#!/usr/bin/env python3
"""Deterministic validator for the TARANIS Art Bible & Look-Dev Kit.

Zero external dependencies (Python 3.10+ stdlib only). Checks:
  1. JSON parse & schema versions across all look-dev data and prompt files.
  2. Exact IEC 61966-2-1 hex <-> sRGB u8 <-> linear RGB and WCAG 2.1 luminance.
  3. Usage role registry integrity & world-albedo [30, 240] sRGB gate (AE-VAL-0301/0302).
  4. WCAG 2.1 contrast ratios (including alpha-composited worst-case subtitles).
  5. Machado (2009) full dichromacy simulation (Protanopia, Deuteranopia, Tritanopia):
     simulated contrast >= 4.5:1 and pairwise CIE76 Delta-E >= 15.0.
  6. CinemaPostConfig, AtmosphereConfig, WeatherRenderState, and VolumetricCloudsConfig bounds.
  7. PBR material rules: binary metalness (AE-VAL-0303), non-flat roughness (AE-VAL-0304),
     valid Aether SubstrateBxdfModel & PhotorealMaterialKind, swatch cross-refs.
  8. Exact conformance of style-profile.json and style-profiles/*.json to
     crates/aether-artgen/src/style.rs (aether.artbible.v1).
  9. Concept prompt library cross-references, Aether naming regex (AE-VAL-0101),
     and canon flaw guardrails.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

HEX_RE = re.compile(r"^#[0-9A-Fa-f]{6}$")
AETHER_NAME_RE = re.compile(r"^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$")

VALID_SUBSTRATE_MODELS = {
    "StandardPbr",
    "Clearcoat",
    "SubsurfaceSkin",
    "AnisotropicMetal",
    "MarschnerHair",
    "CharlieCloth",
    "ThinFilmIridescent",
}

VALID_PROCEDURAL_KINDS = {
    "weathered_timber",
    "masonry_stone",
    "reinforced_concrete",
    "corrugated_steel",
    "brushed_steel",
    "ripstop_tactical_fabric",
    "human_skin_pores",
    "burlap_sandbag",
    "wet_asphalt",
}

VALID_PRECIP_KINDS = {"none", "rain", "corrosive_rain", "snow", "sand_ash", "mist"}
VALID_ARTGEN_TILES = {"offset", "hist"}
VALID_ARTGEN_CONVENTIONS = {"opengl", "directx"}

# Machado, Oliveira & Fernandes (2009) full dichromacy (severity=1.0) linear-RGB matrices.
MACHADO_MATRICES: dict[str, list[list[float]]] = {
    "protanopia": [
        [0.152286, 1.052583, -0.204868],
        [0.114503, 0.786281, 0.099216],
        [-0.003882, -0.048116, 1.051998],
    ],
    "deuteranopia": [
        [0.367322, 0.860646, -0.227968],
        [0.280085, 0.672501, 0.047413],
        [-0.011820, 0.042940, 0.968881],
    ],
    "tritanopia": [
        [1.255528, -0.076749, -0.178779],
        [-0.078411, 0.930809, 0.147602],
        [0.004733, 0.691367, 0.303900],
    ],
}

CVD_PALETTE_CHECKS = {
    "protanopia": "ui_hud_protanopia",
    "deuteranopia": "ui_hud_deuteranopia",
    "tritanopia": "ui_hud_tritanopia",
}

FORBIDDEN_POSITIVE_PHRASES = (
    "glowing green nvg",
    "glowing blue nvg",
    "saturn-like ring",
    "bare buffer tube without stock",
)


@dataclass
class ValidationReport:
    errors: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    stats: dict[str, Any] = field(default_factory=dict)

    @property
    def ok(self) -> bool:
        return len(self.errors) == 0

    def error(self, msg: str) -> None:
        self.errors.append(msg)

    def warn(self, msg: str) -> None:
        self.warnings.append(msg)


def hex_to_u8(hex_str: str) -> list[int]:
    h = hex_str[1:]
    return [int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)]


def srgb_ch_to_linear(u8: int) -> float:
    c = u8 / 255.0
    if c <= 0.04045:
        return c / 12.92
    return ((c + 0.055) / 1.055) ** 2.4


def hex_to_linear(hex_str: str) -> list[float]:
    return [srgb_ch_to_linear(c) for c in hex_to_u8(hex_str)]


def relative_luminance(lin: list[float]) -> float:
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]


def contrast_ratio(l1: float, l2: float) -> float:
    hi, lo = (l1, l2) if l1 >= l2 else (l2, l1)
    return (hi + 0.05) / (lo + 0.05)


def composite_srgb_to_linear(fg_hex: str, bg_hex: str, fg_alpha: float) -> list[float]:
    fg = [c / 255.0 for c in hex_to_u8(fg_hex)]
    bg = [c / 255.0 for c in hex_to_u8(bg_hex)]
    out = []
    for i in range(3):
        c = fg[i] * fg_alpha + bg[i] * (1.0 - fg_alpha)
        out.append((c / 12.92) if c <= 0.04045 else (((c + 0.055) / 1.055) ** 2.4))
    return out


def simulate_cvd(lin: list[float], mode: str) -> list[float]:
    m = MACHADO_MATRICES[mode]
    return [
        max(0.0, min(1.0, lin[0] * m[i][0] + lin[1] * m[i][1] + lin[2] * m[i][2]))
        for i in range(3)
    ]


def linear_rgb_to_cielab(lin: list[float]) -> tuple[float, float, float]:
    r, g, b = lin
    x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047
    y = (0.2126729 * r + 0.7151522 * g + 0.0721750 * b) / 1.00000
    z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883

    def f(t: float) -> float:
        return t ** (1.0 / 3.0) if t > 0.008856 else (7.787 * t + 16.0 / 116.0)

    fx, fy, fz = f(x), f(y), f(z)
    return (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))


def cielab_delta_e(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.sqrt((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2)


def load_json(path: Path, report: ValidationReport) -> Any | None:
    if not path.is_file():
        report.error(f"Missing required file: {path}")
        return None
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except Exception as exc:
        report.error(f"Failed to parse JSON {path}: {exc}")
        return None


def check_range(
    val: Any,
    lo: float,
    hi: float,
    label: str,
    report: ValidationReport,
) -> None:
    if not isinstance(val, (int, float)) or not math.isfinite(val):
        report.error(f"{label} must be a finite number, got {val!r}")
        return
    if val < lo or val > hi:
        report.error(f"{label}={val} out of allowed range [{lo}, {hi}]")


def validate_color_profiles(
    data: dict[str, Any], report: ValidationReport
) -> tuple[dict[str, dict[str, Any]], set[str]]:
    swatches_by_id: dict[str, dict[str, Any]] = {}
    lut_ids: set[str] = set()

    if data.get("schema") != "taranis.color_profiles.v1":
        report.error(f"color-profiles.json schema expected 'taranis.color_profiles.v1', got {data.get('schema')!r}")

    usage_roles = data.get("usage_roles")
    if not isinstance(usage_roles, dict) or not usage_roles:
        report.error("color-profiles.json missing non-empty usage_roles registry")
        usage_roles = {}

    albedo_gate = data.get("albedo_gate_srgb", [30, 240])
    if not (isinstance(albedo_gate, list) and len(albedo_gate) == 2 and albedo_gate[0] < albedo_gate[1]):
        report.error(f"Invalid albedo_gate_srgb: {albedo_gate!r}")
        albedo_gate = [30, 240]

    palettes = data.get("palettes", [])
    if not isinstance(palettes, list) or not palettes:
        report.error("color-profiles.json has no palettes")
        return swatches_by_id, lut_ids

    palettes_by_id: dict[str, dict[str, Any]] = {}
    for pal in palettes:
        pid = pal.get("id", "<missing>")
        if pid in palettes_by_id:
            report.error(f"Duplicate palette id: {pid}")
        palettes_by_id[pid] = pal

        swatches = pal.get("swatches", [])
        if not isinstance(swatches, list) or not swatches:
            report.error(f"Palette {pid} has no swatches")
            continue

        for sw in swatches:
            sid = sw.get("id", "<missing>")
            if sid in swatches_by_id:
                report.error(f"Duplicate swatch id: {sid}")
            swatches_by_id[sid] = sw

            hx = sw.get("hex", "")
            if not isinstance(hx, str) or not HEX_RE.match(hx):
                report.error(f"Swatch {sid} has invalid hex {hx!r}")
                continue

            exp_u8 = hex_to_u8(hx)
            got_u8 = sw.get("srgb_u8")
            if got_u8 != exp_u8:
                report.error(f"Swatch {sid} srgb_u8 {got_u8} does not match hex {hx} ({exp_u8})")

            exp_lin = hex_to_linear(hx)
            got_lin = sw.get("linear_rgb")
            if not (isinstance(got_lin, list) and len(got_lin) == 3):
                report.error(f"Swatch {sid} linear_rgb malformed: {got_lin!r}")
            else:
                for ch, (g, e) in enumerate(zip(got_lin, exp_lin)):
                    if not isinstance(g, (int, float)) or abs(g - e) > 1e-5:
                        report.error(
                            f"Swatch {sid} linear_rgb[{ch}]={g} mismatches IEC 61966-2-1 {e:.6f} for {hx}"
                        )

            exp_lum = relative_luminance(exp_lin)
            got_lum = sw.get("relative_luminance")
            if not isinstance(got_lum, (int, float)) or abs(got_lum - exp_lum) > 1e-5:
                report.error(
                    f"Swatch {sid} relative_luminance={got_lum} mismatches computed {exp_lum:.6f}"
                )

            roles = sw.get("roles")
            if not isinstance(roles, list) or not roles:
                report.error(f"Swatch {sid} must declare at least one usage role")
                roles = []
            enforce_pbr = sw.get("domain") == "world_albedo"
            for r in roles:
                if r not in usage_roles:
                    report.error(f"Swatch {sid} references unregistered usage role {r!r}")
                elif usage_roles[r].get("enforce_pbr_albedo_range"):
                    enforce_pbr = True

            if enforce_pbr:
                mean_u8 = sum(exp_u8) / 3.0
                if mean_u8 < albedo_gate[0] or mean_u8 > albedo_gate[1]:
                    report.error(
                        f"World-albedo swatch {sid} ({hx}) mean sRGB {mean_u8:.2f} outside {albedo_gate} (AE-VAL-0301/0302)"
                    )
                if sw.get("pbr_albedo_compliant") is not True:
                    report.error(f"World-albedo swatch {sid} must mark pbr_albedo_compliant=true")

    # Contrast pair checks
    pairs = data.get("contrast_pairs", [])
    if not isinstance(pairs, list) or not pairs:
        report.error("color-profiles.json missing contrast_pairs")
    seen_pairs: set[str] = set()
    for pair in pairs:
        pid = pair.get("id", "<missing>")
        if pid in seen_pairs:
            report.error(f"Duplicate contrast_pair id: {pid}")
        seen_pairs.add(pid)

        fg_id = pair.get("foreground_id")
        bg_id = pair.get("background_id")
        if fg_id not in swatches_by_id:
            report.error(f"Contrast pair {pid} references missing foreground_id {fg_id!r}")
            continue
        if bg_id not in swatches_by_id:
            report.error(f"Contrast pair {pid} references missing background_id {bg_id!r}")
            continue

        fg_sw = swatches_by_id[fg_id]
        bg_sw = swatches_by_id[bg_id]
        fg_lum = relative_luminance(hex_to_linear(fg_sw["hex"]))

        bg_alpha = pair.get("background_alpha", 1.0)
        world_id = pair.get("world_behind_background_id")
        if bg_alpha < 1.0:
            if world_id not in swatches_by_id:
                report.error(f"Contrast pair {pid} has background_alpha={bg_alpha} but invalid world_behind_background_id={world_id!r}")
                continue
            eff_lin = composite_srgb_to_linear(bg_sw["hex"], swatches_by_id[world_id]["hex"], bg_alpha)
            bg_lum = relative_luminance(eff_lin)
        else:
            bg_lum = relative_luminance(hex_to_linear(bg_sw["hex"]))

        actual = contrast_ratio(fg_lum, bg_lum)
        min_ratio = pair.get("min_ratio")
        exp_ratio = pair.get("expected_ratio")
        if not isinstance(min_ratio, (int, float)) or actual + 1e-6 < min_ratio:
            report.error(
                f"Contrast pair {pid} ({fg_id} on {bg_id}) failed: actual={actual:.2f} < min_ratio={min_ratio}"
            )
        if not isinstance(exp_ratio, (int, float)) or abs(actual - exp_ratio) > 0.02:
            report.error(
                f"Contrast pair {pid} expected_ratio={exp_ratio} drifts from computed {actual:.2f}"
            )

    # Machado (2009) full dichromacy checks on accessibility palettes
    cvd_summary: dict[str, Any] = {}
    backdrop = swatches_by_id.get("ui_backdrop_dark")
    if backdrop is None:
        report.error("Missing 'ui_backdrop_dark' swatch needed for CVD simulation checks")
    else:
        bg_lin_base = hex_to_linear(backdrop["hex"])
        for mode, pal_id in CVD_PALETTE_CHECKS.items():
            pal = palettes_by_id.get(pal_id)
            if pal is None:
                report.error(f"Missing CVD palette {pal_id!r} for {mode}")
                continue
            bg_sim_lum = relative_luminance(simulate_cvd(bg_lin_base, mode))
            sim_labs: dict[str, tuple[float, float, float]] = {}
            min_sim_cr = 999.0
            for sw in pal["swatches"]:
                sid = sw["id"]
                slin = simulate_cvd(hex_to_linear(sw["hex"]), mode)
                cr = contrast_ratio(relative_luminance(slin), bg_sim_lum)
                min_sim_cr = min(min_sim_cr, cr)
                if cr < 4.5:
                    report.error(
                        f"CVD {mode} swatch {sid} simulated contrast {cr:.2f} < 4.5:1 over ui_backdrop_dark"
                    )
                sim_labs[sid] = linear_rgb_to_cielab(slin)
            ids = list(sim_labs.keys())
            min_de = 999.0
            min_de_pair = ("", "")
            for i in range(len(ids)):
                for j in range(i + 1, len(ids)):
                    d = cielab_delta_e(sim_labs[ids[i]], sim_labs[ids[j]])
                    if d < min_de:
                        min_de = d
                        min_de_pair = (ids[i], ids[j])
            if min_de < 15.0:
                report.error(
                    f"CVD {mode} palette {pal_id} has low pairwise Delta-E {min_de:.1f} < 15.0 ({min_de_pair[0]} vs {min_de_pair[1]})"
                )
            cvd_summary[mode] = {
                "min_simulated_contrast": round(min_sim_cr, 2),
                "min_pairwise_delta_e": round(min_de, 1),
                "closest_pair": list(min_de_pair),
            }

    # Colour-grade LUT / CinemaPostConfig bounds checks
    luts = data.get("color_grade_luts", [])
    if not isinstance(luts, list) or not luts:
        report.error("color-profiles.json missing color_grade_luts")
    for lut in luts:
        lid = lut.get("id", "<missing>")
        if lid in lut_ids:
            report.error(f"Duplicate color_grade_lut id: {lid}")
        lut_ids.add(lid)
        cp = lut.get("aether_cinema_post")
        if not isinstance(cp, dict):
            report.error(f"LUT {lid} missing aether_cinema_post object")
            continue
        check_range(cp.get("bloom_intensity"), 0.0, 1.0, f"{lid}.bloom_intensity", report)
        check_range(cp.get("anamorphic_intensity"), 0.0, 0.5, f"{lid}.anamorphic_intensity", report)
        check_range(cp.get("clarity_strength"), 0.0, 0.6, f"{lid}.clarity_strength", report)
        check_range(cp.get("chromatic_dispersion"), 0.0, 0.006, f"{lid}.chromatic_dispersion", report)
        check_range(cp.get("film_grain"), 0.0, 0.05, f"{lid}.film_grain", report)
        check_range(cp.get("vignette_strength"), 0.0, 0.6, f"{lid}.vignette_strength", report)
        check_range(cp.get("color_temperature"), -1.0, 1.0, f"{lid}.color_temperature", report)
        check_range(cp.get("color_tint"), -1.0, 1.0, f"{lid}.color_tint", report)
        check_range(cp.get("saturation"), 0.0, 2.0, f"{lid}.saturation", report)
        check_range(cp.get("contrast"), 0.5, 1.6, f"{lid}.contrast", report)
        check_range(cp.get("ssss_strength"), 0.0, 1.0, f"{lid}.ssss_strength", report)
        check_range(cp.get("agx_punch"), 0.8, 1.5, f"{lid}.agx_punch", report)

    report.stats["color_profiles"] = {
        "palettes": len(palettes),
        "swatches": len(swatches_by_id),
        "usage_roles": len(usage_roles),
        "contrast_pairs": len(pairs),
        "color_grade_luts": len(lut_ids),
        "cvd_simulation": cvd_summary,
    }
    return swatches_by_id, lut_ids


def validate_material_library(
    data: dict[str, Any], swatches_by_id: dict[str, dict[str, Any]], report: ValidationReport
) -> set[str]:
    mat_ids: set[str] = set()
    if data.get("schema") != "taranis.material_library.v1":
        report.error(f"material-library.json schema expected 'taranis.material_library.v1', got {data.get('schema')!r}")

    materials = data.get("materials", [])
    if not isinstance(materials, list) or not materials:
        report.error("material-library.json has no materials")
        return mat_ids

    for m in materials:
        mid = m.get("id", "<missing>")
        if mid in mat_ids:
            report.error(f"Duplicate material id: {mid}")
        mat_ids.add(mid)

        sub = m.get("aether_substrate_model")
        if sub not in VALID_SUBSTRATE_MODELS:
            report.error(f"Material {mid} has invalid aether_substrate_model {sub!r}")

        pk = m.get("aether_procedural_kind")
        if pk is not None and pk not in VALID_PROCEDURAL_KINDS:
            report.error(f"Material {mid} has invalid aether_procedural_kind {pk!r}")

        asr = m.get("albedo_srgb_range")
        alr = m.get("albedo_linear_range")
        if not (isinstance(asr, list) and len(asr) == 2 and all(isinstance(v, (int, float)) for v in asr)):
            report.error(f"Material {mid} invalid albedo_srgb_range {asr!r}")
        else:
            if asr[0] < 30 or asr[1] > 240 or asr[0] >= asr[1]:
                report.error(f"Material {mid} albedo_srgb_range {asr} violates [30, 240] min<max")
            if isinstance(alr, list) and len(alr) == 2:
                for idx in (0, 1):
                    exp_l = srgb_ch_to_linear(int(asr[idx]))
                    if abs(alr[idx] - exp_l) > 1e-5:
                        report.error(f"Material {mid} albedo_linear_range[{idx}]={alr[idx]} != {exp_l:.6f}")
            else:
                report.error(f"Material {mid} missing valid albedo_linear_range")

        mc = m.get("metallic_class")
        mv = m.get("metallic_value")
        if mc == "dielectric":
            if not isinstance(mv, (int, float)) or abs(mv - 0.0) > 0.1:
                report.error(f"Material {mid} dielectric metallic_value {mv} fails binary tolerance (AE-VAL-0303)")
        elif mc == "conductor":
            if not isinstance(mv, (int, float)) or abs(mv - 1.0) > 0.1:
                report.error(f"Material {mid} conductor metallic_value {mv} fails binary tolerance (AE-VAL-0303)")
        else:
            report.error(f"Material {mid} metallic_class must be 'dielectric' or 'conductor', got {mc!r}")

        rr = m.get("roughness_range")
        if not (isinstance(rr, list) and len(rr) == 2 and all(isinstance(v, (int, float)) for v in rr)):
            report.error(f"Material {mid} invalid roughness_range {rr!r}")
        elif rr[0] < 0.0 or rr[1] > 1.0 or (rr[1] - rr[0]) < 0.05:
            report.error(f"Material {mid} roughness_range {rr} invalid or flat (AE-VAL-0304 requires non-flat variation)")

        reps = m.get("representative_swatch_ids", [])
        if not isinstance(reps, list) or not reps:
            report.error(f"Material {mid} must reference at least one swatch id")
        for sid in reps:
            if sid not in swatches_by_id:
                report.error(f"Material {mid} references missing swatch {sid!r}")

    report.stats["material_library"] = {"materials": len(mat_ids)}
    return mat_ids


def validate_lighting_presets(
    data: dict[str, Any],
    swatches_by_id: dict[str, dict[str, Any]],
    lut_ids: set[str],
    report: ValidationReport,
) -> set[str]:
    preset_ids: set[str] = set()
    if data.get("schema") != "taranis.lighting_presets.v1":
        report.error(f"lighting-presets.json schema expected 'taranis.lighting_presets.v1', got {data.get('schema')!r}")

    presets = data.get("presets", [])
    if not isinstance(presets, list) or not presets:
        report.error("lighting-presets.json has no presets")
        return preset_ids

    for p in presets:
        pid = p.get("id", "<missing>")
        if pid in preset_ids:
            report.error(f"Duplicate lighting preset id: {pid}")
        preset_ids.add(pid)

        lut_id = p.get("color_grade_lut_id")
        if lut_id not in lut_ids:
            report.error(f"Lighting preset {pid} references missing color_grade_lut_id {lut_id!r}")

        for sid in p.get("key_swatch_ids", []):
            if sid not in swatches_by_id:
                report.error(f"Lighting preset {pid} references missing key_swatch_id {sid!r}")

        phys = p.get("physical_calibration", {})
        nf = phys.get("night_floor_ratio_of_noon")
        if nf is not None and (not isinstance(nf, (int, float)) or nf < 0.04):
            report.error(f"Lighting preset {pid} night_floor_ratio_of_noon={nf} violates TARANIS >= 0.04 readable night floor")

        atmo = p.get("aether_atmosphere", {})
        check_range(atmo.get("sky_exposure"), 0.01, 32.0, f"{pid}.atmosphere.sky_exposure", report)
        check_range(atmo.get("mie_anisotropy_g"), -0.95, 0.99, f"{pid}.atmosphere.mie_anisotropy_g", report)
        check_range(atmo.get("fog_density"), 0.0, 10.0, f"{pid}.atmosphere.fog_density", report)
        check_range(atmo.get("cloud_shadow_strength"), 0.0, 1.0, f"{pid}.atmosphere.cloud_shadow_strength", report)

        w = p.get("aether_weather_render", {})
        if w.get("precipitation_kind") not in VALID_PRECIP_KINDS:
            report.error(f"Lighting preset {pid} invalid precipitation_kind {w.get('precipitation_kind')!r}")
        check_range(w.get("base_visibility_m"), 1.0, 10000.0, f"{pid}.weather.base_visibility_m", report)
        for field_name in ("precipitation_intensity", "wetness", "puddle_level", "snow_coverage"):
            check_range(w.get(field_name), 0.0, 1.0, f"{pid}.weather.{field_name}", report)
        for vec_name in ("sun_direction", "moon_direction"):
            vec = w.get(vec_name)
            if not (isinstance(vec, list) and len(vec) == 3 and all(isinstance(v, (int, float)) for v in vec)):
                report.error(f"Lighting preset {pid} invalid {vec_name}: {vec!r}")
            else:
                norm = math.sqrt(vec[0] ** 2 + vec[1] ** 2 + vec[2] ** 2)
                if abs(norm - 1.0) > 1e-3:
                    report.error(f"Lighting preset {pid} {vec_name} length={norm:.5f} is not unit length")

        cl = p.get("aether_clouds", {})
        check_range(cl.get("coverage"), 0.0, 1.0, f"{pid}.clouds.coverage", report)
        check_range(cl.get("density"), 0.1, 2.5, f"{pid}.clouds.density", report)
        check_range(cl.get("silver_lining"), 0.0, 2.0, f"{pid}.clouds.silver_lining", report)
        check_range(cl.get("steps"), 8, 32, f"{pid}.clouds.steps", report)

    report.stats["lighting_presets"] = {"presets": len(preset_ids)}
    return preset_ids


def validate_artgen_style_profile(
    path: Path,
    swatches_by_id: dict[str, dict[str, Any]],
    report: ValidationReport,
) -> bool:
    """Validate exact conformance to crates/aether-artgen/src/style.rs (aether.artbible.v1)."""
    data = load_json(path, report)
    if not isinstance(data, dict):
        return False

    label = path.name
    if data.get("schema") != "aether.artbible.v1":
        report.error(f"Style profile {label} schema must be 'aether.artbible.v1', got {data.get('schema')!r}")

    name = data.get("name")
    if not isinstance(name, str) or not name.strip():
        report.error(f"Style profile {label} must have a non-empty name")

    palette = data.get("palette")
    if not isinstance(palette, list) or not palette:
        report.error(f"Style profile {label} palette must be a non-empty list of [r,g,b] u8 triples")
    else:
        for idx, rgb in enumerate(palette):
            if not (
                isinstance(rgb, list)
                and len(rgb) == 3
                and all(isinstance(c, int) and not isinstance(c, bool) and 0 <= c <= 255 for c in rgb)
            ):
                report.error(f"Style profile {label} palette[{idx}]={rgb!r} is not a valid [u8; 3]")
                continue
            mean_u8 = sum(rgb) / 3.0
            if mean_u8 < 30.0 or mean_u8 > 240.0:
                report.error(
                    f"Style profile {label} palette[{idx}]={rgb} mean {mean_u8:.1f} violates world albedo [30, 240]"
                )

    roughness = data.get("roughness")
    if not (
        isinstance(roughness, list)
        and len(roughness) == 2
        and all(isinstance(v, (int, float)) and math.isfinite(v) for v in roughness)
    ):
        report.error(f"Style profile {label} roughness must be [min, max] in 0..=1")
    elif not (0.0 <= roughness[0] <= 1.0 and 0.0 <= roughness[1] <= 1.0 and roughness[1] + 1e-4 >= roughness[0]):
        report.error(f"Style profile {label} roughness {roughness} invalid (min <= max in 0..=1)")

    metallic = data.get("metallic")
    if metallic is not None:
        check_range(metallic, 0.0, 1.0, f"{label}.metallic", report)

    ns = data.get("normal_strength")
    if not isinstance(ns, (int, float)) or not math.isfinite(ns) or ns <= 0.0:
        report.error(f"Style profile {label} normal_strength must be > 0, got {ns!r}")

    md = data.get("max_deviation")
    check_range(md, 0.0, 1.0, f"{label}.max_deviation", report)

    tile = data.get("tile")
    if tile not in VALID_ARTGEN_TILES:
        report.error(f"Style profile {label} tile must be one of {sorted(VALID_ARTGEN_TILES)}, got {tile!r}")

    conv = data.get("normal_convention")
    if conv is not None and conv not in VALID_ARTGEN_CONVENTIONS:
        report.error(
            f"Style profile {label} normal_convention must be one of {sorted(VALID_ARTGEN_CONVENTIONS)}, got {conv!r}"
        )

    meta = data.get("taranis_meta")
    if isinstance(meta, dict) and "swatch_ids" in meta:
        sids = meta["swatch_ids"]
        if not isinstance(sids, list) or len(sids) != len(palette or []):
            report.error(f"Style profile {label} taranis_meta.swatch_ids length mismatches palette length")
        else:
            for idx, sid in enumerate(sids):
                if sid not in swatches_by_id:
                    report.error(f"Style profile {label} swatch_ids[{idx}]={sid!r} not in color-profiles.json")
                elif swatches_by_id[sid]["srgb_u8"] != palette[idx]:
                    report.error(
                        f"Style profile {label} palette[{idx}]={palette[idx]} mismatches swatch {sid} {swatches_by_id[sid]['srgb_u8']}"
                    )
    return True


def validate_concept_prompts(
    data: dict[str, Any],
    repo_root: Path,
    swatches_by_id: dict[str, dict[str, Any]],
    mat_ids: set[str],
    lighting_ids: set[str],
    report: ValidationReport,
) -> None:
    if data.get("schema") != "taranis.concept_prompts.v1":
        report.error(f"concept-prompts.json schema expected 'taranis.concept_prompts.v1', got {data.get('schema')!r}")

    prompts = data.get("prompts", [])
    if not isinstance(prompts, list) or not prompts:
        report.error("concept-prompts.json has no prompts")
        return

    seen: set[str] = set()
    categories: dict[str, int] = {}
    for entry in prompts:
        pid = entry.get("id", "<missing>")
        if pid in seen:
            report.error(f"Duplicate concept prompt id: {pid}")
        seen.add(pid)

        cat = entry.get("prompt_category", "unknown")
        categories[cat] = categories.get(cat, 0) + 1

        stem = entry.get("asset_stem", "")
        if not isinstance(stem, str) or not AETHER_NAME_RE.match(stem):
            report.error(f"Prompt {pid} asset_stem {stem!r} violates Aether naming regex (AE-VAL-0101)")

        sp_ref = entry.get("style_profile_ref", "")
        if not isinstance(sp_ref, str) or not (repo_root / sp_ref).is_file():
            report.error(f"Prompt {pid} style_profile_ref {sp_ref!r} does not exist")

        for sid in entry.get("palette_swatch_ids", []):
            if sid not in swatches_by_id:
                report.error(f"Prompt {pid} references missing swatch {sid!r}")

        for mid in entry.get("material_ids", []):
            if mid not in mat_ids:
                report.error(f"Prompt {pid} references missing material {mid!r}")

        lpid = entry.get("lighting_preset_id")
        if lpid not in lighting_ids:
            report.error(f"Prompt {pid} references missing lighting_preset_id {lpid!r}")

        pos = entry.get("positive_prompt", "")
        neg = entry.get("negative_prompt", "")
        if not isinstance(pos, str) or len(pos.strip()) < 40:
            report.error(f"Prompt {pid} positive_prompt is missing or too short")
        if not isinstance(neg, str) or len(neg.strip()) < 10:
            report.error(f"Prompt {pid} negative_prompt is missing or too short")

        pos_low = pos.lower() if isinstance(pos, str) else ""
        for bad in FORBIDDEN_POSITIVE_PHRASES:
            if bad in pos_low:
                report.error(f"Prompt {pid} positive_prompt contains forbidden canon flaw phrase {bad!r}")

    report.stats["concept_prompts"] = {"total": len(seen), "by_category": categories}


def validate_taranis_art_bible(taranis_dir: Path, repo_root: Path | None = None) -> ValidationReport:
    report = ValidationReport()
    data_dir = taranis_dir / "data"
    prompts_dir = taranis_dir / "prompts"
    if repo_root is None:
        # docs/art/taranis -> repo root is 3 parents up
        repo_root = taranis_dir.resolve().parents[2]

    cp = load_json(data_dir / "color-profiles.json", report)
    swatches_by_id: dict[str, dict[str, Any]] = {}
    lut_ids: set[str] = set()
    if isinstance(cp, dict):
        swatches_by_id, lut_ids = validate_color_profiles(cp, report)

    ml = load_json(data_dir / "material-library.json", report)
    mat_ids: set[str] = set()
    if isinstance(ml, dict):
        mat_ids = validate_material_library(ml, swatches_by_id, report)

    lp = load_json(data_dir / "lighting-presets.json", report)
    lighting_ids: set[str] = set()
    if isinstance(lp, dict):
        lighting_ids = validate_lighting_presets(lp, swatches_by_id, lut_ids, report)

    style_paths = [data_dir / "style-profile.json"]
    biome_dir = data_dir / "style-profiles"
    if biome_dir.is_dir():
        style_paths.extend(sorted(biome_dir.glob("*.json")))
    else:
        report.error(f"Missing biome style-profiles directory: {biome_dir}")

    validated_styles = 0
    for sp in style_paths:
        if validate_artgen_style_profile(sp, swatches_by_id, report):
            validated_styles += 1
    report.stats["style_profiles"] = {"files": validated_styles}

    prompts_data = load_json(prompts_dir / "concept-prompts.json", report)
    if isinstance(prompts_data, dict):
        validate_concept_prompts(prompts_data, repo_root, swatches_by_id, mat_ids, lighting_ids, report)

    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate TARANIS Art Bible look-dev data and prompts.")
    parser.add_argument(
        "--dir",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="Path to docs/art/taranis directory (default: parent of tools/).",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON report only.")
    args = parser.parse_args(argv)

    report = validate_taranis_art_bible(args.dir)
    if args.json:
        print(
            json.dumps(
                {
                    "schema": "taranis.art_validation.v1",
                    "ok": report.ok,
                    "errors": report.errors,
                    "warnings": report.warnings,
                    "stats": report.stats,
                },
                indent=2,
            )
        )
    else:
        status = "PASS" if report.ok else "FAIL"
        print(f"TARANIS Art Bible Validation: {status}")
        cp_stats = report.stats.get("color_profiles", {})
        print(
            f"  Palettes: {cp_stats.get('palettes', 0)} | "
            f"Swatches: {cp_stats.get('swatches', 0)} | "
            f"Usage Roles: {cp_stats.get('usage_roles', 0)} | "
            f"Contrast Pairs: {cp_stats.get('contrast_pairs', 0)} | "
            f"LUTs: {cp_stats.get('color_grade_luts', 0)}"
        )
        print(
            f"  Materials: {report.stats.get('material_library', {}).get('materials', 0)} | "
            f"Lighting Presets: {report.stats.get('lighting_presets', {}).get('presets', 0)} | "
            f"aether.artbible.v1 Style Profiles: {report.stats.get('style_profiles', {}).get('files', 0)} | "
            f"Concept Prompts: {report.stats.get('concept_prompts', {}).get('total', 0)}"
        )
        for mode, info in cp_stats.get("cvd_simulation", {}).items():
            print(
                f"  Machado CVD [{mode:12s}]: min_sim_CR={info['min_simulated_contrast']:.2f}:1, "
                f"min_DeltaE={info['min_pairwise_delta_e']:.1f} ({info['closest_pair'][0]} vs {info['closest_pair'][1]})"
            )
        print(f"  Errors: {len(report.errors)} | Warnings: {len(report.warnings)}")
        for err in report.errors:
            print(f"  [ERROR] {err}")
        for warn in report.warnings:
            print(f"  [WARN]  {warn}")

    return 0 if report.ok else 1


if __name__ == "__main__":
    sys.exit(main())
