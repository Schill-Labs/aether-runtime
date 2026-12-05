//! Deterministic sound-bank container and event resolution with seeded RNG.

use crate::bank::{
    ContainerDef, ContainerKind, EventAction, LoopPoints, NodeRef, SequenceMode, SoundBankManifest,
    SpatialSettings, StopTarget, StreamingMode, VoiceRules,
};
use crate::math::{db_to_linear, linear_to_db, semitones_to_ratio, SeededRng};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// Minimum linear gain for a [`ContainerKind::Blend`] layer to emit a voice.
const BLEND_AUDIBLE_THRESHOLD: f32 = 1e-4;

/// Runtime switch, RTPC, and clock context passed when resolving containers or events.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioContext {
    /// Active switch values keyed by `switch_group` (e.g. `"surface" -> "metal"`).
    pub switches: BTreeMap<String, String>,
    /// Active RTPC parameter values keyed by parameter id (e.g. `"rpm" -> 4200.0`).
    pub rtpcs: BTreeMap<String, f32>,
    /// Deterministic simulation clock in seconds.
    pub now_s: f64,
}

impl AudioContext {
    /// Construct an empty context at `t = 0.0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the deterministic simulation clock in seconds.
    pub fn with_time(mut self, now_s: f64) -> Self {
        self.now_s = now_s;
        self
    }

    /// Set a named switch value.
    pub fn set_switch(&mut self, group: impl Into<String>, value: impl Into<String>) {
        self.switches.insert(group.into(), value.into());
    }

    /// Set a named RTPC parameter value.
    pub fn set_rtpc(&mut self, parameter: impl Into<String>, value: f32) {
        if value.is_finite() {
            self.rtpcs.insert(parameter.into(), value);
        }
    }
}

/// One resolved leaf sound produced by traversing an event or container hierarchy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSound {
    /// Resolved leaf sound id.
    pub sound_id: String,
    /// Relative path to the audio asset.
    pub asset_path: String,
    /// Effective target mix bus id.
    pub bus: String,
    /// Final accumulated gain in dB (base + container/variation offsets + randomization).
    pub volume_db: f32,
    /// Final linear gain derived from `volume_db`.
    pub volume_linear: f32,
    /// Final accumulated pitch offset in semitones.
    pub pitch_semitones: f32,
    /// Final playback rate ratio (`2^(pitch_semitones / 12)`).
    pub pitch_ratio: f32,
    /// Accumulated start delay in seconds.
    pub delay_s: f64,
    /// Fade-in duration in seconds from the triggering event action.
    pub fade_in_s: f64,
    /// Streaming strategy from the leaf sound.
    pub streaming: StreamingMode,
    /// Optional loop region from the leaf sound.
    pub loop_points: Option<LoopPoints>,
    /// Resolved spatialization settings.
    pub spatial: SpatialSettings,
    /// Effective voice priority, limit, stealing, and virtual-voice rules.
    pub voice_rules: VoiceRules,
    /// Optional asset duration in seconds.
    pub duration_s: Option<f64>,
}

/// Complete deterministic outcome of triggering an [`crate::bank::EventDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedEventOutcome {
    /// Triggered event id.
    pub event_id: String,
    /// `false` if blocked by `cooldown_s` or rejected by `probability`.
    pub triggered: bool,
    /// Resolved leaf sound plays ready to submit to a [`crate::voice::VoicePool`] or DSP renderer.
    pub plays: Vec<ResolvedSound>,
    /// Stop commands (`(target, fade_out_s)`).
    pub stops: Vec<(StopTarget, f64)>,
    /// Mix snapshot activations (`(snapshot_id, transition_override_s)`).
    pub mix_snapshots: Vec<(String, Option<f64>)>,
    /// Adaptive music state transition requests.
    pub music_states: Vec<String>,
    /// Adaptive music stinger triggers.
    pub stingers: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
struct SequenceCursor {
    next_index: usize,
    direction: i8,
    last_trigger_s: Option<f64>,
}

impl Default for SequenceCursor {
    fn default() -> Self {
        Self {
            next_index: 0,
            direction: 1,
            last_trigger_s: None,
        }
    }
}

