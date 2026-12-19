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
        "distribution",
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
    for command in [
        "github",
        "worker",
        "assign",
        "ci",
        "environment",
        "targets",
        "distribution",
    ] {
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
    for name in ["github", "distribution"] {
        let output = run(env!("CARGO_BIN_EXE_relship"), &[name, "--help"]);
        assert!(!output.status.success());
        let error = stderr(&output);
        assert!(error.contains(&format!("relship-lab {name}")), "{error}");
    }
    let typo = run(env!("CARGO_BIN_EXE_relship"), &["paln"]);
    assert!(!typo.status.success());
    assert!(stderr(&typo).contains("relship --help"));
    assert!(!stderr(&typo).contains("relship-lab"));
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
            "--human",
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
    let file = &receipt["artifacts"][0];
    let name = file["filename"].as_str().unwrap();
    let digest = file["sha256"].as_str().unwrap();
    assert_eq!(digest.len(), 64);

    let verify = stable(
        &root,
        &[
            "verify",
            "--human",
            "--output",
            "target/release-kit/attempt-1",
        ],
    );
    assert_success("relship verify", &verify);
    for output in [&attempt, &verify] {
        let text = stdout(output);
        for value in [name, digest, "1 member", "verified", "SHA256SUMS"] {
            assert!(text.contains(value), "missing {value} in {text}");
        }
    }
    assert!(stdout(&verify).contains("1 archive ("));
    assert!(stdout(&verify).contains("relship-lab distribution report --attempt"));
    assert!(
        root.join("target/release-kit/attempt-1/verified/SHA256SUMS")
            .is_file()
    );
    let dir = "target/release-kit/attempt-1";
    let archive = root.join(dir).join("verified").join(name);
    let original = fs::read(&archive).unwrap();
    fs::write(&archive, b"changed after rehearsal").unwrap();
    let recorded = stable(&root, &["status", "--output", dir]);
    assert_success("read saved status", &recorded);
    assert!(stdout(&recorded).contains("Saved receipt only"));
    assert!(stdout(&recorded).contains(digest));
    let changed = stable(&root, &["verify", "--output", dir, "--json"]);
    assert!(!changed.status.success());
    assert!(changed.stdout.is_empty());
    fs::write(&archive, original).unwrap();
    let json = stable(&root, &["verify", "--output", dir, "--json"]);
    assert_success("verify restored files", &json);
    assert_eq!(
        serde_json::from_slice::<Value>(&json.stdout).unwrap(),
        receipt
    );

    let mut interrupted = receipt;
    interrupted["status"] = "failed".into();
    interrupted["error"] = Value::Null;
    fs::write(
        root.join(dir).join("receipt.json"),
        serde_json::to_vec(&interrupted).unwrap(),
    )
    .unwrap();
    let recorded = stable(&root, &["status", "--output", dir]);
    assert_success("read interrupted status", &recorded);
    assert!(stdout(&recorded).contains("no final result recorded"));
    assert!(!stdout(&recorded).contains("SHA256SUMS"));
}

