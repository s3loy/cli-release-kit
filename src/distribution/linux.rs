//! Read only the selected candidate from each Linux rehearsal. Re-check the three
//! package bodies and the recorded runtime logs without executing a single file.
use super::{
    Artifact,
    linux_spec::{BASELINE, DOCUMENTS, PROGRAMS, VERSION, build_epoch, package_spec},
};
use crate::{
    archive,
    cohort::{io, model::FileEntry, plan::is_digest},
    compatibility::{Architecture, images},
    delivery::{
        inspect,
        model::{Format, PayloadEntry, PayloadManifest},
    },
    source,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Inputs {
    arch: Architecture,
    target: String,
    platform: String,
    docker_server: String,
    cross_architecture: bool,
    version: String,
    revision: u32,
    source_snapshot_sha256: String,
    engine_source_id: String,
    epoch: u64,
    images: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Run {
    schema: u32,
    status: String,
    publication_ready: bool,
    inputs: Value,
    checks: Vec<Check>,
    packages: BTreeMap<String, Selection>,
}

#[derive(Deserialize)]
struct Selection {
    revision: u32,
    artifacts: BTreeMap<String, String>,
    payload: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Check {
    format: String,
    glibc: String,
    image: String,
    log_sha256: String,
    install_upgrade_remove: bool,
}

#[derive(Deserialize)]
struct Packages {
    schema: u32,
    version: String,
    revision: u32,
    arch: Architecture,
    target: String,
    glibc_baseline: String,
    publication_ready: bool,
    artifacts: BTreeMap<String, FileEntry>,
    payload: PayloadManifest,
}

fn check_images(arch: Architecture, recorded: &BTreeMap<String, String>) -> Result<()> {
    let pins = images(arch)?;
    ensure!(
        pins.len() == 4
            && recorded.len() == pins.len()
            && pins
                .iter()
                .all(|pin| recorded.get(&pin.name) == Some(&pin.reference)),
        "Linux build or runtime images differ from the pinned profile"
    );
    Ok(())
}

fn text(path: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && meta.len() <= io::JSON_LIMIT,
        "invalid log or checksum file"
    );
    Ok(fs::read_to_string(path)?)
}

fn check_log(
    dir: &Path,
    meta: &Inputs,
    check: &Check,
    kind: &str,
    libc: &str,
    candidate_sha256: &str,
    previous_sha256: &str,
) -> Result<String> {
    let image = format!("runtime{}", libc.replace('.', ""));
    ensure!(
        check.format == kind
            && check.glibc == libc
            && check.install_upgrade_remove == (kind != "archive")
            && meta.images.get(&image) == Some(&check.image),
        "inconsistent Linux runtime record"
    );
    let name = format!("check-{kind}-{libc}.log");
    let log = text(&dir.join(&name))?;
    ensure!(
        source::digest(log.as_bytes()) == check.log_sha256
            && log.lines().next_back() == Some(format!("RELSHIP_LINUX_ACCEPTED={kind}").as_str()),
        "changed or incomplete runtime log {name}"
    );
    // A matching log hash alone cannot distinguish two matrix entries or
    // revisions built from the same engine. Check the mounted bytes as well.
    let identity = format!(
        "RELSHIP_LINUX_RUNTIME={kind} arch={} glibc={libc} revision={} candidate_sha256={candidate_sha256} previous_sha256={previous_sha256}",
        meta.arch.name(),
        meta.revision,
    );
    let mut lines = log.lines().rev().skip(1);
    ensure!(
        lines.next() == Some(identity.as_str())
            && !lines.any(|line| line.starts_with("RELSHIP_LINUX_RUNTIME=")),
        "missing or conflicting runtime identity in {name}"
    );
    let mut expected = Vec::new();
    if kind == "archive" {
        expected.push("build-info".into());
    } else {
        let arch = if kind == "deb" {
            format!(
                "{} install ok installed",
                meta.arch.platform().trim_start_matches("linux/")
            )
        } else {
            meta.arch.name().to_owned()
        };
        for (action, revision) in [
            ("install", meta.revision),
            ("install", meta.revision - 1),
            ("upgrade", meta.revision),
        ] {
            expected.push(format!("{action} {kind} {VERSION}-{revision}"));
            expected.push(format!("Installed relship {VERSION}-{revision} {arch}"));
            expected.push("build-info".into());
            if revision == meta.revision {
                expected.push(format!("Removed {kind} and verified the unrelated file"));
            }
        }
    }
    let mut actual = Vec::new();
    let mut rest = log.as_str();
    for line in log.split_inclusive('\n') {
        rest = &rest[line.len()..];
        let line = line.trim_end();
        if line.starts_with("engine: ") {
            let value = Value::deserialize(&mut serde_json::Deserializer::from_str(rest))?;
            ensure!(
                line == format!("engine: relship/{VERSION}")
                    && value["version"] == VERSION
                    && value["package"] == "relship"
                    && value["schema"] == 1
                    && value["target"] == meta.target
                    && value["engine_source_id"] == meta.engine_source_id,
                "wrong build identity in {name}"
            );
            actual.push("build-info");
        } else if ["install ", "upgrade ", "Installed relship ", "Removed "]
            .iter()
            .any(|p| line.starts_with(p))
        {
            actual.push(line);
        }
    }
    ensure!(actual == expected, "missing lifecycle evidence in {name}");
    let system = match libc {
        "2.17" => "CentOS 7",
        "2.31" => "Ubuntu 20.04",
        _ => "Ubuntu 24.04",
    };
    let operation = if kind == "archive" {
        "extract and run"
    } else {
        "install, upgrade and remove"
    };
    Ok(format!("{system} · glibc {libc} · {operation}"))
}

// The previous packages need not be retained in a downloaded run. Both revisions
// use the same inputs and binaries. Only the revision line changes in the payload.
fn check_upgrade(
    meta: &Inputs,
    candidate: &Selection,
    previous: &Selection,
    info: &str,
) -> Result<()> {
    ensure!(
        previous.revision > 0
            && previous.revision.checked_add(1) == Some(candidate.revision)
            && previous.artifacts.len() == 3,
        "invalid Linux upgrade source revision or artifact count"
    );
    // build_epoch already checked that the candidate has a unique revision field.
    let prior_info = info.replacen(
        &format!("\npackage_revision={}\n", candidate.revision),
        &format!("\npackage_revision={}\n", previous.revision),
        1,
    );
    let mut expected = candidate.payload.clone();
    expected.insert(
        "BUILD-INFO.txt".into(),
        source::digest(prior_info.as_bytes()),
    );
    ensure!(
        prior_info != info && previous.payload == expected,
        "inconsistent Linux upgrade source payload"
    );
    for format in [Format::TarGz, Format::Deb, Format::Rpm] {
        let filename = |revision| -> Result<String> {
            if format == Format::TarGz {
                Ok(format!("relship-{VERSION}-{}.tar.gz", meta.target))
            } else {
                Ok(package_spec(format, meta.arch, revision, meta.epoch)?.filename)
            }
        };
        let old_name = filename(previous.revision)?;
        let current_name = filename(candidate.revision)?;
        let hash = previous
            .artifacts
            .get(&old_name)
            .context("missing Linux upgrade source artifact")?;
        ensure!(
            is_digest(hash)
                && candidate
                    .artifacts
                    .get(&current_name)
                    .is_some_and(|current| current != hash),
            "invalid or unchanged Linux upgrade source artifact {old_name}"
        );
    }
    Ok(())
}

fn read_archive(
    path: &Path,
    meta: &Inputs,
    manifest: &PayloadManifest,
    candidate: &Selection,
    previous: &Selection,
) -> Result<PayloadManifest> {
    let prefix = format!("relship-{VERSION}-{}/", meta.target);
    let files = archive::inspect(path)?;
    ensure!(
        files.len() == manifest.len() && files.len() == PROGRAMS.len() + DOCUMENTS.len(),
        "wrong archive file count"
    );
    let mut result = PayloadManifest::new();
    for name in PROGRAMS.into_iter().chain(DOCUMENTS) {
        let member = format!("{prefix}{name}");
        let content = files.get(&member).context("missing archive member")?;
        ensure!(
            content.executable == PROGRAMS.contains(&name),
            "wrong permission for {name}"
        );
        let entry = PayloadEntry {
            size: content.bytes.len() as u64,
            mode: if content.executable { 0o755 } else { 0o644 },
            sha256: source::digest(&content.bytes),
        };
        ensure!(
            manifest.get(name) == Some(&entry),
            "changed archive member {name}"
        );
        result.insert(member, entry);
    }
    let info = &files
        .get(&format!("{prefix}BUILD-INFO.txt"))
        .context("missing package identity")?
        .bytes;
    ensure!(
        build_epoch(info, &meta.target, meta.revision, manifest)? == meta.epoch,
        "wrong build epoch"
    );
    let fields = std::str::from_utf8(info)?;
    for field in [
        format!("engine_source_id={}", meta.engine_source_id),
        format!("source_snapshot_sha256={}", meta.source_snapshot_sha256),
        format!(
            "build_image={}",
            meta.images
                .get("build217")
                .context("missing Linux build image")?
        ),
        "publication_ready=false".to_owned(),
    ] {
        ensure!(
            fields.lines().any(|v| v == field),
            "wrong embedded source identity"
        );
    }
    check_upgrade(meta, candidate, previous, fields)?;
    Ok(result)
}

fn inspect_packages(
    directory: &Path,
    meta: &Inputs,
    run: &Run,
    logs: &Path,
) -> Result<Vec<Artifact>> {
    let report: Packages = io::read_json(&directory.join("package-report.json"))?;
    let selected = run.packages.get("candidate").context("missing candidate")?;
    let previous = run
        .packages
        .get("previous")
        .context("missing upgrade source")?;
    ensure!(
        report.schema == 1
            && !report.publication_ready
            && report.version == VERSION
            && report.arch == meta.arch
            && report.target == meta.target
            && report.revision == meta.revision
            && report.glibc_baseline == BASELINE
            && run.packages.len() == 2
            && selected.revision == meta.revision
            && selected.artifacts.len() == 3
            && report.artifacts.len() == 3
            && selected.payload.len() == report.payload.len()
            && report
                .payload
                .iter()
                .all(|(k, v)| selected.payload.get(k) == Some(&v.sha256)),
        "inconsistent Linux candidate identity or inventory"
    );

    let inventory = io::inventory(directory)?;
    ensure!(
        inventory.len() == 8 && fs::read_dir(directory)?.count() == 8,
        "missing or extra entry in selected Linux packages"
    );
    let mut sums = String::new();
    for (name, entry) in &report.artifacts {
        ensure!(
            inventory.get(name) == Some(entry)
                && selected.artifacts.get(name) == Some(&entry.sha256),
            "changed package {name}"
        );
        let sum = format!("{}  {name}\n", entry.sha256);
        let sidecar = format!("{name}.sha256");
        ensure!(
            inventory.contains_key(&sidecar) && text(&directory.join(sidecar))? == sum,
            "invalid checksum for {name}"
        );
        sums.push_str(&sum);
    }
    ensure!(
        text(&directory.join("SHA256SUMS"))? == sums,
        "incorrect Linux package checksums"
    );
    ensure!(run.checks.len() == 6, "incomplete Linux checks");
    let mut records = Vec::new();
    let mut checks = run.checks.iter();
    for (format, kind, runtimes) in [
        (Format::TarGz, "archive", &["2.17", "2.31", "2.39"][..]),
        (Format::Rpm, "rpm", &["2.17"][..]),
        (Format::Deb, "deb", &["2.31", "2.39"][..]),
    ] {
        let (name, files) = if format == Format::TarGz {
            let name = format!("relship-{VERSION}-{}.tar.gz", meta.target);
            let files = read_archive(
                &directory.join(&name),
                meta,
                &report.payload,
                selected,
                previous,
            )?;
            (name, files)
        } else {
            let spec = package_spec(format, meta.arch, meta.revision, meta.epoch)?;
            let checked =
                inspect::inspect(&spec, &directory.join(&spec.filename), &report.payload)?;
            (spec.filename, checked.files)
        };
        let file = report
            .artifacts
            .get(&name)
            .context("unexpected Linux package filename")?;
        let prior_digest = if format.is_native() {
            let prior = package_spec(format, meta.arch, previous.revision, meta.epoch)?;
            previous
                .artifacts
                .get(&prior.filename)
                .context("missing Linux upgrade source artifact")?
                .as_str()
        } else {
            "-"
        };
        let mut results = Vec::new();
        for libc in runtimes {
            results.push(check_log(
                logs,
                meta,
                checks.next().context("missing Linux check")?,
                kind,
                libc,
                &file.sha256,
                prior_digest,
            )?);
        }
        records.push(Artifact {
            name,
            product: "relship".into(),
            version: VERSION.into(),
            revision: format.is_native().then_some(meta.revision),
            target: meta.target.clone(),
            arch: meta.arch.name().into(),
            format: format.name().into(),
            size: file.size,
            sha256: file.sha256.clone(),
            files,
            source_id: meta.source_snapshot_sha256.clone(),
            evidence: "Linux rehearsal".into(),
            emulated: Some(meta.cross_architecture),
            checks: results,
        });
    }
    Ok(records)
}

pub(super) fn inspect(dirs: &[PathBuf]) -> Result<Vec<Artifact>> {
    ensure!(
        (1..=2).contains(&dirs.len()),
        "supply one Linux run per architecture"
    );
    let mut cpus = BTreeSet::new();
    let mut builds = BTreeSet::new();
    let mut artifacts = Vec::new();
    for dir in dirs {
        for subdir in ["", "logs", "accepted", "accepted/packages"] {
            ensure!(
                fs::symlink_metadata(dir.join(subdir))?.is_dir(),
                "invalid Linux run directory"
            );
        }
        let run: Run = io::read_json(&dir.join("accepted/result.json"))?;
        ensure!(
            run.schema == 1
                && !run.publication_ready
                && run.status == "passed"
                && run.inputs == io::read_json::<Value>(&dir.join("inputs.json"))?,
            "missing local acceptance or conflicting inputs"
        );
        let meta: Inputs = serde_json::from_value(run.inputs.clone())?;
        let docker = meta
            .docker_server
            .strip_prefix("linux/")
            .context("not a Linux Docker server")?;
        ensure!(
            meta.version == VERSION
                && meta.revision >= 2
                && meta.target == format!("{}-unknown-linux-gnu", meta.arch.name())
                && meta.arch.platform() == meta.platform
                && meta.cross_architecture == (Architecture::parse(docker)? != meta.arch)
                && is_digest(&meta.source_snapshot_sha256)
                && is_digest(&meta.engine_source_id),
            "unsupported release, architecture or source identity"
        );
        check_images(meta.arch, &meta.images)?;
        ensure!(cpus.insert(meta.arch), "duplicate Linux architecture");
        builds.insert((
            meta.source_snapshot_sha256.clone(),
            meta.engine_source_id.clone(),
            meta.revision,
        ));
        ensure!(builds.len() == 1, "Linux runs describe different builds");
        artifacts.extend(inspect_packages(
            &dir.join("accepted/packages"),
            &meta,
            &run,
            &dir.join("logs"),
        )?);
    }
    Ok(artifacts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_profile_includes_builder_and_every_runtime() -> Result<()> {
        for arch in [Architecture::Aarch64, Architecture::X86_64] {
            let pinned = images(arch)?
                .into_iter()
                .map(|pin| (pin.name, pin.reference))
                .collect();
            check_images(arch, &pinned)?;
            for name in ["build217", "runtime217", "runtime231", "runtime239"] {
                let mut changed = pinned.clone();
                changed.insert(name.into(), "different".into());
                assert!(check_images(arch, &changed).is_err());
                changed.remove(name);
                assert!(check_images(arch, &changed).is_err());
            }
        }
        Ok(())
    }

    fn inputs() -> Inputs {
        Inputs {
            arch: Architecture::X86_64,
            target: "x86_64-unknown-linux-gnu".into(),
            platform: "linux/amd64".into(),
            docker_server: "linux/amd64".into(),
            cross_architecture: false,
            version: VERSION.into(),
            revision: u32::MAX,
            source_snapshot_sha256: "a".repeat(64),
            engine_source_id: "b".repeat(64),
            epoch: 1,
            images: BTreeMap::from([("runtime239".into(), "test-image".into())]),
        }
    }

    #[test]
    fn rehashed_logs_must_match_the_runtime_and_mounted_packages() -> Result<()> {
        let mut meta = inputs();
        meta.revision = 2;
        let temp = tempfile::tempdir()?;
        let candidate = "c".repeat(64);
        let previous = "d".repeat(64);
        let engine = format!(
            "engine: relship/{VERSION}\n{}\n",
            serde_json::json!({"version": VERSION, "package": "relship", "schema": 1,
                "target": meta.target, "engine_source_id": meta.engine_source_id})
        );
        let mut body = String::new();
        for (action, revision) in [("install", 2), ("install", 1), ("upgrade", 2)] {
            body.push_str(&format!(
                "{action} deb {VERSION}-{revision}\nInstalled relship {VERSION}-{revision} amd64 install ok installed\n{engine}"
            ));
            if revision == 2 {
                body.push_str("Removed deb and verified the unrelated file\n");
            }
        }
        let record = format!(
            "RELSHIP_LINUX_RUNTIME=deb arch=x86_64 glibc=2.39 revision=2 candidate_sha256={candidate} previous_sha256={previous}\n"
        );
        let check = |line: &str| {
            let text = format!("{body}{line}RELSHIP_LINUX_ACCEPTED=deb\n");
            fs::write(temp.path().join("check-deb-2.39.log"), &text)?;
            let entry = Check {
                format: "deb".into(),
                glibc: "2.39".into(),
                image: "test-image".into(),
                log_sha256: source::digest(text.as_bytes()),
                install_upgrade_remove: true,
            };
            check_log(
                temp.path(),
                &meta,
                &entry,
                "deb",
                "2.39",
                &candidate,
                &previous,
            )
        };
        check(&record)?;
        for changed in [
            String::new(),
            record.repeat(2),
            record.replace("2.39", "2.31"),
            record.replace("x86_64", "aarch64"),
            record.replace("revision=2", "revision=1"),
            record.replace("=deb", "=rpm"),
            record.replace(&candidate, &previous),
            record.replace(&previous, &candidate),
        ] {
            assert!(
                check(&changed)
                    .unwrap_err()
                    .to_string()
                    .contains("runtime identity")
            );
        }
        Ok(())
    }

    #[test]
    fn previous_revision_binds_payload_and_distinct_packages() -> Result<()> {
        let meta = inputs();
        let info =
            |revision| format!("name=relship\npackage_revision={revision}\nsource_epoch=1\n");
        let archive = format!("relship-{VERSION}-{}.tar.gz", meta.target);
        let selection = |revision| Selection {
            revision,
            artifacts: [
                archive.clone(),
                format!("relship_{VERSION}-{revision}_amd64.deb"),
                format!("relship-{VERSION}-{revision}.x86_64.rpm"),
            ]
            .into_iter()
            .map(|name| {
                let digest = source::digest(format!("{name}-{revision}").as_bytes());
                (name, digest)
            })
            .collect(),
            payload: BTreeMap::from([
                ("relship".into(), "c".repeat(64)),
                (
                    "BUILD-INFO.txt".into(),
                    source::digest(info(revision).as_bytes()),
                ),
            ]),
        };
        let candidate = selection(meta.revision);
        let mut previous = selection(meta.revision - 1);
        let check = |old: &Selection| check_upgrade(&meta, &candidate, old, &info(meta.revision));
        check(&previous)?;
        assert!(check(&candidate).is_err());
        previous
            .artifacts
            .insert(archive.clone(), candidate.artifacts[&archive].clone());
        assert!(check(&previous).is_err());
        previous.artifacts.insert(archive.clone(), "invalid".into());
        assert!(check(&previous).is_err());
        previous.artifacts.clear();
        assert!(check(&previous).is_err());
        previous = selection(meta.revision - 1);
        previous.payload = candidate.payload.clone();
        assert!(check(&previous).is_err());
        previous.payload.clear();
        assert!(check(&previous).is_err());
        Ok(())
    }
}
