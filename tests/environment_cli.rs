use relship::{
    compatibility::{Architecture, Profile},
    qualified::environment,
};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join("release.toml"), "# retained product comment\nschema=5\ntargets=['linux-x86_64-gnu']\n[[products]]\nid='bird'\nbinaries=['bird']\nbuild={kind='cmake',version='1.2.3',binary-targets=[{binary='bird',target='bird'}]}\n").unwrap();
        let mut profile = Profile::linux_glibc217(Architecture::X86_64).unwrap();
        environment::freeze_linux_support(&mut profile).unwrap();
        fs::write(
            root.join("profile.json"),
            serde_json::to_vec(&profile).unwrap(),
        )
        .unwrap();
        Self { _temp: temp, root }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap()
    }
}
fn success(output: Output) {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn environment_import_preview_is_read_only_and_apply_needs_no_ci() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.root.join("release.toml")).unwrap();
    success(fixture.run(&["environment", "import", "--profile", "profile.json"]));
    assert_eq!(
        fs::read(fixture.root.join("release.toml")).unwrap(),
        original
    );
    assert!(!fixture.root.join("release-env.lock").exists());
    success(fixture.run(&[
        "environment",
        "import",
        "--profile",
        "profile.json",
        "--apply",
    ]));
    let text = fs::read_to_string(fixture.root.join("release.toml")).unwrap();
    assert!(text.contains("# retained product comment"));
    assert_eq!(
        relship::qualified::config::parse(&text)
            .unwrap()
            .environment_lock
            .as_deref(),
        Some("release-env.lock")
    );
    assert!(!fixture.root.join("release-ci.toml").exists());
    let lock =
        environment::parse(&fs::read_to_string(fixture.root.join("release-env.lock")).unwrap())
            .unwrap();
    assert_eq!(lock.targets.len(), 1);
    success(fixture.run(&["env", "inspect"]));
    // The environment editor creates no Git index entries or commits.
    let index = Command::new("git")
        .args(["ls-files", "--stage"])
        .current_dir(&fixture.root)
        .output()
        .unwrap();
    assert!(index.stdout.is_empty());
    assert!(
        !Command::new("git")
            .args(["rev-parse", "--verify", "HEAD"])
            .current_dir(&fixture.root)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn environment_import_cmake_only_creates_curated_linux_lock() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.root.join("release.toml")).unwrap();
    success(fixture.run(&["environment", "import", "--cmake-only"]));
    assert_eq!(
        fs::read(fixture.root.join("release.toml")).unwrap(),
        original
    );
    assert!(!fixture.root.join("release-env.lock").exists());
    success(fixture.run(&["environment", "import", "--cmake-only", "--apply"]));
    let config = relship::qualified::config::load(&fixture.root).unwrap();
    assert_eq!(config.environment_lock.as_deref(), Some("release-env.lock"));
    let lock =
        environment::parse(&fs::read_to_string(fixture.root.join("release-env.lock")).unwrap())
            .unwrap();
    let profile = environment::profile_for_target_in(&lock, "linux-x86_64-gnu", true).unwrap();
    assert_eq!(profile.os, "linux");
    let encoded = serde_json::to_string(profile).unwrap();
    assert!(encoded.contains("cmake"));
    assert!(encoded.contains("perl"));
}

#[test]
fn environment_import_cmake_only_rejects_non_gnu_linux_before_writing() {
    let fixture = Fixture::new();
    success(fixture.run(&["environment", "import", "--cmake-only", "--apply"]));
    let config_path = fixture.root.join("release.toml");
    let lock_path = fixture.root.join("release-env.lock");
    let config = fs::read_to_string(&config_path)
        .unwrap()
        .replace("linux-x86_64-gnu", "linux-x86_64");
    fs::write(&config_path, config).unwrap();
    let config_before = fs::read(&config_path).unwrap();
    let lock_before = fs::read(&lock_path).unwrap();

    let output = fixture.run(&["environment", "import", "--cmake-only", "--apply"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("CMake requires a native GNU, Darwin or MSVC target")
    );
    assert_eq!(fs::read(&config_path).unwrap(), config_before);
    assert_eq!(fs::read(&lock_path).unwrap(), lock_before);
}

#[test]
fn environment_import_cmake_only_rejects_language_version_selection() {
    let fixture = Fixture::new();
    let before = fs::read(fixture.root.join("release.toml")).unwrap();
    let output = fixture.run(&[
        "environment",
        "import",
        "--cmake-only",
        "--rust-version",
        "1.96.0",
        "--apply",
    ]);
    assert!(!output.status.success());
    assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);
    assert!(!fixture.root.join("release-env.lock").exists());
}

#[test]
fn environment_import_rejects_profile_target_conflicts_before_writing() {
    let fixture = Fixture::new();
    let mut profile = Profile::linux_glibc217(Architecture::Aarch64).unwrap();
    environment::freeze_linux_support(&mut profile).unwrap();
    fs::write(
        fixture.root.join("profile.json"),
        serde_json::to_vec(&profile).unwrap(),
    )
    .unwrap();
    let before = fs::read(fixture.root.join("release.toml")).unwrap();
    let output = fixture.run(&["env", "import", "--profile", "profile.json", "--apply"]);
    assert!(!output.status.success());
    assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);
    assert!(!fixture.root.join("release-env.lock").exists());
}

