use super::{
    environment::{ToolVersions, exact_version},
    model::{Builder, Config},
    toolchain::validate_requested_version,
};
use crate::{ci, process, v2::builder::ToolContext};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

type Capture<'a> = dyn FnMut(&[String], &BTreeMap<String, String>) -> Result<String> + 'a;

fn rust_toolchain(runner: &ci::model::Runner, native_host: &str) -> Result<String> {
    let mut versions = ToolVersions::from_runner(runner);
    if runner.host != native_host {
        versions.rust_host = None;
    }
    rust_toolchain_versions(&versions, native_host)
}

fn rust_toolchain_versions(versions: &ToolVersions, native_host: &str) -> Result<String> {
    let version = versions
        .rust_version
        .as_deref()
        .context("qualified Rust metadata requires an exact planning-tools.rust-version")?;
    exact_version(version)?;
    let (os, arch) = native_host
        .split_once('-')
        .context("invalid native planning host")?;
    let suffix = match os {
        "linux" => "unknown-linux-gnu",
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        _ => anyhow::bail!("unsupported native planning host: {native_host}"),
    };
    ensure!(
        matches!(arch, "x86_64" | "aarch64"),
        "unsupported native planning architecture"
    );
    let default = format!("{arch}-{suffix}");
    let host = versions.rust_host.as_deref().unwrap_or(&default);
    ensure!(
        host == default || (os == "linux" && host == format!("{arch}-unknown-linux-musl")),
        "planning-tools.rust-host must match the current native planning host"
    );
    Ok(format!("{version}-{host}"))
}

fn absolute_output(output: &str, name: &str) -> Result<String> {
    let value = output.trim();
    ensure!(
        !value.is_empty() && !value.contains(['\r', '\n', '\0']) && Path::new(value).is_absolute(),
        "qualified metadata {name} must resolve to one absolute path"
    );
    Ok(value.into())
}

fn rust_context(
    runner: &ci::model::Runner,
    native_host: &str,
    capture: &mut Capture<'_>,
) -> Result<ToolContext> {
    let toolchain = rust_toolchain(runner, native_host)?;
    rust_context_selected(&toolchain, runner.rust_version.as_deref().unwrap(), capture)
}

fn rust_context_selected(
    toolchain: &str,
    version: &str,
    capture: &mut Capture<'_>,
) -> Result<ToolContext> {
    let mut environment = BTreeMap::from([("RUSTUP_TOOLCHAIN".into(), toolchain.to_owned())]);
    let mut programs = BTreeMap::new();
    for name in ["cargo", "rustc"] {
        let output = capture(
            &[
                "rustup".into(),
                "which".into(),
                "--toolchain".into(),
                toolchain.into(),
                name.into(),
            ],
            &environment,
        )
        .with_context(|| {
            format!("resolve exact qualified planning {name}; install {toolchain} first")
        })?;
        programs.insert(name, absolute_output(&output, name)?);
    }
    environment.insert("RUSTC".into(), programs["rustc"].clone());
    for name in ["cargo", "rustc"] {
        let output = capture(&[programs[name].clone(), "--version".into()], &environment)?;
        validate_requested_version(name, &output, version)?;
    }
    Ok(ToolContext {
        program: programs.remove("cargo").unwrap(),
        environment,
    })
}

fn go_context(version: &str, program: String, capture: &mut Capture<'_>) -> Result<ToolContext> {
    let mut environment = BTreeMap::from([
        ("GOENV".into(), "off".into()),
        ("GOWORK".into(), "off".into()),
        ("GOTOOLCHAIN".into(), "local".into()),
        ("CGO_ENABLED".into(), "0".into()),
    ]);
    let output = capture(&[program.clone(), "version".into()], &environment)?;
    validate_requested_version("go", &output, version)?;
    let output = capture(
        &[program.clone(), "env".into(), "GOROOT".into()],
        &environment,
    )?;
    environment.insert("GOROOT".into(), absolute_output(&output, "GOROOT")?);
    Ok(ToolContext {
        program,
        environment,
    })
}

