mod common;
use relship::{
    delivery::{config, migrate, model::*, plan},
    model::SourceIdentity,
    v2,
};
use std::{collections::BTreeMap, fs};

fn fixture_config() -> Config {
    toml::from_str(
        r#"
schema = 3
targets = [
  { os = "macos", arch = "aarch64" },
  { os = "linux", arch = "x86_64", abi = "gnu" },
  { os = "windows", arch = "x86_64", abi = "msvc" },
]
[[products]]
id = "sparrow"
binaries = ["sparrow"]
assets = [{ source = "README.md", path = "docs/README.md" }]
[products.build]
kind = "rust"
package = "sparrow"
"#,
    )
    .unwrap()
}

fn native() -> NativeMetadata {
    NativeMetadata {
        name: None,
        description: "Sparrow command line utility".into(),
        license: "MIT".into(),
        maintainer: "Sparrow Maintainers <maintainers@example.invalid>".into(),
        homepage: None,
        dependencies: BTreeMap::new(),
        install: vec![],
    }
}

fn assembled(config: Config, version: &str) -> anyhow::Result<Plan> {
    plan::assemble(
        config,
        SourceIdentity {
            commit: "a".repeat(40),
            tree: "b".repeat(40),
            files: BTreeMap::from([("release.toml".into(), "c".repeat(64))]),
            submodules: BTreeMap::new(),
        },
        vec![v2::model::Resolution {
            version: version.into(),
            manifest: "Cargo.toml".into(),
            workspace_manifest: Some("Cargo.toml".into()),
        }],
        1_700_000_000,
    )
}

#[test]
fn defaults_keep_one_build_per_target_and_archive_layout() {
    let plan = assembled(fixture_config(), "1.2.3").unwrap();
    assert_eq!(plan.builds.len(), 3);
    assert_eq!(
        plan.packages.iter().map(|p| p.format).collect::<Vec<_>>(),
        vec![Format::TarGz, Format::TarGz, Format::Zip]
    );
    assert!(
        plan.packages
            .iter()
            .all(|p| p.install.iter().all(|m| m.source == m.destination))
    );
    assert_eq!(plan::build_view(&plan).unwrap().units.len(), 3);
    plan::shape(&plan).unwrap();
}

#[test]
fn product_os_formats_replace_global_list_in_full() {
    let mut config = fixture_config();
    config.packaging.formats.insert(
        "linux".into(),
        vec![Format::TarGz, Format::Zip, Format::Deb],
    );
    config.products[0]
        .packaging
        .formats
        .insert("linux".into(), vec![Format::Rpm]);
    config.products[0].packaging.native = Some(native());
    let plan = assembled(config, "1.2.3").unwrap();
    assert_eq!(plan.builds.len(), 3);
    assert_eq!(
        plan.packages.iter().map(|p| p.format).collect::<Vec<_>>(),
        vec![Format::TarGz, Format::Rpm, Format::Zip]
    );
}

#[test]
fn both_archive_formats_work_on_every_os() {
    let mut config = fixture_config();
    for os in ["macos", "linux", "windows"] {
        config
            .packaging
            .formats
            .insert(os.into(), vec![Format::TarGz, Format::Zip]);
    }
    let plan = assembled(config, "1.2.3").unwrap();
    assert_eq!(plan.builds.len(), 3);
    assert_eq!(plan.packages.len(), 6);
    assert!(
        plan.packages
            .iter()
            .any(|p| p.filename.ends_with("windows-x86_64-msvc.tar.gz"))
    );
}

#[test]
fn native_recipes_bind_resolved_version_arch_install_and_backend() {
    let mut config = fixture_config();
    config.products[0].packaging.formats.insert(
        "linux".into(),
        vec![
            Format::Deb,
            Format::Rpm,
            Format::Apk,
            Format::Pacman,
            Format::Ipk,
        ],
    );
    let mut metadata = native();
    metadata.name = Some("sparrow-cli".into());
    metadata
        .dependencies
        .insert(Format::Deb, vec!["libc6 (>= 2.28)".into()]);
    metadata.install.push(InstallMapping {
        source: "docs/README.md".into(),
        destination: "/usr/share/doc/sparrow-cli/README.md".into(),
    });
    config.products[0].packaging.native = Some(metadata);
    let plan = assembled(config, "1.2.3-rc.1+build.7").unwrap();
    let packages = plan
        .packages
        .iter()
        .filter(|p| p.format.is_native())
        .collect::<Vec<_>>();
    assert_eq!(packages.len(), 5);
    for spec in &packages {
        assert_eq!(spec.metadata.version, "1.2.3-rc.1+build.7");
        assert_eq!(spec.metadata.release, 1);
        assert_eq!(spec.source_epoch, 1_700_000_000);
        assert_eq!(spec.backend.as_ref().unwrap().version, NFPM_VERSION);
        assert!(
            spec.install
                .iter()
                .any(|m| m.source == "sparrow" && m.destination == "usr/bin/sparrow")
        );
        assert!(
            spec.install
                .iter()
                .any(|m| m.destination == "usr/share/doc/sparrow-cli/README.md")
        );
    }
    assert_eq!(packages[0].metadata.arch, "amd64");
    assert_eq!(packages[1].metadata.arch, "x86_64");
    assert_eq!(packages[4].metadata.arch, "x86_64");
    assert_eq!(packages[0].metadata.dependencies, vec!["libc6 (>= 2.28)"]);
    assert!(packages[1].metadata.dependencies.is_empty());
    assert_eq!(
        packages[0].native_version.as_deref(),
        Some("1.2.3~rc.1+build.7-1")
    );
    assert_eq!(
        packages[3].native_version.as_deref(),
        Some("1.2.3_rc.1+build.7-1")
    );
}

