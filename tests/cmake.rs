use relship::{cmake, source};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    source: PathBuf,
    build: PathBuf,
    reply: PathBuf,
    payload: PathBuf,
    spec: cmake::Spec,
}

fn write_json(path: impl AsRef<Path>, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let source = root.join("source");
        let build = root.join("build");
        let reply = build.join(".cmake/api/v1/reply");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&reply).unwrap();
        fs::create_dir_all(build.join("Release")).unwrap();
        fs::write(
            source.join("CMakeLists.txt"),
            "project(sample VERSION 1.2.3 LANGUAGES C)\n",
        )
        .unwrap();
        fs::write(build.join("Release/actual.exe"), b"MZ-selected-executable").unwrap();
        let spec = cmake::Spec {
            version: "1.2.3".into(),
            configuration: "Release".into(),
            configure_preset: None,
            generator: None,
            binary_targets: vec![cmake::BinaryTarget {
                binary: "public-name".into(),
                target: "application".into(),
            }],
            cache_variables: BTreeMap::new(),
        };
        let mut objects = vec![];
        let mut responses = serde_json::Map::new();
        for (kind, version, file) in [
            ("codemodel", 2, "codemodel.json"),
            ("cache", 2, "cache.json"),
            ("toolchains", 1, "toolchains.json"),
            ("cmakeFiles", 1, "cmakeFiles.json"),
        ] {
            let reference =
                json!({"kind":kind,"version":{"major":version,"minor":0},"jsonFile":file});
            objects.push(reference.clone());
            responses.insert(format!("{kind}-v{version}"), reference);
        }
        write_json(
            reply.join("index-original.json"),
            &json!({
                "cmake":{"version":{"string":"3.31.12"},"generator":{"name":"Visual Studio 17 2022","multiConfig":true}},
                "objects":objects,"reply":{"client-relship":responses}
            }),
        );
        write_json(
            reply.join("codemodel.json"),
            &json!({
                "kind":"codemodel","version":{"major":2,"minor":7},"paths":{"source":source,"build":build},
                "configurations":[
                    {"name":"Debug","targets":[{"name":"application","id":"app-debug","jsonFile":"debug.json"}]},
                    {"name":"Release","directories":[{"jsonFile":"directory.json"}],"targets":[
                        {"name":"application","id":"app-release","jsonFile":"app.json"},
                        {"name":"support","id":"support-release","jsonFile":"support.json"},
                        {"name":"unrelated-cxx","id":"unrelated-cxx","jsonFile":"cxx.json"}
                    ]}
                ]
            }),
        );
        write_json(reply.join("directory.json"), &json!({"installers":[]}));
        write_json(
            reply.join("debug.json"),
            &json!({"name":"application","id":"app-debug","type":"EXECUTABLE","nameOnDisk":"actual.exe","artifacts":[{"path":"Debug/actual.exe"}],"compileGroups":[{"language":"C"}]}),
        );
        write_json(
            reply.join("app.json"),
            &json!({
                "name":"application","id":"app-release","type":"EXECUTABLE","nameOnDisk":"actual.exe",
                "artifacts":[{"path":"Release/actual.pdb"},{"path":"Release/actual.lib"},{"path":"Release/actual.exe"}],
                "compileGroups":[{"language":"C"}],"link":{"language":"C"},"dependencies":[{"id":"support-release"}]
            }),
        );
        write_json(
            reply.join("support.json"),
            &json!({"name":"support","id":"support-release","type":"STATIC_LIBRARY","compileGroups":[{"language":"ASM"}]}),
        );
        write_json(
            reply.join("cxx.json"),
            &json!({"name":"unrelated-cxx","id":"unrelated-cxx","type":"STATIC_LIBRARY","compileGroups":[{"language":"CXX"}]}),
        );
        write_json(
            reply.join("cache.json"),
            &json!({"kind":"cache","version":{"major":2,"minor":0},"entries":[
                {"name":"CMAKE_BUILD_TYPE","value":"Release","type":"STRING"},
                {"name":"CMAKE_CONFIGURATION_TYPES","value":"Debug;Release","type":"STRING"},
                {"name":"CMAKE_PROJECT_NAME","value":"sample","type":"STATIC"},
                {"name":"sample_VERSION","value":"1.2.3","type":"STRING"},
                {"name":"CMAKE_C_COMPILER","value":"/toolchain/cc","type":"FILEPATH"}
            ]}),
        );
        write_json(
            reply.join("toolchains.json"),
            &json!({"kind":"toolchains","version":{"major":1,"minor":0},"toolchains":[
                {"language":"C","compiler":{"path":"/toolchain/cc","id":"MSVC","version":"19.42"}},
                {"language":"CXX","compiler":{"path":"/toolchain/cxx","id":"MSVC","version":"19.42"}}
            ]}),
        );
        write_json(
            reply.join("cmakeFiles.json"),
            &json!({"kind":"cmakeFiles","version":{"major":1,"minor":0},"paths":{"source":source,"build":build},"inputs":[{"path":"CMakeLists.txt"}]}),
        );
        Self {
            _temp: temp,
            source,
            build,
            reply,
            payload: root.join("payload"),
            spec,
        }
    }

    fn change(&self, name: &str, mutate: impl FnOnce(&mut Value)) {
        let path = self.reply.join(name);
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        mutate(&mut value);
        write_json(path, &value);
    }

    fn observe(&self) -> anyhow::Result<cmake::Witness> {
        cmake::observe(&self.source, &self.build, &self.spec)
    }
}

