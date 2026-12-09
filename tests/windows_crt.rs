use relship::{
    compatibility::{
        Architecture, BinaryObservation, NativeSdkExpectation, inspect_bytes,
        windows_crt::{
            self, LicensePin, RuntimeLibraryPin, WindowsRuntimeMode, WindowsRuntimePolicy,
        },
    },
    delivery::model::{PayloadEntry, PayloadManifest},
    source,
};
use std::{collections::BTreeMap, fs, path::Path};
use tempfile::TempDir;

fn p16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
fn p32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

// Minimal non-runnable PE fixtures. Normal and delay imports use separate
// descriptors so closure verification must cover both tables.
fn pe(arch: Architecture, normal: &[&str], delayed: &[&str]) -> Vec<u8> {
    let mut bytes = vec![0; 8192];
    bytes[..2].copy_from_slice(b"MZ");
    p32(&mut bytes, 0x3c, 0x80);
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    p16(
        &mut bytes,
        0x84,
        if arch == Architecture::X86_64 {
            0x8664
        } else {
            0xaa64
        },
    );
    p16(&mut bytes, 0x86, 1);
    p16(&mut bytes, 0x94, 240);
    p16(&mut bytes, 0x96, 0x2002);
    p16(&mut bytes, 0x98, 0x20b);
    p16(&mut bytes, 0x98 + 40, 6);
    p32(&mut bytes, 0x98 + 108, 16);
    p32(&mut bytes, 0x188 + 12, 0x1000);
    p32(&mut bytes, 0x188 + 16, 7680);
    p32(&mut bytes, 0x188 + 20, 512);
    let mut string_at = 0x1000usize;
    for (index, stride, table, names) in [(1, 20, 0x200, normal), (13, 32, 0x800, delayed)] {
        if names.is_empty() {
            continue;
        }
        p32(
            &mut bytes,
            0x98 + 112 + index * 8,
            (table - 512 + 0x1000) as u32,
        );
        p32(
            &mut bytes,
            0x98 + 116 + index * 8,
            ((names.len() + 1) * stride) as u32,
        );
        for (offset, name) in names.iter().enumerate() {
            let descriptor = table + offset * stride;
            if index == 13 {
                p32(&mut bytes, descriptor, 1);
            }
            p32(
                &mut bytes,
                descriptor + if index == 13 { 4 } else { 12 },
                (string_at - 512 + 0x1000) as u32,
            );
            bytes[string_at..string_at + name.len()].copy_from_slice(name.as_bytes());
            string_at += name.len() + 1;
        }
    }
    bytes
}

struct Fixture {
    temp: TempDir,
    sdk: NativeSdkExpectation,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("sdk");
        fs::create_dir_all(root.join("redist")).unwrap();
        fs::write(
            root.join("license.txt"),
            b"Explicit test redistributable license input",
        )
        .unwrap();
        let roots = BTreeMap::from([(root.to_str().unwrap().to_owned(), "a".repeat(64))]);
        let sdk = NativeSdkExpectation {
            sdk_id: "fixture-sdk".into(),
            sdk_version: "1".into(),
            sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
            roots,
            environment: BTreeMap::new(),
            tool_sha256: BTreeMap::from([(
                root.join("cl.exe").to_str().unwrap().into(),
                "b".repeat(64),
            )]),
        };
        Self { temp, sdk }
    }
    fn root(&self) -> std::path::PathBuf {
        self.temp.path().join("sdk")
    }
    fn library(&self, name: &str, normal: &[&str], delayed: &[&str]) {
        fs::write(
            self.root().join("redist").join(name),
            pe(Architecture::X86_64, normal, delayed),
        )
        .unwrap();
    }
    fn policy(&self, mode: WindowsRuntimeMode) -> WindowsRuntimePolicy {
        windows_crt::inspect_runtime(
            Architecture::X86_64,
            &self.sdk,
            &[self.root().join("redist")],
            &[self.root().join("license.txt")],
            mode,
        )
        .unwrap()
    }
    fn payload(&self, program: &[u8]) -> std::path::PathBuf {
        let root = self.temp.path().join("payload");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("demo.exe"), program).unwrap();
        root
    }
}
fn observe(bytes: &[u8]) -> BinaryObservation {
    inspect_bytes(bytes, "windows", Architecture::X86_64).unwrap()
}
fn contents(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .replace('\\', "/"),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}
fn manifest(contents: &BTreeMap<String, Vec<u8>>) -> PayloadManifest {
    contents
        .iter()
        .map(|(name, bytes)| {
            (
                name.clone(),
                PayloadEntry {
                    size: bytes.len() as u64,
                    sha256: source::digest(bytes),
                    mode: 0o644,
                },
            )
        })
        .collect()
}

