#![cfg(unix)]

use relship::{
    cohort::{
        bundle, crypto,
        model::{Assignment, Bundle, Collection, Plan, RunReceipt, UnitRecord},
        plan,
    },
    model::{Asset, Hook},
    v2::model::{Action, Builder, Config, Product, Target, TaskState},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}",
        diagnostic(&output)
    );
    output
}

fn diagnostic(output: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn rejected(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        !output.status.success(),
        "unexpected success: {command:?}\n{}",
        diagnostic(&output)
    );
    output
}

fn read<T: DeserializeOwned>(path: impl AsRef<Path>) -> T {
    let path = path.as_ref();
    serde_json::from_slice(
        &fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display())),
    )
    .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn write(path: impl AsRef<Path>, value: &impl Serialize) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn hook(script: String) -> Hook {
    Hook {
        command: vec!["sh".into(), "-c".into(), script],
        env: BTreeMap::new(),
    }
}

fn target(rust: bool) -> Target {
    Target {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        abi: if rust && cfg!(target_os = "linux") {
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

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    config: Config,
}

impl Fixture {
    fn new(mixed: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("consumer");
        fs::create_dir_all(root.join("go/cmd/gobird")).unwrap();
        fs::write(root.join("README.md"), "Cohort release fixture\n").unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        fs::write(
            root.join("go/go.mod"),
            "module example.invalid/gobird\n\ngo 1.20\n",
        )
        .unwrap();
        fs::write(
            root.join("go/cmd/gobird/main.go"),
            "package main\nimport \"fmt\"\nfunc main() { fmt.Println(\"gobird 0.8.1\") }\n",
        )
        .unwrap();
        let go_target = target(false);
        let mut config = Config {
            schema: 2,
            timeout_seconds: 120,
            targets: vec![go_target.clone()],
            products: vec![product(
                "go-cli",
                "go",
                "gobird",
                Builder::Go {
                    version: "0.8.1".into(),
                    packages: vec!["./cmd/gobird".into()],
                    ldflags: vec![],
                },
                &go_target,
            )],
        };
        if mixed {
            fs::create_dir_all(root.join("rust/src")).unwrap();
            fs::write(
                root.join("rust/Cargo.toml"),
                "[package]\nname=\"rustbird\"\nversion=\"0.4.2\"\nedition=\"2024\"\n",
            )
            .unwrap();
            fs::write(
                root.join("rust/src/main.rs"),
                "fn main() { println!(\"rustbird 0.4.2\"); }\n",
            )
            .unwrap();
            checked(
                Command::new("cargo")
                    .args(["generate-lockfile", "--offline"])
                    .current_dir(root.join("rust")),
            );
            let rust_target = target(true);
            if rust_target != go_target {
                config.targets.push(rust_target.clone());
            }
            config.products.insert(
                0,
                product(
                    "rust-cli",
                    "rust",
                    "rustbird",
                    Builder::Rust {
                        package: "rustbird".into(),
                        manifest: "Cargo.toml".into(),
                        features: vec![],
                        default_features: true,
                    },
                    &rust_target,
                ),
            );
        }
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        let fixture = Self {
            _temp: temp,
            root,
            config,
        };
        fixture.save();
        fixture.commit();
        fixture
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }

    fn save(&self) {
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
        // Identity, signing, and hooks are overridden only inside this disposable repository.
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

    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
        command
            .arg("--project")
            .arg(&self.root)
            .arg(action)
            .env("CARGO_NET_OFFLINE", "true")
            .env("GOPROXY", "off")
            .env("GOSUMDB", "off")
            .env("GOTOOLCHAIN", "local");
        command
    }

    fn plan(&self) -> (PathBuf, Plan) {
        let path = self.path("plan.json");
        checked(
            self.command("plan")
                .args(["--protocol", "3", "--output"])
                .arg(&path),
        );
        let plan: Plan = read(&path);
        assert_eq!(plan.schema, 3);
        assert_eq!(plan.config.schema, 2);
        (path, plan)
    }

    fn assign(
        &self,
        plan: &Path,
        ids: &[&str],
        safe: &[&str],
        skip_runtime: bool,
        name: &str,
    ) -> PathBuf {
        let path = self.path(name);
        let mut command = self.command("assign");
        command.arg("--plan").arg(plan).arg("--output").arg(&path);
        for id in ids {
            command.arg("--unit").arg(id);
        }
        for id in safe {
            command.arg("--retry-safe-unit").arg(id);
        }
        if skip_runtime {
            command.arg("--skip-runtime");
        }
        checked(&mut command);
        path
    }

    fn worker(&self, plan: &Path, assignment: &Path, output: &Path) -> Command {
        let mut command = self.command("worker");
        command
            .arg("--plan")
            .arg(plan)
            .arg("--assignment")
            .arg(assignment)
            .arg("--output")
            .arg(output);
        command
    }

    fn resume(&self, output: &Path) -> Command {
        let mut command = self.command("resume");
        command.arg("--output").arg(output);
        command
    }

    fn export(&self, run: &Path, name: &str) -> PathBuf {
        let bundle = self.path(name);
        checked(
            self.command("export")
                .arg("--attempt")
                .arg(run)
                .arg("--output")
                .arg(&bundle),
        );
        bundle
    }

    fn key(&self, name: &str) -> (PathBuf, String) {
        let key = self.path(&format!("{name}.key"));
        let public = self.path(&format!("{name}.pub.json"));
        checked(
            self.command("keygen")
                .arg("--private-key")
                .arg(&key)
                .arg("--public-key")
                .arg(&public),
        );
        let public: serde_json::Value = read(public);
        assert_eq!(public["schema"], 1);
        (key, public["public_key"].as_str().unwrap().to_owned())
    }

    fn policy(&self, name: &str, keys: &[(&str, &str)]) -> PathBuf {
        let path = self.path(name);
        let mut policy = "schema = 1\n".to_owned();
        for (key, product) in keys {
            policy.push_str(&format!(
                "\n[[trusted-keys]]\npublic-key = '{key}'\nproducts = ['{product}']\n"
            ));
        }
        fs::write(&path, policy).unwrap();
        path
    }

    fn rebuild(
        &self,
        plan: &Path,
        ids: &[&str],
        key: &Path,
        candidate: Option<&Path>,
        name: &str,
    ) -> PathBuf {
        let run = self.path(name);
        let mut command = self.command("rebuild");
        command
            .arg("--plan")
            .arg(plan)
            .arg("--key")
            .arg(key)
            .arg("--output")
            .arg(&run);
        for id in ids {
            command.arg("--unit").arg(id);
        }
        if let Some(candidate) = candidate {
            command.arg("--candidate").arg(candidate);
        }
        checked(&mut command);
        assert!(run.join("result/bundle.json").is_file());
        run
    }

    fn merge(&self, plan: &Path, results: &[&Path], policy: &Path, name: &str) -> Command {
        let mut command = self.command("merge");
        command
            .arg("--plan")
            .arg(plan)
            .arg("--policy")
            .arg(policy)
            .arg("--output")
            .arg(self.path(name));
        for result in results {
            command.arg("--result").arg(result);
        }
        command
    }

    fn minimal_path(&self, name: &str, programs: &[&str]) -> PathBuf {
        let directory = self.path(name);
        fs::create_dir(&directory).unwrap();
        for program in programs {
            let executable = std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|directory| directory.join(program))
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("missing fixture tool {program}"));
            std::os::unix::fs::symlink(executable, directory.join(program)).unwrap();
        }
        directory
    }
}

