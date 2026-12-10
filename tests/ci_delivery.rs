#![cfg(unix)]

use relship::{ci, cohort, delivery, github, model::Asset, source, v2::model::Builder};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> Output {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    base: PathBuf,
    counter: PathBuf,
    ci: ci::model::Config,
    key: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("consumer");
        fs::create_dir_all(root.join("rust/src")).unwrap();
        fs::create_dir_all(root.join("go")).unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        fs::write(root.join("README.md"), "CI delivery fixture\n").unwrap();
        fs::write(
            root.join("rust/Cargo.toml"),
            "[package]\nname='rustbird'\nversion='1.2.3'\nedition='2024'\n",
        )
        .unwrap();
        fs::write(
            root.join("rust/src/main.rs"),
            "fn main(){println!(\"rustbird 1.2.3\")}\n",
        )
        .unwrap();
        fs::write(
            root.join("go/go.mod"),
            "module example.invalid/gobird\n\ngo 1.20\n",
        )
        .unwrap();
        fs::write(
            root.join("go/main.go"),
            "package main\nimport \"fmt\"\nfunc main(){fmt.Println(\"gobird 1.2.3\")}\n",
        )
        .unwrap();
        checked(
            Command::new("cargo")
                .args(["generate-lockfile", "--offline"])
                .current_dir(root.join("rust")),
        );
        let rust_target =
            relship::v2::builder::native_target_at(&root.join("rust"), "rust").unwrap();
        let go_target = relship::v2::model::Target {
            abi: None,
            ..rust_target.clone()
        };
        let mut native_targets = vec![rust_target.clone()];
        if go_target != rust_target {
            native_targets.push(go_target.clone());
        }
        let host = format!("{}-{}", rust_target.os, rust_target.arch);
        let rust_probe =
            String::from_utf8(checked(Command::new("rustc").arg("-vV")).stdout).unwrap();
        let rust_version = rust_probe
            .lines()
            .find_map(|line| line.strip_prefix("release: "))
            .unwrap();
        let rust_host = rust_probe
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .unwrap();
        let go_version =
            String::from_utf8(checked(Command::new("go").args(["env", "GOVERSION"])).stdout)
                .unwrap()
                .trim()
                .trim_start_matches("go")
                .to_string();
        let runner = ci::model::Runner {
            runs_on: vec![if rust_target.os == "macos" {
                "macos-15".into()
            } else {
                "ubuntu-24.04".into()
            }],
            host: host.clone(),
            rust_version: Some(rust_version.into()),
            rust_host: Some(rust_host.into()),
            go_version: Some(go_version),
            nfpm: None,
            emulators: BTreeMap::new(),
            rootfs: BTreeMap::new(),
        };
        let ci = ci::model::Config {
            environments: Default::default(),
            environment_lock: None,
            schema: 1,
            execution_protocol: 4,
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
                    targets: native_targets
                        .iter()
                        .map(relship::v2::model::Target::key)
                        .collect(),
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
        let counter = base.join("build-count");
        let make_product =
            |id: &str, directory: &str, build, product_target: String| delivery::model::Product {
                id: id.into(),
                directory: directory.into(),
                binaries: vec![id.into()],
                build,
                targets: vec![product_target],
                assets: vec![Asset {
                    source: "../README.md".into(),
                    path: "README.md".into(),
                }],
                prepare: vec![relship::model::Hook {
                    command: vec![
                        "sh".into(),
                        "-c".into(),
                        format!("echo build >> '{}'", counter.display()),
                    ],
                    env: BTreeMap::new(),
                }],
                checks: vec![],
                version_args: vec!["--version".into()],
                version_binaries: None,
                packaging: delivery::model::ProductPackaging::default(),
            };
        // Assets are declared relative to each product directory and stay within
        // the source tree. Copy the fixture text into each product explicitly.
        fs::copy(root.join("README.md"), root.join("rust/README.md")).unwrap();
        fs::copy(root.join("README.md"), root.join("go/README.md")).unwrap();
        let mut products = vec![
            make_product(
                "rustbird",
                "rust",
                Builder::Rust {
                    package: "rustbird".into(),
                    manifest: "Cargo.toml".into(),
                    features: vec![],
                    default_features: true,
                },
                rust_target.key(),
            ),
            make_product(
                "gobird",
                "go",
                Builder::Go {
                    version: "1.2.3".into(),
                    packages: vec![".".into()],
                    ldflags: vec![],
                },
                go_target.key(),
            ),
        ];
        for product in &mut products {
            product.assets[0].source = "README.md".into();
        }
        let release = delivery::model::Config {
            schema: 3,
            timeout_seconds: 120,
            targets: native_targets,
            products,
            packaging: delivery::model::PackagingDefaults {
                formats: BTreeMap::from([(
                    rust_target.os,
                    vec![delivery::model::Format::TarGz, delivery::model::Format::Zip],
                )]),
            },
        };
        let key = base.join("key.json");
        let public_key = cohort::crypto::keygen(&key, &base.join("public.json")).unwrap();
        let policy = cohort::model::Policy {
            schema: 1,
            trusted_keys: vec![cohort::model::TrustedKey {
                public_key,
                products: vec![],
                targets: vec![],
                source_commit: None,
                engine_source_id: Some(cohort::model::ENGINE_SOURCE_ID.into()),
            }],
        };
        fs::write(
            root.join("release-trust.toml"),
            toml::to_string(&policy).unwrap(),
        )
        .unwrap();
        fs::write(
            root.join("release.toml"),
            toml::to_string(&release).unwrap(),
        )
        .unwrap();
        fs::write(root.join("release-ci.toml"), toml::to_string(&ci).unwrap()).unwrap();
        ci::render::generate(&root, &ci, Path::new(".github"), false).unwrap();
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        checked(
            Command::new("git")
                .args(["add", "--all"])
                .current_dir(&root),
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
                .current_dir(&root),
        );
        Self {
            _temp: temp,
            root,
            base,
            counter,
            ci,
            key,
        }
    }
    fn count(&self) -> usize {
        fs::read_to_string(&self.counter)
            .map(|v| v.lines().count())
            .unwrap_or(0)
    }
}