#[test]
fn dynamic_delivery_selects_transitive_and_delay_imports_and_verifies_offline() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["KERNEL32.dll"], &["ucrtbase.dll"]);
    fixture.library(
        "ucrtbase.dll",
        &["api-ms-win-core-synch-l1-2-0.dll", "ntdll.dll"],
        &[],
    );
    fixture.library("msvcp140.dll", &["vcruntime140.dll"], &[]);
    let program = pe(
        Architecture::X86_64,
        &["kernel32.dll"],
        &["VCRUNTIME140.dll"],
    );
    let primary = [observe(&program)];
    let policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let payload = fixture.payload(&program);
    let staged = windows_crt::stage(&policy, &fixture.sdk, &primary, &payload).unwrap();
    assert_eq!(
        staged
            .libraries
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["ucrtbase.dll", "vcruntime140.dll"]
    );
    assert!(!payload.join("msvcp140.dll").exists());
    assert_eq!(staged.licenses.len(), 1);
    let contents = contents(&payload);
    let files = manifest(&contents);
    fs::remove_dir_all(fixture.root()).unwrap();
    assert_eq!(
        windows_crt::verify(&policy, &primary, &files, &contents).unwrap(),
        staged
    );
}

#[test]
fn static_and_follow_project_accept_system_only_executables() {
    let program = pe(Architecture::X86_64, &["KERNEL32.dll", "bcrypt.dll"], &[]);
    let primary = [observe(&program)];
    let bytes = BTreeMap::from([("demo.exe".into(), program)]);
    for mode in [
        WindowsRuntimeMode::Static,
        WindowsRuntimeMode::FollowProject,
    ] {
        let policy = WindowsRuntimePolicy {
            mode,
            ..Default::default()
        };
        assert!(
            windows_crt::verify(&policy, &primary, &manifest(&bytes), &bytes)
                .unwrap()
                .libraries
                .is_empty()
        );
    }
    let policy = WindowsRuntimePolicy {
        mode: WindowsRuntimeMode::Dynamic,
        ..Default::default()
    };
    assert!(
        windows_crt::verify(&policy, &primary, &manifest(&bytes), &bytes)
            .unwrap()
            .libraries
            .is_empty()
    );
}

#[test]
fn exact_sdk_file_roots_bind_runtime_inputs_without_authorizing_siblings() {
    let mut fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let compiler = fixture.root().join("cl.exe");
    fs::write(&compiler, b"fixture compiler bytes").unwrap();
    fixture.sdk.tool_sha256.insert(
        compiler.to_str().unwrap().into(),
        source::file_digest(&compiler).unwrap(),
    );
    fixture.sdk.roots = policy
        .libraries
        .iter()
        .map(|pin| pin.source.clone())
        .chain(policy.licenses.iter().map(|pin| pin.source.clone()))
        .chain([compiler.to_str().unwrap().into()])
        .map(|path| {
            let hash = relship::qualified::run::sdk_tree(Path::new(&path)).unwrap();
            (path, hash)
        })
        .collect();
    fixture.sdk.sdk_content_sha256 =
        NativeSdkExpectation::roots_digest(&fixture.sdk.roots).unwrap();
    policy.validate(&fixture.sdk).unwrap();
    let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
    let payload = fixture.payload(&program);
    let witness =
        windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).unwrap();
    assert_eq!(witness.libraries.len(), 1);
    assert_eq!(witness.licenses.len(), 1);
    fixture.library("msvcp140.dll", &["kernel32.dll"], &[]);
    let mut sibling = policy.clone();
    sibling.libraries[0].filename = "msvcp140.dll".into();
    sibling.libraries[0].source = fixture
        .root()
        .join("redist/msvcp140.dll")
        .to_str()
        .unwrap()
        .into();
    sibling.libraries[0].sha256 =
        source::file_digest(Path::new(&sibling.libraries[0].source)).unwrap();
    assert!(sibling.validate(&fixture.sdk).is_err());
}

