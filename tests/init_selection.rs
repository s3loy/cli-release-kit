mod common;

use common::{Fixture, checked};
use relship::{config, model::Config};
use std::{
    fs,
    process::{Command, Output},
};

fn workspace() -> Fixture {
    let f = Fixture::new();
    fs::remove_file(f.root.join("release.toml")).unwrap();
    let manifest = f.root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        text.replace("[workspace]", "[workspace]\nmembers = [\"tools/*\"]"),
    )
    .unwrap();
    for (dir, name, src) in [
        ("writer's cli", "writer", "main.rs"),
        ("writer-tools", "writer-tools", "main.rs"),
        ("shared", "shared", "lib.rs"),
    ] {
        let member = f.root.join("tools").join(dir);
        fs::create_dir_all(member.join("src")).unwrap();
        let mut manifest =
            format!("[package]\nname = '{name}'\nversion = '1.2.3'\nedition = '2024'\n");
        if name == "writer" {
            manifest.push_str(
                "[features]\nextra = []\n[[bin]]\nname = 'helper'\npath = 'src/helper.rs'\nrequired-features = ['extra']\n",
            );
            fs::write(
                member.join("src/helper.rs"),
                "fn main() { println!(\"helper 1.2.3\"); }\n",
            )
            .unwrap();
        }
        fs::write(member.join("Cargo.toml"), manifest).unwrap();
        fs::write(
            member.join("src").join(src),
            format!("fn main() {{ println!(\"{name} 1.2.3\"); }}\n"),
        )
        .unwrap();
    }
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    f.commit();
    f
}

fn init(f: &Fixture, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_relship"))
        .current_dir(&f.root)
        .arg("init")
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn preview_is_the_exact_contract_and_never_overwrites_user_edits() {
    let f = workspace();
    let contract = f.root.join("release.toml");
    let preview = success(init(&f, &["--print", "--package", "writer"]));
    assert!(!contract.exists());
    let text = std::str::from_utf8(&preview).unwrap();
    let config: Config = toml::from_str(text).unwrap();
    config::validate(&config).unwrap();
    assert_eq!(config.products.len(), 1);
    let selected = &config.products[0];
    assert_eq!(selected.package, "writer");
    assert_eq!(selected.manifest, "tools/writer's cli/Cargo.toml");
    assert_eq!(selected.binaries, ["writer", "helper"]);
    assert!(text.contains("writer/helper requires Cargo features [\"extra\"]"));
    assert!(selected.features.is_empty());
    assert!(selected.assets.is_empty() && selected.checks.is_empty() && config.prepare.is_empty());
    assert_eq!(selected.version_args, ["--version"]);
    success(init(&f, &["--package", "writer"]));
    assert_eq!(fs::read(&contract).unwrap(), preview);
    fs::write(&contract, "unfinished manual edit\n").unwrap();
    assert_eq!(
        success(init(&f, &["--print", "--package", "writer"])),
        preview
    );
    assert!(!init(&f, &["--package", "writer"]).status.success());
    assert_eq!(
        fs::read_to_string(&contract).unwrap(),
        "unfinished manual edit\n"
    );
}

#[test]
fn cargo_default_run_takes_priority_over_the_package_name() {
    let f = workspace();
    let member = f.root.join("tools/writer's cli");
    let manifest = member.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        text.replace("[package]", "[package]\ndefault-run = 'zebra'"),
    )
    .unwrap();
    fs::create_dir(member.join("src/bin")).unwrap();
    fs::write(member.join("src/bin/zebra.rs"), "fn main() {}\n").unwrap();
    let preview = success(init(&f, &["--print", "--package", "writer"]));
    let config: Config = toml::from_str(std::str::from_utf8(&preview).unwrap()).unwrap();
    assert_eq!(config.products[0].binaries, ["zebra", "helper", "writer"]);
}