#[test]
fn environment_import_refuses_existing_unrelated_files_and_git_paths() {
    let fixture = Fixture::new();
    let existing = fixture.root.join("notes.toml");
    fs::write(&existing, "keep = true\n").unwrap();
    let status = fixture.run(&[
        "env",
        "import",
        "--profile",
        "profile.json",
        "--output",
        "notes.toml",
        "--apply",
    ]);
    assert!(!status.status.success());
    assert_eq!(fs::read_to_string(existing).unwrap(), "keep = true\n");
    let status = fixture.run(&[
        "env",
        "import",
        "--profile",
        "profile.json",
        "--output",
        ".git/new-lock",
        "--apply",
    ]);
    assert!(!status.status.success());
    assert!(!fixture.root.join(".git/new-lock").exists());
}

#[test]
fn importing_local_profile_preserves_ci_profile_even_with_matching_ids() {
    let fixture = Fixture::new();
    let import = ["env", "import", "--profile", "profile.json", "--apply"];
    success(fixture.run(&import));
    let path = fixture.root.join("release-env.lock");
    let before = environment::parse(&fs::read_to_string(&path).unwrap()).unwrap();
    let target = "linux-x86_64-gnu";
    let base = before.profiles.get(&before.targets[target]).unwrap();
    let mut local = base.clone();
    local.qualification = "Distinct reviewed local profile".into();
    fs::write(
        fixture.root.join("profile.json"),
        serde_json::to_vec(&local).unwrap(),
    )
    .unwrap();
    success(fixture.run(&import));
    let after = environment::parse(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(after.targets, before.targets);
    assert_eq!(
        environment::profile_for_target_in(&after, target, false).unwrap(),
        base
    );
    assert_eq!(
        environment::profile_for_target_in(&after, target, true).unwrap(),
        &local
    );
}

#[test]
fn migrating_active_ci_freezes_legacy_linux_inputs_and_preserves_delivery() {
    let fixture = Fixture::new();
    let profile: Profile =
        serde_json::from_slice(&fs::read(fixture.root.join("profile.json")).unwrap()).unwrap();
    let mut ci: relship::ci::model::Config = toml::from_str(r#"
schema = 1
execution-protocol = 6
engine = { version = "0.1.0", source-id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", contract = 1 }
coordinator = { host = "linux-x86_64", runs-on = ["ubuntu-24.04"], rust-version = "1.96.0" }
trusted = { branch = "main", environment = "seal", signing-secret = "SIGNING_KEY" }
delivery = { repository = "fixture/project", environment = "delivery", policy = "trust.toml" }
[installs.linux-x86_64]
url = "https://example.invalid/relship"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
format = "binary"
[workers.linux]
targets = ["linux-x86_64-gnu"]
runner = { host = "linux-x86_64", runs-on = ["ubuntu-24.04"], rust-version = "1.96.0" }
"#).unwrap();
    let mut legacy = profile.clone();
    if let relship::compatibility::Environment::LinuxContainer { tools, .. } =
        &mut legacy.environment
    {
        tools.retain(|tool| {
            !matches!(tool, relship::compatibility::ToolInput::Raw { .. })
                && !matches!(tool,
            relship::compatibility::ToolInput::ImageContained { name, .. } if name == "sdk-python")
        });
    }
    ci.environments.insert("linux-x86_64-gnu".into(), legacy);
    let original = format!("# retained CI comment\n{}", toml::to_string(&ci).unwrap());
    let ci_path = fixture.root.join("release-ci.toml");
    fs::write(&ci_path, &original).unwrap();
    success(fixture.run(&["env", "import", "--from-ci", "release-ci.toml"]));
    assert_eq!(fs::read_to_string(&ci_path).unwrap(), original);
    assert!(!fixture.root.join("release-env.lock").exists());
    success(fixture.run(&["env", "import", "--from-ci", "release-ci.toml", "--apply"]));
    let text = fs::read_to_string(&ci_path).unwrap();
    assert!(text.contains("# retained CI comment"));
    let updated = relship::ci::config::load(&ci_path).unwrap();
    assert_eq!(
        updated.environment_lock.as_deref(),
        Some("release-env.lock")
    );
    assert!(updated.environments.is_empty());
    assert_eq!(updated.coordinator.rust_version, None);
    assert_eq!(updated.workers["linux"].runner.rust_version, None);
    assert_eq!(updated.delivery, ci.delivery);
    assert_eq!(updated.installs, ci.installs);
    let lock =
        environment::parse(&fs::read_to_string(fixture.root.join("release-env.lock")).unwrap())
            .unwrap();
    assert_eq!(lock.planning_tools.rust_version.as_deref(), Some("1.96.0"));
    assert_eq!(
        environment::versions_for_target(&lock, "linux-x86_64-gnu")
            .unwrap()
            .rust_version
            .as_deref(),
        Some("1.96.0")
    );
    assert!(
        environment::validate_for_config(
            &lock,
            &relship::qualified::config::load(&fixture.root).unwrap()
        )
        .is_ok()
    );
}

#[cfg(unix)]
#[test]
fn environment_settings_refuse_symlink_lock_outputs() {
    let fixture = Fixture::new();
    let target = fixture.root.join("keep.txt");
    fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, fixture.root.join("release-env.lock")).unwrap();
    let output = fixture.run(&["env", "import", "--profile", "profile.json", "--apply"]);
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(target).unwrap(), "keep");
}
