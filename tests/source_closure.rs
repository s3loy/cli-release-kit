use relship::{
    cohort::run::clone_source_identity,
    model::{SourceIdentity, SubmoduleIdentity},
    source::{self, SourcePolicy},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const POLICY: SourcePolicy = SourcePolicy::PinnedRecursive;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            },
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn commit(root: &Path) {
    git(root, &["add", "--all"]);
    git(
        root,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ],
    );
}

fn init(root: &Path, file: &str) {
    fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q"]);
    fs::write(root.join(file), format!("{file} committed bytes\n")).unwrap();
    fs::write(root.join(".gitignore"), "/target/\n/hidden*\n").unwrap();
    commit(root);
}

fn local_clone(source: &Path, destination: &Path) {
    git(
        source.parent().unwrap(),
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            "--",
            source.to_str().unwrap(),
            destination.to_str().unwrap(),
        ],
    );
}

struct Fixture {
    _temp: TempDir,
    base: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let leaf = base.join("leaf-upstream");
        let child = base.join("child-upstream");
        let root = base.join("root");
        init(&leaf, "leaf.txt");
        init(&child, "child.txt");
        local_clone(&leaf, &child.join("nested"));
        fs::write(
            child.join(".gitmodules"),
            "[submodule \"leaf\"]\npath=nested\nurl=https://invalid.invalid/never-fetch-leaf\n",
        )
        .unwrap();
        commit(&child);
        init(&root, "root.txt");
        fs::create_dir(root.join("deps")).unwrap();
        local_clone(&child, &root.join("deps/child"));
        fs::remove_dir(root.join("deps/child/nested")).unwrap();
        local_clone(&leaf, &root.join("deps/child/nested"));
        fs::write(root.join(".gitmodules"), "[submodule \"child\"]\npath=deps/child\nurl=https://invalid.invalid/never-fetch-child\n").unwrap();
        commit(&root);
        Self {
            _temp: temp,
            base,
            root,
        }
    }

    fn child(&self) -> PathBuf {
        self.root.join("deps/child")
    }
    fn leaf(&self) -> PathBuf {
        self.child().join("nested")
    }
    fn snapshot(&self) -> anyhow::Result<SourceIdentity> {
        source::snapshot_with_policy(&self.root, &POLICY)
    }
    fn invocation(&self) -> PathBuf {
        let path = self.base.join("invocation");
        fs::create_dir(&path).unwrap();
        path
    }
}

#[test]
fn empty_submodule_map_keeps_legacy_identity_bytes() {
    let old = format!(
        r#"{{"commit":"{}","tree":"{}","files":{{"main.c":"{}"}}}}"#,
        "1".repeat(40),
        "2".repeat(40),
        "3".repeat(64)
    );
    let identity: SourceIdentity = serde_json::from_str(&old).unwrap();
    assert!(identity.submodules.is_empty());
    assert_eq!(serde_json::to_string(&identity).unwrap(), old);
}

#[test]
fn qualified_default_snapshot_matches_legacy_normal_source_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("normal");
    init(&root, "main.c");
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target/cache"), "ignored root cache").unwrap();
    let old = source::snapshot_plain(&root).unwrap();
    let new = source::snapshot_with_policy(&root, &SourcePolicy::Reject).unwrap();
    assert_eq!(
        serde_json::to_vec(&old).unwrap(),
        serde_json::to_vec(&new).unwrap()
    );
}

#[test]
fn recursive_capture_binds_every_gitlink_and_flattens_file_paths() {
    let f = Fixture::new();
    assert!(source::snapshot_plain(&f.root).is_err());
    let identity = f.snapshot().unwrap();
    assert_eq!(identity.submodules.len(), 2);
    assert_eq!(
        identity.submodules["deps/child"].commit,
        git(&f.child(), &["rev-parse", "HEAD"]).trim()
    );
    assert_eq!(
        identity.submodules["deps/child/nested"].tree,
        git(&f.leaf(), &["rev-parse", "HEAD^{tree}"]).trim()
    );
    assert_eq!(
        identity.files["deps/child/nested/leaf.txt"],
        source::digest(b"leaf.txt committed bytes\n")
    );
    source::validate_identity(&identity, &POLICY).unwrap();
    assert!(source::validate_identity(&identity, &SourcePolicy::Reject).is_err());
    fs::create_dir_all(f.root.join("target/generated")).unwrap();
    fs::write(
        f.root.join("target/generated/cache"),
        "ignored root build cache",
    )
    .unwrap();
    assert_eq!(f.snapshot().unwrap(), identity);
}

