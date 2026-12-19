# Linux baseline experiment plan

Prepared 2026-11-17 and updated 2026-12-11. This document plans isolated research
and later product acceptance for the [compatibility design](linux-compatibility-design.md).
The native x86_64 feasibility case was later executed in the separate
[acceptance repository](https://github.com/s3loy/cli-release-kit-acceptance/actions/runs/43955451714):
acceptance commit `b8d0e18`, all six required roles passed, and the recorded
userspaces were glibc 2.17, 2.31 and 2.39. See the compact
[result record](linux-baseline-results.json). This is manual feasibility evidence,
not current relship product integration: C product integration and native package
installation remain false.

The default product direction is broad older-system compatibility, resolved per
language, architecture and dependency set. The first question is whether a
reviewed x86_64 GNU/glibc 2.17 environment can build useful current Rust and C
programs while pure Go keeps its libc-independent path.

## Questions and decisions

| Question | Discriminating evidence | Consequence |
| --- | --- | --- |
| Can current toolchains use the candidate old ABI? | Tool bootstrap, unchanged builds, actual ELF requirements and old-userspace behavior | Qualify that exact profile or retain a precise blocker |
| Do native dependencies remain in the target environment? | ripgrep PCRE2 and curl/OpenSSL input inventory and linked closure | Specify usable dependency recipes or reject the affected profile |
| Does a lower baseline survive packaging? | Independent extraction and identical payload bytes, then functional checks | Permit content-equivalent archive reuse |
| Does the gate reject incompatible output? | Known high-GLIBC artifact and a genuinely incompatible shared dependency | Correct the gate before expanding the matrix |
| Does the design reduce repeated work? | Build/process counts, reused checks and consumer-written configuration | Keep only justified task and configuration dimensions |
| Can the engine deliver all three languages? | Later actual relship Rust/Go/CMake build-to-verify and protected CI path | Satisfy integration criteria; manual controls alone are insufficient |

ABI feasibility is investigated before expanding package formats and
architectures. A failed 2.17 candidate is not automatically replaced with 2.28.
The failure, retained features and possible alternatives are reviewed first.

## Isolated execution and input preparation

Use a new owned directory such as
`target/linux-baseline-experiments-20261117/<case>/`. Historical consumer and CI
directories remain unchanged. Copy only allowlisted source, collection, public
policy and check inputs into the experiment. Never mount an entire historical
consumer root: it can contain private signing keys and unrelated evidence.
This plan does not authorize a commit,
push, tag, Release, account change or shared-runner modification.

Manual feasibility cases can build frozen source directly through Cargo, Go and
CMake without introducing a new Git commit. Integration through relship requires
its normal clean source snapshot; a new consumer overlay commit needs explicit
authorization covering that isolated repository and files. Hosted execution
also needs an agreed branch and workflow before pushing. No remote run is
created merely because the proposal is documented.

Before any build, produce an input record containing:

- Source archive/commit, replay manifest, signature result and overlay hashes.
- Host architecture/kernel, container engine version and engine source identity.
- OCI index and selected platform manifest digests, config/layer references,
  registry and acquisition time.
- Exact Rust, Go, CMake, Make/Ninja, C compiler, linker and inspection-tool
  identities. Distribution package inventories and immutable repository inputs
  cover tools shipped in the image; additional downloads need trusted hashes.
- Native source archives, checksums, build recipes and resulting dependency
  identities. Compiler/libc observations confirm the intended environment.
- Exact runtime and functional-test images, test tools and product check hashes.
- Resource, dependency-fetch, build, check and installation time limits.

Mutable image names below are discovery references only. Input preparation
resolves and reviews digests before execution. Linux CMake/tool downloads and
OpenSSL source hashes are still unresolved; this document contains no fabricated
pins. Until they are recorded, the corresponding case is not execution-ready.

| Input | Initial candidate | Preparation check |
| --- | --- | --- |
| GNU build, x86_64 | quay.io/pypa/manylinux2014_x86_64 | Pin selected manifest; confirm glibc 2.17 and available compiler/SDK |
| Rust SDK | 1.96.0, matching the hosted comparison | Pin official inputs; verify SDK and native dependency tools can start |
| Go SDK | 1.27.4 candidate | Pin official Linux archive; confirm toolchain host requirements |
| CMake / generator | Reviewed CMake with required File API/preset capabilities; Make, optional Ninja | Pin Linux tools; check bootstrap before configuring curl |
| OpenSSL | 3.5.9 candidate, built from verified Linux source | Verify upstream input and build inside the same candidate ABI |
| Clean 2.17 runtime | Reviewed minimal CentOS 7-derived runtime | Pin actual runtime files; remove reliance on build tools and incidental libraries |
| Clean 2.31 runtime | Existing pinned Ubuntu 20.04 manifest | Recheck retained identity and actual loader/libc observations |
| Clean 2.39 runtime | Existing pinned Ubuntu 24.04 manifest | Same check; retain the host-kernel boundary |

The previous Ubuntu image pins are retained at
`target/private-ci-compatibility-20261117/fixture/compatibility/image-pins.json`.
They are amd64 platform manifests and cannot stand in for ARM64. If an old runtime
image is unavailable, input preparation stops until an equivalent rootfs and its
provenance are explicitly selected.

A functional image may add a pinned interpreter for source-owned tests.
Compare its actual runtime libraries with the clean base; installing Python or
another test tool must not silently upgrade libc. Report bare launch and
functional checks separately if their environments differ.

Dependency fetching is a separate recorded preparation step. Frozen Cargo and
Go inputs remain locked/readonly. Compilation uses the controlled environment
and an isolated dependency cache; network access is disabled after preparation
where the recipe permits it. An uncontrolled native download prevents profile
qualification.

## Existing consumer material

| Consumer | Frozen input | Reuse and restriction |
| --- | --- | --- |
| relship | Engine source ID 776378e8a5d4d2dd0bef41985f753415de6d2a8b637044f00ddc52f5608b30ff | Same production inputs and Rust as the hosted comparison; check the frozen bytes before building |
| ripgrep 15.2.0 | Upstream commit e89fff89ac9af12e8d4ce9d5fd07beb408ca730f | Reuse source and ten functional assertions; keep previous macOS overlay/results unchanged |
| GoAWK 1.30.1 | Commit fa6df5c3ff1e6532e76faa6c756784836731f4e4 | Reuse four interpreter assertions; this project has no external module dependencies |
| curl 8.23.0 | Official tar.xz SHA256 8dadd7d2536a314f982ad05a651b713f426bf7d02cc2c76cffb9796f2218e6c5 | Reverify official archive/signature and replay source; reuse HTTP/TLS assertion intent |

The curl signer fingerprint recorded in the previous provenance is
27EDEAF22F3ABCEB50DB9A125CC908FDB71E12C2. A signature check and a source replay are
distinct observations. Historical signed Git snapshots and provider verification
must retain their stated signer-trust limits.

Local reusable inputs are:

- `target/ripgrep-consumer-20261117/upstream/release/consumer-check.py`.
- `target/engine-multilang-20261115-goawk/upstream/goawk-1.30.1/release/check.py`.
- `target/curl-consumer-20261117/scripts/accept_curl.py`.
- The corresponding source provenance and result files beneath those directories.

Copy scripts to the new harness area before adapting them. The curl script
contains fixed historical output/log paths, a Homebrew OpenSSL path, a specific
TLS version assertion and one-day certificates. Replace these in the isolated
copy with explicit input/output paths, the reviewed Linux TLS identity and fresh
owned certificates. Preserve the twelve behavior assertions. Do not reuse the
macOS OpenSSL library or macOS CMake options as Linux inputs.

The ripgrep and GoAWK scripts use KIT_BINARY; ripgrep also uses KIT_ATTEMPT_DIR.
A manual harness may supply these variables, but that does not make its results
relship receipts. Bound the entire check process and descendants; existing
subprocess calls do not each carry a timeout. Keep Python bytecode and generated
files outside frozen source.

## First matrix: x86_64 feasibility

There are at most six main subjects, including one reusable high-baseline
control. Each new build uses the same input record across the three selected
userspaces. Initial packaging is tar.gz with independent extraction.

| Case | Build / subject | Required observations |
| --- | --- | --- |
| R-old | Frozen relship, Rust 1.96.0, candidate GNU 2.17 profile | ABI inspection; startup; real status and offline verification of a retained same-engine collection |
| R-high | Existing same-source Ubuntu 24.04 relship artifact | Verify retained SHA256 and actual GLIBC_2.39 requirements; expected old-userspace loader rejection |
| R-cli | ripgrep default features in candidate profile | Ten existing functional checks on the independently extracted program |
| R-native | Same ripgrep with pcre2 and PCRE2_SYS_STATIC=1 | Confirm bundled native C build; ten checks plus PCRE2 version and a pattern requiring PCRE2 |
| G-pure | GoAWK, fixed Go, CGO_ENABLED=0, GOAMD64=v1 | No unexpected libc interpreter/dynamic dependency; four interpreter checks |
| C-native | curl through CMake, fixed static Linux OpenSSL, candidate GNU profile | Dependency inventory, ABI inspection and all twelve HTTP/TLS checks on the extracted program |

R-old separates bare launch from collection verification. Git is a declared
functional-environment tool; no consumer compiler is required for this check.
Copy the retained same-engine collection, public policy and the exact clean
source/.git inputs needed by the reader. Exclude the historical key directory.
Record the program bytes and relevant runtime-library identity after provisioning
Git. This checks the engine's file and subprocess paths without executing the
collection's macOS payload. It provides no new macOS application runtime evidence.
The small Go build/package/verify journey belongs to later product integration.

A toolchain that cannot run in the selected build environment is a bootstrap
finding. It cannot be hidden by upgrading the runtime. A modern host may drive a
declared alternative control, with different evidence scope.

Reuse R-high from the retained hosted run where possible. If unavailable, rebuild
the frozen source in the pinned high-baseline environment and reinspect it.
A newer build environment does not guarantee newer symbol requirements; it is a
negative control only after inspection confirms incompatibility.

ripgrep's pcre2-sys can probe system pkg-config and fall back to a bundled build.
R-native must record that PCRE2_SYS_STATIC=1 selected the intended vendored path.
An enabled feature name alone does not prove that native dependency isolation
was tested.

For C-native, build OpenSSL within the candidate environment before curl and
record its own toolchain, libraries and source provenance. Use the same curl
feature set in every runtime. Do not drop TLS to obtain a pass. Configure curl
out of tree, query the CMake executable target/artifact mapping, and stage the
result without invoking general installation scripts.

Curl's source minimum CMake version is 3.18. The selected experiment tool must
also support the File API queries used by the proposed adapter. CMake bootstrap,
configuration, executable target discovery and build are separately recorded.
This small query experiment evaluates the mapping design; it is not an
implementation of the relship C adapter.

All applicable positive cases must pass the exact selected clean/functional
environments. An optional G-pure run on a pinned Alpine image checks another
userspace without adding a duplicate Go build. It does not qualify a minimum
kernel, CPU or a consumer with external module dependencies.

## Rejection controls

Stop matrix expansion if either rejection control is ineffective:

| Control | Construction | Required behavior |
| --- | --- | --- |
| Too-new glibc | Verified R-high bytes with actual GLIBC_2.39 imports | ABI gate rejects the old profile; old loader failure remains a separate observation |
| Incompatible native dependency | Small isolated C fixture whose required shared library genuinely imports a symbol above the selected baseline | Closure inspection identifies the library and requirement before packaging |

Constructing the dependency fixture requires actual ELF inspection. Merely
editing a metadata version number is not a meaningful negative control.
For dynamic dependency validation, an additional run with the required library
absent must identify the missing SONAME. Expected loader rejection is a passing
negative-control outcome, not a successful compatibility result for that program.

## Results, failure classification and stopping limits

Every case produces input identities, effective argv/env, source replay, build
logs, ELF observations, payload/package hashes, extracted-member checks and a
per-environment assertion report. Reports state manual control or relship
integration, native or emulated execution, userspace/host kernel and required or
observational role. Cases blocked before building retain that stage explicitly.

| Failure class | Examples | Next useful check |
| --- | --- | --- |
| Input preparation | Wrong source hash, unavailable immutable image, unpinned native source | Repair or select reviewed inputs; do not launch consumer builds |
| Tool bootstrap | Rust, CMake or another build tool cannot start | Inspect that tool's loader/dependencies and isolate control-plane requirements |
| Build / linkage | Unsupported compiler flag, wrong SDK, too-new symbol, wrong native dependency | Compare effective recipe and actual linked closure |
| Runtime | Loader failure, missing SONAME, illegal instruction | Preserve stderr and environment identity; distinguish ABI/CPU/kernel |
| Functional | Wrong output or exit status, DNS/TLS/subprocess failure | Retain the first failing assertion and relevant resources |
| Packaging / installation | Wrong files, metadata, dependencies or paths | Compare final package with staged payload and installed state |
| Evidence / policy | Missing required task, mismatched digest, wrong producer | Reject complete selection before delivery |

Initial resource limits are two concurrent build cases, 40 minutes per build,
10 minutes per input-acquisition command and 5 minutes per functional check
process. Record CPU/RAM/disk observations; these limits are experiment settings,
not performance claims or product defaults. Kill timed-out owned descendants and
retain logs. No broad automatic retries are planned.

Stop after the six main subjects and two rejection controls answer the x86_64
question. On a positive-case failure, preserve the first evidence and perform
only a bounded cause-specific follow-up. Do not raise the baseline, replace TLS,
change CGO or remove an assertion. If the negative artifact remains compatible
after inspection, select a genuinely incompatible control rather than label
successful execution a failure.

The first outcome is a qualified candidate or a blocker table for each language
and dependency combination. It is not a universal Linux compatibility claim.

## Subsequent acceptance, with separate entry conditions

| Increment | Entry condition | Acceptance |
| --- | --- | --- |
| Native ARM64 | x86_64 questions resolved and ARM64 image/tool inputs reviewed | Repeat relevant Rust/Go/C cases on native ARM64; qualify its ABI independently |
| musl | Reviewed static native-dependency recipe | Rust/C functional behavior including TLS/DNS requirements; actual linking checked |
| Native package installation | Relevant payload qualified and distribution dependency mapping agreed | deb/rpm install, behavior and removal; specified old-package upgrade where claimed |
| Other selected native formats | Applicable runtime and package-manager environments pinned | APK, pacman and ipk each receive their own installation acceptance |
| Product integration | Compatibility contracts and CMake implementation explicitly authorized | Actual relship-lab init/settings, plan, worker build, packaging, checks, recovery and offline verification |
| Hosted trusted delivery | Reviewed workflow branch, engine bootstrap and protected environments available | Rust/Go/C required results, fresh rebuild, policy merge, draft upload and remote-byte verification |
| Minimum CPU/kernel | Explicit hardware/kernel claim and suitable machine or full VM available | Qualified CPU and syscall behavior with that environment recorded |

Package installation initially uses the agreed archive plus Linux deb/rpm
self-release formats. This does not remove the other implemented format choices.
Each format is qualified only for its tested delivery environments.

During integration, use a small tracked CMake fixture for deterministic target,
preset, output and failure cases, then the real curl consumer. A target can
configure successfully yet produce the wrong executable; missing/ambiguous
File API targets, path escapes, changed output bytes and preset conflicts must
fail. A pure C++ application must be rejected by the initial C-only adapter.
Worker discovery must not alter planned targets or artifact-selection rules.
Conflicting CI/profile compiler versions must fail planning. A late validation
failure must resume the same immutable plan without rebuilding unchanged payloads
or completed packages. Changing formats or profiles requires a new plan/attempt.
Missing or forged required evidence must fail offline
collection verification.

GitHub acceptance must use the generated relship workflow, not only the manual
comparison harness. The HTTPS engine bootstrap is checked separately from
consumer runtime qualification. No public Release or automatic final publication
is part of the baseline experiment.

## Readout and design updates

The readout includes the tested source/profile matrix, actual requirement
observations, functional counts, failure causes and untested claims. Also record
how many builds, package writes and functional executions were performed or
reused, plus the consumer-specific configuration required. Timings describe this
workload only; speedup needs a comparable baseline.

A manual CMake result can establish the feasibility of a Linux toolchain,
dependency recipe and curl behavior. It cannot establish relship C support.
The first official release still requires the C adapter and actual product
acceptance. Failed baseline candidates remain recorded with their restrictions.

Use the [current Linux comparison](linux-compatibility-results.json),
[language results](multilang-results.json) and
[design source references](linux-compatibility-design.md#acceptance-boundary-and-retained-evidence)
as prior context. The local consumer records remain historical evidence, not
fresh results from this experiment plan.
