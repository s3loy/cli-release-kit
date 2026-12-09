use relship::{
    compatibility::{self, Architecture, Environment},
    qualified::{
        config, doctor,
        environment::{self, Lock, ToolVersions},
    },
};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn commit(root: &Path) {
    git(root, &["add", "--all"]);
    git(
        root,
        &[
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
        ],
    );
}

fn fixture() -> tempfile::TempDir {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    git(root, &["init", "-q"]);
    fs::write(
        root.join("CMakeLists.txt"),
        "cmake_minimum_required(VERSION 3.20)\nproject(bird C)\n",
    )
    .unwrap();
    fs::write(
        root.join("release.toml"),
        r#"schema = 5
environment-lock = "release-env.lock"
targets = ["linux-x86_64-gnu"]
[[products]]
id = "bird"
binaries = ["bird"]
build = {kind = "cmake", version = "1.2.3", binary-targets = [{binary = "bird", target = "bird"}]}
"#,
    )
    .unwrap();
    let mut profile = compatibility::Profile::linux_glibc217(Architecture::X86_64).unwrap();
    environment::freeze_linux_support(&mut profile).unwrap();
    let lock = Lock {
        schema: 1,
        planning_tools: ToolVersions::default(),
        profiles: BTreeMap::from([("linux".into(), profile)]),
        targets: BTreeMap::from([("linux-x86_64-gnu".into(), "linux".into())]),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::new(),
    };
    fs::write(
        root.join("release-env.lock"),
        environment::serialize(&lock).unwrap(),
    )
    .unwrap();
    commit(root);
    temporary
}

#[test]
fn locked_cmake_doctor_does_not_require_a_global_tool_or_claim_runtime_acceptance() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    let before = git(
        &root,
        &["status", "--porcelain=v1", "--untracked-files=all"],
    );
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(report["ready_to_plan"], true, "{report:#}");
    assert_eq!(report["runtime_verified"], false);
    assert_eq!(report["publication_ready"], false);
    assert_eq!(report["toolchain"]["cmake"]["source"], "pinned-archive");
    assert_eq!(
        report["environments"]["bird@linux-x86_64-gnu"]["qualified"],
        false
    );
    assert_eq!(report["checks"]["planning_tools"]["status"], "ok");
    assert_eq!(
        git(
            &root,
            &["status", "--porcelain=v1", "--untracked-files=all"]
        ),
        before
    );
}

#[test]
fn dirty_source_does_not_hide_the_separate_submodule_policy_diagnostic() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    git(
        &root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},deps/tool", head.trim()),
        ],
    );
    fs::write(root.join("untracked.txt"), "dirty source").unwrap();
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(report["checks"]["source"]["status"], "blocked");
    assert_eq!(report["checks"]["submodules"]["status"], "blocked");
    assert_eq!(
        report["checks"]["submodules"]["entries"][0]["path"],
        "deps/tool"
    );
    assert!(
        report["checks"]["submodules"]["entries"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("pinned-recursive")
    );
}

#[test]
fn pinned_recursive_doctor_reports_uninitialized_gitlinks_without_fetching() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    let text = fs::read_to_string(root.join("release.toml")).unwrap();
    fs::write(
        root.join("release.toml"),
        text.replacen(
            "targets =",
            "source.submodules = 'pinned-recursive'\ntargets =",
            1,
        ),
    )
    .unwrap();
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"tool\"]\npath = deps/tool\nurl = https://example.invalid/tool.git\n",
    )
    .unwrap();
    commit(&root);
    let head = git(&root, &["rev-parse", "HEAD"]);
    git(
        &root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},deps/tool", head.trim()),
        ],
    );
    git(
        &root,
        &[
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
            "pin submodule",
        ],
    );
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(
        report["checks"]["submodules"]["entries"][0]["initialized"],
        false
    );
    assert!(
        report["checks"]["submodules"]["entries"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("initialized locally")
    );
    assert!(!root.join("deps/tool/.git").exists());
}

