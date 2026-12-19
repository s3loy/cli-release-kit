//! Compare local artifacts with one GitHub release. This reader never authenticates,
//! uploads, follows a response URL, or requests the contents of a release asset.
use crate::{
    cohort::plan::is_digest,
    github::{model::Asset, plan},
    source::digest,
};
use anyhow::{Context, Result, ensure};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};
use ureq::Agent;

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');
const BUDGET: u64 = 16 * 1024 * 1024;
const PAGE_SIZE: usize = 100;
const MAX_ASSETS: usize = 2_000;

#[derive(Serialize)]
pub struct Report {
    pub repository: String,
    pub tag: String,
    pub release_url: String,
    pub release_status: &'static str,
    pub published_at: Option<String>,
    pub source: Source,
    pub assets: Vec<Comparison>,
    pub matched_count: usize,
    pub published_count: usize,
    pub extra_count: usize,
}

#[derive(Serialize)]
pub struct Source {
    pub mode: &'static str,
    observed_at_unix: Option<u64>,
    api_url: String,
    http_status: Option<u16>,
    response_sha256: String,
    asset_page_sha256: Vec<String>,
}

#[derive(Serialize)]
pub struct Comparison {
    pub name: String,
    pub status: &'static str,
    remote_state: Option<String>,
    remote_size: Option<u64>,
    remote_sha256: Option<String>,
    pub published: bool,
}

// Only the fields needed for identity and comparison survive deserialization.
#[derive(Deserialize)]
struct Release {
    id: u64,
    url: String,
    tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<Remote>,
}

#[derive(Deserialize)]
struct NotFound {
    message: String,
    documentation_url: String,
    status: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
struct Remote {
    id: u64,
    url: String,
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

fn bounded(reader: impl Read, remaining: &mut u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take(*remaining + 1)
        .read_to_end(&mut data)
        .map_err(|_| anyhow::anyhow!("could not read release metadata"))?;
    ensure!(
        data.len() as u64 <= *remaining,
        "release metadata exceeds 16 MiB"
    );
    *remaining -= data.len() as u64;
    Ok(data)
}

fn access_error(
    status: u16,
    retry_after: Option<u64>,
    remaining: Option<u64>,
    reset: Option<u64>,
    now: Option<u64>,
) -> anyhow::Error {
    // HTTP 403 also covers access denials. Only name a limit when there
    // is evidence of one. Neither the body nor raw headers belong in errors.
    let reason = if status == 429 || remaining == Some(0) || retry_after.is_some() {
        let until_reset = reset.zip(now).and_then(|(end, start)| {
            (remaining == Some(0) && end >= start).then(|| (end - start).saturating_add(1))
        });
        let delay = retry_after.max(until_reset).unwrap_or(60).max(1);
        format!("Rate limited. Wait at least {delay} seconds before retrying.")
    } else {
        "Check that the release and its assets are publicly accessible.".into()
    };
    anyhow::anyhow!(
        "GitHub release lookup returned HTTP {status}. {reason} Use --github-input FILE for a saved response or omit --github and --tag to skip GitHub."
    )
}

fn anonymous() -> impl FnMut(&str) -> Result<(u16, Vec<u8>)> {
    let agent = Agent::new_with_config(
        Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_resolve(Some(Duration::from_secs(10)))
            .user_agent(concat!("relship/", env!("CARGO_PKG_VERSION")))
            .build(),
    );
    let started = Instant::now();
    let mut remaining = BUDGET;
    move |url| {
        ensure!(
            started.elapsed() < Duration::from_secs(60),
            "release lookup timed out"
        );
        let mut response = agent
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2026-03-10")
            .call()
            .map_err(|_| anyhow::anyhow!("GitHub release lookup failed"))?;
        let code = response.status().as_u16();
        if matches!(code, 403 | 429) {
            let number = |name: &str| {
                response
                    .headers()
                    .get(name)?
                    .to_str()
                    .ok()?
                    .parse::<u64>()
                    .ok()
            };
            return Err(access_error(
                code,
                number("retry-after"),
                number("x-ratelimit-remaining"),
                number("x-ratelimit-reset"),
                super::observation_time(true),
            ));
        }
        let data = bounded(response.body_mut().as_reader(), &mut remaining)?;
        Ok((code, data))
    }
}

fn valid_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+@()".contains(&b))
}

fn remote_assets(base: &str, assets: Vec<Remote>) -> Result<BTreeMap<String, Remote>> {
    ensure!(assets.len() <= MAX_ASSETS, "too many release assets");
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut by_name = BTreeMap::new();
    for mut asset in assets {
        ensure!(
            asset.id != 0
                && asset
                    .url
                    .eq_ignore_ascii_case(&format!("{base}/assets/{}", asset.id)),
            "GitHub asset identity mismatch"
        );
        ensure!(
            valid_filename(&asset.name)
                && names.insert(asset.name.to_ascii_lowercase())
                && ids.insert(asset.id),
            "invalid or duplicate GitHub asset"
        );
        ensure!(
            !asset.state.is_empty()
                && asset.state.len() <= 32
                && asset
                    .state
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b"_-".contains(&b)),
            "invalid release asset state"
        );
        if let Some(text) = asset.digest {
            let hash = text
                .strip_prefix("sha256:")
                .context("unsupported release asset digest")?;
            ensure!(is_digest(hash), "invalid release asset SHA-256");
            asset.digest = Some(hash.into());
        }
        by_name.insert(asset.name.clone(), asset);
    }
    Ok(by_name)
}

