use relship::{
    ci,
    compatibility::{self, Architecture, Environment, ToolInput},
    qualified::{
        config,
        environment::{self, Lock, ToolVersions},
    },
};
use std::collections::BTreeMap;

fn lock() -> Lock {
    let mut profile = compatibility::Profile::linux_glibc217(Architecture::X86_64).unwrap();
    environment::freeze_linux_support(&mut profile).unwrap();
    if let Environment::LinuxContainer { tools, .. } = &mut profile.environment {
        tools.extend(
            compatibility::language_tools_version("linux", "rust", Architecture::X86_64, "1.96.0")
                .unwrap(),
        );
    }
    Lock {
        schema: 1,
        planning_tools: ToolVersions {
            rust_version: Some("1.96.0".into()),
            ..Default::default()
        },
        profiles: BTreeMap::from([("linux".into(), profile)]),
        targets: BTreeMap::from([("linux-x86_64-gnu".into(), "linux".into())]),
        local_targets: BTreeMap::new(),
        build_tools: BTreeMap::from([(
            "linux".into(),
            ToolVersions {
                rust_version: Some("1.96.0".into()),
                ..Default::default()
            },
        )]),
    }
}

fn ci() -> ci::model::Config {
    serde_json::from_value(serde_json::json!({
        "schema": 1, "execution-protocol": 6,
        "engine": {"version": "0.1.0", "source-id": "1".repeat(64), "contract": 1},
        "installs": {},
        "coordinator": {"host": "linux-x86_64", "runs-on": ["ubuntu-24.04"], "rust-version": "1.96.0"},
        "workers": {"linux": {"runner": {"host": "linux-x86_64", "runs-on": ["ubuntu-24.04"], "rust-version": "1.96.0"}, "targets": ["linux-x86_64-gnu"]}},
        "trusted": {"branch": "main", "environment": "seal", "signing-secret": "SIGNING_KEY"},
        "delivery": {"repository": "fixture/releases", "environment": "delivery", "policy": "trust.toml"}
    })).unwrap()
}

#[test]
fn local_environment_lock_round_trips_without_ci_install_or_delivery_policy() {
    let lock = lock();
    let text = environment::serialize(&lock).unwrap();
    assert!(!text.contains("installs"));
    assert!(!text.contains("trusted"));
    assert!(!text.contains("delivery"));
    assert_eq!(environment::parse(&text).unwrap(), lock);
    let config = config::parse(
        r#"schema = 5
targets = ["linux-x86_64-gnu"]
[[products]]
id = "bird"
binaries = ["bird"]
build = {kind = "rust", package = "bird"}
"#,
    )
    .unwrap();
    environment::validate_for_config(&lock, &config).unwrap();
    let mut incomplete = lock.clone();
    if let Environment::LinuxContainer { tools, .. } =
        &mut incomplete.profiles.get_mut("linux").unwrap().environment
    {
        tools.retain(|input| !matches!(input, ToolInput::Raw { name, .. } if name == "perl-rpm-perl-IPC-Cmd"));
    }
    assert!(
        environment::validate_for_config(&incomplete, &config)
            .unwrap_err()
            .to_string()
            .contains("support closure")
    );
    let mut missing = lock;
    missing.build_tools.clear();
    assert!(environment::validate_for_config(&missing, &config).is_err());
}

#[test]
fn lock_rejects_ambiguous_targets_moving_versions_and_incomplete_components() {
    let good = lock();
    for mutation in 0..5 {
        let mut lock = good.clone();
        match mutation {
            0 => {
                lock.targets
                    .insert("linux-x86_64-gnu".into(), "absent".into());
            }
            1 => {
                lock.planning_tools.rust_version = Some("stable".into());
            }
            2 => {
                lock.build_tools.get_mut("linux").unwrap().rust_version = Some("1.96.1".into());
            }
            3 => {
                if let Environment::LinuxContainer { tools, .. } =
                    &mut lock.profiles.get_mut("linux").unwrap().environment
                {
                    tools.retain(|tool| !matches!(tool, ToolInput::Archive { name, .. } if name == "rust-std"));
                }
            }
            4 => {
                lock.profiles.get_mut("linux").unwrap().minimum_libc = Some("2.28".into());
            }
            _ => unreachable!(),
        }
        assert!(
            environment::validate(&lock).is_err(),
            "accepted invalid lock mutation {mutation}"
        );
    }
}

