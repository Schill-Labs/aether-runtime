use std::fs;
use std::path::{Path, PathBuf};

use aether_diag::codes;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::migrate::atomic_write;
use crate::paths::{self, bind_src, rewrite_bound};

#[derive(Clone, Debug, Default)]
pub struct ApplyOptions {
    pub dry_run: bool,
    /// Fail before this 0-based step and roll back. For tests.
    pub fail_before_step: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveEdit {
    pub op: String,
    pub path: String,
    pub dest: String,
    pub replacements: Vec<Replacement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MovePlan {
    pub src: String,
    pub dst: String,
    pub edits: Vec<MoveEdit>,
    pub dry_run: bool,
}

pub fn plan_move(project: &Path, src: &Path, dst: &Path) -> Result<MovePlan, String> {
    Ok(build(project, src, dst)?.0)
}

pub fn apply_move(
    project: &Path,
    src: &Path,
    dst: &Path,
    opts: &ApplyOptions,
) -> Result<MovePlan, String> {
    let (mut plan, steps) = build(project, src, dst)?;
    plan.dry_run = opts.dry_run;
    if opts.dry_run {
        return Ok(plan);
    }
    // shortcut: rollback covers a failed step, not a killed process between rename and the journal. Upgrade with a journal file if a move must survive a crash.
    execute(&steps, opts.fail_before_step)?;
    Ok(plan)
}

enum Step {
    Rewrite { path: PathBuf, bytes: Vec<u8> },
    Rename { from: PathBuf, to: PathBuf },
}

fn build(project: &Path, src: &Path, dst: &Path) -> Result<(MovePlan, Vec<Step>), String> {
    let project_abs = paths::project_abs(project)?;
    if !project_abs.is_dir() {
        return Err(format!("project is not a directory: {}", project.display()));
    }
    let src_abs = paths::user_path(&project_abs, src);
    let dst_abs = paths::user_path(&project_abs, dst);
    let src_rel = paths::rel_of(&project_abs, &src_abs)?;
    let dst_rel = paths::rel_of(&project_abs, &dst_abs)?;
    if src_rel == dst_rel {
        return Err("source and destination are the same path".to_string());
    }
    if !src_abs.is_file() {
        return Err(format!("source is not a file: {src_rel}"));
    }
    if paths::is_meta(&src_abs) {
        return Err("pass the asset path, not the .aether.meta sidecar".to_string());
    }
    if dst_abs.exists() {
        return Err(format!("destination already exists: {dst_rel}"));
    }
    let src_meta = paths::sidecar(&src_abs);
    let dst_meta = paths::sidecar(&dst_abs);
    if dst_meta.exists() {
        return Err(format!(
            "destination sidecar already exists: {dst_rel}.aether.meta"
        ));
    }

    let mut edits = Vec::new();
    let mut steps = Vec::new();
    for path in paths::walk_files(&project_abs)? {
        if path == src_abs || path == src_meta || paths::is_meta(&path) {
            continue;
        }
        let rel = paths::rel_of(&project_abs, &path)?;
        if !is_rewrite_target(&rel) {
            continue;
        }
        let Some((bytes, replacements)) =
            rewrite_file(&path, &rel, &src_abs, &src_rel, &dst_abs, &dst_rel)?
        else {
            continue;
        };
        edits.push(MoveEdit {
            op: "rewrite".to_string(),
            path: rel,
            dest: String::new(),
            replacements,
        });
        steps.push(Step::Rewrite { path, bytes });
    }
    edits.push(MoveEdit {
        op: "rename".to_string(),
        path: src_rel.clone(),
        dest: dst_rel.clone(),
        replacements: Vec::new(),
    });
    steps.push(Step::Rename {
        from: src_abs,
        to: dst_abs,
    });
    if src_meta.is_file() {
        let meta_rel = format!("{src_rel}.aether.meta");
        let meta_dst = format!("{dst_rel}.aether.meta");
        edits.push(MoveEdit {
            op: "rename".to_string(),
            path: meta_rel,
            dest: meta_dst,
            replacements: Vec::new(),
        });
        steps.push(Step::Rename {
            from: src_meta,
            to: dst_meta,
        });
    }
    edits.sort_by(|a, b| {
        a.op.cmp(&b.op)
            .then(a.path.cmp(&b.path))
            .then(a.dest.cmp(&b.dest))
    });
    Ok((
        MovePlan {
            src: src_rel,
            dst: dst_rel,
            edits,
            dry_run: false,
        },
        steps,
    ))
}

fn is_rewrite_target(rel: &str) -> bool {
    rel.ends_with(".scene.json")
        || rel.ends_with(".mat.json")
        || rel.ends_with(".prefab.json")
        || rel.ends_with(".gltf")
        || rel.ends_with(".aether")
        || rel.ends_with(".mtl")
        || rel.ends_with(".obj")
        || rel == "Content/library.json"
}

type Rewrite = Option<(Vec<u8>, Vec<Replacement>)>;

fn rewrite_file(
    path: &Path,
    rel: &str,
    src_abs: &Path,
    src_rel: &str,
    dst_abs: &Path,
    dst_rel: &str,
) -> Result<Rewrite, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {rel}: {e}"))?;
    let mut reps = Vec::new();
    let mut map = |original: &str| -> Option<String> {
        let bind = bind_src(original, rel, src_abs, src_rel)?;
        let next = rewrite_bound(bind, rel, dst_abs, dst_rel);
        if next == original {
            return None;
        }
        reps.push(Replacement {
            from: original.to_string(),
            to: next.clone(),
        });
        Some(next)
    };
    let rewritten = if rel.ends_with(".aether") {
        rewrite_quoted(&text, &mut map)
    } else if rel.ends_with(".mtl") || rel.ends_with(".obj") {
        rewrite_tokens(&text, &mut map)
    } else {
        let mut value: Value =
            serde_json::from_str(&text).map_err(|e| format!("cannot parse {rel}: {e}"))?;
        let changed = rewrite_json(&mut value, &mut map);
        if !changed {
            None
        } else {
            let mut pretty = serde_json::to_string_pretty(&value)
                .map_err(|e| format!("cannot serialize {rel}: {e}"))?;
            pretty.push('\n');
            Some(pretty)
        }
    };
    let Some(text) = rewritten else {
        return Ok(None);
    };
    reps.sort_by(|a, b| a.from.cmp(&b.from).then(a.to.cmp(&b.to)));
    reps.dedup();
    Ok(Some((text.into_bytes(), reps)))
}

fn rewrite_json(value: &mut Value, map: &mut impl FnMut(&str) -> Option<String>) -> bool {
    match value {
        Value::String(text) => {
            if let Some(next) = map(text) {
                if &next != text {
                    *text = next;
                    return true;
                }
            }
            false
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items {
                changed |= rewrite_json(item, map);
            }
            changed
        }
        Value::Object(obj) => {
            let mut changed = false;
            for child in obj.values_mut() {
                changed |= rewrite_json(child, map);
            }
            changed
        }
        _ => false,
    }
}

fn rewrite_quoted(text: &str, map: &mut impl FnMut(&str) -> Option<String>) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    let mut changed = false;
    while index < chars.len() {
        if chars[index] != '"' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        let mut raw = String::new();
        let mut closed = false;
        while index < chars.len() {
            match chars[index] {
                '"' => {
                    closed = true;
                    index += 1;
                    break;
                }
                '\\' => {
                    index += 1;
                    if index >= chars.len() {
                        break;
                    }
                    raw.push(match chars[index] {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        other => other,
                    });
                    index += 1;
                }
                ch => {
                    raw.push(ch);
                    index += 1;
                }
            }
        }
        if !closed {
            for ch in &chars[start..] {
                out.push(*ch);
            }
            break;
        }
        if let Some(next) = map(&raw) {
            out.push_str(&escape_quoted(&next));
            changed = true;
        } else {
            for ch in &chars[start..index] {
                out.push(*ch);
            }
        }
    }
    changed.then_some(out)
}

