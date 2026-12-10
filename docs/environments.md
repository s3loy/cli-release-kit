# Shared build environments

Controlled Rust, Go and CMake C projects can select a source-bound environment
lock independently of GitHub delivery settings. `release.toml` describes products,
targets, package formats and checks. `release-env.lock` records exact compiler
versions, named platform profiles, SDK identities and tool inputs. A plan
embeds the complete lock text and checks its digest against the tracked file.

```toml
schema = 5
environment-lock = "release-env.lock"
targets = ["macos-aarch64"]
```

Commit the reviewed product configuration, lock and required source before
planning. You can use a local Git repository with no remote or
`release-ci.toml`. Capture native SDK paths and hashes on the machine that will
use them.

## Create and review a lock

Open `relship-lab settings`, then **Build environments and exact toolchains**. Import
an existing reviewed CI configuration, a profile JSON, or a native SDK JSON from
`relship-lab ci inspect-sdk`. The menu also edits exact compiler selections. It shows
the complete proposed documents before saving and preserves unrelated product
comments. When inspecting an SDK, supply the actual roots and tools, then
review the returned identities.

The noninteractive commands preview changes by default. Use `--apply` after
review, then inspect the saved lock. CMake-only projects targeting a curated
Linux architecture can generate a reviewed lock directly:

```sh
relship-lab environment import --cmake-only
relship-lab environment import --cmake-only --apply
relship-lab environment inspect
```

`--cmake-only` creates the pinned glibc-2.17 container profile and its frozen
CMake/Python/Perl support closure for the single configured Linux target. Native
macOS or Windows CMake builds still require a reviewed SDK profile.

```sh
relship-lab environment import --from-ci release-ci.toml
relship-lab environment import --from-ci release-ci.toml --apply
relship-lab environment inspect
```

Importing the project's existing `release-ci.toml` copies its exact versions
and profiles into the lock. Applying that migration sets `environment-lock` in
both documents and removes the duplicate environment and compiler fields from
CI. For a local-only project, import a reviewed profile with
`relship-lab environment import --profile profile.json`, or build a native profile
from the reviewed SDK inspection output. These commands preview and save a
lock for a single-target macOS Rust project with a reviewed Rust 1.96.0 SDK.

```sh
relship-lab environment import --sdk sdk.json --rust-version 1.96.0
relship-lab environment import --sdk sdk.json --rust-version 1.96.0 --apply
```

Use the actual selected version for your SDK. Add `--go-version` for a Go
product. Review the proposed lock, then commit the resulting lock and product
configuration. For CI, put the same reference at the top of
`release-ci.toml`.

```toml
schema = 1
execution-protocol = 6
environment-lock = "release-env.lock"
```

CI supplies the engine installation, workers and protected sealing settings.
Generation uses the lock's planning compiler versions. Conflicting duplicate
CI environment or version fields fail validation. Configurations without a lock
keep their existing profile selection and default tool pins.

## Select local and CI profiles

The lock's `targets` table maps each target ID to the default profile name used
by CI. Optional `local-targets` entries override individual defaults for local
planning. An override needs the same operating system and architecture as its
declared target. The following example uses two named profiles for macOS ARM64,
both already defined in the lock.

```toml
[targets]
macos-aarch64 = "hosted-macos-arm64"

[local-targets]
macos-aarch64 = "local-macos-arm64"
```

Importing another reviewed profile or native SDK into an existing lock adds a
local selection for the matching targets. Use **Choose a local profile for a
target** in settings to select a reviewed profile or restore the default.

```sh
relship-lab doctor
relship-lab plan --output target/relship/local-plan.json
```

Local selection is the default. Generated CI with a lock runs
`relship-lab plan --protocol 6 --environment ci` with its own output path. A saved
locked plan carries its `environment_context` so execution and offline
verification use the profiles it selected. Qualified CI requires the CI context
when the plan embeds a lock. A local attempt executes only on its matching
native host.

## Tool versions and preparation

