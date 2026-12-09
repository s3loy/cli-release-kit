use super::{digest, file_digest};
use crate::{
    config,
    model::{SourceIdentity, SubmoduleIdentity},
    process,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_DEPTH: usize = 16;
const MAX_SUBMODULES: usize = 256;
const MAX_FILES: usize = 100_000;

thread_local! {
    static PREPARE_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

struct PrepareBudget(Option<Instant>);

impl Drop for PrepareBudget {
    fn drop(&mut self) {
        PREPARE_DEADLINE.with(|deadline| deadline.set(self.0));
    }
}

fn remaining_timeout(cap: u64) -> Result<u64> {
    PREPARE_DEADLINE.with(|deadline| match deadline.get() {
        None => Ok(cap),
        Some(deadline) => {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .context("submodule preparation exceeded its total timeout")?;
            ensure!(
                !remaining.is_zero(),
                "submodule preparation exceeded its total timeout"
            );
            Ok(remaining.as_secs().max(1).min(cap))
        }
    })
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SourcePolicy {
    #[default]
    Reject,
    PinnedRecursive,
}

impl SourcePolicy {
    pub fn is_default(&self) -> bool {
        *self == Self::Reject
    }
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn source_path(value: &str) -> Result<()> {
    config::relative(value)?;
    ensure!(
        value.len() <= 4096 && !value.split('/').any(|p| p.eq_ignore_ascii_case(".git")),
        "unsafe source path: {value}"
    );
    Ok(())
}

/// Validate a persisted closure without opening a repository or invoking tools.
pub fn validate_identity(identity: &SourceIdentity, policy: &SourcePolicy) -> Result<()> {
    ensure!(
        oid(&identity.commit)
            && oid(&identity.tree)
            && identity.commit.len() == identity.tree.len(),
        "invalid source commit/tree identity"
    );
    ensure!(
        identity.files.len() <= MAX_FILES && identity.submodules.len() <= MAX_SUBMODULES,
        "source closure exceeds its entry limit"
    );
    ensure!(
        *policy == SourcePolicy::PinnedRecursive || identity.submodules.is_empty(),
        "submodule identity requires pinned-recursive source policy"
    );
    let mut portable = BTreeSet::new();
    let mut portable_components = BTreeMap::new();
    for path in identity.files.keys().chain(identity.submodules.keys()) {
        for end in path
            .match_indices('/')
            .map(|(end, _)| end)
            .chain(std::iter::once(path.len()))
        {
            let prefix = &path[..end];
            if let Some(existing) = portable_components.insert(prefix.to_lowercase(), prefix) {
                ensure!(
                    existing == prefix,
                    "source path components collide on a case-insensitive filesystem: {path}"
                );
            }
        }
    }
    for (path, hash) in &identity.files {
        source_path(path)?;
        ensure!(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "invalid source file digest: {path}"
        );
        ensure!(
            portable.insert(path.to_lowercase()),
            "source paths collide on a case-insensitive filesystem: {path}"
        );
        for (offset, _) in path.match_indices('/') {
            ensure!(
                !identity.files.contains_key(&path[..offset]),
                "source file is an ancestor of another source entry: {path}"
            );
        }
    }
    for (path, module) in &identity.submodules {
        source_path(path)?;
        ensure!(
            oid(&module.commit)
                && oid(&module.tree)
                && module.commit.len() == identity.commit.len()
                && module.tree.len() == identity.tree.len(),
            "invalid submodule commit/tree identity: {path}"
        );
        ensure!(
            portable.insert(path.to_lowercase()),
            "source paths collide on a case-insensitive filesystem: {path}"
        );
        for (offset, _) in path.match_indices('/') {
            ensure!(
                !identity.files.contains_key(&path[..offset]),
                "source file is an ancestor of a submodule: {path}"
            );
        }
        let depth = identity
            .submodules
            .keys()
            .filter(|parent| path.starts_with(&format!("{parent}/")))
            .count()
            + 1;
        ensure!(
            depth <= MAX_DEPTH,
            "source closure exceeds its recursion limit"
        );
        let parent = identity
            .submodules
            .keys()
            .filter(|candidate| path.starts_with(&format!("{candidate}/")))
            .max_by_key(|candidate| candidate.len());
        let mapping = parent.map_or_else(
            || ".gitmodules".to_owned(),
            |parent| format!("{parent}/.gitmodules"),
        );
        ensure!(
            identity.files.contains_key(&mapping),
            "submodule identity has no committed parent mapping: {path}"
        );
    }
    Ok(())
}

fn git_environment() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), null_file().into()),
        ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
    ])
}

