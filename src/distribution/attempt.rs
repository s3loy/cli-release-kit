//! Read the exact outputs selected by the corresponding offline verifier.
//! A complete worker assignment can still be only part of the release plan.
use super::Artifact;
use crate::{
    archive, cohort,
    cohort::io::read_json,
    config::safe_join,
    delivery,
    delivery::model::{PackageSpec, PayloadEntry, PayloadManifest},
    model, plan, qualified, source, v2, v5, verify,
};
use anyhow::{Context, Result, bail, ensure};
use std::{fs, path::Path};

#[derive(serde::Deserialize)]
struct Header {
    schema: u32,
}

pub fn inspect(project: &Path, attempt: &Path, policy: Option<&Path>) -> Result<Vec<Artifact>> {
    let dir = attempt.canonicalize().context("find release attempt")?;
    let path = safe_join(&dir, "plan.json")?;
    let Header { schema } = read_json(&path)?;
    let collection = safe_join(&dir, "collection.json")?.try_exists()?;
    if collection {
        ensure!(
            matches!(schema, 3..=5),
            "unexpected collection for protocol {schema}"
        );
        ensure!(
            policy.is_some(),
            "collection verification requires --policy"
        );
    } else {
        ensure!(policy.is_none(), "--policy requires a merged collection");
    }

    // Protocol 6 retains enough evidence to verify after relocation without Git.
    let root = if schema == qualified::model::SCHEMA {
        project.to_path_buf()
    } else {
        source::root(project)?
    };
    let artifacts = match schema {
        model::SCHEMA => stable(&root, &dir, &path),
        v2::model::SCHEMA => multilang(&root, &dir, &path),
        cohort::model::SCHEMA => worker_archives(&root, &dir, &path, policy),
        delivery::model::SCHEMA => delivery_packages(&root, &dir, &path, policy),
        v5::model::SCHEMA => catalog_packages(&root, &dir, &path, policy),
        qualified::model::SCHEMA => qualified_packages(&dir, &path),
        _ => bail!("unsupported release plan protocol {schema}"),
    }?;
    ensure!(!artifacts.is_empty(), "verified plan has no artifacts");
    Ok(artifacts)
}

struct Product<'a> {
    id: &'a str,
    version: &'a str,
    target: String,
    arch: &'a str,
    commit: &'a str,
}

fn archive_row(
    directory: &Path,
    name: &str,
    sha256: &str,
    product: Product<'_>,
    evidence: &str,
) -> Result<Artifact> {
    let path = safe_join(directory, name)?;
    // Older archive receipts contain digests and executable flags, but no sizes.
    // Reuse the bounded reader and check that we still have the verified bytes.
    let files = archive::inspect(&path)?
        .into_iter()
        .map(|(path, content)| {
            (
                path,
                PayloadEntry {
                    size: content.bytes.len() as u64,
                    sha256: source::digest(&content.bytes),
                    mode: if content.executable { 0o755 } else { 0o644 },
                },
            )
        })
        .collect();
    ensure!(
        source::file_digest(&path)? == sha256,
        "verified archive changed: {name}"
    );
    let format = if name.ends_with(".tar.gz") {
        "tar.gz"
    } else {
        "zip"
    };
    Ok(Artifact {
        name: name.to_owned(),
        product: product.id.to_owned(),
        version: product.version.to_owned(),
        revision: None,
        target: product.target,
        arch: product.arch.to_owned(),
        format: format.into(),
        size: fs::symlink_metadata(&path)?.len(),
        sha256: sha256.to_owned(),
        files,
        source_id: product.commit.to_owned(),
        evidence: evidence.into(),
        checks: vec!["Archive members and checksums".into()],
        emulated: None,
    })
}

fn stable(root: &Path, dir: &Path, path: &Path) -> Result<Vec<Artifact>> {
    let receipt = verify::verify(root, dir)?;
    let plan = plan::load(path)?;
    ensure!(plan::id(&plan)? == receipt.plan_id, "verified plan changed");
    let verified = safe_join(dir, "verified")?;
    let mut rows = Vec::new();
    for file in receipt.artifacts {
        let output = plan
            .outputs
            .iter()
            .find(|o| o.filename == file.filename)
            .context("missing verified output")?;
        let product = plan
            .products
            .iter()
            .find(|p| p.package == output.product)
            .context("missing verified product")?;
        let info = Product {
            id: &output.product,
            version: &product.version,
            target: output.target.clone(),
            arch: output
                .target
                .split_once('-')
                .context("invalid Rust target")?
                .0,
            commit: &plan.source.commit,
        };
        rows.push(archive_row(
            &verified,
            &file.filename,
            &file.sha256,
            info,
            "Schema 1 verified",
        )?);
    }
    Ok(rows)
}

fn unit_product<'a>(
    unit: &v2::model::Unit,
    config: &'a v2::model::Config,
    resolved: &'a [v2::model::Resolution],
    commit: &'a str,
) -> Result<Product<'a>> {
    let target = config
        .targets
        .get(unit.target)
        .context("missing unit target")?;
    Ok(Product {
        id: &config
            .products
            .get(unit.product)
            .context("missing unit product")?
            .id,
        version: &resolved
            .get(unit.product)
            .context("missing product version")?
            .version,
        target: target.key(),
        arch: &target.arch,
        commit,
    })
}

