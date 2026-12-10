# Controlled environments and Linux compatibility

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

Schema 5 / execution protocol 6 adds a CMake C adapter, pinned Linux x86_64 and
ARM64 build profiles, native macOS and Windows SDK expectations, Windows static
CRT and app-local dynamic CRT delivery, final-package validation, and independent
CI sealing. The implementation is available for
review. Real generated six-platform CI execution and platform qualification
remain pending. Selecting a profile, generating a workflow, or passing a static
record check does not establish that its product runs on that platform.

This is the reader contract for the controlled-environment path. The
[baseline experiments](linux-baseline-experiments.md) retain the earlier
feasibility work; their x86_64 observations do not qualify ARM64. Existing
[catalog](catalog.md), [delivery](delivery.md), [worker](workers.md), and
[CI](ci.md) contracts retain their own reader and execution paths.

## Scope and version boundaries

The new path accepts Rust, single-module pure Go, and CMake C products on native
x86_64 or ARM64 workers for Linux, macOS, and Windows. Linux C/Rust use GNU
targets and the `broad` policy fixes the build baseline at glibc 2.17. Pure Go
keeps `CGO_ENABLED=0`. Windows supports static CRT selection and delivery of a
pinned Microsoft CRT DLL closure. Other shared-library bundling, Make-only
projects, Autotools, C++, CGO, arbitrary install scripts, and emulated workers
require separate contracts. They are not selected through this path.

| Item | Version or behavior |
| --- | --- |
| Consumer `release.toml` | `schema = 5` |
| Optional `release-env.lock` | `schema = 1` |
| Saved plan and attempt receipt | Execution protocol / `schema = 6` |
| `release-ci.toml` | `schema = 1`, `execution-protocol = 6` |
| Engine installation contract | `contract = 1` |
| Independent sealed collection | Separate versioned record and signature domain |

Older configurations and saved records keep their original dispatch. To review
an upgrade from catalog schema 4, run:

```sh
relship-lab migrate --schema 5
relship-lab migrate --schema 5 --apply
```

The first command only displays the conversion. Applying it preserves the exact
original in `release.toml.schema-4.backup` and refuses to overwrite that backup.
It preserves product declarations and packaging fields, adds the broad Linux
policy, and retains the old effective timeout when it was omitted. Controlled
emulator/rootfs constraints cannot be converted to native qualification. Older
schemas must first use their explicit schema-4 migration. Review and commit or
preserve the backup outside tracked inputs before making a clean source-bound
plan. An old plan or receipt never gains protocol-6 evidence through migration.

## Configuration ownership

| Owner | Responsibility |
| --- | --- |
| Cargo.toml, go.mod, CMakeLists.txt, tracked presets | Application build and dependency declarations |
| `release.toml` | Products, target scope, formats, checks, controlled dependency inputs, assets, Linux policy, Windows CRT selection, source submodule policy and optional environment lock reference |
| `release-env.lock` | Named profiles, exact planning and build compilers, native SDK and CRT input pins, and per-target default and local selections |
| `release-ci.toml` | Engine download pins, runner mapping and sealing environment/key reference. For projects without a lock, compiler version requests and native SDK/CRT input pins |
| Saved protocol-6 plan | Exact source, configuration, selected environment context and lock when present, profiles, recipes, package inventory, required validation graph |

Use an [environment lock](environments.md) to share build inputs between local
planning and CI. The engine also contains reviewed Linux image and tool pins for
configurations without a lock. Planning resolves pins into the saved plan. Resume
reconstructs that plan and rejects changed source or configuration. Updating the
engine, environment, SDK, dependency archive, or build options requires a new
plan. Profiles retain registry metadata, platform manifest/config digests, and
architecture as their execution identity; a mutable OCI tag cannot supply it.

