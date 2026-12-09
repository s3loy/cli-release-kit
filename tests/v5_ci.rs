#![cfg(unix)]

use relship::{
    ci, cohort,
    delivery::model::{Format, PackagingDefaults, Product, ProductPackaging},
    model::Hook,
    v2::model::Builder,
    v5::{self, model::*},
};
use std::{
    collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command,
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    ci: ci::model::Config,
    config: Config,
    counter: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("consumer");
        fs::create_dir_all(root.join("cmd/bird")).unwrap();
        fs::write(
            root.join("go.mod"),
            "module example.invalid/bird\n\ngo 1.20\n",
        )
        .unwrap();
        fs::write(
            root.join("cmd/bird/main.go"),
            "package main\nimport \"fmt\"\nfunc main(){fmt.Println(\"bird 1.2.3\")}\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        let counter = base.join("build-count");
        let host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let id = host.clone();
        let config = Config {
            schema: 4,
            timeout_seconds: 120,
            targets: vec![TargetSelection::native(&id)],
            packaging: PackagingDefaults::default(),
            products: vec![Product {
                id: "bird".into(),
                directory: ".".into(),
                binaries: vec!["bird".into()],
                build: Builder::Go {
                    version: "1.2.3".into(),
                    packages: vec!["./cmd/bird".into()],
                    ldflags: vec![],
                },
                targets: vec![id.clone()],
                assets: vec![],
                prepare: vec![Hook {
                    command: vec![
                        "sh".into(),
                        "-c".into(),
                        format!("echo built >> '{}'", counter.display()),
                    ],
                    env: BTreeMap::new(),
                }],
                checks: vec![],
                version_args: vec!["--version".into()],
                version_binaries: None,
                packaging: ProductPackaging {
                    formats: BTreeMap::from([(
                        std::env::consts::OS.into(),
                        vec![Format::TarGz, Format::Zip],
                    )]),
                    native: None,
                },
            }],
        };
        let go_version = checked(Command::new("go").args(["env", "GOVERSION"]))
            .trim()
            .trim_start_matches("go")
            .to_string();
        let runner = ci::model::Runner {
            runs_on: vec![if cfg!(target_os = "macos") {
                "macos-15".into()
            } else {
                "ubuntu-24.04".into()
            }],
            host: host.clone(),
            rust_version: None,
            rust_host: None,
            go_version: Some(go_version),
            nfpm: None,
            emulators: BTreeMap::new(),
            rootfs: BTreeMap::new(),
        };
        let ci = ci::model::Config {
            environments: Default::default(),
            environment_lock: None,
            schema: 1,
            execution_protocol: 5,
            engine: ci::model::Engine {
                version: env!("CARGO_PKG_VERSION").into(),
                source_id: cohort::model::ENGINE_SOURCE_ID.into(),
                contract: 1,
            },
            installs: BTreeMap::from([(
                host,
                ci::model::Install {
                    url: "https://example.invalid/relship".into(),
                    sha256: "a".repeat(64),
                    format: "binary".into(),
                    member: None,
                    auth_secret: None,
                },
            )]),
            coordinator: runner.clone(),
            workers: BTreeMap::from([(
                "native".into(),
                ci::model::Worker {
                    runner,
                    targets: vec![id],
                },
            )]),
            trusted: ci::model::Trusted {
                branch: "main".into(),
                environment: "rebuild".into(),
                signing_secret: "REBUILD_KEY".into(),
            },
            delivery: ci::model::Delivery {
                repository: "example/releases".into(),
                environment: "draft".into(),
                token_secret: None,
                policy: "release-trust.toml".into(),
                create_tag_if_missing: false,
            },
        };
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        let f = Self {
            _temp: temp,
            root,
            ci,
            config,
            counter,
        };
        f.commit();
        f
    }
    fn commit(&self) {
        fs::write(
            self.root.join("release.toml"),
            toml::to_string_pretty(&self.config).unwrap(),
        )
        .unwrap();
        checked(
            Command::new("git")
                .args(["add", "--all"])
                .current_dir(&self.root),
        );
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
    fn path(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }
}
#[test]
fn canonical_schedule_worker_and_fresh_signed_rebuild_cover_all_packages() {
    let f = Fixture::new();
    let plan = v5::plan::create(&f.root).unwrap();
    let schedule = ci::schedule::create_v5(&f.root, &f.ci, &plan).unwrap();
    assert_eq!(schedule.jobs["native"], vec![0]);
    let mut tampered = schedule.clone();
    tampered.jobs.get_mut("native").unwrap().clear();
    tampered.id = ci::schedule::id(&tampered).unwrap();
    assert!(ci::schedule::validate_v5(&f.root, &f.ci, &plan, &tampered).is_err());
    let worker = f.path("worker");
    let result = ci::run::execute_v5_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::run::JobRole::Worker,
        None,
        None,
        &worker,
    )
    .unwrap();
    assert_eq!(result.status, "complete");
    assert_eq!(result.payloads.len(), 1);
    assert_eq!(result.packages.len(), 2);
    let candidate = f.path("candidate");
    v5::bundle::import_candidate(&f.root, &plan, &worker.join("result"), &candidate).unwrap();
    let key = f.path("key.json");
    cohort::crypto::keygen(&key, &f.path("public.json")).unwrap();
    let rebuild = f.path("rebuild");
    let result = ci::run::execute_v5_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::run::JobRole::Rebuild,
        Some(&key),
        Some(&candidate),
        &rebuild,
    )
    .unwrap();
    assert_eq!(result.status, "complete");
    assert_eq!(fs::read_to_string(&f.counter).unwrap().lines().count(), 2);
    let assignment: v5::run::Assignment =
        cohort::io::read_json(&rebuild.join("assignment.json")).unwrap();
    for index in 0..2 {
        assert_eq!(
            v5::run::read_package(&plan, &assignment, &rebuild, index)
                .unwrap()
                .candidate_match,
            Some(true)
        );
    }
    let mut duplicate = f.ci.clone();
    duplicate
        .workers
        .insert("duplicate".into(), duplicate.workers["native"].clone());
    assert!(ci::schedule::create_v5(&f.root, &duplicate, &plan).is_err());
}
#[test]
fn mocked_emulator_and_materialized_rootfs_pins_fail_before_key_or_hooks() {
    // This fixture tests validation order only; it does not qualify QEMU hardware.
    let mut f = Fixture::new();
    let emulator = f.path("qemu mock");
    fs::write(&emulator, "#!/bin/sh\necho QEMU-mock\n").unwrap();
    fs::set_permissions(&emulator, fs::Permissions::from_mode(0o755)).unwrap();
    let rootfs = f.path("rootfs");
    fs::create_dir(&rootfs).unwrap();
    fs::write(rootfs.join("loader"), "pinned").unwrap();
    fs::create_dir_all(f.root.join("src")).unwrap();
    fs::write(
        f.root.join("Cargo.toml"),
        "[package]\nname='bird'\nversion='1.2.3'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        f.root.join("src/main.rs"),
        "fn main(){println!(\"bird 1.2.3\")}\n",
    )
    .unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    f.config.products[0].build = Builder::Rust {
        package: "bird".into(),
        manifest: "Cargo.toml".into(),
        features: vec![],
        default_features: true,
    };
    let rust = checked(Command::new("rustc").arg("-vV"));
    let version = rust
        .lines()
        .find_map(|line| line.strip_prefix("release: "))
        .unwrap()
        .to_string();
    let rust_host = rust
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap()
        .to_string();
    f.ci.coordinator.rust_version = Some(version.clone());
    let runner = &mut f.ci.workers.get_mut("native").unwrap().runner;
    runner.rust_version = Some(version);
    runner.rust_host = Some(rust_host);
    let id = "linux-armv7-gnueabi";
    f.config.targets = vec![TargetSelection {
        id: id.into(),
        runtime: RuntimeConstraint {
            mode: RuntimeMode::Emulated,
            emulator: Some(Emulator::QemuArm),
            cpu: Some("cortex-a7,vfp=off".into()),
            emulator_sha256: Some("0".repeat(64)),
            rootfs_sha256: Some(v5::runtime::rootfs_id(&rootfs).unwrap()),
        },
    }];
    f.config.products[0].targets = vec![id.into()];
    let worker = f.ci.workers.get_mut("native").unwrap();
    worker.targets = vec![id.into()];
    worker
        .runner
        .emulators
        .insert("qemu-arm".into(), emulator.to_string_lossy().into_owned());
    worker
        .runner
        .rootfs
        .insert(id.into(), rootfs.to_string_lossy().into_owned());
    f.commit();
    let plan = v5::plan::create(&f.root).unwrap();
    let schedule = ci::schedule::create_v5(&f.root, &f.ci, &plan).unwrap();
    let error = ci::run::execute_v5_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::run::JobRole::Rebuild,
        Some(&f.path("missing-key")),
        None,
        &f.path("attempt"),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("emulator differs from planned SHA-256"),
        "{error:#}"
    );
    assert!(!f.counter.exists());
    assert!(!f.path("attempt").exists());
    f.config.targets[0].runtime.emulator_sha256 =
        Some(relship::source::file_digest(&emulator).unwrap());
    f.commit();
    fs::write(rootfs.join("loader"), "changed").unwrap();
    let plan = v5::plan::create(&f.root).unwrap();
    let schedule = ci::schedule::create_v5(&f.root, &f.ci, &plan).unwrap();
    let error = ci::run::execute_v5_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::run::JobRole::Rebuild,
        Some(&f.path("missing-key")),
        None,
        &f.path("attempt"),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("rootfs differs from planned identity"),
        "{error:#}"
    );
    assert!(!f.counter.exists());
    assert!(!f.path("attempt").exists());
}
