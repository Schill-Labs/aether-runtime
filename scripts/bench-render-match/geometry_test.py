"""Regression tests for the geometry extension of render-match."""

from pathlib import Path
import tempfile
import unittest

from geometry import (WORKLOADS, entry, qualify, read_geometry_run, read_json, record_run, sha, write)


CHECKS = {
    "shared_asset": ("detail_transition", "temporal_stability"),
    "over_budget": ("coarse_fallback",),
    "mixed_scene": ("mixed_depth", "temporal_stability"),
    "entity_churn": ("temporal_stability",),
    "cold_travel": ("coarse_fallback", "temporal_stability"),
    "read_faults_and_replacement": ("delayed_read", "failed_read", "generation_replacement"),
}


class GeometryGateTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        active = {"supported": True, "requested": True, "active": True, "fallback": None}
        capture = {
            "extent": [1, 1], "warmup_ticks": 2, "build": __file__,
            "adapter": {"name": "fixture", "backend": "Dx12", "driver": "fixture-driver",
                        "driver_info": "", "class": "Physical", "device_type": "DiscreteGpu"},
            "requested": {"micromesh": True, "visibility_buffer": True, "pixel_error": 1.5},
            "capabilities": {**dict.fromkeys(("micromesh", "visibility_buffer", "gpu_timestamps", "gpu_paging"), True),
                             "enabled_features": "MULTI_DRAW_INDIRECT_COUNT | INDIRECT_FIRST_INSTANCE"},
        }
        self.paths = []
        self.contract = {"schema": "aether.render-match/1", "profile": "geometry", "workloads": {}}
        invocation = {"source_revision": "a" * 40, "dirty": False,
                      "command": ["cargo", "test"], "environment": {}, "os_build": "fixture-os"}
        for workload in WORKLOADS:
            root = self.root / workload
            root.mkdir()
            frames = [{
                "tick": tick, "frame_id": tick, "gpu_submitted": True, "pixel_error": 1.5,
                "micromesh": active, "visibility_buffer": active, "skinned": True, "water": True,
                "timestamp_ns": [tick * 100, tick * 100 + 50],
                "cpu_prepare_ns": 5, "cpu_submit_ns": 1, "cpu_scene_sync_ns": 1,
                "micromesh_instances": tick, "micromesh_instance_upload_bytes": 192,
                "source": {"instances": tick, "unique_assets": 1, "unique_source_triangles": 10,
                           "potential_full_detail_triangles": tick * 10},
                "allocation": {"kind": "wgpu-logical-buffer-size", "id": 1, "vertex_bytes": 6, "index_bytes": 6,
                               "descriptor_bytes": 4, "instance_bytes": 8, "scratch_buffer_bytes": 4,
                               "diagnostics_readback_bytes": 4},
                "cull": {"selected_clusters": 1, "selected_triangles": 4, "indirect_triangles": 4,
                         "detail_clusters": int(tick == 2), "coarse_clusters": int(tick == 3)},
                "accounting_only": {"modeled_resident_bytes": 4, "budget_bytes": 10},
                "page_activity": {"budget_bytes": 10, "resident_geometry_bytes": 8, "resident_pages": 1,
                                  "staging_bytes": 4, "temporary_bytes": 4, "requests": 1, "uploads": 1,
                                  "upload_bytes": 4, "misses": 1, "evictions": 1},
            } for tick in (2, 3)]
            (root / "geometry.bin").write_bytes(b"mesh")
            write(root / "trace.json", {"camera": [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]]})
            write(root / "frames.json", frames)
            (root / "frames.rgba").write_bytes(b"abcdefgh")
            record_run(self.root, workload, capture, invocation)
            checks = {name: [2, 3] for name in CHECKS[workload]}
            self.state(workload, lambda state: state.update(
                checks=checks, unpaged_geometry_bytes=30,
                page_read_events=[{"tick": 2, "outcome": outcome}
                                  for outcome in ("delayed", "failed", "generation_replaced")],
            ))
            path = root / "run.json"
            self.paths.append(path)
            _, _, facts, _ = read_geometry_run(path)
            self.contract["workloads"][workload] = {"facts": facts, "settings": capture["requested"],
                                                   "reference_frames": {
                name: {"2": sha(b"abcd"), "3": sha(b"efgh")} for name in checks
            }}

    def state(self, workload, update):
        root = self.root / workload
        payload = read_json(root / "state-payload.json")
        update(payload)
        state = read_json(root / "state.json")
        state["payload"] = write(root / "state-payload.json", payload)
        run = read_json(root / "run.json")
        run["observations"]["state"] = write(root / "state.json", state)
        write(root / "run.json", run)

    def error(self, substring):
        result = qualify(self.contract, self.paths)
        self.assertFalse(result["qualified"], result)
        self.assertIn(substring, " ".join(result["errors"]))

    def test_complete_receipts(self):
        result = qualify(self.contract, self.paths)
        self.assertTrue(result["qualified"], result)
        self.paths.pop()
        self.error("missing workloads")

    def test_accounting_is_not_residency(self):
        self.state("over_budget", lambda state: [f.update(page_activity=None) for f in state["frames"]])
        self.error("requires actual GPU page activity")

    def test_requested_does_not_prove_exercised(self):
        self.state("mixed_scene", lambda state: [
            f[name].update(active=False, fallback="SkinnedGeometry")
            for f in state["frames"] for name in ("micromesh", "visibility_buffer")
        ])
        self.error("did not draw with MicroMesh")

    def test_same_size_rebuild_is_not_geometry_sharing(self):
        self.state("shared_asset", lambda state: state["frames"][1]["allocation"].update(id=2))
        self.error("must reuse one geometry allocation")

    def test_software_is_not_hardware_evidence(self):
        root = self.root / "cold_travel"
        record = read_json(root / "state.json")
        record["facts"]["device"].update({"class": "Software", "device_type": "Cpu"})
        run = read_json(root / "run.json")
        run["observations"]["state"] = write(root / "state.json", record)
        write(root / "run.json", run)
        self.contract["workloads"]["cold_travel"]["facts"]["device"] = record["facts"]["device"]
        self.error("requires a physical GPU")

    def test_tampered_or_wrong_capture_is_rejected(self):
        root = self.root / "mixed_scene"
        raw = root / "frames.rgba"
        raw.write_bytes(b"bad data")
        self.error("SHA-256 mismatch")
        observation = read_json(root / "image.json")
        observation["payload"] = entry(raw)
        run = read_json(root / "run.json")
        run["observations"]["image"] = write(root / "image.json", observation)
        write(root / "run.json", run)
        self.error("capture differs")

    def test_missing_per_frame_timing_or_fault_events_is_rejected(self):
        self.state("entity_churn", lambda state: state["frames"][0].update(timestamp_ns=None))
        self.error("missing submission or per-frame timing")
        self.state("read_faults_and_replacement", lambda state: state.update(page_read_events=[]))
        self.error("missing observed delayed read")


if __name__ == "__main__":
    unittest.main()
