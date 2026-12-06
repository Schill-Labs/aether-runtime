use crate::{Error, Tick, TICKS_PER_SECOND};
use aether_diag::codes::SQ_CURVE;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Interpolation {
    Constant,
    #[default]
    Linear,
    Cubic,
    WeightedBezier,
}

/// A scalar derivative in value units per second and a normalized handle length.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tangent {
    pub slope: f64,
    /// Horizontal handle length as a fraction of the segment, for weighted Bézier.
    pub weight: f64,
}

impl Default for Tangent {
    fn default() -> Self {
        Self {
            slope: 0.0,
            weight: 1.0 / 3.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveKey {
    pub tick: Tick,
    pub value: f64,
    /// Interpolation from this key to the next.
    #[serde(default)]
    pub interpolation: Interpolation,
    #[serde(default)]
    pub incoming: Tangent,
    #[serde(default)]
    pub outgoing: Tangent,
}

impl CurveKey {
    pub fn linear(tick: Tick, value: f64) -> Self {
        Self {
            tick,
            value,
            interpolation: Interpolation::Linear,
            incoming: Tangent::default(),
            outgoing: Tangent::default(),
        }
    }
}

/// A validated scalar channel. Keys are strictly increasing and endpoint values hold.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Curve {
    keys: Vec<CurveKey>,
}

impl Curve {
    pub fn new(keys: Vec<CurveKey>) -> Result<Self, Error> {
        if keys.is_empty() {
            return Err(Error::new(&SQ_CURVE, "A curve needs at least one key"));
        }
        for (index, key) in keys.iter().enumerate() {
            let valid_tangents = [key.incoming, key.outgoing]
                .iter()
                .all(|tangent| tangent.slope.is_finite() && (0.0..=1.0).contains(&tangent.weight));
            if !key.value.is_finite() || !valid_tangents {
                return Err(Error::new(
                    &SQ_CURVE,
                    format!("Key {index} needs a finite value and slope and a weight in [0, 1]"),
                ));
            }
        }
        for (index, pair) in keys.windows(2).enumerate() {
            let (left, right) = (pair[0], pair[1]);
            if left.tick >= right.tick {
                return Err(Error::new(
                    &SQ_CURVE,
                    format!("Key {} must follow key {index} in time", index + 1),
                ));
            }
            if let Some((weights, controls)) = controls(left, right) {
                if weights[0] + weights[1] > 1.0 || !controls.iter().all(|y| y.is_finite()) {
                    return Err(Error::new(
                        &SQ_CURVE,
                        format!("Segment {index} has crossing time handles or non-finite controls"),
                    ));
                }
            }
        }
        Ok(Self { keys })
    }

    pub fn keys(&self) -> &[CurveKey] {
        &self.keys
    }

    pub fn sample(&self, tick: Tick) -> f64 {
        let index = self.keys.partition_point(|key| key.tick <= tick);
        let left = self.keys[index.saturating_sub(1)];
        let Some(&right) = self.keys.get(index) else {
            return left.value;
        };
        if tick <= left.tick || left.interpolation == Interpolation::Constant {
            return left.value;
        }
        let fraction = fraction(left.tick, right.tick, tick);
        let Some((weights, values)) = controls(left, right) else {
            return lerp(left.value, right.value, fraction);
        };
        let parameter = if left.interpolation == Interpolation::WeightedBezier {
            // The authored time controls are monotone by construction.
            let first = weights[0];
            let second = (1.0 - weights[1]).max(first);
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..52 {
                let mid = (low + high) * 0.5;
                let rest = 1.0 - mid;
                let time = mid * (mid * mid + 3.0 * rest * (rest * first + mid * second));
                if time < fraction {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            (low + high) * 0.5
        } else {
            fraction
        };
        bezier(values, parameter)
    }
}

impl<'de> Deserialize<'de> for Curve {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Vec::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

pub(crate) fn fraction(start: Tick, end: Tick, tick: Tick) -> f64 {
    distance(start, tick) / distance(start, end)
}

fn distance(start: Tick, end: Tick) -> f64 {
    (i128::from(end) - i128::from(start)) as f64
}

fn controls(left: CurveKey, right: CurveKey) -> Option<([f64; 2], [f64; 4])> {
    let weights = match left.interpolation {
        Interpolation::Constant | Interpolation::Linear => return None,
        Interpolation::Cubic => [1.0 / 3.0; 2],
        Interpolation::WeightedBezier => [left.outgoing.weight, right.incoming.weight],
    };
    let seconds = distance(left.tick, right.tick) / TICKS_PER_SECOND as f64;
    Some((
        weights,
        [
            left.value,
            left.value + left.outgoing.slope * (seconds * weights[0]),
            right.value - right.incoming.slope * (seconds * weights[1]),
            right.value,
        ],
    ))
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    if a.is_sign_negative() == b.is_sign_negative() {
        (a + (b - a) * t).clamp(a.min(b), a.max(b))
    } else {
        a * (1.0 - t) + b * t
    }
}

fn bezier([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let ab = lerp(a, b, t);
    let bc = lerp(b, c, t);
    let cd = lerp(c, d, t);
    lerp(lerp(ab, bc, t), lerp(bc, cd, t), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_all_curve_modes_and_holds_endpoints() {
        let end = TICKS_PER_SECOND;
        let mut left = CurveKey::linear(0, 2.0);
        let right = CurveKey::linear(end, 10.0);
        for (mode, midpoint, quarter) in [
            (Interpolation::Constant, 2.0, 2.0),
            (Interpolation::Linear, 6.0, 4.0),
            (Interpolation::Cubic, 6.0, 3.25),
            // x(u)=u³, so at x=1/8, u=1/2 and y=6.
            (Interpolation::WeightedBezier, weighted(0.5), weighted(0.25)),
        ] {
            left.interpolation = mode;
            let mut right = right;
            if mode == Interpolation::WeightedBezier {
                left.outgoing.weight = 0.0;
                right.incoming.weight = 1.0;
            }
            let curve = Curve::new(vec![left, right]).unwrap();
            assert_eq!(curve.sample(-1), 2.0);
            assert_eq!(curve.sample(end), 10.0);
            assert_eq!(curve.sample(end + 1), 10.0);
            assert!((curve.sample(end / 2) - midpoint).abs() < 1e-12);
            assert!((curve.sample(end / 4) - quarter).abs() < 1e-12);
            if mode == Interpolation::WeightedBezier {
                assert!((curve.sample(end / 8) - 6.0).abs() < 1e-12);
            }
        }
    }

    fn weighted(time: f64) -> f64 {
        let u = time.cbrt();
        2.0 + 8.0 * (3.0 * u * u - 2.0 * time)
    }

    #[test]
    fn validates_keys_and_uses_slopes_in_seconds() {
        let mut left = CurveKey::linear(0, 0.0);
        let right = CurveKey::linear(2 * TICKS_PER_SECOND, 0.0);
        left.interpolation = Interpolation::Cubic;
        left.outgoing.slope = 4.0;
        let curve = Curve::new(vec![left, right]).unwrap();
        assert_eq!(curve.sample(TICKS_PER_SECOND), 1.0);
        assert_eq!(
            Curve::new(vec![]).unwrap_err().diagnostic().code,
            SQ_CURVE.code
        );
        assert!(Curve::new(vec![left, left]).is_err());
        assert!(Curve::new(vec![right, left]).is_err());
        left.outgoing.slope = f64::MAX;
        assert!(Curve::new(vec![left, CurveKey::linear(i64::MAX, 0.0)]).is_err());
        left.interpolation = Interpolation::WeightedBezier;
        left.outgoing.weight = 1.0;
        assert!(Curve::new(vec![left, right]).is_err());
        assert!(Curve::new(vec![CurveKey::linear(0, f64::NAN)]).is_err());
        assert!(serde_json::from_str::<Curve>("[]").is_err());
    }

    #[test]
    fn linear_handles_extreme_values_and_ticks() {
        let curve = Curve::new(vec![
            CurveKey::linear(i64::MIN, -f64::MAX),
            CurveKey::linear(i64::MAX, f64::MAX),
        ])
        .unwrap();
        assert_eq!(curve.sample(0), 0.0);
        assert!(curve.sample(i64::MAX / 2).is_finite());
    }
}
