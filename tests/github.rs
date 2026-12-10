#![cfg(unix)]

use anyhow::{Result, bail, ensure};
use relship::{
    cohort::{
        self,
        model::{FileEntry, Policy},
    },
    github::{
        model::{Api, Asset, Plan, Receipt, Release, RemoteAsset, Repository},
        plan, run,
    },
    model::Asset as ProductAsset,
    source,
    v2::model::{Builder, Config, Product, Target},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> std::process::Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn read<T: DeserializeOwned>(path: impl AsRef<Path>) -> T {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    collection: PathBuf,
    policy: Policy,
    commit: String,
}

impl Fixture {
    fn signed() -> &'static Self {
        static FIXTURE: OnceLock<Fixture> = OnceLock::new();
        FIXTURE.get_or_init(|| {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap().join("consumer");
            fs::create_dir_all(root.join("go/cmd/gobird")).unwrap();
            fs::write(
                root.join("README.md"),
                "Signed GitHub draft acceptance fixture\n",
            )
            .unwrap();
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
            let target = Target {
                os: std::env::consts::OS.into(),
                arch: std::env::consts::ARCH.into(),
                abi: None,
            };
            let config = Config {
                schema: 2,
                timeout_seconds: 120,
                targets: vec![target.clone()],
                products: vec![Product {
                    id: "go-cli".into(),
                    directory: "go".into(),
                    binaries: vec!["gobird".into()],
                    build: Builder::Go {
                        version: "0.8.1".into(),
                        packages: vec!["./cmd/gobird".into()],
                        ldflags: vec![],
                    },
                    targets: vec![target.key()],
                    assets: vec![ProductAsset {
                        source: "README.md".into(),
                        path: "README.md".into(),
                    }],
                    prepare: vec![],
                    checks: vec![],
                    version_args: vec!["--version".into()],
                    version_binaries: None,
                }],
            };
            fs::write(
                root.join("release.toml"),
                toml::to_string_pretty(&config).unwrap(),
            )
            .unwrap();
            checked(Command::new("git").args(["init", "-q"]).current_dir(&root));
            checked(
                Command::new("git")
                    .args(["add", "--all"])
                    .current_dir(&root),
            );
            // These overrides apply only to this disposable consumer repository.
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
            let command = |action: &str| {
                let mut command = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
                command
                    .arg("--project")
                    .arg(&root)
                    .arg(action)
                    .env("CARGO_NET_OFFLINE", "true")
                    .env("GOPROXY", "off")
                    .env("GOSUMDB", "off")
                    .env("GOTOOLCHAIN", "local");
                command
            };
            let parent = root.parent().unwrap();
            let source_plan = parent.join("cohort-plan.json");
            checked(
                command("plan")
                    .args(["--protocol", "3", "--output"])
                    .arg(&source_plan),
            );
            let cohort_plan: cohort::model::Plan = read(&source_plan);
            let key = parent.join("trust.key");
            let public = parent.join("trust.pub.json");
            checked(
                command("keygen")
                    .arg("--private-key")
                    .arg(&key)
                    .arg("--public-key")
                    .arg(&public),
            );
            let public: serde_json::Value = read(public);
            let policy_path = parent.join("policy.toml");
            fs::write(
                &policy_path,
                format!(
                    "schema = 1\n\n[[trusted-keys]]\npublic-key = '{}'\nproducts = ['go-cli']\n",
                    public["public_key"].as_str().unwrap()
                ),
            )
            .unwrap();
            let rebuilt = parent.join("rebuild");
            checked(
                command("rebuild")
                    .arg("--plan")
                    .arg(&source_plan)
                    .arg("--key")
                    .arg(&key)
                    .arg("--output")
                    .arg(&rebuilt),
            );
            fs::remove_file(key).unwrap();
            let collection = parent.join("collection");
            checked(
                command("merge")
                    .arg("--plan")
                    .arg(&source_plan)
                    .arg("--policy")
                    .arg(policy_path)
                    .arg("--result")
                    .arg(rebuilt.join("result"))
                    .arg("--output")
                    .arg(&collection),
            );
            let policy = read(collection.join("policy.json"));
            cohort::bundle::verify_collection(&root, &collection, &policy).unwrap();
            Fixture {
                _temp: temp,
                root,
                collection,
                policy,
                commit: cohort_plan.source.commit,
            }
        })
    }

    fn api(&self) -> Fake {
        Fake {
            tag: Some(self.commit.clone()),
            ..Fake::default()
        }
    }

    fn plan(&self, api: &mut Fake, create_tag: bool) -> Result<Plan> {
        plan::create(
            &self.root,
            &self.collection,
            &self.policy,
            plan::Options {
                repository: "example/gobird".into(),
                tag: "v0.8.1".into(),
                create_tag_if_missing: create_tag,
                title: "Gobird 0.8.1".into(),
                notes: "Verified release artifacts.\n".into(),
                prerelease: false,
            },
            api,
        )
    }

    fn stage(&self, plan: &Plan, output: &Path, api: &mut Fake) -> Result<Receipt> {
        run::stage(
            &self.root,
            &self.collection,
            &self.policy,
            plan,
            output,
            api,
        )
    }

    fn resume(&self, output: &Path, api: &mut Fake, retry: bool) -> Result<Receipt> {
        run::resume(
            &self.root,
            &self.collection,
            &self.policy,
            output,
            api,
            retry,
        )
    }
}

