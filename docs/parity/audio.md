# Parity: audio (WP7, one audio mixer that plays real clips in the player)

Branch `wp/audio`. The shipped player, the studio sound editor and tests now go through one engine mixer:
`AudioMixer` (`crates/aether-core/src/game_audio/mixer.rs`) runs on the device callback and is fed by
wait-free SPSC queues (`spsc.rs`); the game thread talks to it through `GameAudioRuntime`
(`crates/aether-core/src/game_audio.rs`). Retired objects return through a garbage ring, so the callback
never allocates or frees (`tests/audio_realtime_alloc.rs`). Unknown clip names are an error that is
reported (`take_errors`) and no sound plays: the old substitute Chime is gone.

## Status per id

| id | status | evidence |
| --- | --- | --- |
| `audio.clip_playback_in_player` | real | Pak `audio/*` entries load in `pak_loader.rs` (`LoadedPak.audio`), are imported in `scene_runtime.rs::from_loaded_pak` and play from scripts (`play_one_shot`), emitters (`sync_scene_emitters`) and the registered system `audio.scene_emitters` (Late slot). Tests: `imported_wav_decodes_with_correct_format_and_pak_names_resolve`, `unknown_clip_is_a_clear_error_not_a_chime`, `tests/audio_mixer_behavior.rs::imported_wav_plays_at_its_own_pitch_and_unknown_clips_fail_loudly_without_a_substitute`, `aether-player/tests/player_scripts.rs`. |
| `audio.mixer` | real | One mixer replaces the four (`game_audio/mixer.rs`); voice budget with virtualisation and stealing. Tests: `voices_beyond_the_real_budget_are_virtualised_not_dropped`, `audio_callback_never_allocates_or_frees`. `AudioEngine` (audio.rs) and `acoustics::AudioMixer` still exist for aether-host `app.rs` and studio `pie.rs`, which are outside this package. |
| `audio.spatialization` | real, stereo only | Equal-power pan plus binaural spherical-head ITD/ILD (`spatial.rs`): `binaural_itd_and_ild_follow_head_model`, `binaural_render_puts_energy_on_the_correct_ear_with_a_delay`, `a_far_source_on_the_right_is_louder_in_the_right_ear_and_quieter_than_a_near_one`. Left: no measured HRTF set and no 5.1/7.1 panning. |
| `audio.reverb` | real | 8-line FDN reverb bus with RT60 control (`dsp.rs`: `reverb_decay_time_tracks_rt60_parameter`), per-voice environment send, zones and geometry-derived rooms (`estimate_room`): `reverb_zone_produces_tail_and_voice_ducks_music_bus`, `room_estimate_separates_a_closet_from_a_hall_from_open_field`. |
| `audio.submixes` | real | Bus DAG with sends, compiled with Kahn order, cycles refused (`bus.rs`): `default_graph_is_valid_with_master_last_in_order`, `cycles_and_bad_references_are_rejected_with_names`. |
| `audio.modulation` | real | Named parameters, curve and smoothing bindings to bus gain, effect parameters, voice volume/pitch/lowpass, MetaSound inputs, clock tempo and music intensity (`modulation.rs`): `binding_maps_through_curve_and_smooths`. |
| `audio.metasounds` | real | `MetaSoundGraph` compiles to a flat `MetaProgram` run on the audio thread (`meta_program.rs`, `metasounds.rs`): `all_four_presets_render_non_silent_finite_stereo_pcm`, `cycle_detection_rejects_cyclic_graphs`; a MetaSound voice runs inside the allocation test. |
| `audio.streaming_formats` | real | symphonia wav/pcm/flac/ogg-vorbis/adpcm plus symphonia-opus decode; long clips stream from the pak bytes (`clip.rs`): `long_clips_stream_and_deliver_the_same_samples_as_a_full_decode`, `looping_stream_keeps_producing_past_the_end_of_the_file`, `mp3_and_garbage_are_rejected_with_explicit_errors`. No MP3 (rejected on purpose) and no Opus encoder. |
| `audio.sound_cues` | real | `SoundCue` node tree (Clip, Random, Sequence, Mix, Modulator, Delay, Loop, MetaSound), deterministic selection, JSON `AudioProject` (`cue.rs`): `random_never_repeats_when_asked_and_follows_weights`, `sequence_cycles_mix_layers_and_delay_and_modulator_compose`, `project_round_trips_through_json_and_reports_missing_clips`. |
| `audio.metasound_editor` | partial | `crates/aether-studio/src/sound_editor.rs` Graph tab: add, delete and connect nodes (cycles refused), set parameters, audition through a private runtime, JSON load/save (`sound_editor` tests). Left: nodes are edited as a list with pin pickers, not a free-position drag canvas. |
| `audio.sound_cue_editor` | real | Cues tab of the same editor: edit the node tree, audition (`audition_cue`), waveform preview. |
| `audio.attenuation` | real | Linear, logarithmic, inverse, inverse-square, natural-sound and custom-curve falloff, air absorption, cones (`spatial.rs`): `falloff_curves_are_monotonic_and_hit_endpoints`, `air_absorption_darkens_with_distance`, `cone_attenuates_behind_the_source`. |
| `audio.occlusion` | real | Multi-ray fan, diffraction waypoint search scored with the Maekawa formula, async worker (`occlusion.rs`): `clear_path_has_no_loss_and_wall_blocks_with_the_body_loss`, `diffraction_finds_the_way_around_a_wall_end_and_costs_less_than_going_through`, `a_partially_blocked_fan_leaks_some_sound`, `async_worker_returns_the_same_numbers_without_blocking_the_caller`; mixer-level `wall_occlusion_makes_sound_measurably_quieter_in_pcm_and_ai_loudness`. |
| `audio.convolution` | real | Uniform-partition FFT convolver bus effect, latency one 256-frame block (`dsp.rs`: `convolver_matches_direct_convolution_with_one_block_latency`; `tests/audio_mixer_behavior.rs::convolution_bus_applies_the_impulse_response_with_its_latency`). |
| `audio.quartz` | real | Sample-accurate musical clock with quantised play (next beat, bar, subdivision, at frame): `tests/audio_mixer_behavior.rs::quantised_play_starts_on_the_exact_beat_frame` (lands on the beat frame plus the 64-frame master limiter look-ahead). |
| `audio.interactive_music` | real | Music state machine with intensity-driven stems and quantised transitions (`define_music_state`, `music_transition`): `music_crossfade_transitions_smoothly_without_dropout_or_clipping`. |
| `audio.soundscape` | real | Bed layers plus randomly placed spot emitters, seeded and deterministic (`soundscape.rs`): `entering_starts_the_bed_and_spots_fire_around_the_listener_at_the_authored_radius`, `the_same_ticks_always_place_the_same_sounds`. |
| `audio.concurrency` | real | Per-group limits with StopOldest and PreventNew, priority stealing: `concurrency_groups_limit_voices_and_prevent_new_rejects`, `voice_stealing_protects_priority_1_and_one_shot_pool_avoids_repeats`. |
| `audio.sound_classes_mixes` | real | Sound classes are voice tags (`PlayRequest.tag`) whose volume, pitch and lowpass are driven by parameter bindings (`TargetDesc::VoiceVolume/VoicePitch/VoiceLowpassHz`), plus `stop_tag`, buses and `DuckRule`; mixes are binding sets applied through `AudioProject`: `time_based_ducking_is_consistent_across_callback_buffer_sizes`. |
| `audio.doppler` | real | Per-voice Doppler from listener and source velocity: `doppler_raises_pitch_when_approaching_and_matches_physics`. |
| `audio.buses_sidechain` | real | Compressor with sidechain from any bus, EQ, limiter, delay, filter, LUFS metering: `compressor_reduces_gain_per_ratio_and_sidechain_key_controls_it`, `loudness_meter_reads_sine_level_in_lufs`, `tests/audio_mixer_behavior.rs::sidechain_compressor_ducks_music_when_dialogue_plays_and_meters_report_it`, `master_loudness_meter_reads_a_calibrated_tone`. |
| `audio.device_output` | partial | `AudioOutputDevice::open_game_mixer` (`audio_device.rs`) drives the mixer from the default device and retunes to the device rate and channels on the first callback. Left: no device picker; stereo is expanded onto the front pair of multichannel devices, no 5.1/7.1 spatialisation; not exercised on hardware by this package. |
| `audio.debug_visualisation` | real | `debug_report` and `bus_report` (levels, gain reduction, LUFS, voice counts, callback timing) drawn in the studio Debug and Mixer tabs. |
| `audio.harmonix_midi` | missing (optional) | Not started. No MIDI file parser or MIDI-driven clock. |
| `audio.voice_chat` | partial | Capture (cpal input), stateful IMA-ADPCM 4:1 or PCM16 packets, voice gate, jitter buffer with loss concealment, positional playback of a remote speaker through a live stream voice (`voice.rs`): `adpcm_packets_are_four_to_one_and_decode_with_speech_grade_snr`, `jitter_buffer_reorders_conceals_loss_and_discards_late_packets`, `remote_speaker_is_heard_from_their_side_through_the_mixer`. Transport is the ETAS game protocol. Left: no Opus encoder, microphone capture not tested on hardware. |
| `plug.ue.audio_synesthesia` | real | `SpectrumAnalyzer`, `analyze_buffer` (loudness, spectrum, centroid, onsets, tempo): `spectrum_peaks_in_the_band_of_the_tone_and_centroid_matches`, `onsets_and_tempo_are_found_in_a_click_track`. |
| `plug.ue.audio_capture` | partial | Master-output capture to a ring and WAV (`start_capture`, `stop_capture_wav`): `master_capture_records_what_the_mixer_renders`, `wav_encoding_round_trips_through_the_clip_importer`. Left: input-device capture is untested on hardware. |
| `plug.ue.audio_widgets` | partial | Waveform, level meter and mixer widgets are drawn inside the studio sound editor. Left: not exposed as reusable runtime UI widgets. |
| `mw.audio_middleware_interface` | partial | Trait `AudioMiddleware` (post event, set RTPC, set state, listener) implemented natively by `GameAudioRuntime`: `middleware_interface_posts_cues_sets_rtpcs_and_rejects_unknown_names`. Left: no Wwise or FMOD SDK adapter. |

