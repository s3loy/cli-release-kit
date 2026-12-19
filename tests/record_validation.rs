use relship::{cohort, delivery, v2, v5};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug)]
enum Protocol {
    Cohort,
    Delivery,
    V5,
}

const PROTOCOLS: [Protocol; 3] = [Protocol::Cohort, Protocol::Delivery, Protocol::V5];

impl Protocol {
    fn receipt(self) -> Value {
        let mut receipt = json!({
            "schema": match self {
                Self::Cohort => cohort::model::SCHEMA,
                Self::Delivery => delivery::model::SCHEMA,
                Self::V5 => v5::model::SCHEMA,
            },
            "plan_id": "a".repeat(64),
            "assignment_id": "b".repeat(64),
            "engine_source_id": "c".repeat(64),
            "status": "running",
            "started_at_ms": 10,
            "updated_at_ms": 20,
            "finished_at_ms": null,
            "invocations": [{
                "id": "d".repeat(32),
                "status": "running",
                "started_at_ms": 12,
                "finished_at_ms": null,
                "tasks": [{
                    "id": "u0-build",
                    "state": "running",
                    "elapsed_ms": 0,
                    "error": null,
                    "log": "logs/u0-build",
                }],
                "toolchain": {},
                "error": null,
            }],
            "error": null,
        });
        match self {
            Self::Cohort => receipt["units"] = json!({}),
            Self::Delivery | Self::V5 => {
                receipt["payloads"] = json!({});
                receipt["packages"] = json!({});
            }
        }
        receipt
    }

    fn status(self, path: &Path) -> anyhow::Result<Value> {
        match self {
            Self::Cohort => Ok(serde_json::to_value(cohort::run::status(path)?)?),
            Self::Delivery => Ok(serde_json::to_value(delivery::run::status(path)?)?),
            Self::V5 => Ok(serde_json::to_value(v5::run::status(path)?)?),
        }
    }
}

fn write_receipt(path: &Path, receipt: &Value) {
    fs::write(
        path.join("receipt.json"),
        serde_json::to_vec(receipt).unwrap(),
    )
    .unwrap();
}