#[test]
fn rejects_invalid_abi_and_duplicate_target_keys() {
    let mut config = fixture_config();
    config.targets[1].abi = Some("msvc".into());
    assert!(config::validate(&config).is_err());
    let mut config = fixture_config();
    config.products[0].targets = vec![config.targets[1].key()];
    config.targets.push(config.targets[1].clone());
    assert!(
        config::validate(&config)
            .unwrap_err()
            .to_string()
            .contains("duplicate target")
    );
}

#[test]
fn go_abi_free_and_rust_abi_targets_remain_distinct() {
    let mut config = fixture_config();
    config.products[0].targets = vec![config.targets[1].key()];
    let mut target = config.targets[1].clone();
    target.abi = None;
    let mut product = config.products[0].clone();
    product.id = "go-sparrow".into();
    product.targets = vec![target.key()];
    product.build = v2::model::Builder::Go {
        version: "1.2.3".into(),
        packages: vec![".".into()],
        ldflags: vec![],
    };
    config.targets.push(target);
    config.products.push(product);
    config::validate(&config).unwrap();
    let mut invalid = config.clone();
    invalid.targets[0].os = "darwin".into();
    assert!(config::validate(&invalid).is_err());
    invalid = config;
    invalid.targets[0].arch = "arm64".into();
    assert!(config::validate(&invalid).is_err());
}

#[test]
fn rejects_unknown_empty_duplicate_and_wrong_os_formats() {
    assert!(toml::from_str::<PackagingDefaults>("formats = { linux = [\"msi\"] }").is_err());
    for formats in [vec![], vec![Format::Zip, Format::Zip], vec![Format::Deb]] {
        let mut config = fixture_config();
        config.packaging.formats.insert("windows".into(), formats);
        assert!(config::validate(&config).is_err());
    }
    let mut config = fixture_config();
    config
        .packaging
        .formats
        .insert("darwin".into(), vec![Format::Zip]);
    assert!(config::validate(&config).is_err());
}

#[test]
fn native_metadata_and_full_install_mapping_are_validated() {
    let mut config = fixture_config();
    config
        .packaging
        .formats
        .insert("linux".into(), vec![Format::Deb]);
    assert!(config::validate(&config).is_err());
    config.products[0].packaging.native = Some(native());
    for destination in [
        "relative/path",
        "/usr/../etc/config",
        "//usr/bin/sparrow",
        "/usr/bin/",
    ] {
        config.products[0]
            .packaging
            .native
            .as_mut()
            .unwrap()
            .install = vec![InstallMapping {
            source: "sparrow".into(),
            destination: destination.into(),
        }];
        assert!(config::validate(&config).is_err(), "{destination}");
    }
    config.products[0]
        .packaging
        .native
        .as_mut()
        .unwrap()
        .install = vec![InstallMapping {
        source: "docs/README.md".into(),
        destination: "/usr/bin/sparrow".into(),
    }];
    assert!(
        assembled(config, "1.2.3")
            .unwrap_err()
            .to_string()
            .contains("collide")
    );
}

#[test]
fn native_versions_require_semver_from_resolution() {
    let mut config = fixture_config();
    config
        .packaging
        .formats
        .insert("linux".into(), vec![Format::Deb]);
    config.products[0].packaging.native = Some(native());
    for version in [
        "vv1.2.3",
        "V1.2.3",
        "1.2",
        "01.2.3",
        "1.2.3-01",
        "1.2.3+",
        "1.2.3+build+again",
    ] {
        assert!(assembled(config.clone(), version).is_err(), "{version}");
    }
    let plan = assembled(config, "v1.2.3").unwrap();
    let package = plan
        .packages
        .iter()
        .find(|p| p.format == Format::Deb)
        .unwrap();
    assert_eq!(package.metadata.version, "v1.2.3");
    assert_eq!(package.native_version.as_deref(), Some("1.2.3-1"));
}

#[test]
fn filenames_escape_version_metadata_without_losing_identity() {
    let plan = assembled(fixture_config(), "1.2.3+build.7").unwrap();
    assert!(
        plan.packages
            .iter()
            .all(|p| p.filename.contains("1.2.3_2bbuild.7"))
    );
    assert_eq!(plan::filename_version("1.2.3+meta"), "1.2.3_2bmeta");
    assert_ne!(
        plan::filename_version("1.2.3+meta"),
        plan::filename_version("1.2.3_2bmeta")
    );
}