#[test]
fn local_clone_uses_no_submodule_urls_or_alternate_dependencies() {
    let f = Fixture::new();
    let identity = f.snapshot().unwrap();
    let alternates = f.root.join(".git/objects/info/alternates");
    fs::write(
        &alternates,
        format!("{}\n", f.base.join("child-upstream/.git/objects").display()),
    )
    .unwrap();
    let original_alternates = fs::read(&alternates).unwrap();
    let marker = f.base.join("alternate-command-ran");
    git(
        &f.root,
        &[
            "config",
            "core.alternateRefsCommand",
            &format!("touch {}", marker.display()),
        ],
    );
    let checkout = clone_source_identity(&f.root, &identity, &POLICY, 30, &f.invocation()).unwrap();
    assert_eq!(fs::read(&alternates).unwrap(), original_alternates);
    assert!(!marker.exists());
    for path in [
        checkout.clone(),
        checkout.join("deps/child"),
        checkout.join("deps/child/nested"),
    ] {
        assert!(!path.join(".git/objects/info/alternates").exists());
    }
    fs::rename(&f.root, f.base.join("source-hidden")).unwrap();
    fs::rename(f.base.join("child-upstream"), f.base.join("child-hidden")).unwrap();
    fs::rename(f.base.join("leaf-upstream"), f.base.join("leaf-hidden")).unwrap();
    assert_eq!(
        source::snapshot_with_policy(&checkout, &POLICY).unwrap(),
        identity
    );
}

#[test]
fn uninitialized_wrong_and_hidden_child_inputs_are_rejected() {
    for case in [
        "uninitialized",
        "wrong-head",
        "nested-wrong-head",
        "assume-unchanged",
        "untracked",
        "ignored",
        "child-target",
    ] {
        let f = Fixture::new();
        match case {
            "uninitialized" => {
                fs::remove_dir_all(f.child()).unwrap();
                fs::create_dir(f.child()).unwrap();
            }
            "wrong-head" | "nested-wrong-head" => {
                let path = if case == "wrong-head" {
                    f.child()
                } else {
                    f.leaf()
                };
                fs::write(path.join("new.txt"), "new commit\n").unwrap();
                commit(&path);
            }
            "assume-unchanged" => {
                git(
                    &f.child(),
                    &["update-index", "--assume-unchanged", "child.txt"],
                );
                fs::write(f.child().join("child.txt"), "hidden edited bytes\n").unwrap();
            }
            "untracked" => {
                fs::write(f.child().join(".untracked"), "hidden\n").unwrap();
            }
            "ignored" => {
                fs::write(f.leaf().join("hidden.dat"), "ignored\n").unwrap();
            }
            "child-target" => {
                fs::create_dir(f.child().join("target")).unwrap();
                fs::write(f.child().join("target/cache"), "ignored child cache\n").unwrap();
            }
            _ => unreachable!(),
        }
        assert!(f.snapshot().is_err(), "accepted {case}");
    }
}

#[test]
fn gitmodules_must_map_only_safe_committed_gitlinks() {
    for mapping in [
        "[submodule \"child\"]\npath=../escape\nurl=unused\n",
        "[submodule \"child\"]\npath=deps/other\nurl=unused\n",
        "[submodule \"child\"]\npath=deps/child\nurl=unused\npath=deps/child\n",
        "[submodule \"child\"]\npath=deps/child\nurl=unused\n[include]\npath=../included-config\n",
        "[submodule \"child\"]\npath=deps/child\nurl=unused\nupdate=!touch marker\n",
    ] {
        let f = Fixture::new();
        fs::write(
            f.base.join("included-config"),
            "[alias]\nevil=!touch marker\n",
        )
        .unwrap();
        fs::write(f.root.join(".gitmodules"), mapping).unwrap();
        commit(&f.root);
        assert!(f.snapshot().is_err(), "accepted .gitmodules: {mapping}");
    }
}

