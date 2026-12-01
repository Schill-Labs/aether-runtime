"""The gate must reject incorrect claims even if both runs use the same setting."""

import copy
from pathlib import Path
import hashlib
import tempfile
import unittest

from preflight import CONTRACT, EFFECTS, GROUPS, OBSERVATION, RECEIPT, ROLES, json_text, preflight


def digest(data):
    return hashlib.sha256(data).hexdigest()


TICKS = [30, 31]
FRAME_DIGEST = digest(json_text(TICKS).encode())
OFF = {"enabled": False, "algorithm": "off", "parameters": {}}


def contract():
    facts = {
        group: {key: digest(key.encode()) if key.endswith("_sha256") else "fixture-value"
                for key in fields}
        for group, fields in GROUPS.items()
    }
    facts["workload"].update(warmup_ticks=30, measured_ticks=2, simulation_hz=60,
                             frame_ids_sha256=FRAME_DIGEST)
    facts["assets"].update(triangle_count=1)
    facts["lighting"].update(environment=dict(OFF), direct_lights=[], ambient_lights=[],
                             sky_background={"mode": "solid", "linear_rgb": [0, 0, 0]})
    facts["color"].update(reference_white_nits=100, exposure=1)
    facts["targets"].update(render_px=[2, 2], output_px=[2, 2], dynamic_resolution=False)
    facts["image"].update(capture_ticks=[30], dimensions_px=[2, 2], pixel_format="rgba16f-le",
                          channels=["R", "G", "B", "A"])
    facts["presentation"].update(vsync=False, entry="before-submit", exit="after-resolve")
    facts["timing"].update(unit="ns", frame_ids_sha256=FRAME_DIGEST, valid_ticks=2,
                           queue_coverage=["graphics"], presentation_included=False)
    facts["effects"] = {name: dict(OFF) for name in EFFECTS}
    return {"schema": CONTRACT, "facts": facts}


def put(root, name, value):
    payload = value if isinstance(value, bytes) else json_text(value).encode()
    (root / name).write_bytes(payload)
    return {"path": name, "sha256": digest(payload)}


class PreflightTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.expected = contract()
        put(self.root, "contract.json", self.expected)

    def run_receipt(self, run, facts=None, ticks=TICKS, image_bytes=32):
        if facts is None:
            facts = self.expected["facts"]
        base = self.root / run
        base.mkdir(exist_ok=True)
        identity = {"run_id": run, "engine": run, "build_sha256": digest(run.encode())}
        presentation = facts["presentation"]
        payloads = {
            "state": f"capture state {run}".encode(),
            "image": bytes(image_bytes),
            "presentation": {
                "schema": "aether.render-presentation/1", "run_id": run,
                "frames": [{"tick": tick, "entry": presentation["entry"], "exit": presentation["exit"]}
                           for tick in ticks],
            },
            "timing": {
                "schema": "aether.render-timestamps/1", "run_id": run,
                "frames": [{"tick": tick, "start_ns": tick, "end_ns": tick + 1} for tick in ticks],
            },
        }
        observations = {}
        for role, groups in ROLES.items():
            payload = put(base, f"{role}-payload", payloads[role])
            record = {"schema": OBSERVATION, **identity, "role": role, "payload": payload,
                      "facts": {group: facts[group] for group in groups}}
            observations[role] = put(base, f"{role}.json", record)
        put(base, "run.json", {"schema": RECEIPT, **identity, "observations": observations})
        return base / "run.json"

    def check(self, left, right):
        return preflight(self.root / "contract.json", left, right)

    def test_equal_observed_workload_accepts_independent_runs(self):
        result = self.check(self.run_receipt("left"), self.run_receipt("right"))
        self.assertTrue(result["eligible"], result)

    def test_same_wrong_effect_fails_against_expected(self):
        facts = copy.deepcopy(self.expected["facts"])
        facts["effects"]["bloom"] = {"enabled": True, "algorithm": "bloom/1", "parameters": {"gain": 0.4}}
        result = self.check(self.run_receipt("left", facts), self.run_receipt("right", facts))
        self.assertFalse(result["eligible"])
        self.assertEqual(sum("effects.bloom.enabled" in e for e in result["errors"]), 2)

    def test_missing_effect_fails(self):
        facts = copy.deepcopy(self.expected["facts"])
        del facts["effects"]["fog"]
        result = self.check(self.run_receipt("left", facts), self.run_receipt("right"))
        self.assertFalse(result["eligible"])
        self.assertIn("missing ['fog']", result["errors"][0])

    def test_swapped_or_tampered_frame_data_fails(self):
        left = self.run_receipt("left")
        right = self.run_receipt("right", ticks=[30, 32])
        self.assertIn("exact ordered measured ticks", self.check(left, right)["errors"][0])
        right = self.run_receipt("right", image_bytes=30)
        self.assertIn("Readback byte count", self.check(left, right)["errors"][0])
        right = self.run_receipt("right")
        (right.parent / "image-payload").write_bytes(bytes([1]) * 32)
        self.assertIn("SHA-256 mismatch", self.check(left, right)["errors"][0])

    def test_presentation_and_timer_boundary_mismatch_fails(self):
        facts = copy.deepcopy(self.expected["facts"])
        facts["presentation"]["exit"] = "compositor"
        facts["timing"]["begin"] = "inside-post"
        result = self.check(self.run_receipt("left"), self.run_receipt("right", facts))
        self.assertFalse(result["eligible"])
        for field in ("presentation.exit", "timing.begin"):
            self.assertTrue(any(field in error for error in result["errors"]), result)

    def test_legacy_or_reused_capture_fails(self):
        left = self.run_receipt("left")
        put(self.root, "legacy.json", {"scenarios": []})
        self.assertIn("unsupported receipt", self.check(left, self.root / "legacy.json")["errors"][0])
        self.assertIn("independent observations", self.check(left, left)["errors"][0])


if __name__ == "__main__":
    unittest.main()