fn path_tool(root: &Path, name: &str) -> Result<String> {
    let filename = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    };
    let path = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|directory| {
            if directory.is_absolute() {
                directory
            } else {
                root.join(directory)
            }
        })
        .map(|directory| directory.join(&filename))
        .find(|path| path.is_file())
        .with_context(|| {
            format!("qualified metadata requires the configured exact {name} executable on PATH")
        })?;
    let path: PathBuf = path.canonicalize()?;
    path.to_str()
        .map(str::to_owned)
        .context("non-UTF8 planning tool path")
}

fn required_languages<'a>(
    config: &'a Config,
    runner: &ci::model::Runner,
) -> Result<BTreeSet<&'a str>> {
    let needs = config
        .products
        .iter()
        .map(|p| p.build.name())
        .collect::<BTreeSet<_>>();
    if needs.contains("rust") {
        runner.rust_version.as_ref().context(
            "qualified Rust metadata requires coordinator.rust-version in release-ci.toml",
        )?;
    }
    if needs.contains("go") {
        runner
            .go_version
            .as_ref()
            .context("qualified Go metadata requires coordinator.go-version in release-ci.toml")?;
    }
    Ok(needs)
}

/// Select already installed exact compilers for metadata only.
pub(super) fn prepare(
    root: &Path,
    config: &Config,
    ci: &ci::model::Config,
) -> Result<BTreeMap<String, ToolContext>> {
    ci::config::validate(ci)?;
    ensure!(
        ci.execution_protocol == 6,
        "qualified plan requires matching CI execution protocol"
    );
    // Validate all requirements before invoking either language tool.
    let needs = required_languages(config, &ci.coordinator)?;
    validate_project_requirements(root, config, &ToolVersions::from_runner(&ci.coordinator))?;
    let mut capture = |argv: &[String], environment: &BTreeMap<String, String>| {
        process::capture_spec(root, argv, environment, 1200)
    };
    let mut tools = BTreeMap::new();
    if needs.contains("rust") {
        let native_host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        tools.insert(
            "rust".into(),
            rust_context(&ci.coordinator, &native_host, &mut capture)?,
        );
    }
    if needs.contains("go") {
        tools.insert(
            "go".into(),
            go_context(
                ci.coordinator.go_version.as_deref().unwrap(),
                path_tool(root, "go")?,
                &mut capture,
            )?,
        );
    }
    Ok(tools)
}

/// Resolve installed metadata compilers from the source-bound environment lock.
/// No installation, channel update or automatic Go toolchain download is allowed.
pub(super) fn prepare_locked(
    root: &Path,
    config: &Config,
    versions: &ToolVersions,
) -> Result<BTreeMap<String, ToolContext>> {
    prepare_locked_with_timeout(root, config, versions, 1200)
}

pub(super) fn prepare_locked_with_timeout(
    root: &Path,
    config: &Config,
    versions: &ToolVersions,
    timeout_seconds: u64,
) -> Result<BTreeMap<String, ToolContext>> {
    versions.validate()?;
    validate_project_requirements(root, config, versions)?;
    let needs = config
        .products
        .iter()
        .map(|product| product.build.name())
        .collect::<BTreeSet<_>>();
    for language in ["rust", "go"] {
        if needs.contains(language) {
            ensure!(
                versions.version(language).is_some(),
                "qualified metadata requires an exact planning-tools.{language}-version"
            );
        }
    }
    let mut capture = |argv: &[String], environment: &BTreeMap<String, String>| {
        process::capture_spec(root, argv, environment, timeout_seconds)
    };
    let mut tools = BTreeMap::new();
    if needs.contains("rust") {
        let native_host = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let toolchain = rust_toolchain_versions(versions, &native_host)?;
        tools.insert(
            "rust".into(),
            rust_context_selected(
                &toolchain,
                versions.rust_version.as_deref().unwrap(),
                &mut capture,
            )?,
        );
    }
    if needs.contains("go") {
        tools.insert(
            "go".into(),
            go_context(
                versions.go_version.as_deref().unwrap(),
                path_tool(root, "go")?,
                &mut capture,
            )?,
        );
    }
    Ok(tools)
}

fn product_directory(root: &Path, directory: &str) -> Result<PathBuf> {
    if directory == "." {
        Ok(root.to_path_buf())
    } else {
        crate::config::safe_join(root, directory)
    }
}

