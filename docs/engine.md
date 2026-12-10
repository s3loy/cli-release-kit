# Rust engine: local plan and artifact contract

Scope: first local increment accepted by s3 on 2026-10-19. This is an
implementation reference; architecture decisions live in ADR 0003.

For the language-neutral schema 2 and task inspection, see the
[Rust and Go consumer guide](multilang.md). Schema 1 behavior remains supported.

## Context

[ADR 0003](adr/0003-independent-release-engine.md) records engine ownership,
the Rust runtime and the `release.toml` consumer entry.
The first executable increment must prove independence and useful adoption before
adding distributed state or live publication. This reference defines that first
increment's public boundary, not the complete engine or durable task journal.

## Consumer and execution contract

Support schema 1 with explicit targets and Cargo workspace product selections.
Infer package versions and validate selected binaries using locked Cargo
metadata. Require a committed, clean tracked source tree and a tracked Cargo.lock
for an executable release plan; initialization and diagnostics may inspect work
in progress. Reject submodules until their identity handling is implemented.
Require non-generated declared inputs, prepare/check scripts and local Cargo
path dependencies to be tracked within that same source tree; reject external,
untracked or ignored alternatives, including effective local Cargo config.
Generated outputs are bound to their task and checked against the content
contract. Consumer build code remains trusted code, not a hermetic OS sandbox.
The plan records declared/source identity, not proof of every ambient build input.

## First-use diagnostics

For the stable path, run `relship init`. Builder flags, non-default schemas, and
other experimental initializers belong to the `relship-lab` surface described in
[experimental](experimental.md); do not use them as part of the stable
quickstart. Initialization prints the generated contract and the next commands
to run. Review that file together with the required source inputs, commit them,
and then run `relship doctor` before `relship plan`.

`doctor` is read-only and still succeeds for work in progress so it can explain
what is missing. For schema 1 and 2 contracts its JSON report includes
`ready_to_plan`, `checks.planning` and `next_step`. A blocked planning check is
not a successful release plan: commit the listed inputs or resolve the reported
product/source error, then rerun `doctor`. A successful check means the current
committed checkout can produce a local plan; it does not mean the plan was
executed, runtime-verified, signed or published. If `release.toml` is absent,
the CLI points back to `relship init` instead of reporting only an operating
system error.

Minimal example (the selected target must actually be buildable on the worker):

```toml
schema = 1
targets = ["aarch64-apple-darwin"]

[[products]]
package = "sparrow"
binaries = ["sparrow"]
assets = [{ source = "README.md", path = "README.md" }]
```

Additional supported fields cover per-product Cargo features/default-features,
argv preparation with declared generated directories, exact generated assets
and argv product checks. Use kebab-case for multiword keys. Paths are relative to
the project; resources are exact files, not implicit directory globs. Reject
unknown keys and unsupported capabilities instead of accepting ineffective
configuration. New package/channel fields arrive with their real implementation
and tests; the initial engine must report that those operations are unavailable.

Resolve an immutable, versioned JSON plan containing source commit/tree,
configuration and lockfile digests, engine schema, selected Cargo products and
versions, targets, argv tasks, resource mappings and exact output identities.
Compute a SHA256 plan ID from an explicitly versioned deterministic encoding of
these semantic fields. Exclude absolute checkout paths, timestamps and run-local
log locations from that ID. Record the actual engine/toolchain identity and
host environment in execution evidence; do not label unsigned evidence as
authenticated provenance. Persisted plan/receipt schemas must be documented and
unknown schema versions rejected.

Execute the plan against the same verified source/configuration inputs. Use
`cargo build --locked` for selected binaries/targets, prepare resources in guarded
generated directories, and assemble tar.gz for Unix or zip for Windows using
mature format libraries. The kit owns layout, names and inventory. Verify binary
and resource bytes, permissions and safe paths independently of the writer's
manifest. Run primary version checks and declared product behavior checks.
Generate an exact SHA256 checksum set for the resulting archives. A skip of
runtime checks yields explicitly build-only evidence, never a verified release.