The curated Linux defaults are Rust 1.96.0, Go 1.27.4, CMake 3.31.12, and
the image's GCC 10 / Make. Without a lock, explicit CI worker version requests
must match the legacy Rust and Go build pins. A locked profile binds the chosen
versions to exact archive hashes or reviewed native SDK bytes. Changes to
compiler selection keep the glibc 2.17 build baseline and the required runtime
checks.

## Initialize CMake C and edit settings

Initialization reads tracked source files and visible configure presets without
running CMake for discovery. Supply the application version and each delivered
binary's executable target explicitly:

```sh
relship-lab init --builder cmake --schema 5 \
  --directory . --app-version 1.2.3 \
  --cmake-target bird=bird_cli --configure-preset release
relship-lab settings
```

Repeat `--cmake-target BINARY=TARGET` for multiple commands. Omit
`--configure-preset` when the project has no suitable tracked preset. The optional
`--generator` selects an explicit generator. A directory containing only a
CMakeLists.txt also selects CMake through bare `init`, but still needs the
explicit version and mappings. Initialization refuses an existing release.toml.

The resulting build declaration has this shape:

```toml
schema = 5
targets = ["linux-x86_64-gnu", "linux-aarch64-gnu"]

[compatibility.linux]
policy = "broad"

[[products]]
id = "bird"
directory = "."
binaries = ["bird"]
assets = [{ source = "LICENSE", path = "LICENSE" }]
checks = [{ command = ["{binary}", "self-test"] }]

[products.build]
kind = "cmake"
version = "1.2.3"
configuration = "Release"
binary-targets = [{ binary = "bird", target = "bird_cli" }]
configure-preset = "release"
# generator = "Unix Makefiles"

[products.build.cache-variables]
BUILD_SHARED_LIBS = "OFF"

[packaging.formats]
linux = ["tar.gz", "zip"]
```

A discoverable CMake project version must agree with the explicit application
version after configure. The CMake tool version is unrelated to the application
version. Binary mappings must exactly cover `binaries`, select distinct targets,
and cannot select actions such as `install`, `test`, or `package`.

Schema-5 settings can edit compatible global/product target scopes, formats,
CMake version/configuration, source preset, generator, binary mappings, cache
variables, and Windows CRT selection. They preserve hooks, assets, controlled inputs, and other unrelated
fields. The review shows the complete original and proposed TOML; saving uses
the shared checked replacement transaction. SDK inspection is an advanced runner
provisioning step, described below. See the [terminal guide](interactive.md).

### File API and source boundary

The worker configures an owned out-of-tree directory, requests codemodel v2,
cache v2, toolchains v1, and cmakeFiles v1, builds the declared targets, and
selects their reported primary executable artifacts. A selection must be unique,
regular, and inside the owned build tree. Debug symbols and link/import archives
are not selected as executables. The selected target's dependency closure must
contain observed C compilation and no contributing C++ compilation/linkage;
optional assembly can remain in that closure.

Preserved reply bytes and the selection witness bind configuration, target IDs,
compiler observations, artifact hashes, and staging names. Offline verification
checks their semantics without reopening the original build/source paths.
Tracked preset includes and toolchain files stay inside the source boundary.
CMakeUserPresets.json, user CMake inputs outside tracked source, conflicting
profile settings, and ambiguous replies fail. The adapter owns output isolation
and configuration; presets cannot silently override those choices. Project install scripts are not
used to locate outputs, and CTest is not a separate automatic validation stage.

Before and after building the selected targets, the worker checks their resolved
source and include paths, link/archive inputs, compiler implicit search paths,
and dependency cache paths against declared roots. Those roots come from the
saved plan: owned source/work directories, acquired inputs, and pinned SDK/tool
paths. Worker records cannot authorize additional host directories. Native
CMake system/environment search defaults are disabled; explicit project hints
still need to resolve inside the declared roots. An unbound header or static
library fails before application compilation. Response-file indirection and
ambiguous path fragments also fail.

