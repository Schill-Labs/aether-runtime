//! Deterministic voice pool implementing AAA voice limits, priority stealing, and virtual voices.

use crate::bank::{
    LimitScope, SpatialSettings, StealBehavior, StopTarget, VirtualVoiceBehavior, VoiceRules,
    DEFAULT_MAX_REAL_VOICES,
};
use crate::container::ResolvedSound;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Lifecycle state of an active voice inside [`VoicePool`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceState {
    /// Actively decoding, spatializing, and mixing on the audio thread.
    Real,
    /// Tracked logically with zero DSP cost; eligible for promotion when audible and a slot opens.
    Virtual,
}

/// Request to allocate a voice inside [`VoicePool`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRequest {
    /// Sound asset identifier.
    pub sound_id: String,
    /// Target mix bus identifier.
    pub bus_id: String,
    /// Optional game-object emitter identifier (used for [`LimitScope::PerEmitter`]).
    pub emitter_id: Option<u64>,
    /// Optional triggering event identifier (used for [`StopTarget::Event`]).
    pub event_id: Option<String>,
    /// Pre-attenuation gain in dB.
    pub volume_db: f32,
    /// Initial emitter-to-listener distance in meters.
    pub distance_m: f32,
    /// Initial geometry occlusion attenuation in dB (`>= 0.0`).
    pub occlusion_db: f32,
    /// Spatialization settings.
    pub spatial: SpatialSettings,
    /// Voice priority, limit, steal, and virtual-voice rules.
    pub voice_rules: VoiceRules,
    /// Optional clip duration in seconds (`None` = indefinite until stopped).
    pub duration_s: Option<f64>,
    /// Whether the clip loops upon reaching `duration_s`.
    pub looping: bool,
}

impl VoiceRequest {
    /// Construct a [`VoiceRequest`] directly from a [`ResolvedSound`].
    pub fn from_resolved(
        resolved: &ResolvedSound,
        emitter_id: Option<u64>,
        event_id: Option<String>,
        distance_m: f32,
        occlusion_db: f32,
    ) -> Self {
        Self {
            sound_id: resolved.sound_id.clone(),
            bus_id: resolved.bus.clone(),
            emitter_id,
            event_id,
            volume_db: resolved.volume_db,
            distance_m,
            occlusion_db: occlusion_db.max(0.0),
            spatial: resolved.spatial.clone(),
            voice_rules: resolved.voice_rules.clone(),
            duration_s: resolved.duration_s,
            looping: resolved.loop_points.is_some_and(|lp| lp.enabled),
        }
    }
}

/// One voice managed by [`VoicePool`] (either `Real` or `Virtual`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveVoice {
    /// Monotonically assigned unique voice id.
    pub id: u64,
    /// Sound asset id.
    pub sound_id: String,
    /// Target mix bus id.
    pub bus_id: String,
    /// Optional emitter id.
    pub emitter_id: Option<u64>,
    /// Optional triggering event id.
    pub event_id: Option<String>,
    /// Current real vs. virtual residency state.
    pub state: VoiceState,
    /// Authored base priority (`0..=100`).
    pub base_priority: u8,
    /// Protected voices cannot be stolen by non-protected voices.
    pub protected: bool,
    /// Dynamic priority adjusted by distance.
    pub effective_priority: f32,
    /// Pre-attenuation gain in dB.
    pub base_volume_db: f32,
    /// Current emitter distance in meters.
    pub distance_m: f32,
    /// Current occlusion loss in dB.
    pub occlusion_db: f32,
    /// Effective post-attenuation/occlusion audibility in dB.
    pub attenuated_db: f32,
    /// Simulation timestamp when the voice started.
    pub start_time_s: f64,
    /// Current logical playback cursor in seconds.
    pub playhead_s: f64,
    /// Optional asset duration in seconds.
    pub duration_s: Option<f64>,
    /// Whether playback loops at `duration_s`.
    pub looping: bool,
    /// Spatialization settings retained for distance updates.
    pub spatial: SpatialSettings,
    /// Voice management policy.
    pub voice_rules: VoiceRules,
}

