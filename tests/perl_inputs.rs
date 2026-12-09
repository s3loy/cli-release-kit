use relship::compatibility::{Architecture, ToolInput, perl, validate_tool_input};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn profile(arch: &str) -> Value {
    serde_json::from_str::<Value>(perl::pins_json()).unwrap()["profiles"][arch].clone()
}

fn raw_inputs(arch: Architecture) -> BTreeMap<String, (String, String, String)> {
    perl::inputs(arch)
        .unwrap()
        .into_iter()
        .map(|input| {
            validate_tool_input(&input).unwrap();
            match input {
                ToolInput::Raw {
                    name,
                    filename,
                    url,
                    sha256,
                    ..
                } => (name, (filename, url, sha256)),
                _ => panic!("Perl supplement input must retain its original signed/raw bytes"),
            }
        })
        .collect()
}

#[test]
fn x86_perl_supplement_retains_the_experiment_package_closure() {
    let inputs = raw_inputs(Architecture::X86_64);
    assert_eq!(inputs.len(), 24);
    assert_eq!(
        inputs["perl-rpm-perl-Time-Piece"].0,
        "perl-Time-Piece-1.20.1-299.el7_9.x86_64.rpm"
    );
    assert_eq!(
        inputs["perl-rpm-perl-Time-Piece"].2,
        "16c4eac47cfb42c7b2453290f21172024727ffd7444425d48a2170493b43db78"
    );
    assert_eq!(
        inputs["perl-rpm-perl-devel"].2,
        "ed34b500e7e1951b8208f45e26b323c12c4fe5f89a8823445ddeeb1f28d5e93e"
    );
    let pin = profile("x86_64");
    let names: BTreeSet<_> = pin["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| package["name"].as_str().unwrap())
        .collect();
    let expected: BTreeSet<_> = [
        "perl-IPC-Cmd",
        "perl-ExtUtils-MakeMaker",
        "perl-Locale-Maketext-Simple",
        "perl-Module-Load-Conditional",
        "perl-Params-Check",
        "perl-ExtUtils-Install",
        "perl-ExtUtils-Manifest",
        "perl-Locale-Maketext",
        "perl-Module-CoreList",
        "perl-Module-Load",
        "perl-Module-Metadata",
        "perl-version",
        "perl-devel",
        "gdbm-devel",
        "libdb-devel",
        "perl-ExtUtils-ParseXS",
        "systemtap-sdt-devel",
        "pyparsing",
        "perl-Time-Piece",
    ]
    .into();
    assert_eq!(names, expected);
    assert!(
        pin["packages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|package| package["key_id"] == "f4a80eb5")
    );
}

#[test]
fn aarch64_uses_vendor_architecture_bytes_and_both_actual_signing_keys() {
    let inputs = raw_inputs(Architecture::Aarch64);
    assert_eq!(inputs.len(), 25);
    assert_eq!(
        inputs["perl-rpm-perl-Time-Piece"].0,
        "perl-Time-Piece-1.20.1-299.el7_9.aarch64.rpm"
    );
    assert_eq!(
        inputs["perl-rpm-perl-Time-Piece"].2,
        "b50ce810ce320041475319673162e1d9aeabd9cbf86407567ad29f5d0d5d1df2"
    );
    assert_eq!(
        inputs["perl-key-305d49d6"].2,
        "a771c9556de54a8eb6e3b39d56f8e76a67413b05819159dd871b9e1ab37732b6"
    );
    let pin = profile("aarch64");
    let packages = pin["packages"].as_array().unwrap();
    assert_eq!(
        packages
            .iter()
            .filter(|package| package["arch"] == "aarch64")
            .count(),
        6
    );
    for package in packages {
        let arch = package["arch"].as_str().unwrap();
        assert!(arch == "aarch64" || arch == "noarch");
        assert_eq!(
            package["key_id"],
            if arch == "aarch64" {
                "305d49d6"
            } else {
                "f4a80eb5"
            }
        );
        assert!(
            package["url"]
                .as_str()
                .unwrap()
                .contains("/altarch/7.9.2009/")
        );
    }
    assert!(
        pin["qualification"]
            .as_str()
            .unwrap()
            .contains("no ARM runtime qualification is claimed")
    );
}

#[test]
fn both_architectures_pin_repository_metadata_and_the_complete_module_probes() {
    for (arch, architecture) in [
        ("x86_64", Architecture::X86_64),
        ("aarch64", Architecture::Aarch64),
    ] {
        let pin = profile(arch);
        let inputs = raw_inputs(architecture);
        for repository in ["os", "updates"] {
            for kind in ["primary", "repomd"] {
                assert!(inputs.contains_key(&format!("perl-metadata-{repository}-{kind}")));
            }
        }
        let probes = pin["probe_modules"].as_array().unwrap();
        assert_eq!(probes.len(), 15);
        for required in ["IPC::Cmd", "Time::Piece", "Time::Seconds"] {
            assert!(probes.iter().any(|module| module == required));
        }
        for package in pin["packages"].as_array().unwrap() {
            assert!(package["requires"].is_array());
            assert!(package["provides"].is_array());
        }
    }
}

#[test]
fn bootstrap_is_bound_to_the_selected_pins_and_only_exports_perl_lookup() {
    for arch in [Architecture::X86_64, Architecture::Aarch64] {
        let commands = perl::bootstrap_commands(arch).unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(&commands[0][..2], &["python3", "-c"]);
        assert_eq!(commands[0][2], perl::bootstrap_script());
        let selected: Value = serde_json::from_str(&commands[0][3]).unwrap();
        assert_eq!(selected, profile(arch.name()));
    }
    let env = perl::environment();
    assert_eq!(env.len(), 1);
    let paths: Vec<_> = env["PERL5LIB"].split(':').collect();
    assert_eq!(paths.len(), 4);
    assert!(
        paths
            .iter()
            .all(|path| path.starts_with("/work/perl-dependencies/usr/")
                && !path.contains("include"))
    );
}
