// The stable parser calls the Rust archive engine directly. No registry, draft,
// worker or interactive command can be reached by passing a different config.
use super::{
    TOP_LEVEL_TEMPLATE,
    cli_report::{doctor_next_step_for, ensure_ready, fresh_attempt_where},
    config_schema, doctor_planning_check, entrypoint, human_output, json_schema,
    manual_report::{self, label},
    print_doctor_report, set_human, write_new_json,
};
use anyhow::{Context, Result, bail, ensure};
use clap::{CommandFactory, Parser, Subcommand};
use relship::{cohort::io::read_json, config, execute, model, plan as rust_plan, process, source};
use std::{
    fs,
    path::{Path, PathBuf},
};

const GUIDE: &str = "\
First release from a Rust workspace
  relship init --print                  Preview the configuration
  relship init                          Create release.toml once
  Review the binaries, assets and checks. Commit release.toml, Cargo.lock and your inputs.
  relship doctor
  relship plan --output target/release-kit/plan.json
  relship rehearse --plan target/release-kit/plan.json --output target/release-kit/attempt-1
  relship verify --output target/release-kit/attempt-1

Save each plan to a new file. Retry an unchanged plan in a fresh directory.
Inspect a saved receipt with `relship status --output DIR`. Verified archives
and SHA256SUMS are in DIR/verified/. You decide what to publish. Nothing is uploaded.

Use `relship-lab distribution report --attempt DIR` for the experimental inventory.";

#[derive(Parser)]
#[command(
    name = "relship",
    version,
    about = "Build Rust CLI archives from a commit and verify the files you will distribute",
    after_help = GUIDE,
    help_template = TOP_LEVEL_TEMPLATE
)]
struct Cli {
    /// Git and Cargo workspace root. Output paths stay relative to your current directory.
    #[arg(long, global = true, default_value = ".")]
    project: PathBuf,
    /// Print a readable summary even when piping output.
    #[arg(long, global = true)]
    human: bool,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// Discover Rust binaries and write a new release.toml for review.
    Init {
        /// Preview the proposed TOML on stdout without writing or replacing release.toml.
        #[arg(long)]
        print: bool,
        /// Include a Cargo package by name. Repeat to select several. Defaults to all binary packages.
        #[arg(long = "package", value_name = "NAME")]
        packages: Vec<String>,
    },
    /// Check whether the committed checkout is ready to plan.
    Doctor {
        /// Print the preflight report as JSON.
        #[arg(long, conflicts_with = "human")]
        json: bool,
    },
    /// Preview archives, inputs and checks without building. Save a plan to run later.
    Plan {
        /// Save a new JSON plan to a Git-ignored file under target/ or outside the checkout.
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Print the full JSON plan on stdout, including when running in a terminal.
        #[arg(long, conflicts_with_all=["output","human"])]
        json: bool,
    },
    /// Run the reviewed plan, package the binaries and test the extracted archives.
    #[command(alias = "build")]
    Rehearse {
        /// JSON plan created by relship plan --output.
        #[arg(long, value_name = "FILE")]
        plan: PathBuf,
        /// New directory outside the checkout or ignored under target/. Its parent must exist.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
        /// Skip runtime checks. The files go to build-only/ and cannot pass verify.
        #[arg(long)]
        skip_runtime: bool,
        /// Print the resulting receipt as JSON.
        #[arg(long, conflicts_with = "human")]
        json: bool,
    },
    /// Read the last recorded result and log location without rechecking the files.
    Status {
        /// Attempt directory, containing receipt.json.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
        /// Print the recorded receipt as JSON.
        #[arg(long, conflicts_with = "human")]
        json: bool,
    },
    /// Recheck the commit, receipt, archives and checksums offline without rebuilding.
    Verify {
        /// Attempt directory, containing plan.json, receipt.json and verified/.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
        /// Print the receipt as JSON only after verification succeeds.
        #[arg(long, conflicts_with = "human")]
        json: bool,
    },
    #[command(external_subcommand, hide = true)]
    Other(Vec<String>),
}

