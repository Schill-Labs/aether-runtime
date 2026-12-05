//! End-to-end behaviour of the single engine mixer through the public `GameAudioRuntime` API:
//! imported clips play (and unknown ones fail loudly), voices obey concurrency / virtualisation,
//! quantised starts land on exact frames, sidechain ducking and metering work, streaming plays, and
//! convolution applies an impulse response.

use aether_core::game_audio::analysis::encode_wav_i16;
use aether_core::game_audio::bus::{BusGraphDesc, EffectDesc};
use aether_core::game_audio::clip::ClipData;
use aether_core::game_audio::dsp::{CompressorParams, LIMITER_LOOKAHEAD};
use aether_core::game_audio::mixer::{ConcurrencyRule, Quantize};
use aether_core::game_audio::spatial::AttenuationProfile;
use aether_core::game_audio::{goertzel_amplitude, AudioMixerConfig, GameAudioRuntime, PlayRequest};
use std::f32::consts::TAU;

fn sine(f: f32, sr: u32, secs: f32, amp: f32) -> Vec<f32> {
    (0..(sr as f32 * secs) as usize).map(|i| (TAU * f * i as f32 / sr as f32).sin() * amp).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn req(clip: &str, bus: &str) -> PlayRequest {
    PlayRequest { clip: clip.into(), bus: bus.into(), ..PlayRequest::default() }
}

#[test]
fn imported_wav_plays_at_its_own_pitch_and_unknown_clips_fail_loudly_without_a_substitute() {
    let mut rt = GameAudioRuntime::new(48_000);
    let wav = encode_wav_i16(&sine(523.0, 22_050, 1.0, 0.5), 1, 22_050);
    let imported = rt.import_pak_audio([("audio/Boom_Low.wav", wav.as_slice())]);
    assert_eq!(imported, 1);
    assert!(rt.take_errors().is_empty());

    rt.play(req("boom_low", "sfx")).unwrap();
    let pcm = rt.mix_stereo(24_000);
    let at_clip_pitch = goertzel_amplitude(&pcm[4_000..40_000], 2, 48_000, 523.0);
    let off_pitch = goertzel_amplitude(&pcm[4_000..40_000], 2, 48_000, 700.0);
    assert!(at_clip_pitch > 0.2 && off_pitch < at_clip_pitch * 0.1, "{at_clip_pitch} vs {off_pitch}: 22.05 kHz clip resampled to 48 kHz keeps its pitch");

    let err = rt.play(req("definitely_not_in_the_pak", "sfx")).unwrap_err().to_string();
    assert!(err.contains("definitely_not_in_the_pak"), "{err}");
    let before = rt.voices.len();
    let _ = rt.mix_stereo(480);
    assert_eq!(rt.voices.len(), before, "no voice was started for the unknown clip");
    assert!(rt.take_errors().iter().any(|e| e.to_string().contains("definitely_not_in_the_pak")));
    assert!(rt.import_clip("song.mp3", b"ID3\x03\x00\x00\x00", Some("mp3")).is_err(), "MP3 is rejected explicitly");
}

#[test]
fn quantised_play_starts_on_the_exact_beat_frame() {
    let mut rt = GameAudioRuntime::new(48_000);
    rt.register_clip(ClipData::from_mono("dc", vec![0.5; 48_000], 48_000));
    rt.clock_start(120.0, 4); // one beat = 24000 frames
    let _ = rt.mix_stereo(10_000);
    let mut r = req("dc", "sfx");
    r.start = Quantize::NextBeat;
    rt.play(r).unwrap();
    let pcm = rt.mix_stereo(40_000);
    let first = pcm.as_chunks::<2>().0.iter().position(|f| f[0].abs() > 1e-6 || f[1].abs() > 1e-6).expect("voice became audible");
    let abs = 10_000 + first;
    let expect = 24_000 + LIMITER_LOOKAHEAD as i64; // the master limiter delays everything by its look-ahead
    assert!((abs as i64 - expect).abs() <= 1, "started at frame {abs}, expected the next beat at {expect}");
}

#[test]
fn concurrency_groups_limit_voices_and_prevent_new_rejects() {
    let mut rt = GameAudioRuntime::new(48_000);
    rt.register_clip(ClipData::from_mono("loop", sine(200.0, 48_000, 0.5, 0.3), 48_000));
    rt.set_concurrency(5, 2, ConcurrencyRule::StopOldest);
    for _ in 0..4 {
        let mut r = req("loop", "sfx");
        r.group = 5;
        r.looping = true;
        rt.play(r).unwrap();
    }
    let _ = rt.mix_stereo(2_048);
    assert_eq!(rt.stats().active_voices, 2, "StopOldest keeps only two voices of the group");

    let mut rt2 = GameAudioRuntime::new(48_000);
    rt2.register_clip(ClipData::from_mono("loop", sine(200.0, 48_000, 0.5, 0.3), 48_000));
    rt2.set_concurrency(7, 1, ConcurrencyRule::PreventNew);
    for _ in 0..3 {
        let mut r = req("loop", "sfx");
        r.group = 7;
        r.looping = true;
        rt2.play(r).unwrap();
    }
    let _ = rt2.mix_stereo(2_048);
    rt2.tick(0.0);
    assert_eq!(rt2.stats().active_voices, 1);
    assert_eq!(rt2.voices.len(), 1, "rejected voices are dropped from the game-side list too");
}

#[test]
fn voices_beyond_the_real_budget_are_virtualised_not_dropped() {
    let cfg = AudioMixerConfig { max_voices: 200, max_real_voices: 16, ..AudioMixerConfig::default() };
    let mut rt = GameAudioRuntime::with_config(48_000, cfg);
    rt.register_clip(ClipData::from_mono("loop", sine(300.0, 48_000, 0.5, 0.2), 48_000));
    for i in 0..100 {
        let mut r = req("loop", "world");
        r.looping = true;
        r.spatial = true;
        r.position = [i as f32 * 0.4 - 20.0, 0.0, -5.0];
        r.profile = AttenuationProfile::new(1.0, 200.0);
        rt.play(r).unwrap();
    }
    let _ = rt.mix_stereo(4_800);
    let s = rt.stats();
    assert_eq!(s.active_voices, 100, "every voice is still alive");
    assert!(s.real_voices <= 16, "real voices {} within budget", s.real_voices);
    assert!(s.virtual_voices >= 84, "virtual voices {}", s.virtual_voices);
}

#[test]
fn sidechain_compressor_ducks_music_when_dialogue_plays_and_meters_report_it() {
    let mut desc = BusGraphDesc::default_game_graph();
    desc.buses[6].effects.push(EffectDesc::Compressor {
        params: CompressorParams { threshold_db: -40.0, ratio: 8.0, attack_ms: 5.0, release_ms: 120.0, knee_db: 3.0, makeup_db: 0.0, ..CompressorParams::default() },
        sidechain: Some("voice".into()),
    });
    let mut rt = GameAudioRuntime::new(48_000);
    rt.set_bus_graph(desc).unwrap();
    rt.register_clip(ClipData::from_mono("music", sine(220.0, 48_000, 1.0, 0.3), 48_000));
    rt.register_clip(ClipData::from_mono("speech", sine(900.0, 48_000, 1.0, 0.5), 48_000));
    let mut m = req("music", "music");
    m.looping = true;
    rt.play(m).unwrap();
    let before = rt.mix_stereo(24_000);
    let music_before = rms(&before[40_000..]);
    let mut v = req("speech", "voice");
    v.looping = true;
    rt.play(v).unwrap();
    let during = rt.mix_stereo(24_000);
    let music_gr = rt.bus_report()[6].gain_reduction_db;
    assert!(music_gr < -3.0, "music bus compressor reports {music_gr:.1} dB of gain reduction");
    let music_amp = goertzel_amplitude(&during[30_000..46_000], 2, 48_000, 220.0);
    let music_amp_before = goertzel_amplitude(&before[30_000..46_000], 2, 48_000, 220.0);
    assert!(music_amp < music_amp_before * 0.7, "music 220 Hz fell from {music_amp_before} to {music_amp}");
    assert!(music_before > 0.01);
}

#[test]
fn master_loudness_meter_reads_a_calibrated_tone() {
    let mut rt = GameAudioRuntime::new(48_000);
    rt.register_clip(ClipData::from_mono("tone", sine(1000.0, 48_000, 1.0, 0.1), 48_000));
    let mut r = req("tone", "sfx");
    r.looping = true;
    rt.play(r).unwrap();
    let _ = rt.mix_stereo(48_000 * 3);
    let master = &rt.bus_report()[0];
    assert!((master.momentary_lufs + 23.3).abs() < 1.5, "momentary {} LUFS", master.momentary_lufs);
    assert!(master.peak > 0.05 && master.peak < 0.1, "peak {}", master.peak);
}

#[test]
fn long_clips_stream_from_the_pak_bytes_and_finish() {
    let mut rt = GameAudioRuntime::new(48_000);
    rt.clips.policy.stream_over_seconds = 1.0;
    let wav = encode_wav_i16(&sine(440.0, 16_000, 4.0, 0.5), 1, 16_000);
    let asset = rt.import_clip("audio/long.wav", &wav, Some("wav")).unwrap();
    assert!(asset.is_streamed(), "4 s clip over the 1 s threshold streams");
    rt.play(req("long", "sfx")).unwrap();
    let mut got = Vec::new();
    for _ in 0..14 {
        got.extend(rt.mix_stereo(24_000)); // 0.5 s per step, 7 s total; the decode worker runs concurrently
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let tone = goertzel_amplitude(&got[96_000..160_000], 2, 48_000, 440.0);
    assert!(tone > 0.2, "streamed audio is playing: {tone}");
    rt.tick(0.0);
    assert!(rt.voices.is_empty(), "the stream voice finished and was released");
}

#[test]
fn a_far_source_on_the_right_is_louder_in_the_right_ear_and_quieter_than_a_near_one() {
    let mut rt = GameAudioRuntime::new(48_000);
    rt.register_clip(ClipData::from_mono("tone", sine(500.0, 48_000, 0.5, 0.5), 48_000));
    let play_at = |rt: &mut GameAudioRuntime, x: f32, z: f32| {
        let mut r = req("tone", "world");
        r.looping = true;
        r.spatial = true;
        r.position = [x, 0.0, z];
        r.profile = AttenuationProfile::new(1.0, 100.0);
        rt.play(r).unwrap()
    };
    let near = play_at(&mut rt, 4.0, 0.0);
    let pcm = rt.mix_stereo(9_600);
    let (l, r): (Vec<f32>, Vec<f32>) = pcm.as_chunks::<2>().0.iter().skip(2_000).map(|f| (f[0], f[1])).unzip();
    assert!(rms(&r) > rms(&l) * 2.0, "right {} left {}", rms(&r), rms(&l));
    rt.stop_voice(near);
    let _ = rt.mix_stereo(4_800);
    play_at(&mut rt, 40.0, 0.0);
    let far = rt.mix_stereo(9_600);
    let far_r: Vec<f32> = far.as_chunks::<2>().0.iter().skip(2_000).map(|f| f[1]).collect();
    assert!(rms(&far_r) < rms(&r) * 0.5, "distance attenuates: near {} far {}", rms(&r), rms(&far_r));
}

#[test]
fn convolution_bus_applies_the_impulse_response_with_its_latency() {
    let mut rt = GameAudioRuntime::new(48_000);
    let mut ir = vec![0.0f32; 6_000];
    ir[2_400] = 1.0;
    rt.register_clip(ClipData::from_mono("ir", ir, 48_000));
    let mut click = vec![0.0f32; 4_800];
    click[100] = 0.5;
    rt.register_clip(ClipData::from_mono("click", click, 48_000));
    let mut desc = BusGraphDesc::default_game_graph();
    desc.buses[3].effects.push(EffectDesc::Convolution { ir: "ir".into(), wet: 1.0, dry: 0.0 });
    rt.set_bus_graph(desc).unwrap();
    rt.play(req("click", "sfx")).unwrap();
    let pcm = rt.mix_stereo(12_000);
    let peak_frame = pcm.as_chunks::<2>().0.iter().enumerate().max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs())).unwrap().0;
    // click at 100 + IR delay 2400 + convolver latency (one 256 block) + master limiter look-ahead
    let expect = 2_756 + LIMITER_LOOKAHEAD as i64;
    assert!((peak_frame as i64 - expect).abs() <= 3, "echo at {peak_frame}");
    assert!(pcm[2 * 100].abs() < 1e-3, "dry path is off");
}
