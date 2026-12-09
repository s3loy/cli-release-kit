use relship::settings::{self, Document, ProductSelection};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const V1: &str = r#"# Project release settings; keep this comment.
schema = 1
targets = ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] # archive targets
timeout-seconds = 900
generated = ["target/generated"]

[[prepare]]
command = ["python3", "release/prepare.py"]

# Product resources and behavior belong to the consumer.
[[products]]
package = "bird"
binaries = ["bird"]
features = ["cli"]
default-features = false
assets = [{ source = "LICENSE", path = "licenses/LICENSE" }, { source = "resources/manual.txt", path = "share/manual.txt" }]
checks = [{ command = ["{binary}", "--check"] }]
version-args = ["version"]
"#;

const V2: &str = r#"# Mixed Rust and Go configuration.
schema = 2
targets = [
  { os = "linux", arch = "x86_64", abi = "gnu" },
  { os = "linux", arch = "x86_64" },
  { os = "macos", arch = "aarch64" },
]
timeout-seconds = 900

# Rust resources must survive settings edits.
[[products]]
id = "rustbird"
directory = "tools/rust"
binaries = ["rustbird"]
targets = ["linux-x86_64-gnu", "macos-aarch64"]
assets = [{ source = "resources/logo.svg", path = "share/logo.svg" }]
prepare = [{ command = ["python3", "release/prepare.py"] }]
checks = [{ command = ["{binary}", "--json"] }]
build = { kind = "rust", package = "rustbird", features = ["cli"], default-features = false }

[[products]]
id = "gobird"
directory = "tools/go"
binaries = ["gobird"]
targets = ["linux-x86_64", "macos-aarch64"]
assets = [{ source = "LICENSE", path = "LICENSE" }]
build = { kind = "go", version = "0.4.2", packages = ["./cmd/gobird"], ldflags = ["-X", "main.version=0.4.2"] }
"#;

fn fixture(text: &str) -> (TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("consumer");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("release.toml"), text).unwrap();
    (temp, root)
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| (*s).into()).collect()
}

fn assert_no_temporary_files(root: &Path) {
    let names: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec!["release.toml"]);
}

#[test]
fn catalogs_only_claim_existing_platforms_architectures_and_archive_formats() {
    assert_eq!(
        settings::operating_systems()
            .iter()
            .filter(|c| c.available)
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        ["linux", "windows", "macos"]
    );
    assert!(
        settings::operating_systems()
            .iter()
            .filter(|c| !c.available)
            .all(|c| c.reason.is_some())
    );
    assert_eq!(
        settings::architectures()
            .iter()
            .filter(|c| c.available)
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        ["x86_64", "aarch64"]
    );
    assert_eq!(
        settings::package_formats()
            .iter()
            .filter(|c| c.available)
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        ["tar.gz", "zip"]
    );
    for format in [
        "deb", "rpm", "apk", "pacman", "ipk", "pkg", "dmg", "msi", "msix", "exe",
    ] {
        let capability = settings::package_formats()
            .iter()
            .find(|c| c.id == format)
            .unwrap();
        assert!(!capability.available);
        assert!(
            capability
                .reason
                .unwrap()
                .to_ascii_lowercase()
                .contains("unavailable")
        );
    }
}

#[test]
fn architecture_aliases_normalize_and_arm32_stays_explicitly_unsupported() {
    for alias in ["x86_64", "x64", "amd64", "AMD64"] {
        assert_eq!(settings::normalize_arch(alias).unwrap(), "x86_64");
    }
    for alias in ["aarch64", "arm64", "ARM64"] {
        assert_eq!(settings::normalize_arch(alias).unwrap(), "aarch64");
    }
    for arch in [
        "arm", "arm32", "aarch32", "armv6", "armv6l", "armv7", "armv7l", "armhf", "armel",
    ] {
        assert!(
            settings::normalize_arch(arch)
                .unwrap_err()
                .to_string()
                .contains("ARM32")
        );
    }
}

