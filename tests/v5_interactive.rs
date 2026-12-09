#![cfg(unix)]
mod common;

use common::{Fixture, terminal::Session};
use relship::{
    delivery::model::{Format, InstallMapping, NativeMetadata},
    v5::{self, model::*},
};
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt};

fn catalog_fixture() -> Fixture {
    let fixture = Fixture::new();
    let proposal = v5::migrate::propose(&fixture.root).unwrap();
    fs::write(
        fixture.root.join("release.toml"),
        format!("# retained catalog contract\n{}", proposal.proposed),
    )
    .unwrap();
    fixture.commit();
    fixture
}

fn save_config(fixture: &Fixture, config: &Config) {
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(config).unwrap(),
    )
    .unwrap();
}

fn exit_settings(session: &mut Session) {
    session.until("Choose native or controlled-emulator runtime");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
}

fn choose_formats(session: &mut Session, scope: usize, os: &str, inherit: bool) {
    session.until("Choose native or controlled-emulator runtime");
    session.choose(4);
    session.until("Package format scope");
    session.until("Product sparrow");
    session.choose(scope);
    session.until("Operating system for package formats");
    session.until("Windows");
    session.choose(match os {
        "linux" => 1,
        "macos" => 2,
        "windows" => 3,
        _ => panic!("unexpected OS"),
    });
    if scope >= 2 {
        session.until("Cancel settings edit");
        session.choose(usize::from(inherit));
    }
    if !inherit {
        session.until("Choose package formats (Space toggles)");
    }
}

#[test]
fn format_cancel_save_override_and_inherit_preserve_other_contract_fields() {
    let fixture = catalog_fixture();
    let path = fixture.root.join("release.toml");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let before = fs::read(&path).unwrap();
    let os = std::env::consts::OS;
    let second = usize::from(os != "windows");
    let mut cancel = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut cancel, 1, os, false);
    for _ in 0..second {
        cancel.send(b"\x1b[B");
    }
    cancel.send(b" \r");
    cancel.until("Save exactly this release.toml proposal?");
    assert!(cancel.output.contains("--- current release.toml"));
    assert!(cancel.output.contains("+++ proposed release.toml"));
    cancel.send(b"n");
    exit_settings(&mut cancel);
    assert_eq!(fs::read(&path).unwrap(), before);

    let mut global = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut global, 1, os, false);
    for _ in 0..second {
        global.send(b"\x1b[B");
    }
    global.send(b" \r");
    global.until("Save exactly this release.toml proposal?");
    global.send(b"y");
    exit_settings(&mut global);
    assert_eq!(
        v5::config::load(&fixture.root).unwrap().packaging.formats[os],
        vec![Format::TarGz, Format::Zip]
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.starts_with("# retained catalog contract\n"));
    assert!(saved.contains("README.md"));

    let mut product = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut product, 2, os, false);
    product.send(b" \r");
    product.until("Save exactly this release.toml proposal?");
    product.send(b"y");
    exit_settings(&mut product);
    assert_eq!(
        v5::config::load(&fixture.root).unwrap().products[0]
            .packaging
            .formats[os],
        vec![Format::Zip]
    );

    let mut inherit = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut inherit, 2, os, true);
    inherit.until("Save exactly this release.toml proposal?");
    inherit.send(b"y");
    exit_settings(&mut inherit);
    let config = v5::config::load(&fixture.root).unwrap();
    assert!(!config.products[0].packaging.formats.contains_key(os));
    assert_eq!(
        v5::config::effective_formats(&config, 0, os),
        vec![Format::TarGz, Format::Zip]
    );
    assert!(
        v5::plan::create(&fixture.root).is_err(),
        "settings edits must remain source-bound until committed"
    );
}

#[test]
fn concurrent_contract_change_is_never_replaced_by_a_reviewed_proposal() {
    let fixture = catalog_fixture();
    let path = fixture.root.join("release.toml");
    let mut session = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut session, 1, "linux", false);
    session.send(b"\x1b[B \r");
    session.until("Save exactly this release.toml proposal?");
    let changed = format!(
        "# changed while reviewing\n{}",
        fs::read_to_string(&path).unwrap()
    );
    fs::write(&path, &changed).unwrap();
    session.send(b"y");
    session.until("release.toml changed after review");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
}

