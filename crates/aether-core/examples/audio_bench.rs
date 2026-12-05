//! Audio mixer benchmark: CPU cost of N spatialised voices per 10 ms callback, and
//! command-to-output latency. Run: `cargo run --release -p aether-core --example audio_bench`.
//!
//! Voices are spatial looping clips (attenuation, air absorption, binaural pan, Doppler, environment
//! reverb send) through the default bus graph, rendered in 480-frame callbacks at 48 kHz.

use aether_core::game_audio::clip::ClipData;
use aether_core::game_audio::spatial::AttenuationProfile;
use aether_core::game_audio::{AudioMixerConfig, GameAudioRuntime, PlayRequest};
use std::time::Instant;

const SR: u32 = 48_000;
const BLOCK: usize = 480;

fn tone(f: f32) -> Vec<f32> {
    (0..SR as usize).map(|i| (std::f32::consts::TAU * f * i as f32 / SR as f32).sin() * 0.05).collect()
}

fn bench(voices: usize, real_cap: usize) -> (f64, f64, f64) {
    let cfg = AudioMixerConfig { max_voices: voices.max(64), max_real_voices: real_cap, ..AudioMixerConfig::default() };
    let mut rt = GameAudioRuntime::with_config(SR, cfg);
    rt.register_clip(ClipData::from_mono("tone", tone(330.0), SR));
    rt.listener.position = [0.0, 1.7, 0.0];
    for i in 0..voices {
        let a = i as f32 * 2.399_963;
        let r = 3.0 + (i % 40) as f32;
        rt.play(PlayRequest {
            clip: "tone".into(),
            bus: "world".into(),
            looping: true,
            spatial: true,
            position: [r * a.cos(), 0.0, r * a.sin()],
            velocity: [(i % 5) as f32 - 2.0, 0.0, 0.0],
            profile: AttenuationProfile::new(1.0, 120.0),
            ..PlayRequest::default()
        })
        .expect("play");
    }
    rt.tick(0.01);
    let mut mixer = rt.take_mixer().expect("mixer");
    let mut buf = vec![0.0f32; BLOCK * 2];
    for _ in 0..50 {
        mixer.render(&mut buf);
    }
    let mut times = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let t = Instant::now();
        mixer.render(&mut buf);
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    (mean, times[times.len() * 99 / 100], *times.last().unwrap())
}

fn latency_frames() -> usize {
    let mut rt = GameAudioRuntime::new(SR);
    let mut click = vec![0.0f32; 4_800];
    click[0] = 0.5;
    click[1] = 0.5;
    rt.register_clip(ClipData::from_mono("click", click, SR));
    let mut mixer = rt.take_mixer().expect("mixer");
    let mut buf = vec![0.0f32; BLOCK * 2];
    mixer.render(&mut buf);
    // The command is queued "between callbacks"; the next callback consumes it.
    rt.play(PlayRequest { clip: "click".into(), bus: "sfx".into(), ..PlayRequest::default() }).expect("play");
    let mut first = None;
    for cb in 0..4 {
        mixer.render(&mut buf);
        if let Some(i) = buf.as_chunks::<2>().0.iter().position(|f| f[0].abs() > 1e-6) {
            first = Some(cb * BLOCK + i);
            break;
        }
    }
    first.expect("click became audible")
}

fn main() {
    println!("callback = {BLOCK} frames @ {SR} Hz = {:.2} ms budget", BLOCK as f64 / SR as f64 * 1e3);
    for (n, cap) in [(64usize, 128usize), (256, 256), (1024, 1024)] {
        let (mean, p99, max) = bench(n, cap);
        let budget = BLOCK as f64 / SR as f64 * 1e3;
        println!(
            "{n:>5} spatial voices: mean {mean:.3} ms  p99 {p99:.3} ms  max {max:.3} ms  ({:.1}% of budget at mean)",
            mean / budget * 100.0
        );
    }
    let l = latency_frames();
    println!(
        "command-to-output latency: {l} frames = {:.2} ms (includes {} frames master limiter look-ahead)",
        l as f64 / SR as f64 * 1e3,
        aether_core::game_audio::dsp::LIMITER_LOOKAHEAD
    );
}
