//! Source-bound build inputs, independent of CI installation and delivery policy.
use super::model::Config;
use crate::{
    ci,
    compatibility::{self, Architecture, Environment, Profile, ToolInput},
    model::SourceIdentity,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA: u32 = 1;
pub const DEFAULT_PATH: &str = "release-env.lock";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ToolVersions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub go_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rust_host: Option<String>,
}
static EMPTY_TOOL_VERSIONS: ToolVersions = ToolVersions {
    rust_version: None,
    go_version: None,
    rust_host: None,
};
impl ToolVersions {
    pub fn from_runner(runner: &ci::model::Runner) -> Self {
        Self {
            rust_version: runner.rust_version.clone(),
            go_version: runner.go_version.clone(),
            rust_host: runner.rust_host.clone(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        for version in [&self.rust_version, &self.go_version].into_iter().flatten() {
            exact_version(version)?;
        }
        if let Some(host) = &self.rust_host {
            ensure!(
                self.rust_version.is_some(),
                "rust-host requires rust-version"
            );
            ensure!(
                ["x86_64", "aarch64"].into_iter().any(|arch| [
                    "unknown-linux-gnu",
                    "unknown-linux-musl",
                    "apple-darwin",
                    "pc-windows-msvc"
                ]
                .into_iter()
                .any(|suffix| host == &format!("{arch}-{suffix}"))),
                "rust-host must be a supported exact native compiler triple"
            );
        }
        Ok(())
    }
    pub fn version(&self, language: &str) -> Option<&str> {
        match language {
            "rust" | "cargo" | "rustc" => self.rust_version.as_deref(),
            "go" => self.go_version.as_deref(),
            _ => None,
        }
    }
}

pub fn exact_version(version: &str) -> Result<semver::Version> {
    let parsed = semver::Version::parse(version)
        .context("compiler version must be an exact major.minor.patch release")?;
    ensure!(
        parsed.pre.is_empty() && parsed.build.is_empty() && parsed.to_string() == version,
        "compiler version must be an exact major.minor.patch release"
    );
    Ok(parsed)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Lock {
    pub schema: u32,
    #[serde(default)]
    pub planning_tools: ToolVersions,
    pub profiles: BTreeMap<String, Profile>,
    pub targets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub local_targets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub build_tools: BTreeMap<String, ToolVersions>,
}

pub fn parse(text: &str) -> Result<Lock> {
    ensure!(
        text.len() <= 8 * 1024 * 1024,
        "environment lock is too large"
    );
    let lock = toml::from_str(text).context("parse release environment lock")?;
    validate(&lock)?;
    Ok(lock)
}

pub fn serialize(lock: &Lock) -> Result<String> {
    validate(lock)?;
    toml::to_string_pretty(lock).context("serialize release environment lock")
}

pub fn profile_for_target<'a>(lock: &'a Lock, target: &str) -> Result<&'a Profile> {
    profile_for_target_in(lock, target, false)
}

pub fn profile_name_for_target_in<'a>(
    lock: &'a Lock,
    target: &str,
    local: bool,
) -> Result<&'a str> {
    let name = if local {
        lock.local_targets.get(target)
    } else {
        None
    }
    .or_else(|| lock.targets.get(target))
    .with_context(|| format!("environment lock has no profile selection for target {target}"))?;
    Ok(name)
}

pub fn profile_for_target_in<'a>(lock: &'a Lock, target: &str, local: bool) -> Result<&'a Profile> {
    let name = profile_name_for_target_in(lock, target, local)?;
    lock.profiles
        .get(name)
        .with_context(|| format!("environment lock selects missing profile {name}"))
}

pub fn versions_for_target<'a>(lock: &'a Lock, target: &str) -> Result<&'a ToolVersions> {
    versions_for_target_in(lock, target, false)
}

pub fn versions_for_target_in<'a>(
    lock: &'a Lock,
    target: &str,
    local: bool,
) -> Result<&'a ToolVersions> {
    let name = profile_name_for_target_in(lock, target, local)?;
    Ok(lock.build_tools.get(name).unwrap_or(&EMPTY_TOOL_VERSIONS))
}