#[test]
fn static_delivery_can_reuse_a_shared_sdk_provider_allowlist_without_copying_dlls() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let mut policy = fixture.policy(WindowsRuntimeMode::FollowProject);
    policy.mode = WindowsRuntimeMode::Static;
    let program = pe(Architecture::X86_64, &["kernel32.dll"], &[]);
    let primary = [observe(&program)];
    let payload = fixture.payload(&program);
    let witness = windows_crt::stage(&policy, &fixture.sdk, &primary, &payload).unwrap();
    assert!(witness.libraries.is_empty());
    assert!(!payload.join("vcruntime140.dll").exists());
    let contents = contents(&payload);
    assert_eq!(
        windows_crt::verify(&policy, &primary, &manifest(&contents), &contents).unwrap(),
        witness
    );
}

#[test]
fn aarch64_provider_delivery_preserves_the_target_architecture() {
    let fixture = Fixture::new();
    let program = pe(Architecture::Aarch64, &["vcruntime140.dll"], &[]);
    fs::write(
        fixture.root().join("redist/vcruntime140.dll"),
        pe(Architecture::Aarch64, &["kernel32.dll"], &[]),
    )
    .unwrap();
    let policy = windows_crt::inspect_runtime(
        Architecture::Aarch64,
        &fixture.sdk,
        &[fixture.root().join("redist")],
        &[fixture.root().join("license.txt")],
        WindowsRuntimeMode::Dynamic,
    )
    .unwrap();
    let primary = [inspect_bytes(&program, "windows", Architecture::Aarch64).unwrap()];
    let payload = fixture.payload(&program);
    let witness = windows_crt::stage(&policy, &fixture.sdk, &primary, &payload).unwrap();
    assert_eq!(
        witness.libraries["vcruntime140.dll"].arch,
        Architecture::Aarch64
    );
    let contents = contents(&payload);
    assert_eq!(
        windows_crt::verify(&policy, &primary, &manifest(&contents), &contents).unwrap(),
        witness
    );
}

#[test]
fn executable_pe_images_cannot_be_used_as_dll_providers() {
    let fixture = Fixture::new();
    let mut bytes = pe(Architecture::X86_64, &["kernel32.dll"], &[]);
    p16(&mut bytes, 0x96, 2);
    fs::write(fixture.root().join("redist/vcruntime140.dll"), bytes).unwrap();
    assert!(
        windows_crt::inspect_runtime(
            Architecture::X86_64,
            &fixture.sdk,
            &[fixture.root().join("redist")],
            &[fixture.root().join("license.txt")],
            WindowsRuntimeMode::Dynamic
        )
        .is_err()
    );
}

#[test]
fn static_policy_rejects_crt_contracts_and_debug_imports() {
    for dependency in [
        "vcruntime140.dll",
        "ucrtbase.dll",
        "msvcrt.dll",
        "api-ms-win-crt-runtime-l1-1-0.dll",
        "vcruntime140d.dll",
        "ucrtbased.dll",
    ] {
        let program = pe(Architecture::X86_64, &[], &[dependency]);
        let primary = [observe(&program)];
        let bytes = BTreeMap::from([("demo.exe".into(), program)]);
        let policy = WindowsRuntimePolicy {
            mode: WindowsRuntimeMode::Static,
            ..Default::default()
        };
        assert!(
            windows_crt::verify(&policy, &primary, &manifest(&bytes), &bytes).is_err(),
            "{dependency}"
        );
    }
}

