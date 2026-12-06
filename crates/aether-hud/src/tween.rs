//! Deterministic UI animation tweens and easing curves (fixed-dt, zero wall-clock).

use std::collections::BTreeMap;
use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

use crate::types::Color;

/// Easing curve function mapping normalized progress `t in [0, 1]` to eased value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "curve", rename_all = "snake_case")]
pub enum Easing {
    /// Constant velocity `t`.
    #[default]
    Linear,
    /// Quadratic ease-in (`t^2`).
    QuadIn,
    /// Quadratic ease-out.
    QuadOut,
    /// Quadratic ease-in-out.
    QuadInOut,
    /// Cubic ease-in (`t^3`).
    CubicIn,
    /// Cubic ease-out (standard AAA UI snap).
    CubicOut,
    /// Cubic ease-in-out.
    CubicInOut,
    /// Quartic ease-in.
    QuartIn,
    /// Quartic ease-out.
    QuartOut,
    /// Quartic ease-in-out.
    QuartInOut,
    /// Sinusoidal ease-in.
    SineIn,
    /// Sinusoidal ease-out.
    SineOut,
    /// Sinusoidal ease-in-out.
    SineInOut,
    /// Exponential ease-in.
    ExpoIn,
    /// Exponential ease-out (snappy HUD punch-in).
    ExpoOut,
    /// Overshooting ease-in.
    BackIn,
    /// Overshooting ease-out (damage number pop / toast bounce).
    BackOut,
    /// Damped elastic spring ease-out.
    ElasticOut,
    /// Bouncing settle ease-out.
    BounceOut,
    /// Stepped quantization (`count >= 1`).
    Steps {
        /// Number of discrete steps.
        count: u32,
    },
    /// CSS-style cubic Bezier `(x1, y1, x2, y2)` solved deterministically with Newton-Raphson.
    CubicBezier {
        /// Control points `[x1, y1, x2, y2]` with `x1, x2 in [0, 1]`.
        points: [f32; 4],
    },
}

impl Easing {
    /// Evaluate easing curve at normalized `t` (clamped to `[0, 1]`).
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::QuadIn => t * t,
            Self::QuadOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::QuadInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) * 0.5
                }
            }
            Self::CubicIn => t * t * t,
            Self::CubicOut => 1.0 - (1.0 - t).powi(3),
            Self::CubicInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            Self::QuartIn => t.powi(4),
            Self::QuartOut => 1.0 - (1.0 - t).powi(4),
            Self::QuartInOut => {
                if t < 0.5 {
                    8.0 * t.powi(4)
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(4) * 0.5
                }
            }
            Self::SineIn => 1.0 - (t * PI * 0.5).cos(),
            Self::SineOut => (t * PI * 0.5).sin(),
            Self::SineInOut => -((PI * t).cos() - 1.0) * 0.5,
            Self::ExpoIn => {
                if t <= 0.0 {
                    0.0
                } else {
                    2.0_f32.powf(10.0 * t - 10.0)
                }
            }
            Self::ExpoOut => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f32.powf(-10.0 * t)
                }
            }
            Self::BackIn => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                C3 * t * t * t - C1 * t * t
            }
            Self::BackOut => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                let u = t - 1.0;
                1.0 + C3 * u * u * u + C1 * u * u
            }
            Self::ElasticOut => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else {
                    const C4: f32 = (2.0 * PI) / 3.0;
                    2.0_f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * C4).sin() + 1.0
                }
            }
            Self::BounceOut => bounce_out(t),
            Self::Steps { count } => {
                let n = count.max(1) as f32;
                (t * n).floor().min(n) / n
            }
            Self::CubicBezier { points } => sample_cubic_bezier(points, t),
        }
    }
}

fn bounce_out(mut t: f32) -> f32 {
    const N1: f32 = 7.5625;
    const D1: f32 = 2.75;
    if t < 1.0 / D1 {
        N1 * t * t
    } else if t < 2.0 / D1 {
        t -= 1.5 / D1;
        N1 * t * t + 0.75
    } else if t < 2.5 / D1 {
        t -= 2.25 / D1;
        N1 * t * t + 0.9375
    } else {
        t -= 2.625 / D1;
        N1 * t * t + 0.984375
    }
}

fn sample_cubic_bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    // Solve B_x(u) = x via bounded Newton-Raphson + bisection fallback.
    let bx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    };
    let dbx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2)
    };
    let by = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    };

    let mut u = x;
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..8 {
        let err = bx(u) - x;
        if err.abs() < 1e-5 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let d = dbx(u);
        if d.abs() > 1e-5 {
            let next = u - err / d;
            if next > lo && next < hi {
                u = next;
                continue;
            }
        }
        u = 0.5 * (lo + hi);
    }
    by(u)
}

/// Property animated on a widget by [`TweenTrack`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TweenProperty {
    /// Widget opacity multiplier.
    Opacity,
    /// Visual X offset in logical pixels.
    OffsetX,
    /// Visual Y offset in logical pixels.
    OffsetY,
    /// Uniform visual scale around widget center.
    Scale,
    /// Rotation in radians (for icons/reticles).
    RotationRad,
    /// Progress bar / radial fill ratio modulation.
    FillRatio,
}

/// Repeat behavior when a tween reaches `duration_s`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    /// Play once and hold `to`.
    #[default]
    Once,
    /// Restart from `from` indefinitely.
    Loop,
    /// Alternate `from -> to -> from` (ideal for low-health pulse alerts).
    PingPong,
}

