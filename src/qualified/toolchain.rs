use crate::compatibility::NativeSdkExpectation;
use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeToolchain {
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub probes: Vec<(String, Vec<String>)>,
    pub linker: Option<String>,
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

fn tool_name(path: &str) -> String {
    let name = basename(path).to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).into()
}

fn unique_tool(sdk: &NativeSdkExpectation, name: &str) -> Result<String> {
    let paths = sdk
        .tool_sha256
        .keys()
        .filter(|path| tool_name(path) == name)
        .collect::<Vec<_>>();
    ensure!(
        paths.len() == 1,
        "native {name} requires exactly one pinned {name} executable; found {}",
        paths.len()
    );
    Ok(paths[0].clone())
}

// SDK paths belong to the target OS, which can differ from the planning host.
fn portable_key(path: &str) -> String {
    let key = path.replace('\\', "/");
    if key.as_bytes().get(1) == Some(&b':') {
        key.to_ascii_lowercase()
    } else {
        key
    }
}

/// Select the Rust linker driver from reviewed executable pins.
pub fn native_rust_linker(sdk: &NativeSdkExpectation, compiler_target: &str) -> Result<String> {
    sdk.validate()?;
    let windows = match compiler_target {
        "aarch64-apple-darwin" | "x86_64-apple-darwin" => false,
        "aarch64-pc-windows-msvc" | "x86_64-pc-windows-msvc" => true,
        _ => bail!("unsupported native Rust linker target: {compiler_target}"),
    };
    let linkers = sdk
        .tool_sha256
        .keys()
        .filter(|path| {
            if windows {
                basename(path).eq_ignore_ascii_case("link.exe")
            } else {
                matches!(tool_name(path).as_str(), "clang" | "gcc" | "cc")
            }
        })
        .filter(|path| {
            windows
                || sdk
                    .environment
                    .get("CC")
                    .is_none_or(|cc| portable_key(path) == portable_key(cc))
        })
        .collect::<Vec<_>>();
    ensure!(
        linkers.len() == 1,
        "native Rust requires exactly one pinned {}{}; found {}",
        if windows {
            "link.exe linker"
        } else {
            "C linker driver (clang, gcc, or cc)"
        },
        if windows {
            ""
        } else if sdk.environment.contains_key("CC") {
            " matching the reviewed absolute CC path"
        } else {
            "; set the reviewed absolute CC path to resolve multiple drivers"
        },
        linkers.len()
    );
    Ok(linkers[0].clone())
}

/// Preserve catalog flags while keeping the linker choice under SDK selection.
pub fn native_rust_flags(encoded: &str, linker: &str) -> Result<String> {
    let mut codegen = false;
    for flag in encoded.split('\u{1f}') {
        let option = if codegen {
            codegen = false;
            Some(flag)
        } else if matches!(flag, "-C" | "--codegen") {
            codegen = true;
            None
        } else {
            flag.strip_prefix("-C")
                .or_else(|| flag.strip_prefix("--codegen="))
        };
        if let Some(option) = option {
            let name = option.trim_start().split('=').next().unwrap_or("");
            ensure!(
                name != "linker" && !name.starts_with("linker-"),
                "native Rust flags must not override the pinned SDK linker"
            );
        }
    }
    ensure!(
        !codegen,
        "native Rust flags contain an incomplete codegen option"
    );
    Ok(if encoded.is_empty() {
        format!("-C\u{1f}linker={linker}")
    } else {
        format!("{encoded}\u{1f}-C\u{1f}linker={linker}")
    })
}

/// Bind CMake's C compiler and generator backend to reviewed executable pins.
pub fn native_cmake_tools(sdk: &NativeSdkExpectation, generator: &str) -> Result<(String, String)> {
    sdk.validate()?;
    let backend_names: &[&str] = match generator {
        "Ninja" | "Ninja Multi-Config" => &["ninja"],
        "Unix Makefiles" => &["make", "gmake"],
        "NMake Makefiles" => &["nmake.exe"],
        _ => bail!("native CMake generator {generator:?} has no supported pinned native backend"),
    };
    let backends = sdk
        .tool_sha256
        .keys()
        .filter(|path| {
            if generator == "NMake Makefiles" {
                basename(path).eq_ignore_ascii_case("nmake.exe")
            } else {
                backend_names.contains(&tool_name(path).as_str())
            }
        })
        .collect::<Vec<_>>();
    ensure!(
        backends.len() == 1,
        "native CMake generator {generator:?} requires exactly one pinned native backend ({}); found {}",
        backend_names.join(" or "),
        backends.len()
    );
    let eligible = |path: &str| {
        matches!(tool_name(path).as_str(), "clang" | "gcc" | "cc")
            || basename(path).eq_ignore_ascii_case("cl.exe")
    };
    let compilers = sdk
        .tool_sha256
        .keys()
        .filter(|path| eligible(path))
        .filter(|path| {
            sdk.environment
                .get("CC")
                .is_none_or(|cc| portable_key(path) == portable_key(cc))
        })
        .collect::<Vec<_>>();
    ensure!(
        compilers.len() == 1,
        "native CMake requires exactly one pinned C compiler (clang, gcc, cc, or cl.exe){}; found {}",
        if sdk.environment.contains_key("CC") {
            " matching the reviewed absolute CC path"
        } else {
            "; set the reviewed absolute CC path to resolve multiple compilers"
        },
        compilers.len()
    );
    Ok((compilers[0].clone(), backends[0].clone()))
}