#[test]
fn missing_unknown_and_debug_transitive_imports_fail_before_payload_writes() {
    for dependency in ["ucrtbase.dll", "thirdparty.dll", "vcruntime140d.dll"] {
        let fixture = Fixture::new();
        fixture.library("vcruntime140.dll", &[], &[dependency]);
        let source = fixture.root().join("redist/vcruntime140.dll");
        let policy = WindowsRuntimePolicy {
            mode: WindowsRuntimeMode::Dynamic,
            libraries: vec![RuntimeLibraryPin {
                filename: "vcruntime140.dll".into(),
                source: source.to_str().unwrap().into(),
                sha256: source::file_digest(&source).unwrap(),
                arch: Architecture::X86_64,
            }],
            licenses: vec![LicensePin {
                source: fixture.root().join("license.txt").to_str().unwrap().into(),
                sha256: source::file_digest(&fixture.root().join("license.txt")).unwrap(),
                destination: "licenses/runtime.txt".into(),
            }],
        };
        let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
        let payload = fixture.payload(&program);
        assert!(
            windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err(),
            "{dependency}"
        );
        assert_eq!(fs::read_dir(payload).unwrap().count(), 1);
    }
}

#[test]
fn changed_provider_and_license_bytes_are_rejected_before_staging() {
    for license in [false, true] {
        let fixture = Fixture::new();
        fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
        let policy = fixture.policy(WindowsRuntimeMode::Dynamic);
        let path = if license {
            fixture.root().join("license.txt")
        } else {
            fixture.root().join("redist/vcruntime140.dll")
        };
        fs::write(path, b"changed").unwrap();
        let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
        let payload = fixture.payload(&program);
        assert!(windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err());
        assert_eq!(fs::read_dir(payload).unwrap().count(), 1);
    }
}

#[test]
fn offline_verification_rejects_extra_nested_case_aliased_and_changed_dlls() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    fixture.library("msvcp140.dll", &["kernel32.dll"], &[]);
    let policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
    let primary = [observe(&program)];
    let payload = fixture.payload(&program);
    windows_crt::stage(&policy, &fixture.sdk, &primary, &payload).unwrap();
    let base = contents(&payload);
    for extra in [
        "msvcp140.dll",
        "unknown.dll",
        "sub/vcruntime140.dll",
        "VCRUNTIME140.dll",
    ] {
        let mut contents = base.clone();
        contents.insert(
            extra.into(),
            pe(Architecture::X86_64, &["kernel32.dll"], &[]),
        );
        assert!(
            windows_crt::verify(&policy, &primary, &manifest(&contents), &contents).is_err(),
            "{extra}"
        );
    }
    let mut changed = base;
    changed.get_mut("vcruntime140.dll").unwrap()[8000] = 1;
    assert!(windows_crt::verify(&policy, &primary, &manifest(&changed), &changed).is_err());
}

#[test]
fn offline_verification_rejects_missing_changed_licenses_and_partial_contents() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
    let primary = [observe(&program)];
    let payload = fixture.payload(&program);
    windows_crt::stage(&policy, &fixture.sdk, &primary, &payload).unwrap();
    let base = contents(&payload);
    for replacement in [None, Some(b"different license".to_vec())] {
        let mut bytes = base.clone();
        let destination = &policy.licenses[0].destination;
        if let Some(replacement) = replacement {
            bytes.insert(destination.clone(), replacement);
        } else {
            bytes.remove(destination);
        }
        assert!(windows_crt::verify(&policy, &primary, &manifest(&bytes), &bytes).is_err());
    }
    let mut partial = base.clone();
    partial.remove("demo.exe");
    assert!(windows_crt::verify(&policy, &primary, &manifest(&base), &partial).is_ok());
    partial.remove("vcruntime140.dll");
    assert!(windows_crt::verify(&policy, &primary, &manifest(&base), &partial).is_err());
}

#[test]
fn curation_requires_explicit_licenses_and_rejects_duplicate_and_wrong_arch_providers() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let dirs = [fixture.root().join("redist")];
    assert!(
        windows_crt::inspect_runtime(
            Architecture::X86_64,
            &fixture.sdk,
            &dirs,
            &[],
            WindowsRuntimeMode::Dynamic
        )
        .is_err()
    );
    let licenses = [fixture.root().join("license.txt")];
    assert!(
        windows_crt::inspect_runtime(
            Architecture::Aarch64,
            &fixture.sdk,
            &dirs,
            &licenses,
            WindowsRuntimeMode::Dynamic
        )
        .is_err()
    );
    let mut policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    policy.libraries.push(policy.libraries[0].clone());
    assert!(policy.validate(&fixture.sdk).is_err());
    assert!(
        windows_crt::inspect_runtime(
            Architecture::X86_64,
            &fixture.sdk,
            &[dirs[0].clone(), dirs[0].clone()],
            &licenses,
            WindowsRuntimeMode::Dynamic
        )
        .is_err()
    );
}

