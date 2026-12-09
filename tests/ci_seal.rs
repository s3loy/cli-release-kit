use anyhow::Result;
use ed25519_dalek::{Signer, SigningKey};
use relship::{
    ci::{self, seal::*},
    cmake,
    cohort::{crypto, io},
    compatibility::{
        self, Architecture, ContainerImageObservation, Environment, HostIdentity, ToolInput,
    },
    delivery::{self, model::PayloadEntry},
    model::SourceIdentity,
    qualified::{
        self,
        model::{
            EnvironmentObservation, PackageRecord, PayloadRecord, Plan, Receipt, ValidationRecord,
        },
    },
    source,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

#[derive(Clone)]
struct Control {
    run: WorkflowRun,
    jobs: Vec<Job>,
    artifacts: Vec<Artifact>,
    archive: Vec<u8>,
    archives: BTreeMap<u64, Vec<u8>>,
}
impl ControlApi for Control {
    fn workflow_run(&mut self, _: &str, _: u64) -> Result<WorkflowRun> {
        Ok(self.run.clone())
    }
    fn jobs(&mut self, _: &str, _: u64, _: u64) -> Result<Vec<Job>> {
        Ok(self.jobs.clone())
    }
    fn artifacts(&mut self, _: &str, _: u64) -> Result<Vec<Artifact>> {
        Ok(self.artifacts.clone())
    }
    fn download(&mut self, _: &str, artifact: u64, _: u64) -> Result<Vec<u8>> {
        Ok(self
            .archives
            .get(&artifact)
            .unwrap_or(&self.archive)
            .clone())
    }
}
fn zip(name: &str, bytes: &[u8], mode: Option<u32>) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut options = zip::write::SimpleFileOptions::default();
    if let Some(mode) = mode {
        options = options.unix_permissions(mode);
    }
    writer.start_file(name, options).unwrap();
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap().into_inner()
}
fn fixture() -> (Expected, Control, Vec<Manifest>) {
    let expected = Expected {
        repository: "owner/project".into(),
        branch: "main".into(),
        run_id: 123,
        run_attempt: 2,
        source_commit: "a".repeat(40),
        engine_source_id: "b".repeat(64),
        config_id: "c".repeat(64),
        plan_id: "d".repeat(64),
        schedule_id: "e".repeat(64),
        profiles: BTreeMap::from([(
            "linux".into(),
            BTreeMap::from([("f".repeat(64), "bird.tar.gz".into())]),
        )]),
    };
    let run = WorkflowRun {
        id: 123,
        run_attempt: 2,
        head_sha: expected.source_commit.clone(),
        head_branch: "main".into(),
        event: "workflow_dispatch".into(),
        path: WORKFLOW.into(),
        repository: Repository {
            id: 4,
            full_name: expected.repository.clone(),
        },
        head_repository: Repository {
            id: 4,
            full_name: expected.repository.clone(),
        },
    };
    let archive = zip("receipt.json", b"{}", None);
    let mut control = Control {
        run,
        jobs: Vec::new(),
        artifacts: Vec::new(),
        archive: archive.clone(),
        archives: BTreeMap::new(),
    };
    let mut manifests = Vec::new();
    for (index, role) in [Role::Candidate, Role::Rebuild].into_iter().enumerate() {
        control.jobs.push(Job {
            id: 10 + index as u64,
            run_id: 123,
            run_attempt: 2,
            head_sha: expected.source_commit.clone(),
            name: job_name(role, "linux"),
            status: "completed".into(),
            conclusion: Some("success".into()),
        });
        control.artifacts.push(Artifact {
            id: 20 + index as u64,
            name: artifact_name(role, "linux", 123, 2),
            size_in_bytes: archive.len() as u64,
            digest: Some(format!("sha256:{}", source::digest(&archive))),
            expired: false,
            workflow_run: ArtifactRun {
                id: 123,
                repository_id: 4,
                head_repository_id: 4,
                head_branch: "main".into(),
                head_sha: expected.source_commit.clone(),
            },
        });
        manifests.push(Manifest {
            schema: 1,
            source_commit: expected.source_commit.clone(),
            engine_source_id: expected.engine_source_id.clone(),
            config_id: expected.config_id.clone(),
            plan_id: expected.plan_id.clone(),
            schedule_id: expected.schedule_id.clone(),
            profile: "linux".into(),
            role,
            packages: BTreeMap::from([(
                "f".repeat(64),
                Package {
                    filename: "bird.tar.gz".into(),
                    size: 5,
                    sha256: source::digest(b"bytes"),
                    validation_id: "1".repeat(64),
                },
            )]),
        });
    }
    let mut plan_job = control.jobs[0].clone();
    plan_job.id = 100;
    plan_job.name = PLAN_JOB_NAME.into();
    control.jobs.push(plan_job);
    let mut input = control.artifacts[0].clone();
    input.id = 101;
    input.name = input_artifact_name(expected.run_id, expected.run_attempt);
    control.artifacts.push(input);
    (expected, control, manifests)
}

fn sign_again(record: &mut Sealed, key: &SigningKey) {
    let domain = b"cli-release-kit/qualified-seal/v1\0";
    record.id.clear();
    record.proof = None;
    let mut bytes = domain.to_vec();
    bytes.extend(serde_json::to_vec(&*record).unwrap());
    record.id = source::digest(&bytes);
    let mut message = domain.to_vec();
    message.extend(record.id.as_bytes());
    record.proof = Some(relship::cohort::model::Proof {
        public_key: crypto::public_key(key),
        signature: key
            .sign(&message)
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    });
}