#[derive(Clone)]
struct TraversalAccum {
    bus_override: Option<String>,
    volume_db: f32,
    pitch_semitones: f32,
    delay_s: f64,
    fade_in_s: f64,
    voice_rules_override: Option<VoiceRules>,
}

/// Stateful, deterministic container and event resolver driven by a [`SeededRng`].
#[derive(Clone, Debug)]
pub struct ContainerResolver {
    rng: SeededRng,
    random_history: HashMap<String, VecDeque<usize>>,
    sequence_state: HashMap<String, SequenceCursor>,
    event_last_triggered_s: HashMap<String, f64>,
}

impl ContainerResolver {
    /// Create a new resolver with a fixed 64-bit RNG seed.
    pub fn new(seed: u64) -> Self {
        Self {
            rng: SeededRng::new(seed),
            random_history: HashMap::new(),
            sequence_state: HashMap::new(),
            event_last_triggered_s: HashMap::new(),
        }
    }

    /// Inspect current RNG state.
    pub const fn rng_state(&self) -> u64 {
        self.rng.state()
    }

    /// Reset sequence cursors, random avoid-repeat history, and event cooldown timers.
    pub fn reset_playback_state(&mut self) {
        self.random_history.clear();
        self.sequence_state.clear();
        self.event_last_triggered_s.clear();
    }

