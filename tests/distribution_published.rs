use anyhow::{Context, Result};
use relship::{distribution::published, github::model::Asset, source::digest};
use serde_json::{Value, json};
use std::fs;

const BASE: &str = "https://api.github.com/repos/Owner/Tools/releases";
const REPO: &str = "owner/tools";
const TAG: &str = "cli/v2.0+meta";

fn local(name: &str) -> Asset {
    Asset {
        name: name.to_owned(),
        size: 4,
        sha256: digest(b"data"),
    }
}

fn remote(id: u64, name: &str) -> Value {
    json!({
        "id":id, "name":name, "state":"uploaded", "size":4, "url":format!("{BASE}/assets/{id}"),
        "digest":format!("sha256:{}", digest(b"data")), "uploader":{"login":"private-maintainer"}
    })
}

fn release() -> Value {
    json!({
        "id":99, "url":format!("{BASE}/99"), "tag_name":TAG,
        "draft":false, "prerelease":false, "published_at":"2024-02-29T22:14:12Z",
        "assets":[remote(1,"tool")], "body":"private-release-notes"
    })
}

fn replay(snapshot: &Value, artifacts: &[Asset]) -> Result<Value> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("unrelated-local-path.json");
    fs::write(&file, serde_json::to_vec(snapshot)?)?;
    Ok(serde_json::to_value(published::report(
        REPO,
        TAG,
        Some(&file),
        artifacts,
    )?)?)
}

#[test]
fn compares_every_file_and_does_not_trust_offline_publication() -> Result<()> {
    let mut snapshot = release();
    let mut mismatch = remote(2, "other.deb");
    mismatch["digest"] = json!(format!("sha256:{}", digest(b"diff")));
    let mut changed = remote(3, "different.rpm");
    changed["size"] = json!(55);
    let mut unknown = remote(4, "unknown.zip");
    unknown["digest"] = Value::Null;
    let mut pending = remote(5, "pending.tar.gz");
    pending["state"] = json!("open");
    snapshot["assets"] = json!([
        remote(1, "tool"),
        mismatch,
        remote(6, "extra"),
        changed,
        unknown,
        pending
    ]);
    let artifacts = [
        "tool",
        "absent",
        "pending.tar.gz",
        "unknown.zip",
        "other.deb",
        "different.rpm",
    ]
    .map(local);
    let result = replay(&snapshot, &artifacts)?;
    assert_eq!(result["source"]["mode"], "offline");
    assert_eq!(result["source"]["http_status"], Value::Null);
    assert_eq!(
        result["source"]["response_sha256"],
        digest(&serde_json::to_vec(&snapshot)?)
    );
    assert_eq!(
        result["source"]["api_url"],
        "https://api.github.com/repos/owner/tools/releases/tags/cli%2Fv2.0%2Bmeta"
    );
    assert_eq!(result["matched_count"], 1);
    assert_eq!(result["published_count"], 0);
    assert_eq!(result["extra_count"], 1);
    let observations: Vec<_> = result["assets"]
        .as_array()
        .context("missing asset observations")?
        .iter()
        .map(|row| {
            assert_eq!(row["published"], false);
            (&row["name"], &row["status"])
        })
        .collect();
    assert_eq!(
        json!(observations),
        json!([
            ["absent", "missing"],
            ["different.rpm", "size_mismatch"],
            ["extra", "extra"],
            ["other.deb", "digest_mismatch"],
            ["pending.tar.gz", "not_uploaded"],
            ["tool", "matched"],
            ["unknown.zip", "unverified"]
        ])
    );
    for private in [
        "private-maintainer",
        "private-release-notes",
        "unrelated-local-path",
    ] {
        assert!(!result.to_string().contains(private));
    }
    Ok(())
}

#[test]
fn draft_and_prerelease_are_distinct_from_a_regular_release() -> Result<()> {
    for (key, value, status) in [
        ("draft", json!(true), "draft"),
        ("prerelease", json!(true), "prerelease"),
        ("published_at", Value::Null, "unpublished"),
        ("draft", json!(false), "published"),
    ] {
        let mut snapshot = release();
        snapshot[key] = value;
        let result = replay(&snapshot, &[local("tool")])?;
        assert_eq!(result["release_status"], status);
        assert_eq!(result["published_count"], 0);
        assert_eq!(result["assets"][0]["status"], "matched");
    }
    Ok(())
}

#[test]
fn rejects_mismatched_identities_and_untrusted_or_ambiguous_assets() -> Result<()> {
    for (path, value) in [
        (
            "/url",
            json!("https://api.github.com/repos/other/tools/releases/99"),
        ),
        ("/id", json!(98)),
        ("/tag_name", json!("v1")),
        ("/published_at", json!("2025-02-29T00:00:00Z")),
        ("/published_at", json!("2026-01-20T00:60:00Z")),
        (
            "/assets/0/url",
            json!("https://api.github.com/repos/owner/other/releases/assets/1"),
        ),
        ("/assets/0/id", json!(2)),
        ("/assets/0/name", json!("../tool")),
        ("/assets/0/name", json!("fake\nname")),
        ("/assets/0/digest", json!("sha256:abc")),
        ("/assets/0/digest", json!("md5:abcd")),
        ("/assets", json!([remote(1, "tool"), remote(1, "other")])),
        ("/assets", json!([remote(1, "tool"), remote(2, "TOOL")])),
    ] {
        let mut snapshot = release();
        *snapshot.pointer_mut(path).context("bad fixture field")? = value;
        assert!(replay(&snapshot, &[local("tool")]).is_err(), "{path}");
    }
    assert!(replay(&release(), &[local("tool"), local("Tool")]).is_err());
    Ok(())
}

#[test]
fn rejects_bad_requests_and_unreadable_or_overlarge_snapshots() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let file = directory.path().join("release.json");
    fs::write(&file, serde_json::to_vec(&release())?)?;
    for (repo, tag) in [
        ("https://example.invalid/user/project", TAG),
        ("owner/../tools", TAG),
        ("owner/tools?x", TAG),
        (REPO, "v1?query"),
        (REPO, "v1#fragment"),
        (REPO, "../v1"),
        (REPO, "/v1"),
        (REPO, "release%2F1"),
    ] {
        let error = published::report(repo, tag, Some(&file), &[])
            .err()
            .context("accepted an invalid GitHub location")?;
        assert!(
            error
                .to_string()
                .contains(if repo == REPO { "tag" } else { "repository" })
        );
        assert!(!error.to_string().contains("mismatch"));
    }
    fs::write(&file, r#"{"message":"Not Found"}"#)?;
    assert!(published::report(REPO, TAG, Some(&file), &[]).is_err());
    fs::File::create(&file)?.set_len(16 * 1024 * 1024 + 1)?;
    assert!(published::report(REPO, TAG, Some(&file), &[]).is_err());
    assert!(published::report(REPO, TAG, Some(directory.path()), &[]).is_err());
    Ok(())
}
