use relship::delivery::{
    inspect,
    model::{
        BackendConstraint, Format, InstallMapping, PackageMetadata, PackageSpec, PayloadEntry,
        PayloadManifest,
    },
    native,
};
use std::{collections::BTreeMap, fs, path::Path};

fn spec(format: Format) -> PackageSpec {
    PackageSpec {
        id: "fixture".into(),
        build: 0,
        format,
        filename: format!("fixture.{}", format.extension()),
        metadata: PackageMetadata {
            name: "relship-fixture".into(),
            version: "1.2.3".into(),
            release: 1,
            arch: if format == Format::Deb {
                "amd64"
            } else {
                "x86_64"
            }
            .into(),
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
        source_epoch: 1700000000,
        native_version: format
            .is_native()
            .then(|| native::version_for(format, "1.2.3", 1).unwrap()),
        backend: format.is_native().then(|| BackendConstraint {
            name: "nfpm".into(),
            version: "2.49.0".into(),
        }),
    }
}
fn payload() -> PayloadManifest {
    BTreeMap::from([(
        "bin/tool".into(),
        PayloadEntry {
            size: 7,
            sha256: relship::source::digest(b"fixture"),
            mode: 0o755,
        },
    )])
}
fn tar_gzip(entries: &[(&str, &[u8], u32, u64, tar::EntryType)]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(encoder);
    for (name, data, mode, owner, kind) in entries {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(*mode);
        h.set_uid(*owner);
        h.set_gid(0);
        h.set_mtime(if name == &".PKGINFO" || kind.as_byte() == b'x' {
            0
        } else {
            1700000000
        });
        h.set_entry_type(*kind);
        h.set_cksum();
        tar.append_data(&mut h, name, *data).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}
fn control() -> Vec<u8> {
    b"Package: relship-fixture\nVersion: 1.2.3-1\nSection: \nPriority: optional\nArchitecture: amd64\nMaintainer: Fixture <fixture@example.invalid>\nInstalled-Size: 0\nDescription: A package fixture\nHomepage: https://example.invalid/fixture\nX-License: MIT\n".to_vec()
}
fn deb(
    path: &Path,
    control: &[u8],
    payload_entries: &[(&str, &[u8], u32, u64, tar::EntryType)],
    extra_control: Option<&str>,
) {
    let sums = b"4cf9d4f0069fc18fb3fcc0a50dceb852  usr/bin/tool\n";
    let mut controls = vec![
        ("control", control, 0o644, 0, tar::EntryType::Regular),
        (
            "md5sums",
            sums.as_slice(),
            0o644,
            0,
            tar::EntryType::Regular,
        ),
    ];
    if let Some(name) = extra_control {
        controls.push((name, b"#!/bin/sh\n", 0o644, 0, tar::EntryType::Regular));
    }
    let ctrl = tar_gzip(&controls);
    let data = tar_gzip(payload_entries);
    let mut ar = ar::Builder::new(fs::File::create(path).unwrap());
    for (name, bytes) in [
        ("debian-binary", b"2.0\n".as_slice()),
        ("control.tar.gz", ctrl.as_slice()),
        ("data.tar.gz", data.as_slice()),
    ] {
        let mut header = ar::Header::new(name.as_bytes().to_vec(), bytes.len() as u64);
        header.set_mode(0o100644);
        header.set_mtime(1700000000);
        ar.append(&header, bytes).unwrap();
    }
}
#[test]
fn deb_reader_checks_actual_payload_and_native_control() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.deb");
    deb(
        &path,
        &control(),
        &[(
            "usr/bin/tool",
            b"fixture",
            0o755,
            0,
            tar::EntryType::Regular,
        )],
        None,
    );
    let inspected = inspect::inspect(&spec(Format::Deb), &path, &payload()).unwrap();
    assert_eq!(inspected.native_fields["Version"], ["1.2.3-1"]);
    assert_eq!(inspected.files["usr/bin/tool"].mode, 0o755);
    for (name, bytes, mode, uid, kind) in [
        (
            "usr/bin/tool",
            b"changed".as_slice(),
            0o755,
            0,
            tar::EntryType::Regular,
        ),
        (
            "usr/bin/tool",
            b"fixture".as_slice(),
            0o777,
            0,
            tar::EntryType::Regular,
        ),
        (
            "usr/bin/tool",
            b"fixture".as_slice(),
            0o4755,
            0,
            tar::EntryType::Regular,
        ),
        (
            "usr/bin/tool",
            b"fixture".as_slice(),
            0o755,
            1000,
            tar::EntryType::Regular,
        ),
        (
            "usr/bin/tool",
            b"fixture".as_slice(),
            0o755,
            0,
            tar::EntryType::Symlink,
        ),
        (
            "usr/bin/other",
            b"fixture".as_slice(),
            0o755,
            0,
            tar::EntryType::Regular,
        ),
    ] {
        deb(&path, &control(), &[(name, bytes, mode, uid, kind)], None);
        assert!(
            inspect::inspect(&spec(Format::Deb), &path, &payload()).is_err(),
            "accepted {name} mode={mode:o} uid={uid}"
        );
    }
}
#[test]
fn native_reader_rejects_scripts_duplicate_fields_and_members() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.deb");
    let valid = [(
        "usr/bin/tool",
        b"fixture".as_slice(),
        0o755,
        0,
        tar::EntryType::Regular,
    )];
    deb(&path, &control(), &valid, Some("postinst"));
    assert!(inspect::inspect(&spec(Format::Deb), &path, &payload()).is_err());
    let mut wrong = control();
    wrong.extend_from_slice(b"Version: 1.2.3-1\n");
    deb(&path, &wrong, &valid, None);
    assert!(inspect::inspect(&spec(Format::Deb), &path, &payload()).is_err());
    deb(&path, &control(), &[valid[0], valid[0]], None);
    assert!(inspect::inspect(&spec(Format::Deb), &path, &payload()).is_err());
    let wrong = String::from_utf8(control())
        .unwrap()
        .replace("Architecture: amd64", "Architecture: arm64");
    deb(&path, wrong.as_bytes(), &valid, None);
    assert!(inspect::inspect(&spec(Format::Deb), &path, &payload()).is_err());
}
#[test]
fn rpm_allocation_drivers_are_rejected_before_library_parse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.rpm");
    for (count, size) in [(u32::MAX, 0u32), (0, u32::MAX), (1, 0)] {
        let mut bytes = vec![0; 96];
        bytes[..5].copy_from_slice(&[0xed, 0xab, 0xee, 0xdb, 3]);
        bytes.extend_from_slice(&[0x8e, 0xad, 0xe8, 1, 0, 0, 0, 0]);
        bytes.extend_from_slice(&count.to_be_bytes());
        bytes.extend_from_slice(&size.to_be_bytes());
        fs::write(&path, bytes).unwrap();
        let error = inspect::inspect(&spec(Format::Rpm), &path, &payload())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("allocation limit") || error.contains("truncated RPM header"),
            "unexpected error: {error}"
        );
    }
}
#[test]
fn rpm_overlapping_string_arrays_have_a_combined_allocation_bound() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.rpm");
    let mut bytes = vec![0; 96];
    bytes[..5].copy_from_slice(&[0xed, 0xab, 0xee, 0xdb, 3]);
    bytes.extend_from_slice(&[0x8e, 0xad, 0xe8, 1, 0, 0, 0, 0]);
    bytes.extend_from_slice(&150u32.to_be_bytes());
    bytes.extend_from_slice(&20000u32.to_be_bytes());
    for tag in 1000..1150u32 {
        bytes.extend_from_slice(&tag.to_be_bytes());
        bytes.extend_from_slice(&8u32.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&20000u32.to_be_bytes());
    }
    bytes.extend_from_slice(&vec![0; 20000]);
    fs::write(&path, bytes).unwrap();
    let error = inspect::inspect(&spec(Format::Rpm), &path, &payload())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("expanded header allocation limit"),
        "unexpected error: {error}"
    );
}

