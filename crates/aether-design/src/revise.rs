//! JSON Patch (add / remove / replace / test) on a brief, then regenerate.
//!
//! Brush ids stay `gb_{space}_{role}`. A previous scene's `hand` map is copied onto
//! matching ids, and entities tagged `hand` that the generator does not emit are kept.
//! Room pivots already in the previous layout are reused so a new leaf does not shove
//! the rooms that were already blocked out.

use aether_diag::Diagnostic;
use serde_json::Value;

use crate::brief::{brief_from_value, BriefError, LevelBrief};
use crate::build::{generate, Keep};
use crate::scene::GreyboxScene;

#[derive(Debug)]
pub enum ReviseError {
    Usage(String),
    Brief(Vec<Diagnostic>),
}

pub fn revise(
    brief: &Value,
    patch: &Value,
    previous: Option<&GreyboxScene>,
) -> Result<(LevelBrief, GreyboxScene), ReviseError> {
    let mut doc = brief.clone();
    apply_patch(&mut doc, patch).map_err(ReviseError::Usage)?;
    let brief = match brief_from_value(&doc) {
        Ok(brief) => brief,
        Err(BriefError::Usage(message)) => return Err(ReviseError::Usage(message)),
        Err(BriefError::Invalid(diags)) => return Err(ReviseError::Brief(diags)),
    };
    let keep = previous.map(keep_from).unwrap_or_default();
    Ok((brief.clone(), generate(&brief, &keep)))
}

fn keep_from(scene: &GreyboxScene) -> Keep {
    Keep {
        anchors: scene
            .layout
            .iter()
            .map(|room| (room.id.clone(), room.position))
            .collect(),
        hand: scene.hand.clone(),
        extras: scene
            .entities
            .iter()
            .filter(|entity| entity.tags.iter().any(|tag| tag == "hand"))
            .cloned()
            .collect(),
    }
}

pub fn apply_patch(doc: &mut Value, patch: &Value) -> Result<(), String> {
    let ops = patch
        .as_array()
        .ok_or("patch must be a JSON array of operations")?;
    for op in ops {
        let kind = op
            .get("op")
            .and_then(|v| v.as_str())
            .ok_or("patch operation needs op")?;
        let path = op
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or("patch operation needs path")?;
        let tokens = pointer(path)?;
        match kind {
            "add" => {
                let value = op.get("value").cloned().ok_or("add needs value")?;
                add_at(doc, &tokens, value)?;
            }
            "remove" => {
                remove_at(doc, &tokens)?;
            }
            "replace" => {
                let value = op.get("value").cloned().ok_or("replace needs value")?;
                let slot = walk_mut(doc, &tokens)?;
                *slot = value;
            }
            "test" => {
                let value = op.get("value").cloned().ok_or("test needs value")?;
                let slot = walk_ref(doc, &tokens)?;
                if slot != &value {
                    return Err(format!("test failed at {path}"));
                }
            }
            other => return Err(format!("unsupported patch op {other}")),
        }
    }
    Ok(())
}

fn pointer(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if !path.starts_with('/') {
        return Err(format!("pointer '{path}' must start with /"));
    }
    Ok(path
        .split('/')
        .skip(1)
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .collect())
}

fn walk_mut<'a>(doc: &'a mut Value, tokens: &[String]) -> Result<&'a mut Value, String> {
    if tokens.is_empty() {
        return Ok(doc);
    }
    let mut cur = doc;
    for token in tokens {
        cur = step_mut(cur, token)?;
    }
    Ok(cur)
}

fn walk_ref<'a>(doc: &'a Value, tokens: &[String]) -> Result<&'a Value, String> {
    let mut cur = doc;
    for token in tokens {
        cur = step_ref(cur, token)?;
    }
    Ok(cur)
}

fn step_mut<'a>(cur: &'a mut Value, token: &str) -> Result<&'a mut Value, String> {
    match cur {
        Value::Object(map) => map
            .get_mut(token)
            .ok_or_else(|| format!("missing /{token}")),
        Value::Array(items) => {
            let index: usize = token.parse().map_err(|_| format!("bad index {token}"))?;
            items
                .get_mut(index)
                .ok_or_else(|| format!("index {index} out of range"))
        }
        _ => Err(format!("cannot index /{token}")),
    }
}

fn step_ref<'a>(cur: &'a Value, token: &str) -> Result<&'a Value, String> {
    match cur {
        Value::Object(map) => map.get(token).ok_or_else(|| format!("missing /{token}")),
        Value::Array(items) => {
            let index: usize = token.parse().map_err(|_| format!("bad index {token}"))?;
            items
                .get(index)
                .ok_or_else(|| format!("index {index} out of range"))
        }
        _ => Err(format!("cannot index /{token}")),
    }
}

fn add_at(doc: &mut Value, tokens: &[String], value: Value) -> Result<(), String> {
    if tokens.is_empty() {
        *doc = value;
        return Ok(());
    }
    let (parent, leaf) = tokens.split_at(tokens.len() - 1);
    let parent = walk_mut(doc, parent)?;
    let token = &leaf[0];
    match parent {
        Value::Object(map) => {
            map.insert(token.clone(), value);
            Ok(())
        }
        Value::Array(items) => {
            if token == "-" {
                items.push(value);
                return Ok(());
            }
            let index: usize = token.parse().map_err(|_| format!("bad index {token}"))?;
            if index > items.len() {
                return Err(format!("index {index} out of range"));
            }
            items.insert(index, value);
            Ok(())
        }
        _ => Err(format!("cannot add /{token}")),
    }
}

fn remove_at(doc: &mut Value, tokens: &[String]) -> Result<(), String> {
    if tokens.is_empty() {
        return Err("cannot remove the whole document".into());
    }
    let (parent, leaf) = tokens.split_at(tokens.len() - 1);
    let parent = walk_mut(doc, parent)?;
    let token = &leaf[0];
    match parent {
        Value::Object(map) => {
            map.remove(token)
                .ok_or_else(|| format!("missing /{token}"))?;
            Ok(())
        }
        Value::Array(items) => {
            let index: usize = token.parse().map_err(|_| format!("bad index {token}"))?;
            if index >= items.len() {
                return Err(format!("index {index} out of range"));
            }
            items.remove(index);
            Ok(())
        }
        _ => Err(format!("cannot remove /{token}")),
    }
}
