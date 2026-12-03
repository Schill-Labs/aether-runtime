//! Intent Weave — agent-first temporal present path.
//!
//! **Not** DLSS / FSR / XeSS Frame Generation. Those estimate motion with
//! optical flow or ML between two rendered frames and typically add ~1 display
//! frame of latency.
//!
//! Intent Weave synthesizes *present* frames by warping the last **latched**
//! authoritative framebuffer with an **authored motion atlas** built from
//! sim/camera intent the agent already commanded. Sim cadence stays
//! authoritative — presents never mutate `world_hash`.
//!
//! Path is CPU-deterministic (MIT OR Apache-2.0 deps only) so verify loops stay
//! reproducible without a vendor FG black box.

use rayon::prelude::*;

/// One authored motion sample in latch UV space (0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntentSample {
    pub u: f32,
    pub v: f32,
    /// Full-interval UV delta (latch → next latch). Present uses `t * du`.
    pub du: f32,
    pub dv: f32,
}

/// Weave cadence + buffer sizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaveConfig {
    /// Authoritative render rate (Hz).
    pub latch_hz: f32,
    /// Display present rate (Hz).
    pub present_hz: f32,
    pub latch_w: u32,
    pub latch_h: u32,
    pub present_w: u32,
    pub present_h: u32,
}

impl Default for WeaveConfig {
    fn default() -> Self {
        Self {
            latch_hz: 30.0,
            present_hz: 120.0,
            latch_w: 640,
            latch_h: 360,
            present_w: 1280,
            present_h: 720,
        }
    }
}

/// Measured weave present metrics for scorecard / agent tools.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaveStats {
    pub latch_hz: f32,
    pub present_hz: f32,
    pub weave_ratio: f64,
    /// Wall time to synthesize one present (ms) — FG "add latency" proxy.
    pub add_latency_ms: f64,
    /// Sustained present throughput from one latch (FPS ceiling).
    pub present_fps: f64,
    pub intent_samples: u32,
    pub latch_pixels: u32,
    pub present_pixels: u32,
}

const ATLAS_W: usize = 40;
const ATLAS_H: usize = 23;

/// Holds last latch RGBA + baked motion atlas; emits present frames.
pub struct IntentWeaver {
    cfg: WeaveConfig,
    latch_rgba: Vec<u8>,
    present_rgba: Vec<u8>,
    intents: Vec<IntentSample>,
    /// Packed [du, dv] per atlas cell.
    atlas: Vec<(f32, f32)>,
    camera_du: f32,
    camera_dv: f32,
    phase: f32,
}

impl IntentWeaver {
    pub fn new(cfg: WeaveConfig) -> Self {
        let lw = cfg.latch_w.max(1) as usize;
        let lh = cfg.latch_h.max(1) as usize;
        let pw = cfg.present_w.max(1) as usize;
        let ph = cfg.present_h.max(1) as usize;
        Self {
            cfg: WeaveConfig {
                latch_w: lw as u32,
                latch_h: lh as u32,
                present_w: pw as u32,
                present_h: ph as u32,
                ..cfg
            },
            latch_rgba: vec![0; lw * lh * 4],
            present_rgba: vec![0; pw * ph * 4],
            intents: Vec::new(),
            atlas: vec![(0.0, 0.0); ATLAS_W * ATLAS_H],
            camera_du: 0.0,
            camera_dv: 0.0,
            phase: 0.0,
        }
    }

    pub fn config(&self) -> WeaveConfig {
        self.cfg
    }

    pub fn set_config(&mut self, cfg: WeaveConfig) {
        let lw = cfg.latch_w.max(1) as usize;
        let lh = cfg.latch_h.max(1) as usize;
        let pw = cfg.present_w.max(1) as usize;
        let ph = cfg.present_h.max(1) as usize;
        if self.latch_rgba.len() != lw * lh * 4 {
            self.latch_rgba.resize(lw * lh * 4, 0);
        }
        if self.present_rgba.len() != pw * ph * 4 {
            self.present_rgba.resize(pw * ph * 4, 0);
        }
        self.cfg = WeaveConfig {
            latch_w: lw as u32,
            latch_h: lh as u32,
            present_w: pw as u32,
            present_h: ph as u32,
            ..cfg
        };
    }