/// Check only the frozen inputs. Offline verification must not read a later catalog.
pub fn validate(lock: &Lock) -> Result<()> {
    ensure!(lock.schema == SCHEMA, "unsupported environment lock schema");
    ensure!(
        !lock.profiles.is_empty() && lock.profiles.len() <= 128,
        "environment lock requires a bounded nonempty profile map"
    );
    ensure!(
        !lock.targets.is_empty() && lock.targets.len() <= 128,
        "environment lock requires bounded explicit target selections"
    );
    ensure!(
        lock.local_targets.len() <= 128,
        "environment lock has too many local target overrides"
    );
    ensure!(
        lock.local_targets
            .keys()
            .all(|target| lock.targets.contains_key(target)),
        "local target overrides must refer to a declared base target"
    );
    lock.planning_tools.validate()?;
    for (name, profile) in &lock.profiles {
        crate::config::identifier(name)?;
        profile.validate()?;
        let tools = match &profile.environment {
            Environment::NativeSdk { tools, .. } | Environment::LinuxContainer { tools, .. } => {
                tools
            }
        };
        ensure!(
            tools.len() <= 64,
            "environment lock has too many tool inputs"
        );
        let mut names = std::collections::BTreeSet::new();
        let mut filenames = BTreeMap::new();
        for input in tools {
            ensure!(
                names.insert(input_name(input)),
                "duplicate environment tool input {}",
                input_name(input)
            );
            if let ToolInput::Archive {
                filename, sha256, ..
            }
            | ToolInput::Raw {
                filename, sha256, ..
            } = input
                && let Some(previous) = filenames.insert(filename, sha256)
            {
                ensure!(
                    previous == sha256,
                    "conflicting tool archive filename {filename}"
                );
            }
        }
    }
    for (target, name) in lock.targets.iter().chain(&lock.local_targets) {
        let descriptor = crate::catalog::resolve(target)?;
        let profile = lock
            .profiles
            .get(name)
            .with_context(|| format!("environment lock selects missing profile {name}"))?;
        ensure!(
            profile.os == descriptor.os && profile.arch == Architecture::parse(&descriptor.arch)?,
            "environment lock profile {name} differs from target {target}"
        );
    }
    for (name, versions) in &lock.build_tools {
        versions.validate()?;
        let profile = lock.profiles.get(name).with_context(|| {
            format!("build-tools references missing environment profile {name}")
        })?;
        if let Some(host) = &versions.rust_host {
            let suffix = match profile.os.as_str() {
                "linux" => "unknown-linux-gnu",
                "macos" => "apple-darwin",
                "windows" => "pc-windows-msvc",
                _ => unreachable!(),
            };
            ensure!(
                host == &format!("{}-{suffix}", profile.arch.name()),
                "build compiler host differs from the selected native environment"
            );
        }
        if let Environment::LinuxContainer { tools, .. } = &profile.environment {
            for language in ["rust", "go"] {
                if let Some(version) = versions.version(language) {
                    compatibility::validate_language_tools(tools, language, version)?;
                }
            }
        }
    }
    Ok(())
}

pub fn validate_for_config(lock: &Lock, config: &Config) -> Result<()> {
    validate_for_config_in(lock, config, false)
}

pub fn validate_for_config_in(lock: &Lock, config: &Config, local: bool) -> Result<()> {
    validate(lock)?;
    for product in &config.products {
        let language = product.build.name();
        if matches!(language, "rust" | "go") {
            ensure!(
                lock.planning_tools.version(language).is_some(),
                "environment lock planning-tools lacks an exact {language} version"
            );
        }
        for target in config
            .targets
            .iter()
            .filter(|target| product.targets.is_empty() || product.targets.contains(target))
        {
            let profile = profile_for_target_in(lock, target, local)?;
            if language != "go" {
                validate_linux_support(profile)?;
            }
            if matches!(language, "rust" | "go") {
                let versions = versions_for_target_in(lock, target, local)?;
                let version = versions.version(language).with_context(||
                    format!("environment lock build-tools lacks an exact {language} version for {}@{target}", product.id))?;
                if let Environment::LinuxContainer { tools, .. } = &profile.environment {
                    compatibility::validate_language_tools(tools, language, version)?;
                } else if let Environment::NativeSdk { sdk, .. } = &profile.environment {
                    let descriptor = super::plan::descriptor(target, &product.build)?;
                    super::toolchain::native_selection(sdk, language, &descriptor.compiler_target)?;
                }
            }
        }
    }
    Ok(())
}