#[test]
fn frozen_language_components_do_not_resolve_against_a_later_catalog() {
    let mut lock = lock();
    lock.build_tools.get_mut("linux").unwrap().rust_version = Some("1.99.0".into());
    if let Environment::LinuxContainer { tools, .. } =
        &mut lock.profiles.get_mut("linux").unwrap().environment
    {
        for input in tools {
            if let ToolInput::Archive { name, version, .. } = input
                && ["cargo", "rustc", "rust-std"].contains(&name.as_str())
            {
                *version = "1.99.0".into();
            }
        }
    }
    assert!(
        compatibility::language_tools_version("linux", "rust", Architecture::X86_64, "1.99.0")
            .is_err()
    );
    environment::parse(&environment::serialize(&lock).unwrap()).unwrap();
}

#[test]
fn duplicate_ci_inputs_must_agree_with_the_source_environment_lock() {
    let lock = lock();
    let mut ci = ci();
    environment::reject_ci_conflicts(&lock, &ci).unwrap();
    ci.coordinator.rust_version = Some("1.95.0".into());
    assert!(
        environment::reject_ci_conflicts(&lock, &ci)
            .unwrap_err()
            .to_string()
            .contains("coordinator")
    );
    ci.coordinator.rust_version = Some("1.96.0".into());
    ci.workers.get_mut("linux").unwrap().runner.rust_version = Some("1.95.0".into());
    assert!(environment::reject_ci_conflicts(&lock, &ci).is_err());
    ci.workers.get_mut("linux").unwrap().runner.rust_version = Some("1.96.0".into());
    ci.environments
        .insert("linux-x86_64-gnu".into(), lock.profiles["linux"].clone());
    let mut conflicting = lock.profiles["linux"].clone();
    conflicting
        .qualification
        .push_str(" different reviewed context");
    ci.environments.insert("linux-x86_64".into(), conflicting);
    assert!(environment::reject_ci_conflicts(&lock, &ci).is_err());
}

#[test]
fn unset_lock_fields_and_worker_host_aliases_cannot_hide_ci_version_overrides() {
    let mut lock = lock();
    let mut ci = ci();
    ci.coordinator.go_version = Some("1.27.4".into());
    assert!(
        environment::reject_ci_conflicts(&lock, &ci)
            .unwrap_err()
            .to_string()
            .contains("<unset>")
    );
    ci.coordinator.go_version = None;
    ci.workers.get_mut("linux").unwrap().targets = vec!["linux-x86_64".into()];
    ci.workers.get_mut("linux").unwrap().runner.rust_version = Some("1.95.0".into());
    assert!(environment::reject_ci_conflicts(&lock, &ci).is_err());
    ci.workers.get_mut("linux").unwrap().runner.rust_version = Some("1.96.0".into());
    environment::reject_ci_conflicts(&lock, &ci).unwrap();
    lock.build_tools.get_mut("linux").unwrap().rust_version = None;
    assert!(
        environment::reject_ci_conflicts(&lock, &ci)
            .unwrap_err()
            .to_string()
            .contains("<unset>")
    );
}

#[test]
fn explicit_ci_import_copies_profiles_and_exact_archives_without_install_policy() {
    let imported = environment::import_ci(&ci()).unwrap();
    assert_eq!(imported.targets["linux-x86_64-gnu"], "linux-x86_64-gnu");
    assert_eq!(
        environment::versions_for_target(&imported, "linux-x86_64-gnu")
            .unwrap()
            .rust_version
            .as_deref(),
        Some("1.96.0")
    );
    let mut unsupported = ci();
    unsupported
        .workers
        .get_mut("linux")
        .unwrap()
        .runner
        .rust_version = Some("1.99.0".into());
    assert!(environment::import_ci(&unsupported).is_err());
}

#[test]
fn configured_native_versions_can_differ_from_legacy_defaults_but_cannot_substitute() {
    use relship::qualified::toolchain::validate_native_compiler_version;
    validate_native_compiler_version(
        "/sdk/bin/rustc",
        "rustc 1.95.0 (fixture)\nhost: aarch64-apple-darwin\n",
        "aarch64-apple-darwin",
        "1.95.0",
    )
    .unwrap();
    assert!(
        validate_native_compiler_version(
            "/sdk/bin/rustc",
            "rustc 1.96.0 (fixture)\nhost: aarch64-apple-darwin\n",
            "aarch64-apple-darwin",
            "1.95.0"
        )
        .is_err()
    );
    assert!(
        validate_native_compiler_version(
            "/sdk/bin/rustc",
            "rustc 1.95.0 (fixture)\nhost: x86_64-apple-darwin\n",
            "aarch64-apple-darwin",
            "1.95.0"
        )
        .is_err()
    );
}

