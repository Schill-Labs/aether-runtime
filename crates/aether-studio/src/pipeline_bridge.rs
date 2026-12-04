//! Non-blocking bridge from native `aether-studio` UI buttons to the local Windows
//! `aether-pipeline.cmd` (DCC launch, VRAM switch, Doctor, AI services) and
//! `aether-harness.cmd` (Gate, Verify Fast, Filmstrip, Playtest Critic, OneShot Benchmark).
//!
//! Resolves scripts dynamically via `AETHER_PIPELINE_DIR`, sibling `pipeline/` (portable/installer),
//! or ancestor `pipeline/` directories (dev checkout) with zero hardcoded user paths.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelinePaths {
    pub pipeline_dir: Option<PathBuf>,
    pub pipeline_cmd: Option<PathBuf>,
    pub harness_cmd: Option<PathBuf>,
    pub manifest_path: Option<PathBuf>,
}

impl PipelinePaths {
    pub fn discover() -> Self {
        let env_dir = std::env::var_os("AETHER_PIPELINE_DIR").map(PathBuf::from);
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.to_path_buf());
                let mut cur = dir;
                for _ in 0..4 {
                    if let Some(p) = cur.parent() {
                        roots.push(p.to_path_buf());
                        cur = p;
                    } else {
                        break;
                    }
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd.clone());
            let mut cur = cwd.as_path();
            for _ in 0..4 {
                if let Some(p) = cur.parent() {
                    roots.push(p.to_path_buf());
                    cur = p;
                } else {
                    break;
                }
            }
        }
        Self::discover_from(env_dir.as_deref(), &roots)
    }

    pub fn discover_from(env_dir: Option<&Path>, search_roots: &[PathBuf]) -> Self {
        let mut candidates = Vec::<PathBuf>::new();
        if let Some(d) = env_dir {
            candidates.push(d.to_path_buf());
        }
        for root in search_roots {
            candidates.push(root.join("pipeline"));
            candidates.push(root.clone());
        }

        for dir in candidates {
            let p_cmd = dir.join("aether-pipeline.cmd");
            let h_cmd = dir.join("aether-harness.cmd");
            let manifest = dir.join("tool_manifest.json");
            if p_cmd.is_file() || h_cmd.is_file() {
                return Self {
                    pipeline_dir: Some(dir),
                    pipeline_cmd: p_cmd.is_file().then_some(p_cmd),
                    harness_cmd: h_cmd.is_file().then_some(h_cmd),
                    manifest_path: manifest.is_file().then_some(manifest),
                };
            }
        }
        Self::default()
    }

    pub fn is_available(&self) -> bool {
        self.pipeline_cmd.is_some() || self.harness_cmd.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolManifestSummary {
    pub gpu_name: String,
    pub vram_free_mib: u64,
    pub tools_detected: usize,
    pub has_blender: bool,
    pub has_comfyui: bool,
    pub has_ollama: bool,
    pub has_material_maker: bool,
}

impl ToolManifestSummary {
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        Self::parse_json(&text)
    }

    pub fn parse_json(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let gpu_name = v["gpu"]["name"]
            .as_str()
            .unwrap_or("GPU")
            .to_string();
        let vram_free_mib = v["gpu"]["vram_free_mib"].as_u64().unwrap_or(0);
        let tools_obj = v["tools"].as_object();
        let tools_detected = tools_obj
            .map(|m| m.values().filter(|val| !val.is_null()).count())
            .unwrap_or(0);
        let has = |k: &str| tools_obj.and_then(|m| m.get(k)).is_some_and(|val| !val.is_null());
        Some(Self {
            gpu_name,
            vram_free_mib,
            tools_detected,
            has_blender: has("blender"),
            has_comfyui: has("comfyui_python"),
            has_ollama: has("ollama"),
            has_material_maker: has("material_maker"),
        })
    }

    pub fn compact_label(&self) -> String {
        format!(
            "{} ({} MiB free) | {} tools",
            self.gpu_name, self.vram_free_mib, self.tools_detected
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VramProfile {
    StudioRt,
    ComfyUiPbr,
    Forge3d3d,
    OllamaLlm,
}

impl VramProfile {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::StudioRt => "studio_rt",
            Self::ComfyUiPbr => "comfyui_pbr",
            Self::Forge3d3d => "forge3d_3d",
            Self::OllamaLlm => "ollama_llm",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineAction {
    DoctorJson,
    VramSwitch(VramProfile),
    StartService(&'static str),
    StopService(&'static str),
    LaunchDcc(&'static str),
    NewProject {
        name: String,
        parent_dir: PathBuf,
        template: &'static str,
    },
}

impl PipelineAction {
    pub fn args(&self) -> Vec<String> {
        match self {
            Self::DoctorJson => vec!["doctor".to_string(), "--json".to_string()],
            Self::VramSwitch(p) => vec!["vram-switch".to_string(), p.as_arg().to_string()],
            Self::StartService(t) => vec!["start".to_string(), (*t).to_string()],
            Self::StopService(t) => vec!["stop".to_string(), (*t).to_string()],
            Self::LaunchDcc(dcc) => vec!["launch-dcc".to_string(), (*dcc).to_string()],
            Self::NewProject {
                name,
                parent_dir,
                template,
            } => vec![
                "new-project".to_string(),
                name.clone(),
                "--dir".to_string(),
                parent_dir.display().to_string(),
                "--template".to_string(),
                (*template).to_string(),
            ],
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::DoctorJson => "Pipeline Doctor".to_string(),
            Self::VramSwitch(p) => format!("VRAM Switch ({})", p.as_arg()),
            Self::StartService(t) => format!("Start Service ({t})"),
            Self::StopService(t) => format!("Stop Service ({t})"),
            Self::LaunchDcc(dcc) => format!("Launch {dcc}"),
            Self::NewProject { name, .. } => format!("New Project ({name})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HarnessAction {
    Gate { project_dir: PathBuf },
    VerifyFast { project_dir: PathBuf },
    Filmstrip { project_dir: PathBuf },
    PlaytestCritic { project_dir: PathBuf, vlm: bool },
    BenchmarkOneshot,
}

impl HarnessAction {
    pub fn args(&self) -> Vec<String> {
        match self {
            Self::Gate { project_dir } => vec![
                "gate".to_string(),
                "--project".to_string(),
                project_dir.display().to_string(),
            ],
            Self::VerifyFast { project_dir } => vec![
                "verify".to_string(),
                "--fast".to_string(),
                "--project".to_string(),
                project_dir.display().to_string(),
            ],
            Self::Filmstrip { project_dir } => vec![
                "filmstrip".to_string(),
                "--project".to_string(),
                project_dir.display().to_string(),
            ],
            Self::PlaytestCritic { project_dir, vlm } => {
                let mut v = vec![
                    "playtest-critic".to_string(),
                    "--project".to_string(),
                    project_dir.display().to_string(),
                ];
                if *vlm {
                    v.push("--vlm".to_string());
                }
                v
            }
            Self::BenchmarkOneshot => vec!["benchmark-oneshot".to_string()],
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Gate { .. } => "Harness Gate",
            Self::VerifyFast { .. } => "Harness Verify Fast",
            Self::Filmstrip { .. } => "Harness Filmstrip",
            Self::PlaytestCritic { vlm: true, .. } => "Playtest Critic (VLM)",
            Self::PlaytestCritic { vlm: false, .. } => "Playtest Critic",
            Self::BenchmarkOneshot => "OneShot Benchmark",
        }
    }
}

#[derive(Clone, Debug)]
enum JobKind {
    PipelineDoctor,
    HarnessGate,
    Generic,
}

#[derive(Clone, Debug)]
struct PipelineJobResult {
    label: String,
    kind: JobKind,
    ok: bool,
    stdout: String,
    stderr: String,
}

pub fn parse_harness_gate_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let start = trimmed.find('{')?;
    let v: Value = serde_json::from_str(&trimmed[start..]).ok()?;
    let gate = v["gate"]
        .as_str()
        .or_else(|| v["current_gate"].as_str())
        .or_else(|| v["status"].as_str())?;
    let next = v["next_action"].as_str().unwrap_or("");
    if next.is_empty() {
        Some(gate.to_string())
    } else {
        Some(format!("{gate} -> {next}"))
    }
}

pub struct PipelineBridgeState {
    pub paths: PipelinePaths,
    pub manifest: Option<ToolManifestSummary>,
    pub last_gate: Option<String>,
    pub last_status: String,
    running: Arc<AtomicBool>,
    pending_result: Arc<Mutex<Option<PipelineJobResult>>>,
}

impl Default for PipelineBridgeState {
    fn default() -> Self {
        let paths = PipelinePaths::discover();
        let manifest = paths
            .manifest_path
            .as_deref()
            .and_then(ToolManifestSummary::load);
        let last_status = if paths.is_available() {
            manifest
                .as_ref()
                .map(ToolManifestSummary::compact_label)
                .unwrap_or_else(|| "Windows Pipeline connected".to_string())
        } else {
            "Pipeline scripts not detected (set AETHER_PIPELINE_DIR)".to_string()
        };
        Self {
            paths,
            manifest,
            last_gate: None,
            last_status,
            running: Arc::new(AtomicBool::new(false)),
            pending_result: Arc::new(Mutex::new(None)),
        }
    }
}

impl PipelineBridgeState {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn spawn_pipeline(&mut self, action: PipelineAction) -> Result<String, String> {
        let script = self
            .paths
            .pipeline_cmd
            .clone()
            .unwrap_or_else(|| PathBuf::from("aether-pipeline.cmd"));
        let kind = match action {
            PipelineAction::DoctorJson => JobKind::PipelineDoctor,
            _ => JobKind::Generic,
        };
        self.spawn_cmd(script, action.args(), action.label(), kind)
    }

    pub fn spawn_harness(&mut self, action: HarnessAction) -> Result<String, String> {
        let script = self
            .paths
            .harness_cmd
            .clone()
            .unwrap_or_else(|| PathBuf::from("aether-harness.cmd"));
        let kind = match action {
            HarnessAction::Gate { .. } => JobKind::HarnessGate,
            _ => JobKind::Generic,
        };
        self.spawn_cmd(script, action.args(), action.label().to_string(), kind)
    }

    fn spawn_cmd(
        &mut self,
        script: PathBuf,
        args: Vec<String>,
        label: String,
        kind: JobKind,
    ) -> Result<String, String> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err("Another pipeline/harness job is already running".to_string());
        }
        let running = self.running.clone();
        let pending = self.pending_result.clone();
        let started_msg = format!("Running {label}...");
        self.last_status = started_msg.clone();

        std::thread::spawn(move || {
            let output = run_script_hidden(&script, &args);
            let result = match output {
                Ok((ok, stdout, stderr)) => PipelineJobResult {
                    label,
                    kind,
                    ok,
                    stdout,
                    stderr,
                },
                Err(err) => PipelineJobResult {
                    label,
                    kind,
                    ok: false,
                    stdout: String::new(),
                    stderr: err,
                },
            };
            if let Ok(mut slot) = pending.lock() {
                *slot = Some(result);
            }
            running.store(false, Ordering::SeqCst);
        });
        Ok(started_msg)
    }

    /// Drain any finished background pipeline/harness command and update status & cached manifest/gate.
    pub fn poll_completion(&mut self) -> Option<String> {
        let job = self
            .pending_result
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())?;
        match job.kind {
            JobKind::PipelineDoctor => {
                if let Some(m) = ToolManifestSummary::parse_json(&job.stdout).or_else(|| {
                    self.paths
                        .manifest_path
                        .as_deref()
                        .and_then(ToolManifestSummary::load)
                }) {
                    self.manifest = Some(m.clone());
                    self.last_status = format!("Doctor OK: {}", m.compact_label());
                } else if job.ok {
                    self.last_status = "Pipeline Doctor OK".to_string();
                } else {
                    self.last_status = format!("Doctor failed: {}", first_line(&job.stderr));
                }
            }
            JobKind::HarnessGate => {
                if let Some(gate) = parse_harness_gate_json(&job.stdout) {
                    self.last_gate = Some(gate.clone());
                    self.last_status = format!("Harness Gate: {gate}");
                } else if job.ok {
                    let line = first_line(&job.stdout);
                    if !line.is_empty() {
                        self.last_gate = Some(line.clone());
                    }
                    self.last_status = format!("Harness Gate OK: {line}");
                } else {
                    self.last_status = format!("Harness Gate err: {}", first_line(&job.stderr));
                }
            }
            JobKind::Generic => {
                if job.ok {
                    let detail = first_line(&job.stdout);
                    self.last_status = if detail.is_empty() {
                        format!("{} OK", job.label)
                    } else {
                        format!("{} OK: {detail}", job.label)
                    };
                } else {
                    let detail = first_line(&job.stderr);
                    let fallback = first_line(&job.stdout);
                    let msg = if !detail.is_empty() { detail } else { fallback };
                    self.last_status = format!("{} failed: {msg}", job.label);
                }
            }
        }
        Some(self.last_status.clone())
    }
}

fn first_line(s: &str) -> String {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(96)
        .collect()
}

fn run_script_hidden(script: &Path, args: &[String]) -> Result<(bool, String, String), String> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(script).args(args);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.arg(script).args(args);
        c
    };
    let out = cmd
        .output()
        .map_err(|e| format!("failed to launch '{}': {e}", script.display()))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_pipeline_and_harness_from_env_or_sibling_dir() {
        let tmp = std::env::temp_dir().join(format!("aether_pipe_disc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let pipe = tmp.join("pipeline");
        std::fs::create_dir_all(&pipe).expect("mkdir pipeline");
        std::fs::write(pipe.join("aether-pipeline.cmd"), "@echo off\r\n").unwrap();
        std::fs::write(pipe.join("aether-harness.cmd"), "@echo off\r\n").unwrap();
        std::fs::write(pipe.join("tool_manifest.json"), "{}").unwrap();

        let from_env = PipelinePaths::discover_from(Some(&pipe), &[]);
        assert!(from_env.pipeline_cmd.is_some());
        assert!(from_env.harness_cmd.is_some());
        assert!(from_env.manifest_path.is_some());

        let from_sibling = PipelinePaths::discover_from(None, std::slice::from_ref(&tmp));
        assert_eq!(from_sibling.pipeline_dir, Some(pipe));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn builds_exact_pipeline_and_harness_cli_args() {
        assert_eq!(
            PipelineAction::DoctorJson.args(),
            vec!["doctor", "--json"]
        );
        assert_eq!(
            PipelineAction::VramSwitch(VramProfile::ComfyUiPbr).args(),
            vec!["vram-switch", "comfyui_pbr"]
        );
        assert_eq!(
            PipelineAction::LaunchDcc("material-maker").args(),
            vec!["launch-dcc", "material-maker"]
        );
        assert_eq!(
            HarnessAction::VerifyFast {
                project_dir: PathBuf::from("C:\\Proj")
            }
            .args(),
            vec!["verify", "--fast", "--project", "C:\\Proj"]
        );
        assert_eq!(
            HarnessAction::PlaytestCritic {
                project_dir: PathBuf::from("C:\\Proj"),
                vlm: true
            }
            .args(),
            vec!["playtest-critic", "--project", "C:\\Proj", "--vlm"]
        );
    }

    #[test]
    fn parses_tool_manifest_and_harness_gate_json() {
        let sample_manifest = r#"{
            "gpu": { "name": "NVIDIA GeForce RTX 5060 Ti", "vram_free_mib": 14663 },
            "tools": { "blender": "C:\\blender.exe", "ollama": "C:\\ollama.exe", "missing": null }
        }"#;
        let summary = ToolManifestSummary::parse_json(sample_manifest).expect("parse manifest");
        assert_eq!(summary.gpu_name, "NVIDIA GeForce RTX 5060 Ti");
        assert_eq!(summary.vram_free_mib, 14663);
        assert_eq!(summary.tools_detected, 2);
        assert!(summary.has_blender);
        assert!(summary.has_ollama);
        assert!(!summary.has_comfyui);

        let gate_json = r#"{"current_gate": "L3_PLAYABLE", "next_action": "Add audio proof"}"#;
        assert_eq!(
            parse_harness_gate_json(gate_json).as_deref(),
            Some("L3_PLAYABLE -> Add audio proof")
        );
    }
}
