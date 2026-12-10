# Rust and Go consumer contract (schema 2)

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

Schema 2 gives Rust and Go CLI products the same source identity, task plan,
artifact checks and attempt inspection. This guide describes its original serial
execution protocol 2. [Worker protocol 3](workers.md) uses the same consumer
configuration and adds assignments, recovery, candidate bundles and signed
project rebuilds. [Schema 3 / protocol 4](delivery.md) adds selectable formats and
per-package recovery. Final publication remains manual, and `publication_ready`
remains false.

Schema 1 Rust configurations and saved plans retain their existing reader and
execution path. The Python entry point remains available. Use `relship` for the
supported schema-1 Rust path and `relship-lab` for the experimental schema-2
surface described here.

[Schema 5 / protocol 6](linux-compatibility-design.md) adds controlled Rust/Go
environments and CMake C, with independent Linux x86_64/ARM64 glibc-2.17 build
profiles, native macOS/Windows SDK expectations, static/dynamic Windows CRT
selection with pinned DLL/license delivery, final-package checks, and independent
CI sealing. It is an explicit opt-in; existing configurations and
saved records keep the contracts documented here. Real generated six-platform
CI and platform qualification remain pending.

## Initialize and run

Install the engine as described in the root README. Install the compilers needed
by your products. Start from the consumer's Git root:

```sh
# Go: choose the application version explicitly.
relship-lab init --builder go --app-version 1.2.3

# Rust: opt in to schema 2, optionally selecting a workspace subdirectory.
relship-lab init --builder rust --directory rust-cli
```

Run one initialization command. It refuses to overwrite `release.toml`.
Initialization discovers binary products; review their names, targets, resources
and runtime assertions before use. A bare `init` in a Rust workspace keeps the
schema 1 behavior. `init --schema 2` detects a Rust or Go project in the selected
directory; use `--builder` if both manifests are present.

Every shipped primary binary must print its application version as a complete
whitespace-delimited token with `--version`, or with your configured
`version-args`. A Go toolchain version is not an application release version.
For a Go program with a `main.version` string variable, set
`ldflags = ["-X=main.version={version}"]` in its build table. The engine does not
edit application source to add a version interface.

Commit the reviewed configuration and all required source, manifest, dependency
and hook files. Ignore `target/` before using it for plans or attempts. Then run:

```sh
relship-lab doctor
relship-lab plan --output target/release-kit/plan.json
relship-lab rehearse \
  --plan target/release-kit/plan.json \
  --output target/release-kit/attempt-1
relship-lab status --output target/release-kit/attempt-1
relship-lab status --output target/release-kit/attempt-1 --json
relship-lab verify --output target/release-kit/attempt-1
```

Use a new plan filename and attempt directory for each run. The attempt parent
must exist. Outputs may also be outside the source tree. Planning requires a
clean committed Git checkout and checks the actual working bytes against HEAD.
Ignored inputs outside the root `target/` directory remain unsupported.

`doctor` checks the configuration and probes the required tools. It can inspect
work in progress; planning performs the source and product checks. Neither
command installs a missing compiler or repairs dependency files.

## Controlled-environment opt-in

For a new controlled Rust or Go project, pass `--schema 5` to its explicit
initializer. Go still requires `--app-version`. A CMake project supplies both the
application version and executable mapping:

```sh
relship-lab init --schema 5 --builder cmake --app-version 1.2.3 \
  --cmake-target bird=bird_cli
```

Run one initializer, review the generated source-bound contract, and commit it
before planning. The optional `environment-lock` selects reviewed toolchain and
SDK inputs for local planning or CI. This configuration also supports pinned
recursive submodules and per-product version output matching. See the
[environment guide](environments.md) for setup and preparation commands.

To review an existing schema-4 project, use `relship-lab migrate --schema 5`. Add
`--apply` after reviewing the displayed conversion. The
backup and old plans retain their original contracts. The
[controlled-environment guide](linux-compatibility-design.md) defines the current
CMake fields, dependency archives/license assets, profile/compiler conflicts,
native SDK inspection, Windows CRT selection, protocol-6 commands, and checkpoint
recovery. Windows `compatibility.windows.crt` accepts `follow-project`, `static`,
or `dynamic`. Microsoft CRT DLL/license inputs come from reviewed SDK roots and
are verified from the final package; other shared-library bundling remains
outside this contract. Static inspection and synthetic DLL fixtures do not
qualify real Windows runtime behavior.