pub(super) fn run() -> Result<()> {
    let cli = Cli::parse();
    set_human(cli.human);
    let root = || source::root(&cli.project);
    match cli.command {
        None => {
            Cli::command().print_help()?;
            println!();
            Ok(())
        }
        Some(Action::Init { print, packages }) => init(&root()?, print, &packages),
        Some(Action::Doctor { json }) => {
            let root = root()?;
            require_local(config_schema(&root)?, "doctor")?;
            doctor(&root, json)
        }
        Some(Action::Plan { output, json }) => {
            let root = root()?;
            require_local(config_schema(&root)?, "plan")?;
            plan(&root, output.as_deref(), json)
        }
        Some(Action::Rehearse {
            plan,
            output,
            skip_runtime,
            json,
        }) => {
            require_local(json_schema(&plan)?, "rehearse")?;
            rehearse(&root()?, &plan, &output, skip_runtime, json)
        }
        Some(Action::Status { output, json }) => {
            require_local(json_schema(&output.join("receipt.json"))?, "status")?;
            status(&cli.project, &output, json)
        }
        Some(Action::Verify { output, json }) => {
            require_local(json_schema(&output.join("plan.json"))?, "verify")?;
            verify(&root()?, &output, json)
        }
        Some(Action::Other(words)) => {
            let name = words.first().map(|s| label(s)).unwrap_or_default();
            if super::LabCli::command().find_subcommand(&name).is_some() {
                bail!("experimental command. Run `relship-lab {name} --help`")
            }
            bail!("unknown relship command `{name}`. Run `relship --help` to list commands")
        }
    }
}

fn require_local(schema: u64, action: &str) -> Result<()> {
    ensure!(
        schema == 1,
        "`relship {action}` supports the stable schema-1 Rust flow only. Use `relship-lab {action}` for schema {schema}"
    );
    Ok(())
}

fn shown(path: &Path) -> String {
    label(&path.to_string_lossy())
}

// Preserve ordinary paths verbatim. Quote copied commands for POSIX shells
// and for PowerShell on Windows, including embedded apostrophes.
fn argument(path: &Path) -> String {
    let s = shown(path);
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+/-".contains(&b))
    {
        return s;
    }
    let escape = if cfg!(windows) { "''" } else { "'\\''" };
    format!("'{}'", s.replace('\'', escape))
}

fn in_root(root: &Path) -> bool {
    std::env::current_dir()
        .and_then(|cwd| cwd.canonicalize())
        .is_ok_and(|cwd| cwd == root)
}

pub(super) fn command(root: &Path) -> String {
    if in_root(root) {
        entrypoint().to_owned()
    } else {
        format!("{} --project {}", entrypoint(), argument(root))
    }
}

fn fresh_plan(path: &Path) -> Result<PathBuf> {
    let parent = path.parent().context("plan output has no parent")?;
    for n in 1..=10_000 {
        let candidate = if n == 1 {
            path.to_owned()
        } else {
            parent.join(format!("plan-{n}.json"))
        };
        match fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(candidate),
            Err(e) => return Err(e.into()),
        }
    }
    bail!("choose a fresh plan file")
}

// A new unignored file would immediately invalidate the clean source snapshot.
fn check_output(root: &Path, path: &Path, directory: bool) -> Result<()> {
    let Ok(relative) = path.strip_prefix(root) else {
        return Ok(());
    };
    let mut name = relative
        .to_str()
        .context("non-UTF8 output path")?
        .replace('\\', "/");
    if directory {
        // Git cannot infer that a path which does not exist yet is a directory.
        name.push('/');
    }
    ensure!(
        source::git(root, &["check-ignore", "--quiet", "--", &name]).is_ok(),
        "Git must ignore {} to keep the source clean. Choose an output outside the checkout or ignore target/ and commit the change before planning",
        shown(path)
    );
    Ok(())
}

