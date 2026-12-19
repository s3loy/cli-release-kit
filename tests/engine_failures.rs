mod common;
use common::Fixture;
use relship::{execute, model::Receipt, plan, source, verify};
use std::fs;

#[cfg(unix)]
#[test]
fn version_side_effects_cannot_supply_a_missing_archive_member() {
    let f = Fixture::new();
    fs::write(
        f.root.join("src/main.rs"),
        r#"fn main() {
    let defaults = std::env::current_exe().unwrap().with_file_name("defaults.txt");
    match std::env::args().nth(1).as_deref() {
        Some("--version") => {
            std::fs::write(defaults, "chirp").unwrap();
            println!("sparrow 0.4.2");
        }
        Some("--json") if defaults.is_file() => println!("chirp"),
        _ => std::process::exit(3),
    }
}"#,
    )
    .unwrap();
    fs::write(f.root.join("check.sh"), "exec \"$KIT_BINARY\" --json\n").unwrap();
    f.replace(
        "assets = [",
        "checks = [{ command = [\"sh\", \"check.sh\"] }]\nassets = [",
    );
    let saved = plan::create(&f.root).unwrap();
    let output = f.output("missing-defaults");
    let error = execute::run(&f.root, &saved, &output, false).unwrap_err();
    assert!(error.to_string().contains("check-0-0-0"), "{error}");
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.status, "failed");
    assert_eq!(receipt.runtime_checks.unwrap(), ["version-0-0-0"]);
    assert!(!output.join("verified").exists());
    assert!(verify::verify(&f.root, &output).is_err());
}

#[cfg(unix)]
#[test]
fn each_binary_and_each_check_starts_from_pristine_archive_bytes() {
    let f = Fixture::new();
    let binary = r#"fn main() {
    let dir = std::env::current_exe().unwrap().parent().unwrap().to_owned();
    assert!(!dir.join("cache").exists());
    assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "Sparrow fixture\n");
    std::fs::write(dir.join("cache"), "created").unwrap();
    std::fs::write(dir.join("README.md"), "edited").unwrap();
    println!("sparrow 0.4.2");
}"#;
    fs::create_dir(f.root.join("src/bin")).unwrap();
    for path in ["src/main.rs", "src/bin/helper.rs"] {
        fs::write(f.root.join(path), binary).unwrap();
    }
    fs::write(
        f.root.join("check.sh"),
        "set -eu\ntest ! -e \"$KIT_ARCHIVE_DIR/cache\"\n\"$KIT_BINARY\" --version\n",
    )
    .unwrap();
    f.replace(
        "binaries = [\"sparrow\"]",
        "binaries = [\"sparrow\", \"helper\"]\nchecks = [{ command = [\"sh\", \"check.sh\"] }, { command = [\"sh\", \"check.sh\"] }]",
    );
    let saved = plan::create(&f.root).unwrap();
    let output = f.output("pristine");
    execute::run(&f.root, &saved, &output, false).unwrap();
    let receipt = verify::verify(&f.root, &output).unwrap();
    assert_eq!(
        receipt.runtime_checks.unwrap(),
        [
            "version-0-0-0",
            "version-0-0-1",
            "check-0-0-0",
            "check-0-0-1"
        ]
    );
}

