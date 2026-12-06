# Aether Sound Bank, Mix Bus Graph, and Adaptive Music (`aether-soundbank`)

`crates/aether-soundbank` is Aether's pure-Rust, deterministic middleware layer for sound bank authoring, container resolution, voice limiting & virtual voices, hierarchical mix bus graphs, LUFS loudness auditing, and adaptive music scheduling.

It intentionally has **no audio hardware, OS backend, or DSP device dependency** (only `serde`, `serde_json`, and `aether-diag`), so banks, mixes, and music scores can be authored, validated in asset cooks/CI, simulated deterministically in headless tests, and fed directly into `aether-audio` / `aether-core::game_audio`.

---

## 1. Architecture & Integration with `aether-audio` / `game_audio`

`aether-soundbank` builds directly on top of the public API concepts established by `crates/aether-core/src/game_audio.rs` and the standalone `crates/aether-audio` split (PR #806) without coupling to audio threads or hardware backends:

| Engine runtime (`aether-audio` / `game_audio`) | Authoring & deterministic layer (`aether-soundbank`) |
|---|---|
| `DEFAULT_MAX_AUDIO_VOICES` (`64`), `SILENCE_FLOOR_DB` (`-96 dB`), `48 kHz` (`docs/studio/budgets.json`) | Shared constants (`DEFAULT_MAX_REAL_VOICES`, `SILENCE_FLOOR_DB`, `DEFAULT_SAMPLE_RATE_HZ`) and dB/linear math |
| `AudioBusId` (`Master`, `Voice`, `Player`, `Sfx`, `World`, `Ambience`, `Music`, `Ui`) | Arbitrary hierarchical `MixBusGraph` rooted at `master`; `MixBusGraph::standard_aaa()` maps `player` and `world` under `sfx`, adds `reverb_aux` with pre/post-fader sends, sidechain ducking envelopes, mix snapshots, and LUFS compliance |
| `SoundPool` (variant picker + jitter + cooldown) | Nested Wwise/FMOD container tree (`Random`, `Sequence`, `Switch`, `Blend`) + `EventDef` actions with deterministic `SeededRng` |
| `SpatialVoice` priority stealing (`1..=9`) | `VoicePool` with `0..=100` priority + distance offset, `protected` tier, per-sound (`Global` / `PerEmitter`) & per-bus concurrency caps, 5 steal policies, and real/virtual voice promotion & demotion |
| `StreamingMusicPlayer` + `MetaSoundGraph::AdaptiveStemMixer` | Full `AdaptiveMusicSystem` & `AdaptiveMusicScheduler`: horizontal re-sequencing (segments with BPM/time signature/bars/cues), vertical stem layering via RTPC curves + slew rates, quantized transitions/bridges, and beat-quantized stingers |

### Priority convention note
`aether-soundbank` uses the Wwise / Unreal convention `priority: u8` in `0..=100` where **higher = more important** (`100` = critical VO/UI, `50` = standard SFX, `20` = distant ambience), plus an explicit `protected: bool` flag. When bridging to `aether_core::game_audio::SpatialVoice` (where `1` is highest and `9` is lowest), map via `1 + ((100 - priority.min(100)) as u16 * 8 / 100) as u8`.

---

## 2. Sound Bank Format (`aether.soundbank.v1`)

Sample manifest: [combat_soundbank.json](samples/combat_soundbank.json)

A `SoundBankManifest` is a versioned JSON document (`schema: "aether.soundbank.v1"`, `schema_version: 1`) containing:

1. **Dependencies (`dependencies`)**: explicit prerequisites (`bank_id`, `min_version`, `required`) validated as a DAG by `validate_bank_set` (missing/outdated -> `AE-SND-0003`, cycle -> `AE-SND-0004`).
2. **Attenuation Profiles (`attenuation_profiles`)**: reusable spatialization ShareSets (`min_distance`, `max_distance`, `spread_deg`, `occlusion_enabled`, `occlusion_max_db`, `occlusion_lpf_hz`, `doppler_scale`, `attenuation_curve`: `inverse_distance`, `linear`, `logarithmic`, `exponential`, or custom piecewise `Curve`).
3. **Sounds (`sounds`)**: leaf assets declaring:
   - `asset_path` (project-relative path checked against `AssetCatalog`), `bus`, `sample_rate_hz`, optional `total_frames`, `channels`
   - `volume_db` + `volume_random_db`, `pitch_semitones` + `pitch_random_semitones`
   - `loop_points`: `{ enabled, start_frame, end_frame }` validated against `total_frames` (`AE-SND-0102`)
   - `streaming`: `memory`, `stream_from_disk`, or `zero_latency_stream { prefetch_ms }`
   - `attenuation_profile` and/or inline `spatial` override
   - `voice_rules`: `priority`, `protected`, `priority_distance_offset`, `max_instances`, `limit_scope` (`global` / `per_emitter`), `steal_behavior` (`kill_oldest`, `kill_quietest`, `kill_lowest_priority`, `kill_farthest`, `reject_new`), `virtual_voice_behavior` (`continue_virtual`, `restart_on_real`, `kill`, `keep_real`), and `below_threshold_db`
   - optional pre-analyzed `loudness_lufs` / `true_peak_dbtp` metadata
4. **Containers (`containers`)**: composable hierarchy referencing `NodeRef::Sound` or nested `NodeRef::Container` (acyclic, verified via 3-color DFS -> `AE-SND-0103`):
   - `random`: weighted variations + `avoid_repeat_count` shuffle-bag anti-repetition window
   - `sequence`: `advance_loop`, `advance_clamp`, `ping_pong`, plus idle `reset_after_s` timeout
   - `switch`: routes by named `switch_group` (e.g. `"surface"`) with `default_target` fallback
   - `blend`: simultaneously evaluates multiple RTPC-driven layers via `Curve`, culling silent layers (`<= 1e-4`)
5. **Events (`events`)**: gameplay-facing triggers with `cooldown_s`, `probability`, and ordered `EventAction`s (`play`, `stop`, `set_switch`, `set_rtpc`, `set_mix_snapshot`, `set_music_state`, `trigger_stinger`). Actions execute sequentially so `set_switch` / `set_rtpc` immediately affect subsequent `play` actions in the same event.

### Deterministic Container Resolution & Voice Pool
- `ContainerResolver::new(seed)` uses a zero-dependency cross-platform SplitMix64 PRNG (`SeededRng`). Identical seeds + contexts produce bit-identical selections, gain trims, and pitch shifts across Windows, Linux, and macOS.
- `VoicePool` tracks both `Real` (mixing) and `Virtual` (zero-DSP logical) voices:
  - Voices below `below_threshold_db` virtualize (`ContinueVirtual` / `RestartOnReal`) or cull (`Kill`) immediately.
  - Displaced real voices with virtual behaviors demote to `Virtual` instead of disappearing.
  - On `VoicePool::step(dt_s)`, `ContinueVirtual` voices keep advancing (and wrapping) their playhead silently so they resume sample-accurately on promotion; `RestartOnReal` voices reset `playhead_s = 0.0` on promotion.
  - `update_spatial(voice_id, distance_m, occlusion_db)` dynamically updates audibility and distance-weighted priority, demoting voices that move out of range and promoting virtual voices that approach the listener.

---

## 3. Mix Bus Graph, Snapshots, Ducking & Loudness (LUFS)

### Bus Hierarchy & Sends
`MixBusGraph` forms an acyclic routing graph rooted at `"master"` (`AE-SND-0201` on routing cycles, `AE-SND-0202` on missing master/parent). `MixBusGraph::standard_aaa()` sets up:

```text
master (0 dB, cap 64)
├── voice (0 dB, dialogue anchor, cap 8)
├── music (-6 dB, cap 16)
├── sfx (0 dB, cap 40) ──[post-fader -14 dB]──► reverb_aux
│   ├── player (0 dB, cap 16)
│   └── world (-1.5 dB, cap 28)
├── ambience (-6 dB, cap 12) ──[post-fader -12 dB]──► reverb_aux
├── ui (-3 dB, dry, cap 8)
└── reverb_aux (0 dB)
```

`MixRuntime` evaluates:
- **Hierarchical gain & filter propagation**: ancestor dB gains sum up to `master`, mute propagates downward, solo isolates soloed branches while keeping ancestor paths to `master` open, and low-pass cutoffs take the strictest (minimum Hz) filter along the chain.
- **Pre-fader vs. post-fader sends**: `SendTap::PreFader` taps the source bus before local fader/snapshot/ducking; `SendTap::PostFader` taps after local fader/snapshot/ducking.
- **Sidechain ducking envelopes**: exponential `attack_s`, exact `hold_s` plateau (step-size independent even when `dt > hold_remaining_s`), and exponential `release_s`, combined via `MaxAttenuation` (default, matching `game_audio.rs`) or `Sum`.
- **Mix snapshots**: smooth transitions over `transition_s` with configurable `FadeShape` (`Linear`, `EqualPower`, `Logarithmic`, `Exponential`, `SCurve`) and log-frequency LPF interpolation. Mid-transition retargeting captures the current interpolated values as the new start state for click-free transitions.

### Loudness Targets (LUFS) & Compliance Checker
`LoudnessStandard` provides a built-in compliance table for ITU-R BS.1770-4 / EBU R128 / console certification metrics:

| Standard (`LoudnessStandard`) | Target Integrated | Tolerance | True Peak Ceiling | Max LRA |
|---|---:|---:|---:|---:|
| `SonyAswgR001Console` | `-24.0 LUFS` | `±2.0 LU` | `-1.0 dBTP` | `18.0 LU` |
| `SonyAswgR001Portable` | `-18.0 LUFS` | `±2.0 LU` | `-1.0 dBTP` | `12.0 LU` |
| `XboxXr004` | `-24.0 LUFS` | `±2.0 LU` | `-1.0 dBTP` | `18.0 LU` |
| `EbuR128Broadcast` | `-23.0 LUFS` | `±1.0 LU` | `-1.0 dBTP` | `15.0 LU` |
| `AtscA85` | `-24.0 LUFS` | `±2.0 LU` | `-2.0 dBTP` | `18.0 LU` |
| `StreamingStereo` | `-14.0 LUFS` | `±1.5 LU` | `-1.0 dBTP` | `12.0 LU` |

`LoudnessStandard::default_bus_targets()` anchors relative bus windows around the platform target (dialogue `voice` at `+4 LU` above master for intelligibility, `sfx` at `0 LU`, `music` at `-2 LU`, `ambience` at `-8 LU`, `ui` at `+2 LU`). Calling `check_loudness` or `MixBusGraph::check_bus_loudness` returns both numeric deltas (`loudness_delta_lu`, `recommended_trim_db`, `true_peak_margin_db`) and a coded `aether_diag::Report` (`AE-SND-0301`, `AE-SND-0302`, `AE-SND-0303`).

---

## 4. Adaptive Music (`aether.music.v1`)

Sample score: [adaptive_music_combat_explore_stealth.json](samples/adaptive_music_combat_explore_stealth.json)

`AdaptiveMusicSystem` unifies **horizontal re-sequencing** and **vertical layering** on one deterministic musical clock:

- **RTPC parameters (`rtpcs`)**: bounded `[min, max]` continuous controls with optional linear `slew_rate_per_s` so abrupt gameplay spikes smoothly morph stem layers instead of stepping.
- **Horizontal segments (`segments`)**: carry `tempo_bpm`, `time_signature`, `bars`, `entry_beat`, optional `exit_beat`, named `custom_cues`, and synchronized vertical `stems`.
- **Vertical layering (`stems`)**: each stem multiplies `db_to_linear(base_gain_db)` by any number of `StemRtpcCurve`s (in either `linear_gain` or `decibels` units).
- **States (`states`)**: group segment playlists with `Loop`, `Sequence`, or seeded `RandomWeighted` progression.
- **Transition rules (`transitions`)**: selected by specificity (`(from, to)` > `(from, any)` > `(any, to)` > `(any, any)`), supporting:
  - Quantization: `Immediate`, `NextGrid { subdivision_beats }`, `NextBeat`, `NextBar`, `ExitCue`, `CustomCue { name }`
  - Fade curves: independent `fade_out` and `fade_in` `FadeSpec`s (`Linear`, `EqualPower`, `Logarithmic`, `Exponential`, `SCurve`)
  - Optional `transition_segment` (bridge/fill played between the sync point and destination entry)
  - `destination_entry`: `EntryCue`, `SameBeatInBar`, or `SameTimeOffset`
- **Stingers (`stingers`)**: one-shot musical accents quantized onto the active segment's musical clock without interrupting horizontal playback, with optional temporary music stem ducking (`duck_music_db`) and overlap control.
- **Deterministic scheduler (`AdaptiveMusicScheduler`)**: runs either step-by-step (`request_state`, `set_rtpc`, `trigger_stinger`, `advance_to`, `snapshot`) or offline over a `ParameterScript` (`schedule_script`), stepping to exact internal quantization boundaries in addition to regular `sample_step_s` ticks to produce a bit-reproducible `MusicSchedule { timeline, transitions, stingers }`.

---

## 5. Diagnostic Codes (`AE-SND-NNNN`)

All validation codes are registered in `crates/aether-diag/src/codes.rs` (`SOUNDBANK_CODES`) and cataloged in `docs/diag/codes.json`:

| Code | Severity | Meaning |
|---|---|---|
| `AE-SND-0001` | error | Sound bank, mix bus, or adaptive music JSON failed to parse |
| `AE-SND-0002` | error | Unsupported schema identifier or schema version |
| `AE-SND-0003` | error | Missing required bank dependency or version below `min_version` |
| `AE-SND-0004` | error | Circular sound bank dependency graph |
| `AE-SND-0005` | error | Duplicate or empty id in the same namespace |
| `AE-SND-0101` | error | Referenced audio asset is missing, empty, absolute, or escapes root |
| `AE-SND-0102` | error | Sound `loop_points` inverted (`start >= end`) or `end_frame > total_frames` |
| `AE-SND-0103` | error | Circular container references detected |
| `AE-SND-0104` | error | Unresolved reference to sound, container, bus, attenuation profile, snapshot, segment, state, or RTPC |
| `AE-SND-0105` | error | Non-finite or out-of-range gain, pitch, distance, spread, weight, probability, or cooldown |
| `AE-SND-0106` | warning | Container or music state has no playable children / positive weights |
| `AE-SND-0107` | warning | Configured voice limit is `0` or exceeds recommended studio voice ceiling |
| `AE-SND-0201` | error | Mix bus parent hierarchy or auxiliary sends form a routing cycle |
| `AE-SND-0202` | error | Mix bus graph missing root `master` bus or bus parent missing |
| `AE-SND-0203` | error | Duck rule references unknown bus, self-ducks, has positive `duck_db`, or negative envelope times |
| `AE-SND-0301` | warning | Integrated loudness (LUFS) falls outside target tolerance window |
| `AE-SND-0302` | error | True peak (dBTP) exceeds platform ceiling |
| `AE-SND-0303` | warning | Loudness range (LRA) exceeds configured budget |
| `AE-SND-0401` | error | Music segment BPM, time signature, bars, cues, or grid quantization is invalid |
| `AE-SND-0402` | error | RTPC, attenuation, or stem volume curve is empty, non-finite, or unsorted |

---

## 6. AAA Practice Adopted & References

- **Wwise Actor-Mixer & Interactive Music Hierarchy (Audiokinetic)**: Nested Random/Sequence/Switch/Blend containers, shuffle-bag avoid-repeat history, ShareSet attenuation profiles, dynamic priority with distance offset, virtual voice modes (`ContinueVirtual` / `RestartOnReal` / `Kill`), horizontal segments with entry/exit/custom cues, transition segments, and beat/bar-quantized stingers.
- **FMOD Studio (Firelight Technologies)**: Named mix snapshots with timed curve transitions, pre/post-fader auxiliary sends, relative-offset (`SameBeatInBar` / `SameTimeOffset`) transition entry modes, and RTPC slew smoothing.
- **Unreal Audio Engine — Quartz, Submixes & Sound Concurrency (Epic Games)**: Decoupling musical quantization clocks from render-frame tick rates (exact event-boundary stepping in `AdaptiveMusicScheduler`), hierarchical submix routing with effect sends, and per-sound `Global` / `PerEmitter` concurrency caps with configurable stealing rules.
- **Frostbite / Decima / id Tech**: Data-driven systemic audio authoring, strict voice budgets (`64` real voices + aggressive distance virtualization), and zero-latency prefetch streaming for high-priority dialogue/music assets.
- **Broadcast & Console Loudness Standards**: Sony Worldwide Studios **ASWG-R001** (`-24 LUFS ±2 LU` console / `-18 LUFS ±2 LU` portable, `-1 dBTP` ceiling), Microsoft **Xbox XR-004** alignment (`-24 LUFS / -1 dBTP`), **EBU R128** (`-23 LUFS ±1 LU`), and **ATSC A/85** (`-24 LUFS / -2 dBTP`), using ITU-R BS.1770-4 integrated loudness, true peak, and LRA metrics with a dialogue-anchored bus mix.

---

## 7. Scope & Honest Limits

- **No audio device or PCM DSP**: `aether-soundbank` intentionally performs no audio decoding, PCM mixing, or BS.1770 K-weighting DSP measurement on raw waveform buffers. Loudness checking audits provided `LoudnessMetadata` (computed offline by mastering/cook tools or a future BS.1770 meter in `aether-audio`).
- **Linear RTPC slew**: RTPC smoothing uses deterministic constant-rate linear slew (`slew_rate_per_s`) rather than second-order spring filtering.
- **Runtime wiring**: Integrating `SoundBankManifest`, `VoicePool`, `MixRuntime`, and `AdaptiveMusicScheduler` into `aether-core::game_audio` and `aether-host` MCP tools is deferred as a lead follow-up so this crate stays completely decoupled from in-flight `aether-audio` (PR #806) and host files.
