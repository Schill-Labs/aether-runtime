//! Standalone spatial audio, acoustics, MetaSounds DSP, and audio output device crate for Aether.
//!
//! By default both `cpal-output` (cross-platform OS output via `cpal`) and `symphonia-decode`
//! (FLAC / Ogg Vorbis / Opus and non-16-bit WAV decoding via `symphonia`) are enabled. Disable
//! default features (`default-features = false`) for a pure-Rust spatial mixer, HRTF spatializer,
//! acoustics tracer, 16-bit PCM WAV codec, MetaSounds graph evaluator, and output device (native
//! Windows WASAPI/WinMM via `windows-sys` on Windows, `HeadlessNull` fallback elsewhere) with
//! zero `cpal`/ALSA or MPL-2.0 codec dependencies.

pub mod acoustics;
pub mod audio;
pub mod audio_device;
pub mod metasounds;

pub use acoustics::{
    decode_ima_adpcm, encode_ima_adpcm, AcousticHit, AcousticRaycaster, AcousticTraceResult,
    AcousticWorld, AudioMixer, DirectivityPattern, EarlyReflectionTap, HrtfSpatializer, MixerBus,
    ReverbZone, DEFAULT_ACOUSTIC_ABSORPTION,
};
pub use audio::{
    decode_audio_bytes, decode_wav, encode_wav, synth_sfx, AudioAsset, AudioEngine, AudioFormat,
    AudioListener, AudioSource, SfxPreset,
};
pub use audio_device::{
    enumerate_output_devices, AudioBackendKind, AudioDeviceConfig, AudioEndpointInfo,
    AudioOutputDevice, AudioRenderStats,
};
pub use metasounds::{
    BiquadMode, MetaSoundBuffer, MetaSoundEdge, MetaSoundGraph, MetaSoundNode, MetaSoundNodeKind,
    OscWaveform,
};
