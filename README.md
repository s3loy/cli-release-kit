# cli-release-kit

`relship` is a pre-release, source-bound release engine for Rust, pure Go, and
CMake C command-line applications. It creates a plan from a committed Git
checkout, builds locally, checks packaged bytes, and verifies saved evidence
without rebuilding. The repository also contains the earlier Python
`cli-release-kit` track; the two tracks are independent.

> **0.1 status:** there is no published `relship` distribution. The supported
> 0.1 path is the local schema-1 Rust archive flow on a matching native host.
> The other schemas and execution protocols are implemented experiments with
> narrower acceptance evidence, not part of the 0.1 support promise. See
> [status](docs/status.md) and [compatibility](docs/compatibility.md).

## What 0.1 promises

For a committed Rust CLI checkout, on a native host matching the selected
target, `relship` can:

- bind the plan to the source commit, tree, configuration, lockfile, declared
  inputs, and engine identity;
- build the selected CLI and one tar.gz or ZIP archive using the existing
  schema-1 contract;
- run the configured version and behavior checks against bytes extracted from
  the archive;
- expose `verified/` only after the complete archive, checksums, permissions,
  and resource bytes pass; and
- inspect and verify that saved result later without rerunning Cargo, hooks, or
  network requests.

The promise stops there. In 0.1, `relship` does not promise a hosted
six-platform release matrix, native package installation on every distribution,
production signing or attestation, final GitHub publication, or a published
engine distribution. Those paths are either experimental or not implemented.

## Quickstart

Requirements: the pinned Rust toolchain, Git, a Cargo workspace root with a
`Cargo.lock`, a clean tracked checkout, and a native host matching the selected
target. Install the engine from this source tree:

```sh
cargo install --locked --path .
```

In the CLI project you want to package:

```sh
relship init
```

Review the generated `release.toml` and declare the resources and behavior
checks the CLI needs. Keep the target selected by `init` unless you are prepared
to build and run on a matching native host. Commit the configuration and every
declared input, and make sure output below `target/` is ignored.

```sh
relship doctor
relship plan --output target/release-kit/plan.json
relship rehearse \
  --plan target/release-kit/plan.json \
  --output target/release-kit/attempt-1
relship verify --output target/release-kit/attempt-1
```

Use `relship status --output target/release-kit/attempt-1` to inspect the saved
attempt state. A passing attempt contains `verified/` with the archive and
`SHA256SUMS`, plus the plan, receipt, logs, and work directory. `--skip-runtime` produces
`build-only/`; `verify` deliberately rejects that result. Use a fresh attempt
directory for each run. The exact schema-1 fields and source-input rules are in
the [engine contract](docs/engine.md#implemented-schema-1).

## When to use it

Use `relship` when you need a local, inspectable release rehearsal or a
source-bound archive check and can commit every build input. It is useful for
finding release-layout and behavior failures before they reach a slower CI
runner.

Do not use the 0.1 supported path as the only gate for a public release, for a
platform matrix you have not exercised, for a Go or CMake project that has not
accepted the experimental contract, or when the release requires a hermetic
sandbox, authenticated provenance, platform signing, package-repository
publication, or unattended final publication. Those requirements need explicit
additional evidence and review.

## Support layers

| Layer | What it contains | How to treat it |
| --- | --- | --- |
| Stable 0.1 path | Schema-1 local Rust archive flow: `init`, `doctor`, `plan`, `rehearse`, `status`, `verify`, exact archive checks, native-host runtime checks | The documented path is the release commitment for this pre-release. It has local fixture and real-consumer evidence, not a hosted platform qualification. |
| Experimental | Schema 2 Rust/pure-Go archives; schemas 3–5; protocols 3–6; CMake C; native package formats; workers, rebuilds, merges, signing; terminal menus; CI generation; GitHub drafts | Implemented paths remain available for review and adoption work, but may change and require their own source, host, SDK, trust, and acceptance checks. |
| Not available | Production attestation or platform signing, final publication, real six-platform qualification, arbitrary languages or build systems, C++, CGO, non-CMake C, hermetic execution, and a published engine distribution | Do not infer these capabilities from a command name, a generated workflow, or a local passing record. |

The [status record](docs/status.md) lists the evidence behind each layer. The
[schema and protocol compatibility guide](docs/compatibility.md) explains the
different version numbers and saved-record rules. The [roadmap](docs/roadmap.md)
lists the gates that must be met before any experimental path is promoted.

## Choose a guide

| If you need | Start here |
| --- | --- |
| Schema-1 Rust local archives | [Engine contract](docs/engine.md) |
| Schema-2 Rust/Go local and worker paths | [Rust and Go guide](docs/multilang.md) |
| Linux deb/rpm/APK/pacman/ipk packages | [Delivery formats](docs/delivery.md) |
| Catalog targets and controlled runtime profiles | [Catalog](docs/catalog.md) |
| CMake C and controlled build environments | [Controlled environments](docs/linux-compatibility-design.md) |
| Reviewed consumer CI | [CI guide](docs/ci.md) |
| Workers, recovery, and trusted rebuild collections | [Worker contract](docs/workers.md) |
| GitHub draft upload and recovery | [GitHub draft guide](docs/github.md) |
| Terminal menus and settings | [Interactive guide](docs/interactive.md) |
| Earlier Python implementation | [Legacy Python guide](docs/legacy-python.md) |
| Examples and architecture decisions | [Examples](examples/consumers/README.md), [ADR 0003](docs/adr/0003-independent-release-engine.md) |

## Development

The engine checks use the pinned Rust toolchain. The test suite also uses Go,
and the CMake integration runs only when its explicit test setup is available.

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
python3 scripts/check_repository.py --require-tracked
pre-commit run --all-files
```

The repository also preserves the Python implementation. Its dependencies and
checks are documented in the [legacy guide](docs/legacy-python.md). See
[CONTRIBUTING.md](CONTRIBUTING.md) for the two-track boundary and packaging
rules. A local test or package listing is not a hosted CI result, a registry
publication, or a production release.

## Credits

The Rust engine uses clap, serde, serde_json, toml, sha2, tar, flate2, zip,
libc, wait-timeout, anyhow, ed25519-dalek, getrandom, ureq,
percent-encoding, log, dialoguer, console, toml_edit, ar, cpio, rpm, zstd,
semver, md-5, and sha1. Native packages use nFPM 2.49.0. Exact versions are in
[Cargo.lock](Cargo.lock). Thanks to the maintainers of these projects and to the
projects used for consumer compatibility testing; historical Python integration
details remain in the [legacy guide](docs/legacy-python.md#upstream-integrations).

## License

Original cli-release-kit code is licensed under [MIT](LICENSE). Third-party code,
libraries, and tools retain their own licenses. When copying or adapting
upstream code, record its source, revision, and changes and preserve the
required copyright, license, and NOTICE material.
