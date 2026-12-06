//! Stable, versioned one-file-per-actor storage for authoring.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use aether_diag::codes::{WP_ACTOR, WP_ACTOR_IO};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::{instance::Placement, WorldError};

pub const ACTOR_SCHEMA: &str = "aether.world.actor.v1";
const SUFFIX: &str = ".actor.json";

/// An actor's stable identity, placement, optional runtime data layer, and engine-owned properties.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorRecord {
    pub id: Uuid,
    pub placement: Placement,
    pub layer: Option<Uuid>,
    pub payload: Value,
}

impl ActorRecord {
    pub(crate) fn validate(&self) -> Result<(), WorldError> {
        if self.id.is_nil() || self.layer.is_some_and(|layer| layer.is_nil()) {
            return Err(WorldError::new(
                &WP_ACTOR,
                "actor and layer IDs must be non-nil",
            ));
        }
        self.placement.affine(&WP_ACTOR)?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActorFile<T> {
    schema: String,
    actor: T,
}

/// Actor authoring store rooted at a caller-owned project directory.
#[derive(Clone, Debug)]
pub struct ActorStore {
    root: PathBuf,
    max_file_bytes: usize,
}

impl ActorStore {
    pub fn new(root: impl Into<PathBuf>, max_file_bytes: usize) -> Result<Self, WorldError> {
        if max_file_bytes == 0 || max_file_bytes >= isize::MAX as usize {
            return Err(WorldError::new(&WP_ACTOR, "invalid actor file size limit"));
        }
        Ok(Self {
            root: root.into(),
            max_file_bytes,
        })
    }

    /// Paths depend only on actor UUID, so movement and layer edits preserve file identity.
    pub fn path(&self, id: Uuid) -> Result<PathBuf, WorldError> {
        if id.is_nil() {
            return Err(WorldError::new(&WP_ACTOR, "actor ID must be non-nil"));
        }
        let name = id.hyphenated().to_string();
        Ok(self
            .root
            .join("actors")
            .join(&name[..2])
            .join(format!("{name}{SUFFIX}")))
    }

    /// Write a complete, synced sibling temp file before replacing the actor.
    pub fn save(&self, actor: &ActorRecord) -> Result<(), WorldError> {
        actor.validate()?;
        let path = self.path(actor.id)?;
        let parent = path.parent().expect("actor path has a shard directory");
        let mut bytes = serde_json::to_vec_pretty(&ActorFile {
            schema: ACTOR_SCHEMA.into(),
            actor,
        })
        .map_err(|err| WorldError::new(&WP_ACTOR, err.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() > self.max_file_bytes {
            return Err(WorldError::new(&WP_ACTOR, "actor exceeds file size limit"));
        }

        fs::create_dir_all(parent).map_err(|err| actor_io(&path, err))?;
        let mut temp = NamedTempFile::new_in(parent).map_err(|err| actor_io(&path, err))?;
        temp.write_all(&bytes).map_err(|err| actor_io(&path, err))?;
        temp.as_file()
            .sync_all()
            .map_err(|err| actor_io(&path, err))?;
        temp.persist(&path)
            .map_err(|err| actor_io(&path, err.error))?;
        #[cfg(unix)]
        File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|err| actor_io(&path, err))?;
        Ok(())
    }

    pub fn load(&self, id: Uuid) -> Result<ActorRecord, WorldError> {
        let path = self.path(id)?;
        let file = File::open(&path).map_err(|err| actor_io(&path, err))?;
        let mut bytes = Vec::new();
        file.take(self.max_file_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| actor_io(&path, err))?;
        if bytes.len() > self.max_file_bytes {
            return Err(WorldError::new(
                &WP_ACTOR,
                format!("actor {id} exceeds file size limit"),
            ));
        }
        let file: ActorFile<ActorRecord> = serde_json::from_slice(&bytes)
            .map_err(|err| WorldError::new(&WP_ACTOR, format!("actor {id}: {err}")))?;
        if file.schema != ACTOR_SCHEMA || file.actor.id != id {
            return Err(WorldError::new(
                &WP_ACTOR,
                format!("actor {id} has a mismatched schema or ID"),
            ));
        }
        file.actor.validate()?;
        Ok(file.actor)
    }

    /// Discover version-controlled actors without maintaining a shared index file.
    pub fn list(&self) -> Result<Vec<Uuid>, WorldError> {
        let directory = self.root.join("actors");
        let shards = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(actor_io(&directory, err)),
        };
        let mut ids = Vec::new();
        for shard in shards {
            let shard = shard.map_err(|err| actor_io(&directory, err))?;
            let shard_path = shard.path();
            if !shard
                .file_type()
                .map_err(|err| actor_io(&shard_path, err))?
                .is_dir()
            {
                continue;
            }
            for entry in fs::read_dir(&shard_path).map_err(|err| actor_io(&shard_path, err))? {
                let entry = entry.map_err(|err| actor_io(&shard_path, err))?;
                let name = entry.file_name();
                let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(SUFFIX)) else {
                    continue;
                };
                let id = Uuid::parse_str(stem).map_err(|_| {
                    WorldError::new(&WP_ACTOR, format!("invalid actor filename {stem}"))
                })?;
                if entry.path() != self.path(id)?
                    || !entry
                        .file_type()
                        .map_err(|err| actor_io(&entry.path(), err))?
                        .is_file()
                {
                    return Err(WorldError::new(
                        &WP_ACTOR,
                        format!("noncanonical actor path for {id}"),
                    ));
                }
                ids.push(id);
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }
}

fn actor_io(path: &Path, err: std::io::Error) -> WorldError {
    WorldError::new(&WP_ACTOR_IO, format!("{}: {err}", path.display()))
}
