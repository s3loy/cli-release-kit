use crate::{
    archive,
    config::safe_join,
    execute::{binary_name, checksum_text},
    model::{IMPLEMENTATION, Plan, Receipt, SCHEMA},
    source::{digest, file_digest},
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

pub fn verify(root: &Path, output: &Path) -> Result<Receipt> {
    let output = output.canonicalize()?;
    let plan: Plan = read_json(&safe_join(&output, "plan.json")?)?;
    let receipt: Receipt = read_json(&safe_join(&output, "receipt.json")?)?;
    crate::plan::validate_saved(root, &plan)?;
    ensure!(
        receipt.schema == SCHEMA && receipt.implementation == IMPLEMENTATION,
        "unsupported receipt schema or implementation"
    );
    ensure!(
        receipt.plan_id == plan.id,
        "receipt references a different plan"
    );
    ensure!(
        receipt.status == "verified" && receipt.error.is_none() && !receipt.publication_ready,
        "receipt is not a successful local verified result"
    );
    check_toolchain(&plan, &receipt, false)?;
    check_runtime(&plan, &receipt)?;
    let directory = safe_join(&output, "verified")?;
    ensure!(directory.is_dir(), "verified artifact selection is absent");
    check_artifacts(root, &plan, &receipt, &directory)?;
    Ok(receipt)
}

pub(crate) fn check_runtime(plan: &Plan, receipt: &Receipt) -> Result<()> {
    if let Some(completed) = &receipt.runtime_checks {
        let expected = plan
            .tasks
            .iter()
            .filter(|task| task.runtime)
            .map(|task| &task.id);
        ensure!(
            completed.iter().eq(expected),
            "completed runtime checks differ from plan"
        );
    } else {
        ensure!(
            plan.engine_source_id.is_none(),
            "receipt is missing completed runtime checks"
        );
    }
    Ok(())
}

pub(crate) fn check_toolchain(plan: &Plan, receipt: &Receipt, skip_runtime: bool) -> Result<()> {
    let tools = &receipt.toolchain;
    ensure!(
        tools.len() == 3 && tools.get("cargo").is_some_and(|s| !s.trim().is_empty()),
        "missing execution tool identities"
    );
    ensure!(
        tools
            .get("engine_sha256")
            .is_some_and(|s| crate::cohort::plan::is_digest(s)),
        "missing or invalid engine SHA-256"
    );
    let mut hosts = tools
        .get("rustc")
        .context("missing rustc identity")?
        .lines()
        .filter_map(|line| line.strip_prefix("host: "));
    let host = hosts.next().context("rustc did not identify its host")?;
    ensure!(
        !host.trim().is_empty() && hosts.next().is_none(),
        "invalid or ambiguous rustc host"
    );
    ensure!(
        skip_runtime || plan.config.targets.iter().all(|target| target == host),
        "cross-target execution requires a matching host; use --skip-runtime for build-only evidence"
    );
    Ok(())
}

pub(crate) fn check_artifacts(
    root: &Path,
    plan: &Plan,
    receipt: &Receipt,
    directory: &Path,
) -> Result<()> {
    let expected: BTreeSet<_> = plan
        .outputs
        .iter()
        .map(|output| output.filename.as_str())
        .collect();
    ensure!(
        expected.len() == plan.outputs.len(),
        "duplicate planned output"
    );
    let actual: BTreeSet<_> = receipt
        .artifacts
        .iter()
        .map(|artifact| artifact.filename.as_str())
        .collect();
    ensure!(
        actual.len() == receipt.artifacts.len() && actual == expected,
        "receipt artifact set differs from plan"
    );
    let mut remaining = expected;
    remaining.insert("SHA256SUMS");
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_file(),
            "non-regular artifact selection entry"
        );
        let name = entry.file_name();
        ensure!(
            remaining.remove(name.to_str().context("non-UTF8 artifact filename")?),
            "artifact directory has extra file: {name:?}"
        );
    }
    ensure!(
        remaining.is_empty(),
        "artifact directory has missing files: {remaining:?}"
    );
    let expected_checksums = checksum_text(&receipt.artifacts);
    let mut checksums = Vec::new();
    fs::File::open(safe_join(directory, "SHA256SUMS")?)?
        .take(expected_checksums.len() as u64 + 1)
        .read_to_end(&mut checksums)?;
    ensure!(
        checksums == expected_checksums.as_bytes(),
        "checksum coverage, order or bytes differ"
    );
    for artifact in &receipt.artifacts {
        let path = safe_join(directory, &artifact.filename)?;
        ensure!(
            fs::metadata(&path)?.len() <= archive::CONTENT_LIMIT,
            "archive file too large: {}",
            artifact.filename
        );
        ensure!(
            file_digest(&path)? == artifact.sha256,
            "archive digest changed: {}",
            artifact.filename
        );
        let content = archive::inspect(&path)?;
        ensure!(
            archive::members(&content) == artifact.members,
            "archive member digest, set or permissions differ from receipt"
        );
        let output = plan
            .outputs
            .iter()
            .find(|output| output.filename == artifact.filename)
            .context("unknown artifact")?;
        let product = plan
            .products
            .iter()
            .find(|product| product.package == output.product)
            .context("unknown product")?;
        let mut names = BTreeSet::new();
        for binary in &product.binaries {
            let name = binary_name(binary, &output.target);
            ensure!(
                content.get(&name).is_some_and(|item| item.executable),
                "archive binary missing or not executable: {name}"
            );
            names.insert(name);
        }
        for asset in &product.assets {
            ensure!(
                names.insert(asset.path.clone()),
                "duplicate member in independent content contract"
            );
            let item = content
                .get(&asset.path)
                .context("declared asset is absent")?;
            ensure!(
                !item.executable,
                "resource unexpectedly executable: {}",
                asset.path
            );
            if !crate::config::generated(&plan.config, &asset.source) {
                let source = safe_join(root, &asset.source)?;
                ensure!(
                    digest(&item.bytes) == file_digest(&source)?,
                    "archive resource bytes differ from tracked source: {}",
                    asset.path
                );
            }
        }
        ensure!(
            names == content.keys().cloned().collect(),
            "archive has extra or missing contract members"
        );
    }
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    crate::cohort::io::read_json(path)
}
