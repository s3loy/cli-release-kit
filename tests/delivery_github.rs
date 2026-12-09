#![cfg(unix)]

mod common;

use anyhow::{Result, bail, ensure};
use ed25519_dalek::SigningKey;
use relship::{
    cohort::{
        crypto,
        model::{FileEntry, Policy, TrustedKey},
    },
    delivery::{self, model::Format, run::RunOptions},
    github::{
        self,
        model::{Api, Asset, Plan, Release, RemoteAsset, Repository},
    },
    model::{Asset as ProductAsset, Hook},
    source,
    v2::model::Builder,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Fixture {
    consumer: common::Fixture,
    collection: PathBuf,
    policy: Policy,
    plan: delivery::model::Plan,
    counter: PathBuf,
}

impl Fixture {
    fn signed() -> &'static Self {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let consumer = common::Fixture::new();
            let target = relship::v2::builder::native_target_at(&consumer.root, "rust").unwrap();
            let counter = consumer.output("build-counter");
            let config = delivery::model::Config {
                schema: 3,
                timeout_seconds: 120,
                targets: vec![target.clone()],
                products: vec![delivery::model::Product {
                    id: "sparrow".into(),
                    directory: ".".into(),
                    binaries: vec!["sparrow".into()],
                    build: Builder::Rust {
                        package: "sparrow".into(),
                        manifest: "Cargo.toml".into(),
                        features: vec![],
                        default_features: true,
                    },
                    targets: vec![target.key()],
                    assets: vec![ProductAsset {
                        source: "README.md".into(),
                        path: "README.md".into(),
                    }],
                    prepare: vec![Hook {
                        command: vec![
                            "sh".into(),
                            "-c".into(),
                            "echo built >> \"$FIXTURE_BUILD_COUNT\"".into(),
                        ],
                        env: BTreeMap::from([(
                            "FIXTURE_BUILD_COUNT".into(),
                            counter.to_str().unwrap().into(),
                        )]),
                    }],
                    checks: vec![],
                    version_args: vec!["--version".into()],
                    version_binaries: None,
                    packaging: delivery::model::ProductPackaging::default(),
                }],
                packaging: delivery::model::PackagingDefaults {
                    formats: BTreeMap::from([(
                        target.os.clone(),
                        vec![Format::TarGz, Format::Zip],
                    )]),
                },
            };
            fs::write(
                consumer.root.join("release.toml"),
                toml::to_string_pretty(&config).unwrap(),
            )
            .unwrap();
            consumer.commit();
            let plan = delivery::plan::create(&consumer.root).unwrap();
            assert_eq!(plan.schema, 4);
            assert_eq!(plan.config.schema, 3);
            assert_eq!(plan.builds.len(), 1);
            assert_eq!(plan.packages.len(), 2);
            assert_eq!(
                plan.packages.iter().map(|p| p.format).collect::<Vec<_>>(),
                [Format::TarGz, Format::Zip]
            );

            let unsigned = delivery::run::assignment(&plan, &RunOptions::default()).unwrap();
            let worker = consumer.output("worker");
            let receipt = delivery::run::execute(
                &consumer.root,
                &plan,
                &unsigned,
                &worker,
                false,
                &[],
                None,
                None,
            )
            .unwrap();
            assert_eq!(receipt.status, "complete");
            assert_eq!(receipt.payloads.len(), 1);
            assert_eq!(receipt.packages.len(), 2);
            assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 1);
            let result = consumer.output("worker-result");
            delivery::bundle::export_run(&consumer.root, &worker, &result).unwrap();
            let candidate = consumer.output("candidate");
            delivery::bundle::import_candidate(&consumer.root, &plan, &result, &candidate).unwrap();
            let reference =
                delivery::bundle::candidate_ref(&consumer.root, &plan, &candidate).unwrap();
            assert_eq!(reference.digests.len(), 2);

            let signer = SigningKey::from_bytes(&[23; 32]);
            let policy = Policy {
                schema: 1,
                trusted_keys: vec![TrustedKey {
                    public_key: crypto::public_key(&signer),
                    products: vec!["sparrow".into()],
                    targets: vec![target.key()],
                    source_commit: Some(plan.source.commit.clone()),
                    engine_source_id: Some(plan.engine_source_id.clone()),
                }],
            };
            let trusted = delivery::run::assignment(
                &plan,
                &RunOptions {
                    trusted_key: Some(crypto::public_key(&signer)),
                    candidate: Some(reference),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_ne!(trusted.id, unsigned.id);
            let rebuild = consumer.output("fresh-rebuild");
            let receipt = delivery::run::execute(
                &consumer.root,
                &plan,
                &trusted,
                &rebuild,
                false,
                &[],
                Some(&signer),
                None,
            )
            .unwrap();
            assert_eq!(receipt.status, "complete");
            assert_eq!(receipt.payloads.len(), 1);
            assert_eq!(receipt.packages.len(), 2);
            assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 2);
            let payload = delivery::run::read_payload(&plan, &trusted, &rebuild, 0).unwrap();
            assert!(payload.proof.is_some());
            for index in 0..2 {
                let record = delivery::run::read_package(&plan, &trusted, &rebuild, index).unwrap();
                assert_eq!(record.payload_id, payload.id);
                assert!(record.proof.is_some());
                assert_eq!(record.candidate_match, Some(true));
            }
            let result = consumer.output("signed-result");
            delivery::bundle::export_run(&consumer.root, &rebuild, &result).unwrap();
            let collection = consumer.output("collection");
            let merged =
                delivery::bundle::merge(&consumer.root, &plan, &[result], &policy, &collection)
                    .unwrap();
            assert_eq!(merged.schema, 4);
            assert_eq!(merged.selections.len(), 2);
            assert!(!merged.publication_ready);
            assert_eq!(
                delivery::bundle::verify_collection(&consumer.root, &collection, &policy).unwrap(),
                merged
            );
            Self {
                consumer,
                collection,
                policy,
                plan,
                counter,
            }
        })
    }

    fn api(&self) -> FakeApi {
        FakeApi {
            commit: self.plan.source.commit.clone(),
            ..Default::default()
        }
    }

    fn draft(&self, collection: &Path, api: &mut FakeApi) -> Result<Plan> {
        github::plan::create(
            &self.consumer.root,
            collection,
            &self.policy,
            github::plan::Options {
                repository: "example/sparrow".into(),
                tag: "v0.4.2".into(),
                create_tag_if_missing: false,
                title: "Sparrow 0.4.2".into(),
                notes: "Verified tar.gz and zip packages".into(),
                prerelease: false,
            },
            api,
        )
    }
}