// The embedded asset list and the independent paginated list must agree. A
// concurrent edit or a partial page invalidates the observation.
fn verify_pages(
    base: &str,
    release_id: u64,
    embedded: &BTreeMap<String, Remote>,
    get: &mut impl FnMut(&str) -> Result<(u16, Vec<u8>)>,
) -> Result<Vec<String>> {
    let mut hashes = Vec::new();
    let mut all = Vec::new();
    for page in 1..=MAX_ASSETS / PAGE_SIZE + 1 {
        let url = format!("{base}/{release_id}/assets?per_page={PAGE_SIZE}&page={page}");
        let (status, bytes) = get(&url)?;
        ensure!(
            status == 200,
            "GitHub release assets returned HTTP {status}"
        );
        let batch: Vec<Remote> = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("invalid GitHub assets response"))?;
        ensure!(
            batch.len() <= PAGE_SIZE && all.len() + batch.len() <= MAX_ASSETS,
            "GitHub asset pagination exceeded its limit"
        );
        hashes.push(digest(&bytes));
        let complete = batch.len() < PAGE_SIZE;
        all.extend(batch);
        if complete {
            ensure!(
                remote_assets(base, all)? == *embedded,
                "GitHub asset lists disagree"
            );
            return Ok(hashes);
        }
    }
    anyhow::bail!("incomplete GitHub asset list")
}

fn compare(
    local: &BTreeMap<&str, &Asset>,
    remote: &BTreeMap<String, Remote>,
    release_status: &str,
    live: bool,
) -> Vec<Comparison> {
    let names: BTreeSet<_> = local
        .keys()
        .copied()
        .chain(remote.keys().map(String::as_str))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let asset = remote.get(name);
            let status = match (local.get(name), asset) {
                (_, None) if release_status == "not_found" => "not_found",
                (_, None) => "missing",
                (None, Some(_)) => "extra",
                (_, Some(a)) if a.state != "uploaded" => "not_uploaded",
                (Some(l), Some(a)) if l.size != a.size => "size_mismatch",
                (Some(l), Some(a)) => match &a.digest {
                    None => "unverified",
                    Some(hash) if hash != &l.sha256 => "digest_mismatch",
                    Some(_) => "matched",
                },
            };
            Comparison {
                name: name.to_owned(),
                status,
                remote_state: asset.map(|a| a.state.clone()),
                remote_size: asset.map(|a| a.size),
                remote_sha256: asset.and_then(|a| a.digest.clone()),
                published: live && release_status == "published" && status == "matched",
            }
        })
        .collect()
}

