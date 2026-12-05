//! Parameter / modulation system: named gameplay values (RTPCs) bound through curves to DSP and
//! voice parameters. The game thread owns the name table and writes values; the audio thread owns
//! the evaluated bindings and applies them once per block with smoothing.

use super::clip::AudioError;
use super::spatial::CustomCurve;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_PARAMS: usize = 256;
pub const MAX_TAGS: usize = 256;
pub const MAX_META_INPUTS: usize = 16;

/// What a binding drives, expressed with resolved indices (the audio thread never looks up names).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ModTarget {
    /// Offset in dB added to a bus fader.
    BusGainDb { bus: u16 },
    /// Any effect parameter (see [`super::bus::EffectRuntime::set_param`] for indices).
    EffectParam { bus: u16, effect: u8, param: u8 },
    /// Linear volume multiplier on every voice carrying `tag`.
    VoiceVolume { tag: u16 },
    /// Pitch multiplier on every voice carrying `tag`.
    VoicePitch { tag: u16 },
    /// Low-pass cutoff in Hz on every voice carrying `tag` (0 = off).
    VoiceLowpassHz { tag: u16 },
    /// Input of the procedural (MetaSound) graph running in voices carrying `tag`.
    MetaInput { tag: u16, input: u8 },
    /// Tempo of the musical clock in BPM.
    ClockTempo,
    /// Music layer intensity (0..1) that gates stem layers.
    MusicIntensity,
}

/// One live binding evaluated on the audio thread.
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub param: u16,
    pub target: ModTarget,
    pub curve: CustomCurve,
    /// One-pole smoothing time constant in seconds (0 = immediate).
    pub smoothing_s: f32,
    pub state: f32,
    pub primed: bool,
}

impl Binding {
    pub fn new(param: u16, target: ModTarget, curve: CustomCurve, smoothing_s: f32) -> Self {
        Self { param, target, curve, smoothing_s, state: 0.0, primed: false }
    }

    /// Evaluate for the current parameter value over a block of `dt` seconds.
    #[inline]
    pub fn evaluate(&mut self, value: f32, dt: f32) -> f32 {
        let target = self.curve.eval(value);
        if !self.primed || self.smoothing_s <= 0.0 {
            self.state = target;
            self.primed = true;
        } else {
            let a = 1.0 - (-dt / self.smoothing_s).exp();
            self.state += (target - self.state) * a;
        }
        self.state
    }
}

/// Authored binding (uses names; resolved against the live bus graph and parameter table).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BindingDesc {
    pub param: String,
    pub target: TargetDesc,
    /// `(param_value, target_value)` points, piecewise linear, sorted by param value.
    pub curve: Vec<(f32, f32)>,
    pub smoothing_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetDesc {
    BusGainDb { bus: String },
    EffectParam { bus: String, effect: u8, param: u8 },
    VoiceVolume { tag: u16 },
    VoicePitch { tag: u16 },
    VoiceLowpassHz { tag: u16 },
    MetaInput { tag: u16, input: u8 },
    ClockTempo,
    MusicIntensity,
}

/// Game-thread name table: `"health" -> ParamId`.
#[derive(Clone, Debug, Default)]
pub struct ParamTable {
    names: BTreeMap<String, u16>,
    values: Vec<f32>,
}

impl ParamTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Id for `name`, creating the parameter on first use.
    pub fn id(&mut self, name: &str) -> Result<u16, AudioError> {
        if let Some(&id) = self.names.get(name) {
            return Ok(id);
        }
        if self.values.len() >= MAX_PARAMS {
            return Err(AudioError::InvalidGraph(format!("more than {MAX_PARAMS} audio parameters")));
        }
        let id = self.values.len() as u16;
        self.names.insert(name.to_string(), id);
        self.values.push(0.0);
        Ok(id)
    }

    pub fn lookup(&self, name: &str) -> Option<u16> {
        self.names.get(name).copied()
    }

    pub fn set(&mut self, id: u16, v: f32) {
        if let Some(slot) = self.values.get_mut(usize::from(id)) {
            *slot = v;
        }
    }

    pub fn get(&self, name: &str) -> Option<f32> {
        self.lookup(name).and_then(|i| self.values.get(usize::from(i)).copied())
    }

    /// Live `(name, value)` listing for the debug panel and agent tool.
    pub fn snapshot(&self) -> Vec<(String, f32)> {
        self.names.iter().map(|(n, &i)| (n.clone(), self.values[usize::from(i)])).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_maps_through_curve_and_smooths() {
        let curve = CustomCurve::from_points(&[(0.0, 0.0), (1.0, -24.0)]);
        let mut b = Binding::new(0, ModTarget::BusGainDb { bus: 3 }, curve, 0.0);
        assert_eq!(b.evaluate(0.5, 0.005), -12.0);
        let mut s = Binding::new(0, ModTarget::BusGainDb { bus: 3 }, curve, 0.5);
        assert_eq!(s.evaluate(0.0, 0.005), 0.0); // primes at the initial value
        let after_one = s.evaluate(1.0, 0.005);
        assert!(after_one < 0.0 && after_one > -1.0, "smoothed step {after_one}");
        for _ in 0..2000 {
            s.evaluate(1.0, 0.005);
        }
        assert!((s.state + 24.0).abs() < 0.01);
    }

    #[test]
    fn param_table_assigns_stable_ids_and_reports_values() {
        let mut t = ParamTable::new();
        let a = t.id("health").unwrap();
        let b = t.id("speed").unwrap();
        assert_ne!(a, b);
        assert_eq!(t.id("health").unwrap(), a);
        t.set(b, 12.5);
        assert_eq!(t.get("speed"), Some(12.5));
        assert_eq!(t.get("missing"), None);
        assert_eq!(t.snapshot().len(), 2);
    }
}
