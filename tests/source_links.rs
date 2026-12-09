#![cfg(unix)]
mod common;
use common::{Fixture, checked};
use relship::{plan, source};
use std::{fs, os::unix::fs::symlink, process::Command};

#[test]
fn opaque_source_links_bind_exact_text_without_reading_targets() {
    let f = Fixture::new();
    let outside = f.output("outside.txt");
    fs::write(&outside, "outside bytes\n").unwrap();
    symlink(&outside, f.root.join("outside-link")).unwrap();
    symlink("missing target\n", f.root.join("dangling-link")).unwrap();
    f.commit();
    let before = source::snapshot(&f.root).unwrap();
    assert_eq!(
        before.files["dangling-link"],
        source::digest(b"missing target\n")
    );
    assert_eq!(
        before.files["outside-link"],
        source::digest(outside.to_str().unwrap().as_bytes())
    );
    fs::write(&outside, "changed external bytes\n").unwrap();
    assert_eq!(before, source::snapshot(&f.root).unwrap());
    let saved = plan::create(&f.root).unwrap();
    checked(
        Command::new("git")
            .args(["update-index", "--assume-unchanged", "dangling-link"])
            .current_dir(&f.root),
    );
    fs::remove_file(f.root.join("dangling-link")).unwrap();
    symlink("missing target", f.root.join("dangling-link")).unwrap();
    let error = source::snapshot(&f.root).unwrap_err();
    assert!(error.to_string().contains("link text differs"), "{error}");
    assert!(plan::validate_saved(&f.root, &saved).is_err());
}

#[test]
fn asset_manifest_hook_and_cargo_entrypoint_links_are_rejected() {
    for kind in ["asset", "manifest", "hook", "entrypoint"] {
        let f = Fixture::new();
        match kind {
            "asset" => {
                fs::rename(f.root.join("README.md"), f.root.join("README-real.md")).unwrap();
                symlink("README-real.md", f.root.join("README.md")).unwrap();
            }
            "manifest" => {
                fs::rename(f.root.join("Cargo.toml"), f.root.join("Cargo-real.toml")).unwrap();
                symlink("Cargo-real.toml", f.root.join("Cargo.toml")).unwrap();
            }
            "hook" => {
                fs::create_dir(f.root.join("release")).unwrap();
                fs::write(f.root.join("release/check-real.sh"), "exit 0\n").unwrap();
                symlink("check-real.sh", f.root.join("release/check.sh")).unwrap();
                f.replace(
                    "assets = [",
                    "checks = [{command = [\"sh\", \"release/check.sh\"]}]\nassets = [",
                );
            }
            "entrypoint" => {
                fs::rename(f.root.join("src/main.rs"), f.root.join("src/main-real.rs")).unwrap();
                symlink("main-real.rs", f.root.join("src/main.rs")).unwrap();
            }
            _ => unreachable!(),
        }
        if kind != "hook" {
            f.commit();
        }
        assert!(
            source::snapshot(&f.root).is_ok(),
            "source-only link: {kind}"
        );
        let error = plan::create(&f.root).unwrap_err();
        assert!(error.to_string().contains("symlink"), "{kind}: {error:#}");
    }
}

#[test]
fn dangling_asset_and_generated_directory_links_fail_before_cleanup() {
    let f = Fixture::new();
    fs::remove_file(f.root.join("README.md")).unwrap();
    symlink("missing", f.root.join("README.md")).unwrap();
    f.commit();
    assert!(plan::create(&f.root).is_err());
    for parent_link in [false, true] {
        let f = Fixture::new();
        f.generated("mkdir -p target/assets\nprintf manual > target/assets/sparrow.1\n");
        let outside = f.output("precious");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), "keep\n").unwrap();
        if parent_link {
            symlink(&outside, f.root.join("target")).unwrap();
        } else {
            fs::create_dir(f.root.join("target")).unwrap();
            symlink(&outside, f.root.join("target/assets")).unwrap();
        }
        assert!(plan::create(&f.root).is_err());
        assert_eq!(fs::read_to_string(outside.join("keep")).unwrap(), "keep\n");
    }
}

#[test]
fn cargo_home_config_raw_symlink_aliases_are_rejected() {
    for parent_link in [false, true] {
        let f = Fixture::new();
        fs::create_dir(f.root.join("cargo-config")).unwrap();
        fs::write(f.root.join("cargo-config/config.toml"), "[build]\njobs=1\n").unwrap();
        f.commit();
        fs::create_dir(f.root.join("target")).unwrap();
        let home = f.root.join("target/cargo-home");
        if parent_link {
            symlink("../cargo-config", &home).unwrap();
        } else {
            fs::create_dir(&home).unwrap();
            symlink("../../cargo-config/config.toml", home.join("config.toml")).unwrap();
        }
        let out = f
            .command(&["plan"])
            .env("CARGO_HOME", &home)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("symlink"));
    }
}

#[test]
fn tracked_submodule_entries_remain_unsupported() {
    let f = Fixture::new();
    let head = checked(
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&f.root),
    );
    let oid = String::from_utf8(head.stdout).unwrap();
    checked(
        Command::new("git")
            .args([
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{},module", oid.trim()),
            ])
            .current_dir(&f.root),
    );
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
                "fixture submodule",
            ])
            .current_dir(&f.root),
    );
    assert!(source::snapshot(&f.root).is_err());
}

#[test]
fn required_lock_and_virtual_workspace_manifest_cannot_be_source_links() {
    let f = Fixture::new();
    let lock = f.output("outside.lock");
    fs::rename(f.root.join("Cargo.lock"), &lock).unwrap();
    symlink(&lock, f.root.join("Cargo.lock")).unwrap();
    f.commit();
    assert!(source::snapshot(&f.root).is_ok());
    let error = plan::create(&f.root).unwrap_err();
    assert!(error.to_string().contains("symlink"), "{error:#}");

    let f = Fixture::new();
    fs::create_dir_all(f.root.join("app/src")).unwrap();
    fs::rename(f.root.join("src/main.rs"), f.root.join("app/src/main.rs")).unwrap();
    fs::rename(f.root.join("Cargo.toml"), f.root.join("app/Cargo.toml")).unwrap();
    let app = f.root.join("app/Cargo.toml");
    fs::write(
        &app,
        fs::read_to_string(&app)
            .unwrap()
            .replace("[workspace]\n", ""),
    )
    .unwrap();
    fs::write(
        f.root.join("workspace-real.toml"),
        "[workspace]\nmembers=[\"app\"]\nresolver=\"3\"\n",
    )
    .unwrap();
    symlink("workspace-real.toml", f.root.join("Cargo.toml")).unwrap();
    f.replace(
        "package = \"sparrow\"",
        "package = \"sparrow\"\nmanifest = \"app/Cargo.toml\"",
    );
    assert!(source::snapshot(&f.root).is_ok());
    let error = plan::create(&f.root).unwrap_err();
    assert!(error.to_string().contains("symlink"), "{error:#}");
}
