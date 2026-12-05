//! The plugin registry: one place that discovers, verifies, resolves, activates, ticks,
//! hot-reloads and shuts down plugins of every tier.
//!
//! Lifecycle of an entry: `discovered -> (blocked | failed | not-for-target | inactive) | active`.
//! Activation happens in dependency order; shutdown and disable run in reverse. The sandbox tier
//! (X2) plugs in as another `Source`/runtime next to static and native.

use super::abi::*;
use super::host::*;
use super::loader::{file_stamp, NativePlugin, OpenedLibrary};
use super::manifest::{current_os, ModuleKind, PluginKind, PluginManifest, PluginTarget, ENGINE_VERSION, MANIFEST_FILE};
use super::package::{
    manifest_digest, verify_package, LockEntry, PluginLock, ProjectPluginSettings, SignatureStatus, VerifiedFiles,
};
use super::perms::PermissionSet;
use super::resolve::{resolve, Candidate, ResolveError, ResolveInput};
use super::sched::{order_systems, OrderKey, SystemDesc};
use super::semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

/// Where a plugin comes from.
enum Source {
    Static,
    /// A plugin folder (`dir/aether-plugin.json`) or a loose library (`dir` is `None`).
    Native { dir: Option<PathBuf>, lib: PathBuf },
}

/// Lifecycle state of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginState {
    Discovered,
    Active,
    /// Disabled in the project.
    Inactive,
    /// Cannot activate: bad dependency, signature policy, engine range. The text says why.
    Blocked(String),
    /// Activation or a call into the plugin failed (the plugin is disabled).
    Failed(String),
    /// Has no module for this target/OS.
    NotForTarget,
}

impl PluginState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::Active => "active",
            Self::Inactive => "disabled",
            Self::Blocked(_) => "blocked",
            Self::Failed(_) => "failed",
            Self::NotForTarget => "not for this target",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::Blocked(m) | Self::Failed(m) => m.clone(),
            _ => String::new(),
        }
    }
}

struct Entry {
    manifest: PluginManifest,
    source: Source,
    state: PluginState,
    signature: Result<(SignatureStatus, VerifiedFiles), String>,
    static_plugin: Option<Box<dyn AetherPlugin>>,
    static_call: Option<Box<PluginCallCtx>>,
    native: Option<NativePlugin>,
    stamp: Option<(SystemTime, u64)>,
    ticks: u64,
    reload_count: u32,
    last_reload_micros: u64,
    status_text: String,
    claimed: Vec<String>,
    denied_total: u64,
}

impl Entry {
    fn new(manifest: PluginManifest, source: Source, signature: Result<(SignatureStatus, VerifiedFiles), String>) -> Self {
        Self {
            manifest,
            source,
            state: PluginState::Discovered,
            signature,
            static_plugin: None,
            static_call: None,
            native: None,
            stamp: None,
            ticks: 0,
            reload_count: 0,
            last_reload_micros: 0,
            status_text: String::new(),
            claimed: Vec::new(),
            denied_total: 0,
        }
    }

    fn call_ctx(&self) -> Option<&PluginCallCtx> {
        self.native.as_ref().map(|n| &*n.call).or(self.static_call.as_deref())
    }
}

struct SystemRec {
    plugin: String,
    desc: SystemDesc,
    imp: SystemImpl,
    seq: u64,
}

struct ToolRec {
    plugin: String,
    name: String,
    description: String,
    imp: ToolImpl,
}

struct ImporterRec {
    plugin: String,
    extension: String,
    imp: ImporterImpl,
}

/// Snapshot of one plugin for UIs and agent tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginInfo {
    pub id: String,
    pub display_name: String,
    pub version: String,
    pub author: String,
    /// `static`, `native`, `luau` or `content`.
    pub tier: String,
    pub abi_version: u32,
    /// Capabilities the manifest declares / the project currently grants.
    pub declared: Vec<String>,
    pub granted: Vec<String>,
    pub capabilities_mask: u64,
    pub enabled: bool,
    /// `active`, `disabled`, `blocked`, `failed`, `discovered`, `not for this target`.
    pub state: String,
    pub state_detail: String,
    pub dependencies: Vec<String>,
    pub signature: String,
    pub ticks_executed: u64,
    pub source_path: Option<String>,
    pub reload_count: u32,
    pub last_reload_micros: u64,
    pub status_text: String,
    pub denied_calls: u64,
    pub systems: usize,
    pub tools: usize,
}

/// Result of [`PluginRegistry::activate`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivationReport {
    /// Plugins activated by this call, in activation order.
    pub activated: Vec<String>,
    /// `(id, reason)` for plugins that stayed blocked or failed.
    pub problems: Vec<(String, String)>,
    pub lock_written: bool,
}

/// Result of a hot reload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadReport {
    pub id: String,
    /// Wall time of the whole swap (save state, unload, load, restore), in microseconds.
    pub micros: u64,
    pub state_bytes: Option<usize>,
    pub state_restored: bool,
    pub old_build: String,
    pub new_build: String,
}

/// Registry of all plugins for one program (editor, client or dedicated server).
pub struct PluginRegistry {
    shared: Arc<HostShared>,
    target: PluginTarget,
    os: String,
    engine: Version,
    entries: Vec<Entry>,
    active_order: Vec<String>,
    systems: Vec<SystemRec>,
    system_order: Vec<usize>,
    system_order_dirty: bool,
    ordering_problems: Vec<String>,
    tools: Vec<ToolRec>,
    importers: Vec<ImporterRec>,
    seq: u64,
    settings: ProjectPluginSettings,
    project_dir: Option<PathBuf>,
    /// Settings and lockfile are read but never written (shipped players).
    read_only: bool,
    faults: Vec<(String, String)>,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new(PluginTarget::Editor)
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}

impl PluginRegistry {
    pub fn new(target: PluginTarget) -> Self {
        Self::with_os(target, current_os())
    }

    /// Like [`Self::new`] with an explicit OS name (tests, cross-target checks).
    pub fn with_os(target: PluginTarget, os: &str) -> Self {
        Self {
            shared: HostShared::new(),
            target,
            os: os.to_string(),
            engine: Version::parse(ENGINE_VERSION).unwrap_or_else(|_| Version::new(0, 0, 0)),
            entries: Vec::new(),
            active_order: Vec::new(),
            systems: Vec::new(),
            system_order: Vec::new(),
            system_order_dirty: false,
            ordering_problems: Vec::new(),
            tools: Vec::new(),
            importers: Vec::new(),
            seq: 0,
            settings: ProjectPluginSettings::default(),
            project_dir: None,
            read_only: false,
            faults: Vec::new(),
        }
    }

    pub fn target(&self) -> PluginTarget {
        self.target
    }

    // ---- project settings --------------------------------------------------------------------

    /// Bind to a project folder: loads (or defaults) `aether-plugins.json`; enable/disable and
    /// grant changes are written back there and the lockfile lives next to it.
    pub fn set_project_dir(&mut self, dir: &Path) -> Result<(), String> {
        self.settings = ProjectPluginSettings::load(dir)?;
        self.project_dir = Some(dir.to_path_buf());
        Ok(())
    }

