# Reviewed consumer CI

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

The CI adapter generates reviewed GitHub Actions workflows from
`release-ci.toml`. Schema 2, 3, and 4 Rust/Go consumers retain execution protocols
3, 4, and 5 with their existing GitHub draft adapter. Schema 5 adds protocol 6
for controlled Rust/Go/CMake C environments, Windows CRT delivery, and independent
sealing; that flow
ends with a sealed collection. Its real six-platform CI and platform
qualification remain pending.

The [controlled-environment contract](linux-compatibility-design.md) describes
profile resolution, dependencies, CMake mapping, runtime checks, and acceptance
limits. The [baseline experiments](linux-baseline-experiments.md) retain separate
feasibility evidence. Consumers provide reviewed HTTPS engine installation
sources; generation does not publish the engine or provision secrets/environments.

## Prepare an installation profile

Use the same engine build for generation and execution. Inspect its identity:

```sh
relship-lab build-info --json
```

Create `release-ci.toml` in the consumer Git root. Replace the URL, SHA256 and
source identity below with reviewed values. The download URL is an example,
not a published relship-lab distribution. Compute the expected SHA256 from the
approved download bytes; downloading a checksum from the same mutable URL
does not establish a trusted pin.

```toml
schema = 1

[engine]
version = "0.1.0"
source-id = "REPLACE_WITH_ENGINE_SOURCE_ID"
contract = 1

[installs.macos-aarch64]
url = "https://downloads.example.org/relship/macos-aarch64.tar.gz"
sha256 = "REPLACE_WITH_DOWNLOAD_SHA256"
format = "tar.gz"
member = "bin/relship-lab"
# auth-secret = "ENGINE_DOWNLOAD_TOKEN"

[coordinator]
runs-on = ["macos-15"]
host = "macos-aarch64"
rust-version = "1.96.0"
go-version = "1.27.3"

[workers.native]
targets = ["macos-aarch64"]

[workers.native.runner]
runs-on = ["macos-15"]
host = "macos-aarch64"
rust-version = "1.96.0"
go-version = "1.27.3"

[trusted]
branch = "main"
environment = "release-rebuild"
signing-secret = "RELSHIP_REBUILD_KEY"

[delivery]
repository = "OWNER/REPOSITORY"
environment = "release-delivery"
token-secret = "RELSHIP_DRAFT_TOKEN"
policy = "release-trust.toml"
create-tag-if-missing = false
```

The profile defaults to protocol 3 for existing schema 2 consumers. For a
[schema 3 multi-format consumer](delivery.md), add the top-level setting
`execution-protocol = 4`. Generation embeds that literal in both workflows;
scheduling rejects a mismatched consumer plan. A worker that owns native package
builds also needs an explicit tool pin:

```toml
[workers.native.runner.nfpm]
version = "2.49.0"
sha256 = "REPLACE_WITH_NFPM_EXECUTABLE_SHA256"
```

Provision that executable on the worker's PATH. The engine download bootstrap
does not install nFPM. The hash covers the executable, not its download archive.
Only workers assigned native package builds require the pin. Runtime preflight
checks the executable hash before running its version probe, and checks the
backend again after consumer hooks and before packaging. Signing keys are not
loaded until runner/tool preflight succeeds.

`host` describes the runner that executes relship. Consumer targets remain in
`release.toml`; each target must map to exactly one worker. A worker must run
its selected targets natively for protocol 3/4 behavior checks. Protocol 5 also
supports the explicit pinned runtime mappings described below. Rust defaults to
the host's GNU Linux, MSVC Windows or Darwin triple. A native musl runner must
declare its matching `rust-host` explicitly. Runner labels select an environment
already providing its C compiler, SDK and system libraries; the generator does
not run arbitrary setup scripts or infer SDK availability from a target name.

The coordinator needs the pinned tools for all languages in the plan. Each
worker needs only its selected languages. Runtime helpers check actual tool
versions and host observations before loading a signing key.

Installation entries support `binary`, `tar.gz` and `zip`. Select the
`relship-lab` executable because the installer runs its `build-info` command.
Use the actual path in the approved archive. For example, the Linux rehearsal
archive for ARM64 includes
`relship-0.1.0-aarch64-unknown-linux-gnu/relship-lab`. A raw binary entry
must point directly to the lab executable and omit `member`.
Member names use bounded ASCII
path components without `.` or `..`, whitespace, glob characters or links.
The installer accepts one declared ordinary executable and rejects ambiguous
or unsafe members. Downloads and archive processing are bounded. Unsupported
archive extensions or metadata fail before extraction.

