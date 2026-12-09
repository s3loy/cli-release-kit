use relship::{
    compatibility::NativeSdkExpectation,
    qualified::toolchain::{
        native_cmake_tools, native_rust_flags, native_rust_linker, native_selection,
        validate_native_filesystem, validate_native_host, validate_version,
    },
};
use std::collections::BTreeMap;

fn sdk(roots: &[&str], tools: &[&str]) -> NativeSdkExpectation {
    let roots = roots
        .iter()
        .map(|path| ((*path).into(), "1".repeat(64)))
        .collect::<BTreeMap<_, _>>();
    NativeSdkExpectation {
        sdk_id: "reviewed-fixture".into(),
        sdk_version: "fixture-1".into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
        roots,
        environment: BTreeMap::from([("PATH".into(), "/reviewed/sdk/bin:/usr/bin".into())]),
        tool_sha256: tools
            .iter()
            .map(|path| ((*path).into(), "2".repeat(64)))
            .collect(),
    }
}

#[test]
fn cmake_generators_select_their_unique_pinned_native_backend() {
    for (generator, compiler, backend) in [
        ("Ninja", "/sdk/bin/clang", "/sdk/bin/ninja"),
        ("Ninja Multi-Config", "/sdk/bin/gcc", "/sdk/bin/ninja.exe"),
        ("Unix Makefiles", "/sdk/bin/cc", "/sdk/bin/make"),
        ("Unix Makefiles", "/sdk/bin/clang", "/sdk/bin/gmake.exe"),
        (
            "NMake Makefiles",
            r"C:\MSVC\bin\cl.exe",
            r"C:\MSVC\bin\nmake.exe",
        ),
    ] {
        // C executable pins need not reside beneath a toolchain directory root.
        let sdk = sdk(&["/reviewed-sdk-libraries"], &[compiler, backend]);
        assert_eq!(
            native_cmake_tools(&sdk, generator).unwrap(),
            (compiler.into(), backend.into()),
            "unexpected tools for {generator}"
        );
    }
}

#[test]
fn cmake_honors_the_reviewed_cc_and_compares_windows_paths_portably() {
    let mut sdk = sdk(
        &[r"C:\SDK\Libraries"],
        &[
            r"C:\SDK\bin\CL.EXE",
            r"C:\SDK\bin\clang.exe",
            r"C:\SDK\bin\NINJA.EXE",
        ],
    );
    sdk.environment
        .insert("CC".into(), "c:/sdk/bin/cl.exe".into());
    assert_eq!(
        native_cmake_tools(&sdk, "Ninja").unwrap(),
        (r"C:\SDK\bin\CL.EXE".into(), r"C:\SDK\bin\NINJA.EXE".into())
    );
}

#[test]
fn cmake_rejects_missing_ambiguous_or_unsupported_native_backends() {
    for (generator, tools) in [
        ("Ninja", vec!["/sdk/bin/clang", "/sdk/bin/make"]),
        (
            "Ninja",
            vec!["/sdk/bin/clang", "/sdk/bin/ninja", "/other/bin/ninja.exe"],
        ),
        (
            "Unix Makefiles",
            vec!["/sdk/bin/clang", "/sdk/bin/make", "/sdk/bin/gmake"],
        ),
        ("NMake Makefiles", vec!["/sdk/bin/clang", "/sdk/bin/nmake"]),
        (
            "Visual Studio 18 2026",
            vec!["/sdk/bin/cl.exe", "/sdk/bin/nmake.exe"],
        ),
        ("", vec!["/sdk/bin/clang", "/sdk/bin/ninja"]),
    ] {
        let error = native_cmake_tools(&sdk(&["/sdk"], &tools), generator).unwrap_err();
        assert!(
            error.to_string().contains("pinned native backend"),
            "unexpected error for {generator}: {error}"
        );
    }
}

#[test]
fn cmake_rejects_missing_or_ambiguous_c_compilers_and_ignores_cpp_tools() {
    for tools in [
        vec!["/sdk/bin/ninja"],
        vec![
            "/sdk/bin/ninja",
            "/sdk/bin/clang++",
            "/sdk/bin/g++",
            "/sdk/bin/c++",
        ],
        vec!["/sdk/bin/ninja", "/sdk/bin/clang", "/sdk/bin/gcc"],
    ] {
        assert!(native_cmake_tools(&sdk(&["/sdk"], &tools), "Ninja").is_err());
    }
    let sdk = sdk(
        &["/sdk"],
        &[
            "/sdk/bin/ninja",
            "/sdk/bin/clang",
            "/sdk/bin/clang++",
            "/sdk/bin/g++",
        ],
    );
    assert_eq!(
        native_cmake_tools(&sdk, "Ninja").unwrap().0,
        "/sdk/bin/clang"
    );
}