#[test]
fn selects_exact_configuration_target_and_primary_artifact() {
    let fixture = Fixture::new();
    let witness = fixture.observe().unwrap();
    assert_eq!(witness.artifacts[0].path, "Release/actual.exe");
    assert_eq!(witness.artifacts[0].target_id, "app-release");
    assert!(witness.multi_config);
    assert!(witness.reply_files.contains_key("debug.json"));
    assert!(witness.reply_files.contains_key("directory.json"));
    assert!(witness.reply_files.contains_key("cxx.json"));
    assert_eq!(witness.toolchains[0].compiler["id"], "MSVC");
    let staged = cmake::stage(&fixture.build, &fixture.payload, &witness).unwrap();
    assert_eq!(staged[0].path, "public-name.exe");
    assert_eq!(
        fs::read(fixture.payload.join("public-name.exe")).unwrap(),
        b"MZ-selected-executable"
    );
    assert!(!fixture.payload.join("actual.pdb").exists());
    let explicit = fixture.payload.with_file_name("explicit-payload");
    let names = BTreeMap::from([("public-name".into(), "planned-without-exe".into())]);
    let staged = cmake::stage_named(&fixture.build, &explicit, &witness, &names).unwrap();
    assert_eq!(staged[0].path, "planned-without-exe");
}

#[test]
fn rejects_duplicate_json_keys_in_original_reply() {
    let fixture = Fixture::new();
    fs::write(
        fixture.reply.join("app.json"),
        br#"{"name":"application","name":"different"}"#,
    )
    .unwrap();
    assert!(format!("{:#}", fixture.observe().unwrap_err()).contains("duplicate"));
}

#[test]
fn rejects_cpp_in_transitive_selected_product_closure() {
    let fixture = Fixture::new();
    fixture.change("support.json", |value| {
        value["compileGroups"][0]["language"] = json!("CXX")
    });
    assert!(fixture.observe().unwrap_err().to_string().contains("CXX"));
}

#[test]
fn rejects_missing_or_ambiguous_configuration_and_target() {
    let mut fixture = Fixture::new();
    fixture.spec.configuration = "MinSizeRel".into();
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("configuration")
    );
    fixture.spec.configuration = "Release".into();
    fixture.change("codemodel.json", |value| {
        let duplicate = value["configurations"][1]["targets"][0].clone();
        value["configurations"][1]["targets"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
    });
    assert!(fixture.observe().is_err());
}