#[test]
fn schema1_deduplicates_aliases_without_dropping_resources_hooks_or_comments() {
    let (_temp, root) = fixture(V1);
    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&[
            "amd64-unknown-linux-gnu",
            "x64-unknown-linux-gnu",
            "arm64-pc-windows-msvc",
        ]))
        .unwrap();
    assert_eq!(proposal.old_text(), V1);
    assert_eq!(fs::read_to_string(root.join("release.toml")).unwrap(), V1);
    assert!(
        proposal
            .new_text()
            .contains("# Project release settings; keep this comment.")
    );
    assert!(proposal.new_text().contains("# archive targets"));
    assert!(
        proposal
            .new_text()
            .contains(V1.split("\n[[prepare]]").nth(1).unwrap())
    );
    assert!(!proposal.new_text().contains("amd64"));
    document.save(&proposal).unwrap();
    let config = relship::config::load(&root).unwrap();
    assert_eq!(
        config.targets,
        strings(&["x86_64-unknown-linux-gnu", "aarch64-pc-windows-msvc"])
    );
    assert_eq!(config.products[0].assets.len(), 2);
    assert_eq!(config.prepare[0].command[1], "release/prepare.py");
    assert_no_temporary_files(&root);
}

#[test]
fn proposals_and_cancellation_are_read_only_and_unchanged_choices_preserve_bytes() {
    for text in [V1, V2] {
        let (_temp, root) = fixture(text);
        let document = Document::load(&root).unwrap();
        let proposal = document.proposal(&document.current_targets()).unwrap();
        assert!(!proposal.changed());
        assert_eq!(proposal.new_text(), text);
        drop(proposal);
        assert_eq!(fs::read_to_string(root.join("release.toml")).unwrap(), text);
        assert_no_temporary_files(&root);
    }
}

#[test]
fn schema2_reconciles_removed_scopes_and_preserves_all_other_product_settings() {
    let (_temp, root) = fixture(V2);
    let old = relship::v2::contract::load(&root).unwrap();
    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["linux-amd64-gnu", "linux-x64", "linux-x86_64"]))
        .unwrap();
    assert_eq!(proposal.product_changes().len(), 2);
    for change in proposal.product_changes() {
        assert!(change.old_explicit && change.new_explicit);
        assert_eq!(change.old_targets.len(), 2);
        assert_eq!(change.new_targets.len(), 1);
    }
    document.save(&proposal).unwrap();
    let new = relship::v2::contract::load(&root).unwrap();
    assert_eq!(new.targets.len(), 2);
    for (before, after) in old.products.iter().zip(&new.products) {
        let mut expected = before.clone();
        expected.targets.retain(|key| !key.starts_with("macos"));
        assert_eq!(&expected, after);
    }
    let saved = fs::read_to_string(root.join("release.toml")).unwrap();
    assert!(saved.contains("# Rust resources must survive settings edits."));
    assert!(saved.contains("resources/logo.svg"));
}

#[test]
fn explicit_product_scopes_never_implicitly_become_all_targets_or_widen() {
    let (_temp, root) = fixture(V2);
    let document = Document::load(&root).unwrap();
    let error = document.proposal(&strings(&["linux-x86_64"])).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("rustbird would have no selected targets")
    );
    let mut targets = document.current_targets();
    targets.push("windows-arm64-msvc".into());
    let proposal = document.proposal(&targets).unwrap();
    assert!(proposal.product_changes().is_empty());
    assert!(
        proposal
            .new_text()
            .contains("targets = [\"linux-x86_64-gnu\", \"macos-aarch64\"]")
    );
    assert!(proposal.new_text().contains("arch = \"aarch64\""));
    assert_eq!(fs::read_to_string(root.join("release.toml")).unwrap(), V2);
}

