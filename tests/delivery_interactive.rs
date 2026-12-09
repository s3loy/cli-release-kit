#![cfg(unix)]
mod common;

use common::{Fixture, terminal::Session};
use relship::delivery::{self, model::*};
use std::{collections::BTreeMap, fs, path::Path};

fn schema3() -> Fixture {
    let fixture = Fixture::new();
    let migration = delivery::migrate::propose(&fixture.root).unwrap();
    fs::write(fixture.root.join("release.toml"), migration.proposed).unwrap();
    fixture.commit();
    fixture
}

fn exit_settings(session: &mut Session) {
    session.until("Choose package formats");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
}

fn os_index(os: &str) -> usize {
    match os {
        "linux" => 1,
        "macos" => 2,
        "windows" => 3,
        _ => panic!("unsupported host"),
    }
}

fn choose_formats(session: &mut Session, scope: usize, os: &str, inherit: bool) {
    session.until("Choose package formats");
    session.choose(4);
    session.until("Package format scope");
    session.until("Product sparrow");
    session.choose(scope);
    session.until("Operating system for package formats");
    session.until("Windows");
    session.choose(os_index(os));
    if scope >= 2 {
        session.until("Cancel settings edit");
        session.choose(usize::from(inherit));
    }
    if !inherit {
        session.until("Choose package formats (Space toggles)");
    }
}

#[test]
fn format_edit_cancel_save_product_override_and_inherit_preserve_the_contract() {
    let fixture = schema3();
    let path = fixture.root.join("release.toml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("# retained contract comment\n{original}")).unwrap();
    let before = fs::read(&path).unwrap();
    let os = std::env::consts::OS;
    let add_format_index = usize::from(os != "windows");
    let mut cancelled = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut cancelled, 1, os, false);
    for _ in 0..add_format_index {
        cancelled.send(b"\x1b[B");
    }
    cancelled.send(b" \r");
    cancelled.until("Save exactly this release.toml proposal?");
    assert!(cancelled.output.contains("Affected products"));
    cancelled.send(b"n");
    exit_settings(&mut cancelled);
    assert_eq!(fs::read(&path).unwrap(), before);

    let mut saved = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut saved, 1, os, false);
    for _ in 0..add_format_index {
        saved.send(b"\x1b[B");
    }
    saved.send(b" \r");
    saved.until("Save exactly this release.toml proposal?");
    saved.send(b"y");
    exit_settings(&mut saved);
    let config = delivery::config::load(&fixture.root).unwrap();
    assert_eq!(
        config.packaging.formats[os],
        vec![Format::TarGz, Format::Zip]
    );
    let after = fs::read_to_string(&path).unwrap();
    assert!(after.starts_with("# retained contract comment\n"));
    assert!(after.contains("README.md"));

    let mut explicit = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut explicit, 2, os, false);
    explicit.send(b" \r");
    explicit.until("Save exactly this release.toml proposal?");
    explicit.send(b"y");
    exit_settings(&mut explicit);
    assert_eq!(
        delivery::config::load(&fixture.root).unwrap().products[0]
            .packaging
            .formats[os],
        vec![Format::Zip]
    );

    let mut inherited = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut inherited, 2, os, true);
    inherited.until("Save exactly this release.toml proposal?");
    inherited.send(b"y");
    exit_settings(&mut inherited);
    let config = delivery::config::load(&fixture.root).unwrap();
    assert!(!config.products[0].packaging.formats.contains_key(os));
    assert_eq!(
        delivery::config::effective_formats(&config, 0, os),
        vec![Format::TarGz, Format::Zip]
    );
    assert!(
        delivery::plan::create(&fixture.root).is_err(),
        "uncommitted settings must remain source-bound"
    );
}

#[test]
fn empty_format_selection_fails_without_writing() {
    let fixture = schema3();
    let before = fs::read(fixture.root.join("release.toml")).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut session, 1, "linux", false);
    session.send(b" \r");
    session.until("empty lists are not permitted");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);
}

#[test]
fn migration_needs_separate_diff_consent_and_keeps_legacy_archives() {
    let fixture = Fixture::new();
    let path = fixture.root.join("release.toml");
    let before = fs::read(&path).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Review upgrade to schema 3");
    session.choose(4);
    session.until("Save exactly this release.toml proposal?");
    assert!(session.output.contains("--- current release.toml"));
    assert!(session.output.contains("+++ proposed release.toml"));
    session.send(b"n");
    session.until("Review upgrade to schema 3");
    assert_eq!(fs::read(&path).unwrap(), before);
    session.choose(4);
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let config = delivery::config::load(&fixture.root).unwrap();
    assert_eq!(config.schema, 3);
    assert_eq!(config.products[0].id, "sparrow");
    assert_eq!(
        delivery::config::effective_formats(&config, 0, std::env::consts::OS),
        vec![if cfg!(windows) {
            Format::Zip
        } else {
            Format::TarGz
        }]
    );
}