The lock uses `schema = 1`. `planning-tools` specifies the versions used to
resolve metadata. `build-tools` maps each profile name to its exact Rust and/or
Go versions. A Rust or Go product needs its language version in both places.
CMake-only projects can omit both tables. Every compiler version in these
tables is a stable `major.minor.patch` value. Add `rust-host` to pin a native
compiler triple. In `planning-tools`, omit it to use the current native host.

Before invoking metadata tools, relship-lab checks the planning and selected build
versions against project declarations. A `rust-toolchain` or
`rust-toolchain.toml` channel must be an exact stable Rust release and match the
lock. Cargo `rust-version` (including workspace inheritance) and the Go
`go`/`toolchain` version directives set minimums. For `toolchain default`, only
the Go minimum applies. Install the selected planning compilers in advance.
Relship resolves the specified local rustup toolchain and checks the `go`
found on PATH before invoking it with `GOTOOLCHAIN=local`.

Native profiles need the actual compiler and the complete reviewed SDK.
Update those pins when selecting a new compiler. Linux CI import uses the
curated compiler archives for the chosen version and architecture. A frozen
Linux profile needs matching, reviewed archive pins for each compiler component.
The GNU build baseline remains glibc 2.17, with the same ABI and runtime checks.

Use explicit preparation to acquire declared downloads for locally selected
profiles.

```sh
relship-lab environment prepare --tools
```

Preparation writes per-profile tool inputs under
`target/relship/prepared-tools` and populates the shared archive cache. Product
builds acquire and verify their own inputs. They use the selected Cargo or Go
toolchain and the project's locked dependency declarations for language
dependencies.

The cache stores downloaded bytes by SHA256. Relship checks those bytes on each
use and uses a bounded OS lock and atomic writes when populating the cache.
Corrupt, symlinked or unsafe entries fail. Each attempt extracts inputs and
saves acquisition receipts in its own directory. Set `RELSHIP_CACHE_DIR` to an
absolute directory to override the platform's user cache.

## Pinned submodules

Submodules remain disabled by default. Set the policy in **Choose source
submodule policy** or add it to `release.toml`.

```toml
[source]
submodules = "pinned-recursive"
```

Each repository must be clean, fully initialized and checked out at the commit
recorded by its parent gitlink. The identity retains each module commit/tree
and every tracked file beneath its root-relative path. Wrong commits, hidden
changes, unsafe mappings, checkout filters and missing objects fail. Only the
root `target/` ignored-input exception is retained.

Use the preparation command to fetch missing public, credential-free HTTPS
modules at the commits recorded by their parents.

```sh
relship-lab environment prepare --submodules
```

Preparation validates each mapping before descending and uses detached
checkouts. Run it before doctor or planning when module objects are missing.
The generated CI preparation step appears only for the explicit recursive
policy. Offline verification checks the saved closure identity without Git,
source or network.

## Application versions and doctor

The default rule accepts a complete whitespace-delimited version, optionally
prefixed by `v`. Use the CLI's plain version output when available, such as
zstd's `version-args = ["-q", "--version"]`. For xmlwf, set the literal prefix
in its product table.

```toml
version-match = { kind = "literal", prefix = "expat_" }
```

An optional literal `suffix` ends extraction on the same line. Without one,
ASCII whitespace or the end of the line ends extraction. Exactly one prefix
occurrence is required. If the planned version is `8.23.0`, the returned value
must equal it character for character, so `8.23.0-DEV` fails.
Settings provides **Configure executable version matching**. Runtime checks and
installation scripts use the same rule model. New validation records preserve
binary version outputs for offline verification.

`relship-lab doctor` reports the state of the local checkout, submodules, compiler
requirements, SDK paths and cached downloads. Its exit status follows
`ready_to_plan`. A dirty source tree or an incompatible planning compiler blocks
planning. Missing SDK paths and cached archives can appear as `needs-prepare`
without blocking planning. CMake build inputs come from a pinned archive, so
planning works without CMake on PATH. Doctor checks SDK paths for presence and
reports `runtime_verified = false`. Execution verifies SDK bytes and runs the
required package checks.

Existing saved plans keep their original reader. Changing the lock or source
policy requires a new source-bound plan.
