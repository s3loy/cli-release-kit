use relship::{
    cohort::io,
    compatibility::{
        self, Architecture, ContainerImageObservation, Environment, HostIdentity, ImagePin,
        ToolInput,
    },
    delivery::{
        self,
        model::{Format, PayloadEntry},
    },
    model::SourceIdentity,
    qualified::{
        config,
        model::{
            Builder, Config, EnvironmentObservation, PackageRecord, PayloadRecord, Plan, Receipt,
            Recipe, ValidationRecord,
        },
        plan, run,
    },
    source,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path, process::Command};
use tempfile::TempDir;

fn cmake_config() -> Config {
    config::parse(
        r#"
schema = 5
targets = ["linux-x86_64-gnu", "linux-aarch64-gnu"]

[[products]]
id = "bird"
binaries = ["bird"]
build = { kind = "cmake", version = "1.2.3", binary-targets = [{ binary = "bird", target = "bird-cli" }] }
"#,
    )
    .unwrap()
}

fn go_config() -> Config {
    config::parse(
        r#"
schema = 5
targets = ["linux-x86_64", "linux-aarch64"]

[[products]]
id = "bird"
binaries = ["bird"]
build = { kind = "go", version = "1.2.3", packages = ["."] }
"#,
    )
    .unwrap()
}

fn identity() -> SourceIdentity {
    SourceIdentity {
        commit: "1".repeat(40),
        tree: "2".repeat(40),
        files: BTreeMap::new(),
        submodules: BTreeMap::new(),
    }
}

fn assemble(c: Config) -> Plan {
    let resolved = c
        .products
        .iter()
        .map(|p| relship::v2::model::Resolution {
            version: "1.2.3".into(),
            manifest: if p.build.name() == "cmake" {
                "CMakeLists.txt"
            } else {
                "go.mod"
            }
            .into(),
            workspace_manifest: None,
        })
        .collect();
    plan::assemble(c, identity(), resolved, 1_700_000_000, None).unwrap()
}

fn archive_input() -> ToolInput {
    ToolInput::Archive {
        link_policy: Default::default(),
        name: "data".into(),
        version: "1.0.0".into(),
        url: "https://github.com/example/data/releases/download/v1/data.tar.gz".into(),
        sha256: "3".repeat(64),
        filename: "data.tar.gz".into(),
    }
}

#[test]
fn cmake_is_additive_to_the_existing_builder_wire_contract() {
    let c = cmake_config();
    assert!(matches!(c.products[0].build, Builder::Cmake(_)));
    assert_eq!(c.products[0].directory, ".");
    assert_eq!(c.products[0].version_args, ["--version"]);
    assert_eq!(c.compatibility.linux.policy, "broad");
    let serialized = toml::to_string_pretty(&c).unwrap();
    assert_eq!(config::parse(&serialized).unwrap(), c);

    for value in [
        json!({"kind":"go", "version":"1.2.3", "packages":["./cmd/bird"], "ldflags":["-s"]}),
        json!({"kind":"rust", "package":"bird", "manifest":"Cargo.toml", "features":["tls"], "default-features":false}),
    ] {
        let legacy: relship::v2::model::Builder = serde_json::from_value(value).unwrap();
        let qualified = Builder::Existing(legacy.clone());
        assert_eq!(
            serde_json::to_value(&qualified).unwrap(),
            serde_json::to_value(&legacy).unwrap()
        );
        assert_eq!(
            serde_json::from_value::<Builder>(serde_json::to_value(&legacy).unwrap()).unwrap(),
            qualified
        );
    }
}

#[test]
fn configuration_rejects_unknown_fields_and_unbounded_builder_actions() {
    let c = cmake_config();
    for path in ["top", "product", "build", "mapping", "policy"] {
        let mut value = serde_json::to_value(&c).unwrap();
        match path {
            "top" => value["surprise"] = json!(true),
            "product" => value["products"][0]["surprise"] = json!(true),
            "build" => value["products"][0]["build"]["command"] = json!(["sh", "-c", "build"]),
            "mapping" => {
                value["products"][0]["build"]["binary-targets"][0]["surprise"] = json!(true)
            }
            "policy" => value["compatibility"]["linux"]["surprise"] = json!(true),
            _ => unreachable!(),
        }
        assert!(
            serde_json::from_value::<Config>(value).is_err(),
            "accepted unknown {path} field"
        );
    }
    let mut unknown = serde_json::to_value(&c).unwrap();
    unknown["products"][0]["build"]["kind"] = json!("shell");
    assert!(serde_json::from_value::<Config>(unknown).is_err());
    for action in ["install", "package", "test", "all", "clean"] {
        let mut invalid = c.clone();
        let Builder::Cmake(s) = &mut invalid.products[0].build else {
            unreachable!()
        };
        s.binary_targets[0].target = action.into();
        assert!(
            config::validate(&invalid).is_err(),
            "accepted action target {action}"
        );
    }
}