#[test]
fn cmake_cc_must_be_an_eligible_pinned_absolute_executable() {
    let base = sdk(
        &["/sdk"],
        &["/sdk/bin/clang", "/sdk/bin/clang++", "/sdk/bin/ninja"],
    );
    for cc in [
        "clang",
        "/unreviewed/bin/clang",
        "/sdk/bin/clang --target=aarch64-apple-darwin",
        "/sdk/bin/clang++",
        "/sdk/bin/ninja",
        "/SDK/bin/clang",
    ] {
        let mut sdk = base.clone();
        sdk.environment.insert("CC".into(), cc.into());
        assert!(
            native_cmake_tools(&sdk, "Ninja").is_err(),
            "accepted CC={cc}"
        );
    }
}

#[test]
fn rust_selection_uses_only_pinned_executables_and_preserves_reviewed_environment() {
    let sdk = sdk(
        &["/sdk/rust"],
        &[
            "/sdk/rust/bin/cargo",
            "/sdk/rust/bin/rustc",
            "/sdk/cc/bin/cc",
        ],
    );
    let selected = native_selection(&sdk, "rust", "aarch64-apple-darwin").unwrap();
    assert_eq!(selected.program, "/sdk/rust/bin/cargo");
    assert_eq!(selected.environment["RUSTC"], "/sdk/rust/bin/rustc");
    assert_eq!(selected.environment["PATH"], sdk.environment["PATH"]);
    assert_eq!(selected.linker.as_deref(), Some("/sdk/cc/bin/cc"));
    assert_eq!(
        selected.environment["CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER"],
        "/sdk/cc/bin/cc"
    );
    assert_eq!(
        selected.environment["CARGO_ENCODED_RUSTFLAGS"],
        "-C\u{1f}linker=/sdk/cc/bin/cc"
    );
    assert_eq!(
        selected.arguments,
        [
            "--config",
            "target.aarch64-apple-darwin.linker=\"/sdk/cc/bin/cc\""
        ]
    );
    assert_eq!(
        selected.probes,
        vec![
            ("/sdk/rust/bin/cargo".into(), vec!["--version".into()]),
            ("/sdk/rust/bin/rustc".into(), vec!["-vV".into()]),
        ]
    );
    assert!(!selected.environment.contains_key("RUSTUP_TOOLCHAIN"));
}

#[test]
fn windows_sdk_paths_are_compared_portably_on_any_planning_host() {
    let sdk = sdk(
        &[r"C:\SDK\Rust"],
        &[
            "c:/sdk/rust/bin/cargo.exe",
            r"C:\Sdk\Rust\bin\RUSTC.EXE",
            r"C:\SDK\MSVC\bin\LINK.EXE",
        ],
    );
    let selected = native_selection(&sdk, "rust", "x86_64-pc-windows-msvc").unwrap();
    assert_eq!(selected.program, "c:/sdk/rust/bin/cargo.exe");
    assert_eq!(selected.environment["RUSTC"], r"C:\Sdk\Rust\bin\RUSTC.EXE");
    assert_eq!(
        selected.linker.as_deref(),
        Some(r"C:\SDK\MSVC\bin\LINK.EXE")
    );
    assert_eq!(
        selected.environment["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"],
        r"C:\SDK\MSVC\bin\LINK.EXE"
    );
    let config: toml::Value = selected.arguments[1].parse().unwrap();
    assert_eq!(
        config["target"]["x86_64-pc-windows-msvc"]["linker"].as_str(),
        selected.linker.as_deref()
    );
}

#[test]
fn macos_rust_linker_requires_an_eligible_pinned_driver_and_reviewed_cc() {
    for name in ["clang", "gcc", "cc"] {
        let driver = format!("/sdk/cc/bin/{name}");
        let sdk = sdk(&["/sdk/rust"], &[&driver]);
        assert_eq!(
            native_rust_linker(&sdk, "aarch64-apple-darwin").unwrap(),
            driver
        );
    }
    let mut sdk = sdk(&["/sdk/rust"], &["/sdk/cc/bin/clang", "/sdk/cc/bin/gcc"]);
    assert!(native_rust_linker(&sdk, "aarch64-apple-darwin").is_err());
    sdk.environment
        .insert("CC".into(), "/sdk/cc/bin/gcc".into());
    assert_eq!(
        native_rust_linker(&sdk, "aarch64-apple-darwin").unwrap(),
        "/sdk/cc/bin/gcc"
    );
    for cc in [
        "gcc",
        "/unreviewed/gcc",
        "/sdk/cc/bin/gcc --target=aarch64-apple-darwin",
        "/SDK/cc/bin/gcc",
        "/sdk/cc/bin/g++",
    ] {
        sdk.environment.insert("CC".into(), cc.into());
        assert!(
            native_rust_linker(&sdk, "aarch64-apple-darwin").is_err(),
            "accepted CC={cc}"
        );
    }
}