#[test]
fn policy_validation_is_portable_and_rejects_sidepaths_and_system_directories() {
    let roots = BTreeMap::from([("C:\\SDK".into(), "a".repeat(64))]);
    let sdk = NativeSdkExpectation {
        sdk_id: "windows-sdk".into(),
        sdk_version: "1".into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
        roots,
        environment: BTreeMap::new(),
        tool_sha256: BTreeMap::from([("C:\\SDK\\cl.exe".into(), "b".repeat(64))]),
    };
    let policy = WindowsRuntimePolicy {
        mode: WindowsRuntimeMode::Dynamic,
        libraries: vec![RuntimeLibraryPin {
            filename: "vcruntime140.dll".into(),
            source: "C:\\SDK\\redist\\VCRUNTIME140.dll".into(),
            sha256: "c".repeat(64),
            arch: Architecture::X86_64,
        }],
        licenses: vec![LicensePin {
            source: "C:\\SDK\\license.txt".into(),
            sha256: "d".repeat(64),
            destination: "licenses/windows-runtime/license.txt".into(),
        }],
    };
    policy.validate(&sdk).unwrap();
    for source in [
        "C:\\SDK-extra\\vcruntime140.dll",
        "C:\\SDK\\..\\vcruntime140.dll",
        "C:\\SDK\\System32\\vcruntime140.dll",
        "C:\\SDK\\redist\\other.dll",
        "\\\\server\\SDK\\vcruntime140.dll",
        "C:\\SDK\\redist/vcruntime140.dll",
    ] {
        let mut changed = policy.clone();
        changed.libraries[0].source = source.into();
        assert!(changed.validate(&sdk).is_err(), "{source}");
    }
    let mut json = serde_json::to_value(policy).unwrap();
    json["search-path"] = serde_json::json!(["C:\\Windows\\System32"]);
    assert!(serde_json::from_value::<WindowsRuntimePolicy>(json).is_err());
}

#[test]
fn wrong_arch_provider_bytes_and_payload_name_collisions_fail() {
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let mut policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let path = fixture.root().join("redist/vcruntime140.dll");
    fs::write(&path, pe(Architecture::Aarch64, &["kernel32.dll"], &[])).unwrap();
    policy.libraries[0].sha256 = source::file_digest(&path).unwrap();
    let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
    let payload = fixture.payload(&program);
    assert!(windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err());
    fs::write(&path, pe(Architecture::X86_64, &["kernel32.dll"], &[])).unwrap();
    policy.libraries[0].sha256 = source::file_digest(&path).unwrap();
    fs::write(
        payload.join("VCRUNTIME140.dll"),
        b"unverified existing asset",
    )
    .unwrap();
    assert!(windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err());
}

#[cfg(unix)]
#[test]
fn staging_rejects_provider_symlinks_and_symlinked_ancestors() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    fixture.library("vcruntime140.dll", &["kernel32.dll"], &[]);
    let mut policy = fixture.policy(WindowsRuntimeMode::Dynamic);
    let original = fixture.root().join("redist/vcruntime140.dll");
    let link = fixture.root().join("vcruntime140.dll");
    symlink(&original, &link).unwrap();
    policy.libraries[0].source = link.to_str().unwrap().into();
    let program = pe(Architecture::X86_64, &["vcruntime140.dll"], &[]);
    let payload = fixture.payload(&program);
    assert!(windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err());
    let directory_link = fixture.root().join("linked");
    symlink(fixture.root().join("redist"), &directory_link).unwrap();
    policy.libraries[0].source = directory_link
        .join("vcruntime140.dll")
        .to_str()
        .unwrap()
        .into();
    assert!(windows_crt::stage(&policy, &fixture.sdk, &[observe(&program)], &payload).is_err());
}
