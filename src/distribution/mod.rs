//! Read-only distribution observations. Never upload, publish or run a package.
mod attempt;
mod linux;
#[doc(hidden)]
pub mod linux_spec;
pub mod published;
mod render;
pub mod versions;

use crate::{delivery::model::PayloadManifest, github::model::Asset};
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

// Do not stamp a replayed response with the time of the replay.
fn observation_time(live: bool) -> Option<u64> {
    if !live {
        return None;
    }
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

#[derive(Serialize)]
pub struct Artifact {
    pub name: String,
    pub product: String,
    pub version: String,
    pub revision: Option<u32>,
    pub target: String,
    pub arch: String,
    pub format: String,
    pub size: u64,
    pub sha256: String,
    pub files: PayloadManifest,
    pub source_id: String,
    pub evidence: String,
    pub checks: Vec<String>,
    pub emulated: Option<bool>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Table,
    Json,
    Markdown,
    Html,
}

#[derive(Args)]
pub struct Output {
    /// Write an offline HTML page, JSON, a Markdown table or terminal text.
    #[arg(long, value_enum, default_value = "table")]
    format: Format,
    /// Create a new file instead of writing to stdout. Never overwrites.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Recheck actual local packages. Remote lookups only run when requested.
    Report(Box<Review>),
    /// Look up a Repology project by name or versions page URL.
    Versions {
        /// Repology project identifier, for example navi.
        #[arg(value_name = "PROJECT")]
        name: String,
        /// Replay one raw Repology project JSON response without network access.
        #[arg(long)]
        input: Option<PathBuf>,
        /// Compare with this exact upstream version, independently of Repology status.
        #[arg(long)]
        version: Option<String>,
        /// List a repository to watch. Repeat to track several.
        #[arg(long, value_name = "REPO")]
        expect: Vec<String>,
        #[command(flatten)]
        output: Output,
    },
}

#[derive(Args)]
pub struct Review {
    /// A completed relship attempt or merged collection, including its plan.
    #[arg(
        long,
        required_unless_present = "linux_run",
        conflicts_with = "linux_run"
    )]
    attempt: Option<PathBuf>,
    /// The trust policy used for a merged collection.
    #[arg(long, requires = "attempt")]
    policy: Option<PathBuf>,
    /// A Linux self-distribution run root. Repeat for the matching second architecture.
    #[arg(long, value_name = "DIR")]
    linux_run: Vec<PathBuf>,
    /// Compare uploaded assets of a public GitHub release. No token is used.
    #[arg(long, value_name = "OWNER/REPO", requires = "tag")]
    github: Option<String>,
    /// An exact release tag, for example v0.1.0.
    #[arg(long, requires = "github")]
    tag: Option<String>,
    /// Compare against a saved GitHub Release API object instead of querying GitHub.
    #[arg(long, value_name = "FILE", requires = "github")]
    github_input: Option<PathBuf>,
    /// Observe downstream package versions by Repology project name or versions URL.
    #[arg(long, value_name = "PROJECT")]
    repology: Option<String>,
    /// Read the raw Repology project response from a file instead of the API.
    #[arg(long, value_name = "FILE", requires = "repology")]
    repology_input: Option<PathBuf>,
    /// Report each of these repositories if absent from the Repology response.
    #[arg(long, value_name = "REPO", requires = "repology")]
    expect: Vec<String>,
    #[command(flatten)]
    output: Output,
}

#[derive(Serialize)]
struct Report {
    schema: u8,
    publication_ready: bool,
    artifacts: Vec<Artifact>,
    github: Option<published::Report>,
    repology: Option<versions::Report>,
}

impl Output {
    fn check_destination(&self, protected: impl IntoIterator<Item = PathBuf>) -> Result<()> {
        let Some(path) = &self.output else {
            return Ok(());
        };
        ensure!(
            !path.try_exists()?,
            "report destination already exists: {}",
            path.display()
        );
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .canonicalize()?;
        for dir in protected {
            if dir.try_exists()? {
                ensure!(
                    !parent.starts_with(dir.canonicalize()?),
                    "write the report outside the verified artifact selection"
                );
            }
        }
        Ok(())
    }