#[test]
fn new_terminal_initialization_uses_schema3() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.root.join("release.toml")).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Project builder");
    session.until("Go");
    session.choose(1);
    session.until("Builder directory relative to the project");
    session.send(b".\r");
    session.until("Create release.toml without overwriting an existing file?");
    assert!(session.output.contains("Schema: 3; builder: rust"));
    session.send(b"y");
    exit_settings(&mut session);
    assert_eq!(delivery::config::load(&fixture.root).unwrap().schema, 3);
}

#[test]
fn schema2_contract_can_be_explicitly_migrated_with_comments_and_scopes_preserved() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.root.join("release.toml")).unwrap();
    relship::v2::plan::initialize(&fixture.root, ".", "rust", None).unwrap();
    let path = fixture.root.join("release.toml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("# schema two contract\n{original}")).unwrap();
    let before: relship::v2::model::Config = toml::from_str(&original).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    session.until("Review upgrade to schema 3");
    session.choose(4);
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let after = delivery::config::load(&fixture.root).unwrap();
    assert_eq!(after.targets, before.targets);
    assert_eq!(after.products[0].targets, before.products[0].targets);
    assert_eq!(after.products[0].base(), before.products[0]);
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .starts_with("# schema two contract\n")
    );
}

#[test]
fn inline_product_tables_keep_unrelated_fields_when_formats_are_changed() {
    let fixture = schema3();
    let path = fixture.root.join("release.toml");
    let config = delivery::config::load(&fixture.root).unwrap();
    let target = &config.targets[0];
    let abi = target
        .abi
        .as_ref()
        .map(|abi| format!(", abi = {abi:?}"))
        .unwrap_or_default();
    fs::write(&path, format!(
        "# inline contract\nschema = 3\ntargets = [{{ os = {:?}, arch = {:?}{abi} }}]\nproducts = [{{ id = \"sparrow\", binaries = [\"sparrow\"], assets = [{{ source = \"README.md\", path = \"README.md\" }}], build = {{ kind = \"rust\", package = \"sparrow\" }} }}] # retain products comment\n",
        target.os, target.arch
    )).unwrap();
    let mut session = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut session, 2, &target.os, false);
    if target.os != "windows" {
        session.send(b"\x1b[B");
    }
    session.send(b" \r");
    session.until("Save exactly this release.toml proposal?");
    session.send(b"y");
    exit_settings(&mut session);
    let after = delivery::config::load(&fixture.root).unwrap();
    assert_eq!(after.products[0].assets, config.products[0].assets);
    assert_eq!(after.products[0].build, config.products[0].build);
    assert_eq!(
        after.products[0].packaging.formats[&target.os],
        vec![Format::TarGz, Format::Zip]
    );
    let text = fs::read_to_string(path).unwrap();
    assert!(text.starts_with("# inline contract\n"));
    assert!(text.contains("# retain products comment"));
}

