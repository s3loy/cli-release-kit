# 0.1 status, support, and evidence

Updated: 2026-12-10. This page describes the product boundary for the source
tree that reports `relship 0.1.0`. The dated result files are historical and
remain bound to the source identities they record.

## The user promise

The supported 0.1 path is deliberately narrow:

> For a committed Rust CLI checkout, on a native host matching the selected
> target, `relship` creates a source-bound plan, builds a schema-1 tar.gz or ZIP
> archive, runs the declared checks against the extracted bytes, and verifies
> the saved result without rebuilding.

This is a local release-planning and artifact-verification promise. It is not a
promise that every implemented language, target, package format, worker path,
CI workflow, or delivery adapter is ready for production use. The project is a
pre-release and has no published `relship` distribution.

The supported entry point is `relship`; experimental commands are exposed by
the separate `relship-lab` binary. Both binaries are built from the same engine,
and source installation installs both. Only `relship` is part of the 0.1
support promise. The current evidence-backed score is 9/10 for both product
maturity and engineering quality within this declared scope. The evidence is in
[integration-results.json](integration-results.json), the rubric is in
[maturity](maturity.md) and [quality](quality.md), and lifecycle details are in
[support](support.md).

## Support layers

### Stable 0.1 path

The following commands and behavior form the documented schema-1 local Rust
path:

```text
relship init
relship doctor
relship plan --output target/release-kit/plan.json
relship rehearse --plan target/release-kit/plan.json --output target/release-kit/attempt-1
relship status --output target/release-kit/attempt-1
relship verify --output target/release-kit/attempt-1
```

The plan is bound to the Git commit/tree and the declared source inputs.
Planning requires a clean tracked checkout. The build and runtime checks must
run on a host matching the selected target. A passing attempt exposes
`verified/`; a runtime skip exposes only `build-only/` and is rejected by
`verify`. Unsigned local receipts detect changed bytes and inconsistent records;
they do not authenticate an author against an attacker who can replace the
entire plan and artifact set.

The acceptance evidence for this path is:

- [integration-results.json](integration-results.json): committed-baseline
  source installation, the current-source macOS ARM64 `git-cliff 2.14.2` run,
  the hosted Linux x86_64 fresh-clone/workspace fixture E2E, release artifacts,
  and the associated hosted CI/security/fuzz records.
- [engine-results.json](engine-results.json): historical initial macOS ARM64
  fixture for the first local plan/build/archive/offline-verify increment.
- [engine-consumer-results.json](engine-consumer-results.json): historical GNU
  Linux ARM64 runtime acceptance for `git-cliff 2.14.2` and `xh 0.26.2`.

Linux x86_64 is fixture-qualified only: it has not been re-run against a current
real consumer and does not establish package-manager or arbitrary-workspace
coverage. Linux ARM64 consumer records are historical. These records also do
not establish Windows, macOS x86_64, or every Cargo dependency shape.

The concise host support matrix is in [support](support.md#support-matrix).
Other host and target combinations remain unqualified even when the source
builds successfully.

### Experimental

The code contains the following paths, but they are outside the 0.1 support
promise until the roadmap gates are met. They are exposed by the experimental
`relship-lab` entry. The guide index is [experimental](experimental.md).

| Surface | Current evidence and boundary |
| --- | --- |
| Schema 2 Rust/pure-Go archives; protocol 3 workers | [multilang-results.json](multilang-results.json) records GoAWK `v1.30.1` on macOS ARM64 with offline verification. GoAWK has no external module dependencies; dependency-heavy Go is not qualified. |
| Schema 3 native package formats | [linux-package-current-results.json](linux-package-current-results.json) records current source `10b00b3`: both Linux architectures generated deb, RPM, APK, pacman and ipk for fixture versions 1.2.3 and 1.2.4; Alpine ARM64 exercised apk/dpkg/pacman/opkg lifecycles and AlmaLinux x86_64 exercised the dnf/rpm lifecycle, with 159 checks and 20 artifact checks passing. [linux-package-results.json](linux-package-results.json) remains historical Linux ARM64 evidence. Non-repeated host/format lifecycle cells, repository metadata, dependency resolution, services, unsigned-package trust, physical x86 hardware, and publication are not covered. |
| Schema 4 catalog and controlled runtime | [catalog-results.json](catalog-results.json) records historical controlled ARM32/x86-32 execution, packaging, resume, and collection checks. These records do not qualify current native profiles or a hosted run. |
| Schema 5 CMake C and protocol 6 | [multilang-results.json](multilang-results.json) records a local macOS ARM64 `bird` fixture: final tar.gz/ZIP checks, completed resume, relocated source-free verification, and a rejected unbound dependency. This is a generated fixture, not a real upstream CMake consumer or a six-platform qualification. |
| CI generation and sealing | [ci-results.json](ci-results.json) records local workflow generation, bootstrap tests, and adapter checks. No hosted workflow dispatch or six-platform runtime matrix is recorded there. |
| GitHub draft delivery | [github-live-results.json](github-live-results.json) records one private GitHub.com draft for a fixed macOS ARM64 Rust/Go fixture. Final publication remained manual. Organization policy, other platforms, and a new remote run are not implied. |
| Terminal menus | [interactive-results.json](interactive-results.json) records the macOS ARM64 terminal flows and settings behavior available at its recorded source. Linux and Windows terminal execution are not qualified. |

These are implemented paths, not abandoned prototypes. Their evidence is simply
too narrow to promote them into the supported layer. A generated workflow,
mocked API test, successful package listing, or static inspection is not a
native acceptance run.

### Not available or not claimed

The following are not part of the 0.1 product:

- production signing, platform signing, OIDC attestation verification, or a
  complete authenticated provenance chain;
- automatic final GitHub publication, tag/package publication, or release
  promotion;
- a real hosted six-platform acceptance matrix;
- C++, CGO, non-CMake C build systems, arbitrary language adapters, or arbitrary
  install scripts;
- a hermetic OS sandbox around consumer build code;
- guaranteed compatibility for every target, SDK, package manager, workspace,
  dependency, or consumer integration;
- a published `relship` binary, crate, wheel, or other distribution.

The engine validates its recorded source and package bytes. It does not prove
that a runner is independent, that a package repository will accept a package,
or that a service will run correctly after installation.

## How to interpret a passing record

A passing local record means that the recorded commands completed against the
recorded source, inputs, host, and tools. It does not mean:

- the current checkout is qualified;
- every target in the configuration was exercised;
- a different engine source can resume or produce identical evidence;
- a package manager or runtime is available on the target user's machine; or
- the result is appropriate for publication without review.

When changing the engine, plan, fixture, or documented acceptance scope, rerun
the relevant command or record the gap explicitly. The [roadmap](roadmap.md)
defines the evidence required before a path is promoted. The
[compatibility guide](compatibility.md) defines what existing saved records and
configuration versions mean. [Quality gates](quality.md) defines the evidence
required for an engineering-quality claim.
