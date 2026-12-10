#![cfg(unix)]
mod common;

use common::{Fixture, checked};
use relship::{cohort, delivery, v2};
use std::{collections::BTreeMap, fs, os::unix::fs::symlink, path::Path, process::Command};

#[test]
fn partial_go_worker_and_candidate_rebuild_need_no_rust_sdk() {
    let fixture = Fixture::new();
    let migration = delivery::migrate::propose(&fixture.root).unwrap();
    let mut config: delivery::model::Config = toml::from_str(&migration.proposed).unwrap();
    let rust_target = config.targets[0].clone();
    let go_target = v2::model::Target {
        abi: None,
        ..rust_target.clone()
    };
    if go_target != rust_target {
        config.targets.push(go_target.clone());
    }
    for product in &mut config.products {
        product.targets = vec![rust_target.key()];
    }
    fs::create_dir(fixture.root.join("go")).unwrap();
    fs::write(
        fixture.root.join("go/go.mod"),
        "module example.invalid/bird\n\ngo 1.20\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("go/main.go"),
        "package main\nimport \"fmt\"\nfunc main(){fmt.Println(\"bird 1.2.3\")}\n",
    )
    .unwrap();
    config.products.push(delivery::model::Product {
        id: "bird".into(),
        directory: "go".into(),
        binaries: vec!["bird".into()],
        build: v2::model::Builder::Go {
            version: "1.2.3".into(),
            packages: vec![".".into()],
            ldflags: vec![],
        },
        targets: vec![go_target.key()],
        assets: vec![],
        prepare: vec![],
        checks: vec![],
        version_args: vec!["--version".into()],
        version_binaries: None,
        packaging: delivery::model::ProductPackaging::default(),
    });
    config.packaging.formats = BTreeMap::from([(
        std::env::consts::OS.into(),
        vec![delivery::model::Format::TarGz, delivery::model::Format::Zip],
    )]);
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    fixture.commit();
    let plan = delivery::plan::create(&fixture.root).unwrap();
    let unit = plan
        .builds
        .iter()
        .position(|b| plan.config.products[b.product].id == "bird")
        .unwrap();
    let assignment = delivery::run::assignment(
        &plan,
        &delivery::run::RunOptions {
            units: vec![unit],
            ..Default::default()
        },
    )
    .unwrap();
    let plan_path = fixture.output("plan.json");
    let assignment_path = fixture.output("assignment.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(&assignment_path, serde_json::to_vec(&assignment).unwrap()).unwrap();

    // Only the selected language and Git are visible to the worker. Resolution
    // happened earlier on the coordinator with both SDKs available.
    let tools = fixture.output("go-worker-tools");
    fs::create_dir(&tools).unwrap();
    for name in ["git", "go"] {
        let path = checked(Command::new("sh").args(["-c", &format!("command -v {name}")])).stdout;
        let path = String::from_utf8(path).unwrap();
        symlink(
            Path::new(path.trim()).canonicalize().unwrap(),
            tools.join(name),
        )
        .unwrap();
    }
    let attempt = fixture.output("worker");
    checked(
        fixture
            .command(&[
                "worker",
                "--plan",
                plan_path.to_str().unwrap(),
                "--assignment",
                assignment_path.to_str().unwrap(),
                "--output",
                attempt.to_str().unwrap(),
            ])
            .env("PATH", &tools),
    );
    let receipt = delivery::run::status(&attempt).unwrap();
    assert_eq!(receipt.status, "complete");
    assert_eq!(receipt.payloads.len(), 1);
    assert_eq!(receipt.packages.len(), 2);
    let record = delivery::run::read_payload(&plan, &assignment, &attempt, unit).unwrap();
    assert!(
        record
            .toolchain
            .keys()
            .all(|key| !key.contains("rust") && !key.contains("cargo"))
    );

    let candidate = fixture.output("candidate");
    checked(
        fixture
            .command(&[
                "import",
                "--plan",
                plan_path.to_str().unwrap(),
                "--bundle",
                attempt.join("result").to_str().unwrap(),
                "--output",
                candidate.to_str().unwrap(),
            ])
            .env("PATH", &tools),
    );
    let key = fixture.output("key.json");
    cohort::crypto::keygen(&key, &fixture.output("public.json")).unwrap();
    let trusted = fixture.output("trusted");
    checked(
        fixture
            .command(&[
                "rebuild",
                "--plan",
                plan_path.to_str().unwrap(),
                "--candidate",
                candidate.to_str().unwrap(),
                "--key",
                key.to_str().unwrap(),
                "--output",
                trusted.to_str().unwrap(),
            ])
            .env("PATH", &tools),
    );
    let trusted_assignment: delivery::run::Assignment =
        cohort::io::read_json(&trusted.join("assignment.json")).unwrap();
    assert_eq!(trusted_assignment.units, vec![unit]);
    let receipt = delivery::run::verify_run(&fixture.root, &trusted).unwrap();
    assert_eq!(receipt.packages.len(), 2);
    for index in receipt.packages.keys() {
        let record =
            delivery::run::read_package(&plan, &trusted_assignment, &trusted, *index).unwrap();
        assert_eq!(record.candidate_match, Some(true));
        assert!(record.proof.is_some());
    }

    let unrelated = fixture.output("unrelated");
    fs::create_dir(&unrelated).unwrap();
    checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(&unrelated)
            .args(["status", "--json", "--output"])
            .arg(&trusted)
            .env("PATH", ""),
    );
    checked(
        fixture
            .command(&["verify", "--output", trusted.to_str().unwrap()])
            .env("PATH", &tools),
    );
}
