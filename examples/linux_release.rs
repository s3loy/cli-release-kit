//! Package a prebuilt GNU/Linux relship distribution without executing its binaries.
//! Runtime and package-manager acceptance run separately on the final artifacts.
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use relship::{
    archive::{self, Content},
    cohort::io,
    compatibility::{self, Architecture, BinaryObservation},
    delivery::{
        inspect,
        model::{Format, PayloadEntry, PayloadManifest},
        native,
    },
    distribution::linux_spec::{BASELINE, DOCUMENTS, PROGRAMS, VERSION, build_epoch, package_spec},
    source,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    num::NonZeroU32,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(about = "Package and inspect a staged Linux relship build")]
struct Args {
    /// Flat directory with both programs, release documents and BUILD-INFO.txt.
    #[arg(long)]
    payload: PathBuf,
    /// x86_64-unknown-linux-gnu or aarch64-unknown-linux-gnu.
    #[arg(long, value_parser = target_arch)]
    target: Architecture,
    /// New directory under an existing parent for the three artifacts and report.
    #[arg(long)]
    output: PathBuf,
    /// Absolute path to the reviewed host nFPM executable.
    #[arg(long)]
    nfpm: PathBuf,
    /// Native package revision, independent of the Cargo version.
    #[arg(long)]
    revision: NonZeroU32,
}

fn target_arch(value: &str) -> Result<Architecture> {
    match value {
        "x86_64-unknown-linux-gnu" => Ok(Architecture::X86_64),
        "aarch64-unknown-linux-gnu" => Ok(Architecture::Aarch64),
        _ => bail!("expected x86_64-unknown-linux-gnu or aarch64-unknown-linux-gnu"),
    }
}

fn validate_abi(binary: &BinaryObservation) -> Result<()> {
    let loader = match binary.arch {
        Architecture::X86_64 => "/lib64/ld-linux-x86-64.so.2",
        Architecture::Aarch64 => "/lib/ld-linux-aarch64.so.1",
    };
    ensure!(
        binary.interpreter.as_deref() == Some(loader),
        "expected GNU/Linux interpreter {loader}"
    );
    // Match the base system libraries accepted by the qualified Linux profile.
    let allowed = [
        "libc.so.6",
        "libpthread.so.0",
        "libdl.so.2",
        "libm.so.6",
        "librt.so.1",
        "libutil.so.1",
        "libresolv.so.2",
        "libgcc_s.so.1",
        loader.rsplit('/').next().context("missing loader name")?,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    compatibility::validate_linux_abi(binary, BASELINE, &allowed)
}

fn read_payload(root: &Path) -> Result<BTreeMap<String, Content>> {
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        "expected a payload directory"
    );
    let mut files = BTreeMap::new();
    let mut remaining = archive::CONTENT_LIMIT;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF8 payload entry"))?;
        let executable = PROGRAMS.contains(&name.as_str());
        ensure!(
            executable || DOCUMENTS.contains(&name.as_str()),
            "unexpected payload file: {name}"
        );
        let meta = fs::symlink_metadata(entry.path())?;
        ensure!(
            meta.is_file() && meta.len() > 0 && meta.len() <= remaining,
            "invalid payload file: {name}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(meta.nlink() == 1, "hardlinked payload file: {name}");
            ensure!(
                meta.mode() & 0o7777 == if executable { 0o755 } else { 0o644 },
                "unexpected file mode: {name}"
            );
        }
        let mut bytes = Vec::new();
        fs::File::open(entry.path())?
            .take(meta.len() + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 == meta.len(),
            "payload changed while reading {name}"
        );
        remaining -= meta.len();
        files.insert(name, Content { bytes, executable });
    }
    for name in PROGRAMS.into_iter().chain(DOCUMENTS) {
        ensure!(files.contains_key(name), "missing payload file: {name}");
    }
    Ok(files)
}

