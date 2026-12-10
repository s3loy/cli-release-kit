mod common;

use common::{Fixture, checked};
use relship::{delivery, v5};
use std::{fs, process::Command};

#[test]
fn catalog_is_source_free_and_exposes_compiler_and_distribution_constraints() {
    let unrelated = tempfile::tempdir().unwrap();
    let output = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(unrelated.path())
            .args(["targets", "--builder", "go", "--json"])
            .env("PATH", ""),
    );
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for id in [
        "linux-armv6-softfloat",
        "linux-armv6-hardfloat",
        "linux-armv7-softfloat",
        "linux-armv7-hardfloat",
        "linux-386-sse2",
    ] {
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["target"]["id"] == id)
            .unwrap();
        assert_eq!(row["target"]["libc"], "none");
        assert_eq!(row["target"]["c-abi"], "not-applicable");
        assert_eq!(row["formats"].as_array().unwrap().len(), 7);
    }
    let output = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(unrelated.path())
            .args(["targets", "--builder", "rust"])
            .env("PATH", ""),
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("linux-i686-gnu [rust] i686-unknown-linux-gnu"),
        "{text}"
    );
    assert!(text.contains("package arch armhf"), "{text}");
    assert!(
        text.contains("Debian armhf deployment requires ARMv7"),
        "{text}"
    );
    assert!(
        text.contains("does not establish ARMv6 Debian qualification"),
        "{text}"
    );
    assert!(
        text.contains("APK has no cataloged soft-float ARM architecture"),
        "{text}"
    );
}

#[test]
fn explicit_migration_preserves_exact_backup_and_does_not_apply_during_review() {
    let fixture = Fixture::new();
    let intermediate = delivery::migrate::propose(&fixture.root).unwrap();
    let path = fixture.root.join("release.toml");
    fs::write(&path, &intermediate.proposed).unwrap();
    fixture.commit();
    let before = fs::read(&path).unwrap();
    let backup = fixture.root.join("release.toml.schema-3.backup");
    let output = checked(&mut fixture.command(&["migrate", "--schema", "4"]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Review only"));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!backup.exists());
    checked(&mut fixture.command(&["migrate", "--schema", "4", "--apply"]));
    assert_eq!(fs::read(&backup).unwrap(), before);
    let migrated: v5::model::Config = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(migrated.schema, 4);
    assert!(
        migrated
            .targets
            .iter()
            .all(|t| t.runtime == Default::default())
    );
    let output = fixture.cli(&["migrate", "--schema", "3"]);
    assert!(!output.status.success());
    assert_eq!(fs::read(&backup).unwrap(), before);
}

#[test]
fn legacy_protocol_rejects_runtime_overrides_before_attempt_creation() {
    let fixture = Fixture::new();
    // This dispatch marker is intentionally not a valid plan. The CLI must reject
    // protocol-incompatible flags before attempting to validate or execute it.
    let plan = fixture.output("legacy-dispatch.json");
    fs::write(&plan, br#"{"schema":4}"#).unwrap();
    for (index, flag) in ["--emulator", "--rootfs"].iter().enumerate() {
        let attempt = fixture.output(&format!("attempt-{index}"));
        let output = fixture.cli(&[
            "rehearse",
            "--plan",
            plan.to_str().unwrap(),
            "--output",
            attempt.to_str().unwrap(),
            flag,
            "qemu-arm=/missing/tool",
        ]);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("require execution protocol 5"), "{error}");
        assert!(!attempt.exists());
    }
}
