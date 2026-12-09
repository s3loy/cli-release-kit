use relship::{
    cmake::InputSelection,
    compatibility::{Environment, NativeSdkExpectation, ToolInput},
    model::SourceIdentity,
    qualified::{
        cmake_boundary::{CmakeBoundary, roots},
        config,
        model::Plan,
        plan,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const NONCE: &str = "0123456789abcdef0123456789abcdef";

fn archive(name: &str) -> ToolInput {
    ToolInput::Archive {
        name: name.into(),
        version: "1".into(),
        url: format!("https://example.com/{name}.tar.gz"),
        sha256: "3".repeat(64),
        filename: format!("{name}.tar.gz"),
        link_policy: Default::default(),
    }
}

fn raw(name: &str) -> ToolInput {
    ToolInput::Raw {
        name: name.into(),
        version: "1".into(),
        url: format!("https://example.com/{name}.txt"),
        sha256: "4".repeat(64),
        filename: format!("{name}.txt"),
    }
}

fn fixture() -> Plan {
    let config = config::parse(
        r#"
schema = 5
targets = ["linux-x86_64-gnu"]
[[products]]
id = "bird"
directory = "apps/bird"
binaries = ["bird"]
build = { kind = "cmake", version = "1.2.3", binary-targets = [{ binary = "bird", target = "bird-cli" }] }
"#,
    )
    .unwrap();
    let mut plan = plan::assemble(
        config,
        SourceIdentity {
            commit: "1".repeat(40),
            tree: "2".repeat(40),
            files: BTreeMap::new(),
            submodules: BTreeMap::new(),
        },
        vec![relship::v2::model::Resolution {
            version: "1.2.3".into(),
            manifest: "apps/bird/CMakeLists.txt".into(),
            workspace_manifest: None,
        }],
        1_700_000_000,
        None,
    )
    .unwrap();
    plan.config.products[0].inputs = vec![archive("data")];
    plan
}

fn native_fixture(os: &str) -> Plan {
    let mut plan = fixture();
    let (sdk_root, compiler, backend) = if os == "windows" {
        (
            r"C:\Reviewed SDK\Libraries",
            r"C:\Reviewed Tools\CL.EXE",
            r"C:\Reviewed Tools\NINJA.EXE",
        )
    } else {
        (
            "/reviewed-sdk/libraries",
            "/reviewed-tools/clang",
            "/reviewed-tools/ninja",
        )
    };
    let sdk_roots = BTreeMap::from([(sdk_root.into(), "1".repeat(64))]);
    let sdk = NativeSdkExpectation {
        sdk_id: "reviewed-fixture".into(),
        sdk_version: "1".into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&sdk_roots).unwrap(),
        roots: sdk_roots,
        environment: BTreeMap::new(),
        tool_sha256: BTreeMap::from([
            (compiler.into(), "2".repeat(64)),
            (backend.into(), "3".repeat(64)),
        ]),
    };
    let profile = &mut plan.builds[0].profile;
    profile.os = os.into();
    profile.environment = Environment::NativeSdk {
        os: os.into(),
        arch: profile.arch,
        sdk,
        tools: vec![archive("cmake"), raw("policy")],
    };
    plan
}

fn native_paths(plan: &Plan, output: &str) -> (String, String, BTreeMap<String, String>) {
    let unit = format!("{output}/invocations/{NONCE}/build-0");
    let inputs = BTreeMap::from([
        (
            "cmake".into(),
            format!("{output}/inputs/{}/cmake/tree/cmake-1", plan.builds[0].id),
        ),
        (
            "data".into(),
            format!("{output}/inputs/{}/data/tree", plan.builds[0].id),
        ),
        (
            "policy".into(),
            format!("{output}/inputs/{}/policy/tree", plan.builds[0].id),
        ),
    ]);
    (
        format!("{unit}/source/apps/bird"),
        format!("{unit}/owned/work/build"),
        inputs,
    )
}

fn linux_inputs(plan: &Plan) -> BTreeMap<String, String> {
    let Environment::LinuxContainer { tools, .. } = &plan.builds[0].profile.environment else {
        panic!("expected Linux fixture")
    };
    tools
        .iter()
        .chain(&plan.config.products[0].inputs)
        .filter_map(|input| match input {
            ToolInput::Archive { name, .. } | ToolInput::Raw { name, .. } => {
                Some((name.clone(), format!("/inputs/{name}")))
            }
            ToolInput::ImageContained { .. } => None,
        })
        .collect()
}

#[test]
fn boundary_record_round_trips_its_input_map_and_selection() {
    let boundary = CmakeBoundary {
        inputs: BTreeMap::from([("data".into(), "/inputs/data".into())]),
        selection: InputSelection {
            paths: BTreeSet::from(["/inputs/data/include/api.h".into()]),
        },
    };
    let encoded = serde_json::to_vec(&boundary).unwrap();
    assert_eq!(
        serde_json::from_slice::<CmakeBoundary>(&encoded).unwrap(),
        boundary
    );
    let mut extra = serde_json::to_value(&boundary).unwrap();
    extra["extra-roots"] = serde_json::json!(["/usr/local"]);
    assert!(serde_json::from_value::<CmakeBoundary>(extra).is_err());
}

#[test]
fn linux_roots_come_from_the_image_mount_layout_and_planned_inputs() {
    let plan = fixture();
    let inputs = linux_inputs(&plan);
    let allowed = roots(
        &plan,
        0,
        Path::new("/source/apps/bird"),
        Path::new("/work/build"),
        &inputs,
    )
    .unwrap();
    for path in ["/source", "/work", "/usr", "/opt", "/lib", "/lib64"] {
        assert!(allowed.contains(&PathBuf::from(path)), "missing {path}");
    }
    for path in inputs.values() {
        assert!(allowed.contains(&PathBuf::from(path)));
    }
    assert_eq!(allowed.len(), 6 + inputs.len());
    assert!(!allowed.contains(&PathBuf::from("/")));
    assert!(!allowed.contains(&PathBuf::from("/source/apps/bird")));
}

#[test]
fn linux_rejects_foreign_mounts_and_mismatched_dependency_names() {
    let plan = fixture();
    let inputs = linux_inputs(&plan);
    for (source, build) in [
        ("/source", "/work/build"),
        ("/source/apps/bird", "/tmp/build"),
        ("/source/apps/bird/../bird", "/work/build"),
        ("//source/apps/bird", "/work/build"),
    ] {
        assert!(roots(&plan, 0, Path::new(source), Path::new(build), &inputs).is_err());
    }
    let mut changed = inputs.clone();
    changed.insert("extra-sdk".into(), "/usr/local".into());
    assert!(
        roots(
            &plan,
            0,
            Path::new("/source/apps/bird"),
            Path::new("/work/build"),
            &changed
        )
        .is_err()
    );
    changed = inputs.clone();
    changed.remove("data");
    assert!(
        roots(
            &plan,
            0,
            Path::new("/source/apps/bird"),
            Path::new("/work/build"),
            &changed
        )
        .is_err()
    );
    changed = inputs;
    changed.insert("data".into(), "/inputs/data/extra".into());
    assert!(
        roots(
            &plan,
            0,
            Path::new("/source/apps/bird"),
            Path::new("/work/build"),
            &changed
        )
        .is_err()
    );
}

#[test]
fn native_roots_include_the_checkout_work_and_exact_sdk_authority() {
    let plan = native_fixture("macos");
    let (source, build, inputs) = native_paths(&plan, "/private/tmp/rehearsal");
    let allowed = roots(&plan, 0, Path::new(&source), Path::new(&build), &inputs).unwrap();
    let unit = format!("/private/tmp/rehearsal/invocations/{NONCE}/build-0");
    let expected = [
        format!("{unit}/source"),
        format!("{unit}/owned/work"),
        "/reviewed-sdk/libraries".into(),
        "/reviewed-tools/clang".into(),
        "/reviewed-tools/ninja".into(),
    ]
    .into_iter()
    .chain(inputs.values().cloned())
    .map(PathBuf::from)
    .collect::<BTreeSet<_>>();
    assert_eq!(allowed.into_iter().collect::<BTreeSet<_>>(), expected);
    assert!(!expected.contains(&PathBuf::from("/reviewed-tools")));
    assert!(!expected.contains(&PathBuf::from("/private/tmp/rehearsal")));
}

#[test]
fn changing_reviewed_sdk_roots_changes_the_derived_boundary_without_recorded_roots() {
    let mut plan = native_fixture("macos");
    let (source, build, inputs) = native_paths(&plan, "/private/tmp/rehearsal");
    let Environment::NativeSdk { sdk, .. } = &mut plan.builds[0].profile.environment else {
        panic!("expected native fixture")
    };
    sdk.roots = BTreeMap::from([("/different-reviewed/sdk".into(), "5".repeat(64))]);
    sdk.sdk_content_sha256 = NativeSdkExpectation::roots_digest(&sdk.roots).unwrap();
    sdk.tool_sha256
        .insert("/different-reviewed/bin/cc".into(), "6".repeat(64));
    let allowed = roots(&plan, 0, Path::new(&source), Path::new(&build), &inputs).unwrap();
    assert!(allowed.contains(&PathBuf::from("/different-reviewed/sdk")));
    assert!(allowed.contains(&PathBuf::from("/different-reviewed/bin/cc")));
    assert!(!allowed.contains(&PathBuf::from("/reviewed-sdk/libraries")));
    assert!(!allowed.contains(&PathBuf::from("/different-reviewed/bin")));
}

#[test]
fn native_rejects_input_paths_outside_the_acquisition_namespace() {
    let plan = native_fixture("macos");
    let output = "/private/tmp/rehearsal";
    let (source, build, inputs) = native_paths(&plan, output);
    let id = &plan.builds[0].id;
    for path in [
        "/usr/local".into(),
        format!("{output}/inputs/{id}/data/tree/.."),
        format!("{output}/inputs/{id}/data/tree/../tree"),
        format!("{output}/inputs/{id}/data/tree/./sdk"),
        format!("{output}/inputs/{id}/data/tree//sdk"),
        format!("{output}/inputs/{id}/data/tree/sdk/nested"),
        format!("{output}/inputs/{id}/data/tree-other"),
        format!("{output}/inputs/foreign-build/data/tree"),
        format!("{output}/inputs/{id}/cmake/tree"),
        format!("{output}/other/{id}/data/tree"),
        format!("/foreign-output/inputs/{id}/data/tree"),
        "relative/inputs/data/tree".into(),
        format!("//host/{output}/inputs/{id}/data/tree"),
    ] {
        let mut changed = inputs.clone();
        changed.insert("data".into(), path.clone());
        assert!(
            roots(&plan, 0, Path::new(&source), Path::new(&build), &changed).is_err(),
            "unexpectedly accepted {path}"
        );
    }
    let mut changed = inputs;
    changed.insert(
        "policy".into(),
        format!("{output}/inputs/{id}/policy/tree/unexpected-root"),
    );
    assert!(roots(&plan, 0, Path::new(&source), Path::new(&build), &changed).is_err());
}

#[test]
fn native_rejects_missing_or_extra_input_names_even_for_a_reviewed_sdk_path() {
    let plan = native_fixture("macos");
    let (source, build, inputs) = native_paths(&plan, "/private/tmp/rehearsal");
    let mut changed = inputs.clone();
    changed.remove("data");
    assert!(roots(&plan, 0, Path::new(&source), Path::new(&build), &changed).is_err());
    changed = inputs;
    changed.insert("extra-sdk".into(), "/reviewed-sdk/libraries".into());
    assert!(roots(&plan, 0, Path::new(&source), Path::new(&build), &changed).is_err());
}

#[test]
fn native_binds_the_source_and_dependency_namespace_to_its_own_build_unit() {
    let plan = native_fixture("macos");
    let (source, build, inputs) = native_paths(&plan, "/private/tmp/rehearsal");
    for changed in [
        build.replace("build-0/owned", "build-1/owned"),
        build.replace(NONCE, "0123456789abcdef0123456789abcdeF"),
        build.replace(NONCE, "short"),
        build.replace(NONCE, "g123456789abcdef0123456789abcdef"),
        build.replace("/owned/work/build", "/work/build"),
        build.replace("/owned/work/build", "/owned/work/../work/build"),
        format!("{build}/"),
    ] {
        assert!(
            roots(&plan, 0, Path::new(&source), Path::new(&changed), &inputs).is_err(),
            "unexpectedly accepted {changed}"
        );
    }
    for changed in [
        source.replace("build-0/source", "build-1/source"),
        source.replace(NONCE, "f123456789abcdef0123456789abcdef"),
        source.replace("/apps/bird", ""),
        source.replace("/source/", "/other-source/"),
        source.replace("/apps/bird", "/apps/bird/../bird"),
    ] {
        assert!(
            roots(&plan, 0, Path::new(&changed), Path::new(&build), &inputs).is_err(),
            "unexpectedly accepted {changed}"
        );
    }
}

#[test]
fn windows_paths_are_verified_offline_with_drive_separator_and_case_rules() {
    let plan = native_fixture("windows");
    let (source, build, inputs) = native_paths(&plan, "C:/Output Area");
    let source = source.to_uppercase().replace('/', "\\");
    let build = build.replace('/', "\\");
    let inputs = inputs
        .into_iter()
        .map(|(name, path)| (name, path.to_lowercase().replace('/', "\\")))
        .collect();
    let allowed = roots(&plan, 0, Path::new(&source), Path::new(&build), &inputs).unwrap();
    assert!(allowed.contains(&PathBuf::from(r"C:\Reviewed SDK\Libraries")));
    assert!(allowed.contains(&PathBuf::from(r"C:\Reviewed Tools\CL.EXE")));
    assert!(!allowed.contains(&PathBuf::from(r"C:\Reviewed Tools")));

    for prefix in [
        r"\\?\C:\Output Area",
        r"\\server\share",
        "C:relative",
        "/unix-root",
    ] {
        let (_, changed, _) = native_paths(&plan, prefix);
        assert!(roots(&plan, 0, Path::new(&source), Path::new(&changed), &inputs).is_err());
    }
    for path in [
        "D:/Output Area/inputs/foreign/data/tree".into(),
        inputs["data"].replace("\\data\\tree", "\\data\\tree\\..\\tree"),
        inputs["data"].replace("\\data\\tree", "\\data\\tree "),
        inputs["data"].replace("\\data\\tree", "\\data\\tree."),
    ] {
        let mut changed = inputs.clone();
        changed.insert("data".into(), path);
        assert!(roots(&plan, 0, Path::new(&source), Path::new(&build), &changed).is_err());
    }
}

#[test]
fn root_products_use_the_full_checkout_and_invalid_build_indices_fail_closed() {
    let mut plan = native_fixture("macos");
    plan.config.products[0].directory = ".".into();
    let (source, build, inputs) = native_paths(&plan, "/private/tmp/rehearsal");
    let source = source.trim_end_matches("/apps/bird");
    assert!(roots(&plan, 0, Path::new(source), Path::new(&build), &inputs).is_ok());
    assert!(roots(&plan, 1, Path::new(source), Path::new(&build), &inputs).is_err());
    plan.builds[0].product = usize::MAX;
    assert!(roots(&plan, 0, Path::new(source), Path::new(&build), &inputs).is_err());
}