#[test]
fn independent_seal_requires_complete_control_bound_profiles_and_signs_all_context() {
    let (expected, mut api, manifests) = fixture();
    let evidence = capture(&mut api, &expected).unwrap();
    let key = SigningKey::from_bytes(&[42; 32]);
    let sealed = seal(&expected, &evidence, &manifests, &key).unwrap();
    assert!(sealed.candidate_matches["linux"][&"f".repeat(64)]);
    verify(&sealed, &crypto::public_key(&key)).unwrap();
    let mut altered = sealed.clone();
    altered.manifests[0]
        .packages
        .values_mut()
        .next()
        .unwrap()
        .sha256 = "0".repeat(64);
    assert!(verify(&altered, &crypto::public_key(&key)).is_err());
    let mut altered = sealed.clone();
    altered.bindings.values_mut().next().unwrap().job.id += 1;
    assert!(verify(&altered, &crypto::public_key(&key)).is_err());
    assert!(
        verify(
            &sealed,
            &crypto::public_key(&SigningKey::from_bytes(&[43; 32]))
        )
        .is_err()
    );
    assert!(seal(&expected, &evidence, &manifests[..1], &key).is_err());
    let mut duplicate = manifests.clone();
    duplicate[1] = duplicate[0].clone();
    assert!(seal(&expected, &evidence, &duplicate, &key).is_err());
    let mut incomplete = manifests.clone();
    incomplete[0].packages.clear();
    assert!(seal(&expected, &evidence, &incomplete, &key).is_err());
}

#[test]
fn differing_candidates_are_traced_without_blocking_the_fresh_rebuild_record() {
    let (expected, mut api, mut manifests) = fixture();
    let evidence = capture(&mut api, &expected).unwrap();
    let key = SigningKey::from_bytes(&[42; 32]);
    let candidate = manifests
        .iter_mut()
        .find(|m| m.role == Role::Candidate)
        .unwrap();
    let package = candidate.packages.values_mut().next().unwrap();
    package.size = 6;
    package.sha256 = source::digest(b"before");
    let record = seal(&expected, &evidence, &manifests, &key).unwrap();
    assert!(!record.candidate_matches["linux"][&"f".repeat(64)]);
    verify(&record, &crypto::public_key(&key)).unwrap();
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("artifacts")).unwrap();
    std::fs::write(temp.path().join("artifacts/bird.tar.gz"), b"bytes").unwrap();
    relship::cohort::io::write_json_atomic(&temp.path().join("collection.json"), &record).unwrap();
    assert!(
        verify_collection(temp.path(), &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("preserved rebuild evidence")
    );
    let verified = record.clone();
    assert_eq!(
        verified
            .manifests
            .iter()
            .find(|m| m.role == Role::Candidate)
            .unwrap()
            .packages[&"f".repeat(64)]
            .sha256,
        source::digest(b"before")
    );
    assert_eq!(
        verified
            .manifests
            .iter()
            .find(|m| m.role == Role::Rebuild)
            .unwrap()
            .packages[&"f".repeat(64)]
            .sha256,
        source::digest(b"bytes")
    );
    let mut forged = record.clone();
    *forged
        .candidate_matches
        .get_mut("linux")
        .unwrap()
        .get_mut(&"f".repeat(64))
        .unwrap() = true;
    sign_again(&mut forged, &key);
    assert!(
        verify(&forged, &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("candidate comparison")
    );
    let mut forged = record.clone();
    forged.candidate_matches.clear();
    sign_again(&mut forged, &key);
    assert!(
        verify(&forged, &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("candidate comparison")
    );
    let (_, _, matching) = fixture();
    for size_only in [true, false] {
        let mut changed = matching.clone();
        let package = changed
            .iter_mut()
            .find(|m| m.role == Role::Candidate)
            .unwrap()
            .packages
            .values_mut()
            .next()
            .unwrap();
        if size_only {
            package.size += 1;
        } else {
            package.sha256 = source::digest(b"other");
        }
        let record = seal(&expected, &evidence, &changed, &key).unwrap();
        assert!(!record.candidate_matches["linux"][&"f".repeat(64)]);
        verify(&record, &crypto::public_key(&key)).unwrap();
    }
    let mut forged = seal(&expected, &evidence, &matching, &key).unwrap();
    *forged
        .candidate_matches
        .get_mut("linux")
        .unwrap()
        .get_mut(&"f".repeat(64))
        .unwrap() = false;
    sign_again(&mut forged, &key);
    assert!(
        verify(&forged, &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("candidate comparison")
    );
}

#[test]
fn signed_package_summaries_cannot_replace_preserved_rebuild_evidence() {
    let (expected, mut api, manifests) = fixture();
    let evidence = capture(&mut api, &expected).unwrap();
    let key = SigningKey::from_bytes(&[42; 32]);
    let mut record = seal(&expected, &evidence, &manifests, &key).unwrap();
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("artifacts")).unwrap();
    std::fs::write(temp.path().join("artifacts/bird.tar.gz"), b"bytes").unwrap();
    relship::cohort::io::write_json_atomic(&temp.path().join("collection.json"), &record).unwrap();
    assert!(
        verify_collection(temp.path(), &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("preserved rebuild evidence")
    );
    let records = temp.path().join("records/linux");
    std::fs::create_dir_all(&records).unwrap();
    for name in ["plan.json", "receipt.json"] {
        std::fs::write(records.join(name), b"{}").unwrap();
        record.evidence_inventory.insert(
            format!("records/linux/{name}"),
            relship::cohort::model::FileEntry {
                size: 2,
                sha256: source::digest(b"{}"),
            },
        );
    }
    sign_again(&mut record, &key);
    relship::cohort::io::write_json_atomic(&temp.path().join("collection.json"), &record).unwrap();
    verify(&record, &crypto::public_key(&key)).unwrap();
    // An inventory with valid hashes still cannot replace the canonical plan
    // and complete typed validation records required by production verification.
    assert!(verify_collection(temp.path(), &crypto::public_key(&key)).is_err());
    std::fs::write(records.join("plan.json"), b"{ }").unwrap();
    assert!(
        verify_collection(temp.path(), &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("inventory")
    );
    std::fs::write(records.join("plan.json"), b"{}").unwrap();
    std::fs::write(temp.path().join("artifacts/extra"), b"x").unwrap();
    assert!(
        verify_collection(temp.path(), &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("inventory")
    );
    std::fs::remove_file(temp.path().join("artifacts/extra")).unwrap();
    std::fs::write(temp.path().join("artifacts/bird.tar.gz"), b"other").unwrap();
    assert!(verify_collection(temp.path(), &crypto::public_key(&key)).is_err());
    let mut forbidden = record.clone();
    forbidden.evidence_inventory.insert(
        "records/linux/packages/duplicate.tar.gz".into(),
        relship::cohort::model::FileEntry {
            size: 1,
            sha256: source::digest(b"x"),
        },
    );
    sign_again(&mut forbidden, &key);
    assert!(
        verify(&forbidden, &crypto::public_key(&key))
            .unwrap_err()
            .to_string()
            .contains("data-only closure")
    );
}

#[test]
fn bundle_claims_cannot_replace_run_attempt_job_or_artifact_controls() {
    let (expected, api, _) = fixture();
    type ControlAttack = Box<dyn Fn(&mut Control)>;
    let attacks: Vec<ControlAttack> = vec![
        Box::new(|a| a.run.run_attempt = 1),
        Box::new(|a| a.run.event = "pull_request".into()),
        Box::new(|a| a.run.path = ".github/workflows/other.yml".into()),
        Box::new(|a| a.run.head_repository.id = 99),
        Box::new(|a| a.run.head_sha = "0".repeat(40)),
        Box::new(|a| a.jobs[0].run_attempt = 1),
        Box::new(|a| a.jobs[0].run_id = 999),
        Box::new(|a| a.jobs[0].conclusion = Some("failure".into())),
        Box::new(|a| a.jobs[0].status = "in_progress".into()),
        Box::new(|a| {
            a.jobs.pop();
        }),
        Box::new(|a| a.jobs.push(a.jobs[0].clone())),
        Box::new(|a| a.artifacts[0].workflow_run.id = 999),
        Box::new(|a| a.artifacts[0].workflow_run.head_sha = "0".repeat(40)),
        Box::new(|a| a.artifacts[0].expired = true),
        Box::new(|a| a.artifacts[0].digest = None),
        Box::new(|a| a.artifacts[0].name = artifact_name(Role::Candidate, "linux", 123, 1)),
        Box::new(|a| {
            a.artifacts.pop();
        }),
        Box::new(|a| a.artifacts.push(a.artifacts[0].clone())),
    ];
    for (index, attack) in attacks.into_iter().enumerate() {
        let mut altered = api.clone();
        attack(&mut altered);
        assert!(capture(&mut altered, &expected).is_err(), "attack {index}");
    }
}

#[test]
fn artifact_bytes_are_checked_against_control_digest_before_data_extraction() {
    let (expected, mut api, _) = fixture();
    let evidence = capture(&mut api, &expected).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("good");
    download(
        &mut api,
        &expected,
        &evidence,
        Role::Candidate,
        "linux",
        &output,
    )
    .unwrap();
    assert_eq!(std::fs::read(output.join("receipt.json")).unwrap(), b"{}");
    api.archive = zip("receipt.json", b"{ }", None);
    let output = temp.path().join("altered");
    assert!(
        download(
            &mut api,
            &expected,
            &evidence,
            Role::Candidate,
            "linux",
            &output
        )
        .is_err()
    );
    assert!(!output.exists());
}

#[test]
fn data_extraction_rejects_traversal_and_case_collisions() {
    let temp = tempfile::tempdir().unwrap();
    assert!(
        extract(
            &zip("../outside", b"x", None),
            &temp.path().join("traversal")
        )
        .is_err()
    );
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["Result.json", "result.json"] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"x").unwrap();
    }
    assert!(
        extract(
            &writer.finish().unwrap().into_inner(),
            &temp.path().join("collision")
        )
        .is_err()
    );
    assert!(!temp.path().join("outside").exists());
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink("link", "/outside", zip::write::SimpleFileOptions::default())
        .unwrap();
    assert!(
        extract(
            &writer.finish().unwrap().into_inner(),
            &temp.path().join("symlink")
        )
        .is_err()
    );
    let name = format!("packages/0/{}", "x".repeat(240));
    let output = temp.path().join("long-package");
    extract(&zip(&name, b"x", None), &output).unwrap();
    assert_eq!(std::fs::read(output.join(name)).unwrap(), b"x");
    let output = temp.path().join("portable-plus");
    extract(&zip("evidence/target+bird.json", b"{}", None), &output).unwrap();
    assert_eq!(
        fs::read(output.join("evidence/target+bird.json")).unwrap(),
        b"{}"
    );
    for (index, name) in [
        "evidence/CON.json",
        "evidence/file.",
        "evidence/file ",
        "evidence//file",
        "evidence/file\\other",
        "evidence/a:b",
        "evidence//",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            extract(
                &zip(name, b"x", None),
                &temp.path().join(format!("unsafe-{index}"))
            )
            .is_err(),
            "{name}"
        );
    }
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["Evidence/first.json", "evidence/second.json"] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"{}").unwrap();
    }
    assert!(
        extract(
            &writer.finish().unwrap().into_inner(),
            &temp.path().join("directory-case")
        )
        .is_err()
    );
}

