use super::*;

fn raw_pin(bytes: &[u8]) -> ToolInput {
    ToolInput::Raw {
        name: "fixture".into(),
        version: "1.0".into(),
        url: "https://vendor.example/fixture.bin".into(),
        sha256: crate::source::digest(bytes),
        filename: "fixture.bin".into(),
    }
}

fn local_transfer(
    bytes: &[u8],
    calls: &std::sync::atomic::AtomicUsize,
    path: &Path,
    expected: &str,
    budget: &mut u64,
    allow_empty: bool,
) -> Result<()> {
    calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
    output.write_all(bytes)?;
    output.sync_all()?;
    *budget -= verify_archive_file(path, expected, *budget, allow_empty)?;
    Ok(())
}

#[test]
fn shared_cache_reuses_hash_across_attempts_without_sharing_extracted_trees() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    let bytes = b"pinned source archive bytes";
    let pin = raw_pin(bytes);
    let calls = AtomicUsize::new(0);
    let transfer = |_: &str, path: &Path, expected: &str, budget: &mut u64, empty| {
        local_transfer(bytes, &calls, path, expected, budget, empty)
    };
    let first = acquire_tools_with_transfer(
        std::slice::from_ref(&pin),
        &root.join("attempt-1"),
        &cache,
        &transfer,
    )
    .unwrap();
    let second = acquire_tools_with_transfer(
        std::slice::from_ref(&pin),
        &root.join("attempt-2"),
        &cache,
        &transfer,
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_ne!(first["fixture"], second["fixture"]);
    fs::write(
        first["fixture"].join("fixture.bin"),
        b"mutated extracted tree",
    )
    .unwrap();
    assert_eq!(
        fs::read(second["fixture"].join("fixture.bin")).unwrap(),
        bytes
    );
    assert_eq!(
        fs::read(cache.join("archives").join(crate::source::digest(bytes))).unwrap(),
        bytes
    );
    let retry = acquire_tools_with_transfer(&[pin], &root.join("attempt-1"), &cache, &transfer)
        .unwrap_err();
    assert!(retry.to_string().contains("pinned input bytes"), "{retry}");
}

#[test]
fn shared_cache_ignores_version_and_filename_identity_and_rejects_corruption() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    let calls = AtomicUsize::new(0);
    for (attempt, bytes) in [
        ("first", &b"first content"[..]),
        ("second", &b"second content"[..]),
    ] {
        acquire_tools_with_transfer(
            &[raw_pin(bytes)],
            &root.join(attempt),
            &cache,
            &|_, path, expected, budget, empty| {
                local_transfer(bytes, &calls, path, expected, budget, empty)
            },
        )
        .unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let hash = crate::source::digest(b"first content");
    fs::write(cache.join("archives").join(hash), b"corrupt content").unwrap();
    let result = acquire_tools_with_transfer(
        &[raw_pin(b"first content")],
        &root.join("third"),
        &cache,
        &|_, _, _, _, _| bail!("must not redownload a corrupt cache entry"),
    )
    .unwrap_err();
    assert!(
        result
            .to_string()
            .contains("shared tool archive cache is corrupt"),
        "{result}"
    );
}

