use super::EnvironmentCommand;
use anyhow::{Context, Result, ensure};
use relship::{compatibility, qualified, settings::Snapshot, source};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

pub(super) fn configured(root: &Path) -> Result<(String, qualified::environment::Lock)> {
    let config = qualified::config::load(root)?;
    let path = config
        .environment_lock
        .context("select an environment-lock in release.toml first")?;
    let lock = qualified::environment::parse(&fs::read_to_string(relship::config::safe_join(
        root, &path,
    )?)?)?;
    Ok((path, lock))
}

pub(super) fn save_import(
    root: &Path,
    output: &str,
    lock: &qualified::environment::Lock,
    apply: bool,
) -> Result<()> {
    let config = qualified::config::load(root)?;
    qualified::environment::validate_for_config_in(lock, &config, true)?;
    let text = qualified::environment::serialize(lock)?;
    let path = relship::config::safe_join(root, output)?;
    ensure!(
        output != "release.toml" && output != "release-ci.toml",
        "environment lock must use its own path"
    );
    let product = Snapshot::load(root)?;
    let old_lock = if path.exists() {
        let snapshot = Snapshot::load_file(root, output)?;
        qualified::environment::parse(snapshot.text())
            .context("refusing to replace an existing file that is not an environment lock")?;
        Some(snapshot)
    } else {
        None
    };
    let mut document = product.text().parse::<toml_edit::DocumentMut>()?;
    document["environment-lock"] = toml_edit::value(output);
    let proposed = document.to_string();
    let mut expected = config;
    expected.environment_lock = Some(output.into());
    ensure!(
        qualified::config::parse(&proposed)? == expected,
        "environment selection differs from reviewed proposal"
    );
    if !apply {
        println!(
            "--- current {}\n{}",
            output,
            old_lock
                .as_ref()
                .map(Snapshot::text)
                .unwrap_or("(new file)")
        );
        println!("+++ proposed {output}\n{text}");
        println!("+++ proposed release.toml\n{proposed}");
        println!("Preview only; use --apply after reviewing these inputs.");
        return Ok(());
    }
    if let Some(previous) = &old_lock {
        previous.save(&text, |candidate| {
            qualified::environment::parse(candidate)?;
            Ok(())
        })?;
    } else {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    let saved = product.save(&proposed, |candidate| {
        ensure!(
            qualified::config::parse(candidate)? == expected,
            "product configuration changed during environment import"
        );
        Ok(())
    });
    if let Err(error) = saved {
        // Roll back only bytes written by this operation, preserving concurrent edits.
        if fs::read_to_string(&path).is_ok_and(|current| current == text) {
            if let Some(previous) = old_lock {
                Snapshot::load_file(root, output)?.save(previous.text(), |candidate| {
                    qualified::environment::parse(candidate)?;
                    Ok(())
                })?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        return Err(
            error.context("could not save environment selection; inspect both settings files")
        );
    }
    println!("Saved {output} and its product reference. Review source changes before planning.");
    Ok(())
}

pub(super) fn run(root: &Path, command: EnvironmentCommand) -> Result<()> {
    match command {
        EnvironmentCommand::Inspect => {
            let (path, lock) = configured(root)?;
            println!(
                "Environment lock: {path}\n{}",
                qualified::environment::serialize(&lock)?
            );
        }
        EnvironmentCommand::Import {
            from_ci,
            profile,
            sdk,
            cmake_only,
            rust_version,
            go_version,
            output,
            apply,
        } => {
            let config = qualified::config::load(root)?;
            ensure!(
                !cmake_only || (from_ci.is_none() && profile.is_none() && sdk.is_none()),
                "--cmake-only cannot be combined with --from-ci, --profile, or --sdk"
            );
            let ci_path = root.join("release-ci.toml");
            let ci_snapshot = from_ci
                .as_ref()
                .filter(|path| root.join(path) == ci_path)
                .map(|_| Snapshot::load_file(root, "release-ci.toml"))
                .transpose()?;
            let mut lock = if cmake_only {
                ensure!(
                    config.products.iter().all(|product| product.build.name() == "cmake"),
                    "--cmake-only requires a configuration containing only CMake products"
                );
                ensure!(
                    config.targets.len() == 1,
                    "--cmake-only currently supports exactly one configured target"
                );
                let target = &config.targets[0];
                let descriptor =
                    qualified::plan::descriptor(target, &config.products[0].build)?;
                ensure!(
                    descriptor.os == "linux",
                    "--cmake-only uses curated Linux profiles; import a reviewed SDK profile for {}",
                    target
                );
                let mut profile = compatibility::Profile::linux_glibc217(
                    compatibility::Architecture::parse(&descriptor.arch)?,
                )?;
                qualified::environment::freeze_linux_support(&mut profile)?;
                let name = profile.id.clone();
                qualified::environment::Lock {
                    schema: 1,
                    planning_tools: Default::default(),
                    profiles: BTreeMap::from([(name.clone(), profile)]),
                    targets: BTreeMap::from([(target.clone(), name)]),
                    local_targets: BTreeMap::new(),
                    build_tools: BTreeMap::new(),
                }
            } else if let Some(path) = from_ci {
                let ci = if let Some(snapshot) = &ci_snapshot {
                    let ci = parse_ci(snapshot.text())?;
                    relship::ci::config::validate(&ci)?;
                    ci
                } else {
                    relship::ci::config::load(&root.join(&path))?
                };
                if let Some(reference) = &ci.environment_lock {
                    let lock = qualified::environment::parse(&fs::read_to_string(
                        relship::config::safe_join(root, reference)?,
                    )?)?;
                    qualified::environment::reject_ci_conflicts(&lock, &ci)?;
                    lock
                } else {
                    qualified::environment::import_ci(&ci)?
                }
            } else if profile.is_some() || sdk.is_some() {
                let sdk_import = sdk.is_some();
                let mut selected: compatibility::Profile = if let Some(path) = profile {
                    relship::cohort::io::read_json(&root.join(path))?
                } else {
                    let expectation = relship::cohort::io::read_json(&root.join(sdk.unwrap()))?;
                    compatibility::resolve_native6(
                        std::env::consts::OS,
                        compatibility::Architecture::parse(std::env::consts::ARCH)?,
                        Some(expectation),
                    )?
                };
                if sdk_import
                    && !config.products.iter().any(|p| p.build.name() == "cmake")
                    && let compatibility::Environment::NativeSdk { tools, .. } =
                        &mut selected.environment
                {
                    tools.clear();
                }
                selected.validate()?;
                let mut imported = if config.environment_lock.is_some() {
                    configured(root)?.1
                } else {
                    qualified::environment::Lock {
                        schema: 1,
                        planning_tools: Default::default(),
                        profiles: BTreeMap::new(),
                        targets: BTreeMap::new(),
                        local_targets: BTreeMap::new(),
                        build_tools: BTreeMap::new(),
                    }
                };
                let existing = !imported.targets.is_empty();
                let name = if existing {
                    let local_name = format!("local-{}", selected.id);
                    // Importing a local SDK must preserve all base/CI selections.
                    (0..=imported.targets.len())
                        .map(|index| {
                            if index == 0 {
                                local_name.clone()
                            } else {
                                format!("{local_name}-{index}")
                            }
                        })
                        .find(|name| !imported.targets.values().any(|base| base == name))
                        .context("could not reserve a name for the local environment")?
                } else {
                    selected.id.clone()
                };
                let mut matches = 0;
                for target in &config.targets {
                    let descriptor = relship::catalog::resolve(target)?;
                    if descriptor.os == selected.os && descriptor.arch == selected.arch.name() {
                        matches += 1;
                        if existing {
                            imported.local_targets.insert(target.clone(), name.clone());
                        } else {
                            imported.targets.insert(target.clone(), name.clone());
                        }
                    }
                }
                ensure!(
                    matches > 0,
                    "profile {} does not cover a configured target",
                    selected.id
                );
                imported.profiles.insert(name, selected);
                imported
            } else {
                configured(root)?.1
            };
            if let Some(version) = rust_version {
                lock.planning_tools.rust_version = Some(version.clone());
                for versions in lock.build_tools.values_mut() {
                    versions.rust_version = Some(version.clone());
                }
            }
            if let Some(version) = go_version {
                lock.planning_tools.go_version = Some(version.clone());
                for versions in lock.build_tools.values_mut() {
                    versions.go_version = Some(version.clone());
                }
            }
            for name in lock.profiles.keys() {
                lock.build_tools
                    .entry(name.clone())
                    .or_insert_with(|| lock.planning_tools.clone());
            }
            qualified::environment::validate(&lock)?;
            let ci_update = ci_snapshot
                .as_ref()
                .map(|snapshot| ci_lock_proposal(snapshot, &output, &lock, &config))
                .transpose()?;
            save_import(root, &output, &lock, apply)?;
            if let Some((snapshot, proposed)) = ci_snapshot.as_ref().zip(ci_update) {
                if apply {
                    snapshot.save(&proposed, validate_ci)?;
                    println!(
                        "Linked CI to {output}; removed duplicate environment and compiler selections."
                    );
                } else {
                    println!("+++ proposed release-ci.toml\n{proposed}");
                }
            }
        }
        EnvironmentCommand::Prepare { tools, submodules } => {
            ensure!(
                tools || submodules,
                "choose --tools and/or --submodules explicitly"
            );
            let config = qualified::config::load(root)?;
            if submodules {
                source::prepare_submodules(
                    root,
                    &config.source.submodules,
                    config.timeout_seconds,
                )?;
            }
            if tools {
                let (_, lock) = configured(root)?;
                let cache = compatibility::default_tool_cache_directory()?;
                let output = root.join("target/relship/prepared-tools");
                let selected = config
                    .targets
                    .iter()
                    .map(|target| {
                        qualified::environment::profile_name_for_target_in(&lock, target, true)
                    })
                    .collect::<Result<std::collections::BTreeSet<_>>>()?;
                for name in selected {
                    let profile = &lock.profiles[name];
                    relship::config::identifier(name)?;
                    let inputs = match &profile.environment {
                        compatibility::Environment::NativeSdk { tools, .. }
                        | compatibility::Environment::LinuxContainer { tools, .. } => tools,
                    };
                    let acquired = compatibility::acquire_tools_with_cache(
                        inputs,
                        &output.join(name),
                        &cache,
                    )?;
                    println!(
                        "Prepared profile {name}: {} tool inputs; cache {}",
                        acquired.len(),
                        cache.display()
                    );
                }
            }
        }
    }
    Ok(())
}

fn parse_ci(text: &str) -> Result<relship::ci::model::Config> {
    toml::from_str(text)
        .map_err(|_| anyhow::anyhow!("invalid release-ci.toml structure or unknown field"))
}

fn validate_ci(text: &str) -> Result<()> {
    relship::ci::config::validate(&parse_ci(text)?)
}

fn ci_lock_proposal(
    snapshot: &Snapshot,
    output: &str,
    lock: &qualified::environment::Lock,
    config: &qualified::model::Config,
) -> Result<String> {
    qualified::environment::validate_for_config(lock, config)?;
    let mut doc = snapshot
        .text()
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| anyhow::anyhow!("invalid release-ci.toml structure"))?;
    doc["environment-lock"] = toml_edit::value(output);
    doc.remove("environments");
    if let Some(coordinator) = doc
        .get_mut("coordinator")
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        for field in ["rust-version", "rust-host", "go-version"] {
            coordinator.remove(field);
        }
    }
    if let Some(workers) = doc
        .get_mut("workers")
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        for (_, worker) in workers.iter_mut() {
            if let Some(runner) = worker
                .as_table_like_mut()
                .and_then(|w| w.get_mut("runner"))
                .and_then(toml_edit::Item::as_table_like_mut)
            {
                for field in ["rust-version", "rust-host", "go-version"] {
                    runner.remove(field);
                }
            }
        }
    }
    let proposed = doc.to_string();
    validate_ci(&proposed)?;
    Ok(proposed)
}