Use a fresh attempt directory with command logs and a versioned receipt. Expose
the successful artifact selection only after all required checks pass and after
verifying the complete file set. Failure retains diagnostics without a success
selection. Offline verification checks source/configuration identity, receipt
schema, checksum coverage, artifact set and bytes/content; it does not rebuild or
pretend to rerun platform installation tests. Digest changes, omissions, extra
files, unsafe members and failed product tests are negative acceptance cases.

## Consequences and migration

The fixture must pass without dist in PATH or dist configuration. Keep Python
checks as an independent oracle while adding Rust acceptance coverage. Then test
real multi-binary/workspace and system-library projects and migrate ddup only
after equivalent checks pass. Keep all eight targets in the product policy;
report precisely which targets have built and executed in each evidence record.

This bounded increment does not supply crash-resumable scheduling, authenticated
worker transfer or a production publisher. Those need later state/trust
decisions and additional gates; do not imply that an attempt receipt provides
them. Compatibility changes to the plan or consumer schema must be explicit.
Keep the legacy command available throughout migration. Make no remote changes.

References: [Cargo build](https://doc.rust-lang.org/cargo/commands/cargo-build.html),
[Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html).

## Implemented schema 1

`relship` is the Rust package and primary command. The installed
`cli-release-kit-engine` compatibility command accepts the same subcommands.
Saved-record protocol identifiers retain their `cli-release-kit-engine` namespace.
Plans that bind a producer source identity still require that identity for
execution and recovery through either command.
Package and command compatibility checks are recorded in the
[rename acceptance record](relship-results.json).

The Python `cli-release-kit` command and its `[tool.cli-release-kit]` table
remain available as the legacy implementation. See the
[legacy installation and invocation guide](legacy-python.md#install-and-enter-a-project).

The minimal example above is executable on its matching host. To generate and
check a resource, add the top-level fields before `[[products]]`:

```toml
generated = ["target/assets"]
timeout-seconds = 1200
prepare = [{ command = ["sh", "release/prepare.sh"] }]
```

The product's additional fields can be:

```toml
features = ["native-tls"]
default-features = false
version-args = ["--version"]
assets = [
  { source = "README.md", path = "README.md" },
  { source = "target/assets/tool.1", path = "man/tool.1" },
]
checks = [{ command = ["sh", "release/check.sh"] }]
```

Feature names must exist in the selected Cargo package. Initialization discovers
workspace binaries but does not infer resources or product assertions. Consumers
review those fields before committing. All schema tables reject unknown fields.
`products.manifest` defaults to `Cargo.toml`; workspace members use their relative
manifest path, which `init` fills from Cargo metadata. Planning verifies that this
path is the selected workspace package. Offline verification binds the same path
through the consumer contract and reads its version (including workspace version
inheritance), so a saved plan cannot substitute a same-named example package.

By default every shipped binary must support `version-args` and emit the package
version as a complete token. A product that ships generators without a version
interface may set `version-binaries = ["main-cli"]`. This selection must be a
nonempty unique subset of `binaries` and include the first (primary) binary.
Omitting any helper from generic version checking requires product `checks`;
those checks must exercise the archived helper and assert its meaningful outputs.
The engine enforces the declaration; consumers own the assertions. git-cliff's
overlay runs both generators and checks five completions and a manpage.
The plan records the selection and includes only those version tasks. An absent
selection is omitted from both JSON structures, retaining existing plan IDs;
an older engine rejects a configuration containing the new field.

Archive destinations are unique, portable relative paths. This increment supports
regular resources (0644) and binaries (0755); directory globs, symlinks and special
files are unavailable. The reader checks these actual modes before extraction.
ZIP uses a bounded ZIP32 profile without comments/extra fields. The library reads
both physical local entries and central-directory entries; framing checks reject
duplicate directory records and trailing data. Record sizes follow
[PKWARE APPNOTE](https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT),
sections 4.3.12 and 4.3.16. Payload decompression and CRC remain library operations.

Hooks contain an argv array and optional string `env` table. Preparation receives
`KIT_PROJECT_DIR` and `KIT_TARGET`; checks additionally receive `KIT_PRODUCT`,
`KIT_VERSION`, `KIT_BINARY` and `KIT_ARCHIVE_DIR`. The latter paths refer to the
extracted archive being tested. Hooks run from the source root. Hook files must
be tracked; output directories must be distinct descendants of `target/` without
tracked files or symlink components. Credentials and reserved `KIT_` names are
rejected in hook environment declarations. The inherited environment is allowlisted.

Only the eight target triples recorded in ADR 0003 are accepted. Each checked
attempt must run on the target's own host; there is no implicit emulator or cross
runner. `--skip-runtime` can build cross targets when the appropriate toolchain is
already available, and always produces `build-only` evidence.

## Saved plans and attempts

Plan and receipt JSON use schema 1, snake_case keys and strict field sets. The
plan ID is SHA256 of compact serde JSON for the complete Plan structure with its
`id` replaced by an empty string. Struct field order is fixed by schema 1; file
maps use sorted keys and arrays retain execution order. This is an engine-specific
encoding, not a claim of compatibility with a general JSON canonicalization spec.

The plan includes the Git commit/tree, per-file SHA256 including Cargo.lock and
release.toml, relative product manifests, Cargo-resolved versions, selected bins,
features, targets, resource mappings, outputs and task dependency/argv records.
`{attempt}` in planned argv is a placeholder for the fresh execution directory.
Build argv and task validation share the same implementation. Internal archive,
cleanup and sealing tasks have a kind and dependencies rather than a shell command.
Runtime tasks remain visible when execution explicitly skips them.

Actual bytes are compared to HEAD blob identities as well as SHA256 snapshots;
Git stat caches or assume-unchanged flags cannot certify modified bytes. Tracked
source symlinks are opaque entries: the files map stores SHA256 of their exact
UTF-8 link text, checked against the HEAD link blob. Their targets may be absent
or external and are not read. Git tree identity retains the entry modes.
Automatic checkout filters (including line-ending conversion) and submodules
remain unsupported. Required release.toml/Cargo.toml/Cargo.lock, declared product
manifests, assets, explicit hook paths and Cargo metadata entrypoints reject
symlink components. Source-only link support does not enable archive links or
make trusted Cargo/build-script execution hermetic.

Every effective Cargo config, including CARGO_HOME configuration, must be inside
the source tree and tracked. Its original access path is checked before any
canonicalization could hide a symlink alias. Ignored files outside `target/` fail.
This remains a restricted input contract for the local engine.

The output parent must exist and the attempt name must be unused. Put attempts
outside the source tree or below its ignored `target/`, separate from generated
directories. Source/configuration and plan identity are checked before work and
again before success. `plan.json`, `receipt.json`, `logs/` and `work/` retain
diagnostics. Each command records argv, exit code, timeout and elapsed milliseconds;
stdout and stderr are separate files. Timeout terminates the child process group
on Unix and uses taskkill on Windows. Archive inspection is limited to 512 MiB
of content and 10,000 entries; saved JSON is limited to 16 MiB.

On success, `verified/` contains exactly the planned archives and SHA256SUMS.
It is exposed by renaming the checked staging directory. Failures retain a
`failed` receipt and no `verified/`; runtime skips expose `build-only/` instead.
This atomic directory exposure is not crash-resumable state or filesystem fsync
durability. The receipt records Cargo/rustc versions, rustc host details and the
executing engine's SHA256, archive hashes and per-member hashes/executable flags.

Offline verification checks schema, plan/source/configuration and product versions,
receipt status/identity, exact filenames, checksum coverage, archive/member bytes,
permissions and static resource bytes. Generated resources and binaries are bound
to their saved digests; their build commands are not repeated. Removing generated
scratch directories does not prevent verification. Local unsigned receipts can
detect inconsistency and changed bytes; they do not authenticate an author against
an attacker who can replace the entire plan, receipt and artifact set.

## Recorded acceptance

The [initial engine results](engine-results.json) describe their recorded source,
fixtures and checks. The [consumer results](engine-consumer-results.json) cover
separate real-project overlays. These historical records do not qualify later
worker, package or GitHub behavior; follow the current guides from the README.
