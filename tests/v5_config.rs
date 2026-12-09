use relship::{
    catalog,
    delivery::model::{Format, NativeMetadata},
    model::SourceIdentity,
    v2::model::{Builder, Resolution},
    v5::{config, migrate, model::*, plan},
};
use std::collections::BTreeMap;

fn config_for(id: &str, go: bool) -> Config {
    let mut product = relship::delivery::model::Product::from_base(relship::v2::model::Product {
        id: "sparrow".into(),
        directory: ".".into(),
        binaries: vec!["sparrow".into()],
        build: if go {
            Builder::Go {
                version: "1.2.3".into(),
                packages: vec![".".into()],
                ldflags: vec![],
            }
        } else {
            Builder::Rust {
                package: "sparrow".into(),
                manifest: "Cargo.toml".into(),
                features: vec![],
                default_features: true,
            }
        },
        targets: vec![],
        assets: vec![],
        prepare: vec![],
        checks: vec![],
        version_args: vec!["--version".into()],
        version_binaries: None,
    });
    product.packaging.native = Some(NativeMetadata {
        name: None,
        description: "Sparrow utility".into(),
        license: "MIT".into(),
        maintainer: "Sparrow Maintainers <maintainers@example.invalid>".into(),
        homepage: None,
        dependencies: BTreeMap::new(),
        install: vec![],
    });
    Config {
        schema: CONFIG_SCHEMA,
        targets: vec![TargetSelection::native(id)],
        products: vec![product],
        packaging: Default::default(),
        timeout_seconds: 1200,
    }
}
fn assembled(config: Config) -> anyhow::Result<Plan> {
    plan::assemble(
        config,
        SourceIdentity {
            commit: "a".repeat(40),
            tree: "b".repeat(40),
            files: BTreeMap::from([("release.toml".into(), "c".repeat(64))]),
            submodules: BTreeMap::new(),
        },
        vec![Resolution {
            version: "1.2.3".into(),
            manifest: "Cargo.toml".into(),
            workspace_manifest: Some("Cargo.toml".into()),
        }],
        1_700_000_000,
    )
}
fn emulated(id: &str) -> RuntimeConstraint {
    let target = catalog::resolve(id).unwrap();
    let (emulator, cpu) = catalog::canonical_emulation(&target).unwrap();
    RuntimeConstraint {
        mode: RuntimeMode::Emulated,
        emulator: Some(emulator),
        cpu: Some(cpu.into()),
        emulator_sha256: Some("e".repeat(64)),
        rootfs_sha256: (target.libc == "glibc").then(|| "f".repeat(64)),
    }
}
#[test]
fn catalog_rejects_aliases_and_keeps_compiler_and_float_contracts_separate() {
    for alias in [
        "armv7-linux",
        "linux-armhf",
        "linux-i386",
        "linux-armv7",
        "linux-386",
        "linux-x86-sse2",
    ] {
        assert!(catalog::resolve(alias).is_err(), "{alias}");
    }
    let rust = catalog::resolve("linux-armv7-gnueabi").unwrap();
    assert_eq!(
        (
            rust.compiler_target.as_str(),
            rust.c_abi.as_str(),
            rust.minimum_kernel.as_deref(),
            rust.minimum_libc.as_deref()
        ),
        (
            "armv7-unknown-linux-gnueabi",
            "eabi-soft",
            Some("4.15"),
            Some("2.27")
        )
    );
    let go = catalog::resolve("linux-armv7-hardfloat").unwrap();
    assert_eq!(
        (
            go.libc.as_str(),
            go.c_abi.as_str(),
            go.compile_env["GOARM"].as_str(),
            go.compile_env["CGO_ENABLED"].as_str()
        ),
        ("none", "not-applicable", "7,hardfloat", "0")
    );
    let go = catalog::resolve("linux-386-sse2").unwrap();
    assert_eq!(go.compile_env["GO386"], "sse2");
    assert_eq!(
        catalog::all()
            .iter()
            .map(|t| &t.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        catalog::all().len()
    );
}
#[test]
fn every_new_target_builds_with_its_exact_catalog_recipe() {
    for (id, go) in [
        ("linux-armv6-gnueabi", false),
        ("linux-armv6-gnueabihf", false),
        ("linux-armv7-gnueabi", false),
        ("linux-armv7-gnueabihf", false),
        ("linux-i686-gnu", false),
        ("linux-armv6-softfloat", true),
        ("linux-armv6-hardfloat", true),
        ("linux-armv7-softfloat", true),
        ("linux-armv7-hardfloat", true),
        ("linux-386-sse2", true),
    ] {
        let p = assembled(config_for(id, go)).unwrap();
        let build = &p.builds[0];
        assert_eq!(build.descriptor, catalog::resolve(id).unwrap());
        assert_eq!(
            build.recipe.compiler_target,
            build.descriptor.compiler_target
        );
        if go {
            assert_eq!(build.recipe.commands[0].env, build.descriptor.compile_env);
        } else {
            assert_eq!(build.recipe.commands[0].env["RUSTFLAGS"], "");
            assert_eq!(build.recipe.commands[0].env["CARGO_ENCODED_RUSTFLAGS"], "");
            assert!(
                build.recipe.commands[0]
                    .argv
                    .windows(2)
                    .any(|v| v == ["--target", build.descriptor.compiler_target.as_str()])
            );
        }
        plan::shape(&p).unwrap();
        assert!(assembled(config_for(id, !go)).is_err());
    }
}
#[test]
fn existing_macos_id_supports_both_builders_without_changing_its_meaning() {
    let mut c = config_for("macos-aarch64", false);
    let mut go = config_for("macos-aarch64", true).products.remove(0);
    go.id = "gobird".into();
    c.products.push(go);
    let source = SourceIdentity {
        commit: "a".repeat(40),
        tree: "b".repeat(40),
        files: BTreeMap::new(),
        submodules: BTreeMap::new(),
    };
    let r = Resolution {
        version: "1.2.3".into(),
        manifest: "Cargo.toml".into(),
        workspace_manifest: Some("Cargo.toml".into()),
    };
    let p = plan::assemble(c, source, vec![r.clone(), r], 1).unwrap();
    assert_eq!(p.targets[0].builder, "any");
    assert_eq!(
        p.builds[0].descriptor.compiler_target,
        "aarch64-apple-darwin"
    );
    assert_eq!(p.builds[1].descriptor.compiler_target, "darwin/arm64");
    assert_eq!(p.builds[1].descriptor.libc, "none");
    assert_eq!(p.builds[1].descriptor.c_abi, "not-applicable");
}
#[test]
fn native_profile_uses_actual_backend_input_and_detected_architecture() {
    let formats = [
        Format::TarGz,
        Format::Zip,
        Format::Deb,
        Format::Rpm,
        Format::Apk,
        Format::Pacman,
        Format::Ipk,
    ];
    for id in [
        "linux-386-sse2",
        "linux-i686-gnu",
        "linux-armv6-softfloat",
        "linux-armv7-softfloat",
        "linux-armv6-hardfloat",
        "linux-armv7-hardfloat",
    ] {
        let target = catalog::resolve(id).unwrap();
        for f in formats {
            let profile = catalog::package_support(&target, f).unwrap();
            assert_eq!(profile.format, f);
            assert_eq!(profile.nfpm_input_arch.is_some(), f.is_native());
        }
    }
    let x86 = catalog::resolve("linux-i686-gnu").unwrap();
    assert_eq!(
        catalog::package_support(&x86, Format::Deb)
            .unwrap()
            .package_arch,
        "i386"
    );
    assert_eq!(
        catalog::package_support(&x86, Format::Rpm)
            .unwrap()
            .package_arch,
        "i686"
    );
    let soft = catalog::resolve("linux-armv7-gnueabi").unwrap();
    assert_eq!(
        catalog::package_support(&soft, Format::Deb)
            .unwrap()
            .package_arch,
        "armel"
    );
    assert!(
        catalog::package_support(&soft, Format::Apk)
            .unwrap_err()
            .to_string()
            .contains("soft-float")
    );
    assert!(catalog::package_support(&soft, Format::Pacman).is_err());
    let ipk = catalog::package_support(&soft, Format::Ipk).unwrap();
    assert!(ipk.compatibility.contains("generic-opkg"));
}
#[test]
fn runtime_constraints_reject_unused_missing_or_wrong_emulation_inputs() {
    let mut c = config_for("linux-armv6-gnueabi", false);
    c.targets[0].runtime = emulated(&c.targets[0].id);
    config::validate(&c).unwrap();
    c.targets[0].runtime.rootfs_sha256 = None;
    assert!(config::validate(&c).is_err());
    c.targets[0].runtime = emulated(&c.targets[0].id);
    c.targets[0].runtime.cpu = Some("cortex-a7".into());
    assert!(config::validate(&c).is_err());
    c.targets[0].runtime = emulated(&c.targets[0].id);
    c.targets[0].runtime.mode = RuntimeMode::Native;
    assert!(config::validate(&c).is_err());
    let mut c = config_for("linux-armv7-hardfloat", true);
    c.targets[0].runtime = emulated(&c.targets[0].id);
    config::validate(&c).unwrap();
    c.targets[0].runtime.rootfs_sha256 = Some("e".repeat(64));
    assert!(config::validate(&c).is_err());
    let mut c = config_for("linux-386-sse2", true);
    c.targets[0].runtime = emulated(&c.targets[0].id);
    c.products[0].checks.push(relship::model::Hook {
        command: vec!["sh".into(), "test.sh".into()],
        env: BTreeMap::new(),
    });
    assert!(config::validate(&c).is_err());
    c.products[0].checks[0].command = vec!["{binary}".into(), "--help".into()];
    assembled(c).unwrap();
}
#[test]
fn rehashed_tampering_cannot_change_descriptor_recipe_or_task_graph() {
    let p = assembled(config_for("linux-armv7-hardfloat", true)).unwrap();
    let mut changed = p.clone();
    changed.builds[0].descriptor.c_abi = "eabi-hard".into();
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::shape(&changed).is_err());
    let mut changed = p.clone();
    changed.builds[0].recipe.commands[0]
        .env
        .insert("GOARM".into(), "5".into());
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::shape(&changed).is_err());
    let mut changed = p.clone();
    changed.tasks.retain(|t| !t.runtime);
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::shape(&changed).is_err());
    let mut changed = p.clone();
    changed.package_profiles[0].package_arch = "anything".into();
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::shape(&changed).is_err());
    let mut changed = p.config.clone();
    changed.targets[0].runtime = emulated(&changed.targets[0].id);
    let emulated = assembled(changed).unwrap();
    assert_ne!(p.id, emulated.id);
    assert_ne!(p.builds[0].id, emulated.builds[0].id);
}
#[test]
fn migration_preserves_old_configuration_and_apply_keeps_original_backup() {
    let text = r#"schema = 3
# existing target comment
targets = [{ os = "linux", arch = "x86_64", abi = "gnu" }]
[[products]]
id = "sparrow"
binaries = ["sparrow"]
targets = ["linux-x86_64-gnu"]
version-args = ["version", "--short"]
[products.build]
kind = "rust"
package = "sparrow"
default-features = false
features = ["tls"]
"#;
    let proposal = migrate::propose_text(text).unwrap();
    assert_eq!(proposal.from_schema, 3);
    assert!(proposal.proposed.contains("# existing target comment"));
    let old: relship::delivery::model::Config = toml::from_str(text).unwrap();
    let new: Config = toml::from_str(&proposal.proposed).unwrap();
    assert_eq!(new.products, old.products);
    assert_eq!(new.packaging, old.packaging);
    assert_eq!(new.targets[0], TargetSelection::native("linux-x86_64-gnu"));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("release.toml"), text).unwrap();
    migrate::apply(dir.path(), &proposal).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("release.toml.schema-3.backup")).unwrap(),
        text
    );
    assert!(migrate::apply(dir.path(), &proposal).is_err());
    assert!(migrate::propose_text(&proposal.proposed).is_err());
}
#[test]
fn strict_new_contract_does_not_accept_old_target_tables_or_extra_fields() {
    let serialized = toml::to_string(&config_for("linux-386-sse2", true)).unwrap();
    assert!(
        toml::from_str::<Config>(&serialized.replace(
            "id = \"linux-386-sse2\"",
            "id = \"linux-386-sse2\"\narch = \"386\""
        ))
        .is_err()
    );
    assert!(config::validate(&config_for("linux-armv7", true)).is_err());
    let mut c = config_for("linux-armv7-hardfloat", true);
    c.products[0].targets = vec!["linux-armv7-softfloat".into()];
    assert!(config::validate(&c).is_err());
}