#[test]
fn offline_validation_rejects_escaping_and_conflicting_closure_paths() {
    let f = Fixture::new();
    let identity = f.snapshot().unwrap();
    for path in [
        "../escape",
        "deps/.git/config",
        "deps/CHILD/elsewhere",
        "deps/child",
    ] {
        let mut invalid = identity.clone();
        invalid.files.insert(path.into(), "1".repeat(64));
        assert!(
            source::validate_identity(&invalid, &POLICY).is_err(),
            "accepted {path}"
        );
    }
    let mut invalid = identity;
    invalid.submodules.get_mut("deps/child").unwrap().commit = "HEAD~1".into();
    assert!(source::validate_identity(&invalid, &POLICY).is_err());
}

#[test]
fn filter_configuration_is_rejected_without_executing_it() {
    let f = Fixture::new();
    fs::write(
        f.child().join(".gitattributes"),
        "child.txt filter=unsafe\n",
    )
    .unwrap();
    commit(&f.child());
    commit(&f.root);
    let marker = f.base.join("filter-ran");
    git(
        &f.child(),
        &[
            "config",
            "filter.unsafe.clean",
            &format!("touch {}; cat", marker.display()),
        ],
    );
    let error = f.snapshot().unwrap_err();
    assert!(
        error.to_string().contains("filters are unsupported"),
        "{error:#}"
    );
    assert!(!marker.exists());
}

#[test]
fn explicit_prepare_uses_existing_objects_and_detaches_exact_gitlinks() {
    let f = Fixture::new();
    let before = f.snapshot().unwrap();
    fs::write(f.child().join("later.txt"), "a later clean child commit").unwrap();
    commit(&f.child());
    assert!(f.snapshot().is_err());
    source::prepare_submodules(&f.root, &POLICY, 30).unwrap();
    assert_eq!(f.snapshot().unwrap(), before);
    for path in [f.child(), f.leaf()] {
        assert_eq!(
            git(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
            "HEAD"
        );
    }
    assert!(source::prepare_submodules(&f.root, &SourcePolicy::Reject, 30).is_err());
    assert!(source::prepare_submodules(&f.root, &POLICY, 0).is_err());
}

#[test]
fn explicit_prepare_resumes_an_unborn_checkout_using_existing_objects() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let upstream = base.join("upstream");
    let root = base.join("root");
    init(&upstream, "child.txt");
    init(&root, "root.txt");
    let child = root.join("child");
    local_clone(&upstream, &child);
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"child\"]\npath=child\nurl=https://invalid.invalid/never-fetch\n",
    )
    .unwrap();
    commit(&root);
    let before = source::snapshot_with_policy(&root, &POLICY).unwrap();
    git(&child, &["symbolic-ref", "HEAD", "refs/heads/unborn"]);
    git(&child, &["read-tree", "--empty"]);
    for entry in fs::read_dir(&child).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != ".git" {
            fs::remove_file(entry.path()).unwrap();
        }
    }
    source::prepare_submodules(&root, &POLICY, 30).unwrap();
    assert_eq!(
        source::snapshot_with_policy(&root, &POLICY).unwrap(),
        before
    );
}

#[test]
fn explicit_prepare_rejects_dirty_children_and_transport_overrides() {
    for case in [
        "dirty",
        "credential-helper",
        "url-rewrite",
        "inactive-filter",
    ] {
        let f = Fixture::new();
        let marker = f.base.join("must-not-run");
        match case {
            "dirty" => {
                fs::write(f.child().join("child.txt"), "uncommitted edit").unwrap();
            }
            "credential-helper" => {
                git(
                    &f.child(),
                    &[
                        "config",
                        "credential.helper",
                        &format!("!touch {}", marker.display()),
                    ],
                );
            }
            "url-rewrite" => {
                git(
                    &f.child(),
                    &[
                        "config",
                        "url.https://invalid.invalid/rewrite.insteadOf",
                        "https://invalid.invalid/",
                    ],
                );
            }
            "inactive-filter" => {
                git(
                    &f.child(),
                    &[
                        "config",
                        "filter.unused.smudge",
                        &format!("touch {}", marker.display()),
                    ],
                );
            }
            _ => unreachable!(),
        }
        assert!(
            source::prepare_submodules(&f.root, &POLICY, 30).is_err(),
            "accepted {case}"
        );
        assert!(!marker.exists());
    }
}

