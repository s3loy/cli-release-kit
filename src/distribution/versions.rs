//! One Repology project per request. An observation never authorizes a release.
use crate::source::digest;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use ureq::Agent;

const LIMIT: u64 = 8 * 1024 * 1024;
const API: &str = "https://repology.org/api/v1/project/";
const PAGE: &str = "https://repology.org/project/";

#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub enum Format {
    Table,
    Json,
    Markdown,
}

#[derive(Serialize)]
struct Source {
    mode: &'static str,
    observed_at_unix: Option<u64>,
    api_url: String,
    versions_url: String,
    http_status: Option<u16>,
    response_sha256: String,
}

// Only project the fields needed for distribution tracking. In particular, do
// not copy maintainer addresses or arbitrary HTML from package descriptions.
#[derive(Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
struct Package {
    repo: String,
    #[serde(skip_deserializing)]
    display_name: Option<String>,
    version: String,
    subrepo: Option<String>,
    origversion: Option<String>,
    status: Option<String>,
    visiblename: Option<String>,
    srcname: Option<String>,
    binname: Option<String>,
    binnames: Option<Vec<String>>,
    #[serde(skip_deserializing)]
    exact_match: Option<bool>,
}

type Counts = BTreeMap<String, usize>;

#[derive(Default, Serialize)]
struct Repository {
    package_count: usize,
    status_counts: Counts,
    exact_matches: Option<usize>,
}

#[derive(Serialize)]
pub struct Report {
    schema: u8,
    pub project: String,
    project_status: &'static str,
    source: Source,
    publication_ready: bool,
    requested_version: Option<String>,
    expected_repositories: BTreeSet<String>,
    pub missing_repositories: Vec<String>,
    pub repository_count: usize,
    pub package_count: usize,
    status_counts: Counts,
    repositories: BTreeMap<String, Repository>,
    packages: Vec<Package>,
}

fn identifier(value: &str) -> bool {
    value.len() <= 256
        && value.bytes().any(|ch| ch.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"._+-:".contains(&ch))
}

fn project_id(project: &str) -> Result<&str> {
    let id = if let Some(path) = project.strip_prefix(PAGE) {
        path.strip_suffix('/')
            .unwrap_or(path)
            .strip_suffix("/versions")
            .context("expected a Repology project versions URL")?
    } else {
        project
    };
    ensure!(
        identifier(id),
        "expected a Repology project name or https://repology.org/project/NAME/versions"
    );
    Ok(id)
}

fn printable(text: &str) -> Result<()> {
    let hidden = |ch: char| {
        ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    ensure!(
        !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(hidden),
        "empty, oversized or unsafe text in Repology data or requested version"
    );
    Ok(())
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("could not read Repology response"))?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "Repology response exceeds 8 MiB"
    );
    Ok(bytes)
}

fn fetch(url: &str) -> Result<(Vec<u8>, u16)> {
    let config = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_resolve(Some(Duration::from_secs(10)))
        .user_agent(concat!(
            "relship/",
            env!("CARGO_PKG_VERSION"),
            " (+",
            env!("CARGO_PKG_REPOSITORY"),
            "/issues)"
        ))
        .build();
    let mut response = Agent::new_with_config(config)
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| {
            anyhow::anyhow!("Repology request failed (connection, TLS, timeout or protocol error)")
        })?;
    checked_response(response.status().as_u16(), response.body_mut().as_reader())
}

fn checked_response(status: u16, body: impl Read) -> Result<(Vec<u8>, u16)> {
    match status {
        200 | 404 => Ok((read_bounded(body)?, status)),
        429 => bail!(
            "Repology HTTP 429, rate limited. Retry later or supply a saved response with --input for versions or --repology-input for report"
        ),
        _ => bail!("Repology HTTP {status}, no observation available"),
    }
}