The bootstrap uses Bash on Linux/macOS and PowerShell on Windows. It needs no
Python runtime or previously installed relship. It verifies the download hash
before running the binary, then calls `build-info` to check the pinned version,
source identity and CI contract. Runtime self-reporting supplements the trusted
hash; it does not replace that hash check.

Optional download authentication uses a bearer token from the named secret.
Authenticated URLs must return the file directly: redirects are rejected.
Unauthenticated redirects remain HTTPS and have a fixed limit. The installer
removes its download token before executing the downloaded engine. Use separate
secret references for download access, rebuild signing and draft delivery.

## Protocol 5 workers

A [schema-4 consumer](catalog.md) sets top-level `execution-protocol = 5` in
`release-ci.toml`. Keep the CI profile's `schema = 1` and engine `contract = 1`;
these version the CI configuration and bootstrap contract, respectively. Worker
`targets` use exact catalog IDs. The schedule reconstructs the complete
build-to-profile mapping and carries every package belonging to each build.

For an emulated Rust ARMv7 hard-float target, add a worker like this to a profile
whose engine install entries also cover its actual runner host:

```toml
[workers.armv7]
targets = ["linux-armv7-gnueabihf"]

[workers.armv7.runner]
runs-on = ["self-hosted", "linux", "x64", "release-sdk"]
host = "linux-x86_64"
rust-version = "1.96.0"

[workers.armv7.runner.nfpm]
version = "2.49.0"
sha256 = "REPLACE_WITH_NFPM_EXECUTABLE_SHA256"

[workers.armv7.runner.emulators]
qemu-arm = "/opt/relship/qemu-arm"

[workers.armv7.runner.rootfs]
linux-armv7-gnueabihf = "/opt/relship/rootfs/armv7-gnueabihf"
```

The worker paths are trusted runner configuration. Their hashes and fixed CPU
profile come from `release.toml`; the public schema-5 policy must allow the same
runtime constraints. A pure Go worker declares `go-version` and omits the rootfs
map. Native workers omit both runtime maps. Maps must contain exactly the
dependencies used by the worker's selected builds; unused entries fail schedule
validation. The coordinator cannot declare emulator or rootfs maps.

`ci run-job` validates runner identity and runtime pins, selected toolchains and
the native backend before loading a signing key or entering product hooks.
Candidate jobs cannot receive a key or another candidate. Trusted rebuilds
compare every package for their configured profile before exporting signed
results. Complete merge uses the schema-5 key scopes and runtime allowlist.

Provision QEMU, materialized rootfs contents, cross-target Rust standard
libraries, the target C compiler/SDK/sysroot and nFPM on the selected runner.
The generated workflow installs its fixed native Rust toolchain and Go SDK
where configured; it does not install those cross-runtime dependencies.
The local execution commands also use existing tools. A runner label, installed
Rust target or matching emulator hash alone does not establish target acceptance.

The self-hosted example requires a trusted release run. The PR guard continues
to reject self-hosted or unknown runner labels before checking out contribution
code. Generating a workflow does not configure server-side branch/environment
protection or authorize hosted execution.

## Protocol 6 controlled environments and sealing

A schema-5 consumer selects top-level `execution-protocol = 6` in
release-ci.toml. Keep the CI configuration's `schema = 1` and engine
`contract = 1`. The engine source identity must match the executable used for
generation and execution. The [primary contract](linux-compatibility-design.md)
contains the consumer configuration and native SDK inspection instructions.

If the product selects an environment lock, set the same `environment-lock`
path at the top level of `release-ci.toml`. Commit the lock with the source.
The lock's `targets` table selects CI profiles and `planning-tools` defines
the coordinator's exact metadata compilers. Generation reads the lock and emits
`relship-lab plan --protocol 6 --environment ci` with the workflow output path.
Candidate and rebuild jobs require a CI-context plan when it contains a lock.
Use `local-targets` to select separately reviewed local profiles without changing
the worker mappings. See the [environment guide](environments.md).

