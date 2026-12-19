mod common;

use common::{Fixture, checked};
use relship::{config, execute, plan};
use std::{fs, process::Command};

#[test]
fn a_regular_file_stops_cleanup_before_any_directory_is_removed() {
    let f = Fixture::new();
    f.replace(
        "schema = 1",
        "schema = 1\ngenerated = [\"target/resources\", \"target/keep\"]",
    );
    let saved = plan::create(&f.root).unwrap();
    let dir = f.root.join("target/resources");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("original"), "resource").unwrap();
    let keep = f.root.join("target/keep");
    fs::write(&keep, "file").unwrap();
    let output = f.output("attempt");
    let error = execute::run(&f.root, &saved, &output, false).unwrap_err();
    assert!(error.to_string().contains("not a directory"), "{error}");
    assert_eq!(fs::read_to_string(&keep).unwrap(), "file");
    assert_eq!(
        fs::read_to_string(dir.join("original")).unwrap(),
        "resource"
    );
    assert!(!output.join("verified").exists());
}

#[test]
fn generated_directories_reserve_case_variants_of_inputs_plans_and_attempts() {
    assert_reserved("Assets", "assets");
    assert_reserved("Straße", "STRASSE");
}

#[test]
fn generated_directories_reserve_canonical_unicode_variants_in_both_directions() {
    assert_reserved("café", "cafe\u{301}");
    assert_reserved("cafe\u{301}", "café");
}

fn assert_reserved(generated: &str, alias: &str) {
    let f = Fixture::new();
    f.replace(
        "schema = 1",
        &format!("schema = 1\ngenerated = [\"target/{generated}\"]"),
    );
    let saved = plan::create(&f.root).unwrap();
    let mut files = saved.source.files.clone();
    files.insert(format!("target/{alias}/keep"), "ignored".into());
    assert!(config::require_tracked(&saved.config, &files).is_err());
    let mut overlap = saved.config.clone();
    overlap.generated.push(format!("target/{alias}"));
    assert!(config::validate(&overlap).is_err());
    overlap.generated[1].push_str("/subdirectory");
    assert!(config::validate(&overlap).is_err());

    // A new plan must be blocked even before the parent directory exists.
    let dir = f.root.join("target").join(alias);
    let plan_path = dir.join("plan.json");
    let result = Command::new(env!("CARGO_BIN_EXE_relship"))
        .current_dir(&f.root)
        .args(["plan", "--output"])
        .arg(&plan_path)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("overlaps"));
    assert!(!dir.exists());

    // Also protect a plan moved into the directory after it was generated.
    fs::create_dir_all(&dir).unwrap();
    let original = serde_json::to_vec(&saved).unwrap();
    fs::write(&plan_path, &original).unwrap();
    let output = f.output("outside");
    let result = Command::new(env!("CARGO_BIN_EXE_relship"))
        .current_dir(&f.root)
        .args(["rehearse", "--plan"])
        .arg(&plan_path)
        .arg("--output")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("overlaps"));
    assert!(!output.exists());
    assert_eq!(fs::read(&plan_path).unwrap(), original);

    let attempt = dir.join("attempt");
    let error = execute::run(&f.root, &saved, &attempt, false).unwrap_err();
    assert!(error.to_string().contains("overlaps"), "{error}");
    assert!(!attempt.exists());
    assert!(!config::overlaps_generated(
        &f.root,
        &f.root.join(format!("target/{alias}-old")),
        &saved.config.generated
    ));
}

#[test]
fn tracked_unicode_alias_blocks_cleanup_without_git_normalization() {
    let f = Fixture::new();
    f.replace(
        "schema = 1",
        "schema = 1\ngenerated = [\"target/cafe\u{301}\"]",
    );
    let path = "target/café/notes.txt";
    fs::create_dir_all(f.root.join("target/café")).unwrap();
    fs::write(f.root.join(path), "keep").unwrap();
    checked(
        Command::new("git")
            .args(["config", "--local", "core.precomposeunicode", "false"])
            .current_dir(&f.root),
    );
    checked(
        Command::new("git")
            .args(["add", "--force", "--", path])
            .current_dir(&f.root),
    );
    f.commit();
    let error = plan::create(&f.root).unwrap_err();
    assert!(error.to_string().contains("tracked inputs"), "{error}");
    assert_eq!(fs::read(f.root.join(path)).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn existing_directory_identity_protects_outputs_through_an_alias_of_target() {
    let f = Fixture::new();
    fs::create_dir_all(f.root.join("target/assets")).unwrap();
    let alias = f.output("alias");
    std::os::unix::fs::symlink(f.root.join("target"), &alias).unwrap();
    let dirs = ["target/assets".into()];
    assert!(config::overlaps_generated(
        &f.root,
        &alias.join("assets/subdir/plan.json"),
        &dirs,
    ));
    assert!(!config::overlaps_generated(
        &f.root,
        &alias.join("assets-old/plan.json"),
        &dirs,
    ));
}