#[test]
fn hooks_reject_invalid_and_case_aliased_reserved_environment_keys() {
    for key in [
        "KIT_BINARY",
        "kit_binary",
        "Kit_Project_Dir",
        "X=Y",
        "1BAD",
        "",
    ] {
        let mut c = cmake_config();
        c.products[0].checks.push(relship::model::Hook {
            command: vec!["{binary}".into(), "self-test".into()],
            env: BTreeMap::from([(key.into(), "value".into())]),
        });
        assert!(
            config::validate(&c).is_err(),
            "accepted reserved/invalid environment key {key:?}"
        );
    }
}

#[test]
fn inputs_require_unique_names_and_complete_archive_pins() {
    let mut c = cmake_config();
    c.products[0].inputs = vec![archive_input()];
    config::validate(&c).unwrap();
    for (field, value) in [
        ("sha256", "bad"),
        ("url", "http://github.com/example/data.tar.gz"),
        ("filename", "../data.tar.gz"),
        ("version", ""),
    ] {
        let mut invalid = serde_json::to_value(&c).unwrap();
        invalid["products"][0]["inputs"][0][field] = json!(value);
        let invalid: Config = serde_json::from_value(invalid).unwrap();
        assert!(
            config::validate(&invalid).is_err(),
            "accepted invalid archive {field}"
        );
    }
    let mut duplicate = c.clone();
    duplicate.products[0].inputs.push(archive_input());
    assert!(config::validate(&duplicate).is_err());
    let ToolInput::Archive { name, .. } = &mut c.products[0].inputs[0] else {
        unreachable!()
    };
    *name = "cmake".into();
    assert!(
        config::validate(&c).is_err(),
        "dependency must not replace the compiler driver"
    );
}

#[test]
fn broad_linux_never_silently_raises_its_baseline_or_accepts_legacy_formats() {
    let mut c = cmake_config();
    c.compatibility.linux.policy = "modern".into();
    assert!(config::validate(&c).is_err());
    for format in [Format::Apk, Format::Pacman, Format::Ipk] {
        let mut c = cmake_config();
        c.packaging.formats.insert("linux".into(), vec![format]);
        assert!(config::validate(&c).is_err());
    }
    for formats in [vec![], vec![Format::Zip, Format::Zip]] {
        let mut c = cmake_config();
        c.packaging.formats.insert("linux".into(), formats);
        assert!(config::validate(&c).is_err());
    }
    let mut c = cmake_config();
    c.packaging
        .formats
        .insert("linux".into(), vec![Format::Deb]);
    let resolved = vec![relship::v2::model::Resolution {
        version: "1.2.3".into(),
        manifest: "CMakeLists.txt".into(),
        workspace_manifest: None,
    }];
    assert!(
        plan::assemble(c, identity(), resolved, 0, None).is_err(),
        "native package metadata is mandatory"
    );
}

#[test]
fn canonical_linux_plan_has_separate_build_and_runtime_platform_pins() {
    let p = assemble(cmake_config());
    assert_eq!(p.schema, 6);
    assert_eq!(p.builds.len(), 2);
    assert_eq!(p.packages.len(), 2);
    assert_eq!(p.validations.len(), 6);
    assert_eq!(p.runtimes.len(), 6);
    plan::validate_offline(&p).unwrap();
    assert_eq!(p, assemble(cmake_config()), "planning is deterministic");
    for (b, arch) in p
        .builds
        .iter()
        .zip([Architecture::X86_64, Architecture::Aarch64])
    {
        assert_eq!(b.profile.arch, arch);
        assert_eq!(b.profile.minimum_libc.as_deref(), Some("2.17"));
        let Environment::LinuxContainer { image, tools } = &b.profile.environment else {
            panic!("expected Linux container")
        };
        assert_eq!(image.platform, arch.platform());
        assert!(image.reference.ends_with(&image.manifest_digest));
        assert!(tools.contains(&compatibility::cmake_tool("linux", arch).unwrap()));
        let Recipe::Cmake { spec } = &b.recipe else {
            panic!("expected CMake recipe")
        };
        assert_eq!(spec.version, "1.2.3");
        let runtime_versions = p
            .runtimes
            .values()
            .filter(|r| r.arch == arch)
            .map(|r| r.glibc_version.as_str())
            .collect::<Vec<_>>();
        assert_eq!(runtime_versions, ["2.17", "2.31", "2.39"]);
    }
    assert_ne!(p.builds[0].id, p.builds[1].id);
}

