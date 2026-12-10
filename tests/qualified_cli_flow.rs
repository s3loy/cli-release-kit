#![cfg(unix)]
mod common;

use common::{checked, terminal::Session};
use relship::{
    cohort::io,
    qualified::{
        self,
        model::{Plan, Receipt},
    },
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    tools: PathBuf,
}

impl Fixture {
    fn new(config: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("source");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("CMakeLists.txt"), "cmake_minimum_required(VERSION 3.20)\nproject(bird VERSION 1.2.3 LANGUAGES C)\nadd_executable(bird-cli main.c)\n").unwrap();
        fs::write(root.join("main.c"), "int main(void) { return 0; }\n").unwrap();
        fs::write(root.join(".gitignore"), "/target/\n").unwrap();
        if config {
            fs::write(root.join("release.toml"), r#"schema = 5
targets = ["linux-x86_64-gnu", "linux-aarch64-gnu"]
[[products]]
id = "bird"
binaries = ["bird"]
build = { kind = "cmake", version = "1.2.3", binary-targets = [{ binary = "bird", target = "bird-cli" }] }
"#).unwrap();
        }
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
        let tools = base.join("tools");
        fs::create_dir(&tools).unwrap();
        let git = checked(Command::new("sh").args(["-c", "command -v git"]));
        symlink(
            String::from_utf8(git.stdout).unwrap().trim(),
            tools.join("git"),
        )
        .unwrap();
        fs::write(tools.join("docker"), "#!/bin/sh\nexit 73\n").unwrap();
        fs::set_permissions(tools.join("docker"), fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            _temp: temp,
            root,
            tools,
        }
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&self.root)
            .args(args)
            .env("PATH", &self.tools)
            .output()
            .unwrap()
    }

    fn plan(&self) -> Plan {
        qualified::plan::create(&self.root).unwrap()
    }

    fn output(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }
}

fn save_pending(plan: &Plan, output: &Path, selected: Vec<usize>) -> Receipt {
    fs::create_dir_all(output).unwrap();
    let receipt = Receipt {
        schema: 6,
        plan_id: plan.id.clone(),
        source_commit: plan.source.commit.clone(),
        selected,
        payloads: BTreeMap::new(),
        packages: BTreeMap::new(),
        validations: BTreeMap::new(),
        failures: vec![],
        complete: false,
        publication_ready: false,
    };
    io::write_json_atomic(&output.join("plan.json"), plan).unwrap();
    io::write_json_atomic(&output.join("receipt.json"), &receipt).unwrap();
    receipt
}

#[test]
fn rehearse_selects_every_build_and_resume_preserves_scope_and_failed_history() {
    let fixture = Fixture::new(true);
    let plan = fixture.plan();
    let path = fixture.output("plan.json");
    let attempt = fixture.output("attempt");
    io::write_json_atomic(&path, &plan).unwrap();
    let result = fixture.cli(&[
        "rehearse",
        "--plan",
        path.to_str().unwrap(),
        "--output",
        attempt.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    let first = qualified::run::verify(&attempt, false).unwrap();
    assert_eq!(first.selected, vec![0, 1]);
    assert_eq!(first.failures.len(), 1);
    assert!(first.payloads.is_empty());
    let result = fixture.cli(&["resume", "--output", attempt.to_str().unwrap()]);
    assert!(!result.status.success());
    let second = qualified::run::verify(&attempt, false).unwrap();
    assert_eq!(second.selected, first.selected);
    assert_eq!(second.failures.len(), 2);
    assert_eq!(second.failures[0], first.failures[0]);
    assert_ne!(second.failures[0].invocation, second.failures[1].invocation);
    assert!(!String::from_utf8_lossy(&result.stderr).contains("resume selection changed"));
}

#[test]
fn resume_cannot_turn_retry_permission_into_a_different_build_selection() {
    let fixture = Fixture::new(true);
    let plan = fixture.plan();
    let attempt = fixture.output("selected-attempt");
    let receipt = save_pending(&plan, &attempt, vec![0]);
    let result = fixture.cli(&[
        "resume",
        "--output",
        attempt.to_str().unwrap(),
        "--allow-retry",
        &plan.builds[1].id,
    ]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("outside the saved attempt selection")
    );
    assert_eq!(qualified::run::status(&attempt).unwrap(), receipt);
    assert!(!attempt.join("invocations").exists());
}

#[test]
fn saved_status_and_static_verification_reach_qualified_evidence_without_a_checkout() {
    let fixture = Fixture::new(true);
    let plan = fixture.plan();
    let attempt = fixture.output("offline-attempt");
    save_pending(&plan, &attempt, vec![0]);
    let unrelated = tempfile::tempdir().unwrap();
    let status = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(unrelated.path())
            .args(["status", "--output", attempt.to_str().unwrap(), "--json"])
            .env("PATH", ""),
    );
    let receipt: Receipt = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(receipt.selected, [0]);
    for command in ["verify", "export"] {
        let mut invocation = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
        invocation
            .arg("--project")
            .arg(unrelated.path())
            .arg(command);
        if command == "verify" {
            invocation.args(["--output", attempt.to_str().unwrap()]);
        } else {
            invocation.args([
                "--attempt",
                attempt.to_str().unwrap(),
                "--output",
                fixture.output("export").to_str().unwrap(),
            ]);
        }
        let result = invocation.env("PATH", "").output().unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            error.contains("required execution is incomplete"),
            "{error}"
        );
        assert!(!error.contains("git"), "{error}");
    }
}

