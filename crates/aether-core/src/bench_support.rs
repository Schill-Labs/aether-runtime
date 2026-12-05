//! Shared benchmark honesty helpers: reference provenance, labelled comparisons,
//! GPU contention guard and frame-time statistics.
//!
//! Rules enforced here (and by unit tests):
//! - A reference number comes from a data file (`bench/reference/*.json`) with
//!   `value`, `unit` and a `source` of `"measured"` (machine, date, command, engine
//!   version all required) or `"estimate"` (reasoning required).
//! - Every comparison is labelled `measured-vs-measured` or `measured-vs-estimate`.
//!   A comparison against an estimate never prints "win", "faster than" or a
//!   percentage advantage without the word "estimate" next to it.
//! - A GPU benchmark samples GPU utilisation first; above
//!   [`CONTENTION_THRESHOLD_PERCENT`] the result is `contended: true` and must not be
//!   written to evidence as passing.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// GPU utilisation (percent) above which a benchmark run is flagged `contended`.
pub const CONTENTION_THRESHOLD_PERCENT: f64 = 10.0;

// ---------------------------------------------------------------------------
// Reference provenance
// ---------------------------------------------------------------------------

/// Where a reference number came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Provenance {
    /// Measured by running the competitor; all four fields are mandatory.
    Measured {
        machine: String,
        date: String,
        command: String,
        engine_version: String,
    },
    /// Not measured: a literature figure, a recollection or a guess.
    Estimate { reasoning: String },
}

/// One reference datum (a competitor or historical figure).
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub id: String,
    pub value: f64,
    pub unit: String,
    pub provenance: Provenance,
}

impl Reference {
    pub fn is_measured(&self) -> bool {
        matches!(self.provenance, Provenance::Measured { .. })
    }

    pub fn to_json(&self) -> Value {
        match &self.provenance {
            Provenance::Measured {
                machine,
                date,
                command,
                engine_version,
            } => json!({
                "id": self.id, "value": self.value, "unit": self.unit,
                "source": "measured", "machine": machine, "date": date,
                "command": command, "engine_version": engine_version,
            }),
            Provenance::Estimate { reasoning } => json!({
                "id": self.id, "value": self.value, "unit": self.unit,
                "source": "estimate", "reasoning": reasoning,
            }),
        }
    }
}

/// A parsed reference file.
#[derive(Clone, Debug, Default)]
pub struct ReferenceSet {
    entries: BTreeMap<String, Reference>,
}

fn req_str(obj: &Value, key: &str, id: &str) -> Result<String, String> {
    match obj.get(key).and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => Ok(s.to_string()),
        _ => Err(format!("reference '{id}': missing or empty '{key}'")),
    }
}