#[test]
fn shared_cache_serializes_concurrent_download_and_publishes_complete_bytes() {
    use std::sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    };
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    cache_directory(&cache).unwrap();
    cache_directory(&cache.join("archives")).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(4));
    let bytes = b"concurrently acquired pinned content";
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for attempt in 0..4 {
            let directory = root.join(format!("attempt-{attempt}"));
            let cache = &cache;
            let calls = Arc::clone(&calls);
            let barrier = Arc::clone(&barrier);
            handles.push(scope.spawn(move || {
                barrier.wait();
                acquire_tools_with_transfer(
                    &[raw_pin(bytes)],
                    &directory,
                    cache,
                    &|_, path, expected, budget, empty| {
                        std::thread::sleep(Duration::from_millis(100));
                        local_transfer(bytes, &calls, path, expected, budget, empty)
                    },
                )
                .unwrap()
            }));
        }
        for handle in handles {
            let outputs = handle.join().unwrap();
            assert_eq!(
                fs::read(outputs["fixture"].join("fixture.bin")).unwrap(),
                bytes
            );
        }
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn interrupted_transfer_removes_temporary_bytes_and_releases_the_lock() {
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    let bytes = b"complete pinned archive";
    let pin = raw_pin(bytes);
    let first = acquire_tools_with_transfer(
        std::slice::from_ref(&pin),
        &root.join("first"),
        &cache,
        &|_, path, _, _, _| {
            fs::write(path, b"partial")?;
            bail!("interrupted fixture transfer")
        },
    );
    assert!(first.is_err());
    let entries = fs::read_dir(cache.join("archives"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].ends_with(".lock"));
    let calls = std::sync::atomic::AtomicUsize::new(0);
    acquire_tools_with_transfer(
        &[pin],
        &root.join("retry"),
        &cache,
        &|_, path, expected, budget, empty| {
            local_transfer(bytes, &calls, path, expected, budget, empty)
        },
    )
    .unwrap();
}

#[test]
fn shared_cache_validates_size_hash_and_local_fixture_seeds_without_network() {
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    let directory = root.join("seed");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let bytes = b"verified local fixture";
    fs::write(directory.join("archives/fixture.bin"), bytes).unwrap();
    acquire_tools_with_transfer(&[raw_pin(bytes)], &directory, &cache, &|_, _, _, _, _| {
        bail!("local fixture must not use the network")
    })
    .unwrap();
    let path = cache.join("archives").join(crate::source::digest(bytes));
    assert!(
        verify_archive_file(
            &path,
            &crate::source::digest(bytes),
            bytes.len() as u64 - 1,
            false
        )
        .is_err()
    );
    assert!(verify_archive_file(&path, &"0".repeat(64), DOWNLOAD_LIMIT, false).is_err());
    let mut budget = bytes.len() as u64 - 1;
    assert!(
        acquire_archive(
            &cache.join("archives"),
            &root.join("other.bin"),
            "https://vendor.example/fixture.bin",
            &crate::source::digest(bytes),
            &mut budget,
            false,
            &|_, _, _, _, _| bail!("must not transfer a bounded cache hit"),
        )
        .is_err()
    );
}

