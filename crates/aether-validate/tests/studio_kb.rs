//! docs/studio/budgets.json matches Rules::standard, and every CLI verb the
//! studio docs name is a real argv arm.
//!
//! Aether binaries parse argv by hand. There is no clap `Subcommand` enum.
//! This test reads the match arms instead.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use aether_validate::{Axis, Rules};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn budgets() -> serde_json::Value {
    let path = repo_root().join("docs/studio/budgets.json");
    let text =
        fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text).expect("budgets.json parses")
}

#[test]
fn studio_budgets_match_engine_rules() {
    let v = budgets();
    assert_eq!(v["schema"].as_str(), Some("aether.studio.budgets.v1"));
    assert_eq!(v["guidance"]["enforced"].as_bool(), Some(false));
    let rules = Rules::standard();
    let tris = &v["validate_rules"]["budgets"]["mesh.tris.max"];
    assert_eq!(tris.as_object().unwrap().len(), rules.tris_max.len());
    for (class, max) in &rules.tris_max {
        assert_eq!(tris[class].as_u64().unwrap(), *max, "{class} tris");
    }
    let tex = &v["validate_rules"]["budgets"]["texture.max_px"];
    assert_eq!(tex.as_object().unwrap().len(), rules.texture_px.len());
    for (class, px) in &rules.texture_px {
        assert_eq!(tex[class].as_u64().unwrap(), u64::from(*px), "{class} px");
    }
    assert_eq!(
        v["validate_rules"]["budgets"]["lod.min_levels"].as_u64(),
        Some(u64::from(rules.lod_min))
    );
    assert_eq!(
        v["validate_rules"]["budgets"]["materials.per_mesh.max"].as_u64(),
        Some(u64::from(rules.materials_max))
    );
    let pattern = rules.naming.as_ref().unwrap().raw();
    assert_eq!(
        v["validate_rules"]["naming"]["pattern"].as_str(),
        Some(pattern)
    );
    assert_eq!(rules.up_axis, Axis::Y);
    assert_eq!(v["validate_rules"]["mesh"]["up_axis"].as_str(), Some("Y"));
    assert_eq!(
        v["validate_rules"]["schema"].as_str(),
        Some(aether_validate::RULES_SCHEMA)
    );
    let root = repo_root();
    let uv2_src =
        fs::read_to_string(root.join("crates/aether-assetkit/src/gameready/uv2.rs")).unwrap();
    assert!(uv2_src.contains("pub const MIN_QUALITY: f32 = 0.85"));
    assert!((v["gameready"]["uv2_min_quality"].as_f64().unwrap() - 0.85).abs() < 1e-9);
    let hulls =
        fs::read_to_string(root.join("crates/aether-assetkit/src/gameready/collision.rs")).unwrap();
    assert!(hulls.contains("pub const MAX_HULLS: usize = 16"));
    assert_eq!(v["gameready"]["max_hulls"].as_u64(), Some(16));
    let sizes =
        fs::read_to_string(root.join("crates/aether-assetkit/src/gameready/normalize.rs")).unwrap();
    let bands = [
        ("character", "\"character\" => [1.0, 2.5]", 1.0, 2.5),
        ("hero", "\"hero\" => [0.5, 25.0]", 0.5, 25.0),
        ("foliage", "\"foliage\" => [0.2, 30.0]", 0.2, 30.0),
        ("ui", "\"ui\" => [0.01, 1.0]", 0.01, 1.0),
    ];
    for (class, needle, lo, hi) in bands {
        assert!(sizes.contains(needle), "{class}");
        let got = &v["gameready"]["class_size_m"][class];
        assert!((got[0].as_f64().unwrap() - lo).abs() < 1e-9, "{class}");
        assert!((got[1].as_f64().unwrap() - hi).abs() < 1e-9, "{class}");
    }
    assert!(sizes.contains("_ => [0.05, 4.0]"));
    for class in ["prop", "default"] {
        let got = &v["gameready"]["class_size_m"][class];
        assert!((got[0].as_f64().unwrap() - 0.05).abs() < 1e-9);
        assert!((got[1].as_f64().unwrap() - 4.0).abs() < 1e-9);
    }
}