#[test]
fn outer_plan_rehash_does_not_authorize_a_changed_derived_graph() {
    let p = assemble(cmake_config());
    for change in [
        "profile",
        "recipe",
        "input",
        "package",
        "validation",
        "runtime",
    ] {
        let mut changed = p.clone();
        match change {
            "profile" => changed.builds[0].profile.id.push_str("-changed"),
            "recipe" => {
                let Recipe::Cmake { spec } = &mut changed.builds[0].recipe else {
                    unreachable!()
                };
                spec.configuration = "Debug".into();
            }
            "input" => changed.config.products[0].inputs.push(archive_input()),
            "package" => changed.packages[0].source_epoch += 1,
            "validation" => changed.validations.pop().map(|_| ()).unwrap(),
            "runtime" => changed
                .runtimes
                .values_mut()
                .next()
                .unwrap()
                .qualification
                .push_str(" changed"),
            _ => unreachable!(),
        }
        changed.id = plan::id(&changed).unwrap();
        assert!(
            plan::validate_offline(&changed).is_err(),
            "accepted changed {change}"
        );
    }
}

#[test]
fn native_targets_require_sdk_content_identity_before_planning() {
    for target in [
        "macos-x86_64",
        "macos-aarch64",
        "windows-x86_64-msvc",
        "windows-aarch64-msvc",
    ] {
        let mut c = cmake_config();
        c.targets = vec![target.into()];
        let resolved = vec![relship::v2::model::Resolution {
            version: "1.2.3".into(),
            manifest: "CMakeLists.txt".into(),
            workspace_manifest: None,
        }];
        let error = plan::assemble(c, identity(), resolved, 0, None).unwrap_err();
        assert!(error.to_string().contains("SDK"), "{target}: {error:#}");
    }
}

#[test]
fn sdk_inventory_binds_tree_bytes_tools_and_symlink_targets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("sdk");
    fs::create_dir_all(root.join("include")).unwrap();
    fs::write(root.join("include/api.h"), "int api(void);\n").unwrap();
    let compiler = root.join("clang");
    fs::write(&compiler, "fixture compiler bytes").unwrap();
    let sdk = run::inspect_sdk(
        "fixture-sdk",
        "1.0",
        std::slice::from_ref(&root),
        std::slice::from_ref(&compiler),
    )
    .unwrap();
    assert_eq!(
        sdk.roots[&root.to_string_lossy().into_owned()],
        run::sdk_tree(&root).unwrap()
    );
    assert_eq!(
        sdk.tool_sha256[&compiler.to_string_lossy().into_owned()],
        source::file_digest(&compiler).unwrap()
    );
    fs::write(root.join("include/api.h"), "int changed(void);\n").unwrap();
    assert_ne!(
        sdk.roots[&root.to_string_lossy().into_owned()],
        run::sdk_tree(&root).unwrap()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("include/api.h", root.join("api.h")).unwrap();
        let previous = run::sdk_tree(&root).unwrap();
        fs::remove_file(root.join("api.h")).unwrap();
        std::os::unix::fs::symlink("include/other.h", root.join("api.h")).unwrap();
        assert_ne!(previous, run::sdk_tree(&root).unwrap());
    }
}

#[cfg(unix)]
#[test]
fn sdk_inspection_requires_link_targets_to_belong_to_a_pinned_root() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let sdk = base.join("sdk");
    let headers = base.join("headers");
    fs::create_dir_all(&sdk).unwrap();
    fs::create_dir_all(&headers).unwrap();
    fs::write(headers.join("api.h"), "int api(void);\n").unwrap();
    let compiler = sdk.join("clang");
    fs::write(&compiler, "fixture compiler bytes").unwrap();
    std::os::unix::fs::symlink("../headers/api.h", sdk.join("api.h")).unwrap();
    assert!(
        run::inspect_sdk(
            "fixture-sdk",
            "1.0",
            std::slice::from_ref(&sdk),
            std::slice::from_ref(&compiler)
        )
        .is_err(),
        "untracked bytes reachable through an SDK symlink must not be treated as pinned"
    );
    run::inspect_sdk(
        "fixture-sdk",
        "1.0",
        &[sdk, headers],
        std::slice::from_ref(&compiler),
    )
    .unwrap();
}