#[cfg(unix)]
#[test]
fn shared_cache_rejects_symlink_entries_and_resets_writable_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temporary = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temporary.path()).unwrap();
    let cache = root.join("cache");
    cache_directory(&cache).unwrap();
    let archives = cache.join("archives");
    cache_directory(&archives).unwrap();
    let bytes = b"pinned fixture";
    let external = root.join("external.bin");
    fs::write(&external, bytes).unwrap();
    symlink(&external, archives.join(crate::source::digest(bytes))).unwrap();
    let result = acquire_tools_with_transfer(
        &[raw_pin(bytes)],
        &root.join("attempt"),
        &cache,
        &|_, _, _, _, _| bail!("symlink cache entries must fail without a transfer"),
    )
    .unwrap_err();
    assert!(result.to_string().contains("cache is corrupt"), "{result}");
    let alias = root.join("alias");
    symlink(&cache, &alias).unwrap();
    assert!(cache_directory(&alias).is_err());
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o777)).unwrap();
    cache_directory(&cache).unwrap();
    assert_eq!(
        fs::metadata(&cache).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

fn bounded_fixture(path: &Path, branching: bool) {
    let encoder =
        flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::default());
    let mut archive = tar::Builder::new(encoder);
    let mut file = tar::Header::new_gnu();
    file.set_mode(0o755);
    file.set_size(4);
    file.set_cksum();
    archive
        .append_data(&mut file, "sdk/tree/tool", &b"tool"[..])
        .unwrap();
    let mut directory = tar::Header::new_gnu();
    directory.set_entry_type(tar::EntryType::Directory);
    directory.set_mode(0o755);
    directory.set_size(0);
    directory.set_cksum();
    archive
        .append_data(&mut directory, "sdk/tree/empty", &[][..])
        .unwrap();
    let links = if branching {
        (0..12)
            .flat_map(|level| {
                ["a", "b"].map(move |side| {
                    (
                        format!("sdk/level{level}/{side}"),
                        if level == 0 {
                            "../tree".to_owned()
                        } else {
                            format!("../level{}", level - 1)
                        },
                    )
                })
            })
            .collect::<Vec<_>>()
    } else {
        vec![("sdk/alias".into(), "tree".into())]
    };
    for (name, target) in links {
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_mode(0o777);
        link.set_size(0);
        link.set_link_name(target).unwrap();
        link.set_cksum();
        archive.append_data(&mut link, name, &[][..]).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap();
}

#[test]
fn directory_alias_bytes_and_implicit_directories_share_expansion_bounds() {
    let temporary = tempfile::tempdir().unwrap();
    let archive = temporary.path().join("sdk.tar.gz");
    bounded_fixture(&archive, false);
    for (name, bytes, entries, expected) in [
        ("bytes", 7, 100, Some("expanded bound")),
        ("entries", 8, 5, Some("entry count exceeds bound")),
        ("exact", 8, 7, None),
    ] {
        for policy in [
            ArchiveLinkPolicy::Materialize,
            ArchiveLinkPolicy::PreserveVerified,
        ] {
            if !cfg!(unix) && !policy.is_materialize() {
                continue;
            }
            let output = temporary.path().join(format!("{name}-{policy:?}"));
            fs::create_dir(&output).unwrap();
            let result = unpack_bounded(&archive, &output, bytes, entries, policy);
            if let Some(expected) = expected {
                assert!(result.unwrap_err().to_string().contains(expected), "{name}");
            } else {
                assert_eq!(result.unwrap().1.len(), 2);
                assert!(output.join("sdk/alias/empty").is_dir());
            }
        }
    }
}

#[test]
fn branching_directory_aliases_stop_at_the_materialized_entry_budget() {
    let temporary = tempfile::tempdir().unwrap();
    let archive = temporary.path().join("sdk.tar.gz");
    bounded_fixture(&archive, true);
    for policy in [
        ArchiveLinkPolicy::Materialize,
        ArchiveLinkPolicy::PreserveVerified,
    ] {
        let output = temporary.path().join(format!("out-{policy:?}"));
        fs::create_dir(&output).unwrap();
        let error = unpack_bounded(&archive, &output, 1024 * 1024, 50, policy).unwrap_err();
        assert!(
            error.to_string().contains("entry count exceeds bound"),
            "{error}"
        );
    }
}

#[test]
fn regular_member_receipts_retain_the_legacy_bytes() {
    let raw = r#"{"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":4,"executable":true}"#;
    let member: Member = serde_json::from_str(raw).unwrap();
    assert_eq!(member.symlink_target, None);
    assert_eq!(serde_json::to_string(&member).unwrap(), raw);
}

#[test]
fn redirects_resolve_on_https_and_reject_credentials_or_downgrades() {
    assert_eq!(
        redirect_location(
            "https://curl.se/download/tool.tar.gz",
            "../archive/tool.tar.gz"
        )
        .unwrap(),
        "https://curl.se/download/../archive/tool.tar.gz"
    );
    assert_eq!(
        redirect_location("https://vendor.example/tool", "/release/tool.tar.gz").unwrap(),
        "https://vendor.example/release/tool.tar.gz"
    );
    assert_eq!(
        redirect_location("https://vendor.example/tool", "//cdn.example/tool.tar.gz").unwrap(),
        "https://cdn.example/tool.tar.gz"
    );
    assert_eq!(
        redirect_location("https://vendor.example/tool?old", "?signature=new").unwrap(),
        "https://vendor.example/tool?signature=new"
    );
    for location in [
        "http://cdn.example/tool",
        "https://user:secret@cdn.example/tool",
        "/tool#fragment",
        "https://cdn.example/tool\\name",
    ] {
        assert!(redirect_location("https://vendor.example/tool", location).is_err());
    }
}
