use super::*;

pub(super) fn private(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
pub(super) fn env_tools(p: &Profile) -> &[ToolInput] {
    match &p.environment {
        Environment::LinuxContainer { tools, .. } | Environment::NativeSdk { tools, .. } => tools,
    }
}
pub(super) fn save(out: &Path, r: &Receipt) -> Result<()> {
    io::write_json_atomic(&out.join("receipt.json"), r)
}
pub fn status(out: &Path) -> Result<Receipt> {
    let r: Receipt = io::read_json(&out.join("receipt.json"))?;
    ensure!(
        r.schema == SCHEMA && !r.publication_ready,
        "invalid qualified receipt"
    );
    Ok(r)
}
pub(super) fn image(
    pin: &ImagePin,
    logs: &Path,
) -> Result<(HostIdentity, ContainerImageObservation)> {
    ensure!(
        std::env::consts::OS == "linux",
        "container baseline execution requires a native Linux worker"
    );
    let mut c = process::Commands::new(logs, &logs.join("image-logs"), 300)?;
    let info = c.run(
        &[
            "docker".into(),
            "info".into(),
            "--format".into(),
            "{{.OSType}} {{.Architecture}}".into(),
        ],
        "daemon",
        &BTreeMap::new(),
    )?;
    let parts = info.split_whitespace().collect::<Vec<_>>();
    ensure!(parts.len() == 2, "invalid Docker daemon observation");
    let host = HostIdentity {
        os: std::env::consts::OS.into(),
        arch: Architecture::parse(std::env::consts::ARCH)?,
        daemon_os: parts[0].into(),
        daemon_arch: Architecture::parse(parts[1])?,
    };
    ensure!(
        host.arch.platform() == pin.platform && host.arch == host.daemon_arch,
        "native host/daemon differs from planned image; emulation is forbidden"
    );
    c.run(
        &["docker".into(), "pull".into(), pin.reference.clone()],
        "pull",
        &BTreeMap::new(),
    )?;
    let value = c.run(
        &[
            "docker".into(),
            "image".into(),
            "inspect".into(),
            pin.reference.clone(),
        ],
        "inspect",
        &BTreeMap::new(),
    )?;
    let observed = ContainerImageObservation::from_docker_inspect(&value, pin)?;
    c.run(
        &[
            "docker".into(),
            "run".into(),
            "--rm".into(),
            "--network".into(),
            "none".into(),
            "--entrypoint".into(),
            "/bin/true".into(),
            pin.reference.clone(),
        ],
        "runtime-preflight",
        &BTreeMap::new(),
    )
    .context("container runtime preflight failed before tool acquisition")?;
    Ok((host, observed))
}

pub(super) fn portable_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    value.strip_prefix(r"\\?\").unwrap_or(&value).to_owned()
}

pub(super) fn runtime_environment() -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([("LANG".into(), "C".into()), ("LC_ALL".into(), "C".into())]);
    if cfg!(windows) {
        if let Ok(root) = std::env::var("SYSTEMROOT") {
            env.insert("PATH".into(), format!("{root}\\System32;{root}"));
            env.insert("SYSTEMROOT".into(), root);
        }
    } else {
        env.insert("PATH".into(), "/usr/bin:/bin".into());
    }
    for k in ["TEMP", "TMP", "TMPDIR"] {
        if let Ok(v) = std::env::var(k) {
            env.insert(k.into(), v);
        }
    }
    env
}

pub(super) fn cmake_search_dirs(profile: &Profile) -> Vec<PathBuf> {
    if profile.os == "windows"
        && let Environment::NativeSdk { sdk, .. } = &profile.environment
    {
        return sdk
            .environment
            .get("LIB")
            .into_iter()
            .flat_map(|value| value.split(';'))
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .collect();
    }
    vec![]
}
