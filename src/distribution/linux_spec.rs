//! Shared layout for building and re-reading the relship Linux packages.
use crate::{
    compatibility::Architecture,
    delivery::{
        model::{
            BackendConstraint, Format, InstallMapping, NFPM_VERSION, PackageMetadata, PackageSpec,
            PayloadManifest,
        },
        native,
    },
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BASELINE: &str = "2.17";
pub const PROGRAMS: [&str; 2] = ["relship", "relship-lab"];
pub const DOCUMENTS: [&str; 6] = [
    "LICENSE",
    "README.md",
    "CHANGELOG.md",
    "SECURITY.md",
    "ARTIFACT-USAGE.md",
    "BUILD-INFO.txt",
];

pub fn build_epoch(
    info: &[u8],
    target: &str,
    revision: u32,
    manifest: &PayloadManifest,
) -> Result<u64> {
    let mut fields = BTreeMap::new();
    for line in std::str::from_utf8(info)?.lines() {
        let (key, value) = line
            .split_once('=')
            .context("invalid BUILD-INFO.txt field")?;
        ensure!(
            !key.is_empty() && fields.insert(key, value).is_none(),
            "duplicate or empty BUILD-INFO.txt key: {key}"
        );
    }
    for (key, expected) in [
        ("version", VERSION),
        ("target", target),
        ("package_revision", &revision.to_string()),
        (
            "relship_sha256",
            &manifest.get("relship").context("missing relship")?.sha256,
        ),
        (
            "relship_lab_sha256",
            &manifest
                .get("relship-lab")
                .context("missing relship-lab")?
                .sha256,
        ),
    ] {
        ensure!(
            fields.get(key) == Some(&expected),
            "BUILD-INFO.txt {key} does not match the package"
        );
    }
    fields
        .get("source_epoch")
        .context("missing source_epoch")?
        .parse()
        .context("invalid source_epoch")
}

pub fn package_spec(
    format: Format,
    arch: Architecture,
    revision: u32,
    epoch: u64,
) -> Result<PackageSpec> {
    let (package_arch, filename, dependencies) = match format {
        Format::Deb => {
            let deb_arch = match arch {
                Architecture::Aarch64 => "arm64",
                Architecture::X86_64 => "amd64",
            };
            (
                deb_arch,
                format!("relship_{VERSION}-{revision}_{deb_arch}.deb"),
                vec![
                    format!("libc6 (>= {BASELINE})"),
                    "libgcc-s1 | libgcc1".into(),
                ],
            )
        }
        Format::Rpm => (
            arch.name(),
            format!("relship-{VERSION}-{revision}.{}.rpm", arch.name()),
            vec![format!("glibc >= {BASELINE}"), "libgcc".into()],
        ),
        _ => bail!("only deb and rpm are native self-release formats"),
    };
    let install = PROGRAMS
        .into_iter()
        .chain(DOCUMENTS)
        .map(|name| InstallMapping {
            source: name.into(),
            destination: match name {
                "LICENSE" => "usr/share/licenses/relship/LICENSE".into(),
                _ if PROGRAMS.contains(&name) => format!("usr/bin/{name}"),
                _ => format!("usr/share/relship/{name}"),
            },
        })
        .collect();
    Ok(PackageSpec {
        id: filename.clone(),
        build: 0,
        format,
        filename,
        metadata: PackageMetadata {
            name: env!("CARGO_PKG_NAME").into(),
            version: VERSION.into(),
            release: revision,
            arch: package_arch.into(),
            description: Some(env!("CARGO_PKG_DESCRIPTION").into()),
            license: Some(env!("CARGO_PKG_LICENSE").into()),
            maintainer: Some("relship maintainers".into()),
            homepage: Some(env!("CARGO_PKG_HOMEPAGE").into()),
            dependencies,
        },
        native_version: Some(native::version_for(format, VERSION, revision)?),
        install,
        source_epoch: epoch,
        backend: Some(BackendConstraint {
            name: "nfpm".into(),
            version: NFPM_VERSION.into(),
        }),
    })
}