#[test]
fn explicit_catalog_upgrade_requires_consent_and_keeps_exact_original_backup() {
    let fixture = Fixture::new();
    let path = fixture.root.join("release.toml");
    let before = fs::read(&path).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Review upgrade to catalog schema 4");
    session.choose(5);
    session.until("Save this catalog schema-4 upgrade and original backup?");
    assert!(session.output.contains("--- current release.toml"));
    assert!(session.output.contains("+++ proposed release.toml"));
    session.send(b"n");
    session.until("Review upgrade to catalog schema 4");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!fixture.root.join("release.toml.schema-1.backup").exists());
    session.choose(5);
    session.until("Save this catalog schema-4 upgrade and original backup?");
    session.send(b"y");
    exit_settings(&mut session);
    let config = v5::config::load(&fixture.root).unwrap();
    assert_eq!(config.schema, 4);
    assert!(
        config
            .targets
            .iter()
            .all(|t| t.runtime == RuntimeConstraint::default())
    );
    assert_eq!(
        fs::read(fixture.root.join("release.toml.schema-1.backup")).unwrap(),
        before
    );
}

#[test]
fn catalog_explains_ambiguous_arm_and_every_new_profile_without_silent_aliases() {
    let fixture = catalog_fixture();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Choose native or controlled-emulator runtime");
    session.choose(2);
    session.until("pkg / dmg / msi / msix / exe installers: unavailable.");
    assert!(
        session
            .output
            .contains("Bare ARM and ARM32 aliases are ambiguous")
    );
    for id in [
        "linux-armv6-gnueabi",
        "linux-armv6-gnueabihf",
        "linux-armv7-gnueabi",
        "linux-armv7-gnueabihf",
        "linux-i686-gnu",
        "linux-armv6-softfloat",
        "linux-armv6-hardfloat",
        "linux-armv7-softfloat",
        "linux-armv7-hardfloat",
        "linux-386-sse2",
    ] {
        assert!(
            session.output.contains(id),
            "missing {id}: {}",
            session.output
        );
    }
    assert!(
        session.output.contains("unavailable —"),
        "format restrictions must expose catalog reasons"
    );
    exit_settings(&mut session);
}