fn plan_hint(root: &Path, generated: &[String]) -> String {
    for n in 1..=generated.len() + 1 {
        let folder = if n == 1 {
            "release-kit".into()
        } else {
            format!("release-kit-{n}")
        };
        let first = root.join("target").join(folder).join("plan.json");
        if let Ok(path) = fresh_plan(&first)
            && !config::overlaps_generated(root, &path, generated)
            && config::validate_workspace_output(root, &path).is_ok()
        {
            if check_output(root, &path, false).is_err() {
                break;
            }
            let shown = if in_root(root) {
                path.strip_prefix(root).unwrap_or(&path)
            } else {
                &path
            };
            return format!("{} plan --output {}", command(root), argument(shown));
        }
    }
    if let Some(name) = root.file_name() {
        let external = root
            .with_file_name(format!("{}-releases", name.to_string_lossy()))
            .join("plan.json");
        if let Ok(path) = super::record_path(root, &external)
            && !path.starts_with(root)
            && let Ok(next) = fresh_plan(&path)
        {
            return format!("{} plan --output {}", command(root), argument(&next));
        }
    }
    format!("{} plan --help", command(root))
}

fn init(root: &Path, print: bool, packages: &[String]) -> Result<()> {
    ensure!(
        root.join("Cargo.toml").is_file(),
        "the stable init command requires a Cargo workspace at the Git root. Use `relship-lab init` for other adapters"
    );
    if print {
        print!("{}", rust_plan::initialization(root, packages)?);
        return Ok(());
    }
    let path = rust_plan::initialize_selected(root, packages)?;
    println!("Created {}", shown(&path));
    println!("Review which binaries to ship, the version checks and any assets.");
    println!("Commit release.toml, Cargo.lock and the required inputs before planning.");
    println!("  {} doctor", command(root));
    println!("  {}", plan_hint(root, &[]));
    Ok(())
}

pub(super) fn doctor(root: &Path, json: bool) -> Result<()> {
    let config = config::load(root)?;
    let cargo = process::capture(root, &["cargo".into(), "--version".into()], 60)?;
    let host = rust_plan::host(root)?;
    let planning = doctor_planning_check(root, 1)?;
    let ready = planning["status"].as_str() == Some("ok");
    let next_step = if ready {
        format!("run `{}`", plan_hint(root, &config.generated))
    } else {
        doctor_next_step_for(&planning, &command(root))
    };
    let report = serde_json::json!({
        "implementation":model::IMPLEMENTATION,"schema":config.schema,"host":host,
        "engine_source_id":env!("KIT_ENGINE_SOURCE_ID"),"engine_target":env!("KIT_ENGINE_TARGET"),
        "targets":config.targets, "cargo":cargo.trim(),"publication_ready":false,
        "ready_to_plan":ready,"checks":{"planning":planning},"next_step":next_step,
        "available":["local-plan","cargo-build","tar.gz","zip","sha256","offline-verify"],
        "unavailable":["native-packages","worker-transfer","resume","publication","signing"]
    });
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_doctor_report(&report)?;
        if human_output() && config.targets.iter().any(|t| t != &host) {
            println!("Host  {host}. Runtime checks require a matching host for every target.");
        }
    }
    ensure_ready(ready)
}

pub(super) fn plan(root: &Path, output: Option<&Path>, json: bool) -> Result<()> {
    let saved = rust_plan::create(root)?;
    let human = human_output() && !json;
    if let Some(path) = output {
        let path = super::record_path(root, path)?;
        let next = fresh_plan(&path)?;
        ensure!(
            next == path,
            "plan file already exists at {}. Choose a fresh file, for example `{} plan --output {}`",
            shown(&path),
            command(root),
            argument(&next)
        );
        ensure!(
            !config::overlaps_generated(root, &path, &saved.config.generated),
            "plan overlaps a generated directory. Save it elsewhere with `{}`",
            plan_hint(root, &saved.config.generated)
        );
        check_output(root, &path, false)?;
        write_new_json(root, &path, &saved)
            .with_context(|| format!("save plan {}", shown(&path)))?;
        if human {
            manual_report::plan(&saved);
            println!("saved plan {} to {}", saved.id, shown(&path));
        } else {
            eprintln!("plan {} saved to {}", saved.id, shown(&path));
        }
        suggest_run(root, &path, &saved.config.generated);
    } else if human {
        manual_report::plan(&saved);
        println!(
            "Preview only. Save a plan with `{}`.",
            plan_hint(root, &saved.config.generated)
        );
    } else {
        println!("{}", serde_json::to_string_pretty(&saved)?);
    }
    Ok(())
}

