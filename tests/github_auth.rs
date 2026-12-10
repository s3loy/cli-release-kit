#![cfg(unix)]

use relship::{
    github::{
        model::{Asset, Plan, Receipt, Repository},
        plan,
    },
    model::IMPLEMENTATION,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Sandbox {
    temp: TempDir,
    bin: PathBuf,
    log: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(temp.path().join("home")).unwrap();
        fs::create_dir(temp.path().join("work")).unwrap();
        let log = temp.path().join("gh-calls.log");
        Self { temp, bin, log }
    }

    fn command(&self) -> Command {
        self.command_for(env!("CARGO_BIN_EXE_relship-lab"))
    }

    fn command_for(&self, executable: &str) -> Command {
        let mut command = Command::new(executable);
        command
            .arg("--project")
            .arg(self.temp.path().join("absent-source"))
            .current_dir(self.temp.path().join("work"))
            .env_clear()
            .env("PATH", &self.bin)
            .env("HOME", self.temp.path().join("home"))
            .env("GH_CONFIG_DIR", self.temp.path().join("gh-config"))
            .env("KIT_TEST_GH_LOG", &self.log);
        command
    }

    fn gh(&self, body: &str) {
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$KIT_TEST_GH_LOG\"\n\
             if [ \"${{GH_TOKEN+x}}\" = x ] || [ \"${{GITHUB_TOKEN+x}}\" = x ]; then\n\
               printf '%s\\n' inherited-environment-token >> \"$KIT_TEST_GH_LOG\"\n\
               exit 81\n\
             fi\n{body}\n"
        );
        let path = self.bin.join("gh");
        fs::write(&path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn calls(&self) -> String {
        match fs::read_to_string(&self.log) {
            Ok(calls) => calls,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => panic!("read helper calls: {error}"),
        }
    }
}

fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn displayed(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn primary_and_legacy_binary_help_and_version_are_available_without_source_or_credentials() {
    let sandbox = Sandbox::new();
    for (executable, name) in [
        (env!("CARGO_BIN_EXE_relship-lab"), "relship-lab"),
        (
            env!("CARGO_BIN_EXE_cli-release-kit-engine"),
            "cli-release-kit-engine",
        ),
    ] {
        let help = checked(sandbox.command_for(executable).arg("--help"));
        let help = String::from_utf8(help.stdout).unwrap();
        assert!(help.contains(&format!("Usage: {name} ")), "{help}");
        for option in ["--project", "github", "rehearse", "status", "verify"] {
            assert!(help.contains(option), "missing {option}: {help}");
        }
        let version = checked(sandbox.command_for(executable).arg("--version"));
        assert_eq!(
            String::from_utf8(version.stdout).unwrap().trim(),
            format!("{name} {}", env!("CARGO_PKG_VERSION"))
        );
    }
    assert!(sandbox.calls().is_empty());
}

#[test]
fn github_auth_help_is_available_without_source_or_credentials() {
    let sandbox = Sandbox::new();
    let github = checked(sandbox.command().args(["github", "--help"]));
    let help = String::from_utf8(github.stdout).unwrap();
    for option in [
        "--account",
        "auth",
        "plan",
        "stage",
        "resume",
        "verify",
        "status",
    ] {
        assert!(help.contains(option), "missing {option}: {help}");
    }
    let auth = checked(sandbox.command().args(["github", "auth", "--help"]));
    let help = String::from_utf8(auth.stdout).unwrap();
    for action in ["accounts", "status"] {
        assert!(help.contains(action), "missing {action}: {help}");
    }
    let status = checked(
        sandbox
            .command()
            .args(["github", "auth", "status", "--help"]),
    );
    let help = String::from_utf8(status.stdout).unwrap();
    for option in ["--repo", "--json", "--account"] {
        assert!(help.contains(option), "missing {option}: {help}");
    }
    assert!(sandbox.calls().is_empty());
}

#[test]
fn accounts_are_source_free_and_only_expose_safe_github_account_fields() {
    let sandbox = Sandbox::new();
    sandbox.gh(
        r#"if [ "$1 $2" != 'auth status' ]; then exit 82; fi
printf '%s\n' '{"hosts":{"github.com":[{"host":"github.com","login":"alice","active":true,"state":"success","token":"listed-token-secret","oauth_token":"listed-oauth-secret","tokenSource":"keyring","scopes":"repo"},{"host":"github.com","login":"bob","active":false,"state":"failure","token":"other-token-secret"}],"git.example.invalid":[{"host":"git.example.invalid","login":"enterprise-user","active":true,"state":"success"}]}}'"#,
    );
    let output = checked(
        sandbox
            .command()
            .args(["github", "auth", "accounts", "--json"])
            .env("GH_TOKEN", "environment-token-secret")
            .env("GITHUB_TOKEN", "other-environment-token-secret"),
    );
    let accounts: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let by_login: BTreeMap<_, _> = accounts
        .into_iter()
        .map(|account| (account["login"].as_str().unwrap().to_owned(), account))
        .collect();
    assert_eq!(
        by_login,
        BTreeMap::from([
            (
                "alice".to_owned(),
                json!({"host":"github.com","login":"alice","active":true,"state":"success"}),
            ),
            (
                "bob".to_owned(),
                json!({"host":"github.com","login":"bob","active":false,"state":"failure"}),
            ),
        ])
    );
    let shown = displayed(&output);
    for secret in [
        "listed-token-secret",
        "listed-oauth-secret",
        "other-token-secret",
        "environment-token-secret",
        "tokenSource",
        "scopes",
        "enterprise-user",
    ] {
        assert!(!shown.contains(secret), "unsafe account output: {shown}");
    }
    let calls = sandbox.calls();
    assert_eq!(calls.lines().count(), 1, "{calls}");
    assert!(calls.starts_with("auth status "), "{calls}");
    assert!(!calls.contains("switch"), "{calls}");
    assert!(!calls.contains("inherited-environment-token"), "{calls}");
}

#[test]
fn missing_selected_account_fails_without_environment_fallback_or_helper_diagnostics() {
    let sandbox = Sandbox::new();
    sandbox.gh(r#"if [ "$1 $2" != 'auth token' ]; then exit 82; fi
printf '%s\n' helper-stdout-secret
printf '%s\n' helper-stderr-secret >&2
exit 1"#);
    let output = sandbox
        .command()
        .args([
            "github",
            "--account",
            "missing-account",
            "auth",
            "status",
            "--json",
        ])
        // Invalid token bytes also keep an accidental fallback from opening a socket.
        .env("GH_TOKEN", "environment-fallback-secret\n")
        .env("GITHUB_TOKEN", "other-fallback-secret\n")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let shown = displayed(&output);
    assert!(shown.contains("missing-account"), "{shown}");
    for secret in [
        "helper-stdout-secret",
        "helper-stderr-secret",
        "environment-fallback-secret",
        "other-fallback-secret",
        "token contains invalid characters",
    ] {
        assert!(!shown.contains(secret), "{shown}");
    }
    let calls = sandbox.calls();
    assert_eq!(calls.lines().count(), 1, "{calls}");
    assert!(calls.starts_with("auth token "), "{calls}");
    assert!(calls.contains("--user missing-account"), "{calls}");
    assert!(calls.contains("--hostname github.com"), "{calls}");
    assert!(calls.contains("--no-refresh"), "{calls}");
    assert!(!calls.contains("switch"), "{calls}");
    assert!(!calls.contains("inherited-environment-token"), "{calls}");
}

#[test]
fn default_auth_requires_environment_credentials_without_consulting_gh() {
    let sandbox = Sandbox::new();
    sandbox.gh("exit 84");
    let output = sandbox
        .command()
        .args(["github", "auth", "status", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let shown = displayed(&output);
    assert!(shown.contains("GH_TOKEN"), "{shown}");
    assert!(shown.contains("GITHUB_TOKEN"), "{shown}");
    assert!(sandbox.calls().is_empty());
}

#[test]
fn invalid_account_and_inapplicable_options_fail_before_consulting_gh() {
    let sandbox = Sandbox::new();
    sandbox.gh("exit 84");
    for args in [
        vec!["github", "--account", "bad/login", "auth", "status"],
        vec!["github", "--account", "alice\nother", "auth", "status"],
        vec!["github", "--account", "alice", "auth", "accounts", "--json"],
        vec!["github", "auth", "accounts", "--repo", "owner/repo"],
    ] {
        let output = sandbox.command().args(&args).output().unwrap();
        assert!(!output.status.success(), "{args:?}: {}", displayed(&output));
        assert!(sandbox.calls().is_empty(), "{args:?}: {}", sandbox.calls());
    }
}

fn saved_snapshot(output: &Path) -> Receipt {
    fs::create_dir(output).unwrap();
    fs::set_permissions(output, fs::Permissions::from_mode(0o700)).unwrap();
    let mut saved = Plan {
        schema: 1,
        id: String::new(),
        implementation: IMPLEMENTATION.to_owned(),
        engine_source_id: "0".repeat(64),
        collection_id: "1".repeat(64),
        policy_id: "2".repeat(64),
        source_commit: "a".repeat(40),
        repository: Repository {
            id: 1,
            full_name: "example/snapshot".to_owned(),
        },
        tag: "v1.0.0".to_owned(),
        create_tag_if_missing: false,
        title: "Snapshot fixture".to_owned(),
        notes: String::new(),
        prerelease: false,
        assets: vec![Asset {
            name: "SHA256SUMS".to_owned(),
            size: 0,
            sha256: "3".repeat(64),
        }],
    };
    saved.id = plan::id(&saved).unwrap();
    let receipt = Receipt {
        schema: 1,
        plan_id: saved.id.clone(),
        correlation: "b".repeat(32),
        status: "failed".to_owned(),
        release_id: None,
        pending: None,
        confirmed_assets: BTreeMap::new(),
        events: Vec::new(),
        updated_at_ms: 1,
        error: Some("Fixture stopped before any remote mutation".to_owned()),
    };
    fs::write(
        output.join("plan.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    fs::write(
        output.join("receipt.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    receipt
}

#[test]
fn saved_status_ignores_account_selection_without_tools_source_or_credentials() {
    let sandbox = Sandbox::new();
    let snapshot = sandbox.temp.path().join("draft");
    let saved = saved_snapshot(&snapshot);
    let output = checked(
        sandbox
            .command()
            .args([
                "github",
                "--account",
                "missing-account",
                "status",
                "--output",
            ])
            .arg(&snapshot)
            .arg("--json"),
    );
    let shown: Receipt = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(shown.plan_id, saved.plan_id);
    assert_eq!(shown.status, saved.status);
    assert_eq!(shown.error, saved.error);
    assert!(sandbox.calls().is_empty());
}

#[test]
fn legacy_alias_preserves_source_free_status_and_exit_semantics() {
    let sandbox = Sandbox::new();
    let snapshot = sandbox.temp.path().join("draft");
    let saved = saved_snapshot(&snapshot);
    let original_plan = fs::read(snapshot.join("plan.json")).unwrap();
    let original_receipt = fs::read(snapshot.join("receipt.json")).unwrap();
    let mut results = Vec::new();
    for executable in [
        env!("CARGO_BIN_EXE_relship-lab"),
        env!("CARGO_BIN_EXE_cli-release-kit-engine"),
    ] {
        let output = checked(
            sandbox
                .command_for(executable)
                .args([
                    "github",
                    "--account",
                    "missing-account",
                    "status",
                    "--output",
                ])
                .arg(&snapshot)
                .arg("--json"),
        );
        let shown: Receipt = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(shown.plan_id, saved.plan_id);
        assert_eq!(shown.status, saved.status);
        assert_eq!(shown.error, saved.error);
        results.push(output);

        let missing = sandbox
            .command_for(executable)
            .args(["github", "status", "--output"])
            .arg(sandbox.temp.path().join("missing-snapshot"))
            .arg("--json")
            .output()
            .unwrap();
        assert!(!missing.status.success(), "{}", displayed(&missing));
        assert!(missing.stdout.is_empty(), "{}", displayed(&missing));
        results.push(missing);
    }
    assert_eq!(results[0].status.code(), results[2].status.code());
    assert_eq!(results[0].stdout, results[2].stdout);
    assert_eq!(results[1].status.code(), results[3].status.code());
    assert_eq!(results[1].stderr, results[3].stderr);
    assert_eq!(fs::read(snapshot.join("plan.json")).unwrap(), original_plan);
    assert_eq!(
        fs::read(snapshot.join("receipt.json")).unwrap(),
        original_receipt
    );
    assert!(sandbox.calls().is_empty());
}
