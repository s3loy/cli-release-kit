mod common;

use common::{Fixture, checked};
use ed25519_dalek::SigningKey;
use relship::{cohort, delivery, execute, plan, source, v2, v5};
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn report(f: &Fixture, attempt: &Path) -> Command {
    let mut command = f.command(&["distribution", "report", "--format", "json", "--attempt"]);
    command.arg(attempt).env("CARGO_NET_OFFLINE", "true");
    command
}

fn first(command: &mut Command) -> Value {
    let result: Value = serde_json::from_slice(&checked(command).stdout).unwrap();
    assert_eq!(result["publication_ready"], false);
    assert!(result["github"].is_null() && result["repology"].is_null());
    let rows = result["artifacts"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["product"], "sparrow");
    assert_eq!(row["version"], "0.4.2");
    assert!(row["revision"].is_null());
    assert_eq!(row["arch"], std::env::consts::ARCH);
    let executable = if cfg!(windows) {
        "sparrow.exe"
    } else {
        "sparrow"
    };
    assert_eq!(row["files"][executable]["mode"], 0o755);
    assert!(row["files"][executable]["size"].as_u64().unwrap() > 0);
    row.clone()
}

fn rejected(command: &mut Command) {
    let result = command.output().unwrap();
    assert!(!result.status.success());
    assert!(
        result.stdout.is_empty(),
        "a failed report must not expose rows"
    );
}

#[test]
fn stable_reads_the_final_archive_and_refuses_tampering_or_skipped_checks() {
    let f = Fixture::new();
    let plan = plan::create(&f.root).unwrap();
    let dir = f.output("attempt");
    let receipt = execute::run(&f.root, &plan, &dir, false).unwrap();
    let row = first(&mut report(&f, &dir));
    let file = dir.join("verified").join(&receipt.artifacts[0].filename);
    assert_eq!(row["source_id"], plan.source.commit);
    assert_eq!(row["name"], receipt.artifacts[0].filename);
    assert_eq!(row["target"], plan.outputs[0].target);
    assert_eq!(row["sha256"], source::file_digest(&file).unwrap());
    assert_eq!(row["size"], fs::metadata(&file).unwrap().len());
    assert_eq!(row["files"]["README.md"]["mode"], 0o644);
    assert_eq!(
        row["files"]["README.md"]["sha256"],
        source::digest(b"Sparrow fixture\n")
    );
    rejected(report(&f, &dir).arg("--policy").arg(f.output("unused")));
    let extra = dir.join("verified").join("extra.zip");
    fs::write(&extra, "extra").unwrap();
    rejected(&mut report(&f, &dir));
    fs::remove_file(extra).unwrap();
    fs::write(file, "changed").unwrap();
    rejected(&mut report(&f, &dir));
    let skipped = f.output("skipped");
    execute::run(&f.root, &plan, &skipped, true).unwrap();
    rejected(&mut report(&f, &skipped));
}

fn reconfigure(f: &Fixture, schema: u32) {
    fs::remove_file(f.root.join("release.toml")).unwrap();
    let init = match schema {
        2 => v2::plan::initialize,
        3 => delivery::plan::initialize,
        4 => v5::plan::initialize,
        _ => panic!("unknown test configuration"),
    };
    init(&f.root, ".", "rust", None).unwrap();
    f.commit();
}

#[test]
fn schema_two_and_worker_archive_reports_use_the_planned_unit() {
    let f = Fixture::new();
    reconfigure(&f, 2);
    let plan = v2::plan::create(&f.root).unwrap();
    let local = f.output("local");
    v2::run::execute(&f.root, &plan, &local, false).unwrap();
    let row = first(&mut report(&f, &local));
    assert_eq!(row["target"], plan.config.targets[0].key());
    assert_eq!(row["name"], plan.units[0].filename);

    let plan = cohort::plan::create(&f.root).unwrap();
    let key = SigningKey::from_bytes(&[10; 32]);
    let policy = cohort::model::Policy {
        schema: 1,
        trusted_keys: vec![trusted_key(&key)],
    };
    let assignment = cohort::plan::assignment(
        &plan,
        vec![0],
        vec![],
        false,
        Some(cohort::crypto::public_key(&key)),
        None,
    )
    .unwrap();
    let worker = f.output("worker");
    cohort::run::execute(&f.root, &plan, &assignment, &worker, false, &[], Some(&key)).unwrap();
    let row = first(&mut report(&f, &worker));
    assert_eq!(row["name"], plan.units[0].filename);
    assert_eq!(row["source_id"], plan.source.commit);
    assert!(row["evidence"].as_str().unwrap().contains("local worker"));
    let bundle = f.output("bundle");
    cohort::bundle::export_run(&f.root, &worker, &bundle).unwrap();
    cohort::bundle::merge(&f.root, &plan, &[bundle], &policy, &f.output("collection")).unwrap();
    check_merge(&f, &policy);
}