#[test]
fn sdk_cli_reports_root_phase_counts_without_changing_stdout_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("sdk");
    fs::create_dir(&root).unwrap();
    let tool = root.join("compiler");
    fs::write(&tool, b"fixture compiler bytes").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .args([
            "ci",
            "inspect-sdk",
            "--id",
            "fixture-sdk",
            "--version",
            "1.0",
            "--root",
        ])
        .arg(&root)
        .arg("--tool")
        .arg(&tool)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let sdk: compatibility::NativeSdkExpectation = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        sdk.roots.values().next().unwrap(),
        &run::sdk_tree(&root).unwrap()
    );
    assert_eq!(
        sdk.tool_sha256.values().next().unwrap(),
        &source::file_digest(&tool).unwrap()
    );
    let events = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event"] == "sdk-inspection")
        .collect::<Vec<_>>();
    for phase in ["inventory", "links"] {
        let completed = events
            .iter()
            .find(|event| event["phase"] == phase && event["state"] == "completed")
            .unwrap();
        assert_eq!(completed["files"], 1);
        assert_eq!(completed["file_bytes"], 22);
        assert!(completed["elapsed_ms"].is_u64());
    }
}

// A bounded static ELF fixture is inspected and archived as bytes. It is never executed.
fn static_elf() -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[16..18].copy_from_slice(&2u16.to_le_bytes());
    bytes[18..20].copy_from_slice(&62u16.to_le_bytes());
    bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
    bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
    bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
    bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
    bytes[56..58].copy_from_slice(&1u16.to_le_bytes());
    bytes[64..68].copy_from_slice(&1u32.to_le_bytes());
    bytes[96..104].copy_from_slice(&128u64.to_le_bytes());
    bytes[104..112].copy_from_slice(&128u64.to_le_bytes());
    bytes
}

fn container_observation(pin: &ImagePin, arch: Architecture) -> EnvironmentObservation {
    EnvironmentObservation::Container {
        host: HostIdentity {
            os: "linux".into(),
            arch,
            daemon_os: "linux".into(),
            daemon_arch: arch,
        },
        image: ContainerImageObservation {
            manifest_digest: pin.manifest_digest.clone(),
            config_digest: pin.config_digest.clone(),
            os: "linux".into(),
            arch,
        },
    }
}

