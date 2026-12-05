//! Animation update-rate budgeting (`anim.budget_allocator`).
//!
//! Given a per-frame animation time budget, the allocator assigns every character an
//! evaluation interval (1, 2, 3, 4, 6, 8 frames, or a long interval when not visible), giving
//! the cheapest intervals to the least important characters first. Characters evaluate on
//! staggered frames; on skipped frames the displayed pose is interpolated between the last two
//! evaluated poses (a lag of at most one interval at far LODs, none at interval 1) and root
//! motion is spread evenly so positions do not step.

use crate::anim_clip::{Pose, RootXf};
use crate::anim_graph_rt::AnimGraphInstance;
use glam::Quat;
use rayon::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct BudgetInput {
    /// Larger is more important (screen coverage, gameplay relevance).
    pub importance: f32,
    pub visible: bool,
}

#[derive(Clone, Debug)]
pub struct BudgetSettings {
    /// Target cost of all evaluations per frame, milliseconds of single-thread work.
    pub budget_ms: f32,
    pub intervals: Vec<u32>,
    pub hidden_interval: u32,
}

impl Default for BudgetSettings {
    fn default() -> Self {
        Self { budget_ms: 4.0, intervals: vec![1, 2, 3, 4, 6, 8], hidden_interval: 16 }
    }
}

#[derive(Clone, Debug)]
pub struct AnimBudget {
    pub settings: BudgetSettings,
    /// Measured cost of one evaluation (exponential moving average), milliseconds.
    pub cost_ms: f32,
}

impl AnimBudget {
    pub fn new(settings: BudgetSettings, initial_cost_ms: f32) -> Self {
        Self { settings, cost_ms: initial_cost_ms.max(1.0e-5) }
    }

    /// Fold in a measurement of `evaluations` evaluations that took `thread_ms` of work.
    pub fn observe(&mut self, evaluations: usize, thread_ms: f32) {
        if evaluations > 0 && thread_ms.is_finite() {
            let per = (thread_ms / evaluations as f32).max(1.0e-6);
            self.cost_ms += (per - self.cost_ms) * 0.2;
        }
    }

    /// Evaluation interval per character. Deterministic for equal inputs.
    pub fn plan(&self, inputs: &[BudgetInput]) -> Vec<u32> {
        let levels = &self.settings.intervals;
        let mut out: Vec<u32> = inputs.iter().map(|i| if i.visible { levels[0] } else { self.settings.hidden_interval }).collect();
        let cost = |out: &[u32]| out.iter().map(|&i| self.cost_ms / i as f32).sum::<f32>();
        // sacrifice the least important visible characters first: push each to the slowest
        // interval until the plan fits, then give the last one back as much rate as still fits
        let mut order: Vec<usize> = (0..inputs.len()).filter(|&i| inputs[i].visible).collect();
        order.sort_by(|&a, &b| inputs[a].importance.total_cmp(&inputs[b].importance).then(a.cmp(&b)));
        let mut total = cost(&out);
        let slowest = *levels.last().unwrap();
        for &c in &order {
            if total <= self.settings.budget_ms {
                break;
            }
            let before = self.cost_ms / out[c] as f32;
            out[c] = slowest;
            total += self.cost_ms / slowest as f32 - before;
            if total <= self.settings.budget_ms {
                for &l in levels.iter() {
                    let t2 = total - self.cost_ms / slowest as f32 + self.cost_ms / l as f32;
                    if t2 <= self.settings.budget_ms {
                        out[c] = l;
                        break;
                    }
                }
            }
        }
        out
    }
}

pub struct BudgetedCharacter {
    pub inst: AnimGraphInstance,
    interval: u32,
    since: u32,
    accum_dt: f32,
    prev: Pose,
    cur: Pose,
    shown: Pose,
    started: bool,
    root_rate: RootXf,
    root_pending: RootXf,
}

impl BudgetedCharacter {
    pub fn new(inst: AnimGraphInstance) -> Self {
        let p = inst.pose().clone();
        Self { inst, interval: 1, since: 0, accum_dt: 0.0, prev: p.clone(), cur: p.clone(), shown: p, started: false, root_rate: RootXf::IDENTITY, root_pending: RootXf::IDENTITY }
    }

