# Target catalog and runtime evidence

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

Schema 4 selects targets by canonical catalog ID. Each ID describes a builder,
compiler target, CPU/FPU baseline, libc and C ABI. Protocol 5 binds that descriptor
and each format's package profile into the plan, payload records and package
records. It retains the one-build, multiple-package model from
[schema 3 / protocol 4](delivery.md).

The catalog describes implemented compiler and package profiles. A supported row
does not establish that a binary or package has passed runtime or installation
acceptance on a particular machine or distribution. The [controlled runtime acceptance record](catalog-results.json) covers ten ARM32
and x86-32 builds and 66 packages, including package-only recovery, fresh signed
rebuilds and offline verification. It records emulated execution and its limits;
minimum hardware, minimum kernels and per-distribution installation remain
unqualified. Its source identity identifies the historical producer.

## Inspect the catalog

These commands work without a consumer configuration:

```sh
relship-lab targets
relship-lab targets --builder rust --json
relship-lab targets --builder go --json
```

Each JSON row has a `target` descriptor and seven `formats` entries. Every format
reports either `"supported": true` with its exact package profile, or
`"supported": false` with a reason. Profiles record the nFPM input architecture,
actual package architecture, independent inspection profile and compatibility
limits. Inspect this output when choosing a target or reviewing a plan.

Use exact IDs in `release.toml`, product target filters and CI worker mappings.
Bare `arm`, `arm32`, `armhf`, `x64` or compiler triples do not select a schema-4
catalog entry. The older settings aliases belong to the older schemas.

## Compiler profiles

The Linux ARM32 and x86-32 entries are:

| Canonical ID | Builder / compiler target | Compile CPU | Compile FPU / C ABI |
| --- | --- | --- | --- |
| `linux-armv6-gnueabi` | Rust `arm-unknown-linux-gnueabi` | `armv6` | none / soft EABI |
| `linux-armv6-gnueabihf` | Rust `arm-unknown-linux-gnueabihf` | `armv6` | VFPv2 / hard EABI |
| `linux-armv7-gnueabi` | Rust `armv7-unknown-linux-gnueabi` | `armv7-a` | none / soft EABI |
| `linux-armv7-gnueabihf` | Rust `armv7-unknown-linux-gnueabihf` | `armv7-a` | VFPv3-D16 / hard EABI |
| `linux-i686-gnu` | Rust `i686-unknown-linux-gnu` | `pentium4` | SSE2 / SysV |
| `linux-armv6-softfloat` | Go `linux/arm`, `GOARM=6,softfloat` | `armv6` | none / no C ABI |
| `linux-armv6-hardfloat` | Go `linux/arm`, `GOARM=6,hardfloat` | `armv6` | VFPv2 / no C ABI |
| `linux-armv7-softfloat` | Go `linux/arm`, `GOARM=7,softfloat` | `armv7-a` | none / no C ABI |
| `linux-armv7-hardfloat` | Go `linux/arm`, `GOARM=7,hardfloat` | `armv7-a` | VFPv3 / no C ABI |
| `linux-386-sse2` | Go `linux/386`, `GO386=sse2` | `pentium4` | SSE2 / no C ABI |

Rust GNU entries use glibc. Pure Go uses `CGO_ENABLED=0` and has no glibc or C ABI
requirement. The engine fixes Go's target environment and disables automatic
toolchain selection. Rust plans clear inherited `RUSTFLAGS` and
`CARGO_ENCODED_RUSTFLAGS`; target compiler/linker inputs must still be supplied
by the worker. Selecting a profile never installs a compiler, Rust standard
library, C SDK, sysroot or package backend.

The existing 64-bit entries remain available:

| Canonical ID | Builder / compiler target |
| --- | --- |
| `linux-aarch64` | Go `linux/arm64` |
| `linux-x86_64` | Go `linux/amd64`, `GOAMD64=v1` |
| `linux-aarch64-gnu` | Rust `aarch64-unknown-linux-gnu` |
| `linux-x86_64-gnu` | Rust `x86_64-unknown-linux-gnu` |
| `linux-aarch64-musl` | Rust `aarch64-unknown-linux-musl` |
| `linux-x86_64-musl` | Rust `x86_64-unknown-linux-musl` |
| `macos-aarch64` | Rust `aarch64-apple-darwin` or Go `darwin/arm64` |
| `macos-x86_64` | Rust `x86_64-apple-darwin` or Go `darwin/amd64`, `GOAMD64=v1` |
| `windows-aarch64` | Go `windows/arm64` |
| `windows-x86_64` | Go `windows/amd64`, `GOAMD64=v1` |
| `windows-aarch64-msvc` | Rust `aarch64-pc-windows-msvc` |
| `windows-x86_64-msvc` | Rust `x86_64-pc-windows-msvc` |