fn null_file() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

fn git_argv(args: &[&str]) -> Vec<String> {
    let mut argv: Vec<String> = [
        "git",
        "--no-optional-locks",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "protocol.allow=never",
        "-c",
        "core.attributesFile=",
        "-c",
        "core.alternateRefsCommand=exit 0",
        "-c",
        "uploadpack.packObjectsHook=",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    argv.extend(["-c".into(), format!("core.hooksPath={}", null_file())]);
    argv.extend(args.iter().map(|s| (*s).to_owned()));
    argv
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    git_with_environment(root, args, &git_environment(), 60)
}

fn git_with_environment(
    root: &Path,
    args: &[&str],
    environment: &BTreeMap<String, String>,
    cap: u64,
) -> Result<String> {
    let result = process::capture_spec(root, &git_argv(args), environment, remaining_timeout(cap)?);
    remaining_timeout(60)?;
    result
}

struct EmptyHome(PathBuf);

impl EmptyHome {
    fn new() -> Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).context("create isolated Git fetch home")?;
        let path = std::env::temp_dir().join(format!("relship-git-home-{}", digest(&random)));
        let builder = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for EmptyHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    mode: String,
    object: String,
}

fn entries(root: &Path, index: bool) -> Result<BTreeMap<String, Entry>> {
    let output = if index {
        git(root, &["ls-files", "--stage", "-z"])?
    } else {
        git(root, &["ls-tree", "-r", "HEAD", "-z"])?
    };
    let mut result = BTreeMap::new();
    for raw in output.split('\0').filter(|s| !s.is_empty()) {
        let (metadata, name) = raw.split_once('\t').context("invalid Git source entry")?;
        source_path(name)?;
        let metadata: Vec<_> = metadata.split_whitespace().collect();
        ensure!(metadata.len() == 3, "invalid Git source metadata");
        let object = if index {
            ensure!(metadata[2] == "0", "unmerged source entry: {name}");
            metadata[1]
        } else {
            metadata[2]
        };
        ensure!(oid(object), "invalid Git object identity: {name}");
        ensure!(
            result
                .insert(
                    name.into(),
                    Entry {
                        mode: metadata[0].into(),
                        object: object.into()
                    }
                )
                .is_none(),
            "duplicate source entry: {name}"
        );
        ensure!(
            result.len() <= MAX_FILES,
            "source repository exceeds its file limit"
        );
    }
    Ok(result)
}

fn full_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.into()
    } else {
        format!("{prefix}/{name}")
    }
}

