# 0003: Own the release engine and consumer experience

Status: Accepted (2026-10-19; s3 explicitly confirmed the independent engine goal)

The 2026-12-12 [removal decision](../../CHANGELOG.md#removed) supersedes the
instructions below to keep the Python prototype, its integration paths and
the compatibility executable. Only `relship` and `relship-lab` ship. The
[compatibility guide](../compatibility.md) explains the identifiers in saved
records. The independent engine and evidence requirements remain in force.

## Context

The installable Python prototype provides useful acceptance checks and real
consumer rehearsals, but delegates release planning and build orchestration to
cargo-dist. Requiring consumers to maintain dist, nFPM and kit contracts leaves
too much repeated work. The accepted product goal is a usable, independent,
open-source release engine that projects can adopt for their complete release
process, including capabilities found in commercial release tooling.

## Decision

The kit owns release planning, execution state, artifact identity, worker-result
merging, publication control and verification of delivered artifacts. It also
owns the consumer experience from initialization and local rehearsal through CI
and distribution-channel updates. These are product responsibilities; the
current Python implementation does not yet provide this engine.

Reuse compilers, platform SDKs, archive/crypto libraries and package-format tools
where they solve the underlying problem. In particular, nFPM can remain a format
backend. Reuse does not delegate the kit's graph, version/target decisions,
artifact inventory or success criteria to another release controller. Do not
implement cryptographic primitives or package binary formats merely to claim
independence. Public upstream feature documentation informs requirements;
proprietary implementations are not a source-code dependency.

This partially supersedes [ADR 0001](0001-mature-tools-and-consumer-boundary.md)
and [ADR 0002](0002-consumer-entry-and-rehearsal-contract.md): their prohibitions
on a kit-owned graph, archives and release controller, and their delegation of
release facts to native dist configuration, describe the legacy prototype only.
Their original rationale and evidence remain historical records. Credential
isolation, exact artifact sets, independent product checks and honest coverage
reporting continue to apply.

## Product acceptance and implementation order

1. **Independent local engine.** A Rust CLI fixture without cargo-dist installed
   or configured must go from one consumer contract to an explicit kit-owned
   plan, locked Cargo build, generated resources, archives, SHA256 and independent
   content/runtime checks. Version, selected binaries, targets, input identity,
   dependencies and output names must be visible before execution. A saved
   successful result must support offline verification without rebuilding.
   Missing/extra resources, unsafe members, failed commands and altered bytes
   must fail without exposing a successful artifact selection.
2. **Durable preparation across workers.** Prepare a reviewable release, transfer
   worker results and merge only matching source/configuration/tool identities.
   Duplicate or conflicting results must be rejected. Continuing after an
   interruption must verify saved inputs/results and avoid repeating completed
   work unnecessarily. Local state and cross-machine transfer need explicit,
   separately reviewed contracts; a shared network database is not assumed.
3. **Delivery from the approved artifact set.** GitHub Releases, the project's
   Homebrew tap and signed APT/DNF/pacman repositories consume the same verified
   artifacts. Exercise installation, upgrade and recovery against local test
   repositories. Publication retries must distinguish missing, identical and
   conflicting remote objects, including an upload accepted before a client
   timeout. Download and verify delivered bytes before declaring delivery
   verified. Do not promise atomic transactions across independent services.
4. **Routine project operation.** Provide reviewable CI generation, PR/branch
   rehearsals, automatic version/release proposals, changelogs, checksums,
   dependency notices/SBOM and signing/provenance integration. Privileged release
   operations must use an explicit permission boundary. Hosted execution and
   signing identity require their own actual evidence.

Rust CLI projects are the first supported consumers. Retain ddup's eight target
triples: Windows MSVC x64/ARM64, macOS x64/ARM64 and Linux GNU/musl x64/ARM64.
One working host does not certify the other seven targets. A product milestone
is complete only when its documented positive and negative gates pass; a plan,
workflow file or feature list alone is not completion evidence.

## Runtime and consumer entry

Use Rust for the independent engine and distribute standalone executables. Python
would minimize migration work, but distributing its interpreter and libarchive
would retain a separate runtime burden on every supported platform. Compilers,
SDKs, nFPM and installation-test environments remain task prerequisites. Preserve
the Python implementation until equivalent consumer checks pass.

Use a versioned `release.toml` as the new consumer entry. Cargo metadata supplies
package versions and workspace/bin relationships. The kit owns target policy,
resource mappings, output identity and checks. Backend configuration is generated
from its plan as those backends become supported. Extending the Python pyproject
table would mix packaging terminology and incompatible controller semantics;
silently reinterpreting the existing schema would break consumers.

These choices were accepted on 2026-10-19. The first local plan/build/archive/
offline-verify contract was subsequently accepted in the same conversation.
Its schemas, boundaries, commands and acceptance gates belong in the
[engine implementation reference](../engine.md), rather than separate ADRs.
On 2026-10-28 s3 requested fewer ADRs; this document consolidates the uncommitted
runtime and consumer-entry drafts (0004/0005). Their numbers remain retired.
The first-increment draft (0006) moved to the implementation reference.

## Migration and remaining decisions

Keep the Python prototype, its tested overlays and evidence as a legacy path and
independent verification reference. Reuse content/path checks, bounded command
execution, cohort checks and real workspace/system-library product tests. Do
not relabel existing cargo-dist rehearsals as new-engine evidence or silently
reinterpret the existing schema-1 consumer contract.

Start with the tiny fixture, migrate the two external workspace/system-library
consumers, then adopt the engine in ddup at a fixed reviewed revision. Preserve
ddup's old controller until equivalent acceptance passes. Keep the legacy public
command and schema semantics. The foundation uses an explicitly named engine
command so installing it cannot silently replace the Python entry.
Durable state, worker-transfer trust, package readers and production publication
require later decisions when their implementation begins. Those contracts are
not implied by a local receipt.

Continue atomic signed local commits. Do not create a remote, push, tag, publish
or dispatch hosted workflows under the current authorization.

## Accepted consumer compatibility amendment (2026-10-29)

s3 explicitly accepted both extensions and requested native git-cliff/xh
rehearsal and offline verification on 2026-10-29.

The real consumers expose two foundation restrictions. xh v0.26.2 tracks two
unused dangling asset symlinks; the current whole-tree snapshot rejects them.
git-cliff v2.14.2 ships two generators which accept OUT_DIR and generate resources
but have no version command. Deleting those upstream assets/binaries or adding
wrappers would change the product being tested. Keeping the restrictions would
leave these consumers unsupported.

Permit tracked symlink entries only as opaque source identity records,
hashing their link text against the Git blob without following them. Declared
manifest, asset, hook and Cargo metadata entrypoint paths reject symlink components;
archives continue to accept only regular files. Submodules remain unsupported.

Add optional `version-binaries` to select the binaries with a version
interface. Omission retains the current all-binary check. An explicit selection
must be nonempty, unique, include the primary binary and be a subset of shipped
binaries. Omitting a shipped helper from this selection requires product checks;
git-cliff's checks execute both archived generators and inspect their outputs.
No skipped runtime attempt becomes verified. Optional absent fields preserve
existing plan identity encodings; old engines reject the new configuration field.

These are bounded consumer/input contract changes under the accepted migration.
Acceptance must cover changed link text, rejection of symlinks as actual inputs,
invalid version selections, failing helper checks, default all-binary behavior,
and both real consumers without upstream Rust/lockfile edits. Keep all legacy
integration paths; no publication or hosted execution is authorized by this change.

Implementation and verification: [engine reference](../engine.md),
[30 local Rust tests and native consumer evidence](../engine-consumer-results.json).
Both consumers passed with the final engine on GNU Linux ARM64; this does not
qualify other targets, native package backends or delivery channels.

## References

- [GoReleaser split/merge](https://goreleaser.com/customization/general/partial/)
  and [prebuilt inputs](https://goreleaser.com/customization/builds/builders/prebuilt/)
  illustrate preparing a release across workers.
- [GoReleaser verification](https://goreleaser.com/customization/verify/) describes
  checking downloaded release assets. The kit must additionally document exactly
  which delivery and installation paths it has exercised.
- [GoReleaser license](https://github.com/goreleaser/goreleaser/blob/main/LICENSE.md)
  and [Pro terms](https://goreleaser.com/resources/eula/) have different scopes.
  Retain upstream notices and the README's attribution/license requirements.