#[test]
fn explicit_scope_edit_can_assign_new_compatible_targets_to_each_builder() {
    let (_temp, root) = fixture(V2);
    let document = Document::load(&root).unwrap();
    let selected = strings(&["windows-amd64-msvc", "windows-x64"]);
    let scopes = [
        ProductSelection {
            product: "rustbird".into(),
            targets: Some(strings(&["windows-x64-msvc", "windows-amd64-msvc"])),
        },
        ProductSelection {
            product: "gobird".into(),
            targets: Some(strings(&["windows-amd64"])),
        },
    ];
    let proposal = document.proposal_with_scopes(&selected, &scopes).unwrap();
    assert_eq!(proposal.product_changes().len(), 2);
    document.save(&proposal).unwrap();
    let config = relship::v2::contract::load(&root).unwrap();
    assert_eq!(
        config.products[0].targets,
        strings(&["windows-x86_64-msvc"])
    );
    assert_eq!(config.products[1].targets, strings(&["windows-x86_64"]));
    assert_eq!(config.products[0].assets[0].source, "resources/logo.svg");
}

#[test]
fn scope_editor_rejects_unknown_duplicate_empty_outside_and_incompatible_assignments() {
    let (_temp, root) = fixture(V2);
    let document = Document::load(&root).unwrap();
    let selected = document.current_targets();
    let scope = |product: &str, targets: Option<Vec<String>>| ProductSelection {
        product: product.into(),
        targets,
    };
    for scopes in [
        vec![scope("missing", None)],
        vec![scope("gobird", None), scope("gobird", None)],
        vec![scope("gobird", Some(vec![]))],
        vec![scope("gobird", Some(strings(&["windows-x86_64"])))],
        vec![scope("gobird", Some(strings(&["linux-x86_64-gnu"])))],
        vec![scope("rustbird", Some(strings(&["linux-x86_64"])))],
        vec![scope("rustbird", None)],
    ] {
        assert!(
            document.proposal_with_scopes(&selected, &scopes).is_err(),
            "{scopes:?}"
        );
    }
    assert_eq!(fs::read_to_string(root.join("release.toml")).unwrap(), V2);
}

#[test]
fn pure_go_scopes_can_deliberately_return_to_inheritance() {
    let text = "schema = 2\ntargets = [{os = 'linux', arch = 'x86_64'}, {os = 'windows', arch = 'aarch64'}]\n[[products]]\nid = 'go'\nbinaries = ['go']\ntargets = ['linux-x86_64']\nbuild = {kind = 'go', version = '1.0.0', packages = ['.']}\n";
    let (_temp, root) = fixture(text);
    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal_with_scopes(
            &document.current_targets(),
            &[ProductSelection {
                product: "go".into(),
                targets: None,
            }],
        )
        .unwrap();
    assert!(proposal.product_changes()[0].old_explicit);
    assert!(!proposal.product_changes()[0].new_explicit);
    document.save(&proposal).unwrap();
    assert!(
        relship::v2::contract::load(&root).unwrap().products[0]
            .targets
            .is_empty()
    );
    assert!(!Document::load(&root).unwrap().product_scopes()[0].explicit);
}

#[test]
fn compatible_target_choices_expose_builder_and_abi_boundaries() {
    let (_temp, root) = fixture(V2);
    let document = Document::load(&root).unwrap();
    let scopes = document.product_scopes();
    let rust = scopes.iter().find(|s| s.product == "rustbird").unwrap();
    let go = scopes.iter().find(|s| s.product == "gobird").unwrap();
    assert!(rust.compatible_targets.contains(&"linux-x86_64-gnu".into()));
    assert!(!rust.compatible_targets.contains(&"linux-x86_64".into()));
    assert!(go.compatible_targets.contains(&"linux-x86_64".into()));
    assert!(!go.compatible_targets.contains(&"linux-x86_64-gnu".into()));
    assert!(rust.compatible_targets.contains(&"macos-aarch64".into()));
    assert!(go.compatible_targets.contains(&"macos-aarch64".into()));
    let pure_go = "schema=2\ntargets=[{os='linux',arch='x86_64'}]\n[[products]]\nid='go'\nbinaries=['go']\nbuild={kind='go',version='1.0.0',packages=['.']}\n";
    let (_temp, root) = fixture(pure_go);
    let go_document = Document::load(&root).unwrap();
    let unavailable = go_document
        .target_choices()
        .into_iter()
        .find(|t| t.key == "linux-x86_64-gnu")
        .unwrap();
    assert!(!unavailable.available);
    assert!(unavailable.reason.is_some());
    assert!(
        go_document
            .proposal(&strings(&["linux-x86_64-gnu"]))
            .is_err()
    );
}