fn module_mappings(
    root: &Path,
    tree: &BTreeMap<String, Entry>,
) -> Result<BTreeMap<String, String>> {
    let gitlinks: BTreeSet<_> = tree
        .iter()
        .filter(|(_, entry)| entry.mode == "160000")
        .map(|(name, _)| name.clone())
        .collect();
    let Some(entry) = tree.get(".gitmodules") else {
        ensure!(
            gitlinks.is_empty(),
            "gitlinks require a tracked .gitmodules mapping"
        );
        return Ok(BTreeMap::new());
    };
    ensure!(
        entry.mode == "100644",
        ".gitmodules must be a tracked non-executable regular file"
    );
    let modules = config::safe_join(root, ".gitmodules")?;
    ensure!(
        fs::symlink_metadata(&modules)?.is_file(),
        ".gitmodules must be a regular file"
    );
    // --no-includes prevents include and includeIf from opening other files.
    let text = git(
        root,
        &[
            "config",
            "--no-includes",
            "--null",
            "--file",
            ".gitmodules",
            "--list",
        ],
    )?;
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for item in text.split('\0').filter(|s| !s.is_empty()) {
        let (key, value) = item
            .split_once('\n')
            .context("invalid .gitmodules configuration")?;
        let key = key
            .strip_prefix("submodule.")
            .context(".gitmodules may contain only submodule sections")?;
        let (section, field) = key.rsplit_once('.').context("invalid .gitmodules key")?;
        ensure!(
            !section.is_empty() && !section.chars().any(char::is_control),
            "invalid .gitmodules section"
        );
        ensure!(
            matches!(
                field,
                "path"
                    | "url"
                    | "branch"
                    | "update"
                    | "ignore"
                    | "shallow"
                    | "fetchrecursesubmodules"
            ),
            "unsupported .gitmodules field: {field}"
        );
        ensure!(
            !value.is_empty() && !value.chars().any(char::is_control),
            "invalid .gitmodules value"
        );
        ensure!(
            !value.starts_with('!'),
            "command-valued .gitmodules configuration is unsupported"
        );
        ensure!(
            sections
                .entry(section.into())
                .or_default()
                .insert(field.into(), value.into())
                .is_none(),
            "duplicate .gitmodules key"
        );
    }
    let mut mapped = BTreeSet::new();
    let mut mappings = BTreeMap::new();
    for values in sections.values() {
        let path = values
            .get("path")
            .context("submodule section has no path")?;
        source_path(path)?;
        ensure!(values.contains_key("url"), "submodule section has no URL");
        ensure!(
            mapped.insert(path.clone()),
            "duplicate .gitmodules path: {path}"
        );
        mappings.insert(path.clone(), values["url"].clone());
    }
    ensure!(
        mapped == gitlinks,
        ".gitmodules paths must match the committed gitlinks exactly"
    );
    Ok(mappings)
}