fn qualified_ci_config() -> ci::model::Config {
    let runner = ci::model::Runner {
        runs_on: vec!["ubuntu-24.04".into()],
        host: "linux-x86_64".into(),
        rust_version: None,
        rust_host: None,
        go_version: None,
        nfpm: None,
        emulators: BTreeMap::new(),
        rootfs: BTreeMap::new(),
    };
    ci::model::Config {
        schema: 1,
        execution_protocol: 6,
        engine: ci::model::Engine {
            version: env!("CARGO_PKG_VERSION").into(),
            source_id: relship::cohort::model::ENGINE_SOURCE_ID.into(),
            contract: 1,
        },
        environments: BTreeMap::new(),
        environment_lock: None,
        installs: BTreeMap::from([(
            "linux-x86_64".into(),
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
                targets: vec!["linux-x86_64".into()],
            },
        )]),
        trusted: ci::model::Trusted {
            branch: "main".into(),
            environment: "seal".into(),
            signing_secret: "SIGNING_KEY".into(),
        },
        delivery: ci::model::Delivery {
            repository: "owner/project".into(),
            environment: "delivery".into(),
            token_secret: None,
            policy: "trust.toml".into(),
            create_tag_if_missing: false,
        },
    }
}

#[test]
fn qualified_workflow_keeps_signing_key_in_checkout_free_seal_job() {
    let cfg = qualified_ci_config();
    let files = ci::render::files(&cfg).unwrap();
    assert!(
        !String::from_utf8(files["workflows/relship-check.yml"].clone())
            .unwrap()
            .contains("pull_request")
    );
    let workflow = String::from_utf8(files["workflows/relship-release.yml"].clone()).unwrap();
    let (builds, seal) = workflow.split_once("  seal:\n").unwrap();
    assert!(!builds.contains("secrets."));
    assert!(!seal.contains("actions/checkout@"));
    assert!(seal.contains("secrets.SIGNING_KEY"));
    assert!(seal.contains("ci seal --config"));
    assert!(!workflow.contains("contents: write"));
    let commands = workflow
        .lines()
        .map(str::trim_start)
        .filter(|line| {
            line.starts_with("\"$RELSHIP_BIN\" ")
                || line.starts_with("& $env:RELSHIP_BIN ")
                || line.starts_with("gh ")
        })
        .collect::<Vec<_>>();
    for command in commands {
        for mutation in [
            "--create-tag-if-missing",
            " github stage",
            " github apply",
            "gh release",
        ] {
            assert!(
                !command.contains(mutation),
                "acceptance workflow runs a publishing command: {command}"
            );
        }
    }
    assert!(workflow.contains("if: always()"));
    assert!(workflow.contains("--role rebuild"));
    assert!(workflow.contains("test \"$RELSHIP_REF\" = \"$RELSHIP_TRUSTED_REF\""));
    let mut exact = cfg.clone();
    exact.workers.get_mut("native").unwrap().targets = vec!["linux-x86_64-gnu".into()];
    ci::render::files(&exact).unwrap();
    exact.workers.get_mut("native").unwrap().targets = vec!["linux-aarch64-gnu".into()];
    assert!(ci::render::files(&exact).is_err());
}

