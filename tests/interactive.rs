use std::{fs, process::Command};
mod common;

#[test]
fn bare_nonterminal_invocation_shows_help_without_project_or_input() {
    let project = tempfile::tempdir().unwrap();
    for executable in [
        env!("CARGO_BIN_EXE_relship-lab"),
        env!("CARGO_BIN_EXE_cli-release-kit-engine"),
    ] {
        let result = Command::new(executable)
            .current_dir(project.path())
            .env_clear()
            .env("PATH", project.path())
            .output()
            .unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.contains("Usage:"));
        assert!(text.contains("settings"));
        assert!(text.contains("menu"));
        assert!(fs::read_dir(project.path()).unwrap().next().is_none());
    }
}

#[test]
fn explicit_interactive_entries_reject_pipes_before_project_discovery() {
    let project = tempfile::tempdir().unwrap();
    for entry in ["menu", "settings"] {
        let result = Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .current_dir(project.path())
            .env_clear()
            .env("PATH", project.path())
            .arg(entry)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(error.contains("requires terminal"), "{error}");
        assert!(!error.contains("Git"), "{error}");
        assert!(fs::read_dir(project.path()).unwrap().next().is_none());
    }
}

#[test]
fn explicit_json_commands_remain_source_free_and_noninteractive() {
    let project = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .current_dir(project.path())
        .env_clear()
        .env("PATH", project.path())
        .args(["build-info", "--json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(value["package"], "relship");
    assert!(!String::from_utf8_lossy(&result.stdout).contains("Project settings"));
}

#[cfg(unix)]
mod terminal {
    use super::*;
    use crate::common::terminal::Session;

    #[test]
    fn real_terminal_home_can_exit_without_a_git_project() {
        let project = tempfile::tempdir().unwrap();
        let mut session = Session::start(project.path(), &[]);
        session.until("relship");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert!(fs::read_dir(project.path()).unwrap().next().is_none());
    }

    #[test]
    fn real_terminal_cancellation_restores_terminal_modes() {
        let project = tempfile::tempdir().unwrap();
        let mut session = Session::start(project.path(), &["menu"]);
        session.until("Exit");
        session.send(b"\x03");
        let result = session.finish();
        assert_eq!(result.code(), Some(130), "{}", session.output);
    }

    #[test]
    fn settings_cancellation_and_save_require_separate_confirmation() {
        let fixture = crate::common::Fixture::new();
        let path = fixture.root.join("release.toml");
        let before = fs::read(&path).unwrap();
        let document = relship::settings::Document::load(&fixture.root).unwrap();
        let choices: Vec<_> = document
            .target_choices()
            .into_iter()
            .filter(|c| c.available)
            .collect();
        let index = choices.iter().position(|c| !c.selected).unwrap();

        // Complete the proposal, then decline the final write confirmation.
        let mut session = Session::start(&fixture.root, &["settings"]);
        session.until("Project settings");
        session.until("Run project doctor");
        session.choose(1);
        session.until("Choose global targets");
        for _ in 0..index {
            session.send(b"\x1b[B");
        }
        session.send(b" \r");
        session.until("Save exactly this release.toml proposal?");
        session.send(b"n");
        session.until("Run project doctor");
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert_eq!(fs::read(&path).unwrap(), before);

        // Repeat the same edit, then explicitly accept the reviewed proposal.
        let mut session = Session::start(&fixture.root, &["settings"]);
        session.until("Run project doctor");
        session.choose(1);
        session.until("Choose global targets");
        for _ in 0..index {
            session.send(b"\x1b[B");
        }
        session.send(b" \r");
        session.until("Save exactly this release.toml proposal?");
        session.send(b"y");
        session.until("Run project doctor");
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        let after = relship::settings::Document::load(&fixture.root).unwrap();
        assert!(after.current_targets().contains(&choices[index].key));
        assert!(
            String::from_utf8(fs::read(path).unwrap())
                .unwrap()
                .contains("README.md")
        );
        // Source-bound planning still rejects the uncommitted settings change.
        assert!(relship::plan::create(&fixture.root).is_err());
    }

    #[test]
    fn schema1_plan_can_be_built_and_verified_from_the_terminal() {
        let fixture = crate::common::Fixture::new();
        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(0);
        session.until("Save and build this plan");
        session.choose(2);
        session.until("Write this immutable plan to a fresh file?");
        session.send(b"y");
        session.until("Build this saved plan now?");
        session.send(b"y");
        session.until_after_build("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert!(
            !session.output.contains("Operation stopped"),
            "{}",
            session.output
        );
        let base = fixture.root.join("target/relship/interactive");
        let runs: Vec<_> = fs::read_dir(base)
            .unwrap()
            .map(|p| p.unwrap().path())
            .collect();
        assert_eq!(runs.len(), 1);
        let attempt = runs[0].join("attempt");
        let receipt = relship::verify::verify(&fixture.root, &attempt).unwrap();
        assert_eq!(receipt.status, "verified");
        assert!(attempt.join("verified/SHA256SUMS").is_file());
    }

    #[test]
    fn preview_cancellation_writes_no_plan_and_errors_return_home() {
        let fixture = crate::common::Fixture::new();
        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(0);
        session.until("Save and build this plan");
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success());
        assert!(!fixture.root.join("target/relship/interactive").exists());

        fs::write(fixture.root.join("README.md"), "changed source\n").unwrap();
        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(0);
        session.until("Operation stopped:");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success());
        assert!(!fixture.root.join("target/relship/interactive").exists());
    }

    #[test]
    fn github_stage_cancel_does_not_load_credentials_or_write_any_attempt() {
        let fixture = crate::common::Fixture::new();
        let mut plan = relship::github::model::Plan {
            schema: 1,
            id: String::new(),
            implementation: relship::model::IMPLEMENTATION.into(),
            engine_source_id: relship::cohort::model::ENGINE_SOURCE_ID.into(),
            collection_id: "1".repeat(64),
            policy_id: "2".repeat(64),
            source_commit: "3".repeat(40),
            repository: relship::github::model::Repository {
                id: 7,
                full_name: "fixture/never-contact".into(),
            },
            tag: "v0.4.2".into(),
            create_tag_if_missing: false,
            title: "Fixture draft".into(),
            notes: "Terminal cancellation test".into(),
            prerelease: false,
            assets: vec![relship::github::model::Asset {
                name: "SHA256SUMS".into(),
                size: 1,
                sha256: "4".repeat(64),
            }],
        };
        plan.id = relship::github::plan::id(&plan).unwrap();
        relship::github::plan::shape(&plan).unwrap();
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("draft-plan.json");
        fs::write(&path, serde_json::to_vec(&plan).unwrap()).unwrap();
        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(3);
        session.until("Inspect / verify / resume an existing draft attempt");
        session.choose(2);
        session.until("Saved GitHub draft plan file");
        session.send(format!("{}\r", path.display()).as_bytes());
        session.until("Verified collection directory");
        session.send(b"nonexistent-collection\r");
        session.until("Trusted merge policy file");
        session.send(b"nonexistent-policy.json\r");
        session.until("Create this remote draft using exactly the saved plan?");
        assert!(session.output.contains("fixture/never-contact"));
        assert!(session.output.contains(&plan.source_commit));
        assert!(session.output.contains(&plan.assets[0].sha256));
        session.send(b"n");
        session.until("Inspect / verify / resume an existing draft attempt");
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert!(
            !session.output.contains("Operation stopped"),
            "{}",
            session.output
        );
        assert!(!fixture.root.join("target/relship/interactive").exists());
    }

    #[test]
    fn settings_from_a_git_subdirectory_edits_the_root_contract() {
        let fixture = crate::common::Fixture::new();
        let before = fs::read(fixture.root.join("release.toml")).unwrap();
        let mut session = Session::start(&fixture.root.join("src"), &["settings"]);
        session.until("Run project doctor");
        assert!(!session.output.contains("No release.toml exists"));
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);
        assert!(!fixture.root.join("src/release.toml").exists());
    }

    #[test]
    fn schema2_worker_plan_uses_assign_then_worker_from_the_terminal() {
        let fixture = crate::common::Fixture::new();
        fs::remove_file(fixture.root.join("release.toml")).unwrap();
        relship::v2::plan::initialize(&fixture.root, ".", "rust", None).unwrap();
        fixture.commit();
        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(0);
        session.until("Worker assignment (protocol 3)");
        session.choose(1);
        session.until("Inspect exact commands and complete plan JSON");
        session.choose(2);
        session.until("Write this immutable plan to a fresh file?");
        session.send(b"y");
        session.until("Choose worker units");
        session.send(b"\r");
        session.until("Mark reviewed units retry-safe");
        session.send(b"\r");
        session.until("Write this assignment and execute its selected units?");
        session.send(b"y");
        session.until_after_build("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert!(
            !session.output.contains("Operation stopped"),
            "{}",
            session.output
        );
        let runs: Vec<_> = fs::read_dir(fixture.root.join("target/relship/interactive"))
            .unwrap()
            .map(|p| p.unwrap().path())
            .collect();
        assert_eq!(runs.len(), 1);
        let output = runs[0].join("attempt");
        let receipt = relship::cohort::run::verify_run(&fixture.root, &output).unwrap();
        assert_eq!(receipt.status, "complete");
        let assignment: relship::cohort::model::Assignment =
            relship::cohort::io::read_json(&output.join("assignment.json")).unwrap();
        assert!(assignment.retry_safe_units.is_empty());
        assert_eq!(receipt.units.len(), 1);
        assert!(output.join("result/bundle.json").is_file());
    }

    #[test]
    fn interrupted_hook_unit_can_receive_explicit_retry_permission_in_the_menu() {
        use relship::{cohort, model::Hook, v2};
        let fixture = crate::common::Fixture::new();
        let marker = fixture.output("reviewed-hook-ready");
        let target = v2::model::Target {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            abi: if cfg!(target_os = "linux") {
                Some(
                    if cfg!(target_env = "musl") {
                        "musl"
                    } else {
                        "gnu"
                    }
                    .into(),
                )
            } else {
                None
            },
        };
        let config = v2::model::Config {
            schema: 2,
            timeout_seconds: 120,
            targets: vec![target.clone()],
            products: vec![v2::model::Product {
                id: "sparrow".into(),
                directory: ".".into(),
                binaries: vec!["sparrow".into()],
                build: v2::model::Builder::Rust {
                    package: "sparrow".into(),
                    manifest: "Cargo.toml".into(),
                    features: vec![],
                    default_features: true,
                },
                targets: vec![target.key()],
                assets: vec![],
                prepare: vec![Hook {
                    command: vec!["sh".into(), "release/retry.sh".into()],
                    env: Default::default(),
                }],
                checks: vec![],
                version_args: vec!["--version".into()],
                version_binaries: None,
            }],
        };
        fs::create_dir(fixture.root.join("release")).unwrap();
        fs::write(
            fixture.root.join("release/retry.sh"),
            format!(
                "test -f '{}'\n",
                marker.to_str().unwrap().replace('\'', "'\\''")
            ),
        )
        .unwrap();
        fs::write(
            fixture.root.join("release.toml"),
            toml::to_string_pretty(&config).unwrap(),
        )
        .unwrap();
        fixture.commit();
        let plan = cohort::plan::create(&fixture.root).unwrap();
        let assignment =
            cohort::plan::assignment(&plan, vec![0], vec![], false, None, None).unwrap();
        let output = fixture.output("hook-attempt");
        assert!(
            cohort::run::execute(&fixture.root, &plan, &assignment, &output, false, &[], None)
                .is_err()
        );
        assert!(
            cohort::run::execute(&fixture.root, &plan, &assignment, &output, true, &[], None)
                .is_err()
        );
        assert_eq!(
            cohort::run::status(&output).unwrap().status,
            "needs-decision"
        );
        fs::write(&marker, "hook side effect was reviewed\n").unwrap();

        let mut session = Session::start(&fixture.root, &[]);
        session.until("Exit");
        session.choose(2);
        session.until("Attempt or collection directory");
        session.send(format!("{}\r", output.display()).as_bytes());
        session.until("Resume protocol 3 attempt");
        session.choose(3);
        session.until("Allow retry for reviewed units");
        session.send(b" \r");
        session.until("Resume this attempt with these explicit retry permissions?");
        session.send(b"y");
        session.until_after_build("Resume protocol 3 attempt");
        session.send(b"q");
        session.until("Exit");
        session.send(b"q");
        assert!(session.finish().success(), "{}", session.output);
        assert!(
            !session.output.contains("Operation stopped"),
            "{}",
            session.output
        );
        assert_eq!(cohort::run::status(&output).unwrap().status, "complete");
        let receipt = cohort::run::verify_run(&fixture.root, &output).unwrap();
        assert_eq!(receipt.units.len(), 1);
    }
}
