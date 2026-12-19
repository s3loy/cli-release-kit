use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Output},
};

fn observe(project: &str, input: &[u8], args: &[&str]) -> Output {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("response.json"), input).unwrap();
    Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .current_dir(directory.path())
        .env("PATH", directory.path())
        .args([
            "distribution",
            "versions",
            project,
            "--input",
            "response.json",
        ])
        .args(args)
        .output()
        .unwrap()
}

fn read(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn rejected(output: Output) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(!message.contains("panicked") && !message.contains('\u{1b}'));
    assert!(!message.contains("private@example.invalid"));
}

#[test]
fn offline_versions_group_split_packages_and_match_the_requested_version_exactly() {
    let rows = json!([
        {"repo":"gentoo","version":"9999","status":"rolling","srcname":"app-misc/navi"},
        {"repo":"alpine","version":"2.0","origversion":"2.0-r1","status":"newest","binname":"navi-zsh","subrepo":"community","maintainers":["private@example.invalid"]},
        {"repo":"fedora","version":"1.0","visiblename":"rust-navi","srcname":"src","binnames":["navi-test","navi"],"status":"future"},
        {"repo":"alpine","version":"1.0","origversion":"1.0-r9","status":"outdated","binname":"navi","exact_match":false,"display_name":"spoofed"},
        {"repo":"optional","version":"1.0.0"},
        {"repo":"sub","version":"1.0","origversion":null,"binnames":["alternate"]}
    ]);
    let input = serde_json::to_vec(&rows).unwrap();
    let args = [
        "--format",
        "json",
        "--version",
        "1.0",
        "--expect",
        "fedora",
        "--expect",
        "homebrew",
        "--expect",
        "homebrew",
    ];
    let output = read(observe(
        "https://repology.org/project/navi/versions",
        &input,
        &args,
    ));
    assert_eq!(output, read(observe("navi", &input, &args)));
    assert!(!output.contains("private@example.invalid"));
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["schema"], 1);
    assert_eq!(report["project"], "navi");
    assert_eq!(report["project_status"], "observed");
    assert_eq!(report["source"]["mode"], "offline");
    assert!(report["source"]["http_status"].is_null());
    assert_eq!(
        report["source"]["api_url"],
        "https://repology.org/api/v1/project/navi"
    );
    assert_eq!(
        report["source"]["response_sha256"],
        relship::source::digest(&input)
    );
    assert_eq!(report["publication_ready"], false);
    assert_eq!(report["requested_version"], "1.0");
    assert_eq!(report["repository_count"], 5);
    assert_eq!(report["package_count"], 6);
    assert_eq!(
        report["expected_repositories"],
        json!(["fedora", "homebrew"])
    );
    assert_eq!(report["missing_repositories"], json!(["homebrew"]));
    assert_eq!(report["repositories"]["alpine"]["package_count"], 2);
    assert_eq!(report["repositories"]["alpine"]["exact_matches"], 1);
    assert_eq!(report["repositories"]["optional"]["exact_matches"], 0);
    assert_eq!(
        report["status_counts"],
        json!({"newest":1,"outdated":1,"rolling":1,"future":1,"unknown":2})
    );
    let packages = report["packages"].as_array().unwrap();
    assert_eq!(packages[0]["display_name"], "navi");
    assert_eq!(packages[0]["origversion"], "1.0-r9");
    assert_eq!(packages[0]["exact_match"], true);
    assert_eq!(packages[1]["display_name"], "navi-zsh");
    assert_eq!(packages[1]["exact_match"], false);
    assert_eq!(packages[1]["subrepo"], "community");
    assert_eq!(packages[2]["display_name"], "rust-navi");
    assert_eq!(packages[2]["binnames"], json!(["navi", "navi-test"]));
    assert_eq!(packages[3]["display_name"], "app-misc/navi");
    assert!(packages[4]["display_name"].is_null());
    assert_eq!(packages[5]["display_name"], "alternate");
}