struct OfflineFixture {
    _temp: TempDir,
    out: std::path::PathBuf,
    plan: Plan,
    receipt: Receipt,
}
impl OfflineFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().canonicalize().unwrap().join("candidate");
        for path in ["payloads/0", "packages/0", "validations", "evidence"] {
            fs::create_dir_all(out.join(path)).unwrap();
        }
        let mut c = go_config();
        c.targets.truncate(1);
        let p = assemble(c);
        let bytes = static_elf();
        let binary = out.join("payloads/0/bird");
        fs::write(&binary, &bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let files = BTreeMap::from([(
            "bird".into(),
            PayloadEntry {
                sha256: source::digest(&bytes),
                size: bytes.len() as u64,
                mode: 0o755,
            },
        )]);
        let payload = PayloadRecord {
            cmake_inputs: None,
            windows_runtime: None,
            build_id: p.builds[0].id.clone(),
            files: files.clone(),
            witness: None,
            observations: vec![
                compatibility::inspect_bytes(&bytes, "linux", Architecture::X86_64).unwrap(),
            ],
            environment: match &p.builds[0].profile.environment {
                Environment::LinuxContainer { image, .. } => {
                    container_observation(image, Architecture::X86_64)
                }
                _ => unreachable!(),
            },
        };
        let pkg = &p.packages[0];
        let artifact = out.join("packages/0").join(&pkg.filename);
        delivery::native::package_archive(pkg, &out.join("payloads/0"), &files, &artifact).unwrap();
        let package = PackageRecord {
            package_id: pkg.id.clone(),
            filename: pkg.filename.clone(),
            sha256: source::file_digest(&artifact).unwrap(),
            size: fs::metadata(&artifact).unwrap().len(),
            payload_id: p.builds[0].id.clone(),
        };
        let mut validations = BTreeMap::new();
        for v in &p.validations {
            let directory = out.join("validations").join(&v.id);
            let logs = directory.join("logs");
            fs::create_dir_all(&logs).unwrap();
            fs::write(
                logs.join("version-0.stdout"),
                "offline fixture log; no command executed\nbird 1.2.3\n",
            )
            .unwrap();
            fs::write(logs.join("version-0.stderr"), "").unwrap();
            io::write_json_atomic(
                &logs.join("commands.json"),
                &json!([{
                    "label":"version-0",
                    "command":["/inputs/program/bird", "--version"],
                    "exit_code":0,
                    "timed_out":false,
                    "elapsed_ms":0,
                    "spawn_error":null,
                }]),
            )
            .unwrap();
            let environment_id = plan::content_id(
                b"relship/runtime-environment/v1\0",
                &p.runtimes[&v.environment],
            )
            .unwrap();
            let evidence = directory.join("evidence.json");
            io::write_json_atomic(
                &evidence,
                &json!({
                    "spec":v,
                    "package_sha256":package.sha256,
                    "environment_id":environment_id,
                "observed_environment":container_observation(&p.runtimes[&v.environment].image, Architecture::X86_64),
                    "logs":io::inventory(&logs).unwrap(),
                    "checks":1,
                }),
            )
            .unwrap();
            validations.insert(
                v.id.clone(),
                ValidationRecord {
                    id: v.id.clone(),
                    package_sha256: package.sha256.clone(),
                    environment_id,
                    command_log: format!("validations/{}/evidence.json", v.id),
                    evidence_sha256: source::file_digest(&evidence).unwrap(),
                },
            );
        }
        let receipt = Receipt {
            schema: 6,
            plan_id: p.id.clone(),
            source_commit: p.source.commit.clone(),
            selected: vec![0],
            payloads: BTreeMap::from([(0, payload)]),
            packages: BTreeMap::from([(0, package)]),
            validations,
            failures: vec![],
            complete: true,
            publication_ready: false,
        };
        let f = Self {
            _temp: temp,
            out,
            plan: p,
            receipt,
        };
        f.save();
        f
    }
    fn save(&self) {
        io::write_json_atomic(&self.out.join("plan.json"), &self.plan).unwrap();
        io::write_json_atomic(&self.out.join("receipt.json"), &self.receipt).unwrap();
    }
    fn rewrite_evidence(&mut self, edit: impl FnOnce(&mut Value)) {
        let record = self.receipt.validations.values_mut().next().unwrap();
        let path = self.out.join(&record.command_log);
        let mut value: Value = io::read_json(&path).unwrap();
        edit(&mut value);
        io::write_json_atomic(&path, &value).unwrap();
        record.evidence_sha256 = source::file_digest(&path).unwrap();
        self.save();
    }
    fn rewrite_commands(&mut self, edit: impl FnOnce(&mut Value)) {
        let record = self.receipt.validations.values().next().unwrap();
        let logs = self
            .out
            .join(&record.command_log)
            .parent()
            .unwrap()
            .join("logs");
        let commands = logs.join("commands.json");
        let mut value: Value = io::read_json(&commands).unwrap();
        edit(&mut value);
        io::write_json_atomic(&commands, &value).unwrap();
        let inventory = io::inventory(&logs).unwrap();
        self.rewrite_evidence(|v| v["logs"] = serde_json::to_value(inventory).unwrap());
    }
}

#[test]
fn offline_verification_accepts_complete_bound_bytes_and_exports_without_execution() {
    let f = OfflineFixture::new();
    assert_eq!(run::verify(&f.out, true).unwrap(), f.receipt);
    let export = f.out.parent().unwrap().join("export");
    run::export(&f.out, &export).unwrap();
    assert_eq!(run::verify(&export, true).unwrap(), f.receipt);
    assert!(
        !export.join("payloads").exists(),
        "portable verification uses delivered package bytes"
    );
}

#[test]
fn complete_flag_cannot_replace_required_payload_package_or_validation_records() {
    for missing in ["payload", "package", "validation", "selection", "complete"] {
        let mut f = OfflineFixture::new();
        match missing {
            "payload" => f.receipt.payloads.clear(),
            "package" => f.receipt.packages.clear(),
            "validation" => f.receipt.validations.clear(),
            "selection" => f.receipt.selected.clear(),
            "complete" => f.receipt.complete = false,
            _ => unreachable!(),
        }
        f.save();
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted missing {missing}"
        );
    }
}