#[test]
fn local_and_ci_profiles_select_distinct_native_sdk_paths_and_versions_explicitly() {
    fn native(root: &str) -> compatibility::Profile {
        let roots = BTreeMap::from([(root.to_owned(), "1".repeat(64))]);
        compatibility::resolve_native6(
            "macos",
            Architecture::Aarch64,
            Some(compatibility::NativeSdkExpectation {
                sdk_id: "reviewed-go".into(),
                sdk_version: "reviewed".into(),
                sdk_content_sha256: compatibility::NativeSdkExpectation::roots_digest(&roots)
                    .unwrap(),
                roots,
                environment: BTreeMap::new(),
                tool_sha256: BTreeMap::from([(format!("{root}/bin/go"), "2".repeat(64))]),
            }),
        )
        .unwrap()
    }
    let ci = native("/opt/ci/go");
    let local = native("/Users/fixture/sdk/go");
    let lock = Lock {
        schema: 1,
        planning_tools: ToolVersions {
            go_version: Some("1.28.0".into()),
            ..Default::default()
        },
        profiles: BTreeMap::from([("ci".into(), ci.clone()), ("local".into(), local.clone())]),
        targets: BTreeMap::from([("macos-aarch64".into(), "ci".into())]),
        local_targets: BTreeMap::from([("macos-aarch64".into(), "local".into())]),
        build_tools: BTreeMap::from([
            (
                "ci".into(),
                ToolVersions {
                    go_version: Some("1.27.4".into()),
                    ..Default::default()
                },
            ),
            (
                "local".into(),
                ToolVersions {
                    go_version: Some("1.28.0".into()),
                    ..Default::default()
                },
            ),
        ]),
    };
    let restored = environment::parse(&environment::serialize(&lock).unwrap()).unwrap();
    assert_eq!(
        environment::profile_for_target(&restored, "macos-aarch64").unwrap(),
        &ci
    );
    assert_eq!(
        environment::profile_for_target_in(&restored, "macos-aarch64", false).unwrap(),
        &ci
    );
    assert_eq!(
        environment::profile_for_target_in(&restored, "macos-aarch64", true).unwrap(),
        &local
    );
    assert_eq!(
        environment::versions_for_target_in(&restored, "macos-aarch64", false)
            .unwrap()
            .go_version
            .as_deref(),
        Some("1.27.4")
    );
    assert_eq!(
        environment::versions_for_target_in(&restored, "macos-aarch64", true)
            .unwrap()
            .go_version
            .as_deref(),
        Some("1.28.0")
    );
    let mut config = config::parse(
        r#"schema = 5
targets = ["macos-aarch64"]
[[products]]
id = "bird"
binaries = ["bird"]
build = {kind = "go", version = "1.2.3", packages = ["."]}
"#,
    )
    .unwrap();
    environment::validate_for_config_in(&restored, &config, false).unwrap();
    environment::validate_for_config_in(&restored, &config, true).unwrap();
    config.environment_lock = Some("release-env.lock".into());
    let text = environment::serialize(&restored).unwrap();
    let source = relship::model::SourceIdentity {
        commit: "1".repeat(40),
        tree: "2".repeat(40),
        files: BTreeMap::from([(
            "release-env.lock".into(),
            relship::source::digest(text.as_bytes()),
        )]),
        submodules: BTreeMap::new(),
    };
    let resolution = relship::v2::model::Resolution {
        version: "1.2.3".into(),
        manifest: "go.mod".into(),
        workspace_manifest: None,
    };
    use relship::qualified::{model::EnvironmentContext, plan};
    let local_plan = plan::assemble_locked_in(
        config.clone(),
        source.clone(),
        vec![resolution.clone()],
        1_700_000_000,
        None,
        Some(text.clone()),
        EnvironmentContext::Local,
    )
    .unwrap();
    let ci_plan = plan::assemble_locked_in(
        config,
        source,
        vec![resolution],
        1_700_000_000,
        None,
        Some(text),
        EnvironmentContext::Ci,
    )
    .unwrap();
    assert_ne!(local_plan.id, ci_plan.id);
    assert_eq!(local_plan.builds[0].profile, local);
    assert_eq!(ci_plan.builds[0].profile, ci);
    plan::validate_offline(&local_plan).unwrap();
    plan::validate_offline(&ci_plan).unwrap();
    let mut tampered = local_plan;
    tampered.environment_context = Some(EnvironmentContext::Ci);
    tampered.id = plan::id(&tampered).unwrap();
    assert!(plan::validate_offline(&tampered).is_err());
    let mut invalid = restored;
    invalid
        .local_targets
        .insert("macos-x86_64".into(), "local".into());
    assert!(environment::validate(&invalid).is_err());
}
