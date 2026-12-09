#![cfg(unix)]
use ed25519_dalek::SigningKey;
use relship::{
    cohort::{crypto, model::TrustedKey},
    delivery::model::{Format, PackagingDefaults, Product, ProductPackaging},
    model::Hook,
    v2::model::Builder,
    v5::{
        bundle,
        model::*,
        plan, proof,
        run::{self, RunOptions},
        runtime::{self, RuntimeTools},
    },
};
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};
use tempfile::TempDir;
fn checked(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    counter: PathBuf,
    config: Config,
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
        let counter = base.join("count");
        let target = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let target = if target.starts_with("linux-") {
            format!("{target}-go")
        } else {
            target
        };
        let config = Config {
            schema: 4,
            targets: vec![TargetSelection::native(&target)],
            products: vec![Product {
                id: "bird".into(),
                directory: ".".into(),
                binaries: vec!["bird".into()],
                build: Builder::Go {
                    version: "1.2.3".into(),
                    packages: vec!["./cmd/bird".into()],
                    ldflags: vec![],
                },
                targets: vec![target],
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
            packaging: PackagingDefaults::default(),
            timeout_seconds: 120,
        };
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        let f = Self {
            _temp: temp,
            root,
            counter,
            config,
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
    fn count(&self) -> usize {
        fs::read_to_string(&self.counter)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }
    fn run(
        &self,
        p: &Plan,
        a: &run::Assignment,
        name: &str,
        key: Option<&SigningKey>,
    ) -> run::RunReceipt {
        run::execute(
            &self.root,
            p,
            a,
            &self.path(name),
            false,
            &[],
            key,
            None,
            &RuntimeTools::default(),
        )
        .unwrap()
    }
}
fn policy(key: &SigningKey, constraint: RuntimeConstraint) -> proof::Policy {
    proof::Policy {
        schema: 5,
        trusted_keys: vec![TrustedKey {
            public_key: crypto::public_key(key),
            products: vec!["bird".into()],
            targets: vec![],
            source_commit: None,
            engine_source_id: None,
        }],
        allowed_runtime_constraints: vec![constraint],
    }
}
#[test]
fn native_transfer_fresh_rebuild_exact_policy_and_runtime_witness() {
    let f = Fixture::new();
    let p = plan::create(&f.root).unwrap();
    assert_eq!(p.builds.len(), 1);
    assert_eq!(p.packages.len(), 2);
    let a = run::assignment(&p, &RunOptions::default()).unwrap();
    let r = f.run(&p, &a, "candidate", None);
    assert_eq!(r.status, "complete");
    assert_eq!(f.count(), 1);
    let payload = run::read_payload(&p, &a, &f.path("candidate"), 0).unwrap();
    assert_eq!(payload.runtime.len(), 1);
    assert_eq!(
        payload.runtime[0].descriptor_id,
        runtime::descriptor_id(&p.builds[0].descriptor).unwrap()
    );
    bundle::export_run(&f.root, &f.path("candidate"), &f.path("bundle")).unwrap();
    bundle::import_candidate(&f.root, &p, &f.path("bundle"), &f.path("imported")).unwrap();
    assert_eq!(f.count(), 1, "import must not execute external data");
    let key = SigningKey::from_bytes(&[71; 32]);
    let policy = policy(&key, RuntimeConstraint::default());
    assert!(
        bundle::merge(
            &f.root,
            &p,
            &[f.path("imported")],
            &policy,
            &f.path("untrusted")
        )
        .is_err()
    );
    let reference = bundle::candidate_ref(&f.root, &p, &f.path("imported")).unwrap();
    let trusted = run::assignment(
        &p,
        &RunOptions {
            trusted_key: Some(crypto::public_key(&key)),
            candidate: Some(reference),
            ..Default::default()
        },
    )
    .unwrap();
    f.run(&p, &trusted, "trusted", Some(&key));
    assert_eq!(f.count(), 2);
    for i in 0..2 {
        assert_eq!(
            run::read_package(&p, &trusted, &f.path("trusted"), i)
                .unwrap()
                .candidate_match,
            Some(true)
        );
    }
    bundle::export_run(&f.root, &f.path("trusted"), &f.path("trusted-bundle")).unwrap();
    let collection = bundle::merge(
        &f.root,
        &p,
        &[f.path("trusted-bundle")],
        &policy,
        &f.path("collection"),
    )
    .unwrap();
    assert_eq!(collection.schema, 5);
    assert_eq!(collection.selections.len(), 2);
    bundle::verify_collection(&f.root, &f.path("collection"), &policy).unwrap();
    let mut wrong = policy.clone();
    wrong.allowed_runtime_constraints = vec![RuntimeConstraint {
        mode: RuntimeMode::Emulated,
        emulator: Some(Emulator::QemuI386),
        cpu: Some("qemu32".into()),
        emulator_sha256: Some("a".repeat(64)),
        rootfs_sha256: None,
    }];
    assert!(bundle::verify_collection(&f.root, &f.path("collection"), &wrong).is_err());
    fs::remove_file(f.path("collection").join(format!(
        "results/{}/payloads/0/runtime/u0-version-0.stdout",
        collection.bundles[0]
    )))
    .unwrap();
    assert!(bundle::verify_collection(&f.root, &f.path("collection"), &policy).is_err());
}
#[test]
fn build_only_signs_but_cannot_merge_and_old_policy_does_not_decode() {
    let f = Fixture::new();
    let p = plan::create(&f.root).unwrap();
    let key = SigningKey::from_bytes(&[72; 32]);
    let a = run::assignment(
        &p,
        &RunOptions {
            skip_runtime: true,
            trusted_key: Some(crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let r = f.run(&p, &a, "build-only", Some(&key));
    assert_eq!(r.status, "build-only");
    assert!(
        run::read_payload(&p, &a, &f.path("build-only"), 0)
            .unwrap()
            .runtime
            .is_empty()
    );
    bundle::export_run(&f.root, &f.path("build-only"), &f.path("bundle")).unwrap();
    assert!(
        bundle::merge(
            &f.root,
            &p,
            &[f.path("bundle")],
            &policy(&key, RuntimeConstraint::default()),
            &f.path("collection")
        )
        .is_err()
    );
    let old = serde_json::json!({"schema":1,"trusted-keys":[]});
    assert!(serde_json::from_value::<proof::Policy>(old).is_err());
}
#[test]
fn checkpoint_reuse_preserves_one_build_and_evidence_tampering_is_rejected() {
    let f = Fixture::new();
    let p = plan::create(&f.root).unwrap();
    let a = run::assignment(&p, &RunOptions::default()).unwrap();
    f.run(&p, &a, "attempt", None);
    assert_eq!(f.count(), 1);
    run::execute(
        &f.root,
        &p,
        &a,
        &f.path("attempt"),
        true,
        &[],
        None,
        None,
        &RuntimeTools::default(),
    )
    .unwrap();
    assert_eq!(f.count(), 1);
    let path = f
        .path("attempt")
        .join("payloads/0/runtime/u0-version-0.json");
    let mut evidence: runtime::RuntimeEvidence =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    evidence.host_arch = "wrong".into();
    fs::write(path, serde_json::to_vec(&evidence).unwrap()).unwrap();
    assert!(run::verify_run(&f.root, &f.path("attempt")).is_err());
}
#[test]
fn materialized_rootfs_identity_covers_bytes_modes_and_symlinks() {
    use std::os::unix::{fs::PermissionsExt, fs::symlink};
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("lib")).unwrap();
    let file = root.path().join("lib/ld.so");
    fs::write(&file, b"loader").unwrap();
    let before = runtime::rootfs_id(root.path()).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    let mode = runtime::rootfs_id(root.path()).unwrap();
    assert_ne!(before, mode);
    fs::write(&file, b"changed").unwrap();
    assert_ne!(mode, runtime::rootfs_id(root.path()).unwrap());
    symlink("ld.so", root.path().join("lib/link.so")).unwrap();
    assert!(runtime::rootfs_id(root.path()).is_err());
}
#[test]
fn hooks_require_retry_decision_after_runtime_failure() {
    let mut f = Fixture::new();
    let flag = f.path("fail");
    fs::write(&flag, b"fail").unwrap();
    f.config.products[0].checks = vec![Hook {
        command: vec![
            "sh".into(),
            "-c".into(),
            format!("test ! -e '{}'", flag.display()),
        ],
        env: BTreeMap::new(),
    }];
    f.commit();
    let p = plan::create(&f.root).unwrap();
    let a = run::assignment(&p, &RunOptions::default()).unwrap();
    let out = f.path("attempt");
    assert!(
        run::execute(
            &f.root,
            &p,
            &a,
            &out,
            false,
            &[],
            None,
            None,
            &RuntimeTools::default()
        )
        .is_err()
    );
    assert_eq!(run::status(&out).unwrap().status, "failed");
    fs::remove_file(flag).unwrap();
    assert!(
        run::execute(
            &f.root,
            &p,
            &a,
            &out,
            true,
            &[],
            None,
            None,
            &RuntimeTools::default()
        )
        .is_err()
    );
    assert_eq!(run::status(&out).unwrap().status, "needs-decision");
    run::execute(
        &f.root,
        &p,
        &a,
        &out,
        true,
        &[0],
        None,
        None,
        &RuntimeTools::default(),
    )
    .unwrap();
    assert_eq!(f.count(), 2);
    assert_eq!(run::read_payload(&p, &a, &out, 0).unwrap().runtime.len(), 2);
}
#[test]
fn controlled_runner_enforces_pins_timeout_nonzero_and_rootfs_recovery() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let runner = base.join("qemu-test");
    // This process stub tests the invocation contract. Real QEMU acceptance is a
    // separate environment check and does not follow from this test.
    fs::write(&runner,"#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'qemu test fixture'; exit; fi\n[ \"$1\" = -cpu ] || exit 51\nshift 2\nif [ \"$1\" = -L ]; then shift 2; fi\nexec \"$@\"\n").unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    let program = base.join("program");
    let write_program = |text: &str| {
        fs::write(&program, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    };
    write_program("echo 'bird 1.2.3'");
    let target = relship::catalog::resolve("linux-386-sse2").unwrap();
    let constraint = RuntimeConstraint {
        mode: RuntimeMode::Emulated,
        emulator: Some(Emulator::QemuI386),
        cpu: Some("qemu32".into()),
        emulator_sha256: Some(relship::source::file_digest(&runner).unwrap()),
        rootfs_sha256: None,
    };
    let tools = RuntimeTools {
        emulators: BTreeMap::from([("qemu-i386".into(), runner.clone())]),
        rootfs: BTreeMap::new(),
    };
    let command = relship::v2::model::CommandSpec {
        argv: vec![program.to_string_lossy().into_owned()],
        cwd: ".".into(),
        env: BTreeMap::new(),
    };
    let call =
        |label: &str, c: &RuntimeConstraint, t: &RuntimeTools, env: &BTreeMap<String, String>| {
            runtime::execute(
                &target,
                c,
                t,
                label,
                &command,
                &command.argv,
                env,
                &base,
                &base.join("logs"),
                1,
                false,
            )
        };
    let (_, evidence) = call("success", &constraint, &tools, &BTreeMap::new()).unwrap();
    assert_eq!(evidence.cpu, "qemu32");
    assert_eq!(evidence.runner_sha256, constraint.emulator_sha256);
    let mut wrong = constraint.clone();
    wrong.emulator_sha256 = Some("a".repeat(64));
    assert!(call("badpin", &wrong, &tools, &BTreeMap::new()).is_err());
    assert!(
        call(
            "badenv",
            &constraint,
            &tools,
            &BTreeMap::from([("QEMU_CPU".into(), "max".into())])
        )
        .is_err()
    );
    write_program("exit 7");
    assert!(call("nonzero", &constraint, &tools, &BTreeMap::new()).is_err());
    write_program("sleep 20 & wait");
    assert!(call("timeout", &constraint, &tools, &BTreeMap::new()).is_err());
    let logs = fs::read_to_string(base.join("logs/commands.json")).unwrap();
    assert!(logs.contains("\"timed_out\": true"));
    let rootfs = base.join("rootfs");
    fs::create_dir_all(rootfs.join("lib")).unwrap();
    fs::write(rootfs.join("lib/ld.so"), b"loader").unwrap();
    let rust = relship::catalog::resolve("linux-armv6-gnueabi").unwrap();
    let (emulator, cpu) = relship::catalog::canonical_emulation(&rust).unwrap();
    let c = RuntimeConstraint {
        mode: RuntimeMode::Emulated,
        emulator: Some(emulator),
        cpu: Some(cpu.into()),
        emulator_sha256: constraint.emulator_sha256.clone(),
        rootfs_sha256: Some(runtime::rootfs_id(&rootfs).unwrap()),
    };
    let t = RuntimeTools {
        emulators: BTreeMap::from([("qemu-arm".into(), runner)]),
        rootfs: BTreeMap::from([(rust.id.clone(), rootfs.clone())]),
    };
    runtime::validate_tools(&rust, &c, &t).unwrap();
    fs::write(rootfs.join("lib/ld.so"), b"changed").unwrap();
    assert!(runtime::validate_tools(&rust, &c, &t).is_err());
}
#[test]
fn rust_linker_launcher_identity_is_frozen_and_changed_launcher_refuses_recovery() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new();
    fs::create_dir(f.root.join("src")).unwrap();
    fs::write(
        f.root.join("src/main.rs"),
        "fn main(){println!(\"bird 1.2.3\");}\n",
    )
    .unwrap();
    fs::write(
        f.root.join("Cargo.toml"),
        "[package]\nname=\"bird\"\nversion=\"1.2.3\"\nedition=\"2024\"\n",
    )
    .unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    let output = Command::new("rustc").arg("-vV").output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let triple = text
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    let launcher = f.path("linker-launcher");
    fs::write(&launcher, "#!/bin/sh\nexec cc \"$@\"\n").unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir(f.root.join(".cargo")).unwrap();
    fs::write(
        f.root.join(".cargo/config.toml"),
        format!(
            "[target.{triple}]\nlinker={}\n",
            toml::Value::String(launcher.to_string_lossy().into_owned())
        ),
    )
    .unwrap();
    f.config.products[0].build = Builder::Rust {
        package: "bird".into(),
        manifest: "Cargo.toml".into(),
        features: vec![],
        default_features: true,
    };
    if std::env::consts::OS == "linux" {
        let id = format!("linux-{}-gnu", std::env::consts::ARCH);
        f.config.targets[0].id = id.clone();
        f.config.products[0].targets = vec![id];
    }
    f.commit();
    let p = plan::create(&f.root).unwrap();
    let a = run::assignment(&p, &RunOptions::default()).unwrap();
    f.run(&p, &a, "attempt", None);
    let record = run::read_payload(&p, &a, &f.path("attempt"), 0).unwrap();
    assert_eq!(
        record.toolchain["linker-launcher:u0"],
        relship::source::file_digest(&launcher).unwrap()
    );
    assert_eq!(
        record.toolchain["linker-origin:u0"],
        "tracked:.cargo/config.toml"
    );
    fs::write(&launcher, "#!/bin/sh\n# changed launcher\nexec cc \"$@\"\n").unwrap();
    assert!(
        run::execute(
            &f.root,
            &p,
            &a,
            &f.path("attempt"),
            true,
            &[],
            None,
            None,
            &RuntimeTools::default()
        )
        .is_err()
    );
    assert_eq!(f.count(), 1);
}
#[test]
fn invalid_runtime_pins_fail_before_attempt_or_prepare_and_build_only_needs_no_tools() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new();
    let runner = f.path("qemu-stub");
    fs::write(&runner, "#!/bin/sh\necho 'qemu fixture'\n").unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    let constraint = RuntimeConstraint {
        mode: RuntimeMode::Emulated,
        emulator: Some(Emulator::QemuI386),
        cpu: Some("qemu32".into()),
        emulator_sha256: Some("0".repeat(64)),
        rootfs_sha256: None,
    };
    f.config.targets = vec![TargetSelection {
        id: "linux-386-sse2".into(),
        runtime: constraint,
    }];
    f.config.products[0].targets = vec!["linux-386-sse2".into()];
    f.config.products[0].packaging.formats =
        BTreeMap::from([("linux".into(), vec![Format::TarGz, Format::Zip])]);
    f.commit();
    let p = plan::create(&f.root).unwrap();
    let key = SigningKey::from_bytes(&[73; 32]);
    let assignment = run::assignment(
        &p,
        &RunOptions {
            trusted_key: Some(crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let tools = RuntimeTools {
        emulators: BTreeMap::from([("qemu-i386".into(), runner.clone())]),
        rootfs: BTreeMap::new(),
    };
    let output = f.path("bad-emulator");
    let error = run::execute(
        &f.root,
        &p,
        &assignment,
        &output,
        false,
        &[],
        Some(&key),
        None,
        &tools,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("runtime emulator differs"));
    assert!(
        !output.exists(),
        "bad pin must not create attempt or signed records"
    );
    assert_eq!(f.count(), 0);
    let build_only = run::assignment(
        &p,
        &RunOptions {
            skip_runtime: true,
            trusted_key: Some(crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let receipt = run::execute(
        &f.root,
        &p,
        &build_only,
        &f.path("build-only-no-tools"),
        false,
        &[],
        Some(&key),
        None,
        &RuntimeTools::default(),
    )
    .unwrap();
    assert_eq!(receipt.status, "build-only");
    assert_eq!(f.count(), 1);

    let mut rust = Fixture::new();
    fs::create_dir(rust.root.join("src")).unwrap();
    fs::write(
        rust.root.join("src/main.rs"),
        "fn main(){println!(\"bird 1.2.3\");}\n",
    )
    .unwrap();
    fs::write(
        rust.root.join("Cargo.toml"),
        "[package]\nname=\"bird\"\nversion=\"1.2.3\"\nedition=\"2024\"\n",
    )
    .unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&rust.root),
    );
    rust.config.products[0].build = Builder::Rust {
        package: "bird".into(),
        manifest: "Cargo.toml".into(),
        features: vec![],
        default_features: true,
    };
    rust.config.products[0].targets = vec!["linux-armv6-gnueabi".into()];
    rust.config.products[0].packaging.formats =
        BTreeMap::from([("linux".into(), vec![Format::TarGz, Format::Zip])]);
    rust.config.targets = vec![TargetSelection {
        id: "linux-armv6-gnueabi".into(),
        runtime: RuntimeConstraint {
            mode: RuntimeMode::Emulated,
            emulator: Some(Emulator::QemuArm),
            cpu: Some("arm1176,vfp=off".into()),
            emulator_sha256: Some(relship::source::file_digest(&runner).unwrap()),
            rootfs_sha256: Some("1".repeat(64)),
        },
    }];
    rust.commit();
    let plan = plan::create(&rust.root).unwrap();
    let assignment = run::assignment(
        &plan,
        &RunOptions {
            trusted_key: Some(crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let rootfs = rust.path("rootfs");
    fs::create_dir_all(rootfs.join("lib")).unwrap();
    fs::write(rootfs.join("lib/ld.so"), b"materialized fixture loader").unwrap();
    let tools = RuntimeTools {
        emulators: BTreeMap::from([("qemu-arm".into(), runner)]),
        rootfs: BTreeMap::from([("linux-armv6-gnueabi".into(), rootfs)]),
    };
    let output = rust.path("bad-rootfs");
    let error = run::execute(
        &rust.root,
        &plan,
        &assignment,
        &output,
        false,
        &[],
        Some(&key),
        None,
        &tools,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("runtime rootfs differs"));
    assert!(
        !output.exists(),
        "bad rootfs pin must not create attempt or signed records"
    );
    assert_eq!(rust.count(), 0);
}

#[test]
fn successful_hook_cannot_change_frozen_payload_bytes_or_modes() {
    for command in ["printf changed > \"{binary}\"", "chmod 644 \"{binary}\""] {
        let mut fixture = Fixture::new();
        fixture.config.products[0].checks = vec![Hook {
            command: vec!["sh".into(), "-c".into(), command.into()],
            env: BTreeMap::new(),
        }];
        fixture.commit();
        let plan = plan::create(&fixture.root).unwrap();
        let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
        let output = fixture.path("changed-payload");
        let error = run::execute(
            &fixture.root,
            &plan,
            &assignment,
            &output,
            false,
            &[],
            None,
            None,
            &RuntimeTools::default(),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("payload"), "{error:#}");
        let receipt = run::status(&output).unwrap();
        assert_eq!(receipt.status, "failed");
        assert!(receipt.payloads.is_empty());
        assert!(receipt.packages.is_empty());
        assert_eq!(fixture.count(), 1);
    }
}

#[test]
fn recovery_remains_readable_after_a_recorded_clock_moves_backwards() {
    let fixture = Fixture::new();
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("future-attempt");
    fixture.run(&plan, &assignment, "future-attempt", None);
    let mut receipt = run::status(&output).unwrap();
    let future = relship::cohort::io::now_ms() + 86_400_000;
    receipt.status = "running".into();
    receipt.started_at_ms = future;
    receipt.updated_at_ms = future + 10;
    receipt.finished_at_ms = None;
    for invocation in &mut receipt.invocations {
        invocation.started_at_ms = future + 1;
        invocation.finished_at_ms = Some(future + 2);
    }
    let last = receipt.invocations.last_mut().unwrap();
    last.status = "running".into();
    last.finished_at_ms = None;
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    run::status(&output).unwrap();
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        None,
        &RuntimeTools::default(),
    )
    .unwrap();
    let recovered = run::status(&output).unwrap();
    assert_eq!(recovered.status, "complete");
    assert!(recovered.updated_at_ms >= future + 10);
    assert_eq!(recovered.invocations[0].status, "interrupted");
    assert_eq!(fixture.count(), 1, "completed payload must be reused");
}

#[test]
fn resume_preflight_failure_interrupts_old_journal_and_remains_recoverable() {
    use relship::{
        cohort::model::Invocation,
        v2::model::{TaskResult, TaskState},
    };
    use std::os::unix::fs::PermissionsExt;
    let mut fixture = Fixture::new();
    let runner = fixture.path("runtime-runner");
    fs::write(&runner, "#!/bin/sh\necho 'qemu fixture'\n").unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    fixture.config.targets = vec![TargetSelection {
        id: "linux-386-sse2".into(),
        runtime: RuntimeConstraint {
            mode: RuntimeMode::Emulated,
            emulator: Some(Emulator::QemuI386),
            cpu: Some("qemu32".into()),
            emulator_sha256: Some(relship::source::file_digest(&runner).unwrap()),
            rootfs_sha256: None,
        },
    }];
    fixture.config.products[0].targets = vec!["linux-386-sse2".into()];
    fixture.config.products[0].packaging.formats =
        BTreeMap::from([("linux".into(), vec![Format::TarGz])]);
    fixture.commit();
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("interrupted-preflight");
    for name in ["payloads", "packages", "invocations"] {
        fs::create_dir_all(output.join(name)).unwrap();
    }
    fs::write(output.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(
        output.join("assignment.json"),
        serde_json::to_vec(&assignment).unwrap(),
    )
    .unwrap();
    let future = relship::cohort::io::now_ms() + 86_400_000;
    let hook = plan
        .tasks
        .iter()
        .find(|task| matches!(task.action, relship::v2::model::Action::Prepare { .. }))
        .unwrap();
    let receipt = run::RunReceipt {
        schema: SCHEMA,
        plan_id: plan.id.clone(),
        assignment_id: assignment.id.clone(),
        engine_source_id: plan.engine_source_id.clone(),
        status: "running".into(),
        started_at_ms: future,
        updated_at_ms: future + 10,
        finished_at_ms: None,
        invocations: vec![Invocation {
            id: "a".repeat(32),
            status: "running".into(),
            started_at_ms: future + 1,
            finished_at_ms: None,
            tasks: vec![TaskResult {
                id: hook.id.clone(),
                state: TaskState::Running,
                elapsed_ms: 0,
                error: None,
                log: Some(format!("logs/{}", hook.id)),
            }],
            toolchain: BTreeMap::new(),
            error: None,
        }],
        payloads: BTreeMap::new(),
        packages: BTreeMap::new(),
        error: None,
    };
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    run::status(&output).unwrap();
    let wrong = fixture.path("wrong-runner");
    fs::write(&wrong, "different executable bytes").unwrap();
    let wrong_tools = RuntimeTools {
        emulators: BTreeMap::from([("qemu-i386".into(), wrong)]),
        rootfs: BTreeMap::new(),
    };
    let error = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        None,
        &wrong_tools,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("runtime emulator differs"));
    let failed = run::status(&output).unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.invocations[0].status, "interrupted");
    assert_eq!(failed.invocations[0].tasks[0].state, TaskState::Blocked);
    assert_eq!(fixture.count(), 0);
    let tools = RuntimeTools {
        emulators: BTreeMap::from([("qemu-i386".into(), runner)]),
        rootfs: BTreeMap::new(),
    };
    let error = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        None,
        &tools,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("explicit --allow-retry"));
    assert_eq!(run::status(&output).unwrap().status, "needs-decision");
    assert_eq!(fixture.count(), 0);
}