#[test]
fn rust_linker_selection_rejects_missing_ambiguous_or_wrong_platform_tools() {
    for (target, tools) in [
        ("aarch64-apple-darwin", vec!["/sdk/bin/clang++"]),
        ("aarch64-apple-darwin", vec!["/sdk/bin/ld"]),
        ("aarch64-apple-darwin", vec!["/sdk/bin/link.exe"]),
        ("x86_64-pc-windows-msvc", vec!["C:/sdk/bin/link"]),
        ("x86_64-pc-windows-msvc", vec!["C:/sdk/bin/cl.exe"]),
        ("x86_64-pc-windows-msvc", vec!["C:/sdk/bin/lld-link.exe"]),
        (
            "x86_64-pc-windows-msvc",
            vec!["C:/sdk/bin/link.exe", "C:/other/bin/link.exe"],
        ),
        ("x86_64-unknown-linux-gnu", vec!["/sdk/bin/cc"]),
    ] {
        assert!(
            native_rust_linker(&sdk(&["/sdk"], &tools), target).is_err(),
            "accepted linker pins for {target}: {tools:?}"
        );
    }
}

#[test]
fn native_rust_linker_flags_preserve_catalog_flags_and_reject_overrides() {
    assert_eq!(
        native_rust_flags(
            "-C\u{1f}target-cpu=generic\u{1f}-Ctarget-feature=-crt-static",
            "/sdk/bin/cc"
        )
        .unwrap(),
        "-C\u{1f}target-cpu=generic\u{1f}-Ctarget-feature=-crt-static\u{1f}-C\u{1f}linker=/sdk/bin/cc"
    );
    for flags in [
        "-C\u{1f}linker=/unreviewed/cc",
        "-Clinker=/unreviewed/cc",
        "--codegen\u{1f}linker=/unreviewed/cc",
        "--codegen=linker=/unreviewed/cc",
        "-C\u{1f}linker-flavor=ld",
        "-Clinker-features=+lld",
        "-C",
        "--codegen",
    ] {
        assert!(
            native_rust_flags(flags, "/sdk/bin/cc").is_err(),
            "accepted linker flags {flags:?}"
        );
    }
}

