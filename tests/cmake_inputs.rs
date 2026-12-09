use relship::{cmake, source};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    source: PathBuf,
    build: PathBuf,
    reply: PathBuf,
    sdk: PathBuf,
    dependency: PathBuf,
    outside: PathBuf,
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
        let sdk = root.join("sdk");
        let dependency = root.join("dependency");
        let outside = root.join("host-untracked");
        for directory in [
            source.clone(),
            reply.clone(),
            sdk.join("include"),
            sdk.join("lib"),
            sdk.join("bin"),
            dependency.join("include"),
            dependency.join("lib"),
            outside.join("include"),
            outside.join("lib"),
        ] {
            fs::create_dir_all(directory).unwrap();
        }
        fs::write(source.join("main.c"), "int main(void) { return 0; }\n").unwrap();
        fs::write(source.join("support.S"), "").unwrap();
        fs::write(sdk.join("bin/cc"), "compiler").unwrap();
        fs::write(dependency.join("lib/libz.a"), "declared dependency").unwrap();
        fs::write(outside.join("lib/libz.a"), "untracked static dependency").unwrap();
        let spec = cmake::Spec {
            version: "1.2.3".into(),
            configuration: "Release".into(),
            configure_preset: None,
            generator: None,
            binary_targets: vec![cmake::BinaryTarget {
                binary: "sample".into(),
                target: "sample".into(),
            }],
            cache_variables: BTreeMap::new(),
        };
        let mut responses = serde_json::Map::new();
        for (kind, major, file) in [
            ("codemodel", 2, "model.json"),
            ("cache", 2, "cache.json"),
            ("toolchains", 1, "toolchains.json"),
        ] {
            responses.insert(
                format!("{kind}-v{major}"),
                json!({
                    "kind":kind,"version":{"major":major},"jsonFile":file
                }),
            );
        }
        write_json(
            reply.join("index-original.json"),
            &json!({"reply":{"client-relship":responses}}),
        );
        write_json(
            reply.join("model.json"),
            &json!({
                "kind":"codemodel","version":{"major":2},"paths":{"source":source,"build":build},
                "configurations":[{"name":"Release","targets":[
                    {"id":"sample-id","name":"sample","jsonFile":"sample.json"},
                    {"id":"support-id","name":"support","jsonFile":"support.json"},
                    {"id":"other-id","name":"other","jsonFile":"other.json"}
                ]}]
            }),
        );
        write_json(
            reply.join("sample.json"),
            &json!({
                "id":"sample-id","name":"sample","type":"EXECUTABLE",
                "sources":[{"path":"main.c"},{"path":build.join("generated.c"),"isGenerated":true}],
                "compileGroups":[{"language":"C","includes":[{"path":dependency.join("include")}]}],
                "dependencies":[{"id":"support-id"}],
                "link":{"language":"C","commandFragments":[
                    {"fragment":format!("\"{}\"", dependency.join("lib/libz.a").display()),"role":"libraries"},
                    {"fragment":"-lm","role":"libraries"}
                ]}
            }),
        );
        write_json(
            reply.join("support.json"),
            &json!({
                "id":"support-id","name":"support","type":"STATIC_LIBRARY",
                "sources":[{"path":"support.S"}],"compileGroups":[{"language":"ASM"}]
            }),
        );
        write_json(
            reply.join("other.json"),
            &json!({
                "id":"other-id","name":"other","type":"STATIC_LIBRARY",
                "compileGroups":[{"language":"CXX","includes":[{"path":outside.join("include")}]}]
            }),
        );
        write_json(
            reply.join("cache.json"),
            &json!({
                "kind":"cache","version":{"major":2},"entries":[
                    {"name":"ZLIB_LIBRARY_RELEASE","type":"FILEPATH","value":dependency.join("lib/libz.a")},
                    {"name":"ZLIB_INCLUDE_DIR","type":"PATH","value":dependency.join("include")},
                    {"name":"ZLIB_LIBRARY_DEBUG","type":"FILEPATH","value":"ZLIB_LIBRARY_DEBUG-NOTFOUND"},
                    {"name":"CMAKE_INSTALL_PREFIX","type":"PATH","value":"/unread-install-destination"},
                    {"name":"CMAKE_MAKE_PROGRAM","type":"FILEPATH","value":"/unread-tool-metadata"}
                ]
            }),
        );
        let compiler = json!({"path":sdk.join("bin/cc"),"implicit":{
            "includeDirectories":[sdk.join("include")],"linkDirectories":[sdk.join("lib")],
            "linkLibraries":["c"]
        }});
        write_json(
            reply.join("toolchains.json"),
            &json!({
                "kind":"toolchains","version":{"major":1},"toolchains":[
                    {"language":"C","compiler":compiler}, {"language":"ASM","compiler":compiler},
                    {"language":"CXX","compiler":{"path":"/unselected-cxx"}}
                ]
            }),
        );
        Self {
            _temp: temp,
            source,
            build,
            reply,
            sdk,
            dependency,
            outside,
            spec,
        }
    }

    fn roots(&self) -> Vec<PathBuf> {
        vec![
            self.source.clone(),
            self.build.clone(),
            self.sdk.clone(),
            self.dependency.clone(),
        ]
    }

    fn change(&self, name: &str, mutate: impl FnOnce(&mut Value)) {
        let path = self.reply.join(name);
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        mutate(&mut value);
        write_json(path, &value);
    }

    fn validate(&self) -> anyhow::Result<cmake::InputSelection> {
        cmake::validate_configured_inputs(&self.build, &self.spec, &self.roots(), "macos", &[])
    }

    fn preserve(&self, destination: &Path) -> cmake::Witness {
        fs::create_dir_all(destination).unwrap();
        let mut reply_files = BTreeMap::new();
        for entry in fs::read_dir(&self.reply).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let bytes = fs::read(entry.path()).unwrap();
            reply_files.insert(name.clone(), source::digest(&bytes));
            fs::write(destination.join(name), bytes).unwrap();
        }
        cmake::Witness {
            spec: self.spec.clone(),
            source: self.source.clone(),
            build: self.build.clone(),
            reported_source: self.source.clone(),
            reported_build: self.build.clone(),
            index: "index-original.json".into(),
            reply_files,
            cmake_version: "fixture".into(),
            generator: "fixture".into(),
            multi_config: false,
            artifacts: vec![],
            cache: BTreeMap::new(),
            toolchains: vec![],
        }
    }
}