#[test]
fn qualified_plan_job_prepares_exact_configured_language_tools_before_metadata() {
    let mut cfg = qualified_ci_config();
    cfg.coordinator.rust_version = Some("1.96.0".into());
    cfg.coordinator.rust_host = Some("x86_64-unknown-linux-musl".into());
    cfg.coordinator.go_version = Some("1.27.4".into());
    let files = ci::render::files(&cfg).unwrap();
    let workflow = String::from_utf8(files["workflows/relship-release.yml"].clone()).unwrap();
    let plan = workflow
        .split_once("  plan:\n")
        .unwrap()
        .1
        .split_once("  candidate_native:\n")
        .unwrap()
        .0;
    assert!(plan.contains("RELSHIP_RUST_VERSION: \"1.96.0\""));
    assert!(plan.contains("RELSHIP_RUST_HOST: \"x86_64-unknown-linux-musl\""));
    assert!(plan.contains("RUSTUP_TOOLCHAIN: \"1.96.0-x86_64-unknown-linux-musl\""));
    assert!(plan.contains("GOTOOLCHAIN: \"local\""));
    assert!(plan.contains(
        "rustup toolchain install \"$RELSHIP_RUST_VERSION-$RELSHIP_RUST_HOST\" --profile minimal"
    ));
    assert!(plan.contains("go-version: \"1.27.4\""));
    assert!(
        plan.find("Install exact native Rust toolchain").unwrap()
            < plan
                .find("Create canonical source-bound qualified plan")
                .unwrap()
    );
    assert!(
        plan.find("go-version:").unwrap()
            < plan
                .find("Create canonical source-bound qualified plan")
                .unwrap()
    );
    assert!(
        !workflow
            .split_once("  seal:\n")
            .unwrap()
            .1
            .contains("RUSTUP_TOOLCHAIN")
    );
}

#[test]
fn qualified_c_only_planner_does_not_require_or_install_language_tools() {
    let files = ci::render::files(&qualified_ci_config()).unwrap();
    let workflow = String::from_utf8(files["workflows/relship-release.yml"].clone()).unwrap();
    let plan = workflow
        .split_once("  plan:\n")
        .unwrap()
        .1
        .split_once("  candidate_native:\n")
        .unwrap()
        .0;
    for unrelated in [
        "RUSTUP_TOOLCHAIN",
        "RELSHIP_RUST_VERSION",
        "go-version:",
        "GOTOOLCHAIN",
        "rustup toolchain install",
        "--environment",
    ] {
        assert!(
            !plan.contains(unrelated),
            "C-only planner requires {unrelated}"
        );
    }
}

fn independent_ci_lock() -> qualified::environment::Lock {
    let mut profile = compatibility::Profile::linux_glibc217(Architecture::X86_64).unwrap();
    qualified::environment::freeze_linux_support(&mut profile).unwrap();
    qualified::environment::Lock {
        schema: 1,
        planning_tools: qualified::environment::ToolVersions {
            rust_version: Some("1.96.0".into()),
            rust_host: Some("x86_64-unknown-linux-musl".into()),
            go_version: Some("1.27.4".into()),
        },
        profiles: BTreeMap::from([("linux".into(), profile)]),
        targets: BTreeMap::from([("linux-x86_64-gnu".into(), "linux".into())]),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::new(),
    }
}

const INDEPENDENT_C_PROJECT: &str = r#"schema = 5
environment-lock = "release-env.lock"
targets = ["linux-x86_64-gnu"]
[[products]]
id = "bird"
binaries = ["bird"]
build = {kind = "cmake", version = "1.2.3+offline", binary-targets = [{binary = "bird", target = "bird-cli"}]}
"#;