impl ReferenceSet {
    /// Parse a reference file. Rejects entries without full provenance.
    pub fn parse(text: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(text).map_err(|e| format!("reference json: {e}"))?;
        let refs = root
            .get("references")
            .and_then(Value::as_object)
            .ok_or_else(|| "reference file needs a 'references' object".to_string())?;
        let mut entries = BTreeMap::new();
        for (id, obj) in refs {
            let value = obj
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("reference '{id}': missing numeric 'value'"))?;
            let unit = req_str(obj, "unit", id)?;
            let provenance = match obj.get("source").and_then(Value::as_str) {
                Some("measured") => Provenance::Measured {
                    machine: req_str(obj, "machine", id)?,
                    date: req_str(obj, "date", id)?,
                    command: req_str(obj, "command", id)?,
                    engine_version: req_str(obj, "engine_version", id)?,
                },
                Some("estimate") => Provenance::Estimate {
                    reasoning: req_str(obj, "reasoning", id)?,
                },
                _ => {
                    return Err(format!(
                        "reference '{id}': 'source' must be \"measured\" or \"estimate\""
                    ))
                }
            };
            entries.insert(
                id.clone(),
                Reference {
                    id: id.clone(),
                    value,
                    unit,
                    provenance,
                },
            );
        }
        Ok(Self { entries })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read reference file {}: {e}", path.display()))?;
        Self::parse(&text)
    }

    /// Load `bench/reference/<name>` relative to the workspace root, found by walking up
    /// from `start` (pass `env!("CARGO_MANIFEST_DIR")`).
    pub fn load_workspace(start: &str, name: &str) -> Result<Self, String> {
        let mut dir: Option<PathBuf> = Some(PathBuf::from(start));
        while let Some(d) = dir {
            let candidate = d.join("bench").join("reference").join(name);
            if candidate.is_file() {
                return Self::load(&candidate);
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Err(format!("bench/reference/{name} not found above {start}"))
    }

    pub fn get(&self, id: &str) -> Result<&Reference, String> {
        self.entries
            .get(id)
            .ok_or_else(|| format!("reference '{id}' not in reference file"))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Labelled comparisons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    LowerIsBetter,
    HigherIsBetter,
}

/// One measured number set against one reference number.
#[derive(Clone, Debug)]
pub struct Comparison {
    pub subject: String,
    pub ours: f64,
    pub reference: Reference,
    pub direction: Direction,
    /// `Some(true)` only when the reference was measured on the machine running now.
    pub same_machine: Option<bool>,
}

impl Comparison {
    /// `current_machine` is the label of the machine running the benchmark (for example
    /// from the `AETHER_BENCH_MACHINE` environment variable), if known.
    pub fn new(
        subject: &str,
        ours: f64,
        reference: &Reference,
        direction: Direction,
        current_machine: Option<&str>,
    ) -> Self {
        let same_machine = match &reference.provenance {
            Provenance::Measured { machine, .. } => current_machine.map(|m| m == machine),
            Provenance::Estimate { .. } => None,
        };
        Self {
            subject: subject.to_string(),
            ours,
            reference: reference.clone(),
            direction,
            same_machine,
        }
    }

    /// `measured-vs-measured` only for a measured reference on the same machine;
    /// everything else is `measured-vs-estimate` (or an explicit not-comparable label).
    pub fn basis(&self) -> &'static str {
        match (&self.reference.provenance, self.same_machine) {
            (Provenance::Estimate { .. }, _) => "measured-vs-estimate",
            (Provenance::Measured { .. }, Some(true)) => "measured-vs-measured",
            (Provenance::Measured { .. }, _) => "measured-vs-measured-other-or-unknown-machine",
        }
    }

    /// Whether any advantage wording is allowed at all for this comparison.
    pub fn advantage_allowed(&self) -> bool {
        matches!(
            self.basis(),
            "measured-vs-measured" | "measured-vs-estimate"
        )
    }

    pub fn is_better(&self) -> bool {
        match self.direction {
            Direction::LowerIsBetter => self.ours < self.reference.value,
            Direction::HigherIsBetter => self.ours > self.reference.value,
        }
    }

    /// How many times better (always >= 0; > 1 means better).
    pub fn ratio(&self) -> f64 {
        let (a, b) = match self.direction {
            Direction::LowerIsBetter => (self.reference.value, self.ours),
            Direction::HigherIsBetter => (self.ours, self.reference.value),
        };
        if b.abs() < f64::EPSILON {
            f64::INFINITY
        } else {
            a / b
        }
    }

    /// Human line. Against an estimate every advantage phrase carries the word "estimate".
    pub fn headline(&self) -> String {
        let unit = &self.reference.unit;
        let basis = self.basis();
        let head = format!(
            "{}: aether {:.4} {unit} vs reference {:.4} {unit} [{basis}]",
            self.subject, self.ours, self.reference.value
        );
        if !self.advantage_allowed() {
            return format!("{head}; no advantage claimed (reference machine not confirmed to match this machine)");
        }
        let est = matches!(self.reference.provenance, Provenance::Estimate { .. });
        let verdict = if self.is_better() {
            let r = self.ratio();
            if est {
                format!("{r:.2}x better than the estimate (estimate, not a measurement of that engine)")
            } else {
                format!("{r:.2}x better than the measured reference (same machine)")
            }
        } else if est {
            "not better than the estimate (estimate)".to_string()
        } else {
            "not better than the measured reference (same machine)".to_string()
        };
        format!("{head}; {verdict}")
    }

    pub fn to_json(&self) -> Value {
        json!({
            "subject": self.subject,
            "ours": self.ours,
            "reference": self.reference.to_json(),
            "basis": self.basis(),
            "same_machine": self.same_machine,
            "better": self.advantage_allowed() && self.is_better(),
            "ratio": if self.advantage_allowed() && self.ratio().is_finite() { json!(self.ratio()) } else { Value::Null },
            "headline": self.headline(),
        })
    }
}

/// Engines carried in `bench/reference/engines.json`.
pub const REFERENCE_ENGINES: [&str; 4] = ["unity", "unreal", "bevy", "godot"];

/// Compare one measured value against `<engine>.<metric>` for every reference engine.
pub fn engine_comparisons(
    set: &ReferenceSet,
    metric: &str,
    ours: f64,
    direction: Direction,
) -> Result<Vec<Comparison>, String> {
    let machine = current_machine_label();
    REFERENCE_ENGINES
        .iter()
        .map(|e| {
            let r = set.get(&format!("{e}.{metric}"))?;
            Ok(Comparison::new(
                &format!("{e} {metric}"),
                ours,
                r,
                direction,
                machine.as_deref(),
            ))
        })
        .collect()
}

/// JSON block for a set of comparisons: per-comparison detail plus one summary flag whose
/// name states the basis. `better_than_all_estimates` is only emitted for estimates.
pub fn comparisons_json(list: &[Comparison]) -> Value {
    let all_estimates = list.iter().all(|c| c.basis() == "measured-vs-estimate");
    let all_measured = list.iter().all(|c| c.basis() == "measured-vs-measured");
    let all_better = list.iter().all(|c| c.advantage_allowed() && c.is_better());
    let basis = if all_estimates {
        "measured-vs-estimate"
    } else if all_measured {
        "measured-vs-measured"
    } else {
        "mixed"
    };
    let mut v = json!({
        "basis": basis,
        "comparisons": list.iter().map(Comparison::to_json).collect::<Vec<_>>(),
    });
    if all_estimates {
        v["better_than_all_estimates"] = json!(all_better);
    } else if all_measured {
        v["better_than_all_measured"] = json!(all_better);
    }
    v
}

/// Value of the `AETHER_BENCH_MACHINE` label, if set.
pub fn current_machine_label() -> Option<String> {
    std::env::var("AETHER_BENCH_MACHINE")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

// ---------------------------------------------------------------------------
// GPU contention guard
// ---------------------------------------------------------------------------

/// Result of sampling GPU utilisation before a GPU benchmark.
#[derive(Clone, Debug)]
pub struct GpuContention {
    /// `false` when no sampling tool was available (utilisation unknown).
    pub sampled: bool,
    pub utilization_percent: Option<f64>,
    pub source: Option<&'static str>,
    pub contended: bool,
    pub note: String,
}

impl GpuContention {
    pub fn unavailable(note: &str) -> Self {
        Self {
            sampled: false,
            utilization_percent: None,
            source: None,
            contended: false,
            note: note.to_string(),
        }
    }

    pub fn from_reading(percent: f64, source: &'static str) -> Self {
        let contended = percent > CONTENTION_THRESHOLD_PERCENT;
        Self {
            sampled: true,
            utilization_percent: Some(percent),
            source: Some(source),
            contended,
            note: if contended {
                format!(
                    "GPU utilisation {percent:.0}% before the run exceeds {CONTENTION_THRESHOLD_PERCENT:.0}%: another process is using the GPU"
                )
            } else {
                format!("GPU utilisation {percent:.0}% before the run")
            },
        }
    }

    /// A contended result must never be written to evidence as passing.
    pub fn may_record_as_passing(&self) -> bool {
        !self.contended
    }

    pub fn to_json(&self) -> Value {
        json!({
            "contended": self.contended,
            "sampled": self.sampled,
            "gpu_utilization_percent": self.utilization_percent,
            "source": self.source,
            "threshold_percent": CONTENTION_THRESHOLD_PERCENT,
            "note": self.note,
        })
    }
}

/// Parse `nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits` output
/// (one number per GPU); returns the busiest GPU.
pub fn parse_nvidia_smi(out: &str) -> Option<f64> {
    out.lines()
        .filter_map(|l| l.trim().parse::<f64>().ok())
        .fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |a| a.max(v))))
}