## Registration

`RuntimeState::from_loaded_pak` registers `audio.scene_emitters` through `GameplayRuntime::register_system`
(`SystemPhase::Late`, order 0), as described in `docs/scripting/SYSTEMS.md`. The per-frame mixer update stays in
`PlayerSystems::tick_audio_after_tick` (shared hook, change kept to `eng.tick(dt)` plus error printing).

## Measured numbers

Release build without LTO (`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`, to fit a full
disk), a busy shared machine with other cargo jobs running, so means are conservative and tails are noisy.
Looping spatial clips (attenuation, air absorption, binaural pan, Doppler, environment reverb send) through the
default bus graph, 480-frame callbacks at 48 kHz (10 ms budget), 1000 timed callbacks after 50 warm-up. Reproduce:

```text
CARGO_PROFILE_RELEASE_LTO=false cargo run --release -p aether-core --example audio_bench --offline --locked
```

| spatialised voices (all real) | mean per callback | p99 | max | share of the 10 ms budget at mean |
| --- | --- | --- | --- | --- |
| 64 | 0.748 ms | 3.335 ms | 17.257 ms | 7.5% |
| 256 | 2.481 ms | 5.414 ms | 12.668 ms | 24.8% |
| 1024 | 9.353 ms | 17.664 ms | 26.462 ms | 93.5% |