#[test]
fn rust_recipe_overrides_ambient_and_tracked_cpu_flags_in_actual_cargo_build() {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::create_dir_all(dir.path().join(".cargo")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"sparrow\"\nversion = \"1.2.3\"\nedition = \"2024\"\n[workspace]\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/main.rs"),
        "fn main() { println!(\"sparrow 1.2.3\"); }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join(".cargo/config.toml"),
        "[build]\nrustflags = [\"-Ctarget-cpu=undeclared-invalid-cpu\"]\n",
    )
    .unwrap();
    let output = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let host = relship::v2::builder::native_target_at(dir.path(), "rust").unwrap();
    let c = config_for(&host.key(), false);
    let t = catalog::for_builder(
        &catalog::resolve(&host.key()).unwrap(),
        &c.products[0].build,
    )
    .unwrap();
    let recipe = plan::recipe(
        &c.products[0],
        &Resolution {
            version: "1.2.3".into(),
            manifest: "Cargo.toml".into(),
            workspace_manifest: Some("Cargo.toml".into()),
        },
        &t,
        dir.path().join("output").to_str().unwrap(),
    )
    .unwrap();
    let command = &recipe.commands[0];
    let output = Command::new(&command.argv[0])
        .args(&command.argv[1..])
        .current_dir(dir.path())
        .env("RUSTFLAGS", "-Ctarget-cpu=undeclared-invalid-cpu")
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            "-Ctarget-cpu=undeclared-invalid-cpu",
        )
        .envs(&command.env)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("undeclared-invalid-cpu"));
}

