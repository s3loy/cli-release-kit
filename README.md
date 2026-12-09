# cli-release-kit

A release engine for Rust, pure Go, and CMake C command-line applications.

Describe binaries, resources, target profiles and behavior checks in
`release.toml`. The `relship` command resolves a source-bound plan, builds one
payload per product and target, and creates independently recoverable packages.
Saved task records explain failures and let you verify results without rebuilding.
The project is in development and has not published a relship distribution.

GitHub Actions is the main execution path. The new schema-5 / protocol-6 flow
builds credential-free candidates and fresh rebuilds, validates final packages,
and independently seals the rebuilt collection. It ends with downloadable
artifacts and evidence. The same build contract runs locally with a reviewed
environment lock and the matching native host. Existing protocols retain their
policy-authorized GitHub draft delivery and recovery. Final publication is manual.

## Current capabilities and evidence

| Capability | Implemented behavior | Acceptance boundary |
| --- | --- | --- |
| Languages | Rust workspaces, single-module pure Go, and CMake C with explicit executable mappings and tracked presets | The [local macOS ARM64 CMake fixtures](docs/multilang-results.json) pass controlled build, final-package checks, and resolved dependency boundary checks; real native six-platform qualification remains pending. C++, CGO, and other C build systems need separate adapters. |
| Targets | Protocol 6 uses native Linux, macOS, and Windows x86_64/ARM64 workers. Earlier catalog protocols retain ARMv6/ARMv7 and x86 SSE2 profiles. | [Catalog results](docs/catalog-results.json) cover their recorded controlled ARM32/x86-32 executions; those results do not qualify the new native profiles. |
| Linux compatibility | Independent x86_64/ARM64 GNU C/Rust glibc-2.17 build pins, with final-package checks in pinned 2.17/2.31/2.39 userspaces; pure Go has no claimed minimum libc and must remain static | The [controlled-environment contract](docs/linux-compatibility-design.md) separates input pins, ABI checks, and actual runtime evidence. Older x86_64 experiments do not qualify ARM64 or an old kernel. |
| Windows CRT | Follow project, require static CRT, or require dynamic CRT with pinned app-local Microsoft CRT DLLs and license resources | Ordinary/delay-import closure, architecture, DLL flags, hashes, and license destinations are verified from package bytes. Real Windows x86_64/ARM64 runtime acceptance remains pending. |
| Packages | Protocol 6 validates final tar.gz/ZIP and Linux deb/rpm through independent runtime/install/remove tasks. Legacy protocols retain APK v2, pacman, and ipk. | Native installation evidence belongs to the [recorded environments](docs/linux-package-results.json). Historical results do not establish the new protocol's platform qualification. |
| Trust and recovery | Independent data-only CI sealing, signed package/evidence inventory, payload/package/validation checkpoints; legacy scoped rebuild proofs and complete-set merge | [CI](docs/ci.md) and [worker](docs/workers.md) contracts bind source, engine, environment, and required records. Static verification does not rerun behavior or independently certify a runner. |
| GitHub | Existing account selection, optional missing-tag creation, draft upload/recovery, and remote byte checks | [Live draft evidence](docs/github-live-results.json) is separate from local API tests. Protocol 6 ends with a sealed collection and creates no tag, draft, or release. |
| Consumer CI | Reviewed workflows and pinned HTTPS engine bootstrap; protocol 6 separates credential-free builds from protected source-free sealing | Real six-platform generated CI remains pending and requires actual engine URLs/SHA256 pins and reviewed native SDK inputs. The [hosted Linux comparison](docs/linux-compatibility-results.json) covers its older self-package experiment. |

The recorded local macOS ARM64 CMake fixture passes native build, final tar.gz/ZIP
checks, completed resume, and offline export verification after moving the
original source/attempt and clearing PATH. It covers the generated `bird`
fixture, not curl or another upstream consumer. The other five native platforms,
real Linux x86_64/ARM64 deb/rpm installation, native Windows CRT/DLL runtime
acceptance, and generated six-platform hosted CI remain pending; see the
[dated acceptance record](docs/multilang-results.json).