#[test]
fn a_successful_subset_cannot_stand_in_for_the_whole_release() {
    let f = Fixture::new();
    reconfigure(&f, 2);
    let mut config = v2::contract::load(&f.root).unwrap();
    let mut second = config.products[0].clone();
    second.id = "sparrow-extra".into();
    config.products.push(second);
    fs::write(
        f.root.join("release.toml"),
        toml::to_string(&config).unwrap(),
    )
    .unwrap();
    f.commit();
    let plan = cohort::plan::create(&f.root).unwrap();
    assert_eq!(plan.units.len(), 2);
    let assignment = cohort::plan::assignment(&plan, vec![1], vec![], false, None, None).unwrap();
    let worker = f.output("subset");
    cohort::run::execute(&f.root, &plan, &assignment, &worker, false, &[], None).unwrap();
    let receipt = cohort::run::verify_run(&f.root, &worker).unwrap();
    assert_eq!(receipt.status, "complete");
    rejected(&mut report(&f, &worker));
}

fn trusted_key(key: &SigningKey) -> cohort::model::TrustedKey {
    cohort::model::TrustedKey {
        public_key: cohort::crypto::public_key(key),
        products: vec!["sparrow".into()],
        targets: vec![],
        source_commit: None,
        engine_source_id: None,
    }
}

fn check_merge(f: &Fixture, policy: &impl serde::Serialize) {
    let local = first(&mut report(f, &f.output("worker")));
    let collection = f.output("collection");
    rejected(&mut report(f, &collection));
    let path = f.output("policy.toml");
    fs::write(&path, "schema = 1\ntrusted-keys = []\n").unwrap();
    rejected(report(f, &collection).arg("--policy").arg(&path));
    fs::write(&path, toml::to_string(policy).unwrap()).unwrap();
    let mut command = report(f, &collection);
    command.arg("--policy").arg(&path);
    let merged = first(&mut command);
    assert_eq!(merged["sha256"], local["sha256"]);
    assert_eq!(merged["files"], local["files"]);
    assert!(
        merged["evidence"]
            .as_str()
            .unwrap()
            .contains("policy-authorized")
    );
    fs::write(
        collection
            .join("verified")
            .join(merged["name"].as_str().unwrap()),
        "tamper",
    )
    .unwrap();
    rejected(&mut command);
}

#[test]
fn delivery_collection_requires_its_policy_and_rechecks_selected_bytes() {
    let f = Fixture::new();
    reconfigure(&f, 3);
    let p = delivery::plan::create(&f.root).unwrap();
    let key = SigningKey::from_bytes(&[11; 32]);
    let policy = cohort::model::Policy {
        schema: 1,
        trusted_keys: vec![trusted_key(&key)],
    };
    let assignment = delivery::run::assignment(
        &p,
        &delivery::run::RunOptions {
            trusted_key: Some(cohort::crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let worker = f.output("worker");
    delivery::run::execute(
        &f.root,
        &p,
        &assignment,
        &worker,
        false,
        &[],
        Some(&key),
        None,
    )
    .unwrap();
    let bundle = f.output("bundle");
    delivery::bundle::export_run(&f.root, &worker, &bundle).unwrap();
    delivery::bundle::merge(&f.root, &p, &[bundle], &policy, &f.output("collection")).unwrap();
    check_merge(&f, &policy);
}

#[test]
fn catalog_collection_requires_a_matching_runtime_policy() {
    let f = Fixture::new();
    reconfigure(&f, 4);
    let p = v5::plan::create(&f.root).unwrap();
    let key = SigningKey::from_bytes(&[12; 32]);
    let policy = v5::proof::Policy {
        schema: 5,
        trusted_keys: vec![trusted_key(&key)],
        allowed_runtime_constraints: vec![v5::model::RuntimeConstraint::default()],
    };
    let assignment = v5::run::assignment(
        &p,
        &v5::run::RunOptions {
            trusted_key: Some(cohort::crypto::public_key(&key)),
            ..Default::default()
        },
    )
    .unwrap();
    let worker = f.output("worker");
    v5::run::execute(
        &f.root,
        &p,
        &assignment,
        &worker,
        false,
        &[],
        Some(&key),
        None,
        &v5::runtime::RuntimeTools::default(),
    )
    .unwrap();
    let bundle = f.output("bundle");
    v5::bundle::export_run(&f.root, &worker, &bundle).unwrap();
    v5::bundle::merge(&f.root, &p, &[bundle], &policy, &f.output("collection")).unwrap();
    check_merge(&f, &policy);
}