fn escape_quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn rewrite_tokens(text: &str, map: &mut impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut changed = false;
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        let (body, nl) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let mut parts = Vec::new();
        let mut line_changed = false;
        if body.split_whitespace().next().is_some() {
            for token in body.split_whitespace() {
                if let Some(next) = map(token) {
                    parts.push(next);
                    line_changed = true;
                } else {
                    parts.push(token.to_string());
                }
            }
        }
        if line_changed {
            changed = true;
            out.push_str(&parts.join(" "));
            out.push_str(nl);
        } else {
            out.push_str(line);
        }
    }
    changed.then_some(out)
}

enum Undo {
    Restore { path: PathBuf, bytes: Vec<u8> },
    RenameBack { from: PathBuf, to: PathBuf },
    RemoveDir(PathBuf),
}

fn execute(steps: &[Step], fail_before: Option<usize>) -> Result<(), String> {
    let mut undos = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if fail_before == Some(index) {
            rollback(&mut undos)?;
            return Err(format!(
                "{}: move rolled back before step {index}",
                codes::REF_ROLLBACK.code
            ));
        }
        if let Err(err) = apply_step(step, &mut undos) {
            let rolled = rollback(&mut undos);
            return Err(format!(
                "{}: move rolled back ({err}); rollback {}",
                codes::REF_ROLLBACK.code,
                rolled
                    .map(|()| "ok".to_string())
                    .unwrap_or_else(|back| back)
            ));
        }
    }
    Ok(())
}

fn apply_step(step: &Step, undos: &mut Vec<Undo>) -> Result<(), String> {
    match step {
        Step::Rewrite { path, bytes } => {
            let prev =
                fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            atomic_write(path, bytes)?;
            undos.push(Undo::Restore {
                path: path.clone(),
                bytes: prev,
            });
            Ok(())
        }
        Step::Rename { from, to } => {
            if let Some(parent) = to.parent() {
                if !parent.as_os_str().is_empty() && !parent.exists() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
                    undos.push(Undo::RemoveDir(parent.to_path_buf()));
                }
            }
            fs::rename(from, to).map_err(|e| {
                format!("cannot rename {} to {}: {e}", from.display(), to.display())
            })?;
            undos.push(Undo::RenameBack {
                from: from.clone(),
                to: to.clone(),
            });
            Ok(())
        }
    }
}

fn rollback(undos: &mut Vec<Undo>) -> Result<(), String> {
    while let Some(undo) = undos.pop() {
        match undo {
            Undo::Restore { path, bytes } => atomic_write(&path, &bytes)?,
            Undo::RenameBack { from, to } => {
                fs::rename(&to, &from).map_err(|e| {
                    format!(
                        "cannot restore {} from {}: {e}",
                        from.display(),
                        to.display()
                    )
                })?;
            }
            Undo::RemoveDir(path) => {
                let _ = fs::remove_dir(&path);
            }
        }
    }
    Ok(())
}
