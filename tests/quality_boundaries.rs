use relship::{archive, cohort::io::read_json, config};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Component, Path},
};
use tempfile::tempdir;

#[test]
fn path_properties_reject_traversal_and_nonportable_components() {
    for value in [
        "",
        ".",
        "..",
        "../escape",
        "a/../b",
        "a//b",
        "/absolute",
        "C:/windows",
        r"a\b",
        "trailing/",
        "name.",
        "name ",
        "NUL",
        "com1.txt",
        "bad\u{0}path",
        "bad|name",
    ] {
        assert!(config::relative(value).is_err(), "accepted {value:?}");
        assert!(
            config::safe_join(Path::new("."), value).is_err(),
            "joined {value:?}"
        );
    }

    let root = tempdir().unwrap();
    for value in ["a", "a/b", "bin/tool", "path.with.dots/file", "名字/文件"] {
        let joined = config::safe_join(root.path(), value).unwrap();
        assert!(joined.starts_with(root.path()));
        assert!(
            joined
                .strip_prefix(root.path())
                .unwrap()
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        );
    }
}

#[cfg(unix)]
#[test]
fn safe_join_rejects_symlink_components() {
    use std::os::unix::fs::symlink;

    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    symlink(outside.path(), root.path().join("link")).unwrap();
    assert!(config::safe_join(root.path(), "link/escape").is_err());
}

#[test]
fn release_toml_is_strict_about_keys_and_duplicates() {
    assert!(
        toml::from_str::<relship::model::Config>(
            r#"
            schema = 1
            targets = ["x86_64-unknown-linux-gnu"]
            unexpected = true
            [[products]]
            package = "app"
            binaries = ["app"]
            "#
        )
        .is_err()
    );
    assert!(
        toml::from_str::<relship::model::Config>(
            r#"
            schema = 1
            schema = 1
            targets = ["x86_64-unknown-linux-gnu"]
            [[products]]
            package = "app"
            binaries = ["app"]
            "#
        )
        .is_err()
    );
}

#[test]
fn strict_json_rejects_duplicate_and_unknown_keys() {
    let directory = tempdir().unwrap();
    let duplicate = directory.path().join("duplicate.json");
    fs::write(&duplicate, r#"{"a":1,"a":2}"#).unwrap();
    assert!(read_json::<BTreeMap<String, u32>>(&duplicate).is_err());

    let nested = directory.path().join("nested.json");
    fs::write(&nested, r#"{"outer":{"a":1,"a":2}}"#).unwrap();
    assert!(read_json::<BTreeMap<String, serde_json::Value>>(&nested).is_err());

    let unknown = directory.path().join("receipt.json");
    fs::write(
        &unknown,
        r#"{
            "schema": 1,
            "implementation": "test",
            "plan_id": "plan",
            "status": "failed",
            "publication_ready": false,
            "toolchain": {},
            "artifacts": [],
            "error": null,
            "unexpected": true
        }"#,
    )
    .unwrap();
    assert!(read_json::<relship::model::Receipt>(&unknown).is_err());
}

#[test]
fn zip_member_paths_and_duplicates_are_rejected() {
    let directory = tempdir().unwrap();

    let traversal = directory.path().join("traversal.zip");
    let mut writer = zip::ZipWriter::new(File::create(&traversal).unwrap());
    writer
        .start_file("../escape", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"escape").unwrap();
    writer.finish().unwrap();
    assert!(archive::inspect(&traversal).is_err());

    let duplicate = directory.path().join("duplicate.zip");
    let mut writer = zip::ZipWriter::new(File::create(&duplicate).unwrap());
    for (name, bytes) in [("one", b"first".as_slice()), ("two", b"second".as_slice())] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    let mut bytes = fs::read(&duplicate).unwrap();
    for index in 0..bytes.len() - 3 {
        if &bytes[index..index + 3] == b"two" {
            bytes[index..index + 3].copy_from_slice(b"one");
        }
    }
    fs::write(&duplicate, bytes).unwrap();
    assert!(archive::inspect(&duplicate).is_err());
}