#[test]
fn accepts_only_selected_closure_from_declared_roots_before_build() {
    let fixture = Fixture::new();
    assert!(!fixture.build.join("generated.c").exists());
    let selected = fixture.validate().unwrap();
    assert!(
        selected
            .paths
            .contains(fixture.dependency.join("lib/libz.a").to_str().unwrap())
    );
    assert!(
        selected
            .paths
            .contains(fixture.source.join("support.S").to_str().unwrap())
    );
    assert!(
        selected
            .paths
            .contains(fixture.build.join("generated.c").to_str().unwrap())
    );
    assert!(!selected.paths.iter().any(|p| p.contains("host-untracked")));
}

#[test]
fn rejects_static_host_dependency_even_without_dynamic_imports() {
    let fixture = Fixture::new();
    fixture.change("sample.json", |value| {
        value["link"]["commandFragments"][0]["fragment"] =
            json!(fixture.outside.join("lib/libz.a"));
    });
    let error = fixture.validate().unwrap_err().to_string();
    assert!(error.contains("outside declared input roots"), "{error}");
}

#[test]
fn rejects_resolved_find_package_cache_from_hints_or_default_search() {
    let fixture = Fixture::new();
    fixture.change("cache.json", |value| {
        value["entries"][0]["value"] = json!(fixture.outside.join("lib/libz.a"));
    });
    let error = format!("{:#}", fixture.validate().unwrap_err());
    assert!(
        error.contains("ZLIB_LIBRARY_RELEASE") && error.contains("outside declared input roots"),
        "{error}"
    );
}