fn snapshot_repository(
    root: &Path,
    prefix: &str,
    expected: Option<&str>,
    depth: usize,
    policy: &SourcePolicy,
    recurse: bool,
    identity: &mut SourceIdentity,
) -> Result<()> {
    ensure!(
        depth <= MAX_DEPTH,
        "source closure exceeds its recursion limit"
    );
    let physical = root
        .canonicalize()
        .context("submodule is not initialized")?;
    ensure!(
        physical == root,
        "source repository path must not be a symlink"
    );
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    ensure!(
        Path::new(top.trim()).canonicalize()? == root,
        "source repository must be an initialized Git top-level: {}",
        root.display()
    );
    let commit = git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?
        .trim()
        .to_owned();
    let tree_id = git(root, &["rev-parse", "--verify", "HEAD^{tree}"])?
        .trim()
        .to_owned();
    if let Some(expected) = expected {
        ensure!(
            commit == expected,
            "submodule HEAD differs from its committed gitlink: {prefix}"
        );
        ensure!(
            identity.submodules.len() < MAX_SUBMODULES,
            "source closure exceeds its submodule limit"
        );
        identity.submodules.insert(
            prefix.into(),
            SubmoduleIdentity {
                commit,
                tree: tree_id,
            },
        );
    } else {
        identity.commit = commit;
        identity.tree = tree_id;
    }
    let tree = entries(root, false)?;
    ensure!(
        entries(root, true)? == tree,
        "release planning requires a clean committed source index: {prefix}"
    );
    for ignored in [false, true] {
        let args = if ignored {
            vec![
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ]
        } else {
            vec![
                "ls-files",
                "--others",
                "--exclude-standard",
                "--directory",
                "-z",
            ]
        };
        let extra = git(root, &args)?;
        for name in extra.split('\0').filter(|s| !s.is_empty()) {
            let full = full_path(prefix, name);
            ensure!(
                ignored && (full == "target/" || full.starts_with("target/")),
                "uncommitted or ignored source input is not covered by source identity: {full}"
            );
        }
    }
    let modules = module_mappings(root, &tree)?;
    ensure!(
        *policy == SourcePolicy::PinnedRecursive || modules.is_empty(),
        "submodules require pinned-recursive source policy"
    );
    let mut blobs = Vec::new();
    for (name, entry) in &tree {
        let full = full_path(prefix, name);
        source_path(&full)?;
        if entry.mode == "160000" {
            continue;
        }
        ensure!(
            matches!(entry.mode.as_str(), "100644" | "100755" | "120000"),
            "unsupported source entry mode: {full}"
        );
        let path = if entry.mode == "120000" {
            match name.rsplit_once('/') {
                Some((parent, leaf)) => config::safe_join(root, parent)?.join(leaf),
                None => root.join(name),
            }
        } else {
            config::safe_join(root, name)?
        };
        let metadata =
            fs::symlink_metadata(&path).with_context(|| format!("missing source input: {full}"))?;
        let hash = if entry.mode == "120000" {
            ensure!(
                metadata.file_type().is_symlink(),
                "tracked source link is not a symlink: {full}"
            );
            let target = fs::read_link(&path)?;
            let text = target
                .to_str()
                .context("source symlink text must be UTF-8")?;
            ensure!(
                git(root, &["cat-file", "blob", &entry.object])? == text,
                "source symlink text differs from committed blob: {full}"
            );
            digest(text.as_bytes())
        } else {
            ensure!(
                metadata.is_file(),
                "source input must be a regular file: {full}"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                ensure!(
                    (metadata.permissions().mode() & 0o111 != 0) == (entry.mode == "100755"),
                    "source executable mode differs from Git index: {full}"
                );
            }
            blobs.push((name.as_str(), entry.object.as_str()));
            file_digest(&path)?
        };
        ensure!(
            identity.files.insert(full, hash).is_none(),
            "duplicate flattened source path"
        );
        ensure!(
            identity.files.len() <= MAX_FILES,
            "source closure exceeds its file limit"
        );
    }
    for chunk in blobs.chunks(100) {
        let mut args = vec!["hash-object", "--no-filters", "--"];
        args.extend(chunk.iter().map(|(name, _)| *name));
        let hashes = git(root, &args)?;
        let actual: Vec<_> = hashes.lines().collect();
        ensure!(actual.len() == chunk.len(), "incomplete source blob hashes");
        for ((name, expected), actual) in chunk.iter().zip(actual) {
            ensure!(
                *expected == actual,
                "working bytes differ from committed blob (checkout filters unsupported): {}",
                full_path(prefix, name)
            );
        }
        let mut attributes = vec![
            "check-attr",
            "-z",
            "filter",
            "working-tree-encoding",
            "ident",
            "--",
        ];
        attributes.extend(chunk.iter().map(|(name, _)| *name));
        let attributes = git(root, &attributes)?;
        let fields: Vec<_> = attributes.split('\0').filter(|s| !s.is_empty()).collect();
        ensure!(
            fields.len() == chunk.len() * 9,
            "incomplete source attribute results"
        );
        for attr in fields.chunks_exact(3) {
            ensure!(
                matches!(attr[2], "unspecified" | "unset"),
                "source checkout filters are unsupported: {} ({})",
                full_path(prefix, attr[0]),
                attr[1]
            );
        }
    }
    if !recurse {
        return Ok(());
    }
    for (name, _) in modules {
        let path = config::safe_join(root, &name)?;
        ensure!(
            fs::symlink_metadata(&path)
                .map(|m| m.is_dir())
                .unwrap_or(false),
            "submodule is not initialized: {}",
            full_path(prefix, &name)
        );
        snapshot_repository(
            &path,
            &full_path(prefix, &name),
            Some(&tree[&name].object),
            depth + 1,
            policy,
            true,
            identity,
        )?;
    }
    Ok(())
}

