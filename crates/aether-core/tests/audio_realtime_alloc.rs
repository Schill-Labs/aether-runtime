//! Proves the audio callback (`AudioMixer::render`) is allocation-free: a counting global allocator
//! tallies every `alloc`/`dealloc`/`realloc` made by the rendering thread while the mixer runs a busy
//! scene (spatial voices, bindings, music, a procedural graph, a stream, live commands).
//!
//! Counting is per thread, so other tests running in parallel cannot disturb the numbers.

use aether_core::game_audio::bus::{BusGraphDesc, EffectDesc};
use aether_core::game_audio::clip::{ClipData, StreamHandle};
use aether_core::game_audio::dsp::{CompressorParams, DelayParams, EqParams, LimiterParams};
use aether_core::game_audio::mixer::Quantize;
use aether_core::game_audio::modulation::{BindingDesc, TargetDesc};
use aether_core::game_audio::spatial::AttenuationProfile;
use aether_core::game_audio::{GameAudioRuntime, PlayRequest, StemSpec};
use aether_core::metasounds::MetaSoundGraph;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

struct CountingAlloc;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static DEALLOCS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

#[inline]
fn counting() -> bool {
    COUNTING.try_with(Cell::get).unwrap_or(false)
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if counting() {
            DEALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.dealloc(p, l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

fn sine(f: f32, sr: u32, n: usize) -> Vec<f32> {
    (0..n).map(|i| (std::f32::consts::TAU * f * i as f32 / sr as f32).sin() * 0.4).collect()
}

fn busy_runtime() -> GameAudioRuntime {
    let sr = 48_000;
    let mut rt = GameAudioRuntime::new(sr);
    rt.register_clip(ClipData::from_mono("tone", sine(300.0, sr, sr as usize), sr));
    rt.register_clip(ClipData::from_mono("pad_a", sine(110.0, sr, sr as usize * 2), sr));
    rt.register_clip(ClipData::from_mono("pad_b", sine(165.0, sr, sr as usize * 2), sr));

    // effect-heavy bus graph: EQ + compressor with sidechain + delay + limiter
    let mut g = BusGraphDesc::default_game_graph();
    g.buses[3].effects.push(EffectDesc::Eq(EqParams::default()));
    g.buses[3].effects.push(EffectDesc::Compressor { params: CompressorParams::default(), sidechain: Some("voice".into()) });
    g.buses[4].effects.push(EffectDesc::Delay(DelayParams::default()));
    g.buses[6].effects.push(EffectDesc::Limiter(LimiterParams::default()));
    rt.set_bus_graph(g).unwrap();

    rt.set_param("intensity", 0.0).unwrap();
    rt.add_binding(BindingDesc {
        param: "intensity".into(),
        target: TargetDesc::BusGainDb { bus: "music".into() },
        curve: vec![(0.0, -12.0), (1.0, 0.0)],
        smoothing_s: 0.1,
    })
    .unwrap();

    rt.clock_start(120.0, 4);
    rt.define_music_state(
        0,
        &[StemSpec { clip: "pad_a".into(), bus: "music".into(), gain_db: 0.0, min_intensity: 0.0, fade_width: 0.2 }],
    )
    .unwrap();
    rt.define_music_state(
        1,
        &[StemSpec { clip: "pad_b".into(), bus: "music".into(), gain_db: 0.0, min_intensity: 0.0, fade_width: 0.2 }],
    )
    .unwrap();
    rt.music_transition(0, Quantize::Immediate, 0.1);

    for i in 0..64 {
        rt.play(PlayRequest {
            clip: "tone".into(),
            bus: "world".into(),
            looping: true,
            spatial: true,
            position: [(i % 8) as f32 * 3.0 - 10.0, 0.0, -(i / 8) as f32 * 2.0 - 4.0],
            velocity: [1.0, 0.0, 0.0],
            profile: AttenuationProfile::new(1.0, 80.0),
            ..PlayRequest::default()
        })
        .unwrap();
    }
    // procedural voice
    let graph: MetaSoundGraph = MetaSoundGraph::preset_ambient_cavern_pad();
    rt.play_metasound(&graph, PlayRequest { clip: String::new(), bus: "sfx".into(), looping: true, ..PlayRequest::default() })
        .unwrap();
    // live stream voice
    let (mut w, h) = StreamHandle::live(48_000, 1, 1.0);
    let id = rt.start_stream_voice(h, [2.0, 0.0, -2.0]).unwrap();
    let _ = id;
    w.write(&sine(220.0, 48_000, 40_000));
    std::mem::forget(w);
    rt
}

#[test]
fn audio_callback_never_allocates_or_frees() {
    let mut rt = busy_runtime();
    rt.listener.position = [0.0, 1.7, 0.0];
    rt.tick(0.016);
    let mut mixer = rt.take_mixer().expect("local mixer");
    let mut buf = vec![0.0f32; 480 * 2];

    // warm-up: the first callbacks consume the setup commands (they may touch cold pages, but the
    // steady state below must be strictly allocation-free)
    for _ in 0..40 {
        mixer.render(&mut buf);
    }
    assert!(buf.iter().any(|s| s.abs() > 1e-4), "the scene is audible");

    // Phase 1: steady state.
    ALLOCS.store(0, Ordering::SeqCst);
    DEALLOCS.store(0, Ordering::SeqCst);
    COUNTING.with(|c| c.set(true));
    for _ in 0..400 {
        mixer.render(&mut buf);
    }
    COUNTING.with(|c| c.set(false));
    let (a, d) = (ALLOCS.load(Ordering::SeqCst), DEALLOCS.load(Ordering::SeqCst));
    assert_eq!((a, d), (0, 0), "steady-state rendering allocated {a} / freed {d}");

    // Phase 2: live control traffic - listener moves, voice updates, parameter / effect changes,
    // new voices, stops, music transitions - queued on the game thread, consumed in the callback.
    for step in 0..50 {
        rt.listener.position = [step as f32 * 0.1, 1.7, 0.0];
        rt.set_param("intensity", (step % 10) as f32 / 10.0).unwrap();
        rt.set_effect_param("sfx", 0, 6, (step % 6) as f32).unwrap();
        rt.set_bus_gain_db(aether_core::game_audio::AudioBusId::Ui, -3.0 - (step % 3) as f32);
        rt.tick(0.016);
        let id = rt
            .play(PlayRequest { clip: "tone".into(), bus: "sfx".into(), spatial: true, position: [1.0, 0.0, -3.0], ..PlayRequest::default() })
            .unwrap();
        rt.update_voice(id, [step as f32, 0.0, -3.0], [2.0, 0.0, 0.0]);
        if step % 7 == 0 {
            rt.music_transition((step / 7 % 2) as u16, Quantize::NextBeat, 0.2);
        }
        // every queued message is consumed by the counted renders below
        COUNTING.with(|c| c.set(true));
        for _ in 0..4 {
            mixer.render(&mut buf);
        }
        COUNTING.with(|c| c.set(false));
        // game thread drops what the audio thread retired
        rt.tick(0.0);
    }
    let (a, d) = (ALLOCS.load(Ordering::SeqCst), DEALLOCS.load(Ordering::SeqCst));
    assert_eq!((a, d), (0, 0), "rendering with live commands allocated {a} / freed {d}");
    assert!(buf.iter().all(|s| s.is_finite()));
}