#[test]
fn every_status_rejects_malformed_invocation_journals() {
    type Mutation = (&'static str, fn(&mut Value));
    let attacks: &[Mutation] = &[
        ("invalid invocation id", |v| {
            v["invocations"][0]["id"] = json!("../invocation")
        }),
        ("duplicate invocation", |v| {
            let invocation = v["invocations"][0].clone();
            v["invocations"].as_array_mut().unwrap().push(invocation);
        }),
        ("unknown invocation status", |v| {
            v["invocations"][0]["status"] = json!("other")
        }),
        ("invocation precedes attempt", |v| {
            v["invocations"][0]["started_at_ms"] = json!(9)
        }),
        ("invocation starts in the future", |v| {
            v["invocations"][0]["started_at_ms"] = json!(21)
        }),
        ("running invocation has a completion time", |v| {
            v["invocations"][0]["finished_at_ms"] = json!(15)
        }),
        ("running invocation has an error", |v| {
            v["invocations"][0]["error"] = json!("unexpected")
        }),
        ("invalid task id", |v| {
            v["invocations"][0]["tasks"][0]["id"] = json!("../build")
        }),
        ("duplicate task id", |v| {
            let task = v["invocations"][0]["tasks"][0].clone();
            v["invocations"][0]["tasks"]
                .as_array_mut()
                .unwrap()
                .push(task);
        }),
        ("several running tasks", |v| {
            let mut task = v["invocations"][0]["tasks"][0].clone();
            task["id"] = json!("u1-build");
            task["log"] = json!("logs/u1-build");
            v["invocations"][0]["tasks"]
                .as_array_mut()
                .unwrap()
                .push(task);
        }),
        ("unsafe task log", |v| {
            v["invocations"][0]["tasks"][0]["log"] = json!("../secret")
        }),
        ("failed task lacks an error", |v| {
            v["invocations"][0]["tasks"][0]["state"] = json!("failed")
        }),
        ("running task has an error", |v| {
            v["invocations"][0]["tasks"][0]["error"] = json!("unexpected")
        }),
        ("finished invocation has pending work", |v| {
            v["invocations"][0]["status"] = json!("complete");
            v["invocations"][0]["finished_at_ms"] = json!(18);
            v["invocations"][0]["tasks"][0]["state"] = json!("pending");
        }),
        ("successful invocation has blocked work", |v| {
            v["invocations"][0]["status"] = json!("complete");
            v["invocations"][0]["finished_at_ms"] = json!(18);
            v["invocations"][0]["tasks"][0]["state"] = json!("blocked");
            v["invocations"][0]["tasks"][0]["error"] = json!("blocked");
        }),
        ("failed receipt lacks an error", |v| {
            v["status"] = json!("failed");
            v["finished_at_ms"] = json!(20);
        }),
        ("completed receipt has a running invocation", |v| {
            v["status"] = json!("complete");
            v["finished_at_ms"] = json!(20);
        }),
        ("receipt finishes after update", |v| {
            v["status"] = json!("complete");
            v["finished_at_ms"] = json!(21);
        }),
    ];
    let directory = tempfile::tempdir().unwrap();
    for protocol in PROTOCOLS {
        for (name, attack) in attacks {
            let mut receipt = protocol.receipt();
            attack(&mut receipt);
            write_receipt(directory.path(), &receipt);
            assert!(
                protocol.status(directory.path()).is_err(),
                "{protocol:?}: {name}"
            );
        }
    }
}

#[test]
fn every_status_preserves_valid_failure_interruption_resume_and_completion_snapshots() {
    let directory = tempfile::tempdir().unwrap();
    for protocol in PROTOCOLS {
        let running = protocol.receipt();
        let mut failed = running.clone();
        failed["status"] = json!("failed");
        failed["finished_at_ms"] = json!(20);
        failed["error"] = json!("compiler failed");
        failed["invocations"][0]["status"] = json!("failed");
        failed["invocations"][0]["finished_at_ms"] = json!(19);
        failed["invocations"][0]["error"] = json!("compiler failed");
        failed["invocations"][0]["tasks"][0]["state"] = json!("blocked");
        failed["invocations"][0]["tasks"][0]["error"] = json!("invocation failed");

        let mut decision = failed.clone();
        decision["status"] = json!("needs-decision");
        decision["error"] = json!("retry decision required");
        decision["invocations"][0]["status"] = json!("interrupted");

        let mut resumed = running.clone();
        resumed["invocations"] = json!([
            decision["invocations"][0].clone(),
            running["invocations"][0].clone(),
        ]);
        resumed["invocations"][1]["id"] = json!("e".repeat(32));
        resumed["invocations"][1]["started_at_ms"] = json!(19);

        let mut complete = resumed.clone();
        complete["status"] = json!("complete");
        complete["finished_at_ms"] = json!(20);
        complete["invocations"][1]["status"] = json!("complete");
        complete["invocations"][1]["finished_at_ms"] = json!(20);
        complete["invocations"][1]["tasks"][0]["state"] = json!("succeeded");

        let mut build_only = complete.clone();
        build_only["status"] = json!("build-only");
        build_only["invocations"][1]["status"] = json!("build-only");
        build_only["invocations"][1]["tasks"][0]["state"] = json!("skipped");
        build_only["invocations"][1]["tasks"][0]["error"] =
            json!("runtime verification disabled by assignment");

        for receipt in [running, failed, decision, resumed, complete, build_only] {
            write_receipt(directory.path(), &receipt);
            assert_eq!(
                protocol.status(directory.path()).unwrap(),
                receipt,
                "{protocol:?}"
            );
        }
    }
}

#[test]
fn ambiguous_json_diagnostics_escape_unsafe_keys() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("plan.json");
    fs::write(&path, r#"{"\u001b[31m":1,"\u001b[31m":2}"#).unwrap();
    let error = cohort::io::read_json::<Value>(&path).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("duplicate JSON key"));
    assert!(!message.contains('\u{1b}'));
}

