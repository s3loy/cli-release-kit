use relship::compatibility::{self, ArchiveLinkPolicy, ToolInput};
use std::{fs, io::Write, path::Path};

enum Entry<'a> {
    File(&'a str, &'a [u8]),
    Directory(&'a str),
    Symlink(&'a str, &'a str),
    Hardlink(&'a str, &'a str),
    Fifo(&'a str),
}

fn tar(path: &Path, entries: &[Entry<'_>]) {
    let encoder = flate2::write::GzEncoder::new(
        fs::File::create(path).unwrap(),
        flate2::Compression::default(),
    );
    let mut archive = tar::Builder::new(encoder);
    for entry in entries {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        let (name, contents): (&str, &[u8]) = match entry {
            Entry::File(name, contents) => {
                header.set_entry_type(tar::EntryType::Regular);
                (name, contents)
            }
            Entry::Directory(name) => {
                header.set_entry_type(tar::EntryType::Directory);
                (name, &[])
            }
            Entry::Symlink(name, target) | Entry::Hardlink(name, target) => {
                header.set_entry_type(if matches!(entry, Entry::Symlink(..)) {
                    tar::EntryType::Symlink
                } else {
                    tar::EntryType::Link
                });
                header.set_link_name(target).unwrap();
                (name, &[])
            }
            Entry::Fifo(name) => {
                header.set_entry_type(tar::EntryType::Fifo);
                (name, &[])
            }
        };
        header.set_size(contents.len() as u64);
        header.set_cksum();
        archive.append_data(&mut header, name, contents).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap();
}

fn extract(path: &Path, output: &Path) -> anyhow::Result<std::path::PathBuf> {
    compatibility::extract_tool_archive(path, output, &relship::source::file_digest(path)?)
}

fn acquire(
    archive: &Path,
    directory: &Path,
    link_policy: ArchiveLinkPolicy,
) -> anyhow::Result<std::path::PathBuf> {
    fs::create_dir_all(directory.join("archives"))?;
    let filename = archive.file_name().unwrap().to_str().unwrap();
    fs::copy(archive, directory.join("archives").join(filename))?;
    let input = ToolInput::Archive {
        name: "fixture".into(),
        version: "1.0".into(),
        url: format!("https://vendor.example/{filename}"),
        sha256: relship::source::file_digest(archive)?,
        filename: filename.into(),
        link_policy,
    };
    let outputs = compatibility::acquire_tools(std::slice::from_ref(&input), directory)?;
    assert_eq!(
        compatibility::acquire_tools(std::slice::from_ref(&input), directory)?,
        outputs
    );
    Ok(outputs["fixture"].clone())
}

fn assert_materialized(root: &Path) {
    let mut pending = vec![root.to_owned()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path).unwrap();
        assert!(!metadata.file_type().is_symlink(), "{}", path.display());
        if metadata.is_dir() {
            pending.extend(
                fs::read_dir(path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        } else {
            assert!(metadata.is_file());
        }
    }
}

#[test]
fn framework_prefix_chains_and_directory_aliases_preserve_regular_bytes() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap();
    let archive = directory.join("sdk.tar.gz");
    tar(
        &archive,
        &[
            Entry::Symlink("sdk/Qt.framework/Resources", "Versions/Current/Resources"),
            Entry::Symlink("sdk/Qt.framework/Qt", "Versions/Current/Qt"),
            Entry::Symlink("sdk/Qt.framework/Versions/Current", "5"),
            Entry::File("sdk/Qt.framework/Versions/5/Qt", b"framework binary"),
            Entry::File(
                "sdk/Qt.framework/Versions/5/Resources/Info.plist",
                b"framework metadata",
            ),
            Entry::Directory("sdk/Qt.framework/Versions/5/Resources/empty"),
            Entry::Symlink("sdk/framework-copy", "Qt.framework"),
            Entry::Hardlink("sdk/hard-copy", "sdk/Qt.framework/Versions/Current/Qt"),
        ],
    );
    let root = extract(&archive, &directory.join("out")).unwrap();
    for prefix in ["Qt.framework", "framework-copy"] {
        for version in ["", "Versions/Current/", "Versions/5/"] {
            assert_eq!(
                fs::read(root.join(format!("{prefix}/{version}Qt"))).unwrap(),
                b"framework binary"
            );
            assert_eq!(
                fs::read(root.join(format!("{prefix}/{version}Resources/Info.plist"))).unwrap(),
                b"framework metadata"
            );
            assert!(
                root.join(format!("{prefix}/{version}Resources/empty"))
                    .is_dir()
            );
        }
    }
    assert_eq!(
        fs::read(root.join("hard-copy")).unwrap(),
        b"framework binary"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(root.join("hard-copy"))
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
    assert_materialized(&root);
}

#[test]
fn zip_directory_links_use_the_same_prefix_resolution() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap();
    let archive = directory.join("sdk.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    zip.add_symlink("sdk/current", "versions/one", options)
        .unwrap();
    zip.add_symlink("sdk/resources", "current/resources", options)
        .unwrap();
    zip.start_file("sdk/versions/one/resources/info", options)
        .unwrap();
    zip.write_all(b"zip metadata").unwrap();
    zip.finish().unwrap();
    let root = extract(&archive, &directory.join("out")).unwrap();
    for name in ["current/resources/info", "resources/info"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"zip metadata");
    }
    assert_materialized(&root);
}

#[test]
fn archive_links_reject_cycles_escapes_missing_targets_and_file_suffixes() {
    let cases: &[(&str, &[Entry<'_>])] = &[
        (
            "cycle",
            &[Entry::Symlink("sdk/a", "b"), Entry::Symlink("sdk/b", "a")],
        ),
        (
            "prefix-cycle",
            &[
                Entry::Symlink("sdk/a", "b/child"),
                Entry::Symlink("sdk/b", "a"),
            ],
        ),
        (
            "directory-cycle",
            &[
                Entry::File("sdk/tree/tool", b"tool"),
                Entry::Symlink("sdk/tree/repeat", "."),
            ],
        ),
        ("missing", &[Entry::Symlink("sdk/alias", "missing/child")]),
        ("escape", &[Entry::Symlink("sdk/alias", "../../outside")]),
        (
            "cross-root",
            &[
                Entry::File("other/tool", b"tool"),
                Entry::Symlink("sdk/alias", "../other/tool"),
            ],
        ),
        ("absolute", &[Entry::Symlink("sdk/alias", "/sdk/tool")]),
        (
            "file-suffix",
            &[
                Entry::File("sdk/tool", b"tool"),
                Entry::Symlink("sdk/alias", "tool/child"),
            ],
        ),
        (
            "hard-directory",
            &[
                Entry::Directory("sdk/dir"),
                Entry::Hardlink("sdk/hard", "sdk/dir"),
            ],
        ),
        (
            "hard-prefix",
            &[
                Entry::File("sdk/tool", b"tool"),
                Entry::Hardlink("sdk/hard", "sdk/tool"),
                Entry::Symlink("sdk/alias", "hard/child"),
            ],
        ),
        (
            "special",
            &[Entry::Fifo("sdk/pipe"), Entry::Symlink("sdk/alias", "pipe")],
        ),
    ];
    for (name, entries) in cases {
        let temporary = tempfile::tempdir().unwrap();
        let directory = fs::canonicalize(temporary.path()).unwrap();
        let archive = directory.join("sdk.tar.gz");
        tar(&archive, entries);
        assert!(extract(&archive, &directory.join("out")).is_err(), "{name}");
        #[cfg(unix)]
        {
            assert!(
                acquire(
                    &archive,
                    &directory.join("preserved"),
                    ArchiveLinkPolicy::PreserveVerified
                )
                .is_err(),
                "preserved {name}"
            );
            assert!(!directory.join("preserved/fixture/receipt.json").exists());
        }
        assert!(!directory.join("outside").exists());
    }
}

#[test]
fn archive_paths_reject_alias_children_and_case_collisions_in_either_order() {
    let cases: &[&[Entry<'_>]] = &[
        &[
            Entry::Symlink("sdk/alias", "tree"),
            Entry::File("sdk/alias/tool", b"tool"),
        ],
        &[
            Entry::File("sdk/alias/tool", b"tool"),
            Entry::Symlink("sdk/alias", "tree"),
        ],
        &[
            Entry::File("sdk/Tree/tool", b"tool"),
            Entry::File("sdk/tree/other", b"other"),
        ],
        &[
            Entry::File("sdk/tool", b"tool"),
            Entry::Directory("sdk/tool"),
        ],
        &[
            Entry::Directory("sdk/tool"),
            Entry::File("sdk/tool", b"tool"),
        ],
    ];
    for entries in cases {
        let temporary = tempfile::tempdir().unwrap();
        let directory = fs::canonicalize(temporary.path()).unwrap();
        let archive = directory.join("sdk.tar.gz");
        tar(&archive, entries);
        assert!(extract(&archive, &directory.join("out")).is_err());
        #[cfg(unix)]
        assert!(
            acquire(
                &archive,
                &directory.join("preserved"),
                ArchiveLinkPolicy::PreserveVerified
            )
            .is_err()
        );
    }
}

#[test]
fn cache_reuse_rederives_directory_aliases_from_the_archive() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap().join("inputs");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let archive = directory.join("archives/sdk.tar.gz");
    tar(
        &archive,
        &[
            Entry::File("sdk/tree/tool", b"tool"),
            Entry::Symlink("sdk/alias", "tree"),
        ],
    );
    let input = ToolInput::Archive {
        name: "fixture".into(),
        version: "1.0".into(),
        url: "https://vendor.example/sdk.tar.gz".into(),
        sha256: relship::source::file_digest(&archive).unwrap(),
        filename: "sdk.tar.gz".into(),
        link_policy: Default::default(),
    };
    let roots = compatibility::acquire_tools(std::slice::from_ref(&input), &directory).unwrap();
    assert_eq!(
        compatibility::acquire_tools(std::slice::from_ref(&input), &directory).unwrap(),
        roots
    );
    fs::write(roots["fixture"].join("alias/tool"), b"altered").unwrap();
    assert_eq!(
        fs::read(roots["fixture"].join("tree/tool")).unwrap(),
        b"tool"
    );
    let receipt_path = directory.join("fixture/receipt.json");
    let mut receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
    receipt["members"]["sdk/alias/tool"]["sha256"] = relship::source::digest(b"altered").into();
    receipt["members"]["sdk/alias/tool"]["size"] = 7.into();
    receipt["inventory_sha256"] =
        relship::source::digest(&serde_json::to_vec(&receipt["members"]).unwrap()).into();
    fs::write(&receipt_path, serde_json::to_vec(&receipt).unwrap()).unwrap();
    assert!(
        compatibility::acquire_tools(std::slice::from_ref(&input), &directory)
            .unwrap_err()
            .to_string()
            .contains("pinned archive bytes")
    );
}

#[cfg(unix)]
#[test]
fn verified_preservation_retains_exact_vendor_links_and_rechecks_their_targets() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap();
    let archive = directory.join("sdk.tar.gz");
    tar(
        &archive,
        &[
            Entry::File("sdk/Qt.framework/Versions/5/Qt", b"framework binary"),
            Entry::File("sdk/Qt.framework/Versions/5/Resources/info", b"metadata"),
            Entry::Symlink("sdk/Qt.framework/Versions/Current", "5"),
            Entry::Symlink("sdk/Qt.framework/Qt", "Versions/Current/Qt"),
            Entry::Symlink("sdk/Qt.framework/Resources", "Versions/Current/Resources"),
            Entry::Hardlink("sdk/hard-copy", "sdk/Qt.framework/Versions/Current/Qt"),
        ],
    );
    let inputs = directory.join("inputs");
    let root = acquire(&archive, &inputs, ArchiveLinkPolicy::PreserveVerified).unwrap();
    for (name, target) in [
        ("Qt.framework/Versions/Current", "5"),
        ("Qt.framework/Qt", "Versions/Current/Qt"),
        ("Qt.framework/Resources", "Versions/Current/Resources"),
    ] {
        assert_eq!(fs::read_link(root.join(name)).unwrap(), Path::new(target));
    }
    assert_eq!(
        fs::read(root.join("Qt.framework/Resources/info")).unwrap(),
        b"metadata"
    );
    assert!(
        !fs::symlink_metadata(root.join("hard-copy"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(inputs.join("fixture/receipt.json")).unwrap()).unwrap();
    assert_eq!(
        receipt["members"]["sdk/Qt.framework/Resources"]["symlink_target"],
        "Versions/Current/Resources"
    );
    assert!(
        receipt["members"]["sdk/Qt.framework/Versions/5/Qt"]
            .get("symlink_target")
            .is_none()
    );
    fs::remove_file(root.join("Qt.framework/Resources")).unwrap();
    std::os::unix::fs::symlink("Versions/5/Resources", root.join("Qt.framework/Resources"))
        .unwrap();
    // The altered link still reaches the same bytes; its exact vendor text is bound.
    assert!(acquire(&archive, &inputs, ArchiveLinkPolicy::PreserveVerified).is_err());
}

#[cfg(unix)]
#[test]
fn preserved_targets_resolve_parent_components_after_symlink_prefixes() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap();
    let archive = directory.join("sdk.tar.gz");
    tar(
        &archive,
        &[
            Entry::File("sdk/actual/marker", b"actual"),
            Entry::Directory("sdk/actual/sub"),
            Entry::File("sdk/marker", b"lexical"),
            Entry::Symlink("sdk/prefix", "actual/sub"),
            Entry::Symlink("sdk/alias", "prefix/../marker"),
        ],
    );
    let root = acquire(
        &archive,
        &directory.join("inputs"),
        ArchiveLinkPolicy::PreserveVerified,
    )
    .unwrap();
    assert_eq!(fs::read(root.join("alias")).unwrap(), b"actual");
    let materialized = extract(&archive, &directory.join("materialized")).unwrap();
    assert_eq!(fs::read(materialized.join("alias")).unwrap(), b"actual");
}

#[test]
fn default_archive_policy_retains_legacy_serialization_and_macos_opts_in() {
    let raw = r#"{"kind":"archive","name":"fixture","version":"1.0","url":"https://vendor.example/sdk.tar.gz","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","filename":"sdk.tar.gz"}"#;
    let input: ToolInput = serde_json::from_str(raw).unwrap();
    assert_eq!(serde_json::to_string(&input).unwrap(), raw);
    for os in ["linux", "windows", "macos"] {
        let tool = compatibility::cmake_tool(os, compatibility::Architecture::Aarch64).unwrap();
        let ToolInput::Archive { link_policy, .. } = tool else {
            panic!()
        };
        assert_eq!(
            link_policy,
            if os == "macos" {
                ArchiveLinkPolicy::PreserveVerified
            } else {
                ArchiveLinkPolicy::Materialize
            }
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires RELSHIP_CMAKE_ARCHIVE pointing to the pinned official macOS archive"]
fn pinned_macos_cmake_bundle_preserves_vendor_codesign_integrity() {
    let archive = std::path::PathBuf::from(
        std::env::var_os("RELSHIP_CMAKE_ARCHIVE").expect("RELSHIP_CMAKE_ARCHIVE"),
    );
    let temporary = tempfile::tempdir().unwrap();
    let directory = fs::canonicalize(temporary.path()).unwrap();
    let input = compatibility::cmake_tool("macos", compatibility::Architecture::Aarch64).unwrap();
    let ToolInput::Archive {
        filename, sha256, ..
    } = &input
    else {
        panic!()
    };
    assert_eq!(relship::source::file_digest(&archive).unwrap(), *sha256);
    fs::create_dir(directory.join("archives")).unwrap();
    fs::copy(&archive, directory.join("archives").join(filename)).unwrap();
    let roots = compatibility::acquire_tools(std::slice::from_ref(&input), &directory).unwrap();
    let bundle = roots["cmake"].join("CMake.app");
    let output = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep", "--verbose=2"])
        .arg(&bundle)
        .output()
        .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "vendor CMake bundle signature failed: {}",
        bundle.display()
    );
    assert_eq!(
        compatibility::acquire_tools(std::slice::from_ref(&input), &directory).unwrap(),
        roots
    );
}

#[test]
fn link_count_and_chain_limits_still_apply() {
    for count in [65, 4097] {
        let temporary = tempfile::tempdir().unwrap();
        let directory = fs::canonicalize(temporary.path()).unwrap();
        let archive = directory.join("sdk.tar.gz");
        let names: Vec<_> = (0..=count)
            .map(|index| format!("sdk/link{index}"))
            .collect();
        let targets: Vec<_> = (0..count)
            .map(|index| {
                if count == 65 {
                    format!("link{}", index + 1)
                } else {
                    "tool".into()
                }
            })
            .collect();
        let mut entries = vec![Entry::File(
            if count == 65 {
                &names[count]
            } else {
                "sdk/tool"
            },
            b"tool",
        )];
        entries.extend((0..count).map(|index| Entry::Symlink(&names[index], &targets[index])));
        tar(&archive, &entries);
        assert!(extract(&archive, &directory.join("out")).is_err());
    }
}

#[test]
fn materialized_links_do_not_allow_extra_gzip_streams_or_trailing_bytes() {
    for tail in [&b"trailing bytes"[..], &b"\x1f\x8b\x08\0\0\0\0\0\0\0"[..]] {
        let temporary = tempfile::tempdir().unwrap();
        let directory = fs::canonicalize(temporary.path()).unwrap();
        let archive = directory.join("sdk.tar.gz");
        tar(
            &archive,
            &[
                Entry::File("sdk/tree/tool", b"tool"),
                Entry::Symlink("sdk/alias", "tree"),
            ],
        );
        fs::OpenOptions::new()
            .append(true)
            .open(&archive)
            .unwrap()
            .write_all(tail)
            .unwrap();
        assert!(extract(&archive, &directory.join("out")).is_err());
    }
}
