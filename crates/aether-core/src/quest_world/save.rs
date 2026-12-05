//! The one save hook: a section that can write itself to JSON and read itself back.
//!
//! A full save system only needs [`SaveSection`]; the envelope and file helpers here let the quest
//! systems be saved on their own until then.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::Path;

const MAX_SECTION_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// One independently versioned part of a save.
pub trait SaveSection {
    /// Stable key of this section inside a save.
    fn section_id(&self) -> &'static str;
    /// Version of the data `write_section` produces.
    fn section_version(&self) -> u32;
    fn write_section(&self) -> Result<Value, String>;
    /// Replace the current contents. On error nothing has changed. Returns warnings about
    /// saved data that no longer matches the loaded definitions.
    fn read_section(&mut self, version: u32, data: &Value) -> Result<Vec<String>, String>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionEnvelope {
    pub section: String,
    pub version: u32,
    pub data: Value,
}

pub fn seal(section: &dyn SaveSection) -> Result<SectionEnvelope, String> {
    Ok(SectionEnvelope {
        section: section.section_id().to_string(),
        version: section.section_version(),
        data: section.write_section()?,
    })
}

pub fn open(
    section: &mut dyn SaveSection,
    envelope: &SectionEnvelope,
) -> Result<Vec<String>, String> {
    if envelope.section != section.section_id() {
        return Err(format!(
            "save section is '{}', expected '{}'",
            envelope.section,
            section.section_id()
        ));
    }
    section.read_section(envelope.version, &envelope.data)
}

/// Write one section to a file through a temporary file and a rename.
pub fn write_section_file(path: &Path, section: &dyn SaveSection) -> Result<u64, String> {
    let text = serde_json::to_string(&seal(section)?).map_err(|e| e.to_string())?;
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("{}: not a file path", path.display()))?
        .to_os_string();
    name.push(".tmp");
    let temp = path.with_file_name(name);
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let mut file = std::fs::File::create(&temp).map_err(fail)?;
    file.write_all(text.as_bytes()).map_err(fail)?;
    file.sync_all().map_err(fail)?;
    drop(file);
    std::fs::rename(&temp, path).map_err(fail)?;
    Ok(text.len() as u64)
}

pub fn read_section_file(
    path: &Path,
    section: &mut dyn SaveSection,
) -> Result<Vec<String>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_SECTION_FILE_BYTES {
        return Err(format!("{}: save file is too large", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let envelope: SectionEnvelope =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    open(section, &envelope)
}