fn manifest(root: &Path, path: &Path) -> Result<toml::Value> {
    let relative = path
        .strip_prefix(root)
        .context("project manifest leaves source root")?
        .to_str()
        .context("non-UTF8 project manifest")?
        .replace('\\', "/");
    let path = crate::config::safe_join(root, &relative)?;
    toml::from_str(&fs::read_to_string(&path)?)
        .with_context(|| format!("read project compiler requirements from {}", path.display()))
}

fn minimum_version(value: &str, language: &str) -> Result<semver::Version> {
    let pieces = value.split('.').collect::<Vec<_>>();
    ensure!(
        matches!(pieces.len(), 2 | 3)
            && pieces
                .iter()
                .all(|piece| !piece.is_empty() && piece.bytes().all(|byte| byte.is_ascii_digit())),
        "{language} minimum version must be a stable major.minor or major.minor.patch release"
    );
    let normalized = if pieces.len() == 2 {
        format!("{value}.0")
    } else {
        value.into()
    };
    exact_version(&normalized)
}

fn check_minimum(selected: &str, minimum: &str, language: &str, context: &str) -> Result<()> {
    ensure!(
        exact_version(selected)? >= minimum_version(minimum, language)?,
        "selected {language} {selected} is below {context} minimum {minimum}"
    );
    Ok(())
}

fn rust_channel(root: &Path, directory: &Path, selected: &str) -> Result<()> {
    for ancestor in directory
        .ancestors()
        .take_while(|ancestor| ancestor.starts_with(root))
    {
        let candidates = ["rust-toolchain", "rust-toolchain.toml"]
            .into_iter()
            .map(|name| ancestor.join(name))
            .filter(|path| path.exists())
            .collect::<Vec<_>>();
        ensure!(
            candidates.len() <= 1,
            "project has both rust-toolchain and rust-toolchain.toml in {}",
            ancestor.display()
        );
        if let Some(path) = candidates.first() {
            let relative = path
                .strip_prefix(root)?
                .to_str()
                .context("non-UTF8 rust-toolchain path")?
                .replace('\\', "/");
            let text = fs::read_to_string(crate::config::safe_join(root, &relative)?)?;
            let channel = if text.trim_start().starts_with('[') {
                let value: toml::Value = toml::from_str(&text)?;
                value
                    .get("toolchain")
                    .and_then(|value| value.get("channel"))
                    .and_then(toml::Value::as_str)
                    .context("rust-toolchain.toml lacks toolchain.channel")?
                    .to_owned()
            } else {
                text.trim().to_owned()
            };
            exact_version(&channel).with_context(|| format!(
                "{relative} must select an exact stable Rust release; moving channels cannot define a locked release"))?;
            ensure!(
                channel == selected,
                "selected Rust {selected} conflicts with {relative} channel {channel}"
            );
            return Ok(());
        }
    }
    Ok(())
}

fn cargo_requirement(
    value: &toml::Value,
    workspace: Option<&str>,
    selected: &str,
    path: &Path,
) -> Result<()> {
    if let Some(requirement) = value
        .get("package")
        .and_then(|package| package.get("rust-version"))
    {
        let minimum = if let Some(minimum) = requirement.as_str() {
            minimum
        } else {
            ensure!(
                requirement.get("workspace").and_then(toml::Value::as_bool) == Some(true),
                "invalid Cargo package.rust-version in {}",
                path.display()
            );
            workspace
                .context("Cargo rust-version.workspace requires workspace.package.rust-version")?
        };
        check_minimum(
            selected,
            minimum,
            "Rust",
            &format!("Cargo manifest {}", path.display()),
        )?;
    }
    Ok(())
}

fn cargo_manifests(root: &Path, directory: &Path, output: &mut Vec<PathBuf>) -> Result<()> {
    ensure!(
        output.len() <= 4096,
        "too many source Cargo manifests for compiler requirement inspection"
    );
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir()
            && !matches!(
                entry.file_name().to_str(),
                Some(".git" | "target" | "node_modules")
            )
        {
            cargo_manifests(root, &entry.path(), output)?;
        } else if kind.is_file() && entry.file_name() == "Cargo.toml" {
            let relative = entry
                .path()
                .strip_prefix(root)?
                .to_str()
                .context("non-UTF8 Cargo manifest path")?
                .replace('\\', "/");
            output.push(crate::config::safe_join(root, &relative)?);
        }
    }
    Ok(())
}