#[test]
fn preview_lists_release_contents_and_does_not_replace_saved_plans() {
    let (_temp, root) = fixture();
    assert_success("init", &stable(&root, &["init"]));
    fs::write(root.join("LICENSE"), "Test license").unwrap();
    let path = root.join("release.toml");
    let config = fs::read_to_string(&path)
        .unwrap()
        .replace(
            "assets = []",
            "assets = [{ source = \"LICENSE\", path = \"doc/LICENSE\" }]",
        )
        .replace("generated = []", "generated = [\"target/resources\"]")
        .replace(
            "prepare = []",
            r#"prepare = [{ command = ["echo", "one argument"] }]"#,
        )
        .replace(
            "checks = []",
            r#"checks = [{ command = ["echo", "check"], env = { MODE = "hidden-value" } }]"#,
        );
    fs::write(path, config).unwrap();
    commit(&root, "add asset and generated files");
    let preview = stable(&root, &["plan", "--human"]);
    assert_success("plan preview", &preview);
    let text = stdout(&preview);
    assert!(!text.contains("hidden-value"));
    for needle in [
        "Source commit",
        "Engine source",
        r#"["echo", "one argument"]"#,
        r#"["echo", "check"]"#,
        "env   MODE",
        "Clean before each target  target/resources",
        "stable-cli 1.2.3",
        "LICENSE -> doc/LICENSE",
        "Version checks  stable-cli",
        "Archive  stable-cli-1.2.3-",
        "Binaries  stable-cli",
        "Preview only",
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    let relative = "target/release-kit/plan.json";
    let saved = root.join(relative);
    assert!(!saved.exists());
    let machine = stable(&root, &["plan", "--json"]);
    assert_success("plan --json", &machine);
    let plan: Value = serde_json::from_slice(&machine.stdout).unwrap();
    assert_eq!(plan["config"]["generated"][0], "target/resources");
    for args in [
        &["plan", "--human", "--json"][..],
        &["plan", "--json", "--output", relative],
        &["doctor", "--human", "--json"],
        &["plan", "--output", "target/resources/would-disappear.json"],
    ] {
        assert!(!stable(&root, args).status.success(), "{args:?}");
    }
    assert!(!saved.exists());
    assert!(!root.join("target/resources").exists());
    assert_success("save", &stable(&root, &["plan", "--output", relative]));
    let bytes = fs::read(&saved).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), plan);
    let again = stable(&root, &["plan", "--output", relative]);
    assert!(!again.status.success());
    assert!(stderr(&again).contains("plan-2.json"));
    assert_eq!(fs::read(saved).unwrap(), bytes);
    let doctor = stable(&root, &["doctor", "--json"]);
    assert_success("doctor --json", &doctor);
    let doctor: Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert!(
        doctor["next_step"]
            .as_str()
            .unwrap()
            .contains("plan-2.json")
    );
}

#[test]
fn plan_and_retry_hints_stay_out_of_generated_directories() {
    let (_temp, root) = fixture();
    assert_success("init", &stable(&root, &["init"]));
    let path = root.join("release.toml");
    let config = fs::read_to_string(&path).unwrap().replace(
        "generated = []",
        "generated = [\"target/release-kit\", \"target/release-kit-2/attempt-1/resources\"]",
    );
    fs::write(path, config).unwrap();
    commit(&root, "reserve generated directories");
    let preview = stable(&root, &["plan", "--human"]);
    assert_success("choose a safe plan", &preview);
    assert!(stdout(&preview).contains("release-kit-2"));
    let save = stable(
        &root,
        &["plan", "--output", "target/release-kit-2/plan.json"],
    );
    assert_success("save safely", &save);
    assert!(stderr(&save).contains("attempt-2"), "{}", stderr(&save));

    #[cfg(unix)]
    {
        let alias = root.parent().unwrap().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        for name in ["src/other/plan.json", "target/release-kit/new/plan.json"] {
            let out = alias.join(name);
            let blocked = stable(&root, &["plan", "--output", out.to_str().unwrap()]);
            assert!(!blocked.status.success(), "accepted {name}");
            assert!(!out.parent().unwrap().exists());
        }
    }
}

#[test]
fn build_only_hint_keeps_the_project_and_suggests_a_fresh_run() {
    let (temp, root) = fixture();
    let dir = temp
        .path()
        .canonicalize()
        .unwrap()
        .join("a maintainer's runs");
    fs::create_dir(&dir).unwrap();
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_relship"))
            .arg("--project")
            .arg(&root)
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    assert_success("init from elsewhere", &invoke(&["init"]));
    let blocked = invoke(&["doctor", "--human"]);
    assert!(!blocked.status.success());
    assert!(stdout(&blocked).contains("relship --project"));
    commit(&root, "add release contract");
    let saved = invoke(&["plan", "--output", "plan.json"]);
    assert_success("save from elsewhere", &saved);
    assert!(stderr(&saved).contains("relship --project"));
    #[cfg(unix)]
    assert!(stderr(&saved).contains(r"maintainer'\''s runs"));
    let built = invoke(&[
        "rehearse",
        "--plan",
        "plan.json",
        "--output",
        "attempt-1",
        "--skip-runtime",
        "--json",
    ]);
    assert_success("skip runtime", &built);
    let json: Value = serde_json::from_slice(&built.stdout).unwrap();
    assert_eq!(json["status"], "build-only");
    assert!(dir.join("attempt-1/build-only/SHA256SUMS").is_file());
    let next = stderr(&built);
    assert!(
        next.contains("next: relship --project") && next.contains("attempt-2"),
        "{next}"
    );
    assert!(!next.contains("verify --output"));
    assert!(
        !invoke(&["verify", "--output", "attempt-1"])
            .status
            .success()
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