At 1024 all-real voices the mean is within the budget but the p99 is not: 1024 is a stress point, not a
recommended load. The default real-voice cap (`max_real_voices`) is lower and the remaining voices are
virtualised (cursor advance only), which `voices_beyond_the_real_budget_are_virtualised_not_dropped` covers.

Command-to-output latency: 64 frames = 1.33 ms from the callback that consumes a queued play command to the first
audible sample (the master limiter look-ahead, `LIMITER_LOOKAHEAD`). A command queued between callbacks waits for
the next callback, so worst case adds one callback period (10 ms at 480 frames) on top.

## Verification

- `cargo clippy --offline --locked -j 2 --workspace --all-targets -- -D warnings`: clean. Three item-level `#[allow(clippy::large_enum_variant)]` (bus `EffectRuntime`, mixer `Command`, meta_program `NodeState`) each carry a reason: the values live in preallocated storage and boxing would only move allocations onto the control path.
- `cargo test --offline --locked -j 2 --no-fail-fast -p aether-core -p aether-player -p aether-studio`: aether-core lib 492 passed (1 pre-existing ignore), `audio_mixer_behavior` 9 passed, `audio_realtime_alloc` 1 passed, `aether-player` including `player_scripts` passed, aether-studio lib 34 passed after fixing a node-overlap bug the sound-editor hit-region test found; all other studio integration tests passed.
- The allocation test counts `alloc`, `dealloc` and `realloc` made by the rendering thread (per-thread counting global allocator) over 400 steady-state callbacks and over 50 rounds of live commands (listener moves, parameter, effect and bus changes, new voices, music transitions): zero allocations, zero frees. The scene is 64 spatial voices, bus effects with a sidechain, a binding, two music states, a MetaSound voice and a live stream.
- Not run: `aether-host` and `aether-render` lib tests (they need `-- --test-threads=1` and this package changed no code in them); the host still compiles and passes clippy.

## Left, by exact reason

- `audio.harmonix_midi`: optional and not started.
- `audio.device_output`: no device picker, stereo only on the front pair of multichannel devices.
- `audio.voice_chat`: no Opus encoder (ADPCM and PCM16 only); mic capture not tried on real hardware.
- `audio.metasound_editor`: node list and pin editor, no free drag canvas (authored positions are used when they fit, otherwise a grid).
- `plug.ue.audio_capture`, `plug.ue.audio_widgets`, `mw.audio_middleware_interface`: see the table.
- Cooking `audio/*` and `audio/project.json` into paks is not wired into the aether-host cooker (outside this package); the player loader consumes them.
- `AudioEngine` (audio.rs) and `acoustics::AudioMixer` remain for aether-host `app.rs` and studio `pie.rs`.