#[test]
fn all_plan_readers_reject_duplicate_map_keys_and_keep_path_context() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("plan.json");
    fs::write(&path, r#"{"files":{"member":"first","member":"second"}}"#).unwrap();
    let errors = [
        cohort::io::read_json::<Value>(&path).unwrap_err(),
        v2::plan::read_json::<Value>(&path).unwrap_err(),
        v2::run::read_json::<Value>(&path).unwrap_err(),
        relship::plan::load(&path).unwrap_err(),
        v2::plan::load(&path).unwrap_err(),
        cohort::plan::load(&path).unwrap_err(),
        delivery::plan::load(&path).unwrap_err(),
        v5::plan::load(&path).unwrap_err(),
        relship::verify::verify(directory.path(), directory.path()).unwrap_err(),
    ];
    for error in errors {
        let message = format!("{error:#}");
        assert!(message.contains("duplicate JSON key: member"), "{message}");
        assert!(message.contains(path.to_str().unwrap()), "{message}");
    }
}

#[test]
fn shared_json_reader_preserves_valid_data_and_enforces_resource_limits() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("saved.json");
    let contents =
        r#" { "map": {"1": "value"}, "items": [true, null, -12, 0.5, 18446744073709551615] } "#;
    fs::write(&path, contents).unwrap();
    let expected: Value = serde_json::from_str(contents).unwrap();
    assert_eq!(cohort::io::read_json::<Value>(&path).unwrap(), expected);
    assert_eq!(v2::plan::read_json::<Value>(&path).unwrap(), expected);
    assert_eq!(v2::run::read_json::<Value>(&path).unwrap(), expected);
    fs::File::create(&path)
        .unwrap()
        .set_len(cohort::io::JSON_LIMIT + 1)
        .unwrap();
    for error in [
        cohort::io::read_json::<Value>(&path).unwrap_err(),
        v2::plan::read_json::<Value>(&path).unwrap_err(),
        v2::run::read_json::<Value>(&path).unwrap_err(),
        relship::plan::load(&path).unwrap_err(),
    ] {
        let message = format!("{error:#}");
        assert!(message.contains("JSON exceeds 16 MiB"), "{message}");
        assert!(message.contains(path.to_str().unwrap()), "{message}");
    }
}

#[cfg(unix)]
#[test]
fn all_plan_readers_reject_symlinks() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("target.json");
    let link = directory.path().join("plan.json");
    fs::write(&target, "{}").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    for error in [
        cohort::io::read_json::<Value>(&link).unwrap_err(),
        v2::plan::read_json::<Value>(&link).unwrap_err(),
        v2::run::read_json::<Value>(&link).unwrap_err(),
        relship::plan::load(&link).unwrap_err(),
        v2::plan::load(&link).unwrap_err(),
        cohort::plan::load(&link).unwrap_err(),
        delivery::plan::load(&link).unwrap_err(),
        v5::plan::load(&link).unwrap_err(),
    ] {
        let message = format!("{error:#}");
        assert!(message.contains("JSON must be a regular file"), "{message}");
        assert!(message.contains(link.to_str().unwrap()), "{message}");
    }
}

#[test]
fn json_io_errors_identify_the_operation_and_path() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bundle.json");
    let error = cohort::io::read_json::<Value>(&path).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("inspect JSON file"), "{message}");
    assert!(message.contains(path.to_str().unwrap()), "{message}");

    let path = directory.path().join("missing/receipt.json");
    let error = cohort::io::write_json_atomic(&path, &json!({})).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("create temporary JSON file"), "{message}");
    assert!(message.contains("missing/receipt.json.tmp-"), "{message}");
}