#[test]
fn controlled_emulator_pins_are_reviewed_and_local_paths_are_not_saved() {
    let fixture = catalog_fixture();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.targets = vec![TargetSelection::native("linux-armv6-gnueabi")];
    config.products[0].targets.clear();
    save_config(&fixture, &config);
    let emulator = fixture.output("fixture-qemu-arm");
    fs::write(
        &emulator,
        "#!/bin/sh\n[ \"$1\" = --version ] || exit 17\nprintf 'qemu-arm version fixture-1\\n'\n",
    )
    .unwrap();
    fs::set_permissions(&emulator, fs::Permissions::from_mode(0o755)).unwrap();
    let rootfs = fixture.output("fixture-rootfs");
    fs::create_dir(&rootfs).unwrap();
    fs::write(rootfs.join("loader"), "materialized fixture loader").unwrap();
    let expected = v5::runtime::inspect(&emulator, Some(&rootfs)).unwrap();
    let before = fs::read(fixture.root.join("release.toml")).unwrap();

    let mut session = Session::start(&fixture.root, &["settings"]);
    for save in [false, true] {
        session.until("Choose native or controlled-emulator runtime");
        session.choose(5);
        session.until("Target runtime contract");
        session.choose(0);
        session.until("Cancel settings edit");
        session.choose(2);
        session.until("Existing QEMU executable file");
        session.send(format!("{}\r", emulator.display()).as_bytes());
        session.until("Existing materialized GNU runtime rootfs directory");
        session.send(format!("{}\r", rootfs.display()).as_bytes());
        session.until("Save exactly this release.toml proposal?");
        assert!(session.output.contains("qemu-arm -cpu arm1176,vfp=off"));
        session.send(if save { b"y" } else { b"n" });
        if !save {
            session.until("Discarded settings proposal.");
            assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);
        }
    }
    exit_settings(&mut session);
    let runtime = &v5::config::load(&fixture.root).unwrap().targets[0].runtime;
    assert_eq!(runtime.mode, RuntimeMode::Emulated);
    assert_eq!(runtime.emulator, Some(Emulator::QemuArm));
    assert_eq!(runtime.cpu.as_deref(), Some("arm1176,vfp=off"));
    assert_eq!(
        runtime.emulator_sha256.as_deref(),
        Some(expected.emulator_sha256.as_str())
    );
    assert_eq!(runtime.rootfs_sha256, expected.rootfs_sha256);
    let text = fs::read_to_string(fixture.root.join("release.toml")).unwrap();
    assert!(!text.contains(emulator.to_str().unwrap()));
    assert!(!text.contains(rootfs.to_str().unwrap()));

    let mut native = Session::start(&fixture.root, &["settings"]);
    native.until("Choose native or controlled-emulator runtime");
    native.choose(5);
    native.until("Target runtime contract");
    native.choose(0);
    native.until("Cancel settings edit");
    native.choose(1);
    native.until("Save exactly this release.toml proposal?");
    native.send(b"y");
    exit_settings(&mut native);
    assert_eq!(
        v5::config::load(&fixture.root).unwrap().targets[0].runtime,
        RuntimeConstraint::default()
    );
    let text = fs::read_to_string(fixture.root.join("release.toml")).unwrap();
    assert!(!text.contains("emulator-sha256"));
    assert!(!text.contains("rootfs-sha256"));
}

#[test]
fn native_metadata_dependency_and_install_maps_survive_format_changes() {
    let fixture = catalog_fixture();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.targets = vec![TargetSelection::native("linux-x86_64-gnu")];
    config.products[0].targets.clear();
    config.products[0].packaging.native = Some(NativeMetadata {
        name: Some("sparrow-cli".into()),
        description: "Sparrow command line utility".into(),
        license: "MIT".into(),
        maintainer: "Sparrow Maintainers <maintainers@example.invalid>".into(),
        homepage: None,
        dependencies: BTreeMap::from([(Format::Deb, vec!["libc6 (>= 2.31)".into()])]),
        install: vec![InstallMapping {
            source: "README.md".into(),
            destination: "/usr/share/doc/sparrow/README.md".into(),
        }],
    });
    save_config(&fixture, &config);
    let expected = config.products[0].packaging.native.clone();
    let mut session = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut session, 1, "linux", false);
    session.send(b"\x1b[B\x1b[B \r");
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let after = v5::config::load(&fixture.root).unwrap();
    assert_eq!(after.products[0].packaging.native, expected);
    assert_eq!(
        after.packaging.formats["linux"],
        vec![Format::TarGz, Format::Deb]
    );
}