fn parent(path: &str) -> Result<&str> {
    let separator = path
        .rfind(['/', '\\'])
        .context("native tool has no parent")?;
    ensure!(
        separator > 0,
        "native toolchain prefix must not be the filesystem root"
    );
    Ok(&path[..separator])
}

fn prefix(program: &str) -> Result<&str> {
    let bin = parent(program)?;
    ensure!(
        basename(bin).eq_ignore_ascii_case("bin"),
        "native tool must be installed in a toolchain bin directory: {program}"
    );
    let prefix = parent(bin)?;
    ensure!(
        !prefix.ends_with(':'),
        "native toolchain prefix must not be the filesystem root"
    );
    Ok(prefix)
}

fn child(prefix: &str, relative: &str) -> String {
    let separator = if prefix.contains('\\') { '\\' } else { '/' };
    format!(
        "{prefix}{separator}{}",
        relative.replace('/', &separator.to_string())
    )
}

fn covered(sdk: &NativeSdkExpectation, path: &str) -> bool {
    let path = portable_key(path);
    sdk.roots.keys().any(|root| {
        let root = portable_key(root);
        path == root
            || path
                .strip_prefix(root.trim_end_matches('/'))
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn rust_libraries(prefix: &str, target: &str) -> Result<String> {
    ensure!(
        !target.is_empty()
            && target
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "native Rust compiler target must be a normalized target triple"
    );
    Ok(child(prefix, &format!("lib/rustlib/{target}/lib")))
}

/// Select pinned native executables without consulting PATH or the local filesystem.
/// Call `validate_native_filesystem` on the native worker before execution.
pub fn native_selection(
    sdk: &NativeSdkExpectation,
    kind: &str,
    compiler_target: &str,
) -> Result<NativeToolchain> {
    sdk.validate()?;
    let mut environment = sdk.environment.clone();
    let mut arguments = Vec::new();
    let mut linker = None;
    let (program, probes) = match kind {
        "rust" => {
            let cargo = unique_tool(sdk, "cargo")?;
            let rustc = unique_tool(sdk, "rustc")?;
            let root = prefix(&cargo)?;
            ensure!(
                portable_key(root) == portable_key(prefix(&rustc)?),
                "native cargo and rustc must belong to the same pinned toolchain prefix"
            );
            let libraries = rust_libraries(root, compiler_target)?;
            ensure!(
                covered(sdk, root) && covered(sdk, &libraries),
                "native Rust SDK roots must cover the toolchain prefix and target libraries: {libraries}"
            );
            let selected_linker = native_rust_linker(sdk, compiler_target)?;
            arguments.extend([
                "--config".into(),
                format!(
                    "target.{compiler_target}.linker={}",
                    toml::Value::String(selected_linker.clone())
                ),
            ]);
            environment.insert(
                format!(
                    "CARGO_TARGET_{}_LINKER",
                    compiler_target.to_ascii_uppercase().replace('-', "_")
                ),
                selected_linker.clone(),
            );
            environment.insert(
                "CARGO_ENCODED_RUSTFLAGS".into(),
                native_rust_flags("", &selected_linker)?,
            );
            linker = Some(selected_linker);
            environment.insert("RUSTC".into(), rustc.clone());
            (
                cargo.clone(),
                vec![
                    (cargo, vec!["--version".into()]),
                    (rustc, vec!["-vV".into()]),
                ],
            )
        }
        "go" => {
            let go = unique_tool(sdk, "go")?;
            let root = prefix(&go)?;
            ensure!(
                covered(sdk, root)
                    && covered(sdk, &child(root, "src"))
                    && covered(sdk, &child(root, "pkg")),
                "native Go SDK roots must cover the toolchain prefix, src, and pkg directories"
            );
            environment.extend([
                ("GOROOT".into(), root.into()),
                ("GOTOOLCHAIN".into(), "local".into()),
                ("CGO_ENABLED".into(), "0".into()),
            ]);
            (go.clone(), vec![(go, vec!["version".into()])])
        }
        _ => bail!("unsupported native toolchain kind: {kind}"),
    };
    Ok(NativeToolchain {
        program,
        arguments,
        environment,
        probes,
        linker,
    })
}

/// Check the selected closure on its actual worker, after SDK identity verification.
/// This check is deliberately separate from offline selection and plan verification.
pub fn validate_native_filesystem(
    toolchain: &NativeToolchain,
    kind: &str,
    compiler_target: &str,
) -> Result<()> {
    for (program, _) in &toolchain.probes {
        ensure!(
            Path::new(program).is_file(),
            "pinned native executable is not a regular file: {program}"
        );
    }
    if let Some(linker) = &toolchain.linker {
        ensure!(
            Path::new(linker).is_file(),
            "pinned native linker is not a regular file: {linker}"
        );
    }
    let root = prefix(&toolchain.program)?;
    let directories = match kind {
        "rust" => vec![rust_libraries(root, compiler_target)?],
        "go" => vec![child(root, "src"), child(root, "pkg")],
        _ => bail!("unsupported native toolchain kind: {kind}"),
    };
    for directory in directories {
        ensure!(
            Path::new(&directory).is_dir(),
            "pinned native toolchain closure directory is missing: {directory}"
        );
    }
    Ok(())
}

/// Require native Rust host links to use the same triple as the target linker pin.
pub fn validate_native_host(program: &str, output: &str, compiler_target: &str) -> Result<()> {
    if tool_name(program) != "rustc" {
        return Ok(());
    }
    ensure!(
        !compiler_target.is_empty() && !output.contains('\0'),
        "native Rust host probe requires a target triple and valid compiler output"
    );
    let hosts = output
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_some_and(|(name, _)| name.trim() == "host")
        })
        .collect::<Vec<_>>();
    ensure!(
        hosts.len() == 1 && hosts[0] == format!("host: {compiler_target}"),
        "native Rust compiler host must exactly match target {compiler_target}; observed host fields: {hosts:?}"
    );
    Ok(())
}

pub fn validate_version(tool: &str, output: &str) -> Result<()> {
    let name = tool_name(tool);
    let version = match name.as_str() {
        "cargo" | "rustc" => "1.96.0",
        "go" => "1.27.4",
        _ => bail!("unsupported native version probe tool: {tool}"),
    };
    validate_requested_version(tool, output, version)
}

/// Validate the full saved observation, including Rust's native host identity.
pub fn validate_native_compiler(tool: &str, output: &str, target: &str) -> Result<()> {
    let version = match tool_name(tool).as_str() {
        "cargo" | "rustc" => "1.96.0",
        "go" => "1.27.4",
        _ => bail!("unsupported native version probe tool: {tool}"),
    };
    validate_native_compiler_version(tool, output, target, version)
}

/// Validate a compiler against the version frozen in the environment lock.
pub fn validate_native_compiler_version(
    tool: &str,
    output: &str,
    target: &str,
    expected: &str,
) -> Result<()> {
    validate_native_host(tool, output, target)?;
    let version = if tool_name(tool) == "rustc" {
        output.lines().next().unwrap_or("")
    } else {
        output
    };
    validate_requested_version(tool, version, expected)
}

/// Check an exact configured version without accepting toolchain substitutions.
pub fn validate_requested_version(tool: &str, output: &str, version: &str) -> Result<()> {
    let parsed = semver::Version::parse(version)
        .context("compiler version must be an exact major.minor.patch release")?;
    ensure!(
        parsed.pre.is_empty() && parsed.build.is_empty() && parsed.to_string() == version,
        "compiler version must be an exact major.minor.patch release"
    );
    let name = tool_name(tool);
    ensure!(
        matches!(name.as_str(), "cargo" | "rustc" | "go"),
        "unsupported native version probe tool: {tool}"
    );
    let expected = if name == "go" {
        format!("go{version}")
    } else {
        version.into()
    };
    let output = output.trim();
    ensure!(
        !output.is_empty() && !output.contains(['\n', '\r', '\0']),
        "native {name} version probe must return one nonempty line"
    );
    let mut words = output.split_whitespace();
    let found = if name == "go" {
        ensure!(
            words.next() == Some("go") && words.next() == Some("version"),
            "native Go version probe has an unexpected format"
        );
        words.next()
    } else {
        ensure!(
            words.next() == Some(name.as_str()),
            "native {name} version probe has an unexpected tool name"
        );
        words.next()
    };
    ensure!(
        found == Some(expected.as_str()),
        "native {name} requires version {expected}; observed {}",
        found.unwrap_or("<missing>")
    );
    Ok(())
}
