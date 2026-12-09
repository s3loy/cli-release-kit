use relship::{
    catalog::{self, PackageProfile},
    delivery::{
        inspect,
        model::{
            BackendConstraint, Format, InstallMapping, PackageMetadata, PackageSpec, PayloadEntry,
            PayloadManifest,
        },
        native,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::Path,
};

const EPOCH: u64 = 1_700_000_000;
type Entry<'a> = (&'a str, &'a [u8], u32, u64);

fn package(format: Format) -> (PackageSpec, PackageProfile) {
    let target = catalog::resolve("linux-x86_64-gnu").unwrap();
    let profile = catalog::package_support(&target, format).unwrap();
    let spec = PackageSpec {
        id: "fixture".into(),
        build: 0,
        format,
        filename: format!("fixture.{}", format.extension()),
        metadata: PackageMetadata {
            name: "relship-fixture".into(),
            version: "1.2.3".into(),
            release: 1,
            arch: profile.package_arch.clone(),
            description: Some("A package fixture".into()),
            license: Some("MIT".into()),
            maintainer: Some("Fixture <fixture@example.invalid>".into()),
            homepage: Some("https://example.invalid/fixture".into()),
            dependencies: Vec::new(),
        },
        install: vec![InstallMapping {
            source: "bin/tool".into(),
            destination: "usr/bin/tool".into(),
        }],
        source_epoch: EPOCH,
        native_version: format
            .is_native()
            .then(|| native::version_for(format, "1.2.3", 1).unwrap()),
        backend: format.is_native().then(|| BackendConstraint {
            name: "nfpm".into(),
            version: "2.49.0".into(),
        }),
    };
    (spec, profile)
}

fn manifest(entries: &[Entry<'_>]) -> PayloadManifest {
    entries
        .iter()
        .map(|(name, bytes, mode, _)| {
            (
                (*name).into(),
                PayloadEntry {
                    size: bytes.len() as u64,
                    sha256: relship::source::digest(bytes),
                    mode: *mode,
                },
            )
        })
        .collect()
}

fn tar_gzip(entries: &[Entry<'_>]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut archive = tar::Builder::new(encoder);
    for (name, bytes, mode, epoch) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(*epoch);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        archive.append_data(&mut header, name, *bytes).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

fn archive(path: &Path, format: Format, entries: &[Entry<'_>]) {
    match format {
        Format::TarGz => fs::write(path, tar_gzip(entries)).unwrap(),
        Format::Zip => {
            let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
            for (name, bytes, mode, epoch) in entries {
                let date = zip::DateTime::from_date_and_time(
                    2023,
                    11,
                    14,
                    22,
                    13,
                    if *epoch == EPOCH { 20 } else { 22 },
                )
                .unwrap();
                archive
                    .start_file(
                        *name,
                        zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Deflated)
                            .unix_permissions(*mode)
                            .last_modified_time(date),
                    )
                    .unwrap();
                archive.write_all(bytes).unwrap();
            }
            archive.finish().unwrap();
        }
        _ => unreachable!(),
    }
}

fn collect(
    spec: &PackageSpec,
    profile: &PackageProfile,
    path: &Path,
    payload: &PayloadManifest,
    requested: &[&str],
) -> anyhow::Result<BTreeMap<String, Vec<u8>>> {
    inspect::inspect_binary_contents(
        spec,
        profile,
        path,
        payload,
        &requested.iter().map(|name| (*name).into()).collect(),
    )
}

#[test]
fn selected_tar_and_zip_contents_are_exact_and_preserve_legacy_inspection() {
    let directory = tempfile::tempdir().unwrap();
    let binary: Vec<u8> = (0..150_000).map(|n| (n % 251) as u8).collect();
    let entries: &[Entry<'_>] = &[
        ("bin/tool", &binary, 0o755, EPOCH),
        ("assets/model.bin", b"\0\xff\x01binary\0", 0o644, EPOCH),
        ("README.md", b"not requested", 0o644, EPOCH),
    ];
    let payload = manifest(entries);
    for format in [Format::TarGz, Format::Zip] {
        let (spec, profile) = package(format);
        let path = directory.path().join(&spec.filename);
        archive(&path, format, entries);
        let before = inspect::inspect(&spec, &path, &payload).unwrap();
        assert_eq!(before.files, payload);
        let contents = collect(
            &spec,
            &profile,
            &path,
            &payload,
            &["assets/model.bin", "bin/tool"],
        )
        .unwrap();
        assert_eq!(
            contents,
            BTreeMap::from([
                ("bin/tool".into(), binary.clone()),
                ("assets/model.bin".into(), b"\0\xff\x01binary\0".to_vec()),
            ])
        );
        assert!(
            collect(&spec, &profile, &path, &payload, &[])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            serde_json::to_value(inspect::inspect(&spec, &path, &payload).unwrap()).unwrap(),
            serde_json::to_value(before).unwrap()
        );
    }
}

#[test]
fn capture_rejects_changed_unrequested_payload_modes_and_timestamps() {
    let directory = tempfile::tempdir().unwrap();
    let expected: &[Entry<'_>] = &[
        ("bin/tool", b"fixture", 0o755, EPOCH),
        ("data/resource", b"content", 0o644, EPOCH),
    ];
    let payload = manifest(expected);
    for format in [Format::TarGz, Format::Zip] {
        let (spec, profile) = package(format);
        let path = directory.path().join(&spec.filename);
        for changed in [
            ("data/resource", b"changed".as_slice(), 0o644, EPOCH),
            ("data/resource", b"content".as_slice(), 0o600, EPOCH),
            ("data/resource", b"content".as_slice(), 0o644, EPOCH + 2),
        ] {
            archive(&path, format, &[expected[0], changed]);
            assert!(collect(&spec, &profile, &path, &payload, &["bin/tool"]).is_err());
            assert!(collect(&spec, &profile, &path, &payload, &[]).is_err());
        }
        archive(&path, format, expected);
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"trailing")
            .unwrap();
        assert!(collect(&spec, &profile, &path, &payload, &["bin/tool"]).is_err());
    }
}

fn deb(path: &Path, control: &[u8], checksums: &[u8]) {
    let control = tar_gzip(&[
        ("control", control, 0o644, EPOCH),
        ("md5sums", checksums, 0o644, EPOCH),
    ]);
    let data = tar_gzip(&[("usr/bin/tool", b"fixture", 0o755, EPOCH)]);
    let mut archive = ar::Builder::new(fs::File::create(path).unwrap());
    for (name, bytes) in [
        ("debian-binary", b"2.0\n".as_slice()),
        ("control.tar.gz", control.as_slice()),
        ("data.tar.gz", data.as_slice()),
    ] {
        let mut header = ar::Header::new(name.as_bytes().to_vec(), bytes.len() as u64);
        header.set_mode(0o100644);
        header.set_mtime(EPOCH);
        archive.append(&header, bytes).unwrap();
    }
}

#[test]
fn native_capture_uses_install_destinations_and_checks_control_and_checksums() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fixture.deb");
    let (spec, profile) = package(Format::Deb);
    let payload = manifest(&[("bin/tool", b"fixture", 0o755, EPOCH)]);
    let control = b"Package: relship-fixture\nVersion: 1.2.3-1\nSection: \nPriority: optional\nArchitecture: amd64\nMaintainer: Fixture <fixture@example.invalid>\nInstalled-Size: 0\nDescription: A package fixture\nHomepage: https://example.invalid/fixture\nX-License: MIT\n";
    let checksums = b"4cf9d4f0069fc18fb3fcc0a50dceb852  usr/bin/tool\n";
    deb(&path, control, checksums);
    assert_eq!(
        collect(&spec, &profile, &path, &payload, &["usr/bin/tool"]).unwrap(),
        BTreeMap::from([("usr/bin/tool".into(), b"fixture".to_vec())])
    );
    let error = collect(&spec, &profile, &path, &payload, &["bin/tool"])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unknown requested package payload"),
        "{error}"
    );

    let wrong_control = std::str::from_utf8(control)
        .unwrap()
        .replace("Version: 1.2.3-1", "Version: 1.2.4-1");
    deb(&path, wrong_control.as_bytes(), checksums);
    assert!(collect(&spec, &profile, &path, &payload, &["usr/bin/tool"]).is_err());
    deb(
        &path,
        control,
        b"00000000000000000000000000000000  usr/bin/tool\n",
    );
    assert!(collect(&spec, &profile, &path, &payload, &["usr/bin/tool"]).is_err());
}

#[test]
fn requested_paths_and_combined_capture_size_are_checked_before_reading() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("invalid.tar.gz");
    fs::write(&path, []).unwrap();
    let (spec, profile) = package(Format::TarGz);
    let mut payload = manifest(&[("bin/tool", b"fixture", 0o755, EPOCH)]);
    for requested in ["unknown", "../bin/tool", "BIN/tool"] {
        let error = collect(&spec, &profile, &path, &payload, &[requested])
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("unknown requested package payload"),
            "{error}"
        );
    }

    payload.get_mut("bin/tool").unwrap().size = inspect::BINARY_CONTENTS_LIMIT + 1;
    let error = collect(&spec, &profile, &path, &payload, &["bin/tool"])
        .unwrap_err()
        .to_string();
    assert!(error.contains("capture limit"), "{error}");

    payload.get_mut("bin/tool").unwrap().size = inspect::BINARY_CONTENTS_LIMIT / 2;
    payload.insert(
        "bin/second".into(),
        PayloadEntry {
            size: inspect::BINARY_CONTENTS_LIMIT / 2 + 1,
            sha256: relship::source::digest(b"second"),
            mode: 0o755,
        },
    );
    let error = collect(
        &spec,
        &profile,
        &path,
        &payload,
        &["bin/tool", "bin/second"],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("capture limit"), "{error}");

    payload.get_mut("bin/second").unwrap().size -= 1;
    let error = collect(
        &spec,
        &profile,
        &path,
        &payload,
        &["bin/tool", "bin/second"],
    )
    .unwrap_err()
    .to_string();
    assert!(!error.contains("capture limit"), "{error}");
}

#[test]
fn capture_requires_the_canonical_package_profile() {
    let directory = tempfile::tempdir().unwrap();
    let entries: &[Entry<'_>] = &[("bin/tool", b"fixture", 0o755, EPOCH)];
    let payload = manifest(entries);
    let (spec, mut profile) = package(Format::TarGz);
    let path = directory.path().join(&spec.filename);
    archive(&path, spec.format, entries);
    profile.package_arch = "forged".into();
    let error = inspect::inspect_binary_contents(
        &spec,
        &profile,
        &path,
        &payload,
        &BTreeSet::from(["bin/tool".into()]),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("canonical catalog contract"), "{error}");
}