#[test]
fn preparation_url_policy_rejects_credentials_relative_paths_and_protocols() {
    source::validate_submodule_url("https://github.com/example/library.git").unwrap();
    for url in [
        "http://example.com/repo",
        "file:///tmp/repo",
        "../relative",
        "git@example.com:repo",
        "https://user:password@example.com/repo",
        "https://example.com/repo?token=secret",
        "https://example.com/repo#fragment",
        "https://example.com/repo\\name",
        "https://example.com/space name",
    ] {
        assert!(
            source::validate_submodule_url(url).is_err(),
            "accepted {url}"
        );
    }
    let f = Fixture::new();
    fs::write(
        f.root.join(".gitmodules"),
        "[submodule \"child\"]\npath=deps/child\nurl=file:///must-not-fetch\n",
    )
    .unwrap();
    commit(&f.root);
    fs::remove_dir_all(f.child()).unwrap();
    fs::create_dir(f.child()).unwrap();
    assert!(source::prepare_submodules(&f.root, &POLICY, 30).is_err());
    assert!(!f.child().join(".git").exists());
}

#[cfg(unix)]
#[test]
fn gitfile_submodules_and_readonly_sources_clone_without_hooks() {
    use std::os::unix::fs::PermissionsExt;
    fn permissions(path: &Path, writable: bool) {
        let metadata = fs::symlink_metadata(path).unwrap();
        if metadata.file_type().is_symlink() {
            return;
        }
        if metadata.is_dir() {
            if writable {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            for entry in fs::read_dir(path).unwrap() {
                permissions(&entry.unwrap().path(), writable);
            }
            if !writable {
                fs::set_permissions(path, fs::Permissions::from_mode(0o555)).unwrap();
            }
        } else {
            let mode = metadata.permissions().mode();
            fs::set_permissions(
                path,
                fs::Permissions::from_mode(if writable {
                    mode | 0o200
                } else {
                    mode & !0o222
                }),
            )
            .unwrap();
        }
    }
    let f = Fixture::new();
    git(&f.root, &["submodule", "absorbgitdirs"]);
    assert!(f.child().join(".git").is_file());
    let marker = f.base.join("hook-ran");
    let hook = f.root.join(".git/hooks/post-checkout");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let monitor = f.base.join("fsmonitor.sh");
    fs::write(
        &monitor,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&monitor, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &f.root,
        &["config", "core.fsmonitor", monitor.to_str().unwrap()],
    );
    let identity = f.snapshot().unwrap();
    let index_before = source::file_digest(&f.root.join(".git/index")).unwrap();
    permissions(&f.root, false);
    let result = clone_source_identity(&f.root, &identity, &POLICY, 30, &f.invocation());
    permissions(&f.root, true);
    let checkout = result.unwrap();
    assert_eq!(
        source::snapshot_with_policy(&checkout, &POLICY).unwrap(),
        identity
    );
    assert_eq!(
        source::file_digest(&f.root.join(".git/index")).unwrap(),
        index_before
    );
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn child_repository_symlink_escape_and_hidden_mode_changes_fail() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let f = Fixture::new();
    fs::rename(f.child(), f.base.join("child-escaped")).unwrap();
    symlink(f.base.join("child-escaped"), f.child()).unwrap();
    assert!(f.snapshot().is_err());
    let f = Fixture::new();
    git(
        &f.child(),
        &["update-index", "--assume-unchanged", "child.txt"],
    );
    fs::set_permissions(
        f.child().join("child.txt"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(f.snapshot().is_err());
}

#[test]
fn offline_validation_bounds_recursive_and_wide_submodule_graphs() {
    let mut identity = SourceIdentity {
        commit: "1".repeat(40),
        tree: "2".repeat(40),
        files: BTreeMap::new(),
        submodules: BTreeMap::new(),
    };
    source::validate_identity(&identity, &SourcePolicy::Reject).unwrap();
    let module = SubmoduleIdentity {
        commit: "1".repeat(40),
        tree: "2".repeat(40),
    };
    identity.files.insert(".gitmodules".into(), "3".repeat(64));
    for depth in 1..=17 {
        let path = vec!["nested"; depth].join("/");
        identity.submodules.insert(path.clone(), module.clone());
        identity
            .files
            .insert(format!("{path}/.gitmodules"), "3".repeat(64));
    }
    assert!(
        source::validate_identity(&identity, &POLICY)
            .unwrap_err()
            .to_string()
            .contains("recursion limit")
    );
    identity.files.retain(|path, _| path == ".gitmodules");
    identity.submodules = (0..257)
        .map(|index| (format!("module-{index}"), module.clone()))
        .collect();
    assert!(
        source::validate_identity(&identity, &POLICY)
            .unwrap_err()
            .to_string()
            .contains("entry limit")
    );
}