impl ActiveVoice {
    fn compute_metrics(
        base_volume_db: f32,
        distance_m: f32,
        occlusion_db: f32,
        spatial: &SpatialSettings,
        rules: &VoiceRules,
    ) -> (f32, f32) {
        let dist = if distance_m.is_finite() {
            distance_m.max(0.0)
        } else {
            0.0
        };
        let occ = if occlusion_db.is_finite() && spatial.occlusion_enabled {
            occlusion_db.clamp(0.0, spatial.occlusion_max_db.max(0.0))
        } else {
            0.0
        };
        let atten_db = spatial.attenuation_db_at(dist);
        let attenuated_db = base_volume_db + atten_db - occ;

        let dist_frac = if spatial.enabled && spatial.max_distance > 0.0 {
            (dist / spatial.max_distance).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let effective_priority =
            f32::from(rules.priority) + rules.priority_distance_offset * dist_frac;

        (attenuated_db, effective_priority)
    }

    fn is_below_threshold(&self) -> bool {
        self.attenuated_db < self.voice_rules.below_threshold_db
    }
}

/// Record of a voice displaced during stealing or concurrency limiting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StolenVoice {
    /// Displaced voice id.
    pub voice_id: u64,
    /// Sound id of the displaced voice.
    pub sound_id: String,
    /// `true` if demoted to `Virtual` instead of terminated.
    pub demoted_to_virtual: bool,
}

/// Result of calling [`VoicePool::spawn`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceSpawnOutcome {
    /// Allocated a real voice slot (possibly stealing/demoting lower-priority voices).
    SpawnedReal {
        /// Assigned voice id.
        voice_id: u64,
        /// Any voices displaced to satisfy concurrency or pool limits.
        stolen: Vec<StolenVoice>,
    },
    /// Spawned directly in virtual state (below audibility threshold or displaced on spawn).
    SpawnedVirtual {
        /// Assigned voice id.
        voice_id: u64,
    },
    /// Discarded immediately because audibility was below threshold and virtual behavior is `Kill`.
    CulledBelowThreshold,
    /// Refused because a voice limit was hit and no eligible voice could be stolen.
    RejectedByLimit,
}

/// Deterministic, headless AAA voice pool with concurrency caps, priority stealing, and virtual voices.
#[derive(Clone, Debug)]
pub struct VoicePool {
    max_real_voices: usize,
    bus_voice_limits: BTreeMap<String, usize>,
    voices: Vec<ActiveVoice>,
    now_s: f64,
    next_voice_id: u64,
}

impl Default for VoicePool {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_REAL_VOICES)
    }
}

impl VoicePool {
    /// Create a voice pool capped at `max_real_voices` simultaneous real voices.
    pub fn new(max_real_voices: usize) -> Self {
        Self {
            max_real_voices: max_real_voices.max(1),
            bus_voice_limits: BTreeMap::new(),
            voices: Vec::new(),
            now_s: 0.0,
            next_voice_id: 1,
        }
    }

    /// Configure a per-bus simultaneous real-voice cap.
    pub fn set_bus_limit(&mut self, bus_id: impl Into<String>, max_voices: usize) {
        self.bus_voice_limits
            .insert(bus_id.into(), max_voices.max(1));
    }

    /// Current deterministic pool clock in seconds.
    pub const fn now_s(&self) -> f64 {
        self.now_s
    }

