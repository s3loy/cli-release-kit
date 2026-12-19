# Support, lifecycle, and failure reporting

Updated 2026-12-19. This page defines how users should install, upgrade,
verify, and report defects for the `relship 0.1.0` candidate. It is part of
the product boundary described in [status](status.md) and scored in
[maturity](maturity.md).

## Supported acquisition

Source installation is the only supported acquisition method for 0.1.
Use the reviewed source directory with Git and Rust 1.96.0. The public
branch can differ from the local candidate.

```sh
cargo install --locked --path .
relship --version
```

Release workflow artifacts are evidence candidates until a release note names
them as supported. No `relship` binary, crate or GitHub Release has been
published. The [Linux self-distribution rehearsal](linux-self-release.md)
creates local unsigned packages for testing.

## Support matrix

The support unit is the combination of host operating system, host
architecture, consumer target, Rust toolchain, and declared source inputs. A
passing record for one combination does not qualify another. The latest
[local run](candidate-results.json) used an uncommitted snapshot.
The last integrated hosted assessment covered commit `26697bf`. Repeat
the checks at the reviewed commit before release.

| Host and consumer target | 0.1 status | Recorded evidence | Boundary |
| --- | --- | --- | --- |
| macOS ARM64 (`aarch64-apple-darwin`) | Local source install and real consumer | The candidate packaged both commands, then the extracted CLI built and verified Sparrow and `git-cliff 2.14.2`. | Other macOS architectures and dependency graphs need their own checks. |
| Linux x86_64 (`x86_64-unknown-linux-gnu`) | Local emulation, earlier hosted fixture | Offline source install, 40 stable-path tests and six package checks passed. The packaged CLI built and verified Sparrow and `git-cliff 2.14.2`. [Hosted checks at 26697bf](https://github.com/s3loy/cli-release-kit/actions/runs/48460282500) covered the fresh-clone and workspace fixtures. | Repeat the current build on a native x86_64 worker. |
| Linux ARM64 (`aarch64-unknown-linux-gnu`) | Local matching-CPU tests | Offline source install, 40 stable-path tests and six package checks passed. The packaged CLI built and verified Sparrow and `git-cliff 2.14.2`. | The Docker userspaces share a kernel. Hosted checks remain open for the release commit. |
| macOS x86_64 | Not qualified | No stable-path acceptance record | Source builds do not create support. |
| Windows x86_64 | Not qualified for stable runtime | Hosted CI covers a native Windows subset and release packaging | Build and planning evidence does not establish stable runtime behavior. |
| Other hosts, targets, or cross-compilation | Not supported for 0.1 | No matching evidence | Use an experimental guide only after accepting its contract. |

For a qualified host, the stable consumer shape is a committed Rust Cargo
checkout with `Cargo.lock`, declared inputs, a schema-1 `release.toml`, and a
native build target that matches the host. Experimental Go, CMake, package, and
worker shapes are listed in [status](status.md).

## Stable and experimental entries

The product has one stable entry and one explicit experimental entry:

- `relship` is the only supported command name. The 0.1 quickstart, help,
  compatibility policy, tests, and release notes agree on its behavior.
- `relship-lab` is the experimental entry. It is built and tested from the same
  source and included in release workflow artifacts, but it does not inherit the
  0.1 support promise.

## Compatibility and upgrades

Within 0.1, the supported compatibility target is the documented schema-1 local
Rust path and its ordinary saved-record readers. A patch release must not
silently reinterpret schema-1 configuration, plans, receipts, archive checks, or
verification outcomes.

To upgrade a source installation, fetch the relship source and check out
the tag or commit you reviewed. Confirm the commit in a clean checkout.
Run the following commands from its root.

```sh
cargo install --locked --path . --force &&
  relship --version
```

Return to your CLI repository, run `relship doctor` and create a new plan.
Saved attempts remain bound to
the source identity, inputs, host, and tools recorded in them. Do not edit a
saved plan or reuse an attempt after changing the engine, configuration, source,
or build environment.

Experimental schemas, protocols, package formats, and generated automation may
change before they are promoted. A breaking change must use a new contract where
saved records would otherwise be ambiguous, reject incompatible input clearly,
and document the migration path in [compatibility](compatibility.md) and
[CHANGELOG](../CHANGELOG.md).

## Deprecation policy

- Stable schema-1 commands and readers are not removed without a release note
  and a documented replacement.
- Experimental names may change faster, but saved records must be rejected
  rather than misread when their contract is unsupported.

## Verify an artifact

From the [quickstart](../README.md#quickstart) checkout, use the same
`run` variable to check the local result.

```sh
relship verify --output "$run/attempt-1"
```

For a downloaded workflow archive, use the
[Linux, macOS or Windows instructions](artifact-usage.md#verify-a-downloaded-workflow-artifact).
They check the archive name and digest against the sidecar before extraction.
Review the target and source commit in `BUILD-INFO.txt` before running either program.

A checksum detects changed bytes relative to the published checksum file. It
does not authenticate the author or establish that an artifact was built by a
trusted runner. Actions artifacts are not GitHub Releases and expire after
their retention period.

## Reporting a failure

Before opening an issue, collect the following with secrets removed:

```sh
relship --version
relship doctor
git rev-parse HEAD
git status --short
cargo --version
rustc -vV
```

Also include:

- the exact command and exit code;
- host operating system, architecture, and consumer target;
- the relevant `release.toml` section;
- whether the failure occurred in `doctor`, `plan`, `rehearse`, `verify`, or
  `status`;
- the first actionable error and the relevant `report.json` or log excerpt;
- whether the attempt contains `verified/`, `build-only/`, or no final result.

Use the repository bug template for non-security defects. Report suspected
vulnerabilities through the private channel in [SECURITY.md](../SECURITY.md),
not a public issue. Do not attach credentials, private source, or unreviewed
build artifacts.

## Troubleshooting order

1. Run `relship doctor` and fix the first reported blocker.
2. Confirm every required input is tracked and the checkout is clean.
3. Confirm the selected target matches the native host.
4. Use a new output directory instead of reusing an attempt.
5. Verify the saved checksum before inspecting archive contents.
6. Check [compatibility](compatibility.md) for schema and source-identity rules.
7. Report the failure with the evidence listed above if the issue remains.

## Explicitly unsupported requests

Support is not provided for production attestation, platform signing,
unattended final publication, real six-platform qualification, arbitrary
languages or build systems, C++, CGO, non-CMake C builds or hermetic execution.