#[test]
fn supported_schemas_use_real_contract_validation_and_deny_unknown_fields() {
    let v3 = V2.replace("schema = 2", "schema = 3");
    let (_temp, root) = fixture(&v3);
    assert_eq!(Document::load(&root).unwrap().schema(), 3);
    for invalid in [
        V1.replace("timeout-seconds = 900", "timeout-seconds = 0"),
        V1.replace("x86_64-unknown-linux-gnu", "armv7-unknown-linux-gnu"),
        V1.replace("schema = 1", "schema = 1\nunknown = true"),
        V1.replace(
            "features = [\"cli\"]",
            "features = [\"cli\"]\nformats = ['deb']",
        ),
        V2.replace("schema = 2", "schema = 2\nformats = ['rpm']"),
        V2.replace("abi = \"gnu\"", "abi = \"gnu\", unknown = true"),
        V2.replace("kind = \"rust\"", "kind = \"rust\", unknown = true"),
        V2.replace(
            "source = \"LICENSE\"",
            "source = \"LICENSE\", unknown = true",
        ),
        V2.replace("abi = \"gnu\"", "abi = \"msvc\""),
        V2.replace("schema = 2", "schema = 4"),
        v3.replace("schema = 3", "schema = 3\nunknown = true"),
        format!("{v3}\n[packaging.formats]\nlinux=['msi']\n"),
    ] {
        let (_temp, root) = fixture(&invalid);
        assert!(Document::load(&root).is_err(), "{invalid}");
    }
}

#[test]
fn invalid_target_selection_never_writes() {
    let (_temp, root) = fixture(V1);
    let document = Document::load(&root).unwrap();
    for targets in [
        vec![],
        strings(&["arm-unknown-linux-gnu"]),
        strings(&["x86_64-unknown-freebsd"]),
        strings(&["x86_64-pc-windows-gnu"]),
    ] {
        assert!(document.proposal(&targets).is_err());
    }
    assert_eq!(fs::read_to_string(root.join("release.toml")).unwrap(), V1);
    assert_no_temporary_files(&root);
}

#[test]
fn changed_file_is_never_overwritten_and_same_bytes_replacement_is_stale() {
    let (_temp, root) = fixture(V1);
    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    let external = format!("{V1}\n# External edit\n");
    fs::write(root.join("release.toml"), &external).unwrap();
    assert!(
        document
            .save(&proposal)
            .unwrap_err()
            .to_string()
            .contains("changed on disk")
    );
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        external
    );
    assert_no_temporary_files(&root);

    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    let replacement = root.join("replacement.toml");
    fs::write(&replacement, &external).unwrap();
    fs::rename(&replacement, root.join("release.toml")).unwrap();
    assert!(document.save(&proposal).is_err());
    assert_eq!(
        fs::read_to_string(root.join("release.toml")).unwrap(),
        external
    );
    assert_no_temporary_files(&root);
}