#[test]
fn offline_verification_checks_package_and_log_bytes_even_for_partial_runs() {
    let f = OfflineFixture::new();
    fs::write(
        f.out.join("packages/0").join(&f.plan.packages[0].filename),
        "tampered archive",
    )
    .unwrap();
    assert!(run::verify(&f.out, false).is_err());
    let f = OfflineFixture::new();
    let record = f.receipt.validations.values().next().unwrap();
    let evidence = f.out.join(&record.command_log);
    fs::write(
        evidence.parent().unwrap().join("logs/version-0.stdout"),
        "changed log",
    )
    .unwrap();
    assert!(run::verify(&f.out, false).is_err());
}

#[test]
fn self_consistent_validation_evidence_still_must_match_the_planned_environment() {
    let mut f = OfflineFixture::new();
    f.rewrite_evidence(|v| v["environment_id"] = json!("4".repeat(64)));
    f.receipt
        .validations
        .values_mut()
        .next()
        .unwrap()
        .environment_id = "4".repeat(64);
    f.save();
    assert!(
        run::verify(&f.out, true).is_err(),
        "self-consistent environment substitution was accepted"
    );
}

#[test]
fn build_environment_observations_must_match_both_image_bytes_and_native_host() {
    for changed in ["image", "host", "daemon"] {
        let mut f = OfflineFixture::new();
        let EnvironmentObservation::Container { host, image } =
            &mut f.receipt.payloads.get_mut(&0).unwrap().environment
        else {
            unreachable!()
        };
        match changed {
            "image" => image.config_digest = format!("sha256:{}", "7".repeat(64)),
            "host" => host.os = "macos".into(),
            "daemon" => host.daemon_arch = Architecture::Aarch64,
            _ => unreachable!(),
        }
        f.save();
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted changed {changed} build observation"
        );
    }
}

#[test]
fn runtime_observations_are_verified_against_each_planned_runtime_image() {
    for changed in ["image", "host", "missing"] {
        let mut f = OfflineFixture::new();
        f.rewrite_evidence(|v| match changed {
            "image" => {
                v["observed_environment"]["image"]["manifest_digest"] =
                    json!(format!("sha256:{}", "8".repeat(64)));
            }
            "host" => v["observed_environment"]["host"]["daemon_arch"] = json!("aarch64"),
            "missing" => {
                v.as_object_mut().unwrap().remove("observed_environment");
            }
            _ => unreachable!(),
        });
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted changed {changed} runtime observation"
        );
    }
}

#[test]
fn evidence_must_cover_all_declared_checks_and_preserve_actual_command_logs() {
    for invalid in ["zero", "extra", "no-logs"] {
        let mut f = OfflineFixture::new();
        if invalid == "no-logs" {
            let record = f.receipt.validations.values().next().unwrap();
            let logs = f
                .out
                .join(&record.command_log)
                .parent()
                .unwrap()
                .join("logs");
            for child in fs::read_dir(&logs).unwrap() {
                fs::remove_file(child.unwrap().path()).unwrap();
            }
        }
        f.rewrite_evidence(|v| {
            if invalid == "no-logs" {
                v["logs"] = json!({});
            } else {
                v["checks"] = json!(if invalid == "zero" { 0 } else { 2 });
            }
        });
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted {invalid} evidence"
        );
    }
}

#[test]
fn validation_command_records_must_prove_success_for_each_planned_check() {
    for invalid in ["failed", "timeout", "spawn", "wrong-label", "missing"] {
        let mut f = OfflineFixture::new();
        f.rewrite_commands(|v| match invalid {
            "failed" => v[0]["exit_code"] = json!(1),
            "timeout" => v[0]["timed_out"] = json!(true),
            "spawn" => v[0]["spawn_error"] = json!("fixture launch failure"),
            "wrong-label" => v[0]["label"] = json!("unrelated"),
            "missing" => *v = json!([]),
            _ => unreachable!(),
        });
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted {invalid} command evidence"
        );
    }
}