Native controlled Rust/Go execution requires reviewed absolute SDK tools and the
complete standard-library closure. With an environment lock, the selected
profile supplies its exact build compiler version. The existing path without a
lock uses Rust/Cargo 1.96.0 or Go 1.27.4 build pins. Locked planning checks
project version requirements and verifies its own exact metadata compilers
before resolving products. CMake-only planning can proceed without Rust or Go.
Native Rust pins its linker for target binaries and host build scripts/proc-macros.
Native SDK identities are checked before executable probes and again before
saving a completed payload. Keep SDKs stable on trusted native workers; endpoint
hash checks do not provide runtime isolation. Dependencies are fetched into private
verified caches before offline builds; Linux Go uses the pinned host SDK for
module download, then its mounted GOMODCACHE with GOPROXY off in the
network-disabled build. Source-owned checks receive exact `{project}`/`{product}`
paths, delivered `{archive}`/`{binary}` paths, and reverified `{input:NAME}` inputs.
Commands and hook environment values use the same expansion. Installed checks
use actual install destinations and support hook environment values. These
protocol-6 rules do not change the schema-2 contract described below.

This newer path validates selected tar.gz, ZIP, deb, and rpm packages through
its own required validation graph. Historical formats, emulation, and worker/draft protocols
remain on their existing paths. Linux broad compatibility does not raise a
baseline automatically when a dependency fails; resolve the dependency or review
a separate profile. The [CI guide](ci.md#protocol-6-controlled-environments-and-sealing)
describes generation ending with a sealed package collection, without a tag or
release.

## Example: two languages in one repository

This example selects the matching macOS ARM64 host. Change the targets to match
your workers and product requirements.

```toml
schema = 2
timeout-seconds = 1200

[[targets]]
os = "macos"
arch = "aarch64"

[[products]]
id = "rust-cli"
directory = "rust"
binaries = ["rust-cli"]
assets = [{ source = "LICENSE", path = "LICENSE" }]

[products.build]
kind = "rust"
package = "rust-cli"
manifest = "Cargo.toml"
features = []
default-features = true

[[products]]
id = "go-cli"
directory = "go"
binaries = ["go-cli"]
assets = [{ source = "LICENSE", path = "LICENSE" }]

[products.build]
kind = "go"
version = "1.2.3"
packages = ["./cmd/go-cli"]
ldflags = ["-X=main.version={version}"]
```

Product IDs are unique. `directory` defaults to `.` and stays within the Git
root. Asset sources and hook script paths are relative to that root. The Rust
manifest is relative to the product directory, which must be its Cargo workspace
root. Workspace member manifests and inherited versions are supported. Cargo
builds use the selected bins, features and default-feature setting with
`--locked --release`.

For Go, each `packages` entry is a local main-package directory corresponding to
the binary at the same position. A product can ship several binaries. Schema 2
currently supports single-module pure Go programs. Go workspaces, vendoring,
local filesystem replacements and packages requiring cgo are rejected. Standard
versioned module dependencies remain supported. Required `go.mod`, `go.sum` and
package source inputs must be tracked. A module without external dependencies
can omit `go.sum`.

Go metadata and builds use readonly module mode. Planning may fetch dependencies
through Go's standard proxy and checksum behavior; it does not run `tidy` or a
checksum-repair step. `GOENV=off`, `GOWORK=off`, `GOTOOLCHAIN=local` and
`CGO_ENABLED=0` prevent ambient Go settings, parent workspaces or automatic
toolchain changes from silently selecting a different build. Missing dependency
inputs fail with diagnostics. Prepare those inputs before generating a plan.

## Targets and checks

Targets use `os` (`macos`, `linux`, `windows`), `arch` (`aarch64`, `x86_64`) and
an optional `abi`. Rust requires `gnu` or `musl` on Linux and `msvc` on Windows;
macOS omits it. Pure Go targets omit `abi`. The target key joins these fields,
for example `linux-aarch64-gnu` or `linux-aarch64`.

Each product uses all configured targets unless its `targets` array selects
specific keys. A Linux Rust/Go repository can declare both target forms and
select the appropriate one for each product. The plan records the adapter's
compiler target as well as the platform identity. Supported configuration does
not certify that a worker has the SDK or that its artifacts have run there.

Runtime checks require a compatible host. Rust also checks the compiler host
ABI. `--skip-runtime` records skipped tasks with reasons and produces only
`build-only/`; offline verification refuses to promote it to verified evidence.
The configuration retains the eight Rust target combinations supported by
schema 1, with coverage reported per actual attempt.

Products accept `prepare` and `checks` arrays of hooks, each with a `command`
argv array and optional `env` string table. Hooks run from the Git root and are
trusted consumer code. They are not an operating-system sandbox. Credential
names and reserved `KIT_` environment declarations are rejected; inherited
command environments are allowlisted.

The engine provides `KIT_PROJECT_DIR`, `KIT_PRODUCT_DIR`, `KIT_ATTEMPT_DIR`,
`KIT_PRODUCT`, `KIT_VERSION`, `KIT_TARGET`, `KIT_GENERATED_DIR`, `KIT_BINARY` and
`KIT_ARCHIVE_DIR`. Checks use binaries extracted from the archive. Preparation
writes generated assets beneath its unit's `KIT_GENERATED_DIR`; declare such an
asset as `{ source = "{generated}/tool.1", path = "man/tool.1" }`. Generated
resources are isolated per product, target and attempt.

`version-binaries` can select a nonempty subset of shipped binaries, including
the primary binary. Omitting helpers from generic version checking requires
product checks that exercise their behavior. An absent selection checks every
binary. The engine validates the declaration; the consumer owns those assertions.

## Plans, state and verification

The plan records source identity, configuration, resolved application versions,
compiler recipes, artifact mappings and ordered dependency tasks. Its identity
excludes absolute checkout and attempt paths. Before executing a saved plan,
the engine reconstructs its recipes and graph from the contract and rejects
changes even if the plan's digest has been recomputed.

Each attempt contains `plan.json`, `receipt.json`, `logs/`, `work/` and, on
success, `verified/` or `build-only/`. The runner saves a `running` task state
before invoking its command, then its result, elapsed time, error and log
reference. Failed attempts retain diagnostics and block subsequent work. They
expose no successful selection. Input mutations are checked after preparation,
build and behavior hooks and again before the selection is sealed.

`status` reads the last recorded snapshot without Git, compilers or the original
checkout. Its JSON output is the receipt. An unfinished snapshot describes the
last observed task; it does not establish that a process is still alive and
does not provide automatic recovery. Schema 1 attempts expose their overall
receipt without task-level progress.

`verify` requires the same source checkout and Git, but no Rust/Go compiler or
network. It checks the canonical plan, complete successful task set, tool identity
fields, exact artifact and member sets, permissions, hashes, static resource
bytes and checksum coverage. Generated scratch directories are not required.
Runtime assertions are not rerun. Unsigned receipts establish consistency of
saved evidence, not authenticated provenance against replacement of the entire
plan, receipt and artifact set.

## Recorded acceptance

The [acceptance index](multilang-results.json) records this increment's checks
and its actual coverage. GoAWK v1.30.1 passed native macOS ARM64 archive and
interpreter behavior checks with an overlay that leaves upstream application
source unchanged. Its saved result also passed Git-only offline verification
and rejected changed archive bytes and extra files. This consumer has no external
Go module dependencies; it does not qualify dependency-heavy Go builds or other
platforms. Raw evidence remains beneath the index's `raw_evidence` path.

The index also retains the earlier controlled CMake checkpoint and a separate
`controlled_cmake_local_closeout` record for the current source. The latter
records 492 passing default Rust tests and two explicitly run native macOS
ARM64 acceptances: final tar.gz/ZIP execution, completed resume and relocated
offline verification; and rejection of unbound headers/static libraries before
application compilation, followed by successful execution with an explicitly
bound dependency. These local fixtures do not qualify the other native hosts
or the generated GitHub pipeline.
