use super::observation::verify_environment;
use super::support::{portable_path, runtime_environment};
use super::*;

/// SDK directory links are identities, not a reason to follow aliases outside a root.
pub fn sdk_tree(root: &Path) -> Result<String> {
    fn walk(
        root: &Path,
        at: &Path,
        entries: &mut BTreeMap<String, (String, String)>,
        progress: &mut Progress,
    ) -> Result<()> {
        let mut children = fs::read_dir(at)?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_by_key(|e| e.file_name());
        for e in children {
            let p = e.path();
            let m = fs::symlink_metadata(&p)?;
            let name = p
                .strip_prefix(root)?
                .to_str()
                .context("non-UTF8 SDK path")?
                .replace('\\', "/");
            ensure!(entries.len() < 300_000, "SDK inventory exceeds bound");
            if m.file_type().is_symlink() {
                entries.insert(
                    name,
                    (
                        "link".into(),
                        source::digest(fs::read_link(&p)?.to_string_lossy().as_bytes()),
                    ),
                );
            } else if m.is_dir() {
                walk(root, &p, entries, progress)?;
            } else {
                ensure!(m.is_file(), "SDK contains a special file");
                entries.insert(name, ("file".into(), source::file_digest(&p)?));
            }
            progress.visit(&p, &m);
        }
        Ok(())
    }
    ensure!(root.is_absolute(), "SDK input must be an absolute path");
    let mut progress = Progress::new(root, "inventory");
    if root.is_file() {
        let result = plan::content_id(b"relship/native-sdk-file/v1\0", &source::file_digest(root)?);
        progress.visit(root, &fs::metadata(root)?);
        progress.finish();
        return result;
    }
    ensure!(
        root.is_dir(),
        "SDK input must be a regular file or directory"
    );
    let mut entries = BTreeMap::new();
    walk(root, root, &mut entries, &mut progress)?;
    let result = plan::content_id(b"relship/native-sdk-tree/v1\0", &entries);
    progress.finish();
    result
}
pub fn inspect_sdk(
    id: &str,
    version: &str,
    roots: &[PathBuf],
    tools: &[PathBuf],
) -> Result<NativeSdkExpectation> {
    let roots = roots
        .iter()
        .map(|p| Ok((portable_path(&p.canonicalize()?), sdk_tree(p)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    validate_sdk_links(&roots)?;
    let tool_sha256 = tools
        .iter()
        .map(|p| Ok((portable_path(&p.canonicalize()?), source::file_digest(p)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut environment: BTreeMap<String, String> = process::environment()
        .into_iter()
        .filter(|(k, _)| {
            matches!(
                k.as_str(),
                "PATH"
                    | "SDKROOT"
                    | "DEVELOPER_DIR"
                    | "MACOSX_DEPLOYMENT_TARGET"
                    | "CC"
                    | "AR"
                    | "LD"
            )
        })
        .chain(
            ["INCLUDE", "LIB", "LIBPATH"]
                .into_iter()
                .filter_map(|k| std::env::var(k).ok().map(|v| (k.into(), v))),
        )
        .collect();
    if std::env::consts::OS == "macos" && !environment.contains_key("SDKROOT") {
        let sdkroots = roots
            .keys()
            .filter(|p| p.ends_with(".sdk"))
            .collect::<Vec<_>>();
        if sdkroots.len() == 1 {
            environment.insert("SDKROOT".into(), sdkroots[0].clone());
        }
    }
    let result = NativeSdkExpectation {
        sdk_id: id.into(),
        sdk_version: version.into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots)?,
        roots,
        tool_sha256,
        environment,
    };
    result.validate()?;
    Ok(result)
}
/// Static checks must finish before any executable from this SDK is launched.
fn native_sdk_identity(
    sdk: &NativeSdkExpectation,
    p: &Profile,
    logs: &Path,
    filename: &str,
) -> Result<NativeSdkObservation> {
    sdk.validate()?;
    let host_arch = Architecture::parse(std::env::consts::ARCH)?;
    ensure!(
        p.os == std::env::consts::OS && p.arch == host_arch,
        "native SDK execution requires the planned host OS and architecture"
    );
    let mut roots = BTreeMap::new();
    for path in sdk.roots.keys() {
        roots.insert(path.clone(), sdk_tree(Path::new(path))?);
    }
    validate_sdk_links(&roots)?;
    for name in ["INCLUDE", "LIB", "LIBPATH", "SDKROOT"] {
        if let Some(value) = sdk.environment.get(name) {
            for path in value.split(if p.os == "windows" { ';' } else { ':' }) {
                if path.is_empty() {
                    continue;
                }
                ensure!(
                    sdk.roots.keys().any(|r| fs::canonicalize(path)
                        .and_then(|p| fs::canonicalize(r).map(|root| p.starts_with(root)))
                        .unwrap_or(false)),
                    "{name} references a path outside the pinned SDK roots"
                );
            }
        }
    }
    let tools = sdk
        .tool_sha256
        .keys()
        .map(|path| Ok((path.clone(), source::file_digest(Path::new(path))?)))
        .collect::<Result<_>>()?;
    let observed = NativeSdkObservation {
        sdk_id: sdk.sdk_id.clone(),
        sdk_version: sdk.sdk_version.clone(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots)?,
        roots,
        environment: sdk.environment.clone(),
        tool_sha256: tools,
        tool_versions: BTreeMap::new(),
        host_os: std::env::consts::OS.into(),
        host_arch,
    };
    // Keep failed observations as diagnostics; they never authorize new pins.
    io::write_json_atomic(&logs.join(filename), &observed)?;
    sdk.verify_identity(&observed, &p.os, p.arch)?;
    Ok(observed)
}
pub(super) fn native_sdk(
    sdk: &NativeSdkExpectation,
    p: &Profile,
    logs: &Path,
) -> Result<NativeSdkObservation> {
    let mut observed = native_sdk_identity(sdk, p, logs, "native-sdk.json")?;
    let mut runner = process::Commands::new(logs, &logs.join("sdk-logs"), 60)?;
    for (i, path) in sdk.tool_sha256.keys().enumerate() {
        let sha = source::file_digest(Path::new(path))?;
        ensure!(
            sdk.tool_sha256.get(path) == Some(&sha),
            "native SDK tool bytes changed before version probe"
        );
        let name = Path::new(path)
            .file_name()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if p.os == "macos" && name == "ar" {
            observed.tool_versions.insert(
                path.clone(),
                "Version query unavailable for Apple ar; executable SHA256 verified before use"
                    .into(),
            );
            continue;
        }
        let flag = if matches!(name.as_str(), "go" | "go.exe") {
            "version"
        } else if matches!(name.as_str(), "rustc" | "rustc.exe") {
            "-vV"
        } else if matches!(name.as_str(), "cargo" | "cargo.exe") {
            "--version"
        } else if p.os == "windows"
            && matches!(
                name.as_str(),
                "cl.exe" | "link.exe" | "lib.exe" | "rc.exe" | "mt.exe" | "nmake.exe"
            )
        {
            "/?"
        } else if p.os == "macos" && name == "ld" {
            "-version_details"
        } else {
            "--version"
        };
        observed.tool_versions.insert(
            path.clone(),
            runner.run_exact(&[path.clone(), flag.into()], &format!("tool-{i}"), &{
                let mut e = runtime_environment();
                e.extend(sdk.environment.clone());
                e
            })?,
        );
    }
    io::write_json_atomic(&logs.join("native-sdk.json"), &observed)?;
    sdk.verify(&observed, &p.os, p.arch)?;
    Ok(observed)
}
pub(super) fn finish_native_sdk(
    environment: &EnvironmentObservation,
    profile: &Profile,
    logs: &Path,
) -> Result<()> {
    if let Environment::NativeSdk { sdk, .. } = &profile.environment {
        native_sdk_identity(sdk, profile, logs, "native-sdk-after.json").context(
            "native SDK changed during preparation or build; payload cannot be checkpointed",
        )?;
        verify_environment(environment, profile)?;
    }
    Ok(())
}

fn validate_sdk_links(roots: &BTreeMap<String, String>) -> Result<()> {
    fn walk(
        at: &Path,
        roots: &BTreeMap<String, String>,
        count: &mut usize,
        progress: &mut Progress,
    ) -> Result<()> {
        if at.is_file() {
            return Ok(());
        }
        for entry in fs::read_dir(at)? {
            let path = entry?.path();
            *count += 1;
            ensure!(*count < 300_000, "SDK link inspection exceeds bound");
            let m = fs::symlink_metadata(&path)?;
            if m.file_type().is_symlink() {
                let target = fs::canonicalize(&path)
                    .with_context(|| format!("SDK contains a broken link: {}", path.display()))?;
                ensure!(
                    roots
                        .keys()
                        .any(|root| fs::canonicalize(root).is_ok_and(|r| target.starts_with(r))),
                    "SDK link target is outside all pinned SDK roots"
                );
            } else if m.is_dir() {
                walk(&path, roots, count, progress)?;
            }
            progress.visit(&path, &m);
        }
        Ok(())
    }
    let mut count = 0;
    for root in roots.keys() {
        let mut progress = Progress::new(Path::new(root), "links");
        walk(Path::new(root), roots, &mut count, &mut progress)?;
        progress.finish();
    }
    Ok(())
}