fn package(args: Args) -> Result<()> {
    ensure!(
        args.nfpm.is_absolute(),
        "--nfpm requires an absolute executable path"
    );
    let output = io::guard_output(&args.payload, &args.output)?;
    let target = format!("{}-unknown-linux-gnu", args.target.name());
    let revision = args.revision.get();
    let files = read_payload(&args.payload)?;
    let mut manifest = PayloadManifest::new();
    let mut binaries = BTreeMap::new();
    for (name, content) in &files {
        let sha256 = if content.executable {
            let observed = compatibility::inspect_bytes(&content.bytes, "linux", args.target)
                .with_context(|| format!("inspect {name}"))?;
            validate_abi(&observed).with_context(|| format!("check {name} ABI"))?;
            let hash = observed.sha256.clone();
            binaries.insert(name.clone(), observed);
            hash
        } else {
            source::digest(&content.bytes)
        };
        manifest.insert(
            name.clone(),
            PayloadEntry {
                size: content.bytes.len() as u64,
                sha256,
                mode: if content.executable { 0o755 } else { 0o644 },
            },
        );
    }
    let epoch = build_epoch(&files["BUILD-INFO.txt"].bytes, &target, revision, &manifest)?;
    let tool = native::resolve_nfpm(Some(&args.nfpm))?;
    let work = tempfile::tempdir_in(output.parent().context("missing output parent")?)?;
    let stem = format!("relship-{VERSION}-{target}");
    let archive_path = work.path().join(format!("{stem}.tar.gz"));
    let members = files
        .into_iter()
        .map(|(name, file)| (format!("{stem}/{name}"), file))
        .collect();
    archive::write(&archive_path, &members)?;
    archive::validate(&archive_path, &members)?;
    for format in [Format::Deb, Format::Rpm] {
        let spec = package_spec(format, args.target, revision, epoch)?;
        let path = work.path().join(&spec.filename);
        let inspection = native::package(&spec, &args.payload, &manifest, &tool, &path)?;
        ensure!(
            inspect::inspect(&spec, &path, &manifest)? == inspection,
            "native package changed after inspection"
        );
    }
    let artifacts = io::inventory(work.path())?;
    io::write_json_atomic(
        &work.path().join("package-report.json"),
        &json!({
            "schema": 1,
            "version": VERSION,
            "target": target,
            "arch": args.target,
            "revision": revision,
            "glibc_baseline": BASELINE,
            "nfpm": {"version": tool.version, "sha256": tool.sha256},
            "binaries": binaries,
            "payload": manifest,
            "artifacts": artifacts,
            "publication_ready": false,
        }),
    )?;
    // Reserve a fresh name after every artifact passes inspection. A pre-existing
    // directory, even an empty one, must never be replaced.
    io::fresh_directory(&output)?;
    fs::rename(work.path(), &output).context("publish inspected package directory")?;
    println!("{}", output.join("package-report.json").display());
    Ok(())
}

