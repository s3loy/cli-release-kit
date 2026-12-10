use super::observation::{validate_observation, verify_environment};
use super::sdk::{finish_native_sdk, native_sdk, sdk_tree};
use super::support::portable_path;
use super::validation::version_frames;
use super::*;

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn installed_version_frames_are_bounded_and_reject_duplicates_or_bad_bytes() {
        assert_eq!(
            version_frames("other output\nmarker0:6269726420312e322e33\n", "marker").unwrap()[&0],
            "bird 1.2.3"
        );
        for output in [
            "marker0:00\nmarker0:00",
            "markerx:00",
            "marker0:0",
            "marker0:zz",
            "marker0:ff",
        ] {
            assert!(version_frames(output, "marker").is_err(), "{output}");
        }
        assert!(version_frames(&format!("marker0:{}", "00".repeat(65537)), "marker").is_err());
    }

    #[test]
    fn linux_loader_dependency_is_arch_specific_and_keeps_the_glibc_floor() {
        for (arch, loader, other) in [
            (
                Architecture::X86_64,
                "ld-linux-x86-64.so.2",
                "ld-linux-aarch64.so.1",
            ),
            (
                Architecture::Aarch64,
                "ld-linux-aarch64.so.1",
                "ld-linux-x86-64.so.2",
            ),
        ] {
            let profile = Profile::linux_glibc217(arch).unwrap();
            let mut observed = BinaryObservation {
                format: "elf".into(),
                arch,
                machine: 0,
                interpreter: None,
                needed: vec!["libc.so.6".into(), loader.into()],
                required_versions: vec![RequiredVersion {
                    library: loader.into(),
                    name: "GLIBC_2.17".into(),
                }],
                provided_versions: vec![],
                minimum_os: None,
                sdk_version: None,
                has_search_path: false,
                has_dynamic_plugins: false,
                sha256: "1".repeat(64),
            };
            validate_observation(&observed, &profile).unwrap();
            observed.needed.push(other.into());
            assert!(validate_observation(&observed, &profile).is_err());
            observed.needed.pop();
            observed.required_versions[0].name = "GLIBC_2.18".into();
            assert!(validate_observation(&observed, &profile).is_err());
        }
    }
}

#[cfg(all(test, unix))]
mod sdk_tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn fixture() -> (tempfile::TempDir, Profile, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("sdk");
        fs::create_dir(&root).unwrap();
        let marker = base.join("probe-ran");
        let tool = root.join("probe");
        fs::write(
            &tool,
            format!(
                "#!/bin/sh\nprintf ran > '{}'\nprintf 'fixture 1.0\\n'\n",
                marker.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("compiler-library"), "reviewed library").unwrap();
        let roots = BTreeMap::from([(portable_path(&root), sdk_tree(&root).unwrap())]);
        let sdk = NativeSdkExpectation {
            sdk_id: "fixture".into(),
            sdk_version: "1.0".into(),
            sdk_content_sha256: NativeSdkExpectation::roots_digest(&roots).unwrap(),
            roots,
            environment: BTreeMap::from([("SDKROOT".into(), portable_path(&root))]),
            tool_sha256: BTreeMap::from([(
                portable_path(&tool),
                source::file_digest(&tool).unwrap(),
            )]),
        };
        let arch = Architecture::parse(std::env::consts::ARCH).unwrap();
        let profile = Profile {
            id: "fixture-native".into(),
            os: std::env::consts::OS.into(),
            arch,
            minimum_os: None,
            minimum_libc: None,
            windows_runtime: None,
            qualification: "Local probe-order regression fixture only".into(),
            environment: Environment::NativeSdk {
                os: std::env::consts::OS.into(),
                arch,
                sdk,
                tools: vec![],
            },
        };
        (temp, profile, root, marker)
    }
    fn sdk(profile: &Profile) -> &NativeSdkExpectation {
        match &profile.environment {
            Environment::NativeSdk { sdk, .. } => sdk,
            _ => unreachable!(),
        }
    }
    fn sdk_mut(profile: &mut Profile) -> &mut NativeSdkExpectation {
        match &mut profile.environment {
            Environment::NativeSdk { sdk, .. } => sdk,
            _ => unreachable!(),
        }
    }

    #[test]
    fn changed_library_is_rejected_before_unchanged_probe_can_run() {
        let (temp, profile, root, marker) = fixture();
        fs::write(root.join("compiler-library"), "changed dependency").unwrap();
        let logs = temp.path().join("invocation");
        fs::create_dir(&logs).unwrap();
        let error = native_sdk(sdk(&profile), &profile, &logs).unwrap_err();
        assert!(error.to_string().contains("changed roots"), "{error:#}");
        assert!(!marker.exists());
        let observed: NativeSdkObservation = io::read_json(&logs.join("native-sdk.json")).unwrap();
        assert!(observed.tool_versions.is_empty());
        assert_eq!(observed.tool_sha256, sdk(&profile).tool_sha256);
    }

    #[test]
    fn host_search_path_and_link_boundaries_precede_version_probes() {
        for case in ["host", "search", "link", "tool"] {
            let (temp, mut profile, root, marker) = fixture();
            match case {
                "host" => profile.os = "another-os".into(),
                "search" => {
                    sdk_mut(&mut profile).environment.insert(
                        "SDKROOT".into(),
                        portable_path(&temp.path().canonicalize().unwrap()),
                    );
                }
                "link" => {
                    symlink(&marker, root.join("outside-link")).unwrap();
                    fs::write(&marker, "sentinel").unwrap();
                }
                "tool" => {
                    let tool = root.join("probe");
                    fs::write(&tool, "#!/bin/sh\nexit 0\n").unwrap();
                    let sha = sdk_tree(&root).unwrap();
                    let sdk = sdk_mut(&mut profile);
                    sdk.roots.insert(portable_path(&root), sha);
                    sdk.sdk_content_sha256 =
                        NativeSdkExpectation::roots_digest(&sdk.roots).unwrap();
                }
                _ => unreachable!(),
            }
            let logs = temp.path().join("invocation");
            fs::create_dir(&logs).unwrap();
            assert!(
                native_sdk(sdk(&profile), &profile, &logs).is_err(),
                "{case}"
            );
            if case == "link" {
                assert_eq!(fs::read_to_string(marker).unwrap(), "sentinel");
            } else {
                assert!(!marker.exists(), "{case}");
            }
            assert!(!logs.join("sdk-logs/commands.json").exists(), "{case}");
        }
    }

    #[test]
    fn completion_rechecks_sdk_bytes_instead_of_reusing_the_prebuild_receipt() {
        let (temp, profile, root, marker) = fixture();
        let logs = temp.path().join("invocation");
        fs::create_dir(&logs).unwrap();
        let observed = native_sdk(sdk(&profile), &profile, &logs).unwrap();
        assert!(marker.exists());
        let environment = EnvironmentObservation::NativeSdk { sdk: observed };
        finish_native_sdk(&environment, &profile, &logs).unwrap();
        fs::write(
            root.join("compiler-library"),
            "hook changed compiler dependency",
        )
        .unwrap();
        // A saved observation alone still verifies, which was the original gap.
        verify_environment(&environment, &profile).unwrap();
        let error = finish_native_sdk(&environment, &profile, &logs).unwrap_err();
        assert!(format!("{error:#}").contains("payload cannot be checkpointed"));
        let after: NativeSdkObservation =
            io::read_json(&logs.join("native-sdk-after.json")).unwrap();
        assert_ne!(after.roots, sdk(&profile).roots);
    }
}
