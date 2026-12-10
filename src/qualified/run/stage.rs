use super::driver::{Driver, bootstrap};
use super::observation::validate_observation;
use super::sdk::{finish_native_sdk, native_sdk};
use super::support::{cmake_search_dirs, env_tools, image, portable_path, private};
use super::*;

fn payload_manifest(path: &Path) -> Result<PayloadManifest> {
    let inventory = io::inventory(path)?;
    inventory
        .into_iter()
        .map(|(name, e)| {
            let meta = fs::symlink_metadata(crate::config::safe_join(path, &name)?)?;
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o777
            };
            #[cfg(not(unix))]
            let mode = if name.ends_with(".exe") { 0o755 } else { 0o644 };
            let _ = meta;
            Ok((
                name,
                PayloadEntry {
                    size: e.size,
                    sha256: e.sha256,
                    mode,
                },
            ))
        })
        .collect()
}
pub(super) fn stage(
    root: &Path,
    p: &Plan,
    bi: usize,
    out: &Path,
    inv: &Path,
) -> Result<PayloadRecord> {
    let b = &p.builds[bi];
    let product = &p.config.products[b.product];
    let descriptor = plan::descriptor(&b.target, &product.build)?;
    crate::v5::runtime::native_host(&descriptor)?;
    let checkout = cohort::run::clone_source_identity(
        root,
        &p.source,
        &p.config.source.submodules,
        p.config.timeout_seconds,
        inv,
    )?;
    ensure!(
        source::snapshot_with_policy(&checkout, &p.config.source.submodules)? == p.source,
        "isolated checkout differs from source identity"
    );
    let owned = inv.join("owned");
    let work = owned.join("work");
    let payload = owned.join("payload");
    private(&work)?;
    private(&payload)?;
    let mut tools = env_tools(&b.profile).to_vec();
    tools.extend(product.inputs.clone());
    let inputs;
    let environment;
    let container = match &b.profile.environment {
        Environment::LinuxContainer { image: pin, .. } => {
            let (h, o) = image(pin, inv)?;
            inputs = acquire_tools(&tools, &out.join("inputs").join(&b.id))?;
            environment = EnvironmentObservation::Container {
                host: h.clone(),
                image: o.clone(),
            };
            Some((pin.clone(), h, o))
        }
        Environment::NativeSdk { sdk, .. } => {
            inputs = acquire_tools(&tools, &out.join("inputs").join(&b.id))?;
            environment = EnvironmentObservation::NativeSdk {
                sdk: native_sdk(sdk, &b.profile, inv)?,
            };
            None
        }
    };
    let mut env = descriptor.compile_env.clone();
    if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
        env.extend(sdk.environment.clone());
    }
    env.insert("SOURCE_DATE_EPOCH".into(), p.source_epoch.to_string());
    env.insert("TZ".into(), "UTC".into());
    env.extend([
        ("KIT_TARGET".into(), b.target.clone()),
        ("KIT_VERSION".into(), p.resolved[b.product].version.clone()),
        ("KIT_PRODUCT".into(), product.id.clone()),
        ("KIT_GENERATED_DIR".into(), "{work}/generated".into()),
    ]);
    let native_toolchain = if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
        if matches!(product.build.name(), "rust" | "go") {
            let selection = crate::qualified::toolchain::native_selection(
                sdk,
                product.build.name(),
                &descriptor.compiler_target,
            )?;
            crate::qualified::toolchain::validate_native_filesystem(
                &selection,
                product.build.name(),
                &descriptor.compiler_target,
            )?;
            if let EnvironmentObservation::NativeSdk { sdk: observed } = &environment {
                for (path, _) in &selection.probes {
                    crate::qualified::toolchain::validate_native_compiler_version(
                        path,
                        observed
                            .tool_versions
                            .get(path)
                            .context("missing compiler version observation")?,
                        &descriptor.compiler_target,
                        &plan::compiler_version(p, b)?.context("missing compiler version")?,
                    )?;
                }
            }
            env.extend(selection.environment.clone());
            Some(selection)
        } else {
            None
        }
    } else {
        None
    };
    private(&work.join("generated"))?;

    let mut driver = Driver {
        source: checkout.clone(),
        work: work.clone(),
        payload: payload.clone(),
        owned,
        inputs,
        container,
        env,
        timeout: p.config.timeout_seconds,
        logs: inv.join("logs"),
        product,
        context: BTreeMap::new(),
    };
    bootstrap(
        &mut driver,
        product.build.name(),
        native_toolchain.as_ref(),
        plan::compiler_version(p, b)?.as_deref(),
    )?;
    ensure!(
        source::snapshot_with_policy(&checkout, &p.config.source.submodules)? == p.source,
        "dependency preparation changed source or lockfiles; update the tracked inputs before creating a new plan"
    );
    for (i, h) in product.prepare.iter().enumerate() {
        driver.run(&h.command, &format!("prepare-{i}"), &h.env)?;
    }
    let mut cmake_inputs = None;
    let witness = match &b.recipe {
        Recipe::Cmake { spec } => {
            let build = work.join("build");
            private(&build)?;
            crate::cmake::write_query(&build)?;
            let source = if product.directory == "." {
                checkout.clone()
            } else {
                checkout.join(&product.directory)
            };
            let guestsource = if driver.container.is_some() {
                if product.directory == "." {
                    PathBuf::from("/source")
                } else {
                    PathBuf::from("/source").join(&product.directory)
                }
            } else {
                PathBuf::from(portable_path(&source))
            };
            let guestbuild = if driver.container.is_some() {
                PathBuf::from("/work/build")
            } else {
                PathBuf::from(portable_path(&build))
            };
            let mut args = vec![];
            if b.profile.os == "macos" {
                if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
                    let sysroot = sdk
                        .environment
                        .get("SDKROOT")
                        .context("macOS SDK profile must declare SDKROOT")?;
                    args.push(format!("-DCMAKE_OSX_SYSROOT={sysroot}"));
                }
                args.push(format!(
                    "-DCMAKE_OSX_ARCHITECTURES={}",
                    if b.profile.arch == Architecture::Aarch64 {
                        "arm64"
                    } else {
                        "x86_64"
                    }
                ));
                if let Some(v) = &b.profile.minimum_os {
                    args.push(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={v}"));
                }
            }
            if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
                let selected = crate::cmake::effective_generator(&source, spec)?;
                let generator = selected.as_deref().unwrap_or(if b.profile.os == "windows" {
                    "Ninja"
                } else {
                    "Unix Makefiles"
                });
                let (compiler, backend) =
                    crate::qualified::toolchain::native_cmake_tools(sdk, generator)?;
                args.push(format!("-DCMAKE_C_COMPILER={compiler}"));
                args.push(format!("-DCMAKE_MAKE_PROGRAM={backend}"));
                if selected.is_none() {
                    args.extend(["-G".into(), generator.into()]);
                }
            }
            if driver.container.is_some() {
                args.push("-DCMAKE_C_COMPILER=/opt/rh/devtoolset-10/root/usr/bin/gcc".into());
            }
            args.extend([
                "-DCMAKE_FIND_USE_PACKAGE_REGISTRY=OFF".into(),
                "-DCMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY=OFF".into(),
            ]);
            if driver.container.is_none() {
                args.extend([
                    "-DCMAKE_FIND_USE_SYSTEM_ENVIRONMENT_PATH=OFF".into(),
                    "-DCMAKE_FIND_USE_CMAKE_ENVIRONMENT_PATH=OFF".into(),
                    "-DCMAKE_FIND_USE_CMAKE_SYSTEM_PATH=OFF".into(),
                    "-DCMAKE_FIND_USE_INSTALL_PREFIX=OFF".into(),
                ]);
            }
            if b.profile.os == "windows" {
                use crate::compatibility::windows_crt::WindowsRuntimeMode as Mode;
                let mode = b
                    .profile
                    .windows_runtime
                    .as_ref()
                    .context("missing Windows CRT policy")?
                    .mode;
                if mode != Mode::FollowProject {
                    args.push(format!(
                        "-DCMAKE_MSVC_RUNTIME_LIBRARY={}",
                        if mode == Mode::Static {
                            "MultiThreaded"
                        } else {
                            "MultiThreadedDLL"
                        }
                    ));
                    args.push("-DCMAKE_POLICY_DEFAULT_CMP0091=NEW".into());
                }
            }
            let cmake = driver
                .inputs
                .get("cmake")
                .context("missing pinned CMake input")?;
            let executable = if driver.container.is_some() {
                "/inputs/cmake/bin/cmake".into()
            } else if b.profile.os == "macos" {
                cmake
                    .join("CMake.app/Contents/bin/cmake")
                    .to_string_lossy()
                    .into_owned()
            } else {
                cmake.join("bin/cmake.exe").to_string_lossy().into_owned()
            };
            if b.profile.os == "macos" {
                driver.run(
                    &[
                        "/usr/bin/codesign".into(),
                        "--verify".into(),
                        "--strict".into(),
                        "--deep".into(),
                        cmake.join("CMake.app").to_string_lossy().into_owned(),
                    ],
                    "verify-cmake-bundle",
                    &BTreeMap::new(),
                )?;
            }
            let mut configure = crate::cmake::configure_argv_mapped(
                &source,
                &build,
                spec,
                &args,
                &guestsource,
                &guestbuild,
            )?;
            configure[0] = executable.clone();
            driver.run(&configure, "configure", &BTreeMap::new())?;
            let input_paths = driver
                .inputs
                .iter()
                .map(|(name, path)| {
                    (
                        name.clone(),
                        if driver.container.is_some() {
                            format!("/inputs/{name}")
                        } else {
                            portable_path(path)
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let allowed = crate::qualified::cmake_boundary::roots(
                p,
                bi,
                &guestsource,
                &guestbuild,
                &input_paths,
            )?;
            let search_dirs = cmake_search_dirs(&b.profile);
            let before = crate::cmake::validate_configured_inputs(
                &build,
                spec,
                &allowed,
                &b.profile.os,
                &search_dirs,
            )?;
            let mut buildargs = crate::cmake::build_argv(&guestbuild, spec);
            buildargs[0] = executable;
            driver.run(&buildargs, "build", &BTreeMap::new())?;
            let witness =
                crate::cmake::observe_mapped(&source, &build, spec, &guestsource, &guestbuild)?;
            let selection = crate::cmake::validate_configured_inputs(
                &build,
                spec,
                &allowed,
                &b.profile.os,
                &search_dirs,
            )?;
            ensure!(
                selection == before,
                "CMake resolved inputs changed during the build"
            );
            cmake_inputs = Some(crate::qualified::cmake_boundary::CmakeBoundary {
                inputs: input_paths,
                selection,
            });
            let expected_cmake = env_tools(&b.profile)
                .iter()
                .find_map(|tool| {
                    if let ToolInput::Archive { name, version, .. } = tool {
                        (name == "cmake").then_some(version)
                    } else {
                        None
                    }
                })
                .context("missing CMake tool pin")?;
            ensure!(
                &witness.cmake_version == expected_cmake,
                "CMake version differs from pinned archive"
            );
            for toolchain in witness.toolchains.iter().filter(|t| t.language == "C") {
                let compiler = toolchain
                    .compiler
                    .get("path")
                    .and_then(|v| v.as_str())
                    .context("CMake did not identify its C compiler")?;
                if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
                    ensure!(
                        sdk.tool_sha256.contains_key(compiler),
                        "CMake selected a compiler outside the pinned native SDK tool set"
                    );
                } else {
                    ensure!(
                        compiler == "/opt/rh/devtoolset-10/root/usr/bin/gcc",
                        "CMake selected a compiler outside the pinned GNU profile"
                    );
                }
            }
            crate::cmake::stage_named(
                &build,
                &payload,
                &witness,
                &product
                    .binaries
                    .iter()
                    .map(|b| (b.clone(), descriptor.binary_name(b)))
                    .collect(),
            )?;
            let evidence = out.join(format!("evidence/cmake-{bi}"));
            crate::cmake::preserve_reply(&build, &evidence, &witness)?;
            Some(witness)
        }
        Recipe::Fixed { recipe } => {
            for (i, c) in recipe.commands.iter().enumerate() {
                let mut argv = c.argv.clone();
                let directory = if product.directory == "." {
                    "{project}".to_owned()
                } else {
                    format!("{{project}}/{}", product.directory)
                };
                // A fixed argv wrapper selects the source directory without shell parsing.
                if driver.container.is_some() {
                    argv.splice(
                        0..0,
                        [
                            "sh".into(),
                            "-c".into(),
                            "cd \"$1\"; shift; exec \"$@\"".into(),
                            "relship-build".into(),
                            directory,
                        ],
                    );
                }
                driver.run(&argv, &format!("build-{i}"), &c.env)?;
            }
            for binary in &recipe.binaries {
                let source_path =
                    PathBuf::from(binary.source.replace("{work}", &work.to_string_lossy()));
                crate::cohort::io::copy_file_checked(
                    &source_path,
                    &payload.join(&binary.path),
                    &crate::cohort::model::FileEntry {
                        size: fs::metadata(&source_path)?.len(),
                        sha256: source::file_digest(&source_path)?,
                    },
                )?;
                delivery::run::set_mode(&payload.join(&binary.path), 0o755)?;
            }
            None
        }
    };
    for asset in &product.assets {
        let path = if let Some(x) = asset.source.strip_prefix("input:") {
            let (name, relative) = x.split_once('/').context("invalid input asset")?;
            crate::config::safe_join(
                driver.inputs.get(name).context("unknown input asset")?,
                relative,
            )?
        } else {
            crate::config::safe_join(&checkout, &asset.source)?
        };
        let dest = crate::config::safe_join(&payload, &asset.path)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(path, &dest)?;
        delivery::run::set_mode(&dest, 0o644)?;
    }
    let mut observations = vec![];
    for binary in &product.binaries {
        let observation = observe_binary(
            &payload.join(descriptor.binary_name(binary)),
            &descriptor.os,
            b.profile.arch,
        )?;
        validate_observation(&observation, &b.profile)?;
        if descriptor.os == "linux" && product.build.name() == "go" {
            ensure!(
                observation.interpreter.is_none()
                    && observation.needed.is_empty()
                    && observation.required_versions.is_empty(),
                "pure Go product unexpectedly depends on a dynamic loader or libc"
            );
        }
        observations.push(observation);
    }
    let windows_runtime = if b.profile.os == "windows" {
        if let Environment::NativeSdk { sdk, .. } = &b.profile.environment {
            let policy = b
                .profile
                .windows_runtime
                .as_ref()
                .context("Windows runtime policy missing")?;
            let witness =
                crate::compatibility::windows_crt::stage(policy, sdk, &observations, &payload)?;
            for library in witness.libraries.values() {
                validate_observation(library, &b.profile)?;
            }
            Some(witness)
        } else {
            anyhow::bail!("Windows CRT delivery requires a native SDK")
        }
    } else {
        None
    };
    let files = payload_manifest(&payload)?;
    ensure!(
        source::snapshot_with_policy(&checkout, &p.config.source.submodules)? == p.source,
        "build changed tracked source or left undeclared generated inputs"
    );
    finish_native_sdk(&environment, &b.profile, inv)?;
    let record = PayloadRecord {
        build_id: b.id.clone(),
        files,
        witness,
        cmake_inputs,
        observations,
        environment,
        windows_runtime,
    };
    let dest = out.join(format!("payloads/{bi}"));
    ensure!(!dest.exists(), "completed payload already exists");
    fs::rename(&payload, &dest)?;
    Ok(record)
}