    fn write(&self, text: &str) -> Result<()> {
        let mut writer: Box<dyn Write> = match &self.output {
            Some(path) => Box::new(
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .with_context(|| format!("create fresh report {}", path.display()))?,
            ),
            None => Box::new(std::io::stdout().lock()),
        };
        writer.write_all(text.as_bytes())?;
        if !text.ends_with('\n') {
            writer.write_all(b"\n")?;
        }
        writer.flush()?;
        Ok(())
    }
}

impl Command {
    pub fn run(self, project: &Path) -> Result<()> {
        match self {
            Self::Report(options) => {
                options
                    .output
                    .check_destination(options.attempt.iter().cloned().chain(
                        options.linux_run.iter().flat_map(|dir| {
                            [
                                dir.join("accepted/packages"),
                                dir.join("accepted/upgrade-from"),
                            ]
                        }),
                    ))?;
                let report = options.inspect(project)?;
                let text = match options.output.format {
                    Format::Json => serde_json::to_string_pretty(&report)?,
                    Format::Html => render::html(&report)?,
                    Format::Table | Format::Markdown => {
                        render::summary(&report, matches!(options.output.format, Format::Markdown))?
                    }
                };
                options.output.write(&text)
            }
            Self::Versions {
                name,
                input,
                version,
                expect,
                output,
            } => {
                output.check_destination([])?;
                let report =
                    versions::report(&name, input.as_deref(), &expect, version.as_deref())?;
                let body = match output.format {
                    Format::Html => render::html(&Report {
                        schema: 1,
                        publication_ready: false,
                        artifacts: vec![],
                        github: None,
                        repology: Some(report),
                    })?,
                    Format::Json => versions::render(&report, versions::Format::Json)?,
                    Format::Markdown => versions::render(&report, versions::Format::Markdown)?,
                    Format::Table => versions::render(&report, versions::Format::Table)?,
                };
                output.write(&body)
            }
        }
    }
}

impl Review {
    fn inspect(&self, project: &Path) -> Result<Report> {
        let mut artifacts = if let Some(path) = &self.attempt {
            attempt::inspect(project, path, self.policy.as_deref())?
        } else {
            linux::inspect(&self.linux_run)?
        };
        ensure!(!artifacts.is_empty(), "no completed packages to report");
        artifacts.sort_by(|a, b| {
            (&a.product, &a.format, &a.arch, &a.name)
                .cmp(&(&b.product, &b.format, &b.arch, &b.name))
        });
        let mut names = BTreeSet::new();
        let first = &artifacts[0];
        for item in &artifacts {
            ensure!(
                names.insert(item.name.to_ascii_lowercase()),
                "ambiguous artifact filename"
            );
            if self.repology.is_some() {
                ensure!(
                    item.product == first.product && item.version == first.version,
                    "a Repology comparison needs one product and version; use distribution versions for each project"
                );
            }
        }
        let github = if let Some(repo) = &self.github {
            let assets: Vec<Asset> = artifacts
                .iter()
                .map(|item| Asset {
                    name: item.name.clone(),
                    sha256: item.sha256.clone(),
                    size: item.size,
                })
                .collect();
            Some(published::report(
                repo,
                self.tag.as_deref().context("missing release tag")?,
                self.github_input.as_deref(),
                &assets,
            )?)
        } else {
            None
        };
        let repology = self
            .repology
            .as_ref()
            .map(|name| {
                versions::report(
                    name,
                    self.repology_input.as_deref(),
                    &self.expect,
                    Some(&first.version),
                )
            })
            .transpose()?;
        Ok(Report {
            schema: 1,
            publication_ready: false,
            artifacts,
            github,
            repology,
        })
    }
}