#[test]
fn independent_lock_sets_planner_tools_without_rewriting_reviewed_ci_identity() {
    let mut cfg = qualified_ci_config();
    cfg.environment_lock = Some("release-env.lock".into());
    cfg.workers.get_mut("native").unwrap().targets = vec!["linux-x86_64-gnu".into()];
    let lock = independent_ci_lock();
    assert!(
        ci::render::files(&cfg)
            .unwrap_err()
            .to_string()
            .contains("source context")
    );
    let files = ci::render::files_with_environment(&cfg, &lock).unwrap();
    let workflow = String::from_utf8(files["workflows/relship-release.yml"].clone()).unwrap();
    let (builds, seal) = workflow.split_once("  seal:\n").unwrap();
    assert!(builds.contains("RUSTUP_TOOLCHAIN: \"1.96.0-x86_64-unknown-linux-musl\""));
    assert!(builds.contains("go-version: \"1.27.4\""));
    assert!(builds.contains("GOTOOLCHAIN: \"local\""));
    assert!(builds.contains("--environment ci"));
    assert!(!seal.contains("1.96.0"));
    assert!(!seal.contains("1.27.4"));
    assert!(!builds.contains("secrets."));
    let metadata: Value = serde_json::from_slice(&files["relship/generated.json"]).unwrap();
    assert_eq!(metadata["config_id"], ci::config::id(&cfg).unwrap());
    assert_eq!(cfg.coordinator.rust_version, None);
    cfg.coordinator.rust_version = Some("1.95.0".into());
    assert!(ci::render::files_with_environment(&cfg, &lock).is_err());
}

#[test]
fn source_aware_generation_prepares_only_explicit_pinned_submodules() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut cfg = qualified_ci_config();
    cfg.environment_lock = Some("release-env.lock".into());
    cfg.workers.get_mut("native").unwrap().targets = vec!["linux-x86_64-gnu".into()];
    let lock = independent_ci_lock();
    fs::write(root.join("release.toml"), INDEPENDENT_C_PROJECT).unwrap();
    fs::write(
        root.join("release-env.lock"),
        qualified::environment::serialize(&lock).unwrap(),
    )
    .unwrap();
    ci::render::generate(root, &cfg, Path::new(".github"), false).unwrap();
    ci::render::check(root, &cfg, Path::new(".github")).unwrap();
    let workflow_path = root.join(".github/workflows/relship-release.yml");
    assert!(
        !fs::read_to_string(&workflow_path)
            .unwrap()
            .contains("environment prepare --submodules")
    );
    let mut project = qualified::config::parse(INDEPENDENT_C_PROJECT).unwrap();
    project.source.submodules = source::SourcePolicy::PinnedRecursive;
    fs::write(
        root.join("release.toml"),
        toml::to_string(&project).unwrap(),
    )
    .unwrap();
    assert!(ci::render::check(root, &cfg, Path::new(".github")).is_err());
    ci::render::generate(root, &cfg, Path::new(".github"), false).unwrap();
    let workflow = fs::read_to_string(workflow_path).unwrap();
    let (builds, seal) = workflow.split_once("  seal:\n").unwrap();
    assert_eq!(
        builds.matches("environment prepare --submodules").count(),
        3
    );
    assert!(
        builds.find("environment prepare --submodules").unwrap()
            < builds.find("Check reviewed workflow generation").unwrap()
    );
    assert!(!seal.contains("environment prepare"));
    assert!(!builds.contains("submodules: recursive"));
    assert!(!builds.contains("secrets."));
    project.environment_lock = Some("another.lock".into());
    fs::write(
        root.join("release.toml"),
        toml::to_string(&project).unwrap(),
    )
    .unwrap();
    assert!(
        ci::render::check(root, &cfg, Path::new(".github"))
            .unwrap_err()
            .to_string()
            .contains("same environment lock")
    );
}

#[test]
fn qualified_ci_validation_uses_frozen_source_bound_environment_lock() {
    let mut cfg = qualified_ci_config();
    cfg.environment_lock = Some("release-env.lock".into());
    cfg.workers.get_mut("native").unwrap().targets = vec!["linux-x86_64-gnu".into()];
    let ci_text = toml::to_string(&cfg).unwrap();
    let lock_text = qualified::environment::serialize(&independent_ci_lock()).unwrap();
    let config = qualified::config::parse(INDEPENDENT_C_PROJECT).unwrap();
    let plan = qualified::plan::assemble_locked_in(
        config,
        SourceIdentity {
            commit: "a".repeat(40),
            tree: "b".repeat(40),
            files: BTreeMap::from([
                ("release-ci.toml".into(), source::digest(ci_text.as_bytes())),
                (
                    "release-env.lock".into(),
                    source::digest(lock_text.as_bytes()),
                ),
            ]),
            submodules: BTreeMap::new(),
        },
        vec![relship::v2::model::Resolution {
            version: "1.2.3+offline".into(),
            manifest: "CMakeLists.txt".into(),
            workspace_manifest: None,
        }],
        1_700_000_000,
        Some(ci_text),
        Some(lock_text),
        qualified::model::EnvironmentContext::Ci,
    )
    .unwrap();
    ci::qualified::validate_plan(&cfg, &plan, &plan.source.commit).unwrap();
    let local = qualified::plan::assemble_locked_in(
        plan.config.clone(),
        plan.source.clone(),
        plan.resolved.clone(),
        plan.source_epoch,
        plan.ci_config.clone(),
        plan.environment_lock.clone(),
        qualified::model::EnvironmentContext::Local,
    )
    .unwrap();
    assert!(
        ci::qualified::validate_plan(&cfg, &local, &local.source.commit)
            .unwrap_err()
            .to_string()
            .contains("--environment ci")
    );
    let mut changed = plan.clone();
    changed.environment_lock.as_mut().unwrap().push('\n');
    assert!(ci::qualified::validate_plan(&cfg, &changed, &plan.source.commit).is_err());
}

