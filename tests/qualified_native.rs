#![cfg(unix)]

use anyhow::{Context, Result, ensure};
use relship::{
    ci, cmake,
    cohort::io,
    compatibility::{self, Architecture, Environment, NativeSdkExpectation},
    delivery::model::Format,
    qualified::{self, model::EnvironmentObservation},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn checked(command: &mut Command) -> Result<Output> {
    let output = command
        .output()
        .with_context(|| format!("start {command:?}"))?;
    ensure!(
        output.status.success(),
        "command failed: {command:?}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

fn ci_config(profile: &compatibility::Profile) -> Result<ci::model::Config> {
    let runner = |host: &str, label: &str| {
        json!({
            "host": host,
            "runs-on": [label],
            "rust-version": null,
            "go-version": null
        })
    };
    let install = |host: &str| {
        json!({
            // These identities exercise the reviewed CI contract only. The
            // local engine must never bootstrap from these fixture URLs.
            "url": format!("https://fixture.invalid/relship-{host}"),
            "sha256": "1".repeat(64),
            "format": "binary",
            "member": null,
            "auth-secret": null
        })
    };
    let config = serde_json::from_value(json!({
        "schema": 1,
        "execution-protocol": 6,
        "engine": {
            "version": env!("CARGO_PKG_VERSION"),
            "source-id": relship::cohort::model::ENGINE_SOURCE_ID,
            "contract": 1
        },
        "installs": {
            "linux-x86_64": install("linux-x86_64"),
            "macos-aarch64": install("macos-aarch64")
        },
        "environments": { "macos-aarch64": profile },
        "coordinator": runner("linux-x86_64", "ubuntu-24.04"),
        "workers": {
            "macos-arm64": {
                "runner": runner("macos-aarch64", "macos-15"),
                "targets": ["macos-aarch64"]
            }
        },
        "trusted": {
            "branch": "main",
            "environment": "fixture-sealing",
            "signing-secret": "FIXTURE_SIGNING_KEY"
        },
        "delivery": {
            "repository": "fixture/native-acceptance",
            "environment": "fixture-delivery",
            "token-secret": "FIXTURE_DELIVERY_TOKEN",
            "policy": "release-policy.toml"
        }
    }))?;
    ci::config::validate(&config)?;
    Ok(config)
}

fn write_source(root: &Path, profile: &compatibility::Profile) -> Result<()> {
    fs::create_dir(root)?;
    fs::write(
        root.join("CMakeLists.txt"),
        r#"cmake_minimum_required(VERSION 3.20)
project(native_acceptance VERSION 9.8.7 LANGUAGES C)
if(NOT BIRD_ACCEPTANCE_MESSAGE STREQUAL "source-preset-checked")
  message(FATAL_ERROR "The source configure preset was not applied")
endif()
add_executable(native-cli main.c)
set_target_properties(native-cli PROPERTIES OUTPUT_NAME bird-on-disk)
target_compile_definitions(native-cli PRIVATE APP_VERSION="${PROJECT_VERSION}" PRESET_MESSAGE="${BIRD_ACCEPTANCE_MESSAGE}")
"#,
    )?;
    fs::write(
        root.join("CMakePresets.json"),
        serde_json::to_vec_pretty(&json!({
            "version": 6,
            "configurePresets": [{
                "name": "release-native",
                "generator": "Unix Makefiles",
                "binaryDir": "${sourceDir}/preset-build-must-not-be-used",
                "cacheVariables": {
                    "CMAKE_BUILD_TYPE": "Release",
                    "BIRD_ACCEPTANCE_MESSAGE": "source-preset-checked"
                }
            }]
        }))?,
    )?;
    fs::write(
        root.join("main.c"),
        r#"#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
  if (argc == 2 && strcmp(argv[1], "--version") == 0) {
    puts("bird " APP_VERSION);
    return 0;
  }
  if (argc == 3 && strcmp(argv[1], "--echo") == 0) {
    puts(argv[2]);
    return 0;
  }
  if (argc == 2 && strcmp(argv[1], "--preset-check") == 0) {
    puts(PRESET_MESSAGE);
    return 0;
  }
  fputs("usage: bird --version | --echo MESSAGE | --preset-check\n", stderr);
  return 2;
}
"#,
    )?;
    fs::write(root.join("NOTICE"), "Native CMake acceptance fixture\n")?;
    fs::write(
        root.join("release-check.sh"),
        r#"set -eu
test "$CHECK_SOURCE" = "$KIT_PROJECT_DIR"
test "$CHECK_ARCHIVE" = "$KIT_ARCHIVE_DIR"
test -f "$CHECK_SOURCE/CMakeLists.txt"
test -f "$CHECK_ARCHIVE/share/NOTICE"
test "$("$KIT_BINARY" --echo source-script-checked)" = source-script-checked
printf 'source-script-checked\n'
"#,
    )?;
    fs::write(
        root.join("release.toml"),
        r#"schema = 5
targets = ["macos-aarch64"]
timeout-seconds = 300

[packaging.formats]
macos = ["tar.gz", "zip"]

[[products]]
id = "bird"
binaries = ["bird"]
build = { kind = "cmake", version = "9.8.7", configure-preset = "release-native", binary-targets = [{ binary = "bird", target = "native-cli" }] }
assets = [{ source = "NOTICE", path = "share/NOTICE" }]
checks = [{ command = ["{binary}", "--echo", "native-argument-checked"] }, { command = ["{binary}", "--preset-check"] }, { command = ["sh", "{project}/release-check.sh"], env = { CHECK_SOURCE = "{project}", CHECK_ARCHIVE = "{archive}" } }]
"#,
    )?;
    let lock = qualified::environment::import_ci(&ci_config(profile)?)?;
    fs::write(
        root.join("release-env.lock"),
        qualified::environment::serialize(&lock)?,
    )?;
    let mut config = qualified::config::load(root)?;
    config.environment_lock = Some("release-env.lock".into());
    fs::write(root.join("release.toml"), toml::to_string_pretty(&config)?)?;
    checked(Command::new("git").args(["init", "-q"]).current_dir(root))?;
    checked(Command::new("git").args(["add", "--all"]).current_dir(root))?;
    // The test owns only this disposable repository; maintained checkout
    // identity, hooks and signing configuration remain untouched.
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
    )?;
    Ok(())
}

fn acceptance_directory() -> Result<PathBuf> {
    let path = match std::env::var_os("RELSHIP_NATIVE_ACCEPTANCE_DIR") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/qualified-native-acceptance")
            .join(io::random_id()?),
    };
    ensure!(
        !path.exists(),
        "acceptance directory already exists: {}",
        path.display()
    );
    fs::create_dir_all(&path)?;
    Ok(path.canonicalize()?)
}