#[derive(Clone, Copy, Default)]
enum Loss {
    #[default]
    None,
    BeforeWrite,
    AfterWrite,
}

#[derive(Default)]
struct Fake {
    tag: Option<String>,
    releases: Vec<Release>,
    assets: Vec<RemoteAsset>,
    bytes: BTreeMap<u64, FileEntry>,
    writes: Vec<String>,
    reads: Vec<String>,
    uploaded_paths: Vec<PathBuf>,
    tag_loss: bool,
    draft_loss: Loss,
    upload_loss: bool,
    asset_readback_loss: bool,
    fail_next_asset_read: bool,
    no_digest: bool,
    interrupt_after_upload: Option<(PathBuf, PathBuf)>,
}

#[derive(Serialize, Deserialize)]
struct RemoteState {
    tag: Option<String>,
    releases: Vec<Release>,
    assets: Vec<RemoteAsset>,
    bytes: BTreeMap<u64, FileEntry>,
    writes: Vec<String>,
    uploaded_paths: Vec<PathBuf>,
}

impl Fake {
    fn remote_state(&self) -> RemoteState {
        RemoteState {
            tag: self.tag.clone(),
            releases: self.releases.clone(),
            assets: self.assets.clone(),
            bytes: self.bytes.clone(),
            writes: self.writes.clone(),
            uploaded_paths: self.uploaded_paths.clone(),
        }
    }

    fn restore(state: RemoteState) -> Self {
        Self {
            tag: state.tag,
            releases: state.releases,
            assets: state.assets,
            bytes: state.bytes,
            writes: state.writes,
            uploaded_paths: state.uploaded_paths,
            ..Self::default()
        }
    }

    fn writes(&self, operation: &str) -> usize {
        self.writes
            .iter()
            .filter(|entry| entry.as_str() == operation)
            .count()
    }

    fn foreign(&mut self) {
        self.releases.push(Release {
            id: 99,
            tag_name: "v0.8.1".into(),
            draft: true,
            prerelease: false,
            name: Some("Someone else's draft".into()),
            body: None,
        });
    }
}