impl Package {
    fn normalize(&mut self, version: Option<&str>) -> Result<()> {
        ensure!(identifier(&self.repo), "invalid Repology repository ID");
        printable(&self.version)?;
        for value in [
            &self.subrepo,
            &self.origversion,
            &self.status,
            &self.visiblename,
            &self.srcname,
            &self.binname,
        ]
        .into_iter()
        .flatten()
        .chain(self.binnames.iter().flatten())
        {
            printable(value)?;
        }
        if let Some(names) = &mut self.binnames {
            names.sort();
        }
        self.display_name = self
            .visiblename
            .as_ref()
            .or(self.binname.as_ref())
            .or(self.srcname.as_ref())
            .or_else(|| self.binnames.as_ref()?.first())
            .cloned();
        self.exact_match = version.map(|target| target == self.version);
        Ok(())
    }
}

/// Read a single Repology project or a caller-supplied raw API array.
/// Offline arrays have no authenticated project binding.
pub fn report(
    project: &str,
    input: Option<&Path>,
    expected: &[String],
    version: Option<&str>,
) -> Result<Report> {
    observe(project, input, expected, version, fetch)
}

fn observe(
    project: &str,
    input: Option<&Path>,
    expected: &[String],
    version: Option<&str>,
    get: impl FnOnce(&str) -> Result<(Vec<u8>, u16)>,
) -> Result<Report> {
    let id = project_id(project)?;
    ensure!(
        expected.iter().all(|repo| identifier(repo)),
        "invalid expected repository ID"
    );
    if let Some(target) = version {
        printable(target)?;
    }
    let api_url = format!("{API}{id}");
    let (bytes, http_status) = if let Some(path) = input {
        ensure!(
            path.symlink_metadata()?.is_file(),
            "expected a Repology JSON file"
        );
        (
            read_bounded(File::open(path).context("open Repology JSON file")?)?,
            None,
        )
    } else {
        let (bytes, status) = get(&api_url)?;
        (bytes, Some(status))
    };
    let source = Source {
        observed_at_unix: super::observation_time(input.is_none()),
        mode: if input.is_some() { "offline" } else { "live" },
        api_url,
        versions_url: format!("{PAGE}{id}/versions"),
        http_status,
        response_sha256: digest(&bytes),
    };
    let mut packages: Vec<Package> = if http_status == Some(404) {
        Vec::new()
    } else {
        serde_json::from_slice(&bytes).map_err(|_| {
            anyhow::anyhow!("expected a Repology JSON array with repo and version strings")
        })?
    };
    let project_status = match (http_status, packages.is_empty()) {
        (Some(404), _) => "not_found",
        (_, true) => "empty",
        _ => "observed",
    };
    let mut repositories: BTreeMap<String, Repository> = BTreeMap::new();
    let mut status_counts = Counts::new();
    for package in &mut packages {
        package.normalize(version)?;
        let repo = repositories.entry(package.repo.clone()).or_default();
        repo.package_count += 1;
        if let Some(matched) = package.exact_match {
            *repo.exact_matches.get_or_insert(0) += usize::from(matched);
        }
        let status = package.status.as_deref().unwrap_or("unknown");
        *repo.status_counts.entry(status.to_owned()).or_default() += 1;
        *status_counts.entry(status.to_owned()).or_default() += 1;
    }
    packages.sort_unstable();
    let expected_repositories: BTreeSet<_> = expected.iter().cloned().collect();
    // A failed project lookup cannot establish anything about a repository.
    let missing_repositories = expected_repositories
        .iter()
        .filter(|id| project_status != "not_found" && !repositories.contains_key(*id))
        .cloned()
        .collect();
    Ok(Report {
        schema: 1,
        project: id.to_owned(),
        project_status,
        source,
        publication_ready: false,
        requested_version: version.map(str::to_owned),
        expected_repositories,
        missing_repositories,
        repository_count: repositories.len(),
        package_count: packages.len(),
        status_counts,
        repositories,
        packages,
    })
}

