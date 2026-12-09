#![cfg(unix)]
use ed25519_dalek::SigningKey;
use relship::{
    cohort::{
        crypto,
        model::{Policy, TrustedKey},
    },
    delivery::{
        bundle,
        model::*,
        plan, proof,
        run::{self, RunOptions},
    },
    model::{Asset, Hook},
    v2::model::{Builder, Target},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

fn checked(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn hook(script: String) -> Hook {
    Hook {
        command: vec!["sh".into(), "-c".into(), script],
        env: BTreeMap::new(),
    }
}
struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    config: Config,
    counter: PathBuf,
}
impl Fixture {
    fn new(native: bool) -> Self {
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
        fs::write(root.join("README.md"), "release fixture\n").unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        let target = Target {
            os: if native {
                "linux".into()
            } else {
                std::env::consts::OS.into()
            },
            arch: std::env::consts::ARCH.into(),
            abi: None,
        };
        let counter = base.join("build-counter");
        let formats = if native {
            vec![Format::TarGz, Format::Zip, Format::Deb]
        } else {
            vec![Format::TarGz, Format::Zip]
        };
        let config = Config {
            schema: 3,
            targets: vec![target.clone()],
            products: vec![Product {
                id: "bird".into(),
                directory: ".".into(),
                binaries: vec!["bird".into()],
                build: Builder::Go {
                    version: "1.2.3".into(),
                    packages: vec!["./cmd/bird".into()],
                    ldflags: vec![],
                },
                targets: vec![target.key()],
                assets: vec![Asset {
                    source: "README.md".into(),
                    path: "README.md".into(),
                }],
                prepare: vec![hook(format!("echo built >> '{}'", counter.display()))],
                checks: vec![],
                version_args: vec!["--version".into()],
                version_binaries: None,
                packaging: ProductPackaging {
                    formats: BTreeMap::from([(target.os, formats)]),
                    native: native.then(|| NativeMetadata {
                        name: None,
                        description: "Bird fixture".into(),
                        license: "MIT".into(),
                        maintainer: "Fixture <fixture@example.invalid>".into(),
                        homepage: None,
                        dependencies: BTreeMap::new(),
                        install: vec![],
                    }),
                },
            }],
            packaging: PackagingDefaults::default(),
            timeout_seconds: 120,
        };
        checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
        let fixture = Self {
            _temp: temp,
            root,
            config,
            counter,
        };
        fixture.commit();
        fixture
    }
    fn path(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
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
    fn count(&self) -> usize {
        fs::read_to_string(&self.counter)
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }
    fn fake_nfpm(&self, flag: &Path) -> PathBuf {
        let path = self.path("nfpm");
        let script = r#"#!/usr/bin/env python3
import gzip, hashlib, io, json, os, pathlib, sys, tarfile
if '--version' in sys.argv:
    print('GitVersion: 2.49.0')
    sys.exit(0)
if pathlib.Path(FAIL_FLAG).exists():
    print('controlled packaging failure', file=sys.stderr)
    sys.exit(23)
cfg=json.loads(pathlib.Path(sys.argv[sys.argv.index('--config')+1]).read_text())
out=pathlib.Path(sys.argv[sys.argv.index('--target')+1])
epoch=int(os.environ['SOURCE_DATE_EPOCH'])
def tgz(entries):
    b=io.BytesIO()
    with tarfile.open(fileobj=b,mode='w',format=tarfile.USTAR_FORMAT) as t:
        for name,data,mode in entries:
            h=tarfile.TarInfo(name);h.size=len(data);h.mode=mode;h.uid=0;h.gid=0;h.mtime=epoch
            t.addfile(h,io.BytesIO(data))
    return gzip.compress(b.getvalue(),mtime=epoch)
entries=[(c['dst'].lstrip('/'),pathlib.Path(c['src']).read_bytes(),c['file_info']['mode']) for c in cfg['contents']]
control=('Package: '+cfg['name']+'\nVersion: '+cfg['version']+'-'+cfg['release']+'\nArchitecture: '+cfg['arch']+'\nMaintainer: '+cfg['maintainer']+'\nDescription: '+cfg['description']+'\nX-License: '+cfg['license']+'\nPriority: optional\nSection: \nInstalled-Size: '+str(sum(len(data) for _,data,_ in entries)//1024)+'\n').encode()
md5sums=''.join(hashlib.md5(data).hexdigest()+'  '+name+'\n' for name,data,_ in entries).encode()
parts=[('debian-binary',b'2.0\n'),('control.tar.gz',tgz([('control',control,0o644),('md5sums',md5sums,0o644)])),('data.tar.gz',tgz(entries))]
data=b'!<arch>\n'
for name,body in parts:
    data+=(name+'/').ljust(16).encode()+str(epoch).ljust(12).encode()+b'0     '+b'0     '+b'100644  '+str(len(body)).ljust(10).encode()+b'`\n'+body
    if len(body)%2:data+=b'\n'
out.write_bytes(data)
"#;
        fs::write(
            &path,
            script.replace(
                "FAIL_FLAG",
                &serde_json::to_string(flag.to_str().unwrap()).unwrap(),
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}
fn policy(key: &SigningKey) -> Policy {
    Policy {
        schema: 1,
        trusted_keys: vec![TrustedKey {
            public_key: crypto::public_key(key),
            products: vec!["bird".into()],
            targets: vec![],
            source_commit: None,
            engine_source_id: None,
        }],
    }
}

#[test]
fn package_failure_resumes_frozen_payload_without_rebuilding_and_rejects_changed_backend() {
    let fixture = Fixture::new(true);
    let plan = plan::create(&fixture.root).unwrap();
    let flag = fixture.path("fail-package");
    fs::write(&flag, b"fail").unwrap();
    let nfpm = fixture.fake_nfpm(&flag);
    let assignment = run::assignment(
        &plan,
        &RunOptions {
            skip_runtime: true,
            ..Default::default()
        },
    )
    .unwrap();
    let output = fixture.path("attempt");
    let error = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        false,
        &[],
        None,
        Some(&nfpm),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("package failures"));
    let receipt = run::verify_run(&fixture.root, &output).unwrap();
    assert_eq!(receipt.payloads.len(), 1);
    assert_eq!(receipt.packages.len(), 2);
    assert_eq!(fixture.count(), 1);
    // A backend failure still pins the backend identity before the retry.
    let original_backend = fs::read(&nfpm).unwrap();
    let mut replaced_backend = original_backend.clone();
    replaced_backend.extend(b"\n# replaced before first native checkpoint\n");
    fs::write(&nfpm, &replaced_backend).unwrap();
    let changed = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        Some(&nfpm),
    )
    .unwrap_err();
    assert!(format!("{changed:#}").contains("tool identity changed"));
    assert_eq!(fixture.count(), 1);
    fs::write(&nfpm, &original_backend).unwrap();
    fs::remove_file(&flag).unwrap();
    let receipt = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        Some(&nfpm),
    )
    .unwrap();
    assert_eq!(receipt.packages.len(), 3);
    assert_eq!(fixture.count(), 1);
    let mut bytes = fs::read(&nfpm).unwrap();
    bytes.extend(b"\n# changed executable\n");
    fs::write(&nfpm, bytes).unwrap();
    let error = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        Some(&nfpm),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("tool identity changed"));
    assert_eq!(fixture.count(), 1);
}

#[test]
fn candidate_import_is_data_only_and_fresh_signed_rebuild_merges_exact_packages() {
    let fixture = Fixture::new(false);
    let plan = plan::create(&fixture.root).unwrap();
    let unsigned = run::assignment(&plan, &RunOptions::default()).unwrap();
    let candidate = fixture.path("candidate-attempt");
    run::execute(
        &fixture.root,
        &plan,
        &unsigned,
        &candidate,
        false,
        &[],
        None,
        None,
    )
    .unwrap();
    let exported = fixture.path("exported");
    bundle::export_run(&fixture.root, &candidate, &exported).unwrap();
    let imported = fixture.path("imported");
    bundle::import_candidate(&fixture.root, &plan, &exported, &imported).unwrap();
    assert_eq!(fixture.count(), 1);
    let reference = bundle::candidate_ref(&fixture.root, &plan, &imported).unwrap();
    assert_eq!(reference.digests.len(), 2);
    let signer = SigningKey::from_bytes(&[7; 32]);
    let policy = policy(&signer);
    assert!(
        bundle::merge(
            &fixture.root,
            &plan,
            std::slice::from_ref(&exported),
            &policy,
            &fixture.path("unsigned-merge")
        )
        .is_err()
    );
    let trusted = run::assignment(
        &plan,
        &RunOptions {
            trusted_key: Some(crypto::public_key(&signer)),
            candidate: Some(reference),
            ..Default::default()
        },
    )
    .unwrap();
    let attempt = fixture.path("trusted-attempt");
    let receipt = run::execute(
        &fixture.root,
        &plan,
        &trusted,
        &attempt,
        false,
        &[],
        Some(&signer),
        None,
    )
    .unwrap();
    assert_eq!(receipt.packages.len(), 2);
    assert_eq!(fixture.count(), 2);
    for i in 0..2 {
        let record = run::read_package(&plan, &trusted, &attempt, i).unwrap();
        assert_eq!(record.candidate_match, Some(true));
    }
    let result = fixture.path("trusted-result");
    bundle::export_run(&fixture.root, &attempt, &result).unwrap();
    let collection = fixture.path("collection");
    let merged = bundle::merge(
        &fixture.root,
        &plan,
        std::slice::from_ref(&result),
        &policy,
        &collection,
    )
    .unwrap();
    assert_eq!(merged.selections.len(), 2);
    assert!(!merged.publication_ready);
    assert_eq!(
        bundle::verify_collection(&fixture.root, &collection, &policy).unwrap(),
        merged
    );
    let mut revoked = policy.clone();
    revoked.trusted_keys[0].products = vec!["other".into()];
    assert!(bundle::verify_collection(&fixture.root, &collection, &revoked).is_err());
    assert!(
        bundle::merge(
            &fixture.root,
            &plan,
            &[result.clone(), result.clone()],
            &policy,
            &fixture.path("duplicate")
        )
        .is_err()
    );
    fs::write(collection.join("unexpected"), b"extra").unwrap();
    assert!(bundle::verify_collection(&fixture.root, &collection, &policy).is_err());
    fs::remove_file(collection.join("unexpected")).unwrap();
    let payload_path = attempt.join("payloads/0/payload.json");
    let mut payload: run::PayloadRecord =
        serde_json::from_slice(&fs::read(&payload_path).unwrap()).unwrap();
    payload.files.get_mut("README.md").unwrap().sha256 = "0".repeat(64);
    payload.id = proof::payload_id(&payload).unwrap();
    fs::write(&payload_path, serde_json::to_vec(&payload).unwrap()).unwrap();
    assert!(run::verify_run(&fixture.root, &attempt).is_err());
}

#[test]
fn changed_private_payload_refuses_resume_before_another_build() {
    let fixture = Fixture::new(false);
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("attempt");
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        false,
        &[],
        None,
        None,
    )
    .unwrap();
    fs::write(output.join("payloads/0/files/README.md"), b"changed").unwrap();
    assert!(
        run::execute(
            &fixture.root,
            &plan,
            &assignment,
            &output,
            true,
            &[],
            None,
            None
        )
        .is_err()
    );
    assert_eq!(fixture.count(), 1);
}

#[test]
fn interrupted_hook_requires_explicit_retry_before_reexecution() {
    let mut fixture = Fixture::new(false);
    let flag = fixture.path("fail-hook");
    fs::write(&flag, b"fail").unwrap();
    fixture.config.products[0].prepare[0] = hook(format!(
        "echo built >> '{}'; if test -f '{}'; then exit 9; fi",
        fixture.counter.display(),
        flag.display()
    ));
    fixture.commit();
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("attempt");
    assert!(
        run::execute(
            &fixture.root,
            &plan,
            &assignment,
            &output,
            false,
            &[],
            None,
            None
        )
        .is_err()
    );
    assert_eq!(fixture.count(), 1);
    fs::remove_file(&flag).unwrap();
    let error = run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[],
        None,
        None,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("explicit --allow-retry"));
    assert_eq!(fixture.count(), 1);
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        true,
        &[0],
        None,
        None,
    )
    .unwrap();
    assert_eq!(fixture.count(), 2);
}