/// Freeze the existing build217 support closure when creating or importing a lock.
/// Verification uses the saved inputs, rather than selecting these pins again.
pub fn freeze_linux_support(profile: &mut Profile) -> Result<()> {
    let Environment::LinuxContainer { image, tools } = &mut profile.environment else {
        return Ok(());
    };
    let mut support = vec![ToolInput::ImageContained {
        name: "sdk-python".into(),
        path: "/opt/python/cp311-cp311/bin/python3".into(),
        manifest_digest: image.manifest_digest.clone(),
    }];
    support.extend(compatibility::perl::inputs(profile.arch)?);
    for input in support {
        let name = input_name(&input);
        if let Some(existing) = tools.iter().find(|existing| input_name(existing) == name) {
            ensure!(
                existing == &input,
                "review conflicting Linux build support input {name} before importing the environment lock"
            );
        } else {
            tools.push(input);
        }
    }
    Ok(())
}

fn input_name(input: &ToolInput) -> &str {
    match input {
        ToolInput::Archive { name, .. }
        | ToolInput::Raw { name, .. }
        | ToolInput::ImageContained { name, .. } => name,
    }
}

fn validate_linux_support(profile: &Profile) -> Result<()> {
    let Environment::LinuxContainer { image, tools } = &profile.environment else {
        return Ok(());
    };
    let missing = || {
        anyhow::anyhow!(
            "environment lock profile {} lacks the frozen Linux build support closure; import the reviewed environment again or add its pinned sdk-python and Perl inputs",
            profile.id
        )
    };
    let python = tools
        .iter()
        .filter(|input| input_name(input) == "sdk-python")
        .collect::<Vec<_>>();
    ensure!(
        python.len() == 1
            && matches!(python[0], ToolInput::ImageContained { path, manifest_digest, .. }
        if path == "/opt/python/cp311-cp311/bin/python3" && manifest_digest == &image.manifest_digest),
        "{}",
        missing()
    );
    // These names are the bootstrap interface, independent of archive versions or catalog hashes.
    const REQUIRED: &[&str] = &[
        "perl-rpm-perl-IPC-Cmd",
        "perl-rpm-perl-ExtUtils-MakeMaker",
        "perl-rpm-perl-Locale-Maketext-Simple",
        "perl-rpm-perl-Module-Load-Conditional",
        "perl-rpm-perl-Params-Check",
        "perl-rpm-perl-ExtUtils-Install",
        "perl-rpm-perl-ExtUtils-Manifest",
        "perl-rpm-perl-Locale-Maketext",
        "perl-rpm-perl-Module-CoreList",
        "perl-rpm-perl-Module-Load",
        "perl-rpm-perl-Module-Metadata",
        "perl-rpm-perl-version",
        "perl-rpm-perl-devel",
        "perl-rpm-gdbm-devel",
        "perl-rpm-libdb-devel",
        "perl-rpm-perl-ExtUtils-ParseXS",
        "perl-rpm-systemtap-sdt-devel",
        "perl-rpm-pyparsing",
        "perl-rpm-perl-Time-Piece",
        "perl-key-f4a80eb5",
        "perl-metadata-os-repomd",
        "perl-metadata-os-primary",
        "perl-metadata-updates-repomd",
        "perl-metadata-updates-primary",
    ];
    for name in REQUIRED
        .iter()
        .copied()
        .chain((profile.arch == Architecture::Aarch64).then_some("perl-key-305d49d6"))
    {
        let inputs = tools
            .iter()
            .filter(|input| input_name(input) == name)
            .collect::<Vec<_>>();
        ensure!(
            inputs.len() == 1 && matches!(inputs[0], ToolInput::Raw { .. }),
            "{}; missing or ambiguous {name}",
            missing()
        );
    }
    Ok(())
}

pub fn validate_source_binding(text: &str, path: &str, source: &SourceIdentity) -> Result<()> {
    crate::config::relative(path)?;
    ensure!(
        source.files.get(path) == Some(&crate::source::digest(text.as_bytes())),
        "environment lock is not bound to source files: {path}"
    );
    Ok(())
}