    /// Number of currently real (mixing) voices.
    pub fn real_count(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.state == VoiceState::Real)
            .count()
    }

    /// Number of currently virtual (tracked, silent) voices.
    pub fn virtual_count(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.state == VoiceState::Virtual)
            .count()
    }

    /// Slice of all tracked voices (real and virtual).
    pub fn voices(&self) -> &[ActiveVoice] {
        &self.voices
    }

    /// Look up a voice by id.
    pub fn voice(&self, voice_id: u64) -> Option<&ActiveVoice> {
        self.voices.iter().find(|v| v.id == voice_id)
    }

    /// Attempt to spawn a new voice subject to audibility virtualization, per-sound limits,
    /// per-bus limits, and the global real-voice budget.
    pub fn spawn(&mut self, req: VoiceRequest) -> VoiceSpawnOutcome {
        let (attenuated_db, effective_priority) = ActiveVoice::compute_metrics(
            req.volume_db,
            req.distance_m,
            req.occlusion_db,
            &req.spatial,
            &req.voice_rules,
        );

        let below_threshold = attenuated_db < req.voice_rules.below_threshold_db;
        if below_threshold {
            match req.voice_rules.virtual_voice_behavior {
                VirtualVoiceBehavior::Kill => return VoiceSpawnOutcome::CulledBelowThreshold,
                VirtualVoiceBehavior::ContinueVirtual | VirtualVoiceBehavior::RestartOnReal => {
                    let id = self.alloc_voice(req, VoiceState::Virtual, attenuated_db, effective_priority);
                    return VoiceSpawnOutcome::SpawnedVirtual { voice_id: id };
                }
                VirtualVoiceBehavior::KeepReal => {}
            }
        }

        let mut stolen = Vec::new();

        // 1. Per-sound concurrency limit (Global or PerEmitter).
        if let Some(max_inst) = req.voice_rules.max_instances {
            let cap = max_inst as usize;
            if cap == 0 {
                return VoiceSpawnOutcome::RejectedByLimit;
            }
            let matching_indices: Vec<usize> = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    v.state == VoiceState::Real
                        && v.sound_id == req.sound_id
                        && match req.voice_rules.limit_scope {
                            LimitScope::Global => true,
                            LimitScope::PerEmitter => v.emitter_id == req.emitter_id,
                        }
                })
                .map(|(i, _)| i)
                .collect();

            if matching_indices.len() >= cap {
                match self.steal_from_candidates(
                    &matching_indices,
                    req.voice_rules.steal_behavior,
                    req.voice_rules.protected,
                    effective_priority,
                    false, // per-sound concurrency kill drops or demotes via rule
                ) {
                    Some(victim) => stolen.push(victim),
                    None => {
                        return self.handle_limit_overflow(req, attenuated_db, effective_priority);
                    }
                }
            }
        }

        // 2. Per-bus real-voice limit.
        if let Some(&bus_cap) = self.bus_voice_limits.get(&req.bus_id) {
            let bus_indices: Vec<usize> = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.state == VoiceState::Real && v.bus_id == req.bus_id)
                .map(|(i, _)| i)
                .collect();
            if bus_indices.len() >= bus_cap {
                match self.steal_from_candidates(
                    &bus_indices,
                    req.voice_rules.steal_behavior,
                    req.voice_rules.protected,
                    effective_priority,
                    true,
                ) {
                    Some(victim) => stolen.push(victim),
                    None => {
                        return self.handle_limit_overflow(req, attenuated_db, effective_priority);
                    }
                }
            }
        }

        // 3. Global real-voice limit.
        if self.real_count() >= self.max_real_voices {
            let all_real: Vec<usize> = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.state == VoiceState::Real)
                .map(|(i, _)| i)
                .collect();
            match self.steal_from_candidates(
                &all_real,
                req.voice_rules.steal_behavior,
                req.voice_rules.protected,
                effective_priority,
                true,
            ) {
                Some(victim) => stolen.push(victim),
                None => {
                    return self.handle_limit_overflow(req, attenuated_db, effective_priority);
                }
            }
        }

        let voice_id = self.alloc_voice(req, VoiceState::Real, attenuated_db, effective_priority);
        VoiceSpawnOutcome::SpawnedReal { voice_id, stolen }
    }

    /// Update an existing voice's distance and occlusion, triggering virtualization or promotion.
    pub fn update_spatial(&mut self, voice_id: u64, distance_m: f32, occlusion_db: f32) -> bool {
        let Some(idx) = self.voices.iter().position(|v| v.id == voice_id) else {
            return false;
        };
        let v = &mut self.voices[idx];
        v.distance_m = if distance_m.is_finite() {
            distance_m.max(0.0)
        } else {
            v.distance_m
        };
        v.occlusion_db = if occlusion_db.is_finite() {
            occlusion_db.max(0.0)
        } else {
            v.occlusion_db
        };
        let (atten_db, eff_prio) = ActiveVoice::compute_metrics(
            v.base_volume_db,
            v.distance_m,
            v.occlusion_db,
            &v.spatial,
            &v.voice_rules,
        );
        v.attenuated_db = atten_db;
        v.effective_priority = eff_prio;

        if v.state == VoiceState::Real && v.is_below_threshold() {
            match v.voice_rules.virtual_voice_behavior {
                VirtualVoiceBehavior::Kill => {
                    self.voices.remove(idx);
                }
                VirtualVoiceBehavior::ContinueVirtual | VirtualVoiceBehavior::RestartOnReal => {
                    v.state = VoiceState::Virtual;
                }
                VirtualVoiceBehavior::KeepReal => {}
            }
        }

        self.rebalance_virtual_voices();
        true
    }

    /// Advance the pool clock by `dt_s` seconds, updating playheads, retiring finished voices,
    /// and promoting eligible virtual voices into freed real slots.
    pub fn step(&mut self, dt_s: f64) {
        if !dt_s.is_finite() || dt_s < 0.0 {
            return;
        }
        self.now_s += dt_s;

        self.voices.retain_mut(|v| {
            let advance = match v.state {
                VoiceState::Real => true,
                VoiceState::Virtual => {
                    v.voice_rules.virtual_voice_behavior == VirtualVoiceBehavior::ContinueVirtual
                }
            };
            if advance {
                v.playhead_s += dt_s;
                if let Some(dur) = v.duration_s {
                    if dur > 0.0 && v.playhead_s >= dur {
                        if v.looping {
                            v.playhead_s %= dur;
                        } else {
                            return false;
                        }
                    }
                }
            }
            true
        });

        self.rebalance_virtual_voices();
    }

    /// Stop all voices matching `target`. Returns number of voices removed.
    pub fn stop(&mut self, target: &StopTarget) -> usize {
        let before = self.voices.len();
        self.voices.retain(|v| match target {
            StopTarget::All => false,
            StopTarget::Bus(bus) => v.bus_id != *bus,
            StopTarget::Sound(sound) => v.sound_id != *sound,
            StopTarget::Event(evt) => v.event_id.as_deref() != Some(evt.as_str()),
        });
        let removed = before - self.voices.len();
        if removed > 0 {
            self.rebalance_virtual_voices();
        }
        removed
    }

    /// Stop a single voice by id.
    pub fn stop_voice(&mut self, voice_id: u64) -> bool {
        if let Some(pos) = self.voices.iter().position(|v| v.id == voice_id) {
            self.voices.remove(pos);
            self.rebalance_virtual_voices();
            true
        } else {
            false
        }
    }

    fn alloc_voice(
        &mut self,
        req: VoiceRequest,
        state: VoiceState,
        attenuated_db: f32,
        effective_priority: f32,
    ) -> u64 {
        let id = self.next_voice_id;
        self.next_voice_id += 1;
        self.voices.push(ActiveVoice {
            id,
            sound_id: req.sound_id,
            bus_id: req.bus_id,
            emitter_id: req.emitter_id,
            event_id: req.event_id,
            state,
            base_priority: req.voice_rules.priority,
            protected: req.voice_rules.protected,
            effective_priority,
            base_volume_db: req.volume_db,
            distance_m: req.distance_m.max(0.0),
            occlusion_db: req.occlusion_db.max(0.0),
            attenuated_db,
            start_time_s: self.now_s,
            playhead_s: 0.0,
            duration_s: req.duration_s,
            looping: req.looping,
            spatial: req.spatial,
            voice_rules: req.voice_rules,
        });
        id
    }

    fn handle_limit_overflow(
        &mut self,
        req: VoiceRequest,
        attenuated_db: f32,
        effective_priority: f32,
    ) -> VoiceSpawnOutcome {
        if req.voice_rules.steal_behavior == StealBehavior::RejectNew {
            return VoiceSpawnOutcome::RejectedByLimit;
        }
        match req.voice_rules.virtual_voice_behavior {
            VirtualVoiceBehavior::ContinueVirtual | VirtualVoiceBehavior::RestartOnReal => {
                let id = self.alloc_voice(req, VoiceState::Virtual, attenuated_db, effective_priority);
                VoiceSpawnOutcome::SpawnedVirtual { voice_id: id }
            }
            VirtualVoiceBehavior::Kill | VirtualVoiceBehavior::KeepReal => {
                VoiceSpawnOutcome::RejectedByLimit
            }
        }
    }

    fn steal_from_candidates(
        &mut self,
        candidates: &[usize],
        behavior: StealBehavior,
        incoming_protected: bool,
        incoming_priority: f32,
        allow_virtualize_victim: bool,
    ) -> Option<StolenVoice> {
        if behavior == StealBehavior::RejectNew {
            return None;
        }

        // Non-protected sounds may never steal protected sounds.
        // Protected sounds may only steal unprotected sounds, or strictly lower-priority protected sounds.
        let eligible: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&i| {
                let v = &self.voices[i];
                if !v.protected {
                    // For priority stealing, avoid stealing a strictly higher-priority real voice.
                    behavior != StealBehavior::KillLowestPriority
                        || incoming_protected
                        || v.effective_priority <= incoming_priority
                } else {
                    incoming_protected && v.effective_priority < incoming_priority
                }
            })
            .collect();

        if eligible.is_empty() {
            return None;
        }

        // Prefer unprotected victims over protected ones when incoming is protected.
        let unprotected: Vec<usize> = eligible
            .iter()
            .copied()
            .filter(|&i| !self.voices[i].protected)
            .collect();
        let pool = if unprotected.is_empty() {
            &eligible
        } else {
            &unprotected
        };

        let victim_idx = match behavior {
            StealBehavior::KillOldest => pool
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    let va = &self.voices[a];
                    let vb = &self.voices[b];
                    va.start_time_s
                        .total_cmp(&vb.start_time_s)
                        .then_with(|| va.id.cmp(&vb.id))
                })?,
            StealBehavior::KillQuietest => pool
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    let va = &self.voices[a];
                    let vb = &self.voices[b];
                    va.attenuated_db
                        .total_cmp(&vb.attenuated_db)
                        .then_with(|| va.start_time_s.total_cmp(&vb.start_time_s))
                        .then_with(|| va.id.cmp(&vb.id))
                })?,
            StealBehavior::KillLowestPriority => pool
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    let va = &self.voices[a];
                    let vb = &self.voices[b];
                    va.effective_priority
                        .total_cmp(&vb.effective_priority)
                        .then_with(|| va.attenuated_db.total_cmp(&vb.attenuated_db))
                        .then_with(|| va.start_time_s.total_cmp(&vb.start_time_s))
                        .then_with(|| va.id.cmp(&vb.id))
                })?,
            StealBehavior::KillFarthest => pool
                .iter()
                .copied()
                .max_by(|&a, &b| {
                    let va = &self.voices[a];
                    let vb = &self.voices[b];
                    va.distance_m
                        .total_cmp(&vb.distance_m)
                        .then_with(|| vb.start_time_s.total_cmp(&va.start_time_s))
                        .then_with(|| vb.id.cmp(&va.id))
                })?,
            StealBehavior::RejectNew => return None,
        };

        let victim_id = self.voices[victim_idx].id;
        let victim_sound = self.voices[victim_idx].sound_id.clone();
        let can_demote = allow_virtualize_victim
            && matches!(
                self.voices[victim_idx].voice_rules.virtual_voice_behavior,
                VirtualVoiceBehavior::ContinueVirtual | VirtualVoiceBehavior::RestartOnReal
            );

        if can_demote {
            self.voices[victim_idx].state = VoiceState::Virtual;
            Some(StolenVoice {
                voice_id: victim_id,
                sound_id: victim_sound,
                demoted_to_virtual: true,
            })
        } else {
            self.voices.remove(victim_idx);
            Some(StolenVoice {
                voice_id: victim_id,
                sound_id: victim_sound,
                demoted_to_virtual: false,
            })
        }
    }

    fn can_promote_without_steal(&self, candidate_idx: usize) -> bool {
        if self.real_count() >= self.max_real_voices {
            return false;
        }
        let cand = &self.voices[candidate_idx];
        if cand.is_below_threshold() {
            return false;
        }
        if let Some(&bus_cap) = self.bus_voice_limits.get(&cand.bus_id) {
            let bus_real = self
                .voices
                .iter()
                .filter(|v| v.state == VoiceState::Real && v.bus_id == cand.bus_id)
                .count();
            if bus_real >= bus_cap {
                return false;
            }
        }
        if let Some(max_inst) = cand.voice_rules.max_instances {
            let sound_real = self
                .voices
                .iter()
                .filter(|v| {
                    v.state == VoiceState::Real
                        && v.sound_id == cand.sound_id
                        && match cand.voice_rules.limit_scope {
                            LimitScope::Global => true,
                            LimitScope::PerEmitter => v.emitter_id == cand.emitter_id,
                        }
                })
                .count();
            if sound_real >= max_inst as usize {
                return false;
            }
        }
        true
    }

    fn rebalance_virtual_voices(&mut self) {
        // Repeatedly promote the highest-priority audible virtual voice while real slots remain.
        loop {
            let best = self
                .voices
                .iter()
                .enumerate()
                .filter(|&(i, v)| {
                    v.state == VoiceState::Virtual && self.can_promote_without_steal(i)
                })
                .max_by(|(_, a), (_, b)| {
                    a.protected
                        .cmp(&b.protected)
                        .then_with(|| a.effective_priority.total_cmp(&b.effective_priority))
                        .then_with(|| a.attenuated_db.total_cmp(&b.attenuated_db))
                        .then_with(|| b.id.cmp(&a.id))
                })
                .map(|(i, _)| i);

            let Some(idx) = best else {
                break;
            };
            let v = &mut self.voices[idx];
            v.state = VoiceState::Real;
            if v.voice_rules.virtual_voice_behavior == VirtualVoiceBehavior::RestartOnReal {
                v.playhead_s = 0.0;
            }
        }
    }
}