fn zip_directory(directory: &Path) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in io::inventory(directory).unwrap().keys() {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(&fs::read(directory.join(name)).unwrap())
            .unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn complete_cmake_witness(root: &Path, out: &Path, plan: &Plan, bytes: &[u8]) -> cmake::Witness {
    let source = root.join("mock-source");
    let build = root.join("mock-build");
    let reply = build.join(".cmake/api/v1/reply");
    fs::create_dir(&source).unwrap();
    fs::create_dir_all(&reply).unwrap();
    fs::write(
        source.join("CMakeLists.txt"),
        "project(sample VERSION 1.2.3 LANGUAGES C)\n",
    )
    .unwrap();
    fs::write(source.join("bird.c"), "int main(void) { return 0; }\n").unwrap();
    fs::write(build.join("bird"), bytes).unwrap();
    let mut objects = vec![];
    let mut responses = serde_json::Map::new();
    for (kind, major, file) in [
        ("codemodel", 2, "codemodel.json"),
        ("cache", 2, "cache.json"),
        ("toolchains", 1, "toolchains.json"),
        ("cmakeFiles", 1, "cmakeFiles.json"),
    ] {
        let reference =
            json!({"kind": kind, "version": {"major": major, "minor": 0}, "jsonFile": file});
        objects.push(reference.clone());
        responses.insert(format!("{kind}-v{major}"), reference);
    }
    for (name, value) in [
        (
            "index-original.json",
            json!({
                "cmake": {"version": {"string": "3.31.12"}, "generator": {"name": "Unix Makefiles", "multiConfig": false}},
                "objects": objects, "reply": {"client-relship": responses}
            }),
        ),
        (
            "codemodel.json",
            json!({
                "kind": "codemodel", "version": {"major": 2, "minor": 7},
                "paths": {"source": "/source", "build": "/work/build"},
                "configurations": [{"name": "Release", "targets": [{"name": "bird-cli", "id": "bird-release", "jsonFile": "target+bird.json"}]}]
            }),
        ),
        (
            "target+bird.json",
            json!({
                "name": "bird-cli", "id": "bird-release", "type": "EXECUTABLE", "nameOnDisk": "bird",
                "artifacts": [{"path": "bird"}], "sources": [{"path": "bird.c"}],
                "compileGroups": [{"language": "C", "includes": [{"path": "/usr/include"}]}],
                "link": {"language": "C"}
            }),
        ),
        (
            "cache.json",
            json!({
                "kind": "cache", "version": {"major": 2, "minor": 0}, "entries": [
                    {"name": "CMAKE_BUILD_TYPE", "value": "Release", "type": "STRING"},
                    {"name": "CMAKE_PROJECT_NAME", "value": "sample", "type": "STATIC"},
                    {"name": "sample_VERSION", "value": "1.2.3", "type": "STRING"},
                    {"name": "CMAKE_C_COMPILER", "value": "/opt/rh/devtoolset-10/root/usr/bin/gcc", "type": "FILEPATH"}
                ]
            }),
        ),
        (
            "toolchains.json",
            json!({
                "kind": "toolchains", "version": {"major": 1, "minor": 0},
                "toolchains": [{"language": "C", "compiler": {
                    "path": "/opt/rh/devtoolset-10/root/usr/bin/gcc", "id": "GNU", "version": "10.2",
                    "implicit": {"includeDirectories": ["/usr/include"], "linkDirectories": ["/usr/lib64"], "linkLibraries": ["c"]}
                }}]
            }),
        ),
        (
            "cmakeFiles.json",
            json!({
                "kind": "cmakeFiles", "version": {"major": 1, "minor": 0},
                "paths": {"source": "/source", "build": "/work/build"}, "inputs": [{"path": "CMakeLists.txt"}]
            }),
        ),
    ] {
        io::write_json_atomic(&reply.join(name), &value).unwrap();
    }
    let qualified::model::Recipe::Cmake { spec } = &plan.builds[0].recipe else {
        unreachable!()
    };
    let witness = cmake::observe_mapped(
        &source,
        &build,
        spec,
        Path::new("/source"),
        Path::new("/work/build"),
    )
    .unwrap();
    cmake::preserve_reply(&build, &out.join("evidence/cmake-0"), &witness).unwrap();
    witness
}

// Complete typed offline evidence, following tests/qualified.rs. The ELF is
// inspected and archived as data; the recorded commands are never executed.
struct CompleteCollection {
    temp: tempfile::TempDir,
    cfg: ci::model::Config,
    plan: Plan,
    transport: PathBuf,
    control: Control,
    output: PathBuf,
    results: PathBuf,
    key: PathBuf,
    public_key: String,
}
impl CompleteCollection {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let cfg = qualified_ci_config();
        let ci_text = toml::to_string_pretty(&cfg).unwrap();
        let config = qualified::config::parse(
            r#"
schema = 5
targets = ["linux-x86_64-gnu"]
[[products]]
id = "bird"
binaries = ["bird"]
build = { kind = "cmake", version = "1.2.3+offline", binary-targets = [{ binary = "bird", target = "bird-cli" }] }
"#,
        )
        .unwrap();
        let plan = qualified::plan::assemble(
            config,
            SourceIdentity {
                commit: "a".repeat(40),
                tree: "2".repeat(40),
                files: BTreeMap::from([
                    ("release-ci.toml".into(), source::digest(ci_text.as_bytes())),
                    (
                        "CMakeLists.txt".into(),
                        source::digest(b"project(sample VERSION 1.2.3 LANGUAGES C)\n"),
                    ),
                    (
                        "bird.c".into(),
                        source::digest(b"int main(void) { return 0; }\n"),
                    ),
                ]),
                submodules: BTreeMap::new(),
            },
            vec![relship::v2::model::Resolution {
                version: "1.2.3+offline".into(),
                manifest: "CMakeLists.txt".into(),
                workspace_manifest: None,
            }],
            1_700_000_000,
            Some(ci_text),
        )
        .unwrap();
        assert_eq!(plan.packages.len(), 1);
        let built = root.join("offline-records");
        fs::create_dir_all(built.join("payloads/0")).unwrap();
        fs::create_dir_all(built.join("packages/0")).unwrap();
        let mut bytes = vec![0; 128];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16..18].copy_from_slice(&2u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&62u16.to_le_bytes());
        bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
        bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
        bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
        bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
        bytes[56..58].copy_from_slice(&1u16.to_le_bytes());
        bytes[64..68].copy_from_slice(&1u32.to_le_bytes());
        bytes[96..104].copy_from_slice(&128u64.to_le_bytes());
        bytes[104..112].copy_from_slice(&128u64.to_le_bytes());
        let binary = built.join("payloads/0/bird");
        fs::write(&binary, &bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let files = BTreeMap::from([(
            "bird".into(),
            PayloadEntry {
                sha256: source::digest(&bytes),
                size: bytes.len() as u64,
                mode: 0o755,
            },
        )]);
        let observed = |image: &compatibility::ImagePin| EnvironmentObservation::Container {
            host: HostIdentity {
                os: "linux".into(),
                arch: Architecture::X86_64,
                daemon_os: "linux".into(),
                daemon_arch: Architecture::X86_64,
            },
            image: ContainerImageObservation {
                manifest_digest: image.manifest_digest.clone(),
                config_digest: image.config_digest.clone(),
                os: "linux".into(),
                arch: Architecture::X86_64,
            },
        };
        let witness = complete_cmake_witness(&root, &built, &plan, &bytes);
        let tools = match &plan.builds[0].profile.environment {
            Environment::LinuxContainer { tools, .. } => tools,
            _ => unreachable!(),
        };
        let inputs = tools
            .iter()
            .chain(&plan.config.products[0].inputs)
            .filter_map(|input| match input {
                ToolInput::Archive { name, .. } | ToolInput::Raw { name, .. } => {
                    Some((name.clone(), format!("/inputs/{name}")))
                }
                ToolInput::ImageContained { .. } => None,
            })
            .collect();
        let allowed = qualified::cmake_boundary::roots(
            &plan,
            0,
            &witness.reported_source,
            &witness.reported_build,
            &inputs,
        )
        .unwrap();
        let selection = cmake::validate_preserved_inputs(
            &built.join("evidence/cmake-0"),
            &witness,
            &allowed,
            &plan.builds[0].profile.os,
            &[],
        )
        .unwrap();
        let payload = PayloadRecord {
            cmake_inputs: Some(qualified::cmake_boundary::CmakeBoundary { inputs, selection }),
            build_id: plan.builds[0].id.clone(),
            files: files.clone(),
            observations: vec![
                compatibility::inspect_bytes(&bytes, "linux", Architecture::X86_64).unwrap(),
            ],
            environment: match &plan.builds[0].profile.environment {
                Environment::LinuxContainer { image, .. } => observed(image),
                _ => unreachable!(),
            },
            witness: Some(witness),
            windows_runtime: None,
        };
        let package = &plan.packages[0];
        let artifact = built.join("packages/0").join(&package.filename);
        delivery::native::package_archive(package, &built.join("payloads/0"), &files, &artifact)
            .unwrap();
        let package = PackageRecord {
            package_id: package.id.clone(),
            filename: package.filename.clone(),
            sha256: source::file_digest(&artifact).unwrap(),
            size: fs::metadata(&artifact).unwrap().len(),
            payload_id: plan.builds[0].id.clone(),
        };
        let mut validations = BTreeMap::new();
        for validation in &plan.validations {
            let directory = built.join("validations").join(&validation.id);
            let logs = directory.join("logs");
            fs::create_dir_all(&logs).unwrap();
            fs::write(
                logs.join("version-0.stdout"),
                "offline fixture; no command executed\nbird 1.2.3+offline\n",
            )
            .unwrap();
            fs::write(logs.join("version-0.stderr"), "").unwrap();
            io::write_json_atomic(
                &logs.join("commands.json"),
                &json!([{
                    "label": "version-0",
                    "command": ["/inputs/program/bird", "--version"],
                    "exit_code": 0,
                    "timed_out": false,
                    "elapsed_ms": 0,
                    "spawn_error": null
                }]),
            )
            .unwrap();
            let runtime = &plan.runtimes[&validation.environment];
            let environment_id =
                qualified::plan::content_id(b"relship/runtime-environment/v1\0", runtime).unwrap();
            let evidence = directory.join("evidence.json");
            io::write_json_atomic(
                &evidence,
                &json!({
                    "spec": validation,
                    "package_sha256": package.sha256,
                    "environment_id": environment_id,
                    "observed_environment": observed(&runtime.image),
                    "logs": io::inventory(&logs).unwrap(),
                    "checks": 1
                }),
            )
            .unwrap();
            validations.insert(
                validation.id.clone(),
                ValidationRecord {
                    id: validation.id.clone(),
                    package_sha256: package.sha256.clone(),
                    environment_id,
                    command_log: format!("validations/{}/evidence.json", validation.id),
                    evidence_sha256: source::file_digest(&evidence).unwrap(),
                },
            );
        }
        let receipt = Receipt {
            schema: qualified::model::SCHEMA,
            plan_id: plan.id.clone(),
            source_commit: plan.source.commit.clone(),
            selected: vec![0],
            payloads: BTreeMap::from([(0, payload)]),
            packages: BTreeMap::from([(0, package)]),
            validations,
            failures: vec![],
            complete: true,
            publication_ready: false,
        };
        io::write_json_atomic(&built.join("plan.json"), &plan).unwrap();
        io::write_json_atomic(&built.join("receipt.json"), &receipt).unwrap();
        assert_eq!(qualified::run::verify(&built, true).unwrap(), receipt);
        let transport = root.join("transport");
        qualified::run::export(&built, &transport).unwrap();
        let (_, mut control, _) = fixture();
        for (index, role) in [Role::Candidate, Role::Rebuild].into_iter().enumerate() {
            control.jobs[index].name = job_name(role, "native");
            control.artifacts[index].name = artifact_name(role, "native", 123, 2);
        }
        let input = zip(
            "plan.json",
            &fs::read(transport.join("plan.json")).unwrap(),
            None,
        );
        control.archives.insert(101, input);
        for artifact_id in [20, 21] {
            control
                .archives
                .insert(artifact_id, zip_directory(&transport));
        }
        for artifact in &mut control.artifacts {
            let archive = &control.archives[&artifact.id];
            artifact.size_in_bytes = archive.len() as u64;
            artifact.digest = Some(format!("sha256:{}", source::digest(archive)));
        }
        let key = root.join("signing-key.json");
        let public_key = crypto::keygen(&key, &root.join("public-key.json")).unwrap();
        Self {
            temp,
            cfg,
            plan,
            transport,
            control,
            output: root.join("collection"),
            results: root.join("downloaded"),
            key,
            public_key,
        }
    }
    fn execute(&mut self) -> Result<Sealed> {
        execute_with_api(
            &mut self.control,
            &self.cfg,
            &self.plan,
            "owner/project",
            &self.plan.source.commit,
            123,
            2,
            &self.results,
            &self.output,
            &self.key,
        )
    }
    fn resign_records(&self, record: &mut Sealed) {
        record.evidence_inventory = io::inventory(&self.output.join("records"))
            .unwrap()
            .into_iter()
            .map(|(name, file)| (format!("records/{name}"), file))
            .collect();
        sign_again(record, &crypto::load_key(&self.key).unwrap());
        io::write_json_atomic(&self.output.join("collection.json"), record).unwrap();
        verify(record, &self.public_key).unwrap();
    }
}

