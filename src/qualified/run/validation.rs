use super::driver::Driver;
use super::observation::verify_environment;
use super::support::{image, private, runtime_environment};
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ValidationEvidence {
    pub(super) spec: Validation,
    pub(super) package_sha256: String,
    pub(super) environment_id: String,
    pub(super) observed_environment: EnvironmentObservation,
    pub(super) logs: BTreeMap<String, cohort::model::FileEntry>,
    pub(super) checks: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) versions: BTreeMap<String, String>,
}
pub(super) fn version(output: &str, expected: &str, product: &Product) -> Result<()> {
    crate::qualified::version::validate(product.version_match.as_ref(), output, expected)
}
pub(super) fn version_frames(stdout: &str, marker: &str) -> Result<BTreeMap<usize, String>> {
    let mut outputs = BTreeMap::new();
    for line in stdout.lines().filter_map(|line| line.strip_prefix(marker)) {
        let (index, hex) = line
            .split_once(':')
            .context("malformed installed version frame")?;
        ensure!(
            hex.len() <= 131072 && hex.len() % 2 == 0 && hex.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid installed version bytes"
        );
        let bytes = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16)
                    .map_err(anyhow::Error::from)
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            outputs
                .insert(index.parse()?, String::from_utf8(bytes)?)
                .is_none(),
            "duplicate installed version frame"
        );
    }
    Ok(outputs)
}
pub(super) fn validate_package(
    root: &Path,
    p: &Plan,
    v: &Validation,
    out: &Path,
    receipt: &Receipt,
    inv: &Path,
) -> Result<ValidationRecord> {
    let pkg = &p.packages[v.package];
    let build = &p.builds[pkg.build];
    let product = &p.config.products[build.product];
    let desc = plan::descriptor(&build.target, &product.build)?;
    let package = receipt
        .packages
        .get(&v.package)
        .context("package checkpoint missing")?;
    let dir = out.join(format!("validations/{}", v.id));
    private(&dir)?;
    let invocation = dir.join(io::random_id()?);
    private(&invocation)?;
    let logs = invocation.join("logs");
    let mut check_count = 0;
    let mut version_outputs = BTreeMap::new();
    let observed_environment;
    let workspace = inv.join(format!("validation-{}", io::random_id()?));
    private(&workspace)?;
    let checkout = cohort::run::clone_source_identity(
        root,
        &p.source,
        &p.config.source.submodules,
        p.config.timeout_seconds,
        &workspace,
    )?;
    ensure!(
        source::snapshot_with_policy(&checkout, &p.config.source.submodules)? == p.source,
        "validation checkout differs from source identity"
    );
    let check_inputs;
    let environment_id = if let Some(runtime) = p.runtimes.get(&v.environment) {
        let (host, observed) = image(&runtime.image, &invocation)?;
        check_inputs = acquire_tools(
            &product.inputs,
            &out.join(format!("check-inputs/{}", build.product)),
        )?;
        observed_environment = EnvironmentObservation::Container {
            host: host.clone(),
            image: observed.clone(),
        };
        let actual = out.join(format!("packages/{}/{}", v.package, pkg.filename));
        if v.kind.starts_with("install-") {
            let version_marker = format!("RELSHIP_VERSION_{}_", io::random_id()?);
            let installed_binary = |binary: &str| -> Result<String> {
                let name = desc.binary_name(binary);
                let mapping = pkg
                    .install
                    .iter()
                    .find(|m| m.source == name)
                    .context("installation map omits a declared executable")?;
                Ok(format!("/{}", mapping.destination))
            };
            let owned = workspace.join("owned");
            let work = owned.join("work");
            let scratch = owned.join("payload");
            private(&work)?;
            private(&scratch)?;
            let driver = Driver {
                source: checkout.clone(),
                work,
                payload: scratch,
                owned,
                inputs: check_inputs.clone(),
                container: Some((runtime.image.clone(), host.clone(), observed.clone())),
                env: BTreeMap::new(),
                timeout: p.config.timeout_seconds,
                logs: logs.clone(),
                product,
                context: BTreeMap::from([
                    ("project".into(), "/inputs/validation-source".into()),
                    (
                        "product".into(),
                        if product.directory == "." {
                            "/inputs/validation-source".into()
                        } else {
                            format!("/inputs/validation-source/{}", product.directory)
                        },
                    ),
                    ("archive".into(), "/".into()),
                    ("binary".into(), installed_binary(&product.binaries[0])?),
                    ("work".into(), "/tmp/relship-checks".into()),
                ]),
            };
            let mut script = if v.kind == "install-deb" {
                format!("dpkg --install /packages/{}\n", pkg.filename)
            } else {
                format!("rpm --install /packages/{}\n", pkg.filename)
            };
            script = format!(
                "mkdir -p /tmp/relship-checks\nprintf keep > /tmp/relship-unrelated\n{script}"
            );
            for mapping in &pkg.install {
                let entry = &receipt.payloads[&pkg.build].files[&mapping.source];
                script.push_str(&format!(
                    "test \"$(sha256sum {} | cut -d ' ' -f1)\" = {}\n",
                    shell(&format!("/{}", mapping.destination)),
                    shell(&entry.sha256)
                ));
                script.push_str(&format!(
                    "test \"$(stat -c %a {})\" = {}\n",
                    shell(&format!("/{}", mapping.destination)),
                    shell(&format!("{:o}", entry.mode))
                ));
            }
            for (index, binary) in crate::config::effective_version_binaries(
                &product.binaries,
                product.version_binaries.as_deref(),
            )
            .iter()
            .enumerate()
            {
                let name = installed_binary(binary)?;
                script.push_str(&format!(
                    "version_output=$({} {})\nprintf '%s\\n' \"$version_output\"\n{}\ntest \"${{#version_output}}\" -le 65536\nprintf '%s%s:%s\\n' {} {} \"$(printf '%s' \"$version_output\" | od -An -v -tx1 | tr -d ' \\n')\"\n",
                    shell(&name),
                    product
                        .version_args
                        .iter()
                        .map(|s| shell(s))
                        .collect::<Vec<_>>()
                        .join(" "),
                    crate::qualified::version::shell_check(product.version_match.as_ref(), &p.resolved[build.product].version, "version_output")?,
                    shell(&version_marker), index,
                ));
                check_count += 1;
            }
            for hook in &product.checks {
                let mut env = hook
                    .env
                    .iter()
                    .map(|(k, v)| (k.clone(), driver.text(v)))
                    .collect::<BTreeMap<_, _>>();
                env.extend([
                    ("KIT_PROJECT_DIR".into(), driver.text("{project}")),
                    ("KIT_PRODUCT_DIR".into(), driver.text("{product}")),
                    ("KIT_BINARY".into(), driver.text("{binary}")),
                    ("KIT_ARCHIVE_DIR".into(), "/".into()),
                    (
                        "KIT_VERSION".into(),
                        p.resolved[build.product].version.clone(),
                    ),
                    ("KIT_TARGET".into(), build.target.clone()),
                ]);
                let env = env
                    .iter()
                    .map(|(k, v)| shell(&format!("{k}={v}")))
                    .collect::<Vec<_>>()
                    .join(" ");
                script.push_str(&format!(
                    "cd {}\nenv {} {}\n",
                    shell(&driver.text("{product}")),
                    env,
                    hook.command
                        .iter()
                        .map(|x| shell(&driver.text(x)))
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
                check_count += 1;
            }
            if v.kind == "install-deb" {
                script.push_str(&format!("dpkg --remove {}\n", shell(&pkg.metadata.name)));
            } else {
                script.push_str(&format!("rpm --erase {}\n", shell(&pkg.metadata.name)));
            }
            for mapping in &pkg.install {
                script.push_str(&format!(
                    "test ! -e {}\n",
                    shell(&format!("/{}", mapping.destination))
                ));
            }
            script.push_str("test \"$(cat /tmp/relship-unrelated)\" = keep\n");
            let request = InstallRequest {
                image: runtime.image.clone(),
                arch: runtime.arch,
                packages: vec![PackageInput {
                    path: actual,
                    sha256: package.sha256.clone(),
                }],
                inputs: check_inputs
                    .iter()
                    .map(|(name, path)| ReadOnlyMount {
                        source: path.clone(),
                        destination: format!("/inputs/{name}"),
                    })
                    .chain([ReadOnlyMount {
                        source: checkout.clone(),
                        destination: "/inputs/validation-source".into(),
                    }])
                    .collect(),
                memory_mib: 2048,
                cpus: 2,
                pids_limit: 256,
                argv: vec!["sh".into(), "-eu".into(), "-c".into(), script],
            };
            let mut commands = process::Commands::new(out, &logs, p.config.timeout_seconds)?;
            let stdout = commands.run(
                &request.argv(&host, &observed)?,
                "install-check-remove",
                &BTreeMap::new(),
            )?;
            let selected = crate::config::effective_version_binaries(
                &product.binaries,
                product.version_binaries.as_deref(),
            );
            for (index, output) in version_frames(&stdout, &version_marker)? {
                let binary = selected
                    .get(index)
                    .context("unexpected installed version output")?;
                version(&output, &p.resolved[build.product].version, product)?;
                ensure!(
                    version_outputs.insert((*binary).clone(), output).is_none(),
                    "duplicate installed version output"
                );
            }
            ensure!(
                version_outputs.len() == selected.len(),
                "installed version outputs are incomplete"
            );
        } else {
            let extraction = workspace.join("extracted");
            private(&extraction)?;
            extract_archive(pkg, &actual, &extraction)?;
            delivery::run::validate_payload_files(
                &extraction,
                &receipt.payloads[&pkg.build].files,
            )?;
            let owned = workspace.join("owned");
            let work = owned.join("work");
            let scratch = owned.join("payload");
            private(&work)?;
            private(&scratch)?;
            let env = BTreeMap::new();
            let driver = Driver {
                source: checkout.clone(),
                work,
                payload: scratch,
                owned,
                inputs: check_inputs
                    .iter()
                    .map(|(n, p)| (n.clone(), p.clone()))
                    .chain([("program".into(), extraction)])
                    .collect(),
                container: Some((runtime.image.clone(), host, observed)),
                env,
                timeout: p.config.timeout_seconds,
                logs: logs.clone(),
                product,
                context: BTreeMap::from([
                    ("archive".into(), "/inputs/program".into()),
                    (
                        "binary".into(),
                        format!("/inputs/program/{}", desc.binary_name(&product.binaries[0])),
                    ),
                ]),
            };
            for (i, binary) in crate::config::effective_version_binaries(
                &product.binaries,
                product.version_binaries.as_deref(),
            )
            .iter()
            .enumerate()
            {
                let mut args = vec![format!("/inputs/program/{}", desc.binary_name(binary))];
                args.extend(product.version_args.clone());
                let output = driver.run(&args, &format!("version-{i}"), &BTreeMap::new())?;
                version(&output, &p.resolved[build.product].version, product)?;
                version_outputs.insert((*binary).clone(), output);
                check_count += 1;
            }
            for (i, h) in product.checks.iter().enumerate() {
                driver.run(&h.command, &format!("check-{i}"), &h.env)?;
                check_count += 1;
            }
        }
        plan::content_id(b"relship/runtime-environment/v1\0", runtime)?
    } else {
        ensure!(
            v.environment == build.profile.id,
            "unknown native validation environment"
        );
        check_inputs = acquire_tools(
            &product.inputs,
            &out.join(format!("check-inputs/{}", build.product)),
        )?;
        let extracted = workspace.join("extracted");
        private(&extracted)?;
        extract_archive(
            pkg,
            &out.join(format!("packages/{}/{}", v.package, pkg.filename)),
            &extracted,
        )?;
        delivery::run::validate_payload_files(&extracted, &receipt.payloads[&pkg.build].files)?;
        crate::v5::runtime::native_host(&desc)?;
        observed_environment = receipt
            .payloads
            .get(&pkg.build)
            .context("missing native build environment")?
            .environment
            .clone();
        verify_environment(&observed_environment, &build.profile)?;
        let owned = workspace.join("owned");
        let work = owned.join("work");
        let scratch = owned.join("payload");
        private(&work)?;
        private(&scratch)?;
        let driver = Driver {
            source: checkout.clone(),
            work,
            payload: scratch,
            owned,
            inputs: check_inputs,
            container: None,
            env: runtime_environment(),
            timeout: p.config.timeout_seconds,
            logs: logs.clone(),
            product,
            context: BTreeMap::from([
                ("archive".into(), extracted.to_string_lossy().into_owned()),
                (
                    "binary".into(),
                    extracted
                        .join(desc.binary_name(&product.binaries[0]))
                        .to_string_lossy()
                        .into_owned(),
                ),
            ]),
        };
        for (i, binary) in crate::config::effective_version_binaries(
            &product.binaries,
            product.version_binaries.as_deref(),
        )
        .iter()
        .enumerate()
        {
            let mut argv = vec![
                extracted
                    .join(desc.binary_name(binary))
                    .to_string_lossy()
                    .into_owned(),
            ];
            argv.extend(product.version_args.clone());
            let output = driver.run(&argv, &format!("version-{i}"), &BTreeMap::new())?;
            version(&output, &p.resolved[build.product].version, product)?;
            version_outputs.insert((*binary).clone(), output);
            check_count += 1;
        }
        for (i, h) in product.checks.iter().enumerate() {
            driver.run(&h.command, &format!("check-{i}"), &h.env)?;
            check_count += 1;
        }
        build.profile.identity()?
    };
    ensure!(
        source::snapshot_with_policy(&checkout, &p.config.source.submodules)? == p.source,
        "runtime checks changed source inputs"
    );
    let evidence = ValidationEvidence {
        spec: v.clone(),
        package_sha256: package.sha256.clone(),
        environment_id: environment_id.clone(),
        observed_environment,
        logs: io::inventory(&logs)?,
        checks: check_count,
        versions: version_outputs,
    };
    let path = invocation.join("evidence.json");
    io::write_json_atomic(&path, &evidence)?;
    let _ = inv;
    Ok(ValidationRecord {
        id: v.id.clone(),
        package_sha256: package.sha256.clone(),
        environment_id,
        command_log: path.strip_prefix(out)?.to_string_lossy().replace('\\', "/"),
        evidence_sha256: source::file_digest(&path)?,
    })
}
fn shell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn extract_archive(spec: &delivery::model::PackageSpec, path: &Path, dest: &Path) -> Result<()> {
    match spec.format {
        delivery::model::Format::TarGz => {
            let input = flate2::read::GzDecoder::new(fs::File::open(path)?);
            for e in tar::Archive::new(input).entries()? {
                let mut e = e?;
                ensure!(
                    e.header().entry_type().is_file(),
                    "validated package contains non-file entry"
                );
                let name = e
                    .path()?
                    .to_str()
                    .context("non-UTF8 package path")?
                    .to_owned();
                let target = crate::config::safe_join(dest, &name)?;
                if let Some(p) = target.parent() {
                    fs::create_dir_all(p)?;
                }
                e.unpack(&target)?;
            }
        }
        delivery::model::Format::Zip => {
            let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let name = entry.name().context("non-UTF8 package path")?;
                let target = crate::config::safe_join(dest, name.as_ref())?;
                if let Some(p) = target.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                std::io::copy(&mut entry, &mut file)?;
                delivery::run::set_mode(&target, entry.unix_mode().unwrap_or(0o644) & 0o777)?;
            }
        }
        _ => anyhow::bail!("native packages require installation validation"),
    }
    Ok(())
}
