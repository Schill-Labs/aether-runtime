//! Tool-Loop Lockstep Soak (TLLS) — agent-first stability invention.
//!
//! Not Unreal Gauntlet / PIE automation: those exercise editor sessions and
//! pixels. TLLS fuzzes `aether.call` opcodes under a fixed seed, runs twin
//! `ToolRuntime`s in lockstep, and gates on identical `world_hash` + zero panics.
//! Agents can call `stability_soak` themselves.

use crate::dispatch::ToolRuntime;
use crate::hash::world_hash_layout;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const KINDS: &[&str] = &[
    "orb", "crystal", "monolith", "tower", "knot", "spire", "arch", "drone",
];
const MOODS: &[&str] = &["dusk", "neon", "storm", "ember", "crystal"];
/// Fixed dt for deterministic agent sim steps (60 Hz).
pub const FIXED_DT: f32 = 1.0 / 60.0;

/// Tiny XorShift64 — soak sequences must be seed-stable across CI runs.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u64() as f32) / (u64::MAX as f32)
    }

    fn gen_usize(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() as usize) % n
    }
}

/// Measured soak outcome for scorecard + CI gates.
#[derive(Debug, Clone)]
pub struct SoakReport {
    pub ok: bool,
    pub seed: u64,
    pub steps: usize,
    pub checkpoints: usize,
    pub hash_agreements: usize,
    pub hash_mismatches: usize,
    pub panics: usize,
    pub tool_errors: usize,
    pub final_hash_a: String,
    pub final_hash_b: String,
    /// agreements / max(checkpoints, 1) when crash-free; else 0.
    pub pass_rate: f64,
    pub crash_free: bool,
}

impl SoakReport {
    /// Scorecard index 0..1 — crash-free + full lockstep agree ⇒ 1.0.
    pub fn stability_index(&self) -> f64 {
        if !self.crash_free || self.hash_mismatches > 0 {
            return 0.0;
        }
        self.pass_rate.clamp(0.0, 1.0)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "seed": self.seed,
            "steps": self.steps,
            "checkpoints": self.checkpoints,
            "hash_agreements": self.hash_agreements,
            "hash_mismatches": self.hash_mismatches,
            "panics": self.panics,
            "tool_errors": self.tool_errors,
            "final_hash_a": self.final_hash_a,
            "final_hash_b": self.final_hash_b,
            "pass_rate": self.pass_rate,
            "crash_free": self.crash_free,
            "stability_index": self.stability_index(),
            "invention": "tool_loop_lockstep_soak",
            "note": "Twin ToolRuntime + world_hash lockstep — not Unreal Gauntlet/PIE",
        })
    }
}

fn fuzz_op(rng: &mut Rng, ids: &[i32]) -> (String, Value) {
    // Weighted toward mutators + fixed-dt sim; avoid hang/GPU paths.
    match rng.gen_usize(10) {
        0 => (
            "spawn".into(),
            json!({
                "kind": KINDS[rng.gen_usize(KINDS.len())],
                "x": (rng.next_f32() - 0.5) * 20.0,
                "y": rng.next_f32() * 2.0,
                "z": (rng.next_f32() - 0.5) * 20.0,
                "scale": 0.5 + rng.next_f32(),
                "yaw": rng.next_f32() * std::f32::consts::TAU,
            }),
        ),
        1 if !ids.is_empty() => {
            let id = ids[rng.gen_usize(ids.len())];
            (
                "set_transform".into(),
                json!({
                    "id": id,
                    "x": (rng.next_f32() - 0.5) * 16.0,
                    "y": rng.next_f32() * 3.0,
                    "z": (rng.next_f32() - 0.5) * 16.0,
                }),
            )
        }
        2 if !ids.is_empty() => {
            let id = ids[rng.gen_usize(ids.len())];
            ("despawn".into(), json!({ "id": id }))
        }
        3 => (
            "sim_step".into(),
            json!({ "seconds": FIXED_DT }),
        ),
        4 => (
            "set_mood".into(),
            json!({ "mood": MOODS[rng.gen_usize(MOODS.len())] }),
        ),
        5 => (
            "set_camera".into(),
            json!({
                "x": (rng.next_f32() - 0.5) * 10.0,
                "y": 2.0 + rng.next_f32() * 4.0,
                "z": 8.0 + rng.next_f32() * 6.0,
                "yaw": (rng.next_f32() - 0.5) * 2.0,
                "pitch": -0.3,
            }),
        ),
        6 => (
            "burst_spawn".into(),
            json!({ "count": 4 + rng.gen_usize(12) as u32, "kind": "orb" }),
        ),
        7 => ("undo_checkpoint".into(), json!({ "label": "soak" })),
        8 => ("undo".into(), json!({})),
        9 if !ids.is_empty() => {
            let id = ids[rng.gen_usize(ids.len())];
            (
                "impulse".into(),
                json!({
                    "id": id,
                    "x": (rng.next_f32() - 0.5) * 2.0,
                    "y": rng.next_f32(),
                    "z": (rng.next_f32() - 0.5) * 2.0,
                }),
            )
        }
        _ => ("ping".into(), json!({})),
    }
}

fn sync_ids(rt: &ToolRuntime) -> Vec<i32> {
    rt.world.values().map(|e| e.id).collect()
}

