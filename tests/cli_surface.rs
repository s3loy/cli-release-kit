use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn run(binary: &str, args: &[&str]) -> Output {
    Command::new(binary).args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn lists_command(help: &str, command: &str) -> bool {
    help.lines().any(|line| {
        line.trim_start()
            .strip_prefix(command)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

fn fixture() -> (TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("consumer");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"stable-cli\"\nversion = \"1.2.3\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    match std::env::args().nth(1).as_deref() {\n        Some(\"--version\") => println!(\"stable-cli 1.2.3\"),\n        _ => std::process::exit(2),\n    }\n}\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "/target/\n").unwrap();
    let lockfile = Command::new(env!("CARGO"))
        .args(["generate-lockfile", "--offline"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert_success("cargo generate-lockfile", &lockfile);
    git(&root, &["init", "-q"]);
    commit(&root, "initial source");
    (temp, root)
}

fn git(root: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert_success(&format!("git {args:?}"), &output);
    output
}

fn commit(root: &Path, message: &str) {
    git(root, &["add", "--all"]);
    git(
        root,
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
            message,
        ],
    );
}

fn stable(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_relship"))
        .arg("--project")
        .arg(root)
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
}

fn lab(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .arg("--project")
        .arg(root)
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
}

#[test]
fn default_help_exposes_only_the_stable_flow() {
    let output = run(env!("CARGO_BIN_EXE_relship"), &["--help"]);
    assert_success("relship --help", &output);
    let help = stdout(&output);
    for command in ["init", "doctor", "plan", "rehearse", "status", "verify"] {
        assert!(
            lists_command(&help, command),
            "stable help omitted {command}:\n{help}"
        );
    }
    for experimental in [
        "menu",
        "settings",
        "environment",
        "targets",
        "runtime",
        "migrate",
        "ci",
        "build-info",
        "github",
        "assign",
        "worker",
        "resume",
        "export",
        "import",
        "keygen",
        "rebuild",
        "merge",
    ] {
        assert!(
            !lists_command(&help, experimental),
            "stable help exposed experimental command {experimental}:\n{help}"
        );
    }
}

#[test]
fn lab_binary_exposes_experimental_commands() {
    let help = run(env!("CARGO_BIN_EXE_relship-lab"), &["--help"]);
    assert_success("relship-lab --help", &help);
    let help = stdout(&help);
    for command in ["github", "worker", "assign", "ci", "environment", "targets"] {
        assert!(
            lists_command(&help, command),
            "lab help omitted {command}:\n{help}"
        );
    }

    let github_help = run(env!("CARGO_BIN_EXE_relship-lab"), &["github", "--help"]);
    assert_success("relship-lab github --help", &github_help);
    assert!(stdout(&github_help).contains("auth"));
}

#[test]
fn stable_binary_rejects_experimental_commands_with_a_lab_hint() {
    let output = run(env!("CARGO_BIN_EXE_relship"), &["github", "--help"]);
    assert!(!output.status.success());
    let error = stderr(&output);
    assert!(error.contains("relship-lab github"), "{error}");
}

#[test]
fn cargo_metadata_declares_both_product_binaries() {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert_success("cargo metadata", &output);
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let package = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"] == "relship")
        .unwrap();
    let binaries: Vec<&str> = package["targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|target| {
            target["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
        .filter_map(|target| target["name"].as_str())
        .collect();
    assert!(binaries.contains(&"relship"), "{binaries:?}");
    assert!(binaries.contains(&"relship-lab"), "{binaries:?}");
    assert!(Path::new(env!("CARGO_BIN_EXE_relship")).is_file());
    assert!(Path::new(env!("CARGO_BIN_EXE_relship-lab")).is_file());
}

#[test]
fn stable_quickstart_rehearses_and_verifies_a_rust_cli() {
    let (_temp, root) = fixture();
    let init = stable(&root, &["init"]);
    assert_success("relship init", &init);
    commit(&root, "add release contract");

    let doctor = stable(&root, &["doctor", "--human"]);
    assert_success("relship doctor", &doctor);
    assert!(
        stdout(&doctor).contains("ready_to_plan: true") || stdout(&doctor).contains("planning: ok"),
        "doctor stdout:\n{}\nstderr:\n{}",
        stdout(&doctor),
        stderr(&doctor)
    );

    let plan = stable(&root, &["plan", "--output", "target/release-kit/plan.json"]);
    assert_success("relship plan", &plan);

    let attempt = stable(
        &root,
        &[
            "rehearse",
            "--plan",
            "target/release-kit/plan.json",
            "--output",
            "target/release-kit/attempt-1",
        ],
    );
    assert_success("relship rehearse", &attempt);

    let status = stable(
        &root,
        &[
            "status",
            "--output",
            "target/release-kit/attempt-1",
            "--json",
        ],
    );
    assert_success("relship status", &status);
    let receipt: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(receipt["schema"], 1);

    let verify = stable(
        &root,
        &["verify", "--output", "target/release-kit/attempt-1"],
    );
    assert_success("relship verify", &verify);
    assert!(
        root.join("target/release-kit/attempt-1/verified/SHA256SUMS")
            .is_file()
    );
}

#[test]
fn stable_commands_refuse_experimental_schemas() {
    let (_temp, root) = fixture();
    let init = lab(&root, &["init", "--builder", "rust"]);
    assert_success("relship-lab init", &init);
    commit(&root, "add experimental release contract");

    for command in ["doctor", "plan"] {
        let output = stable(&root, &[command]);
        assert!(!output.status.success(), "{command} unexpectedly succeeded");
        assert!(
            stderr(&output).contains(&format!("relship-lab {command}")),
            "{}",
            stderr(&output)
        );
    }
}