#[test]
fn studio_docs_name_only_real_cli_commands() {
    let root = repo_root();
    let bins = [
        (
            "aether-asset",
            root.join("crates/aether-assetkit/src/lib.rs"),
            "match command.as_str()",
        ),
        (
            "aether-cook",
            root.join("crates/aether-host/src/bin/aether-cook.rs"),
            "match sub {",
        ),
        (
            "aether-bench",
            root.join("crates/aether-host/src/bin/aether-bench.rs"),
            "match args[0].as_str()",
        ),
    ];
    let mut allowed: Vec<(&str, BTreeSet<String>)> = bins
        .iter()
        .map(|(bin, path, needle)| {
            let src =
                fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            (*bin, match_arms(&src, needle))
        })
        .collect();
    let mut validate = BTreeSet::new();
    validate.insert("validate".to_string());
    allowed.push(("aether-validate", validate));

    let studio = root.join("docs/studio");
    let mut misses = Vec::new();
    for md in markdown_files(&studio) {
        let text = fs::read_to_string(&md).unwrap();
        for span in code_spans(&text) {
            for (bin, verbs) in &allowed {
                for verb in verbs_in_span(span, bin) {
                    if !verbs.contains(&verb) {
                        misses.push(format!(
                            "{}: `{bin} {verb}` is not a match arm",
                            md.strip_prefix(&root).unwrap_or(&md).display()
                        ));
                    }
                }
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
    assert!(allowed[0].1.contains("gameready"));
    assert!(allowed[1].1.contains("package"));
    assert!(allowed[2].1.contains("pipeline-subsystems"));
    for role in [
        "game-director",
        "level-designer",
        "narrative",
        "art-director",
        "environment-artist",
        "character-artist",
        "technical-artist",
        "vfx",
        "animator",
        "lighting-artist",
        "ui-ux",
        "audio-designer",
        "gameplay-engineer",
        "engine-engineer",
        "tools-engineer",
        "network-engineer",
        "performance-engineer",
        "qa",
        "producer",
    ] {
        let path = studio.join(format!("roles/{role}.md"));
        let text = fs::read_to_string(&path).unwrap_or_else(|err| panic!("{role}: {err}"));
        assert!(
            text.contains("budgets.json"),
            "{role} must point at budgets.json"
        );
    }
}

fn markdown_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                out.push(path);
            }
        }
    }
    out
}

fn code_spans(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut spans = Vec::new();
    while i < bytes.len() {
        if bytes[i] != b'`' {
            i += 1;
            continue;
        }
        let fence = bytes[i..].starts_with(b"```");
        if fence {
            i += 3;
            if let Some(rel) = text[i..].find("```") {
                spans.push(&text[i..i + rel]);
                i += rel + 3;
            } else {
                break;
            }
            continue;
        }
        i += 1;
        if let Some(rel) = text[i..].find('`') {
            spans.push(&text[i..i + rel]);
            i += rel + 1;
        } else {
            break;
        }
    }
    spans
}

fn verbs_in_span(span: &str, bin: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = span;
    while let Some(at) = rest.find(bin) {
        let prev_ok = at == 0
            || !rest.as_bytes()[at - 1].is_ascii_alphanumeric() && rest.as_bytes()[at - 1] != b'_';
        let after = &rest[at + bin.len()..];
        let continued = after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if prev_ok && !continued {
            let verb = after.trim_start().split_whitespace().next().unwrap_or("");
            if !verb.is_empty()
                && !verb.starts_with('-')
                && !verb.starts_with('<')
                && !verb.starts_with('[')
                && verb
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                out.push(verb.to_string());
            }
        }
        let step = at + bin.len();
        if step >= rest.len() {
            break;
        }
        rest = &rest[step..];
    }
    out
}

fn match_arms(src: &str, needle: &str) -> BTreeSet<String> {
    let start = src
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle}"));
    let open = src[start..].find('{').expect("match brace");
    let mut depth = 0;
    let mut end = 0;
    for (i, ch) in src[start + open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = open + i + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(end > open, "{needle} block did not close");
    let block = &src[start..start + end];
    let mut arms = BTreeSet::new();
    for line in block.lines() {
        let Some((lhs, _)) = line.split_once("=>") else {
            continue;
        };
        let mut rest = lhs;
        while let Some(q) = rest.find('"') {
            rest = &rest[q + 1..];
            let Some(end_q) = rest.find('"') else { break };
            let word = &rest[..end_q];
            if !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                arms.insert(word.to_string());
            }
            rest = &rest[end_q + 1..];
        }
    }
    assert!(!arms.is_empty(), "{needle} had no string arms");
    arms
}
