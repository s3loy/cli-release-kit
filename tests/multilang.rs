use relship::{
    model::{Asset, Hook},
    v2::model::{Action, Builder, Config, Plan, Product, Receipt, Target, TaskState},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    config: Config,
}

fn checked(command: &mut Command) -> Output {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{command:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

fn hook(script: &str) -> Hook {
    Hook {
        command: vec!["sh".into(), "-c".into(), script.into()],
        env: BTreeMap::new(),
    }
}

fn native_target(rust: bool) -> Target {
    Target {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        abi: match (std::env::consts::OS, rust) {
            ("linux", true) => Some(
                if cfg!(target_env = "musl") {
                    "musl"
                } else {
                    "gnu"
                }
                .into(),
            ),
            ("windows", true) => Some("msvc".into()),
            _ => None,
        },
    }
}

fn product(id: &str, directory: &str, binary: &str, build: Builder, target: &Target) -> Product {
    Product {
        id: id.into(),
        directory: directory.into(),
        binaries: vec![binary.into()],
        build,
        targets: vec![target.key()],
        assets: vec![Asset {
            source: "README.md".into(),
            path: "README.md".into(),
        }],
        prepare: vec![],
        checks: vec![],
        version_args: vec!["--version".into()],
        version_binaries: None,
    }
}

impl Fixture {
    fn new(mixed: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("consumer");
        fs::create_dir_all(root.join("tools/go/cmd/gobird")).unwrap();
        fs::write(root.join("README.md"), "Mixed language release fixture\n").unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        fs::write(
            root.join("tools/go/go.mod"),
            "module example.invalid/gobird\n\ngo 1.20\n",
        )
        .unwrap();
        fs::write(
            root.join("tools/go/cmd/gobird/main.go"),
            "package main\nimport (\"fmt\"; \"os\")\nvar version = \"unlinked\"\nfunc main() { if len(os.Args) == 2 && os.Args[1] == \"--version\" { fmt.Println(\"gobird\", version); return }; if len(os.Args) == 2 && os.Args[1] == \"--json\" { fmt.Println(\"chirp\"); return }; os.Exit(2) }\n",
        )
        .unwrap();
        let go_target = native_target(false);
        let mut config = Config {
            schema: 2,
            targets: vec![go_target.clone()],
            products: vec![product(
                "go-cli",
                "tools/go",
                "gobird",
                Builder::Go {
                    version: "0.8.1".into(),
                    packages: vec!["./cmd/gobird".into()],
                    ldflags: vec!["-X".into(), "main.version=0.8.1".into()],
                },
                &go_target,
            )],
            timeout_seconds: 1200,
        };
        if mixed {
            fs::create_dir_all(root.join("tools/rust/cli/src")).unwrap();
            fs::write(root.join("tools/rust/Cargo.toml"), "[workspace]\nmembers=[\"cli\"]\nresolver=\"3\"\n[workspace.package]\nversion=\"0.4.2\"\n").unwrap();
            fs::write(root.join("tools/rust/cli/Cargo.toml"), "[package]\nname=\"rustbird\"\nversion.workspace=true\nedition=\"2024\"\n[features]\ndefault=[\"unwanted\"]\nunwanted=[]\nchirp=[]\n").unwrap();
            fs::write(root.join("tools/rust/cli/src/main.rs"), "#[cfg(any(not(feature=\"chirp\"), feature=\"unwanted\"))]\ncompile_error!(\"configured feature selection was not applied\");\nfn main() { match std::env::args().nth(1).as_deref() { Some(\"--version\") => println!(\"rustbird 0.4.2\"), Some(\"--json\") => println!(\"chirp\"), _ => std::process::exit(2) } }\n").unwrap();
            checked(
                Command::new("cargo")
                    .args(["generate-lockfile", "--offline"])
                    .current_dir(root.join("tools/rust")),
            );
            let rust_target = native_target(true);
            if rust_target != go_target {
                config.targets.push(rust_target.clone());
            }
            config.products.insert(
                0,
                product(
                    "rust-cli",
                    "tools/rust",
                    "rustbird",
                    Builder::Rust {
                        package: "rustbird".into(),
                        manifest: "cli/Cargo.toml".into(),
                        features: vec!["chirp".into()],
                        default_features: false,
                    },
                    &rust_target,
                ),
            );
        }
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        let f = Self {
            _temp: temp,
            root,
            config,
        };
        f.save_config();
        f.commit();
        f
    }

    fn save_config(&self) {
        fs::write(
            self.root.join("release.toml"),
            toml::to_string_pretty(&self.config).unwrap(),
        )
        .unwrap();
    }

    fn commit(&self) {
        checked(
            Command::new("git")
                .args(["add", "--all"])
                .current_dir(&self.root),
        );
        // Identity and hook overrides apply only to this disposable fixture repository.
        checked(
            Command::new("git")
                .args([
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
                ])
                .current_dir(&self.root),
        );
    }

    fn output(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
        command
            .arg("--project")
            .arg(&self.root)
            .args(args)
            .env("CARGO_NET_OFFLINE", "true")
            .env("GOPROXY", "off")
            .env("GOSUMDB", "off")
            .env("GOTOOLCHAIN", "local");
        command
    }

    fn plan(&self, name: &str) -> (PathBuf, Plan) {
        let path = self.output(name);
        checked(&mut self.command(&["plan", "--output", path.to_str().unwrap()]));
        let plan = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        (path, plan)
    }

    fn rehearse(&self, path: &Path, output: &Path, skip: bool) -> Output {
        let mut command = self.command(&[
            "rehearse",
            "--plan",
            path.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ]);
        if skip {
            command.arg("--skip-runtime");
        }
        command.output().unwrap()
    }

    fn receipt(&self, output: &Path) -> Receipt {
        serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap()
    }

    fn verify(&self, output: &Path) -> Output {
        let mut command = self.command(&["verify", "--output", output.to_str().unwrap()]);
        #[cfg(unix)]
        {
            let minimal = self.output("verify-git-only");
            if !minimal.exists() {
                self.minimal_path("verify-git-only", &["git"]);
            }
            command.env("PATH", minimal);
        }
        command.output().unwrap()
    }

    #[cfg(unix)]
    fn minimal_path(&self, name: &str, programs: &[&str]) -> PathBuf {
        let path = self.output(name);
        fs::create_dir(&path).unwrap();
        for program in programs {
            let executable = std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|dir| dir.join(program))
                .find(|candidate| candidate.is_file())
                .unwrap_or_else(|| panic!("missing required fixture tool: {program}"));
            std::os::unix::fs::symlink(executable, path.join(program)).unwrap();
        }
        path
    }
}

fn assert_success(result: &Output) {
    assert!(
        result.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(unix)]
#[test]
fn mixed_subdirectory_products_build_check_and_verify_without_compilers() {
    let mut f = Fixture::new(true);
    for product in &mut f.config.products {
        product.prepare.push(hook(
            "set -eu; printf 'generated manual\\n' > \"$KIT_GENERATED_DIR/manual.txt\"",
        ));
        product.assets.push(Asset {
            source: "{generated}/manual.txt".into(),
            path: "docs/manual.txt".into(),
        });
        product.checks.push(hook("set -eu; test \"$(\"$KIT_BINARY\" --json)\" = chirp; test -f \"$KIT_ARCHIVE_DIR/README.md\"; test \"$(cat \"$KIT_ARCHIVE_DIR/docs/manual.txt\")\" = 'generated manual'"));
    }
    f.save_config();
    f.commit();
    let (path, plan) = f.plan("mixed-plan.json");
    assert_eq!(plan.schema, 2);
    assert_eq!(plan.units.len(), 2);
    assert_eq!(
        plan.resolved
            .iter()
            .map(|r| r.version.as_str())
            .collect::<Vec<_>>(),
        ["0.4.2", "0.8.1"]
    );
    assert!(
        !serde_json::to_string(&plan)
            .unwrap()
            .contains(f.root.to_str().unwrap())
    );
    let output = f.output("mixed-attempt");
    let result = f.rehearse(&path, &output, false);
    assert_success(&result);
    let receipt = f.receipt(&output);
    assert_eq!(receipt.status, "verified");
    assert!(!receipt.publication_ready);
    assert_eq!(receipt.plan_id, plan.id);
    assert_eq!(receipt.tasks.len(), plan.tasks.len());
    assert!(
        receipt
            .tasks
            .iter()
            .all(|task| task.state == TaskState::Succeeded)
    );
    assert!(
        receipt
            .finished_at_ms
            .is_some_and(|time| time >= receipt.started_at_ms)
    );
    assert_eq!(receipt.artifacts.len(), 2);
    for artifact in &receipt.artifacts {
        assert!(output.join("verified").join(&artifact.filename).is_file());
        let names: BTreeSet<_> = artifact.members.iter().map(|m| m.path.as_str()).collect();
        assert!(names.contains("README.md"));
        assert!(names.contains("docs/manual.txt"));
        assert!(artifact.members.iter().any(|m| m.executable));
    }
    assert!(output.join("logs/commands.json").is_file());
    let minimal = f.minimal_path("git-only", &["git"]);
    let result = f
        .command(&["verify", "--output", output.to_str().unwrap()])
        .env("PATH", &minimal)
        .output()
        .unwrap();
    assert_success(&result);
    let status = f
        .command(&["status", "--output", output.to_str().unwrap(), "--json"])
        .env("PATH", &minimal)
        .output()
        .unwrap();
    assert_success(&status);
    let inspected: Receipt = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(inspected.status, "verified");
    assert_eq!(inspected.tasks.len(), receipt.tasks.len());

    let receipt_path = output.join("receipt.json");
    let original_receipt = fs::read(&receipt_path).unwrap();
    let mut missing: serde_json::Value = serde_json::from_slice(&original_receipt).unwrap();
    missing["tasks"].as_array_mut().unwrap().pop();
    fs::write(&receipt_path, serde_json::to_vec(&missing).unwrap()).unwrap();
    assert!(!f.verify(&output).status.success());
    let mut skipped: serde_json::Value = serde_json::from_slice(&original_receipt).unwrap();
    skipped["tasks"][0]["state"] = "skipped".into();
    fs::write(&receipt_path, serde_json::to_vec(&skipped).unwrap()).unwrap();
    assert!(!f.verify(&output).status.success());
    fs::write(&receipt_path, original_receipt).unwrap();
    let extra = output.join("verified/extra.tar.gz");
    fs::write(&extra, "unplanned artifact").unwrap();
    assert!(!f.verify(&output).status.success());
    fs::remove_file(extra).unwrap();
    let archive = output.join("verified").join(&receipt.artifacts[0].filename);
    let original_archive = fs::read(&archive).unwrap();
    fs::write(&archive, "tampered archive").unwrap();
    assert!(!f.verify(&output).status.success());
    fs::write(archive, original_archive).unwrap();
    assert_success(&f.verify(&output));

    let absent_project = f.output("source-checkout-not-present");
    assert!(!absent_project.exists());
    let detached_status = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(absent_project)
            .args(["status", "--output"])
            .arg(&output)
            .arg("--json")
            .current_dir(f.root.parent().unwrap())
            .env("PATH", ""),
    );
    let detached: Receipt = serde_json::from_slice(&detached_status.stdout).unwrap();
    assert_eq!(detached.status, "verified");
    assert_eq!(detached.plan_id, receipt.plan_id);
    assert_eq!(detached.tasks, receipt.tasks);
}

#[cfg(unix)]
#[test]
fn go_only_plan_and_build_do_not_require_cargo_or_rustc_on_path() {
    let f = Fixture::new(false);
    let minimal = f.minimal_path("go-and-git", &["git", "go"]);
    let path = f.output("go-plan.json");
    checked(
        f.command(&["plan", "--output", path.to_str().unwrap()])
            .env("PATH", &minimal),
    );
    let output = f.output("go-only");
    checked(
        f.command(&[
            "rehearse",
            "--plan",
            path.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .env("PATH", &minimal),
    );
    let receipt = f.receipt(&output);
    assert_eq!(receipt.status, "verified");
    assert!(
        receipt
            .toolchain
            .keys()
            .all(|key| !key.starts_with("cargo") && !key.starts_with("rustc"))
    );
    assert_success(&f.verify(&output));
}

#[cfg(unix)]
#[test]
fn status_observes_a_running_task_before_the_attempt_finishes() {
    use std::{
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    let mut f = Fixture::new(false);
    f.config.products[0].prepare.push(hook("sleep 3"));
    f.save_config();
    f.commit();
    let (path, plan) = f.plan("running-plan.json");
    let prepare_id = &plan
        .tasks
        .iter()
        .find(|task| matches!(task.action, Action::Prepare { .. }))
        .unwrap()
        .id;
    let output = f.output("running-attempt");
    let child = f
        .command(&[
            "rehearse",
            "--plan",
            path.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        let preparing = fs::read(output.join("receipt.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
            .is_some_and(|receipt| {
                receipt
                    .tasks
                    .iter()
                    .any(|task| &task.id == prepare_id && task.state == TaskState::Running)
            });
        if preparing {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "prepare task did not become observable"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let status = checked(
        f.command(&["status", "--output", output.to_str().unwrap(), "--json"])
            .env("PATH", f.minimal_path("running-status-git-only", &["git"])),
    );
    let inspected: Receipt = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(inspected.status, "running");
    assert!(inspected.finished_at_ms.is_none());
    assert!(
        inspected
            .tasks
            .iter()
            .any(|task| &task.id == prepare_id && task.state == TaskState::Running)
    );
    assert!(
        inspected
            .tasks
            .iter()
            .any(|task| task.state == TaskState::Pending)
    );
    assert_success(&child.wait_with_output().unwrap());
    assert_eq!(f.receipt(&output).status, "verified");
    assert_success(&f.verify(&output));
}

#[test]
fn plan_is_portable_and_rehashed_command_tampering_is_rejected() {
    let f = Fixture::new(true);
    let (path, mut plan) = f.plan("portable.json");
    let other = f.output("other-checkout");
    checked(
        Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&f.root)
            .arg(&other),
    );
    let cloned = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&other)
            .arg("plan")
            .env("CARGO_NET_OFFLINE", "true")
            .env("GOPROXY", "off")
            .env("GOSUMDB", "off")
            .env("GOTOOLCHAIN", "local"),
    );
    let cloned: Plan = serde_json::from_slice(&cloned.stdout).unwrap();
    assert_eq!(plan.id, cloned.id);
    let (unit, build) = plan
        .tasks
        .iter_mut()
        .find_map(|task| match &mut task.action {
            Action::Build { unit, command } => Some((*unit, command)),
            _ => None,
        })
        .unwrap();
    build.argv.push("--unapproved-argument".into());
    plan.units[unit].recipe.commands[0]
        .argv
        .push("--unapproved-argument".into());
    plan.id = relship::v2::plan::id(&plan).unwrap();
    fs::write(&path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let output = f.output("tampered-plan");
    let result = f.rehearse(&path, &output, false);
    assert!(!result.status.success());
    assert!(
        !output.exists(),
        "canonical validation must precede attempt creation"
    );
}

#[cfg(unix)]
#[test]
fn unsupported_targets_and_go_inputs_fail_before_compiler_discovery() {
    for (case, expected) in [
        ("unknown-abi", "unsupported target ABI"),
        ("cgo", "cgo sources are unsupported"),
        ("go-workspace", "Go workspaces are unsupported"),
    ] {
        let mut f = Fixture::new(false);
        match case {
            "unknown-abi" => {
                f.config.targets[0].abi = Some("unknown".into());
                f.config.products[0].targets = vec![f.config.targets[0].key()];
            }
            "cgo" => fs::write(
                f.root.join("tools/go/cmd/gobird/cgo.go"),
                "package main\nimport \"C\"\n",
            )
            .unwrap(),
            "go-workspace" => {
                fs::write(f.root.join("go.work"), "go 1.20\nuse ./tools/go\n").unwrap();
            }
            _ => unreachable!(),
        }
        f.save_config();
        f.commit();
        let plan_path = f.output("unsupported-plan.json");
        let result = f
            .command(&["plan", "--output", plan_path.to_str().unwrap()])
            .env("PATH", f.minimal_path("boundary-git-only", &["git"]))
            .output()
            .unwrap();
        assert!(!result.status.success(), "{case}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{case}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!plan_path.exists(), "{case}");
    }
}

#[cfg(unix)]
#[test]
fn failed_versions_checks_timeouts_and_mutation_preserve_task_causes() {
    for case in ["version", "check", "timeout", "mutation"] {
        let mut f = Fixture::new(false);
        match case {
            "version" => {
                let Builder::Go { ldflags, .. } = &mut f.config.products[0].build else {
                    unreachable!()
                };
                *ldflags = vec!["-X".into(), "main.version=0.8.10".into()];
            }
            "check" => f.config.products[0]
                .checks
                .push(hook("printf 'fixture check failed\\n' >&2; exit 7")),
            "timeout" => {
                f.config.timeout_seconds = 1;
                f.config.products[0].prepare.push(hook("sleep 20 & wait"));
            }
            "mutation" => f.config.products[0].prepare.push(hook(
                "printf '\\n// changed\\n' >> \"$KIT_PRODUCT_DIR/go.mod\"",
            )),
            _ => unreachable!(),
        }
        f.save_config();
        f.commit();
        let (path, plan) = f.plan("failure-plan.json");
        let output = f.output("failed-attempt");
        let result = f.rehearse(&path, &output, false);
        assert!(!result.status.success(), "{case}");
        let receipt = f.receipt(&output);
        assert_eq!(receipt.status, "failed", "{case}");
        assert!(
            receipt.error.as_deref().is_some_and(|e| !e.is_empty()),
            "{case}"
        );
        assert!(receipt.finished_at_ms.is_some(), "{case}");
        assert_eq!(receipt.tasks.len(), plan.tasks.len(), "{case}");
        let failed: Vec<_> = receipt
            .tasks
            .iter()
            .filter(|task| task.state == TaskState::Failed)
            .collect();
        assert_eq!(failed.len(), 1, "{case}: {:?}", receipt.tasks);
        assert!(
            failed[0].error.as_deref().is_some_and(|e| !e.is_empty()),
            "{case}"
        );
        assert!(
            receipt
                .tasks
                .iter()
                .any(|task| task.state == TaskState::Blocked),
            "{case}"
        );
        assert!(
            !receipt
                .tasks
                .iter()
                .any(|task| matches!(task.state, TaskState::Pending | TaskState::Running)),
            "{case}"
        );
        let failed_task = plan
            .tasks
            .iter()
            .find(|task| task.id == failed[0].id)
            .unwrap();
        match case {
            "version" => assert!(matches!(failed_task.action, Action::Version { .. })),
            "check" => assert!(matches!(failed_task.action, Action::Check { .. })),
            "timeout" | "mutation" => assert!(matches!(failed_task.action, Action::Prepare { .. })),
            _ => unreachable!(),
        }
        assert!(
            failed[0].log.is_some(),
            "{case}: failed commands must retain their log path"
        );
        let log = failed[0].log.as_ref().unwrap();
        assert!(output.join(format!("{log}.stdout")).is_file(), "{case}");
        assert!(output.join(format!("{log}.stderr")).is_file(), "{case}");
        if case == "check" {
            assert!(
                failed[0]
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("fixture check failed")
            );
        }
        if case == "version" {
            assert!(failed[0].error.as_ref().unwrap().contains("0.8.1"));
        }
        if case == "timeout" {
            assert!(failed[0].elapsed_ms >= 900);
            let cause = failed[0].error.as_ref().unwrap();
            assert!(
                cause.contains("timed out") || cause.contains("timeout=true"),
                "{cause}"
            );
        }
        assert!(!output.join("verified").exists(), "{case}");
        assert!(!f.verify(&output).status.success(), "{case}");
        let status = checked(
            f.command(&["status", "--output", output.to_str().unwrap(), "--json"])
                .env("PATH", f.minimal_path("failed-status-git-only", &["git"])),
        );
        let inspected: Receipt = serde_json::from_slice(&status.stdout).unwrap();
        assert_eq!(inspected.status, "failed", "{case}");
    }
}

#[cfg(unix)]
#[test]
fn version_source_mutation_blocks_a_later_check_that_would_restore_it() {
    let mut f = Fixture::new(false);
    let source_path = f.root.join("tools/go/cmd/gobird/main.go");
    let source = fs::read_to_string(&source_path).unwrap();
    let version_output = "fmt.Println(\"gobird\", version); return";
    assert!(source.contains(version_output));
    fs::write(
        source_path,
        source.replace(
            version_output,
            "fmt.Println(\"gobird\", version); if err := os.WriteFile(\"README.md\", []byte(\"mutated by version\\n\"), 0644); err != nil { panic(err) }; return",
        ),
    )
    .unwrap();
    f.config.products[0]
        .checks
        .push(hook("git show HEAD:README.md > README.md"));
    f.save_config();
    f.commit();
    let (path, plan) = f.plan("mutating-version-plan.json");
    let output = f.output("mutating-version-attempt");
    assert!(!f.rehearse(&path, &output, false).status.success());
    let receipt = f.receipt(&output);
    assert_eq!(receipt.status, "failed");
    for task in &plan.tasks {
        let result = receipt
            .tasks
            .iter()
            .find(|result| result.id == task.id)
            .unwrap();
        match task.action {
            Action::Version { .. } => {
                assert_eq!(result.state, TaskState::Failed);
                assert!(result.error.as_ref().unwrap().contains("source identity"));
                let log = result.log.as_ref().unwrap();
                assert_eq!(
                    fs::read_to_string(output.join(format!("{log}.stdout"))).unwrap(),
                    "gobird 0.8.1\n"
                );
            }
            Action::Check { .. } | Action::Seal => assert_eq!(result.state, TaskState::Blocked),
            _ => assert_eq!(result.state, TaskState::Succeeded),
        }
    }
    assert_eq!(
        fs::read_to_string(f.root.join("README.md")).unwrap(),
        "mutated by version\n"
    );
    assert!(!output.join("verified").exists());
}

#[test]
fn build_only_cannot_be_promoted_by_offline_verify() {
    let f = Fixture::new(false);
    let (path, plan) = f.plan("build-only-plan.json");
    let output = f.output("build-only-attempt");
    assert_success(&f.rehearse(&path, &output, true));
    let receipt = f.receipt(&output);
    assert_eq!(receipt.status, "build-only");
    assert!(output.join("build-only/SHA256SUMS").is_file());
    assert!(!output.join("verified").exists());
    for task in &plan.tasks {
        let state = &receipt
            .tasks
            .iter()
            .find(|result| result.id == task.id)
            .unwrap()
            .state;
        if task.runtime {
            assert_eq!(state, &TaskState::Skipped);
        }
    }
    assert!(!f.verify(&output).status.success());
    assert!(!output.join("verified").exists());
}

#[test]
fn explicit_initialization_keeps_go_version_and_never_overwrites_contracts() {
    let f = Fixture::new(false);
    fs::remove_file(f.root.join("release.toml")).unwrap();
    let missing = f
        .command(&["init", "--builder", "go", "--directory", "tools/go"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(!f.root.join("release.toml").exists());
    checked(&mut f.command(&[
        "init",
        "--builder",
        "go",
        "--directory",
        "tools/go",
        "--app-version",
        "0.8.1",
    ]));
    let bytes = fs::read(f.root.join("release.toml")).unwrap();
    let config: Config = toml::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(config.schema, 2);
    assert_eq!(config.products[0].directory, "tools/go");
    assert!(matches!(&config.products[0].build, Builder::Go { version, .. } if version == "0.8.1"));
    let duplicate = f
        .command(&[
            "init",
            "--builder",
            "go",
            "--directory",
            "tools/go",
            "--app-version",
            "9.9.9",
        ])
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert_eq!(fs::read(f.root.join("release.toml")).unwrap(), bytes);

    let f = Fixture::new(true);
    fs::remove_file(f.root.join("release.toml")).unwrap();
    checked(&mut f.command(&["init", "--builder", "rust", "--directory", "tools/rust"]));
    let config: Config =
        toml::from_str(&fs::read_to_string(f.root.join("release.toml")).unwrap()).unwrap();
    assert_eq!(config.schema, 2);
    assert_eq!(config.products[0].directory, "tools/rust");
    assert!(matches!(config.products[0].build, Builder::Rust { .. }));
}

#[test]
fn rust_initialization_uses_the_product_toolchain_instead_of_the_callers() {
    let f = Fixture::new(true);
    let product_dir = f.root.join("tools/rust");
    let active = checked(
        Command::new("rustup")
            .args(["show", "active-toolchain"])
            .current_dir(&product_dir),
    );
    let active = String::from_utf8(active.stdout).unwrap();
    let installed = active.split_whitespace().next().unwrap();
    fs::write(
        product_dir.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = \"{installed}\"\n"),
    )
    .unwrap();
    fs::remove_file(f.root.join("release.toml")).unwrap();
    f.commit();
    let caller = f.output("unrelated-caller");
    fs::create_dir(&caller).unwrap();
    fs::write(
        caller.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"cli-release-kit-deliberately-missing-toolchain\"\n",
    )
    .unwrap();
    checked(
        f.command(&["init", "--builder", "rust", "--directory", "tools/rust"])
            .current_dir(caller)
            .env_remove("RUSTUP_TOOLCHAIN"),
    );
    let config: Config =
        toml::from_str(&fs::read_to_string(f.root.join("release.toml")).unwrap()).unwrap();
    assert_eq!(config.schema, 2);
    assert_eq!(config.targets, [native_target(true)]);
    assert_eq!(config.products[0].directory, "tools/rust");
    assert!(matches!(config.products[0].build, Builder::Rust { .. }));
}
