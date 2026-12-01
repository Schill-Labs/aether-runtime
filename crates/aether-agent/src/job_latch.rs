//! JobLatch — agent deferred job/schedule seal (not Unity Job System / UE TaskGraph panels).
//!
//! closes-parity: jobs/defer · extends soa_step / schedule_job.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct JobLatch {
    pub last_hash: Option<String>,
}

impl JobLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a job graph: id + deps joined + priority.
    pub fn seal(&mut self, id: &str, deps: &[String], priority: u8) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if deps.len() > 64 {
            return Err("deps must be ≤64".into());
        }
        if priority > 15 {
            return Err("priority must be 0..15".into());
        }
        let mut d = deps
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        d.sort();
        let joined = d.join(",");
        let payload = format!("job|{id}|{joined}|{priority}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "job_hash": hash,
            "id": id,
            "dep_count": d.len(),
            "priority": priority,
            "technique": "job_latch",
            "not": "unity_job_ue_taskgraph",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut j = JobLatch::default();
        let deps = vec!["physics".into(), "anim".into()];
        let out = j.seal("frame_post", &deps, 3).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["dep_count"], 2);
    }
}
