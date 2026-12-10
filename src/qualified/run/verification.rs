use super::execution::catalog_target;
use super::observation::{validate_observation, verify_container, verify_environment};
use super::support::{cmake_search_dirs, private};
use super::validation::{ValidationEvidence, version};
use super::*;

pub fn verify(out: &Path, require_complete: bool) -> Result<Receipt> {
    verify_inner(out, require_complete, None)
}
pub fn verify_with_artifacts(
    out: &Path,
    require_complete: bool,
    artifacts: &Path,
) -> Result<Receipt> {
    verify_inner(out, require_complete, Some(artifacts))
}
fn verify_inner(out: &Path, require_complete: bool, artifacts: Option<&Path>) -> Result<Receipt> {
    let p = plan::load(&out.join("plan.json"))?;
    plan::shape(&p)?;
    let r = status(out)?;
    ensure!(
        r.plan_id == p.id
            && r.source_commit == p.source.commit
            && r.selected.iter().copied().collect::<BTreeSet<_>>().len() == r.selected.len()
            && r.selected.iter().all(|i| *i < p.builds.len()),
        "receipt differs from plan selection"
    );
    for (&bi, payload) in &r.payloads {
        ensure!(
            r.selected.contains(&bi) && payload.build_id == p.builds[bi].id,
            "payload scope differs"
        );
        let build = &p.builds[bi];
        let product = &p.config.products[build.product];
        let descriptor = plan::descriptor(&build.target, &product.build)?;
        verify_environment(&payload.environment, &build.profile)?;
        if matches!(product.build.name(), "rust" | "go")
            && let (
                Environment::NativeSdk { sdk, .. },
                EnvironmentObservation::NativeSdk { sdk: observed },
            ) = (&build.profile.environment, &payload.environment)
        {
            let selection = crate::qualified::toolchain::native_selection(
                sdk,
                product.build.name(),
                &descriptor.compiler_target,
            )?;
            for (tool, _) in selection.probes {
                crate::qualified::toolchain::validate_native_compiler_version(
                    &tool,
                    observed
                        .tool_versions
                        .get(&tool)
                        .context("missing native compiler version observation")?,
                    &descriptor.compiler_target,
                    &plan::compiler_version(&p, build)?.context("missing compiler version")?,
                )?;
            }
        }
        ensure!(
            payload.observations.len() == product.binaries.len(),
            "binary observations do not cover planned executable set"
        );
        for (binary, observation) in product.binaries.iter().zip(&payload.observations) {
            let entry = payload
                .files
                .get(&descriptor.binary_name(binary))
                .context("payload omits planned executable")?;
            ensure!(
                observation.sha256 == entry.sha256 && observation.arch == build.profile.arch,
                "binary observation subject or architecture differs"
            );
            validate_observation(observation, &build.profile)?;
            if build.profile.os == "linux" && product.build.name() == "go" {
                ensure!(
                    observation.interpreter.is_none()
                        && observation.needed.is_empty()
                        && observation.required_versions.is_empty(),
                    "pure Go evidence has an undeclared libc/loader dependency"
                );
            }
        }
        if build.profile.os == "windows" {
            let policy = build
                .profile
                .windows_runtime
                .as_ref()
                .context("Windows runtime policy missing")?;
            let runtime = payload
                .windows_runtime
                .as_ref()
                .context("Windows runtime selection witness missing")?;
            ensure!(
                runtime.mode == policy.mode,
                "Windows runtime policy differs from selection witness"
            );
        } else {
            ensure!(
                payload.windows_runtime.is_none(),
                "Windows DLL evidence on another OS"
            );
        }
        match (&build.recipe, &payload.witness) {
            (Recipe::Cmake { spec }, Some(w)) => ensure!(
                *spec == w.spec,
                "CMake witness recipe differs from immutable plan"
            ),
            (Recipe::Fixed { .. }, None) => (),
            _ => anyhow::bail!(
                "CMake requires a selection witness; fixed recipe must not substitute one"
            ),
        }
        ensure!(
            matches!(build.recipe, Recipe::Cmake { .. }) == payload.cmake_inputs.is_some(),
            "CMake requires a resolved input boundary; fixed recipes cannot substitute one"
        );
        if let Some(w) = &payload.witness {
            let evidence = out.join(format!("evidence/cmake-{bi}"));
            crate::cmake::verify_preserved_reply(&evidence, w)?;
            let boundary = payload
                .cmake_inputs
                .as_ref()
                .context("missing CMake input boundary")?;
            let allowed = crate::qualified::cmake_boundary::roots(
                &p,
                bi,
                &w.reported_source,
                &w.reported_build,
                &boundary.inputs,
            )?;
            let actual = crate::cmake::validate_preserved_inputs(
                &evidence,
                w,
                &allowed,
                &build.profile.os,
                &cmake_search_dirs(&build.profile),
            )?;
            ensure!(
                actual == boundary.selection,
                "CMake resolved input selection differs from preserved File API evidence"
            );
            for a in &w.artifacts {
                let target = plan::descriptor(
                    &p.builds[bi].target,
                    &p.config.products[p.builds[bi].product].build,
                )?;
                let entry = payload
                    .files
                    .get(&target.binary_name(&a.binary))
                    .context("CMake witness missing payload executable")?;
                ensure!(
                    entry.sha256 == a.sha256 && entry.size == a.size,
                    "CMake witness differs from delivered bytes"
                );
            }
        }
    }
    for (&pi, record) in &r.packages {
        let spec = p.packages.get(pi).context("unknown package checkpoint")?;
        ensure!(
            r.selected.contains(&spec.build)
                && record.package_id == spec.id
                && record.filename == spec.filename
                && record.payload_id == p.builds[spec.build].id,
            "package checkpoint identity differs"
        );
        let path = if let Some(artifacts) = artifacts {
            crate::config::safe_join(artifacts, &spec.filename)?
        } else {
            crate::config::safe_join(out, &format!("packages/{pi}/{}", spec.filename))?
        };
        ensure!(
            source::file_digest(&path)? == record.sha256
                && fs::metadata(&path)?.len() == record.size,
            "package checkpoint bytes changed"
        );
        let payload = r
            .payloads
            .get(&spec.build)
            .context("missing payload checkpoint")?;
        let profile =
            crate::catalog::package_support(&catalog_target(&p, spec.build)?, spec.format)?;
        let build = &p.builds[spec.build];
        let product = &p.config.products[build.product];
        let desc = plan::descriptor(&build.target, &product.build)?;
        let mut requested = product
            .binaries
            .iter()
            .map(|b| {
                let name = desc.binary_name(b);
                if spec.format.is_native() {
                    spec.install
                        .iter()
                        .find(|m| m.source == name)
                        .map(|m| m.destination.clone())
                        .context("missing executable install mapping")
                } else {
                    Ok(name)
                }
            })
            .collect::<Result<BTreeSet<_>>>()?;
        if let Some(runtime) = &payload.windows_runtime {
            requested.extend(runtime.libraries.keys().cloned());
            requested.extend(runtime.licenses.keys().cloned());
        }
        let contents = delivery::inspect::inspect_binary_contents(
            spec,
            &profile,
            &path,
            &payload.files,
            &requested,
        )?;
        for (binary, observed) in product.binaries.iter().zip(&payload.observations) {
            let name = desc.binary_name(binary);
            let name = if spec.format.is_native() {
                &spec
                    .install
                    .iter()
                    .find(|m| m.source == name)
                    .context("missing installed executable")?
                    .destination
            } else {
                &name
            };
            let bytes = contents
                .get(name)
                .context("missing delivered executable bytes")?;
            let actual = inspect_bytes(bytes, &desc.os, build.profile.arch)?;
            ensure!(
                &actual == observed,
                "binary ABI observation differs from delivered package bytes"
            );
        }
        if build.profile.os == "windows" {
            let policy = build
                .profile
                .windows_runtime
                .as_ref()
                .context("Windows CRT policy missing")?;
            let actual = crate::compatibility::windows_crt::verify(
                policy,
                &payload.observations,
                &payload.files,
                &contents,
            )?;
            ensure!(
                payload.windows_runtime.as_ref() == Some(&actual),
                "Windows runtime witness differs from delivered DLL/license bytes"
            );
            for library in actual.libraries.values() {
                validate_observation(library, &build.profile)?;
            }
        }
    }
    for (id, record) in &r.validations {
        let spec = p
            .validations
            .iter()
            .find(|v| v.id == *id)
            .context("unexpected validation checkpoint")?;
        let package = r
            .packages
            .get(&spec.package)
            .context("validation has no package")?;
        ensure!(
            record.id == *id && record.package_sha256 == package.sha256,
            "validation subject differs from final package"
        );
        let build = &p.builds[p.packages[spec.package].build];
        let product = &p.config.products[build.product];
        let expected_environment = if let Some(runtime) = p.runtimes.get(&spec.environment) {
            plan::content_id(b"relship/runtime-environment/v1\0", runtime)?
        } else {
            build.profile.identity()?
        };
        ensure!(
            record.environment_id == expected_environment,
            "validation environment differs from immutable plan"
        );
        let path = crate::config::safe_join(out, &record.command_log)?;
        ensure!(
            source::file_digest(&path)? == record.evidence_sha256,
            "validation evidence changed"
        );
        let e: ValidationEvidence = io::read_json(&path)?;
        let version_binaries = crate::config::effective_version_binaries(
            &product.binaries,
            product.version_binaries.as_deref(),
        );
        if p.environment_lock.is_some() || product.version_match.is_some() || !e.versions.is_empty()
        {
            ensure!(
                e.versions.keys().collect::<BTreeSet<_>>() == version_binaries.iter().collect(),
                "version evidence does not cover planned binaries"
            );
            for output in e.versions.values() {
                version(output, &p.resolved[build.product].version, product)?;
            }
        }
        ensure!(
            e.spec == *spec
                && e.package_sha256 == package.sha256
                && e.environment_id == record.environment_id
                && e.checks
                    == crate::config::effective_version_binaries(
                        &product.binaries,
                        product.version_binaries.as_deref()
                    )
                    .len()
                        + product.checks.len(),
            "validation evidence does not satisfy planned task"
        );
        if let Some(runtime) = p.runtimes.get(&spec.environment) {
            verify_container(&e.observed_environment, &runtime.image, runtime.arch)?;
        } else {
            verify_environment(&e.observed_environment, &build.profile)?;
        }
        let logs = path.parent().unwrap().join("logs");
        ensure!(io::inventory(&logs)? == e.logs, "validation logs changed");
        let commands: Vec<CommandEvidence> = io::read_json(&logs.join("commands.json"))?;
        let expected_count = if spec.kind.starts_with("install-") {
            1
        } else {
            e.checks
        };
        ensure!(
            commands.len() == expected_count,
            "validation command set is incomplete"
        );
        let mut labels = BTreeSet::new();
        for command in commands {
            ensure!(
                labels.insert(command.label.clone())
                    && command.exit_code == Some(0)
                    && !command.timed_out
                    && command.spawn_error.is_none()
                    && !command.command.is_empty(),
                "validation contains a failed, duplicate or incomplete command"
            );
            ensure!(
                e.logs.contains_key(&format!("{}.stdout", command.label))
                    && e.logs.contains_key(&format!("{}.stderr", command.label)),
                "validation output logs missing"
            );
        }
    }
    if require_complete {
        ensure!(
            r.complete && !r.selected.is_empty(),
            "required execution is incomplete"
        );
        for bi in &r.selected {
            ensure!(r.payloads.contains_key(bi), "missing completed payload");
            for (pi, _) in p
                .packages
                .iter()
                .enumerate()
                .filter(|(_, pkg)| pkg.build == *bi)
            {
                ensure!(r.packages.contains_key(&pi), "missing required package");
                for v in p.validations.iter().filter(|v| v.package == pi) {
                    ensure!(
                        r.validations.contains_key(&v.id),
                        "missing required validation"
                    );
                }
            }
        }
    }
    Ok(r)
}
pub fn export(out: &Path, dest: &Path) -> Result<()> {
    let r = verify(out, true)?;
    ensure!(!dest.exists(), "export destination already exists");
    private(dest)?;
    let mut files = BTreeSet::from(["plan.json".to_owned(), "receipt.json".to_owned()]);
    for (i, package) in &r.packages {
        files.insert(format!("packages/{i}/{}", package.filename));
    }
    for record in r.validations.values() {
        files.insert(record.command_log.clone());
        let path = crate::config::safe_join(out, &record.command_log)?;
        let e: ValidationEvidence = io::read_json(&path)?;
        let parent = Path::new(&record.command_log)
            .parent()
            .context("invalid validation evidence reference")?;
        for name in e.logs.keys() {
            files.insert(
                parent
                    .join("logs")
                    .join(name)
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    for (i, payload) in &r.payloads {
        if let Some(w) = &payload.witness {
            let prefix = format!("evidence/cmake-{i}");
            files.insert(format!("{prefix}/witness.json"));
            for name in w.reply_files.keys() {
                files.insert(format!("{prefix}/{name}"));
            }
        }
    }
    for name in files {
        let from = crate::config::safe_join(out, &name)?;
        let to = crate::config::safe_join(dest, &name)?;
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        let metadata = fs::symlink_metadata(&from)?;
        ensure!(
            metadata.is_file() && !metadata.file_type().is_symlink(),
            "export input must be a regular file"
        );
        let entry = cohort::model::FileEntry {
            size: metadata.len(),
            sha256: source::file_digest(&from)?,
        };
        io::copy_file_checked(&from, &to, &entry)?;
    }
    verify(dest, true)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandEvidence {
    label: String,
    command: Vec<String>,
    exit_code: Option<i32>,
    timed_out: bool,
    #[serde(rename = "elapsed_ms")]
    _elapsed_ms: u64,
    spawn_error: Option<String>,
}