fn unit_path(run: &Path, unit: usize) -> PathBuf {
    run.join("units").join(unit.to_string()).join("unit.json")
}

fn refresh_bundle_manifest(directory: &Path) {
    let mut bundle: Bundle = read(directory.join("bundle.json"));
    for (name, entry) in &mut bundle.files {
        let bytes = fs::read(directory.join(name)).unwrap();
        entry.sha256 = relship::source::digest(&bytes);
        entry.size = bytes.len() as u64;
    }
    bundle.id = bundle::bundle_id(&bundle).unwrap();
    write(directory.join("bundle.json"), &bundle);
}

fn wait_for_receipt(
    run: &Path,
    timeout: Duration,
    predicate: impl Fn(&RunReceipt) -> bool,
) -> RunReceipt {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(receipt) = fs::read(run.join("receipt.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<RunReceipt>(&bytes).ok())
            && predicate(&receipt)
        {
            return receipt;
        }
        assert!(
            Instant::now() < deadline,
            "expected receipt state was not observed at {}",
            run.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn disjoint_workers_need_only_the_selected_language_and_status_needs_no_source() {
    let f = Fixture::new(true);
    let (path, plan) = f.plan();
    assert_eq!(plan.units.len(), 2);
    let go = plan
        .units
        .iter()
        .position(|unit| plan.config.products[unit.product].id == "go-cli")
        .unwrap();
    let rust = plan
        .units
        .iter()
        .position(|unit| plan.config.products[unit.product].id == "rust-cli")
        .unwrap();
    let go_assignment = f.assign(
        &path,
        &[&plan.units[go].id],
        &[],
        false,
        "go-assignment.json",
    );
    let rust_assignment = f.assign(
        &path,
        &[&plan.units[rust].id],
        &[],
        false,
        "rust-assignment.json",
    );
    let go_run = f.path("go-worker");
    checked(
        f.worker(&path, &go_assignment, &go_run)
            .env("PATH", f.minimal_path("go-tools", &["git", "go"])),
    );
    let go_receipt: RunReceipt = read(go_run.join("receipt.json"));
    assert_eq!(go_receipt.status, "complete");
    assert_eq!(go_receipt.units.keys().copied().collect::<Vec<_>>(), [go]);
    assert!(
        go_receipt
            .invocations
            .iter()
            .flat_map(|invocation| invocation.toolchain.keys())
            .all(|key| !key.starts_with("cargo") && !key.starts_with("rustc"))
    );
    assert!(!unit_path(&go_run, rust).exists());

    let rust_tools = f.minimal_path("rust-tools", &["git", "cargo", "rustc", "cc"]);
    for program in ["ld", "as", "ar", "ranlib", "xcrun"] {
        if let Some(executable) = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|directory| directory.join(program))
            .find(|path| path.is_file())
        {
            std::os::unix::fs::symlink(executable, rust_tools.join(program)).unwrap();
        }
    }
    let rust_run = f.path("rust-worker");
    checked(
        f.worker(&path, &rust_assignment, &rust_run)
            .env("PATH", rust_tools),
    );
    let rust_receipt: RunReceipt = read(rust_run.join("receipt.json"));
    assert_eq!(rust_receipt.status, "complete");
    assert_eq!(
        rust_receipt.units.keys().copied().collect::<Vec<_>>(),
        [rust]
    );
    assert!(
        rust_receipt
            .invocations
            .iter()
            .flat_map(|invocation| invocation.toolchain.keys())
            .all(|key| !key.starts_with("go"))
    );
    checked(
        f.command("verify")
            .arg("--output")
            .arg(&go_run)
            .env("PATH", f.minimal_path("verify-tools", &["git"])),
    );

    fs::rename(&f.root, f.path("unavailable-source")).unwrap();
    assert!(!f.root.exists());
    let detached = f.path("absent-project");
    let status = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(detached)
            .args(["status", "--output"])
            .arg(&go_run)
            .arg("--json")
            .current_dir(f.root.parent().unwrap())
            .env("PATH", ""),
    );
    let status: RunReceipt = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status.status, "complete");
    assert_eq!(status.units, go_receipt.units);
}

#[test]
fn candidate_import_is_data_only_and_unsigned_results_cannot_be_merged() {
    let mut f = Fixture::new(false);
    let executed = f.path("hook-executed");
    f.config.products[0]
        .prepare
        .push(hook(format!("printf ran > '{}'", executed.display())));
    f.save();
    f.commit();
    let (path, plan) = f.plan();
    let assignment = f.assign(&path, &[&plan.units[0].id], &[], false, "assignment.json");
    let run = f.path("worker");
    checked(&mut f.worker(&path, &assignment, &run));
    assert!(executed.exists());
    let bundle = f.export(&run, "external-result");
    fs::remove_file(&executed).unwrap();
    let candidate = f.path("candidate");
    checked(
        f.command("import")
            .arg("--plan")
            .arg(&path)
            .arg("--bundle")
            .arg(&bundle)
            .arg("--output")
            .arg(&candidate),
    );
    assert!(
        !executed.exists(),
        "candidate import must not execute plan hooks"
    );
    let marker: serde_json::Value = read(candidate.join("candidate.json"));
    assert_eq!(marker["status"], "candidate");
    let imported: Bundle = read(candidate.join("bundle/bundle.json"));
    let original: Bundle = read(bundle.join("bundle.json"));
    assert_eq!(imported, original);
    let (_, public) = f.key("trust");
    let policy = f.policy("policy.toml", &[(&public, "go-cli")]);
    rejected(&mut f.merge(&path, &[&bundle], &policy, "unsigned-collection"));
    rejected(&mut f.merge(&path, &[&candidate], &policy, "candidate-collection"));
    assert!(!executed.exists());

    let mut forged = marker;
    forged["status"] = "verified".into();
    forged["publication_ready"] = true.into();
    write(candidate.join("candidate.json"), &forged);
    rejected(&mut f.merge(&path, &[&candidate], &policy, "forged-marker-collection"));
    assert!(!executed.exists());
}

#[test]
fn trusted_rebuilds_prove_fresh_bytes_and_merge_requires_exact_policy_coverage() {
    let mut f = Fixture::new(true);
    let asset_value = f.path("asset-value");
    let rebuild_count = f.path("rebuild-count");
    fs::write(&asset_value, "alpha\n").unwrap();
    f.config.products[1].prepare.push(hook(format!(
        "set -eu; printf 'ran\\n' >> '{}'; cat '{}' > \"$KIT_GENERATED_DIR/value.txt\"",
        rebuild_count.display(),
        asset_value.display()
    )));
    f.config.products[1].assets.push(Asset {
        source: "{generated}/value.txt".into(),
        path: "value.txt".into(),
    });
    f.save();
    f.commit();
    let (path, plan) = f.plan();
    let rust = plan
        .units
        .iter()
        .position(|unit| plan.config.products[unit.product].id == "rust-cli")
        .unwrap();
    let go = plan
        .units
        .iter()
        .position(|unit| plan.config.products[unit.product].id == "go-cli")
        .unwrap();
    let assignment = f.assign(
        &path,
        &[&plan.units[go].id],
        &[],
        false,
        "candidate-assignment.json",
    );
    let external = f.path("external-worker");
    checked(&mut f.worker(&path, &assignment, &external));
    let bundle = f.export(&external, "candidate-bundle");
    let candidate = f.path("candidate");
    checked(
        f.command("import")
            .arg("--plan")
            .arg(&path)
            .arg("--bundle")
            .arg(&bundle)
            .arg("--output")
            .arg(&candidate),
    );
    let (rust_key, rust_public) = f.key("rust-trust");
    let (go_key, go_public) = f.key("go-trust");
    let policy = f.policy(
        "policy.toml",
        &[(&rust_public, "rust-cli"), (&go_public, "go-cli")],
    );
    let rust_run = f.rebuild(
        &path,
        &[&plan.units[rust].id],
        &rust_key,
        None,
        "rust-rebuild",
    );
    let same_run = f.rebuild(
        &path,
        &[&plan.units[go].id],
        &go_key,
        Some(&candidate),
        "same-rebuild",
    );
    let same: UnitRecord = read(unit_path(&same_run, go));
    let external_record: UnitRecord = read(unit_path(&external, go));
    assert_eq!(same.candidate_match, Some(true));
    assert_eq!(same.artifact.sha256, external_record.artifact.sha256);
    assert!(same.proof.is_some());
    assert!(external_record.proof.is_none());
    assert_ne!(same.invocation, external_record.invocation);

    fs::write(&asset_value, "beta\n").unwrap();
    let changed_run = f.rebuild(
        &path,
        &[&plan.units[go].id],
        &go_key,
        Some(&candidate),
        "different-rebuild",
    );
    let changed: UnitRecord = read(unit_path(&changed_run, go));
    assert_eq!(changed.candidate_match, Some(false));
    assert_ne!(changed.artifact.sha256, external_record.artifact.sha256);
    assert!(changed.proof.is_some());
    assert_eq!(
        fs::read_to_string(&rebuild_count)
            .unwrap()
            .matches("ran")
            .count(),
        3,
        "both trusted rebuilds must run source preparation again"
    );
    let rust_result = rust_run.join("result");
    let same_result = same_run.join("result");
    let changed_result = changed_run.join("result");
    checked(&mut f.merge(&path, &[&rust_result, &same_result], &policy, "collection"));
    let collection: Collection = read(f.path("collection/collection.json"));
    assert_eq!(collection.status, "prepared");
    assert!(!collection.publication_ready);
    assert_eq!(collection.selections.len(), plan.units.len());
    let selected: Vec<_> = collection
        .selections
        .iter()
        .map(|selection| selection.unit)
        .collect();
    assert_eq!(selected, (0..plan.units.len()).collect::<Vec<_>>());
    assert!(f.path("collection/verified/SHA256SUMS").is_file());
    checked(
        f.command("verify")
            .arg("--output")
            .arg(f.path("collection"))
            .arg("--policy")
            .arg(&policy),
    );
    rejected(
        f.command("verify")
            .arg("--output")
            .arg(f.path("collection")),
    );
    rejected(&mut f.merge(&path, &[&rust_result], &policy, "missing"));
    rejected(&mut f.merge(&path, &[&same_result, &same_result], &policy, "duplicate"));
    rejected(&mut f.merge(&path, &[&same_result, &changed_result], &policy, "conflict"));
    let wrong_scope = f.policy(
        "wrong-scope.toml",
        &[(&rust_public, "rust-cli"), (&go_public, "rust-cli")],
    );
    rejected(&mut f.merge(
        &path,
        &[&rust_result, &same_result],
        &wrong_scope,
        "wrong-scope",
    ));
    rejected(
        f.command("verify")
            .arg("--output")
            .arg(f.path("collection"))
            .arg("--policy")
            .arg(&wrong_scope),
    );
    for (name, restriction) in [
        (
            "target-policy",
            "targets = ['unsupported-target']".to_owned(),
        ),
        (
            "commit-policy",
            format!("source-commit = '{}'", "0".repeat(40)),
        ),
        (
            "engine-policy",
            format!("engine-source-id = '{}'", "0".repeat(64)),
        ),
    ] {
        let restrictive = f.path(&format!("{name}.toml"));
        let text = fs::read_to_string(&policy).unwrap();
        // Appending narrows the last (Go) key while leaving the Rust key valid.
        fs::write(&restrictive, format!("{text}{restriction}\n")).unwrap();
        rejected(&mut f.merge(&path, &[&rust_result, &same_result], &restrictive, name));
    }
    checked(&mut f.merge(
        &path,
        &[&rust_result, &changed_result],
        &policy,
        "different-valid-collection",
    ));
    let changed_collection: Collection = read(f.path("different-valid-collection/collection.json"));
    assert_eq!(
        changed_collection
            .selections
            .iter()
            .find(|selection| selection.unit == go)
            .unwrap()
            .sha256,
        changed.artifact.sha256
    );

    let build_only_run = f.path("build-only-rebuild");
    checked(
        f.command("rebuild")
            .arg("--plan")
            .arg(&path)
            .arg("--unit")
            .arg(&plan.units[go].id)
            .arg("--key")
            .arg(&go_key)
            .arg("--skip-runtime")
            .arg("--output")
            .arg(&build_only_run),
    );
    let build_only: UnitRecord = read(unit_path(&build_only_run, go));
    assert_eq!(build_only.status, "build-only");
    crypto::verify_unit_proof(&build_only).unwrap();
    rejected(&mut f.merge(
        &path,
        &[&rust_result, &build_only_run.join("result")],
        &policy,
        "build-only-collection",
    ));

    let archive = same_result
        .join("units")
        .join(go.to_string())
        .join(&same.artifact.filename);
    let original_archive = fs::read(&archive).unwrap();
    fs::write(&archive, b"tampered archive").unwrap();
    rejected(&mut f.merge(
        &path,
        &[&rust_result, &same_result],
        &policy,
        "tampered-data",
    ));
    fs::write(&archive, original_archive).unwrap();
    let record_path = unit_path(&same_result, go);
    let original_record = fs::read(&record_path).unwrap();
    let original_manifest = fs::read(same_result.join("bundle.json")).unwrap();
    let mut forged = same.clone();
    // An attacker can recompute content IDs, but cannot sign changed evidence.
    forged.invocation = "00".repeat(16);
    forged.id = crypto::unit_id(&forged).unwrap();
    write(&record_path, &forged);
    refresh_bundle_manifest(&same_result);
    let invalid_proof = rejected(&mut f.merge(
        &path,
        &[&rust_result, &same_result],
        &policy,
        "rehashed-forgery",
    ));
    assert!(
        diagnostic(&invalid_proof).contains("signature"),
        "{}",
        diagnostic(&invalid_proof)
    );
    fs::write(&record_path, &original_record).unwrap();
    fs::write(same_result.join("bundle.json"), &original_manifest).unwrap();

    let mut forged = same.clone();
    forged.proof.as_mut().unwrap().signature = "00".repeat(64);
    write(&record_path, &forged);
    refresh_bundle_manifest(&same_result);
    let invalid_proof = rejected(&mut f.merge(
        &path,
        &[&rust_result, &same_result],
        &policy,
        "tampered-proof",
    ));
    assert!(
        diagnostic(&invalid_proof).contains("signature"),
        "{}",
        diagnostic(&invalid_proof)
    );
    fs::write(record_path, original_record).unwrap();
    fs::write(same_result.join("bundle.json"), original_manifest).unwrap();
}

#[test]
fn recovery_preserves_completed_units_and_requires_an_explicit_hook_retry_decision() {
    let mut f = Fixture::new(true);
    let first_runs = f.path("first-unit-runs");
    let second_runs = f.path("second-unit-runs");
    let allow_check = f.path("allow-check");
    f.config.products[0].prepare.push(hook(format!(
        "printf 'ran\\n' >> '{}'",
        first_runs.display()
    )));
    f.config.products[1].prepare.push(hook(format!(
        "printf 'ran\\n' >> '{}'",
        second_runs.display()
    )));
    f.config.products[1]
        .checks
        .push(hook(format!("test -f '{}'", allow_check.display())));
    f.save();
    f.commit();
    let (path, plan) = f.plan();
    let ids: Vec<_> = plan.units.iter().map(|unit| unit.id.as_str()).collect();
    let assignment = f.assign(&path, &ids, &[], false, "assignment.json");
    let run = f.path("attempt");
    rejected(&mut f.worker(&path, &assignment, &run));
    let failed: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.units.len(), 1);
    let complete = *failed.units.keys().next().unwrap();
    let pending = (0..plan.units.len())
        .find(|unit| *unit != complete)
        .unwrap();
    let checkpoint = fs::read(unit_path(&run, complete)).unwrap();
    let complete_record: UnitRecord = serde_json::from_slice(&checkpoint).unwrap();
    let complete_archive = run
        .join("units")
        .join(complete.to_string())
        .join(&complete_record.artifact.filename);
    let archive_bytes = fs::read(&complete_archive).unwrap();
    let first_invocation = failed.invocations.last().unwrap().id.clone();
    let first_log_paths: Vec<_> = failed
        .invocations
        .iter()
        .flat_map(|invocation| {
            invocation
                .tasks
                .iter()
                .filter_map(|task| task.log.as_ref())
                .map(|log| run.join("invocations").join(&invocation.id).join(log))
        })
        .collect();
    assert!(
        failed
            .invocations
            .iter()
            .flat_map(|invocation| &invocation.tasks)
            .any(|task| task.state == TaskState::Failed)
    );
    let retry_rejection = rejected(&mut f.resume(&run));
    assert!(diagnostic(&retry_rejection).contains(&plan.units[pending].id));
    let decision: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(decision.status, "needs-decision");
    assert_eq!(decision.invocations.len(), failed.invocations.len());
    assert_eq!(
        fs::read_to_string(&first_runs)
            .unwrap()
            .matches("ran")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(&second_runs)
            .unwrap()
            .matches("ran")
            .count(),
        1
    );
    fs::write(&allow_check, b"allowed").unwrap();
    checked(
        f.resume(&run)
            .arg("--allow-retry")
            .arg(&plan.units[pending].id),
    );
    let recovered: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(recovered.status, "complete");
    assert_eq!(recovered.units.len(), 2);
    assert_eq!(recovered.invocations.len(), failed.invocations.len() + 1);
    assert_ne!(recovered.invocations.last().unwrap().id, first_invocation);
    assert_eq!(fs::read(unit_path(&run, complete)).unwrap(), checkpoint);
    assert_eq!(fs::read(&complete_archive).unwrap(), archive_bytes);
    assert_eq!(
        fs::read_to_string(&first_runs)
            .unwrap()
            .matches("ran")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(&second_runs)
            .unwrap()
            .matches("ran")
            .count(),
        2
    );
    let invocation = recovered.invocations.last().unwrap();
    for log in invocation.tasks.iter().filter_map(|task| task.log.as_ref()) {
        let path = run.join("invocations").join(&invocation.id).join(log);
        assert!(
            !first_log_paths.contains(&path),
            "retried task must receive a fresh log path"
        );
        assert!(
            path.with_extension("stdout").is_file(),
            "missing retried task log {}",
            path.display()
        );
    }
    checked(f.command("verify").arg("--output").arg(&run));
}