#[test]
fn target_picker_keeps_explicit_rust_and_go_filters_compatible_with_new_profiles() {
    let fixture = catalog_fixture();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.targets = vec![
        TargetSelection::native("linux-x86_64-gnu"),
        TargetSelection::native("linux-x86_64"),
    ];
    config.products[0].targets = vec!["linux-x86_64-gnu".into()];
    let mut go = config.products[0].clone();
    go.id = "sparrow-go".into();
    go.build = relship::v2::model::Builder::Go {
        version: "0.4.2".into(),
        packages: vec![".".into()],
        ldflags: Vec::new(),
    };
    go.targets = vec!["linux-x86_64".into()];
    config.products.push(go);
    save_config(&fixture, &config);
    let linux = relship::catalog::all()
        .into_iter()
        .filter(|t| t.os == "linux")
        .map(|t| t.id)
        .collect::<Vec<_>>();
    let mut toggle = ["linux-armv6-gnueabi", "linux-armv6-softfloat"]
        .map(|id| linux.iter().position(|t| t == id).unwrap());
    toggle.sort();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Choose native or controlled-emulator runtime");
    session.choose(1);
    session.until("Operating systems to edit");
    session.until("Cancel settings edit");
    session.choose(1);
    session.until("Choose canonical global targets (Space toggles)");
    let mut cursor = 0;
    for index in toggle {
        for _ in cursor..index {
            session.send(b"\x1b[B");
        }
        session.send(b" ");
        cursor = index;
    }
    session.send(b"\r");
    session.until("Product sparrow [rust]");
    session.until("Cancel settings edit");
    session.choose(1);
    session.until("Explicit compatible product targets");
    session.send(b"\x1b[B \r");
    session.until("Product sparrow-go [go]");
    session.until("Cancel settings edit");
    session.choose(1);
    session.until("Explicit compatible product targets");
    session.send(b"\x1b[B \r");
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let after = v5::config::load(&fixture.root).unwrap();
    assert_eq!(
        after.products[0].targets,
        ["linux-x86_64-gnu", "linux-armv6-gnueabi"]
    );
    assert_eq!(
        after.products[1].targets,
        ["linux-x86_64", "linux-armv6-softfloat"]
    );
    assert_eq!(after.targets.len(), 4);
    assert!(
        after
            .targets
            .iter()
            .all(|t| t.runtime == RuntimeConstraint::default())
    );
}

#[test]
fn selecting_native_formats_asks_for_missing_metadata_and_empty_input_cancels() {
    let fixture = catalog_fixture();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.targets = vec![TargetSelection::native("linux-x86_64-gnu")];
    config.products[0].targets.clear();
    save_config(&fixture, &config);
    let path = fixture.root.join("release.toml");
    let before = fs::read(&path).unwrap();
    let mut cancel = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut cancel, 1, "linux", false);
    cancel.send(b"\x1b[B\x1b[B \r");
    cancel.until("Native package name");
    cancel.send(b"\r");
    exit_settings(&mut cancel);
    assert_eq!(fs::read(&path).unwrap(), before);

    let mut session = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut session, 1, "linux", false);
    session.send(b"\x1b[B\x1b[B \r");
    session.until("Native package name");
    session.send(b"sparrow-cli\r");
    session.until("Package description");
    session.send(b"Sparrow command line utility\r");
    session.until("Package license");
    session.send(b"MIT\r");
    session.until("Package maintainer");
    session.send(b"Sparrow Maintainers <maintainers@example.invalid>\r");
    session.until("Cancel settings edit");
    session.choose(0);
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let after = v5::config::load(&fixture.root).unwrap();
    let native = after.products[0].packaging.native.as_ref().unwrap();
    assert_eq!(native.name.as_deref(), Some("sparrow-cli"));
    assert_eq!(native.description, "Sparrow command line utility");
    assert_eq!(native.license, "MIT");
    assert!(native.dependencies.is_empty());
    assert!(native.install.is_empty());
    assert_eq!(
        after.packaging.formats["linux"],
        [Format::TarGz, Format::Deb]
    );
}