    /// Resolve a [`NodeRef`] (leaf sound or nested container) into zero or more [`ResolvedSound`]s.
    pub fn resolve_node(
        &mut self,
        bank: &SoundBankManifest,
        node: &NodeRef,
        ctx: &AudioContext,
    ) -> Vec<ResolvedSound> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let accum = TraversalAccum {
            bus_override: None,
            volume_db: 0.0,
            pitch_semitones: 0.0,
            delay_s: 0.0,
            fade_in_s: 0.0,
            voice_rules_override: None,
        };
        self.resolve_recursive(bank, node, ctx, &accum, &mut visited, &mut out);
        out
    }

    /// Trigger a named [`crate::bank::EventDef`], updating switches/RTPCs on `ctx` in action order.
    /// Returns `None` if `event_id` does not exist in `bank`.
    pub fn trigger_event(
        &mut self,
        bank: &SoundBankManifest,
        event_id: &str,
        ctx: &mut AudioContext,
    ) -> Option<ResolvedEventOutcome> {
        let event = bank.event(event_id)?;

        // Enforce deterministic cooldown.
        if event.cooldown_s > 0.0 {
            if let Some(&last_s) = self.event_last_triggered_s.get(event_id) {
                if (ctx.now_s - last_s) < event.cooldown_s {
                    return Some(ResolvedEventOutcome {
                        event_id: event.id.clone(),
                        triggered: false,
                        plays: Vec::new(),
                        stops: Vec::new(),
                        mix_snapshots: Vec::new(),
                        music_states: Vec::new(),
                        stingers: Vec::new(),
                    });
                }
            }
        }

        // Enforce trigger probability.
        let prob = event.probability.clamp(0.0, 1.0);
        if prob < 1.0 && self.rng.next_f32() >= prob {
            return Some(ResolvedEventOutcome {
                event_id: event.id.clone(),
                triggered: false,
                plays: Vec::new(),
                stops: Vec::new(),
                mix_snapshots: Vec::new(),
                music_states: Vec::new(),
                stingers: Vec::new(),
            });
        }

        self.event_last_triggered_s
            .insert(event.id.clone(), ctx.now_s);

        let mut outcome = ResolvedEventOutcome {
            event_id: event.id.clone(),
            triggered: true,
            plays: Vec::new(),
            stops: Vec::new(),
            mix_snapshots: Vec::new(),
            music_states: Vec::new(),
            stingers: Vec::new(),
        };

        for action in &event.actions {
            match action {
                EventAction::Play {
                    target,
                    delay_s,
                    fade_in_s,
                    bus_override,
                    volume_offset_db,
                    pitch_offset_semitones,
                } => {
                    let accum = TraversalAccum {
                        bus_override: bus_override.clone(),
                        volume_db: *volume_offset_db,
                        pitch_semitones: *pitch_offset_semitones,
                        delay_s: delay_s.max(0.0),
                        fade_in_s: fade_in_s.max(0.0),
                        voice_rules_override: None,
                    };
                    let mut visited = HashSet::new();
                    self.resolve_recursive(
                        bank,
                        target,
                        ctx,
                        &accum,
                        &mut visited,
                        &mut outcome.plays,
                    );
                }
                EventAction::Stop { target, fade_out_s } => {
                    outcome.stops.push((target.clone(), fade_out_s.max(0.0)));
                }
                EventAction::SetSwitch { group, value } => {
                    ctx.set_switch(group.clone(), value.clone());
                }
                EventAction::SetRtpc { parameter, value } => {
                    ctx.set_rtpc(parameter.clone(), *value);
                }
                EventAction::SetMixSnapshot {
                    snapshot,
                    transition_s,
                } => {
                    outcome
                        .mix_snapshots
                        .push((snapshot.clone(), *transition_s));
                }
                EventAction::SetMusicState { state } => {
                    outcome.music_states.push(state.clone());
                }
                EventAction::TriggerStinger { stinger } => {
                    outcome.stingers.push(stinger.clone());
                }
            }
        }

        Some(outcome)
    }

    fn resolve_recursive(
        &mut self,
        bank: &SoundBankManifest,
        node: &NodeRef,
        ctx: &AudioContext,
        accum: &TraversalAccum,
        visited: &mut HashSet<String>,
        out: &mut Vec<ResolvedSound>,
    ) {
        match node {
            NodeRef::Sound(sound_id) => {
                let Some(sound) = bank.sound(sound_id) else {
                    return;
                };
                let vol_rand = sound.volume_random_db.sample(&mut self.rng);
                let pitch_rand = sound.pitch_random_semitones.sample(&mut self.rng);
                let volume_db = accum.volume_db + sound.volume_db + vol_rand;
                let pitch_semitones = accum.pitch_semitones + sound.pitch_semitones + pitch_rand;
                let bus = accum
                    .bus_override
                    .clone()
                    .unwrap_or_else(|| sound.bus.clone());
                let voice_rules = accum
                    .voice_rules_override
                    .clone()
                    .unwrap_or_else(|| sound.voice_rules.clone());
                out.push(ResolvedSound {
                    sound_id: sound.id.clone(),
                    asset_path: sound.asset_path.clone(),
                    bus,
                    volume_db,
                    volume_linear: db_to_linear(volume_db),
                    pitch_semitones,
                    pitch_ratio: semitones_to_ratio(pitch_semitones),
                    delay_s: accum.delay_s,
                    fade_in_s: accum.fade_in_s,
                    streaming: sound.streaming,
                    loop_points: sound.loop_points,
                    spatial: bank.resolve_spatial(sound),
                    voice_rules,
                    duration_s: sound.duration_s(),
                });
            }
            NodeRef::Container(container_id) => {
                // Defense-in-depth cycle guard even when called on unvalidated banks.
                if !visited.insert(container_id.clone()) {
                    return;
                }
                if let Some(container) = bank.container(container_id) {
                    self.resolve_container(bank, container, ctx, accum, visited, out);
                }
                visited.remove(container_id);
            }
        }
    }

    fn resolve_container(
        &mut self,
        bank: &SoundBankManifest,
        container: &ContainerDef,
        ctx: &AudioContext,
        accum: &TraversalAccum,
        visited: &mut HashSet<String>,
        out: &mut Vec<ResolvedSound>,
    ) {
        let c_vol_rand = container.volume_random_db.sample(&mut self.rng);
        let c_pitch_rand = container.pitch_random_semitones.sample(&mut self.rng);
        let base_accum = TraversalAccum {
            bus_override: accum
                .bus_override
                .clone()
                .or_else(|| container.bus_override.clone()),
            volume_db: accum.volume_db + container.volume_db + c_vol_rand,
            pitch_semitones: accum.pitch_semitones + container.pitch_semitones + c_pitch_rand,
            delay_s: accum.delay_s,
            fade_in_s: accum.fade_in_s,
            voice_rules_override: accum
                .voice_rules_override
                .clone()
                .or_else(|| container.voice_rules_override.clone()),
        };

        match &container.kind {
            ContainerKind::Random {
                children,
                avoid_repeat_count,
            } => {
                if children.is_empty() {
                    return;
                }
                let positive_count = children
                    .iter()
                    .filter(|c| c.weight.is_finite() && c.weight > 0.0)
                    .count();
                if positive_count == 0 {
                    return;
                }

                let effective_avoid = (*avoid_repeat_count).min(positive_count.saturating_sub(1));
                let history = self
                    .random_history
                    .entry(container.id.clone())
                    .or_default();
                while history.len() > effective_avoid {
                    history.pop_front();
                }

                let weights: Vec<f32> = children
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        if history.contains(&i) {
                            0.0
                        } else if c.weight.is_finite() && c.weight > 0.0 {
                            c.weight
                        } else {
                            0.0
                        }
                    })
                    .collect();

                let picked = self.rng.weighted_index(&weights).or_else(|| {
                    // Fallback to full weights if history excluded everything due to weight changes.
                    let all_w: Vec<f32> = children.iter().map(|c| c.weight).collect();
                    self.rng.weighted_index(&all_w)
                });

                if let Some(idx) = picked {
                    if effective_avoid > 0 {
                        let history = self
                            .random_history
                            .entry(container.id.clone())
                            .or_default();
                        history.push_back(idx);
                        while history.len() > effective_avoid {
                            history.pop_front();
                        }
                    }
                    let child = &children[idx];
                    let mut next = base_accum;
                    next.volume_db += child.volume_offset_db;
                    next.pitch_semitones += child.pitch_offset_semitones;
                    self.resolve_recursive(bank, &child.target, ctx, &next, visited, out);
                }
            }
            ContainerKind::Sequence {
                children,
                mode,
                reset_after_s,
            } => {
                let len = children.len();
                if len == 0 {
                    return;
                }
                let cursor = self
                    .sequence_state
                    .entry(container.id.clone())
                    .or_default();

                if let (Some(timeout), Some(last_s)) = (reset_after_s, cursor.last_trigger_s) {
                    if *timeout >= 0.0 && (ctx.now_s - last_s) > *timeout {
                        cursor.next_index = 0;
                        cursor.direction = 1;
                    }
                }

                let idx = cursor.next_index.min(len - 1);
                cursor.last_trigger_s = Some(ctx.now_s);

                // Advance cursor for the next trigger.
                if len > 1 {
                    match mode {
                        SequenceMode::AdvanceLoop => {
                            cursor.next_index = (idx + 1) % len;
                        }
                        SequenceMode::AdvanceClamp => {
                            cursor.next_index = (idx + 1).min(len - 1);
                        }
                        SequenceMode::PingPong => {
                            if cursor.direction >= 0 {
                                if idx + 1 >= len {
                                    cursor.direction = -1;
                                    cursor.next_index = idx.saturating_sub(1);
                                } else {
                                    cursor.next_index = idx + 1;
                                }
                            } else if idx == 0 {
                                cursor.direction = 1;
                                cursor.next_index = 1;
                            } else {
                                cursor.next_index = idx - 1;
                            }
                        }
                    }
                }

                let child = &children[idx];
                let mut next = base_accum;
                next.delay_s += child.delay_s.max(0.0);
                next.volume_db += child.volume_offset_db;
                next.pitch_semitones += child.pitch_offset_semitones;
                self.resolve_recursive(bank, &child.target, ctx, &next, visited, out);
            }
            ContainerKind::Switch {
                switch_group,
                branches,
                default_target,
            } => {
                let target = ctx
                    .switches
                    .get(switch_group)
                    .and_then(|val| branches.get(val))
                    .or(default_target.as_ref());
                if let Some(target_ref) = target {
                    self.resolve_recursive(bank, target_ref, ctx, &base_accum, visited, out);
                }
            }
            ContainerKind::Blend {
                parameter,
                default_value,
                tracks,
            } => {
                let param_val = ctx.rtpcs.get(parameter).copied().unwrap_or(*default_value);
                for track in tracks {
                    let lin_gain = track.gain_curve.eval(param_val).clamp(0.0, 4.0);
                    if lin_gain <= BLEND_AUDIBLE_THRESHOLD {
                        continue;
                    }
                    let mut next = base_accum.clone();
                    next.volume_db += linear_to_db(lin_gain) + track.volume_offset_db;
                    next.pitch_semitones += track.pitch_offset_semitones;
                    self.resolve_recursive(bank, &track.target, ctx, &next, visited, out);
                }
            }
        }
    }
}