#[test]
fn partial_worker_result_cannot_claim_complete_plan_coverage() {
    let mut fixture = Fixture::new(false);
    let mut second = fixture.config.products[0].clone();
    second.id = "second-bird".into();
    fixture.config.products.push(second);
    fixture.commit();
    let plan = plan::create(&fixture.root).unwrap();
    assert_eq!(plan.builds.len(), 2);
    let signer = SigningKey::from_bytes(&[13; 32]);
    let assignment = run::assignment(
        &plan,
        &RunOptions {
            units: vec![0],
            trusted_key: Some(crypto::public_key(&signer)),
            ..Default::default()
        },
    )
    .unwrap();
    let attempt = fixture.path("partial-attempt");
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &attempt,
        false,
        &[],
        Some(&signer),
        None,
    )
    .unwrap();
    let result = fixture.path("partial-result");
    bundle::export_run(&fixture.root, &attempt, &result).unwrap();
    let error = bundle::merge(
        &fixture.root,
        &plan,
        &[result],
        &policy(&signer),
        &fixture.path("incomplete-collection"),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("every planned build exactly once"));
    assert_eq!(fixture.count(), 1);
}

#[test]
fn rust_payload_binds_resolved_compiler_and_launcher_identities() {
    let mut fixture = Fixture::new(false);
    fs::create_dir(fixture.root.join("src")).unwrap();
    fs::write(
        fixture.root.join("Cargo.toml"),
        "[package]\nname='bird'\nversion='1.2.3'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("src/main.rs"),
        "fn main() { println!(\"bird 1.2.3\"); }\n",
    )
    .unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&fixture.root),
    );
    fixture.config.products[0].build = Builder::Rust {
        package: "bird".into(),
        manifest: "Cargo.toml".into(),
        features: vec![],
        default_features: true,
    };
    if cfg!(target_os = "linux") {
        fixture.config.targets[0].abi = Some(if cfg!(target_env = "musl") {
            "musl".into()
        } else {
            "gnu".into()
        });
        fixture.config.products[0].targets = vec![fixture.config.targets[0].key()];
    }
    fixture.commit();
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("rust-attempt");
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        false,
        &[],
        None,
        None,
    )
    .unwrap();
    let payload = run::read_payload(&plan, &assignment, &output, 0).unwrap();
    for tool in ["rustc", "cargo"] {
        for identity in ["launcher", "executable"] {
            assert_eq!(payload.toolchain[&format!("{identity}:{tool}:.")].len(), 64);
        }
    }
    assert!(!payload.toolchain.keys().any(|key| key.starts_with("go:")));
    assert_eq!(
        run::verify_run(&fixture.root, &output)
            .unwrap()
            .packages
            .len(),
        2
    );
    assert_eq!(fixture.count(), 1);
}

#[test]
fn successful_hook_cannot_change_frozen_payload_bytes_or_modes() {
    for command in ["printf changed > \"{binary}\"", "chmod 644 \"{binary}\""] {
        let mut fixture = Fixture::new(false);
        fixture.config.products[0].checks = vec![hook(command.into())];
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
    let fixture = Fixture::new(false);
    let plan = plan::create(&fixture.root).unwrap();
    let assignment = run::assignment(&plan, &RunOptions::default()).unwrap();
    let output = fixture.path("future-attempt");
    run::execute(
        &fixture.root,
        &plan,
        &assignment,
        &output,
        false,
        &[],
        None,
        None,
    )
    .unwrap();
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
    )
    .unwrap();
    let recovered = run::status(&output).unwrap();
    assert_eq!(recovered.status, "complete");
    assert!(recovered.updated_at_ms >= future + 10);
    assert_eq!(recovered.invocations[0].status, "interrupted");
    assert_eq!(fixture.count(), 1, "completed payload must be reused");
}
