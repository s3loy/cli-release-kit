mod common;

use anyhow::{Result, ensure};
use relship::settings::Snapshot;
use std::{fs, path::PathBuf, process::Command};
use tempfile::TempDir;

const ORIGINAL: &str = "# Preserve the reviewed bytes.\nschema = 4\n";
const PROPOSED: &str = "# Preserve the reviewed bytes.\nschema = 4\n# Reviewed edit\n";

fn fixture() -> (TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("release.toml"), ORIGINAL).unwrap();
    (temporary, root)
}

fn validate(text: &str) -> Result<()> {
    let _: toml::Value = toml::from_str(text)?;
    Ok(())
}

fn assert_only_config(root: &std::path::Path) {
    let entries: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["release.toml"]);
}

#[test]
fn shared_transaction_validates_the_written_candidate_and_preserves_exact_bytes() {
    let (_temporary, root) = fixture();
    let snapshot = Snapshot::load(&root).unwrap();
    let mut validations = 0;
    snapshot
        .save(PROPOSED, |candidate| {
            validations += 1;
            assert_eq!(candidate, PROPOSED);
            if validations == 2 {
                assert_eq!(
                    fs::read_to_string(root.join("release.toml")).unwrap(),
                    ORIGINAL
                );
                assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
            }
            validate(candidate)
        })
        .unwrap();
    assert_eq!(validations, 2);
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        PROPOSED
    );
    assert_only_config(&root);
}

#[test]
fn shared_transaction_rejects_file_replacement_even_with_identical_bytes() {
    let (_temporary, root) = fixture();
    let snapshot = Snapshot::load(&root).unwrap();
    let replacement = root.join("replacement.toml");
    fs::write(&replacement, ORIGINAL).unwrap();
    fs::rename(replacement, root.join("release.toml")).unwrap();
    let error = snapshot.save(PROPOSED, validate).unwrap_err();
    assert!(error.to_string().contains("changed on disk"), "{error:#}");
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        ORIGINAL
    );
    assert_only_config(&root);
}

#[test]
fn shared_transaction_rejects_a_replaced_directory_with_the_original_file() {
    let (_temporary, root) = fixture();
    let snapshot = Snapshot::load(&root).unwrap();
    let moved = root.with_file_name("moved");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir(&root).unwrap();
    fs::hard_link(moved.join("release.toml"), root.join("release.toml")).unwrap();
    let error = snapshot.save(PROPOSED, validate).unwrap_err();
    assert!(error.to_string().contains("directory changed"), "{error:#}");
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        ORIGINAL
    );
    assert_eq!(
        fs::read_to_string(moved.join("release.toml")).unwrap(),
        ORIGINAL
    );
    assert_only_config(&root);
    assert_only_config(&moved);
}

#[test]
fn shared_transaction_rechecks_concurrent_edits_after_candidate_validation() {
    let (_temporary, root) = fixture();
    let snapshot = Snapshot::load(&root).unwrap();
    let external = format!("{ORIGINAL}# Concurrent change\n");
    let mut validations = 0;
    let error = snapshot
        .save(PROPOSED, |candidate| {
            validations += 1;
            if validations == 2 {
                fs::write(root.join("release.toml"), &external)?;
            }
            validate(candidate)
        })
        .unwrap_err();
    assert!(error.to_string().contains("changed on disk"), "{error:#}");
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        external
    );
    assert_only_config(&root);
}

#[test]
fn shared_transaction_removes_the_temporary_file_when_candidate_validation_fails() {
    let (_temporary, root) = fixture();
    let snapshot = Snapshot::load(&root).unwrap();
    let mut validations = 0;
    let error = snapshot
        .save(PROPOSED, |candidate| {
            validations += 1;
            ensure!(validations != 2, "candidate rejected after write");
            validate(candidate)
        })
        .unwrap_err();
    assert!(format!("{error:#}").contains("candidate rejected after write"));
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        ORIGINAL
    );
    assert_only_config(&root);
}

#[test]
fn help_describes_current_capabilities_without_obsolete_schema_restrictions() {
    for (command, required, obsolete) in [
        (
            "init",
            "multi-product configuration",
            "opting in creates schema 2",
        ),
        (
            "doctor",
            "release configuration and local toolchains",
            "local Cargo toolchain",
        ),
        (
            "plan",
            "configuration capabilities",
            "Execution protocol for schema 2",
        ),
        (
            "rehearse",
            "native Linux packages",
            "native protocol-4 packages",
        ),
        (
            "verify",
            "any merged worker collection",
            "merged protocol-3 collection",
        ),
        (
            "assign",
            "planned worker builds and packages",
            "protocol-3 work",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .args([command, "--help"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{command}: {output:?}");
        let help = String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(help.contains(required), "{command}: {help}");
        assert!(!help.contains(obsolete), "{command}: {help}");
    }
}

#[cfg(unix)]
#[test]
fn catalog_settings_rejects_identical_bytes_file_replacement_after_review() {
    use common::{Fixture, terminal::Session};

    let fixture = Fixture::new();
    let migration = relship::v5::migrate::propose(&fixture.root).unwrap();
    let path = fixture.root.join("release.toml");
    fs::write(&path, migration.proposed).unwrap();
    fixture.commit();
    let before = fs::read(&path).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Choose native or controlled-emulator runtime");
    session.choose(4);
    session.until("Package format scope");
    session.until("Product sparrow");
    session.choose(1);
    session.until("Operating system for package formats");
    session.until("Windows");
    session.choose(1);
    session.until("Choose package formats (Space toggles)");
    session.send(b"\x1b[B \r");
    session.until("Save exactly this release.toml proposal?");
    let replacement = fixture.root.join("replacement.toml");
    fs::write(&replacement, &before).unwrap();
    fs::rename(&replacement, &path).unwrap();
    session.send(b"y");
    session.until("release.toml changed after review");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(fs::read_dir(&fixture.root).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".release.toml.")
    }));
}
