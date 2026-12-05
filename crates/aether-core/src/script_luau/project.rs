use super::ScriptError;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, RwLock};

const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_PROJECT_BYTES: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 1024;

pub(super) type Sources = Arc<RwLock<BTreeMap<String, Arc<str>>>>;

/// Immutable inputs to a runtime, indexed by slash-separated paths under its script folder.
#[derive(Default)]
pub struct ScriptProject {
    sources: BTreeMap<String, Arc<str>>,
}

impl ScriptProject {
    pub fn from_sources<P, S>(files: impl IntoIterator<Item = (P, S)>) -> Result<Self, ScriptError>
    where
        P: AsRef<str>,
        S: Into<Arc<str>>,
    {
        let mut project = Self::default();
        for (path, source) in files {
            project.add(path.as_ref(), source.into())?;
        }
        Ok(project)
    }

    /// Take a host-side source snapshot. Script execution never opens a file.
    pub fn from_directory(root: impl AsRef<Path>) -> Result<Self, ScriptError> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|err| project_io(".", err))?;
        let mut project = Self::default();
        project.scan(&root, &root, "")?;
        Ok(project)
    }

    fn scan(&mut self, root: &Path, directory: &Path, prefix: &str) -> Result<(), ScriptError> {
        for entry in fs::read_dir(directory).map_err(|err| project_io(prefix, err))? {
            let entry = entry.map_err(|err| project_io(prefix, err))?;
            let file_type = entry.file_type().map_err(|err| project_io(prefix, err))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let relative = format!("{prefix}{name}");
            if file_type.is_symlink() || (!file_type.is_dir() && !name.ends_with(".luau")) {
                continue;
            }
            module_path(&relative)?;
            let path = entry
                .path()
                .canonicalize()
                .map_err(|err| project_io(&relative, err))?;
            if !path.starts_with(root) {
                return Err(ScriptError::configuration(
                    &relative,
                    "script path escapes its project folder",
                ));
            }
            if file_type.is_dir() {
                self.scan(root, &path, &format!("{relative}/"))?;
            } else if file_type.is_file() {
                let mut source = String::new();
                File::open(path)
                    .and_then(|file| {
                        file.take(MAX_FILE_BYTES as u64 + 1)
                            .read_to_string(&mut source)
                    })
                    .map_err(|err| project_io(&relative, err))?;
                self.add(&relative, source.into())?;
            }
        }
        Ok(())
    }

    fn add(&mut self, path: &str, source: Arc<str>) -> Result<(), ScriptError> {
        let path = module_path(path)?;
        let previous = self.sources.get(&path).map(AsRef::as_ref);
        if previous.is_some() {
            return Err(ScriptError::configuration(&path, "duplicate script module"));
        }
        validate_replacement(&self.sources, &path, &source)?;
        self.sources.insert(path, source);
        Ok(())
    }

    pub(super) fn into_sources(self) -> Sources {
        Arc::new(RwLock::new(self.sources))
    }
}

pub(super) fn module_path(path: &str) -> Result<String, ScriptError> {
    let has_suffix = path.ends_with(".luau");
    let suffix_bytes = if has_suffix { 0 } else { ".luau".len() };
    if path.is_empty()
        || path.len() > 240 - suffix_bytes
        || path.split('/').any(|part| {
            part.is_empty()
                || part.starts_with('.')
                || !part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
    {
        return Err(ScriptError::configuration(
            "<module>",
            "expected a project-relative script path",
        ));
    }
    if has_suffix {
        Ok(path.to_owned())
    } else {
        Ok(format!("{path}.luau"))
    }
}

pub(super) fn validate_replacement(
    sources: &BTreeMap<String, Arc<str>>,
    path: &str,
    source: &str,
) -> Result<(), ScriptError> {
    if source.len() > MAX_FILE_BYTES {
        return Err(ScriptError::configuration(
            path,
            "script source exceeds the file size limit",
        ));
    }
    if (!sources.contains_key(path) && sources.len() >= MAX_FILES)
        || sources
            .iter()
            .filter(|(existing, _)| existing.as_str() != path)
            .map(|(_, source)| source.len())
            .sum::<usize>()
            + source.len()
            > MAX_PROJECT_BYTES
    {
        return Err(ScriptError::configuration(
            path,
            "script project exceeds the source capacity",
        ));
    }
    Ok(())
}

fn project_io(path: &str, error: std::io::Error) -> ScriptError {
    ScriptError::configuration(
        path,
        format!("cannot read script source ({})", error.kind()),
    )
}
