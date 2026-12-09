mod common;
use common::{Fixture, checked};
use relship::{
    config, execute,
    model::{Plan, Receipt},
    plan, verify,
};
use std::{fs, process::Command};

#[test]
fn public_cli_builds_and_verifies_without_cargo_or_dist_on_verify_path() {
    let f = Fixture::new();
    let plan_path = f.output("plan.json");
    let out = f.cli(&["plan", "--output", plan_path.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let saved: Plan = serde_json::from_slice(&fs::read(&plan_path).unwrap()).unwrap();
    let output = f.output("attempt");
    let out = f.cli(&[
        "rehearse",
        "--plan",
        plan_path.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let receipt: Receipt = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(receipt.status, "verified");
    assert!(!receipt.publication_ready);
    assert_eq!(receipt.plan_id, saved.id);
    assert!(output.join("logs/commands.json").exists());
    assert!(!f.root.join("dist-workspace.toml").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let minimal_path = f.output("git-only");
        fs::create_dir(&minimal_path).unwrap();
        let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|p| p.join("git"))
            .find(|p| p.is_file())
            .unwrap();
        symlink(git, minimal_path.join("git")).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_relship"))
            .arg("--project")
            .arg(&f.root)
            .arg("verify")
            .arg("--output")
            .arg(&output)
            .env("PATH", minimal_path)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let archive = output.join("verified").join(&receipt.artifacts[0].filename);
    let original = fs::read(&archive).unwrap();
    fs::write(&archive, b"tampered").unwrap();
    assert!(verify::verify(&f.root, &output).is_err());
    fs::write(&archive, &original).unwrap();
    let scratch = output.join("verified/scratch.txt");
    fs::write(&scratch, "leak").unwrap();
    assert!(verify::verify(&f.root, &output).is_err());
    fs::remove_file(scratch).unwrap();
    let checksum = output.join("verified/SHA256SUMS");
    let original_sum = fs::read(&checksum).unwrap();
    fs::write(&checksum, "").unwrap();
    assert!(verify::verify(&f.root, &output).is_err());
    fs::write(&checksum, original_sum).unwrap();
    assert!(verify::verify(&f.root, &output).is_ok());
    assert!(execute::run(&f.root, &saved, &output, false).is_err());
}

#[test]
fn plan_identity_is_portable_and_changes_are_rejected() {
    let f = Fixture::new();
    let original = plan::create(&f.root).unwrap();
    let other = f.output("other");
    checked(
        Command::new("git")
            .arg("clone")
            .arg("--quiet")
            .arg(&f.root)
            .arg(&other),
    );
    assert_eq!(original.id, plan::create(&other).unwrap().id);
    let mut bad = original.clone();
    bad.outputs[0].filename = "different.tar.gz".into();
    assert!(plan::validate_saved(&f.root, &bad).is_err());
    bad.id = plan::id(&bad).unwrap();
    assert!(plan::validate_saved(&f.root, &bad).is_err());
    let mut wrong_version = original.clone();
    wrong_version.products[0].version = "sparrow".into();
    wrong_version.outputs =
        plan::outputs(&wrong_version.products, &wrong_version.config.targets).unwrap();
    wrong_version.id = plan::id(&wrong_version).unwrap();
    let error = plan::validate_saved(&f.root, &wrong_version).unwrap_err();
    assert!(error.to_string().contains("version differs"), "{error}");
    fs::write(f.root.join("README.md"), "changed").unwrap();
    assert!(plan::validate_saved(&f.root, &original).is_err());
    assert!(plan::create(&f.root).is_err());
}

#[test]
fn strict_contract_and_source_boundaries_fail_before_build() {
    let f = Fixture::new();
    f.replace("schema = 1", "schema = 2");
    assert!(config::load(&f.root).is_err());
    f.replace("schema = 2", "schema = 1\nunsupported = true");
    assert!(config::load(&f.root).is_err());
    f.replace("\nunsupported = true", "");
    f.replace("path = \"README.md\"", "path = \"../escape\"");
    assert!(config::load(&f.root).is_err());
    f.replace("path = \"../escape\"", "path = \"sparrow\"");
    assert!(config::load(&f.root).is_err());
    f.replace("path = \"sparrow\"", "path = \"README.md\"");
    fs::write(f.root.join("untracked.rs"), "untracked").unwrap();
    assert!(plan::create(&f.root).is_err());
    fs::remove_file(f.root.join("untracked.rs")).unwrap();
    fs::write(f.root.join(".gitignore"), "/target/\nsecret-input.txt\n").unwrap();
    f.commit();
    fs::write(f.root.join("secret-input.txt"), "ignored").unwrap();
    assert!(plan::create(&f.root).is_err());
}

#[test]
fn external_local_dependencies_are_not_part_of_a_release_plan() {
    let f = Fixture::new();
    let dep = f.output("outside");
    fs::create_dir_all(dep.join("src")).unwrap();
    fs::write(
        dep.join("Cargo.toml"),
        "[package]\nname=\"outside\"\nversion=\"0.1.0\"\nedition=\"2024\"\n",
    )
    .unwrap();
    fs::write(dep.join("src/lib.rs"), "pub fn outside() {}\n").unwrap();
    let manifest = f.root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        manifest,
        format!("{text}\n[dependencies]\noutside = {{path=\"../outside\"}}\n"),
    )
    .unwrap();
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    f.commit();
    assert!(plan::create(&f.root).is_err());
}

#[test]
fn saved_plan_cannot_redirect_to_a_same_named_unused_manifest() {
    let f = Fixture::new();
    fs::create_dir_all(f.root.join("fixtures/other")).unwrap();
    fs::write(
        f.root.join("fixtures/other/Cargo.toml"),
        "[package]\nname=\"sparrow\"\nversion=\"0.4.20\"\n",
    )
    .unwrap();
    f.commit();
    let mut saved = plan::create(&f.root).unwrap();
    saved.products[0].manifest = "fixtures/other/Cargo.toml".into();
    saved.products[0].version = "0.4.20".into();
    saved.outputs = plan::outputs(&saved.products, &saved.config.targets).unwrap();
    saved.id = plan::id(&saved).unwrap();
    let error = plan::validate_saved(&f.root, &saved).unwrap_err();
    assert!(error.to_string().contains("manifest differs"), "{error}");
}

#[test]
fn workspace_manifest_mapping_inherited_versions_and_multiple_binaries_are_executed() {
    let f = Fixture::new();
    let manifest = f.root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace(
            "[workspace]",
            "[workspace]\nmembers=[\"crates/wing\"]\n[workspace.package]\nversion=\"0.4.2\"",
        ),
    )
    .unwrap();
    fs::create_dir_all(f.root.join("crates/wing/src/bin")).unwrap();
    fs::write(
        f.root.join("crates/wing/Cargo.toml"),
        "[package]\nname=\"wing\"\nversion.workspace=true\nedition=\"2024\"\n[features]\nloud=[]\n",
    )
    .unwrap();
    for name in ["wing", "wing-helper"] {
        fs::write(
            f.root.join(format!("crates/wing/src/bin/{name}.rs")),
            format!("fn main() {{ println!(\"{name} 0.4.2\"); }}\n"),
        )
        .unwrap();
    }
    checked(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&f.root),
    );
    fs::remove_file(f.root.join("release.toml")).unwrap();
    assert!(f.cli(&["init"]).status.success());
    f.replace("default-features = true", "default-features = false");
    f.replace("features = []", "features = [\"loud\"]");
    let saved = plan::create(&f.root).unwrap();
    assert_eq!(saved.products.len(), 2);
    assert!(
        saved
            .products
            .iter()
            .any(|p| p.manifest == "crates/wing/Cargo.toml")
    );
    assert!(saved.products.iter().all(|p| p.version == "0.4.2"));
    let output = f.output("workspace-attempt");
    let receipt = execute::run(&f.root, &saved, &output, false).unwrap();
    assert_eq!(receipt.artifacts.len(), 2);
    assert!(verify::verify(&f.root, &output).is_ok());
}
