mod common;
use common::Fixture;
use relship::{execute, model::Receipt, plan, source, verify};
use std::fs;

#[test]
fn build_only_cannot_be_promoted_by_verify() {
    let f = Fixture::new();
    let plan = plan::create(&f.root).unwrap();
    let output = f.output("build-only");
    let receipt = execute::run(&f.root, &plan, &output, true).unwrap();
    assert_eq!(receipt.status, "build-only");
    assert!(output.join("build-only/SHA256SUMS").exists());
    assert!(!output.join("verified").exists());
    assert!(verify::verify(&f.root, &output).is_err());
}

#[test]
fn init_inspects_real_workspace_and_refuses_overwrite() {
    let f = Fixture::new();
    assert!(!f.cli(&["init"]).status.success());
    fs::remove_file(f.root.join("release.toml")).unwrap();
    let out = f.cli(&["init"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let config = relship::config::load(&f.root).unwrap();
    assert_eq!(config.products[0].binaries, ["sparrow"]);
    assert!(!f.cli(&["doctor"]).status.success());
    assert!(!f.cli(&["init"]).status.success());
}

#[cfg(unix)]
#[test]
fn generated_assets_and_product_hooks_work_with_credentials_removed() {
    let f = Fixture::new();
    f.generated("mkdir -p target/assets\nprintf 'manual\\n' > target/assets/sparrow.1\n");
    fs::write(f.root.join("release/check.sh"), "set -eu\ntest -z \"${GITHUB_TOKEN:-}\"\ntest -z \"${CARGO_REGISTRY_TOKEN:-}\"\ntest \"$(\"$KIT_BINARY\" --json)\" = chirp\ntest -f \"$KIT_ARCHIVE_DIR/man/sparrow.1\"\n").unwrap();
    f.replace(
        "assets = [",
        "checks = [{command = [\"sh\", \"release/check.sh\"]}]\nassets = [",
    );
    let plan = plan::create(&f.root).unwrap();
    let path = f.output("plan.json");
    fs::write(&path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let output = f.output("generated");
    let out = f
        .command(&[
            "rehearse",
            "--plan",
            path.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .env("GITHUB_TOKEN", "fixture-credential")
        .env("CARGO_REGISTRY_TOKEN", "fixture-credential")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::remove_dir_all(f.root.join("target/assets")).unwrap();
    assert!(verify::verify(&f.root, &output).is_ok());
    assert!(
        !fs::read_to_string(output.join("logs/commands.json"))
            .unwrap()
            .contains("fixture-credential")
    );
}

#[cfg(unix)]
#[test]
fn failed_missing_timed_out_and_mutating_preparations_never_expose_success() {
    for (name, script) in [
        ("failed", "exit 7\n"),
        ("missing", "mkdir -p target/assets\n"),
        ("timed-out", "sleep 20 & wait\n"),
        (
            "mutated",
            "mkdir -p target/assets\nprintf manual > target/assets/sparrow.1\nprintf changed > README.md\n",
        ),
    ] {
        let f = Fixture::new();
        f.generated(script);
        if name == "timed-out" {
            f.replace("schema = 1", "schema = 1\ntimeout-seconds = 1");
        }
        let plan = plan::create(&f.root).unwrap();
        let output = f.output(name);
        assert!(
            execute::run(&f.root, &plan, &output, false).is_err(),
            "{name}"
        );
        assert!(!output.join("verified").exists(), "{name}");
        let receipt: Receipt =
            serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
        assert_eq!(receipt.status, "failed");
        assert!(receipt.error.is_some());
        assert!(output.join("logs/commands.json").exists());
    }
}

#[test]
fn wrong_complete_version_token_is_rejected() {
    let f = Fixture::new();
    let path = f.root.join("src/main.rs");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(path, text.replace("sparrow 0.4.2", "sparrow 0.4.20")).unwrap();
    f.commit();
    let plan = plan::create(&f.root).unwrap();
    let output = f.output("wrong-version");
    assert!(execute::run(&f.root, &plan, &output, false).is_err());
    assert!(!output.join("verified").exists());
}

#[cfg(unix)]
#[test]
fn symlink_inputs_and_external_cargo_config_are_rejected() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    fs::create_dir_all(f.root.parent().unwrap().join(".cargo")).unwrap();
    fs::write(
        f.root.parent().unwrap().join(".cargo/config.toml"),
        "[build]\njobs=1\n",
    )
    .unwrap();
    assert!(source::snapshot(&f.root).is_err());
    fs::remove_dir_all(f.root.parent().unwrap().join(".cargo")).unwrap();
    fs::remove_file(f.root.join("README.md")).unwrap();
    symlink("Cargo.toml", f.root.join("README.md")).unwrap();
    f.commit();
    assert!(plan::create(&f.root).is_err());
}

#[test]
fn hidden_dirty_bytes_and_ignored_cargo_home_config_are_rejected() {
    let f = Fixture::new();
    common::checked(
        std::process::Command::new("git")
            .args(["update-index", "--assume-unchanged", "src/main.rs"])
            .current_dir(&f.root),
    );
    fs::write(
        f.root.join("src/main.rs"),
        "fn main() { println!(\"uncommitted\"); }\n",
    )
    .unwrap();
    let error = source::snapshot(&f.root).unwrap_err();
    assert!(error.to_string().contains("committed blob"), "{error}");
    let f = Fixture::new();
    let home = f.root.join("target/cargo-home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("config.toml"), "[build]\njobs=1\n").unwrap();
    let out = f
        .command(&["plan"])
        .env("CARGO_HOME", home)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("effective Cargo configuration must be tracked")
    );
}
