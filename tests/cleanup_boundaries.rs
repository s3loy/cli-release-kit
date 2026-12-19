mod common;

use common::Fixture;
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
    let f = Fixture::new();
    f.replace("schema = 1", "schema = 1\ngenerated = [\"target/Assets\"]");
    let saved = plan::create(&f.root).unwrap();
    let mut files = saved.source.files.clone();
    files.insert("target/ASSETS/keep".into(), "ignored".into());
    assert!(config::require_tracked(&saved.config, &files).is_err());
    let mut overlap = saved.config.clone();
    overlap.generated.push("target/assets/subdirectory".into());
    assert!(config::validate(&overlap).is_err());

    let dir = f.root.join("target/assets");
    fs::create_dir_all(&dir).unwrap();
    let plan_path = dir.join("plan.json");
    let result = Command::new(env!("CARGO_BIN_EXE_relship"))
        .current_dir(&f.root)
        .args(["plan", "--output"])
        .arg(&plan_path)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("overlaps"));
    assert!(!plan_path.exists());
    let attempt = dir.join("attempt");
    let error = execute::run(&f.root, &saved, &attempt, false).unwrap_err();
    assert!(error.to_string().contains("overlaps"), "{error}");
    assert!(!attempt.exists());
    assert!(!config::overlaps_generated(
        &f.root,
        &f.root.join("target/assets-old"),
        &saved.config.generated
    ));
}
