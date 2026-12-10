use super::*;

pub(super) fn verify_container(
    observation: &EnvironmentObservation,
    pin: &ImagePin,
    arch: Architecture,
) -> Result<()> {
    if let EnvironmentObservation::Container { host, image } = observation {
        image.verify(pin)?;
        ensure!(
            host.os == "linux"
                && host.daemon_os == "linux"
                && host.arch == arch
                && host.daemon_arch == arch,
            "observed container host is not the planned native architecture"
        );
        Ok(())
    } else {
        anyhow::bail!("container environment observation is required")
    }
}
pub(super) fn verify_environment(
    observation: &EnvironmentObservation,
    profile: &Profile,
) -> Result<()> {
    match (&profile.environment, observation) {
        (Environment::LinuxContainer { image, .. }, _) => {
            verify_container(observation, image, profile.arch)
        }
        (
            Environment::NativeSdk { sdk, .. },
            EnvironmentObservation::NativeSdk { sdk: observed },
        ) => sdk.verify(observed, &profile.os, profile.arch),
        _ => anyhow::bail!("environment observation type differs from profile"),
    }
}
pub(super) fn validate_observation(
    observation: &BinaryObservation,
    profile: &Profile,
) -> Result<()> {
    if profile.os == "linux" {
        let allowed = [
            "libc.so.6",
            "libpthread.so.0",
            "libdl.so.2",
            "libm.so.6",
            "librt.so.1",
            "libutil.so.1",
            "libresolv.so.2",
            "libgcc_s.so.1",
            match profile.arch {
                Architecture::X86_64 => "ld-linux-x86-64.so.2",
                Architecture::Aarch64 => "ld-linux-aarch64.so.1",
            },
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        validate_linux_abi(observation, "2.17", &allowed)?;
    } else {
        for name in &observation.needed {
            let allowed = if profile.os == "windows" && profile.windows_runtime.is_some() {
                true
            } else if profile.os == "macos" {
                name.starts_with("/usr/lib/") || name.starts_with("/System/Library/Frameworks/")
            } else {
                let n = name.to_ascii_lowercase();
                n.starts_with("api-ms-win-")
                    || n.starts_with("ext-ms-win-")
                    || [
                        "kernel32.dll",
                        "advapi32.dll",
                        "ws2_32.dll",
                        "bcrypt.dll",
                        "ntdll.dll",
                        "crypt32.dll",
                        "secur32.dll",
                        "user32.dll",
                        "shell32.dll",
                        "ole32.dll",
                        "oleaut32.dll",
                        "normaliz.dll",
                        "iphlpapi.dll",
                        "ucrtbase.dll",
                        "msvcrt.dll",
                    ]
                    .contains(&n.as_str())
            };
            ensure!(
                allowed,
                "undeclared native runtime dependency {name}; a build-machine runtime cannot satisfy package delivery"
            );
        }
        ensure!(
            observation.arch == profile.arch,
            "native binary architecture differs"
        );
        if let Some(max) = &profile.minimum_os {
            let allowed = observation.needed.iter().cloned().collect();
            validate_native_abi(observation, max, &allowed)?;
        }
    }
    Ok(())
}