The payload preserves this input selection with the raw File API replies.
Offline verification derives the same roots from the plan and replays the
selection without reopening the original source, build, or SDK paths. This
checks ordinary resolved CMake inputs; it does not sandbox arbitrary project
scripts or prove byte reproducibility.

### Controlled dependency and license inputs

Vendored tracked source remains part of the source identity. An external
dependency uses the product's `inputs` array with every archive field pinned:

```toml
inputs = [{ kind = "archive", name = "dependency", version = "1.2.3", url = "https://downloads.example.org/dependency-1.2.3.tar.gz", sha256 = "REPLACE_WITH_REVIEWED_ARCHIVE_SHA256", filename = "dependency-1.2.3.tar.gz" }]
assets = [{ source = "LICENSE", path = "LICENSE" }, { source = "input:dependency/LICENSE", path = "licenses/dependency.txt" }]
prepare = [{ command = ["sh", "{project}/release/prepare-dependency.sh", "{input:dependency}", "{work}"] }]
```

These are product-level fields, placed before `[products.build]`. Replace the
example URL and SHA256 with reviewed values. Input names are unique and cannot
shadow engine tools. Acquisition verifies bounded HTTPS archive bytes before
extracting regular inputs. `{input:dependency}` resolves to its acquired root;
`input:dependency/LICENSE` selects a license resource for the delivered payload.
`inputs` has no implicit license field. Declare required notices as assets and
native package license metadata where applicable. The engine does not decide
which licenses the application must carry.

Tool archives use `link_policy = "materialize"` by default. The default field is
omitted when serialized, retaining the earlier archive-pin shape. Internal file
and directory links become bounded regular inputs under that policy. The
engine's official macOS CMake pin selects `link_policy = "preserve-verified"` to
retain the vendor-signed CMake.app framework topology.

Both policies validate the complete archive graph before creating links or
materialized copies. Escapes, cycles, dangling links, case collisions, and hard
links to directories fail. Entry/path limits and logical expanded-size budgets
apply to both modes, including directory aliases. Preserved symlink inventory
entries bind the exact target text; cache reuse reconstructs the pinned archive
inventory and checks it against the current extracted tree. This tool-archive
policy does not relax source, shipped payload, or Windows CRT file restrictions.

Before macOS CMake configure, the worker calls system
`/usr/bin/codesign --verify --strict --deep` on the acquired CMake.app bundle.
This verifies the supplied tool bundle; product build, final-package validation,
and native platform qualification remain separate. The recorded local macOS
ARM64 fixture passes the controlled build and final-package path; upstream
consumers and the other native platforms still need acceptance.

Linux build commands receive read-only source/input mounts, owned output storage,
resource limits, and no network. FetchContent or ExternalProject downloads
cannot succeed inside that build; supply their source through tracked or pinned
inputs and configure the project accordingly. Cargo retains `--locked` and its
dependency integrity checks, stages a fetched registry separately, then builds
offline. Go uses the pinned host SDK to download declared modules into a private
`GOMODCACHE` before the network-disabled Linux build. The build mounts that
verified cache and sets `GOPROXY=off` and `GOSUMDB=off`; it retains readonly module
mode, CGO-disabled compilation, and no automatic toolchain substitution. Native
Rust/Go also use private dependency caches and the language's offline/proxy-off
settings. A dependency whose source or runtime closure is unavailable fails the
selected profile; it does not trigger a host dependency fallback.

## Linux profiles and native SDKs

Linux x86_64 and ARM64 each have independent pinned build and runtime inputs.
GNU C/Rust build profiles retain glibc 2.17. Pure Go uses the pinned build
userspace but claims no minimum libc. Its output must have no dynamic loader,
DT_NEEDED, or versioned-symbol requirements. Archive packages have required
checks in glibc 2.17, 2.31, and 2.39 userspaces of their own architecture. RPM installation
uses the applicable 2.17 profile; deb installation uses applicable 2.31 and 2.39
profiles. These checks use the final package bytes. ARM64 pins and scheduling
support do not inherit qualification from the earlier x86_64 experiments.

