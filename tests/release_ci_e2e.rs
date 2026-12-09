use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn copy_fixture(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if matches!(name.to_str(), Some("target" | "__pycache__")) {
            continue;
        }
        let from = entry.path();
        let to = destination.join(&name);
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_fixture(&from, &to);
        } else if kind.is_file() {
            fs::copy(&from, &to).unwrap();
        } else {
            panic!("fixture contains an unsupported entry: {}", from.display());
        }
    }
}

fn host_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

fn git(directory: &Path, args: &[&str]) -> Output {
    checked(
        Command::new("git")
            .args(args)
            .current_dir(directory)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    )
}

#[test]
fn current_engine_plans_rehearses_and_verifies_real_fixture_from_fresh_clone() {
    let Some(target) = host_target() else {
        eprintln!("release fixture E2E skipped on this host");
        return;
    };
    let temp = TempDir::new().unwrap();
    let source: PathBuf = temp.path().join("fixture-source");
    copy_fixture(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/sparrow"),
        &source,
    );
    let config_path = source.join("release.toml");
    let config = fs::read_to_string(&config_path).unwrap();
    assert!(config.contains("\"x86_64-unknown-linux-gnu\""));
    fs::write(
        &config_path,
        config.replace("\"x86_64-unknown-linux-gnu\"", &format!("\"{target}\"")),
    )
    .unwrap();

    git(&source, &["init", "-q"]);
    git(&source, &["add", "--all"]);
    git(
        &source,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "fixture",
        ],
    );

    let checkout: PathBuf = temp.path().join("fresh-clone");
    checked(
        Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&source)
            .arg(&checkout)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    );
    assert_eq!(
        checked(
            Command::new("git")
                .args(["status", "--porcelain"])
                .current_dir(&checkout)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
        )
        .stdout,
        b""
    );

    let evidence: PathBuf = temp.path().join("evidence");
    fs::create_dir(&evidence).unwrap();
    let plan: PathBuf = evidence.join("plan.json");
    let attempt: PathBuf = evidence.join("attempt");
    let relship = env!("CARGO_BIN_EXE_relship");

    let planned = checked(
        Command::new(relship)
            .arg("--project")
            .arg(&checkout)
            .args(["plan", "--output"])
            .arg(&plan),
    );
    assert!(
        String::from_utf8_lossy(&planned.stderr).contains("saved to"),
        "{}",
        String::from_utf8_lossy(&planned.stderr)
    );

    checked(
        Command::new(relship)
            .arg("--project")
            .arg(&checkout)
            .args(["rehearse", "--plan"])
            .arg(&plan)
            .arg("--output")
            .arg(&attempt),
    );
    checked(
        Command::new(relship)
            .arg("--project")
            .arg(&checkout)
            .args(["verify", "--output"])
            .arg(&attempt),
    );

    let receipt: Value =
        serde_json::from_slice(&fs::read(attempt.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["status"], "verified");
    assert_eq!(receipt["publication_ready"], false);
    let artifacts = receipt["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(
        artifacts[0]["filename"],
        format!("sparrow-0.4.2-{target}.tar.gz")
    );
    assert!(attempt.join("verified/SHA256SUMS").is_file());
}