/// Validate source compiler declarations before invoking Cargo or Go metadata.
pub fn validate_project_requirements(
    root: &Path,
    config: &Config,
    versions: &ToolVersions,
) -> Result<()> {
    for product in &config.products {
        let directory = product_directory(root, &product.directory)?;
        match &product.build {
            Builder::Existing(crate::v2::model::Builder::Rust {
                package,
                manifest: selected_manifest,
                ..
            }) => {
                let selected = versions.rust_version.as_deref().context(
                    "qualified Rust metadata requires an exact planning-tools.rust-version",
                )?;
                rust_channel(root, &directory, selected)?;
                let workspace_path = directory.join("Cargo.toml");
                let workspace_manifest = manifest(root, &workspace_path)?;
                let workspace = workspace_manifest
                    .get("workspace")
                    .and_then(|value| value.get("package"))
                    .and_then(|value| value.get("rust-version"))
                    .and_then(toml::Value::as_str);
                let explicit = directory.join(selected_manifest);
                let value = manifest(root, &explicit)?;
                cargo_requirement(&value, workspace, selected, &explicit)?;
                if value
                    .get("package")
                    .and_then(|value| value.get("name"))
                    .and_then(toml::Value::as_str)
                    != Some(package)
                {
                    let mut paths = Vec::new();
                    cargo_manifests(root, &directory, &mut paths)?;
                    for path in paths {
                        let value = manifest(root, &path)?;
                        if value
                            .get("package")
                            .and_then(|value| value.get("name"))
                            .and_then(toml::Value::as_str)
                            == Some(package)
                        {
                            cargo_requirement(&value, workspace, selected, &path)?;
                        }
                    }
                }
            }
            Builder::Existing(crate::v2::model::Builder::Go { .. }) => {
                let selected = versions
                    .go_version
                    .as_deref()
                    .context("qualified Go metadata requires an exact planning-tools.go-version")?;
                let path = directory.join("go.mod");
                let relative = path
                    .strip_prefix(root)?
                    .to_str()
                    .context("non-UTF8 go.mod path")?
                    .replace('\\', "/");
                let text = fs::read_to_string(crate::config::safe_join(root, &relative)?)?;
                let mut seen = BTreeSet::new();
                for line in text.lines() {
                    let line = line.split_once("//").map_or(line, |(prefix, _)| prefix);
                    let words = line.split_whitespace().collect::<Vec<_>>();
                    if words
                        .first()
                        .is_some_and(|word| matches!(*word, "go" | "toolchain"))
                    {
                        ensure!(
                            words.len() == 2 && seen.insert(words[0]),
                            "invalid or duplicate Go compiler directive"
                        );
                        let minimum = if words[0] == "toolchain" {
                            if words[1] == "default" {
                                continue;
                            }
                            words[1]
                                .strip_prefix("go")
                                .context("Go toolchain directive requires a go-prefixed release")?
                        } else {
                            words[1]
                        };
                        check_minimum(selected, minimum, "Go", &format!("{} directive", words[0]))?;
                    }
                }
            }
            Builder::Cmake(_) => {}
        }
    }
    Ok(())
}

/// Check each selected build compiler as well as the compiler used for metadata.
pub(super) fn validate_locked_project_requirements(
    root: &Path,
    config: &Config,
    lock: &super::environment::Lock,
) -> Result<()> {
    validate_locked_project_requirements_in(root, config, lock, false)
}