ELF inspection records machine/class, loader, DT_NEEDED libraries, RPATH/RUNPATH,
and versioned symbol requirements. The broad archive policy allows the declared
base system-library set and rejects too-new GLIBC requirements or unresolved
non-base library dependencies. Pure Go retains explicit CPU build settings and
receives binary/runtime checks even when its output has no libc dependency.
Static inspection cannot enumerate every dlopen, plugin, external program, or
CPU instruction requirement; application checks must exercise those behaviors. Containers share the host
kernel, so their userspace result does not qualify an old kernel or minimum
hardware.

Archive checks run the final extracted package with an exact source checkout
for source-owned check scripts. Product inputs are acquired and reverified for
validation. Commands and hook environment values expand the same source, package,
and input placeholders. Linux source/input mounts are read-only. A check tool
must be supplied by the runtime or an explicit pinned input and run in that
environment; host interpreters are not installed automatically. Missing tools
fail the required validation. The source identity is rechecked after checks.

macOS and Windows use reviewed native SDK profiles in the environment lock or,
for projects without a lock, in `release-ci.toml.environments`. Capture the
expectation on the native worker with `ci inspect-sdk`.

```sh
relship-lab ci inspect-sdk --id reviewed-sdk --version SDK_VERSION \
  --root /absolute/sdk-root --root /absolute/compiler-root \
  --tool /absolute/compiler-root/bin/clang
```

Use native Windows absolute paths and its actual compiler executable for the
Windows command. Repeat `--root` and `--tool` for the full required set. Include
SDK headers/libraries, compiler/linker/archiver and selected build-system inputs,
plus every target reached by an SDK symlink. Each `--root` can name a directory
or a regular file. Pin the selected C SDK and its actual tool files; unrelated
SDK trees are unnecessary. Directory roots are content inventories and file roots
have their own content identity. All symlink destinations must remain inside the
union of pinned roots. Include the tools actually selected by the project and
their dependencies. The worker validates its native host, root inventories,
symlink closure, include/library search paths, and every tool hash before it
runs any version probe. Apple `ld`
uses `-version_details`. Apple `ar` has no usable version query here; its recorded
observation explicitly says the query is unavailable and its executable SHA256
was verified.

The command emits the `sdk` object: `sdk_id`, `sdk_version`,
`sdk_content_sha256`, `roots`, `environment`, and `tool_sha256`. It captures the
allowlisted SDK environment, including PATH and platform include/library paths.
Review it before use. INCLUDE, LIB, LIBPATH, and SDKROOT entries must resolve
inside pinned roots during execution. Re-observation must match every saved
SDK/tool/environment identity. After preparation and compilation, the worker
inventories the SDK again before saving the payload checkpoint. A changed or
unreadable root or tool fails the build. Completed post-build identity snapshots
are kept in `native-sdk-after.json` for diagnosis; version outputs stay in the
original `native-sdk.json` observation. Each build performs two full
SDK inventories. Native workers must keep the reviewed SDK exclusive and stable
throughout the invocation. These endpoint checks detect persistent changes;
they cannot detect a concurrent writer that changes and restores bytes between
checks, and they do not sandbox project scripts. Use a trusted, disposable native
worker for this execution path.

JSON is written to stdout. Structured `sdk-inspection` events go to stderr at
each root's inventory/link phase boundaries and at most once every two seconds
within a phase. Events include elapsed time, visited entries, files, links, and
file bytes. Redirect the streams separately when saving an SDK expectation.
Keep every active include/library search directory and the selected native
tools; pinning unrelated architectures adds inspection cost without describing
the selected toolchain. An exact regular-file root authorizes that file only,
including a CRT provider or notice; siblings still need their own pins.

