#![cfg(unix)]

use relship::{ci, cohort, github, source};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn build_info_is_source_free_and_checks_the_exact_installed_identity() {
    let empty = tempfile::tempdir().unwrap();
    for executable in [
        env!("CARGO_BIN_EXE_relship-lab"),
        env!("CARGO_BIN_EXE_cli-release-kit-engine"),
    ] {
        let output = checked(
            Command::new(executable)
                .current_dir(empty.path())
                .env_clear()
                .env("PATH", empty.path())
                .args([
                    "build-info",
                    "--json",
                    "--expect-version",
                    env!("CARGO_PKG_VERSION"),
                    "--expect-source-id",
                    cohort::model::ENGINE_SOURCE_ID,
                    "--expect-contract",
                    "1",
                ]),
        );
        let info: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(info["package"], "relship");
        assert_eq!(info["engine_source_id"], cohort::model::ENGINE_SOURCE_ID);
        assert_eq!(info["ci_contracts"], serde_json::json!([1]));
        for (flag, value) in [
            ("--expect-version", "9.9.9"),
            ("--expect-source-id", &"0".repeat(64)),
            ("--expect-contract", "999"),
        ] {
            let output = Command::new(executable)
                .current_dir(empty.path())
                .env_clear()
                .env("PATH", empty.path())
                .args(["build-info", "--json", flag, value])
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
        }
    }
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    work: PathBuf,
    key: PathBuf,
    config: ci::model::Config,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("consumer");
        fs::create_dir_all(root.join("rust/src")).unwrap();
        fs::create_dir_all(root.join("go")).unwrap();
        let root = root.canonicalize().unwrap();
        fs::create_dir_all(root.join(".github/workflows")).unwrap();
        fs::write(
            root.join(".github/workflows/existing.yml"),
            "name: preserved\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        fs::write(root.join("README.md"), "Mixed CI acceptance fixture\n").unwrap();
        fs::write(
            root.join("rust/Cargo.toml"),
            "[package]\nname='rustbird'\nversion='0.4.2'\nedition='2024'\n",
        )
        .unwrap();
        fs::write(
            root.join("rust/src/main.rs"),
            "fn main() { println!(\"rustbird 0.4.2\"); }\n",
        )
        .unwrap();
        fs::write(
            root.join("go/go.mod"),
            "module example.invalid/gobird\n\ngo 1.20\n",
        )
        .unwrap();
        fs::write(
            root.join("go/main.go"),
            "package main\nimport \"fmt\"\nfunc main() { fmt.Println(\"gobird 0.8.1\") }\n",
        )
        .unwrap();
        checked(
            Command::new("cargo")
                .current_dir(root.join("rust"))
                .args(["generate-lockfile", "--offline"]),
        );
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let rust_target = relship::v2::model::Target {
            os: os.into(),
            arch: arch.into(),
            abi: match os {
                "linux" => Some("gnu".into()),
                "windows" => Some("msvc".into()),
                _ => None,
            },
        };
        let go_target = relship::v2::model::Target {
            os: os.into(),
            arch: arch.into(),
            abi: None,
        };
        let mut targets = vec![rust_target.clone()];
        if go_target != rust_target {
            targets.push(go_target.clone());
        }
        let host = format!("{os}-{arch}");
        let runner = ci::model::Runner {
            runs_on: vec![
                if os == "macos" {
                    "macos-15"
                } else {
                    "ubuntu-24.04"
                }
                .into(),
            ],
            host: host.clone(),
            rust_version: Some("1.96.0".into()),
            rust_host: None,
            nfpm: None,
            emulators: BTreeMap::new(),
            rootfs: BTreeMap::new(),
            go_version: Some(
                String::from_utf8(checked(Command::new("go").args(["env", "GOVERSION"])).stdout)
                    .unwrap()
                    .trim()
                    .trim_start_matches("go")
                    .into(),
            ),
        };
        let config = ci::model::Config {
            environments: Default::default(),
            environment_lock: None,
            schema: 1,
            execution_protocol: 3,
            engine: ci::model::Engine {
                version: env!("CARGO_PKG_VERSION").into(),
                source_id: cohort::model::ENGINE_SOURCE_ID.into(),
                contract: 1,
            },
            installs: BTreeMap::from([(
                host,
                ci::model::Install {
                    url: "https://example.invalid/relship".into(),
                    sha256: "0".repeat(64),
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
                    targets: targets
                        .iter()
                        .map(relship::v2::model::Target::key)
                        .collect(),
                },
            )]),
            trusted: ci::model::Trusted {
                branch: "main".into(),
                environment: "release-rebuild".into(),
                signing_secret: "REBUILD_KEY".into(),
            },
            delivery: ci::model::Delivery {
                repository: "example/tool".into(),
                environment: "release-delivery".into(),
                token_secret: Some("DRAFT_TOKEN".into()),
                policy: "release-trust.toml".into(),
                create_tag_if_missing: false,
            },
        };
        fs::write(
            root.join("release-ci.toml"),
            toml::to_string_pretty(&config).unwrap(),
        )
        .unwrap();
        let target_tables = targets
            .iter()
            .map(|target| {
                format!(
                    "[[targets]]\nos='{}'\narch='{}'\n{}\n",
                    target.os,
                    target.arch,
                    target
                        .abi
                        .as_ref()
                        .map(|abi| format!("abi='{abi}'\n"))
                        .unwrap_or_default()
                )
            })
            .collect::<String>();
        fs::write(
            root.join("release.toml"),
            format!(
                "schema=2\n{target_tables}[[products]]\nid='rust-cli'\ndirectory='rust'\nbinaries=['rustbird']\ntargets=['{}']\nassets=[{{source='README.md',path='README.md'}}]\n[products.build]\nkind='rust'\npackage='rustbird'\n[[products]]\nid='go-cli'\ndirectory='go'\nbinaries=['gobird']\ntargets=['{}']\nassets=[{{source='README.md',path='README.md'}}]\n[products.build]\nkind='go'\nversion='0.8.1'\npackages=['.']\n",
                rust_target.key(),
                go_target.key()
            ),
        )
        .unwrap();
        checked(Command::new("git").current_dir(&root).args(["init", "-q"]));
        let key = temp.path().join("key.json");
        let public = temp.path().join("public.json");
        let public_key = cohort::crypto::keygen(&key, &public).unwrap();
        fs::write(
            root.join("release-trust.toml"),
            format!("schema=1\n[[trusted-keys]]\npublic-key='{public_key}'\n"),
        )
        .unwrap();
        let work = temp.path().join("work");
        fs::create_dir(&work).unwrap();
        Self {
            _temp: temp,
            root,
            work,
            key,
            config,
        }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
        c.arg("--project")
            .arg(&self.root)
            .env("CARGO_NET_OFFLINE", "true")
            .env("GOPROXY", "off")
            .env("GOSUMDB", "off")
            .env("GOTOOLCHAIN", "local");
        c
    }
    fn commit(&self) {
        checked(
            Command::new("git")
                .current_dir(&self.root)
                .args(["add", "--all"]),
        );
        checked(Command::new("git").current_dir(&self.root).args([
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
        ]));
    }
}