#[test]
fn complete_collection_verifies_from_retained_records_and_flat_artifacts_alone() {
    let mut fixture = CompleteCollection::new();
    for name in ["offline-records", "mock-source", "mock-build"] {
        fs::remove_dir_all(fixture.temp.path().join(name)).unwrap();
    }
    let sealed = fixture.execute().unwrap();
    assert!(
        sealed.candidate_matches["native"]
            .values()
            .all(|same| *same)
    );
    assert!(
        sealed
            .evidence_inventory
            .contains_key("records/native/evidence/cmake-0/target+bird.json")
    );
    fs::remove_dir_all(&fixture.results).unwrap();
    fs::remove_dir_all(&fixture.transport).unwrap();
    assert_eq!(
        verify_collection(&fixture.output, &fixture.public_key).unwrap(),
        sealed
    );
    assert!(!fixture.output.join("payloads").exists());
    assert!(!fixture.output.join("records/native/packages").exists());
    assert!(!fixture.output.join("records/native/payloads").exists());
    assert_eq!(
        io::inventory(&fixture.output.join("artifacts"))
            .unwrap()
            .len(),
        1
    );
    assert!(fixture.output.join("records/native/receipt.json").is_file());
    fs::write(
        fixture
            .output
            .join("artifacts")
            .join(&fixture.plan.packages[0].filename),
        b"tampered",
    )
    .unwrap();
    assert!(
        verify_collection(&fixture.output, &fixture.public_key)
            .unwrap_err()
            .to_string()
            .contains("inventory")
    );
}

