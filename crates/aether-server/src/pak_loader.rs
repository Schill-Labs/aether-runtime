//! Lean pak loader for the dedicated server: the scene and manifest only.
//!
//! Anything renderable (textures, meshes, shaders, audio) is never read, and a server-target pak
//! does not contain it in the first place.

use aether_core::world_doc::UnifiedScene;
use aether_pak::{Pak, PakStack};
use std::path::{Path, PathBuf};

/// What the shared server loop reads from a loaded pak (`LoadedPak::scene`).
#[derive(Clone, Debug)]
pub struct LoadedPak {
    pub entry_count: usize,
    pub layers: usize,
    pub scene: UnifiedScene,
}

pub fn load(
    path: &Path,
    patches: &[PathBuf],
    key: Option<&[u8; 32]>,
) -> Result<LoadedPak, String> {
    let mut stack = PakStack::new(Pak::open(path, key)?)?;
    for p in patches {
        stack.mount(Pak::open(p, key)?)?;
    }
    stack.verify_all()?;
    let mut scene = match stack.get("scene.aether")? {
        Some(bytes) => {
            let text = std::str::from_utf8(&bytes)
                .map_err(|e| format!("invalid UTF-8 in scene.aether: {e}"))?;
            UnifiedScene::from_aether_text(text)
                .map_err(|e| format!("failed to parse scene.aether: {e}"))?
        }
        None => UnifiedScene::new("EmptyServerScene"),
    };
    scene.propagate_transforms();
    Ok(LoadedPak {
        entry_count: stack.names().len(),
        layers: stack.layers(),
        scene,
    })
}