#[test]
fn proposals_are_bound_to_their_original_document() {
    let (_temp, root) = fixture(V1);
    let (_other_temp, other_root) = fixture(V1);
    let document = Document::load(&root).unwrap();
    let other = Document::load(&other_root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    assert!(other.save(&proposal).is_err());
    assert_eq!(
        fs::read_to_string(other_root.join("release.toml")).unwrap(),
        V1
    );
}

#[test]
fn array_of_target_tables_and_inline_products_preserve_untouched_text() {
    let text = "# AOT format\nschema=2\nproducts=[{id='go',binaries=['go'],targets=['linux-x86_64','macos-aarch64'],build={kind='go',version='1.0.0',packages=['.']}}]\n\n[[targets]]\nos='linux'\narch='x86_64' # retained architecture\n\n[[targets]]\nos='macos'\narch='aarch64'\n";
    let (_temp, root) = fixture(text);
    let document = Document::load(&root).unwrap();
    assert_eq!(
        document
            .proposal(&document.current_targets())
            .unwrap()
            .new_text(),
        text
    );
    let proposal = document
        .proposal_with_scopes(
            &strings(&["linux-x86_64", "windows-arm64"]),
            &[ProductSelection {
                product: "go".into(),
                targets: Some(strings(&["windows-aarch64"])),
            }],
        )
        .unwrap();
    assert!(
        proposal
            .new_text()
            .contains("arch='x86_64' # retained architecture")
    );
    document.save(&proposal).unwrap();
    assert_eq!(
        relship::v2::contract::load(&root).unwrap().products[0].targets,
        strings(&["windows-aarch64"])
    );
}

#[test]
fn unsafe_parent_traversal_and_nonregular_files_are_rejected() {
    let (_temp, root) = fixture(V1);
    assert!(Document::load(&root.join("..").join("consumer")).is_err());
    fs::remove_file(root.join("release.toml")).unwrap();
    fs::create_dir(root.join("release.toml")).unwrap();
    assert!(Document::load(&root).is_err());
}

#[cfg(unix)]
#[test]
fn symlink_config_root_ancestors_and_later_substitutions_are_rejected() {
    use std::os::unix::fs::symlink;
    let (_temp, root) = fixture(V1);
    let parent = root.parent().unwrap();
    let alias = parent.join("alias");
    symlink(&root, &alias).unwrap();
    assert!(Document::load(&alias).is_err());
    fs::create_dir(root.join("nested")).unwrap();
    assert!(Document::load(&alias.join("nested")).is_err());
    fs::remove_dir(root.join("nested")).unwrap();

    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    let actual = parent.join("actual.toml");
    fs::rename(root.join("release.toml"), &actual).unwrap();
    symlink(&actual, root.join("release.toml")).unwrap();
    assert!(Document::load(&root).is_err());
    assert!(document.save(&proposal).is_err());
    assert_eq!(fs::read_to_string(&actual).unwrap(), V1);
    fs::remove_file(root.join("release.toml")).unwrap();
    fs::rename(&actual, root.join("release.toml")).unwrap();

    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    let moved = parent.join("moved");
    fs::rename(&root, &moved).unwrap();
    symlink(&moved, &root).unwrap();
    assert!(document.save(&proposal).is_err());
    assert_eq!(fs::read_to_string(moved.join("release.toml")).unwrap(), V1);
}

#[cfg(unix)]
#[test]
fn atomic_save_preserves_permissions_and_rejects_replaced_parent_directory() {
    use std::os::unix::fs::PermissionsExt;
    let (_temp, root) = fixture(V1);
    fs::set_permissions(root.join("release.toml"), fs::Permissions::from_mode(0o640)).unwrap();
    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["x86_64-pc-windows-msvc"]))
        .unwrap();
    document.save(&proposal).unwrap();
    assert_eq!(
        fs::metadata(root.join("release.toml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );

    let document = Document::load(&root).unwrap();
    let proposal = document
        .proposal(&strings(&["aarch64-apple-darwin"]))
        .unwrap();
    let moved = root.parent().unwrap().join("moved");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir(&root).unwrap();
    fs::hard_link(moved.join("release.toml"), root.join("release.toml")).unwrap();
    assert!(
        document
            .save(&proposal)
            .unwrap_err()
            .to_string()
            .contains("directory changed")
    );
}