/// Read a public release, or replay one raw release JSON file without network
/// access. A matched offline snapshot does not prove public availability.
pub fn report(
    repository: &str,
    tag: &str,
    input: Option<&Path>,
    artifacts: &[Asset],
) -> Result<Report> {
    observe(repository, tag, input, artifacts, anonymous())
}

fn observe(
    repository: &str,
    tag: &str,
    input: Option<&Path>,
    artifacts: &[Asset],
    mut get: impl FnMut(&str) -> Result<(u16, Vec<u8>)>,
) -> Result<Report> {
    plan::repository_name(repository)?;
    plan::tag_name(tag)?;
    ensure!(
        tag.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+/@".contains(&b)),
        "unsupported GitHub release tag"
    );
    let mut local = BTreeMap::new();
    let mut names = BTreeSet::new();
    for file in artifacts {
        ensure!(
            valid_filename(&file.name)
                && names.insert(file.name.to_ascii_lowercase())
                && is_digest(&file.sha256),
            "invalid or duplicate local release artifact"
        );
        local.insert(file.name.as_str(), file);
    }
    let base = format!("https://api.github.com/repos/{repository}/releases");
    let encoded = utf8_percent_encode(tag, SEGMENT);
    let api_url = format!("{base}/tags/{encoded}");
    let release_url = format!("https://github.com/{repository}/releases/tag/{encoded}");
    let (http_status, bytes) = if let Some(path) = input {
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= BUDGET,
            "invalid GitHub input file"
        );
        let mut remaining = BUDGET;
        (None, bounded(File::open(path)?, &mut remaining)?)
    } else {
        let (status, data) = get(&api_url)?;
        ensure!(
            matches!(status, 200 | 404),
            "GitHub release returned HTTP {status}"
        );
        (Some(status), data)
    };
    let live = input.is_none();
    let mut source = Source {
        observed_at_unix: super::observation_time(live),
        mode: if live { "live" } else { "offline" },
        api_url,
        http_status,
        response_sha256: digest(&bytes),
        asset_page_sha256: Vec::new(),
    };
    let (release_status, published_at, remote) = if http_status == Some(404) {
        let error: NotFound = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("invalid GitHub HTTP 404 response"))?;
        ensure!(
            error.message == "Not Found"
                && error
                    .documentation_url
                    .starts_with("https://docs.github.com/")
                && error.status.is_none_or(|status| status == "404"),
            "unexpected GitHub HTTP 404 response"
        );
        ("not_found", None, BTreeMap::new())
    } else {
        let release: Release = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("invalid GitHub release JSON"))?;
        ensure!(
            release.id != 0
                && release.tag_name == tag
                && release
                    .url
                    .eq_ignore_ascii_case(&format!("{base}/{}", release.id)),
            "GitHub release repository, tag or ID mismatch"
        );
        if let Some(date) = &release.published_at {
            ensure!(valid_date(date), "invalid GitHub published_at timestamp");
        }
        let status = if release.draft {
            "draft"
        } else if release.published_at.is_none() {
            "unpublished"
        } else if release.prerelease {
            "prerelease"
        } else {
            "published"
        };
        let remote = remote_assets(&base, release.assets)?;
        if live {
            source.asset_page_sha256 = verify_pages(&base, release.id, &remote, &mut get)?;
        }
        (status, release.published_at, remote)
    };
    let assets = compare(&local, &remote, release_status, live);
    Ok(Report {
        repository: repository.to_owned(),
        tag: tag.to_owned(),
        release_url,
        release_status,
        published_at,
        source,
        matched_count: assets.iter().filter(|a| a.status == "matched").count(),
        published_count: assets.iter().filter(|a| a.published).count(),
        extra_count: assets.iter().filter(|a| a.status == "extra").count(),
        assets,
    })
}