#[test]
fn checkpoint_schema_and_publication_state_are_closed_contracts() {
    for invalid in [
        "schema",
        "publication",
        "extra-field",
        "duplicate-selection",
    ] {
        let f = OfflineFixture::new();
        let mut value = serde_json::to_value(&f.receipt).unwrap();
        match invalid {
            "schema" => value["schema"] = json!(99),
            "publication" => value["publication_ready"] = json!(true),
            "extra-field" => value["accepted_without_validation"] = json!(true),
            "duplicate-selection" => value["selected"] = json!([0, 0]),
            _ => unreachable!(),
        }
        io::write_json_atomic(&f.out.join("receipt.json"), &value).unwrap();
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted {invalid} receipt"
        );
    }
}

#[test]
fn binary_observations_are_required_and_bound_to_delivered_payload_bytes() {
    for change in ["missing", "hash", "arch", "unrelated-facts"] {
        let mut f = OfflineFixture::new();
        let payload = f.receipt.payloads.get_mut(&0).unwrap();
        match change {
            "missing" => payload.observations.clear(),
            "hash" => payload.observations[0].sha256 = "5".repeat(64),
            "arch" => payload.observations[0].arch = Architecture::Aarch64,
            "unrelated-facts" => {
                payload.observations[0].provided_versions = vec!["GLIBC_9.99".into()]
            }
            _ => unreachable!(),
        }
        f.save();
        assert!(
            run::verify(&f.out, true).is_err(),
            "accepted {change} binary observation"
        );
    }
}

#[test]
fn cmake_payload_checkpoint_cannot_omit_file_api_provenance() {
    let mut f = OfflineFixture::new();
    let mut c = cmake_config();
    c.targets.truncate(1);
    f.plan = assemble(c);
    f.receipt.plan_id = f.plan.id.clone();
    f.receipt.payloads.get_mut(&0).unwrap().build_id = f.plan.builds[0].id.clone();
    f.receipt.packages.clear();
    f.receipt.validations.clear();
    f.receipt.complete = false;
    f.save();
    assert!(
        run::verify(&f.out, false).is_err(),
        "CMake checkpoint without File API witness was accepted"
    );
}

fn checked(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_fixture(root: &Path) -> Plan {
    fs::create_dir_all(root).unwrap();
    let c = go_config();
    fs::write(
        root.join("release.toml"),
        toml::to_string_pretty(&c).unwrap(),
    )
    .unwrap();
    fs::write(
        root.join("go.mod"),
        "module example.invalid/bird\n\ngo 1.20\n",
    )
    .unwrap();
    fs::write(root.join("main.go"), "package main\nfunc main() {}\n").unwrap();
    checked(Command::new("git").args(["init", "-q"]).current_dir(root));
    checked(Command::new("git").args(["add", "--all"]).current_dir(root));
    checked(
        Command::new("git")
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(root),
    );
    plan::create(root).unwrap()
}

#[test]
fn resume_keeps_the_saved_plan_and_selection_immutable_before_running_tools() {
    for changed in ["plan", "selection"] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("source");
        let p = git_fixture(&root);
        let out = base.join("attempt");
        fs::create_dir(&out).unwrap();
        let receipt = Receipt {
            schema: 6,
            plan_id: p.id.clone(),
            source_commit: p.source.commit.clone(),
            selected: vec![0],
            payloads: BTreeMap::new(),
            packages: BTreeMap::new(),
            validations: BTreeMap::new(),
            failures: vec![],
            complete: false,
            publication_ready: false,
        };
        let mut saved = p.clone();
        if changed == "plan" {
            saved.source_epoch += 1;
        }
        io::write_json_atomic(&out.join("plan.json"), &saved).unwrap();
        io::write_json_atomic(&out.join("receipt.json"), &receipt).unwrap();
        let before = fs::read(out.join("receipt.json")).unwrap();
        let selection = if changed == "selection" {
            &[1][..]
        } else {
            &[0][..]
        };
        let error = run::execute(&root, &p, &out, selection, true, None).unwrap_err();
        assert!(
            error.to_string().contains(if changed == "selection" {
                "selection"
            } else {
                "immutable"
            }),
            "{error:#}"
        );
        assert_eq!(fs::read(out.join("receipt.json")).unwrap(), before);
        assert!(!out.join("invocations").exists());
    }
}

#[test]
fn changed_tracked_source_is_rejected_before_attempt_creation() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("source");
    let p = git_fixture(&root);
    fs::write(
        root.join("main.go"),
        "package main\nfunc main() { println(1) }\n",
    )
    .unwrap();
    let out = base.join("attempt");
    assert!(run::execute(&root, &p, &out, &[0], false, None).is_err());
    assert!(!out.exists());
}