fn command_inventory(root: &Path) -> Result<BTreeMap<PathBuf, String>> {
    let mut result = BTreeMap::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                directories.push(path);
            } else if kind.is_file() && entry.file_name() == "commands.json" {
                result.insert(
                    path.strip_prefix(root)?.to_path_buf(),
                    relship::source::file_digest(&path)?,
                );
            }
        }
    }
    Ok(result)
}

#[test]
#[ignore = "requires an explicitly reviewed RELSHIP_NATIVE_SDK_JSON and downloads the pinned CMake archive"]
fn macos_arm64_cmake_builds_checks_resumes_and_verifies_export_offline() -> Result<()> {
    ensure!(
        std::env::consts::OS == "macos" && std::env::consts::ARCH == "aarch64",
        "this acceptance requires native macOS ARM64"
    );
    let sdk_path = std::env::var_os("RELSHIP_NATIVE_SDK_JSON")
        .context("set RELSHIP_NATIVE_SDK_JSON to the reviewed inspect-sdk JSON")?;
    let sdk: NativeSdkExpectation = io::read_json(Path::new(&sdk_path))?;
    sdk.validate()?;
    let profile =
        compatibility::resolve_native6("macos", Architecture::Aarch64, Some(sdk.clone()))?;
    let base = acceptance_directory()?;
    eprintln!("native acceptance evidence: {}", base.display());
    io::write_json_atomic(&base.join("reviewed-sdk.json"), &sdk)?;
    let root = base.join("source");
    write_source(&root, &profile)?;
    let plan = qualified::plan::create(&root)?;
    ensure!(plan.schema == 6 && plan.builds.len() == 1 && plan.packages.len() == 2);
    ensure!(plan.builds[0].profile == profile);
    ensure!(plan.source.files.contains_key("CMakePresets.json"));
    ensure!(!root.join("release-ci.toml").exists() && plan.ci_config.is_none());
    ensure!(plan.source.files.contains_key("release-env.lock") && plan.environment_lock.is_some());
    ensure!(
        plan.packages
            .iter()
            .map(|p| p.format)
            .collect::<BTreeSet<_>>()
            == BTreeSet::from([Format::TarGz, Format::Zip])
    );
    let attempt = base.join("attempt");
    let receipt = qualified::run::execute(&root, &plan, &attempt, &[0], false, None)
        .with_context(|| format!("execute native fixture; evidence: {}", base.display()))?;
    ensure!(receipt.complete && !receipt.publication_ready && receipt.failures.is_empty());
    ensure!(receipt.packages.len() == 2 && receipt.validations.len() == 2);
    let payload = &receipt.payloads[&0];
    let inputs = payload
        .cmake_inputs
        .as_ref()
        .context("missing persisted CMake input boundary")?;
    ensure!(!inputs.selection.paths.is_empty());
    ensure!(payload.files.len() == 2 && payload.files.contains_key("share/NOTICE"));
    ensure!(payload.observations.len() == 1);
    ensure!(payload.observations[0].format == "mach-o");
    ensure!(payload.observations[0].arch == Architecture::Aarch64);
    let EnvironmentObservation::NativeSdk { sdk: observed } = &payload.environment else {
        anyhow::bail!("native build substituted a different environment");
    };
    sdk.verify(observed, "macos", Architecture::Aarch64)?;
    let witness = payload
        .witness
        .as_ref()
        .context("missing CMake File API witness")?;
    ensure!(witness.cmake_version == "3.31.12" && witness.generator == "Unix Makefiles");
    ensure!(witness.artifacts.len() == 1 && witness.artifacts[0].target == "native-cli");
    ensure!(witness.artifacts[0].binary == "bird");
    ensure!(witness.artifacts[0].path.ends_with("bird-on-disk"));
    ensure!(!witness.build.starts_with(&root));
    ensure!(!root.join("preset-build-must-not-be-used").exists());
    let compiler = witness
        .toolchains
        .iter()
        .find(|t| t.language == "C")
        .and_then(|t| t.compiler["path"].as_str())
        .context("missing observed C compiler")?;
    let Environment::NativeSdk {
        sdk: planned_sdk, ..
    } = &profile.environment
    else {
        unreachable!()
    };
    ensure!(planned_sdk.tool_sha256.contains_key(compiler));
    for validation in receipt.validations.values() {
        let evidence_path = attempt.join(&validation.command_log);
        let evidence: Value = io::read_json(&evidence_path)?;
        ensure!(evidence["checks"] == 4);
        let logs = evidence_path.parent().unwrap().join("logs");
        ensure!(fs::read_to_string(logs.join("version-0.stdout"))? == "bird 9.8.7\n");
        ensure!(fs::read_to_string(logs.join("check-0.stdout"))? == "native-argument-checked\n");
        ensure!(fs::read_to_string(logs.join("check-1.stdout"))? == "source-preset-checked\n");
        ensure!(fs::read_to_string(logs.join("check-2.stdout"))? == "source-script-checked\n");
    }
    ensure!(qualified::run::verify(&attempt, true)? == receipt);

    let invocation_commands = command_inventory(&attempt.join("invocations"))?;
    ensure!(!invocation_commands.is_empty());
    let validation_files = io::inventory(&attempt.join("validations"))?;
    let resumed = qualified::run::execute(&root, &plan, &attempt, &[0], true, None)?;
    ensure!(
        resumed == receipt,
        "completed resume changed receipt checkpoints"
    );
    ensure!(
        command_inventory(&attempt.join("invocations"))? == invocation_commands,
        "completed resume executed a new build or validation command"
    );
    ensure!(io::inventory(&attempt.join("validations"))? == validation_files);

    let transport = base.join("transport");
    qualified::run::export(&attempt, &transport)?;
    ensure!(!transport.join("payloads").exists() && !transport.join("invocations").exists());
    ensure!(transport.join("evidence/cmake-0/witness.json").is_file());
    let original_receipt = fs::read(transport.join("receipt.json"))?;
    let first = receipt
        .validations
        .values()
        .next()
        .context("missing validation")?;
    let evidence_path = transport.join(&first.command_log);
    let original_evidence = fs::read(&evidence_path)?;
    let mut altered: Value = serde_json::from_slice(&original_evidence)?;
    altered["versions"]["bird"] = json!("bird 0.0.0\n");
    io::write_json_atomic(&evidence_path, &altered)?;
    let mut altered_receipt = receipt.clone();
    altered_receipt
        .validations
        .get_mut(&first.id)
        .unwrap()
        .evidence_sha256 = relship::source::file_digest(&evidence_path)?;
    io::write_json_atomic(&transport.join("receipt.json"), &altered_receipt)?;
    ensure!(
        qualified::run::verify(&transport, true).is_err(),
        "refreshed hashes hid an incorrect saved runtime version"
    );
    fs::write(&evidence_path, original_evidence)?;
    fs::write(transport.join("receipt.json"), original_receipt)?;
    fs::rename(&root, base.join("unavailable-source"))?;
    fs::rename(&attempt, base.join("unavailable-attempt"))?;
    ensure!(!root.exists() && !attempt.exists() && !witness.build.exists());
    let offline = checked(
        Command::new(env!("CARGO_BIN_EXE_relship-lab"))
            .arg("--project")
            .arg(base.join("no-checkout"))
            .arg("verify")
            .arg("--output")
            .arg(&transport)
            .env_clear()
            .env("PATH", "")
            .current_dir(&base),
    )?;
    fs::write(base.join("offline-verify.stdout"), &offline.stdout)?;
    fs::write(base.join("offline-verify.stderr"), &offline.stderr)?;
    ensure!(qualified::run::verify(&transport, true)? == receipt);
    io::write_json_atomic(
        &base.join("acceptance.json"),
        &json!({
            "host": "macos-aarch64",
            "scope": "local qualified CMake execution, final tar.gz and ZIP validation, completed resume, and offline transport verification",
            "plan_id": plan.id,
            "sdk_content_sha256": sdk.sdk_content_sha256,
            "packages": receipt.packages,
            "validations": receipt.validations,
            "complete": true,
            "publication_ready": false
        }),
    )?;
    eprintln!("native acceptance passed; evidence: {}", base.display());
    Ok(())
}