Install the complete requested Rust component set before capturing its prefix.
A tracked `rust-toolchain.toml` can request rustfmt or clippy when Cargo metadata
is resolved. Installing those components after capture changes the SDK content
identity even though cargo and rustc themselves are unchanged. Use an explicit
component set for capture and execution. Matching component names alone does
not establish equal directory content; a changed prefix still requires
file-level investigation. A mismatch reports the changed root
paths and retains `native-sdk.json` in the failed invocation for diagnosis;
that observation does not qualify the SDK or authorize new pins.

Import the SDK JSON into an environment lock with `relship-lab environment import
--sdk sdk.json`, adding an exact compiler version for Rust or Go. For legacy
selection, store the object in an environment keyed by an exact target or native
host, for example `environments.macos-aarch64.environment.sdk`. Its enclosing profile
has `id`, `os`, `arch`, `qualification`, optional `minimum_os`/`minimum_libc`, and
`environment.kind = "native-sdk"`; the environment repeats `os`/`arch` and carries
`tools`. CMake uses a reviewed CMake archive in `tools`. Native Rust requires
exactly one reviewed absolute `cargo` and `rustc` executable in the same
toolchain prefix, both in `sdk.tool_sha256`; SDK roots must cover that complete
prefix and `lib/rustlib/TARGET/lib`. Rust also requires one pinned native linker:
the reviewed `CC` compiler driver (`clang`, `gcc`, or `cc`) on macOS, or `link.exe`
on Windows. Multiple macOS drivers require an explicit reviewed absolute `CC`.
The recipe sets Cargo's target linker through command-line configuration and
the matching environment entry, and appends the same absolute linker to encoded
Rust flags. This covers the target binary and native host build-script/proc-macro
links. Existing catalog flags, including CRT selection, remain in the recipe;
linker overrides in those flags are rejected. The saved full `rustc -vV`
observation must identify the same host triple as the native target; a different
host compiler, including a translated x86_64 compiler on ARM64, is rejected.
Native Go requires one reviewed absolute
`go` executable plus the complete SDK prefix, including `src` and `pkg`. These
are the actual SDK programs, with no PATH discovery or ambient toolchain
substitution. The recipe binds absolute program paths, RUSTC/GOROOT, and target
standard libraries. Byte checks precede exact version probes for the selected
Rust/Cargo or Go build compiler. Hosted image changes need fresh reviewed pins
and a new plan.

## Windows CRT selection and DLL delivery

The consumer chooses its Windows CRT behavior in release.toml:

```toml
[compatibility.windows]
crt = "follow-project" # or "static" / "dynamic"
```

| Selection | Build and inspection behavior |
| --- | --- |
| follow-project | Preserve the project's runtime choice and inspect the resulting imports |
| static | Request static CRT for Rust/CMake and reject observed Microsoft CRT DLL imports |
| dynamic | Request dynamic CRT for Rust/CMake and deliver the imported pinned Microsoft CRT DLL closure |

The default is `follow-project`. Rust uses the selected `crt-static` target
feature; CMake uses `CMAKE_MSVC_RUNTIME_LIBRARY` and the relevant CMake policy.
Conflicting explicit CMake runtime settings fail. Pure Go retains its existing
CGO-disabled recipe and still receives output inspection; choosing `dynamic`
does not invent a CRT dependency when the program has none. Changing this
selection changes the immutable plan and build identity.

A Windows environment's `windows_runtime` object carries `mode`, `libraries`,
and `licenses`. The planner applies the consumer's CRT selection to the resolved
mode. Each library has `filename`, absolute SDK `source`, `sha256`, and `arch`.
Each license has absolute SDK `source`, `sha256`, and payload-relative
`destination`. The example uses an existing Windows profile in legacy
`release-ci.toml`. In an environment lock, the equivalent table is under
`profiles.PROFILE.windows_runtime`.