#[test]
fn rejects_transitive_includes_and_implicit_host_search_paths() {
    let fixture = Fixture::new();
    fixture.change("support.json", |value| {
        value["compileGroups"][0]["includes"] = json!([{"path":fixture.outside.join("include")}]);
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
    let fixture = Fixture::new();
    fixture.change("toolchains.json", |value| {
        value["toolchains"][0]["compiler"]["implicit"]["linkDirectories"] =
            json!([fixture.outside.join("lib")]);
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
}

#[test]
fn accepts_explicit_library_search_only_with_bound_directories() {
    let fixture = Fixture::new();
    fixture.change("sample.json", |value| {
        value["link"]["commandFragments"] = json!([{"fragment":format!("-L\"{}\" -lz", fixture.dependency.join("lib").display())}]);
    });
    fixture.validate().unwrap();
    fixture.change("sample.json", |value| {
        value["link"]["commandFragments"] = json!([{"fragment":format!("-Wl,-L,{} -lz", fixture.outside.join("lib").display())}]);
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlink_escape_and_unresolved_generated_output_alias() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    symlink(
        fixture.outside.join("include"),
        fixture.dependency.join("aliased-include"),
    )
    .unwrap();
    fixture.change("sample.json", |value| {
        value["compileGroups"][0]["includes"] =
            json!([{"path":fixture.dependency.join("aliased-include")}]);
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("symlink escapes")
    );
    let fixture = Fixture::new();
    symlink(
        fixture.outside.join("not-created"),
        fixture.build.join("generated"),
    )
    .unwrap();
    fixture.change("sample.json", |value| {
        value["sources"][1]["path"] = json!(fixture.build.join("generated/header.c"));
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unresolved symlink")
    );
}

#[test]
fn preserved_selection_reproduces_after_source_build_and_sdk_are_removed() {
    let fixture = Fixture::new();
    let selected = fixture.validate().unwrap();
    let evidence_temp = tempfile::tempdir().unwrap();
    let evidence = evidence_temp.path().join("reply");
    let witness = fixture.preserve(&evidence);
    let roots = fixture.roots();
    for root in &roots {
        fs::remove_dir_all(root).unwrap();
    }
    let preserved =
        cmake::validate_preserved_inputs(&evidence, &witness, &roots, "macos", &[]).unwrap();
    assert_eq!(selected, preserved);
    let smaller_roots = vec![
        fixture.source.clone(),
        fixture.build.clone(),
        fixture.sdk.clone(),
    ];
    assert!(
        cmake::validate_preserved_inputs(&evidence, &witness, &smaller_roots, "macos", &[])
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
    fs::write(evidence.join("sample.json"), b"{}").unwrap();
    assert!(
        cmake::validate_preserved_inputs(&evidence, &witness, &roots, "macos", &[])
            .unwrap_err()
            .to_string()
            .contains("closure differs")
    );
}

#[test]
fn rejects_ambiguous_fragments_and_response_file_indirection() {
    for fragment in [
        "'unterminated",
        "-lz; cat /host/file",
        "@hidden.rsp",
        "-Wl,@hidden.rsp",
        "-L$(host_path)",
        "-Wl,-L,,/host",
    ] {
        let fixture = Fixture::new();
        fixture.change("sample.json", |value| {
            value["link"]["commandFragments"] = json!([{"fragment":fragment}]);
        });
        let error = fixture.validate().unwrap_err().to_string();
        assert!(
            error.contains("unsupported"),
            "fragment {fragment:?}: {error}"
        );
    }
}

#[test]
fn bare_libraries_require_observed_bound_search_directories() {
    let fixture = Fixture::new();
    fixture.change("toolchains.json", |value| {
        for compiler in value["toolchains"].as_array_mut().unwrap() {
            if let Some(implicit) = compiler["compiler"].get_mut("implicit") {
                implicit["linkDirectories"] = json!([]);
            }
        }
    });
    assert!(
        fixture
            .validate()
            .unwrap_err()
            .to_string()
            .contains("bare libraries lack")
    );
}

#[test]
fn windows_paths_and_options_replay_without_a_windows_host() {
    let fixture = Fixture::new();
    fixture.change("model.json", |value| {
        value["paths"] = json!({"source":"C:/src","build":"C:/work"});
    });
    fixture.change("sample.json", |value| {
        value["sources"][1]["path"] = json!("C:/work/generated.c");
        value["compileGroups"][0]["includes"] = json!([{"path":"C:/deps/include"}]);
        value["compileGroups"][0]["compileCommandFragments"] = json!([{"fragment":"/I\"C:\\deps\\include\" /O2"}]);
        value["link"]["commandFragments"] = json!([{"fragment":"/INCREMENTAL:NO /IMPLIB:sample.lib /LIBPATH:\"C:\\deps\\lib\" z.lib"}]);
    });
    fixture.change("cache.json", |value| {
        value["entries"] = json!([]);
    });
    fixture.change("toolchains.json", |value| {
        value["toolchains"] = json!([
            {"language":"C","compiler":{"path":"C:/sdk/bin/cc","implicit":{"includeDirectories":["C:/sdk/include"],"linkDirectories":["C:/sdk/lib"]}}},
            {"language":"ASM","compiler":{"path":"C:/sdk/bin/cc"}}
        ]);
    });
    let evidence_temp = tempfile::tempdir().unwrap();
    let mut witness = fixture.preserve(evidence_temp.path());
    witness.reported_source = "C:/src".into();
    witness.reported_build = "C:/work".into();
    let roots = ["C:/src", "C:/work", "C:/sdk", "C:/deps"].map(PathBuf::from);
    let selection =
        cmake::validate_preserved_inputs(evidence_temp.path(), &witness, &roots, "windows", &[])
            .unwrap();
    assert!(selection.paths.contains("c:/deps/lib"));
    assert!(selection.paths.contains("c:/deps/include"));
    let roots = ["C:/src", "C:/work", "C:/sdk"].map(PathBuf::from);
    assert!(
        cmake::validate_preserved_inputs(evidence_temp.path(), &witness, &roots, "windows", &[])
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
}

#[test]
fn declared_native_library_search_directories_are_checked_and_preserved() {
    let fixture = Fixture::new();
    fixture.change("toolchains.json", |value| {
        for compiler in value["toolchains"].as_array_mut().unwrap() {
            if let Some(implicit) = compiler["compiler"].get_mut("implicit") {
                implicit["linkDirectories"] = json!([]);
            }
        }
    });
    let search = vec![fixture.dependency.join("lib")];
    let selected = cmake::validate_configured_inputs(
        &fixture.build,
        &fixture.spec,
        &fixture.roots(),
        "macos",
        &search,
    )
    .unwrap();
    assert!(selected.paths.contains(search[0].to_str().unwrap()));
    let evidence_temp = tempfile::tempdir().unwrap();
    let witness = fixture.preserve(evidence_temp.path());
    let preserved = cmake::validate_preserved_inputs(
        evidence_temp.path(),
        &witness,
        &fixture.roots(),
        "macos",
        &search,
    )
    .unwrap();
    assert_eq!(selected, preserved);
    let outside_search = vec![fixture.outside.join("lib")];
    assert!(
        cmake::validate_configured_inputs(
            &fixture.build,
            &fixture.spec,
            &fixture.roots(),
            "macos",
            &outside_search
        )
        .unwrap_err()
        .to_string()
        .contains("outside declared input roots")
    );
}

#[test]
fn linux_guest_paths_are_checked_in_the_pinned_image_namespace() {
    let fixture = Fixture::new();
    fixture.change("model.json", |value| {
        value["paths"] = json!({"source":"/source","build":"/work/build"});
    });
    fixture.change("sample.json", |value| {
        value["sources"][1]["path"] = json!("/work/build/generated.c");
        value["compileGroups"][0]["includes"] = json!([{"path":"/inputs/zlib/include"}]);
        value["link"]["commandFragments"] = json!([{"fragment":"/inputs/zlib/lib/libz.a -lm"}]);
    });
    fixture.change("cache.json", |value| {
        value["entries"] = json!([
            {"name":"ZLIB_LIBRARY_RELEASE","type":"FILEPATH","value":"/inputs/zlib/lib/libz.a"},
            {"name":"ZLIB_INCLUDE_DIR","type":"PATH","value":"/inputs/zlib/include"}
        ]);
    });
    fixture.change("toolchains.json", |value| {
        value["toolchains"] = json!([
            {"language":"C","compiler":{"path":"/opt/toolchain/bin/cc","implicit":{"includeDirectories":["/usr/include"],"linkDirectories":["/usr/lib"],"linkLibraries":["c"]}}},
            {"language":"ASM","compiler":{"path":"/opt/toolchain/bin/cc"}}
        ]);
    });
    let roots = [
        "/source",
        "/work/build",
        "/inputs/zlib",
        "/opt",
        "/usr",
        "/lib",
    ]
    .map(PathBuf::from);
    let selection =
        cmake::validate_configured_inputs(&fixture.build, &fixture.spec, &roots, "linux", &[])
            .unwrap();
    assert!(selection.paths.contains("/source/main.c"));
    assert!(selection.paths.contains("/inputs/zlib/lib/libz.a"));
    fixture.change("sample.json", |value| {
        value["link"]["commandFragments"][0]["fragment"] = json!("/host-untracked/libz.a");
    });
    assert!(
        cmake::validate_configured_inputs(&fixture.build, &fixture.spec, &roots, "linux", &[])
            .unwrap_err()
            .to_string()
            .contains("outside declared input roots")
    );
}
