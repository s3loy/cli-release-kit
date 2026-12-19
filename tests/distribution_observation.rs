mod common;

use common::{Fixture, checked};
use relship::{execute, plan};
use serde_json::{Value, json};
use std::{fs, process::Command};

fn embedded(html: &str) -> Value {
    let (_, data) = html
        .split_once(r#"<script id="data" type="application/json">"#)
        .unwrap();
    let (data, _) = data.split_once("</script>").unwrap();
    serde_json::from_str(data).unwrap()
}

#[test]
fn version_page_treats_metadata_as_text_and_refuses_to_clobber_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("input.json");
    let output = dir.path().join("inventory.html");
    let name = "</script><img src=x onerror=alert(1)>";
    let input = json!([{"repo":"repo","version":"1","binname":name,
        "maintainers":["private@example.invalid"]}]);
    fs::write(&raw, input.to_string()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_relship-lab"));
    command
        .current_dir(dir.path())
        .env("PATH", dir.path())
        .args([
            "distribution",
            "versions",
            "sparrow",
            "--input",
            "input.json",
            "--format",
            "html",
            "--output",
            "inventory.html",
            "--expect",
            "missing",
        ]);
    assert!(checked(&mut command).stdout.is_empty());
    let body = fs::read_to_string(&output).unwrap();
    assert!(!body.contains(name));
    assert!(!body.contains("private@example.invalid"));
    assert!(!body.contains("innerHTML"));
    assert!(body.contains("default-src 'none'"));
    let value = embedded(&body);
    assert_eq!(value["repology"]["packages"][0]["display_name"], name);
    assert_eq!(
        value["repology"]["missing_repositories"],
        json!(["missing"])
    );
    assert!(value["repology"]["source"]["observed_at_unix"].is_null());
    assert!(!command.output().unwrap().status.success());
    assert_eq!(fs::read_to_string(&output).unwrap(), body);
}

#[test]
fn combined_inventory_binds_the_local_version_and_digest_without_claiming_publication() {
    let f = Fixture::new();
    let plan = plan::create(&f.root).unwrap();
    let dir = f.output("attempt");
    let receipt = execute::run(&f.root, &plan, &dir, false).unwrap();
    let archive = &receipt.artifacts[0];
    let size = dir
        .join("verified")
        .join(&archive.filename)
        .metadata()
        .unwrap()
        .len();
    let gh = f.output("release.json");
    let rp = f.output("repology.json");
    let api = "https://api.github.com/repos/test/sparrow/releases";
    fs::write(
        &gh,
        json!({
            "id":10, "tag_name":"v0.4.2", "url":format!("{api}/10"),
            "prerelease":false, "draft":false, "published_at":"2026-01-13T01:02:03Z",
            "assets":[{"id":11,"name":archive.filename,"url":format!("{api}/assets/11"),
                "size":size,"state":"uploaded","digest":format!("sha256:{}",archive.sha256)}]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        &rp,
        json!([
            {"repo":"arch","version":"0.4.2","origversion":"0.4.2-2","status":"outdated"},
            {"repo":"aur","version":"0.4.4","status":"newest"},
            {"repo":"third","version":"0.4.1","status":"published"},
            {"repo":"vendor","version":"0.4.1","status":"matched"}
        ])
        .to_string(),
    )
    .unwrap();
    let review = |format: &str| {
        let mut c = f.command(&["distribution", "report", "--attempt"]);
        c.arg(&dir)
            .args([
                "--github",
                "test/sparrow",
                "--tag",
                "v0.4.2",
                "--github-input",
            ])
            .arg(&gh)
            .args(["--repology", "sparrow", "--repology-input"])
            .arg(&rp)
            .args(["--expect", "homebrew", "--format", format]);
        c
    };
    let value: Value = serde_json::from_slice(&checked(&mut review("json")).stdout).unwrap();
    assert_eq!(value["artifacts"][0]["sha256"], archive.sha256);
    assert_eq!(value["github"]["matched_count"], 1);
    assert_eq!(value["github"]["published_count"], 0);
    assert_eq!(value["github"]["source"]["mode"], "offline");
    assert_eq!(value["repology"]["requested_version"], "0.4.2");
    assert_eq!(value["repology"]["packages"][0]["exact_match"], true);
    assert_eq!(value["repology"]["packages"][1]["exact_match"], false);
    assert_eq!(value["repology"]["packages"][2]["status"], "published");
    assert_eq!(value["repology"]["packages"][3]["status"], "matched");
    assert_eq!(
        value["repology"]["missing_repositories"],
        json!(["homebrew"])
    );
    assert_eq!(value["publication_ready"], false);
    let html = String::from_utf8(checked(&mut review("html")).stdout).unwrap();
    assert_eq!(embedded(&html), value);
    if let Some(browser) = std::env::var_os("RELSHIP_TEST_CHROMIUM") {
        check_browser(&f, &browser, &html);
    }
    for format in ["table", "markdown"] {
        let text = String::from_utf8(checked(&mut review(format)).stdout).unwrap();
        assert!(text.contains(&archive.filename) && text.contains(&archive.sha256));
        assert!(text.contains("matched") && text.contains("homebrew"));
    }
    let protected = dir.join("verified/report.html");
    assert!(
        !review("html")
            .arg("--output")
            .arg(&protected)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!protected.exists());
    let output = f.output("report.html");
    fs::write(&rp, "wrong response").unwrap();
    assert!(
        !review("html")
            .arg("--output")
            .arg(&output)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(!output.exists());
}

// Run against a copy of the generated fixture only. A browser is optional for
// local development and never needed to create or verify a package.
fn check_browser(f: &Fixture, browser: &std::ffi::OsStr, html: &str) {
    let page = f.output("browser.html");
    let script = include_str!("distribution_browser.js");
    fs::write(
        &page,
        html.replace("</body>", &format!("<script>{script}</script></body>")),
    )
    .unwrap();
    let output = checked(
        Command::new(browser)
            .args([
                "--headless",
                "--disable-background-networking",
                "--no-first-run",
            ])
            .arg(format!("--user-data-dir={}", f.output("profile").display()))
            .arg("--dump-dom")
            .arg(page.canonicalize().unwrap()),
    );
    let dom = String::from_utf8(output.stdout).unwrap();
    let body = dom
        .split("<body")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(body.contains(r#"data-browser-check="passed""#), "{body}");
    eprintln!("Offline distribution page passed the browser checks.");
}