```toml
[environments.windows-x86_64.windows_runtime]
mode = "dynamic"

[[environments.windows-x86_64.windows_runtime.libraries]]
filename = "vcruntime140.dll"
source = "C:/reviewed-msvc/redist/x64/vcruntime140.dll"
sha256 = "REPLACE_WITH_REVIEWED_DLL_SHA256"
arch = "x86_64"

[[environments.windows-x86_64.windows_runtime.licenses]]
source = "C:/reviewed-msvc/licenses/redist.txt"
sha256 = "REPLACE_WITH_REVIEWED_LICENSE_SHA256"
destination = "licenses/windows-runtime/redist.txt"
```

Use the actual architecture's complete reviewed provider inventory. Replace the
example paths/hashes and include every source in the pinned SDK roots. Provider
names are canonical lowercase supported Microsoft CRT basenames; debug CRTs,
case collisions, missing licenses, and system-directory sources are rejected.
This mechanism does not search System32, SysWOW64, or PATH for redistributable
bytes. Redistribution rights and the required license notices remain the
maintainer's responsibility.

The advanced source-free inspector curates explicit SDK redistributable
directories and license files:

```sh
relship-lab ci inspect-windows-runtime --sdk reviewed-sdk.json --arch x86_64 \
  --directory 'C:/reviewed-msvc/redist/x64' \
  --license 'C:/reviewed-msvc/licenses/redist.txt' --mode dynamic
```

The SDK JSON is the reviewed object from `ci inspect-sdk`. Repeat `--directory`
and `--license` where needed; `--arch aarch64` selects ARM64. The inspector
returns policy JSON for review, without changing project files. Its generated
license destinations use `licenses/windows-runtime/BASENAME`; a reviewed policy
can declare another safe exact destination. It inspects/hashes providers in the
explicit SDK directories and validates their closure without loading DLLs.

Staging inspects ordinary and delay-load imports, resolves the supported
Microsoft CRT closure transitively, and copies only selected DLLs adjacent to
the executables. Every selected provider must match its planned SHA256,
architecture, and PE DLL flag. DLLs and license resources use mode 0644; license
bytes occupy their exact declared destinations. Required non-system DLLs outside
this Microsoft CRT contract fail instead of being found on the build host.
Allowed Windows system/API-contract imports remain requirements of the target
OS; they are not copied from the host.
The profile's `minimum_os` bound applies to the primary executable and each
selected DLL's observations. That static bound still needs actual runtime
acceptance on the claimed Windows environment.

Package inspection and offline verification reparse the executable and DLL
bytes from the same final package, reconstruct ordinary/delay import closure,
and compare the witness, file inventory, permissions, and exact license hashes.
They reject missing, extra, unused, wrong-architecture, non-DLL, or mutated
providers and case-aliased paths. Offline verification does not reopen the SDK
or resolve a library through the local Windows installation. Static fixtures
exercise this contract; they do not establish real Windows x86_64/ARM64 runtime
qualification.

## Checkpoints, failure, and local inspection

Each build produces one payload. Every format for that build packages that
payload, then keeps independent package and validation checkpoints. Runtime
checks run extracted archive contents. Native checks install the exact deb/rpm,
check installed bytes and modes, run version/application checks, remove the
package, and verify that an unrelated sentinel survives. They support the
file-only package contract; no upgrade or service-management claim is implied.
Installed product checks use the actual executable `install.destination` and
support expanded hook environment values. Source/input trees are read-only
mounts in Linux validation containers. Both command arguments and environment
values use these contexts:

| Placeholder | Archive validation | Installation validation |
| --- | --- | --- |
| `{project}` | Exact source checkout | Exact source checkout |
| `{product}` | Product directory in that checkout | Product directory in that checkout |
| `{archive}` | Extracted final package root | Installed filesystem root `/` |
| `{binary}` | Primary binary in the extracted package | Primary binary's declared `install.destination` |
| `{input:NAME}` | Reverified pinned product input | Reverified pinned product input |
| `{work}` | Owned validation scratch storage | Owned validation scratch storage |

