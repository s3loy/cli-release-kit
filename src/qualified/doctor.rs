//! Read-only planning diagnostics. Runtime and SDK byte verification belong to execution.
use super::{
    config, environment,
    model::{Builder, Config},
    planning_tools,
};
use crate::{
    compatibility::{self, Environment, Profile, ToolInput},
    process, source, v2,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

pub fn preflight_requirements(
    root: &Path,
    config: &Config,
    lock: &environment::Lock,
) -> Result<()> {
    environment::validate_for_config(lock, config)?;
    planning_tools::validate_locked_project_requirements(root, config, lock)
}

pub fn preflight_requirements_in(
    root: &Path,
    config: &Config,
    lock: &environment::Lock,
    local: bool,
) -> Result<()> {
    environment::validate_for_config_in(lock, config, local)?;
    planning_tools::validate_locked_project_requirements_in(root, config, lock, local)
}

fn check(status: &str, required_for_plan: bool, detail: impl Into<String>) -> Value {
    json!({"status":status,"required_for_plan":required_for_plan,"detail":detail.into()})
}

fn gitlinks(root: &Path, policy: source::SourcePolicy) -> Result<Value> {
    let mut entries = Vec::new();
    let mut pending = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((directory, prefix, depth)) = pending.pop() {
        ensure!(
            depth <= 16 && entries.len() <= 256,
            "submodule inspection exceeds source closure limits"
        );
        for entry in source::git(&directory, &["ls-files", "--stage", "-z"])?
            .split('\0')
            .filter(|entry| !entry.is_empty())
        {
            let (metadata, path) = entry.split_once('\t').context("invalid Git index entry")?;
            let words = metadata.split_whitespace().collect::<Vec<_>>();
            if words.first() != Some(&"160000") {
                continue;
            }
            let full = if prefix.is_empty() {
                path.to_owned()
            } else {
                format!("{prefix}/{path}")
            };
            let checkout = crate::config::safe_join(root, &full)?;
            let initialized = checkout.is_dir() && source::root(&checkout).is_ok();
            let head = if initialized {
                source::git(&checkout, &["rev-parse", "HEAD"])
                    .ok()
                    .map(|head| head.trim().to_owned())
            } else {
                None
            };
            let expected = words.get(1).copied().unwrap_or("");
            let status = if policy == source::SourcePolicy::Reject
                || !initialized
                || head.as_deref() != Some(expected)
            {
                "blocked"
            } else {
                "ok"
            };
            let detail = if policy == source::SourcePolicy::Reject {
                "Submodules require explicit source.submodules = 'pinned-recursive'."
            } else if !initialized {
                "The committed submodule must be initialized locally before planning; doctor does not fetch it."
            } else if head.as_deref() != Some(expected) {
                "The local submodule HEAD differs from the committed gitlink."
            } else {
                "The local checkout matches the committed gitlink; the source snapshot checks its tracked closure."
            };
            entries.push(json!({"path":full,"commit":expected,"head":head,"initialized":initialized,"status":status,"detail":detail}));
            if initialized && policy == source::SourcePolicy::PinnedRecursive {
                pending.push((checkout, full, depth + 1));
            }
        }
    }
    let blocked = entries.iter().any(|entry| entry["status"] == "blocked");
    Ok(
        json!({"status":if blocked {"blocked"} else {"ok"},"required_for_plan":true,"policy":policy,"entries":entries}),
    )
}

fn sdk_presence(profile: &Profile) -> Value {
    let Environment::NativeSdk { sdk, .. } = &profile.environment else {
        return check(
            "not-checked",
            false,
            "Container availability and execution are checked during preparation.",
        );
    };
    if profile.os != std::env::consts::OS || profile.arch.name() != std::env::consts::ARCH {
        return check(
            "not-checked",
            false,
            "SDK paths belong to another native worker; local doctor does not inspect that worker.",
        );
    }
    let missing = sdk
        .roots
        .keys()
        .filter(|path| !fs::metadata(path).is_ok_and(|entry| entry.is_file() || entry.is_dir()))
        .chain(
            sdk.tool_sha256
                .keys()
                .filter(|path| !Path::new(path).is_file()),
        )
        .cloned()
        .collect::<Vec<_>>();
    json!({"status":if missing.is_empty() {"not-checked"} else {"needs-prepare"},
        "required_for_plan":false,"missing_paths":missing,"sdk_bytes_verified":false,
        "detail":"Only path presence was inspected. Preparation must verify SDK root trees and tool bytes on the native worker."})
}

fn archive_presence(profile: &Profile) -> Value {
    let tools = match &profile.environment {
        Environment::LinuxContainer { tools, .. } | Environment::NativeSdk { tools, .. } => tools,
    };
    let cache = compatibility::default_tool_cache_directory();
    let entries = tools
        .iter()
        .filter_map(|input| match input {
            ToolInput::Archive {
                name,
                version,
                sha256,
                ..
            }
            | ToolInput::Raw {
                name,
                version,
                sha256,
                ..
            } => {
                let path = cache
                    .as_ref()
                    .ok()
                    .map(|root| root.join("archives").join(sha256));
                let present = path.as_ref().is_some_and(|path| {
                    fs::symlink_metadata(path).is_ok_and(|metadata| {
                        metadata.is_file() && !metadata.file_type().is_symlink()
                    })
                });
                Some(
                    json!({"name":name,"version":version,"sha256":sha256,"cached":present,
                "status":if present {"not-checked"} else {"needs-prepare"},"bytes_verified":false}),
                )
            }
            ToolInput::ImageContained { .. } => None,
        })
        .collect::<Vec<_>>();
    json!({"status":if entries.iter().any(|entry| entry["status"] == "needs-prepare") {"needs-prepare"} else {"not-checked"},
        "required_for_plan":false,"cache_directory":cache.ok(),"entries":entries,
        "detail":"Cached file presence is advisory. Preparation verifies archive hashes, downloads missing inputs and extracts into an attempt directory."})
}

fn legacy_probes(root: &Path, config: &Config) -> BTreeMap<String, Value> {
    let products = config
        .products
        .iter()
        .filter(|product| matches!(product.build, Builder::Existing(_)))
        .map(|product| product.legacy())
        .collect::<Vec<_>>();
    let mut probes = BTreeMap::new();
    for (name, mut spec) in v2::builder::probes(&products) {
        // Rustup and Go must not install a project-selected compiler while doctor probes it.
        spec.env.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        spec.env.insert("GOTOOLCHAIN".into(), "local".into());
        let result = (|| {
            let directory = if spec.cwd == "." {
                root.to_path_buf()
            } else {
                crate::config::safe_join(root, &spec.cwd)?
            };
            process::capture_spec(&directory, &spec.argv, &spec.env, 30)
        })();
        probes.insert(name, match result {
            Ok(output) => json!({"available":true,"status":"ok","output":output,"source":"ambient","exact_version_verified":false}),
            Err(error) => json!({"available":false,"status":"needs-prepare","error":format!("{error:#}"),"source":"ambient"}),
        });
    }
    if config
        .products
        .iter()
        .any(|product| matches!(product.build, Builder::Cmake(_)))
    {
        probes.insert("cmake".into(), match process::capture(root, &["cmake".into(), "--version".into()], 30) {
            Ok(output) => json!({"available":true,"status":"ok","output":output,"source":"ambient","exact_version_verified":false}),
            Err(error) => json!({"available":false,"status":"needs-prepare","error":format!("{error:#}"),
                "source":"pinned-archive","detail":"The controlled CMake archive is prepared during execution; local PATH is not required for planning."}),
        });
    }
    probes
}

pub fn inspect(root: &Path) -> Result<Value> {
    let config = match config::load(root) {
        Ok(config) => config,
        Err(error) => {
            return Ok(
                json!({"schema":5,"execution_protocols":[6],"targets":[],"compatibility":{},
            "toolchain":{},"environments":{},"checks":{"configuration":check("blocked",true,format!("{error:#}"))},
            "ready_to_plan":false,"runtime_verified":false,"publication_ready":false}),
            );
        }
    };
    let mut checks = BTreeMap::new();
    checks.insert(
        "configuration".to_owned(),
        check("ok", true, "release.toml is valid."),
    );
    checks.insert(
        "submodules".into(),
        match gitlinks(root, config.source.submodules) {
            Ok(value) => value,
            Err(error) => check("blocked", true, format!("{error:#}")),
        },
    );
    let identity = source::snapshot_with_policy(root, &config.source.submodules);
    checks.insert(
        "source".into(),
        match &identity {
            Ok(identity) => json!({"status":"ok","required_for_plan":true,"commit":identity.commit,
            "tracked_files":identity.files.len(),"submodules":identity.submodules.len()}),
            Err(error) => check("blocked", true, format!("{error:#}")),
        },
    );
    let ci_path = crate::config::safe_join(root, "release-ci.toml")?;
    let ci = if ci_path.is_file() {
        Some(
            fs::read_to_string(ci_path)
                .context("read legacy CI context")
                .and_then(|text| {
                    toml::from_str::<crate::ci::model::Config>(&text)
                        .context("parse legacy CI context")
                }),
        )
    } else {
        None
    };
    if let Some(Err(error)) = &ci {
        checks.insert(
            "legacy_ci".into(),
            check("blocked", true, format!("{error:#}")),
        );
    }
    let mut probes = BTreeMap::new();
    let mut environments = BTreeMap::new();
    let lock = config.environment_lock.as_deref().map(|path| {
        let text = fs::read_to_string(crate::config::safe_join(root, path)?)
            .with_context(|| format!("read environment lock {path}"))?;
        let lock = environment::parse(&text)?;
        environment::validate_for_config_in(&lock, &config, true)?;
        if let Ok(identity) = &identity {
            environment::validate_source_binding(&text, path, identity)?;
        }
        if let Some(Ok(ci)) = &ci {
            environment::reject_ci_conflicts(&lock, ci)?;
        }
        Ok::<_, anyhow::Error>(lock)
    });
    if let Some(result) = &lock {
        match result {
            Ok(lock) => {
                checks.insert(
                    "environment_lock".into(),
                    check("ok", true, "The independent environment lock is valid."),
                );
                let requirements = preflight_requirements_in(root, &config, lock, true);
                checks.insert(
                    "project_requirements".into(),
                    match &requirements {
                        Ok(()) => check(
                            "ok",
                            true,
                            "Planning and target compiler versions satisfy project declarations.",
                        ),
                        Err(error) => check("blocked", true, format!("{error:#}")),
                    },
                );
                if requirements.is_ok() {
                    match planning_tools::prepare_locked_with_timeout(
                        root,
                        &config,
                        &lock.planning_tools,
                        30,
                    ) {
                        Ok(tools) => {
                            for (language, context) in tools {
                                probes.insert(
                                    language,
                                    json!({"available":true,"status":"ok","program":context.program,
                                    "source":"environment-lock","exact_version_verified":true}),
                                );
                            }
                            checks.insert(
                                "planning_tools".into(),
                                check(
                                    "ok",
                                    true,
                                    "Exact installed metadata compilers are available.",
                                ),
                            );
                        }
                        Err(error) => {
                            checks.insert(
                                "planning_tools".into(),
                                check("blocked", true, format!("{error:#}")),
                            );
                        }
                    }
                } else {
                    checks.insert(
                        "planning_tools".into(),
                        check(
                            "not-checked",
                            true,
                            "Project compiler requirements must be corrected before tool probes.",
                        ),
                    );
                }
                for (name, profile) in lock.profiles.iter().filter(|(name, _)| {
                    config.targets.iter().any(|target| {
                        environment::profile_name_for_target_in(lock, target, true)
                            .is_ok_and(|selected| selected == name.as_str())
                    })
                }) {
                    checks.insert(format!("sdk:{name}"), sdk_presence(profile));
                    checks.insert(format!("archives:{name}"), archive_presence(profile));
                }
            }
            Err(error) => {
                checks.insert(
                    "environment_lock".into(),
                    check("blocked", true, format!("{error:#}")),
                );
            }
        }
    } else {
        probes = legacy_probes(root, &config);
        checks.insert(
            "environment_lock".into(),
            check(
                "not-checked",
                false,
                "Legacy environment selection is active; no independent lock is configured.",
            ),
        );
        for (name, probe) in &probes {
            if probe["available"] == false && name != "cmake" {
                checks.insert(
                    format!("planning_tool:{name}"),
                    check(
                        "needs-prepare",
                        true,
                        "The metadata compiler is unavailable on PATH.",
                    ),
                );
            }
        }
        if let Some(Ok(ci)) = &ci {
            match planning_tools::prepare(root, &config, ci) {
                Ok(_) => {
                    checks.insert("planning_tools".into(), check("ok", true,
                        "Legacy CI-selected metadata compilers are installed at their exact configured versions."));
                }
                Err(error) => {
                    checks.insert(
                        "planning_tools".into(),
                        check("blocked", true, format!("{error:#}")),
                    );
                }
            }
        }
    }
    if config
        .products
        .iter()
        .any(|product| matches!(product.build, Builder::Cmake(_)))
        && config.environment_lock.is_some()
    {
        probes.insert("cmake".into(), json!({"available":false,"status":"needs-prepare","source":"pinned-archive",
            "required_for_plan":false,"detail":"Execution uses the frozen CMake archive; local PATH is not used to select it."}));
    }
    for product in &config.products {
        for target in config
            .targets
            .iter()
            .filter(|target| product.targets.is_empty() || product.targets.contains(target))
        {
            let selected = (|| {
                if let Some(result) = &lock {
                    return result
                        .as_ref()
                        .map_err(|error| anyhow::anyhow!("{error:#}"))
                        .and_then(|lock| {
                            environment::profile_for_target_in(lock, target, true).cloned()
                        });
                }
                let descriptor = super::plan::descriptor(target, &product.build)?;
                let host = format!("{}-{}", descriptor.os, descriptor.arch);
                if let Some(Ok(ci)) = &ci
                    && let Some(profile) = ci
                        .environments
                        .get(target)
                        .or_else(|| ci.environments.get(&host))
                {
                    profile.validate()?;
                    return Ok(profile.clone());
                }
                ensure!(
                    descriptor.os == "linux",
                    "native SDK is not pinned for {target}; import or configure a reviewed environment lock"
                );
                Profile::linux_glibc217(compatibility::Architecture::parse(&descriptor.arch)?)
            })();
            match selected {
                Ok(profile) => {
                    environments.insert(
                        format!("{}@{target}", product.id),
                        json!({"configured":true,"profile":profile,
                        "qualified":false,"runtime_verified":false,"status":"not-checked"}),
                    );
                }
                Err(error) => {
                    environments.insert(format!("{}@{target}", product.id), json!({"configured":false,"qualified":false,
                        "runtime_verified":false,"status":"blocked","blocker":format!("{error:#}")}));
                    checks.insert(
                        format!("environment:{}@{target}", product.id),
                        check("blocked", true, format!("{error:#}")),
                    );
                }
            }
        }
    }
    let ready = checks
        .values()
        .all(|value| value["required_for_plan"] != true || value["status"] == "ok");
    Ok(
        json!({"schema":5,"execution_protocols":[6],"targets":config.targets,"compatibility":config.compatibility,
        "toolchain":probes,"environments":environments,"checks":checks,"ready_to_plan":ready,
        "runtime_verified":false,"publication_ready":false}),
    )
}
