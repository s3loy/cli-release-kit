mod common;
use common::Fixture;
use relship::{
    config, execute,
    model::{Config, Plan, Receipt},
    plan, verify,
};
use std::fs;

#[cfg(unix)]
fn helper_fixture(explicit: bool, fail_behavior: bool) -> Fixture {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("src/bin")).unwrap();
    fs::create_dir_all(fixture.root.join("release")).unwrap();
    let behavior = if fail_behavior {
        "std::process::exit(23)"
    } else {
        "println!(\"helper behavior passed\")"
    };
    fs::write(fixture.root.join("src/bin/sparrow-helper.rs"), format!(
        "fn main() {{ if std::env::args().nth(1).as_deref() == Some(\"--behavior\") {{ {behavior}; }} else {{ std::process::exit(19); }} }}\n"
    )).unwrap();
    fs::write(fixture.root.join("release/check-helper.sh"),
        "set -eu\nobserved=$(\"$KIT_ARCHIVE_DIR/sparrow-helper\" --behavior)\ntest \"$observed\" = 'helper behavior passed'\nprintf 'checked helper behavior\\n'\n"
    ).unwrap();
    let path = fixture.root.join("release.toml");
    let mut text = fs::read_to_string(&path).unwrap().replace(
        "binaries = [\"sparrow\"]",
        "binaries = [\"sparrow\", \"sparrow-helper\"]\nchecks = [{command = [\"sh\", \"release/check-helper.sh\"]}]",
    );
    if explicit {
        text = text.replace(
            "binaries = [\"sparrow\", \"sparrow-helper\"]",
            "binaries = [\"sparrow\", \"sparrow-helper\"]\nversion-binaries = [\"sparrow\"]",
        );
    }
    fs::write(path, text).unwrap();
    fixture.commit();
    fixture
}

#[cfg(unix)]
#[test]
fn omitted_selection_keeps_every_binary_version_check() {
    let fixture = helper_fixture(false, false);
    let saved = plan::create(&fixture.root).unwrap();
    assert_eq!(
        saved
            .tasks
            .iter()
            .filter(|task| task.kind == "version-check")
            .count(),
        2
    );
    assert!(saved.products[0].version_binaries.is_none());
    let output = fixture.output("default-all");
    assert!(execute::run(&fixture.root, &saved, &output, false).is_err());
    assert!(!output.join("verified").exists());
    let commands: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("logs/commands.json")).unwrap()).unwrap();
    assert!(
        commands
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["label"] == "version-0-0-1" && entry["exit_code"] == 19)
    );
}

#[cfg(unix)]
#[test]
fn explicit_primary_selection_runs_helper_behavior_and_offline_verify() {
    let fixture = helper_fixture(true, false);
    let saved = plan::create(&fixture.root).unwrap();
    let versions: Vec<_> = saved
        .tasks
        .iter()
        .filter(|task| task.kind == "version-check")
        .collect();
    assert_eq!(versions.len(), 1);
    assert!(versions[0].command[0].ends_with("/sparrow"));
    assert!(saved.tasks.iter().any(|task| task.kind == "product-check"));
    let encoded = serde_json::to_value(&saved).unwrap();
    assert_eq!(
        encoded["config"]["products"][0]["version-binaries"],
        serde_json::json!(["sparrow"])
    );
    assert_eq!(
        encoded["products"][0]["version_binaries"],
        serde_json::json!(["sparrow"])
    );
    let output = fixture.output("selected-primary");
    assert_eq!(
        execute::run(&fixture.root, &saved, &output, false)
            .unwrap()
            .status,
        "verified"
    );
    assert_eq!(
        fs::read_to_string(output.join("logs/check-0-0-0.stdout")).unwrap(),
        "checked helper behavior\n"
    );
    assert!(verify::verify(&fixture.root, &output).is_ok());
    let mut changed = saved.clone();
    changed.products[0].version_binaries = None;
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::validate_saved(&fixture.root, &changed).is_err());
}

#[cfg(unix)]
#[test]
fn failed_helper_behavior_never_exposes_verified_selection() {
    let fixture = helper_fixture(true, true);
    let saved = plan::create(&fixture.root).unwrap();
    let output = fixture.output("helper-failed");
    assert!(execute::run(&fixture.root, &saved, &output, false).is_err());
    assert!(!output.join("verified").exists());
    let receipt: Receipt =
        serde_json::from_slice(&fs::read(output.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt.status, "failed");
    assert!(receipt.error.unwrap().contains("check-0-0-0.stderr"));
}

#[test]
fn invalid_version_selections_fail_contract_validation() {
    let base: Config = toml::from_str(
        r#"
schema = 1
targets = ["aarch64-apple-darwin"]
[[products]]
package = "sparrow"
binaries = ["sparrow", "sparrow-helper"]
checks = [{command = ["sh", "release/check.sh"]}]
"#,
    )
    .unwrap();
    for (selected, remove_checks, message) in [
        (vec![], false, "nonempty"),
        (vec!["sparrow", "sparrow"], false, "duplicate"),
        (vec!["sparrow", "outside"], false, "shipped binaries"),
        (vec!["sparrow-helper"], false, "primary binary"),
        (vec!["sparrow"], true, "behavior checks"),
    ] {
        let mut config = base.clone();
        config.products[0].version_binaries =
            Some(selected.into_iter().map(str::to_owned).collect());
        if remove_checks {
            config.products[0].checks.clear();
        }
        let error = config::validate(&config).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
    for selected in [
        None,
        Some(vec!["sparrow".into()]),
        Some(vec!["sparrow-helper".into(), "sparrow".into()]),
    ] {
        let mut config = base.clone();
        config.products[0].version_binaries = selected;
        assert!(config::validate(&config).is_ok());
    }
}

#[test]
fn absent_optional_selection_preserves_pre_extension_plan_identity() {
    // Standalone schema-1 fixture encoded with the pre-extension field layout.
    let legacy = r#"{
"schema":1,"id":"fe88ff0c7b3687fe6a4c79d86f2861d449e388e969f5bd4a6cb77b0d0e23919f",
"implementation":"cli-release-kit-engine/0.1.0",
"source":{"commit":"old-commit","tree":"old-tree","files":{}},
"config":{"schema":1,"targets":["aarch64-apple-darwin"],"products":[{
"package":"sparrow","manifest":"Cargo.toml","binaries":["sparrow"],"assets":[],
"features":[],"default-features":true,"checks":[],"version-args":["--version"]}],
"generated":[],"prepare":[],"timeout-seconds":1200},
"products":[{"package":"sparrow","manifest":"Cargo.toml","version":"0.4.2",
"binaries":["sparrow"],"assets":[],"features":[],"default_features":true,
"checks":[],"version_args":["--version"]}],"outputs":[],"tasks":[]
}"#;
    let saved: Plan = serde_json::from_str(legacy).unwrap();
    assert_eq!(saved.id, plan::id(&saved).unwrap());
    assert!(saved.config.products[0].version_binaries.is_none());
    assert!(saved.products[0].version_binaries.is_none());
    let encoded = serde_json::to_string(&saved).unwrap();
    assert!(!encoded.contains("version-binaries") && !encoded.contains("version_binaries"));

    // Also check the retained local foundation evidence when available, read-only.
    let retained = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/engine-acceptance-20261028/plan.json");
    if retained.exists() {
        let saved = plan::load(&retained).unwrap();
        assert_eq!(saved.id, plan::id(&saved).unwrap());
    }
}
