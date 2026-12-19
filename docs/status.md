# 0.1 status, support, and evidence

Updated 2026-12-19. Each result below applies to the source, host and
toolchain it identifies.

## The user promise

`relship` takes a committed Rust CLI checkout and builds a tar.gz or ZIP
archive for a matching native host. It runs the declared checks against
the extracted files. You can verify the saved result without rebuilding.

Install the 0.1.0 candidate [from source](../README.md#install-from-source).
It includes the supported `relship` command and the experimental `relship-lab`
command. Local packages and workflow artifacts are unsigned candidates.
See [support](support.md) for installation and upgrade details.

## Support layers

### Stable 0.1 path

The [quickstart](../README.md#quickstart) walks through a local release.
Run `relship init --print` to preview the schema-1 configuration. Review and
commit the selected inputs before `doctor` and `plan`. Use `rehearse` to build
and test, `status` to read the last saved receipt, and `verify` to recheck the
actual files. The [manual](engine.md) covers each command and retry behavior.

New plans bind the engine source, Git commit and tree, and declared inputs.
After an engine change, create a new plan. Older completed attempts can
still be checked under their [saved-record contract](compatibility.md).
Planning requires a clean tracked checkout. The build and runtime checks must
run on a host matching the selected target. A passing attempt exposes
`verified/`. Skipping runtime checks produces `build-only/`, which `verify`
rejects. Unsigned receipts detect changed bytes and inconsistent records.
Anyone who can replace the entire set of records and artifacts can also
replace its checksums.

The [0.1.0 candidate results](candidate-results.json) identify the engine
and individual archives tested on December 19. A clean, isolated copy of
the working tree installed exactly two commands. On Apple Silicon, relship
packaged itself, then the extracted programs built and verified Sparrow.

On all three targets, the packaged CLI built and verified `git-cliff 2.14.2`.
Each archive contained the same 13 paths with the same file modes. The
three executables differed by target. The four upstream documents, manual
and five shell completions had identical hashes across targets. Each run
exercised the extracted generators and changelog command, verified its
archive with only Git in `PATH`, and rejected a changed archive and an
extra file.

On both GNU/Linux targets, the source install and the extracted commands
built identical Sparrow archives without network access. Each architecture
passed 40 tests across eight stable-path suites and six separate
[package checks](linux-self-release.md#what-the-task-checks). ARM64 matched
the Docker server CPU. x86_64 ran under emulation.

The macOS and both Linux executables also verified the same macOS archive
with only Git in `PATH`. On each host, all 14 modified copies failed the
expected check. One case removed execute permission from the CLI and updated
the receipt and checksums to match. The package contract still required an
executable. The original files passed again after restoration. The Linux
hosts inspected the macOS files without running the macOS programs.

The isolated test commit identifies the snapshot in the local verification
bundle. The [tracking check](../scripts/check_repository.py) passed in that
checkout. The development index still lacked 29 required inputs and included
one retired entry point when the snapshot was tested. No release commit or
hosted run is associated with these results.

Earlier results apply to their own source versions.

- [linux-self-release-results.json](linux-self-release-results.json) records
  the December 12 builds, consumer examples and distribution comparisons.
- [integration-results.json](integration-results.json) records source
  installation at `26697bf`, the macOS ARM64 `git-cliff 2.14.2` run,
  the hosted Linux x86_64 fresh-clone/workspace fixture E2E, release artifacts,
  and the associated hosted CI/security/fuzz records.
- [engine-results.json](engine-results.json): historical initial macOS ARM64
  fixture for the first local plan/build/archive/offline-verify increment.
- [engine-consumer-results.json](engine-consumer-results.json): historical GNU
  Linux ARM64 runtime acceptance for `git-cliff 2.14.2` and `xh 0.26.2`.

Use the [support matrix](support.md#support-matrix) to check a host and
target together. A local container result leaves native hosted verification
of the selected release commit open.

### Experimental

The [experimental guide](experimental.md) lists the `relship-lab` commands
and the separate Linux self-distribution task. All remain outside the 0.1
support promise until the roadmap gates are met.

| Surface | Recorded evidence and boundary |
| --- | --- |
| [Distribution reports](distribution.md) | Local files are rechecked against the retained records. GitHub comparisons require explicit release coordinates. Repology reports repository versions independently of release assets. |
| Schema 2 Rust/pure-Go archives; protocol 3 workers | [multilang-results.json](multilang-results.json) records GoAWK `v1.30.1` on macOS ARM64 with offline verification. GoAWK has no external module dependencies; dependency-heavy Go is not qualified. |
| Linux distribution of relship itself | The [self-distribution rehearsal](linux-self-release.md) uses the two optimized CLI programs, the glibc 2.17 baseline and a package-revision upgrade. This repository task is separate from the consumer protocols and does not publish packages. |
| Schema 3 native package formats | [linux-package-results.json](linux-package-results.json) retains the historical Linux ARM64 results for the five native package managers. |
| Schema 4 Go fixture packages | [linux-package-current-results.json](linux-package-current-results.json) records `10b00b3`. Both Linux architectures generated deb, RPM, APK, pacman and ipk for fixture versions 1.2.3 and 1.2.4. Alpine ARM64 exercised apk/dpkg/pacman/opkg lifecycles and AlmaLinux x86_64 exercised the dnf/rpm lifecycle. Five other host/format combinations were not run. |
| Schema 4 catalog and controlled runtime | [catalog-results.json](catalog-results.json) records historical controlled ARM32/x86-32 execution, packaging, resume, and collection checks. These records do not qualify current native profiles or a hosted run. |
| Schema 5 CMake C and protocol 6 | The [candidate tests](candidate-results.json) repeated the [earlier macOS ARM64 fixtures](multilang-results.json). The `bird` tar.gz and ZIP passed runtime checks, resume and offline verification. A second fixture rejected undeclared headers and static libraries before building. The tests cover generated fixtures on one host. |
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
- a published `relship` binary, crate or other distribution.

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