fn multilang(root: &Path, dir: &Path, path: &Path) -> Result<Vec<Artifact>> {
    let receipt = v2::run::verify(root, dir)?;
    let plan = v2::plan::load(path)?;
    ensure!(
        v2::plan::id(&plan)? == receipt.plan_id,
        "verified plan changed"
    );
    let verified = safe_join(dir, "verified")?;
    let mut rows = Vec::new();
    for file in receipt.artifacts {
        let unit = plan
            .units
            .iter()
            .find(|u| u.filename == file.filename)
            .context("missing verified unit")?;
        let info = unit_product(unit, &plan.config, &plan.resolved, &plan.source.commit)?;
        rows.push(archive_row(
            &verified,
            &file.filename,
            &file.sha256,
            info,
            "Schema 2 verified",
        )?);
    }
    Ok(rows)
}

fn worker_archives(
    root: &Path,
    dir: &Path,
    path: &Path,
    policy: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let plan = cohort::plan::load(path)?;
    let id = cohort::plan::id(&plan)?;
    let mut rows = Vec::new();
    let product = |index: usize| {
        let unit = plan.units.get(index).context("missing worker unit")?;
        unit_product(unit, &plan.config, &plan.resolved, &plan.source.commit)
    };
    if let Some(policy) = policy {
        let policy = cohort::crypto::load_policy(policy)?;
        let collection = cohort::bundle::verify_collection(root, dir, &policy)?;
        ensure!(id == collection.plan_id, "verified plan changed");
        let verified = safe_join(dir, "verified")?;
        for item in collection.selections {
            rows.push(archive_row(
                &verified,
                &item.filename,
                &item.sha256,
                product(item.unit)?,
                "Protocol 3 policy-authorized collection",
            )?);
        }
    } else {
        let receipt = cohort::run::verify_run(root, dir)?;
        ensure!(id == receipt.plan_id, "verified plan changed");
        ensure!(
            receipt.status == "complete" && receipt.units.len() == plan.units.len(),
            "report requires a complete runtime-checked plan"
        );
        for (index, record_id) in receipt.units {
            let unit = safe_join(dir, &format!("units/{index}"))?;
            let record: cohort::model::UnitRecord = read_json(&safe_join(&unit, "unit.json")?)?;
            ensure!(
                cohort::crypto::unit_id(&record)? == record_id,
                "verified unit changed"
            );
            rows.push(archive_row(
                &unit,
                &record.artifact.filename,
                &record.artifact.sha256,
                product(index)?,
                "Protocol 3 local worker",
            )?);
        }
    }
    Ok(rows)
}

// Keep the verified record identity, not just the filename. For merged
// collections the package record is in the selected witness bundle.
struct Selection {
    index: usize,
    record_id: String,
    bundle: Option<String>,
}

impl Selection {
    fn path(&self, dir: &Path) -> Result<std::path::PathBuf> {
        let relative = format!("packages/{}/package.json", self.index);
        match &self.bundle {
            Some(id) => safe_join(dir, &format!("results/{id}/{relative}")),
            None => safe_join(dir, &relative),
        }
    }

    fn local(packages: std::collections::BTreeMap<usize, String>) -> Vec<Self> {
        packages
            .into_iter()
            .map(|(index, record_id)| Self {
                index,
                record_id,
                bundle: None,
            })
            .collect()
    }
}

struct Package {
    size: u64,
    sha256: String,
    files: PayloadManifest,
}

fn package_row(
    spec: &PackageSpec,
    product: Product<'_>,
    record: Package,
    evidence: &str,
) -> Artifact {
    Artifact {
        name: spec.filename.clone(),
        product: product.id.to_owned(),
        version: product.version.to_owned(),
        revision: spec.format.is_native().then_some(spec.metadata.release),
        target: product.target,
        arch: product.arch.to_owned(),
        format: spec.format.name().into(),
        size: record.size,
        sha256: record.sha256,
        files: record.files,
        source_id: product.commit.to_owned(),
        evidence: evidence.to_owned(),
        checks: vec!["Package inventory and checksums".into()],
        emulated: None,
    }
}

