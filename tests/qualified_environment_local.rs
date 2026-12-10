#![cfg(unix)]

use relship::{
    compatibility::{self, Architecture, Environment},
    qualified::{
        self,
        environment::{self, Lock, ToolVersions},
    },
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output},
};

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
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn independent_local_lock_drives_doctor_plan_and_saved_validation_without_ci() {
    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let root = base.join("source");
    let tools = base.join("tools");
    let goroot = base.join("go-root");
    let calls = base.join("go-calls");
    for directory in [&root, &tools, &goroot] {
        fs::create_dir_all(directory).unwrap();
    }
    fs::write(
        root.join("go.mod"),
        "module example.invalid/bird\ngo 1.27\ntoolchain go1.27.4\n",
    )
    .unwrap();
    fs::write(root.join("main.go"), "package main\nfunc main() {}\n").unwrap();
    fs::write(
        root.join("release.toml"),
        r#"schema = 5
environment-lock = "release-env.lock"
targets = ["linux-x86_64"]
[[products]]
id = "bird"
binaries = ["bird"]
build = {kind = "go", version = "1.2.3", packages = ["."]}
"#,
    )
    .unwrap();
    let mut profile = compatibility::Profile::linux_pure_go(Architecture::X86_64).unwrap();
    if let Environment::LinuxContainer { tools, .. } = &mut profile.environment {
        tools.extend(
            compatibility::language_tools_version("linux", "go", Architecture::X86_64, "1.27.4")
                .unwrap(),
        );
    }
    let versions = ToolVersions {
        go_version: Some("1.27.4".into()),
        ..Default::default()
    };
    let lock = Lock {
        schema: 1,
        planning_tools: versions.clone(),
        profiles: BTreeMap::from([("local-go".into(), profile)]),
        targets: BTreeMap::from([("linux-x86_64".into(), "local-go".into())]),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::from([("local-go".into(), versions)]),
    };
    fs::write(
        root.join("release-env.lock"),
        environment::serialize(&lock).unwrap(),
    )
    .unwrap();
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
    let metadata = serde_json::json!({"Dir":root,"Name":"main","GoFiles":["main.go"],"Module":{"Main":true,"GoMod":root.join("go.mod")}});
    script(
        &tools.join("go"),
        &format!(
            "test \"$GOENV\" = off\ntest \"$GOWORK\" = off\ntest \"$GOTOOLCHAIN\" = local\ntest \"$CGO_ENABLED\" = 0\nprintf '%s\\n' \"$1\" >> {}\ncase \"$1\" in version) printf '%s\\n' 'go version go1.27.4 linux/amd64' ;; env) test \"$2\" = GOROOT; printf '%s\\n' {} ;; list) test \"$GOROOT\" = {}; printf '%s\\n' {} ;; *) exit 72 ;; esac",
            quote(calls.to_str().unwrap()),
            quote(goroot.to_str().unwrap()),
            quote(goroot.to_str().unwrap()),
            quote(&metadata.to_string())
        ),
    );
    let path = std::env::join_paths(
        std::iter::once(tools.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let report = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&root)
            .arg("doctor")
            .env("PATH", &path),
    );
    let report: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(report["ready_to_plan"], true, "{report:#}");
    assert_eq!(report["runtime_verified"], false);
    assert!(
        !fs::read_to_string(&calls).unwrap().contains("list"),
        "doctor ran metadata"
    );
    let output = base.join("plan.json");
    checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&root)
            .args(["plan", "--protocol", "6", "--output"])
            .arg(&output)
            .env("PATH", &path),
    );
    let plan = qualified::plan::load(&output).unwrap();
    assert!(plan.ci_config.is_none());
    assert!(plan.environment_lock.is_some());
    assert_eq!(plan.resolved[0].version, "1.2.3");
    let git = checked(Command::new("/bin/sh").args(["-c", "command -v git"]));
    symlink(
        String::from_utf8(git.stdout).unwrap().trim(),
        tools.join("git"),
    )
    .unwrap();
    script(
        &tools.join("go"),
        "echo 'saved validation invoked Go' >&2; exit 74",
    );
    checked(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "saved_independent_plan_validation_child",
                "--nocapture",
            ])
            .env("RELSHIP_TEST_INDEPENDENT_SOURCE", &root)
            .env("RELSHIP_TEST_INDEPENDENT_PLAN", &output)
            .env("PATH", &tools),
    );
}

#[test]
fn saved_independent_plan_validation_child() {
    let Some(root) = std::env::var_os("RELSHIP_TEST_INDEPENDENT_SOURCE") else {
        return;
    };
    let plan = qualified::plan::load(Path::new(
        &std::env::var_os("RELSHIP_TEST_INDEPENDENT_PLAN").unwrap(),
    ))
    .unwrap();
    qualified::plan::validate_saved(Path::new(&root), &plan).unwrap();
}