#[test]
fn native_windows_rust_plan_preserves_linker_and_crt_selection() {
    use relship::{
        compatibility::{self, Architecture, windows_crt::WindowsRuntimeMode},
        model::SourceIdentity,
        qualified::{config, model::Recipe, plan},
    };
    use serde_json::json;

    let sdk = sdk(
        &[r"C:\SDK\Rust"],
        &[
            r"C:\SDK\Rust\bin\cargo.exe",
            r"C:\SDK\Rust\bin\rustc.exe",
            r"C:\SDK\MSVC\bin\link.exe",
        ],
    );
    let selected = native_selection(&sdk, "rust", "x86_64-pc-windows-msvc").unwrap();
    let profile =
        compatibility::resolve_native6("windows", Architecture::X86_64, Some(sdk)).unwrap();
    let install = json!({
        "url": "https://fixture.invalid/relship",
        "sha256": "3".repeat(64),
        "format": "binary"
    });
    let ci: relship::ci::model::Config = serde_json::from_value(json!({
        "schema": 1,
        "execution-protocol": 6,
        "engine": {
            "version": env!("CARGO_PKG_VERSION"),
            "source-id": relship::cohort::model::ENGINE_SOURCE_ID,
            "contract": 1
        },
        "installs": { "linux-x86_64": install, "windows-x86_64": install },
        "environments": { "windows-x86_64": profile },
        "coordinator": { "host": "linux-x86_64", "runs-on": ["ubuntu-24.04"] },
        "workers": {
            "windows": {
                "runner": { "host": "windows-x86_64", "runs-on": ["windows-2022"] },
                "targets": ["windows-x86_64-msvc"]
            }
        },
        "trusted": {
            "branch": "main",
            "environment": "fixture-sealing",
            "signing-secret": "FIXTURE_SIGNING_KEY"
        },
        "delivery": {
            "repository": "fixture/native-linker",
            "environment": "fixture-delivery",
            "policy": "release-policy.toml"
        }
    }))
    .unwrap();
    let ci_text = toml::to_string_pretty(&ci).unwrap();
    let identity = SourceIdentity {
        commit: "1".repeat(40),
        tree: "2".repeat(40),
        files: BTreeMap::from([(
            "release-ci.toml".into(),
            relship::source::digest(ci_text.as_bytes()),
        )]),
        submodules: BTreeMap::new(),
    };
    let mut config = config::parse(
        "schema=5\ntargets=['windows-x86_64-msvc']\n[[products]]\nid='bird'\nbinaries=['bird']\nbuild={kind='rust',package='bird',manifest='Cargo.toml'}\n",
    )
    .unwrap();
    for (mode, feature) in [
        (WindowsRuntimeMode::Static, "+crt-static"),
        (WindowsRuntimeMode::Dynamic, "-crt-static"),
    ] {
        config.compatibility.windows.crt = mode;
        let plan = plan::assemble(
            config.clone(),
            identity.clone(),
            vec![relship::v2::model::Resolution {
                version: "1.2.3".into(),
                manifest: "Cargo.toml".into(),
                workspace_manifest: None,
            }],
            1_700_000_000,
            Some(ci_text.clone()),
        )
        .unwrap();
        let Recipe::Fixed { recipe } = &plan.builds[0].recipe else {
            panic!("native Rust must produce the existing fixed recipe");
        };
        let command = &recipe.commands[0];
        assert_eq!(command.argv[0], selected.program);
        assert!(command.argv.ends_with(&selected.arguments));
        assert_eq!(command.env["RUSTC"], selected.environment["RUSTC"]);
        assert_eq!(
            command.env["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"],
            r"C:\SDK\MSVC\bin\link.exe"
        );
        let flags = command.env["CARGO_ENCODED_RUSTFLAGS"]
            .split('\u{1f}')
            .collect::<Vec<_>>();
        assert!(
            flags
                .windows(2)
                .any(|pair| pair == ["-C", r"linker=C:\SDK\MSVC\bin\link.exe"])
        );
        assert!(
            flags
                .windows(2)
                .any(|pair| { pair[0] == "-C" && pair[1] == format!("target-feature={feature}") })
        );
        assert_eq!(
            plan.builds[0]
                .profile
                .windows_runtime
                .as_ref()
                .unwrap()
                .mode,
            mode
        );
        plan::validate_offline(&plan).unwrap();
    }
}

#[test]
fn go_selection_binds_goroot_and_disables_toolchain_switching_and_cgo() {
    let sdk = sdk(&[r"D:\SDK\Go"], &[r"D:\SDK\Go\bin\go.exe"]);
    let selected = native_selection(&sdk, "go", "x86_64-pc-windows-msvc").unwrap();
    assert_eq!(selected.program, r"D:\SDK\Go\bin\go.exe");
    assert_eq!(selected.environment["GOROOT"], r"D:\SDK\Go");
    assert_eq!(selected.environment["GOTOOLCHAIN"], "local");
    assert_eq!(selected.environment["CGO_ENABLED"], "0");
    assert!(selected.arguments.is_empty());
    assert!(selected.linker.is_none());
    assert_eq!(
        selected.probes,
        vec![(r"D:\SDK\Go\bin\go.exe".into(), vec!["version".into()])]
    );
}

#[test]
fn absent_reviewed_path_does_not_import_the_workers_ambient_path() {
    let mut sdk = sdk(&["/sdk/go"], &["/sdk/go/bin/go"]);
    sdk.environment.clear();
    let selected = native_selection(&sdk, "go", "aarch64-apple-darwin").unwrap();
    assert!(!selected.environment.contains_key("PATH"));
}