fn suggest_run(root: &Path, path: &Path, generated: &[String]) {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let next = fresh_attempt_where(&resolved, |p| {
        !config::overlaps_generated(root, p, generated)
    });
    if check_output(root, &next, true).is_err() {
        eprintln!(
            "next: {} rehearse --plan {} --output DIR  (choose a new DIR outside the checkout)",
            command(root),
            argument(path)
        );
        return;
    }
    eprintln!(
        "next: {} rehearse --plan {} --output {}",
        command(root),
        argument(path),
        argument(&next)
    );
}

pub(super) fn after_rehearsal(
    root: &Path,
    path: &Path,
    output: &Path,
    skip: bool,
    generated: &[String],
) {
    if skip {
        eprintln!(
            "Runtime checks were skipped. Run the plan again on a matching host in a new directory."
        );
        suggest_run(root, path, generated);
    } else {
        eprintln!(
            "next: {} verify --output {}",
            command(root),
            argument(output)
        );
    }
}

pub(super) fn rehearse(
    root: &Path,
    path: &Path,
    output: &Path,
    skip: bool,
    json: bool,
) -> Result<()> {
    let saved = rust_plan::load(path)?;
    ensure!(
        !config::overlaps_generated(root, &path.canonicalize()?, &saved.config.generated),
        "plan overlaps a generated directory. Move the saved plan outside that directory before rehearsal"
    );
    let fresh =
        fs::symlink_metadata(output).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    if fresh {
        check_output(root, &super::record_path(root, output)?, true)?;
    }
    let receipt = execute::run(root, &saved, output, skip).inspect_err(|_| {
        if !fresh {
            suggest_run(root, path, &saved.config.generated);
        } else if output.join("receipt.json").is_file() {
            eprintln!("logs: {}", shown(&output.join("logs")));
            eprintln!(
                "inspect: {} status --output {}",
                command(root),
                argument(output)
            );
        }
    })?;
    if human_output() && !json {
        println!("{}  {}", receipt.status, receipt.plan_id);
        manual_report::artifacts(&receipt, output, false);
    } else {
        println!("{}", serde_json::to_string_pretty(&receipt)?);
    }
    after_rehearsal(root, path, output, skip, &saved.config.generated);
    Ok(())
}

pub(super) fn status(project: &Path, output: &Path, json: bool) -> Result<()> {
    let receipt: model::Receipt = read_json(&output.join("receipt.json"))?;
    ensure!(receipt.schema == 1, "unsupported receipt schema");
    if json {
        println!("{}", serde_json::to_string_pretty(&receipt)?);
        return Ok(());
    }
    let state = match receipt.status.as_str() {
        "failed" if receipt.error.is_none() => "no final result recorded",
        s @ ("failed" | "verified" | "build-only") => s,
        _ => bail!("unknown recorded attempt status"),
    };
    println!("{}  {}", state, label(&receipt.plan_id));
    manual_report::artifacts(&receipt, output, true);
    let logs = output.join("logs");
    if logs.is_dir() {
        println!("Logs  {}", shown(&logs));
    }
    if let Some(error) = &receipt.error {
        println!("Error  {}", label(error));
    }
    match state {
        "verified" => println!(
            "Recheck from the checkout with `{} verify --output {}`.",
            command(
                &project
                    .canonicalize()
                    .unwrap_or_else(|_| project.to_owned())
            ),
            argument(output)
        ),
        "failed" | "build-only" => {
            println!("Review the logs and run the plan in a fresh attempt directory.")
        }
        _ => println!("Check whether a process is still running before starting another attempt."),
    }
    Ok(())
}

pub(super) fn verify(root: &Path, output: &Path, json: bool) -> Result<()> {
    let receipt = relship::verify::verify(root, output)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&receipt)?);
    } else {
        let count = receipt.artifacts.len();
        let noun = if count == 1 { "archive" } else { "archives" };
        println!(
            "verified {}: {count} {noun} (local unsigned evidence)",
            receipt.plan_id
        );
        manual_report::artifacts(&receipt, output, false);
        if human_output() {
            println!(
                "For the offline inventory, run `relship-lab{} distribution report --attempt {}`.",
                if in_root(root) {
                    String::new()
                } else {
                    format!(" --project {}", argument(root))
                },
                argument(output)
            );
        }
    }
    Ok(())
}