#[test]
fn generated_workflows_detect_drift_and_real_mixed_jobs_keep_the_reviewed_selection() {
    let f = Fixture::new();
    checked(f.command().args(["ci", "generate"]));
    checked(f.command().args(["ci", "check"]));
    assert_eq!(
        fs::read_to_string(f.root.join(".github/workflows/existing.yml")).unwrap(),
        "name: preserved\n"
    );
    let generated = f.root.join(".github/workflows/relship-release.yml");
    let original = fs::read(&generated).unwrap();
    fs::write(&generated, b"changed\n").unwrap();
    assert!(
        !f.command()
            .args(["ci", "check"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        !f.command()
            .args(["ci", "generate"])
            .output()
            .unwrap()
            .status
            .success()
    );
    checked(f.command().args(["ci", "generate", "--force"]));
    assert_eq!(fs::read(&generated).unwrap(), original);
    f.commit();
    let plan_path = f.work.join("plan.json");
    checked(
        f.command()
            .args(["plan", "--protocol", "3", "--output"])
            .arg(&plan_path),
    );
    let plan = cohort::plan::load(&plan_path).unwrap();
    let schedule_path = f.work.join("schedule.json");
    checked(
        f.command()
            .args(["ci", "schedule", "--config", "release-ci.toml", "--plan"])
            .arg(&plan_path)
            .arg("--expected-source")
            .arg(&plan.source.commit)
            .arg("--output")
            .arg(&schedule_path),
    );
    let worker = f.work.join("worker");
    let base = |role: &str, output: &Path| {
        let mut c = f.command();
        c.args(["ci", "run-job", "--config", "release-ci.toml", "--plan"])
            .arg(&plan_path)
            .arg("--schedule")
            .arg(&schedule_path)
            .args(["--profile", "native", "--role", role, "--expected-source"])
            .arg(&plan.source.commit)
            .arg("--output")
            .arg(output);
        c
    };
    checked(&mut base("worker", &worker));
    let candidate = f.work.join("candidate");
    checked(
        f.command()
            .args(["import", "--plan"])
            .arg(&plan_path)
            .arg("--bundle")
            .arg(worker.join("result"))
            .arg("--output")
            .arg(&candidate),
    );
    let trusted = f.work.join("trusted");
    checked(
        base("rebuild", &trusted)
            .arg("--candidate")
            .arg(&candidate)
            .arg("--key")
            .arg(&f.key),
    );
    let collection = f.work.join("collection");
    checked(
        f.command()
            .arg("merge")
            .arg("--plan")
            .arg(&plan_path)
            .arg("--result")
            .arg(trusted.join("result"))
            .arg("--policy")
            .arg(f.root.join("release-trust.toml"))
            .arg("--output")
            .arg(&collection),
    );
    checked(
        f.command()
            .arg("verify")
            .arg("--output")
            .arg(&collection)
            .arg("--policy")
            .arg(f.root.join("release-trust.toml")),
    );
    check_pending_state_transport(&f, &plan, &collection);
    let mut schedule: ci::model::Schedule = cohort::io::read_json(&schedule_path).unwrap();
    schedule.jobs.get_mut("native").unwrap().pop();
    schedule.id = ci::schedule::id(&schedule).unwrap();
    fs::write(&schedule_path, serde_json::to_vec(&schedule).unwrap()).unwrap();
    let bad = f.work.join("bad");
    let out = base("rebuild", &bad)
        .arg("--key")
        .arg(f.work.join("missing-key"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(!bad.exists());
    assert!(!String::from_utf8_lossy(&out.stderr).contains("No such file"));
    assert_eq!(f.config.workers.len(), 1);
}

struct Remote {
    commit: String,
    release: Option<github::model::Release>,
    assets: Vec<github::model::RemoteAsset>,
    creates: usize,
    uploads: usize,
    lose_upload_response: bool,
    fail_asset_read: bool,
}
impl github::model::Api for Remote {
    fn repository(&mut self, repo: &str) -> anyhow::Result<github::model::Repository> {
        Ok(github::model::Repository {
            id: 7,
            full_name: repo.into(),
        })
    }
    fn commit_exists(&mut self, _: &str, commit: &str) -> anyhow::Result<()> {
        anyhow::ensure!(commit == self.commit, "unexpected source");
        Ok(())
    }
    fn tag(&mut self, _: &str, _: &str) -> anyhow::Result<Option<String>> {
        Ok(Some(self.commit.clone()))
    }
    fn create_tag(&mut self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("unexpected tag mutation")
    }
    fn releases(&mut self, _: &str) -> anyhow::Result<Vec<github::model::Release>> {
        Ok(self.release.clone().into_iter().collect())
    }
    fn release(&mut self, _: &str, id: u64) -> anyhow::Result<github::model::Release> {
        let value = self.release.clone().unwrap();
        anyhow::ensure!(value.id == id);
        Ok(value)
    }
    fn create_draft(
        &mut self,
        plan: &github::model::Plan,
        body: &str,
    ) -> anyhow::Result<github::model::Release> {
        self.creates += 1;
        let value = github::model::Release {
            id: 42,
            tag_name: plan.tag.clone(),
            draft: true,
            prerelease: plan.prerelease,
            name: Some(plan.title.clone()),
            body: Some(body.into()),
        };
        self.release = Some(value.clone());
        Ok(value)
    }
    fn assets(&mut self, _: &str, _: u64) -> anyhow::Result<Vec<github::model::RemoteAsset>> {
        if std::mem::take(&mut self.fail_asset_read) {
            anyhow::bail!("simulated read loss after accepted upload");
        }
        Ok(self.assets.clone())
    }
    fn upload(
        &mut self,
        _: &str,
        _: u64,
        asset: &github::model::Asset,
        path: &Path,
    ) -> anyhow::Result<github::model::RemoteAsset> {
        assert_eq!(source::file_digest(path)?, asset.sha256);
        assert!(!self.assets.iter().any(|a| a.name == asset.name));
        self.uploads += 1;
        let value = github::model::RemoteAsset {
            id: self.uploads as u64,
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: asset.size,
            digest: Some(format!("sha256:{}", asset.sha256)),
        };
        self.assets.push(value.clone());
        if std::mem::take(&mut self.lose_upload_response) {
            self.fail_asset_read = true;
            anyhow::bail!("simulated accepted upload response loss");
        }
        Ok(value)
    }
    fn download_digest(
        &mut self,
        _: &str,
        _: u64,
        _: u64,
    ) -> anyhow::Result<cohort::model::FileEntry> {
        anyhow::bail!("digest is supplied")
    }
}

fn check_pending_state_transport(f: &Fixture, plan: &cohort::model::Plan, collection: &Path) {
    let policy = cohort::crypto::load_policy(&f.root.join("release-trust.toml")).unwrap();
    let mut remote = Remote {
        commit: plan.source.commit.clone(),
        release: None,
        assets: Vec::new(),
        creates: 0,
        uploads: 0,
        lose_upload_response: true,
        fail_asset_read: false,
    };
    let approved = github::plan::create(
        &f.root,
        collection,
        &policy,
        github::plan::Options {
            repository: f.config.delivery.repository.clone(),
            tag: "v0.4.2".into(),
            create_tag_if_missing: false,
            title: "CI acceptance".into(),
            notes: String::new(),
            prerelease: false,
        },
        &mut remote,
    )
    .unwrap();
    let attempt = f.work.join("draft");
    assert!(
        github::run::stage(
            &f.root,
            collection,
            &policy,
            &approved,
            &attempt,
            &mut remote
        )
        .is_err()
    );
    let before = fs::read(attempt.join("receipt.json")).unwrap();
    assert!(github::run::status(&attempt).unwrap().pending.is_some());
    let packet = f.work.join("state.tar");
    checked(
        f.command()
            .args([
                "ci",
                "pack-state",
                "--config",
                "release-ci.toml",
                "--collection",
            ])
            .arg(collection)
            .arg("--attempt")
            .arg(&attempt)
            .args(["--run-id", "123", "--run-attempt", "1", "--output"])
            .arg(&packet),
    );
    let restore = f.work.join("restored");
    let mut refused = f.command();
    refused
        .args([
            "ci",
            "restore-state",
            "--config",
            "release-ci.toml",
            "--archive",
        ])
        .arg(&packet)
        .args([
            "--run-id",
            "123",
            "--run-attempt",
            "2",
            "--old-writer-stopped",
            "--output",
        ])
        .arg(f.work.join("wrong-origin"));
    assert!(!refused.output().unwrap().status.success());
    let wrong_tag = f
        .command()
        .args([
            "ci",
            "restore-state",
            "--config",
            "release-ci.toml",
            "--archive",
        ])
        .arg(&packet)
        .args([
            "--run-id",
            "123",
            "--run-attempt",
            "1",
            "--old-writer-stopped",
            "--expected-source",
        ])
        .arg(&plan.source.commit)
        .args(["--expected-tag", "wrong-tag", "--output"])
        .arg(f.work.join("wrong-tag"))
        .output()
        .unwrap();
    assert!(!wrong_tag.status.success());
    assert!(String::from_utf8_lossy(&wrong_tag.stderr).contains("restored tag differs"));
    checked(
        f.command()
            .args([
                "ci",
                "restore-state",
                "--config",
                "release-ci.toml",
                "--archive",
            ])
            .arg(&packet)
            .args([
                "--run-id",
                "123",
                "--run-attempt",
                "1",
                "--old-writer-stopped",
                "--expected-source",
            ])
            .arg(&plan.source.commit)
            .args(["--expected-tag", "v0.4.2", "--output"])
            .arg(&restore),
    );
    assert_eq!(
        fs::read(restore.join("attempt/receipt.json")).unwrap(),
        before
    );
    let receipt = github::run::resume(
        &f.root,
        &restore.join("collection"),
        &policy,
        &restore.join("attempt"),
        &mut remote,
        false,
    )
    .unwrap();
    assert_eq!(receipt.status, "draft_complete");
    assert_eq!(remote.creates, 1);
    assert_eq!(remote.uploads, approved.assets.len());
    assert_eq!(fs::read(attempt.join("receipt.json")).unwrap(), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(restore.join("attempt"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
}