/// Parse `typeperf "\GPU Engine(*)\Utilization Percentage" -sc 1` CSV output. Sums the 3D
/// and compute engines (what Task Manager shows as GPU load), clamped to 100.
pub fn parse_typeperf_gpu(out: &str) -> Option<f64> {
    let mut lines = out.lines().map(str::trim).filter(|l| l.starts_with('"'));
    let header = lines.next()?;
    let data = lines.next()?;
    let split = |l: &str| -> Vec<String> {
        l.trim_matches('"')
            .split("\",\"")
            .map(str::to_string)
            .collect()
    };
    let names = split(header);
    let values = split(data);
    if names.len() != values.len() || names.len() < 2 {
        return None;
    }
    let mut sum = 0.0;
    let mut any = false;
    for (n, v) in names.iter().zip(values.iter()).skip(1) {
        let lname = n.to_ascii_lowercase();
        if lname.contains("engtype_3d") || lname.contains("engtype_compute") {
            if let Ok(x) = v.trim().parse::<f64>() {
                sum += x;
                any = true;
            }
        }
    }
    any.then(|| sum.min(100.0))
}

fn run_capture(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Sample GPU utilisation: `nvidia-smi` first, then Windows `typeperf` GPU Engine
/// counters; if neither exists the guard reports `sampled: false` rather than failing.
/// Three readings are taken and the highest is used.
pub fn sample_gpu_contention() -> GpuContention {
    let mut best: Option<(f64, &'static str)> = None;
    for i in 0..3 {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let reading = run_capture(
            "nvidia-smi",
            &[
                "--query-gpu=utilization.gpu",
                "--format=csv,noheader,nounits",
            ],
        )
        .and_then(|o| parse_nvidia_smi(&o))
        .map(|v| (v, "nvidia-smi"))
        .or_else(|| {
            if cfg!(windows) {
                run_capture(
                    "typeperf",
                    &["\\GPU Engine(*)\\Utilization Percentage", "-sc", "1"],
                )
                .and_then(|o| parse_typeperf_gpu(&o))
                .map(|v| (v, "typeperf"))
            } else {
                None
            }
        });
        match reading {
            Some((v, s)) => {
                if best.is_none_or(|(b, _)| v > b) {
                    best = Some((v, s));
                }
            }
            None => break,
        }
    }
    match best {
        Some((v, s)) => GpuContention::from_reading(v, s),
        None => GpuContention::unavailable(
            "no GPU utilisation source (nvidia-smi / typeperf) available; contention unknown",
        ),
    }
}

// ---------------------------------------------------------------------------
// Frame-time statistics
// ---------------------------------------------------------------------------

/// Percentile statistics over chronological frame times.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameStats {
    pub frames: usize,
    pub mean_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub p999_ms: f64,
    pub max_ms: f64,
    /// Frames slower than [`FrameStats::hitch_threshold_ms`].
    pub hitch_count: usize,
    pub hitch_threshold_ms: f64,
}

/// Nearest-rank percentile of an ascending-sorted slice (`p` in 0..=100).
pub fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    // The epsilon keeps 99.9% of 1000 at rank 999 despite float rounding.
    let rank = ((p / 100.0) * sorted.len() as f64 - 1e-9).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// A hitch is a frame longer than 2x the median AND more than 3 ms over the median.
pub fn hitch_threshold_ms(median_ms: f64) -> f64 {
    (median_ms * 2.0).max(median_ms + 3.0)
}

impl FrameStats {
    pub fn from_ms(frame_times_ms: &[f64]) -> Option<Self> {
        if frame_times_ms.is_empty() {
            return None;
        }
        let mut sorted = frame_times_ms.to_vec();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p50 = percentile_sorted(&sorted, 50.0);
        let threshold = hitch_threshold_ms(p50);
        Some(Self {
            frames: sorted.len(),
            mean_ms: sorted.iter().sum::<f64>() / sorted.len() as f64,
            p50_ms: p50,
            p95_ms: percentile_sorted(&sorted, 95.0),
            p99_ms: percentile_sorted(&sorted, 99.0),
            p999_ms: percentile_sorted(&sorted, 99.9),
            max_ms: *sorted.last().unwrap_or(&0.0),
            hitch_count: frame_times_ms.iter().filter(|&&t| t > threshold).count(),
            hitch_threshold_ms: threshold,
        })
    }

    pub fn to_json(&self) -> Value {
        let r = |v: f64| (v * 1000.0).round() / 1000.0;
        json!({
            "frames": self.frames,
            "mean_ms": r(self.mean_ms),
            "p50_ms": r(self.p50_ms),
            "p95_ms": r(self.p95_ms),
            "p99_ms": r(self.p99_ms),
            "p99_9_ms": r(self.p999_ms),
            "max_ms": r(self.max_ms),
            "hitch_count": self.hitch_count,
            "hitch_threshold_ms": r(self.hitch_threshold_ms),
            "hitch_rule": "frame > 2x median and > 3 ms over median",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFS: &str = r#"{"references":{
        "est": {"value": 5.0, "unit": "ms", "source": "estimate", "reasoning": "guess"},
        "meas": {"value": 2.0, "unit": "ms", "source": "measured", "machine": "box-a",
                 "date": "2026-01-01", "command": "run it", "engine_version": "1.2.3"}
    }}"#;

    #[test]
    fn rejects_missing_provenance() {
        assert!(ReferenceSet::parse(
            r#"{"references":{"x":{"value":1,"unit":"ms","source":"measured"}}}"#
        )
        .is_err());
        assert!(ReferenceSet::parse(
            r#"{"references":{"x":{"value":1,"unit":"ms","source":"estimate"}}}"#
        )
        .is_err());
        assert!(ReferenceSet::parse(r#"{"references":{"x":{"value":1,"unit":"ms"}}}"#).is_err());
    }

    #[test]
    fn estimate_comparison_always_says_estimate() {
        let set = ReferenceSet::parse(REFS).unwrap();
        let est = set.get("est").unwrap();
        for ours in [1.0, 9.0] {
            let c = Comparison::new("fill", ours, est, Direction::LowerIsBetter, None);
            assert_eq!(c.basis(), "measured-vs-estimate");
            let h = c.headline().to_lowercase();
            assert!(h.contains("estimate"));
            assert!(!h.contains("win"));
            assert!(!h.contains("faster than"));
            assert!(!h.contains('%'));
        }
    }

    #[test]
    fn measured_needs_same_machine() {
        let set = ReferenceSet::parse(REFS).unwrap();
        let m = set.get("meas").unwrap();
        let same = Comparison::new("x", 1.0, m, Direction::LowerIsBetter, Some("box-a"));
        assert_eq!(same.basis(), "measured-vs-measured");
        assert!(same.is_better());
        assert!((same.ratio() - 2.0).abs() < 1e-9);
        let other = Comparison::new("x", 1.0, m, Direction::LowerIsBetter, Some("box-b"));
        assert!(!other.advantage_allowed());
        assert!(other.headline().contains("no advantage claimed"));
        assert_eq!(other.to_json()["better"], json!(false));
    }

    #[test]
    fn nvidia_smi_parse() {
        assert_eq!(parse_nvidia_smi("87\n"), Some(87.0));
        assert_eq!(parse_nvidia_smi("3\n 40 \n"), Some(40.0));
        assert_eq!(parse_nvidia_smi("N/A\n"), None);
    }

    #[test]
    fn typeperf_parse_sums_3d_and_compute() {
        let out = "\"(PDH-CSV 4.0)\",\"\\\\H\\GPU Engine(pid_1_eng_0_engtype_3D)\\Utilization Percentage\",\"\\\\H\\GPU Engine(pid_2_eng_0_engtype_3D)\\Utilization Percentage\",\"\\\\H\\GPU Engine(pid_2_eng_1_engtype_Copy)\\Utilization Percentage\"\n\"12/05/2026 13:12:55.026\",\"20.5\",\"30.0\",\"70.0\"\nExiting\n";
        let v = parse_typeperf_gpu(out).unwrap();
        assert!((v - 50.5).abs() < 1e-9);
        assert_eq!(parse_typeperf_gpu("garbage"), None);
    }

    #[test]
    fn contention_threshold() {
        assert!(GpuContention::from_reading(87.0, "nvidia-smi").contended);
        assert!(!GpuContention::from_reading(10.0, "nvidia-smi").contended);
        assert!(!GpuContention::from_reading(87.0, "nvidia-smi").may_record_as_passing());
        assert!(GpuContention::unavailable("none").may_record_as_passing());
    }

    #[test]
    fn frame_stats_percentiles_and_hitches() {
        let mut t = vec![5.0; 1000];
        t[100] = 20.0; // > 2x and > 3 ms over: hitch
        t[200] = 9.0; // > 2x? no (10 needed): not a hitch
        t[300] = 7.9; // under both
        let s = FrameStats::from_ms(&t).unwrap();
        assert_eq!(s.frames, 1000);
        assert_eq!(s.p50_ms, 5.0);
        assert_eq!(s.hitch_count, 1);
        assert_eq!(s.max_ms, 20.0);
        assert_eq!(s.p99_ms, 5.0);
        assert_eq!(s.p999_ms, 9.0);
        assert!(FrameStats::from_ms(&[]).is_none());
        // Both conditions are required: a 1 ms median makes 2x = 2 ms but +3 ms = 4 ms.
        assert_eq!(hitch_threshold_ms(1.0), 4.0);
        assert_eq!(hitch_threshold_ms(10.0), 20.0);
    }
}