#[test]
fn valid_signatures_and_refreshed_inventories_cannot_hide_incomplete_or_failed_validation() {
    for incomplete in [true, false] {
        let mut fixture = CompleteCollection::new();
        let mut sealed = fixture.execute().unwrap();
        let root = fixture.output.join("records/native");
        let mut receipt: Receipt = io::read_json(&root.join("receipt.json")).unwrap();
        let expected_error = if incomplete {
            receipt.validations.clear();
            "missing required validation"
        } else {
            let record = receipt.validations.values_mut().next().unwrap();
            let evidence = root.join(&record.command_log);
            let logs = evidence.parent().unwrap().join("logs");
            let mut commands: Value = io::read_json(&logs.join("commands.json")).unwrap();
            commands[0]["exit_code"] = json!(1);
            io::write_json_atomic(&logs.join("commands.json"), &commands).unwrap();
            let mut value: Value = io::read_json(&evidence).unwrap();
            value["logs"] = serde_json::to_value(io::inventory(&logs).unwrap()).unwrap();
            io::write_json_atomic(&evidence, &value).unwrap();
            record.evidence_sha256 = source::file_digest(&evidence).unwrap();
            "validation contains a failed"
        };
        io::write_json_atomic(&root.join("receipt.json"), &receipt).unwrap();
        fixture.resign_records(&mut sealed);
        let error = verify_collection(&fixture.output, &fixture.public_key).unwrap_err();
        assert!(error.to_string().contains(expected_error), "{error:#}");
    }
}

#[test]
fn resealing_changed_cmake_reply_hashes_cannot_hide_broken_artifact_selection() {
    let mut fixture = CompleteCollection::new();
    let mut sealed = fixture.execute().unwrap();
    let root = fixture.output.join("records/native");
    let evidence = root.join("evidence/cmake-0");
    let reply = evidence.join("target+bird.json");
    let mut value: Value = io::read_json(&reply).unwrap();
    value["nameOnDisk"] = json!("another-program");
    io::write_json_atomic(&reply, &value).unwrap();
    let mut receipt: Receipt = io::read_json(&root.join("receipt.json")).unwrap();
    let witness = receipt
        .payloads
        .get_mut(&0)
        .unwrap()
        .witness
        .as_mut()
        .unwrap();
    witness.reply_files.insert(
        "target+bird.json".into(),
        source::file_digest(&reply).unwrap(),
    );
    io::write_json_atomic(&evidence.join("witness.json"), witness).unwrap();
    io::write_json_atomic(&root.join("receipt.json"), &receipt).unwrap();
    fixture.resign_records(&mut sealed);
    let error = verify_collection(&fixture.output, &fixture.public_key).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("CMake preserved executable artifact missing or ambiguous"),
        "{error:#}"
    );
}

#[test]
fn incomplete_transport_graph_fails_before_the_signing_key_is_opened() {
    let mut fixture = CompleteCollection::new();
    let mut receipt: Receipt = io::read_json(&fixture.transport.join("receipt.json")).unwrap();
    receipt.validations.clear();
    io::write_json_atomic(&fixture.transport.join("receipt.json"), &receipt).unwrap();
    let bytes = zip_directory(&fixture.transport);
    fixture.control.archives.insert(21, bytes.clone());
    let artifact = fixture
        .control
        .artifacts
        .iter_mut()
        .find(|a| a.id == 21)
        .unwrap();
    artifact.size_in_bytes = bytes.len() as u64;
    artifact.digest = Some(format!("sha256:{}", source::digest(&bytes)));
    fs::remove_file(&fixture.key).unwrap();
    let error = fixture.execute().unwrap_err();
    assert!(
        error.to_string().contains("missing required validation"),
        "{error:#}"
    );
    assert!(!fixture.output.exists());
}
