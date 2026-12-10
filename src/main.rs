use anyhow::{Context, Result, ensure};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use relship::{
    ci, cohort, config, delivery, execute, github, model::IMPLEMENTATION, plan, process, source,
    v2, v5, verify,
};
use std::{
    fs::{self, OpenOptions},
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static FORCE_HUMAN: AtomicBool = AtomicBool::new(false);

const STABLE_TOP_LEVEL_HELP: &str = "\
Quick start (supported 0.1 path):
  relship init
  relship doctor
  relship plan --output target/release-kit/plan.json
  relship rehearse --plan target/release-kit/plan.json --output target/release-kit/attempt-1
  relship status --output target/release-kit/attempt-1
  relship verify --output target/release-kit/attempt-1

The default command intentionally exposes only the supported schema-1 Rust flow.
Additional experimental commands are available through the separate `relship-lab`
binary and are outside the 0.1 compatibility promise.

Run `relship help <command>` for command-specific arguments.";

const LAB_TOP_LEVEL_HELP: &str = "\
Quick start (stable 0.1 path):
  relship-lab init
  relship-lab doctor
  relship-lab plan --output target/release-kit/plan.json
  relship-lab rehearse --plan target/release-kit/plan.json --output target/release-kit/attempt-1
  relship-lab status --output target/release-kit/attempt-1
  relship-lab verify --output target/release-kit/attempt-1

Command groups:
  Stable path:     init, doctor, plan, rehearse, status, verify
  Inspect:         build-info, targets
  Configure:       menu, settings, environment, migrate, runtime
  Delivery:        ci, github
  Advanced:        assign, worker, resume, export, import, keygen, rebuild, merge

Experimental commands do not inherit the 0.1 compatibility promise.
Run `relship-lab help <command>` for command-specific arguments.";

const TOP_LEVEL_TEMPLATE: &str = "\
{before-help}{about-with-newline}
{usage-heading} {usage}

{all-args}{after-help}";

mod interactive {
    include!("interactive.rs");
}
mod delivery_cli {
    include!("delivery_cli.rs");
}
mod qualified_cli {
    include!("qualified_cli.rs");
}
mod environment_cli {
    include!("environment_cli.rs");
}

#[derive(Clone, Subcommand)]
enum EnvironmentCommand {
    /// Preview or save a source-bound environment lock; no tool installation.
    Import {
        #[arg(long, conflicts_with_all = ["profile", "sdk"])]
        from_ci: Option<PathBuf>,
        #[arg(long, conflicts_with = "sdk")]
        profile: Option<PathBuf>,
        #[arg(long)]
        sdk: Option<PathBuf>,
        #[arg(long)]
        rust_version: Option<String>,
        #[arg(long)]
        go_version: Option<String>,
        #[arg(long, default_value = "release-env.lock")]
        output: String,
        #[arg(long)]
        apply: bool,
    },
    /// Inspect configured profiles and exact versions without executing products.
    Inspect,
    /// Explicitly prepare verified tool archives or fixed public submodules.
    Prepare {
        #[arg(long)]
        tools: bool,
        #[arg(long)]
        submodules: bool,
    },
}

mod catalog_cli {
    include!("catalog_cli.rs");
}

#[derive(clap::Args, Default)]
struct RuntimeArgs {
    /// Supply a pinned QEMU executable as qemu-arm=PATH or qemu-i386=PATH.
    #[arg(long = "emulator", value_name = "NAME=PATH")]
    emulators: Vec<String>,
    /// Supply a materialized, pinned runtime rootfs as TARGET_ID=PATH.
    #[arg(long = "rootfs", value_name = "TARGET_ID=PATH")]
    rootfs: Vec<String>,
}

#[derive(Subcommand)]
enum RuntimeCommand {
    /// Inspect a QEMU executable and optional materialized rootfs for configuration pins.
    Inspect {
        #[arg(long)]
        emulator: PathBuf,
        #[arg(long)]
        rootfs: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

// The stable and lab parsers share one execution engine. Keeping the parser
// boundary here lets experimental modules move behind Cargo features later
// without changing the supported command semantics.
#[derive(Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    about = "Release planning and artifact verification for Rust, Go and CMake C CLIs",
    after_help = STABLE_TOP_LEVEL_HELP,
    help_template = TOP_LEVEL_TEMPLATE
)]
struct StableCli {
    #[arg(long, global = true, default_value = ".")]
    project: PathBuf,
    /// Prefer human-readable summaries where a command supports them.
    #[arg(long, global = true)]
    human: bool,
    #[command(subcommand)]
    command: Option<StableCommand>,
}

#[derive(Subcommand)]
enum StableCommand {
    /// Discover workspace binaries and create schema-1 release.toml without overwriting.
    Init,
    /// Inspect the schema-1 configuration and confirm the committed tree can be planned.
    Doctor,
    /// Resolve a source-bound schema-1 plan before any build.
    Plan {
        /// Save JSON to a fresh file; defaults to stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Execute a saved schema-1 plan in a fresh attempt directory.
    #[command(alias = "build")]
    Rehearse {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// Produce build-only evidence which offline verify will reject.
        #[arg(long)]
        skip_runtime: bool,
    },
    /// Inspect the last recorded schema-1 attempt without compilers or source checkout.
    Status {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Check saved schema-1 inputs, receipt and exact artifact bytes without compilers/network.
    Verify {
        #[arg(long)]
        output: PathBuf,
    },
    /// Experimental commands are provided by the separate `relship-lab` binary.
    #[command(external_subcommand, hide = true)]
    Experimental(Vec<String>),
}

impl TryFrom<StableCommand> for Command {
    type Error = anyhow::Error;

    fn try_from(command: StableCommand) -> Result<Self> {
        Ok(match command {
            StableCommand::Init => Command::Init {
                builder: None,
                directory: ".".into(),
                app_version: None,
                schema: Some(1),
                cmake_target: Vec::new(),
                configure_preset: None,
                generator: None,
            },
            StableCommand::Doctor => Command::Doctor,
            StableCommand::Plan { output } => Command::Plan {
                environment: None,
                protocol: None,
                output,
            },
            StableCommand::Rehearse {
                plan,
                output,
                skip_runtime,
            } => Command::Rehearse {
                plan,
                output,
                skip_runtime,
                nfpm: None,
                runtime: RuntimeArgs::default(),
            },
            StableCommand::Status { output, json } => Command::Status { output, json },
            StableCommand::Verify { output } => Command::Verify {
                output,
                policy: None,
            },
            StableCommand::Experimental(args) => {
                let command = args.first().map(String::as_str).unwrap_or("<command>");
                anyhow::bail!(
                    "`{command}` is not part of the stable relship interface; use `relship-lab {command} ...` for experimental commands"
                )
            }
        })
    }
}

#[derive(Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    about = "Release planning and artifact verification for Rust, Go and CMake C CLIs",
    after_help = LAB_TOP_LEVEL_HELP,
    help_template = TOP_LEVEL_TEMPLATE
)]
struct LabCli {
    #[arg(long, global = true, default_value = ".")]
    project: PathBuf,
    /// Prefer human-readable summaries where a command supports them.
    #[arg(long, global = true)]
    human: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open the integrated terminal menu.
    Menu,
    /// Review and edit project settings in the terminal.
    Settings,
    /// Manage source-bound build environments shared by local runs and CI.
    #[command(alias = "env")]
    Environment {
        #[command(subcommand)]
        command: EnvironmentCommand,
    },
    /// List canonical target IDs, compiler profiles and package support.
    Targets {
        #[arg(long, value_parser = ["rust", "go", "cmake"])]
        builder: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect controlled runtime inputs without changing project configuration.
    Runtime {
        #[command(subcommand)]
        command: RuntimeCommand,
    },
    /// Review an explicit configuration upgrade; --apply saves a backup and replacement.
    Migrate {
        #[arg(long, value_parser = clap::value_parser!(u32).range(4..=5))]
        schema: u32,
        #[arg(long)]
        apply: bool,
    },
    /// Generate, inspect and execute reviewed consumer CI contracts.
    Ci {
        #[command(subcommand)]
        command: CiCommand,
    },
    /// Inspect this executable without source, tools or credentials.
    BuildInfo {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        expect_version: Option<String>,
        #[arg(long)]
        expect_source_id: Option<String>,
        #[arg(long)]
        expect_contract: Option<u32>,
    },
    /// Prepare and recover a GitHub draft; final publication is manual.
    Github {
        /// Select a stored gh account without changing its global active login.
        #[arg(long, global = true)]
        account: Option<String>,
        #[command(subcommand)]
        command: GithubCommand,
    },
    /// Discover workspace binaries and create release.toml without overwriting.
    Init {
        /// Select a built-in Rust or Go adapter for a multi-product configuration.
        #[arg(long, value_parser = ["rust", "go", "cmake"])]
        builder: Option<String>,
        #[arg(long, default_value = ".")]
        directory: String,
        /// Go application version; never inferred from the Go toolchain version.
        #[arg(long)]
        app_version: Option<String>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=5))]
        schema: Option<u32>,
        /// Map a delivered command to its declared CMake executable target.
        #[arg(long = "cmake-target", value_name = "BINARY=TARGET")]
        cmake_target: Vec<String>,
        #[arg(long)]
        configure_preset: Option<String>,
        #[arg(long)]
        generator: Option<String>,
    },
    /// Inspect the release configuration and local toolchains; accepts work in progress.
    Doctor,
    /// Resolve a source-bound, immutable plan before any build.
    Plan {
        /// Select local overrides or the CI/default profiles from the environment lock.
        #[arg(long, value_parser = ["local", "ci"])]
        environment: Option<String>,
        /// Select the execution contract; must match the configuration capabilities.
        #[arg(long, value_parser = clap::value_parser!(u32).range(2..=6))]
        protocol: Option<u32>,
        /// Save JSON to a fresh file; defaults to stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Execute a saved plan in a fresh attempt directory.
    #[command(alias = "build")]
    Rehearse {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// Produce build-only evidence which offline verify will reject.
        #[arg(long)]
        skip_runtime: bool,
        /// Exact nFPM executable for native Linux packages.
        #[arg(long)]
        nfpm: Option<PathBuf>,
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Inspect the last recorded attempt state without compilers or source checkout.
    Status {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Check saved inputs, receipt and exact artifact bytes without compilers/network.
    Verify {
        #[arg(long)]
        output: PathBuf,
        /// Explicit trusted-key policy required for any merged worker collection.
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Derive a reviewable subset of planned worker builds and packages.
    Assign {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long = "unit")]
        units: Vec<String>,
        #[arg(long = "retry-safe-unit")]
        retry_safe: Vec<String>,
        #[arg(long)]
        skip_runtime: bool,
        #[arg(long)]
        output: PathBuf,
    },
    /// Execute an assignment in a fresh, isolated worker attempt.
    Worker {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        assignment: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        nfpm: Option<PathBuf>,
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Continue an attempt, rechecking and reusing completed unit checkpoints.
    Resume {
        #[arg(long)]
        output: PathBuf,
        #[arg(long = "allow-retry")]
        allow_retry: Vec<String>,
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        nfpm: Option<PathBuf>,
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Export completed worker units as a bounded, portable result bundle.
    Export {
        #[arg(long)]
        attempt: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Receive a bundle as candidate data without executing supplied content.
    Import {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        bundle: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Generate a local signing key and its public policy-registration material.
    Keygen {
        #[arg(long)]
        private_key: PathBuf,
        #[arg(long)]
        public_key: PathBuf,
    },
    /// Build approved source afresh and sign its completed units.
    Rebuild {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long = "unit")]
        units: Vec<String>,
        #[arg(long = "retry-safe-unit")]
        retry_safe: Vec<String>,
        #[arg(long)]
        candidate: Option<PathBuf>,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        skip_runtime: bool,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        nfpm: Option<PathBuf>,
        #[command(flatten)]
        runtime: RuntimeArgs,
    },
    /// Merge exactly one policy-authorized result for every planned unit.
    Merge {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long = "result", required = true)]
        results: Vec<PathBuf>,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CiRole {
    Worker,
    Rebuild,
}

#[derive(Subcommand)]
enum CiCommand {
    /// Inspect explicitly selected app-local Windows CRT libraries and licenses.
    InspectWindowsRuntime {
        #[arg(long)]
        sdk: PathBuf,
        #[arg(long, value_parser = ["x86_64", "aarch64"])]
        arch: String,
        #[arg(long = "directory")]
        directories: Vec<PathBuf>,
        #[arg(long = "license")]
        licenses: Vec<PathBuf>,
        #[arg(long, default_value = "follow-project", value_parser = ["follow-project", "static", "dynamic"])]
        mode: String,
    },
    /// Inspect explicit native SDK roots and tools for a reviewed environment.
    InspectSdk {
        #[arg(long)]
        id: String,
        #[arg(long)]
        version: String,
        #[arg(long = "root", required = true)]
        roots: Vec<PathBuf>,
        #[arg(long = "tool", required = true)]
        tools: Vec<PathBuf>,
    },
    /// Execute an approved native profile without signing material.
    QualifiedRun {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        expected_source: String,
        #[arg(long, value_parser=["candidate","rebuild"])]
        role: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        resume: bool,
    },
    /// Verify API-bound rebuilt results on a fresh runner, then seal them.
    Seal {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        expected_source: String,
        #[arg(long)]
        run_id: u64,
        #[arg(long)]
        run_attempt: u64,
        #[arg(long)]
        results: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        key: PathBuf,
    },
    /// Verify a sealed qualified collection without source, tools or network.
    VerifySeal {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        public_key: String,
    },
    /// Write reviewed workflow and bootstrap files without publishing them.
    Generate {
        #[arg(long, default_value = "release-ci.toml")]
        config: PathBuf,
        #[arg(long, default_value = ".github")]
        output: PathBuf,
        #[arg(long)]
        force: bool,
    },
    /// Detect generated-file drift without changing files.
    Check {
        #[arg(long, default_value = "release-ci.toml")]
        config: PathBuf,
        #[arg(long, default_value = ".github")]
        output: PathBuf,
    },
    /// Bind every planned unit to exactly one reviewed worker profile.
    Schedule {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        expected_source: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Revalidate a schedule and run one statically selected CI role.
    RunJob {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        schedule: PathBuf,
        #[arg(long)]
        profile: String,
        #[arg(long, value_enum)]
        role: CiRole,
        #[arg(long)]
        expected_source: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        candidate: Option<PathBuf>,
    },
    /// Save a complete delivery collection and stopped attempt for explicit restore.
    PackState {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        collection: PathBuf,
        #[arg(long)]
        attempt: PathBuf,
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        run_attempt: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Restore a specific saved delivery state after its previous writer stops.
    RestoreState {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        run_attempt: String,
        #[arg(long)]
        old_writer_stopped: bool,
        #[arg(long)]
        expected_source: Option<String>,
        #[arg(long)]
        expected_tag: Option<String>,
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum GithubCommand {
    /// Inspect stored accounts or check credential identity and repository access.
    Auth {
        #[command(subcommand)]
        command: GithubAuthCommand,
    },
    /// Create a reviewable draft plan using read-only remote queries.
    Plan {
        #[arg(long)]
        collection: PathBuf,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        tag: String,
        /// Allow stage to create a missing lightweight tag at the bound commit.
        #[arg(long)]
        create_tag_if_missing: bool,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        notes_file: Option<PathBuf>,
        #[arg(long)]
        prerelease: bool,
        #[arg(long)]
        output: PathBuf,
    },
    /// Execute a saved draft plan into a fresh local attempt.
    Stage {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        collection: PathBuf,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Reconcile remote state and continue unfinished uploads.
    Resume {
        #[arg(long)]
        collection: PathBuf,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        output: PathBuf,
        /// Explicitly retry an uncertain draft creation after operator review.
        #[arg(long)]
        retry_create_draft: bool,
    },
    /// Recheck exact remote tag, draft and asset bytes without remote writes.
    Verify {
        #[arg(long)]
        collection: PathBuf,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Read the last saved snapshot without source, token, tools or network.
    Status {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GithubAuthCommand {
    /// List stored github.com accounts without exposing credentials.
    Accounts {
        #[arg(long)]
        json: bool,
    },
    /// Check identity; --repo also supports repository-scoped CI/App credentials.
    Status {
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

fn run() -> Result<()> {
    if is_stable_entrypoint() {
        run_stable()
    } else {
        run_lab()
    }
}

fn is_stable_entrypoint() -> bool {
    env!("CARGO_BIN_NAME") == "relship"
}

fn run_stable() -> Result<()> {
    let cli = StableCli::parse();
    FORCE_HUMAN.store(cli.human, Ordering::Relaxed);
    match cli.command {
        None => {
            StableCli::command().print_help()?;
            println!();
            Ok(())
        }
        Some(command) => run_command(&cli.project, command.try_into()?),
    }
}

fn run_lab() -> Result<()> {
    let cli = LabCli::parse();
    FORCE_HUMAN.store(cli.human, Ordering::Relaxed);
    match cli.command {
        None => {
            if interactive_terminal() {
                interactive::run(cli.project, interactive::Entry::Home)
            } else {
                LabCli::command().print_help()?;
                println!();
                Ok(())
            }
        }
        Some(command @ (Command::Menu | Command::Settings)) => {
            ensure!(
                interactive_terminal(),
                "interactive mode requires terminal input, output and error streams; use an explicit subcommand for automation"
            );
            let entry = if matches!(command, Command::Settings) {
                interactive::Entry::Settings
            } else {
                interactive::Entry::Home
            };
            interactive::run(cli.project, entry)
        }
        Some(command) => run_command(&cli.project, command),
    }
}

fn interactive_terminal() -> bool {
    std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal()
        && std::env::var_os("TERM").is_none_or(|value| value != "dumb")
}

fn ensure_stable_surface(root: &Path, command: &Command) -> Result<()> {
    match command {
        Command::Init {
            builder,
            directory,
            app_version,
            schema,
            cmake_target,
            configure_preset,
            generator,
        } => {
            ensure!(
                builder.is_none()
                    && directory == "."
                    && app_version.is_none()
                    && schema.as_ref().is_some_and(|value| *value == 1)
                    && cmake_target.is_empty()
                    && configure_preset.is_none()
                    && generator.is_none()
                    && root.join("Cargo.toml").is_file(),
                "the stable init command only supports a root Rust workspace; use `relship-lab init` for other adapters"
            );
        }
        Command::Doctor => {
            ensure_stable_schema(config_schema(root)?, "doctor")?;
        }
        Command::Plan {
            environment,
            protocol,
            ..
        } => {
            ensure!(
                environment.is_none() && protocol.is_none(),
                "`relship plan` only exposes the stable schema-1 contract; use `relship-lab plan` for controlled environments or older protocols"
            );
            ensure_stable_schema(config_schema(root)?, "plan")?;
        }
        Command::Rehearse {
            plan,
            nfpm,
            runtime,
            ..
        } => {
            ensure!(
                nfpm.is_none() && runtime.emulators.is_empty() && runtime.rootfs.is_empty(),
                "native package and controlled-runtime replay options are experimental; use `relship-lab rehearse`"
            );
            ensure_stable_schema(json_schema(plan)?, "rehearse")?;
        }
        Command::Status { output, .. } => {
            ensure_stable_schema(json_schema(&output.join("receipt.json"))?, "status")?;
        }
        Command::Verify { output, policy } => {
            ensure!(
                policy.is_none(),
                "collection verification is experimental; use `relship-lab verify --policy ...`"
            );
            ensure_stable_schema(json_schema(&output.join("plan.json"))?, "verify")?;
        }
        _ => {
            anyhow::bail!(
                "this command is experimental and is only available through `relship-lab`"
            );
        }
    }
    Ok(())
}

fn ensure_stable_schema(schema: u64, command: &str) -> Result<()> {
    ensure!(
        schema == 1,
        "`relship {command}` supports the stable schema-1 Rust flow only; use `relship-lab {command}` for schema {schema}"
    );
    Ok(())
}

fn run_command(project: &Path, command: Command) -> Result<()> {
    let source_free = matches!(
        &command,
        Command::Status { .. }
            | Command::Keygen { .. }
            | Command::BuildInfo { .. }
            | Command::Targets { .. }
            | Command::Runtime { .. }
    ) || matches!(
        &command,
        Command::Ci {
            command: CiCommand::Seal { .. }
                | CiCommand::VerifySeal { .. }
                | CiCommand::InspectSdk { .. }
                | CiCommand::InspectWindowsRuntime { .. }
        }
    ) || matches!(
        &command,
        Command::Github {
            command: GithubCommand::Status { .. } | GithubCommand::Auth { .. },
            ..
        }
    );
    let source_free = source_free
        || match &command {
            Command::Verify { output, .. }
            | Command::Export {
                attempt: output, ..
            } => json_schema(&output.join("plan.json")).is_ok_and(|schema| schema == 6),
            _ => false,
        };
    let root = if source_free {
        project.to_path_buf()
    } else {
        source::root(project)?
    };
    if is_stable_entrypoint() {
        ensure_stable_surface(&root, &command)?;
    }
    eprintln!(
        "engine: {}/{}",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    );
    if qualified_cli::supports(&root, &command)? {
        return qualified_cli::run(&root, command);
    }
    ensure!(
        !matches!(
            &command,
            Command::Plan {
                environment: Some(_),
                ..
            }
        ),
        "--environment requires the controlled build contract"
    );
    if catalog_cli::supports(&root, &command)? {
        return catalog_cli::run(&root, command);
    }
    if let Some(runtime) = catalog_cli::runtime_args(&command) {
        ensure!(
            runtime.emulators.is_empty() && runtime.rootfs.is_empty(),
            "--emulator and --rootfs require execution protocol 5"
        );
    }
    if delivery_cli::supports(&root, &command)? {
        return delivery_cli::run(&root, command);
    }
    match command {
        Command::Targets { .. } | Command::Runtime { .. } | Command::Migrate { .. } => {
            unreachable!("catalog dispatch handled above")
        }
        Command::Menu | Command::Settings => {
            anyhow::bail!("interactive commands cannot be dispatched as build actions")
        }
        Command::Ci { command } => run_ci(&root, command)?,
        Command::Environment { command } => environment_cli::run(&root, command)?,
        Command::BuildInfo {
            json,
            expect_version,
            expect_source_id,
            expect_contract,
        } => {
            let version = env!("CARGO_PKG_VERSION");
            let source_id = cohort::model::ENGINE_SOURCE_ID;
            ensure!(
                expect_version
                    .as_deref()
                    .is_none_or(|expected| expected == version),
                "engine version does not match the installation profile"
            );
            ensure!(
                expect_source_id
                    .as_deref()
                    .is_none_or(|expected| expected == source_id),
                "engine source identity does not match the installation profile"
            );
            ensure!(
                expect_contract.is_none_or(|expected| expected == ci::model::CONTRACT),
                "engine does not support the required CI contract"
            );
            let info = serde_json::json!({
                "schema": 1,
                "package": env!("CARGO_PKG_NAME"),
                "version": version,
                "engine_source_id": source_id,
                "target": env!("KIT_ENGINE_TARGET"),
                "ci_contracts": [ci::model::CONTRACT]
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                println!(
                    "relship {version} ({})\nsource: {source_id}\nCI contract: 1",
                    env!("KIT_ENGINE_TARGET")
                );
            }
        }
        Command::Github { command, account } => run_github(&root, command, account.as_deref())?,
        Command::Init {
            builder,
            directory,
            app_version,
            schema,
            ..
        } => {
            let use_v2 = schema == Some(2)
                || builder.is_some()
                || directory != "."
                || (root.join("go.mod").exists() && !root.join("Cargo.toml").exists());
            ensure!(
                schema != Some(1) || !use_v2,
                "schema 1 only supports the root Cargo workspace"
            );
            let path = if use_v2 {
                let kind = match builder.as_deref() {
                    Some(kind) => kind,
                    None => {
                        let dir = if directory == "." {
                            root.clone()
                        } else {
                            config::safe_join(&root, &directory)?
                        };
                        match (dir.join("Cargo.toml").exists(), dir.join("go.mod").exists()) {
                            (true, false) => "rust",
                            (false, true) => "go",
                            _ => anyhow::bail!("select --builder rust or go for this directory"),
                        }
                    }
                };
                v2::plan::initialize(&root, &directory, kind, app_version.as_deref())?
            } else {
                ensure!(
                    app_version.is_none(),
                    "--app-version requires the Go adapter"
                );
                plan::initialize(&root)?
            };
            println!("created {}; review and commit the contract", path.display());
            println!("next: commit the reviewed contract and required source inputs, then run:");
            println!("  relship doctor");
            println!("  relship plan --output target/release-kit/plan.json");
        }
        Command::Doctor => {
            if config_schema(&root)? == 2 {
                let config = v2::contract::load(&root)?;
                let mut tools = std::collections::BTreeMap::new();
                for (key, spec) in v2::builder::probes(&config.products) {
                    let cwd = if spec.cwd == "." {
                        root.clone()
                    } else {
                        config::safe_join(&root, &spec.cwd)?
                    };
                    tools.insert(key, process::capture_spec(&cwd, &spec.argv, &spec.env, 60)?);
                }
                let planning = doctor_planning_check(&root, config.schema.into())?;
                let next_step = doctor_next_step(&planning);
                let report = serde_json::json!({
                        "schema": 2, "execution_protocols": [2, 3],
                        "implementation": IMPLEMENTATION, "targets": config.targets,
                        "toolchain": tools, "publication_ready": false,
                        "ready_to_plan": planning["status"].as_str() == Some("ok"),
                        "checks": {"planning": planning},
                        "next_step": next_step,
                        "available": ["source-bound-plan", "rust-build", "go-build", "task-status", "tar.gz", "zip", "offline-verify"],
                        "protocol_3_available": ["worker-assignments", "worker-transfer", "unit-resume", "candidate-import", "trusted-rebuild", "ed25519-signing", "policy-merge", "github-draft"],
                        "unavailable": ["native-packages", "release-publish", "github-oidc", "go-workspaces", "cgo"]
                });
                print_doctor_report(&report)?;
                return Ok(());
            }
            let config = config::load(&root)?;
            let cargo = process::capture(&root, &["cargo".into(), "--version".into()], 60)?;
            let metadata = process::capture(
                &root,
                &[
                    "cargo".into(),
                    "metadata".into(),
                    "--locked".into(),
                    "--no-deps".into(),
                    "--format-version".into(),
                    "1".into(),
                ],
                1200,
            )?;
            let metadata: serde_json::Value = serde_json::from_str(&metadata)?;
            ensure!(
                std::path::Path::new(
                    metadata["workspace_root"]
                        .as_str()
                        .context("missing workspace root")?
                )
                .canonicalize()?
                    == root,
                "project must be Cargo workspace root"
            );
            let planning = doctor_planning_check(&root, config.schema.into())?;
            let next_step = doctor_next_step(&planning);
            let report = serde_json::json!({
                    "implementation": IMPLEMENTATION,
                    "schema": config.schema,
                    "host": plan::host(&root)?,
                    "targets": config.targets,
                    "cargo": cargo.trim(),
                    "publication_ready": false,
                    "ready_to_plan": planning["status"].as_str() == Some("ok"),
                    "checks": {"planning": planning},
                    "next_step": next_step,
                    "available": ["local-plan", "cargo-build", "tar.gz", "zip", "sha256", "offline-verify"],
                    "unavailable": ["native-packages", "worker-transfer", "resume", "publication", "signing"]
            });
            print_doctor_report(&report)?;
        }
        Command::Plan {
            output, protocol, ..
        } => {
            let protocol = protocol.unwrap_or(2);
            let (bytes, plan_id) = if protocol == 3 {
                ensure!(
                    config_schema(&root)? == 2,
                    "protocol 3 requires a schema 2 consumer configuration"
                );
                let saved = cohort::plan::create(&root)?;
                (serde_json::to_vec_pretty(&saved)?, saved.id)
            } else if config_schema(&root)? == 2 {
                let saved = v2::plan::create(&root)?;
                (serde_json::to_vec_pretty(&saved)?, saved.id)
            } else {
                let saved = plan::create(&root)?;
                (serde_json::to_vec_pretty(&saved)?, saved.id)
            };
            if let Some(path) = output {
                let path = std::path::absolute(path)?;
                if let Ok(relative) = path.strip_prefix(&root) {
                    let name = relative.to_str().context("non-UTF8 output path")?;
                    ensure!(
                        name.starts_with("target/"),
                        "save plans outside source tree or below target/"
                    );
                    config::safe_join(&root, name)?;
                }
                let parent = path.parent().context("plan output has no parent")?;
                fs::create_dir_all(parent)?;
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&path)?;
                out.write_all(&bytes)?;
                out.write_all(b"\n")?;
                eprintln!("engine: plan {} saved to {}", plan_id, path.display());
                eprintln!(
                    "next: relship rehearse --plan {} --output target/release-kit/attempt-1",
                    path.display()
                );
            } else {
                println!("{}", String::from_utf8(bytes)?);
            }
        }
        Command::Rehearse {
            plan: path,
            output,
            skip_runtime,
            nfpm: _,
            ..
        } => {
            if json_schema(&path)? == 2 {
                let receipt =
                    v2::run::execute(&root, &v2::plan::load(&path)?, &output, skip_runtime)?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            } else {
                let receipt = execute::run(&root, &plan::load(&path)?, &output, skip_runtime)?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            if skip_runtime {
                eprintln!(
                    "next: rerun without --skip-runtime before `relship verify --output {}`",
                    output.display()
                );
            } else {
                eprintln!("next: relship verify --output {}", output.display());
            }
        }
        Command::Status { output, json } => {
            if json_schema(&output.join("receipt.json"))? == 3 {
                let receipt = cohort::run::status(&output)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                } else {
                    println!(
                        "{}: last recorded {} ({} completed units, updated {} ms since Unix epoch)",
                        receipt.plan_id,
                        receipt.status,
                        receipt.units.len(),
                        receipt.updated_at_ms
                    );
                    for invocation in &receipt.invocations {
                        println!("invocation {}: {}", invocation.id, invocation.status);
                        for task in &invocation.tasks {
                            println!(
                                "  {} {:?} {} ms{}",
                                task.id,
                                task.state,
                                task.elapsed_ms,
                                task.error
                                    .as_ref()
                                    .map(|e| format!("  {e}"))
                                    .unwrap_or_default()
                            );
                        }
                    }
                    if receipt.finished_at_ms.is_none() {
                        println!("Unfinished snapshot; process liveness is not inferred.");
                    }
                    if let Some(error) = receipt.error {
                        println!("{error}");
                    }
                }
                return Ok(());
            }
            if json_schema(&output.join("receipt.json"))? == 2 {
                let receipt = v2::run::status(&output)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                } else {
                    println!(
                        "{}: last recorded state {} (updated {} ms since Unix epoch)",
                        receipt.plan_id, receipt.status, receipt.updated_at_ms
                    );
                    if receipt.finished_at_ms.is_none() {
                        println!(
                            "Attempt is unfinished; process liveness and recovery are not inferred."
                        );
                    }
                    for task in &receipt.tasks {
                        println!(
                            "{}  {:?}  {} ms{}",
                            task.id,
                            task.state,
                            task.elapsed_ms,
                            task.error
                                .as_ref()
                                .map(|e| format!("  {e}"))
                                .unwrap_or_default()
                        );
                        if let Some(log) = &task.log {
                            println!("  logs: {}/{}.stdout / .stderr", output.display(), log);
                        }
                    }
                }
            } else {
                let receipt: relship::model::Receipt =
                    v2::plan::read_json(&output.join("receipt.json"))?;
                ensure!(receipt.schema == 1, "unsupported receipt schema");
                if json {
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                } else {
                    println!(
                        "{}: {} (schema 1 has no task-level status)",
                        receipt.plan_id, receipt.status
                    );
                }
            }
        }
        Command::Verify { output, policy } => {
            if output.join("collection.json").exists() {
                let policy = cohort::crypto::load_policy(
                    policy
                        .as_deref()
                        .context("collection verification requires --policy")?,
                )?;
                let collection = cohort::bundle::verify_collection(&root, &output, &policy)?;
                println!(
                    "verified preparation {}: {} policy-authorized units (not published)",
                    collection.id,
                    collection.selections.len()
                );
                return Ok(());
            }
            if json_schema(&output.join("plan.json"))? == 3 {
                let receipt = cohort::run::verify_run(&root, &output)?;
                println!(
                    "checked worker preparation {}: {} completed units (trust requires merge policy)",
                    receipt.plan_id,
                    receipt.units.len()
                );
                return Ok(());
            }
            if json_schema(&output.join("plan.json"))? == 2 {
                let receipt = v2::run::verify(&root, &output)?;
                println!(
                    "verified {}: {} archives (local unsigned evidence)",
                    receipt.plan_id,
                    receipt.artifacts.len()
                );
                return Ok(());
            }
            let receipt = verify::verify(&root, &output)?;
            println!(
                "verified {}: {} archives (local unsigned evidence)",
                receipt.plan_id,
                receipt.artifacts.len()
            );
        }
        Command::Assign {
            plan,
            units,
            retry_safe,
            skip_runtime,
            output,
        } => {
            let plan = cohort::plan::load(&plan)?;
            cohort::plan::validate(&root, &plan)?;
            let units = cohort::plan::select(&plan, &units)?;
            let retry = selected_or_empty(&plan, &retry_safe)?;
            let assignment =
                cohort::plan::assignment(&plan, units, retry, skip_runtime, None, None)?;
            write_new_json(&root, &output, &assignment)?;
            println!(
                "assigned {}: {} units",
                assignment.id,
                assignment.units.len()
            );
        }
        Command::Worker {
            plan,
            assignment,
            output,
            nfpm: _,
            ..
        } => {
            let plan = cohort::plan::load(&plan)?;
            let assignment = cohort::io::read_json(&assignment)?;
            let receipt =
                cohort::run::execute(&root, &plan, &assignment, &output, false, &[], None)?;
            export_default(&root, &output)?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        Command::Resume {
            output,
            allow_retry,
            key,
            nfpm: _,
            ..
        } => {
            let plan = cohort::plan::load(&config::safe_join(&output, "plan.json")?)?;
            let assignment =
                cohort::io::read_json(&config::safe_join(&output, "assignment.json")?)?;
            let retry = selected_or_empty(&plan, &allow_retry)?;
            let key = key.as_deref().map(cohort::crypto::load_key).transpose()?;
            let receipt = cohort::run::execute(
                &root,
                &plan,
                &assignment,
                &output,
                true,
                &retry,
                key.as_ref(),
            )?;
            export_default(&root, &output)?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        Command::Export { attempt, output } => {
            let bundle = cohort::bundle::export_run(&root, &attempt, &output)?;
            println!("exported {}: {} units", bundle.id, bundle.units.len());
        }
        Command::Import {
            plan,
            bundle,
            output,
        } => {
            let plan = cohort::plan::load(&plan)?;
            let bundle = cohort::bundle::import_candidate(&root, &plan, &bundle, &output)?;
            println!(
                "candidate {}: {} units; supplied code was not executed",
                bundle.id,
                bundle.units.len()
            );
        }
        Command::Keygen {
            private_key,
            public_key,
        } => {
            let key = cohort::crypto::keygen(&private_key, &public_key)?;
            println!("public rebuild key: {key}");
        }
        Command::Rebuild {
            plan,
            units,
            retry_safe,
            candidate,
            key,
            skip_runtime,
            output,
            nfpm: _,
            ..
        } => {
            let plan = cohort::plan::load(&plan)?;
            cohort::plan::validate(&root, &plan)?;
            let key = cohort::crypto::load_key(&key)?;
            let candidate = candidate
                .as_deref()
                .map(|dir| cohort::bundle::candidate_ref(&root, &plan, dir))
                .transpose()?;
            let units = if units.is_empty() {
                candidate
                    .as_ref()
                    .map(|c| c.digests.keys().copied().collect())
                    .unwrap_or_else(|| (0..plan.units.len()).collect())
            } else {
                cohort::plan::select(&plan, &units)?
            };
            let candidate = candidate.map(|mut c| {
                c.digests.retain(|unit, _| units.contains(unit));
                c
            });
            let retry = selected_or_empty(&plan, &retry_safe)?;
            let assignment = cohort::plan::assignment(
                &plan,
                units,
                retry,
                skip_runtime,
                Some(cohort::crypto::public_key(&key)),
                candidate,
            )?;
            let receipt =
                cohort::run::execute(&root, &plan, &assignment, &output, false, &[], Some(&key))?;
            export_default(&root, &output)?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        Command::Merge {
            plan,
            results,
            policy,
            output,
        } => {
            let plan = cohort::plan::load(&plan)?;
            let policy = cohort::crypto::load_policy(&policy)?;
            let collection = cohort::bundle::merge(&root, &plan, &results, &policy, &output)?;
            println!(
                "prepared {}: {} policy-authorized units; publication_ready=false",
                collection.id,
                collection.selections.len()
            );
        }
    }
    Ok(())
}

fn run_ci(root: &std::path::Path, command: CiCommand) -> Result<()> {
    let at = |path: PathBuf| {
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    };
    let expected = |commit: &str| -> Result<()> {
        ensure!(
            commit.len() == 40
                && commit
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "expected source must be an exact lowercase commit SHA"
        );
        ensure!(
            source::git(root, &["rev-parse", "HEAD"])?.trim() == commit,
            "CI checkout differs from the approved source commit"
        );
        Ok(())
    };
    match command {
        CiCommand::InspectWindowsRuntime {
            sdk,
            arch,
            directories,
            licenses,
            mode,
        } => {
            let sdk: relship::compatibility::NativeSdkExpectation =
                serde_json::from_slice(&std::fs::read(sdk)?)?;
            let mode = match mode.as_str() {
                "static" => relship::compatibility::windows_crt::WindowsRuntimeMode::Static,
                "dynamic" => relship::compatibility::windows_crt::WindowsRuntimeMode::Dynamic,
                _ => relship::compatibility::windows_crt::WindowsRuntimeMode::FollowProject,
            };
            let policy = relship::compatibility::windows_crt::inspect_runtime(
                relship::compatibility::Architecture::parse(&arch)?,
                &sdk,
                &directories,
                &licenses,
                mode,
            )?;
            println!("{}", serde_json::to_string_pretty(&policy)?);
        }
        CiCommand::InspectSdk {
            id,
            version,
            roots,
            tools,
        } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&relship::qualified::run::inspect_sdk(
                    &id, &version, &roots, &tools
                )?)?
            );
        }
        CiCommand::QualifiedRun {
            config,
            plan,
            profile,
            expected_source,
            role,
            output,
            resume,
        } => {
            expected(&expected_source)?;
            let cfg = ci::config::load(&at(config))?;
            let plan = relship::qualified::plan::load(&at(plan))?;
            let role = if role == "candidate" {
                ci::seal::Role::Candidate
            } else {
                ci::seal::Role::Rebuild
            };
            let receipt = ci::qualified::execute_job(
                root,
                &cfg,
                &plan,
                &profile,
                role,
                &expected_source,
                &at(output),
                resume,
            )?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        CiCommand::Seal {
            config,
            plan,
            expected_source,
            run_id,
            run_attempt,
            results,
            output,
            key,
        } => {
            let cfg = ci::config::load(&at(config))?;
            ci::config::assert_current_engine(&cfg)?;
            let plan = relship::qualified::plan::load(&at(plan))?;
            let result = ci::seal::execute(
                &cfg,
                &plan,
                &expected_source,
                run_id,
                run_attempt,
                &at(results),
                &at(output),
                &at(key),
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        CiCommand::VerifySeal { output, public_key } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&ci::seal::verify_collection(
                    &at(output),
                    &public_key
                )?)?
            );
        }
        CiCommand::Generate {
            config,
            output,
            force,
        } => {
            let profile = ci::config::load(&at(config))?;
            ci::config::assert_current_engine(&profile)?;
            ci::render::generate(root, &profile, &at(output), force)?;
            println!("generated reviewed relship workflow files; no remote changes made");
        }
        CiCommand::Check { config, output } => {
            let profile = ci::config::load(&at(config))?;
            ci::config::assert_current_engine(&profile)?;
            ci::render::check(root, &profile, &at(output))?;
            println!("generated CI files match the installation and scheduling profile");
        }
        CiCommand::Schedule {
            config,
            plan,
            expected_source,
            output,
        } => {
            expected(&expected_source)?;
            let profile = ci::config::load(&at(config))?;
            let plan_path = at(plan);
            let schedule = if json_schema(&plan_path)? == 5 {
                let plan = v5::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                ci::schedule::create_v5(root, &profile, &plan)?
            } else if json_schema(&plan_path)? == 4 {
                let plan = delivery::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                ci::schedule::create_delivery(root, &profile, &plan)?
            } else {
                let plan = cohort::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                ci::schedule::create(root, &profile, &plan)?
            };
            let path = at(output);
            ensure!(!path.exists(), "schedule output already exists");
            cohort::io::write_json_atomic(&path, &schedule)?;
            println!("{}", serde_json::to_string_pretty(&schedule)?);
        }
        CiCommand::RunJob {
            config,
            plan,
            schedule,
            profile,
            role,
            expected_source,
            output,
            key,
            candidate,
        } => {
            expected(&expected_source)?;
            let configuration = ci::config::load(&at(config))?;
            let plan_path = at(plan);
            let schedule = cohort::io::read_json(&at(schedule))?;
            let key = key.map(at);
            let candidate = candidate.map(at);
            let role = match role {
                CiRole::Worker => ci::model::JobRole::Worker,
                CiRole::Rebuild => ci::model::JobRole::Rebuild,
            };
            let receipt = if json_schema(&plan_path)? == 5 {
                let plan = v5::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                serde_json::to_value(ci::run::execute_v5_job(
                    root,
                    &configuration,
                    &plan,
                    &schedule,
                    &profile,
                    role,
                    key.as_deref(),
                    candidate.as_deref(),
                    &at(output),
                )?)?
            } else if json_schema(&plan_path)? == 4 {
                let plan = delivery::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                serde_json::to_value(ci::run::execute_delivery_job(
                    root,
                    &configuration,
                    &plan,
                    &schedule,
                    &profile,
                    role,
                    key.as_deref(),
                    candidate.as_deref(),
                    &at(output),
                )?)?
            } else {
                let plan = cohort::plan::load(&plan_path)?;
                ensure!(
                    plan.source.commit == expected_source,
                    "CI plan differs from approved source commit"
                );
                serde_json::to_value(ci::run::execute_job(
                    root,
                    &configuration,
                    &plan,
                    &schedule,
                    &profile,
                    role,
                    key.as_deref(),
                    candidate.as_deref(),
                    &at(output),
                )?)?
            };
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        CiCommand::PackState {
            config,
            collection,
            attempt,
            run_id,
            run_attempt,
            output,
        } => {
            let profile = ci::config::load(&at(config))?;
            ci::state::pack(
                root,
                &profile,
                &at(collection),
                &at(attempt),
                &run_id,
                &run_attempt,
                &at(output),
            )?;
            println!("saved complete delivery state for explicit restore");
        }
        CiCommand::RestoreState {
            config,
            archive,
            run_id,
            run_attempt,
            old_writer_stopped,
            expected_source,
            expected_tag,
            output,
        } => {
            let profile = ci::config::load(&at(config))?;
            let output = at(output);
            ci::state::restore(
                root,
                &profile,
                &at(archive),
                &run_id,
                &run_attempt,
                old_writer_stopped,
                &output,
            )?;
            let plan = github::plan::load(&output.join("attempt/plan.json"))?;
            ensure!(
                expected_source
                    .as_deref()
                    .is_none_or(|value| value == plan.source_commit),
                "restored source differs from approved dispatch"
            );
            ensure!(
                expected_tag
                    .as_deref()
                    .is_none_or(|value| value == plan.tag),
                "restored tag differs from approved dispatch"
            );
            println!("restored the explicitly selected delivery state");
        }
    }
    Ok(())
}

fn run_github(root: &std::path::Path, command: GithubCommand, account: Option<&str>) -> Result<()> {
    if let GithubCommand::Status { output, json } = &command {
        let receipt = github::run::status(output)?;
        if *json {
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        } else {
            println!(
                "{}: {} (last saved snapshot at {} ms)",
                receipt.plan_id, receipt.status, receipt.updated_at_ms
            );
            if let Some(error) = receipt.error {
                println!("{error}");
            }
        }
        return Ok(());
    }
    if let GithubCommand::Auth { command } = command {
        return run_github_auth(command, account);
    }
    let mut api = github::auth::client(account)?;
    if let Some(account) = account {
        eprintln!("GitHub credential account: {account} (gh; identity checked)");
    }
    let receipt = match command {
        GithubCommand::Plan {
            collection,
            policy,
            repo,
            tag,
            create_tag_if_missing,
            title,
            notes_file,
            prerelease,
            output,
        } => {
            let notes = if let Some(path) = notes_file {
                let meta = fs::symlink_metadata(&path)?;
                ensure!(
                    meta.is_file() && !meta.file_type().is_symlink() && meta.len() <= 1024 * 1024,
                    "notes must be a regular file no larger than 1 MiB"
                );
                use std::io::Read;
                let mut bytes = Vec::new();
                fs::File::open(path)?
                    .take(1024 * 1024 + 1)
                    .read_to_end(&mut bytes)?;
                ensure!(bytes.len() <= 1024 * 1024, "notes grew beyond limit");
                String::from_utf8(bytes).context("notes must be UTF-8")?
            } else {
                String::new()
            };
            let options = github::plan::Options {
                repository: repo,
                title: title.unwrap_or_else(|| tag.clone()),
                tag,
                create_tag_if_missing,
                notes,
                prerelease,
            };
            let saved = if json_schema(&collection.join("collection.json"))? == 5 {
                let policy = catalog_cli::load_policy(&policy)?;
                github::plan::create_v5(root, &collection, &policy, options, &mut api)?
            } else {
                let policy = cohort::crypto::load_policy(&policy)?;
                github::plan::create(root, &collection, &policy, options, &mut api)?
            };
            write_new_json(root, &output, &saved)?;
            println!(
                "planned GitHub draft {}: {} assets; no remote writes",
                saved.id,
                saved.assets.len()
            );
            return Ok(());
        }
        GithubCommand::Stage {
            plan,
            collection,
            policy,
            output,
        } => {
            let saved = github::plan::load(&plan)?;
            if json_schema(&collection.join("collection.json"))? == 5 {
                let policy = catalog_cli::load_policy(&policy)?;
                github::run::stage_v5(root, &collection, &policy, &saved, &output, &mut api)?
            } else {
                let policy = cohort::crypto::load_policy(&policy)?;
                github::run::stage(root, &collection, &policy, &saved, &output, &mut api)?
            }
        }
        GithubCommand::Resume {
            collection,
            policy,
            output,
            retry_create_draft,
        } => {
            if json_schema(&collection.join("collection.json"))? == 5 {
                let policy = catalog_cli::load_policy(&policy)?;
                github::run::resume_v5(
                    root,
                    &collection,
                    &policy,
                    &output,
                    &mut api,
                    retry_create_draft,
                )?
            } else {
                let policy = cohort::crypto::load_policy(&policy)?;
                github::run::resume(
                    root,
                    &collection,
                    &policy,
                    &output,
                    &mut api,
                    retry_create_draft,
                )?
            }
        }
        GithubCommand::Verify {
            collection,
            policy,
            output,
        } => {
            if json_schema(&collection.join("collection.json"))? == 5 {
                let policy = catalog_cli::load_policy(&policy)?;
                github::run::verify_v5(root, &collection, &policy, &output, &mut api)?
            } else {
                let policy = cohort::crypto::load_policy(&policy)?;
                github::run::verify(root, &collection, &policy, &output, &mut api)?
            }
        }
        GithubCommand::Status { .. } | GithubCommand::Auth { .. } => unreachable!(),
    };
    println!("{}", serde_json::to_string_pretty(&receipt)?);
    Ok(())
}

fn run_github_auth(command: GithubAuthCommand, account: Option<&str>) -> Result<()> {
    match command {
        GithubAuthCommand::Accounts { json } => {
            ensure!(
                account.is_none(),
                "omit --account when listing stored accounts"
            );
            let accounts = github::auth::accounts()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&accounts)?);
            } else {
                for account in accounts {
                    println!(
                        "{} {}{} ({})",
                        account.host,
                        account.login,
                        if account.active { " [active]" } else { "" },
                        account.state
                    );
                }
            }
        }
        GithubAuthCommand::Status { repo, json } => {
            use github::model::Api;
            if let Some(repo) = &repo {
                github::plan::repository_name(repo)?;
            }
            let mut api = github::auth::client(account)?;
            let repository = repo
                .as_deref()
                .map(|repo| api.repository(repo))
                .transpose()?;
            let identity = match api.identity() {
                Ok(identity) => Some(identity),
                Err(_) if account.is_none() && repository.is_some() => None,
                Err(_) => anyhow::bail!(
                    "could not verify user identity; for repository-scoped credentials use github auth status --repo OWNER/REPO"
                ),
            };
            let view = serde_json::json!({
                "source": if account.is_some() { "gh" } else { "environment" },
                "selected_account": account,
                "identity_verified": identity.is_some(), "identity": identity,
                "repository": repository,
                "repository_access": if repository.is_some() { Some("readable") } else { None },
                "write_access_checked": false,
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                println!("credential source: {}", view["source"].as_str().unwrap());
                if let Some(identity) = identity {
                    println!("authenticated user: {} ({})", identity.login, identity.id);
                } else {
                    println!("user identity: not verified");
                }
                if let Some(repository) = repository {
                    println!(
                        "repository: {} ({}); read access checked, write access not exercised",
                        repository.full_name, repository.id
                    );
                }
            }
        }
    }
    Ok(())
}

fn selected_or_empty(plan: &cohort::model::Plan, names: &[String]) -> Result<Vec<usize>> {
    if names.is_empty() {
        Ok(vec![])
    } else {
        cohort::plan::select(plan, names)
    }
}
fn export_default(root: &std::path::Path, output: &std::path::Path) -> Result<()> {
    let plan = cohort::plan::load(&config::safe_join(output, "plan.json")?)?;
    let directory = output.join("result");
    if directory.exists() {
        cohort::bundle::validate(root, &plan, &directory)?;
    } else {
        cohort::bundle::export_run(root, output, &directory)?;
    }
    Ok(())
}
fn write_new_json<T: serde::Serialize>(
    root: &std::path::Path,
    path: &std::path::Path,
    value: &T,
) -> Result<()> {
    let path = std::path::absolute(path)?;
    if let Ok(relative) = path.strip_prefix(root) {
        let name = relative.to_str().context("non-UTF8 output")?;
        ensure!(
            name.starts_with("target/"),
            "save records outside source or below target/"
        );
        config::safe_join(root, name)?;
    }
    fs::create_dir_all(path.parent().context("record has no parent")?)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

fn print_doctor_report(report: &serde_json::Value) -> Result<()> {
    if FORCE_HUMAN.load(Ordering::Relaxed) || std::io::stdout().is_terminal() {
        let schema = report["schema"].as_u64().unwrap_or_default();
        let targets = report["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let planning = &report["checks"]["planning"];
        println!("relship doctor");
        println!("schema: {schema}");
        println!("targets: {targets}");
        println!(
            "planning: {}",
            planning["status"].as_str().unwrap_or("not checked")
        );
        if let Some(detail) = planning["detail"].as_str() {
            println!("reason: {}", detail.trim());
        }
        println!(
            "publication ready: {}",
            report["publication_ready"].as_bool().unwrap_or(false)
        );
        if let Some(next) = report["next_step"].as_str() {
            println!("next: {next}");
        }
    } else {
        println!("{}", serde_json::to_string_pretty(report)?);
    }
    Ok(())
}

fn doctor_next_step(planning: &serde_json::Value) -> String {
    if planning["status"].as_str() == Some("ok") {
        return "run `relship plan --output target/release-kit/plan.json`".into();
    }
    let detail = planning["detail"].as_str().unwrap_or_default();
    if let Some(path) = detail.strip_prefix("required tracked input: ") {
        return format!(
            "track and commit `{}`, then rerun `relship doctor`",
            path.trim()
        );
    }
    if detail.contains("requires a clean committed source tree") {
        return "commit or clean the listed source changes, then rerun `relship doctor`".into();
    }
    if let Some(path) =
        detail.strip_prefix("ignored input outside target/ is not covered by source identity: ")
    {
        return format!(
            "move `{}` below `target/` or remove it, then rerun `relship doctor`",
            path.trim()
        );
    }
    "resolve the planning blocker shown above, then rerun `relship doctor`".into()
}

fn recovery_hint(error: &anyhow::Error) -> Option<String> {
    let message = format!("{error:#}");
    if let Some(input) = message
        .split("required tracked input: ")
        .nth(1)
        .and_then(|value| value.lines().next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(format!(
            "add and commit required input `{input}`, then rerun the command"
        ));
    }
    if message.contains("release planning requires a clean committed source tree") {
        return Some("commit or clean the listed source changes, then rerun the command".into());
    }
    if message.contains("release.toml already exists") {
        return Some("review the existing release.toml, then run `relship doctor`".into());
    }
    if message.contains("release.toml not found") {
        return None;
    }
    None
}

fn doctor_planning_check(root: &Path, schema: u64) -> Result<serde_json::Value> {
    let result = match schema {
        1 => plan::create(root).map(|_| ()),
        2 => v2::plan::create(root).map(|_| ()),
        _ => anyhow::bail!("doctor planning preflight does not support schema {schema}"),
    };
    Ok(match result {
        Ok(()) => serde_json::json!({
            "status": "ok",
            "required_for_plan": true,
            "detail": "A local plan can be created from the current committed source."
        }),
        Err(error) => serde_json::json!({
            "status": "blocked",
            "required_for_plan": true,
            "detail": format!("{error:#}")
        }),
    })
}

fn config_schema(root: &std::path::Path) -> Result<u64> {
    let path = config::safe_join(root, "release.toml")?;
    ensure!(
        path.is_file(),
        "release.toml not found in {}; run `relship init` first",
        root.display()
    );
    let value: toml::Value = toml::from_str(
        &fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("parse {}", path.display()))?;
    let schema = value
        .get("schema")
        .and_then(toml::Value::as_integer)
        .context("missing configuration schema")?;
    ensure!(matches!(schema, 1..=5), "unsupported release.toml schema");
    Ok(schema as u64)
}
fn json_schema(path: &std::path::Path) -> Result<u64> {
    let value: serde_json::Value = v2::plan::read_json(path)?;
    let schema = value
        .get("schema")
        .and_then(serde_json::Value::as_u64)
        .context("missing saved schema")?;
    ensure!(matches!(schema, 1..=6), "unsupported saved schema");
    Ok(schema)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("engine: {error:#}");
        if let Some(hint) = recovery_hint(&error) {
            eprintln!("next: {hint}");
        }
        let interrupted = error.chain().any(|cause| {
            cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::Interrupted)
        });
        std::process::exit(if interrupted { 130 } else { 1 });
    }
}