pub(super) fn cell(value: &str, markdown: bool) -> String {
    if !markdown {
        return value.to_owned();
    }
    let mut escaped = String::new();
    for ch in value.chars() {
        if ch.is_ascii_punctuation() && !matches!(ch, '-' | '.' | '+' | '/') {
            escaped.push_str(&format!("&#{};", u32::from(ch)));
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

impl Report {
    fn write_text(&self, out: &mut impl Write, markdown: bool) -> Result<()> {
        let text = |value: &str| cell(value, markdown);
        writeln!(
            out,
            "{}Repology / {}\n",
            if markdown { "## " } else { "" },
            text(&self.project)
        )?;
        writeln!(
            out,
            "{} {}, {} package {} ({}, {})\n",
            self.repository_count,
            if self.repository_count == 1 {
                "repository"
            } else {
                "repositories"
            },
            self.package_count,
            if self.package_count == 1 {
                "record"
            } else {
                "records"
            },
            self.source.mode,
            self.project_status
        )?;
        if let Some(version) = &self.requested_version {
            writeln!(
                out,
                "Exact comparison against {} uses the normalized version.\n",
                text(version)
            )?;
        }
        if self.project_status == "not_found" {
            writeln!(
                out,
                "Repology returned HTTP 404. Repository coverage is unknown.\n"
            )?;
        } else if !self.expected_repositories.is_empty() {
            let missing = self.missing_repositories.join(", ");
            writeln!(
                out,
                "Expected repositories absent from this observation — {}\n",
                if missing.is_empty() {
                    "none".into()
                } else {
                    text(&missing)
                }
            )?;
        }
        let header = [
            "Repository",
            "Section",
            "Package",
            "Version",
            "Original",
            "Status",
            "Exact",
        ];
        let rows = self.packages.iter().map(|pkg| {
            [
                pkg.repo.as_str(),
                pkg.subrepo.as_deref().unwrap_or("-"),
                pkg.display_name.as_deref().unwrap_or("-"),
                pkg.version.as_str(),
                pkg.origversion.as_deref().unwrap_or("-"),
                pkg.status.as_deref().unwrap_or("unknown"),
                match pkg.exact_match {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "-",
                },
            ]
        });
        if markdown {
            writeln!(out, "| {} |", header.join(" | "))?;
            writeln!(out, "|{}|", [" --- "; 7].join("|"))?;
            for row in rows {
                writeln!(out, "| {} |", row.map(text).join(" | "))?;
            }
        } else {
            let mut widths = header.map(str::len);
            for row in rows.clone() {
                for (width, item) in widths.iter_mut().zip(row) {
                    *width = (*width).max(item.chars().count().min(40));
                }
            }
            for row in std::iter::once(header).chain(rows) {
                let line = row
                    .iter()
                    .zip(widths)
                    .map(|(item, width)| format!("{item:width$}"))
                    .collect::<Vec<_>>()
                    .join("  ");
                writeln!(out, "{}", line.trim_end())?;
            }
        }
        writeln!(out, "\n{}\n", self.source.versions_url)?;
        writeln!(out, "Response SHA-256  {}\n", self.source.response_sha256)?;
        writeln!(
            out,
            "Observation only. Publication and package authenticity are unverified."
        )?;
        Ok(())
    }
}

pub fn render(report: &Report, format: Format) -> Result<String> {
    let mut bytes = Vec::new();
    if matches!(format, Format::Json) {
        serde_json::to_writer_pretty(&mut bytes, report)?;
        writeln!(bytes)?;
    } else {
        report.write_text(&mut bytes, matches!(format, Format::Markdown))?;
    }
    Ok(String::from_utf8(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::{Format, checked_response, observe, render};

    #[test]
    fn missing_project_does_not_claim_missing_repositories() {
        let report = observe("navi", None, &["arch".into()], None, |_| {
            checked_response(404, &b"not found"[..])
        })
        .unwrap();
        assert_eq!(report.project_status, "not_found");
        assert!(report.expected_repositories.contains("arch"));
        assert!(report.missing_repositories.is_empty());
        for format in [Format::Table, Format::Markdown] {
            let text = render(&report, format).unwrap();
            assert!(text.contains("HTTP 404"));
            assert!(!text.contains("absent"));
        }
    }

    #[test]
    fn an_empty_observation_and_http_failures_are_distinct() {
        for status in [200, 404] {
            assert!(
                matches!(checked_response(status, &b"[]"[..]), Ok((_, actual)) if actual == status)
            );
        }
        for status in [204, 301, 302, 307, 308, 401, 403, 429, 500, 502, 503] {
            let response = checked_response(status, &b"private response body"[..]);
            assert!(response.is_err_and(|error| {
                let message = error.to_string();
                message.contains(&status.to_string()) && !message.contains("private")
            }));
        }
    }
}
