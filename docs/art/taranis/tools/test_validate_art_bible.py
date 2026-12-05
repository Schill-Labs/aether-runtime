"""Deterministic unit tests for validate_art_bible.py (happy paths, edge cases, failure modes)."""

from __future__ import annotations

import copy
import json
import shutil
import tempfile
import unittest
from pathlib import Path

from validate_art_bible import (
    contrast_ratio,
    hex_to_linear,
    relative_luminance,
    srgb_ch_to_linear,
    validate_artgen_style_profile,
    validate_color_profiles,
    validate_concept_prompts,
    validate_lighting_presets,
    validate_material_library,
    validate_taranis_art_bible,
    ValidationReport,
)

TARANIS_DIR = Path(__file__).resolve().parents[1]
REPO_ROOT = TARANIS_DIR.parents[2]


class TestTaranisArtBibleValidation(unittest.TestCase):
    def test_shipped_taranis_art_bible_passes_zero_errors(self) -> None:
        report = validate_taranis_art_bible(TARANIS_DIR, REPO_ROOT)
        self.assertTrue(report.ok, f"Unexpected validation errors: {report.errors}")
        self.assertEqual(report.errors, [])
        self.assertEqual(report.stats["color_profiles"]["palettes"], 11)
        self.assertEqual(report.stats["color_profiles"]["swatches"], 128)
        self.assertEqual(report.stats["color_profiles"]["contrast_pairs"], 30)
        self.assertEqual(report.stats["material_library"]["materials"], 25)
        self.assertEqual(report.stats["lighting_presets"]["presets"], 15)
        self.assertEqual(report.stats["style_profiles"]["files"], 6)
        self.assertEqual(report.stats["concept_prompts"]["total"], 33)

    def test_iec_srgb_linear_transfer_function_edge_cases(self) -> None:
        self.assertAlmostEqual(srgb_ch_to_linear(0), 0.0, places=7)
        self.assertAlmostEqual(srgb_ch_to_linear(255), 1.0, places=7)
        # Piecewise linear segment boundary (10 / 255 = 0.0392157 <= 0.04045)
        self.assertAlmostEqual(srgb_ch_to_linear(10), (10 / 255.0) / 12.92, places=7)
        # Mid-grey 188 sRGB ~ 0.50 linear
        self.assertAlmostEqual(srgb_ch_to_linear(188), 0.502886, places=5)
        # White vs black WCAG ratio == 21.0
        self.assertAlmostEqual(
            contrast_ratio(
                relative_luminance(hex_to_linear("#FFFFFF")),
                relative_luminance(hex_to_linear("#000000")),
            ),
            21.0,
            places=5,
        )

    def test_detects_hex_to_linear_mismatch(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        cp["palettes"][0]["swatches"][0]["linear_rgb"][0] += 0.05
        report = ValidationReport()
        validate_color_profiles(cp, report)
        self.assertFalse(report.ok)
        self.assertTrue(any("mismatches IEC 61966-2-1" in e for e in report.errors))

    def test_detects_world_albedo_below_30_srgb_gate(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        # Revert Wraith swatch to pre-calibration #111214 (mean 18.3 < 30 -> AE-VAL-0301)
        for sw in cp["palettes"][0]["swatches"]:
            if sw["id"] == "wraith_matte_black":
                sw["hex"] = "#111214"
                sw["srgb_u8"] = [17, 18, 20]
                sw["linear_rgb"] = [round(v, 6) for v in hex_to_linear("#111214")]
                sw["relative_luminance"] = round(relative_luminance(sw["linear_rgb"]), 6)
        report = ValidationReport()
        validate_color_profiles(cp, report)
        self.assertFalse(report.ok)
        self.assertTrue(any("AE-VAL-0301/0302" in e for e in report.errors))

    def test_detects_unknown_usage_role(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        cp["palettes"][0]["swatches"][0]["roles"].append("nonexistent_role_xyz")
        report = ValidationReport()
        validate_color_profiles(cp, report)
        self.assertFalse(report.ok)
        self.assertTrue(any("unregistered usage role" in e for e in report.errors))

    def test_detects_failing_contrast_pair(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        # Force an impossible minimum ratio
        cp["contrast_pairs"][0]["min_ratio"] = 20.0
        report = ValidationReport()
        validate_color_profiles(cp, report)
        self.assertFalse(report.ok)
        self.assertTrue(any("failed: actual=" in e for e in report.errors))

    def test_detects_non_binary_metalness_and_flat_roughness(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        ml = json.loads((TARANIS_DIR / "data" / "material-library.json").read_text(encoding="utf-8"))
        r0 = ValidationReport()
        swatches, _ = validate_color_profiles(cp, r0)
        self.assertTrue(r0.ok)

        ml_bad = copy.deepcopy(ml)
        ml_bad["materials"][0]["metallic_value"] = 0.45
        ml_bad["materials"][1]["roughness_range"] = [0.5, 0.5]
        r1 = ValidationReport()
        validate_material_library(ml_bad, swatches, r1)
        self.assertFalse(r1.ok)
        self.assertTrue(any("AE-VAL-0303" in e for e in r1.errors))
        self.assertTrue(any("AE-VAL-0304" in e for e in r1.errors))

    def test_detects_non_unit_sun_vector_and_low_night_floor(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        lp = json.loads((TARANIS_DIR / "data" / "lighting-presets.json").read_text(encoding="utf-8"))
        r0 = ValidationReport()
        swatches, luts = validate_color_profiles(cp, r0)

        lp_bad = copy.deepcopy(lp)
        lp_bad["presets"][0]["aether_weather_render"]["sun_direction"] = [1.0, 1.0, 1.0]
        lp_bad["presets"][2]["physical_calibration"]["night_floor_ratio_of_noon"] = 0.01
        r1 = ValidationReport()
        validate_lighting_presets(lp_bad, swatches, luts, r1)
        self.assertFalse(r1.ok)
        self.assertTrue(any("not unit length" in e for e in r1.errors))
        self.assertTrue(any("readable night floor" in e for e in r1.errors))

    def test_detects_invalid_artgen_style_profile(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        r0 = ValidationReport()
        swatches, _ = validate_color_profiles(cp, r0)

        with tempfile.TemporaryDirectory() as tmp:
            bad_style = Path(tmp) / "bad-style.json"
            bad_style.write_text(
                json.dumps(
                    {
                        "schema": "aether.artbible.v1",
                        "name": "broken",
                        "palette": [[10, 10, 10]],
                        "roughness": [0.9, 0.2],
                        "normal_strength": -1.0,
                        "max_deviation": 0.2,
                        "tile": "mirror",
                        "normal_convention": "vulkan",
                    }
                ),
                encoding="utf-8",
            )
            r1 = ValidationReport()
            validate_artgen_style_profile(bad_style, swatches, r1)
            self.assertFalse(r1.ok)
            joined = "\n".join(r1.errors)
            self.assertIn("[30, 240]", joined)
            self.assertIn("roughness", joined)
            self.assertIn("normal_strength", joined)
            self.assertIn("tile", joined)
            self.assertIn("normal_convention", joined)

    def test_detects_bad_prompt_naming_and_forbidden_flaw(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        ml = json.loads((TARANIS_DIR / "data" / "material-library.json").read_text(encoding="utf-8"))
        lp = json.loads((TARANIS_DIR / "data" / "lighting-presets.json").read_text(encoding="utf-8"))
        pr = json.loads((TARANIS_DIR / "prompts" / "concept-prompts.json").read_text(encoding="utf-8"))

        r0 = ValidationReport()
        swatches, luts = validate_color_profiles(cp, r0)
        mats = validate_material_library(ml, swatches, r0)
        lights = validate_lighting_presets(lp, swatches, luts, r0)

        pr_bad = copy.deepcopy(pr)
        pr_bad["prompts"][0]["asset_stem"] = "WBP_BadUnrealName"
        pr_bad["prompts"][0]["positive_prompt"] += " featuring glowing green NVG lenses."
        r1 = ValidationReport()
        validate_concept_prompts(pr_bad, REPO_ROOT, swatches, mats, lights, r1)
        self.assertFalse(r1.ok)
        joined = "\n".join(r1.errors)
        self.assertIn("AE-VAL-0101", joined)
        self.assertIn("forbidden canon flaw phrase", joined)

    def test_detects_cvd_contrast_collapse_under_machado_protanopia(self) -> None:
        cp = json.loads((TARANIS_DIR / "data" / "color-profiles.json").read_text(encoding="utf-8"))
        # Dark pure red collapses to dark brown under protanopia (L-cone loss)
        for pal in cp["palettes"]:
            if pal["id"] == "ui_hud_protanopia":
                sw = pal["swatches"][0]
                sw["hex"] = "#A81C1C"
                sw["srgb_u8"] = [168, 28, 28]
                sw["linear_rgb"] = [round(v, 6) for v in hex_to_linear("#A81C1C")]
                sw["relative_luminance"] = round(relative_luminance(sw["linear_rgb"]), 6)
        report = ValidationReport()
        validate_color_profiles(cp, report)
        self.assertFalse(report.ok)
        self.assertTrue(any("CVD protanopia" in e for e in report.errors))

    def test_prompt_markdown_indexes_every_json_prompt(self) -> None:
        pr = json.loads((TARANIS_DIR / "prompts" / "concept-prompts.json").read_text(encoding="utf-8"))
        md = (TARANIS_DIR / "prompts" / "CONCEPT_PROMPT_LIBRARY.md").read_text(encoding="utf-8")
        for entry in pr["prompts"]:
            self.assertIn(f"`{entry['id']}`", md, f"Prompt {entry['id']} missing from CONCEPT_PROMPT_LIBRARY.md")


if __name__ == "__main__":
    unittest.main()
