use relship::archive;
use serde_json::Value;
use std::{
    collections::BTreeSet,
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
        if matches!(name.to_str(), Some("target" | ".git" | "__pycache__")) {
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

fn create_fresh_clone(temp: &TempDir, target: &str) -> PathBuf {
    let source = temp.path().join("fixture-source");
    copy_fixture(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/workspace-cli"),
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

    let checkout = temp.path().join("fresh-clone");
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
    checkout
}

fn relship(project: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_relship"));
    command.arg("--project").arg(project).args(args);
    command
}

fn command_strings(task: &Value) -> Vec<String> {
    task["command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn workspace_consumer_fresh_clone_journey_and_offline_tamper_rejection() {
    let Some(target) = host_target() else {
        eprintln!("workspace consumer E2E skipped on this host");
        return;
    };
    let temp = TempDir::new().unwrap();
    let checkout = create_fresh_clone(&temp, target);
    let evidence = temp.path().join("evidence");
    fs::create_dir(&evidence).unwrap();
    let plan_path = evidence.join("plan.json");
    let attempt = evidence.join("attempt");

    let planned = checked(relship(&checkout, &["plan", "--output"]).arg(&plan_path));
    assert!(
        String::from_utf8_lossy(&planned.stderr).contains("saved to"),
        "{}",
        String::from_utf8_lossy(&planned.stderr)
    );

    let plan: Value = serde_json::from_slice(&fs::read(&plan_path).unwrap()).unwrap();
    assert_eq!(plan["config"]["targets"][0], target);
    assert_eq!(plan["products"][0]["package"], "parcel");
    assert_eq!(plan["products"][0]["manifest"], "crates/parcel/Cargo.toml");
    assert_eq!(plan["products"][0]["version"], "1.2.3");
    assert_eq!(plan["products"][0]["default_features"], false);
    assert_eq!(
        plan["products"][0]["features"],
        serde_json::json!(["release"])
    );
    assert_eq!(
        plan["products"][0]["binaries"],
        serde_json::json!(["parcel", "parcelctl"])
    );
    assert_eq!(
        plan["products"][0]["version_binaries"],
        serde_json::json!(["parcel"])
    );
    assert_eq!(
        plan["outputs"][0]["filename"],
        format!("parcel-1.2.3-{target}.tar.gz")
    );

    let tasks = plan["tasks"].as_array().unwrap();
    let build = tasks
        .iter()
        .find(|task| task["kind"] == "cargo-build")
        .unwrap();
    let build_argv = command_strings(build);
    for expected in [
        "cargo",
        "build",
        "--locked",
        "--release",
        "--package",
        "parcel",
        "--bin",
        "parcelctl",
        "--no-default-features",
        "--features",
        "release",
    ] {
        assert!(
            build_argv.iter().any(|argument| argument == expected),
            "build command is missing {expected:?}: {build_argv:?}"
        );
    }
    assert_eq!(
        tasks
            .iter()
            .filter(|task| task["kind"] == "version-check")
            .count(),
        1
    );
    assert_eq!(
        tasks
            .iter()
            .filter(|task| task["kind"] == "product-check")
            .count(),
        1
    );

    checked(
        relship(&checkout, &["rehearse", "--plan"])
            .arg(&plan_path)
            .arg("--output")
            .arg(&attempt),
    );
    checked(relship(&checkout, &["verify", "--output"]).arg(&attempt));

    let receipt: Value =
        serde_json::from_slice(&fs::read(attempt.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["status"], "verified");
    assert_eq!(receipt["publication_ready"], false);
    assert_eq!(receipt["artifacts"].as_array().unwrap().len(), 1);
    assert_eq!(
        receipt["artifacts"][0]["filename"],
        format!("parcel-1.2.3-{target}.tar.gz")
    );
    for key in ["cargo", "rustc", "engine_sha256"] {
        assert!(
            receipt["toolchain"][key]
                .as_str()
                .is_some_and(|v| !v.is_empty())
        );
    }

    let archive_path = attempt
        .join("verified")
        .join(format!("parcel-1.2.3-{target}.tar.gz"));
    let members = archive::inspect(&archive_path).unwrap();
    let names: BTreeSet<_> = members.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "parcel",
            "parcelctl",
            "share/parcel/catalog.json",
            "share/man/man1/parcel.1",
            "share/man/man1/parcelctl.1",
            "completions/parcel.bash",
            "share/doc/parcel/README.md",
            "share/doc/parcel/LICENSE",
        ])
    );
    assert!(members["parcel"].executable);
    assert!(members["parcelctl"].executable);
    assert!(!members["share/parcel/catalog.json"].executable);
    assert_eq!(
        members["share/parcel/catalog.json"].bytes,
        b"{\"formats\":[\"manifest\",\"receipt\"],\"schema\":1}\n"
    );
    assert_eq!(
        fs::read_to_string(attempt.join("verified/SHA256SUMS"))
            .unwrap()
            .trim()
            .split_once("  ")
            .unwrap()
            .0,
        receipt["artifacts"][0]["sha256"].as_str().unwrap()
    );

    let installed = attempt.join("work/run-0-0");
    let channel = checked(Command::new(installed.join("parcel")).arg("--channel"));
    assert_eq!(channel.stdout, b"stable\n");
    let catalog = checked(Command::new(installed.join("parcel")).arg("catalog"));
    assert_eq!(
        serde_json::from_slice::<Value>(&catalog.stdout).unwrap(),
        serde_json::json!({"formats": ["manifest", "receipt"], "schema": 1})
    );
    let helper = checked(Command::new(installed.join("parcelctl")).arg("inspect"));
    assert_eq!(helper.stdout, b"catalog ok\n");
    let invalid = Command::new(installed.join("parcel"))
        .arg("unknown")
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert_eq!(
        invalid.stderr,
        b"usage: parcel --version|--channel|catalog\n"
    );
    assert_eq!(
        fs::read_to_string(attempt.join("logs/check-0-0-0.stdout")).unwrap(),
        "consumer check stdout\n"
    );
    assert_eq!(
        fs::read_to_string(attempt.join("logs/check-0-0-0.stderr")).unwrap(),
        "consumer check stderr\n"
    );

    let tampered = evidence.join("tampered");
    fs::create_dir(&tampered).unwrap();
    fs::copy(attempt.join("plan.json"), tampered.join("plan.json")).unwrap();
    fs::copy(attempt.join("receipt.json"), tampered.join("receipt.json")).unwrap();
    fs::create_dir(tampered.join("verified")).unwrap();
    fs::copy(
        &archive_path,
        tampered
            .join("verified")
            .join(archive_path.file_name().unwrap()),
    )
    .unwrap();
    fs::copy(
        attempt.join("verified/SHA256SUMS"),
        tampered.join("verified/SHA256SUMS"),
    )
    .unwrap();
    let tampered_archive = tampered
        .join("verified")
        .join(archive_path.file_name().unwrap());
    let entries: BTreeSet<_> = fs::read_dir(tampered.join("verified"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        entries,
        BTreeSet::from([
            "SHA256SUMS".to_owned(),
            archive_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        ])
    );
    let mut bytes = fs::read(&tampered_archive).unwrap();
    bytes.push(0);
    fs::write(&tampered_archive, bytes).unwrap();
    let rejected = relship(&checkout, &["verify", "--output"])
        .arg(&tampered)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("archive digest changed"),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
}