ARM64 descriptors use ARMv8-A and FP-ARMv8; x86_64 uses x86-64-v1 and SSE2.
The macOS IDs specialize their libc, ABI and compiler recipe for each product's
builder. A mixed repository gives each product a compatible target filter;
selecting a Rust-only ID globally does not make it a Go target.

`minimum-kernel` and `minimum-libc` in descriptors record the compiler target's
declared requirements. They are not results from testing the oldest working
kernel or libc. The ARMv7 Rust hard-float descriptor records the compiler
target's VFPv3-D16 baseline. The Rust 1.96 probe linked instructions using
register `d16`, beyond the D16-only register bank (`d0` through `d15`). Its
successful Cortex-A7 run does not establish acceptance on D16-only hardware.

## Package support by target

`yes` means an implemented archive profile. Native cells show the package's
architecture field. `Linux only` is the rejection reason for native formats on
macOS and Windows; `no soft ARM` means the format has no cataloged soft-float
ARM architecture for that Rust C ABI.

| Canonical ID | tar.gz | zip | deb | rpm | APK v2 | pacman | ipk |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `linux-armv6-gnueabi` | yes | yes | `armel` | `armv6l` | no soft ARM | no soft ARM | `armel` |
| `linux-armv6-gnueabihf` | yes | yes | `armhf` | `armv6hl` | `armhf` | `armv6h` | `armhf` |
| `linux-armv7-gnueabi` | yes | yes | `armel` | `armv7l` | no soft ARM | no soft ARM | `armel` |
| `linux-armv7-gnueabihf` | yes | yes | `armhf` | `armv7hl` | `armv7` | `armv7h` | `armhf` |
| `linux-i686-gnu` | yes | yes | `i386` | `i686` | `x86` | `i686` | `i386` |
| `linux-armv6-softfloat` | yes | yes | `armhf` | `armv6hl` | `armhf` | `armv6h` | `armhf` |
| `linux-armv6-hardfloat` | yes | yes | `armhf` | `armv6hl` | `armhf` | `armv6h` | `armhf` |
| `linux-armv7-softfloat` | yes | yes | `armhf` | `armv7hl` | `armv7` | `armv7h` | `armhf` |
| `linux-armv7-hardfloat` | yes | yes | `armhf` | `armv7hl` | `armv7` | `armv7h` | `armhf` |
| `linux-386-sse2` | yes | yes | `i386` | `i686` | `x86` | `i686` | `i386` |
| `linux-aarch64` | yes | yes | `arm64` | `aarch64` | `aarch64` | `aarch64` | `arm64` |
| `linux-x86_64` | yes | yes | `amd64` | `x86_64` | `x86_64` | `x86_64` | `x86_64` |
| `linux-aarch64-gnu` | yes | yes | `arm64` | `aarch64` | `aarch64` | `aarch64` | `arm64` |
| `linux-x86_64-gnu` | yes | yes | `amd64` | `x86_64` | `x86_64` | `x86_64` | `x86_64` |
| `linux-aarch64-musl` | yes | yes | `arm64` | `aarch64` | `aarch64` | `aarch64` | `arm64` |
| `linux-x86_64-musl` | yes | yes | `amd64` | `x86_64` | `x86_64` | `x86_64` | `x86_64` |
| `macos-aarch64` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |
| `macos-x86_64` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |
| `windows-aarch64` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |
| `windows-x86_64` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |
| `windows-aarch64-msvc` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |
| `windows-x86_64-msvc` | yes | yes | Linux only | Linux only | Linux only | Linux only | Linux only |

