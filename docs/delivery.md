# Multiple delivery formats (schema 3 / protocol 4)

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

This guide retains the schema-3 / protocol-4 contract. For canonical target IDs,
ARMv6/v7 and x86-32 compiler profiles, and explicit native or controlled-emulator
runtime evidence, use [schema 4 / protocol 5](catalog.md). Its builds retain the
payload/package separation described here.

Schema 3 separates a product build from its delivery packages. One product and
target pair produces one checked payload. Each selected format then packages
that payload and receives its own checkpoint. A packaging failure can be retried
without compiling the completed payload again.

The consumer contract remains `release.toml`. Run `relship-lab settings` to review an
explicit upgrade from schema 1 or 2, then choose package formats in the same
terminal. Schema 2 upgrades preserve its Rust/Go build fields. Schema 1 contracts
with global prepare hooks or generated directories need a manual hook migration;
the menu refuses to guess how shared side effects should become per-product work.
No command silently upgrades existing configuration or saved records.

## Formats and targets

| Target operating system | Selectable formats |
| --- | --- |
| Linux | `tar.gz`, `zip`, `deb`, `rpm`, `apk` (APK v2), `pacman`, `ipk` |
| macOS | `tar.gz`, `zip` |
| Windows | `tar.gz`, `zip` |

The schema-3 target model supports `x86_64` and `aarch64`. In settings, `x64` and
`amd64` mean `x86_64`; `arm64` means `aarch64`. Bare ARM and ARM32 variants remain
unavailable in schema 3. [Schema 4](catalog.md#compiler-profiles) supplies explicit
ISA, float ABI and Go `GOARM` contracts for those targets.
Rust targets still distinguish GNU/musl on Linux and MSVC on Windows. Pure Go
targets use the existing `CGO_ENABLED=0` builder. Choosing a format or target does
not install a cross compiler, SDK or package manager.

Archives use the built-in writer. Linux native packages require nFPM **2.49.0**.
Install and verify that tool on the worker yourself; pass `--nfpm /path/to/nfpm`
to `worker`, `rehearse`, `rebuild` or `resume`, or put it on PATH. The terminal
also accepts an explicit path. The engine records the resolved executable hash
and version before the first native packaging attempt and refuses a changed
backend on recovery. Native packaging uses typed engine-owned configuration;
there is no arbitrary nFPM YAML passthrough.

This profile supports ordinary CLI executables and regular resource files with
root ownership and `0755`/`0644` modes. Installation scripts, service management,
links, special files, package signing, macOS pkg/dmg, Windows installers and other
operating systems remain outside this increment. The pacman file extension is
`.pkg.tar.zst`; `apk` means the Alpine APK v2 format rather than an Android APK.

## Configure a product

For a Linux ARM64 Go CLI:

```toml
schema = 3
targets = [{ os = "linux", arch = "aarch64" }]

[packaging.formats]
linux = ["tar.gz", "zip", "deb", "rpm", "apk", "pacman", "ipk"]

[[products]]
id = "bird"
directory = "."
binaries = ["bird"]
assets = [{ source = "LICENSE", path = "LICENSE" }]

[products.build]
kind = "go"
version = "1.2.3"
packages = ["./cmd/bird"]

[products.packaging.native]
description = "Bird command-line client"
license = "MIT"
maintainer = "Bird maintainers <maintainers@example.org>"
homepage = "https://example.org/bird"
install = [{ source = "LICENSE", destination = "/usr/share/licenses/bird/LICENSE" }]

[products.packaging.native.dependencies]
deb = []
rpm = []
apk = []
pacman = []
ipk = []
```

Use your project's actual metadata. Dependencies use each package manager's
syntax; the engine does not infer runtime libraries from the executable. A Rust
product uses the same `[products.build]` fields as [schema 2](multilang.md).
Asset source and hook script paths are relative to the Git root, including for
products in subdirectories. Build manifest paths are relative to the product
directory.

Global format lists are defaults per operating system. A product can set
`[products.packaging.formats]` with, for example, `linux = ["tar.gz", "deb"]`.
That replaces the complete Linux list for that product. Removing the product's
OS entry restores inheritance. Lists must be nonempty, unique and valid for the
OS. Without an explicit list, Linux/macOS default to `tar.gz`, and Windows to
`zip`.

Native metadata is required for every product whose effective list includes a
native format. `name` optionally overrides the native package name; otherwise
the product ID is used. Package names use lowercase Debian-compatible syntax.
Archives retain their relative payload paths. Native executables default to
`/usr/bin/NAME` and resources to `/usr/share/PACKAGE/PAYLOAD_PATH`. Installation
overrides name an exact declared payload file and an absolute POSIX file path.
Missing sources and colliding file/directory destinations fail during planning.

In the terminal, choose **Choose package formats**, a global or product scope,
then the OS. The review displays effective changes and the complete before/after
TOML. Selecting native formats asks for missing metadata. Existing dependency and
installation mappings are preserved; edit those detailed fields in TOML.
Saving settings never creates a Git commit.
Choose the target set before enabling native formats. A future OS list can be
saved without current products for that OS, but adding its targets later still
requires native metadata. Remove the native selection while adding targets,
then select it again to collect metadata, or declare that metadata in TOML.

## Review and execute

Initialize a new project with `relship-lab init --schema 3 --builder rust`, or use
`--builder go --app-version 1.2.3`. Terminal initialization also creates schema 3.
Explicit older initialization commands keep their existing behavior. Review and
commit configuration and inputs before planning; use ignored `target/` paths or
an output directory outside the source checkout.

```sh
relship-lab plan --output target/release-kit/plan-v4.json
relship-lab assign \
  --plan target/release-kit/plan-v4.json \
  --output target/release-kit/assignment.json
relship-lab worker \
  --plan target/release-kit/plan-v4.json \
  --assignment target/release-kit/assignment.json \
  --output target/release-kit/attempt
relship-lab status --output target/release-kit/attempt --json
relship-lab verify --output target/release-kit/attempt
```

Schema 3 defaults to protocol 4; `--protocol 4` is also explicit. It rejects
protocol 2/3 execution. The plan contains separate `builds` and `packages` arrays.
Use a build's hash ID or `PRODUCT@TARGET_KEY` with repeated `--unit` arguments.
Omitting units assigns all builds. Each assigned build creates every package
planned for that build. A worker needs only its selected language toolchains,
plus nFPM if it owns native formats. The coordinator needs the tools needed to
resolve all products. `doctor` checks the entire project configuration, including
native formats assigned to other workers; it is not an assignment-scoped check.

Builds run in isolated checkouts of the exact source commit. Hooks, version
checks and behavior checks run before the payload is sealed. Packaging readers
then check each artifact's actual file set, bytes, modes and supported metadata
against that payload and its package plan. These checks do not run an installer
or establish compatibility with every distribution.

The delivery executors share direct payload staging: collect the exact declared
files, freeze their hashes and modes, and run hooks against those staged bytes.
They reject hook changes before sealing a payload. Final archives and native
packages keep their own writers and independent readers; staging does not create
an intermediate compressed archive. The combined staged payload remains bounded
to 512 MiB; individual package readers can impose additional format limits.

Saved attempts share invocation journal validation across the worker and delivery
contracts: IDs are unique, task logs stay within their expected references, times
are consistent, and terminal states cannot retain unfinished tasks. Versioned
JSON input readers reject duplicate object keys and symbolic links. A malformed
historical record may therefore fail even if a less strict reader accepted it.
Valid wire formats, record identity domains and signature domains are unchanged.

Within a single verification operation, packages reuse their already checked
payload. Copy and persistence boundaries still verify the new snapshot; no
verification result is cached between commands. Historical readers and each
contract's plan construction, runtime and authorization rules remain separate.

An attempt retains:

```text
attempt/
  plan.json
  assignment.json
  receipt.json
  payloads/BUILD/       # Sealed files and payload.json
  packages/PACKAGE/    # Artifact and package.json
  invocations/         # Isolated source, work and logs
  result/              # Exported bundle after success
```

`status` reads the last saved snapshot without compilers, Git or network. An
unfinished snapshot is not a liveness report. Offline `verify` requires matching
committed source and Git, but does not rerun hooks, compilers or package tools.

## Recover a failed package

```sh
relship-lab resume --output target/release-kit/attempt
```

Recovery verifies completed payload and package bytes, modes, record identities
and tool observations before reuse. It retains successful package checkpoints
and creates missing packages from the sealed payload. Changed source, engine,
compiler or backend identity fails rather than silently combining results.
If a payload never completed, its hooks may have already run. The existing
separate retry-safe permission applies to that build; `--allow-retry UNIT` is
an explicit recovery decision. A completed payload does not need that permission
merely because a package failed.

`--skip-runtime` creates build-only evidence. It remains ineligible for a complete
trusted collection, including after recovery. Changing that saved choice needs a
fresh checked build.

## Candidates, trust, CI and drafts

Successful workers export `ATTEMPT/result`; `export --attempt ... --output ...`
can create another fresh bundle. `import --plan ... --bundle ... --output ...`
validates an external result as data and does not run its code or grant trust.
`rebuild --plan ... --candidate ... --key ... --output ...` performs a fresh build
of the approved source and compares every supplied package digest. Without
explicit units, it selects the candidate's builds. Payload and package records
use distinct Ed25519 signature domains. An external worker cannot promote its
own unsigned bytes by changing a status field.

`merge --plan ... --result ... --policy ... --output ...` requires the exact
complete build/package set, valid signatures and the current public trust policy.
Extra, missing, duplicate, revoked or build-only results fail. A collection's
`verified/` directory contains every selected artifact and `SHA256SUMS`.
`publication_ready` remains false; the collection is preparation evidence.

The [CI adapter](ci.md) supports `execution-protocol = 4` and fixed nFPM hashes
on native-package workers. The [GitHub adapter](github.md) accepts complete
protocol 3 or 4 collections, verifies them before remote operations, and uploads
all packages plus `SHA256SUMS` to a recoverable draft. Final publication remains
manual. No hosted run or remote write follows automatically from generating a
plan or workflow. Schema-4 consumers use [protocol-5 CI profiles](ci.md#protocol-5-workers)
and the [protocol-5 GitHub verifier](github.md#protocol-5-collections).

## Native versions and reproducibility

Native formats require a three-component SemVer, optionally prefixed by `v`.
The original application version remains in the plan and binary version checks.
Release is currently fixed at `1`. The planned `native_version` records the
backend's exact normalization; for `v1.2.3-rc.1+meta`:

| Format | Native version |
| --- | --- |
| deb / ipk | `1.2.3~rc.1+meta-1` |
| rpm | Version `1.2.3~rc.1+meta`, Release `1` |
| APK v2 | `1.2.3_rc.1-r1-pmeta` |
| pacman | `1.2.3_rc.1+meta-1` |

Package managers use their own version ordering. In particular, pacman's `_rc`
mapping does not promise SemVer prerelease ordering. Review the exact planned
native version before releasing an upgrade. The adapter does not accept arbitrary
native version overrides. See the pinned [nFPM release](https://github.com/goreleaser/nfpm/releases/tag/v2.49.0)
and [ALPM version rules](https://man.archlinux.org/man/alpm-pkgver.7.en).

Artifact filenames escape non-alphanumeric version bytes outside `.` and `-`
as `_hh`, including `+` as `_2b` and `_` as `_5f`, to preserve version distinctions
with GitHub-safe names. Debian uses `amd64`/`arm64`, ipk uses
`x86_64`/`arm64`, and the other native formats use
`x86_64`/`aarch64`.

The source commit timestamp controls `SOURCE_DATE_EPOCH` and declared file mtimes;
RPM buildhost is fixed. A trusted rebuild compares exact artifact bytes. Stable
timestamps do not prove every compiler, source hook or dependency is reproducible;
differences remain visible in package comparison records. Archive and native
readers enforce bounded metadata, file sizes, member counts and decompression.
They read content independently rather than extracting untrusted packages with
an external package manager.

Schema 1/2 and protocol 3 retain their original serialization, verification and
hash domains. Compatible verification does not authorize a new engine to execute
an older engine-bound plan. Earlier acceptance records describe their recorded
source identities; they are not rewritten as evidence for this increment.

## Acceptance coverage

The [acceptance record](delivery-results.json) binds tests and retained artifacts
to the exact implementation source identity. macOS ARM64 checks cover the
installed terminal, real Rust archive builds and the pinned native writer/readers.
A Linux ARM64 container runs the actual engine and pure Go CLI through both the
direct CLI and `ci run-job` paths. One build creates seven packages, candidate
import performs no build, and a fresh signed rebuild compares all seven bytes.
Offline collection verification also runs without Go or nFPM available.
The final APK v2 fixture additionally installs, runs and uninstalls with
Alpine ARM64 apk-tools in a private temporary root. This uses explicit local
unsigned-package acceptance; it does not qualify package-manager signature trust.

The [Linux lifecycle follow-up](linux-package-results.json) checks installation
of `1.2.3`, a real upgrade to `1.2.4`, both version executions, installed bytes
and modes, and removal of all active package records for five package managers:

| Format | Observed ARM64 environment |
| --- | --- |
| deb | Debian 12, dpkg 1.21.23 |
| rpm | Fedora 45, RPM 6.1.0 |
| APK v2 | Alpine 3.24.4, apk-tools 3.0.9-r0 |
| pacman | Alpine 3.24.4 with pacman 7.1.0 / libalpm 16.0.0 |
| ipk | Alpine edge with opkg 0.7.0 and an explicit private `arm64` package architecture |

Each transaction uses a private installation root, read-only package mounts and
no network. These are local unsigned fixtures. RPM install/upgrade uses
`--nosignature`; the APK and pacman tests also select explicit local unsigned
acceptance. Every test compares installed-byte hashes with its package record;
manager dependency and architecture checks are not disabled. The opkg
test additionally rejects the same package when configured for an incompatible
architecture. The pacman result covers the Alpine-provided manager, and the opkg
result covers that explicit generic architecture configuration; a stock Arch
Linux ARM or OpenWrt SDK environment still needs its own acceptance.

Package-manager policy can change the installed file set. The slim Debian image
excludes documentation by default, so its private test explicitly includes the
declared document path. The records retain that first failure and the successful
command. RPM requires `SYS_CHROOT` for its private root; the other recorded
manager transactions run with all capabilities dropped.

The [platform follow-up](platform-results.json) adds x86_64 execution under
emulation. Linux amd64 on an ARM64 Docker VM passes the Go seven-format trusted
rebuild/merge path and a Rust worker with both archive formats. macOS Rosetta
passes a mixed Rust/Go plan with two builds, four archives, candidate import,
fresh signed rebuild and offline collection verification. Compiler probes use
the actual x64 toolchains, and every extracted archive binary runs. The records
retain the VM and Rosetta observations; physical Intel/AMD hosts remain separate
qualification targets.

The same follow-up also runs one common source commit and plan across all four
contexts. Each worker builds Rust and Go, exports a candidate, imports it as data
and performs a fresh signed rebuild. The coordinator accepts all eight builds and
26 packages: two Rust archives per Linux target, seven Go formats per Linux
target, and two archives per product and macOS target. All 26 candidate digests
match the signed rebuilds. Omitting one worker fails the complete-coverage check
before exposing a collection. Every worker also runs its payload and extracted
archive binaries. Offline verification passes with build tools absent from PATH;
SDKs remain installed in the host or base images. This local fixture shares a
test-key mount between its unsigned and trusted Linux runs, so it does not test
external-worker secret isolation.

Windows Go cross-build checks produce four archives for `x86_64` and `aarch64`.
The PE machine types and per-target executable hashes match their package and
payload records. These attempts skip runtime checks and retain `build-only`
status. A fresh signed rebuild matches all four candidate digests, but policy
merge still rejects it. A successful offline `verify` checks saved evidence
consistency and does not turn a skipped runtime check into acceptance.

Windows runtime behavior, Windows-native engines, other operating systems,
ARM32 and the complete distribution installation matrix still need their own
acceptance. Windows Rust target libraries and a linker are installed, but this
does not qualify the MSVC SDK or a linked Rust PE artifact. The records also
distinguish local FakeApi draft tests from real GitHub operations; this increment
makes no new remote writes or hosted Actions runs.

## Measured multi-format strategy

The [performance record](performance-results.json) compares one build producing
seven formats with seven serial single-format attempts on the same current
engine. The small pure Go CLI has no third-party dependencies. Both strategies
use fixed business-code bytes, version, source epoch and tools, with 2 CPU quota,
2 GiB memory and 512 PID limits. Each worker begins with an empty private Go
build/module cache. Host file and tool page caches are not flushed.

| Group and execution order | One build, seven formats | Seven serial builds | B/A worker wall ratio |
| --- | ---: | ---: | ---: |
| 1: A then B | 41.548 s | 68.204 s | 1.642 |
| 2: B then A | 19.729 s | 65.045 s | 3.297 |
| 3: A then B | 18.058 s | 56.838 s | 3.147 |

The table sums complete worker-command wall time. Planning, assignment, extra
format inspection and container startup are outside that metric. All 24 actual
builds ran their required version checks; all 42 original packages passed their
own plan/record verification and an additional run of the same format inspector.
Different format configurations produce different Git commits, which Go embeds
in its default VCS stamps; A/B package digests are therefore not equal.

The higher first A sample is retained. Neighbor CPU snapshots show changing
load, but do not isolate its cause. These observations cover this workload and
cold Go-cache serial strategy, without an old-engine baseline or a general
throughput claim. Resource snapshots cover the full container sample, including
extra checks; cumulative memory peaks are not worker-only peaks. The current
engine filters ambient `GOCACHE` and `GOPATH`, and the Go recipe does not set
them. External environment assignments alone do not establish cache isolation.
This experiment checks the
effective paths inside the worker and uses private container storage.