#[test]
fn missing_or_ambiguous_pinned_tools_never_fall_back_to_path() {
    let fixtures = [
        ("rust", vec!["/sdk/rust/bin/cargo"]),
        ("rust", vec!["/sdk/rust/bin/rustc"]),
        (
            "rust",
            vec![
                "/sdk/rust/bin/cargo",
                "/sdk/rust/bin/rustc",
                "/other/bin/cargo",
            ],
        ),
        (
            "rust",
            vec![
                "/sdk/rust/bin/cargo",
                "/sdk/rust/bin/rustc",
                "/other/bin/rustc.exe",
            ],
        ),
        ("go", vec!["/sdk/go/bin/other"]),
        ("go", vec!["/sdk/go/bin/go", "/other/bin/go.exe"]),
    ];
    for (kind, tools) in fixtures {
        let result = native_selection(&sdk(&["/sdk"], &tools), kind, "aarch64-apple-darwin");
        assert!(
            result.is_err(),
            "unexpected selection for {kind}: {tools:?}"
        );
    }
}

#[test]
fn toolchain_closure_requires_one_prefix_and_complete_reviewed_roots() {
    let fixtures = [
        (
            "rust",
            vec!["/sdk/rust/bin"],
            vec!["/sdk/rust/bin/cargo", "/sdk/rust/bin/rustc"],
        ),
        (
            "rust",
            vec!["/sdk/rust"],
            vec!["/sdk/rust/bin/cargo", "/other/bin/rustc"],
        ),
        (
            "rust",
            vec!["/sdk/rust-other"],
            vec!["/sdk/rust/bin/cargo", "/sdk/rust/bin/rustc"],
        ),
        (
            "rust",
            vec!["/sdk/rust"],
            vec!["/sdk/rust/cargo", "/sdk/rust/rustc"],
        ),
        (
            "go",
            vec!["/sdk/go/bin", "/sdk/go/src", "/sdk/go/pkg"],
            vec!["/sdk/go/bin/go"],
        ),
        ("go", vec!["/SDK/go"], vec!["/sdk/go/bin/go"]),
    ];
    for (kind, roots, tools) in fixtures {
        assert!(
            native_selection(&sdk(&roots, &tools), kind, "aarch64-apple-darwin").is_err(),
            "unexpected selection for {kind}: {roots:?}, {tools:?}"
        );
    }
}

#[test]
fn selection_is_offline_but_worker_checks_require_actual_closure() {
    let root = tempfile::tempdir().unwrap();
    let prefix = root.path().join("rust");
    let bin = prefix.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    let rustc = bin.join("rustc");
    let linker = bin.join("cc");
    std::fs::write(&cargo, b"fixture cargo").unwrap();
    std::fs::write(&rustc, b"fixture rustc").unwrap();
    std::fs::write(&linker, b"fixture linker").unwrap();
    let sdk = sdk(
        &[prefix.to_str().unwrap()],
        &[
            cargo.to_str().unwrap(),
            rustc.to_str().unwrap(),
            linker.to_str().unwrap(),
        ],
    );
    let selected = native_selection(&sdk, "rust", "aarch64-apple-darwin").unwrap();
    assert!(validate_native_filesystem(&selected, "rust", "aarch64-apple-darwin").is_err());
    std::fs::create_dir_all(prefix.join("lib/rustlib/aarch64-apple-darwin/lib")).unwrap();
    validate_native_filesystem(&selected, "rust", "aarch64-apple-darwin").unwrap();
    std::fs::remove_file(&linker).unwrap();
    assert!(validate_native_filesystem(&selected, "rust", "aarch64-apple-darwin").is_err());
    std::fs::write(&linker, b"fixture linker").unwrap();
    std::fs::remove_file(rustc).unwrap();
    assert!(validate_native_filesystem(&selected, "rust", "aarch64-apple-darwin").is_err());
}

#[test]
fn go_worker_checks_require_both_source_and_package_directories() {
    let root = tempfile::tempdir().unwrap();
    let prefix = root.path().join("go");
    let bin = prefix.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let go = bin.join("go");
    std::fs::write(&go, b"fixture go").unwrap();
    let sdk = sdk(&[prefix.to_str().unwrap()], &[go.to_str().unwrap()]);
    let selected = native_selection(&sdk, "go", "aarch64-apple-darwin").unwrap();
    assert!(validate_native_filesystem(&selected, "go", "aarch64-apple-darwin").is_err());
    std::fs::create_dir(prefix.join("src")).unwrap();
    assert!(validate_native_filesystem(&selected, "go", "aarch64-apple-darwin").is_err());
    std::fs::create_dir(prefix.join("pkg")).unwrap();
    validate_native_filesystem(&selected, "go", "aarch64-apple-darwin").unwrap();
}

#[test]
fn rust_target_cannot_escape_the_pinned_library_directory() {
    let sdk = sdk(
        &["/sdk/rust"],
        &["/sdk/rust/bin/cargo", "/sdk/rust/bin/rustc"],
    );
    for target in ["", "../elsewhere", "..", "target/lib", r"target\lib"] {
        assert!(
            native_selection(&sdk, "rust", target).is_err(),
            "accepted {target:?}"
        );
    }
}