impl Api for Fake {
    fn repository(&mut self, repo: &str) -> Result<Repository> {
        self.reads.push("repository".into());
        Ok(Repository {
            id: 42,
            full_name: repo.into(),
        })
    }
    fn commit_exists(&mut self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn tag(&mut self, _: &str, _: &str) -> Result<Option<String>> {
        self.reads.push("tag".into());
        Ok(self.tag.clone())
    }
    fn create_tag(&mut self, _: &str, _: &str, commit: &str) -> Result<()> {
        self.writes.push("create_tag".into());
        ensure!(self.tag.is_none(), "must not replace an existing tag");
        self.tag = Some(commit.into());
        if std::mem::take(&mut self.tag_loss) {
            bail!("lost successful create-tag response");
        }
        Ok(())
    }
    fn releases(&mut self, _: &str) -> Result<Vec<Release>> {
        self.reads.push("releases".into());
        Ok(self.releases.clone())
    }
    fn release(&mut self, _: &str, id: u64) -> Result<Release> {
        self.reads.push("release".into());
        self.releases
            .iter()
            .find(|release| release.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown release {id}"))
    }
    fn create_draft(&mut self, plan: &Plan, body: &str) -> Result<Release> {
        self.writes.push("create_draft".into());
        let loss = std::mem::take(&mut self.draft_loss);
        if matches!(loss, Loss::BeforeWrite) {
            bail!("create-draft result unknown");
        }
        let release = Release {
            id: self.releases.len() as u64 + 1,
            tag_name: plan.tag.clone(),
            draft: true,
            prerelease: plan.prerelease,
            name: Some(plan.title.clone()),
            body: Some(body.into()),
        };
        self.releases.push(release.clone());
        if matches!(loss, Loss::AfterWrite) {
            bail!("lost successful create-draft response");
        }
        Ok(release)
    }
    fn assets(&mut self, _: &str, _: u64) -> Result<Vec<RemoteAsset>> {
        self.reads.push("assets".into());
        if std::mem::take(&mut self.fail_next_asset_read) {
            bail!("asset reconciliation temporarily unavailable");
        }
        Ok(self.assets.clone())
    }
    fn upload(&mut self, _: &str, _: u64, asset: &Asset, path: &Path) -> Result<RemoteAsset> {
        self.writes.push("upload".into());
        ensure!(
            !self.assets.iter().any(|remote| remote.name == asset.name),
            "duplicate upload"
        );
        ensure!(
            path.is_file()
                && fs::metadata(path)?.len() == asset.size
                && source::file_digest(path)? == asset.sha256,
            "uploaded snapshot differs from approved bytes"
        );
        self.uploaded_paths.push(path.to_owned());
        let remote = RemoteAsset {
            id: self.assets.len() as u64 + 100,
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: asset.size,
            digest: (!self.no_digest).then(|| format!("sha256:{}", asset.sha256)),
        };
        self.bytes.insert(
            remote.id,
            FileEntry {
                sha256: asset.sha256.clone(),
                size: asset.size,
            },
        );
        self.assets.push(remote.clone());
        if let Some((state, ready)) = self.interrupt_after_upload.take() {
            // The simulated server has accepted these bytes, but upload has not
            // returned and the client has not confirmed the durable intent.
            fs::write(state, serde_json::to_vec(&self.remote_state())?)?;
            fs::write(ready, b"accepted\n")?;
            loop {
                thread::park();
            }
        }
        if std::mem::take(&mut self.upload_loss) {
            self.fail_next_asset_read = std::mem::take(&mut self.asset_readback_loss);
            bail!("lost successful upload response");
        }
        Ok(remote)
    }
    fn download_digest(&mut self, _: &str, id: u64, expected_size: u64) -> Result<FileEntry> {
        self.reads.push("download_digest".into());
        let bytes = self.bytes.get(&id).unwrap().clone();
        ensure!(bytes.size == expected_size, "download size differs");
        Ok(bytes)
    }
}

fn inventory(directory: &Path) -> BTreeMap<PathBuf, FileEntry> {
    fn visit(base: &Path, path: &Path, entries: &mut BTreeMap<PathBuf, FileEntry>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(base, &path, entries);
            } else {
                assert!(fs::symlink_metadata(&path).unwrap().is_file());
                entries.insert(
                    path.strip_prefix(base).unwrap().to_owned(),
                    FileEntry {
                        sha256: source::file_digest(&path).unwrap(),
                        size: fs::metadata(&path).unwrap().len(),
                    },
                );
            }
        }
    }
    let mut entries = BTreeMap::new();
    visit(directory, directory, &mut entries);
    entries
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
fn planning_requires_explicit_tag_creation_and_execution_revalidates_the_exact_commit() {
    let f = Fixture::signed();
    let mut api = f.api();
    api.tag = None;
    let error = f.plan(&mut api, false).unwrap_err().to_string();
    assert!(error.contains("create-tag-if-missing"), "{error}");
    assert!(api.writes.is_empty());
    let allowed = f.plan(&mut api, true).unwrap();
    assert!(allowed.create_tag_if_missing);
    assert!(api.writes.is_empty(), "planning must be read-only");

    api.tag = Some("0".repeat(40));
    assert!(f.plan(&mut api, true).is_err());
    let scratch = tempfile::tempdir().unwrap();
    assert!(
        f.stage(&allowed, &scratch.path().join("changed-tag"), &mut api)
            .is_err()
    );
    assert!(
        api.writes.is_empty(),
        "a mismatching existing tag must never be moved"
    );
}

#[test]
fn lost_tag_creation_response_continues_from_the_observed_commit_and_preserves_collection() {
    let f = Fixture::signed();
    let before = inventory(&f.collection);
    let mut api = f.api();
    api.tag = None;
    api.tag_loss = true;
    let plan = f.plan(&mut api, true).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let output = scratch.path().join("draft");
    let receipt = f.stage(&plan, &output, &mut api).unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(api.writes("create_tag"), 1);
    assert_eq!(api.writes("create_draft"), 1);
    assert_eq!(api.writes("upload"), plan.assets.len());
    assert!(
        api.uploaded_paths
            .iter()
            .all(|path| !path.starts_with(&f.collection))
    );
    assert_eq!(inventory(&f.collection), before);
    if let Some(destination) = std::env::var_os("KIT_GITHUB_EVIDENCE_DIR") {
        use std::os::unix::fs::DirBuilderExt;

        let destination = PathBuf::from(destination);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&destination)
            .expect("evidence destination must be a fresh directory");
        for name in ["plan.json", "receipt.json"] {
            fs::copy(output.join(name), destination.join(name)).unwrap();
        }
        assert_eq!(run::status(&destination).unwrap().status, "draft_complete");
    }
    let writes = api.writes.clone();
    assert_eq!(
        f.resume(&output, &mut api, false).unwrap().status,
        "draft_complete"
    );
    assert_eq!(
        api.writes, writes,
        "completed assets must be reused without mutations"
    );
}

