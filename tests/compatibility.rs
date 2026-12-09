use relship::compatibility::{
    self, Architecture, BinaryObservation, ContainerImageObservation, ContainerRequest,
    Environment, HostIdentity, NativeSdkExpectation, NativeSdkObservation, Profile, ReadOnlyMount,
    RequiredVersion,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
fn p16(b: &mut [u8], at: usize, value: u16) {
    b[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
fn p32(b: &mut [u8], at: usize, value: u32) {
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn p64(b: &mut [u8], at: usize, value: u64) {
    b[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn elf(
    arch: Architecture,
    needed: &[&str],
    required: Option<&str>,
    provided: Option<&str>,
    interpreter: Option<&str>,
) -> Vec<u8> {
    let mut b = vec![0; 2048];
    b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    p16(&mut b, 16, 3);
    p16(
        &mut b,
        18,
        if arch == Architecture::X86_64 {
            62
        } else {
            183
        },
    );
    p32(&mut b, 20, 1);
    p64(&mut b, 32, 64);
    p16(&mut b, 52, 64);
    p16(&mut b, 54, 56);
    p16(&mut b, 56, if interpreter.is_some() { 3 } else { 2 });
    p32(&mut b, 64, 1);
    p64(&mut b, 64 + 16, 0x400000);
    p64(&mut b, 64 + 32, 2048);
    p64(&mut b, 64 + 40, 2048);
    p32(&mut b, 120, 2);
    p64(&mut b, 128, 0x200);
    p64(&mut b, 136, 0x400200);
    if let Some(s) = interpreter {
        p32(&mut b, 176, 3);
        p64(&mut b, 184, 0x180);
        p64(&mut b, 208, (s.len() + 1) as u64);
        b[0x180..0x180 + s.len()].copy_from_slice(s.as_bytes());
    }
    let mut strings = vec![0];
    let mut add = |s: &str| {
        let at = strings.len();
        strings.extend(s.as_bytes());
        strings.push(0);
        at as u64
    };
    let mut entries = vec![(5, 0x400400)];
    for s in needed {
        entries.push((1, add(s)));
    }
    if let Some(s) = required {
        let lib = add(needed.first().unwrap());
        let name = add(s);
        p16(&mut b, 0x500, 1);
        p16(&mut b, 0x502, 1);
        p32(&mut b, 0x504, lib as u32);
        p32(&mut b, 0x508, 16);
        p32(&mut b, 0x518, name as u32);
        entries.extend([(0x6ffffffe, 0x400500), (0x6fffffff, 1)]);
    }
    if let Some(s) = provided {
        let name = add(s);
        p16(&mut b, 0x580, 1);
        p16(&mut b, 0x586, 1);
        p32(&mut b, 0x58c, 20);
        p32(&mut b, 0x594, name as u32);
        entries.extend([(0x6ffffffc, 0x400580), (0x6ffffffd, 1)]);
    }
    entries.push((10, strings.len() as u64));
    entries.push((0, 0));
    b[0x400..0x400 + strings.len()].copy_from_slice(&strings);
    p64(&mut b, 152, (entries.len() * 16) as u64);
    for (i, (tag, value)) in entries.into_iter().enumerate() {
        p64(&mut b, 0x200 + i * 16, tag);
        p64(&mut b, 0x208 + i * 16, value);
    }
    b
}
fn observe(b: &[u8]) -> BinaryObservation {
    compatibility::inspect_bytes(b, "linux", Architecture::X86_64).unwrap()
}
#[test]
fn elf_uses_required_version_tables_and_numeric_order() {
    let mut b = elf(
        Architecture::X86_64,
        &["libc.so.6"],
        Some("GLIBC_2.9"),
        None,
        Some("/lib64/ld-linux-x86-64.so.2"),
    );
    b[0x700..0x70c].copy_from_slice(b"GLIBC_99.99\0");
    let value = observe(&b);
    assert_eq!(
        value.required_versions,
        vec![RequiredVersion {
            library: "libc.so.6".into(),
            name: "GLIBC_2.9".into()
        }]
    );
    let allowed = BTreeSet::from(["libc.so.6".into()]);
    compatibility::validate_linux_abi(&value, "2.17", &allowed).unwrap();
    let high = observe(&elf(
        Architecture::X86_64,
        &["libc.so.6"],
        Some("GLIBC_2.34"),
        None,
        None,
    ));
    assert!(
        compatibility::validate_linux_abi(&high, "2.17", &allowed)
            .unwrap_err()
            .to_string()
            .contains("automatic baseline increases")
    );
    for version in [
        "GLIBC_PRIVATE",
        "GLIBC_ABI_DT_RELR",
        "GLIBC_2..17",
        "GLIBC_02.17",
    ] {
        let value = observe(&elf(
            Architecture::X86_64,
            &["libc.so.6"],
            Some(version),
            None,
            None,
        ));
        assert!(compatibility::validate_linux_abi(&value, "2.17", &allowed).is_err());
    }
}
#[test]
fn elf_rejects_architecture_unmapped_tables_and_cycles() {
    let b = elf(
        Architecture::X86_64,
        &["libc.so.6"],
        Some("GLIBC_2.17"),
        None,
        None,
    );
    assert!(compatibility::inspect_bytes(&b, "linux", Architecture::Aarch64).is_err());
    let mut bad = b.clone();
    p32(&mut bad, 0x508, u32::MAX);
    assert!(compatibility::inspect_bytes(&bad, "linux", Architecture::X86_64).is_err());
    let mut bad = b.clone();
    p32(&mut bad, 0x51c, 16);
    assert!(compatibility::inspect_bytes(&bad, "linux", Architecture::X86_64).is_err());
    for length in [0, 4, 32, 63, 80, 200, 1024] {
        assert!(compatibility::inspect_bytes(&b[..length], "linux", Architecture::X86_64).is_err());
    }
}
#[test]
fn elf_provider_closure_checks_transitive_dependencies_and_versions() {
    let program = observe(&elf(
        Architecture::X86_64,
        &["libc.so.6"],
        Some("GLIBC_2.17"),
        None,
        Some("/lib64/ld-linux-x86-64.so.2"),
    ));
    let libc = observe(&elf(
        Architecture::X86_64,
        &["ld-linux-x86-64.so.2"],
        None,
        Some("GLIBC_2.17"),
        None,
    ));
    let loader = observe(&elf(Architecture::X86_64, &[], None, None, None));
    let mut files = BTreeMap::from([
        ("lib64/libc.so.6".into(), libc.clone()),
        ("lib64/ld-linux-x86-64.so.2".into(), loader),
    ]);
    let selected = compatibility::resolve_elf_closure(&program, &files, "2.17").unwrap();
    assert_eq!(selected.len(), 2);
    files
        .get_mut("lib64/libc.so.6")
        .unwrap()
        .provided_versions
        .clear();
    assert!(compatibility::resolve_elf_closure(&program, &files, "2.17").is_err());
    files.insert("lib64/libc.so.6".into(), libc.clone());
    files.insert("usr/lib/libc.so.6".into(), libc);
    assert!(compatibility::resolve_elf_closure(&program, &files, "2.17").is_err());
    files.remove("usr/lib/libc.so.6");
    files.remove("lib64/ld-linux-x86-64.so.2");
    assert!(compatibility::resolve_elf_closure(&program, &files, "2.17").is_err());
}
fn pe(arch: Architecture) -> Vec<u8> {
    let mut b = vec![0; 1024];
    b[..2].copy_from_slice(b"MZ");
    p32(&mut b, 0x3c, 0x80);
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    p16(
        &mut b,
        0x84,
        if arch == Architecture::X86_64 {
            0x8664
        } else {
            0xaa64
        },
    );
    p16(&mut b, 0x86, 1);
    p16(&mut b, 0x94, 240);
    p16(&mut b, 0x96, 2);
    p16(&mut b, 0x98, 0x20b);
    p16(&mut b, 0x98 + 40, 6);
    p32(&mut b, 0x98 + 108, 16);
    p32(&mut b, 0x98 + 120, 0x1000);
    p32(&mut b, 0x98 + 124, 40);
    p32(&mut b, 0x188 + 12, 0x1000);
    p32(&mut b, 0x188 + 16, 512);
    p32(&mut b, 0x188 + 20, 512);
    p32(&mut b, 0x20c, 0x1080);
    b[0x280..0x28d].copy_from_slice(b"KERNEL32.dll\0");
    b
}
fn macho(arch: Architecture) -> Vec<u8> {
    let name = b"/usr/lib/libSystem.B.dylib\0";
    let width = (24 + name.len()).div_ceil(8) * 8;
    let mut b = vec![0; 32 + 24 + width];
    b[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
    p32(
        &mut b,
        4,
        if arch == Architecture::X86_64 {
            0x01000007
        } else {
            0x0100000c
        },
    );
    p32(&mut b, 12, 2);
    p32(&mut b, 16, 2);
    p32(&mut b, 20, (24 + width) as u32);
    p32(&mut b, 32, 0x32);
    p32(&mut b, 36, 24);
    p32(&mut b, 40, 1);
    p32(&mut b, 44, 0x000b0000);
    p32(&mut b, 48, 0x000f0200);
    p32(&mut b, 56, 0xc);
    p32(&mut b, 60, width as u32);
    p32(&mut b, 64, 24);
    b[80..80 + name.len()].copy_from_slice(name);
    b
}
#[test]
fn native_binary_headers_bind_architecture_dependencies_and_minimum_os() {
    for arch in [Architecture::X86_64, Architecture::Aarch64] {
        let p = compatibility::inspect_bytes(&pe(arch), "windows", arch).unwrap();
        assert_eq!(p.minimum_os.as_deref(), Some("6.0"));
        assert_eq!(p.needed, vec!["kernel32.dll"]);
        compatibility::validate_native_abi(&p, "6.1", &BTreeSet::from(["kernel32.dll".into()]))
            .unwrap();
        assert!(
            compatibility::validate_native_abi(&p, "5.0", &BTreeSet::from(["kernel32.dll".into()]))
                .is_err()
        );
        let m = compatibility::inspect_bytes(&macho(arch), "macos", arch).unwrap();
        assert_eq!(m.minimum_os.as_deref(), Some("11.0.0"));
        assert_eq!(m.sdk_version.as_deref(), Some("15.2.0"));
        assert_eq!(m.needed, vec!["/usr/lib/libSystem.B.dylib"]);
        let other = if arch == Architecture::X86_64 {
            Architecture::Aarch64
        } else {
            Architecture::X86_64
        };
        assert!(compatibility::inspect_bytes(&pe(arch), "windows", other).is_err());
        assert!(compatibility::inspect_bytes(&macho(arch), "macos", other).is_err());
    }
    let mut bad = pe(Architecture::X86_64);
    p32(&mut bad, 0x20c, 0xffffffff);
    assert!(compatibility::inspect_bytes(&bad, "windows", Architecture::X86_64).is_err());
    let mut bad = macho(Architecture::X86_64);
    p32(&mut bad, 60, u32::MAX);
    assert!(compatibility::inspect_bytes(&bad, "macos", Architecture::X86_64).is_err());
}
#[test]
fn linux_profiles_are_single_platform_pinned_and_never_raise_baseline() {
    for arch in [Architecture::X86_64, Architecture::Aarch64] {
        let mut profile = Profile::linux_glibc217(arch).unwrap();
        profile.identity().unwrap();
        let id = profile.identity().unwrap();
        assert_eq!(profile.minimum_libc.as_deref(), Some("2.17"));
        assert_eq!(
            compatibility::builtin_runtime_profiles(arch).unwrap().len(),
            3
        );
        if let Environment::LinuxContainer { image, .. } = &mut profile.environment {
            assert_eq!(image.platform, arch.platform());
            image.reference = image.discovery_reference.clone();
        }
        assert!(profile.identity().is_err());
        let mut changed = Profile::linux_glibc217(arch).unwrap();
        changed.minimum_libc = Some("2.28".into());
        assert!(changed.identity().is_err());
        assert_eq!(
            id,
            Profile::linux_glibc217(arch).unwrap().identity().unwrap()
        );
    }
}
#[test]
fn native_sdk_expected_input_is_distinct_from_actual_observation() {
    assert!(compatibility::resolve_native6("macos", Architecture::Aarch64, None).is_err());
    let expected = NativeSdkExpectation {
        sdk_id: "fixture-sdk".into(),
        sdk_version: "1.0".into(),
        sdk_content_sha256: NativeSdkExpectation::roots_digest(&BTreeMap::from([(
            "/fixture".into(),
            "a".repeat(64),
        )]))
        .unwrap(),
        roots: BTreeMap::from([("/fixture".into(), "a".repeat(64))]),
        environment: BTreeMap::new(),
        tool_sha256: BTreeMap::from([("/fixture/cc".into(), "b".repeat(64))]),
    };
    let mut observation = NativeSdkObservation {
        sdk_id: expected.sdk_id.clone(),
        sdk_version: expected.sdk_version.clone(),
        sdk_content_sha256: expected.sdk_content_sha256.clone(),
        roots: expected.roots.clone(),
        environment: expected.environment.clone(),
        tool_sha256: expected.tool_sha256.clone(),
        tool_versions: BTreeMap::from([("/fixture/cc".into(), "fixture cc 1.0".into())]),
        host_os: "macos".into(),
        host_arch: Architecture::Aarch64,
    };
    compatibility::resolve_native6("macos", Architecture::Aarch64, Some(expected.clone())).unwrap();
    expected
        .verify(&observation, "macos", Architecture::Aarch64)
        .unwrap();
    let mut unsafe_environment = expected.clone();
    unsafe_environment
        .environment
        .insert("GITHUB_TOKEN".into(), "fixture-secret".into());
    assert!(unsafe_environment.validate().is_err());
    let mut changed_root = expected.clone();
    changed_root.roots.insert("/fixture".into(), "d".repeat(64));
    assert!(changed_root.validate().is_err());
    observation.sdk_content_sha256 = "c".repeat(64);
    assert!(
        expected
            .verify(&observation, "macos", Architecture::Aarch64)
            .is_err()
    );
}
#[cfg(unix)]
fn request(root: &Path) -> ContainerRequest {
    for name in ["source", "owned", "owned/work", "owned/out", "inputs"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let profile = Profile::linux_glibc217(Architecture::X86_64).unwrap();
    let Environment::LinuxContainer { image, .. } = profile.environment else {
        unreachable!()
    };
    ContainerRequest {
        image,
        arch: Architecture::X86_64,
        source: root.join("source"),
        owned_root: root.join("owned"),
        work: root.join("owned/work"),
        output: root.join("owned/out"),
        inputs: vec![ReadOnlyMount {
            source: root.join("inputs"),
            destination: "/inputs/sdk".into(),
        }],
        uid: unsafe { libc::getuid() },
        gid: unsafe { libc::getgid() },
        memory_mib: 1024,
        cpus: 2,
        pids_limit: 128,
        argv: vec!["/bin/true".into()],
    }
}
#[test]
#[cfg(unix)]
fn container_argv_constrains_privileges_mounts_network_and_identity() {
    if unsafe { libc::getuid() } == 0 || unsafe { libc::getgid() } == 0 {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let mut r = request(temp_path.as_path());
    let host = HostIdentity {
        os: "linux".into(),
        arch: r.arch,
        daemon_os: "linux".into(),
        daemon_arch: r.arch,
    };
    let observed = ContainerImageObservation {
        manifest_digest: r.image.manifest_digest.clone(),
        config_digest: r.image.config_digest.clone(),
        os: "linux".into(),
        arch: r.arch,
    };
    let argv = r.argv(&host, &observed).unwrap();
    for flag in [
        "--network=none",
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit",
        "--memory",
        "--cpus",
        "--pull=never",
    ] {
        assert!(argv.iter().any(|a| a == flag));
    }
    assert!(argv.iter().any(|s| s.contains("target=/source,readonly")));
    assert!(
        argv.iter()
            .any(|s| s.contains("target=/inputs/sdk,readonly"))
    );
    assert!(!argv.iter().any(|s| s.contains("docker.sock")));
    let mut wrong = observed.clone();
    wrong.config_digest = format!("sha256:{}", "0".repeat(64));
    assert!(r.argv(&host, &wrong).is_err());
    let mut wrong_host = host.clone();
    wrong_host.daemon_arch = Architecture::Aarch64;
    assert!(r.argv(&wrong_host, &observed).is_err());
    r.output = r.source.clone();
    assert!(r.argv(&host, &observed).is_err());
}
#[test]
#[cfg(unix)]
fn container_rejects_symlink_and_mount_option_injection() {
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let mut r = request(temp_path.as_path());
    let host = HostIdentity {
        os: "linux".into(),
        arch: r.arch,
        daemon_os: "linux".into(),
        daemon_arch: r.arch,
    };
    let obs = ContainerImageObservation {
        manifest_digest: r.image.manifest_digest.clone(),
        config_digest: r.image.config_digest.clone(),
        os: "linux".into(),
        arch: r.arch,
    };
    std::os::unix::fs::symlink(&r.source, temp_path.as_path().join("link")).unwrap();
    r.source = temp_path.as_path().join("link");
    assert!(r.argv(&host, &obs).is_err());
    r.source = temp_path.as_path().join("source");
    r.inputs[0].destination = "/inputs/sdk,readonly=false".into();
    assert!(r.argv(&host, &obs).is_err());
}

#[test]
fn frozen_registry_responses_match_every_architecture_pin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/compatibility");
    for (arch, suffix) in [
        (Architecture::X86_64, "x86_64"),
        (Architecture::Aarch64, "arm64"),
    ] {
        let values: Vec<compatibility::ImagePin> = serde_json::from_slice(
            &fs::read(root.join(format!("{suffix}-image-pins.json"))).unwrap(),
        )
        .unwrap();
        for pin in values {
            pin.validate(arch).unwrap();
            let load = |kind| {
                fs::read(
                    root.join("pins")
                        .join(format!("{}-{suffix}-{kind}.json", pin.name)),
                )
                .unwrap()
            };
            let index = load("index");
            let manifest = load("manifest");
            let config = load("config");
            compatibility::verify_registry_metadata(&pin, &index, &manifest, &config).unwrap();
            let mut corrupt = config.clone();
            corrupt[0] ^= 1;
            assert!(
                compatibility::verify_registry_metadata(&pin, &index, &manifest, &corrupt).is_err()
            );
        }
    }
}
#[test]
fn language_tools_are_bound_to_official_metadata_not_version_labels() {
    let rust_raw = include_str!("../src/compatibility/pins/channel-rust-1.96.0.toml");
    assert_eq!(
        relship::source::digest(rust_raw.as_bytes()),
        "9af50610e1d82699f78a40b985c9277ae1a2c5a0bec86ae430cfe58832038285"
    );
    let rust: toml::Value = toml::from_str(rust_raw).unwrap();
    let go: serde_json::Value =
        serde_json::from_str(include_str!("../src/compatibility/pins/go1.27.4.json")).unwrap();
    let cmake = include_str!("../src/compatibility/pins/cmake-3.31.12-SHA-256.txt");
    for os in ["linux", "macos", "windows"] {
        for arch in [Architecture::X86_64, Architecture::Aarch64] {
            let triple = format!(
                "{}{}",
                arch.name(),
                match os {
                    "linux" => "-unknown-linux-gnu",
                    "macos" => "-apple-darwin",
                    _ => "-pc-windows-msvc",
                }
            );
            let tools = compatibility::language_tools_for(os, "rust", arch).unwrap();
            assert_eq!(tools.len(), 3);
            for tool in tools {
                let compatibility::ToolInput::Archive {
                    name, url, sha256, ..
                } = tool
                else {
                    panic!()
                };
                let official = &rust["pkg"][&name]["target"][&triple];
                assert_eq!(Some(url.as_str()), official["url"].as_str());
                assert_eq!(Some(sha256.as_str()), official["hash"].as_str());
            }
            for tool in compatibility::language_tools_for(os, "go", arch).unwrap() {
                let compatibility::ToolInput::Archive {
                    filename, sha256, ..
                } = tool
                else {
                    panic!()
                };
                assert!(
                    go["files"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|f| f["filename"] == filename && f["sha256"] == sha256)
                );
            }
            let compatibility::ToolInput::Archive {
                filename, sha256, ..
            } = compatibility::cmake_tool(os, arch).unwrap()
            else {
                panic!()
            };
            assert!(
                cmake
                    .lines()
                    .any(|line| line == format!("{sha256}  {filename}"))
            );
        }
    }
    assert!(compatibility::language_tools("not-a-language", Architecture::X86_64).is_err());
}
#[test]
fn docker_image_observation_checks_config_digest_platform_and_repo_manifest() {
    let Environment::LinuxContainer { image, .. } = Profile::linux_glibc217(Architecture::X86_64)
        .unwrap()
        .environment
    else {
        unreachable!()
    };
    let json = serde_json::json!([{"RepoDigests":[image.reference],"Id":image.config_digest,"Os":"linux","Architecture":"amd64"}]);
    ContainerImageObservation::from_docker_inspect(&json.to_string(), &image).unwrap();
    let mut wrong = json.clone();
    wrong[0]["Architecture"] = "arm64".into();
    assert!(ContainerImageObservation::from_docker_inspect(&wrong.to_string(), &image).is_err());
    let mut wrong = json.clone();
    wrong[0]["Id"] = format!("sha256:{}", "0".repeat(64)).into();
    assert!(ContainerImageObservation::from_docker_inspect(&wrong.to_string(), &image).is_err());
}
#[test]
#[cfg(unix)]
fn install_container_is_disposable_and_mounts_only_verified_package_bytes() {
    use compatibility::{InstallRequest, PackageInput};
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let path = temp_path.as_path().join("fixture.deb");
    fs::write(&path, b"fixture package bytes").unwrap();
    let Environment::LinuxContainer { image, .. } = Profile::linux_glibc217(Architecture::X86_64)
        .unwrap()
        .environment
    else {
        unreachable!()
    };
    let host = HostIdentity {
        os: "linux".into(),
        arch: Architecture::X86_64,
        daemon_os: "linux".into(),
        daemon_arch: Architecture::X86_64,
    };
    let obs = ContainerImageObservation {
        manifest_digest: image.manifest_digest.clone(),
        config_digest: image.config_digest.clone(),
        os: "linux".into(),
        arch: Architecture::X86_64,
    };
    let r = InstallRequest {
        image,
        arch: Architecture::X86_64,
        inputs: vec![],
        packages: vec![PackageInput {
            path: path.clone(),
            sha256: relship::source::file_digest(&path).unwrap(),
        }],
        memory_mib: 1024,
        cpus: 1,
        pids_limit: 128,
        argv: vec!["dpkg".into(), "-i".into(), "/packages/fixture.deb".into()],
    };
    let argv = r.argv(&host, &obs).unwrap();
    assert!(argv.iter().any(|s| s == "--rm"));
    assert!(argv.iter().any(|s| s == "--network=none"));
    assert!(argv.iter().any(|s| s == "--cap-drop=ALL"));
    assert!(argv.iter().any(|s| s == "0:0"));
    let mounts = argv
        .iter()
        .filter(|s| s.starts_with("type=bind,"))
        .collect::<Vec<_>>();
    assert_eq!(mounts.len(), 1);
    assert!(mounts[0].ends_with("target=/packages/fixture.deb,readonly"));
    fs::write(path, b"changed bytes").unwrap();
    assert!(r.argv(&host, &obs).is_err());
}
#[test]
#[cfg(unix)]
fn build_container_rejects_socket_files_inside_mounted_input() {
    if unsafe { libc::getuid() } == 0 || unsafe { libc::getgid() } == 0 {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let r = request(temp_path.as_path());
    let _socket = std::os::unix::net::UnixListener::bind(r.source.join("daemon.sock")).unwrap();
    let host = HostIdentity {
        os: "linux".into(),
        arch: r.arch,
        daemon_os: "linux".into(),
        daemon_arch: r.arch,
    };
    let obs = ContainerImageObservation {
        manifest_digest: r.image.manifest_digest.clone(),
        config_digest: r.image.config_digest.clone(),
        os: "linux".into(),
        arch: r.arch,
    };
    assert!(
        r.argv(&host, &obs)
            .unwrap_err()
            .to_string()
            .contains("sockets")
    );
}

fn sdk_tar(path: &Path, escape: bool, escape_link: bool) {
    use std::io::Write;
    let encoder = flate2::write::GzEncoder::new(
        fs::File::create(path).unwrap(),
        flate2::Compression::default(),
    );
    let mut archive = tar::Builder::new(encoder);
    let mut dir = tar::Header::new_gnu();
    dir.set_entry_type(tar::EntryType::Directory);
    dir.set_mode(0o755);
    dir.set_size(0);
    dir.set_cksum();
    archive.append_data(&mut dir, "sdk/", &[][..]).unwrap();
    let bytes = b"pinned compiler fixture";
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Regular);
    h.set_mode(0o755);
    h.set_size(bytes.len() as u64);
    if escape {
        let name = b"sdk/../../escaped";
        h.as_mut_bytes()[..name.len()].copy_from_slice(name);
        h.set_cksum();
        archive.append(&h, &bytes[..]).unwrap();
    } else {
        h.set_cksum();
        archive
            .append_data(&mut h, "sdk/bin/tool", &bytes[..])
            .unwrap();
    }
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_mode(0o777);
    link.set_size(0);
    link.set_link_name(if escape_link {
        "../../../outside"
    } else {
        "tool"
    })
    .unwrap();
    link.set_cksum();
    archive
        .append_data(&mut link, "sdk/bin/alias", &[][..])
        .unwrap();
    let mut encoder = archive.into_inner().unwrap();
    encoder.flush().unwrap();
    encoder.finish().unwrap();
}
#[test]
fn sdk_extraction_materializes_only_internal_regular_links_and_preserves_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let archive = temp_path.as_path().join("sdk.tar.gz");
    sdk_tar(&archive, false, false);
    let sha = relship::source::file_digest(&archive).unwrap();
    let output = temp_path.as_path().join("out");
    let root = compatibility::extract_tool_archive(&archive, &output, &sha).unwrap();
    assert_eq!(root, output.join("sdk"));
    assert_eq!(
        fs::read(root.join("bin/tool")).unwrap(),
        fs::read(root.join("bin/alias")).unwrap()
    );
    assert!(
        !fs::symlink_metadata(root.join("bin/alias"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        compatibility::extract_tool_archive(
            &archive,
            &temp_path.as_path().join("bad-hash"),
            &"0".repeat(64)
        )
        .is_err()
    );
    assert!(compatibility::extract_tool_archive(&archive, &output, &sha).is_err());
    for (name, escape, link) in [("escape", true, false), ("link", false, true)] {
        let path = temp_path.as_path().join(format!("{name}.tar.gz"));
        sdk_tar(&path, escape, link);
        let sha = relship::source::file_digest(&path).unwrap();
        assert!(
            compatibility::extract_tool_archive(&path, &temp_path.as_path().join(name), &sha)
                .is_err()
        );
    }
    assert!(!temp_path.as_path().join("escaped").exists());
}
#[test]
fn sdk_cache_reuse_rechecks_archive_and_tree_instead_of_trusting_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let directory = temp_path.as_path().join("inputs");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let archive = directory.join("archives/sdk.tar.gz");
    sdk_tar(&archive, false, false);
    let sha = relship::source::file_digest(&archive).unwrap();
    let pin = compatibility::ToolInput::Archive {
        link_policy: Default::default(),
        name: "fixture".into(),
        version: "1.0".into(),
        url: "https://github.com/fixture/sdk.tar.gz".into(),
        sha256: sha,
        filename: "sdk.tar.gz".into(),
    };
    let outputs = compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap();
    let again = compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap();
    assert_eq!(outputs, again);
    fs::write(outputs["fixture"].join("bin/tool"), b"tampered tool").unwrap();
    let receipt = directory.join("fixture/receipt.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    value["members"]["sdk/bin/tool"]["sha256"] = relship::source::digest(b"tampered tool").into();
    value["members"]["sdk/bin/tool"]["size"] = serde_json::json!(13);
    fs::write(receipt, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(
        compatibility::acquire_tools(std::slice::from_ref(&pin), &directory)
            .unwrap_err()
            .to_string()
            .contains("pinned archive bytes")
    );
}
#[test]
fn sdk_zip_extraction_rejects_escape_and_preserves_regular_files() {
    use std::io::Write;
    for escape in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let temp_path = fs::canonicalize(temp.path()).unwrap();
        let path = temp_path.as_path().join("sdk.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file(
            if escape {
                "../escaped"
            } else {
                "sdk/bin/tool.exe"
            },
            zip::write::SimpleFileOptions::default().unix_permissions(0o755),
        )
        .unwrap();
        zip.write_all(b"fixture PE tool bytes").unwrap();
        zip.finish().unwrap();
        let hash = relship::source::file_digest(&path).unwrap();
        let result =
            compatibility::extract_tool_archive(&path, &temp_path.as_path().join("out"), &hash);
        assert_eq!(result.is_err(), escape);
        assert!(!temp_path.as_path().join("escaped").exists());
    }
}
#[test]
fn sdk_acquisition_supports_flat_archives_without_discarding_files() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let directory = temp_path.as_path().join("inputs");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let archive = directory.join("archives/nfpm.tar.gz");
    let encoder = flate2::write::GzEncoder::new(
        fs::File::create(&archive).unwrap(),
        flate2::Compression::default(),
    );
    let mut tar = tar::Builder::new(encoder);
    let mut h = tar::Header::new_gnu();
    h.set_mode(0o755);
    h.set_size(4);
    h.set_cksum();
    tar.append_data(&mut h, "nfpm", &b"nfpm"[..]).unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_mode(0o644);
    h.set_size(7);
    h.set_cksum();
    tar.append_data(&mut h, "LICENSE", &b"license"[..]).unwrap();
    let mut encoder = tar.into_inner().unwrap();
    encoder.flush().unwrap();
    encoder.finish().unwrap();
    let pin = compatibility::ToolInput::Archive {
        link_policy: Default::default(),
        name: "nfpm".into(),
        version: "fixture".into(),
        url: "https://github.com/goreleaser/nfpm/archive.tar.gz".into(),
        sha256: relship::source::file_digest(&archive).unwrap(),
        filename: "nfpm.tar.gz".into(),
    };
    let outputs = compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap();
    assert_eq!(outputs["nfpm"], directory.join("nfpm/tree"));
    assert_eq!(fs::read(outputs["nfpm"].join("nfpm")).unwrap(), b"nfpm");
    assert_eq!(
        outputs,
        compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap()
    );
}
#[test]
fn reviewed_vendor_archive_endpoints_share_the_pinned_input_contract() {
    for endpoint in [
        "https://curl.se/download/curl-8.23.0.tar.gz",
        "https://www.openssl.org/source/openssl-3.5.4.tar.gz",
        "https://vendor.example:8443/sources/dependency.tar.gz",
    ] {
        let pin = compatibility::ToolInput::Archive {
            link_policy: Default::default(),
            name: "dependency".into(),
            version: "fixture".into(),
            url: endpoint.into(),
            sha256: "a".repeat(64),
            filename: "dependency.tar.gz".into(),
        };
        compatibility::validate_tool_input(&pin).unwrap();
    }
    for endpoint in [
        "http://curl.se/source.tar.gz",
        "https://user:password@vendor.example/source.tar.gz",
        "https://vendor.example/source.tar.gz#fragment",
        "//vendor.example/source.tar.gz",
        "https://vendor.example/source\\file.tar.gz",
        "https:///source.tar.gz",
    ] {
        let pin = compatibility::ToolInput::Archive {
            link_policy: Default::default(),
            name: "dependency".into(),
            version: "fixture".into(),
            url: endpoint.into(),
            sha256: "a".repeat(64),
            filename: "dependency.tar.gz".into(),
        };
        assert!(
            compatibility::validate_tool_input(&pin).is_err(),
            "{endpoint}"
        );
    }
    let pin = compatibility::ToolInput::ImageContained {
        name: "cc".into(),
        path: "/usr/bin/cc".into(),
        manifest_digest: format!("sha256:{}", "a".repeat(64)),
    };
    compatibility::validate_tool_input(&pin).unwrap();
    let mut profile = Profile::linux_glibc217(Architecture::X86_64).unwrap();
    let Environment::LinuxContainer { tools, .. } = &mut profile.environment else {
        unreachable!()
    };
    tools.push(pin);
    assert!(profile.validate().is_err());
}

#[test]
fn windows_sdk_profiles_validate_without_using_the_coordinator_filesystem() {
    for (sdk_root, compiler) in [
        (
            r"C:\Program Files\Microsoft Visual Studio\VC",
            r"C:\Program Files\Microsoft Visual Studio\VC\bin\Hostarm64\arm64\cl.exe",
        ),
        ("D:/SDK/Windows Kits", "D:/SDK/VC/bin/Hostx64/x64/cl.exe"),
    ] {
        let roots = BTreeMap::from([(sdk_root.into(), "a".repeat(64))]);
        let sdk = NativeSdkExpectation {
            sdk_id: "fixture-windows-sdk".into(),
            sdk_version: "fixture-1.0".into(),
            sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
            roots,
            environment: BTreeMap::from([
                ("INCLUDE".into(), format!(r"{sdk_root}\include")),
                ("LIB".into(), format!(r"{sdk_root}\lib")),
            ]),
            tool_sha256: BTreeMap::from([(compiler.into(), "b".repeat(64))]),
        };
        let profile =
            compatibility::resolve_native6("windows", Architecture::Aarch64, Some(sdk.clone()))
                .unwrap();
        let serialized = serde_json::to_vec(&profile).unwrap();
        let parsed: Profile = serde_json::from_slice(&serialized).unwrap();
        parsed.validate().unwrap();
        assert_eq!(profile.identity().unwrap(), parsed.identity().unwrap());
        let actual = NativeSdkObservation {
            sdk_id: sdk.sdk_id.clone(),
            sdk_version: sdk.sdk_version.clone(),
            sdk_content_sha256: sdk.sdk_content_sha256.clone(),
            roots: sdk.roots.clone(),
            environment: sdk.environment.clone(),
            tool_sha256: sdk.tool_sha256.clone(),
            tool_versions: BTreeMap::from([(compiler.into(), "fixture compiler 1.0".into())]),
            host_os: "windows".into(),
            host_arch: Architecture::Aarch64,
        };
        sdk.verify(&actual, "windows", Architecture::Aarch64)
            .unwrap();
        let mut changed = actual;
        changed.roots.insert(sdk_root.into(), "c".repeat(64));
        changed.sdk_content_sha256 = NativeSdkExpectation::roots_digest(&changed.roots).unwrap();
        let error = sdk
            .verify(&changed, "windows", Architecture::Aarch64)
            .unwrap_err();
        assert!(error.to_string().contains(sdk_root), "{error:#}");
    }
}
#[test]
fn native_sdk_path_models_reject_relative_ambiguous_and_unc_namespaces() {
    let base = NativeSdkExpectation {
        sdk_id: "fixture-sdk".into(),
        sdk_version: "1.0".into(),
        sdk_content_sha256: String::new(),
        roots: BTreeMap::new(),
        environment: BTreeMap::new(),
        tool_sha256: BTreeMap::from([("/fixture/bin/cc".into(), "b".repeat(64))]),
    };
    for path in [
        r"C:SDK\include",
        r"\SDK\include",
        r"\\server\share\sdk",
        r"\\?\C:\SDK",
        r"C:\SDK\..\other",
        r"C:\SDK\.\include",
        r"C:\SDK\\include",
        r"C:\SDK/include",
        r"C:\SDK\include ",
        r"C:\SDK\file:stream",
        r"C:\SDK\*.lib",
        "relative/sdk",
        "/SDK/../other",
        "/SDK/./include",
        "//server/share/sdk",
        "/SDK//include",
        "/SDK/\ninclude",
    ] {
        let mut sdk = base.clone();
        sdk.roots.insert(path.into(), "a".repeat(64));
        sdk.sdk_content_sha256 = NativeSdkExpectation::roots_digest(&sdk.roots).unwrap();
        assert!(sdk.validate().is_err(), "SDK root: {path:?}");
        sdk.roots = BTreeMap::from([("/fixture".into(), "a".repeat(64))]);
        sdk.sdk_content_sha256 = NativeSdkExpectation::roots_digest(&sdk.roots).unwrap();
        sdk.tool_sha256 = BTreeMap::from([(path.into(), "b".repeat(64))]);
        assert!(sdk.validate().is_err(), "tool path: {path:?}");
    }
}

#[test]
fn architecture_serialization_uses_canonical_frozen_catalog_names() {
    for (arch, canonical) in [
        (Architecture::X86_64, "x86_64"),
        (Architecture::Aarch64, "aarch64"),
    ] {
        assert_eq!(
            serde_json::to_value(arch).unwrap(),
            serde_json::json!(canonical)
        );
        assert_eq!(
            serde_json::from_value::<Architecture>(serde_json::json!(canonical)).unwrap(),
            arch
        );
    }
    assert!(serde_json::from_value::<Architecture>(serde_json::json!("x86-64")).is_err());
    for arch in [Architecture::X86_64, Architecture::Aarch64] {
        for kind in ["rust", "go"] {
            assert!(
                !compatibility::language_tools(kind, arch)
                    .unwrap()
                    .is_empty()
            );
        }
    }
}

#[test]
fn raw_input_acquisition_keeps_pinned_bytes_without_interpreting_them_as_an_archive() {
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let directory = temp_path.join("raw-inputs");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let filename = "perl-fixture.rpm";
    let archive = directory.join("archives").join(filename);
    let bytes = b"fixture raw bytes; deliberately not an RPM, tar or ZIP";
    fs::write(&archive, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&archive, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let pin = compatibility::ToolInput::Raw {
        name: "perl-fixture".into(),
        version: "fixture-1.0".into(),
        url: "https://vendor.example/rpms/perl-fixture.rpm".into(),
        sha256: relship::source::digest(bytes),
        filename: filename.into(),
    };
    compatibility::validate_tool_input(&pin).unwrap();
    assert_eq!(serde_json::to_value(&pin).unwrap()["kind"], "raw");
    let outputs = compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap();
    let root = &outputs["perl-fixture"];
    assert_eq!(root, &directory.join("perl-fixture/tree"));
    assert_eq!(fs::read(root.join(filename)).unwrap(), bytes);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(root.join(filename))
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
    assert_eq!(
        outputs,
        compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap()
    );
    fs::write(root.join(filename), b"changed raw input").unwrap();
    assert!(
        compatibility::acquire_tools(std::slice::from_ref(&pin), &directory)
            .unwrap_err()
            .to_string()
            .contains("pinned input bytes")
    );
    fs::write(root.join(filename), bytes).unwrap();
    fs::write(archive, b"changed cache").unwrap();
    assert!(
        compatibility::acquire_tools(std::slice::from_ref(&pin), &directory)
            .unwrap_err()
            .to_string()
            .contains("differs from pin")
    );
}
#[test]
fn raw_input_reuse_does_not_trust_a_rewritten_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let temp_path = fs::canonicalize(temp.path()).unwrap();
    let directory = temp_path.join("raw-inputs");
    fs::create_dir_all(directory.join("archives")).unwrap();
    let filename = "LICENSE.txt";
    fs::write(
        directory.join("archives").join(filename),
        b"fixture license",
    )
    .unwrap();
    let pin = compatibility::ToolInput::Raw {
        name: "license".into(),
        version: "fixture".into(),
        url: "https://vendor.example/LICENSE.txt".into(),
        sha256: relship::source::digest(b"fixture license"),
        filename: filename.into(),
    };
    let outputs = compatibility::acquire_tools(std::slice::from_ref(&pin), &directory).unwrap();
    fs::write(outputs["license"].join(filename), b"changed license").unwrap();
    let receipt = directory.join("license/receipt.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    value["members"][filename]["sha256"] = relship::source::digest(b"changed license").into();
    value["members"][filename]["size"] = serde_json::json!(15);
    value["inventory_sha256"] =
        relship::source::digest(&serde_json::to_vec(&value["members"]).unwrap()).into();
    fs::write(receipt, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(
        compatibility::acquire_tools(&[pin], &directory)
            .unwrap_err()
            .to_string()
            .contains("pinned input bytes")
    );
}

#[test]
fn pure_go_profiles_have_no_libc_claim_and_keep_distinct_immutable_identity() {
    for arch in [Architecture::X86_64, Architecture::Aarch64] {
        let gnu = Profile::linux_glibc217(arch).unwrap();
        let pure_go = Profile::linux_pure_go(arch).unwrap();
        assert_eq!(pure_go.id, format!("linux-{}-pure-go", arch.name()));
        assert_eq!(pure_go.minimum_libc, None);
        assert_eq!(pure_go.environment, gnu.environment);
        assert_ne!(pure_go.identity().unwrap(), gnu.identity().unwrap());
        let restored: Profile =
            serde_json::from_slice(&serde_json::to_vec(&pure_go).unwrap()).unwrap();
        assert_eq!(restored.identity().unwrap(), pure_go.identity().unwrap());
        let mut missing_gnu_floor = gnu.clone();
        missing_gnu_floor.minimum_libc = None;
        assert!(missing_gnu_floor.validate().is_err());
        let mut false_libc_claim = pure_go.clone();
        false_libc_claim.minimum_libc = Some("2.17".into());
        assert!(false_libc_claim.validate().is_err());
        let mut mislabeled = pure_go;
        mislabeled.id = "linux-generic".into();
        assert!(mislabeled.validate().is_err());
    }
}
