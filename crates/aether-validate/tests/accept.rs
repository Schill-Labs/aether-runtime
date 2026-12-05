use aether_diag::Report;
use aether_validate::{report_exit, run, validate_project, ValidateOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn validate_dir(path: &Path) -> Report {
    validate_project(&ValidateOptions {
        project: path.to_path_buf(),
        rules: None,
        changed_since: None,
    })
    .unwrap()
}

#[test]
fn dirty_project_matches_golden_three_times() {
    let root = fixture("validate_project");
    let started = Instant::now();
    let mut runs = Vec::new();
    for _ in 0..3 {
        runs.push(validate_dir(&root).to_json_string().unwrap());
    }
    assert!(
        started.elapsed().as_secs() < 10,
        "sample project took {:?}",
        started.elapsed()
    );
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[1], runs[2]);
    let golden = root.join("expected_report.json");
    let text = format!("{}\n", runs[0]);
    if std::env::var_os("AETHER_VALIDATE_WRITE_GOLDEN").is_some() {
        fs::write(&golden, &text).unwrap();
    }
    let on_disk = fs::read_to_string(&golden)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk, text,
        "expected_report.json drifted; regenerate with AETHER_VALIDATE_WRITE_GOLDEN=1"
    );
    let report: Report = serde_json::from_str(&runs[0]).unwrap();
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![
            "AE-VAL-0305",
            "AE-VAL-0405",
            "AE-REF-0001",
            "AE-VAL-0402",
            "AE-VAL-0201",
            "AE-VAL-0203",
            "AE-VAL-0401",
            "AE-VAL-0404",
            "AE-VAL-0101",
            "AE-VAL-0403",
            "AE-VAL-0302",
            "AE-VAL-0501",
            "AE-VAL-0303",
            "AE-VAL-0304",
            "AE-VAL-0301",
            "AE-VAL-0202",
        ]
    );
    assert!(report.diagnostics.iter().all(|d| d.asset.is_some()));
    assert!(report.diagnostics.iter().all(|d| d.fix.is_some()));
}

#[test]
fn clean_fixture_exits_0_and_soup_exits_1() {
    let bin = env!("CARGO_BIN_EXE_aether-validate");
    let clean = fixture("validate_clean");
    let ok = Command::new(bin)
        .args(["validate", clean.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(
        ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let report: Report = serde_json::from_slice(&ok.stdout).unwrap();
    assert!(report.ok);
    assert!(report.diagnostics.is_empty());

    let tmp = std::env::temp_dir().join(format!("aether-validate-soup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    copy_dir(&clean, &tmp);
    write_soup(&tmp.join("props/SM_Soup.obj"));
    let started = Instant::now();
    let bad = Command::new(bin)
        .args(["validate", tmp.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    assert_eq!(
        bad.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&bad.stderr)
    );
    let body = String::from_utf8_lossy(&bad.stdout);
    assert!(body.contains("AE-VAL-0201"), "{body}");
    assert!(body.contains("SM_Soup.obj"), "{body}");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn usage_exits_2() {
    let err = run(&["--nope".into()]).unwrap_err();
    assert_eq!(aether_validate::exit_code(&Err(err.clone())), 2);
    assert!(err.message.contains("unknown flag"));
    let missing = run(&["validate".into(), "/no/such/aether-project".into()]).unwrap_err();
    assert!(missing.message.contains("does not exist"));
}

#[test]
fn changed_since_limits_the_report() {
    let src = fixture("validate_project");
    let tmp = std::env::temp_dir().join(format!("aether-validate-git-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    copy_dir(&src, &tmp);
    let _ = fs::remove_file(tmp.join("expected_report.json"));
    git(&tmp, &["init"]);
    git(&tmp, &["add", "."]);
    git(
        &tmp,
        &[
            "-c",
            "user.email=validate@example.com",
            "-c",
            "user.name=validate",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "init",
        ],
    );
    let clean = validate_project(&ValidateOptions {
        project: tmp.clone(),
        rules: None,
        changed_since: Some("HEAD".into()),
    })
    .unwrap();
    assert!(clean.diagnostics.is_empty(), "{clean}");
    fs::copy(
        fixture("validate_project").join("props/SM_Dense.obj"),
        tmp.join("props/oops.obj"),
    )
    .unwrap();
    let report = validate_project(&ValidateOptions {
        project: tmp.clone(),
        rules: None,
        changed_since: Some("HEAD".into()),
    })
    .unwrap();
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(codes, vec!["AE-VAL-0101"]);
    assert_eq!(report_exit(&report), 1);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn meta_tag_selects_the_class_budget() {
    let tmp = std::env::temp_dir().join(format!("aether-validate-meta-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("props")).unwrap();
    fs::copy(
        fixture("validate_project").join("props/SM_Dense.obj"),
        tmp.join("props/SM_Crate.obj"),
    )
    .unwrap();
    fs::write(
        tmp.join("aether.rules.json"),
        r#"{"schema":"aether.rules.v1","budgets":{"mesh.tris.max":{"hero":1,"prop":20000},"lod.min_levels":1},"folders":{"props/":{"class":"prop"}}}"#,
    )
    .unwrap();
    let before = validate_dir(&tmp);
    assert!(before.ok, "{before}");
    fs::write(
        tmp.join("props/SM_Crate.obj.aether.meta"),
        r#"{"import_settings":{"tags":["hero"]}}"#,
    )
    .unwrap();
    let after = validate_dir(&tmp);
    assert_eq!(
        after.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(),
        vec!["AE-VAL-0201"]
    );
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn bad_obj_is_ae_val_0001() {
    let tmp = std::env::temp_dir().join(format!("aether-validate-bad-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("props")).unwrap();
    fs::write(tmp.join("props/SM_Bad.obj"), "v nope 1 2\n").unwrap();
    fs::write(
        tmp.join("aether.rules.json"),
        r#"{"schema":"aether.rules.v1","budgets":{"lod.min_levels":1}}"#,
    )
    .unwrap();
    let report = validate_dir(&tmp);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|d| d.code)
            .collect::<Vec<_>>(),
        vec!["AE-VAL-0001"]
    );
    let _ = fs::remove_dir_all(&tmp);
}

fn write_soup(path: &Path) {
    use std::io::Write;
    let tris = 200_000u32;
    let mut file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    writeln!(file, "v 0 0.01 0").unwrap();
    for i in 0..=tris {
        let ang = f64::from(i) * 0.00001;
        writeln!(file, "v {} 0 {}", ang.cos(), ang.sin()).unwrap();
    }
    for i in 0..tris {
        writeln!(file, "f 1 {} {}", i + 2, i + 3).unwrap();
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
