//! The bus graph: a DAG of buses, each with an insert-effect chain, a fader, meters and aux sends.
//! Authored as data ([`BusGraphDesc`]), validated and compiled on the game thread into a
//! [`CompiledBusGraph`] whose buffers and effect state are fully preallocated, then handed to the
//! audio thread by value.

use super::clip::AudioError;
use super::dsp::{
    db_lin, BiquadCoeffs, BiquadState, Compressor, CompressorParams, Convolver, DelayParams, EqParams,
    FilterKind, ImpulseResponse, Limiter, LimiterParams, LoudnessMeter, Reverb, ReverbParams, StereoDelay,
    StereoEq, BLOCK,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_BUSES: usize = 32;
pub const MAX_EFFECTS_PER_BUS: usize = 8;
pub const MAX_SENDS_PER_BUS: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectDesc {
    Eq(EqParams),
    /// `sidechain` names the bus whose output keys the detector (ducking).
    Compressor { params: CompressorParams, sidechain: Option<String> },
    Limiter(LimiterParams),
    Delay(DelayParams),
    /// Algorithmic reverb; `size` scales the room (fixed at build time).
    Reverb { params: ReverbParams, size: f32 },
    /// Partitioned-FFT convolution reverb using the named impulse-response clip.
    Convolution { ir: String, wet: f32, dry: f32 },
    Filter { kind: FilterKind, freq_hz: f32, q: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendDesc {
    pub target: String,
    pub level_db: f32,
    pub pre_fader: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusDesc {
    pub name: String,
    /// Bus whose input this bus's output is added to (`None` only for the master bus).
    pub parent: Option<String>,
    pub gain_db: f32,
    pub muted: bool,
    pub effects: Vec<EffectDesc>,
    pub sends: Vec<SendDesc>,
    /// Compute BS.1770 loudness (momentary / short-term / integrated) for this bus.
    pub meter_loudness: bool,
}

impl BusDesc {
    pub fn new(name: &str, parent: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            parent: parent.map(str::to_string),
            gain_db: 0.0,
            muted: false,
            effects: Vec::new(),
            sends: Vec::new(),
            meter_loudness: false,
        }
    }
}

/// Authored bus graph. Bus 0 must be `master`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusGraphDesc {
    pub buses: Vec<BusDesc>,
}

/// Name of the bus that carries environment reverb (voice sends land here).
pub const REVERB_BUS: &str = "reverb";

impl BusGraphDesc {
    /// The default game layout. Indices 0..8 match [`super::AudioBusId`]; bus 8 is the shared
    /// environment reverb that voices feed through their per-voice reverb sends (no bus-level send).
    pub fn default_game_graph() -> Self {
        let mut buses = vec![
            BusDesc::new("master", None),
            BusDesc::new("voice", Some("master")),
            BusDesc::new("player", Some("master")),
            BusDesc::new("sfx", Some("master")),
            BusDesc::new("world", Some("master")),
            BusDesc::new("ambience", Some("master")),
            BusDesc::new("music", Some("master")),
            BusDesc::new("ui", Some("master")),
            BusDesc::new(REVERB_BUS, Some("master")),
        ];
        buses[0].meter_loudness = true;
        buses[0].effects.push(EffectDesc::Limiter(LimiterParams { ceiling_db: -0.3, release_ms: 80.0 }));
        buses[8].effects.push(EffectDesc::Reverb {
            params: ReverbParams { rt60_s: 0.8, damping: 0.45, predelay_ms: 10.0, wet: 1.0, dry: 0.0 },
            size: 1.0,
        });
        Self { buses }
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_ascii_lowercase();
        self.buses.iter().position(|b| b.name.eq_ignore_ascii_case(&n))
    }

    /// Validate structure: unique names, master first, known parents/sends/sidechains, no cycles.
    pub fn validate(&self) -> Result<(), AudioError> {
        let bad = |m: String| Err(AudioError::InvalidGraph(m));
        if self.buses.is_empty() || self.buses[0].name != "master" || self.buses[0].parent.is_some() {
            return bad("bus 0 must be 'master' with no parent".into());
        }
        if self.buses.len() > MAX_BUSES {
            return bad(format!("{} buses exceeds the limit of {MAX_BUSES}", self.buses.len()));
        }
        for (i, b) in self.buses.iter().enumerate() {
            if self.buses[..i].iter().any(|o| o.name == b.name) {
                return bad(format!("duplicate bus name '{}'", b.name));
            }
            if b.effects.len() > MAX_EFFECTS_PER_BUS {
                return bad(format!("bus '{}' has more than {MAX_EFFECTS_PER_BUS} effects", b.name));
            }
            if b.sends.len() > MAX_SENDS_PER_BUS {
                return bad(format!("bus '{}' has more than {MAX_SENDS_PER_BUS} sends", b.name));
            }
            match (&b.parent, i) {
                (None, 0) => {}
                (None, _) => return bad(format!("bus '{}' has no parent (only master may be a root)", b.name)),
                (Some(p), _) => {
                    if self.index_of(p).is_none() {
                        return bad(format!("bus '{}' has unknown parent '{p}'", b.name));
                    }
                }
            }
            for s in &b.sends {
                if self.index_of(&s.target).is_none() {
                    return bad(format!("bus '{}' sends to unknown bus '{}'", b.name, s.target));
                }
            }
            for e in &b.effects {
                if let EffectDesc::Compressor { sidechain: Some(sc), .. } = e {
                    if self.index_of(sc).is_none() {
                        return bad(format!("bus '{}' sidechains from unknown bus '{sc}'", b.name));
                    }
                }
            }
        }
        self.processing_order().map(|_| ())
    }

    /// Edges `a -> b` mean "a must be processed before b": child -> parent, send source -> target,
    /// sidechain source -> keyed bus.
    fn edges(&self) -> Vec<(usize, usize)> {
        let mut e = Vec::new();
        for (i, b) in self.buses.iter().enumerate() {
            if let Some(p) = b.parent.as_deref().and_then(|p| self.index_of(p)) {
                e.push((i, p));
            }
            for s in &b.sends {
                if let Some(t) = self.index_of(&s.target) {
                    e.push((i, t));
                }
            }
            for fx in &b.effects {
                if let EffectDesc::Compressor { sidechain: Some(sc), .. } = fx {
                    if let Some(k) = self.index_of(sc) {
                        e.push((k, i));
                    }
                }
            }
        }
        e
    }

    /// Topological processing order (Kahn); errors with the cycle's members if one exists.
    pub fn processing_order(&self) -> Result<Vec<u16>, AudioError> {
        let n = self.buses.len();
        let edges = self.edges();
        let mut indeg = vec![0usize; n];
        for &(_, to) in &edges {
            indeg[to] += 1;
        }
        let mut ready: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = ready.pop() {
            order.push(i as u16);
            for &(from, to) in &edges {
                if from == i {
                    indeg[to] -= 1;
                    if indeg[to] == 0 {
                        ready.push(to);
                    }
                }
            }
            ready.sort_unstable_by(|a, b| b.cmp(a));
        }
        if order.len() != n {
            let stuck: Vec<&str> = (0..n).filter(|&i| indeg[i] > 0).map(|i| self.buses[i].name.as_str()).collect();
            return Err(AudioError::InvalidGraph(format!("bus graph contains a cycle through: {}", stuck.join(", "))));
        }
        Ok(order)
    }

    /// Build the runtime graph. `ir_lookup` resolves convolution impulse-response clip names.
    pub fn compile(
        &self,
        sample_rate: f32,
        ir_lookup: &dyn Fn(&str) -> Option<Arc<ImpulseResponse>>,
    ) -> Result<CompiledBusGraph, AudioError> {
        self.validate()?;
        let order = self.processing_order()?;
        let mut buses = Vec::with_capacity(self.buses.len());
        for b in &self.buses {
            let mut effects = Vec::with_capacity(b.effects.len());
            for fx in &b.effects {
                effects.push(EffectRuntime::build(fx, self, sample_rate, ir_lookup)?);
            }
            let sends = b
                .sends
                .iter()
                .map(|s| SendRuntime {
                    target: self.index_of(&s.target).unwrap_or(0) as u16,
                    level: db_lin(s.level_db),
                    pre_fader: s.pre_fader,
                })
                .collect();
            buses.push(BusRuntime {
                name: b.name.clone(),
                parent: b.parent.as_deref().and_then(|p| self.index_of(p)).map(|p| p as u16),
                gain_db: b.gain_db,
                gain_cur: db_lin(b.gain_db),
                user_gain: 1.0,
                mod_gain_db: 0.0,
                duck: 1.0,
                muted: b.muted,
                effects,
                sends,
                meter: LoudnessMeter::new(sample_rate),
                meter_loudness: b.meter_loudness,
                in_l: vec![0.0; BLOCK],
                in_r: vec![0.0; BLOCK],
                out_l: vec![0.0; BLOCK],
                out_r: vec![0.0; BLOCK],
                active: false,
                meter_gr: 0.0,
            });
        }
        Ok(CompiledBusGraph { buses, order })
    }
}

#[derive(Clone, Debug)]
pub struct SendRuntime {
    pub target: u16,
    pub level: f32,
    pub pre_fader: bool,
}

/// Preallocated effect with its parameters and DSP state.
#[allow(clippy::large_enum_variant)] // lives in preallocated storage; boxing would allocate on the control path for no gain
#[derive(Clone, Debug)]
pub enum EffectRuntime {
    Eq { params: EqParams, dsp: StereoEq },
    Comp { params: CompressorParams, dsp: Compressor, sidechain: Option<u16> },
    Limiter { params: LimiterParams, dsp: Limiter },
    Delay { params: DelayParams, dsp: StereoDelay },
    Reverb { params: ReverbParams, dsp: Reverb },
    Conv { ir: Arc<ImpulseResponse>, dsp: Convolver, wet: f32, dry: f32 },
    Filter { coeffs: BiquadCoeffs, kind: FilterKind, freq: f32, q: f32, l: BiquadState, r: BiquadState },
}

impl EffectRuntime {
    fn build(
        d: &EffectDesc,
        g: &BusGraphDesc,
        sr: f32,
        ir_lookup: &dyn Fn(&str) -> Option<Arc<ImpulseResponse>>,
    ) -> Result<Self, AudioError> {
        Ok(match d {
            EffectDesc::Eq(p) => Self::Eq { params: *p, dsp: StereoEq::new(p, sr) },
            EffectDesc::Compressor { params, sidechain } => Self::Comp {
                params: *params,
                dsp: Compressor::new(),
                sidechain: sidechain.as_deref().and_then(|s| g.index_of(s)).map(|i| i as u16),
            },
            EffectDesc::Limiter(p) => Self::Limiter { params: *p, dsp: Limiter::new() },
            EffectDesc::Delay(p) => Self::Delay { params: *p, dsp: StereoDelay::new(sr) },
            EffectDesc::Reverb { params, size } => Self::Reverb { params: *params, dsp: Reverb::new(sr, *size) },
            EffectDesc::Convolution { ir, wet, dry } => {
                let ir = ir_lookup(ir).ok_or_else(|| {
                    AudioError::InvalidGraph(format!("convolution impulse response '{ir}' is not loaded"))
                })?;
                Self::Conv { dsp: Convolver::new(&ir), ir, wet: *wet, dry: *dry }
            }
            EffectDesc::Filter { kind, freq_hz, q } => Self::Filter {
                coeffs: BiquadCoeffs::design(*kind, *freq_hz, *q, 0.0, sr),
                kind: *kind,
                freq: *freq_hz,
                q: *q,
                l: BiquadState::default(),
                r: BiquadState::default(),
            },
        })
    }

    /// Set one parameter by index (see the table in the docs of each effect). Allocation-free.
    pub fn set_param(&mut self, idx: u8, v: f32, sr: f32) {
        if !v.is_finite() {
            return;
        }
        match self {
            Self::Eq { params, dsp } => {
                let band = usize::from(idx / 4);
                if band < params.bands.len() {
                    let b = &mut params.bands[band];
                    match idx % 4 {
                        0 => b.freq_hz = v,
                        1 => b.q = v,
                        2 => b.gain_db = v,
                        _ => b.enabled = v >= 0.5,
                    }
                    dsp.set(params, sr);
                }
            }
            Self::Comp { params, .. } => match idx {
                0 => params.threshold_db = v,
                1 => params.ratio = v.max(1.0),
                2 => params.attack_ms = v.max(0.01),
                3 => params.release_ms = v.max(0.1),
                4 => params.knee_db = v.max(0.0),
                5 => params.makeup_db = v,
                _ => {}
            },
            Self::Limiter { params, .. } => match idx {
                0 => params.ceiling_db = v.min(0.0),
                1 => params.release_ms = v.max(1.0),
                _ => {}
            },
            Self::Delay { params, .. } => match idx {
                0 => params.time_ms = v,
                1 => params.feedback = v,
                2 => params.mix = v,
                3 => params.lowpass_hz = v,
                _ => {}
            },
            Self::Reverb { params, .. } => match idx {
                0 => params.rt60_s = v,
                1 => params.damping = v,
                2 => params.predelay_ms = v,
                3 => params.wet = v,
                4 => params.dry = v,
                _ => {}
            },
            Self::Conv { wet, dry, .. } => match idx {
                0 => *wet = v,
                1 => *dry = v,
                _ => {}
            },
            Self::Filter { coeffs, kind, freq, q, .. } => {
                match idx {
                    0 => *freq = v,
                    1 => *q = v,
                    _ => return,
                }
                *coeffs = BiquadCoeffs::design(*kind, *freq, *q, 0.0, sr);
            }
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Eq { .. } => "eq",
            Self::Comp { .. } => "compressor",
            Self::Limiter { .. } => "limiter",
            Self::Delay { .. } => "delay",
            Self::Reverb { .. } => "reverb",
            Self::Conv { .. } => "convolution",
            Self::Filter { .. } => "filter",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BusRuntime {
    pub name: String,
    pub parent: Option<u16>,
    /// Authored fader (dB).
    pub gain_db: f32,
    /// Smoothed linear gain actually applied.
    pub gain_cur: f32,
    /// Player settings volume (linear), multiplied on top of the fader.
    pub user_gain: f32,
    /// Offset added by modulation bindings and mix snapshots (dB).
    pub mod_gain_db: f32,
    /// Current ducking multiplier (linear).
    pub duck: f32,
    pub muted: bool,
    pub effects: Vec<EffectRuntime>,
    pub sends: Vec<SendRuntime>,
    pub meter: LoudnessMeter,
    pub meter_loudness: bool,
    pub in_l: Vec<f32>,
    pub in_r: Vec<f32>,
    pub out_l: Vec<f32>,
    pub out_r: Vec<f32>,
    /// True when any signal was written this block (skips silent buses).
    pub active: bool,
    /// Gain reduction (dB, <= 0) reported by dynamics effects this block.
    pub meter_gr: f32,
}

/// Runtime form of the graph owned by the audio thread.
#[derive(Clone, Debug)]
pub struct CompiledBusGraph {
    pub buses: Vec<BusRuntime>,
    pub order: Vec<u16>,
}

impl CompiledBusGraph {
    pub fn bus_count(&self) -> usize {
        self.buses.len()
    }

    pub fn index_of(&self, name: &str) -> Option<u16> {
        self.buses.iter().position(|b| b.name.eq_ignore_ascii_case(name)).map(|i| i as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_ir(_: &str) -> Option<Arc<ImpulseResponse>> {
        None
    }

    #[test]
    fn default_graph_is_valid_with_master_last_in_order() {
        let mut g = BusGraphDesc::default_game_graph();
        g.buses[3].sends.push(SendDesc { target: REVERB_BUS.into(), level_db: -6.0, pre_fader: false });
        g.validate().unwrap();
        let order = g.processing_order().unwrap();
        assert_eq!(*order.last().unwrap(), 0, "master processed last");
        let pos = |n: &str| order.iter().position(|&i| usize::from(i) == g.index_of(n).unwrap()).unwrap();
        assert!(pos("sfx") < pos("reverb"), "send source before send target");
        g.compile(48_000.0, &no_ir).unwrap();
    }

    #[test]
    fn cycles_and_bad_references_are_rejected_with_names() {
        let mut g = BusGraphDesc::default_game_graph();
        g.buses[3].sends.push(SendDesc { target: REVERB_BUS.into(), level_db: 0.0, pre_fader: false });
        g.buses[8].sends.push(SendDesc { target: "sfx".into(), level_db: 0.0, pre_fader: false });
        // sfx -> reverb (send) and reverb -> sfx (send) is a cycle
        let e = g.validate().unwrap_err().to_string();
        assert!(e.contains("cycle") && e.contains("sfx") && e.contains("reverb"), "{e}");

        let mut g2 = BusGraphDesc::default_game_graph();
        g2.buses[3].parent = Some("nope".into());
        assert!(g2.validate().unwrap_err().to_string().contains("unknown parent 'nope'"));

        let mut g3 = BusGraphDesc::default_game_graph();
        g3.buses[6].effects.push(EffectDesc::Compressor { params: CompressorParams::default(), sidechain: Some("voice".into()) });
        g3.validate().unwrap();
        let order = g3.processing_order().unwrap();
        let p = |n: &str| order.iter().position(|&i| usize::from(i) == g3.index_of(n).unwrap()).unwrap();
        assert!(p("voice") < p("music"), "sidechain source processed before keyed bus");
    }

    #[test]
    fn convolution_bus_requires_a_loaded_impulse_response() {
        let mut g = BusGraphDesc::default_game_graph();
        g.buses[8].effects.push(EffectDesc::Convolution { ir: "cathedral".into(), wet: 1.0, dry: 0.0 });
        let e = g.compile(48_000.0, &no_ir).unwrap_err().to_string();
        assert!(e.contains("cathedral"), "{e}");
        let ir = Arc::new(ImpulseResponse::synthetic_room(48_000, 0.5, 3));
        let lookup = move |n: &str| (n == "cathedral").then(|| ir.clone());
        g.compile(48_000.0, &lookup).unwrap();
    }
}