#[test]
fn draft_creation_recovers_one_match_but_zero_matches_require_an_explicit_retry() {
    let f = Fixture::signed();
    let scratch = tempfile::tempdir().unwrap();
    let mut api = f.api();
    let plan = f.plan(&mut api, false).unwrap();
    api.draft_loss = Loss::AfterWrite;
    let output = scratch.path().join("recover-existing");
    let receipt = f.stage(&plan, &output, &mut api).unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(api.writes("create_draft"), 1);
    assert_eq!(api.releases.len(), 1);

    let mut api = f.api();
    api.draft_loss = Loss::BeforeWrite;
    let output = scratch.path().join("uncertain");
    assert!(f.stage(&plan, &output, &mut api).is_err());
    assert_eq!(api.writes("create_draft"), 1);
    assert!(f.resume(&output, &mut api, false).is_err());
    let uncertain = run::status(&output).unwrap();
    assert_eq!(uncertain.status, "needs-decision");
    assert_eq!(uncertain.pending.unwrap().operation, "create_draft");
    assert_eq!(
        api.writes("create_draft"),
        1,
        "zero observations do not authorize another POST"
    );
    let receipt = f.resume(&output, &mut api, true).unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(api.writes("create_draft"), 2);
    assert_eq!(api.releases.len(), 1);
}

#[test]
fn foreign_and_duplicate_same_tag_drafts_are_never_adopted_or_changed() {
    let f = Fixture::signed();
    let scratch = tempfile::tempdir().unwrap();
    let mut api = f.api();
    api.tag = None;
    let plan = f.plan(&mut api, true).unwrap();
    api.foreign();
    assert!(
        f.stage(&plan, &scratch.path().join("foreign"), &mut api)
            .is_err()
    );
    assert!(api.writes.is_empty());

    let mut api = f.api();
    let output = scratch.path().join("duplicate");
    f.stage(&plan, &output, &mut api).unwrap();
    let mut duplicate = api.releases[0].clone();
    duplicate.id += 1;
    api.releases.push(duplicate);
    let writes = api.writes.clone();
    assert!(f.resume(&output, &mut api, false).is_err());
    assert_eq!(api.writes, writes);
}