#[test]
fn native_plan_executes_reviewed_assignment_and_keeps_one_payload_for_two_archives() {
    let fixture = catalog_fixture();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.packaging.formats.insert(
        std::env::consts::OS.into(),
        vec![Format::TarGz, Format::Zip],
    );
    save_config(&fixture, &config);
    fixture.commit();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(0);
    session.until("Inspect exact commands and complete plan JSON");
    assert!(session.output.contains("Execution protocol: 5"));
    assert!(
        session
            .output
            .contains("Build units: 1; expected packages: 2")
    );
    session.choose(2);
    session.until("Write this immutable plan to a fresh file?");
    session.send(b"y");
    session.until("Choose build units");
    session.send(b"\r");
    session.until("Mark reviewed builds retry-safe");
    session.send(b"\r");
    session.until("Write this assignment and execute its selected builds and packages?");
    session.send(b"y");
    session.until_after_build("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(
        !session.output.contains("Operation stopped"),
        "{}",
        session.output
    );
    let paths = fs::read_dir(fixture.root.join("target/relship/interactive"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 1);
    let attempt = paths[0].join("attempt");
    let receipt = v5::run::verify_run(&fixture.root, &attempt).unwrap();
    assert_eq!(receipt.status, "complete");
    assert_eq!(receipt.payloads.len(), 1);
    assert_eq!(receipt.packages.len(), 2);
    assert_eq!(
        v5::plan::load(&paths[0].join("plan.json")).unwrap(),
        v5::plan::load(&attempt.join("plan.json")).unwrap()
    );
    let assignment: v5::run::Assignment =
        relship::cohort::io::read_json(&attempt.join("assignment.json")).unwrap();
    assert!(assignment.retry_safe_units.is_empty());
    assert!(!assignment.skip_runtime);
}

#[test]
fn plan_save_requires_an_ignored_target_output_before_creating_files() {
    let fixture = catalog_fixture();
    fs::write(fixture.root.join(".gitignore"), "").unwrap();
    fixture.commit();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(0);
    session.until("Inspect exact commands and complete plan JSON");
    session.choose(1);
    session.until("Write this immutable plan to a fresh file?");
    session.send(b"y");
    session.until("interactive plans require an ignored target/ output path");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(!fixture.root.join("target/relship/interactive").exists());
}

#[test]
fn resume_reviews_pending_hook_retry_and_completes_the_saved_assignment() {
    let fixture = catalog_fixture();
    let flag = fixture.output("runtime-failure");
    let counter = fixture.output("prepare-counter");
    fs::write(&flag, "fail").unwrap();
    let mut config = v5::config::load(&fixture.root).unwrap();
    config.products[0].prepare = vec![relship::model::Hook {
        command: vec![
            "sh".into(),
            "-c".into(),
            format!("echo built >> '{}'", counter.display()),
        ],
        env: BTreeMap::new(),
    }];
    config.products[0].checks = vec![relship::model::Hook {
        command: vec![
            "sh".into(),
            "-c".into(),
            format!("test ! -f '{}'", flag.display()),
        ],
        env: BTreeMap::new(),
    }];
    save_config(&fixture, &config);
    fixture.commit();
    let plan = v5::plan::create(&fixture.root).unwrap();
    let assignment = v5::run::assignment(&plan, &Default::default()).unwrap();
    let plan_path = fixture.output("resume-plan.json");
    let assignment_path = fixture.output("resume-assignment.json");
    let output = fixture.output("resume-attempt");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(&assignment_path, serde_json::to_vec(&assignment).unwrap()).unwrap();
    let failed = fixture
        .command(&["worker"])
        .arg("--plan")
        .arg(&plan_path)
        .arg("--assignment")
        .arg(&assignment_path)
        .arg("--output")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        !failed.status.success(),
        "the controlled runtime check must fail"
    );
    assert!(
        output.join("receipt.json").is_file(),
        "worker failed before the controlled check: {}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert!(v5::run::status(&output).unwrap().payloads.is_empty());
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 1);
    fs::remove_file(flag).unwrap();

    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(2);
    session.until("Attempt or collection directory");
    session.send(format!("{}\r", output.display()).as_bytes());
    session.until("Resume protocol 5 attempt");
    session.choose(3);
    session.until("Allow retry for reviewed builds (none selected)");
    assert!(session.output.contains("Complete saved assignment"));
    assert!(session.output.contains("payload and package pending"));
    session.send(b" \r");
    session.until("Resume this attempt with these explicit retry permissions?");
    session.send(b"y");
    session.until_after_build("Resume protocol 5 attempt");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(
        !session.output.contains("Operation stopped"),
        "{}",
        session.output
    );
    assert_eq!(
        v5::run::verify_run(&fixture.root, &output).unwrap().status,
        "complete"
    );
    assert_eq!(fs::read_to_string(counter).unwrap().lines().count(), 2);
    let saved: v5::run::Assignment =
        relship::cohort::io::read_json(&output.join("assignment.json")).unwrap();
    assert_eq!(
        saved, assignment,
        "one resume permission must not rewrite the immutable assignment"
    );
}