fn main() -> Result<()> {
    package(Args::parse())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_and_revision_match_the_native_architecture_and_package_metadata() -> Result<()> {
        assert!(target_arch("x86_64-unknown-linux-musl").is_err());
        for (cpu, deb_arch) in [("aarch64", "arm64"), ("x86_64", "amd64")] {
            let arch = target_arch(&format!("{cpu}-unknown-linux-gnu"))?;
            let deb = package_spec(Format::Deb, arch, 2, 42)?;
            let rpm = package_spec(Format::Rpm, arch, 2, 42)?;
            assert_eq!(deb.filename, format!("relship_{VERSION}-2_{deb_arch}.deb"));
            assert_eq!(deb.metadata.arch, deb_arch);
            assert_eq!(deb.native_version, Some(format!("{VERSION}-2")));
            assert_eq!(rpm.filename, format!("relship-{VERSION}-2.{cpu}.rpm"));
            assert_eq!(rpm.metadata.arch, cpu);
            assert_eq!(rpm.native_version.as_deref(), Some(VERSION));
            assert_eq!(rpm.metadata.release, 2);
            assert_eq!(rpm.install, deb.install);
            assert_eq!(rpm.install.len(), 8);
            assert_eq!(rpm.install[1].destination, "usr/bin/relship-lab");
            assert_eq!(
                rpm.install[2].destination,
                "usr/share/licenses/relship/LICENSE"
            );
        }
        Ok(())
    }

    #[test]
    fn abi_rejects_a_different_loader_newer_glibc_and_non_base_libraries() {
        let mut binary = BinaryObservation {
            format: "elf".into(),
            arch: Architecture::Aarch64,
            machine: 183,
            interpreter: Some("/lib/ld-linux-aarch64.so.1".into()),
            needed: vec!["libc.so.6".into()],
            required_versions: vec![compatibility::RequiredVersion {
                library: "libc.so.6".into(),
                name: "GLIBC_2.17".into(),
            }],
            provided_versions: vec![],
            minimum_os: None,
            sdk_version: None,
            has_search_path: false,
            has_dynamic_plugins: false,
            sha256: String::new(),
        };
        validate_abi(&binary).unwrap();
        binary.required_versions[0].name = "GLIBC_2.18".into();
        assert!(validate_abi(&binary).is_err());
        binary.required_versions.clear();
        binary.interpreter = Some("/lib64/ld-linux-x86-64.so.2".into());
        assert!(validate_abi(&binary).is_err());
        binary.arch = Architecture::X86_64;
        binary.machine = 62;
        validate_abi(&binary).unwrap();
        binary.needed.push("libextra.so".into());
        assert!(validate_abi(&binary).is_err());
    }

    #[test]
    fn build_info_binds_revision_target_and_both_binaries() {
        let manifest = PROGRAMS
            .into_iter()
            .map(|name| {
                (
                    name.into(),
                    PayloadEntry {
                        size: 1,
                        sha256: source::digest(name.as_bytes()),
                        mode: 0o755,
                    },
                )
            })
            .collect::<PayloadManifest>();
        let target = "aarch64-unknown-linux-gnu";
        let good = format!(
            "version={VERSION}\ntarget={target}\npackage_revision=2\nsource_epoch=42\nrelship_sha256={}\nrelship_lab_sha256={}\n",
            manifest["relship"].sha256, manifest["relship-lab"].sha256
        );
        assert_eq!(
            build_epoch(good.as_bytes(), target, 2, &manifest).unwrap(),
            42
        );
        assert!(build_epoch(good.as_bytes(), target, 1, &manifest).is_err());
        assert!(build_epoch(good.as_bytes(), "x86_64-unknown-linux-gnu", 2, &manifest).is_err());
        for invalid in [
            format!("{good}package_revision=2\n"),
            good.replace(&manifest["relship"].sha256, "changed"),
            good.replace(&manifest["relship-lab"].sha256, "changed"),
        ] {
            assert!(build_epoch(invalid.as_bytes(), target, 2, &manifest).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_expected_flat_regular_files_are_accepted() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for name in PROGRAMS.into_iter().chain(DOCUMENTS) {
            let file = root.join(name);
            fs::write(&file, name)?;
            let mode = if PROGRAMS.contains(&name) {
                0o755
            } else {
                0o644
            };
            fs::set_permissions(file, fs::Permissions::from_mode(mode))?;
        }
        read_payload(root)?;
        fs::remove_file(root.join("README.md"))?;
        assert!(read_payload(root).is_err());
        symlink("LICENSE", root.join("README.md"))?;
        assert!(read_payload(root).is_err());
        fs::remove_file(root.join("README.md"))?;
        fs::hard_link(root.join("LICENSE"), root.join("README.md"))?;
        assert!(read_payload(root).is_err());
        fs::remove_file(root.join("README.md"))?;
        fs::copy(root.join("LICENSE"), root.join("README.md"))?;
        fs::create_dir(root.join("extra"))?;
        assert!(read_payload(root).is_err());
        Ok(())
    }
}