Checks can invoke source-owned scripts while inspecting delivered resources via
`{archive}` and executing `{binary}`. Preparation and build workspaces do not
substitute for the final package. A changed source checkout fails validation.

Failed tasks retain stage/invocation diagnostics. Resume verifies saved inputs
and completed checkpoints, then continues missing work. A package or runtime
failure can reuse its verified payload and completed siblings. Retrying an
incomplete build can repeat preparation side effects and requires explicit
`--allow-retry PRODUCT@TARGET` permission. Package/runtime recovery after a
completed payload does not rebuild it. Source/config, profile, SDK, or dependency
changes require a new plan. All required validations must pass; protocol 6
rejects `--skip-runtime` and legacy emulator/rootfs overrides.

```sh
relship-lab doctor
relship-lab plan --protocol 6 --output target/release-kit/qualified-plan.json
relship-lab rehearse --plan target/release-kit/qualified-plan.json \
  --output target/release-kit/qualified-attempt
relship-lab status --output target/release-kit/qualified-attempt --json
relship-lab verify --output target/release-kit/qualified-attempt
relship-lab resume --output target/release-kit/qualified-attempt
relship-lab export --attempt target/release-kit/qualified-attempt \
  --output target/release-kit/qualified-result
```

Start with a clean committed source tree and a fresh plan/output path. A local
plan uses any `local-targets` overrides from its lock. A local attempt can
execute only on its matching native host. Use CI workers to partition a
multi-platform plan. Linux execution needs a native Linux host and Docker;
native packages additionally need the supported nFPM executable. `status` and
protocol-6 static `verify` read saved evidence without compilers or a source
checkout. Verification checks record and byte consistency, without rerunning
behavior. An unsigned attempt has no authenticated producer identity and keeps
`publication_ready = false`.

## Generated CI and independent sealing