#[test]
fn native_rust_host_requires_one_exact_host_triple() {
    for (program, target, output) in [
        (
            "/sdk/rust/bin/rustc",
            "aarch64-apple-darwin",
            "rustc 1.96.0 (fixture)\nbinary: rustc\nhost: aarch64-apple-darwin\nrelease: 1.96.0\n",
        ),
        (
            r"C:\sdk\rust\bin\RUSTC.EXE",
            "x86_64-pc-windows-msvc",
            "rustc 1.96.0 (fixture)\r\nhost: x86_64-pc-windows-msvc\r\nrelease: 1.96.0\r\n",
        ),
    ] {
        validate_native_host(program, output, target).unwrap();
    }
    for output in [
        "rustc 1.96.0 (fixture)",
        "host: x86_64-apple-darwin",
        "host: aarch64-apple-darwin\nhost: aarch64-apple-darwin",
        "host: aarch64-apple-darwin\nhost: x86_64-apple-darwin",
        "host:aarch64-apple-darwin",
        " host: aarch64-apple-darwin",
        "host: aarch64-apple-darwin ",
        "host: aarch64-apple-darwin\nhost : x86_64-apple-darwin",
        "host: aarch64-apple-darwin\n\0",
    ] {
        assert!(
            validate_native_host("/sdk/bin/rustc", output, "aarch64-apple-darwin").is_err(),
            "accepted native Rust host output {output:?}"
        );
    }
    for program in ["/sdk/bin/cargo", "/sdk/bin/go"] {
        validate_native_host(
            program,
            "single-line version output",
            "aarch64-apple-darwin",
        )
        .unwrap();
    }
}

#[test]
fn native_compiler_validation_checks_both_rust_version_and_host() {
    use relship::qualified::toolchain::validate_native_compiler;

    validate_native_compiler(
        "/sdk/bin/rustc",
        "rustc 1.96.0 (fixture)\nbinary: rustc\nhost: aarch64-apple-darwin\nrelease: 1.96.0\n",
        "aarch64-apple-darwin",
    )
    .unwrap();
    for output in [
        "rustc 1.95.0 (fixture)\nhost: aarch64-apple-darwin\n",
        "rustc 1.96.0 (fixture)\nhost: x86_64-apple-darwin\n",
        "rustc 1.96.0 (fixture)\n",
        "cargo 1.96.0 (fixture)\nhost: aarch64-apple-darwin\n",
    ] {
        assert!(
            validate_native_compiler("/sdk/bin/rustc", output, "aarch64-apple-darwin").is_err(),
            "accepted invalid native compiler observation {output:?}"
        );
    }
    for (program, output) in [
        ("/sdk/bin/cargo", "cargo 1.96.0 (fixture)"),
        ("/sdk/bin/go", "go version go1.27.4 darwin/arm64"),
    ] {
        validate_native_compiler(program, output, "aarch64-apple-darwin").unwrap();
    }
}

#[test]
fn native_versions_must_match_the_exact_qualified_versions() {
    for (tool, output) in [
        ("/sdk/rust/bin/rustc", "rustc 1.96.0 (fixture 2026-01-01)"),
        (
            r"C:\sdk\rust\bin\cargo.exe",
            "cargo 1.96.0 (fixture 2026-01-01)\r\n",
        ),
        (r"C:\sdk\go\bin\go.exe", "go version go1.27.4 windows/amd64"),
    ] {
        validate_version(tool, output).unwrap();
    }
    for (tool, output) in [
        ("rustc", "rustc 1.96.1 (fixture)"),
        ("rustc", "rustc 1.96.0-nightly (fixture)"),
        ("cargo", "cargo 1.96.0-beta.1 (fixture)"),
        ("cargo", "cargo 1.95.0 (fixture)"),
        ("cargo", "rustc 1.96.0 (fixture)"),
        ("go", "go version go1.27.40 darwin/arm64"),
        ("go", "go version go1.27.4rc1 darwin/arm64"),
        ("go", "go1.27.4"),
        (
            "go",
            "go version go1.27.4 darwin/arm64\ngo version go1.28.0 darwin/arm64",
        ),
        ("cmake", "cmake version 3.31.11"),
    ] {
        assert!(
            validate_version(tool, output).is_err(),
            "accepted {tool}: {output}"
        );
    }
}