#[test]
fn doctor_and_plan_catch_disabled_binary_features_before_rehearsal() {
    let f = workspace();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_relship"))
            .current_dir(&f.root)
            .args(args)
            .output()
            .unwrap()
    };
    success(init(&f, &["--package", "writer"]));
    f.commit();
    let blocked = cli(&["doctor", "--json"]);
    assert!(!blocked.status.success());
    let report: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(report["ready_to_plan"], false);
    let detail = report["checks"]["planning"]["detail"].as_str().unwrap();
    for expected in ["writer", "helper", "extra", "release.toml"] {
        assert!(detail.contains(expected), "{detail}");
    }
    let plan = ["plan", "--output", "target/plan.json"];
    assert!(!cli(&plan).status.success());
    assert!(!f.root.join("target/plan.json").exists());

    let manifest = f.root.join("tools/writer's cli/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        text.replace(
            "[features]",
            "[features]\ndefault = ['full']\nfull = ['extra']",
        ),
    )
    .unwrap();
    f.commit();
    success(cli(&["doctor", "--json"]));
    f.replace("default-features = true", "default-features = false");
    assert!(!cli(&plan).status.success());
    f.replace("features = []", "features = [\"full\"]");
    success(cli(&plan));
    success(cli(&[
        "rehearse",
        "--plan",
        "target/plan.json",
        "--output",
        "target/attempt",
    ]));
    success(cli(&["verify", "--output", "target/attempt"]));
}