fn compare_versions(
    authoritative: &ToolVersions,
    duplicate: &ToolVersions,
    context: &str,
) -> Result<()> {
    for (name, expected, supplied) in [
        (
            "rust-version",
            &authoritative.rust_version,
            &duplicate.rust_version,
        ),
        (
            "go-version",
            &authoritative.go_version,
            &duplicate.go_version,
        ),
        ("rust-host", &authoritative.rust_host, &duplicate.rust_host),
    ] {
        if let Some(supplied) = supplied {
            ensure!(
                expected.as_ref() == Some(supplied),
                "conflicting {context} {name}: environment lock selects {}, release-ci.toml selects {supplied}",
                expected.as_deref().unwrap_or("<unset>")
            );
        }
    }
    Ok(())
}

/// Legacy CI fields may repeat a lock selection, but cannot override it.
pub fn reject_ci_conflicts(lock: &Lock, ci: &ci::model::Config) -> Result<()> {
    compare_versions(
        &lock.planning_tools,
        &ToolVersions::from_runner(&ci.coordinator),
        "coordinator",
    )?;
    for target in lock.targets.keys() {
        let profile = profile_for_target(lock, target)?;
        let host = format!("{}-{}", profile.os, profile.arch.name());
        for (key, duplicate) in ci.environments.iter().filter(|(key, _)| {
            *key == target
                || **key == host
                || target_host(key).is_ok_and(|selected| selected == host)
        }) {
            ensure!(
                duplicate == profile,
                "conflicting build environment for {target}: release-ci.toml environment {key} differs from environment lock"
            );
        }
        for worker in ci.workers.values().filter(|worker| {
            worker.targets.iter().any(|value| {
                value == target || target_host(value).is_ok_and(|selected| selected == host)
            })
        }) {
            compare_versions(
                versions_for_target(lock, target)?,
                &ToolVersions::from_runner(&worker.runner),
                target,
            )?;
        }
    }
    Ok(())
}

fn target_host(target: &str) -> Result<String> {
    let descriptor = crate::catalog::resolve(target)?;
    Ok(format!("{}-{}", descriptor.os, descriptor.arch))
}

/// Explicit migration helper. It copies reviewed inputs and never inspects a global SDK.
pub fn import_ci(ci: &ci::model::Config) -> Result<Lock> {
    ensure!(
        ci.execution_protocol == 6,
        "environment import requires qualified CI execution protocol 6"
    );
    let mut lock = Lock {
        schema: SCHEMA,
        planning_tools: ToolVersions::from_runner(&ci.coordinator),
        profiles: BTreeMap::new(),
        targets: BTreeMap::new(),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::new(),
    };
    for worker in ci.workers.values() {
        for target in &worker.targets {
            let descriptor = crate::catalog::resolve(target)?;
            let arch = Architecture::parse(&descriptor.arch)?;
            let host = format!("{}-{}", descriptor.os, arch.name());
            let mut profile = match ci
                .environments
                .get(target)
                .or_else(|| ci.environments.get(&host))
            {
                Some(profile) => profile.clone(),
                None if descriptor.os == "linux" => Profile::linux_glibc217(arch)?,
                None => {
                    anyhow::bail!("CI import requires a reviewed native SDK profile for {target}")
                }
            };
            let versions = ToolVersions::from_runner(&worker.runner);
            freeze_linux_support(&mut profile)?;
            if let Environment::LinuxContainer { tools, .. } = &mut profile.environment {
                for language in ["rust", "go"] {
                    if let Some(version) = versions.version(language) {
                        for input in
                            compatibility::language_tools_version("linux", language, arch, version)?
                        {
                            let name = |input: &ToolInput| match input {
                                ToolInput::Archive { name, .. }
                                | ToolInput::Raw { name, .. }
                                | ToolInput::ImageContained { name, .. } => name.clone(),
                            };
                            if let Some(existing) =
                                tools.iter().find(|existing| name(existing) == name(&input))
                            {
                                ensure!(
                                    existing == &input,
                                    "CI import has conflicting {} archive pins",
                                    name(&input)
                                );
                            } else {
                                tools.push(input);
                            }
                        }
                    }
                }
            }
            if let Some(existing) = lock.profiles.insert(target.clone(), profile.clone()) {
                ensure!(
                    existing == profile && lock.build_tools.get(target) == Some(&versions),
                    "CI workers disagree on the environment for {target}"
                );
            }
            lock.targets.insert(target.clone(), target.clone());
            lock.build_tools.insert(target.clone(), versions);
        }
    }
    validate(&lock)?;
    Ok(lock)
}