#[test]
fn native_envelopes_reject_allocation_driving_extension_tables() {
    let dir = tempfile::tempdir().unwrap();
    let deb = dir.path().join("fixture.deb");
    for name in ["//", "/999999999", "#1/999999999"] {
        let mut bytes = b"!<arch>\n".to_vec();
        let mut header = [b' '; 60];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[48..58].copy_from_slice(b"4294967295");
        header[58..].copy_from_slice(b"`\n");
        bytes.extend_from_slice(&header);
        fs::write(&deb, bytes).unwrap();
        let error = inspect::inspect(&spec(Format::Deb), &deb, &payload())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("unexpected or reordered"),
            "unexpected error: {error}"
        );
    }
    let zip = dir.path().join("fixture.zip");
    let mut bytes = [0u8; 22];
    bytes[..4].copy_from_slice(b"PK\x05\x06");
    bytes[8..12].copy_from_slice(&[255; 4]);
    fs::write(&zip, bytes).unwrap();
    assert!(
        inspect::inspect(&spec(Format::Zip), &zip, &payload())
            .unwrap_err()
            .to_string()
            .contains("record count exceeds")
    );
}

#[test]
fn install_mapping_is_exact_and_case_safe() {
    let mut spec = spec(Format::Deb);
    spec.install.push(InstallMapping {
        source: "bin/another".into(),
        destination: "USR/bin/tool".into(),
    });
    let mut files = payload();
    files.insert("bin/another".into(), files["bin/tool"].clone());
    assert!(inspect::expected_files(&spec, &files).is_err());
    spec.install[1].destination = "../outside".into();
    assert!(inspect::expected_files(&spec, &files).is_err());
}
#[test]
fn apk_v2_checks_pax_checksum_datahash_and_segment_boundary() {
    use sha2::Digest;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.apk");
    let checksum = format!("{:x}", sha1::Sha1::digest(b"fixture"));
    let record = format!("68 APK-TOOLS.checksum.SHA1={checksum}\n");
    let data = tar_gzip(&[
        (
            "usr/bin/PaxHeaders.0/tool",
            record.as_bytes(),
            0,
            0,
            tar::EntryType::XHeader,
        ),
        (
            "usr/bin/tool",
            b"fixture",
            0o755,
            0,
            tar::EntryType::Regular,
        ),
    ]);
    let metadata = format!(
        "pkgname = relship-fixture\npkgver = 1.2.3-r1\narch = x86_64\nsize = 7\npkgdesc = A package fixture\nurl = https://example.invalid/fixture\nmaintainer = Fixture <fixture@example.invalid>\nlicense = MIT\ndatahash = {}\n",
        relship::source::digest(&data)
    );
    let control = tar_gzip(&[(
        ".PKGINFO",
        metadata.as_bytes(),
        0o600,
        0,
        tar::EntryType::Regular,
    )]);
    let valid = [control.as_slice(), data.as_slice()].concat();
    fs::write(&path, &valid).unwrap();
    inspect::inspect(&spec(Format::Apk), &path, &payload()).unwrap();
    let extra = [valid.as_slice(), control.as_slice()].concat();
    fs::write(&path, extra).unwrap();
    assert!(inspect::inspect(&spec(Format::Apk), &path, &payload()).is_err());
    let changed = metadata.replace(&relship::source::digest(&data), &"0".repeat(64));
    let bad = tar_gzip(&[(
        ".PKGINFO",
        changed.as_bytes(),
        0o600,
        0,
        tar::EntryType::Regular,
    )]);
    fs::write(&path, [bad.as_slice(), data.as_slice()].concat()).unwrap();
    assert!(inspect::inspect(&spec(Format::Apk), &path, &payload()).is_err());
    let valid_datahash = relship::source::digest(&data);
    let unsupported = record.replace("APK-TOOLS.checksum.SHA1", "evil-path-override-SHA1");
    let data = tar_gzip(&[
        (
            "usr/bin/PaxHeaders.0/tool",
            unsupported.as_bytes(),
            0,
            0,
            tar::EntryType::XHeader,
        ),
        (
            "usr/bin/tool",
            b"fixture",
            0o755,
            0,
            tar::EntryType::Regular,
        ),
    ]);
    let control = tar_gzip(&[(
        ".PKGINFO",
        metadata
            .replace(&valid_datahash, &relship::source::digest(&data))
            .as_bytes(),
        0o600,
        0,
        tar::EntryType::Regular,
    )]);
    fs::write(&path, [control.as_slice(), data.as_slice()].concat()).unwrap();
    assert!(inspect::inspect(&spec(Format::Apk), &path, &payload()).is_err());
}