#[test]
fn cmake_initialization_can_be_reviewed_and_declined_without_writing() {
    let fixture = Fixture::new(false);
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Project builder");
    session.until("CMake C");
    session.choose(3);
    session.until("CMake directory relative to the project");
    session.send(b".\r");
    session.until("Application semantic version");
    session.send(b"1.2.3\r");
    session.until("Binary=target mappings");
    session.send(b"bird=bird-cli\r");
    session.until("Source configure preset");
    session.choose(0);
    session.until("CMake generator");
    session.choose(0);
    session.until("Create this source-bound CMake contract without overwriting an existing file?");
    assert!(session.output.contains("+++ proposed release.toml"));
    assert!(session.output.contains("schema = 5"));
    session.send(b"n");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(!fixture.root.join("release.toml").exists());
    assert!(!fixture.root.join("target").exists());
}

#[test]
fn qualified_preview_reviews_and_saves_the_exact_protocol_six_plan() {
    let fixture = Fixture::new(true);
    let expected = fixture.plan();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(0);
    session.until("Execution protocol: 6");
    session.until("Inspect exact commands and complete plan JSON");
    session.choose(1);
    session.until("Write this immutable plan to a fresh file?");
    session.send(b"n");
    session.until("Exit");
    assert!(!fixture.root.join("target/relship/interactive").exists());
    session.choose(0);
    session.until("Inspect exact commands and complete plan JSON");
    session.choose(1);
    session.until("Write this immutable plan to a fresh file?");
    session.send(b"y");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(
        !session.output.contains("Operation stopped"),
        "{}",
        session.output
    );
    let directories = fs::read_dir(fixture.root.join("target/relship/interactive"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(directories.len(), 1);
    assert_eq!(
        qualified::plan::load(&directories[0].join("plan.json")).unwrap(),
        expected
    );
    assert!(!directories[0].join("attempt").exists());
}

#[test]
fn qualified_tasks_offer_resume_without_assignment_and_decline_preserves_receipt() {
    let fixture = Fixture::new(true);
    let plan = fixture.plan();
    let attempt = fixture.output("menu-attempt");
    save_pending(&plan, &attempt, vec![1]);
    let before = fs::read(attempt.join("receipt.json")).unwrap();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(2);
    session.until("Attempt or collection directory");
    session.send(format!("{}\r", attempt.display()).as_bytes());
    session.until("Resume protocol 6 attempt");
    session.choose(3);
    session.until("Resume this qualified attempt with these explicit retry permissions?");
    assert!(session.output.contains(&plan.builds[1].id));
    session.send(b"n");
    session.until("Resume protocol 6 attempt");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(fs::read(attempt.join("receipt.json")).unwrap(), before);
    assert!(!attempt.join("assignment.json").exists());
    assert!(!attempt.join("invocations").exists());
}

#[test]
fn windows_crt_settings_review_decline_and_save_preserve_other_contract_and_sdk_pins() {
    use relship::compatibility::{
        Architecture, Environment, NativeSdkExpectation, Profile, ToolInput,
        windows_crt::{LicensePin, RuntimeLibraryPin, WindowsRuntimeMode, WindowsRuntimePolicy},
    };
    let fixture = Fixture::new(true);
    let path = fixture.root.join("release.toml");
    let mut config = qualified::config::load(&fixture.root).unwrap();
    config.targets.push("windows-x86_64-msvc".into());
    config.timeout_seconds = 1800;
    config.products[0].inputs.push(ToolInput::Archive {
        link_policy: Default::default(),
        name: "support".into(),
        version: "1.0.0".into(),
        url: "https://github.com/example/support/releases/download/v1/support.tar.gz".into(),
        sha256: "e".repeat(64),
        filename: "support.tar.gz".into(),
    });
    config.products[0].assets.push(relship::model::Asset {
        source: "input:support/LICENSE".into(),
        path: "licenses/support/LICENSE".into(),
    });
    if let qualified::model::Builder::Cmake(spec) = &mut config.products[0].build {
        spec.configure_preset = Some("release-preset".into());
        spec.cache_variables
            .insert("CMAKE_EXPORT_COMPILE_COMMANDS".into(), "ON".into());
    }
    fs::write(
        &path,
        format!(
            "# keep the project contract comment\n{}",
            toml::to_string_pretty(&config).unwrap()
        ),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let original = fs::read(&path).unwrap();
    let roots = BTreeMap::from([("C:\\SDK".into(), "a".repeat(64))]);
    let profile = Profile {
        id: "reviewed-windows-sdk-fixture".into(),
        os: "windows".into(),
        arch: Architecture::X86_64,
        minimum_libc: None,
        minimum_os: None,
        windows_runtime: Some(WindowsRuntimePolicy {
            mode: WindowsRuntimeMode::FollowProject,
            libraries: vec![RuntimeLibraryPin {
                filename: "vcruntime140.dll".into(),
                source: "C:\\SDK\\redist\\VCRUNTIME140.dll".into(),
                sha256: "c".repeat(64),
                arch: Architecture::X86_64,
            }],
            licenses: vec![LicensePin {
                source: "C:\\SDK\\license.txt".into(),
                sha256: "d".repeat(64),
                destination: "licenses/windows-runtime/license.txt".into(),
            }],
        }),
        environment: Environment::NativeSdk {
            os: "windows".into(),
            arch: Architecture::X86_64,
            sdk: NativeSdkExpectation {
                sdk_id: "fixture-sdk".into(),
                sdk_version: "1".into(),
                sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
                roots,
                environment: BTreeMap::new(),
                tool_sha256: BTreeMap::from([("C:\\SDK\\cl.exe".into(), "b".repeat(64))]),
            },
            tools: vec![],
        },
        qualification: "UI fixture pins; no native SDK execution performed".into(),
    };
    profile.validate().unwrap();
    let ci_path = fixture.root.join("release-ci.toml");
    let ci = format!(
        "# independently reviewed SDK inputs\n{}",
        toml::to_string_pretty(&BTreeMap::from([(
            "environments",
            BTreeMap::from([("windows-x86_64-msvc", profile)])
        )]))
        .unwrap()
    );
    fs::write(&ci_path, &ci).unwrap();

    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Choose Windows CRT and review app-local DLL inputs");
    session.choose(6);
    session.until("Require dynamic CRT with app-local DLL delivery");
    assert!(
        session
            .output
            .contains("Current Windows CRT mode: follow-project")
    );
    assert!(session.output.contains("C:\\SDK\\redist\\VCRUNTIME140.dll"));
    assert!(
        session
            .output
            .contains("licenses/windows-runtime/license.txt")
    );
    assert!(session.output.contains(&"c".repeat(64)));
    assert!(session.output.contains(&"d".repeat(64)));
    session.choose(3);
    session.until("Save exactly this release.toml proposal?");
    assert!(session.output.contains("+++ proposed release.toml"));
    assert!(session.output.contains("crt = \"dynamic\""));
    session.send(b"n");
    session.until("Choose Windows CRT and review app-local DLL inputs");
    assert_eq!(fs::read(&path).unwrap(), original);
    session.choose(6);
    session.until("Require dynamic CRT with app-local DLL delivery");
    session.choose(2);
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    session.until("Choose Windows CRT and review app-local DLL inputs");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(
        !session.output.contains("Operation stopped"),
        "{}",
        session.output
    );
    config.compatibility.windows.crt = WindowsRuntimeMode::Static;
    assert_eq!(qualified::config::load(&fixture.root).unwrap(), config);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("# keep the project contract comment\n")
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(fs::read_to_string(ci_path).unwrap(), ci);
}

#[test]
fn windows_crt_settings_reject_conflicting_explicit_cmake_mode_without_overwriting_it() {
    let fixture = Fixture::new(true);
    let path = fixture.root.join("release.toml");
    let mut config = qualified::config::load(&fixture.root).unwrap();
    config.targets.push("windows-x86_64-msvc".into());
    if let qualified::model::Builder::Cmake(spec) = &mut config.products[0].build {
        spec.cache_variables.insert(
            "CMAKE_MSVC_RUNTIME_LIBRARY".into(),
            "MultiThreadedDLL".into(),
        );
    }
    fs::write(&path, toml::to_string_pretty(&config).unwrap()).unwrap();
    let before = fs::read(&path).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Choose Windows CRT and review app-local DLL inputs");
    session.choose(6);
    session.until("Require dynamic CRT with app-local DLL delivery");
    session.choose(2);
    session.until("conflicts with Windows CRT mode static");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(
        !session
            .output
            .contains("Save exactly this release.toml proposal?")
    );
}

#[test]
fn qualified_settings_review_and_save_pinned_source_policy_without_staging() {
    let fixture = Fixture::new(true);
    let path = fixture.root.join("release.toml");
    let before = fs::read(&path).unwrap();
    let mut expected = qualified::config::load(&fixture.root).unwrap();
    expected.source.submodules = relship::source::SourcePolicy::PinnedRecursive;
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Inspect shared tool cache and prepare inputs");
    session.choose(8);
    session.until("Include the complete pinned recursive closure");
    session.choose(1);
    session.until("Save exactly this release.toml proposal?");
    assert!(session.output.contains("submodules = \"pinned-recursive\""));
    assert_eq!(fs::read(&path).unwrap(), before);
    session.send(b"y");
    session.until("Inspect shared tool cache and prepare inputs");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(qualified::config::load(&fixture.root).unwrap(), expected);
    let index = checked(
        Command::new("git")
            .args(["diff", "--cached", "--name-only"])
            .current_dir(&fixture.root),
    );
    assert!(index.stdout.is_empty());
}
