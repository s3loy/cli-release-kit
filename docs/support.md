# Support, lifecycle, and failure reporting

Updated: 2026-12-10. This page defines how users should install, upgrade,
verify, and report defects for the `relship 0.1.0` pre-release. It is part of
the product boundary described in [status](status.md) and scored in
[maturity](maturity.md).

## Supported acquisition

Source installation is the only supported acquisition method for 0.1:

```sh
git clone https://github.com/s3loy/cli-release-kit.git
cd cli-release-kit
cargo install --locked --path .
relship --version
```

Release workflow artifacts are evidence candidates until a release note names
them as supported. No `relship` binary, crate, wheel, or GitHub Release has been
published. Do not install the legacy Python `cli-release-kit` package as a
substitute for the Rust engine.

## Support matrix

The support unit is the combination of host operating system, host
architecture, consumer target, Rust toolchain, and declared source inputs. A
passing record for one combination does not qualify another.

| Host and consumer target | 0.1 status | Current evidence | Boundary |
| --- | --- | --- | --- |
| macOS ARM64 (`aarch64-apple-darwin`) | Qualified current path | [integration-results.json](integration-results.json) records source installation, stable fixture verification, and a current-source `git-cliff 2.14.2` consumer run | Arbitrary dependency graphs and other macOS architectures are not implied. |
| Linux x86_64 | Qualified current fixture path | Hosted [repository checks](https://github.com/s3loy/cli-release-kit/actions/runs/48456947137) pass the stable fresh-clone and workspace fixture E2E | Fixture qualification does not establish every real Linux consumer or package manager. |
| Linux ARM64 (`aarch64-unknown-linux-gnu`) | Historical only | Earlier `git-cliff 2.14.2` and `xh 0.26.2` records remain in [engine-consumer-results.json](engine-consumer-results.json) | The integrated source has not re-run these consumers, so this is not a current stable claim. |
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
- `cli-release-kit-engine` is a compatibility binary for existing Rust callers.
  It is not the product name and receives no new documentation path.
- `cli-release-kit` is the independently versioned Python legacy command. It is
  neither an alias nor a migration target for `relship`.

An experimental command that is reachable from a current binary is still
experimental. Command reachability does not promote it into the 0.1 contract.

## Compatibility and upgrades

Within 0.1, the supported compatibility target is the documented schema-1 local
Rust path and its ordinary saved-record readers. A patch release must not
silently reinterpret schema-1 configuration, plans, receipts, archive checks, or
verification outcomes.

Upgrade a source installation with:

```sh
git fetch origin
git checkout <reviewed-tag-or-commit>
cargo install --locked --path . --force
relship --version
```

Then run `relship doctor` and create a new plan. Saved attempts remain bound to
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
- The `cli-release-kit-engine` compatibility binary is announced for at least
  one pre-1.0 minor release before removal.
- Experimental names may change faster, but saved records must be rejected
  rather than misread when their contract is unsupported.
- The Python legacy track has its own version and deprecation schedule; it does
  not inherit the Rust engine schedule.

## Verify an artifact

For a local `verified/` result:

```sh
(cd target/release-kit/attempt-1/verified && sha256sum -c SHA256SUMS)
```

For a downloaded release-workflow archive, verify the adjacent checksum first,
then extract and inspect `BUILD-INFO.txt`:

```sh
sha256sum -c relship-<version>-<target>.tar.gz.sha256
tar -xzf relship-<version>-<target>.tar.gz
./relship-<version>-<target>/relship --version
sed -n '1,120p' relship-<version>-<target>/BUILD-INFO.txt
```

Use `shasum -a 256 -c` on macOS. Windows users should use `Get-FileHash
-Algorithm SHA256`, expand the ZIP, and run `relship.exe --version`. Full
instructions are in [artifact usage](artifact-usage.md).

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
languages or build systems, C++, CGO, non-CMake C builds, hermetic execution, or
use of the Python legacy track as the Rust engine.
