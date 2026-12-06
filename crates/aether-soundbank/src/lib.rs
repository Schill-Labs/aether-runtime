#![warn(missing_docs)]
//! Pure-Rust AAA sound bank format, mix bus graph, LUFS compliance checker,
//! deterministic voice/container runtime, and adaptive music scheduler.
//!
//! This crate intentionally has **no audio hardware or DSP device dependency** so
//! banks, mix buses, loudness rules, and adaptive music timelines can be authored,
//! validated, simulated, and unit-tested deterministically across CI, headless editors,
//! and asset cooks, then fed directly into `aether-audio` / `aether-core::game_audio`.

pub mod bank;
pub mod container;
pub mod math;
pub mod mixer;
pub mod music;
pub mod validate;
pub mod voice;

pub use bank::{
    AttenuationCurve, AttenuationProfile, BankDependency, BlendTrack, ContainerDef, ContainerKind,
    EventAction, EventDef, LimitScope, LoopPoints, NodeRef, SequenceChild, SequenceMode,
    SoundAssetDef, SoundBankManifest, SpatialSettings, StealBehavior, StopTarget, StreamingMode,
    VirtualVoiceBehavior, VoiceRules, WeightedChild, DEFAULT_MAX_REAL_VOICES,
    DEFAULT_SAMPLE_RATE_HZ, DEFAULT_WALL_OCCLUSION_DB, SOUNDBANK_SCHEMA, SOUNDBANK_SCHEMA_VERSION,
};
pub use container::{AudioContext, ContainerResolver, ResolvedEventOutcome, ResolvedSound};
pub use math::{
    db_to_linear, linear_to_db, ratio_to_semitones, semitones_to_ratio, Curve, CurveInterpolation,
    CurvePoint, FadeShape, RangeF32, SeededRng, SILENCE_FLOOR_DB,
};
pub use mixer::{
    check_loudness, BusOverride, BusSend, DuckCombineMode, DuckRule, EvaluatedBus, EvaluatedMix,
    EvaluatedSend, LoudnessCheckResult, LoudnessMetadata, LoudnessStandard, LoudnessTarget,
    MixBusDef, MixBusGraph, MixRuntime, MixSnapshot, SendTap, MASTER_BUS_ID,
};
pub use music::{
    AdaptiveMusicScheduler, AdaptiveMusicSystem, CurveUnits, EntryMode, FadeSpec, MusicSchedule,
    MusicSegment, MusicState, MusicStem, MusicStinger, OutgoingSegmentSnapshot, ParameterScript,
    PlaylistMode, Quantization, RtpcParameter, ScheduledStinger, ScheduledTransition,
    ScriptCommand, StemRtpcCurve, TimeSignature, TimelinePoint, TransitionRule,
    ADAPTIVE_MUSIC_SCHEMA, ADAPTIVE_MUSIC_SCHEMA_VERSION,
};
pub use validate::{
    validate_bank, validate_bank_set, validate_bus_graph, validate_music_system, AssetCatalog,
    FsAssetCatalog, MemoryAssetCatalog,
};
pub use voice::{ActiveVoice, StolenVoice, VoicePool, VoiceRequest, VoiceSpawnOutcome, VoiceState};

use aether_diag::{codes, Diagnostic, Report};

/// Parse a [`SoundBankManifest`] from JSON, returning a coded `AE-SND-0001` [`Report`] on failure.
pub fn parse_bank_json(asset_name: &str, json: &str) -> Result<SoundBankManifest, Report> {
    SoundBankManifest::from_json_str(json).map_err(|err| {
        Report::single(
            Diagnostic::new(
                &codes::SND_PARSE,
                format!("failed to parse sound bank JSON '{asset_name}': {err}"),
            )
            .with_asset(asset_name),
        )
    })
}

/// Parse an [`AdaptiveMusicSystem`] from JSON, returning a coded `AE-SND-0001` [`Report`] on failure.
pub fn parse_music_json(asset_name: &str, json: &str) -> Result<AdaptiveMusicSystem, Report> {
    AdaptiveMusicSystem::from_json_str(json).map_err(|err| {
        Report::single(
            Diagnostic::new(
                &codes::SND_PARSE,
                format!("failed to parse adaptive music JSON '{asset_name}': {err}"),
            )
            .with_asset(asset_name),
        )
    })
}