CMake C is implemented and still needs real consumer/platform acceptance before
the first official release. The new final-package validation path also needs its
actual six-platform CI run. GitHub OIDC attestation verification, platform signing,
and additional installers remain pending. Tests and saved evidence establish
only the source, packages, and environments they exercised.

Run `relship` in a terminal for initialization, settings, plan/build, task
recovery, accounts, and the existing GitHub draft flow. `relship settings` opens
settings directly. Terminal initialization preserves Rust/Go schema-3 behavior
and adds explicit CMake schema-5 initialization. To use controlled environments
for Rust/Go, opt in with `--schema 5`. Existing configurations and saved-record
readers retain their documented behavior. See the
[terminal guide](docs/interactive.md) and the
[controlled-environment contract](docs/linux-compatibility-design.md).

## Install from source

Use Git and the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml).
From this checkout:

```sh
cargo install --path . --locked
```

The Rust package and primary executable are named `relship`; the project
remains cli-release-kit. Installation also provides `cli-release-kit-engine` as
a compatibility command with the same subcommands. See the
[compatibility notes](docs/engine.md#implemented-schema-1) for saved plans.

Legacy execution uses the CLI project's usual compiler, SDK, and system-library
dependencies. Protocol 6 binds reviewed compiler/SDK bytes and dependency inputs
to the plan; native Rust/Go tools cannot fall back to an ambient PATH. Linux
controlled execution also needs Docker on its matching native worker. Building
the engine's TLS dependency requires a host C compiler. Cross builds
need the target C compiler and headers; installed Rust target libraries alone do
not provide that SDK.

## Set up controlled Rust, Go, or CMake C builds

Work in the consumer's Git root with tracked build inputs. Initialize one
builder, then review targets, package formats, resources, and functional checks:

```sh
relship init --schema 5 --builder rust
relship settings
```

For Go, use `relship init --schema 5 --builder go --app-version 1.2.3` with the
actual application version. For a CMake project whose executable target is
`bird_cli`, supply the application version and delivered command mapping:

```sh
relship init --schema 5 --builder cmake --app-version 1.2.3 \
  --cmake-target bird=bird_cli
```

Add `--configure-preset NAME` for a visible tracked source preset. Initialization
reads project files without configuring CMake or inferring executable targets.
Existing schema-4 consumers can review `relship migrate --schema 5`; `--apply`
saves the explicit upgrade with an original backup. Review the full contract
before committing source-bound inputs.

For local builds, use **Build environments and exact toolchains** in settings
to import a reviewed profile or SDK. The optional `release-env.lock` records
compiler versions, SDK identities, and downloadable tool inputs. The
[environment guide](docs/environments.md) covers import, exact versions,
tool and submodule preparation, and per-target local overrides.

For a local archive rehearsal, select the matching native target and commit
the reviewed lock and `release.toml` with the required source files.

```sh
relship doctor
relship plan --output target/relship/local-plan.json
relship rehearse --plan target/relship/local-plan.json \
  --output target/relship/attempt-1
relship verify --output target/relship/attempt-1
```

### Connect controlled builds to CI

Prepare `release-ci.toml` with `schema = 1`, `execution-protocol = 6`, the reviewed
engine source identity, and real HTTPS URL/SHA256 installation pins for every
selected native host. When using a lock, set the same `environment-lock` reference
in both configuration files and review the profiles CI will use. Linux uses
architecture-specific controlled profiles. Native macOS/Windows profiles need
reviewed SDK tools and roots. Rust and Go require the selected compiler and its
standard libraries. Windows dynamic CRT delivery also needs DLL and license
pins in the SDK profile. See the
[CI guide](docs/ci.md#protocol-6-controlled-environments-and-sealing) for exact
runner labels, SDK inspection, bootstrap fields, and protection requirements.

```sh
relship build-info --json
relship ci generate
relship ci check
```

Review the generated diff and commit the configuration, generated files, and
source inputs through your normal process. The manual workflow binds the exact
trusted branch/source/workflow SHA, builds and validates each native profile,
then independently verifies and seals fresh rebuilt packages on a separate
protected runner. It uploads the sealed package/evidence collection without a
tag or release. `relship ci verify-seal --output PATH --public-key KEY` verifies
that collection without a source checkout, SDK, build tree, or network.
Real native six-platform execution and platform qualification remain pending.

## Set up legacy GitHub draft delivery

After installing relship, work in the consumer's Git root with its usual
compiler, SDK and tracked build inputs available. For a Rust project:

```sh
relship init --schema 4 --builder rust
relship settings
relship doctor
relship build-info --json
```

For Go, initialize with `relship init --schema 4 --builder go --app-version 1.2.3`
and supply the application's actual version. Inspect target and format support
with `relship targets --builder rust --json` or `relship targets --builder go --json`.
Add functional checks for the behavior that matters to the application.

Prepare `release-ci.toml` and the public trust policy using the
[CI installation and runner profile](docs/ci.md#prepare-an-installation-profile).
A catalog consumer sets `execution-protocol = 5`. Supply reviewed HTTPS engine
URLs and a SHA256 for every runner platform; relship does not publish those
binaries for you. Configure the repository's protected rebuild/delivery
environments and their separate secrets. Account identity and repository owner
are independent, including for organization repositories.

```sh
relship ci generate
relship ci check
```

Review and commit the configuration, public policy, generated `.github` files
and declared source inputs through your normal process. The PR workflow checks
unprivileged candidates. The release workflow runs manually from the configured
trusted branch, performs fresh protected rebuilds and ends with a verified draft.
Review that draft in GitHub before publishing it manually. Follow the
[recovery instructions](docs/ci.md#save-and-explicitly-restore-legacy-delivery-state)
when an upload is interrupted.

## Local archive quickstart

This Rust-only example preserves the simplest existing contract. For selectable
formats and catalog runtime profiles, use the [delivery](docs/delivery.md) and
[catalog](docs/catalog.md) guides.

Run the following commands in the Rust CLI project you want to package. Use its
Git root, which must also be the Cargo workspace root. The project needs a valid
`Cargo.lock`; create one with `cargo generate-lockfile` if it does not have one.

```sh
relship init
```

`init` discovers workspace binaries and creates `release.toml` without overwriting
an existing file. It selects the current host target. Review the generated file
and declare the resources and behavior checks your release needs.

For example, a single binary on a Linux ARM64 worker can use:

```toml
schema = 1
targets = ["aarch64-unknown-linux-gnu"]

[[products]]
package = "my-cli"
binaries = ["my-cli"]
assets = [
  { source = "README.md", path = "README.md" },
  { source = "LICENSE", path = "LICENSE" },
]
```

Keep the host target generated by `init` when running on a different platform.
By default, each binary must support `--version` and print its package version.
Add product checks for the behavior that matters to your CLI. Features, generated
resources and helpers without a version interface are covered in the
[configuration reference](docs/engine.md#implemented-schema-1).

Commit `release.toml`, `Cargo.lock` and all declared resource and hook files.
Planning requires a clean checkout. Ensure `target/` is ignored by Git before
using it for output.

```sh
git add release.toml Cargo.lock
git commit -m "chore(release): add release configuration"

relship doctor
relship plan --output target/release-kit/plan.json
relship rehearse \
  --plan target/release-kit/plan.json \
  --output target/release-kit/attempt-1
relship verify --output target/release-kit/attempt-1
relship status --output target/release-kit/attempt-1
```

Choose a new plan filename and attempt directory for each run.

## Results

A successful schema-1 quickstart attempt contains:

```text
attempt-1/
  verified/       # Release archives and SHA256SUMS
  plan.json
  receipt.json
  logs/           # Commands, exit status, timings, stdout and stderr
  work/           # Build and runtime-check directories
```

The engine writes tar.gz or ZIP archives and validates the exact file set,
resource bytes, permissions and checksums. It runs version checks and your
product checks against binaries extracted from the archives. Only a passing
attempt exposes `verified/`; failures retain a receipt and logs.

The schema-1 quickstart needs a worker matching the selected target for runtime
verification. Schema 4 additionally supports the explicit
[controlled runtime profiles](docs/catalog.md#select-native-or-controlled-runtime-execution).
Use `--skip-runtime` to produce `build-only/` when you only want to build; `verify`
rejects those results. Offline verification needs the same clean source checkout
and Git, and does not call Cargo or rerun hooks.

## Examples and documentation

- [Local and CI build profiles, toolchain selection, and pinned submodules](docs/environments.md)
- [Controlled Rust, Go and CMake C environments, CRT delivery, and acceptance boundaries](docs/linux-compatibility-design.md)
- [Baseline experiment plan and retained evidence for Rust, Go and C](docs/linux-baseline-experiments.md)
- [GitHub Actions setup, pinned installation and explicit recovery](docs/ci.md)
- [Rust and Go configuration, hooks and task status](docs/multilang.md)
- [Canonical target IDs, compiler profiles and runtime evidence](docs/catalog.md)
- [Selectable formats, one-build packaging and package recovery](docs/delivery.md)
- [Worker assignments, recovery, candidates and trusted collections](docs/workers.md)
- [GitHub draft uploads, tag creation and recovery](docs/github.md)
- [Rust schema 1 configuration and input requirements](docs/engine.md)
- [git-cliff and xh integration examples](examples/consumers/README.md)
- [Architecture](docs/adr/0003-independent-release-engine.md)
- [Earlier Python CLI and native package integrations](docs/legacy-python.md)

## Development

The standard test suite needs Rust and Go on PATH. The local CMake integration
uses `RELSHIP_TEST_CMAKE` or an installed `cmake`, with its C compiler/build tool;
it skips when CMake is absent. Controlled SDK integration and native platform
acceptance need their explicit reviewed inputs and corresponding runners.

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The [repository checks](.github/workflows/ci.yml) also cover the preserved Python
implementation. Its dependencies and commands are in the
[legacy guide](docs/legacy-python.md#ci-development-and-integrations).

## Special thanks

The Rust engine uses clap, serde, serde_json, toml, sha2, tar, flate2, zip, libc,
wait-timeout, anyhow, ed25519-dalek, getrandom, ureq, percent-encoding and log.
The terminal menus use dialoguer and console; settings edits use toml_edit.
Native package readers use ar, cpio, rpm and zstd, with semver for native version
validation and md-5/sha1 for package-format integrity fields. nFPM 2.49.0 is the
external native-package writer.
Tests also use tempfile. Thanks to their maintainers;
exact dependency versions are recorded in [Cargo.lock](Cargo.lock).

Thanks to [cargo-dist](https://github.com/axodotdev/cargo-dist),
[nFPM](https://github.com/goreleaser/nfpm),
[libarchive](https://github.com/libarchive/libarchive),
[libarchive-c](https://github.com/Changaco/python-libarchive-c) and
[PyYAML](https://github.com/yaml/pyyaml) for the tools used by the Python prototype.
Their versions, roles and licenses are listed in the
[legacy integrations](docs/legacy-python.md#upstream-integrations).

Thanks also to the maintainers of [git-cliff](https://github.com/orhun/git-cliff),
[xh](https://github.com/ducaale/xh), [diskus](https://github.com/sharkdp/diskus),
[hexyl](https://github.com/sharkdp/hexyl) and
[hyperfine](https://github.com/sharkdp/hyperfine) and
[GoAWK](https://github.com/benhoyt/goawk), whose projects have been used to
test consumer compatibility. This repository contains integration overlays;
upstream source and licenses remain with those projects.

## License

Original cli-release-kit code is licensed under [MIT](LICENSE). Third-party code,
libraries and tools retain their own licenses.

When copying or adapting upstream code, record its source, revision and changes.
Preserve the copyright, license and NOTICE material required by the upstream
terms, including in distributions. Attribution here does not replace those terms.