fn apply_op(rt: &mut ToolRuntime, tool: &str, args: Value) -> Result<Value, String> {
    rt.call(tool, args)
}

/// Twin-runtime lockstep soak. Same seed → identical `world_hash` every checkpoint.
pub fn lockstep_soak(seed: u64, steps: usize, checkpoint_every: usize) -> SoakReport {
    let steps = steps.clamp(1, 50_000);
    let every = checkpoint_every.max(1);

    let ran = catch_unwind(AssertUnwindSafe(|| {
        let mut a = ToolRuntime::new();
        let mut b = ToolRuntime::new();
        let _ = a.call("sim_pause", json!({ "paused": true }));
        let _ = b.call("sim_pause", json!({ "paused": true }));
        let _ = a.call("clear", json!({ "all": true }));
        let _ = b.call("clear", json!({ "all": true }));

        let mut rng = Rng::new(seed);
        let mut ids: Vec<i32> = Vec::new();
        let mut agreements = 0usize;
        let mut mismatches = 0usize;
        let mut tool_errors = 0usize;
        let mut checkpoints = 0usize;

        for i in 0..steps {
            let (tool, args) = fuzz_op(&mut rng, &ids);
            match apply_op(&mut a, &tool, args.clone()) {
                Ok(v) => {
                    if tool == "spawn" {
                        if let Some(id) = v.get("id").and_then(|x| x.as_i64()) {
                            ids.push(id as i32);
                        }
                    }
                    if tool == "despawn" {
                        ids = sync_ids(&a);
                    }
                    if tool == "clear" || tool == "undo" || tool == "burst_spawn" {
                        ids = sync_ids(&a);
                    }
                }
                Err(_) => tool_errors += 1,
            }
            // Twin must see the same opcode even if A soft-errored (keep lockstep).
            let _ = apply_op(&mut b, &tool, args);

            if (i + 1) % every == 0 || i + 1 == steps {
                checkpoints += 1;
                let (ha, _) = world_hash_layout(&a.world);
                let (hb, _) = world_hash_layout(&b.world);
                if ha == hb {
                    agreements += 1;
                } else {
                    mismatches += 1;
                }
            }
        }

        let (final_a, _) = world_hash_layout(&a.world);
        let (final_b, _) = world_hash_layout(&b.world);
        (agreements, mismatches, tool_errors, checkpoints, final_a, final_b)
    }));

    match ran {
        Ok((agreements, mismatches, tool_errors, checkpoints, final_a, final_b)) => {
            let crash_free = true;
            let pass_rate = if checkpoints == 0 {
                0.0
            } else {
                agreements as f64 / checkpoints as f64
            };
            let ok = crash_free && mismatches == 0 && final_a == final_b;
            SoakReport {
                ok,
                seed,
                steps,
                checkpoints,
                hash_agreements: agreements,
                hash_mismatches: mismatches,
                panics: 0,
                tool_errors,
                final_hash_a: final_a,
                final_hash_b: final_b,
                pass_rate,
                crash_free,
            }
        }
        Err(_) => SoakReport {
            ok: false,
            seed,
            steps,
            checkpoints: 0,
            hash_agreements: 0,
            hash_mismatches: 0,
            panics: 1,
            tool_errors: 0,
            final_hash_a: String::new(),
            final_hash_b: String::new(),
            pass_rate: 0.0,
            crash_free: false,
        },
    }
}

/// Default CI soak: seed 0xAET4E4, 2k steps, hash every 32 ops.
pub fn ci_soak() -> SoakReport {
    lockstep_soak(0xAE74E4, 2_000, 32)
}

impl ToolRuntime {
    /// Agent tool: run lockstep soak and stash index into last_bench.
    pub fn tool_stability_soak(&mut self, args: Value) -> Result<Value, String> {
        let seed = args.get("seed").and_then(|v| v.as_u64()).unwrap_or(0xAE74E4);
        let steps = args
            .get("steps")
            .and_then(|v| v.as_u64())
            .unwrap_or(512)
            .clamp(1, 10_000) as usize;
        let checkpoint_every = args
            .get("checkpoint_every")
            .and_then(|v| v.as_u64())
            .unwrap_or(16)
            .clamp(1, 1_000) as usize;
        let report = lockstep_soak(seed, steps, checkpoint_every);
        self.last_bench.stability_soak = report.stability_index();
        self.last_bench.deterministic_sim = if report.ok { 1.0 } else { 0.5 };
        Ok(report.to_json())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockstep_agree_short() {
        let r = lockstep_soak(42, 256, 8);
        assert!(r.crash_free, "soak panicked");
        assert_eq!(r.hash_mismatches, 0, "world_hash diverged");
        assert!(r.ok, "soak failed: {:?}", r);
        assert_eq!(r.stability_index(), 1.0);
    }

    #[test]
    fn same_seed_same_final_hash() {
        let a = lockstep_soak(7, 128, 16);
        let b = lockstep_soak(7, 128, 16);
        assert_eq!(a.final_hash_a, b.final_hash_a);
        assert!(a.ok && b.ok);
    }

    #[test]
    fn different_seed_may_differ() {
        let a = lockstep_soak(1, 64, 8);
        let b = lockstep_soak(2, 64, 8);
        assert!(a.ok && b.ok);
        // Extremely unlikely identical under different fuzz streams.
        assert_ne!(a.final_hash_a, b.final_hash_a);
    }
}