    /// Like [`Self::set_project_dir`] but nothing is ever written back (a shipped build's folder
    /// may be read-only, and players must not change their own install).
    pub fn set_project_dir_readonly(&mut self, dir: &Path) -> Result<(), String> {
        self.set_project_dir(dir)?;
        self.read_only = true;
        Ok(())
    }

    pub fn settings(&self) -> &ProjectPluginSettings {
        &self.settings
    }

    /// Replace the in-memory settings (used by tools that build settings programmatically).
    pub fn set_settings(&mut self, settings: ProjectPluginSettings) {
        self.settings = settings;
    }

    fn persist_settings(&self) -> Result<(), String> {
        match &self.project_dir {
            Some(dir) if !self.read_only => self.settings.save(dir),
            _ => Ok(()),
        }
    }

    // ---- discovery ---------------------------------------------------------------------------

    fn index_of(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.manifest.id == id)
    }

    /// Register a first-party plugin compiled into the engine.
    pub fn add_static(&mut self, plugin: Box<dyn AetherPlugin>) -> Result<(), String> {
        let mut manifest = plugin.manifest();
        manifest.kind = PluginKind::Static;
        manifest.validate()?;
        if self.index_of(&manifest.id).is_some() {
            return Err(format!("plugin '{}' is already registered", manifest.id));
        }
        let mut e = Entry::new(manifest, Source::Static, Ok((SignatureStatus::FirstParty, BTreeMap::new())));
        e.static_plugin = Some(plugin);
        self.entries.push(e);
        Ok(())
    }

    /// Discover plugin folders (`<dir>/<name>/aether-plugin.json`) and loose libraries
    /// (`.dll`/`.so`/`.dylib` directly in `dir`). Returns one result per candidate, `Ok(id)`.
    pub fn discover_dir(&mut self, dir: &Path) -> Vec<Result<String, String>> {
        let mut results = Vec::new();
        let Ok(read) = std::fs::read_dir(dir) else {
            return results;
        };
        let mut paths: Vec<PathBuf> = read.flatten().map(|d| d.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() && path.join(MANIFEST_FILE).is_file() {
                results.push(self.discover_folder(&path));
            } else if path.is_file() && is_native_library(&path) {
                results.push(self.add_loose_library(&path));
            }
        }
        results
    }

    /// Read one plugin folder's manifest and verify its signature (no code is loaded yet).
    pub fn discover_folder(&mut self, dir: &Path) -> Result<String, String> {
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE))
            .map_err(|e| format!("cannot read manifest in '{}': {e}", dir.display()))?;
        let manifest = PluginManifest::from_json(&text).map_err(|e| format!("{}: {e}", dir.display()))?;
        if manifest.kind != PluginKind::Native {
            return Err(format!(
                "plugin '{}' is of kind '{}', which this registry cannot load from a folder yet",
                manifest.id,
                manifest.kind.as_str()
            ));
        }
        if self.index_of(&manifest.id).is_some() {
            return Err(format!("plugin '{}' is already registered", manifest.id));
        }
        let lib = manifest
            .modules_for(self.target, &self.os)
            .iter()
            .find_map(|m| m.library_path(&self.os))
            .map(|rel| dir.join(rel))
            .unwrap_or_else(|| dir.join("(no module for this target)"));
        let signature = verify_package(dir, &self.settings.trusted_keys);
        let id = manifest.id.clone();
        let mut e = Entry::new(manifest, Source::Native { dir: Some(dir.to_path_buf()), lib: lib.clone() }, signature);
        e.stamp = file_stamp(&lib);
        self.entries.push(e);
        Ok(id)
    }

    /// Add a bare native library with no manifest (legacy / quick dev). It is treated as
    /// unsigned, so the project must allow unsigned plugins. Capabilities come from the library's
    /// legacy mask. The library is activated by the next [`Self::activate`].
    pub fn add_loose_library(&mut self, path: &Path) -> Result<String, String> {
        let opened = OpenedLibrary::open(path, None)?;
        let meta = opened.meta.clone();
        let stamp = opened.stamp;
        drop(opened);
        if self.index_of(&meta.id).is_some() {
            return Err(format!("plugin '{}' is already registered", meta.id));
        }
        let perms = PermissionSet::from_legacy_mask(meta.capabilities_mask);
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let manifest = PluginManifest {
            id: meta.id.clone(),
            version: if Version::parse(&meta.version).is_ok() { meta.version.clone() } else { "0.0.0".to_string() },
            display_name: Some(meta.id.clone()),
            engine: "*".to_string(),
            license: None,
            authors: if meta.author.is_empty() { Vec::new() } else { vec![meta.author.clone()] },
            kind: PluginKind::Native,
            abi: Some(meta.abi_version),
            modules: vec![super::manifest::ModuleDecl {
                name: "runtime".to_string(),
                kind: ModuleKind::Runtime,
                platforms: Vec::new(),
                entry: Some(canonical.to_string_lossy().into_owned()),
            }],
            dependencies: BTreeMap::new(),
            capabilities: perms.to_strings(),
            activation: Vec::new(),
            contributes: Default::default(),
            content: Vec::new(),
            files_sha256: None,
            signature: None,
        };
        let id = manifest.id.clone();
        let mut e = Entry::new(manifest, Source::Native { dir: None, lib: canonical }, Ok((SignatureStatus::Unsigned, BTreeMap::new())));
        e.stamp = stamp;
        self.entries.push(e);
        Ok(id)
    }

    // ---- activation --------------------------------------------------------------------------

    fn effective_perms(&self, manifest: &PluginManifest) -> PermissionSet {
        let declared = manifest.declared_permissions().unwrap_or_default();
        match self.settings.grants_for(&manifest.id) {
            Some(g) => declared.intersect(&PermissionSet::from_strings(g).unwrap_or_default()),
            None => declared,
        }
    }

    /// Resolve and activate every enabled plugin that is not yet active, in dependency order.
    /// Problems (missing/incompatible/cyclic dependencies, bad signatures, load failures) are
    /// reported per plugin and never stop the others from loading.
    pub fn activate(&mut self) -> ActivationReport {
        let mut report = ActivationReport::default();
        let mut blocked: BTreeMap<String, String> = BTreeMap::new();

        // Per-entry pre-checks that do not need the dependency graph.
        for e in &mut self.entries {
            if matches!(e.state, PluginState::Active) {
                continue;
            }
            let id = e.manifest.id.clone();
            let reason = if !self.settings.is_enabled(&id) {
                e.state = PluginState::Inactive;
                Some("disabled in project".to_string())
            } else if !e.manifest.modules.is_empty() && e.manifest.modules_for(self.target, &self.os).is_empty() {
                e.state = PluginState::NotForTarget;
                Some(format!("no module for target '{}' on {}", self.target.as_str(), self.os))
            } else {
                match e.manifest.engine_req() {
                    Ok(req) if !req.matches(&self.engine) => Some(format!(
                        "needs engine {} but this engine is {}",
                        e.manifest.engine, self.engine
                    )),
                    Err(err) => Some(err),
                    Ok(_) => match (&e.signature, &e.source) {
                        (Err(err), _) => Some(err.clone()),
                        (Ok((SignatureStatus::Unsigned, _)), Source::Native { .. }) if !self.settings.allow_unsigned => Some(
                            "unsigned native plugin; set \"allow_unsigned\": true in the project's aether-plugins.json to load it"
                                .to_string(),
                        ),
                        _ => None,
                    },
                }
            };
            if let Some(r) = reason {
                if !matches!(e.state, PluginState::Inactive | PluginState::NotForTarget) {
                    e.state = PluginState::Blocked(r.clone());
                }
                blocked.insert(id, r);
            }
        }

        let engine = self.engine.clone();
        let candidates: Vec<Candidate> = self
            .entries
            .iter()
            .filter_map(|e| Candidate::from_manifest(&e.manifest, &engine, self.target, &self.os).ok())
            .collect();
        let locked: BTreeMap<String, Version> = self
            .project_dir
            .as_deref()
            .and_then(PluginLock::load)
            .map(|l| l.plugins.iter().filter_map(|p| Some((p.id.clone(), Version::parse(&p.version).ok()?))).collect())
            .unwrap_or_default();

        let resolution = loop {
            let roots: Vec<String> = self
                .entries
                .iter()
                .map(|e| e.manifest.id.clone())
                .filter(|id| !blocked.contains_key(id))
                .collect();
            match resolve(&ResolveInput { candidates: &candidates, roots: &roots, blocked: &blocked, locked: &locked }) {
                Ok(r) => break Some(r),
                Err(err) => {
                    let msg = err.to_string();
                    let victims: Vec<String> = match &err {
                        ResolveError::Cycle { path } => path.iter().cloned().collect::<BTreeSet<_>>().into_iter().collect(),
                        other => other.culprit().map(|c| vec![c.to_string()]).unwrap_or_default(),
                    };
                    let victims: Vec<String> =
                        victims.into_iter().filter(|v| self.index_of(v).is_some() && !blocked.contains_key(v)).collect();
                    if victims.is_empty() {
                        report.problems.push(("(resolver)".to_string(), msg));
                        break None;
                    }
                    for v in victims {
                        if let Some(i) = self.index_of(&v) {
                            if !matches!(self.entries[i].state, PluginState::Active) {
                                self.entries[i].state = PluginState::Blocked(msg.clone());
                            }
                        }
                        blocked.insert(v, msg.clone());
                    }
                }
            }
        };

        for (id, why) in &blocked {
            if let Some(i) = self.index_of(id) {
                if matches!(self.entries[i].state, PluginState::Blocked(_) | PluginState::Failed(_)) {
                    report.problems.push((id.clone(), why.clone()));
                }
            }
        }

        let Some(resolution) = resolution else {
            return report;
        };

        let mut failed: BTreeSet<String> = BTreeSet::new();
        for id in &resolution.order {
            let Some(i) = self.index_of(id) else { continue };
            if matches!(self.entries[i].state, PluginState::Active) {
                continue;
            }
            // A required dependency that failed to activate blocks this plugin.
            let dep_failed = self.entries[i]
                .manifest
                .parsed_dependencies()
                .unwrap_or_default()
                .into_iter()
                .find(|(d, _, optional)| !optional && failed.contains(d));
            if let Some((d, _, _)) = dep_failed {
                let why = format!("dependency '{d}' failed to activate");
                self.entries[i].state = PluginState::Blocked(why.clone());
                failed.insert(id.clone());
                report.problems.push((id.clone(), why));
                continue;
            }
            match self.activate_entry(i) {
                Ok(()) => {
                    self.active_order.push(id.clone());
                    report.activated.push(id.clone());
                }
                Err(e) => {
                    self.entries[i].state = PluginState::Failed(e.clone());
                    failed.insert(id.clone());
                    report.problems.push((id.clone(), e));
                }
            }
        }

        // Lockfile: write the resolved set; refuse to change it when frozen.
        if let Some(dir) = self.project_dir.clone().filter(|_| !self.read_only) {
            let lock = PluginLock {
                lock_version: 1,
                engine: ENGINE_VERSION.to_string(),
                target: self.target.as_str().to_string(),
                plugins: resolution
                    .order
                    .iter()
                    .filter_map(|id| self.index_of(id))
                    .map(|i| {
                        let m = &self.entries[i].manifest;
                        LockEntry {
                            id: m.id.clone(),
                            version: m.version.clone(),
                            kind: m.kind.as_str().to_string(),
                            manifest_sha256: manifest_digest(m),
                        }
                    })
                    .collect(),
            };
            let previous = PluginLock::load(&dir);
            if previous.as_ref() != Some(&lock) {
                if self.settings.frozen_lock && previous.is_some() {
                    report.problems.push((
                        "(lockfile)".to_string(),
                        "resolution differs from aether-plugins.lock and the project is frozen".to_string(),
                    ));
                } else if lock.save(&dir).is_ok() {
                    report.lock_written = true;
                }
            }
        }
        report
    }

    /// Create the runtime for entry `i`. On success registrations are integrated.
    fn activate_entry(&mut self, i: usize) -> Result<(), String> {
        let manifest = self.entries[i].manifest.clone();
        let perms = self.effective_perms(&manifest);
        let call = PluginCallCtx::new(&manifest.id, perms, self.shared.clone());
        self.shared.take_pending(); // drop stale registrations from a previous failed attempt
        match &self.entries[i].source {
            Source::Static => {
                let mut plugin = self.entries[i].static_plugin.take().ok_or("static plugin instance missing")?;
                let result = {
                    let mut ctx = PluginContext::new(&call);
                    catch_unwind(AssertUnwindSafe(|| plugin.build(&mut ctx)))
                };
                let status = plugin.status();
                self.entries[i].static_plugin = Some(plugin);
                match result {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        self.discard_pending(&manifest.id);
                        return Err(format!("build failed: {e}"));
                    }
                    Err(p) => {
                        self.discard_pending(&manifest.id);
                        return Err(format!("build panicked: {}", panic_text(p)));
                    }
                }
                self.entries[i].static_call = Some(call);
                self.entries[i].status_text = status;
            }
            Source::Native { dir, lib } => {
                let (lib, dir) = (lib.clone(), dir.clone());
                let expected = self.expected_digest(i, dir.as_deref(), &lib);
                if let Err(e) = &self.entries[i].signature {
                    return Err(e.clone());
                }
                let opened = OpenedLibrary::open(&lib, expected.as_deref())?;
                if opened.meta.id != manifest.id {
                    return Err(format!(
                        "library reports id '{}' but its manifest says '{}'",
                        opened.meta.id, manifest.id
                    ));
                }
                let stamp = opened.stamp;
                let native = opened.instantiate(call);
                self.entries[i].status_text = native.status();
                self.entries[i].native = Some(native);
                self.entries[i].stamp = stamp;
            }
        }
        self.drain_registrations();
        self.entries[i].state = PluginState::Active;
        Ok(())
    }

    fn expected_digest(&self, i: usize, dir: Option<&Path>, lib: &Path) -> Option<String> {
        let dir = dir?;
        let rel = lib.strip_prefix(dir).ok()?.to_string_lossy().replace('\\', "/");
        match &self.entries[i].signature {
            Ok((SignatureStatus::Signed { .. }, files)) => files.get(&rel).cloned(),
            _ => None,
        }
    }

    fn discard_pending(&mut self, plugin: &str) {
        for r in self.shared.take_pending() {
            let key = match &r {
                Registration::System { plugin: p, desc, .. } => format!("system:{p}::{}", desc.name),
                Registration::Tool { name, .. } => format!("tool:{name}"),
                Registration::Importer { extension, .. } => format!("importer:{extension}"),
            };
            self.shared.release_name(&key);
        }
        let _ = plugin;
    }

    /// Move registrations queued by plugins into the registry's tables.
    fn drain_registrations(&mut self) {
        for r in self.shared.take_pending() {
            match r {
                Registration::System { plugin, desc, imp } => {
                    self.note_claim(&plugin, format!("system:{plugin}::{}", desc.name));
                    self.seq += 1;
                    self.systems.push(SystemRec { plugin, desc, imp, seq: self.seq });
                    self.system_order_dirty = true;
                }
                Registration::Tool { plugin, name, description, imp } => {
                    self.note_claim(&plugin, format!("tool:{name}"));
                    self.tools.push(ToolRec { plugin, name, description, imp });
                }
                Registration::Importer { plugin, extension, imp } => {
                    self.note_claim(&plugin, format!("importer:{extension}"));
                    self.importers.push(ImporterRec { plugin, extension, imp });
                }
            }
        }
    }

    fn note_claim(&mut self, plugin: &str, key: String) {
        if let Some(i) = self.index_of(plugin) {
            self.entries[i].claimed.push(key);
        }
    }

    fn remove_registrations(&mut self, plugin: &str) {
        self.systems.retain(|s| s.plugin != plugin);
        self.tools.retain(|t| t.plugin != plugin);
        self.importers.retain(|im| im.plugin != plugin);
        self.system_order_dirty = true;
        if let Some(i) = self.index_of(plugin) {
            for key in std::mem::take(&mut self.entries[i].claimed) {
                self.shared.release_name(&key);
            }
        }
    }

    /// Stop one plugin: drop its registrations, run its shutdown, free its library.
    fn deactivate_entry(&mut self, i: usize) {
        let id = self.entries[i].manifest.id.clone();
        self.remove_registrations(&id);
        let e = &mut self.entries[i];
        if let Some(mut n) = e.native.take() {
            n.shutdown();
        }
        if let (Some(p), Some(call)) = (e.static_plugin.as_mut(), e.static_call.take()) {
            call.faulted.store(true, Ordering::Relaxed);
            let _ = catch_unwind(AssertUnwindSafe(|| p.shutdown()));
        }
        self.active_order.retain(|a| a != &id);
    }

    /// Active plugins that (transitively) depend on `id`, deepest dependents first.
    fn dependents_of(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut frontier = vec![id.to_string()];
        while let Some(cur) = frontier.pop() {
            for e in &self.entries {
                if !matches!(e.state, PluginState::Active) || out.contains(&e.manifest.id) || e.manifest.id == id {
                    continue;
                }
                if e.manifest.dependencies.contains_key(&cur) {
                    out.push(e.manifest.id.clone());
                    frontier.push(e.manifest.id.clone());
                }
            }
        }
        // Reverse activation order so dependents shut down before what they depend on.
        let order = self.active_order.clone();
        out.sort_by_key(|d| std::cmp::Reverse(order.iter().position(|a| a == d).unwrap_or(0)));
        out
    }

    // ---- enable / disable --------------------------------------------------------------------

    /// Enable or disable a plugin for the project (persisted), activating or stopping it and
    /// everything that depends on it.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<ActivationReport, String> {
        let Some(i) = self.index_of(id) else {
            return Err(format!("unknown plugin '{id}'"));
        };
        self.settings.set_enabled(id, enabled);
        self.persist_settings()?;
        if enabled {
            if matches!(self.entries[i].state, PluginState::Inactive | PluginState::Blocked(_) | PluginState::Failed(_)) {
                self.entries[i].state = PluginState::Discovered;
            }
            return Ok(self.activate());
        }
        for dep in self.dependents_of(id) {
            if let Some(j) = self.index_of(&dep) {
                self.deactivate_entry(j);
                self.entries[j].state = PluginState::Blocked(format!("dependency '{id}' was disabled"));
            }
        }
        if matches!(self.entries[i].state, PluginState::Active) {
            self.deactivate_entry(i);
        }
        self.entries[i].state = PluginState::Inactive;
        Ok(ActivationReport::default())
    }

    /// Change what the project grants a plugin (`None` = everything it declares). Takes effect
    /// immediately for plugins that are already running.
    pub fn set_grants(&mut self, id: &str, grants: Option<Vec<String>>) -> Result<(), String> {
        let Some(i) = self.index_of(id) else {
            return Err(format!("unknown plugin '{id}'"));
        };
        if let Some(g) = &grants {
            PermissionSet::from_strings(g)?;
        }
        self.settings.set_grants(id, grants);
        self.persist_settings()?;
        let perms = self.effective_perms(&self.entries[i].manifest);
        if let Some(call) = self.entries[i].call_ctx() {
            if let Ok(mut p) = call.perms.write() {
                *p = perms;
            }
        }
        Ok(())
    }

    // ---- ticking -----------------------------------------------------------------------------

    fn refresh_system_order(&mut self) {
        if !self.system_order_dirty {
            return;
        }
        let rank = |id: &str| self.active_order.iter().position(|a| a == id).unwrap_or(usize::MAX);
        let names: Vec<String> = self.systems.iter().map(|s| format!("{}::{}", s.plugin, s.desc.name)).collect();
        let keys: Vec<OrderKey<'_>> = self
            .systems
            .iter()
            .enumerate()
            .map(|(n, s)| OrderKey {
                phase: s.desc.phase,
                plugin_rank: rank(&s.plugin),
                seq: s.seq,
                full_name: &names[n],
                after: s
                    .desc
                    .after
                    .iter()
                    .map(|a| if a.contains("::") { a.clone() } else { format!("{}::{a}", s.plugin) })
                    .collect(),
            })
            .collect();
        let (order, problems) = order_systems(&keys);
        self.system_order = order;
        self.ordering_problems = problems;
        self.system_order_dirty = false;
    }

    /// Run every active plugin for one frame: registered systems in order (phase, dependency
    /// order, registration order), then native per-plugin tick hooks. A plugin whose system or
    /// tick faults (error return or panic) is disabled; the others keep running.
    pub fn tick(&mut self, dt: f32, world: &mut dyn PluginWorld) {
        if self.active_order.is_empty() {
            return;
        }
        self.refresh_system_order();
        let shared = self.shared.clone();
        let (_window, raw) = shared.open_world(world);
        let mut faulted: Vec<(String, String)> = Vec::new();
        let order = self.system_order.clone();
        for idx in order {
            let Some(rec) = self.systems.get_mut(idx) else { continue };
            if faulted.iter().any(|(p, _)| p == &rec.plugin) {
                continue;
            }
            let plugin = rec.plugin.clone();
            let name = rec.desc.name.clone();
            let result = match &mut rec.imp {
                SystemImpl::Rust(f) => {
                    let mut ctx = SystemCtx::new(dt, &plugin, raw);
                    match catch_unwind(AssertUnwindSafe(|| f(&mut ctx))) {
                        Ok(r) => r,
                        Err(p) => Err(format!("panic: {}", panic_text(p))),
                    }
                }
                SystemImpl::Native { cb, user } => {
                    let rc = unsafe { cb(user.0, dt) };
                    if rc == 0 {
                        Ok(())
                    } else {
                        Err(format!("fault code {rc}"))
                    }
                }
            };
            if let Err(e) = result {
                faulted.push((plugin, format!("system '{name}' faulted: {e}")));
            }
        }
        for e in &mut self.entries {
            if !matches!(e.state, PluginState::Active) || faulted.iter().any(|(p, _)| p == &e.manifest.id) {
                continue;
            }
            e.ticks = e.ticks.saturating_add(1);
            if let Some(n) = e.native.as_mut() {
                if let Err(err) = n.tick(dt) {
                    faulted.push((e.manifest.id.clone(), err));
                    continue;
                }
                e.status_text = n.status();
            } else if let Some(p) = e.static_plugin.as_ref() {
                let st = p.status();
                if !st.is_empty() {
                    e.status_text = st;
                }
            }
            if let Some(c) = e.call_ctx() {
                e.denied_total = c.denied.load(Ordering::Relaxed);
            }
        }
        drop(_window);
        self.drain_registrations();
        for (id, why) in faulted {
            self.fault_plugin(&id, why);
        }
    }

    /// Disable a plugin that misbehaved and record why (named in the fault report).
    fn fault_plugin(&mut self, id: &str, why: String) {
        let Some(i) = self.index_of(id) else { return };
        if let Some(c) = self.entries[i].call_ctx() {
            c.faulted.store(true, Ordering::Relaxed);
        }
        for dep in self.dependents_of(id) {
            if let Some(j) = self.index_of(&dep) {
                self.deactivate_entry(j);
                self.entries[j].state = PluginState::Blocked(format!("dependency '{id}' faulted"));
            }
        }
        self.deactivate_entry(i);
        self.entries[i].state = PluginState::Failed(why.clone());
        self.shared.push_log(id, 3, format!("plugin disabled after fault: {why}"));
        self.faults.push((id.to_string(), why));
    }

    /// `(plugin id, description)` of every fault since startup, for crash/bug reports.
    pub fn faults(&self) -> &[(String, String)] {
        &self.faults
    }

    // ---- hot reload --------------------------------------------------------------------------

    /// Hot-reload one plugin, preserving its private state across the swap through the plugin's
    /// own `save_state`/`load_state`. Native plugins load the rebuilt library; static plugins
    /// re-run `build`. If the new build fails to load, the previous build is restored.
    pub fn reload(&mut self, id: &str, world: Option<&mut dyn PluginWorld>) -> Result<ReloadReport, String> {
        let Some(i) = self.index_of(id) else {
            return Err(format!("unknown plugin '{id}'"));
        };
        if !matches!(self.entries[i].state, PluginState::Active) {
            return Err(format!("plugin '{id}' is not active ({})", self.entries[i].state.label()));
        }
        let started = Instant::now();
        let shared = self.shared.clone();
        let window = world.map(|w| shared.open_world(w).0);
        let result = match self.entries[i].source {
            Source::Native { .. } => self.reload_native(i, started),
            Source::Static => self.reload_static(i, started),
        };
        drop(window);
        result
    }

    fn reload_native(&mut self, i: usize, started: Instant) -> Result<ReloadReport, String> {
        let Source::Native { dir, lib } = &self.entries[i].source else { unreachable!() };
        let (dir, lib) = (dir.clone(), lib.clone());
        let id = self.entries[i].manifest.id.clone();
        // A signed package must still verify after the rebuild; unsigned dev plugins just reload.
        if dir.is_some() && !matches!(self.entries[i].signature, Ok((SignatureStatus::Unsigned, _))) {
            let sig = verify_package(dir.as_deref().unwrap_or(Path::new(".")), &self.settings.trusted_keys)?;
            self.entries[i].signature = Ok(sig);
        }
        let expected = self.expected_digest(i, dir.as_deref(), &lib);
        let Some(old) = self.entries[i].native.as_ref() else {
            return Err(format!("plugin '{id}' has no loaded library"));
        };
        let old_build = old.meta.version.clone();
        let blob = old.save_state();
        let backup = old.backup_copy();
        self.remove_registrations(&id);
        if let Some(mut n) = self.entries[i].native.take() {
            n.shutdown();
        }
        self.shared.take_pending();

        let manifest = self.entries[i].manifest.clone();
        let attempt = (|| -> Result<NativePlugin, String> {
            let opened = OpenedLibrary::open(&lib, expected.as_deref())?;
            if opened.meta.id != manifest.id {
                return Err(format!("rebuilt library reports id '{}' but the manifest says '{}'", opened.meta.id, manifest.id));
            }
            self.entries[i].stamp = opened.stamp;
            let call = PluginCallCtx::new(&id, self.effective_perms(&manifest), self.shared.clone());
            Ok(opened.instantiate(call))
        })();

        let (mut native, failure) = match attempt {
            Ok(n) => (n, None),
            Err(e) => {
                // Roll back to the previous build so the plugin keeps running.
                self.shared.take_pending();
                self.discard_claims(i);
                let restored = backup.as_deref().and_then(|b| {
                    let opened = OpenedLibrary::open(b, None).ok()?;
                    let call = PluginCallCtx::new(&id, self.effective_perms(&manifest), self.shared.clone());
                    Some(opened.instantiate(call))
                });
                match restored {
                    Some(n) => (n, Some(e)),
                    None => {
                        if let Some(b) = &backup {
                            let _ = std::fs::remove_file(b);
                        }
                        self.entries[i].state = PluginState::Failed(format!("reload failed and rollback failed: {e}"));
                        self.active_order.retain(|a| a != &id);
                        return Err(format!("reload of '{id}' failed: {e}"));
                    }
                }
            }
        };
        if let Some(b) = &backup {
            let _ = std::fs::remove_file(b);
        }
        let mut restored = false;
        if let Some(blob) = &blob {
            match native.load_state(blob) {
                Ok(()) => restored = native.has_state_hooks(),
                Err(e) => self.shared.push_log(&id, 2, format!("state restore failed: {e}")),
            }
        }
        let new_build = native.meta.version.clone();
        self.entries[i].status_text = native.status();
        self.entries[i].native = Some(native);
        self.drain_registrations();
        if failure.is_none() {
            self.entries[i].reload_count += 1;
        }
        let micros = started.elapsed().as_micros() as u64;
        self.entries[i].last_reload_micros = micros;
        match failure {
            None => Ok(ReloadReport {
                id,
                micros,
                state_bytes: blob.as_ref().map(Vec::len),
                state_restored: restored,
                old_build,
                new_build,
            }),
            Some(e) => Err(format!("reload of '{id}' failed ({e}); the previous build was restored")),
        }
    }

    fn discard_claims(&mut self, i: usize) {
        for key in std::mem::take(&mut self.entries[i].claimed) {
            self.shared.release_name(&key);
        }
    }

    fn reload_static(&mut self, i: usize, started: Instant) -> Result<ReloadReport, String> {
        let id = self.entries[i].manifest.id.clone();
        let blob = self.entries[i].static_plugin.as_ref().and_then(|p| p.save_state());
        self.deactivate_entry(i);
        self.activate_entry(i).inspect_err(|e| {
            self.entries[i].state = PluginState::Failed(e.clone());
        })?;
        self.active_order.push(id.clone());
        let mut restored = false;
        if let (Some(blob), Some(p)) = (&blob, self.entries[i].static_plugin.as_mut()) {
            restored = p.load_state(blob).is_ok();
        }
        self.entries[i].reload_count += 1;
        let micros = started.elapsed().as_micros() as u64;
        self.entries[i].last_reload_micros = micros;
        let build = self.entries[i].manifest.version.clone();
        Ok(ReloadReport { id, micros, state_bytes: blob.as_ref().map(Vec::len), state_restored: restored, old_build: build.clone(), new_build: build })
    }

    /// Reload every active native plugin whose library file changed on disk.
    pub fn poll_hot_reloads(&mut self) -> Vec<Result<ReloadReport, String>> {
        let mut changed = Vec::new();
        for e in &self.entries {
            if !matches!(e.state, PluginState::Active) {
                continue;
            }
            if let Source::Native { lib, .. } = &e.source {
                let now = file_stamp(lib);
                if now.is_some() && now != e.stamp {
                    changed.push(e.manifest.id.clone());
                }
            }
        }
        let mut out = Vec::new();
        for id in changed {
            let r = self.reload(&id, None);
            if r.is_err() {
                // Do not retry the same broken build every frame.
                if let Some(i) = self.index_of(&id) {
                    if let Source::Native { lib, .. } = &self.entries[i].source {
                        self.entries[i].stamp = file_stamp(lib);
                    }
                }
            }
            out.push(r);
        }
        out
    }

    // ---- shutdown ----------------------------------------------------------------------------

    /// Shut everything down in reverse activation order.
    pub fn shutdown(&mut self) {
        let order: Vec<String> = self.active_order.iter().rev().cloned().collect();
        for id in order {
            if let Some(i) = self.index_of(&id) {
                self.deactivate_entry(i);
                self.entries[i].state = PluginState::Discovered;
            }
        }
        self.active_order.clear();
    }

    /// Unload and forget one plugin (and anything depending on it).
    pub fn unload(&mut self, id: &str) -> bool {
        let Some(i) = self.index_of(id) else { return false };
        for dep in self.dependents_of(id) {
            if let Some(j) = self.index_of(&dep) {
                self.deactivate_entry(j);
                self.entries[j].state = PluginState::Blocked(format!("dependency '{id}' was unloaded"));
            }
        }
        self.deactivate_entry(i);
        self.entries.remove(i);
        true
    }

    // ---- tools, importers, queries -----------------------------------------------------------

    /// Tools registered by active plugins.
    pub fn tools(&self) -> Vec<ToolInfo> {
        self.tools
            .iter()
            .map(|t| ToolInfo { name: t.name.clone(), description: t.description.clone(), plugin: t.plugin.clone() })
            .collect()
    }

    pub fn importers(&self) -> Vec<ImporterInfo> {
        self.importers.iter().map(|i| ImporterInfo { extension: i.extension.clone(), plugin: i.plugin.clone() }).collect()
    }

    /// Registered systems in the order they run.
    pub fn systems(&mut self) -> Vec<SystemInfo> {
        self.refresh_system_order();
        self.system_order
            .iter()
            .map(|&i| {
                let s = &self.systems[i];
                SystemInfo { plugin: s.plugin.clone(), name: s.desc.name.clone(), phase: s.desc.phase }
            })
            .collect()
    }

    pub fn ordering_problems(&self) -> &[String] {
        &self.ordering_problems
    }

    /// Run a plugin-registered tool with JSON argument text; returns the tool's result text.
    pub fn call_tool(&mut self, name: &str, args_json: &str, world: Option<&mut dyn PluginWorld>) -> Result<String, String> {
        let Some(idx) = self.tools.iter().position(|t| t.name == name) else {
            return Err(format!("no plugin tool named '{name}'"));
        };
        let plugin = self.tools[idx].plugin.clone();
        let shared = self.shared.clone();
        let window = world.map(|w| shared.open_world(w).0);
        shared.clear_output();
        let result = match &mut self.tools[idx].imp {
            ToolImpl::Rust(f) => match catch_unwind(AssertUnwindSafe(|| f(args_json))) {
                Ok(r) => r,
                Err(p) => Err(format!("panic: {}", panic_text(p))),
            },
            ToolImpl::Native { cb, user } => {
                let rc = unsafe { cb(user.0, args_json.as_ptr(), args_json.len()) };
                let out = String::from_utf8_lossy(&shared.take_output()).into_owned();
                if rc == 0 {
                    Ok(out)
                } else {
                    Err(format!("tool '{name}' returned error code {rc}{}", if out.is_empty() { String::new() } else { format!(": {out}") }))
                }
            }
        };
        drop(window);
        self.drain_registrations();
        if let Some(i) = self.index_of(&plugin) {
            if let Some(c) = self.entries[i].call_ctx() {
                self.entries[i].denied_total = c.denied.load(Ordering::Relaxed);
            }
        }
        result
    }

    /// Import `data` (named `path`) with the importer registered for its extension.
    pub fn import_asset(&mut self, path: &str, data: &[u8], world: Option<&mut dyn PluginWorld>) -> Result<Vec<u8>, String> {
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let Some(idx) = self.importers.iter().position(|i| i.extension == ext) else {
            return Err(format!("no plugin importer for '.{ext}'"));
        };
        let shared = self.shared.clone();
        let window = world.map(|w| shared.open_world(w).0);
        shared.clear_output();
        let result = match &mut self.importers[idx].imp {
            ImporterImpl::Rust(f) => match catch_unwind(AssertUnwindSafe(|| f(path, data))) {
                Ok(r) => r,
                Err(p) => Err(format!("panic: {}", panic_text(p))),
            },
            ImporterImpl::Native { cb, user } => {
                let rc = unsafe { cb(user.0, path.as_ptr(), path.len(), data.as_ptr(), data.len()) };
                let out = shared.take_output();
                if rc == 0 {
                    Ok(out)
                } else {
                    Err(format!("importer for '.{ext}' returned error code {rc}"))
                }
            }
        };
        drop(window);
        self.drain_registrations();
        result
    }

    /// Recent plugin log lines.
    pub fn logs(&self) -> Vec<LogEntry> {
        self.shared.recent_logs()
    }

    pub fn resource(&self, plugin_id: &str, key: &str) -> Option<serde_json::Value> {
        // Resources are written through `PluginContext::set_resource`; expose them for tools/UI.
        let call = PluginCallCtx::new(plugin_id, PermissionSet::new(), self.shared.clone());
        PluginContext::new(&call).resource(plugin_id, key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Ids of active plugins in activation (dependency) order.
    pub fn active_ids(&self) -> Vec<String> {
        self.active_order.clone()
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.entries
            .iter()
            .map(|e| {
                let declared = e.manifest.declared_permissions().unwrap_or_default();
                let granted = declared.intersect(&match self.settings.grants_for(&e.manifest.id) {
                    Some(g) => PermissionSet::from_strings(g).unwrap_or_default(),
                    None => declared.clone(),
                });
                let (abi, author, mask) = match &e.native {
                    Some(n) => (n.meta.abi_version, n.meta.author.clone(), n.meta.capabilities_mask),
                    None => (
                        e.manifest.abi.unwrap_or(AETHER_PLUGIN_ABI_VERSION),
                        e.manifest.authors.join(", "),
                        declared.to_legacy_mask(),
                    ),
                };
                let source_path = match &e.source {
                    Source::Static => None,
                    Source::Native { lib, .. } => Some(lib.display().to_string()),
                };
                PluginInfo {
                    id: e.manifest.id.clone(),
                    display_name: e.manifest.display_name.clone().unwrap_or_else(|| e.manifest.id.clone()),
                    version: e.manifest.version.clone(),
                    author: if author.is_empty() { e.manifest.authors.join(", ") } else { author },
                    tier: e.manifest.kind.as_str().to_string(),
                    abi_version: abi,
                    declared: declared.to_strings(),
                    granted: granted.to_strings(),
                    capabilities_mask: mask,
                    enabled: self.settings.is_enabled(&e.manifest.id),
                    state: e.state.label().to_string(),
                    state_detail: e.state.detail(),
                    dependencies: e.manifest.dependencies.keys().cloned().collect(),
                    signature: match &e.signature {
                        Ok((s, _)) => s.label(),
                        Err(_) => "invalid".to_string(),
                    },
                    ticks_executed: e.ticks,
                    source_path,
                    reload_count: e.reload_count,
                    last_reload_micros: e.last_reload_micros,
                    status_text: e.status_text.clone(),
                    denied_calls: e.call_ctx().map_or(e.denied_total, |c| c.denied.load(Ordering::Relaxed)),
                    systems: self.systems.iter().filter(|s| s.plugin == e.manifest.id).count(),
                    tools: self.tools.iter().filter(|t| t.plugin == e.manifest.id).count(),
                }
            })
            .collect()
    }
}

impl Drop for PluginRegistry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn is_native_library(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["dll", "so", "dylib"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::manifest::DepSpec;
    use crate::plugin::sched::SystemPhase;
    use crate::world_doc::UnifiedScene;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<String>>>;

    /// Static test plugin that records its lifecycle and can register a system and a tool.
    struct Probe {
        manifest: PluginManifest,
        log: Log,
        fault_on_tick: bool,
        counter: u32,
    }

    fn probe(id: &str, deps: &[(&str, &str)], caps: &[&str], log: &Log) -> Probe {
        let mut m = PluginManifest::new_static(id, "1.0.0");
        m.capabilities = caps.iter().map(|s| s.to_string()).collect();
        for (d, v) in deps {
            m.dependencies.insert(d.to_string(), DepSpec::Simple(v.to_string()));
        }
        Probe { manifest: m, log: log.clone(), fault_on_tick: false, counter: 0 }
    }

    impl AetherPlugin for Probe {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }

        fn build(&mut self, ctx: &mut PluginContext<'_>) -> Result<(), String> {
            let id = self.manifest.id.clone();
            self.log.lock().unwrap().push(format!("init:{id}"));
            let log = self.log.clone();
            let fault = self.fault_on_tick;
            let sys_id = id.clone();
            ctx.add_system(SystemDesc::new("tick", SystemPhase::Update), move |c| {
                if fault {
                    return Err("boom".to_string());
                }
                log.lock().unwrap().push(format!("tick:{sys_id}"));
                let n = c.world().entity_count();
                c.world().set_scalar(&format!("{sys_id}.seen"), n as f64);
                Ok(())
            })?;
            let tool_id = id.clone();
            ctx.add_tool(&format!("{id}.hello"), "says hello", move |args| Ok(format!("{{\"from\":\"{tool_id}\",\"args\":{args}}}")))
        }

        fn save_state(&self) -> Option<Vec<u8>> {
            Some(self.counter.to_le_bytes().to_vec())
        }

        fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
            self.counter = u32::from_le_bytes(data.try_into().map_err(|_| "bad state")?);
            Ok(())
        }

        fn status(&self) -> String {
            format!("counter={}", self.counter)
        }

        fn shutdown(&mut self) {
            self.log.lock().unwrap().push(format!("shutdown:{}", self.manifest.id));
        }
    }

    const ALL_CAPS: [&str; 4] = ["systems.register", "tools.register", "world.read", "world.write"];

    fn new_log() -> Log {
        Arc::new(Mutex::new(Vec::new()))
    }

    #[test]
    fn static_plugins_init_in_dependency_order_tick_and_shutdown_in_reverse() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        // Registered in the "wrong" order on purpose.
        reg.add_static(Box::new(probe("game.top", &[("game.mid", "^1")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("game.mid", &[("game.base", "^1")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("game.base", &[], &ALL_CAPS, &log))).unwrap();
        let report = reg.activate();
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.activated, vec!["game.base", "game.mid", "game.top"]);

        let mut scene = UnifiedScene::new("t");
        scene.spawn("a");
        scene.spawn("b");
        reg.tick(1.0 / 60.0, &mut scene);
        reg.tick(1.0 / 60.0, &mut scene);
        let seen: Vec<String> = log.lock().unwrap().iter().filter(|l| l.starts_with("tick:")).cloned().collect();
        assert_eq!(
            seen,
            ["tick:game.base", "tick:game.mid", "tick:game.top", "tick:game.base", "tick:game.mid", "tick:game.top"]
        );
        // Plugins really wrote scene data through the host API.
        assert_eq!(scene.get_scalar("game.base.seen"), Some(2.0));
        assert!(reg.list().iter().all(|p| p.ticks_executed == 2 && p.state == "active"));

        reg.shutdown();
        let all = log.lock().unwrap().clone();
        let tail: Vec<&str> = all.iter().rev().take(3).map(String::as_str).collect();
        assert_eq!(tail, vec!["shutdown:game.base", "shutdown:game.mid", "shutdown:game.top"]);
    }

    #[test]
    fn missing_incompatible_and_cyclic_dependencies_block_only_the_culprits() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        reg.add_static(Box::new(probe("ok.plugin", &[], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("needs.ghost", &[("ghost", "^1")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("needs.old", &[("ok.plugin", "^9")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("cycle.a", &[("cycle.b", "*")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("cycle.b", &[("cycle.a", "*")], &ALL_CAPS, &log))).unwrap();
        let report = reg.activate();
        assert_eq!(report.activated, vec!["ok.plugin"]);
        let info = reg.list();
        let state = |id: &str| info.iter().find(|p| p.id == id).unwrap().clone();
        assert!(state("needs.ghost").state_detail.contains("missing dependency"), "{:?}", state("needs.ghost"));
        assert!(state("needs.old").state_detail.contains("incompatible versions of 'ok.plugin'"));
        assert!(state("cycle.a").state_detail.contains("dependency cycle"));
        assert!(state("cycle.b").state_detail.contains("dependency cycle"));
        assert_eq!(state("ok.plugin").state, "active");
    }

    #[test]
    fn capability_enforcement_refuses_calls_without_permission() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        // Declares registration + read but NOT world.write; its system tries to write.
        let mut p = probe("limited", &[], &["systems.register", "tools.register", "world.read"], &log);
        p.manifest.capabilities.push("world.read".into());
        reg.add_static(Box::new(p)).unwrap();
        // Declares no tools.register at all: build must fail with a clear message.
        reg.add_static(Box::new(probe("no.tools", &[], &["systems.register"], &log))).unwrap();
        let report = reg.activate();
        assert!(report.problems.iter().any(|(id, why)| id == "no.tools" && why.contains("lacks capability 'tools.register'")), "{:?}", report.problems);

        // The static system's write goes through PluginWorld directly (static plugins are trusted
        // code), but registrations are enforced; native write refusal is tested in the SDK suite.
        let info = reg.list();
        assert_eq!(info.iter().find(|p| p.id == "no.tools").unwrap().state, "failed");
        assert_eq!(info.iter().find(|p| p.id == "limited").unwrap().state, "active");

        // Revoking a grant at runtime: re-grant nothing, the plugin cannot register again.
        reg.set_grants("limited", Some(vec!["world.read".into()])).unwrap();
        let granted = reg.list().into_iter().find(|p| p.id == "limited").unwrap().granted;
        assert_eq!(granted, vec!["world.read"]);
    }

    #[test]
    fn faulting_plugin_is_isolated_disabled_and_named() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        let mut bad = probe("bad.plugin", &[], &ALL_CAPS, &log);
        bad.fault_on_tick = true;
        reg.add_static(Box::new(bad)).unwrap();
        reg.add_static(Box::new(probe("dependent", &[("bad.plugin", "*")], &ALL_CAPS, &log))).unwrap();
        reg.add_static(Box::new(probe("bystander", &[], &ALL_CAPS, &log))).unwrap();
        reg.activate();
        let mut scene = UnifiedScene::new("t");
        reg.tick(0.016, &mut scene);
        reg.tick(0.016, &mut scene);
        let info = reg.list();
        let by = |id: &str| info.iter().find(|p| p.id == id).unwrap().clone();
        assert_eq!(by("bad.plugin").state, "failed");
        assert!(by("bad.plugin").state_detail.contains("boom"));
        assert_eq!(by("dependent").state, "blocked");
        assert_eq!(by("bystander").state, "active");
        assert_eq!(by("bystander").ticks_executed, 2);
        assert_eq!(reg.faults().len(), 1);
        assert_eq!(reg.faults()[0].0, "bad.plugin");
    }

    #[test]
    fn enable_disable_persists_in_project_and_writes_lock() {
        let dir = std::env::temp_dir().join(format!("aether_reg_proj_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = new_log();
        let build = |log: &Log| {
            let mut reg = PluginRegistry::new(PluginTarget::Editor);
            reg.set_project_dir(&dir).unwrap();
            reg.add_static(Box::new(probe("lib.core", &[], &ALL_CAPS, log))).unwrap();
            reg.add_static(Box::new(probe("feature.x", &[("lib.core", "^1")], &ALL_CAPS, log))).unwrap();
            reg
        };
        let mut reg = build(&log);
        let report = reg.activate();
        assert!(report.lock_written && report.activated.len() == 2);
        assert!(dir.join("aether-plugins.lock").is_file());

        // Disabling the library also stops what depends on it, and is saved in the project.
        reg.set_enabled("lib.core", false).unwrap();
        let info = reg.list();
        assert_eq!(info.iter().find(|p| p.id == "lib.core").unwrap().state, "disabled");
        assert_eq!(info.iter().find(|p| p.id == "feature.x").unwrap().state, "blocked");
        drop(reg);

        // A fresh session reads the project and keeps it disabled.
        let mut reg2 = build(&log);
        let report = reg2.activate();
        assert!(report.activated.is_empty(), "{report:?}");
        assert!(!reg2.list().iter().find(|p| p.id == "lib.core").unwrap().enabled);
        reg2.set_enabled("lib.core", true).unwrap();
        assert!(reg2.list().iter().all(|p| p.state == "active"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tools_and_importers_are_registered_and_callable() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        reg.add_static(Box::new(probe("tool.plugin", &[], &ALL_CAPS, &log))).unwrap();
        reg.activate();
        assert_eq!(reg.tools()[0].name, "tool.plugin.hello");
        let out = reg.call_tool("tool.plugin.hello", "{\"x\":1}", None).unwrap();
        assert_eq!(out, "{\"from\":\"tool.plugin\",\"args\":{\"x\":1}}");
        assert!(reg.call_tool("nope", "{}", None).is_err());
        // Tools disappear with the plugin.
        reg.set_enabled("tool.plugin", false).unwrap();
        assert!(reg.tools().is_empty());
    }

    #[test]
    fn static_reload_preserves_state_and_target_gating_hides_editor_plugins() {
        let log = new_log();
        let mut reg = PluginRegistry::new(PluginTarget::DedicatedServer);
        let mut editor_only = probe("editor.only", &[], &ALL_CAPS, &log);
        editor_only.manifest.modules[0].kind = ModuleKind::Editor;
        reg.add_static(Box::new(editor_only)).unwrap();
        let mut keep = probe("keeper", &[], &ALL_CAPS, &log);
        keep.counter = 41;
        reg.add_static(Box::new(keep)).unwrap();
        reg.activate();
        let info = reg.list();
        assert_eq!(info.iter().find(|p| p.id == "editor.only").unwrap().state, "not for this target");
        let report = reg.reload("keeper", None).unwrap();
        assert!(report.state_restored && report.state_bytes == Some(4));
        assert_eq!(reg.list().iter().find(|p| p.id == "keeper").unwrap().status_text, "counter=41");
    }

    #[test]
    fn unsigned_native_plugin_is_blocked_unless_project_allows_it() {
        let dir = std::env::temp_dir().join(format!("aether_unsigned_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plug = dir.join("plugins/com.test.native");
        std::fs::create_dir_all(&plug).unwrap();
        std::fs::write(
            plug.join(MANIFEST_FILE),
            r#"{"id":"com.test.native","version":"1.0.0","kind":"native",
                "modules":[{"name":"runtime","kind":"runtime","entry":"bin/{platform}/missing"}]}"#,
        )
        .unwrap();
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        let found = reg.discover_dir(&dir.join("plugins"));
        assert_eq!(found, vec![Ok("com.test.native".to_string())]);
        let report = reg.activate();
        assert!(report.problems[0].1.contains("allow_unsigned"), "{:?}", report.problems);
        // Allowed: now it gets as far as trying to load the (missing) library, which fails clearly.
        let mut settings = ProjectPluginSettings::default();
        settings.allow_unsigned = true;
        reg.set_settings(settings);
        let report = reg.activate();
        assert!(report.problems[0].1.contains("plugin path"), "{:?}", report.problems);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