#[test]
fn delivery_archives_bind_full_modes_timestamp_and_payload() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("payload");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/tool"), b"fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o750)).unwrap();
    }
    let mut manifest = payload();
    manifest.get_mut("bin/tool").unwrap().mode = 0o750;
    for format in [Format::TarGz, Format::Zip] {
        let current = spec(format);
        let path = dir.path().join(&current.filename);
        let observed = native::package_archive(&current, &root, &manifest, &path).unwrap();
        assert_eq!(observed.files, manifest);
        assert!(native::package_archive(&current, &root, &manifest, &path).is_err());
        let mut wrong = manifest.clone();
        wrong.get_mut("bin/tool").unwrap().mode = 0o755;
        assert!(inspect::inspect(&current, &path, &wrong).is_err());
    }
}

fn pax_record(key: &str, value: &str) -> String {
    let body = format!("{key}={value}\n");
    let mut length = body.len() + 2;
    loop {
        let actual = body.len() + length.to_string().len() + 1;
        if actual == length {
            return format!("{length} {body}");
        }
        length = actual;
    }
}
#[test]
fn tar_long_names_and_pax_paths_are_bounded_and_match_the_manifest() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("payload");
    fs::create_dir_all(root.join("docs")).unwrap();
    let names = [
        format!("docs/{}", "a".repeat(96)),
        format!("docs/{}", "b".repeat(200)),
    ];
    let entry = PayloadEntry {
        size: 7,
        mode: 0o644,
        sha256: relship::source::digest(b"fixture"),
    };
    let mut files = BTreeMap::new();
    for name in &names {
        fs::write(root.join(name), b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o644)).unwrap();
        }
        files.insert(name.clone(), entry.clone());
    }
    let current = spec(Format::TarGz);
    let output = directory.path().join(&current.filename);
    native::package_archive(&current, &root, &files, &output).unwrap();
    assert_eq!(
        inspect::inspect(&current, &output, &files).unwrap().files,
        files
    );
    let expected = BTreeMap::from([(names[1].clone(), entry)]);
    let record = pax_record("path", &names[1]);
    let data = tar_gzip(&[
        (
            "PaxHeaders.0/long",
            record.as_bytes(),
            0,
            0,
            tar::EntryType::XHeader,
        ),
        ("fallback", b"fixture", 0o644, 0, tar::EntryType::Regular),
    ]);
    fs::write(&output, data).unwrap();
    inspect::inspect(&current, &output, &expected).unwrap();
    for (key, value) in [
        ("linkpath", "outside"),
        ("size", "7"),
        ("uid", "1000"),
        ("path", "../outside"),
    ] {
        let record = pax_record(key, value);
        let data = tar_gzip(&[
            (
                "PaxHeaders.0/long",
                record.as_bytes(),
                0,
                0,
                tar::EntryType::XHeader,
            ),
            ("fallback", b"fixture", 0o644, 0, tar::EntryType::Regular),
        ]);
        fs::write(&output, data).unwrap();
        assert!(
            inspect::inspect(&current, &output, &expected).is_err(),
            "accepted PAX {key}"
        );
    }
    let mut long = "x".repeat(4097).into_bytes();
    long.push(0);
    let data = tar_gzip(&[
        ("././@LongLink", &long, 0, 0, tar::EntryType::GNULongName),
        ("fallback", b"fixture", 0o644, 0, tar::EntryType::Regular),
    ]);
    fs::write(&output, data).unwrap();
    assert!(inspect::inspect(&current, &output, &expected).is_err());
}
fn refresh_rpm_internal_digests(package: &mut rpm::Package) {
    use sha2::Digest;
    let mut entries: Vec<_> = package
        .metadata
        .header
        .get_all_entries()
        .unwrap()
        .into_iter()
        .filter(|(tag, _)| ![63u32, 5092].contains(tag))
        .map(|(tag, data)| rpm::HeaderEntry::new(tag, data))
        .collect();
    entries.push(rpm::HeaderEntry::new(
        5092,
        rpm::IndexData::StringArray(vec![relship::source::digest(&package.payload)]),
    ));
    package.metadata.header =
        rpm::Header::from_entries(entries, rpm::IndexTag::RPMTAG_HEADERIMMUTABLE);
    let header = package.metadata.header_bytes().unwrap();
    let mut md5 = md5::Md5::new();
    md5.update(&header);
    md5.update(&package.payload);
    let uncompressed = package
        .metadata
        .signature
        .get_entry_data_as_u32(rpm::IndexSignatureTag::RPMSIGTAG_PAYLOADSIZE)
        .unwrap();
    package.metadata.signature = rpm::Header::from_entries(
        [
            rpm::HeaderEntry::new(
                269,
                rpm::IndexData::StringTag(format!("{:x}", sha1::Sha1::digest(&header))),
            ),
            rpm::HeaderEntry::new(
                273,
                rpm::IndexData::StringTag(relship::source::digest(&header)),
            ),
            rpm::HeaderEntry::new(
                1000,
                rpm::IndexData::Int32(vec![(header.len() + package.payload.len()) as u32]),
            ),
            rpm::HeaderEntry::new(1004, rpm::IndexData::Bin(md5.finalize().to_vec())),
            rpm::HeaderEntry::new(1007, rpm::IndexData::Int32(vec![uncompressed])),
        ],
        rpm::IndexSignatureTag::HEADER_SIGNATURES,
    );
}