fn valid_date(value: &str) -> bool {
    // GitHub emits UTC timestamps at whole-second precision.
    const PATTERN: &[u8] = b"0000-00-00T00:00:00Z";
    if value.len() != PATTERN.len()
        || !value.bytes().zip(PATTERN).all(|(c, &expected)| {
            if expected == b'0' {
                c.is_ascii_digit()
            } else {
                c == expected
            }
        })
    {
        return false;
    }
    let field = |range: std::ops::Range<usize>| {
        value.as_bytes()[range]
            .iter()
            .fold(0u32, |n, &b| n * 10 + u32::from(b - b'0'))
    };
    let year = field(0..4);
    let end = match field(5..7) {
        2 if year.is_multiple_of(400) || year.is_multiple_of(4) && !year.is_multiple_of(100) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    year > 0
        && (1..=end).contains(&field(8..10))
        && field(11..13) < 24
        && field(14..16) < 60
        && field(17..19) < 60
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn access_denial_and_rate_limits_offer_distinct_recovery_steps() {
        let denied = access_error(403, None, Some(12), Some(500), Some(100)).to_string();
        assert!(denied.contains("publicly accessible") && !denied.contains("Rate limited"));
        for (status, retry_after, remaining, reset, expected) in [
            (403, None, Some(0), Some(500), 401),
            (429, Some(35), Some(12), Some(500), 35),
            (403, Some(600), Some(0), Some(500), 600),
            (429, None, None, None, 60),
            (403, None, Some(0), Some(90), 60),
        ] {
            let error = access_error(status, retry_after, remaining, reset, Some(100)).to_string();
            assert!(error.contains(&format!("HTTP {status}")));
            assert!(error.contains(&format!("at least {expected} seconds")));
            assert!(error.contains("--github-input FILE") && error.contains("omit --github"));
        }
    }

    #[test]
    fn anonymous_release_requires_all_pages_and_an_exact_match() -> Result<()> {
        let base = "https://api.github.com/repos/owner/repo/releases";
        let hash = digest(b"data");
        let local = Asset {
            name: "tool-101".into(),
            size: 4,
            sha256: hash.clone(),
        };
        let rows: Vec<_> = (1..=101)
            .map(|id| {
                json!({
                    "id": id, "url": format!("{base}/assets/{id}"), "state": "uploaded",
                    "size": 4, "name": format!("tool-{id}"), "digest": format!("sha256:{hash}")
                })
            })
            .collect();
        let release = json!({
            "id": 1, "url": format!("{base}/1"), "tag_name":"v1", "draft":false,
            "prerelease":false, "published_at":"2026-10-01T00:00:00Z", "assets": rows
        });
        let observe_pages = |last: &[serde_json::Value]| {
            observe(
                "owner/repo",
                "v1",
                None,
                std::slice::from_ref(&local),
                |url| {
                    let bytes = if url == format!("{base}/tags/v1") {
                        serde_json::to_vec(&release)?
                    } else if url == format!("{base}/1/assets?per_page=100&page=1") {
                        serde_json::to_vec(&rows[..100])?
                    } else {
                        assert_eq!(url, format!("{base}/1/assets?per_page=100&page=2"));
                        serde_json::to_vec(last)?
                    };
                    Ok((200, bytes))
                },
            )
        };
        let result = observe_pages(&rows[100..])?;
        assert_eq!(result.source.asset_page_sha256.len(), 2);
        assert_eq!((result.published_count, result.extra_count), (1, 100));
        assert!(observe_pages(&[]).is_err());
        assert!(observe_pages(&rows[..1]).is_err());
        Ok(())
    }

    #[test]
    fn absent_or_inaccessible_release_cannot_prove_absent_assets() -> Result<()> {
        let local = Asset {
            name: "tool".into(),
            size: 4,
            sha256: digest(b"data"),
        };
        let run = |status, body: &[u8]| {
            observe(
                "owner/repo",
                "v1",
                None,
                std::slice::from_ref(&local),
                |_| Ok((status, body.to_vec())),
            )
        };
        let data = br#"{"message":"Not Found","documentation_url":"https://docs.github.com/rest","status":"404"}"#;
        let result = run(404, data)?;
        assert_eq!(result.release_status, "not_found");
        assert_eq!(result.assets[0].status, "not_found");
        assert_eq!(result.published_count, 0);
        for code in [302, 403, 404, 429, 500] {
            assert!(run(code, b"<html>proxy error</html>").is_err());
        }
        assert!(run(404, br#"{"message":"Not Found","documentation_url":"https://docs.github.com.example.org/"}"#).is_err());
        Ok(())
    }
}