Protocol 6 maps each worker profile to one unique native host. A mixed Rust/Go/C
repository may list several compatible target IDs under the same host profile.
Every planned build must belong to exactly one worker; emulators, rootfs maps,
and self-hosted labels are rejected. The currently reviewed label mapping is:

| Native host | Exact `runs-on` label |
| --- | --- |
| linux-x86_64 | ubuntu-24.04 |
| linux-aarch64 | ubuntu-24.04-arm |
| macos-x86_64 | macos-15-intel |
| macos-aarch64 | macos-15 |
| windows-x86_64 | windows-2022 |
| windows-aarch64 | windows-11-vs2026-arm |

These are generator constraints, with real execution still pending. The
coordinator/sealer uses `linux-x86_64` and `ubuntu-24.04`. Linux builds use the
architecture's pinned glibc-2.17 container. Each macOS or Windows target
needs a reviewed SDK profile. Without a lock, put it in `environments` keyed by
target or host and use the fixed Rust 1.96.0 or Go 1.27.4 build pins. With a
lock, use its named profiles and per-profile build versions. Duplicated CI
fields must agree with the lock. The generated plan job installs the exact
planning versions. Before resolving products, relship-lab verifies Cargo and rustc
from the selected native rustup toolchain. It runs the selected Go executable
with `GOTOOLCHAIN=local` and a verified `GOROOT`. Missing or mismatched tools
block planning. CMake-only projects can omit the Rust and Go metadata tools.
Native Rust/Go recipes use reviewed absolute SDK executables and complete
standard-library roots, with an explicit pinned Rust linker for both target and
native host units. Linux fetches Rust/Go dependencies into private caches
with the pinned SDK before building with network disabled. Rust builds offline;
Go uses its verified private GOMODCACHE with GOPROXY off. See the
[toolchain requirements](linux-compatibility-design.md#linux-profiles-and-native-sdks).

The official macOS CMake tool pin preserves verified internal symlinks so the
vendor-signed app/framework layout remains intact. The worker runs system
`codesign --verify --strict --deep` before configure; archive/cache checks bind
both file bytes and exact link targets under the same graph and expansion
limits. These tool-input checks do not establish a successful product build or
native platform qualification. See the
[archive policy](linux-compatibility-design.md#controlled-dependency-and-license-inputs).

Windows workers resolve `compatibility.windows.crt` as `follow-project`, `static`,
or `dynamic`. Static/dynamic selection controls the Rust/CMake recipe and all
Windows packages retain actual import inspection. Dynamic Microsoft CRT imports
need reviewed DLL and license pins in the environment's `windows_runtime` policy,
with provider sources confined to pinned SDK roots. The
[Windows CRT contract](linux-compatibility-design.md#windows-crt-selection-and-dll-delivery)
includes the exact fields and source-free `ci inspect-windows-runtime` command.
CI does not obtain redistributable bytes from System32, SysWOW64, or PATH.

This Linux CMake worker maps the GNU target to the native x86_64 runner.

```toml
# Top-level setting, before any table:
# execution-protocol = 6

[workers.linux-x64]
targets = ["linux-x86_64-gnu"]

[workers.linux-x64.runner]
runs-on = ["ubuntu-24.04"]
host = "linux-x86_64"
```

Add the corresponding profiles for each selected native host. A Linux worker
with deb/rpm also needs `[workers.NAME.runner.nfpm]` with nFPM 2.49.0 and the
reviewed executable SHA256. Protocol-6 CI provisions the engine's pinned nFPM
archive on that native Linux worker, then checks the executable against the
configured hash/version. The archive and executable have distinct hashes.
Local rehearsals use `--nfpm` or an existing supported executable.

All selected hosts need real `installs.HOST` URLs and reviewed archive hashes,
formats, and members. Protocol 6 requires unauthenticated HTTPS installation
sources so source-executing jobs receive no download credential. The generic
example.org URLs earlier in this guide are placeholders, not a working
six-platform engine distribution. Build and host the intended engine artifacts,
review their hashes/source identity, and configure those exact values before
running generated CI. The bootstrap verifies the download before execution and
checks version, source identity, and CI contract through `build-info`.

The existing `[trusted]` branch, environment, and signing-secret fields select
the protected independent sealing stage. Configure server-side environment
reviewers and branch restrictions separately. The current configuration parser
also retains the `[delivery]` table; protocol 6 does not use its token, policy,
tag, or draft settings to publish anything. Keep signing/download/delivery secret
references distinct when the retained configuration contains them.

The generated manual workflow follows this sequence:

1. Guard the exact trusted dispatch branch and require source SHA to equal the
   workflow revision. For `source.submodules = "pinned-recursive"`, explicitly
   prepare the committed module closure in source-executing jobs. Produce a
   canonical source-bound plan and display its full package/validation graph
   before sealing approval.
2. Build a credential-free candidate for every profile, then freshly rebuild the
   same source on its native host without the signing key. Every required final
   archive/runtime or deb/rpm install/check/remove task must complete. Windows
   package inspection also verifies the selected CRT import closure and exact
   app-local DLL/license bytes. Check commands and environment values use exact
   source `{project}`/`{product}`, final `{archive}`/`{binary}`, and reverified
   `{input:NAME}` contexts. Installed checks use each actual install destination;
   Linux validation mounts source/inputs read-only.
3. Start a fresh protected Linux x86_64 sealing job without checking out consumer
   source. Install only the pinned engine, collect API-bound results, verify all
   required evidence and candidate/rebuild comparisons, then load the key.
4. Upload the signed rebuilt package collection. Create no tag, draft, release,
   or publication.

The second generated workflow is manual acceptance guidance; it does not run
untrusted PR code through this new signing path. Candidate/rebuild roles share
execution rules but remain separately identified. Incomplete tasks, failed
checks, artifact corruption, wrong SDKs, or ambiguous artifacts stop sealing.
Diagnostic uploads use `always()` and retain the original failed job status;
a diagnostic packet cannot satisfy required success evidence.

The corresponding execution commands are shown for operators inspecting the
flow. `ci qualified-run` uses the matching consumer checkout and source-bound
configuration; `ci seal` uses fresh result/output paths and downloads its own
results by authenticated API identity:

```sh
relship-lab ci qualified-run --config release-ci.toml --plan plan.json \
  --profile linux-x64 --expected-source SOURCE_SHA \
  --role candidate --output candidate-attempt
# The workflow runs --role rebuild separately on a fresh native job.

relship-lab ci seal --config reviewed-release-ci.toml --plan plan.json \
  --expected-source SOURCE_SHA --run-id RUN_ID --run-attempt RUN_ATTEMPT \
  --results fresh-results --key /private/sealing-key --output sealed

relship-lab ci verify-seal --output sealed --public-key PUBLIC_KEY
```

`ci seal` requires `GITHUB_REPOSITORY` and authenticated GitHub API access from
its workflow context. It verifies repository, workflow path, dispatch/branch/SHA,
run and attempt, successful unique producer jobs, exact artifact names, and API
archive size/digest before bounded extraction. It also re-downloads the
API-bound canonical input plan. A worker-supplied provenance JSON file cannot
replace those requests. It performs static record/payload verification and runs
no consumer hook, compiler, built program, or consumer archive utility. The
key is opened after all required checks.

The signed record preserves `candidate_matches` per profile/package; verification
recomputes each comparison. A candidate/rebuild byte difference is reported
separately and retains the existing policy allowing an otherwise authorized
fresh rebuild. Only fresh rebuilt bytes enter the sealed collection. No byte
reproducibility claim follows from successful sealing. Corruption relative to a
package record, wrong source/environment, or missing required validation still
blocks the result.

The signature authenticates the sealer's checked collection and exact rebuilt
package bytes. Provenance still trusts GitHub's authenticated REST responses,
workflow protection, runner infrastructure, pinned engine, and key; REST metadata
is not cryptographic proof of execution. `ci verify-seal` needs the explicit
public key but no source checkout, SDK, build tree, compilers, credentials, or
network. The collection preserves each profile's plan, receipt, File API/ABI
evidence, and required validation/log closure under `records/`, covered by the
signed `evidence_inventory`. Verification checks the exact files, reconstructs
the canonical graph, and reparses delivered executable/DLL bytes, including
Windows ordinary/delay-import closure and licenses. It does not rerun behavior.

A generated workflow and consistent local fixtures do not establish real
six-platform acceptance. Reachable pinned engine downloads, actual native SDK
observations, required final-package checks on both Linux architectures, and a
complete hosted sealing run remain qualification requirements. Static and
dynamic CRT fixtures do not establish Windows runtime acceptance. The older
x86_64 baseline controls cannot satisfy ARM64 runtime evidence.

### Native qualification sequence

First capture actual hosted SDK candidates and build native test engines from
the same frozen, locally accepted source. The capture workflow has read-only
repository permissions, no signing key, a 40-minute job limit, and three-day
artifacts. It records SDK/tool identities and candidate Windows CRT DLL/license
paths. Capture success does not qualify a consumer or approve those candidates.
Review the observed identities before saving them in consumer configuration.

The [recorded hosted bootstrap](multilang-results.json) built and identity-checked
native test engines for all six hosts. SDK capture now passes on both macOS and
both Windows architectures. The initial Windows capture timed out while hashing
entire MSVC toolsets, including unused architectures. Capturing native tool
directories and every directory in INCLUDE, LIB, and LIBPATH completed within
the original 600-second limit. Root/phase diagnostics distinguish content
inventory from link inspection. The historical failures remain in the record;
neither the timeout nor the Linux baseline was increased.

Native consumer acceptance builds a test engine from frozen, source-identified
inputs and runs the public `ci qualified-run` candidate command. Its plan covers
CMake C on six hosts, static/dynamic Windows CRT, Linux Rust/Go, and relship's
own six-host packages. This source bootstrap permits package/runtime acceptance
before an engine distribution exists. It does not exercise controlled HTTPS
installation, protected rebuild/sealing, or publication. Those paths still need
their actual inputs and separate hosted acceptance.

The first hosted capture uses these explicit runner labels, listed in the
[GitHub-hosted runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners):

| Native host | Runner | Required consumer acceptance |
| --- | --- | --- |
| Linux x86_64 | `ubuntu-24.04` | CMake C, Rust, and pure Go; final tar.gz/ZIP checks in pinned glibc 2.17/2.31/2.39 userspaces; rpm install/check/remove in 2.17 and deb in 2.31/2.39 |
| Linux ARM64 | `ubuntu-24.04-arm` | The same checks with independently pinned ARM64 environments and native execution |
| macOS x86_64 | `macos-15-intel` | CMake C; final tar.gz/ZIP checks with reviewed native SDK/tool identities |
| macOS ARM64 | `macos-15` | CMake C; final tar.gz/ZIP checks with reviewed native SDK/tool identities |
| Windows x86_64 | `windows-2022` | CMake C with separate static/dynamic CRT plans; final ZIP checks, app-local DLL/license closure, and execution from the extracted package |
| Windows ARM64 | `windows-11-vs2026-arm` | The same CRT and package checks on a native ARM64 worker |

Runner labels select hosts; Linux consumer builds still use the pinned glibc
2.17 build profiles. A newer runner does not raise the consumer baseline.
Native C/Rust SDK capture does not supply a reviewed native Go SDK; Go 1.27.4
must be captured separately before macOS/Windows Go qualification. Linux Go
uses the existing pinned tool inputs.

The kit's maintained checks include a small native Windows job for source-path
identity, metadata planning, and initialization regressions. Ordinary and verbatim
Windows paths use one lexical identity check; symlink aliases and source escapes
remain invalid. This fast job does not replace package or six-platform acceptance.

Consumer CI also needs reachable controlled HTTPS engine downloads with exact
SHA256 values. Temporary Actions artifacts provide review evidence and do not
satisfy that installation contract. After these inputs are ready, generate the
candidate/rebuild workflow and run every required package task. Finish with a
fresh protected sealing job and source-free collection verification. A failed
matrix row remains failed; preserve its first useful logs and diagnose it
without changing the baseline or substituting an unreviewed toolchain.

## Generate and review

```sh
relship-lab ci generate
relship-lab ci check
```

CI paths are relative to `--project`, which defaults to the current Git root.
The default configuration is `release-ci.toml` and the output root is `.github`.
Generation writes managed workflows, bootstrap scripts and a content manifest.
It does not contact GitHub. Existing changed files require an explicit
`--force`; inspect the resulting diff before committing generated files.
`ci check` reads the same profile and reports drift without changing files.

Commit the reviewed profile, generated files, `release.toml`, public trust
policy and all source inputs. Private keys and token values stay outside Git.
Never configure workflow signing material from a downloaded worker result.

The PR workflow receives no credentials, including installation credentials.
An installation profile requiring authentication causes its isolated guard
to fail before checkout. Use an unauthenticated engine source for PR checks;
authenticated sources remain available to approved manual release runs.
Untrusted PR execution must use eligible hosted runners. Unsupported or self-hosted PR profiles
fail before running contribution code on a potentially persistent privileged
host.

The release workflow runs manually from the configured trusted branch and
uses its exact workflow revision as the consumer source. It does not accept
an arbitrary PR or ancestor commit as approved release input. Configure the
named GitHub environments with required reviewers and trusted-branch
restrictions before enabling privileged runs. Generated YAML references those
environments; it cannot establish their server-side protection settings.

## Execution and trust for protocols 3/4/5

The coordinator creates one source-bound plan and one canonical CI schedule.
`ci schedule` binds the config digest, plan, source commit, engine identity and
complete unit-to-profile mapping. Each `ci run-job` reconstructs that mapping
from its explicit trusted configuration before executing its static role.
Upstream job output cannot choose a runner, environment or secret reference.

Ordinary workers export candidates. Protected rebuild jobs import the selected
candidate, build the exact approved source afresh, run its hooks and checks,
and sign completed units. These jobs execute source code; they are not services
that merely sign supplied files. Missing, duplicate, wrong-source or invalidly
signed results stop the policy merge. Failed or incomplete builds do not enter
draft delivery.

Protocols 4 and 5 map build indices to workers and carry all packages belonging to
those builds. Trusted rebuilds compare the complete candidate package set for
that worker. Merge requires every planned build and package. Local recovery can
reuse checked payloads and completed packages without rerunning completed builds.

For protocols 3/4/5, stages that validate plans, collections, or uploads use the
exact consumer checkout and Git. Protocol 6 has the source-free sealing path
described above. The protocols 3–5 delivery job consumes the complete authorized collection,
uses only its delivery credential, and ends with a draft and remote byte checks.
Publishing the draft remains a manual operation.

## Save and restore delivery state for protocols 3–5

The generated flow saves delivery state after the publisher exits when the
runner and backup step remain available. A state packet contains the original
collection and upload attempt, including its plan, receipt and complete upload
snapshot. It excludes source checkouts, signing keys and token values.

The local transport commands are:

```sh
relship-lab ci pack-state \
  --config release-ci.toml \
  --collection target/release-kit/collection \
  --attempt target/release-kit/github-attempt \
  --run-id 123 --run-attempt 1 \
  --output target/release-kit/state.tar

relship-lab ci restore-state \
  --config release-ci.toml \
  --archive target/release-kit/state.tar \
  --run-id 123 --run-attempt 1 \
  --old-writer-stopped \
  --output target/release-kit/restored
```

Restore selects an exact run and attempt, verifies every transported file,
recreates private directories and retains the original collection identity.
Protocol 4/5 packets also preserve the validated payload executable modes and
recheck them after restoration; unknown mode entries and links are rejected.
It does not select the latest artifact. The operator must first establish
that the old writer has stopped. A local advisory lock does not serialize
copies on different hosts; workflow concurrency also serializes the same
repository/tag delivery window.

Resume uses the restored `collection/` and `attempt/`, the same engine/source
identity and the reviewed current policy. Rebuilding a new collection does
not recreate the identity bound to an older upload attempt. A missing committed
upload snapshot cannot be reconstructed after a remote intent.

If a runner disappears before uploading its state packet, automatic recovery
is unavailable. Inspect the retained GitHub objects and recover with explicit
operator decisions. An empty attempt cannot take over an existing same-tag
release. This adapter has no remote transaction journal and does not promise
recovery from arbitrary runner loss.

## Acceptance boundaries

The [hosted Linux comparison](linux-compatibility-results.json) builds the same
source with Rust 1.96.0 on Ubuntu 22.04 and 24.04. Each runner uses relship-lab to
produce tar.gz and ZIP, then runs the extracted bytes in pinned userspaces.
The highest required numeric GLIBC symbol version is GLIBC_2.34 in the
Ubuntu 22.04 build, which passes the selected CLI checks on Ubuntu 22.04 and
24.04. The Ubuntu 24.04 build requires GLIBC_2.39
and fails to start on Ubuntu 22.04. Both fail on the tested glibc 2.31 images.
The first Ubuntu 22.04 attempt stopped in the experiment's Python hash helper;
the corrected run retains Python 3.10 and passes both build jobs and comparison.

These are source-built engine and self-package observations. They do not cover
the generated HTTPS installer, protected signing/delivery jobs or a complete
hosted release flow. Container probes share the runner kernel. The experiment
records older-userspace failures without treating them as a failed build, so
its green status must be read alongside the compatibility matrix.

The [CI foundation results](ci-results.json) cover generation, actionlint, pinned
installation and key isolation at their recorded source. The
[catalog acceptance](catalog-results.json) separately covers controlled ARM32 and
x86-32 execution and 66-package aggregation. It did not run a generated hosted
workflow. Runtime records retain compiler, emulator and rootfs identities and
distinguish emulation from native observations. A complete hosted Actions release
run remains pending.

The [protocol 4 local follow-up](platform-results.json) runs one source commit and
plan through four actual `ci run-job` profiles: macOS ARM64, macOS x64 under
Rosetta, Linux ARM64 in a VM and Linux x64 under amd64 emulation. Eight unsigned
builds and eight fresh trusted rebuilds produce 26 packages. Candidate transport,
digest comparison, signatures, canonical schedule reconstruction and complete
merge all pass. A forged but internally consistent schedule, wrong nFPM hashes
and a transported artifact mutation are rejected before their protected stages.

The Go fixtures use transparent launchers for private caches. Signed payload
records bind those launchers; separate provenance records contain the actual
SDK executable hashes. Rust/Go profiles enforce version and host, while nFPM
also has an explicit executable SHA pin. Offline checks run with build tools
absent from PATH, with SDKs still installed in hosts or base images.

The same 26-package CI collection also passes local publisher state transport.
An in-process FakeApi accepts an upload and loses its response, leaving a pending
intent. The installed CLI packs the stopped attempt and original collection,
then restores all recorded bytes and the eight executable payload modes. Resume
recognizes the accepted asset and completes 27 unique assets without duplicating
the draft or upload. Verification downloads and hashes all 27 unique mock assets
without writes. Wrong origin, missing old-writer confirmation, payload corruption
and changed executable mode all reject restoration without leaving output.
These observations cover local FakeApi behavior, not GitHub requests.

Local generation, actionlint, native bootstrap tests, Rust/Go CLI execution and
state transport checks provide separate evidence. A real Actions run additionally
requires reachable pinned engine URLs, the target repository and configured
environments/secrets. Neither installed Rust target libraries nor generated
runner mappings establish platform qualification. Native Linux and Windows
behavior must be exercised in their corresponding environments before it is
reported as accepted.

## This repository's maintenance checks

The repository CI is a maintenance gate, not evidence that a generated consumer
workflow ran. Each job has a separate acceptance boundary:

- `repository-checks` validates YAML/TOML/JSON hygiene and repository metadata,
  runs the Python tests for the Linux release scripts and checks the workflow
  files with actionlint on pinned Python and Go runtimes.
- `rust-engine` uses Rust 1.96.0 for formatting, clippy, the complete locked test
  suite, and `tests/release_ci_e2e.rs`. That test copies the real
  `fixtures/sparrow` contract, commits it to a disposable repository, clones that
  repository, and drives `relship plan`, `rehearse`, and `verify` through the
  stable binary. This job also tests the Linux packaging helper.
- `linux-self-distribution` runs only on manual dispatch. It builds and checks
  tar.gz, deb and rpm on separate ARM64 and x86_64 runners. The job summary
  lists each checked candidate and its checksum. The downloaded artifact
  includes an offline [package inventory](distribution.md). The
  [Linux guide](linux-self-release.md#rehearse-on-hosted-linux-workers)
  describes how to verify the two downloaded sets against a clean checkout.
- `windows-native-subset` runs only the explicitly named native Windows unit,
  planning and multilang initialization tests. It is not a full Windows package
  or CRT qualification.

A GitHub-hosted job begins from the commit checkout. A dirty developer checkout
does not simulate that boundary, and the local fresh-clone test covers only the
fixture contract. Hosted generated release jobs, protected environments, remote
uploads, Windows ARM64 qualification and the six-platform protocol 6 acceptance
matrix remain separate requirements.