Set `execution-protocol = 6` in `release-ci.toml`, supply reviewed engine HTTPS
URLs/SHA256 pins for every selected host, and regenerate with `relship-lab ci
generate`. If the product selects an environment lock, set the same lock
reference in CI. The [CI guide](ci.md#protocol-6-controlled-environments-and-sealing)
describes the required profiles and commands. The workflow dispatch is bound to
the configured trusted branch's exact source and workflow SHA. Each native host
gets a credential-free candidate job and a fresh credential-free rebuild job.
The plan summary exposes the source and complete package/validation graph before
the protected sealing environment is approved.

A separate fresh Linux x86_64 sealing job runs the pinned engine without a
consumer checkout. It obtains run, job, and artifact metadata through
authenticated GitHub REST control-plane requests. It requires the exact
repository, workflow path, dispatch, branch, source SHA, run and attempt,
successful unique jobs, unique unexpired artifacts, and matching artifact archive
sizes/digests. Uploaded JSON cannot supply trusted control-plane evidence.
The API-bound canonical plan and every candidate/rebuild result must agree with
the reviewed configuration and required graph. The sealed record reports
`candidate_matches` for each profile/package, and verification recomputes those
comparisons. A candidate/rebuild byte difference remains visible separately from
compatibility failure. It does not automatically deny an otherwise authorized
fresh rebuild under the [existing worker contract](workers.md); only the newly
rebuilt package bytes enter the sealed collection. This flow makes no claim of
byte reproducibility. Changed artifact bytes relative to their own records,
wrong source/environment identities, and missing required validation still fail
verification before the key is opened.

The sealing process extracts bounded regular data and verifies records and
payloads. The signed collection contains rebuilt packages in `artifacts/` and
a hashed `evidence_inventory` for each profile's data-only `records/` closure:
plan, receipt, preserved File API/ABI evidence, validation evidence, and its
referenced logs. Source checkouts, SDKs, build trees, and build invocations are
excluded. The sealer runs no consumer hook, compiler, built program, or consumer
archive utility. Containers still depend on trusted host infrastructure.

This provenance control trusts GitHub's authenticated API, repository/workflow
protection, the pinned engine, and the sealing key. The signed record preserves
the sealer's checked evidence; the REST snapshot is not cryptographic proof of
platform behavior, and the signature does not independently certify a runner.
Offline `ci verify-seal` checks the signature, exact package/evidence inventory,
canonical plan, receipt, File API semantics, ABI observations, Windows CRT closure,
and required validation/log identities with an explicit public key. It reads
final package bytes without source, SDK, build tree, or compilers. It does not
rerun tests or refresh GitHub state.

The generated protocol-6 workflow ends with an uploaded sealed collection.
It creates no tag, GitHub draft, release, or publication. Legacy draft delivery
and its recovery remain on their existing protocol paths. Real six-platform
engine URLs, native SDK pins, server-side environment protection, and a complete
hosted run are required before reporting generated-flow acceptance.

## Acceptance boundary and retained evidence

On 2026-11-17, the generated `bird` CMake C fixture passed native macOS ARM64
execution with the reviewed SDK and pinned CMake 3.31.12. Its final tar.gz and
ZIP each passed a version check and three product checks, including the tracked
preset's effect and a source-owned script using expanded source/archive
environment values. Completed resume preserved the receipt and validation
inventory without executing new build/check commands. The exported transport
then passed the relship-lab CLI verifier with cleared environment and empty PATH
after the original source and attempt were moved and their recorded build paths
became unavailable. The separate official CMake bundle signature/cache check
also passed.

The `controlled_cmake_native_acceptance` object in the
[existing multi-language evidence index](multilang-results.json) binds engine,
plan, SDK, package, validation, and log identities. It retains the initial
archive-link rejection, CMake current-directory root normalization failure, and
vendor framework materialization/signature failure with their corrections.
This is local generated-fixture acceptance, not upstream curl qualification.
Native macOS x86_64, Linux x86_64/ARM64, Windows x86_64/ARM64, real Linux deb/rpm
installation, Windows static/dynamic CRT/DLL runtime behavior, and the generated
six-platform hosted sealing flow remain pending. No package, tag, or release was
published.

Implementation review and static verification cover only the paths they inspect.
Real Rust, Go, and C consumers still need native execution on each selected host,
both Linux architectures' pinned userspaces, and applicable installation/removal
checks. Required failure cases include a changed SDK/tool, compiler-version
conflict, source/config mismatch, missing library, too-new symbol, failed product
check, interrupted package/runtime recovery, static-CRT import conflicts, wrong
or missing DLL/license bytes, and incomplete or forged transported evidence. Existing regression coverage must be evaluated at its recorded source.

The [hosted Linux comparison](linux-compatibility-results.json) retains the older
same-compiler Ubuntu experiment. Its observed GLIBC_2.34/2.39 requirements and
older-userspace failures belong to those source-built x86_64 artifacts. The
[baseline experiment plan](linux-baseline-experiments.md) and its controls remain
separate from relship-lab integration acceptance. Neither establishes ARM64 runtime,
native macOS/Windows SDK acceptance, or the independent generated sealing flow.

The implementation reuses Cargo/Go, CMake File API/presets, existing OCI images,
nFPM, and existing byte/record readers. The earlier research references are
[manylinux](https://github.com/pypa/manylinux),
[auditwheel limits](https://github.com/pypa/auditwheel#limitations),
[CMake File API](https://cmake.org/cmake/help/latest/manual/cmake-file-api.7.html),
[CMake presets](https://cmake.org/cmake/help/latest/manual/cmake-presets.7.html),
and [Go platform requirements](https://go.dev/wiki/MinimumRequirements).
The local survey at
`target/release-pattern-research-20261117/research-index.json` retains downloaded
archive hashes and static observations; surveyed binaries and workflows were not
executed as part of that survey.