Native formats still need nFPM 2.49.0 and the explicit metadata described in the
[delivery guide](delivery.md#configure-a-product). The independent readers check
package content and metadata against the planned profile. Package-manager
installation and distribution compatibility require separate acceptance.

Debian `armhf` deployment requires ARMv7, Thumb-2 and VFPv3-D16. ARMv6 compiler
output with an `armhf` package label does not establish ARMv6 Debian eligibility.
Pure Go soft-float output can use all seven formats because it has no C ABI;
the selected package architecture can still impose an FPU or newer hardware
baseline. Use an archive when those distribution constraints do not fit the
deployment. The ipk profile is generic nFPM/opkg metadata; it does not qualify
an OpenWrt firmware, device or architecture feed.

## Configure schema 4

New explicit initialization is available for either builder:

```sh
relship-lab init --schema 4 --builder rust
# For a Go project instead:
relship-lab init --schema 4 --builder go --app-version 1.2.3
```

Terminal initialization continues to create schema 3. Upgrade it explicitly
through settings or the migration command below before selecting catalog IDs.
For a Rust ARMv7 hard-float CLI, a schema-4 contract can use:

```toml
schema = 4
targets = [{ id = "linux-armv7-gnueabihf" }]

[packaging.formats]
linux = ["tar.gz", "zip", "deb", "rpm", "apk", "pacman", "ipk"]

[[products]]
id = "bird"
directory = "."
binaries = ["bird"]
assets = [{ source = "LICENSE", path = "LICENSE" }]

[products.build]
kind = "rust"
package = "bird"
manifest = "Cargo.toml"

[products.packaging.native]
description = "Bird command-line client"
license = "MIT"
maintainer = "Bird maintainers <maintainers@example.org>"
```

An omitted runtime constraint means `mode = "native"`. Product target filters
contain the same catalog IDs. Formats, native metadata, assets and per-product
hooks retain their schema-3 meanings. Commit the reviewed contract and source
inputs before planning; output belongs below an ignored directory or outside
the checkout.

## Select native or controlled runtime execution

Native mode checks the observed process/kernel architecture and CPU features
against the selected descriptor and rejects detected translation or architecture
mismatches. OS observations do not attest physical hardware or the surrounding
hypervisor; retain that environment's provenance separately. Controlled emulation
invokes the pinned emulator directly and records its exact argv, hash, version, CPU/FPU,
binary identity, host observations and check outcomes.

The controlled profiles are fixed:

| Target family | Emulator | Runtime CPU argument |
| --- | --- | --- |
| ARMv6 soft-float | `qemu-arm` | `arm1176,vfp=off` |
| ARMv6 hard-float | `qemu-arm` | `arm1176` |
| ARMv7 soft-float | `qemu-arm` | `cortex-a7,vfp=off` |
| ARMv7 hard-float | `qemu-arm` | `cortex-a7` |
| i686 / Go 386 SSE2 | `qemu-i386` | `qemu32` |

These are runtime CPU models, separate from the compiler CPU/FPU fields above.
Controlled emulation is currently limited to these Linux families. Shell or
script behavior checks require native execution; emulated checks must invoke
the planned binary directly, such as `command = ["{binary}", "--help"]`.

Inspect an already installed QEMU executable and, for GNU Rust, a materialized
rootfs before editing the contract:

```sh
relship-lab runtime inspect \
  --emulator /opt/relship/qemu-arm \
  --rootfs /opt/relship/rootfs/armv7-gnueabihf \
  --json
```

Record the inspected hashes in the target selection. Replace the example's
single `targets` line with this block, substituting the two actual SHA-256 values:

```toml
[[targets]]
id = "linux-armv7-gnueabihf"

[targets.runtime]
mode = "emulated"
emulator = "qemu-arm"
cpu = "cortex-a7"
emulator-sha256 = "REPLACE_WITH_EMULATOR_SHA256"
rootfs-sha256 = "REPLACE_WITH_ROOTFS_SHA256"
```

GNU execution needs the matching ELF loader and library dependency closure.
Include an empty regular `etc/ld.so.preload` file in the materialized rootfs.
The engine checks `PT_INTERP` and recursive `DT_NEEDED` entries, rejects
path-based dependencies and `RPATH`/`RUNPATH`, and sets an explicit
`LD_LIBRARY_PATH` for the pinned library directories. Hook-provided `LD_*` and
`QEMU_*` overrides are rejected. These checks cover the ELF dependency closure;
QEMU user-mode does not sandbox application file access or later `dlopen` calls.
Materialize symlink targets as regular files at the required paths; rootfs
inspection rejects symlinks, special files and case collisions, and hashes
paths, file bytes, modes and directories. Preserve the rootfs source, version
and preparation procedure alongside acceptance evidence. A hash identifies
the supplied material, while its provenance explains where that material came
from. Pure Go emulation omits both `--rootfs` and `rootfs-sha256`.

Create the plan and assignment, then provide local tool paths at execution:

```sh
relship-lab plan --output target/release-kit/plan-v5.json
relship-lab assign \
  --plan target/release-kit/plan-v5.json \
  --unit bird@linux-armv7-gnueabihf \
  --output target/release-kit/assignment-v5.json
relship-lab worker \
  --plan target/release-kit/plan-v5.json \
  --assignment target/release-kit/assignment-v5.json \
  --emulator qemu-arm=/opt/relship/qemu-arm \
  --rootfs linux-armv7-gnueabihf=/opt/relship/rootfs/armv7-gnueabihf \
  --nfpm /opt/relship/nfpm \
  --output target/release-kit/attempt-v5
relship-lab status --output target/release-kit/attempt-v5 --json
relship-lab verify --output target/release-kit/attempt-v5
```

Schema 4 defaults to protocol 5 and rejects earlier execution protocols.
`--protocol 5` is optional. `plan` and `assign` carry constraints without local
emulator paths. `worker`, `rehearse`, `rebuild` and `resume` accept repeated
`--emulator NAME=PATH` and `--rootfs TARGET_ID=PATH` mappings. Recovery needs the
same pinned material and revalidates completed payload and package checkpoints.
`--skip-runtime` remains build-only evidence and cannot enter a complete trusted
collection. Neither a package content check nor an offline verifier reruns a
target runtime check.

## Trust and compatible verification

Protocol 5 uses a schema-5 public trust policy. Its runtime allowlist must
explicitly authorize every selected constraint, including the exact emulated
CPU and hashes. This example authorizes the emulated Rust target above:

```toml
schema = 5

[[trusted-keys]]
public-key = "REPLACE_WITH_ED25519_PUBLIC_KEY"
products = ["bird"]
targets = ["linux-armv7-gnueabihf"]
# Optional further scopes use source-commit and engine-source-id.

[[allowed-runtime-constraints]]
mode = "emulated"
emulator = "qemu-arm"
cpu = "cortex-a7"
emulator-sha256 = "REPLACE_WITH_EMULATOR_SHA256"
rootfs-sha256 = "REPLACE_WITH_ROOTFS_SHA256"
```

To authorize native execution, add `[[allowed-runtime-constraints]]` with only
`mode = "native"`. TOML policy fields use kebab-case, including the trusted key's
`public-key`, `source-commit` and `engine-source-id`. Private signing keys stay
outside the source checkout. Candidate import validates data without executing
it; a fresh project-authorized rebuild signs completed payload/package records.
Merge requires the complete planned set, valid signatures and the current
policy, including its runtime allowlist. The resulting collection still records
`publication_ready = false`.

The offline reader reconstructs a saved protocol-5 plan using its recorded
engine source identity and checks its canonical descriptors, recipes and package
profiles. It can verify compatible historical records as data. Execution and
recovery require both the current engine source identity and the exact planned
implementation/version. Successfully reading an older result does not permit
the current engine to resume its plan. Use the matching producer for execution
or create a new plan with the current engine.

The [CI guide](ci.md#protocol-5-workers) describes trusted worker tool mappings.
The [GitHub adapter](github.md#protocol-5-collections) uses an explicit protocol-5
collection verifier before the existing draft and recovery operations.

## Upgrade an existing consumer

Review a schema 1, 2 or 3 conversion without writing files, then save it explicitly:

```sh
relship-lab migrate --schema 4
relship-lab migrate --schema 4 --apply
```

Settings offers the same reviewed upgrade. Migration preserves product scopes,
builder options, hooks and packaging fields, and selects native runtime for
every existing target. Schema-1 shared prepare hooks or generated directories
still need manual migration when they cannot be represented per product.
Controlled emulation requires a separate runtime selection after migration.

Saving writes the exact original bytes beside the contract as
`release.toml.schema-N.backup`, where `N` is the old schema. An existing backup
causes migration to fail. The backup can appear as an untracked file and block
the clean-source requirement for planning. Review it, then either commit it
with the contract or move it into an ignored preservation directory before
creating a plan. Saving settings or migrating never commits files. Existing
plans, attempts and acceptance records retain their original schemas and
identities.