#[test]
fn schema3_plan_builds_one_payload_and_two_archives_from_the_reviewed_plan() {
    let fixture = schema3();
    let mut config = delivery::config::load(&fixture.root).unwrap();
    config.packaging.formats.insert(
        std::env::consts::OS.into(),
        vec![Format::TarGz, Format::Zip],
    );
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    fixture.commit();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(0);
    session.until("Inspect exact commands and complete plan JSON");
    assert!(
        session
            .output
            .contains("Build units: 1; expected packages: 2")
    );
    assert!(session.output.contains("Execution protocol: 4"));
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
    let runs: Vec<_> = fs::read_dir(fixture.root.join("target/relship/interactive"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    assert_eq!(runs.len(), 1);
    let attempt = runs[0].join("attempt");
    let receipt = delivery::run::verify_run(&fixture.root, &attempt).unwrap();
    assert_eq!(receipt.status, "complete");
    assert_eq!(receipt.payloads.len(), 1);
    assert_eq!(receipt.packages.len(), 2);
    let reviewed = delivery::plan::load(&runs[0].join("plan.json")).unwrap();
    assert_eq!(
        delivery::plan::load(&attempt.join("plan.json")).unwrap(),
        reviewed
    );
    let assignment: delivery::run::Assignment =
        relship::cohort::io::read_json(&attempt.join("assignment.json")).unwrap();
    assert!(assignment.retry_safe_units.is_empty());
    assert!(!assignment.skip_runtime);
    assert!(attempt.join("result/bundle.json").is_file());
}

#[test]
fn native_metadata_is_explicit_and_existing_dependency_and_install_maps_survive() {
    let fixture = schema3();
    let mut config = delivery::config::load(&fixture.root).unwrap();
    config.targets = vec![relship::v2::model::Target {
        os: "linux".into(),
        arch: "x86_64".into(),
        abi: Some("gnu".into()),
    }];
    config.products[0].targets.clear();
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    let before = fs::read(fixture.root.join("release.toml")).unwrap();
    let mut cancelled = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut cancelled, 1, "linux", false);
    cancelled.send(b"\x1b[B\x1b[B \r");
    cancelled.until("Native package name");
    cancelled.send(b"\r");
    exit_settings(&mut cancelled);
    assert_eq!(fs::read(fixture.root.join("release.toml")).unwrap(), before);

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
    let mut config = delivery::config::load(&fixture.root).unwrap();
    let native = config.products[0].packaging.native.as_mut().unwrap();
    assert_eq!(native.name.as_deref(), Some("sparrow-cli"));
    assert_eq!(native.license, "MIT");
    native
        .dependencies
        .insert(Format::Deb, vec!["libc6 (>= 2.31)".into()]);
    native.install.push(InstallMapping {
        source: "README.md".into(),
        destination: "/usr/share/doc/sparrow/README.md".into(),
    });
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    let before_native = config.products[0].packaging.native.clone();
    let mut edit = Session::start(&fixture.root, &["settings"]);
    choose_formats(&mut edit, 1, "linux", false);
    edit.send(b"\x1b[B \r");
    edit.until("Save exactly this release.toml proposal?");
    edit.send(b"y");
    exit_settings(&mut edit);
    assert_eq!(
        delivery::config::load(&fixture.root).unwrap().products[0]
            .packaging
            .native,
        before_native
    );
}

fn fake_nfpm(fixture: &Fixture, flag: &Path) -> std::path::PathBuf {
    let path = fixture.output("nfpm");
    let script = r#"#!/usr/bin/env python3
import gzip, hashlib, io, json, os, pathlib, sys, tarfile
if '--version' in sys.argv:
    print('GitVersion: 2.49.0')
    sys.exit(0)
if pathlib.Path(FAIL_FLAG).exists():
    print('controlled packaging failure', file=sys.stderr)
    sys.exit(23)
cfg=json.loads(pathlib.Path(sys.argv[sys.argv.index('--config')+1]).read_text())
out=pathlib.Path(sys.argv[sys.argv.index('--target')+1])
epoch=int(os.environ['SOURCE_DATE_EPOCH'])
def tgz(entries):
    b=io.BytesIO()
    with tarfile.open(fileobj=b,mode='w',format=tarfile.USTAR_FORMAT) as t:
        for name,data,mode in entries:
            h=tarfile.TarInfo(name);h.size=len(data);h.mode=mode;h.uid=0;h.gid=0;h.mtime=epoch
            t.addfile(h,io.BytesIO(data))
    return gzip.compress(b.getvalue(),mtime=epoch)
entries=[(c['dst'].lstrip('/'),pathlib.Path(c['src']).read_bytes(),c['file_info']['mode']) for c in cfg['contents']]
control=('Package: '+cfg['name']+'\nVersion: '+cfg['version']+'-'+cfg['release']+'\nArchitecture: '+cfg['arch']+'\nMaintainer: '+cfg['maintainer']+'\nDescription: '+cfg['description']+'\nX-License: '+cfg['license']+'\nSection: \nPriority: optional\nInstalled-Size: '+str(sum(len(data) for _,data,_ in entries)//1024)+'\n').encode()
md5sums=''.join(hashlib.md5(data).hexdigest()+'  '+name+'\n' for name,data,_ in entries).encode()
parts=[('debian-binary',b'2.0\n'),('control.tar.gz',tgz([('control',control,0o644),('md5sums',md5sums,0o644)])),('data.tar.gz',tgz(entries))]
data=b'!<arch>\n'
for name,body in parts:
    data+=(name+'/').ljust(16).encode()+str(epoch).ljust(12).encode()+b'0     '+b'0     '+b'100644  '+str(len(body)).ljust(10).encode()+b'`\n'+body
    if len(body)%2:data+=b'\n'
out.write_bytes(data)
"#;
    fs::write(
        &path,
        script.replace(
            "FAIL_FLAG",
            &serde_json::to_string(flag.to_str().unwrap()).unwrap(),
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn package_failure_resumes_in_the_terminal_without_rebuilding_the_completed_payload() {
    let fixture = schema3();
    let counter = fixture.output("build-counter");
    fs::write(
        fixture.root.join("go.mod"),
        "module example.invalid/sparrow\n\ngo 1.20\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("main.go"),
        "package main\nimport \"fmt\"\nfunc main(){fmt.Println(\"sparrow 0.4.2\")}\n",
    )
    .unwrap();
    let mut config = delivery::config::load(&fixture.root).unwrap();
    config.targets = vec![relship::v2::model::Target {
        os: "linux".into(),
        arch: std::env::consts::ARCH.into(),
        abi: None,
    }];
    config.packaging.formats.insert(
        "linux".into(),
        vec![Format::TarGz, Format::Zip, Format::Deb],
    );
    config.products[0].targets.clear();
    config.products[0].build = relship::v2::model::Builder::Go {
        version: "0.4.2".into(),
        packages: vec![".".into()],
        ldflags: vec![],
    };
    config.products[0].prepare = vec![relship::model::Hook {
        command: vec![
            "sh".into(),
            "-c".into(),
            format!("echo built >> '{}'", counter.display()),
        ],
        env: BTreeMap::new(),
    }];
    config.products[0].packaging.native = Some(NativeMetadata {
        name: None,
        description: "Sparrow fixture".into(),
        license: "MIT".into(),
        maintainer: "Fixture <fixture@example.invalid>".into(),
        homepage: None,
        dependencies: BTreeMap::new(),
        install: vec![],
    });
    fs::write(
        fixture.root.join("release.toml"),
        toml::to_string_pretty(&config).unwrap(),
    )
    .unwrap();
    fixture.commit();
    let plan = delivery::plan::create(&fixture.root).unwrap();
    let assignment = delivery::run::assignment(
        &plan,
        &delivery::run::RunOptions {
            skip_runtime: true,
            ..Default::default()
        },
    )
    .unwrap();
    let attempt = fixture.output("package-attempt");
    let flag = fixture.output("package-failure");
    fs::write(&flag, "fail").unwrap();
    let nfpm = fake_nfpm(&fixture, &flag);
    let plan_path = fixture.output("plan.json");
    let assignment_path = fixture.output("assignment.json");
    fs::write(&plan_path, serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(&assignment_path, serde_json::to_vec(&assignment).unwrap()).unwrap();
    let first = fixture
        .command(&["worker"])
        .arg("--plan")
        .arg(&plan_path)
        .arg("--assignment")
        .arg(&assignment_path)
        .arg("--output")
        .arg(&attempt)
        .arg("--nfpm")
        .arg(&nfpm)
        .output()
        .unwrap();
    assert!(!first.status.success());
    assert!(
        String::from_utf8_lossy(&first.stderr).contains("package failures"),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let failed = delivery::run::status(&attempt).unwrap();
    assert_eq!(failed.payloads.len(), 1);
    assert_eq!(failed.packages.len(), 2);
    fs::remove_file(flag).unwrap();
    let mut session = Session::start(&fixture.root, &[]);
    session.until("Exit");
    session.choose(2);
    session.until("Attempt or collection directory");
    session.send(format!("{}\r", attempt.display()).as_bytes());
    session.until("Resume protocol 4 attempt");
    session.choose(3);
    session.until("Choose an explicit nFPM executable file");
    assert!(session.output.contains("completed payload will be reused"));
    assert!(
        session
            .output
            .contains("WARNING: skipped by the saved assignment")
    );
    assert!(session.output.contains("Complete saved assignment"));
    session.choose(2);
    session.until("nFPM executable file (empty cancels)");
    session.send(format!("{}\r", nfpm.display()).as_bytes());
    session.until("Resume this attempt with these explicit retry permissions?");
    session.send(b"y");
    session.until_after_build("Resume protocol 4 attempt");
    session.send(b"q");
    session.until("Exit");
    session.send(b"q");
    assert!(session.finish().success(), "{}", session.output);
    assert!(
        !session.output.contains("Operation stopped"),
        "{}",
        session.output
    );
    let resumed = delivery::run::verify_run(&fixture.root, &attempt).unwrap();
    assert_eq!(resumed.status, "build-only");
    assert_eq!(resumed.payloads, failed.payloads);
    assert_eq!(resumed.packages.len(), 3);
    assert_eq!(fs::read_to_string(counter).unwrap().lines().count(), 1);
}