#[derive(Default)]
struct FakeApi {
    commit: String,
    releases: Vec<Release>,
    assets: Vec<RemoteAsset>,
    bytes: BTreeMap<u64, Vec<u8>>,
    uploaded_paths: Vec<PathBuf>,
    reads: Vec<&'static str>,
    writes: Vec<&'static str>,
    downloads: Vec<u64>,
}

impl Api for FakeApi {
    fn repository(&mut self, repo: &str) -> Result<Repository> {
        self.reads.push("repository");
        Ok(Repository {
            id: 42,
            full_name: repo.into(),
        })
    }

    fn commit_exists(&mut self, _: &str, commit: &str) -> Result<()> {
        self.reads.push("commit_exists");
        ensure!(commit == self.commit, "unknown fixture commit");
        Ok(())
    }

    fn tag(&mut self, _: &str, _: &str) -> Result<Option<String>> {
        self.reads.push("tag");
        Ok(Some(self.commit.clone()))
    }

    fn create_tag(&mut self, _: &str, _: &str, _: &str) -> Result<()> {
        self.writes.push("create_tag");
        bail!("fixture tag already exists")
    }

    fn releases(&mut self, _: &str) -> Result<Vec<Release>> {
        self.reads.push("releases");
        Ok(self.releases.clone())
    }

    fn release(&mut self, _: &str, id: u64) -> Result<Release> {
        self.reads.push("release");
        self.releases
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown fixture release"))
    }

    fn create_draft(&mut self, plan: &Plan, body: &str) -> Result<Release> {
        self.writes.push("create_draft");
        ensure!(self.releases.is_empty(), "duplicate fixture draft");
        let release = Release {
            id: 1,
            tag_name: plan.tag.clone(),
            draft: true,
            prerelease: plan.prerelease,
            name: Some(plan.title.clone()),
            body: Some(body.into()),
        };
        self.releases.push(release.clone());
        Ok(release)
    }

    fn assets(&mut self, _: &str, _: u64) -> Result<Vec<RemoteAsset>> {
        self.reads.push("assets");
        Ok(self.assets.clone())
    }

    fn upload(&mut self, _: &str, _: u64, asset: &Asset, path: &Path) -> Result<RemoteAsset> {
        self.writes.push("upload");
        ensure!(
            !self.assets.iter().any(|remote| remote.name == asset.name),
            "duplicate fixture upload"
        );
        let bytes = fs::read(path)?;
        ensure!(
            bytes.len() as u64 == asset.size && source::digest(&bytes) == asset.sha256,
            "upload differs from approved asset bytes"
        );
        let remote = RemoteAsset {
            id: self.assets.len() as u64 + 100,
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: bytes.len() as u64,
            // Omit server digests so publisher verification hashes stored bytes.
            digest: None,
        };
        self.bytes.insert(remote.id, bytes);
        self.uploaded_paths.push(path.into());
        self.assets.push(remote.clone());
        Ok(remote)
    }