/// Preparation may contact only a credential-free absolute HTTPS endpoint.
pub fn validate_submodule_url(url: &str) -> Result<()> {
    let uri: ureq::http::Uri = url.parse().context("invalid submodule URL")?;
    ensure!(
        uri.scheme_str() == Some("https")
            && uri.host().is_some_and(|host| !host.is_empty())
            && uri
                .authority()
                .is_some_and(|authority| !authority.as_str().contains('@'))
            && !url.contains(['#', '\\', '?'])
            && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "submodule preparation requires a credential-free absolute HTTPS URL"
    );
    Ok(())
}

fn preparation_configuration(root: &Path) -> Result<()> {
    let configuration = git(
        root,
        &["config", "--show-scope", "--includes", "--null", "--list"],
    )?;
    let fields: Vec<_> = configuration
        .split('\0')
        .filter(|s| !s.is_empty())
        .collect();
    ensure!(
        fields.len().is_multiple_of(2),
        "invalid scoped Git configuration"
    );
    for pair in fields.chunks_exact(2) {
        if pair[0] == "command" {
            continue;
        }
        let item = pair[1];
        let key = item.split_once('\n').map_or(item, |(key, _)| key);
        ensure!(
            !["filter.", "credential.", "http.", "https.", "url."]
                .iter()
                .any(|prefix| key.starts_with(prefix))
                && key != "core.askpass"
                && key != "core.alternaterefscommand",
            "submodule preparation rejects local transport, credential or filter overrides: {key}"
        );
    }
    Ok(())
}

fn current_repository(root: &Path, prefix: &str) -> Result<usize> {
    let mut identity = SourceIdentity {
        commit: String::new(),
        tree: String::new(),
        files: BTreeMap::new(),
        submodules: BTreeMap::new(),
    };
    snapshot_repository(
        root,
        prefix,
        None,
        0,
        &SourcePolicy::PinnedRecursive,
        false,
        &mut identity,
    )?;
    preparation_configuration(root)?;
    Ok(identity.files.len())
}