#[test]
fn completed_checkpoints_reject_corruption_and_changed_tool_identity() {
    let mut f = Fixture::new(true);
    let allow_check = f.path("allow-check");
    f.config.products[1]
        .checks
        .push(hook(format!("test -f '{}'", allow_check.display())));
    f.save();
    f.commit();
    let (path, plan) = f.plan();
    let ids: Vec<_> = plan.units.iter().map(|unit| unit.id.as_str()).collect();
    let assignment = f.assign(&path, &ids, &ids, false, "assignment.json");
    let run = f.path("attempt");
    rejected(&mut f.worker(&path, &assignment, &run));
    let before: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(before.units.len(), 1);
    let unit = *before.units.keys().next().unwrap();
    let record: UnitRecord = read(unit_path(&run, unit));
    let archive = run
        .join("units")
        .join(unit.to_string())
        .join(record.artifact.filename);
    let original_archive = fs::read(&archive).unwrap();
    let original_record = fs::read(unit_path(&run, unit)).unwrap();
    fs::write(&archive, b"corrupted completed artifact").unwrap();
    fs::write(&allow_check, b"allowed").unwrap();
    rejected(&mut f.resume(&run));
    let after: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(
        after.invocations.len(),
        before.invocations.len(),
        "checkpoint validation must precede a new execution"
    );
    assert_eq!(fs::read(&archive).unwrap(), b"corrupted completed artifact");

    fs::write(&archive, &original_archive).unwrap();
    let tools = f.path("changed-tools");
    fs::create_dir(&tools).unwrap();
    fs::write(
        tools.join("cargo"),
        "#!/bin/sh\nprintf 'cargo 99.0.0 (different tool identity)\\n'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(tools.join("cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let changed_path = std::env::join_paths(
        std::iter::once(tools).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let changed = rejected(f.resume(&run).env("PATH", changed_path));
    assert!(
        diagnostic(&changed).contains("toolchain changed"),
        "{}",
        diagnostic(&changed)
    );
    assert_eq!(fs::read(&archive).unwrap(), original_archive);
    assert_eq!(fs::read(unit_path(&run, unit)).unwrap(), original_record);
}

#[test]
fn declared_safe_retry_uses_a_fresh_invocation_and_concurrent_resume_is_locked_out() {
    let mut f = Fixture::new(false);
    let allow_check = f.path("allow-check");
    // Keep the first writer in its hook until the competing writer has
    // actually tried the lock, even on a heavily loaded builder.
    let hold = f.path("hold-first-writer");
    f.config.products[0].prepare.push(hook(format!(
        "while test -f '{}'; do sleep 0.1; done",
        hold.display()
    )));
    f.config.products[0]
        .checks
        .push(hook(format!("test -f '{}'", allow_check.display())));
    f.save();
    f.commit();
    let (path, plan) = f.plan();
    let id = plan.units[0].id.as_str();
    let assignment = f.assign(&path, &[id], &[id], false, "assignment.json");
    let run = f.path("attempt");
    rejected(&mut f.worker(&path, &assignment, &run));
    let first: RunReceipt = read(run.join("receipt.json"));
    fs::write(&allow_check, b"allowed").unwrap();
    fs::write(&hold, b"waiting for second writer").unwrap();
    let child = f
        .resume(&run)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_receipt(
        &run,
        Duration::from_secs(f.config.timeout_seconds),
        |receipt| {
            receipt.status == "running"
                && receipt.invocations.len() == first.invocations.len() + 1
                && receipt
                    .invocations
                    .last()
                    .unwrap()
                    .tasks
                    .iter()
                    .any(|task| task.state == TaskState::Running)
        },
    );
    let second = f.resume(&run).output().unwrap();
    fs::remove_file(hold).unwrap();
    assert!(!second.status.success(), "{}", diagnostic(&second));
    assert!(
        diagnostic(&second).to_ascii_lowercase().contains("lock"),
        "{}",
        diagnostic(&second)
    );
    let resumed = child.wait_with_output().unwrap();
    assert!(resumed.status.success(), "{}", diagnostic(&resumed));
    let receipt: RunReceipt = read(run.join("receipt.json"));
    assert_eq!(receipt.status, "complete");
    assert_eq!(receipt.invocations.len(), first.invocations.len() + 1);
    assert_ne!(receipt.invocations[0].id, receipt.invocations[1].id);
}

#[test]
fn rehashed_noncanonical_plans_and_assignments_fail_before_creating_attempts() {
    let mut f = Fixture::new(false);
    let (path, mut plan) = f.plan();
    let assignment_path = f.assign(&path, &[&plan.units[0].id], &[], false, "assignment.json");
    let mut assignment: Assignment = read(&assignment_path);
    assignment.units.push(usize::MAX);
    assignment.id = plan::assignment_id(&assignment).unwrap();
    write(&assignment_path, &assignment);
    let attempt = f.path("bad-assignment");
    rejected(&mut f.worker(&path, &assignment_path, &attempt));
    assert!(!attempt.exists());

    let (unit, command) = plan
        .tasks
        .iter_mut()
        .find_map(|task| match &mut task.action {
            Action::Build { unit, command } => Some((*unit, command)),
            _ => None,
        })
        .unwrap();
    command.argv.push("--unapproved-argument".into());
    plan.units[unit].recipe.commands[0]
        .argv
        .push("--unapproved-argument".into());
    plan.id = plan::id(&plan).unwrap();
    write(&path, &plan);
    let invalid_assignment = f.path("invalid-plan-assignment.json");
    rejected(
        f.command("assign")
            .arg("--plan")
            .arg(&path)
            .arg("--unit")
            .arg(&plan.units[0].id)
            .arg("--output")
            .arg(&invalid_assignment),
    );
    assert!(!invalid_assignment.exists());

    let mut collision = f.config.products[0].clone();
    collision.id = "GO-CLI".into();
    f.config.products.push(collision);
    f.save();
    f.commit();
    let collision_path = f.path("case-alias-cohort-plan.json");
    let collision = rejected(
        f.command("plan")
            .args(["--protocol", "3", "--output"])
            .arg(&collision_path),
    );
    assert!(
        diagnostic(&collision).contains("artifact names collide"),
        "{}",
        diagnostic(&collision)
    );
    assert!(
        !collision_path.exists(),
        "colliding cohort archives must fail before a plan is written"
    );
}