pub(super) fn validate_locked_project_requirements_in(
    root: &Path,
    config: &Config,
    lock: &super::environment::Lock,
    local: bool,
) -> Result<()> {
    validate_project_requirements(root, config, &lock.planning_tools)?;
    for product in &config.products {
        if !matches!(product.build.name(), "rust" | "go") {
            continue;
        }
        for target in config
            .targets
            .iter()
            .filter(|target| product.targets.is_empty() || product.targets.contains(target))
        {
            let mut selected = config.clone();
            selected.products = vec![product.clone()];
            validate_project_requirements(
                root,
                &selected,
                super::environment::versions_for_target_in(lock, target, local)?,
            )
            .with_context(|| {
                format!(
                    "validate build compiler requirements for {}@{target}",
                    product.id
                )
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(language: &str) -> Config {
        let build = if language == "rust" {
            r#"{kind = "rust", package = "bird"}"#
        } else {
            r#"{kind = "go", version = "1.2.3", packages = ["."]}"#
        };
        super::super::config::parse(&format!(
            "schema = 5\ntargets = [\"linux-x86_64-gnu\"]\n[[products]]\nid = \"bird\"\nbinaries = [\"bird\"]\nbuild = {build}\n"
        )).unwrap()
    }

    #[test]
    fn project_rust_channel_and_workspace_msrv_are_checked_before_metadata() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        fs::create_dir(root.join("bird")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = ['bird']\n[workspace.package]\nrust-version = '1.96'\n",
        )
        .unwrap();
        fs::write(
            root.join("bird/Cargo.toml"),
            "[package]\nname = 'bird'\nversion = '1.2.3'\nrust-version.workspace = true\n",
        )
        .unwrap();
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = '1.96.0'\n",
        )
        .unwrap();
        let versions = ToolVersions::from_runner(&runner());
        validate_project_requirements(root, &project("rust"), &versions).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = ['bird']\n[workspace.package]\nrust-version = '1.97'\n",
        )
        .unwrap();
        assert!(
            validate_project_requirements(root, &project("rust"), &versions)
                .unwrap_err()
                .to_string()
                .contains("minimum 1.97")
        );
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = ['bird']\n[workspace.package]\nrust-version = '1.96'\n",
        )
        .unwrap();
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = '1.95.0'\n",
        )
        .unwrap();
        assert!(
            validate_project_requirements(root, &project("rust"), &versions)
                .unwrap_err()
                .to_string()
                .contains("conflicts")
        );
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = 'stable'\n",
        )
        .unwrap();
        assert!(validate_project_requirements(root, &project("rust"), &versions).is_err());
    }

    #[test]
    fn source_msrv_and_go_toolchain_requirements_cannot_trigger_tool_installation() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = 'bird'\nversion = '1.2.3'\nrust-version = '1.97'\n",
        )
        .unwrap();
        let versions = ToolVersions::from_runner(&runner());
        assert!(validate_project_requirements(root, &project("rust"), &versions).is_err());
        for text in [
            "module example.invalid/bird\ngo 1.28\n",
            "module example.invalid/bird\ngo 1.27\ntoolchain go1.27.5\n",
            "module example.invalid/bird\ngo 1.27\ntoolchain go1.28rc1\n",
            "module example.invalid/bird\ngo 1.27\ngo 1.26\n",
        ] {
            fs::write(root.join("go.mod"), text).unwrap();
            assert!(
                validate_project_requirements(root, &project("go"), &versions).is_err(),
                "accepted {text}"
            );
        }
        fs::write(
            root.join("go.mod"),
            "module example.invalid/bird\ngo 1.27\ntoolchain go1.27.4 // reviewed\n",
        )
        .unwrap();
        validate_project_requirements(root, &project("go"), &versions).unwrap();
    }

    fn runner() -> ci::model::Runner {
        ci::model::Runner {
            runs_on: vec!["ubuntu-24.04".into()],
            host: "linux-x86_64".into(),
            rust_version: Some("1.96.0".into()),
            rust_host: Some("x86_64-unknown-linux-musl".into()),
            go_version: Some("1.27.4".into()),
            nfpm: None,
            emulators: BTreeMap::new(),
            rootfs: BTreeMap::new(),
        }
    }

    #[test]
    fn exact_rust_metadata_uses_selected_absolute_tools_and_the_current_host() {
        let directory = tempfile::tempdir().unwrap();
        let cargo = directory
            .path()
            .join(if cfg!(windows) { "cargo.exe" } else { "cargo" })
            .to_str()
            .unwrap()
            .to_owned();
        let rustc = directory
            .path()
            .join(if cfg!(windows) { "rustc.exe" } else { "rustc" })
            .to_str()
            .unwrap()
            .to_owned();
        let mut calls = Vec::new();
        let context = rust_context(&runner(), "windows-aarch64", &mut |argv, env| {
            calls.push((argv.to_vec(), env.clone()));
            Ok(match argv[0].as_str() {
                "rustup" if argv.last().unwrap() == "cargo" => cargo.clone(),
                "rustup" => rustc.clone(),
                program if program == cargo => "cargo 1.96.0 (fixture)".into(),
                program if program == rustc => "rustc 1.96.0 (fixture)".into(),
                _ => panic!("unexpected probe: {argv:?}"),
            })
        })
        .unwrap();
        assert_eq!(context.program, cargo);
        assert_eq!(context.environment["RUSTC"], rustc);
        assert_eq!(
            context.environment["RUSTUP_TOOLCHAIN"],
            "1.96.0-aarch64-pc-windows-msvc"
        );
        assert_eq!(
            calls[0].0,
            [
                "rustup",
                "which",
                "--toolchain",
                "1.96.0-aarch64-pc-windows-msvc",
                "cargo"
            ]
        );
        assert_eq!(
            rust_toolchain(&runner(), "linux-x86_64").unwrap(),
            "1.96.0-x86_64-unknown-linux-musl"
        );
    }

    #[test]
    fn exact_go_metadata_disables_switching_and_pins_goroot() {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("go").to_str().unwrap().to_owned();
        let root = directory.path().to_str().unwrap().to_owned();
        let mut calls = Vec::new();
        let context = go_context("1.27.4", program.clone(), &mut |argv, env| {
            calls.push((argv.to_vec(), env.clone()));
            Ok(if argv[1] == "version" {
                "go version go1.27.4 windows/arm64".into()
            } else {
                root.clone()
            })
        })
        .unwrap();
        assert_eq!(context.program, program);
        assert_eq!(context.environment["GOROOT"], root);
        assert_eq!(calls[0].1["GOTOOLCHAIN"], "local");
        assert_eq!(calls[0].1["GOENV"], "off");
        assert_eq!(calls[0].1["GOWORK"], "off");
        assert_eq!(calls[0].1["CGO_ENABLED"], "0");
        assert!(
            go_context("1.27.4", context.program, &mut |_, _| Ok(
                "go version go1.27.5 linux/amd64".into()
            ))
            .is_err()
        );
    }

    #[test]
    fn metadata_requirements_follow_product_languages_and_cmake_needs_no_language_tools() {
        let mut runner = runner();
        runner.rust_version = None;
        runner.go_version = None;
        let cmake = super::super::config::parse(
            r#"schema = 5
targets = ["linux-x86_64-gnu"]
[[products]]
id = "tool"
binaries = ["tool"]
build = {kind = "cmake", version = "1.2.3", binary-targets = [{binary = "tool", target = "tool"}]}
"#,
        )
        .unwrap();
        assert_eq!(
            required_languages(&cmake, &runner).unwrap(),
            BTreeSet::from(["cmake"])
        );
        let mut rust = cmake.clone();
        rust.products[0].build =
            super::super::model::Builder::Existing(crate::v2::model::Builder::Rust {
                package: "tool".into(),
                manifest: "Cargo.toml".into(),
                features: Vec::new(),
                default_features: true,
            });
        assert!(
            required_languages(&rust, &runner)
                .unwrap_err()
                .to_string()
                .contains("coordinator.rust-version")
        );
        let mut go = cmake;
        go.products[0].build =
            super::super::model::Builder::Existing(crate::v2::model::Builder::Go {
                version: "1.2.3".into(),
                packages: vec![".".into()],
                ldflags: Vec::new(),
            });
        assert!(
            required_languages(&go, &runner)
                .unwrap_err()
                .to_string()
                .contains("coordinator.go-version")
        );
        runner.go_version = Some("1.27.4".into());
        assert!(required_languages(&go, &runner).is_ok());
    }

    #[test]
    fn configured_version_checks_do_not_accept_a_different_release_or_a_prerelease() {
        assert!(validate_requested_version("cargo", "cargo 1.95.0 (fixture)", "1.95.0").is_ok());
        for output in [
            "cargo 1.96.0 (fixture)",
            "cargo 1.95.0-nightly (fixture)",
            "rustc 1.95.0 (fixture)",
        ] {
            assert!(validate_requested_version("cargo", output, "1.95.0").is_err());
        }
        for output in [
            "go version go1.27.40 linux/amd64",
            "go version go1.27.4rc1 linux/amd64",
        ] {
            assert!(validate_requested_version("go", output, "1.27.4").is_err());
        }
    }
}