fn static_acceptance_command(
    command: &mut Command,
    evidence: &Path,
    label: &str,
) -> Result<Output> {
    let output = command
        .output()
        .with_context(|| format!("start {command:?}"))?;
    fs::write(evidence.join(format!("{label}.stdout")), &output.stdout)?;
    fs::write(evidence.join(format!("{label}.stderr")), &output.stderr)?;
    io::write_json_atomic(
        &evidence.join(format!("{label}.json")),
        &json!({
            "program": command.get_program().to_string_lossy(),
            "arguments": command.get_args().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>(),
            "status": output.status.code(),
            "success": output.status.success()
        }),
    )?;
    ensure!(
        output.status.success(),
        "native static-dependency fixture command {label} failed; evidence: {}\n{}",
        evidence.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[test]
#[ignore = "requires a reviewed RELSHIP_NATIVE_SDK_JSON and already verified pinned RELSHIP_NATIVE_CMAKE"]
fn macos_arm64_cmake_rejects_unbound_static_dependency_before_build() -> Result<()> {
    ensure!(
        std::env::consts::OS == "macos" && std::env::consts::ARCH == "aarch64",
        "this acceptance requires native macOS ARM64"
    );
    let sdk_path = std::env::var_os("RELSHIP_NATIVE_SDK_JSON")
        .context("set RELSHIP_NATIVE_SDK_JSON to the reviewed inspect-sdk JSON")?;
    let sdk: NativeSdkExpectation = io::read_json(Path::new(&sdk_path))?;
    sdk.validate()?;
    // Establish the reviewed filesystem identities before any compiler runs.
    for (root, expected) in &sdk.roots {
        ensure!(
            qualified::run::sdk_tree(Path::new(root))? == *expected,
            "reviewed SDK root bytes differ: {root}"
        );
    }
    for (tool, expected) in &sdk.tool_sha256 {
        ensure!(
            relship::source::file_digest(Path::new(tool))? == *expected,
            "reviewed SDK tool bytes differ: {tool}"
        );
    }
    let (compiler, make) = qualified::toolchain::native_cmake_tools(&sdk, "Unix Makefiles")?;
    ensure!(
        Path::new(&compiler)
            .file_name()
            .is_some_and(|name| name == "clang"),
        "this fixture requires the reviewed Apple clang executable"
    );
    let archivers = sdk
        .tool_sha256
        .keys()
        .filter(|tool| Path::new(tool).file_name().is_some_and(|name| name == "ar"))
        .collect::<Vec<_>>();
    ensure!(
        archivers.len() == 1,
        "this fixture requires one pinned ar executable"
    );
    let ar = archivers[0];
    let sysroot = sdk
        .environment
        .get("SDKROOT")
        .context("reviewed SDKROOT is required")?;
    let cmake_path = PathBuf::from(std::env::var_os("RELSHIP_NATIVE_CMAKE").context(
        "set RELSHIP_NATIVE_CMAKE to the already archive-verified CMake 3.31.12 executable",
    )?);
    ensure!(
        cmake_path.is_absolute(),
        "RELSHIP_NATIVE_CMAKE must be absolute"
    );
    let cmake_path = cmake_path.canonicalize()?;
    let cmake_bin = cmake_path
        .parent()
        .context("CMake executable has no parent")?;
    ensure!(
        cmake_path.file_name().is_some_and(|name| name == "cmake")
            && cmake_bin.file_name().is_some_and(|name| name == "bin"),
        "RELSHIP_NATIVE_CMAKE must use the acquired installation's bin/cmake layout"
    );
    let cmake_root = cmake_bin
        .parent()
        .context("CMake installation has no root")?
        .to_path_buf();
    let base = match std::env::var_os("RELSHIP_STATIC_ACCEPTANCE_DIR") {
        Some(path) => PathBuf::from(path),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/qualified-static-dependency-acceptance")
            .join(io::random_id()?),
    };
    ensure!(
        !base.exists(),
        "static acceptance directory already exists: {}",
        base.display()
    );
    fs::create_dir_all(&base)?;
    let base = base.canonicalize()?;
    let logs = base.join("logs");
    fs::create_dir(&logs)?;
    eprintln!(
        "native static-dependency acceptance evidence: {}",
        base.display()
    );
    io::write_json_atomic(&base.join("reviewed-sdk.json"), &sdk)?;
    let cmake_version = static_acceptance_command(
        Command::new(&cmake_path)
            .arg("--version")
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&base),
        &logs,
        "cmake-version",
    )?;
    ensure!(
        String::from_utf8_lossy(&cmake_version.stdout)
            .lines()
            .next()
            == Some("cmake version 3.31.12"),
        "native acceptance requires exactly CMake 3.31.12"
    );
    let cmake_app = cmake_root
        .parent()
        .context("CMake bundle has no app directory")?;
    ensure!(
        cmake_app
            .file_name()
            .is_some_and(|name| name == "CMake.app"),
        "native acceptance requires the verified official CMake.app bundle"
    );
    static_acceptance_command(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(cmake_app)
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&base),
        &logs,
        "verify-cmake-bundle",
    )?;
    let cmake_sha256 = relship::source::file_digest(&cmake_path)?;
    let cmake_tree_sha256 = qualified::run::sdk_tree(&cmake_root)?;
    let outside_temp = tempfile::Builder::new()
        .prefix("relship-unbound-static-")
        .tempdir_in(
            base.parent()
                .context("acceptance directory has no parent")?,
        )?;
    let outside = outside_temp.path().canonicalize()?;
    ensure!(
        !outside.starts_with(&base)
            && !sdk.roots.keys().any(|root| outside.starts_with(root))
            && !outside.starts_with(&cmake_root),
        "fixture dependency must be outside every declared source/work/SDK/tool root"
    );
    fs::create_dir(outside.join("include"))?;
    fs::create_dir(outside.join("lib"))?;
    fs::write(
        outside.join("include/relship_answer.h"),
        "int relship_answer(void);\n",
    )?;
    fs::write(
        outside.join("answer.c"),
        "int relship_answer(void) { return 42; }\n",
    )?;
    static_acceptance_command(
        Command::new(&compiler)
            .args(["-arch", "arm64", "-isysroot", sysroot, "-c"])
            .arg(outside.join("answer.c"))
            .arg("-o")
            .arg(outside.join("answer.o"))
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&outside),
        &logs,
        "compile-outside-library",
    )?;
    let archive = outside.join("lib/librelship_answer.a");
    static_acceptance_command(
        Command::new(ar)
            .arg("rcs")
            .arg(&archive)
            .arg(outside.join("answer.o"))
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&outside),
        &logs,
        "archive-outside-library",
    )?;
    let source = base.join("source");
    let build = base.join("build");
    fs::create_dir(&source)?;
    fs::write(
        source.join("CMakeLists.txt"),
        r#"cmake_minimum_required(VERSION 3.20)
project(static_dependency_fixture VERSION 1.2.3 LANGUAGES C)
find_path(ANSWER_INCLUDE_DIR NAMES relship_answer.h HINTS "${ANSWER_PREFIX}/include" NO_DEFAULT_PATH REQUIRED)
find_library(ANSWER_LIBRARY NAMES relship_answer HINTS "${ANSWER_PREFIX}/lib" NO_DEFAULT_PATH REQUIRED)
add_executable(static-consumer main.c)
target_include_directories(static-consumer PRIVATE "${ANSWER_INCLUDE_DIR}")
target_link_libraries(static-consumer PRIVATE "${ANSWER_LIBRARY}")
"#,
    )?;
    fs::write(
        source.join("main.c"),
        r#"#include <stdio.h>
#include "relship_answer.h"

int main(void) {
  int answer = relship_answer();
  printf("answer=%d\n", answer);
  return answer == 42 ? 0 : 1;
}
"#,
    )?;
    let spec = cmake::Spec {
        version: "1.2.3".into(),
        configuration: "Release".into(),
        configure_preset: None,
        generator: Some("Unix Makefiles".into()),
        binary_targets: vec![cmake::BinaryTarget {
            binary: "static-consumer".into(),
            target: "static-consumer".into(),
        }],
        cache_variables: BTreeMap::new(),
    };
    cmake::write_query(&build)?;
    static_acceptance_command(
        Command::new(&cmake_path)
            .arg("-S")
            .arg(&source)
            .arg("-B")
            .arg(&build)
            .args([
                "-G",
                "Unix Makefiles",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DCMAKE_OSX_ARCHITECTURES=arm64",
            ])
            .arg(format!("-DCMAKE_C_COMPILER={compiler}"))
            .arg(format!("-DCMAKE_AR={ar}"))
            .arg(format!("-DCMAKE_MAKE_PROGRAM={make}"))
            .arg(format!("-DCMAKE_OSX_SYSROOT={sysroot}"))
            .arg(format!("-DANSWER_PREFIX={}", outside.display()))
            .args([
                "-DCMAKE_FIND_USE_PACKAGE_REGISTRY=OFF",
                "-DCMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY=OFF",
                "-DCMAKE_FIND_USE_SYSTEM_ENVIRONMENT_PATH=OFF",
                "-DCMAKE_FIND_USE_CMAKE_ENVIRONMENT_PATH=OFF",
                "-DCMAKE_FIND_USE_CMAKE_SYSTEM_PATH=OFF",
                "-DCMAKE_FIND_USE_INSTALL_PREFIX=OFF",
            ])
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&base),
        &logs,
        "configure",
    )?;
    let binary = build.join("static-consumer");
    let object = build.join("CMakeFiles/static-consumer.dir/main.c.o");
    ensure!(
        !binary.exists() && !object.exists(),
        "configure built the application"
    );
    let mut roots = vec![source.clone(), build.clone(), cmake_root.clone()];
    roots.extend(
        sdk.roots
            .keys()
            .chain(sdk.tool_sha256.keys())
            .map(PathBuf::from),
    );
    let rejection = cmake::validate_configured_inputs(&build, &spec, &roots, "macos", &[])
        .expect_err("unbound native header/static library must be rejected before building");
    let rejection = format!("{rejection:#}");
    ensure!(
        rejection.contains(outside.to_str().context("non-UTF8 outside prefix")?),
        "rejection did not identify the unbound dependency: {rejection}"
    );
    ensure!(
        !binary.exists() && !object.exists(),
        "rejected configure built the application"
    );
    // Isolate the archive boundary after proving the outside header is rejected.
    let mut header_only_roots = roots.clone();
    header_only_roots.push(outside.join("include"));
    let archive_rejection =
        cmake::validate_configured_inputs(&build, &spec, &header_only_roots, "macos", &[])
            .expect_err("an allowed header directory must not admit its sibling static archive");
    let archive_rejection = format!("{archive_rejection:#}");
    ensure!(
        archive_rejection.contains(archive.to_str().context("non-UTF8 archive path")?),
        "rejection did not identify the unbound static archive: {archive_rejection}"
    );
    ensure!(
        !binary.exists() && !object.exists(),
        "rejected archive selection built the application"
    );
    io::write_json_atomic(
        &base.join("unbound-rejection.json"),
        &json!({
            "header_error": rejection,
            "archive_error_with_header_allowed": archive_rejection,
            "binary_absent": true,
            "object_absent": true,
            "before_application_build": true
        }),
    )?;

    let outside_sha256 = qualified::run::sdk_tree(&outside)?;
    let mut bound_sdk = sdk.clone();
    bound_sdk.roots.insert(
        outside.to_str().context("non-UTF8 outside prefix")?.into(),
        outside_sha256.clone(),
    );
    bound_sdk.sdk_content_sha256 = NativeSdkExpectation::roots_digest(&bound_sdk.roots)?;
    bound_sdk.validate()?;
    io::write_json_atomic(&base.join("bound-sdk.json"), &bound_sdk)?;
    roots.push(outside.clone());
    let before = cmake::validate_configured_inputs(&build, &spec, &roots, "macos", &[])?;
    ensure!(
        before.paths.contains(
            outside
                .join("include")
                .to_str()
                .context("non-UTF8 include path")?
        )
    );
    ensure!(
        before
            .paths
            .contains(archive.to_str().context("non-UTF8 archive path")?)
    );
    io::write_json_atomic(&base.join("configured-inputs.json"), &before)?;
    static_acceptance_command(
        Command::new(&cmake_path)
            .arg("--build")
            .arg(&build)
            .args(["--config", "Release", "--target", "static-consumer"])
            .env_clear()
            .envs(&sdk.environment)
            .current_dir(&base),
        &logs,
        "build-bound-application",
    )?;
    let execution = static_acceptance_command(
        Command::new(&binary)
            .env_clear()
            .env("PATH", "")
            .current_dir(&base),
        &logs,
        "run-bound-application",
    )?;
    ensure!(
        execution.stdout == b"answer=42\n",
        "bound static dependency returned a different answer"
    );
    let witness = cmake::observe(&source, &build, &spec)?;
    ensure!(witness.cmake_version == "3.31.12" && witness.generator == "Unix Makefiles");
    let evidence = base.join("preserved-cmake");
    cmake::preserve_reply(&build, &evidence, &witness)?;
    ensure!(
        qualified::run::sdk_tree(&outside)? == outside_sha256,
        "application build changed the bound dependency tree"
    );
    fs::rename(&source, base.join("unavailable-source"))?;
    fs::rename(&build, base.join("unavailable-build"))?;
    fs::rename(&outside, base.join("unavailable-dependency"))?;
    ensure!(!source.exists() && !build.exists() && !outside.exists());
    let offline = cmake::validate_preserved_inputs(&evidence, &witness, &roots, "macos", &[])?;
    ensure!(
        offline == before,
        "offline preserved selection differs from configure-time selection"
    );
    io::write_json_atomic(&base.join("offline-inputs.json"), &offline)?;
    io::write_json_atomic(
        &base.join("acceptance.json"),
        &json!({
            "scope": "local native macOS ARM64 fixture: unbound host static dependency rejection before application build, explicitly pinned dependency acceptance, execution, and offline preserved input selection",
            "fixture": true,
            "remote_or_platform_qualification": false,
            "cmake_executable": cmake_path,
            "cmake_executable_sha256": cmake_sha256,
            "cmake_installation_root": cmake_root,
            "cmake_installation_sha256": cmake_tree_sha256,
            "compiler": compiler,
            "archiver": ar,
            "make": make,
            "original_sdk_content_sha256": sdk.sdk_content_sha256,
            "bound_sdk_content_sha256": bound_sdk.sdk_content_sha256,
            "outside_dependency_root": outside,
            "outside_dependency_sha256": outside_sha256,
            "allowed_roots": roots,
            "original_source_build_dependency_absent": true,
            "offline_selection_equal": true,
            "complete": true
        }),
    )?;
    eprintln!(
        "native static-dependency acceptance passed; evidence: {}",
        base.display()
    );
    Ok(())
}
