//! Automatic client-side prediction with rollback and misprediction smoothing
//! (`net.network_prediction`, `req.auto_prediction`).
//!
//! A game marks a replicated component as *predicted* by registering a deterministic step
//! function for its type id. After that nothing else is written by hand: the client steps every
//! predicted component each time it sends an input, keeps a history of the predicted states, and
//! when the server's authoritative state arrives it compares it with what it predicted for that
//! same input tick. A match costs nothing; a mismatch rolls the component back to the
//! authoritative value and replays the inputs the server has not yet acknowledged. The server
//! runs the same step function on the same inputs, so a correct game never rolls back.

use super::PlayerInputCmd;
use glam::Vec3;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// Deterministic step of one predicted component: state bytes, one input, one fixed step.
pub type PredictStepFn = fn(&mut Vec<u8>, &PlayerInputCmd, f32);

/// Registry of predicted component types. Registering a type here is what marks it predicted.
#[derive(Clone, Default)]
pub struct PredictedRegistry {
    steps: BTreeMap<u16, PredictStepFn>,
}

impl fmt::Debug for PredictedRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PredictedRegistry")
            .field("types", &self.steps.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl PredictedRegistry {
    pub fn register(&mut self, type_id: u16, step: PredictStepFn) {
        self.steps.insert(type_id, step);
    }

    pub fn is_predicted(&self, type_id: u16) -> bool {
        self.steps.contains_key(&type_id)
    }

    pub fn get(&self, type_id: u16) -> Option<PredictStepFn> {
        self.steps.get(&type_id).copied()
    }

    pub fn type_ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.steps.keys().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// Rollback counters, also the data behind a rollback debug overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PredictionStats {
    /// Authoritative updates that matched the prediction exactly.
    pub confirmed: u64,
    /// Authoritative updates that disagreed and forced a rollback + replay.
    pub rollbacks: u64,
    pub replayed_inputs: u64,
    /// Largest local-actor position error seen at a reconcile, millimetres.
    pub max_actor_error_mm: f32,
    /// Corrections too large to blend that were snapped instead.
    pub snaps: u64,
    /// Tick of the most recent rollback (0 = none).
    pub last_rollback_tick: u32,
}

const HISTORY_TICKS: usize = 256;

/// Predicted component states for the local entity, with per-input-tick history.
#[derive(Clone, Debug, Default)]
pub struct PredictedStates {
    pub stats: PredictionStats,
    states: BTreeMap<u16, Vec<u8>>,
    history: VecDeque<(u32, BTreeMap<u16, Vec<u8>>)>,
}

impl PredictedStates {
    pub fn get(&self, type_id: u16) -> Option<&Vec<u8>> {
        self.states.get(&type_id)
    }

    /// Seed a component the first time it is seen (from the join snapshot).
    pub fn adopt_if_missing(&mut self, type_id: u16, payload: &[u8]) {
        self.states
            .entry(type_id)
            .or_insert_with(|| payload.to_vec());
    }

    /// Step every registered component once for `input` and remember the result under its tick.
    pub fn step_all(&mut self, reg: &PredictedRegistry, input: &PlayerInputCmd, dt: f32) {
        for (type_id, state) in &mut self.states {
            if let Some(step) = reg.get(*type_id) {
                step(state, input, dt);
            }
        }
        if self.history.len() >= HISTORY_TICKS {
            self.history.pop_front();
        }
        self.history.push_back((input.tick, self.states.clone()));
    }

    /// Reconcile one component against the server's value for `acked_tick`.
    /// Returns true when a rollback happened.
    pub fn reconcile(
        &mut self,
        reg: &PredictedRegistry,
        type_id: u16,
        authoritative: &[u8],
        acked_tick: u32,
        unacked: &VecDeque<PlayerInputCmd>,
        dt: f32,
    ) -> bool {
        let stats = &mut self.stats;
        let predicted_then = self
            .history
            .iter()
            .rev()
            .find(|(t, _)| *t == acked_tick)
            .and_then(|(_, m)| m.get(&type_id));
        if predicted_then.is_some_and(|p| p.as_slice() == authoritative) {
            stats.confirmed += 1;
            return false;
        }
        let Some(step) = reg.get(type_id) else {
            return false;
        };
        let mut state = authoritative.to_vec();
        let mut replayed = 0u64;
        for inp in unacked.iter().filter(|i| i.tick > acked_tick) {
            step(&mut state, inp, dt);
            replayed += 1;
            // Keep history consistent with the corrected timeline.
            if let Some((_, m)) = self.history.iter_mut().find(|(t, _)| *t == inp.tick) {
                m.insert(type_id, state.clone());
            }
        }
        self.states.insert(type_id, state);
        stats.rollbacks += 1;
        stats.replayed_inputs += replayed;
        stats.last_rollback_tick = acked_tick;
        true
    }
}

/// Exponentially decaying visual offset: a rollback moves the simulated state instantly but the
/// rendered state glides to it, so small mispredictions are invisible.
#[derive(Clone, Copy, Debug)]
pub struct ErrorSmoother {
    offset: Vec3,
    /// Seconds for the visual error to halve.
    pub half_life_s: f32,
    /// Errors larger than this (metres) are teleports and are not blended.
    pub snap_threshold_m: f32,
}

impl Default for ErrorSmoother {
    fn default() -> Self {
        Self {
            offset: Vec3::ZERO,
            half_life_s: 0.08,
            snap_threshold_m: 2.0,
        }
    }
}

impl ErrorSmoother {
    /// Register a correction of `error` (old predicted minus new corrected). Returns true when
    /// it was too large to blend and the visual offset was reset instead.
    pub fn add_error(&mut self, error: Vec3) -> bool {
        if error.length() > self.snap_threshold_m {
            self.offset = Vec3::ZERO;
            return true;
        }
        self.offset += error;
        false
    }

    pub fn decay(&mut self, dt_s: f32) {
        let k = 0.5f32.powf(dt_s.max(0.0) / self.half_life_s.max(1e-3));
        self.offset *= k;
        if self.offset.length_squared() < 1e-8 {
            self.offset = Vec3::ZERO;
        }
    }

    pub fn offset(&self) -> Vec3 {
        self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_input(state: &mut Vec<u8>, input: &PlayerInputCmd, _dt: f32) {
        let mut v = i32::from_le_bytes(state[..4].try_into().unwrap());
        v += (input.move_x * 10.0).round() as i32;
        *state = v.to_le_bytes().to_vec();
    }

    fn inp(tick: u32) -> PlayerInputCmd {
        PlayerInputCmd {
            tick,
            move_x: 1.0,
            ..Default::default()
        }
    }

    fn val(s: &[u8]) -> i32 {
        i32::from_le_bytes(s[..4].try_into().unwrap())
    }

    #[test]
    fn matching_authority_never_rolls_back() {
        let mut reg = PredictedRegistry::default();
        reg.register(1, add_input);
        let mut st = PredictedStates::default();
        st.adopt_if_missing(1, &0i32.to_le_bytes());
        let mut unacked = VecDeque::new();
        for t in 1..=5 {
            st.step_all(&reg, &inp(t), 1.0 / 60.0);
            unacked.push_back(inp(t));
        }
        // Server's state after tick 3 is 30: identical to what was predicted.
        let rolled = st.reconcile(&reg, 1, &30i32.to_le_bytes(), 3, &unacked, 1.0 / 60.0);
        assert!(!rolled);
        assert_eq!(st.stats.confirmed, 1);
        assert_eq!(val(st.get(1).unwrap()), 50);
    }

    #[test]
    fn mismatch_rolls_back_and_replays_unacked_inputs() {
        let mut reg = PredictedRegistry::default();
        reg.register(1, add_input);
        let mut st = PredictedStates::default();
        st.adopt_if_missing(1, &0i32.to_le_bytes());
        let mut unacked = VecDeque::new();
        for t in 1..=5 {
            st.step_all(&reg, &inp(t), 1.0 / 60.0);
            unacked.push_back(inp(t));
        }
        // The server disagrees about tick 3 (a hit knocked the value back to 7).
        let rolled = st.reconcile(&reg, 1, &7i32.to_le_bytes(), 3, &unacked, 1.0 / 60.0);
        assert!(rolled);
        assert_eq!(st.stats.rollbacks, 1);
        assert_eq!(st.stats.replayed_inputs, 2);
        // 7 + inputs 4 and 5.
        assert_eq!(val(st.get(1).unwrap()), 27);
    }

    #[test]
    fn smoother_blends_small_errors_and_snaps_large_ones() {
        let mut s = ErrorSmoother::default();
        assert!(!s.add_error(Vec3::new(0.1, 0.0, 0.0)));
        assert!((s.offset().x - 0.1).abs() < 1e-6);
        s.decay(0.08);
        assert!((s.offset().x - 0.05).abs() < 1e-3);
        for _ in 0..200 {
            s.decay(0.016);
        }
        assert_eq!(s.offset(), Vec3::ZERO);
        assert!(s.add_error(Vec3::new(5.0, 0.0, 0.0)));
        assert_eq!(s.offset(), Vec3::ZERO);
    }
}