fn delivery_packages(
    root: &Path,
    dir: &Path,
    path: &Path,
    policy: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let plan = delivery::plan::load(path)?;
    let id = delivery::plan::id(&plan)?;
    let (selections, evidence) = if let Some(path) = policy {
        let policy = cohort::crypto::load_policy(path)?;
        let collection = delivery::bundle::verify_collection(root, dir, &policy)?;
        ensure!(collection.plan_id == id, "verified plan changed");
        let selected = collection
            .selections
            .into_iter()
            .map(|s| Selection {
                index: s.package,
                record_id: s.record_id,
                bundle: Some(s.bundle_id),
            })
            .collect();
        (selected, "Protocol 4 policy-authorized collection")
    } else {
        let receipt = delivery::run::verify_run(root, dir)?;
        ensure!(receipt.plan_id == id, "verified plan changed");
        ensure!(
            receipt.status == "complete" && receipt.packages.len() == plan.packages.len(),
            "report requires a complete runtime-checked plan"
        );
        (
            Selection::local(receipt.packages),
            "Protocol 4 local worker",
        )
    };
    let mut rows = Vec::new();
    for selection in selections {
        let spec = plan
            .packages
            .get(selection.index)
            .context("missing package")?;
        let build = plan
            .builds
            .get(spec.build)
            .context("missing package build")?;
        let target = plan
            .config
            .targets
            .get(build.target)
            .context("missing package target")?;
        let row: delivery::run::PackageRecord = read_json(&selection.path(dir)?)?;
        ensure!(
            delivery::proof::package_id(&row)? == selection.record_id,
            "verified package changed"
        );
        let product = Product {
            id: &plan
                .config
                .products
                .get(build.product)
                .context("missing product")?
                .id,
            version: &spec.metadata.version,
            target: target.key(),
            arch: &target.arch,
            commit: &plan.source.commit,
        };
        let package = Package {
            size: row.size,
            sha256: row.sha256,
            files: row.files,
        };
        rows.push(package_row(spec, product, package, evidence));
    }
    Ok(rows)
}

fn catalog_packages(
    root: &Path,
    dir: &Path,
    path: &Path,
    policy: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let plan = v5::plan::load(path)?;
    let id = v5::plan::id(&plan)?;
    let (selections, evidence) = if let Some(path) = policy {
        let policy = toml::from_str(&fs::read_to_string(path)?)?;
        let collection = v5::bundle::verify_collection(root, dir, &policy)?;
        ensure!(collection.plan_id == id, "verified plan changed");
        let selected = collection
            .selections
            .into_iter()
            .map(|s| Selection {
                index: s.package,
                record_id: s.record_id,
                bundle: Some(s.bundle_id),
            })
            .collect();
        (selected, "Protocol 5 policy-authorized collection")
    } else {
        let receipt = v5::run::verify_run(root, dir)?;
        ensure!(receipt.plan_id == id, "verified plan changed");
        ensure!(
            receipt.status == "complete" && receipt.packages.len() == plan.packages.len(),
            "report requires a complete runtime-checked plan"
        );
        (
            Selection::local(receipt.packages),
            "Protocol 5 local worker",
        )
    };
    let mut rows = Vec::new();
    for selection in selections {
        let spec = plan
            .packages
            .get(selection.index)
            .context("missing package")?;
        let build = plan
            .builds
            .get(spec.build)
            .context("missing package build")?;
        let target = plan
            .config
            .targets
            .get(build.target)
            .context("missing package target")?;
        let row: v5::run::PackageRecord = read_json(&selection.path(dir)?)?;
        ensure!(
            v5::proof::package_id(&row)? == selection.record_id,
            "verified package changed"
        );
        let product = Product {
            id: &plan
                .config
                .products
                .get(build.product)
                .context("missing product")?
                .id,
            version: &spec.metadata.version,
            target: target.id.clone(),
            arch: &build.descriptor.arch,
            commit: &plan.source.commit,
        };
        let package = Package {
            size: row.size,
            sha256: row.sha256,
            files: row.files,
        };
        let mut artifact = package_row(spec, product, package, evidence);
        artifact.emulated = Some(target.runtime.mode == v5::model::RuntimeMode::Emulated);
        rows.push(artifact);
    }
    Ok(rows)
}

fn qualified_packages(dir: &Path, path: &Path) -> Result<Vec<Artifact>> {
    let receipt = qualified::run::verify(dir, true)?;
    let plan = qualified::plan::load(path)?;
    ensure!(
        qualified::plan::id(&plan)? == receipt.plan_id,
        "verified plan changed"
    );
    ensure!(
        receipt.selected.len() == plan.builds.len()
            && receipt.packages.len() == plan.packages.len(),
        "report requires all planned builds and packages"
    );
    let mut rows = Vec::new();
    for (index, record) in receipt.packages {
        let spec = plan.packages.get(index).context("missing package")?;
        let build = plan
            .builds
            .get(spec.build)
            .context("missing package build")?;
        let payload = receipt
            .payloads
            .get(&spec.build)
            .context("missing package payload")?;
        let product = Product {
            id: &plan
                .config
                .products
                .get(build.product)
                .context("missing product")?
                .id,
            version: &spec.metadata.version,
            target: build.target.clone(),
            arch: build.profile.arch.name(),
            commit: &plan.source.commit,
        };
        let package = Package {
            size: record.size,
            sha256: record.sha256,
            files: delivery::inspect::expected_files(spec, &payload.files)?,
        };
        let mut row = package_row(spec, product, package, "Protocol 6 verified");
        row.checks.extend(
            plan.validations
                .iter()
                .filter(|v| v.package == index)
                .map(|v| format!("{} ({})", v.kind, v.environment)),
        );
        rows.push(row);
    }
    Ok(rows)
}