#[test]
fn empty_input_array_is_a_distinct_observation_with_a_missing_watchlist() {
    let report: Value = serde_json::from_str(&read(observe(
        "relship",
        b"[]",
        &["--format", "json", "--expect", "arch"],
    )))
    .unwrap();
    assert_eq!(report["project_status"], "empty");
    assert_eq!(report["missing_repositories"], json!(["arch"]));
    assert_eq!(report["repositories"], json!({}));
    assert_eq!(report["packages"], json!([]));
    assert!(report["requested_version"].is_null());
}

#[test]
fn table_and_markdown_include_source_and_escape_projected_text() {
    let raw = br#"[{"repo":"aur","version":"1.0","status":"rolling","visiblename":"[click](https://invalid)|<img src=x>","summary":"private@example.invalid"}]"#;
    let plain = read(observe("navi", raw, &[]));
    assert!(plain.contains("1 repository, 1 package record"));
    assert!(plain.contains("rolling"));
    assert!(plain.contains("https://repology.org/project/navi/versions"));
    let markdown = read(observe(
        "navi",
        raw,
        &["--format", "markdown", "--version", "<b>"],
    ));
    assert!(markdown.contains("| Repository |"));
    assert!(markdown.contains("&#124;"));
    assert!(
        !markdown.contains("<img") && !markdown.contains("<b>") && !markdown.contains("[click]")
    );
    for output in [plain, markdown] {
        assert!(output.contains(&relship::source::digest(raw)));
        assert!(output.contains("Observation only"));
        assert!(!output.contains("private@example.invalid"));
    }
}

#[test]
fn reject_foreign_urls_paths_and_injected_parameters_before_observation() {
    for project in [
        "https://repology.org.invalid/project/navi/versions",
        "https://repology.org@invalid/project/navi/versions",
        "http://repology.org/project/navi/versions",
        "https://repology.org/project/navi/versions?x=1",
        "https://repology.org/project/navi//versions",
        "https://repology.org/project/navi/versions#title",
        "https://repology.org/project/../versions",
        "https://repology.org/project/%2f/versions",
        "https://repology.org/project//versions",
        "../private",
        "navi?x=1",
        "navi#x",
        "group/navi",
        "a\\b",
        "..",
    ] {
        rejected(observe(project, b"[]", &[]));
    }
    rejected(observe("navi", b"[]", &["--expect", "../arch"]));
    rejected(observe("navi", b"[]", &["--version", "x\ny"]));
}

#[test]
fn malformed_or_oversized_data_does_not_produce_a_partial_report() {
    for malformed in [
        "",
        "{}",
        "null",
        "bad json",
        "[{}]",
        r#"[{"repo":"a","version":"1"},{"repo":"b"}]"#,
        r#"[{"repo":"a","version":1}]"#,
        r#"[{"repo":"a","version":"1","binname":"x\u001b[0m"}]"#,
        r#"[{"repo":"a","version":"1","binnames":["ok","bad\n"]}]"#,
        r#"[{"repo":"a","version":"1","status":"\u202erolling"}]"#,
        r#"[{"repo":"a","version":""}]"#,
        r#"[{"repo":"private@example.invalid","version":"1"}]"#,
    ] {
        rejected(observe("navi", malformed.as_bytes(), &["--format", "json"]));
    }
    let mut excess = b"[]".to_vec();
    excess.resize(8 * 1024 * 1024 + 1, b' ');
    rejected(observe("navi", &excess, &[]));
}

#[test]
fn stable_parser_does_not_accept_distribution_commands() {
    let output = Command::new(env!("CARGO_BIN_EXE_relship"))
        .args([
            "distribution",
            "versions",
            "navi",
            "--input",
            "unreachable.json",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(output.stdout.is_empty());
    assert!(message.contains("experimental command"), "{message}");
    assert!(
        message.contains("relship-lab distribution --help"),
        "{message}"
    );
    assert!(!message.contains("unreachable.json"), "{message}");
}