#[test]
fn shape_rejects_rehashed_recipe_and_accepts_other_engine_source() {
    let mut plan = assembled(fixture_config(), "1.2.3").unwrap();
    plan.engine_source_id = "d".repeat(64);
    plan.id = plan::id(&plan).unwrap();
    plan::shape(&plan).unwrap();
    plan.packages[0].metadata.version = "9.9.9".into();
    plan.id = plan::id(&plan).unwrap();
    assert!(plan::shape(&plan).is_err());
}

#[test]
fn schema_two_migration_preserves_comments_and_does_not_write() {
    let fixture = common::Fixture::new();
    let original = "# owner note\nschema = 2 # preserve inline\ntargets = [{ os = \"macos\", arch = \"aarch64\" }]\n[[products]]\nid = \"sparrow\"\nbinaries = [\"sparrow\"]\n[products.build]\nkind = \"rust\"\npackage = \"sparrow\" # package note\n";
    fs::write(fixture.root.join("release.toml"), original).unwrap();
    let proposed = migrate::propose(&fixture.root).unwrap();
    assert_eq!(
        proposed.proposed,
        original.replace("schema = 2", "schema = 3")
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("release.toml")).unwrap(),
        original
    );
    config::validate(&toml::from_str(&proposed.proposed).unwrap()).unwrap();
}

#[test]
fn simple_schema_one_migration_and_clean_source_validation() {
    let fixture = common::Fixture::new();
    let proposal = migrate::propose(&fixture.root).unwrap();
    assert_eq!(proposal.from_schema, 1);
    let migrated: Config = toml::from_str(&proposal.proposed).unwrap();
    assert_eq!(migrated.products[0].id, "sparrow");
    fs::write(fixture.root.join("release.toml"), proposal.proposed).unwrap();
    assert!(
        plan::create(&fixture.root)
            .unwrap_err()
            .to_string()
            .contains("clean committed")
    );
    fixture.commit();
    let plan = plan::create(&fixture.root).unwrap();
    plan::validate_saved(&fixture.root, &plan).unwrap();
    fs::write(fixture.root.join("README.md"), "changed source\n").unwrap();
    assert!(plan::validate_saved(&fixture.root, &plan).is_err());
}

#[test]
fn schema_one_generated_hooks_need_manual_migration() {
    let fixture = common::Fixture::new();
    let original = fs::read_to_string(fixture.root.join("release.toml"))
        .unwrap()
        .replace("schema = 1", "schema = 1\ngenerated = [\"target/assets\"]");
    assert!(
        migrate::propose_text(&original)
            .unwrap_err()
            .to_string()
            .contains("manual hook")
    );
    let global_prepare = fs::read_to_string(fixture.root.join("release.toml"))
        .unwrap()
        .replace(
            "schema = 1",
            "schema = 1\nprepare = [{command = [\"sh\", \"prepare.sh\"]}]",
        );
    assert!(
        migrate::propose_text(&global_prepare)
            .unwrap_err()
            .to_string()
            .contains("manual migration")
    );
}

#[test]
fn doctor_reports_schema_three_planning_readiness_and_returns_blocked_error() {
    let fixture = common::Fixture::new();
    let proposal = migrate::propose(&fixture.root).unwrap();
    fs::write(fixture.root.join("release.toml"), proposal.proposed).unwrap();

    let blocked = fixture.cli(&["doctor"]);
    assert!(
        !blocked.status.success(),
        "blocked doctor should return an error"
    );
    let report: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(report["schema"], 3);
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(report["checks"]["planning"]["status"], "blocked");
    assert!(
        report["checks"]["planning"]["detail"]
            .as_str()
            .unwrap()
            .contains("clean committed source tree")
    );
    assert!(
        report["next_step"]
            .as_str()
            .unwrap()
            .contains("rerun `relship-lab doctor`")
    );
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains("preflight found planning blockers"),
        "{}",
        String::from_utf8_lossy(&blocked.stderr)
    );

    let human = fixture.cli(&["--human", "doctor"]);
    assert!(!human.status.success(), "blocked human doctor should fail");
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(stdout.contains("relship-lab doctor"), "{stdout}");
    assert!(stdout.contains("planning: blocked"), "{stdout}");
    assert!(stdout.contains("result: blocked"), "{stdout}");
    assert!(stdout.contains("next:"), "{stdout}");
    assert!(!stdout.trim_start().starts_with('{'), "{stdout}");

    fixture.commit();
    let ready = fixture.cli(&["doctor"]);
    assert!(
        ready.status.success(),
        "{}",
        String::from_utf8_lossy(&ready.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&ready.stdout).unwrap();
    assert_eq!(report["ready_to_plan"], true);
    assert_eq!(report["checks"]["planning"]["status"], "ok");
    assert!(
        report["next_step"]
            .as_str()
            .unwrap()
            .contains("relship-lab plan")
    );
}