fn prepare_repository(
    root: &Path,
    prefix: &str,
    depth: usize,
    count: &mut usize,
    files: &mut usize,
) -> Result<()> {
    ensure!(
        depth <= MAX_DEPTH,
        "source closure exceeds its recursion limit"
    );
    *files += current_repository(root, prefix)?;
    ensure!(*files <= MAX_FILES, "source closure exceeds its file limit");
    let tree = entries(root, false)?;
    let modules = module_mappings(root, &tree)?;
    // Validate every URL at this level before creating or fetching any child.
    for url in modules.values() {
        validate_submodule_url(url)?;
    }
    for (name, url) in modules {
        ensure!(
            depth < MAX_DEPTH,
            "source closure exceeds its recursion limit"
        );
        *count += 1;
        ensure!(
            *count <= MAX_SUBMODULES,
            "source closure exceeds its submodule limit"
        );
        let path = config::safe_join(root, &name)?;
        let full = full_path(prefix, &name);
        let marker = path.join(".git");
        let initialized = match fs::symlink_metadata(&marker) {
            Ok(metadata) => {
                ensure!(
                    !metadata.file_type().is_symlink(),
                    "submodule Git metadata must not be a symlink: {full}"
                );
                true
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        if initialized {
            if git(&path, &["rev-parse", "--verify", "HEAD^{commit}"]).is_ok() {
                current_repository(&path, &full)?;
            } else {
                let top = git(&path, &["rev-parse", "--show-toplevel"])?;
                ensure!(
                    Path::new(top.trim()).canonicalize()? == path,
                    "uninitialized submodule must be its own Git top-level: {full}"
                );
                ensure!(
                    entries(&path, true)?.is_empty(),
                    "unborn submodule has staged inputs: {full}"
                );
                for entry in fs::read_dir(&path)? {
                    ensure!(
                        entry?.file_name() == ".git",
                        "unborn submodule contains uncommitted inputs: {full}"
                    );
                }
                preparation_configuration(&path)?;
            }
        } else {
            if path.exists() {
                ensure!(
                    fs::symlink_metadata(&path)?.is_dir() && fs::read_dir(&path)?.next().is_none(),
                    "uninitialized submodule directory is not empty: {full}"
                );
            } else {
                fs::create_dir_all(&path)?;
            }
            git(&path, &["init", "--quiet", "--template="])?;
        }
        let commit = &tree[&name].object;
        if git(&path, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_err() {
            let args = [
                "-c",
                "protocol.https.allow=always",
                "-c",
                "credential.helper=",
                "-c",
                "credential.interactive=false",
                "-c",
                "core.askPass=",
                "-c",
                "http.followRedirects=false",
                "-c",
                "http.extraHeader=",
                "-c",
                "fetch.recurseSubmodules=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
                "fetch",
                "--no-tags",
                "--depth=1",
                "--recurse-submodules=no",
                "--",
                &url,
                commit,
            ];
            let home = EmptyHome::new()?;
            let mut environment = git_environment();
            let home = home
                .0
                .to_str()
                .context("non-UTF8 isolated Git fetch home")?;
            environment.insert("HOME".into(), home.into());
            environment.insert("USERPROFILE".into(), home.into());
            git_with_environment(&path, &args, &environment, u64::MAX)
                .with_context(|| format!("fetch pinned submodule commit: {full}"))?;
        }
        git(
            &path,
            &[
                "-c",
                "core.autocrlf=false",
                "checkout",
                "--quiet",
                "--detach",
                commit,
            ],
        )?;
        ensure!(
            git(&path, &["rev-parse", "HEAD"])?.trim() == commit,
            "prepared submodule HEAD differs from its gitlink: {full}"
        );
        prepare_repository(&path, &full, depth + 1, count, files)?;
    }
    Ok(())
}

/// Explicit preparation is the only source API that may fetch or change a checkout.
pub fn prepare_submodules(root: &Path, policy: &SourcePolicy, timeout: u64) -> Result<()> {
    ensure!(
        *policy == SourcePolicy::PinnedRecursive,
        "submodule preparation requires pinned-recursive source policy"
    );
    ensure!(
        timeout > 0,
        "submodule preparation timeout must be positive"
    );
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(timeout))
        .context("submodule preparation timeout is too large")?;
    let previous = PREPARE_DEADLINE.with(|active| active.replace(Some(deadline)));
    let _budget = PrepareBudget(previous);
    prepare_repository(root, "", 0, &mut 0, &mut 0)?;
    snapshot_with_policy(root, policy)?;
    remaining_timeout(60)?;
    Ok(())
}

/// Capture every initialized gitlink recursively; URLs never participate in capture.
pub fn snapshot_with_policy(root: &Path, policy: &SourcePolicy) -> Result<SourceIdentity> {
    let mut identity = SourceIdentity {
        commit: String::new(),
        tree: String::new(),
        files: BTreeMap::new(),
        submodules: BTreeMap::new(),
    };
    snapshot_repository(root, "", None, 0, policy, true, &mut identity)?;
    ensure!(!identity.files.is_empty(), "empty source tree");
    validate_identity(&identity, policy)?;
    Ok(identity)
}

#[allow(clippy::too_many_arguments)]
fn clone_repository(
    source: &Path,
    checkout: &Path,
    commit: &str,
    hooks: &Path,
    template: &Path,
    logs: &Path,
    timeout: u64,
    index: usize,
) -> Result<()> {
    let hooks = hooks.to_str().context("non-UTF8 hooks path")?;
    let template = template.to_str().context("non-UTF8 Git template path")?;
    let mut argv = git_argv(&[]);
    argv.extend([
        "-c".into(),
        format!("core.hooksPath={hooks}"),
        "-c".into(),
        "protocol.file.allow=always".into(),
        "clone".into(),
        "--local".into(),
        "--no-hardlinks".into(),
        "--no-checkout".into(),
        "--no-recurse-submodules".into(),
        format!("--template={template}"),
        "--".into(),
        source.to_str().context("non-UTF8 source path")?.into(),
        checkout.to_str().context("non-UTF8 checkout path")?.into(),
    ]);
    process::Commands::new(source, logs, timeout)?.run(
        &argv,
        &format!("clone-source-{index}"),
        &git_environment(),
    )?;
    let mut commands = process::Commands::new(checkout, logs, timeout)?;
    // Repack also copies objects from any source alternates. Remove the inherited
    // pointer only after a successful complete local repack.
    commands.run(
        &git_argv(&["repack", "-a", "-d"]),
        &format!("isolate-source-{index}"),
        &git_environment(),
    )?;
    for name in ["alternates", "http-alternates"] {
        let alternate = checkout.join(".git/objects/info").join(name);
        if alternate.exists() {
            fs::remove_file(alternate)?;
        }
    }
    for pack in fs::read_dir(checkout.join(".git/objects/pack"))? {
        let pack = pack?.path();
        if pack
            .extension()
            .is_some_and(|extension| extension == "promisor")
        {
            fs::remove_file(pack)?;
        }
    }
    commands.run(
        &git_argv(&["config", "--local", "--remove-section", "remote.origin"]),
        &format!("detach-source-remote-{index}"),
        &git_environment(),
    )?;
    commands.run(
        &git_argv(&["fsck", "--connectivity-only", "--no-dangling"]),
        &format!("check-source-objects-{index}"),
        &git_environment(),
    )?;
    let mut argv = git_argv(&[]);
    argv.extend([
        "-c".into(),
        format!("core.hooksPath={hooks}"),
        "-c".into(),
        "core.autocrlf=false".into(),
        "checkout".into(),
        "--detach".into(),
        commit.into(),
    ]);
    commands.run(
        &argv,
        &format!("checkout-source-{index}"),
        &git_environment(),
    )?;
    Ok(())
}

pub(crate) fn clone_source_identity(
    root: &Path,
    identity: &SourceIdentity,
    policy: &SourcePolicy,
    timeout: u64,
    invocation: &Path,
) -> Result<PathBuf> {
    validate_identity(identity, policy)?;
    ensure!(
        snapshot_with_policy(root, policy)? == *identity,
        "source changed before local clone"
    );
    let checkout = config::safe_join(invocation, "source")?;
    ensure!(!checkout.exists(), "source checkout already exists");
    let hooks = config::safe_join(invocation, "empty-closure-git-hooks")?;
    let template = config::safe_join(invocation, "empty-closure-git-template")?;
    fs::create_dir(&hooks)?;
    fs::create_dir(&template)?;
    let logs = invocation.join("logs");
    clone_repository(
        root,
        &checkout,
        &identity.commit,
        &hooks,
        &template,
        &logs,
        timeout,
        0,
    )?;
    let mut modules: Vec<_> = identity.submodules.iter().collect();
    modules.sort_by_key(|(path, _)| (path.split('/').count(), *path));
    for (index, (path, module)) in modules.into_iter().enumerate() {
        let source = config::safe_join(root, path)?;
        let destination = config::safe_join(&checkout, path)?;
        if destination.exists() {
            ensure!(
                fs::symlink_metadata(&destination)?.is_dir()
                    && fs::read_dir(&destination)?.next().is_none(),
                "submodule checkout destination is not empty: {path}"
            );
            fs::remove_dir(&destination)?;
        }
        let parent = destination
            .parent()
            .context("submodule checkout has no parent")?;
        fs::create_dir_all(parent)?;
        clone_repository(
            &source,
            &destination,
            &module.commit,
            &hooks,
            &template,
            &logs,
            timeout,
            index + 1,
        )?;
    }
    ensure!(
        snapshot_with_policy(&checkout, policy)? == *identity,
        "local checkout differs from the pinned source closure"
    );
    ensure!(
        snapshot_with_policy(root, policy)? == *identity,
        "source changed while cloning"
    );
    Ok(checkout)
}