#[test]
fn mixed_multiarchive_ci_reconstructs_build_ownership_and_rebuilds_every_package() {
    let f = Fixture::new();
    let plan = delivery::plan::create(&f.root).unwrap();
    assert_eq!(plan.builds.len(), 2);
    assert_eq!(plan.packages.len(), 4);
    let schedule = ci::schedule::create_delivery(&f.root, &f.ci, &plan).unwrap();
    let mut legacy_profile = f.ci.clone();
    legacy_profile.execution_protocol = 3;
    assert!(ci::schedule::create_delivery(&f.root, &legacy_profile, &plan).is_err());
    assert_eq!(schedule.jobs["native"], vec![0, 1]);
    ci::schedule::validate_delivery(&f.root, &f.ci, &plan, &schedule).unwrap();
    for selection in [vec![0], vec![0, 0], vec![0, 1, 2], vec![1, 0]] {
        let mut attack = schedule.clone();
        attack.jobs.insert("native".into(), selection);
        attack.id = ci::schedule::id(&attack).unwrap();
        assert!(ci::schedule::validate_delivery(&f.root, &f.ci, &plan, &attack).is_err());
    }
    let worker = f.base.join("worker");
    let receipt = ci::run::execute_delivery_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::model::JobRole::Worker,
        None,
        None,
        &worker,
    )
    .unwrap();
    assert_eq!(receipt.payloads.len(), 2);
    assert_eq!(receipt.packages.len(), 4);
    assert_eq!(f.count(), 2);
    let candidate = f.base.join("candidate");
    delivery::bundle::import_candidate(&f.root, &plan, &worker.join("result"), &candidate).unwrap();
    let trusted = f.base.join("trusted");
    let receipt = ci::run::execute_delivery_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::model::JobRole::Rebuild,
        Some(&f.key),
        Some(&candidate),
        &trusted,
    )
    .unwrap();
    assert_eq!(receipt.packages.len(), 4);
    assert_eq!(f.count(), 4);
    let bundle = delivery::bundle::validate(&f.root, &plan, &trusted.join("result")).unwrap();
    for index in &bundle.packages {
        let record =
            delivery::run::read_package(&plan, &bundle.assignment, &trusted.join("result"), *index)
                .unwrap();
        assert!(record.proof.is_some());
        assert_eq!(record.candidate_match, Some(true));
    }
    let policy = cohort::crypto::load_policy(&f.root.join("release-trust.toml")).unwrap();
    let collection = f.base.join("collection");
    delivery::bundle::merge(
        &f.root,
        &plan,
        &[trusted.join("result")],
        &policy,
        &collection,
    )
    .unwrap();
    state_roundtrip(&f, &plan, &collection, &policy);
}

