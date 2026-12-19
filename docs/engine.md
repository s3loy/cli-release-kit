<a id="rust-engine-local-plan-and-artifact-contract"></a>

# Package and verify a Rust CLI

Declare the binaries, assets and checks in [release.toml](#implemented-schema-1).
[Review the plan and run it](#acceptance) to build local archives from a Git
commit. You decide when to upload the files in `verified/`. These commands
create no tags or releases.

## Context

Use [relship](../README.md) in your Rust CLI repository for schema 1.
See the [support matrix](support.md#support-matrix) for tested hosts,
[ADR 0003](adr/0003-independent-release-engine.md) for design decisions
and [schema 2](multilang.md) for experimental Go support.

## Consumer and execution contract

- Work at the Git top level, which must also be the Cargo workspace root.
  A single binary crate works too. Install Git, rustc, Cargo and your build
  dependencies. Metadata resolution and builds may need network access.
- Commit `Cargo.toml`, `Cargo.lock`, workspace members, local path dependencies,
  hook scripts, static assets and `release.toml` in the same repository.
  A dirty tree, untracked files or ignored files outside `target/` block
  planning. Keep `target/` ignored for the commands below.
- Select the `host` reported by `rustc -vV` for runtime checks. The schema
  accepts `x86_64` and `aarch64` targets on macOS, Windows MSVC, Linux GNU
  and Linux musl. Check the support matrix before choosing a host.

`--project` selects the checkout. Relative `--plan` and `--output` paths
resolve from the invoking directory. Paths in `release.toml` resolve
from the project root.

## First-use diagnostics

Run `relship init --print` to preview a fresh configuration, even if you
already have one. It leaves the existing file alone and ignores your edits.
Redirecting the preview to `release.toml` would truncate that file first.

Write a new file with `relship init` or edit one by hand. By default,
`init` includes every workspace package with binaries and refuses to
overwrite a file. To select packages, repeat `--package NAME` once per
Cargo package. For example, `relship init --print --package git-cliff`
previews one package. Drop `--print` to write it.

When present, Cargo’s `default-run` goes first. Otherwise the binary named
after the package takes precedence. The template flags binaries with
`required-features`. Enable the needed features or remove those binaries.
For binaries requiring local features, planning queries Cargo for each
selected package and target with `cargo tree --locked --offline`. Cargo
checks requirements such as `dependency/feature` during the build.
Keep the primary executable first. Add files and checks,
then commit the changes. Run `relship doctor` before planning. It exits
nonzero for planning blockers. Use `relship doctor --json` to read
`ready_to_plan`, `checks.planning` and `next_step` in a script.

## Implemented schema 1

This shorter version of the [xh configuration](../examples/consumers/xh/release.toml)
packages one executable and three files for GNU Linux ARM64. For your own
CLI, keep the names and host from `init --print`. **Replace** the empty
`assets` and `checks` arrays when editing. Duplicate keys are invalid TOML.

```toml
schema = 1
targets = ["aarch64-unknown-linux-gnu"]
timeout-seconds = 3600

[[products]]
package = "xh"
manifest = "Cargo.toml"
binaries = ["xh"]
default-features = false
features = ["native-tls"]
version-args = ["--version"]
assets = [
  { source = "README.md", path = "README.md" },
  { source = "LICENSE", path = "LICENSE" },
  { source = "doc/xh.1", path = "xh.1" },
]
checks = [{ command = ["python3", "release/smoke.py"] }]
```

At xh 0.26.2 this produces `xh-0.26.2-aarch64-unknown-linux-gnu.tar.gz`.
The [xh check](../examples/consumers/xh/release/smoke.py) exercises local
HTTP and HTTPS servers and checks system OpenSSL linkage. Follow the
[consumer setup](../examples/consumers/README.md) for the pinned source,
scripts and native dependencies.

### Decide what goes into each archive

- Each `[[products]]` selects a distinct Cargo workspace package. Set
  `manifest` to the member's relative manifest path (default `Cargo.toml`).
  Locked [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)
  supplies versions and validates manifests, binaries and features.
  Cargo defaults stay enabled unless you set `default-features = false`.
- Each package and target yields `<package>-<version>-<target>.tar.gz`
  on Unix or `.zip` on Windows. Binaries go at the archive root with mode
  `0755`. Each asset maps one regular file to a relative path with mode
  `0644`. For example, `doc/xh.1` becomes `xh.1`.
- Use portable destinations unique even on case-insensitive filesystems.
  Avoid globs, links, special files and file/directory conflicts.
  Keys use kebab-case. Unknown fields fail validation.

### Check the executable a user will unpack

By default every binary must succeed with `--version` and print its package
version as a separate whitespace-delimited word on stdout. For example,
`xh 0.26.2` matches `0.26.2`. Change `version-args` to use another flag.
For a new Rust CLI, `env!("CARGO_PKG_VERSION")` provides the version to print.

For helpers without a version command, set `version-binaries` to a unique
subset of `binaries` including the primary binary. Omitting helpers requires
product `checks`. The [git-cliff configuration](../examples/consumers/git-cliff/release.toml)
ships three binaries, selects `version-binaries = ["git-cliff"]` and tests
both generators against five shell completions and a man page.

### Generate files before packaging

Place project-wide settings like these from git-cliff above the first
`[[products]]` table.

```toml
generated = ["target/kit-engine-resources", "target/kit-engine-build"]
prepare = [{ command = ["python3", "release/prepare-engine.py"] }]
```

**Each target starts by deleting the directories listed in `generated`.**
Reserve separate, non-overlapping directories below `target/` without
tracked files or symlink components. A regular file in place of a declared
directory blocks cleanup. Keep attempts and plans away from those paths,
including spellings that differ only in case or Unicode normalization.
Relship also checks existing directory aliases before cleanup.
`prepare` must recreate each directory. List each file to ship in `assets`.
Run one attempt at a time per checkout if they share generated files.

Hooks run from the project root with your permissions. Review each
`command` argument array and optional `env` string table. Hooks inherit
limited host variables. Credential names and `KIT_` overrides are rejected.
`timeout-seconds` allows 1 through 3600 per command and defaults to 1200.

| Hook | Values provided |
| --- | --- |
| `prepare` | `KIT_PROJECT_DIR` and `KIT_TARGET` |
| Product `checks` | Also `KIT_PRODUCT`, `KIT_VERSION`, `KIT_BINARY` and `KIT_ARCHIVE_DIR` |

Run the extracted primary executable via `KIT_BINARY`. Read helpers and
assets from `KIT_ARCHIVE_DIR`, which holds only this product's files.
Each version command and each product check starts with a fresh extraction
of the validated archive. For a stateful sequence such as creating a config
and then reading it back, run both steps in one check. The project directory
and files outside the extraction remain shared.
Invoking a command by name risks testing an older version on your PATH.

## Acceptance

Use the same POSIX shell for these steps so `$run` stays set. Start from a
committed checkout that passes `relship doctor`.

```sh
mkdir -p target/release-kit &&
  run=$(mktemp -d target/release-kit/run.XXXXXX) &&
  relship plan --human --output "$run/plan.json"
```

**Review before building.** Check the commit, packages, versions, features,
target, archive names, asset mappings and directories marked for cleanup.
`--human` shows hook arguments and environment variable names. Review the
values in the saved JSON before running hooks.
For a preview alone, run `relship plan --human` or `relship plan --json`.
If something looks wrong, edit the inputs, commit and plan again.

```sh
relship rehearse --human --plan "$run/plan.json" --output "$run/attempt-1" &&
  relship verify --output "$run/attempt-1"
```

`rehearse` runs [Cargo build](https://doc.rust-lang.org/cargo/commands/cargo-build.html)
with `--locked --release`, checks archive bytes and permissions and runs
checks on extracted files. The summary lists archive names, member counts
and SHA-256 digests. After `verify` passes, hand off the archives and
`SHA256SUMS` in `$run/attempt-1/verified/`. Extra files there fail verification.

Inspect the files with `relship-lab distribution report --attempt "$run/attempt-1"`.
See [distribution reports](distribution.md) to compare GitHub release assets
or check downstream versions on Repology.

### Diagnose a failure or retry

`relship status --output "$run/attempt-1"` shows the saved receipt and log
location. It can still show success if an archive has since changed.
`verify` rechecks the files against the matching checkout. Use `--json` on
either command to read the receipt in a script. A zero exit from `status`
only confirms a readable receipt. Require `verify` to succeed before handing
off the archives.

| Symptom | Next action |
| --- | --- |
| Engine source missing or changed | Create and review a new plan with the installed version. Keep the old attempt for offline verification. |
| Dirty or ignored files | Check the paths from `doctor`. Use a clean checkout if local files must stay in place. |
| External Cargo configuration | Check ancestor `.cargo/config.toml` and `.cargo/config` files and `CARGO_HOME`. Use a clean Cargo home and track required config inside the project. |
| Version check failed | Compare `logs/version-*.stdout` with the Cargo version. Check `version-args`. |
| Build or behavior check failed | Read `receipt.json` and the command's `.stderr` and `.stdout` files in `logs/`. |
| Output exists | Choose a fresh plan filename or attempt directory. |
| `--skip-runtime` produced `build-only/` | `verify` rejects it. Run again without that option on a matching host. |

If you changed inputs, commit and plan again. For a multi-target plan,
select one native target per host in `release.toml` and plan each separately.
For an unchanged single-target plan, retry in a fresh directory on the
matching host. This also works after a build-only attempt.

```sh
relship rehearse --human --plan "$run/plan.json" --output "$run/attempt-2" &&
  relship verify --output "$run/attempt-2"
```

## Saved plans and attempts

The attempt's parent must exist. Choose a new path outside the checkout
or under its ignored `target/`, separate from generated directories.

| Attempt entry | What it records |
| --- | --- |
| `plan.json` | Reviewed plan, consumer commit and engine source digest |
| `receipt.json` | Status, tool versions, rustc host, engine binary SHA-256, completed runtime check IDs, archive and member hashes, executable flags and any recorded error |
| `logs/` | Command arguments, exit codes, elapsed time, timeouts, stdout and stderr |
| `work/` | Build outputs and extracted files used by the checks |
| `verified/` or `build-only/` | The complete selected archive set and `SHA256SUMS` |

The engine checks plan and source identity before and after the build, then
renames the checked staging directory into place. A failed attempt keeps
diagnostics and exposes no verified files. Schema 1 has no crash recovery
or durability guarantee. On timeout Unix terminates the child process
group and Windows uses `taskkill`.

### What verification requires

Keep Git and the matching checkout. Offline verification checks the plan,
receipt, source, manifest versions (including inherited ones), checksum
coverage, archive and member bytes, permissions and static assets.
The verifier compares generated files and binaries with recorded digests
without rebuilding or running hooks. You can remove generated directories
after the run. The records are unsigned. Anyone who can replace the plan,
receipt and archives together can also replace the expected digests.

The engine compares source bytes with HEAD blobs and SHA-256 snapshots.
For tracked symlinks it hashes the UTF-8 link text without following the
link. Manifests, lockfile, contract, assets, explicit hook paths and Cargo
target sources reject symlink components. Commit effective Cargo config
inside the checkout. The engine checks its path before canonicalization.
Submodules and filters that rewrite bytes, including line endings, fail.

### Record format and limits

Plan and receipt JSON use schema 1, reject unknown fields and use snake_case
keys. Embedded configuration retains kebab-case. Plans record the commit,
tree, file hashes including `Cargo.lock` and `release.toml`, manifests,
versions, features, binaries, asset mappings, outputs and tasks. Commands
use `{attempt}` for the run directory. Tasks include kinds and dependencies
for cleanup, archiving and sealing. Skipped runtime tasks stay in the plan.

New plans include `engine_source_id`, the digest of `Cargo.toml`, `Cargo.lock`,
`build.rs` and the files in `src/`. Rehearsal requires an exact match. A new
receipt lists successful version and behavior checks in `runtime_checks`
in execution order. Verification requires that list to cover the planned
runtime tasks exactly. See [older records](compatibility.md#saved-plans-and-receipts).

To compute the plan ID, set `id` to an empty string and hash the compact
serde JSON with SHA-256. Fields follow schema order, file maps sort by key
and arrays retain execution order. Absolute checkout paths, logs and
timestamps are excluded. An omitted `version-binaries` stays absent in
both configuration and planned products to preserve existing IDs.

Saved JSON is limited to 16 MiB. Archive inspection allows 10,000 entries,
512 MiB on disk and 512 MiB unpacked. ZIP32 excludes comments and extra
fields. The reader compares physical entries and central-directory records
and rejects duplicates and trailing data. Record sizes follow sections
4.3.12 and 4.3.16 of the [PKWARE APPNOTE](https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT).
The ZIP library handles decompression and CRC checks.

## Recorded acceptance

The [initial results](engine-results.json) and [external CLI runs](engine-consumer-results.json)
record specific source versions and tested hosts. The [sparrow fixture](../fixtures/sparrow/release.toml)
is a smaller example of preparation and smoke tests. Saved records retain the
`cli-release-kit-engine` protocol namespace. See the [compatibility rules](compatibility.md)
and the [historical rename checks](relship-results.json) for details.