#[test]
fn ambient_target_specific_rustflags_require_explicit_removal() {
    const MARKER: &str = "REL_V5_ENVIRONMENT_CHILD";
    if std::env::var_os(MARKER).is_some() {
        let error =
            config::validate_build_environment(&config_for("linux-i686-gnu", false)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUSTFLAGS")
        );
        config::validate_build_environment(&config_for("linux-386-sse2", true)).unwrap();
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "ambient_target_specific_rustflags_require_explicit_removal",
            "--nocapture",
        ])
        .env(MARKER, "1")
        .env(
            "CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUSTFLAGS",
            "-Ctarget-cpu=native",
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn older_migration_preserves_hooks_and_refuses_schema_one_shared_generation() {
    let text = r#"schema = 2
targets = [{ os = "linux", arch = "x86_64", abi = "gnu" }]
[[products]]
id = "sparrow"
binaries = ["sparrow"]
prepare = [{ command = ["sh", "release/prepare.sh", "literal argument"], env = { MESSAGE = "unchanged" } }]
checks = [{ command = ["{binary}", "--help"] }]
[products.build]
kind = "rust"
package = "sparrow"
"#;
    let proposal = migrate::propose_text(text).unwrap();
    let old: relship::v2::model::Config = toml::from_str(text).unwrap();
    let new: Config = toml::from_str(&proposal.proposed).unwrap();
    assert_eq!(proposal.from_schema, 2);
    assert_eq!(new.products[0].base(), old.products[0]);
    let schema_one = r#"schema = 1
targets = ["x86_64-unknown-linux-gnu"]
generated = ["target/generated"]
prepare = [{ command = ["sh", "release/prepare.sh"] }]
[[products]]
package = "sparrow"
binaries = ["sparrow"]
"#;
    assert!(
        migrate::propose_text(schema_one)
            .unwrap_err()
            .to_string()
            .contains("manual")
    );
    let simple = schema_one
        .replace("generated = [\"target/generated\"]\n", "")
        .replace(
            "prepare = [{ command = [\"sh\", \"release/prepare.sh\"] }]\n",
            "",
        );
    let proposal = migrate::propose_text(&simple).unwrap();
    let new: Config = toml::from_str(&proposal.proposed).unwrap();
    assert_eq!(proposal.from_schema, 1);
    assert_eq!(new.targets[0].id, "linux-x86_64-gnu");
    assert_eq!(new.products[0].id, "sparrow");
}

#[test]
fn saved_engine_identity_remains_bound_to_all_semantic_build_records() {
    let current = assembled(config_for("linux-armv7-hardfloat", true)).unwrap();
    let saved_engine = relship::source::digest(b"previous protocol-5 engine source");
    assert_ne!(saved_engine, plan::ENGINE_SOURCE_ID);
    let saved = plan::assemble_with_engine_identity(
        current.config.clone(),
        current.source.clone(),
        current.resolved.clone(),
        current.source_epoch,
        &saved_engine,
    )
    .unwrap();
    plan::shape(&saved).unwrap();
    assert_eq!(saved.engine_source_id, saved_engine);
    assert_ne!(saved.id, current.id);
    assert_ne!(saved.builds[0].id, current.builds[0].id);
    assert_ne!(saved.packages[0].id, current.packages[0].id);

    let mut changed_outer_only = current.clone();
    changed_outer_only.engine_source_id = saved_engine;
    changed_outer_only.id = plan::id(&changed_outer_only).unwrap();
    assert!(plan::shape(&changed_outer_only).is_err());
    let mut changed = saved;
    changed.engine_source_id = "not-a-source-digest".into();
    changed.id = plan::id(&changed).unwrap();
    assert!(plan::shape(&changed).is_err());
}

#[test]
fn previous_engine_plan_validates_offline_but_cannot_execute_with_current_engine() {
    #[path = "common/mod.rs"]
    mod fixture;
    let fixture = fixture::Fixture::new();
    let proposal = migrate::propose(&fixture.root).unwrap();
    std::fs::write(fixture.root.join("release.toml"), proposal.proposed).unwrap();
    fixture.commit();
    let current = plan::create(&fixture.root).unwrap();
    assert_eq!(current.engine_source_id, plan::ENGINE_SOURCE_ID);
    let saved = plan::assemble_with_engine_identity(
        current.config.clone(),
        current.source.clone(),
        current.resolved.clone(),
        current.source_epoch,
        &relship::source::digest(b"previous protocol-5 source"),
    )
    .unwrap();
    plan::validate_saved(&fixture.root, &saved).unwrap();
    let mut saved_version = saved.clone();
    saved_version.implementation = "cli-release-kit-engine/0.0.1".into();
    saved_version.id = plan::id(&saved_version).unwrap();
    plan::shape(&saved_version).unwrap();
    plan::validate_saved(&fixture.root, &saved_version).unwrap();
    let assignment = relship::v5::run::assignment(&saved, &Default::default()).unwrap();
    let error = relship::v5::run::execute(
        &fixture.root,
        &saved,
        &assignment,
        &fixture.output("old-engine-attempt"),
        false,
        &[],
        None,
        None,
        &Default::default(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("planned engine source identity"),
        "{error:#}"
    );
}

#[test]
fn armv6_debian_profile_exposes_the_distribution_cpu_floor() {
    for id in [
        "linux-armv6-gnueabihf",
        "linux-armv6-softfloat",
        "linux-armv6-hardfloat",
    ] {
        let profile =
            catalog::package_support(&catalog::resolve(id).unwrap(), Format::Deb).unwrap();
        assert_eq!(profile.package_arch, "armhf");
        assert!(
            profile
                .compatibility
                .contains("ARMv7, Thumb-2 and VFPv3-D16")
        );
        assert!(
            profile
                .compatibility
                .contains("does not establish ARMv6 Debian qualification")
        );
        if id.ends_with("softfloat") {
            assert!(
                profile
                    .compatibility
                    .contains("pure Go softfloat with no C ABI")
            );
        }
    }
    let soft_abi = catalog::package_support(
        &catalog::resolve("linux-armv6-gnueabi").unwrap(),
        Format::Deb,
    )
    .unwrap();
    assert_eq!(soft_abi.package_arch, "armel");
    assert!(!soft_abi.compatibility.contains("Debian armhf"));
}

#[test]
fn saved_plan_versions_use_the_stable_implementation_wire_prefix() {
    let current = assembled(config_for("linux-armv7-hardfloat", true)).unwrap();
    for version in ["0.0.1", "9.8.7-preview.1+saved"] {
        let mut saved = current.clone();
        saved.implementation = format!("cli-release-kit-engine/{version}");
        saved.id = plan::id(&saved).unwrap();
        plan::shape(&saved).unwrap();
        assert_ne!(saved.id, current.id);
    }
    for implementation in [
        "relship/1.0.0",
        "cli-release-kit-engine/invalid",
        "cli-release-kit-engine/1.2",
        "cli-release-kit-engine/",
    ] {
        let mut malformed = current.clone();
        malformed.implementation = implementation.into();
        malformed.id = plan::id(&malformed).unwrap();
        assert!(plan::shape(&malformed).is_err());
    }
}