#[test]
fn build_only_cannot_be_promoted_by_verify() {
    let f = Fixture::new();
    let plan = plan::create(&f.root).unwrap();
    let output = f.output("build-only");
    let mut receipt = execute::run(&f.root, &plan, &output, true).unwrap();
    assert_eq!(receipt.status, "build-only");
    assert_eq!(receipt.runtime_checks, Some(vec![]));
    assert!(output.join("build-only/SHA256SUMS").exists());
    assert!(!output.join("verified").exists());
    assert!(verify::verify(&f.root, &output).is_err());

    fs::rename(output.join("build-only"), output.join("verified")).unwrap();
    receipt.status = "verified".into();
    for checks in [Some(vec![]), None, Some(vec!["build-0-0".into()])] {
        receipt.runtime_checks = checks;
        fs::write(
            output.join("receipt.json"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        let error = verify::verify(&f.root, &output).unwrap_err();
        assert!(error.to_string().contains("runtime checks"), "{error}");
    }
}

#[test]
fn verify_checks_execution_identities_without_requiring_logs_or_build_outputs() {
    let f = Fixture::new();
    let plan = plan::create(&f.root).unwrap();
    let output = f.output("identities");
    let receipt = execute::run(&f.root, &plan, &output, false).unwrap();
    let path = output.join("receipt.json");
    fs::remove_dir_all(output.join("logs")).unwrap();
    fs::remove_dir_all(output.join("work")).unwrap();
    verify::verify(&f.root, &output).unwrap();

    for (key, value) in [
        ("engine_sha256", "not-a-digest"),
        ("cargo", "  "),
        ("rustc", "rustc 1.96.0\nhost: wrong-host\n"),
        ("rustc", "rustc 1.96.0\n"),
    ] {
        let mut changed = receipt.clone();
        changed.toolchain.insert(key.into(), value.into());
        fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(
            verify::verify(&f.root, &output).is_err(),
            "{key}: {value:?}"
        );
    }
    // Original schema-1 attempts have neither of the new record fields.
    let mut legacy_plan = plan;
    legacy_plan.engine_source_id = None;
    legacy_plan.id = plan::id(&legacy_plan).unwrap();
    let mut legacy_receipt = receipt;
    legacy_receipt.runtime_checks = None;
    legacy_receipt.plan_id = legacy_plan.id.clone();
    fs::write(
        output.join("plan.json"),
        serde_json::to_vec(&legacy_plan).unwrap(),
    )
    .unwrap();
    fs::write(path, serde_json::to_vec(&legacy_receipt).unwrap()).unwrap();
    verify::verify(&f.root, &output).unwrap();
}

#[cfg(unix)]
#[test]
fn build_only_cannot_expose_a_verified_selection_created_by_a_hook() {
    let f = Fixture::new();
    f.generated(
        "mkdir -p target/assets target/attempt/verified\n\
         printf manual > target/assets/sparrow.1\n\
         printf unchecked > target/attempt/verified/sparrow\n",
    );
    let plan = plan::create(&f.root).unwrap();
    let output = f.root.join("target/attempt");
    fs::create_dir_all(f.root.join("target")).unwrap();
    let error = execute::run(&f.root, &plan, &output, true).unwrap_err();
    assert!(error.to_string().contains("verified"), "{error}");
    assert!(!output.join("verified").exists());
    assert!(!output.join("build-only").exists());
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.status, "failed");
    assert_eq!(receipt.runtime_checks, Some(vec![]));
}

#[cfg(unix)]
#[test]
fn changed_attempt_files_fail_before_exposing_a_verified_selection() {
    for (name, change) in [
        ("plan", "printf '{}' > \"$attempt/plan.json\""),
        (
            "staging",
            "mv \"$attempt/staging\" \"$attempt/other\"\nln -s other \"$attempt/staging\"",
        ),
        (
            "checksums",
            "ln \"$attempt/sentinel\" \"$attempt/staging/SHA256SUMS\"",
        ),
        // Change the gzip timestamp without altering any decompressed file.
        (
            "archive",
            "set -- \"$attempt\"/staging/*.tar.gz\nprintf '\\001' | dd of=\"$1\" bs=1 seek=4 conv=notrunc",
        ),
    ] {
        let f = Fixture::new();
        fs::write(
            f.root.join("check.sh"),
            format!(
                "set -eu\n\
                 attempt=\"$KIT_ARCHIVE_DIR/../..\"\n\
                 printf untouched > \"$attempt/sentinel\"\n\
                 {change}\n"
            ),
        )
        .unwrap();
        f.replace(
            "assets = [",
            "checks = [{command = [\"sh\", \"check.sh\"]}]\nassets = [",
        );
        let plan = plan::create(&f.root).unwrap();
        let output = f.output(name);
        let result = execute::run(&f.root, &plan, &output, false);
        assert_eq!(
            fs::read(output.join("sentinel")).unwrap(),
            b"untouched",
            "{name}"
        );
        assert!(result.is_err(), "{name}");
        assert!(
            fs::symlink_metadata(output.join("verified")).is_err(),
            "{name}"
        );
        let receipt: Receipt =
            serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
        assert_eq!(receipt.status, "failed", "{name}");
        assert!(receipt.error.is_some(), "{name}");
        let commands: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(output.join("logs/commands.json")).unwrap()).unwrap();
        let check = commands.last().unwrap();
        assert_eq!(check["label"], "check-0-0-0", "{name}");
        assert_eq!(check["exit_code"], 0, "{name}");
    }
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
    let mut receipt = verify::verify(&f.root, &output).unwrap();
    let checks = receipt.runtime_checks.as_mut().unwrap();
    assert_eq!(*checks, ["version-0-0-0", "check-0-0-0"]);
    checks.reverse();
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    assert!(verify::verify(&f.root, &output).is_err());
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
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.runtime_checks, Some(vec![]));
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