    /// Replace latch buffer (tight RGBA8).
    pub fn latch(&mut self, rgba: &[u8]) {
        let n = self.latch_rgba.len();
        let src = if rgba.len() >= n { &rgba[..n] } else { rgba };
        self.latch_rgba[..src.len()].copy_from_slice(src);
        if src.len() < n {
            for b in &mut self.latch_rgba[src.len()..] {
                *b = 0;
            }
        }
        self.phase = 0.0;
    }

    /// Synthetic neon latch for benches / stub path (no GPU required).
    pub fn latch_synthetic_neon(&mut self) {
        let w = self.cfg.latch_w as usize;
        let h = self.cfg.latch_h as usize;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let fx = x as f32 / w.max(1) as f32;
                let fy = y as f32 / h.max(1) as f32;
                self.latch_rgba[i] = ((fx * 40.0 + 20.0) as u8).saturating_add(8);
                self.latch_rgba[i + 1] = ((fy * 180.0 + 40.0) as u8).max(30);
                self.latch_rgba[i + 2] = ((1.0 - fx) * 200.0 + 30.0) as u8;
                self.latch_rgba[i + 3] = 255;
            }
        }
        self.phase = 0.0;
    }

    pub fn set_intents(&mut self, samples: &[IntentSample]) {
        self.intents.clear();
        self.intents.extend_from_slice(samples);
        self.rebuild_atlas();
    }

    pub fn set_camera_drift(&mut self, du: f32, dv: f32) {
        self.camera_du = du;
        self.camera_dv = dv;
        self.rebuild_atlas();
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Advance phase by one present tick; wraps at 1.0 (caller should re-latch).
    pub fn advance_phase(&mut self) -> f32 {
        let steps = (self.cfg.present_hz / self.cfg.latch_hz.max(1e-3)).max(1.0);
        self.phase = (self.phase + 1.0 / steps) % 1.0;
        self.phase
    }

    fn rebuild_atlas(&mut self) {
        let cam_du = self.camera_du;
        let cam_dv = self.camera_dv;
        for j in 0..ATLAS_H {
            for i in 0..ATLAS_W {
                let u = (i as f32 + 0.5) / ATLAS_W as f32;
                let v = (j as f32 + 0.5) / ATLAS_H as f32;
                self.atlas[j * ATLAS_W + i] =
                    nearest_intent(&self.intents, u, v, cam_du, cam_dv);
            }
        }
    }

    /// Warp + upsample latch → present at current phase. Returns present RGBA slice.
    pub fn present(&mut self) -> &[u8] {
        let t = self.phase;
        let lw = self.cfg.latch_w as i32;
        let lh = self.cfg.latch_h as i32;
        let pw = self.cfg.present_w as usize;
        let ph = self.cfg.present_h as usize;
        let atlas = self.atlas.as_slice();
        let latch = self.latch_rgba.as_slice();
        let row_bytes = pw * 4;

        self.present_rgba
            .par_chunks_mut(row_bytes)
            .take(ph)
            .enumerate()
            .for_each(|(py, row)| {
                let v = (py as f32 + 0.5) / ph as f32;
                let ay = ((v * ATLAS_H as f32) as usize).min(ATLAS_H - 1);
                let arow = ay * ATLAS_W;
                for px in 0..pw {
                    let u = (px as f32 + 0.5) / pw as f32;
                    let ax = ((u * ATLAS_W as f32) as usize).min(ATLAS_W - 1);
                    let (du, dv) = atlas[arow + ax];
                    let su = (u - t * du).clamp(0.0, 1.0 - 1e-5);
                    let sv = (v - t * dv).clamp(0.0, 1.0 - 1e-5);
                    let x = ((su * (lw as f32 - 1.0)).round() as i32).clamp(0, lw - 1);
                    let y = ((sv * (lh as f32 - 1.0)).round() as i32).clamp(0, lh - 1);
                    let i = ((y * lw + x) * 4) as usize;
                    let o = px * 4;
                    row[o] = latch[i];
                    row[o + 1] = latch[i + 1];
                    row[o + 2] = latch[i + 2];
                    row[o + 3] = latch[i + 3];
                }
            });
        &self.present_rgba
    }

    /// Run `present` `n` times (advancing phase), return mean add-latency ms + FPS.
    pub fn bench_presents(&mut self, n: u32) -> WeaveStats {
        let n = n.max(1);
        let _ = self.present();
        let t0 = std::time::Instant::now();
        for _ in 0..n {
            let _ = self.present();
            self.advance_phase();
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let add_latency_ms = (elapsed / f64::from(n)) * 1000.0;
        let present_fps = if elapsed > 0.0 {
            f64::from(n) / elapsed
        } else {
            0.0
        };
        WeaveStats {
            latch_hz: self.cfg.latch_hz,
            present_hz: self.cfg.present_hz,
            weave_ratio: f64::from(self.cfg.present_hz) / f64::from(self.cfg.latch_hz.max(1e-3)),
            add_latency_ms,
            present_fps,
            intent_samples: self.intents.len() as u32,
            latch_pixels: self.cfg.latch_w.saturating_mul(self.cfg.latch_h),
            present_pixels: self.cfg.present_w.saturating_mul(self.cfg.present_h),
        }
    }
}

fn nearest_intent(
    intents: &[IntentSample],
    u: f32,
    v: f32,
    cam_du: f32,
    cam_dv: f32,
) -> (f32, f32) {
    if intents.is_empty() {
        return (cam_du, cam_dv);
    }
    let mut best_d = f32::MAX;
    let mut best = (cam_du, cam_dv);
    for s in intents {
        let dx = s.u - u;
        let dy = s.v - v;
        let d = dx * dx + dy * dy;
        if d < best_d {
            best_d = d;
            let w = (1.0 - (d.sqrt() * 4.0).min(1.0)).max(0.0);
            best = (s.du * w + cam_du * (1.0 - w), s.dv * w + cam_dv * (1.0 - w));
        }
    }
    best
}

/// Demo intent field: grid of samples with slight rightward drift (camera pan).
pub fn demo_intent_grid(cols: u32, rows: u32, pan_u: f32) -> Vec<IntentSample> {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let mut out = Vec::with_capacity((cols * rows) as usize);
    for j in 0..rows {
        for i in 0..cols {
            let u = (i as f32 + 0.5) / cols as f32;
            let v = (j as f32 + 0.5) / rows as f32;
            let depth = 0.5 + (1.0 - v) * 0.5;
            out.push(IntentSample {
                u,
                v,
                du: pan_u * depth,
                dv: pan_u * 0.05 * (u - 0.5),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weave_present_changes_with_phase() {
        let mut w = IntentWeaver::new(WeaveConfig {
            latch_w: 32,
            latch_h: 18,
            present_w: 64,
            present_h: 36,
            latch_hz: 30.0,
            present_hz: 120.0,
        });
        w.latch_synthetic_neon();
        w.set_intents(&demo_intent_grid(4, 3, 0.08));
        w.set_camera_drift(0.04, 0.0);
        let a = w.present().to_vec();
        w.phase = 0.5;
        let b = w.present().to_vec();
        assert_eq!(a.len(), 64 * 36 * 4);
        assert_ne!(a, b, "phase warp should move pixels");
    }

    #[test]
    fn bench_720p_meets_cpu_synthesis_budget() {
        let mut w = IntentWeaver::new(WeaveConfig::default());
        w.latch_synthetic_neon();
        w.set_intents(&demo_intent_grid(16, 9, 0.06));
        w.set_camera_drift(0.03, 0.0);
        let s = w.bench_presents(8);
        assert_eq!(s.present_pixels, 1280 * 720);
        assert_eq!(s.intent_samples, 16 * 9);
        assert!(s.add_latency_ms.is_finite() && s.present_fps.is_finite());
        // Check synthesis throughput in release builds.
        // Canonical numbers: `cargo bench -p aether-render --bench intent_weave`.
        #[cfg(not(debug_assertions))]
        assert!(
            s.add_latency_ms <= 16.0,
            "CPU synthesis took {:.3} ms (16 ms budget)",
            s.add_latency_ms
        );
        #[cfg(not(debug_assertions))]
        assert!(
            s.present_fps >= 120.0,
            "CPU synthesis throughput {:.1} fps (120 fps target)",
            s.present_fps
        );
    }
}
