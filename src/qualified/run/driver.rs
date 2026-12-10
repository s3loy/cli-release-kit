use super::support::{private, runtime_environment};
use super::*;

pub(super) struct Driver<'a> {
    pub(super) source: PathBuf,
    pub(super) work: PathBuf,
    pub(super) payload: PathBuf,
    pub(super) owned: PathBuf,
    pub(super) inputs: BTreeMap<String, PathBuf>,
    pub(super) container: Option<(ImagePin, HostIdentity, ContainerImageObservation)>,
    pub(super) env: BTreeMap<String, String>,
    pub(super) timeout: u64,
    pub(super) logs: PathBuf,
    pub(super) product: &'a Product,
    pub(super) context: BTreeMap<String, String>,
}
impl Driver<'_> {
    pub(super) fn text(&self, value: &str) -> String {
        let guest = self.container.is_some();
        let project = if guest {
            PathBuf::from("/source")
        } else {
            self.source.clone()
        };
        let product = if self.product.directory == "." {
            project.clone()
        } else {
            project.join(&self.product.directory)
        };
        let work = if guest {
            PathBuf::from("/work")
        } else {
            self.work.clone()
        };
        let payload = if guest {
            PathBuf::from("/payload")
        } else {
            self.payload.clone()
        };
        let mut s = value.to_owned();
        for (name, replacement) in &self.context {
            s = s.replace(&format!("{{{name}}}"), replacement);
        }
        let mut s = s
            .replace("{project}", &project.to_string_lossy())
            .replace("{product}", &product.to_string_lossy())
            .replace("{work}", &work.to_string_lossy())
            .replace("{archive}", &payload.to_string_lossy())
            .replace(
                "{binary}",
                &payload
                    .join(format!(
                        "{}{}",
                        self.product.binaries[0],
                        if std::env::consts::OS == "windows" {
                            ".exe"
                        } else {
                            ""
                        }
                    ))
                    .to_string_lossy(),
            );
        for (name, path) in &self.inputs {
            s = s.replace(
                &format!("{{input:{name}}}"),
                &if guest {
                    format!("/inputs/{name}")
                } else {
                    path.to_string_lossy().into_owned()
                },
            );
        }
        s
    }
    pub(super) fn run(
        &self,
        args: &[String],
        label: &str,
        extra: &BTreeMap<String, String>,
    ) -> Result<String> {
        let args = args.iter().map(|s| self.text(s)).collect::<Vec<_>>();
        let mut env = self
            .env
            .iter()
            .map(|(k, v)| (k.clone(), self.text(v)))
            .collect::<BTreeMap<_, _>>();
        for (name, path) in &self.inputs {
            env.insert(
                format!("KIT_INPUT_{}", name.to_ascii_uppercase().replace('-', "_")),
                if self.container.is_some() {
                    format!("/inputs/{name}")
                } else {
                    path.to_string_lossy().into_owned()
                },
            );
        }
        env.extend(extra.iter().map(|(k, v)| (k.clone(), self.text(v))));
        env.extend([
            ("KIT_PROJECT_DIR".into(), self.text("{project}")),
            ("KIT_PRODUCT_DIR".into(), self.text("{product}")),
            ("KIT_ARCHIVE_DIR".into(), self.text("{archive}")),
            ("KIT_BINARY".into(), self.text("{binary}")),
        ]);
        let cwd = if self.container.is_none() {
            self.source.join(&self.product.directory)
        } else {
            self.source.clone()
        };
        let mut commands = process::Commands::new(&cwd, &self.logs, self.timeout)?;
        if let Some((image, host, observed)) = &self.container {
            let mut argv = vec!["env".into()];
            argv.extend(env.into_iter().map(|(k, v)| format!("{k}={v}")));
            argv.extend(args);
            #[cfg(unix)]
            let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
            #[cfg(not(unix))]
            let (uid, gid) = (1, 1);
            let req = ContainerRequest {
                image: image.clone(),
                arch: host.arch,
                source: self.source.clone(),
                owned_root: self.owned.clone(),
                work: self.work.clone(),
                output: self.payload.clone(),
                inputs: self
                    .inputs
                    .iter()
                    .map(|(name, path)| ReadOnlyMount {
                        source: path.clone(),
                        destination: format!("/inputs/{name}"),
                    })
                    .collect(),
                uid,
                gid,
                memory_mib: 4096,
                cpus: 2,
                pids_limit: 512,
                argv,
            };
            req.run(&mut commands, label, host, observed)
        } else {
            for name in ["SYSTEMROOT", "COMSPEC", "PATHEXT", "TEMP", "TMP", "TMPDIR"] {
                if let Ok(value) = std::env::var(name) {
                    env.entry(name.into()).or_insert(value);
                }
            }
            commands.run_exact(&args, label, &env)
        }
    }
}
pub(super) fn bootstrap(
    driver: &mut Driver<'_>,
    kind: &str,
    native: Option<&crate::qualified::toolchain::NativeToolchain>,
    compiler_version: Option<&str>,
) -> Result<()> {
    if let Some((_, container_host, _)) = &driver.container {
        let container_arch = container_host.arch;
        driver.env.insert("PATH".into(),"/work/sdk/bin:/inputs/go/bin:/inputs/cmake/bin:/opt/rh/devtoolset-10/root/usr/bin:/usr/local/bin:/usr/bin:/bin".into());
        driver.env.insert("LD_LIBRARY_PATH".into(),"/opt/rh/devtoolset-10/root/usr/lib64:/opt/rh/devtoolset-10/root/usr/lib:/usr/local/lib64".into());
        if kind != "go" {
            let arch = container_arch;
            for (i, mut command) in crate::compatibility::perl::bootstrap_commands(arch)?
                .into_iter()
                .enumerate()
            {
                command[0] = "/opt/python/cp311-cp311/bin/python3".into();
                driver.run(&command, &format!("perl-sdk-{i}"), &BTreeMap::new())?;
            }
            driver.env.extend(crate::compatibility::perl::environment());
        }
        if kind == "rust" {
            for name in ["rustc", "cargo", "rust-std"] {
                ensure!(
                    driver.inputs.contains_key(name),
                    "missing pinned Rust component {name}"
                );
                driver.run(
                    &[
                        "sh".into(),
                        format!("/inputs/{name}/install.sh"),
                        "--prefix=/work/sdk".into(),
                        "--disable-ldconfig".into(),
                    ],
                    &format!("install-{name}"),
                    &BTreeMap::new(),
                )?;
            }
            let registry = driver.source.parent().unwrap().join("registry");
            private(&registry)?;
            let cargo = driver.work.join("sdk/bin/cargo");
            let env = BTreeMap::from([
                ("CARGO_HOME".into(), registry.to_string_lossy().into_owned()),
                (
                    "RUSTUP_TOOLCHAIN".into(),
                    compiler_version
                        .context("missing Rust compiler version")?
                        .into(),
                ),
            ]);
            let cwd = driver.source.join(&driver.product.directory);
            process::Commands::new(&cwd, &driver.logs, driver.timeout)?.run(
                &[
                    cargo.to_string_lossy().into_owned(),
                    "fetch".into(),
                    "--locked".into(),
                ],
                "fetch-locked",
                &env,
            )?;
            driver.inputs.insert("cargo-registry".into(), registry);
            driver.run(
                &[
                    "cp".into(),
                    "-R".into(),
                    "/inputs/cargo-registry".into(),
                    "/work/cargo-home".into(),
                ],
                "stage-registry",
                &BTreeMap::new(),
            )?;
            driver.env.extend([
                ("CARGO_HOME".into(), "/work/cargo-home".into()),
                ("CARGO_NET_OFFLINE".into(), "true".into()),
                ("RUSTC".into(), "/work/sdk/bin/rustc".into()),
            ]);
        }
    }
    if kind == "rust" && driver.container.is_none() {
        let cargo_home = driver.work.join("cargo-home");
        private(&cargo_home)?;
        driver.env.insert(
            "CARGO_HOME".into(),
            cargo_home.to_string_lossy().into_owned(),
        );
        let native = native.context("missing pinned native Cargo executable")?;
        let mut args = vec![native.program.clone(), "fetch".into(), "--locked".into()];
        args.extend(native.arguments.clone());
        driver.run(&args, "fetch-locked", &BTreeMap::new())?;
        driver.env.insert("CARGO_NET_OFFLINE".into(), "true".into());
    }
    if kind == "go" {
        let guest = driver.container.is_some();
        let modules = driver
            .source
            .parent()
            .context("source checkout lacks parent")?
            .join("go-modules");
        let cache = driver.work.join("go-cache");
        let gopath = driver.work.join("go-path");
        private(&modules)?;
        private(&cache)?;
        private(&gopath)?;
        let program = if guest {
            driver
                .inputs
                .get("go")
                .context("missing pinned Go archive")?
                .join("bin/go")
        } else {
            PathBuf::from(
                &native
                    .context("missing pinned native Go executable")?
                    .program,
            )
        };
        let goroot = program
            .parent()
            .and_then(Path::parent)
            .context("Go executable lacks SDK prefix")?;
        let mut env = if guest {
            runtime_environment()
        } else {
            driver
                .env
                .iter()
                .map(|(k, v)| (k.clone(), driver.text(v)))
                .collect()
        };
        env.extend([
            ("GOROOT".into(), goroot.to_string_lossy().into_owned()),
            ("GOTOOLCHAIN".into(), "local".into()),
            ("CGO_ENABLED".into(), "0".into()),
            ("GOMODCACHE".into(), modules.to_string_lossy().into_owned()),
            ("GOCACHE".into(), cache.to_string_lossy().into_owned()),
            ("GOPATH".into(), gopath.to_string_lossy().into_owned()),
            ("GOPROXY".into(), "https://proxy.golang.org".into()),
            ("GOSUMDB".into(), "sum.golang.org".into()),
        ]);
        process::Commands::new(
            &driver.source.join(&driver.product.directory),
            &driver.logs,
            driver.timeout,
        )?
        .run_exact(
            &[
                program.to_string_lossy().into_owned(),
                "mod".into(),
                "download".into(),
            ],
            "fetch-go-modules",
            &env,
        )?;
        driver.env.extend(env.into_iter().filter(|(k, _)| {
            matches!(
                k.as_str(),
                "GOROOT" | "GOTOOLCHAIN" | "CGO_ENABLED" | "GOMODCACHE" | "GOCACHE" | "GOPATH"
            )
        }));
        if guest {
            driver.inputs.insert("go-modules".into(), modules);
            driver.env.extend([
                ("GOROOT".into(), "/inputs/go".into()),
                ("GOMODCACHE".into(), "/inputs/go-modules".into()),
                ("GOCACHE".into(), "/work/go-cache".into()),
                ("GOPATH".into(), "/work/go-path".into()),
            ]);
        }
        driver.env.extend([
            ("GOPROXY".into(), "off".into()),
            ("GOSUMDB".into(), "off".into()),
        ]);
    }
    Ok(())
}