#[test]
fn target_compiler_msrv_is_checked_even_when_metadata_compiler_is_new_enough() {
    let temporary = fixture();
    let root = temporary.path();
    let mut config = config::load(root).unwrap();
    config.products[0].build =
        relship::qualified::model::Builder::Existing(relship::v2::model::Builder::Rust {
            package: "bird".into(),
            manifest: "Cargo.toml".into(),
            features: Vec::new(),
            default_features: true,
        });
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = 'bird'\nversion = '1.2.3'\nrust-version = '1.97'\n",
    )
    .unwrap();
    let mut lock =
        environment::parse(&fs::read_to_string(root.join("release-env.lock")).unwrap()).unwrap();
    lock.planning_tools.rust_version = Some("1.97.0".into());
    lock.build_tools.insert(
        "linux".into(),
        ToolVersions {
            rust_version: Some("1.96.0".into()),
            ..Default::default()
        },
    );
    if let Environment::LinuxContainer { tools, .. } =
        &mut lock.profiles.get_mut("linux").unwrap().environment
    {
        tools.extend(
            compatibility::language_tools_version("linux", "rust", Architecture::X86_64, "1.96.0")
                .unwrap(),
        );
    }
    let error = doctor::preflight_requirements(root, &config, &lock).unwrap_err();
    assert!(format!("{error:#}").contains("minimum 1.97"));
}

#[test]
fn invalid_lock_is_a_structured_planning_blocker() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    fs::write(root.join("release-env.lock"), "schema = 999\n").unwrap();
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(report["checks"]["environment_lock"]["status"], "blocked");
    assert_eq!(report["runtime_verified"], false);
}

#[test]
fn doctor_uses_only_the_active_local_profile_for_target_diagnostics() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    let path = root.join("release-env.lock");
    let mut lock = environment::parse(&fs::read_to_string(&path).unwrap()).unwrap();
    let mut local = lock.profiles["linux"].clone();
    local.id = "local-linux-sdk".into();
    lock.profiles.insert("local".into(), local);
    lock.local_targets
        .insert("linux-x86_64-gnu".into(), "local".into());
    fs::write(path, environment::serialize(&lock).unwrap()).unwrap();
    commit(&root);
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(report["ready_to_plan"], true, "{report:#}");
    assert_eq!(
        report["environments"]["bird@linux-x86_64-gnu"]["profile"]["id"],
        "local-linux-sdk"
    );
    assert!(report["checks"].get("sdk:local").is_some());
    assert!(report["checks"].get("sdk:linux").is_none());
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn doctor_accepts_standalone_files_in_native_sdk_roots() {
    let temporary = fixture();
    let root = temporary.path().canonicalize().unwrap();
    let sdk_file = root.join("sdk-input");
    fs::write(&sdk_file, "standalone SDK input").unwrap();
    let path = sdk_file
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let roots = BTreeMap::from([(path.clone(), "1".repeat(64))]);
    let arch = Architecture::parse(std::env::consts::ARCH).unwrap();
    let os = std::env::consts::OS;
    let target = if os == "windows" {
        format!("{os}-{}-msvc", arch.name())
    } else {
        format!("{os}-{}", arch.name())
    };
    let expected = compatibility::NativeSdkExpectation {
        sdk_id: "fixture-sdk".into(),
        sdk_version: "fixture".into(),
        sdk_content_sha256: compatibility::NativeSdkExpectation::roots_digest(&roots).unwrap(),
        roots,
        environment: BTreeMap::new(),
        tool_sha256: BTreeMap::from([(path, "2".repeat(64))]),
    };
    let profile = compatibility::resolve_native6(os, arch, Some(expected)).unwrap();
    let lock = Lock {
        schema: 1,
        planning_tools: ToolVersions::default(),
        profiles: BTreeMap::from([("native".into(), profile)]),
        targets: BTreeMap::from([(target.clone(), "native".into())]),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::new(),
    };
    let mut config = config::load(&root).unwrap();
    config.targets = vec![target];
    fs::write(root.join("release.toml"), toml::to_string(&config).unwrap()).unwrap();
    fs::write(
        root.join("release-env.lock"),
        environment::serialize(&lock).unwrap(),
    )
    .unwrap();
    commit(&root);
    let report = doctor::inspect(&root).unwrap();
    assert_eq!(
        report["checks"]["sdk:native"]["missing_paths"],
        serde_json::json!([]),
        "{report:#}"
    );
    assert_eq!(report["checks"]["sdk:native"]["sdk_bytes_verified"], false);
}
