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

use anyhow::{Result, bail, ensure};
use ed25519_dalek::SigningKey;
use relship::{
    cohort::model::{FileEntry, TrustedKey},
    github::{
        self,
        model::{Api, Asset, Plan as DraftPlan, Release, RemoteAsset, Repository},
    },
    source,
};

fn signed_fixture() -> (Fixture, v5::model::Plan, v5::proof::Policy, PathBuf) {
    let f = Fixture::new();
    let signer = SigningKey::from_bytes(&[93; 32]);
    let policy = v5::proof::Policy {
        schema: 5,
        trusted_keys: vec![TrustedKey {
            public_key: cohort::crypto::public_key(&signer),
            products: vec!["bird".into()],
            targets: vec![],
            source_commit: None,
            engine_source_id: None,
        }],
        allowed_runtime_constraints: vec![RuntimeConstraint::default()],
    };
    fs::write(
        f.root.join("release-trust.toml"),
        toml::to_string_pretty(&policy).unwrap(),
    )
    .unwrap();
    f.commit();
    let plan = v5::plan::create(&f.root).unwrap();
    let assignment = v5::run::assignment(
        &plan,
        &v5::run::RunOptions {
            trusted_key: Some(cohort::crypto::public_key(&signer)),
            ..Default::default()
        },
    )
    .unwrap();
    let attempt = f.path("signed");
    v5::run::execute(
        &f.root,
        &plan,
        &assignment,
        &attempt,
        false,
        &[],
        Some(&signer),
        None,
        &v5::runtime::RuntimeTools::default(),
    )
    .unwrap();
    let bundle = f.path("bundle");
    v5::bundle::export_run(&f.root, &attempt, &bundle).unwrap();
    let collection = f.path("collection");
    v5::bundle::merge(&f.root, &plan, &[bundle], &policy, &collection).unwrap();
    (f, plan, policy, collection)
}
#[derive(Default)]
struct FakeApi {
    commit: String,
    releases: Vec<Release>,
    assets: Vec<RemoteAsset>,
    bytes: BTreeMap<u64, Vec<u8>>,
    reads: Vec<&'static str>,
    writes: Vec<&'static str>,
    lose_create_response: bool,
    hide_releases: bool,
}
impl Api for FakeApi {
    fn repository(&mut self, name: &str) -> Result<Repository> {
        self.reads.push("repository");
        Ok(Repository {
            id: 42,
            full_name: name.into(),
        })
    }
    fn commit_exists(&mut self, _: &str, commit: &str) -> Result<()> {
        self.reads.push("commit");
        ensure!(commit == self.commit, "unknown commit");
        Ok(())
    }
    fn tag(&mut self, _: &str, _: &str) -> Result<Option<String>> {
        self.reads.push("tag");
        Ok(Some(self.commit.clone()))
    }
    fn create_tag(&mut self, _: &str, _: &str, _: &str) -> Result<()> {
        bail!("tag already exists")
    }
    fn releases(&mut self, _: &str) -> Result<Vec<Release>> {
        self.reads.push("releases");
        Ok(if self.hide_releases {
            vec![]
        } else {
            self.releases.clone()
        })
    }
    fn release(&mut self, _: &str, id: u64) -> Result<Release> {
        self.reads.push("release");
        self.releases
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing release"))
    }
    fn create_draft(&mut self, plan: &DraftPlan, body: &str) -> Result<Release> {
        self.writes.push("create_draft");
        ensure!(self.releases.is_empty(), "duplicate draft");
        let release = Release {
            id: 7,
            tag_name: plan.tag.clone(),
            draft: true,
            prerelease: plan.prerelease,
            name: Some(plan.title.clone()),
            body: Some(body.into()),
        };
        self.releases.push(release.clone());
        if self.lose_create_response {
            self.hide_releases = true;
            bail!("mock response loss");
        }
        Ok(release)
    }
    fn assets(&mut self, _: &str, _: u64) -> Result<Vec<RemoteAsset>> {
        self.reads.push("assets");
        Ok(self.assets.clone())
    }
    fn upload(
        &mut self,
        _: &str,
        _: u64,
        asset: &Asset,
        path: &std::path::Path,
    ) -> Result<RemoteAsset> {
        self.writes.push("upload");
        ensure!(
            !self.assets.iter().any(|a| a.name == asset.name),
            "duplicate upload"
        );
        let bytes = fs::read(path)?;
        ensure!(
            source::digest(&bytes) == asset.sha256 && bytes.len() as u64 == asset.size,
            "wrong upload bytes"
        );
        let remote = RemoteAsset {
            id: self.assets.len() as u64 + 100,
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: asset.size,
            digest: None,
        };
        self.bytes.insert(remote.id, bytes);
        self.assets.push(remote.clone());
        Ok(remote)
    }
    fn download_digest(&mut self, _: &str, id: u64, size: u64) -> Result<FileEntry> {
        self.reads.push("download");
        let bytes = &self.bytes[&id];
        ensure!(bytes.len() as u64 == size, "wrong downloaded size");
        Ok(FileEntry {
            size,
            sha256: source::digest(bytes),
        })
    }
}
fn draft(
    f: &Fixture,
    collection: &std::path::Path,
    policy: &v5::proof::Policy,
    api: &mut FakeApi,
) -> Result<DraftPlan> {
    github::plan::create_v5(
        &f.root,
        collection,
        policy,
        github::plan::Options {
            repository: "example/releases".into(),
            tag: "v1.2.3".into(),
            create_tag_if_missing: false,
            title: "Bird 1.2.3".into(),
            notes: "Verified packages".into(),
            prerelease: false,
        },
        api,
    )
}
#[test]
fn verified_v5_draft_recovers_response_loss_through_stopped_state_packet() {
    let (f, plan, policy, collection) = signed_fixture();
    let mut api = FakeApi {
        commit: plan.source.commit.clone(),
        lose_create_response: true,
        ..Default::default()
    };
    let draft = draft(&f, &collection, &policy, &mut api).unwrap();
    assert_eq!(draft.policy_id, v5::proof::policy_id(&policy).unwrap());
    assert_eq!(draft.assets.len(), 3);
    let attempt = f.path("publisher");
    assert!(
        github::run::stage_v5(&f.root, &collection, &policy, &draft, &attempt, &mut api).is_err()
    );
    let receipt = github::run::status(&attempt).unwrap();
    assert_eq!(receipt.pending.unwrap().operation, "create_draft");
    assert_eq!(api.writes, ["create_draft"]);
    let packet = f.path("state.tar");
    ci::state::pack(&f.root, &f.ci, &collection, &attempt, "123", "2", &packet).unwrap();
    let restored = f.path("restored");
    assert!(ci::state::restore(&f.root, &f.ci, &packet, "123", "2", false, &restored).is_err());
    ci::state::restore(&f.root, &f.ci, &packet, "123", "2", true, &restored).unwrap();
    v5::bundle::verify_collection(&f.root, &restored.join("collection"), &policy).unwrap();
    let record: v5::bundle::Collection =
        cohort::io::read_json(&collection.join("collection.json")).unwrap();
    for id in &record.bundles {
        let relative = format!("results/{id}/payloads/0/files/bird");
        assert_eq!(
            fs::metadata(restored.join("collection").join(&relative))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        let runtime = format!("results/{id}/payloads/0/runtime/u0-version-0.json");
        assert_eq!(
            fs::read(collection.join(&runtime)).unwrap(),
            fs::read(restored.join("collection").join(&runtime)).unwrap()
        );
    }
    api.hide_releases = false;
    api.lose_create_response = false;
    let receipt = github::run::resume_v5(
        &f.root,
        &restored.join("collection"),
        &policy,
        &restored.join("attempt"),
        &mut api,
        false,
    )
    .unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(
        api.writes.iter().filter(|v| **v == "create_draft").count(),
        1
    );
    assert_eq!(api.assets.len(), 3);
    let writes = api.writes.clone();
    github::run::verify_v5(
        &f.root,
        &restored.join("collection"),
        &policy,
        &restored.join("attempt"),
        &mut api,
    )
    .unwrap();
    assert_eq!(api.writes, writes);
    assert_eq!(
        fs::read_to_string(f.path("build-count"))
            .unwrap()
            .lines()
            .count(),
        1,
        "publisher recovery must not rebuild the original collection"
    );
    let legacy = cohort::model::Policy {
        schema: 1,
        trusted_keys: policy.trusted_keys.clone(),
    };
    assert!(github::plan::validate(&f.root, &collection, &legacy, &draft, true).is_err());
}
#[test]
fn missing_and_tampered_v5_assets_are_rejected_before_any_api_call() {
    let (f, plan, policy, collection) = signed_fixture();
    let mut api = FakeApi {
        commit: plan.source.commit.clone(),
        ..Default::default()
    };
    let name = &plan.packages[0].filename;
    let path = collection.join("verified").join(name);
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(draft(&f, &collection, &policy, &mut api).is_err());
    assert!(api.reads.is_empty() && api.writes.is_empty());
    fs::write(&path, b"tampered").unwrap();
    assert!(draft(&f, &collection, &policy, &mut api).is_err());
    assert!(api.reads.is_empty() && api.writes.is_empty());
    fs::write(&path, &bytes).unwrap();
    let approved = draft(&f, &collection, &policy, &mut api).unwrap();
    api.reads.clear();
    fs::write(&path, b"tampered again").unwrap();
    assert!(
        github::run::stage_v5(
            &f.root,
            &collection,
            &policy,
            &approved,
            &f.path("rejected"),
            &mut api
        )
        .is_err()
    );
    assert!(api.reads.is_empty() && api.writes.is_empty());
    assert!(!f.path("rejected").exists());
}