#[test]
fn uncertain_upload_reconciles_without_duplicates_and_missing_digest_downloads_exact_bytes() {
    let f = Fixture::signed();
    let scratch = tempfile::tempdir().unwrap();
    let mut api = f.api();
    api.upload_loss = true;
    api.asset_readback_loss = true;
    api.no_digest = true;
    let plan = f.plan(&mut api, false).unwrap();
    let output = scratch.path().join("draft");
    assert!(f.stage(&plan, &output, &mut api).is_err());
    let interrupted = run::status(&output).unwrap();
    assert_eq!(interrupted.pending.as_ref().unwrap().operation, "upload");
    assert_eq!(api.assets.len(), 1);
    let uploaded = api.uploaded_paths[0].clone();
    let snapshot_bytes = fs::read(&uploaded).unwrap();
    fs::write(&uploaded, "corrupt persisted snapshot").unwrap();
    let writes = api.writes.clone();
    assert!(f.resume(&output, &mut api, false).is_err());
    assert_eq!(
        api.writes, writes,
        "snapshot validation must precede remote mutation"
    );
    fs::write(uploaded, snapshot_bytes).unwrap();
    let receipt = f.resume(&output, &mut api, false).unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(api.writes("upload"), plan.assets.len());
    assert_eq!(api.assets.len(), plan.assets.len());
    assert!(api.reads.iter().any(|read| read == "download_digest"));
    let writes = api.writes.clone();
    run::verify(&f.root, &f.collection, &f.policy, &output, &mut api).unwrap();
    assert_eq!(api.writes, writes);

    let id = api.assets[0].id;
    let original = api.bytes[&id].clone();
    api.bytes.get_mut(&id).unwrap().sha256 = "0".repeat(64);
    assert!(
        f.resume(&output, &mut api, false).is_err(),
        "a missing digest must not bypass byte verification"
    );
    assert_eq!(api.writes, writes);
    api.bytes.insert(id, original);
}

#[test]
#[ignore = "invoked only by the process-interruption acceptance test"]
fn github_upload_process_interruption_helper() {
    let path = |name: &str| PathBuf::from(std::env::var_os(name).expect("missing helper input"));
    let root = path("KIT_GITHUB_TEST_ROOT");
    let collection = path("KIT_GITHUB_TEST_COLLECTION");
    let plan = plan::load(&path("KIT_GITHUB_TEST_PLAN")).unwrap();
    let policy = read(collection.join("policy.json"));
    let mut api = Fake {
        tag: Some(plan.source_commit.clone()),
        interrupt_after_upload: Some((
            path("KIT_GITHUB_TEST_REMOTE"),
            path("KIT_GITHUB_TEST_READY"),
        )),
        ..Fake::default()
    };
    run::stage(
        &root,
        &collection,
        &policy,
        &plan,
        &path("KIT_GITHUB_TEST_OUTPUT"),
        &mut api,
    )
    .unwrap();
    panic!("helper returned instead of waiting for interruption");
}

#[test]
fn killed_upload_process_resumes_from_durable_intent_without_reuploading_accepted_asset() {
    use std::os::unix::process::ExitStatusExt;

    let f = Fixture::signed();
    let before = inventory(&f.collection);
    let scratch = tempfile::tempdir().unwrap();
    let plan = f.plan(&mut f.api(), false).unwrap();
    let plan_path = scratch.path().join("draft-plan.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    let output = scratch.path().join("draft");
    let remote = scratch.path().join("remote.json");
    let ready = scratch.path().join("upload-accepted");
    let log_path = scratch.path().join("child.log");
    let log = fs::File::create(&log_path).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "github_upload_process_interruption_helper",
            "--nocapture",
        ])
        .env("KIT_GITHUB_TEST_ROOT", &f.root)
        .env("KIT_GITHUB_TEST_COLLECTION", &f.collection)
        .env("KIT_GITHUB_TEST_PLAN", &plan_path)
        .env("KIT_GITHUB_TEST_OUTPUT", &output)
        .env("KIT_GITHUB_TEST_REMOTE", &remote)
        .env("KIT_GITHUB_TEST_READY", &ready)
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let accepted = loop {
        if ready.is_file() {
            break true;
        }
        if Instant::now() >= deadline || !matches!(child.try_wait(), Ok(None)) {
            break false;
        }
        thread::sleep(Duration::from_millis(20));
    };
    // Always reap this specific child, including timeout and early-failure paths.
    let killed = child.kill();
    let termination = child.wait().unwrap();
    assert!(
        accepted,
        "helper did not reach accepted-upload checkpoint: {:?}\n{}",
        termination,
        fs::read_to_string(log_path).unwrap()
    );
    killed.unwrap();
    assert_eq!(termination.signal(), Some(libc::SIGKILL));

    let interrupted = run::status(&output).unwrap();
    assert_eq!(interrupted.status, "running");
    let pending = interrupted.pending.unwrap();
    assert_eq!(pending.operation, "upload");
    assert!(interrupted.confirmed_assets.is_empty());
    let mut api = Fake::restore(read(&remote));
    assert_eq!(api.assets.len(), 1);
    let accepted_name = api.assets[0].name.clone();
    assert_eq!(pending.asset.as_deref(), Some(accepted_name.as_str()));
    assert_eq!(api.writes("upload"), 1);

    let receipt = f.resume(&output, &mut api, false).unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert!(receipt.pending.is_none());
    assert_eq!(api.writes("create_draft"), 1);
    assert_eq!(api.writes("upload"), plan.assets.len());
    assert_eq!(api.assets.len(), plan.assets.len());
    assert_eq!(
        api.uploaded_paths
            .iter()
            .filter(|path| path.file_name().unwrap() == accepted_name.as_str())
            .count(),
        1
    );
    assert_eq!(inventory(&f.collection), before);
}