    fn step(&mut self, dt: f32, interval: u32, frame: u64, index: usize) -> bool {
        self.accum_dt += dt;
        self.interval = interval.max(1);
        let due = !self.started || (frame + index as u64).is_multiple_of(self.interval as u64);
        if due {
            self.inst.tick(self.accum_dt);
            self.accum_dt = 0.0;
            self.prev.copy_from(&self.cur);
            self.cur.copy_from(self.inst.pose());
            if !self.started {
                self.prev.copy_from(&self.cur);
                self.started = true;
            }
            self.since = 0;
            let rm = self.inst.take_root_motion();
            let f = 1.0 / self.interval as f32;
            self.root_rate = RootXf { t: rm.t * f, r: Quat::IDENTITY.slerp(rm.r, f) };
        } else {
            self.since += 1;
        }
        let alpha = ((self.since + 1) as f32 / self.interval as f32).clamp(0.0, 1.0);
        self.shown.copy_from(&self.prev);
        self.shown.blend_from(&self.cur, alpha, None);
        let shown = std::mem::replace(&mut self.shown, Pose::new(0, 0));
        self.inst.skin_from_pose(&shown);
        self.shown = shown;
        self.root_pending = self.root_pending.then(self.root_rate);
        due
    }

    /// Displayed (possibly interpolated) pose.
    pub fn shown_pose(&self) -> &Pose {
        &self.shown
    }

    /// Root motion to apply this frame (smoothed across skipped frames).
    pub fn take_root_motion(&mut self) -> RootXf {
        std::mem::replace(&mut self.root_pending, RootXf::IDENTITY)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BudgetFrameStats {
    pub evaluated: usize,
    pub skipped: usize,
    pub planned_cost_ms: f32,
    pub wall_ms: f32,
}

pub struct BudgetedCrowd {
    pub chars: Vec<BudgetedCharacter>,
    pub budget: AnimBudget,
    frame: u64,
}

impl BudgetedCrowd {
    pub fn new(chars: Vec<AnimGraphInstance>, settings: BudgetSettings) -> Self {
        Self { chars: chars.into_iter().map(BudgetedCharacter::new).collect(), budget: AnimBudget::new(settings, 0.02), frame: 0 }
    }

    /// Run one frame. `inputs` must have one entry per character.
    pub fn update(&mut self, dt: f32, inputs: &[BudgetInput]) -> BudgetFrameStats {
        assert_eq!(inputs.len(), self.chars.len(), "one budget input per character");
        let plan = self.budget.plan(inputs);
        let frame = self.frame;
        self.frame += 1;
        let t0 = std::time::Instant::now();
        let evaluated: usize = self.chars.par_iter_mut().enumerate().map(|(i, c)| c.step(dt, plan[i], frame, i) as usize).sum();
        let wall_ms = t0.elapsed().as_secs_f32() * 1000.0;
        let planned_cost_ms = plan.iter().map(|&i| self.budget.cost_ms / i as f32).sum();
        BudgetFrameStats { evaluated, skipped: self.chars.len() - evaluated, planned_cost_ms, wall_ms }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(n: usize) -> Vec<BudgetInput> {
        (0..n).map(|i| BudgetInput { importance: (n - i) as f32, visible: i % 10 != 9 }).collect()
    }

    #[test]
    fn plan_fits_the_budget_and_spares_important_characters() {
        let b = AnimBudget::new(BudgetSettings { budget_ms: 10.0, ..Default::default() }, 0.05);
        let inp = inputs(1000);
        let plan = b.plan(&inp);
        let cost: f32 = plan.iter().map(|&i| 0.05 / i as f32).sum();
        assert!(cost <= 10.0 + 1.0e-3, "planned cost {cost}");
        assert_eq!(plan[0], 1, "most important character updates every frame");
        assert!(plan[998] > plan[0], "least important visible character is throttled");
        assert_eq!(plan[9], 16, "hidden characters use the long interval");
        assert_eq!(plan, b.plan(&inp), "deterministic");
        // a generous budget changes nothing
        let free = AnimBudget::new(BudgetSettings { budget_ms: 1000.0, ..Default::default() }, 0.05);
        assert!(free.plan(&inp).iter().enumerate().all(|(i, &v)| v == if inp[i].visible { 1 } else { 16 }));
    }

    #[test]
    fn observe_tracks_measured_cost() {
        let mut b = AnimBudget::new(BudgetSettings::default(), 0.01);
        for _ in 0..50 {
            b.observe(100, 10.0);
        }
        assert!((b.cost_ms - 0.1).abs() < 0.01, "{}", b.cost_ms);
    }
}
