use std::path::{Component, Path, PathBuf};

pub fn project_abs(project: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(project)
        .map_err(|e| format!("cannot resolve {}: {e}", project.display()))?;
    Ok(lexical(&abs))
}

pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn rel_of(project_abs: &Path, path: &Path) -> Result<String, String> {
    let abs = if path.is_absolute() {
        lexical(path)
    } else {
        lexical(&project_abs.join(path))
    };
    let rest = abs
        .strip_prefix(project_abs)
        .map_err(|_| format!("path {} is outside the project", path.display()))?;
    Ok(display_rel(rest))
}

pub fn display_rel(path: &Path) -> String {
    let mut parts = Vec::new();
    for c in path.components() {
        if let Component::Normal(text) = c {
            parts.push(text.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

/// Collapse `.` and `..`. `None` when the path escapes the project root.
pub fn norm_rel(path: &str) -> Option<String> {
    let slash = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in slash.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop()?;
        } else {
            parts.push(part);
        }
    }
    Some(parts.join("/"))
}

pub fn parent_rel(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => String::new(),
    }
}

pub fn join_rel(dir: &str, raw: &str) -> Option<String> {
    let raw = raw.replace('\\', "/");
    if raw.starts_with('/') || raw.chars().nth(1) == Some(':') {
        return None;
    }
    let combined = if dir.is_empty() {
        raw
    } else {
        format!("{dir}/{raw}")
    };
    norm_rel(&combined)
}

pub fn user_path(project_abs: &Path, user: &Path) -> PathBuf {
    let joined = if user.is_absolute() {
        user.to_path_buf()
    } else {
        project_abs.join(user)
    };
    lexical(&joined)
}

pub fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".aether.meta");
    PathBuf::from(name)
}

pub fn is_meta(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".aether.meta"))
}

pub fn walk_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    walk(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("cannot read directory: {e}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot stat {}: {e}", entry.path().display()))?;
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    Project,
    File,
    Absolute,
    ContentId,
}

pub fn bind_src(original: &str, owner_rel: &str, src_abs: &Path, src_rel: &str) -> Option<Bind> {
    let original = original.trim();
    if original.is_empty() {
        return None;
    }
    let as_path = Path::new(original);
    if as_path.is_absolute() {
        return (lexical(as_path) == *src_abs).then_some(Bind::Absolute);
    }
    if norm_rel(original).as_deref() == Some(src_rel) {
        return Some(Bind::Project);
    }
    if join_rel(&parent_rel(owner_rel), original).as_deref() == Some(src_rel) {
        return Some(Bind::File);
    }
    let id = norm_rel(original)?;
    if !id.is_empty() && format!("Content/{id}") == src_rel {
        return Some(Bind::ContentId);
    }
    None
}

pub fn rewrite_bound(bind: Bind, owner_rel: &str, dst_abs: &Path, dst_rel: &str) -> String {
    match bind {
        Bind::Project => dst_rel.to_string(),
        Bind::Absolute => dst_abs.display().to_string().replace('\\', "/"),
        Bind::File | Bind::ContentId => rel_between(&parent_rel(owner_rel), dst_rel),
    }
}

pub fn rel_between(from_dir: &str, dst: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = dst.split('/').filter(|s| !s.is_empty()).collect();
    let mut i = 0;
    while i < from.len() && i < to.len() && from[i] == to[i] {
        i += 1;
    }
    let mut parts = vec![".."; from.len() - i];
    parts.extend(to[i..].iter().copied());
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}
