//! Deferred job queue for `schedule_job` (TS JobQueue parity). Command log lives in #17.

use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct ScheduledJob {
    pub id: u32,
    pub name: String,
    pub tool: String,
    pub args: Value,
    pub delay: u32,
}

#[derive(Debug, Default)]
pub struct JobQueue {
    next_id: u32,
    jobs: Vec<ScheduledJob>,
}

impl JobQueue {
    pub fn schedule(
        &mut self,
        name: impl Into<String>,
        tool: impl Into<String>,
        args: Value,
        delay_frames: u32,
    ) -> u32 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.jobs.push(ScheduledJob {
            id,
            name: name.into(),
            tool: tool.into(),
            args,
            delay: delay_frames,
        });
        id
    }

    pub fn drain(&mut self) -> Vec<ScheduledJob> {
        std::mem::take(&mut self.jobs)
    }

    pub fn advance(&mut self, frames: u32) -> Vec<ScheduledJob> {
        let mut due = Vec::new();
        for _ in 0..frames.max(1) {
            let mut keep = Vec::new();
            for mut job in self.jobs.drain(..) {
                if job.delay > 0 {
                    job.delay -= 1;
                    keep.push(job);
                } else {
                    due.push(job);
                }
            }
            self.jobs = keep;
        }
        due
    }

    #[allow(dead_code)]
    pub fn snapshot(&self) -> Value {
        let jobs: Vec<Value> = self
            .jobs
            .iter()
            .map(|j| json!({ "id": j.id, "name": j.name, "delay": j.delay, "tool": j.tool }))
            .collect();
        json!({ "pending": jobs.len(), "jobs": jobs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_fires_after_delay() {
        let mut q = JobQueue::default();
        q.schedule("a", "ping", json!({}), 2);
        assert!(q.advance(1).is_empty());
        assert!(q.advance(1).is_empty());
        assert_eq!(q.advance(1).len(), 1);
    }
}