/// One active scalar tween targeting `(widget_id, property)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TweenTrack {
    /// Target widget id.
    pub widget_id: String,
    /// Animated property.
    pub property: TweenProperty,
    /// Starting value.
    pub from: f32,
    /// Ending value.
    pub to: f32,
    /// Delay before starting in seconds.
    #[serde(default)]
    pub delay_s: f32,
    /// Duration of one cycle in seconds (must be > 0 for smooth interpolation).
    pub duration_s: f32,
    /// Easing curve.
    #[serde(default)]
    pub easing: Easing,
    /// Repeat policy.
    #[serde(default)]
    pub loop_mode: LoopMode,
    /// Elapsed time in seconds (advanced deterministically by `step`).
    #[serde(default)]
    pub elapsed_s: f32,
}

impl TweenTrack {
    /// Create a new one-shot tween starting at `elapsed_s = 0`.
    pub fn new(
        widget_id: impl Into<String>,
        property: TweenProperty,
        from: f32,
        to: f32,
        duration_s: f32,
        easing: Easing,
    ) -> Self {
        Self {
            widget_id: widget_id.into(),
            property,
            from,
            to,
            delay_s: 0.0,
            duration_s: duration_s.max(0.0),
            easing,
            loop_mode: LoopMode::Once,
            elapsed_s: 0.0,
        }
    }

    /// Evaluate current scalar value at `self.elapsed_s`.
    pub fn current_value(&self) -> f32 {
        let active_t = self.elapsed_s - self.delay_s.max(0.0);
        if active_t <= 0.0 {
            return self.from;
        }
        if self.duration_s <= 1e-6 {
            return self.to;
        }
        let raw_cycles = active_t / self.duration_s;
        let norm = match self.loop_mode {
            LoopMode::Once => raw_cycles.clamp(0.0, 1.0),
            LoopMode::Loop => raw_cycles.fract(),
            LoopMode::PingPong => {
                let cycle = raw_cycles.floor() as i64;
                let frac = raw_cycles.fract();
                if cycle % 2 == 0 {
                    frac
                } else {
                    1.0 - frac
                }
            }
        };
        let eased = self.easing.sample(norm);
        self.from + (self.to - self.from) * eased
    }

    /// True if this is a `Once` tween that has reached or passed `delay_s + duration_s`.
    pub fn is_finished(&self) -> bool {
        self.loop_mode == LoopMode::Once
            && self.elapsed_s >= self.delay_s.max(0.0) + self.duration_s.max(0.0)
    }
}

/// Optional color tint tween for smooth state-transition color fades.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorTween {
    /// Target widget id.
    pub widget_id: String,
    /// Starting color.
    pub from: Color,
    /// Ending color.
    pub to: Color,
    /// Duration in seconds.
    pub duration_s: f32,
    /// Easing curve.
    #[serde(default)]
    pub easing: Easing,
    /// Elapsed time in seconds.
    #[serde(default)]
    pub elapsed_s: f32,
}

impl ColorTween {
    /// Sample current interpolated color.
    pub fn current_color(&self) -> Color {
        if self.duration_s <= 1e-6 {
            return self.to;
        }
        let t = (self.elapsed_s / self.duration_s).clamp(0.0, 1.0);
        self.from.lerp(self.to, self.easing.sample(t))
    }

    /// True when finished.
    pub fn is_finished(&self) -> bool {
        self.elapsed_s >= self.duration_s.max(0.0)
    }
}

/// Deterministic container of active scalar and color tweens.
#[derive(Clone, Debug, Default)]
pub struct TweenEngine {
    tracks: BTreeMap<(String, TweenProperty), TweenTrack>,
    color_tweens: BTreeMap<String, ColorTween>,
}

impl TweenEngine {
    /// Create an empty tween engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start or replace a scalar tween for `(track.widget_id, track.property)`.
    pub fn play(&mut self, track: TweenTrack) {
        let key = (track.widget_id.clone(), track.property);
        self.tracks.insert(key, track);
    }

    /// Start or replace a color transition tween for `widget_id`.
    pub fn play_color(&mut self, tween: ColorTween) {
        self.color_tweens.insert(tween.widget_id.clone(), tween);
    }

    /// Stop a specific scalar tween.
    pub fn stop(&mut self, widget_id: &str, property: TweenProperty) {
        self.tracks.remove(&(widget_id.to_string(), property));
    }

    /// Stop all tweens on `widget_id`.
    pub fn stop_all_for(&mut self, widget_id: &str) {
        self.tracks.retain(|(id, _), _| id != widget_id);
        self.color_tweens.remove(widget_id);
    }

    /// Advance all active tweens by `dt_s` (clamped non-negative). Returns number of completed tracks.
    pub fn step(&mut self, dt_s: f32) -> usize {
        let dt = if dt_s.is_finite() { dt_s.max(0.0) } else { 0.0 };
        let mut completed = 0;
        for track in self.tracks.values_mut() {
            let was_done = track.is_finished();
            track.elapsed_s += dt;
            if !was_done && track.is_finished() {
                completed += 1;
            }
        }
        for ct in self.color_tweens.values_mut() {
            let was_done = ct.is_finished();
            ct.elapsed_s += dt;
            if !was_done && ct.is_finished() {
                completed += 1;
            }
        }
        completed
    }

    /// Query current animated scalar value if a track exists.
    pub fn get(&self, widget_id: &str, property: TweenProperty) -> Option<f32> {
        self.tracks
            .get(&(widget_id.to_string(), property))
            .map(TweenTrack::current_value)
    }

    /// Query current animated color override if a color tween exists.
    pub fn get_color(&self, widget_id: &str) -> Option<Color> {
        self.color_tweens
            .get(widget_id)
            .map(ColorTween::current_color)
    }

    /// Remove finished `Once` tracks (useful after state transitions settle).
    pub fn prune_finished(&mut self) {
        self.tracks.retain(|_, t| !t.is_finished());
        self.color_tweens.retain(|_, c| !c.is_finished());
    }

    /// Number of active scalar tracks.
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }
}