#[test]
fn asset_conflicts_stop_without_overwrites_and_manual_publication_is_only_observed() {
    let f = Fixture::signed();
    let scratch = tempfile::tempdir().unwrap();
    let mut api = f.api();
    let plan = f.plan(&mut api, false).unwrap();
    let output = scratch.path().join("draft");
    f.stage(&plan, &output, &mut api).unwrap();
    let writes = api.writes.clone();
    let original = api.assets[0].clone();
    api.assets[0].digest = Some(format!("sha256:{}", "0".repeat(64)));
    assert!(f.resume(&output, &mut api, false).is_err());
    api.assets[0] = original.clone();
    api.assets[0].state = "starter".into();
    assert!(f.resume(&output, &mut api, false).is_err());
    api.assets[0] = original.clone();
    api.assets[0].size += 1;
    assert!(f.resume(&output, &mut api, false).is_err());
    api.assets[0] = original.clone();
    let mut extra = original.clone();
    extra.name = "unapproved.txt".into();
    extra.id = 999;
    api.assets.push(extra);
    assert!(f.resume(&output, &mut api, false).is_err());
    api.assets.pop();
    let mut duplicate = original;
    duplicate.id = 999;
    api.assets.push(duplicate);
    assert!(f.resume(&output, &mut api, false).is_err());
    api.assets.pop();
    assert_eq!(
        api.writes, writes,
        "conflicts require an operator decision, never deletion or replacement"
    );

    api.releases[0].draft = false;
    let receipt = f.resume(&output, &mut api, false).unwrap();
    assert_eq!(receipt.status, "published_observed");
    assert_eq!(
        api.writes, writes,
        "manual publication must not trigger any remote write"
    );
}

#[test]
fn tampering_and_output_overlap_fail_before_mutation_and_status_is_source_free() {
    let f = Fixture::signed();
    let scratch = tempfile::tempdir().unwrap();
    let mut api = f.api();
    let plan = f.plan(&mut api, false).unwrap();
    let copy = scratch.path().join("collection-copy");
    copy_tree(&f.collection, &copy);
    fs::write(copy.join("verified/SHA256SUMS"), "tampered\n").unwrap();
    assert!(
        run::stage(
            &f.root,
            &copy,
            &f.policy,
            &plan,
            &scratch.path().join("tampered"),
            &mut api
        )
        .is_err()
    );
    let mut policy = f.policy.clone();
    policy.trusted_keys[0].products = vec!["another-product".into()];
    assert!(
        run::stage(
            &f.root,
            &f.collection,
            &policy,
            &plan,
            &scratch.path().join("policy"),
            &mut api
        )
        .is_err()
    );
    assert!(
        f.stage(&plan, &f.collection.join("publication"), &mut api)
            .is_err()
    );
    assert!(
        f.stage(&plan, &f.root.join("publication"), &mut api)
            .is_err()
    );
    assert!(api.writes.is_empty());

    let output = scratch.path().join("draft");
    f.stage(&plan, &output, &mut api).unwrap();
    let saved = run::status(&output).unwrap();
    assert_eq!(saved.status, "draft_complete");
    let status = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(scratch.path().join("absent-source"))
            .args(["github", "status", "--output"])
            .arg(&output)
            .arg("--json")
            .current_dir(scratch.path())
            .env("PATH", "")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN"),
    );
    let displayed: Receipt = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(displayed.plan_id, saved.plan_id);
    assert_eq!(displayed.status, saved.status);
    let help = checked(Command::new(env!("CARGO_BIN_EXE_relship-lab")).args(["github", "--help"]));
    let help = String::from_utf8(help.stdout).unwrap();
    for action in ["plan", "stage", "resume", "verify", "status"] {
        assert!(help.contains(action), "{help}");
    }
    assert!(
        !help
            .lines()
            .any(|line| line.trim_start().starts_with("publish ")),
        "{help}"
    );
}