#[test]
fn rejects_import_library_only_or_ambiguous_primary_executable() {
    let fixture = Fixture::new();
    fixture.change("app.json", |value| {
        value["artifacts"] = json!([{"path":"Release/actual.lib"}])
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("artifact")
    );
    fixture.change("app.json", |value| {
        value["artifacts"] = json!([{"path":"Release/actual.exe"},{"path":"Release/actual.exe"}])
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
}

#[test]
fn rejects_reply_and_artifact_escapes() {
    let fixture = Fixture::new();
    fixture.change("app.json", |value| {
        value["artifacts"][2]["path"] = json!("../escaped.exe")
    });
    assert!(fixture.observe().is_err());
    fixture.change("app.json", |value| {
        value["artifacts"][2]["path"] = json!("Release/actual.exe");
        value["unrecognizedForwardCompatibleObject"] = json!({"jsonFile":"../outside.json"});
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("unsafe")
    );
}

#[test]
fn rejects_external_configure_scripts_and_modules_outside_pinned_cmake_root() {
    let fixture = Fixture::new();
    fixture.change("index-original.json", |value| {
        value["cmake"]["paths"] = json!({"root":"/pinned/cmake"})
    });
    fixture.change("cmakeFiles.json", |value| {
        value["inputs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path":"/tmp/injected.cmake","isExternal":true}))
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("not source-bound")
    );
    fixture.change("cmakeFiles.json", |value| {
        value["inputs"][1] = json!({"path":"/tmp/injected.cmake","isCMake":true,"isExternal":true})
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("pinned CMake resource root")
    );
    fixture.change("cmakeFiles.json",|value|value["inputs"][1]=json!({"path":"/pinned/cmake-other/Modules/Injected.cmake","isCMake":true,"isExternal":true}));
    assert!(fixture.observe().is_err());
    fixture.change("cmakeFiles.json",|value|value["inputs"][1]=json!({"path":"/pinned/cmake/Modules/Standard.cmake","isCMake":true,"isExternal":true}));
    fixture.observe().unwrap();
}

#[test]
fn offline_reply_verification_rejects_external_input_even_with_matching_hashes() {
    let fixture = Fixture::new();
    let mut witness = fixture.observe().unwrap();
    let evidence = fixture
        .source
        .parent()
        .unwrap()
        .join("external-input-evidence");
    cmake::preserve_reply(&fixture.build, &evidence, &witness).unwrap();
    let path = evidence.join("cmakeFiles.json");
    let mut files: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    files["inputs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"/tmp/injected.cmake","isExternal":false}));
    write_json(&path, &files);
    witness.reply_files.insert(
        "cmakeFiles.json".into(),
        source::file_digest(&path).unwrap(),
    );
    assert!(
        cmake::verify_preserved_reply(&evidence, &witness)
            .unwrap_err()
            .to_string()
            .contains("not source-bound")
    );
}

#[test]
fn binds_original_reply_closure_and_executable_bytes_during_staging() {
    let fixture = Fixture::new();
    let witness = fixture.observe().unwrap();
    fixture.change("directory.json", |value| value["changed"] = json!(true));
    assert!(cmake::stage(&fixture.build, &fixture.payload, &witness).is_err());
    assert!(!fixture.payload.exists());

    let fixture = Fixture::new();
    let witness = fixture.observe().unwrap();
    fs::write(
        fixture.build.join("Release/actual.exe"),
        b"different executable",
    )
    .unwrap();
    assert!(cmake::stage(&fixture.build, &fixture.payload, &witness).is_err());
}

#[test]
fn preserved_reply_verifies_offline_after_original_trees_are_removed() {
    let fixture = Fixture::new();
    let witness = fixture.observe().unwrap();
    let evidence = fixture.source.parent().unwrap().join("evidence");
    cmake::preserve_reply(&fixture.build, &evidence, &witness).unwrap();
    fs::remove_dir_all(&fixture.source).unwrap();
    fs::remove_dir_all(&fixture.build).unwrap();
    assert_eq!(cmake::load_preserved_reply(&evidence).unwrap(), witness);
    let mut changed = witness.clone();
    changed.artifacts[0].target_id = "app-debug".into();
    assert!(cmake::verify_preserved_reply(&evidence, &changed).is_err());
    let path = evidence.join("support.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["changed"] = json!(true);
    write_json(path, &value);
    assert!(cmake::verify_preserved_reply(&evidence, &witness).is_err());
}

#[test]
fn container_paths_map_to_host_artifacts_without_rewriting_original_replies() {
    let fixture = Fixture::new();
    for name in ["codemodel.json", "cmakeFiles.json"] {
        fixture.change(name, |value| {
            value["paths"] = json!({"source":"/source/sub","build":"/work/build"})
        });
    }
    fixture.change("app.json", |value| {
        value["artifacts"][2]["path"] = json!("/work/build/Release/actual.exe")
    });
    let original = fs::read(fixture.reply.join("app.json")).unwrap();
    assert!(fixture.observe().is_err());
    let witness = cmake::observe_mapped(
        &fixture.source,
        &fixture.build,
        &fixture.spec,
        Path::new("/source/sub"),
        Path::new("/work/build"),
    )
    .unwrap();
    assert_eq!(witness.artifacts[0].path, "Release/actual.exe");
    assert_eq!(witness.reported_build, Path::new("/work/build"));
    let evidence = fixture.source.parent().unwrap().join("mapped-evidence");
    cmake::preserve_reply(&fixture.build, &evidence, &witness).unwrap();
    assert_eq!(fs::read(evidence.join("app.json")).unwrap(), original);
    cmake::stage(&fixture.build, &fixture.payload, &witness).unwrap();
    fs::remove_dir_all(&fixture.source).unwrap();
    fs::remove_dir_all(&fixture.build).unwrap();
    cmake::verify_preserved_reply(&evidence, &witness).unwrap();
}

#[test]
fn validates_observed_project_version_and_executable_type() {
    let fixture = Fixture::new();
    fixture.change("cache.json", |value| {
        value["entries"][3]["value"] = json!("1.2.4")
    });
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("source version")
    );
    let fixture = Fixture::new();
    fixture.change("app.json", |value| value["type"] = json!("STATIC_LIBRARY"));
    assert!(
        fixture
            .observe()
            .unwrap_err()
            .to_string()
            .contains("EXECUTABLE")
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlink_queries_replies_artifacts_and_payload_destinations() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    fs::rename(
        fixture.reply.join("app.json"),
        fixture.reply.join("real-app.json"),
    )
    .unwrap();
    symlink("real-app.json", fixture.reply.join("app.json")).unwrap();
    assert!(fixture.observe().is_err());

    let fixture = Fixture::new();
    fs::rename(
        fixture.build.join("Release/actual.exe"),
        fixture.build.join("Release/real.exe"),
    )
    .unwrap();
    symlink("real.exe", fixture.build.join("Release/actual.exe")).unwrap();
    assert!(fixture.observe().is_err());

    let fixture = Fixture::new();
    let witness = fixture.observe().unwrap();
    fs::create_dir_all(&fixture.payload).unwrap();
    symlink(
        fixture.build.join("Release/actual.exe"),
        fixture.payload.join("public-name.exe"),
    )
    .unwrap();
    assert!(cmake::stage(&fixture.build, &fixture.payload, &witness).is_err());
    assert_eq!(
        fs::read(fixture.build.join("Release/actual.exe")).unwrap(),
        b"MZ-selected-executable"
    );

    let temp = tempfile::tempdir().unwrap();
    let build = temp.path().join("query-build");
    fs::create_dir_all(build.join(".cmake/api/v1/query")).unwrap();
    symlink(
        temp.path(),
        build.join(".cmake/api/v1/query/client-relship"),
    )
    .unwrap();
    assert!(cmake::write_query(&build).is_err());
}

#[test]
fn preset_inputs_are_tracked_and_options_survive_owned_build_override() {
    let mut fixture = Fixture::new();
    fixture.spec.configure_preset = Some("release".into());
    fs::create_dir_all(fixture.source.join("cmake")).unwrap();
    write_json(
        fixture.source.join("CMakePresets.json"),
        &json!({"version":4,"include":["cmake/base.json"],"configurePresets":[{
            "name":"release","inherits":"base","binaryDir":"${sourceDir}/unowned-build","cacheVariables":{"BUILD_SHARED_LIBS":false}
        }]}),
    );
    write_json(
        fixture.source.join("cmake/base.json"),
        &json!({"version":4,"configurePresets":[{"name":"base","hidden":true,"generator":"Ninja","cacheVariables":{"ENABLE_TOOL":"ON"}}]}),
    );
    let mut tracked = BTreeMap::new();
    for name in ["CMakeLists.txt", "CMakePresets.json", "cmake/base.json"] {
        tracked.insert(
            name.into(),
            source::file_digest(&fixture.source.join(name)).unwrap(),
        );
    }
    let inputs = cmake::source_inputs(&fixture.source, ".", &fixture.spec, &tracked).unwrap();
    assert_eq!(inputs.len(), 3);
    let argv = cmake::configure_argv(&fixture.source, &fixture.build, &fixture.spec, &[]).unwrap();
    assert!(
        argv.windows(2)
            .any(|values| values == ["--preset", "release"])
    );
    assert!(
        argv.windows(2)
            .any(|values| values[0] == "-B" && values[1] == fixture.build.to_string_lossy())
    );
    assert!(!fixture.source.join("unowned-build").exists());
    let mapped = cmake::configure_argv_mapped(
        &fixture.source,
        &fixture.build,
        &fixture.spec,
        &[],
        Path::new("/source/sub"),
        Path::new("/work/build"),
    )
    .unwrap();
    assert!(
        mapped
            .windows(2)
            .any(|values| values == ["-S", "/source/sub"])
    );
    assert!(
        mapped
            .windows(2)
            .any(|values| values == ["-B", "/work/build"])
    );
    tracked.remove("cmake/base.json");
    assert!(cmake::source_inputs(&fixture.source, ".", &fixture.spec, &tracked).is_err());
}

#[test]
fn effective_generator_resolves_included_preset_inheritance_and_parent_precedence() {
    let mut fixture = Fixture::new();
    fixture.spec.configure_preset = Some("release".into());
    fs::create_dir_all(fixture.source.join("cmake")).unwrap();
    write_json(
        fixture.source.join("CMakePresets.json"),
        &json!({"version":4,"include":["cmake/base.json"],"configurePresets":[{
            "name":"release","inherits":["base","fallback"]
        }]}),
    );
    for generator in ["Ninja", "Unix Makefiles"] {
        write_json(
            fixture.source.join("cmake/base.json"),
            &json!({"version":4,"configurePresets":[
                {"name":"base","hidden":true,"generator":generator},
                {"name":"fallback","hidden":true,"generator":"NMake Makefiles"}
            ]}),
        );
        assert_eq!(
            cmake::effective_generator(&fixture.source, &fixture.spec).unwrap(),
            Some(generator.into())
        );
        fixture.spec.generator = Some(generator.into());
        assert_eq!(
            cmake::effective_generator(&fixture.source, &fixture.spec).unwrap(),
            Some(generator.into())
        );
        fixture.spec.generator = None;
    }
}

#[test]
fn effective_generator_preserves_default_and_matches_configure_conflicts() {
    let mut fixture = Fixture::new();
    assert_eq!(
        cmake::effective_generator(&fixture.source, &fixture.spec).unwrap(),
        None
    );
    fixture.spec.generator = Some("Ninja".into());
    assert_eq!(
        cmake::effective_generator(&fixture.source, &fixture.spec).unwrap(),
        Some("Ninja".into())
    );
    fixture.spec.configure_preset = Some("release".into());
    write_json(
        fixture.source.join("CMakePresets.json"),
        &json!({"version":4,"configurePresets":[{
            "name":"release","generator":"Unix Makefiles"
        }]}),
    );
    let planning_error = cmake::effective_generator(&fixture.source, &fixture.spec)
        .unwrap_err()
        .to_string();
    let configure_error =
        cmake::configure_argv(&fixture.source, &fixture.build, &fixture.spec, &[])
            .unwrap_err()
            .to_string();
    assert!(planning_error.contains("generator conflicts"));
    assert_eq!(planning_error, configure_error);
}

#[test]
fn rejects_external_or_user_presets_and_profile_conflicts() {
    let mut fixture = Fixture::new();
    fixture.spec.configure_preset = Some("release".into());
    write_json(
        fixture.source.join("CMakePresets.json"),
        &json!({"version":4,"include":["../external.json"],"configurePresets":[]}),
    );
    assert!(cmake::configure_argv(&fixture.source, &fixture.build, &fixture.spec, &[]).is_err());
    assert!(cmake::effective_generator(&fixture.source, &fixture.spec).is_err());
    write_json(
        fixture.source.join("CMakePresets.json"),
        &json!({"version":4,"configurePresets":[{"name":"release","cacheVariables":{"CMAKE_SYSROOT":"/different-sdk"}}]}),
    );
    assert!(
        cmake::configure_argv(
            &fixture.source,
            &fixture.build,
            &fixture.spec,
            &["-DCMAKE_SYSROOT=/profile-sdk".into()]
        )
        .unwrap_err()
        .to_string()
        .contains("conflicts")
    );
    fs::write(fixture.source.join("CMakeUserPresets.json"), "{}").unwrap();
    assert!(
        cmake::effective_generator(&fixture.source, &fixture.spec)
            .unwrap_err()
            .to_string()
            .contains("CMakeUserPresets")
    );
    assert!(
        cmake::configure_argv(&fixture.source, &fixture.build, &fixture.spec, &[])
            .unwrap_err()
            .to_string()
            .contains("CMakeUserPresets")
    );
}

#[test]
fn validates_binary_mapping_and_configuration_contract() {
    let mut fixture = Fixture::new();
    assert!(cmake::validate(&fixture.spec, &["different".into()]).is_err());
    fixture
        .spec
        .cache_variables
        .insert("CMAKE_BUILD_TYPE".into(), "Debug".into());
    assert!(cmake::validate(&fixture.spec, &["public-name".into()]).is_err());
    let argv = cmake::build_argv(&fixture.build, &fixture.spec);
    assert!(
        argv.windows(2)
            .any(|values| values == ["--config", "Release"])
    );
    assert_eq!(argv.last().unwrap(), "application");
    fixture.spec.cache_variables.clear();
    fixture.spec.binary_targets[0].target = "install".into();
    assert!(
        cmake::validate(&fixture.spec, &["public-name".into()])
            .unwrap_err()
            .to_string()
            .contains("reserved")
    );
}

#[test]
fn local_cmake_build_produces_witnessed_payload_without_install() {
    let requested = std::env::var_os("RELSHIP_TEST_CMAKE").map(PathBuf::from);
    let cmake = requested.unwrap_or_else(|| PathBuf::from("cmake"));
    if Command::new(&cmake).arg("--version").output().is_err() {
        eprintln!(
            "skipping local CMake integration: cmake is not installed (set RELSHIP_TEST_CMAKE)"
        );
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let build = root.join("build");
    let payload = root.join("payload");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("CMakeLists.txt"), "cmake_minimum_required(VERSION 3.20)\nproject(sample VERSION 1.2.3 LANGUAGES C)\nadd_library(helper STATIC helper.c)\nadd_executable(application main.c)\ntarget_link_libraries(application PRIVATE helper)\nset_target_properties(application PROPERTIES OUTPUT_NAME actual-name)\ninstall(CODE \"message(FATAL_ERROR \\\"install must never run\\\")\")\n").unwrap();
    fs::write(source.join("main.c"), "#include <stdio.h>\nint helper(void);\nint main(void){printf(\"sample 1.2.3 %d\\n\",helper());return 0;}\n").unwrap();
    fs::write(source.join("helper.c"), "int helper(void){return 42;}\n").unwrap();
    let spec = cmake::Spec {
        version: "1.2.3".into(),
        configuration: "Release".into(),
        configure_preset: None,
        generator: None,
        binary_targets: vec![cmake::BinaryTarget {
            binary: "published-name".into(),
            target: "application".into(),
        }],
        cache_variables: BTreeMap::new(),
    };
    cmake::write_query(&build).unwrap();
    let configure = cmake::configure_argv(&source, &build, &spec, &[]).unwrap();
    let output = Command::new(&cmake)
        .args(&configure[1..])
        .current_dir(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "configure failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let argv = cmake::build_argv(&build, &spec);
    let output = Command::new(&cmake).args(&argv[1..]).output().unwrap();
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let witness = cmake::observe(&source, &build, &spec).unwrap();
    assert_eq!(witness.artifacts.len(), 1);
    assert!(witness.artifacts[0].path.contains("actual-name"));
    let outputs = cmake::stage(&build, &payload, &witness).unwrap();
    let output = Command::new(payload.join(&outputs[0].path))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "sample 1.2.3 42\n"
    );
}

fn cli_project() -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .arg(temp.path())
            .status()
            .unwrap()
            .success()
    );
    temp
}

fn cli(project: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_relship-lab"))
        .arg("--project")
        .arg(project)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_initialization_is_static_explicit_and_does_not_overwrite() {
    let temp = cli_project();
    // This project deliberately cannot configure; initialization must only read source inputs.
    fs::write(
        temp.path().join("CMakeLists.txt"),
        "message(FATAL_ERROR \"configuration must not run during init\")\n",
    )
    .unwrap();
    assert!(
        Command::new("git")
            .current_dir(temp.path())
            .args(["add", "CMakeLists.txt"])
            .status()
            .unwrap()
            .success()
    );
    let output = cli(
        temp.path(),
        &[
            "init",
            "--builder",
            "cmake",
            "--app-version",
            "1.2.3",
            "--cmake-target",
            "public-name=application",
        ],
    );
    assert!(
        output.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original = fs::read(temp.path().join("release.toml")).unwrap();
    let config: relship::qualified::model::Config =
        toml::from_str(std::str::from_utf8(&original).unwrap()).unwrap();
    assert_eq!(config.schema, 5);
    assert_eq!(config.compatibility.linux.policy, "broad");
    assert_eq!(config.products[0].binaries, ["public-name"]);
    let relship::qualified::model::Builder::Cmake(spec) = &config.products[0].build else {
        panic!("expected CMake adapter")
    };
    assert_eq!(spec.binary_targets[0].target, "application");
    assert!(
        !cli(
            temp.path(),
            &[
                "init",
                "--builder",
                "cmake",
                "--app-version",
                "9.9.9",
                "--cmake-target",
                "other=other"
            ]
        )
        .status
        .success()
    );
    assert_eq!(
        fs::read(temp.path().join("release.toml")).unwrap(),
        original
    );
    let doctor = cli(temp.path(), &["doctor"]);
    assert!(
        !doctor.status.success(),
        "uncommitted, unconfigured initialization must not be reported ready"
    );
    let report: Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(report["schema"], 5);
    assert_eq!(report["publication_ready"], false);
    assert_eq!(report["ready_to_plan"], false);
    assert_eq!(report["runtime_verified"], false);
}

#[test]
fn cli_initialization_requires_source_version_and_declared_targets() {
    let temp = cli_project();
    fs::write(
        temp.path().join("CMakeLists.txt"),
        "project(sample LANGUAGES C)\n",
    )
    .unwrap();
    assert!(
        Command::new("git")
            .current_dir(temp.path())
            .args(["add", "CMakeLists.txt"])
            .status()
            .unwrap()
            .success()
    );
    let output = cli(
        temp.path(),
        &[
            "init",
            "--builder",
            "cmake",
            "--cmake-target",
            "sample=sample",
        ],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--app-version"));
    let output = cli(
        temp.path(),
        &["init", "--builder", "cmake", "--app-version", "1.2.3"],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--cmake-target"));
    assert!(!temp.path().join("release.toml").exists());
}

#[test]
fn explicit_schema_five_migration_preserves_contract_and_exact_backup() {
    let temp = cli_project();
    let original = "# preserve this project comment\nschema = 4\ntargets = [{ id = \"linux-x86_64-gnu\" }]\n\n[[products]]\nid = \"sample\"\nbinaries = [\"sample\"]\nbuild = { kind = \"rust\", package = \"sample\" }\n";
    fs::write(temp.path().join("release.toml"), original).unwrap();
    let preview = cli(temp.path(), &["migrate", "--schema", "5"]);
    assert!(
        preview.status.success(),
        "migration preview: {}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("release.toml")).unwrap(),
        original
    );
    let output = cli(temp.path(), &["migrate", "--schema", "5", "--apply"]);
    assert!(
        output.status.success(),
        "migration failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("release.toml.schema-4.backup")).unwrap(),
        original
    );
    let proposed = fs::read_to_string(temp.path().join("release.toml")).unwrap();
    assert!(proposed.contains("# preserve this project comment"));
    let config = relship::qualified::config::parse(&proposed).unwrap();
    assert_eq!(config.targets, ["linux-x86_64-gnu"]);
    assert_eq!(config.products[0].build.name(), "rust");
    assert_eq!(config.timeout_seconds, 1200);
    assert!(proposed.contains("timeout-seconds = 1200"));
}

#[test]
fn default_init_discovers_cmake_only_in_the_selected_directory() {
    for directory in [".", "app"] {
        let temp = cli_project();
        let selected = if directory == "." {
            temp.path().to_path_buf()
        } else {
            temp.path().join(directory)
        };
        fs::create_dir_all(&selected).unwrap();
        fs::write(
            selected.join("CMakeLists.txt"),
            "message(FATAL_ERROR \"initialization must remain static\")\n",
        )
        .unwrap();
        if directory != "." {
            fs::write(
                temp.path().join("Cargo.toml"),
                "root Cargo manifest must not decide the app builder\n",
            )
            .unwrap();
        }
        assert!(
            Command::new("git")
                .current_dir(temp.path())
                .args(["add", "."])
                .status()
                .unwrap()
                .success()
        );
        let output = cli(
            temp.path(),
            &[
                "init",
                "--directory",
                directory,
                "--app-version",
                "1.2.3",
                "--cmake-target",
                "sample=application",
            ],
        );
        assert!(
            output.status.success(),
            "automatic CMake init ({directory}): {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let config = relship::qualified::config::load(temp.path()).unwrap();
        assert_eq!(config.schema, 5);
        assert_eq!(config.products[0].directory, directory);
        assert_eq!(config.products[0].build.name(), "cmake");
    }
}

#[test]
fn schema_five_migration_reports_controlled_runtime_that_cannot_be_preserved() {
    let temp = cli_project();
    let original = format!(
        "schema=4\ntargets=[{{id=\"linux-armv6-gnueabihf\",runtime={{mode=\"emulated\",emulator=\"qemu-arm\",cpu=\"arm1176\",emulator-sha256=\"{}\",rootfs-sha256=\"{}\"}}}}]\n[[products]]\nid=\"sample\"\nbinaries=[\"sample\"]\nbuild={{kind=\"rust\",package=\"sample\"}}\n",
        "a".repeat(64),
        "b".repeat(64)
    );
    fs::write(temp.path().join("release.toml"), &original).unwrap();
    let output = cli(temp.path(), &["migrate", "--schema", "5", "--apply"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot preserve"));
    assert_eq!(
        fs::read_to_string(temp.path().join("release.toml")).unwrap(),
        original
    );
    assert!(!temp.path().join("release.toml.schema-4.backup").exists());
}
