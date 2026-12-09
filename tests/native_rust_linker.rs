#![cfg(target_os = "macos")]

use relship::{
    compatibility::NativeSdkExpectation,
    qualified::toolchain::{native_rust_flags, native_selection},
};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn shell_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[test]
#[ignore = "requires the installed native Rust toolchain and macOS C compiler"]
fn native_rust_pins_target_build_script_and_proc_macro_links() {
    use std::os::unix::fs::PermissionsExt;

    let sysroot_output = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    assert!(sysroot_output.status.success());
    let sysroot = String::from_utf8(sysroot_output.stdout)
        .unwrap()
        .trim()
        .to_owned();
    let cargo = format!("{sysroot}/bin/cargo");
    let rustc = format!("{sysroot}/bin/rustc");
    let version = Command::new(&rustc).arg("-vV").output().unwrap();
    assert!(version.status.success());
    let version = String::from_utf8(version.stdout).unwrap();
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let linker = root.join("cc");
    let linker_log = root.join("linker.log");
    write(
        &linker,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' invocation \"$@\" >> {}\nexec /usr/bin/cc \"$@\"\n",
            shell_literal(linker_log.to_str().unwrap())
        ),
    );
    fs::set_permissions(&linker, fs::Permissions::from_mode(0o700)).unwrap();
    write(
        &root.join("Cargo.toml"),
        "[package]\nname='linker-evidence'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nmacro-evidence={path='macros'}\n",
    );
    write(
        &root.join("build.rs"),
        "fn main() { println!(\"cargo:rustc-env=BUILD_EVIDENCE=reviewed\"); }\n",
    );
    write(
        &root.join("src/main.rs"),
        "use macro_evidence::pass; fn main() { pass! { assert_eq!(env!(\"BUILD_EVIDENCE\"), \"reviewed\"); println!(\"reviewed linker evidence\"); } }\n",
    );
    write(
        &root.join("macros/Cargo.toml"),
        "[package]\nname='macro-evidence'\nversion='0.1.0'\nedition='2024'\n[lib]\nproc-macro=true\n",
    );
    write(
        &root.join("macros/src/lib.rs"),
        "use proc_macro::TokenStream; #[proc_macro] pub fn pass(tokens: TokenStream) -> TokenStream { tokens }\n",
    );
    write(
        &root.join(".cargo/config.toml"),
        &format!(
            "[target.{host}]\nlinker='/unreviewed/host-linker'\nrustflags=['-C', 'linker=/unreviewed/target-linker']\n"
        ),
    );
    let roots = BTreeMap::from([(sysroot, "1".repeat(64))]);
    let sdk = NativeSdkExpectation {
        sdk_id: "native-linker-regression".into(),
        sdk_version: "local-fixture".into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
        roots,
        environment: BTreeMap::from([("PATH".into(), "/usr/bin:/bin".into())]),
        tool_sha256: [cargo, rustc, linker.to_str().unwrap().into()]
            .into_iter()
            .map(|tool| (tool, "2".repeat(64)))
            .collect(),
    };
    let selected = native_selection(&sdk, "rust", host).unwrap();
    let flags =
        native_rust_flags("-C\u{1f}debuginfo=0", selected.linker.as_deref().unwrap()).unwrap();
    let output = Command::new(&selected.program)
        .args(["build", "--offline", "--target", host, "-vv"])
        .args(&selected.arguments)
        .current_dir(root)
        .env_clear()
        .envs(&selected.environment)
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .env("CARGO_HOME", root.join("cargo-home"))
        .env("HOME", root)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "native Cargo build failed:\n{stderr}"
    );
    let linker = selected.linker.as_deref().unwrap();
    for crate_name in ["build_script_build", "macro_evidence", "linker_evidence"] {
        let invocation = stderr
            .lines()
            .find(|line| {
                line.contains("Running `") && line.contains(&format!("--crate-name {crate_name} "))
            })
            .unwrap_or_else(|| panic!("missing {crate_name} compiler invocation:\n{stderr}"));
        assert!(
            invocation.contains("-C linker=") && invocation.contains(linker),
            "{crate_name} did not use the pinned linker: {invocation}"
        );
        assert!(!invocation.contains("/unreviewed/"), "{invocation}");
    }
    assert_eq!(
        fs::read_to_string(linker_log)
            .unwrap()
            .lines()
            .filter(|line| *line == "invocation")
            .count(),
        3,
        "the target, build script, and proc macro must each invoke the reviewed linker"
    );
    let executable = root.join("target").join(host).join("debug/linker-evidence");
    let output = Command::new(executable).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"reviewed linker evidence\n");
}