#[test]
#[ignore = "requires the independently installed pinned nFPM backend; RELSHIP_NFPM=/absolute/path cargo test --test native_packages real_nfpm -- --ignored"]
fn real_nfpm_all_formats_roundtrip() {
    let tool = native::resolve_nfpm(Some(Path::new(
        &std::env::var_os("RELSHIP_NFPM").expect("RELSHIP_NFPM required"),
    )))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("payload");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/tool"), b"fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    for (index, version) in ["1.2.3", "1.2.3-rc.1+build.5"].iter().enumerate() {
        for format in [
            Format::Deb,
            Format::Rpm,
            Format::Apk,
            Format::Pacman,
            Format::Ipk,
        ] {
            let mut current = spec(format);
            current.id = format!("fixture-{index}-{}", format.name());
            current.filename = format!("fixture-{index}.{}", format.extension());
            current.metadata.version = (*version).into();
            current.native_version = Some(native::version_for(format, version, 1).unwrap());
            current.metadata.dependencies = match format {
                Format::Deb | Format::Ipk => vec!["libc6 (>= 2.31)".into()],
                Format::Rpm => vec!["glibc >= 2.31".into()],
                _ => vec!["glibc>=2.31".into()],
            };
            let output = dir.path().join(&current.filename);
            let observed = native::package(&current, &root, &payload(), &tool, &output)
                .unwrap_or_else(|error| panic!("{format:?}: {error:#}"));
            assert_eq!(observed.files["usr/bin/tool"], payload()["bin/tool"]);
            assert_eq!(
                inspect::inspect(&current, &output, &payload()).unwrap(),
                observed
            );
            if format == Format::Rpm {
                use std::io::{Read, Write};
                let mut package = rpm::Package::open(&output).unwrap();
                let mut cpio = Vec::new();
                flate2::read::GzDecoder::new(package.payload.as_slice())
                    .read_to_end(&mut cpio)
                    .unwrap();
                assert_eq!(&cpio[..6], b"070701");
                cpio[14..22].copy_from_slice(format!("{:08x}", 0o100777).as_bytes());
                let mut gzip =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                gzip.write_all(&cpio).unwrap();
                package.payload = gzip.finish().unwrap();
                refresh_rpm_internal_digests(&mut package);
                let changed = dir.path().join(format!("changed-{index}.rpm"));
                package
                    .write(&mut fs::File::create(&changed).unwrap())
                    .unwrap();
                let error = inspect::inspect(&current, &changed, &payload())
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("mode/size mismatch"),
                    "actual CPIO metadata was not checked: {error}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires the independently installed pinned nFPM backend via RELSHIP_NFPM"]
fn real_nfpm_long_paths_all_formats() {
    let tool = native::resolve_nfpm(Some(Path::new(
        &std::env::var_os("RELSHIP_NFPM").expect("RELSHIP_NFPM required"),
    )))
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("payload");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("bin/tool"), b"fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("bin/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut files = payload();
    let names = ["a".repeat(96), "b".repeat(200)];
    for name in &names {
        let source = format!("docs/{name}");
        fs::write(root.join(&source), b"fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join(&source), fs::Permissions::from_mode(0o644)).unwrap();
        }
        files.insert(
            source,
            PayloadEntry {
                size: 7,
                sha256: relship::source::digest(b"fixture"),
                mode: 0o644,
            },
        );
    }
    for format in [
        Format::Deb,
        Format::Rpm,
        Format::Apk,
        Format::Pacman,
        Format::Ipk,
    ] {
        let mut current = spec(format);
        current.id = format!("long-{}", format.name());
        for name in &names {
            current.install.push(InstallMapping {
                source: format!("docs/{name}"),
                destination: format!("usr/share/relship-fixture/docs/{name}"),
            });
        }
        let output = directory.path().join(&current.filename);
        let observed = native::package(&current, &root, &files, &tool, &output)
            .unwrap_or_else(|error| panic!("{format:?}: {error:#}"));
        assert_eq!(observed.files.len(), 3);
        assert_eq!(
            inspect::inspect(&current, &output, &files).unwrap(),
            observed
        );
    }
}