fn state_roundtrip(
    f: &Fixture,
    plan: &delivery::model::Plan,
    collection: &Path,
    policy: &cohort::model::Policy,
) {
    let record: delivery::bundle::Collection =
        cohort::io::read_json(&collection.join("collection.json")).unwrap();
    let mut assets = fs::read_dir(collection.join("verified"))
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            github::model::Asset {
                name: path.file_name().unwrap().to_str().unwrap().into(),
                size: fs::metadata(&path).unwrap().len(),
                sha256: source::file_digest(&path).unwrap(),
            }
        })
        .collect::<Vec<_>>();
    assets.sort_by(|a, b| a.name.cmp(&b.name));
    let mut draft = github::model::Plan {
        schema: 1,
        id: String::new(),
        implementation: relship::model::IMPLEMENTATION.into(),
        engine_source_id: plan.engine_source_id.clone(),
        collection_id: record.id,
        policy_id: record.policy_id,
        source_commit: plan.source.commit.clone(),
        repository: github::model::Repository {
            id: 7,
            full_name: f.ci.delivery.repository.clone(),
        },
        tag: "v1.2.3".into(),
        create_tag_if_missing: false,
        title: "Delivery fixture".into(),
        notes: String::new(),
        prerelease: false,
        assets,
    };
    draft.id = github::plan::id(&draft).unwrap();
    github::plan::validate(&f.root, collection, policy, &draft, true).unwrap();
    let attempt = f.base.join("draft");
    fs::create_dir(&attempt).unwrap();
    fs::set_permissions(&attempt, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(attempt.join("snapshot")).unwrap();
    for asset in &draft.assets {
        fs::copy(
            collection.join("verified").join(&asset.name),
            attempt.join("snapshot").join(&asset.name),
        )
        .unwrap();
    }
    cohort::io::write_json_atomic(&attempt.join("plan.json"), &draft).unwrap();
    let receipt = github::model::Receipt {
        schema: 1,
        plan_id: draft.id,
        correlation: "a".repeat(32),
        status: "running".into(),
        release_id: None,
        pending: None,
        confirmed_assets: BTreeMap::new(),
        events: vec![],
        updated_at_ms: 1,
        error: None,
    };
    cohort::io::write_json_atomic(&attempt.join("receipt.json"), &receipt).unwrap();
    let packet = f.base.join("state.tar");
    ci::state::pack(&f.root, &f.ci, collection, &attempt, "123", "2", &packet).unwrap();
    let restored = f.base.join("restored");
    ci::state::restore(&f.root, &f.ci, &packet, "123", "2", true, &restored).unwrap();
    let tampered = f.base.join("changed-mode.tar");
    let mut original = tar::Archive::new(fs::File::open(&packet).unwrap());
    let mut rewritten = tar::Builder::new(fs::File::create(&tampered).unwrap());
    let mut changed = false;
    for member in original.entries().unwrap() {
        let mut member = member.unwrap();
        let mut header = member.header().clone();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if !changed && header.mode().unwrap() == 0o755 {
            header.set_mode(0o644);
            header.set_cksum();
            changed = true;
        }
        rewritten.append(&header, bytes.as_slice()).unwrap();
    }
    assert!(changed);
    rewritten.finish().unwrap();
    drop(rewritten);
    let rejected = f.base.join("changed-mode-output");
    let error =
        ci::state::restore(&f.root, &f.ci, &tampered, "123", "2", true, &rejected).unwrap_err();
    assert!(
        error.to_string().contains("changed state tar member"),
        "{error:#}"
    );
    assert!(!rejected.exists());
    delivery::bundle::verify_collection(&f.root, &restored.join("collection"), policy).unwrap();
    for (name, expected) in cohort::io::inventory(collection).unwrap() {
        assert_eq!(
            source::file_digest(&restored.join("collection").join(&name)).unwrap(),
            expected.sha256
        );
        if name.contains("/files/") {
            assert_eq!(
                fs::metadata(restored.join("collection").join(&name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                fs::metadata(collection.join(&name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            );
        }
    }
    assert_eq!(
        fs::read(restored.join("attempt/receipt.json")).unwrap(),
        fs::read(attempt.join("receipt.json")).unwrap()
    );
}

#[test]
fn changed_ci_toolchain_rejects_rebuild_before_opening_key_or_creating_attempt() {
    let mut f = Fixture::new();
    let plan = delivery::plan::create(&f.root).unwrap();
    f.ci.workers.get_mut("native").unwrap().runner.rust_version = Some("0.0.0".into());
    let schedule = ci::schedule::create_delivery(&f.root, &f.ci, &plan).unwrap();
    let output = f.base.join("bad");
    let error = ci::run::execute_delivery_job(
        &f.root,
        &f.ci,
        &plan,
        &schedule,
        "native",
        ci::model::JobRole::Rebuild,
        Some(&f.base.join("missing-key")),
        None,
        &output,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("actual Rust release differs"),
        "{error:#}"
    );
    assert_eq!(f.count(), 0);
    assert!(!output.exists());
    let config_path = f.base.join("changed-ci.toml");
    fs::write(&config_path, toml::to_string(&f.ci).unwrap()).unwrap();
    let plan_path = f.base.join("failed-cli-plan.json");
    let schedule_path = f.base.join("failed-cli-schedule.json");
    cohort::io::write_json_atomic(&plan_path, &plan).unwrap();
    cohort::io::write_json_atomic(&schedule_path, &schedule).unwrap();
    let cli_output = f.base.join("failed-cli-attempt");
    let refused = Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .current_dir(&f.root)
        .args(["ci", "run-job", "--config"])
        .arg(&config_path)
        .arg("--plan")
        .arg(&plan_path)
        .arg("--schedule")
        .arg(&schedule_path)
        .args(["--profile", "native", "--role", "rebuild", "--key"])
        .arg(f.base.join("missing-key"))
        .arg("--expected-source")
        .arg(&plan.source.commit)
        .arg("--output")
        .arg(&cli_output)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("actual Rust release differs"));
    assert!(!cli_output.exists());
    assert_eq!(f.count(), 0);
}

#[test]
fn native_formats_require_only_the_owning_worker_packager_pin() {
    let mut f = Fixture::new();
    let mut release = delivery::config::load(&f.root).unwrap();
    let target = relship::v2::model::Target {
        os: "linux".into(),
        arch: std::env::consts::ARCH.into(),
        abi: Some("gnu".into()),
    };
    let go_target = relship::v2::model::Target {
        abi: None,
        ..target.clone()
    };
    release.targets = vec![target.clone(), go_target.clone()];
    release.packaging.formats = BTreeMap::from([(
        "linux".into(),
        vec![
            delivery::model::Format::TarGz,
            delivery::model::Format::Zip,
            delivery::model::Format::Deb,
            delivery::model::Format::Rpm,
            delivery::model::Format::Apk,
            delivery::model::Format::Pacman,
            delivery::model::Format::Ipk,
        ],
    )]);
    for product in &mut release.products {
        product.targets = vec![if matches!(product.build, Builder::Go { .. }) {
            go_target.key()
        } else {
            target.key()
        }];
        product.packaging.native = Some(delivery::model::NativeMetadata {
            name: None,
            description: "CI fixture".into(),
            license: "MIT".into(),
            maintainer: "Fixture <fixture@example.invalid>".into(),
            homepage: None,
            dependencies: BTreeMap::new(),
            install: vec![],
        });
    }
    fs::write(
        f.root.join("release.toml"),
        toml::to_string(&release).unwrap(),
    )
    .unwrap();
    checked(
        Command::new("git")
            .args(["add", "release.toml"])
            .current_dir(&f.root),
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
                "native fixture",
            ])
            .current_dir(&f.root),
    );
    let worker = f.ci.workers.get_mut("native").unwrap();
    worker.runner.host = format!("linux-{}", target.arch);
    worker.runner.rust_host = None;
    worker.targets = vec![target.key(), go_target.key()];
    let install = f.ci.installs.values().next().unwrap().clone();
    f.ci.installs.insert(worker.runner.host.clone(), install);
    let plan = delivery::plan::create(&f.root).unwrap();
    assert_eq!(plan.packages.len(), 14);
    let error = ci::schedule::create_delivery(&f.root, &f.ci, &plan).unwrap_err();
    assert!(error.to_string().contains("explicit nFPM"), "{error:#}");
    f.ci.workers.get_mut("native").unwrap().runner.nfpm = Some(ci::model::ToolPin {
        version: "2.49.0".into(),
        sha256: "a".repeat(64),
    });
    let schedule = ci::schedule::create_delivery(&f.root, &f.ci, &plan).unwrap();
    assert_eq!(schedule.jobs["native"], vec![0, 1]);
    assert!(f.ci.coordinator.nfpm.is_none());
    let generated = ci::render::files(&f.ci).unwrap();
    let release = String::from_utf8(generated["workflows/relship-release.yml"].clone()).unwrap();
    assert!(!release.contains("matrix:"));
    assert!(release.contains("--role rebuild"));
    assert!(release.contains("plan --protocol 4 --output"));
    assert!(release.contains("github.workflow_sha"));
    let check = String::from_utf8(generated["workflows/relship-check.yml"].clone()).unwrap();
    assert!(!check.contains("secrets."));
}

#[test]
fn public_cli_plan_and_schedule_bind_schema_three_to_reviewed_protocol_four() {
    let f = Fixture::new();
    let executable = env!("CARGO_BIN_EXE_relship-lab");
    let plan_path = f.base.join("cli-plan.json");
    checked(
        Command::new(executable)
            .args(["plan", "--output"])
            .arg(&plan_path)
            .current_dir(&f.root),
    );
    let plan = delivery::plan::load(&plan_path).unwrap();
    assert_eq!(plan.schema, 4);
    let wrong_protocol = f.base.join("wrong-protocol-plan.json");
    let refused = Command::new(executable)
        .args(["plan", "--protocol", "3", "--output"])
        .arg(&wrong_protocol)
        .current_dir(&f.root)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(!wrong_protocol.exists());
    let schedule_path = f.base.join("cli-schedule.json");
    let schedule_command = |output: &Path, source: &str| {
        let mut command = Command::new(executable);
        command
            .current_dir(&f.root)
            .args(["ci", "schedule", "--config", "release-ci.toml", "--plan"])
            .arg(&plan_path)
            .arg("--expected-source")
            .arg(source)
            .arg("--output")
            .arg(output);
        command
    };
    checked(&mut schedule_command(&schedule_path, &plan.source.commit));
    let schedule: ci::model::Schedule = cohort::io::read_json(&schedule_path).unwrap();
    ci::schedule::validate_delivery(&f.root, &f.ci, &plan, &schedule).unwrap();
    let wrong_source = f.base.join("wrong-source-schedule.json");
    let refused = schedule_command(&wrong_source, &"0".repeat(40))
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(!wrong_source.exists());
    assert_eq!(f.count(), 0);
}