#[test]
fn local_binary_requirements_match_cargo_for_dependency_features() {
    let f = workspace();
    success(init(&f, &["--package", "writer"]));
    let host = &config::load(&f.root).unwrap().targets[0];
    let writer = f.root.join("tools/writer's cli/Cargo.toml");
    let template = fs::read_to_string(&writer).unwrap();
    let shared = f.root.join("tools/shared/Cargo.toml");
    let library = fs::read_to_string(&shared).unwrap();
    fs::write(shared, format!("{library}[features]\nstd = []\n")).unwrap();
    // Another workspace member enables extra, including through a dev-only
    // edge. Neither edge belongs to the selected binary's release build.
    let tools = f.root.join("tools/writer-tools/Cargo.toml");
    let other = fs::read_to_string(&tools).unwrap();
    fs::write(
        tools,
        format!("{other}[dependencies]\nwriter = {{ path = \"../writer's cli\", features = ['extra'] }}\n"),
    )
    .unwrap();
    fs::write(f.root.join("tools/writer-tools/src/lib.rs"), "").unwrap();
    fs::write(f.root.join("tools/writer's cli/src/lib.rs"), "").unwrap();

    // Rename the dependency to the same name as helper's required feature.
    // Use a real single-package build as the independent control for each case.
    for (optional, default, local, expected) in [
        (false, "'extra/std'", "extra = []", false),
        (false, "'extra/std', 'extra'", "extra = []", true),
        (true, "'extra/std'", "", true),
        (true, "'extra?/std'", "", false),
        (true, "'dep:extra'", "extra = ['dep:extra']", false),
        (
            true,
            "'dep:extra', 'extra?/std'",
            "extra = ['dep:extra']",
            false,
        ),
        (true, "'extra/std'", "extra = ['dep:extra']", true),
    ] {
        let definitions = format!(
            "[dev-dependencies]\nwriter-tools = {{ path = '../writer-tools' }}\n\
             [dependencies]\nextra = {{ package = 'shared', path = '../shared', optional = {optional} }}\n\
             [features]\ndefault = [{default}]\n{local}"
        );
        fs::write(
            &writer,
            template.replace("[features]\nextra = []", &definitions),
        )
        .unwrap();
        checked(
            Command::new("cargo")
                .args(["generate-lockfile", "--offline"])
                .current_dir(&f.root),
        );
        f.commit();
        let build = Command::new("cargo")
            .args([
                "build",
                "--offline",
                "--locked",
                "--release",
                "--package",
                "writer",
                "--bin",
                "helper",
                "--target",
                host,
                "--target-dir",
            ])
            .arg(f.output("cargo-control"))
            .current_dir(&f.root)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&build.stderr);
        assert_eq!(build.status.success(), expected, "{definitions}\n{stderr}");
        if !expected {
            assert!(
                stderr.contains("requires the features") && stderr.contains("extra"),
                "{stderr}"
            );
        }
        for args in [["doctor", "--json"], ["plan", "--json"]] {
            let result = Command::new(env!("CARGO_BIN_EXE_relship"))
                .current_dir(&f.root)
                .args(args)
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&result.stderr);
            assert_eq!(
                result.status.success(),
                build.status.success(),
                "{args:?}\n{definitions}\n{error}"
            );
            if args[0] == "doctor" {
                let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
                assert_eq!(report["ready_to_plan"], expected);
            } else if !expected {
                assert!(
                    error.contains("helper") && error.contains("disabled feature extra"),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn feature_checks_resolve_each_target_without_writing_into_the_checkout() {
    let f = workspace();
    success(init(&f, &["--package", "writer"]));
    let mut config = config::load(&f.root).unwrap();
    let host = &config.targets[0];
    let other = if host.contains("windows") {
        "aarch64-apple-darwin"
    } else {
        "x86_64-pc-windows-msvc"
    };
    let manifest = f.root.join("tools/writer's cli/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        text.replace(
            "[features]\nextra = []",
            &format!(
                "[target.'{host}'.dependencies]\nextra = {{ package = 'shared', path = '../shared', optional = true }}\n\
                 [features]\ndefault = ['extra/std']"
            ),
        ),
    )
    .unwrap();
    let shared = f.root.join("tools/shared/Cargo.toml");
    let library = fs::read_to_string(&shared).unwrap();
    fs::write(shared, format!("{library}[features]\nstd = []\n")).unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    f.commit();
    relship::plan::create(&f.root).unwrap();
    config.targets.push(other.to_owned());
    fs::write(
        f.root.join("release.toml"),
        toml::to_string(&config).unwrap(),
    )
    .unwrap();
    f.commit();
    let error = relship::plan::create(&f.root).unwrap_err().to_string();
    assert!(
        error.contains("disabled feature extra") && error.contains(other),
        "{error}"
    );
    assert!(!f.root.join("target").exists());
}

#[test]
fn repeated_package_selectors_preserve_workspace_order_and_skip_libraries() {
    let f = workspace();
    let all = success(init(&f, &["--print"]));
    let mut expected: Config = toml::from_str(std::str::from_utf8(&all).unwrap()).unwrap();
    assert_eq!(expected.products.len(), 3);
    assert!(expected.products.iter().all(|p| p.package != "shared"));
    expected.products.retain(|p| p.package != "writer");
    let preview = success(init(
        &f,
        &[
            "--print",
            "--package",
            "writer-tools",
            "--package",
            "sparrow",
        ],
    ));
    success(init(
        &f,
        &["--package", "sparrow", "--package", "writer-tools"],
    ));
    assert_eq!(fs::read(f.root.join("release.toml")).unwrap(), preview);
    assert_eq!(config::load(&f.root).unwrap(), expected);
}

#[test]
fn invalid_selection_is_all_or_nothing() {
    let f = workspace();
    for (name, message) in [
        ("missing", "unknown workspace package"),
        ("shared", "no binaries"),
        ("sparrow", "duplicate package selection"),
        ("writer*", "invalid identifier"),
        ("writer\nextra", "invalid identifier"),
    ] {
        for print in [true, false] {
            let mut args = vec!["--package", "sparrow", "--package", name];
            if print {
                args.push("--print");
            }
            let result = init(&f, &args);
            let error = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success() && result.stdout.is_empty(),
                "{error}"
            );
            assert!(
                error.contains(message) && !error.contains("writer\nextra"),
                "{error}"
            );
            assert!(!f.root.join("release.toml").exists());
        }
    }
}