    fn download_digest(&mut self, _: &str, id: u64, expected_size: u64) -> Result<FileEntry> {
        self.reads.push("download_digest");
        self.downloads.push(id);
        let bytes = self.bytes.get(&id).unwrap();
        ensure!(bytes.len() as u64 == expected_size, "download size differs");
        Ok(FileEntry {
            size: bytes.len() as u64,
            sha256: source::digest(bytes),
        })
    }
}

#[test]
fn signed_multiarchive_collection_stages_and_verifies_all_three_draft_assets() {
    let f = Fixture::signed();
    let mut api = f.api();
    let draft = f.draft(&f.collection, &mut api).unwrap();
    let mut names = f
        .plan
        .packages
        .iter()
        .map(|p| p.filename.clone())
        .collect::<Vec<_>>();
    names.push("SHA256SUMS".into());
    names.sort();
    assert_eq!(
        draft
            .assets
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>(),
        names
    );
    assert!(api.writes.is_empty());
    let temporary = tempfile::tempdir().unwrap();
    let output = temporary.path().canonicalize().unwrap().join("draft");
    let receipt = github::run::stage(
        &f.consumer.root,
        &f.collection,
        &f.policy,
        &draft,
        &output,
        &mut api,
    )
    .unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(receipt.confirmed_assets.len(), 3);
    assert_eq!(api.writes, ["create_draft", "upload", "upload", "upload"]);
    assert_eq!(api.releases.len(), 1);
    assert!(api.releases[0].draft);
    assert_eq!(api.assets.len(), 3);
    assert!(
        api.uploaded_paths
            .iter()
            .all(|p| p.parent() == Some(output.join("snapshot").as_path()))
    );
    for asset in &draft.assets {
        let remote = api.assets.iter().find(|a| a.name == asset.name).unwrap();
        let bytes = &api.bytes[&remote.id];
        assert_eq!(source::digest(bytes), asset.sha256);
        assert_eq!(bytes.len() as u64, asset.size);
        assert_eq!(
            bytes,
            &fs::read(f.collection.join("verified").join(&asset.name)).unwrap()
        );
    }
    let checksums = fs::read_to_string(f.collection.join("verified/SHA256SUMS")).unwrap();
    let expected = draft
        .assets
        .iter()
        .filter(|a| a.name != "SHA256SUMS")
        .map(|a| format!("{}  {}\n", a.sha256, a.name))
        .collect::<String>();
    assert_eq!(checksums, expected);
    let writes = api.writes.clone();
    let downloads = api.downloads.len();
    let verified = github::run::verify(
        &f.consumer.root,
        &f.collection,
        &f.policy,
        &output,
        &mut api,
    )
    .unwrap();
    assert_eq!(verified.status, "draft_complete");
    assert_eq!(verified.confirmed_assets, receipt.confirmed_assets);
    assert_eq!(api.writes, writes);
    assert_eq!(
        api.downloads[downloads..]
            .iter()
            .copied()
            .collect::<BTreeSet<_>>(),
        api.assets.iter().map(|a| a.id).collect()
    );
    assert_eq!(fs::read_to_string(&f.counter).unwrap().lines().count(), 2);
}

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn missing_or_corrupt_second_package_cannot_create_a_draft_from_a_stale_plan() {
    let f = Fixture::signed();
    let draft = f.draft(&f.collection, &mut f.api()).unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let zip = &f
        .plan
        .packages
        .iter()
        .find(|p| p.format == Format::Zip)
        .unwrap()
        .filename;
    for failure in ["missing", "corrupt"] {
        let collection = base.join(failure);
        copy_tree(&f.collection, &collection);
        let package = collection.join("verified").join(zip);
        match failure {
            "missing" => fs::remove_file(&package).unwrap(),
            "corrupt" => {
                let mut bytes = fs::read(&package).unwrap();
                bytes[0] ^= 1;
                fs::write(&package, bytes).unwrap();
            }
            _ => unreachable!(),
        }
        let mut api = f.api();
        assert!(f.draft(&collection, &mut api).is_err(), "{failure}");
        let output = base.join(format!("{failure}-draft"));
        assert!(
            github::run::stage(
                &f.consumer.root,
                &collection,
                &f.policy,
                &draft,
                &output,
                &mut api,
            )
            .is_err(),
            "{failure}"
        );
        assert!(api.reads.is_empty(), "{failure}: {:?}", api.reads);
        assert!(api.writes.is_empty(), "{failure}: {:?}", api.writes);
        assert!(api.releases.is_empty(), "{failure}");
        assert!(!output.exists(), "{failure}");
    }
    assert_eq!(fs::read_to_string(&f.counter).unwrap().lines().count(), 2);
}
