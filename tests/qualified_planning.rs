#![cfg(unix)]

use relship::{ci, qualified};
use serde_json::json;
use std::{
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

fn script(path: &Path, content: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{content}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn ci_config() -> ci::model::Config {
    serde_json::from_value(json!({
        "schema": 1, "execution-protocol": 6,
        "engine": {"version": env!("CARGO_PKG_VERSION"), "source-id": relship::cohort::model::ENGINE_SOURCE_ID, "contract": 1},
        "installs": {"linux-x86_64": {"url": "https://example.invalid/relship", "sha256": "1".repeat(64), "format": "binary"}},
        "coordinator": {"host": "linux-x86_64", "runs-on": ["ubuntu-24.04"], "rust-version": "1.96.0", "go-version": "1.27.4"},
        "workers": {"linux": {"runner": {"host": "linux-x86_64", "runs-on": ["ubuntu-24.04"], "rust-version": "1.96.0", "go-version": "1.27.4"}, "targets": ["linux-x86_64-gnu", "linux-x86_64"]}},
        "trusted": {"branch": "main", "environment": "seal", "signing-secret": "SIGNING_KEY"},
        "delivery": {"repository": "fixture/releases", "environment": "delivery", "policy": "trust.toml"}
    })).unwrap()
}

#[test]
fn qualified_planning_uses_exact_tools_and_saved_validation_needs_no_compiler() {
    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let root = base.join("source");
    let tools = base.join("tools");
    let exact = tools.join("exact");
    let goroot = base.join("reviewed-go");
    let cargo_home = base.join("cargo-home");
    for directory in [
        root.join("rust/src"),
        root.join("go"),
        exact.clone(),
        goroot.clone(),
        cargo_home.clone(),
    ] {
        fs::create_dir_all(directory).unwrap();
    }
    fs::write(
        root.join("rust/Cargo.toml"),
        "[package]\nname='rustbird'\nversion='1.2.3'\nedition='2024'\n[workspace]\n",
    )
    .unwrap();
    fs::write(root.join("rust/Cargo.lock"), "version = 4\n").unwrap();
    fs::write(root.join("rust/src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(
        root.join("go/go.mod"),
        "module example.invalid/gobird\n\ngo 1.20\n",
    )
    .unwrap();
    fs::write(root.join("go/main.go"), "package main\nfunc main() {}\n").unwrap();
    fs::write(
        root.join("release.toml"),
        r#"schema = 5
targets = ["linux-x86_64-gnu", "linux-x86_64"]
[[products]]
id = "rustbird"
directory = "rust"
binaries = ["rustbird"]
targets = ["linux-x86_64-gnu"]
build = {kind = "rust", package = "rustbird"}
[[products]]
id = "gobird"
directory = "go"
binaries = ["gobird"]
targets = ["linux-x86_64"]
build = {kind = "go", version = "1.2.3", packages = ["."]}
"#,
    )
    .unwrap();
    let ci = ci_config();
    ci::config::validate(&ci).unwrap();
    fs::write(
        root.join("release-ci.toml"),
        toml::to_string_pretty(&ci).unwrap(),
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

    let mut local_runner = ci.coordinator.clone();
    local_runner.host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let toolchain = format!("1.96.0-{}", ci::config::rust_host(&local_runner).unwrap());
    let cargo = exact.join("cargo");
    let rustc = exact.join("rustc");
    let rust_metadata = json!({
        "workspace_root": root.join("rust"), "workspace_members": ["rustbird-fixture"],
        "packages": [{"id": "rustbird-fixture", "name": "rustbird", "version": "1.2.3", "source": null,
            "manifest_path": root.join("rust/Cargo.toml"), "features": {},
            "targets": [{"name": "rustbird", "kind": ["bin"], "src_path": root.join("rust/src/main.rs")}]}],
        "resolve": {"nodes": [{"id": "rustbird-fixture", "features": []}]}
    });
    script(
        &tools.join("rustup"),
        &format!(
            "test \"$1 $2 $3\" = 'which --toolchain {toolchain}'\ncase \"$4\" in cargo) printf '%s\\n' {} ;; rustc) printf '%s\\n' {} ;; *) exit 70 ;; esac",
            quote(cargo.to_str().unwrap()),
            quote(rustc.to_str().unwrap())
        ),
    );
    script(
        &rustc,
        "test \"$1\" = --version\nprintf '%s\\n' 'rustc 1.96.0 (fixture)'",
    );
    script(
        &cargo,
        &format!(
            "test \"$RUSTUP_TOOLCHAIN\" = {}\ntest \"$RUSTC\" = {}\ncase \"$1\" in --version) printf '%s\\n' 'cargo 1.96.0 (fixture)' ;; metadata) printf '%s\\n' {} ;; *) exit 71 ;; esac",
            quote(&toolchain),
            quote(rustc.to_str().unwrap()),
            quote(&rust_metadata.to_string())
        ),
    );
    let go_metadata = json!({"Dir": root.join("go"), "Name": "main", "GoFiles": ["main.go"], "Module": {"Main": true, "GoMod": root.join("go/go.mod")}});
    script(
        &tools.join("go"),
        &format!(
            "test \"$GOENV\" = off\ntest \"$GOWORK\" = off\ntest \"$GOTOOLCHAIN\" = local\ntest \"$CGO_ENABLED\" = 0\ncase \"$1\" in version) printf '%s\\n' 'go version go1.27.4 linux/amd64' ;; env) test \"$2\" = GOROOT; printf '%s\\n' {} ;; list) test \"$GOROOT\" = {}; printf '%s\\n' {} ;; *) exit 72 ;; esac",
            quote(goroot.to_str().unwrap()),
            quote(goroot.to_str().unwrap()),
            quote(&go_metadata.to_string())
        ),
    );
    for name in ["cargo", "rustc"] {
        script(
            &tools.join(name),
            "echo 'ambient compiler invoked' >&2; exit 73",
        );
    }
    let path = std::env::join_paths(
        std::iter::once(tools.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let output = base.join("plan.json");
    checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&root)
            .args(["plan", "--protocol", "6", "--output"])
            .arg(&output)
            .env("PATH", path)
            .env("CARGO_HOME", &cargo_home)
            .env("RUSTUP_TOOLCHAIN", "ambient-toolchain-must-not-win"),
    );
    let plan = qualified::plan::load(&output).unwrap();
    assert_eq!(plan.builds.len(), 2);
    assert_eq!(
        plan.resolved
            .iter()
            .map(|r| r.version.as_str())
            .collect::<Vec<_>>(),
        ["1.2.3", "1.2.3"]
    );
    assert!(plan.ci_config.is_some());

    // Revalidation uses the saved source inputs and resolutions on workers.
    // Only Git remains available; all compiler entry points fail if invoked.
    let git = checked(Command::new("/bin/sh").args(["-c", "command -v git"]));
    symlink(
        String::from_utf8(git.stdout).unwrap().trim(),
        tools.join("git"),
    )
    .unwrap();
    for path in [
        tools.join("cargo"),
        tools.join("rustc"),
        tools.join("rustup"),
        tools.join("go"),
        cargo,
        rustc,
    ] {
        script(
            &path,
            "echo 'saved validation invoked a compiler' >&2; exit 74",
        );
    }
    checked(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "saved_plan_validation_child", "--nocapture"])
            .env("RELSHIP_TEST_SAVED_SOURCE", &root)
            .env("RELSHIP_TEST_SAVED_PLAN", &output)
            .env("CARGO_HOME", cargo_home)
            .env("PATH", tools),
    );
}

#[test]
fn saved_plan_validation_child() {
    let Some(root) = std::env::var_os("RELSHIP_TEST_SAVED_SOURCE") else {
        return;
    };
    let plan = qualified::plan::load(Path::new(
        &std::env::var_os("RELSHIP_TEST_SAVED_PLAN").unwrap(),
    ))
    .unwrap();
    qualified::plan::validate_saved(Path::new(&root), &plan).unwrap();
}
