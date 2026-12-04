//! Reproducible P17 benchmark: `AudioEngine` / `AudioOutputDevice::open_headless` synth + mix
//! latency (`audio_mix_us`) and `HotReloadManager` live temp-dir WGSL/asset hot-reload latency
//! (`hot_reload_ms < 1000.0`, JSON stdout).

use aether_core::audio::{synth_sfx, AudioEngine, AudioSource, SfxPreset};
use aether_core::audio_device::{AudioDeviceConfig, AudioOutputDevice};
use aether_host::hot_reload::HotReloadManager;
use aether_host::UnifiedBridge;
use aether_render::Renderer;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base
            .join("bench_scratch")
            .join(format!("audio_hot_reload_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create audio_hot_reload scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn main() {
    // 1. Measure AudioEngine + AudioOutputDevice::open_headless synth & 3D spatial mix latency
    let engine = Arc::new(Mutex::new(AudioEngine::new(48_000)));
    {
        let mut eng = engine.lock().unwrap();
        for (idx, (preset, pos)) in [
            (SfxPreset::Impact, [-2.0, 0.0, 1.0]),
            (SfxPreset::Chime, [1.5, 0.5, -2.0]),
            (SfxPreset::Footstep, [0.0, 0.0, 3.0]),
            (SfxPreset::Whoosh, [3.0, 1.0, 0.0]),
        ]
        .into_iter()
        .enumerate()
        {
            let mut src = AudioSource::new(idx as u32 + 1, pos, synth_sfx(preset, 48_000), 48_000);
            src.looping = true;
            eng.add_source(src);
        }
    }

    let engine_cb = Arc::clone(&engine);
    let mut device = AudioOutputDevice::open_headless(
        AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: true,
        },
        move |out, sr, _ch| {
            if let Ok(mut eng) = engine_cb.lock() {
                eng.sample_rate = sr.max(8_000);
                eng.mix_stereo_into(out);
            } else {
                out.fill(0.0);
            }
        },
    );

    // Warmup buffers
    for _ in 0..8 {
        let _ = device.render_headless_frames(480);
    }
    let mix_iters = 200usize;
    let t_mix = Instant::now();
    let mut energy = 0.0f64;
    for _ in 0..mix_iters {
        let buf = device.render_headless_frames(480);
        energy += buf.iter().map(|&s| f64::from(s.abs())).sum::<f64>();
    }
    let audio_mix_us = (t_mix.elapsed().as_secs_f64() * 1_000_000.0) / mix_iters as f64;
    device.stop();

    // 2. Measure live temp-dir HotReloadManager WGSL reload latency
    let scratch = ScratchDir::new();
    let wgsl_path = scratch.0.join("bench_tint.wgsl");
    fs::write(
        &wgsl_path,
        "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.5, 0.2, 1.0); }\n",
    )
    .expect("write initial wgsl");

    let mut mgr = HotReloadManager::with_debounce(Duration::from_millis(20));
    mgr.watch(&scratch.0).expect("watch scratch dir");

    let mut bridge = UnifiedBridge::new(Default::default());
    let mut renderer = Renderer::stub(64, 64);
    let mut imported_scene = None;
    let mut imported_audio = HashMap::new();
    let mut audio_engine = AudioEngine::new(48_000);

    // Drain initial directory setup event
    std::thread::sleep(Duration::from_millis(40));
    mgr.poll_events(
        &mut bridge,
        &mut renderer,
        &mut imported_scene,
        &mut imported_audio,
        &mut audio_engine,
    );

    let reload_trials = 3usize;
    let mut reload_latencies_ms = Vec::with_capacity(reload_trials);
    for trial in 0..reload_trials {
        let before = mgr.shader_reload_count;
        let t_reload = Instant::now();
        fs::write(
            &wgsl_path,
            format!(
                "@fragment fn fs_main() -> @location(0) vec4<f32> {{ return vec4<f32>(0.{}, 0.8, 0.3, 1.0); }}\n",
                trial + 1
            ),
        )
        .expect("update wgsl");

        while t_reload.elapsed() < Duration::from_millis(950) {
            mgr.poll_events(
                &mut bridge,
                &mut renderer,
                &mut imported_scene,
                &mut imported_audio,
                &mut audio_engine,
            );
            if mgr.shader_reload_count > before {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(
            mgr.shader_reload_count > before,
            "hot reload did not trigger within 950ms (last_error={:?})",
            mgr.last_error
        );
        reload_latencies_ms.push(t_reload.elapsed().as_secs_f64() * 1000.0);
    }

    let hot_reload_ms =
        reload_latencies_ms.iter().sum::<f64>() / reload_latencies_ms.len() as f64;
    let pass = energy > 0.0 && audio_mix_us < 10_000.0 && hot_reload_ms < 1000.0;

    println!(
        "{{\"bench\":\"audio_hot_reload\",\"mix_buffers\":{},\"audio_mix_us\":{:.3},\"hot_reload_trials\":{},\"hot_reload_ms\":{:.3},\"shader_reloads\":{},\"pass\":{}}}",
        mix_iters,
        audio_mix_us,
        reload_trials,
        hot_reload_ms,
        mgr.shader_reload_count,
        pass
    );

    if !pass {
        std::process::exit(1);
    }
}
