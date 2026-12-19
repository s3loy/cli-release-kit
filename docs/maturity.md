# Product maturity scorecard

This scorecard measures whether a new user can understand, install, exercise,
verify, upgrade, and troubleshoot the supported product without relying on
maintainer knowledge. It is an evidence audit, not a feature-count score and not
a release badge.

## Scoring rules

Each dimension is scored from 0 to 10 for the repository state under review.
Ten dimensions carry fixed weights:

| Dimension | Weight |
| --- | ---: |
| Installation and fresh checkout | 15% |
| Stable entry and command boundary | 15% |
| Support matrix and compatibility | 10% |
| Real consumers and fresh-clone E2E | 15% |
| Failure proof | 10% |
| Cross-platform CI | 10% |
| Release artifacts | 10% |
| Versioning, changelog, and migration | 5% |
| Security and supply chain | 5% |
| Unsupported scope and reporting | 5% |

A dimension scores 9 when its stated requirement is backed by current-source
evidence and has no known release-blocking ambiguity. A 10 is reserved for
independently reproduced evidence or a stronger external trust boundary. The
overall score is the weighted average. The product reaches 9/10 only when:

- the weighted score is at least 9.0;
- installation, stable entry, real-consumer E2E, and release artifacts each
  score at least 8; and
- no documented supported cell is based only on workflow existence, a local
  fixture, or an older source identity.

A high test count alone cannot raise this score.

## Audit state

The [integration assessment](integration-results.json) covers only commit
`26697bf9e9f220ff9b19f5b923d1e7089c9e1864` and its declared 0.1 pre-release
scope. That source install included three binaries. The current install
provides only `relship` and `relship-lab`. The [December 19 candidate
checks](candidate-results.json) cover the two-command install, self-test,
`git-cliff 2.14.2` on three targets and six Linux packages from a
working-tree snapshot. Linux x86_64 used emulation.
The score below stays historical until hosted CI and downloaded artifacts
are assessed at a reviewed release commit.

The audit included a macOS ARM64 `git-cliff 2.14.2` consumer run and hosted
repository, security and fuzz workflows. Reviewers downloaded Linux, macOS
and Windows archives and verified their checksums, contents and hashes.
They also verified the binary versions on macOS.

## Historical score for `26697bf`

| Dimension | 9/10 requirement | Evidence at `26697bf` | Score |
| --- | --- | --- | ---: |
| Installation and fresh checkout | One supported acquisition path works from a clean environment with pinned inputs, exact version output, and a documented upgrade. | At `26697bf`, `cargo install --locked --path .` installed `relship`, `relship-lab` and the former compatibility binary. The stable quickstart and a real consumer passed. Source installation was the only supported acquisition method. | 9 |
| Stable entry and command boundary | One stable `relship` entry; experimental behavior is isolated behind `relship-lab`; help, README, compatibility, and tests agree. | `relship --help` exposes only six stable commands and rejects experimental invocations with a lab hint. `relship-lab` exposes the experimental surface. CLI-surface and quickstart tests pass. | 9 |
| Support matrix and compatibility | Every supported host, target, schema, and saved-record path has a current evidence link and explicit downgrade/rejection behavior. | The support matrix covered macOS ARM64 and Linux x86_64 fixture paths. Linux ARM64 consumer evidence remained historical. Schema and protocol rules remained strict. | 9 |
| Real consumers and fresh-clone E2E | At least one maintained real consumer completes plan, build, runtime checks, and offline verify. Each additional fixture-qualified host has a current fresh-clone fixture E2E and is labeled as fixture-only. | `git-cliff 2.14.2` passed on macOS ARM64 with a verified archive. The hosted Linux x86_64 suite passed the fresh-clone stable and workspace fixture E2E. Linux x86_64 coverage was limited to fixtures. Two older Linux ARM64 real-consumer records remained historical. | 9 |
| Failure proof | Tampering, extra files, bad modes, dirty source, missing inputs, skipped runtime, and incompatible records have direct tests and user-visible outcomes. | The full test suite and hosted Linux run exercised the failure matrix, including tampered and extra archive entries, wrong modes, dirty source, missing inputs, skipped runtime, and incompatible plans. | 9 |
| Cross-platform CI | Actual hosted runs pass every claimed platform with exact command results; unqualified runtime combinations are not advertised. | Main CI, security, fuzz, and release workflows passed at the evidence commit. Windows remains explicitly a test subset, not a stable runtime claim. | 9 |
| Release artifacts | A hosted workflow produces self-describing, checksummed archives with both product binaries, documentation, provenance, content checks, and consumer instructions. | The hosted release run produced three archives plus `SHA256SUMS`. The artifacts were downloaded; per-archive checksums, complete member sets, provenance fields, and macOS `relship`/`relship-lab` versions were verified. | 9 |
| Versioning, changelog, and migration | Versioned release notes map source, artifacts, compatibility changes, migrations, and deprecations without ambiguity. | Changelog, compatibility matrix, deprecation policy, artifact identity, and the release checklist already exist for the pre-release. No public tag or release has been created, which remains an explicit publication decision rather than a documentation gap. | 9 |
| Security and supply chain | Private reporting, dependency update coverage, immutable Actions, least privilege, release provenance, secret handling, and advisory review are verified. | RustSec audits for product and fuzz lockfiles pass, Dependabot has zero open alerts, 23 Action references are immutable, permissions are read-only, and fuzz/security workflows pass. | 9 |
| Unsupported scope and reporting | Non-goals, unsupported platforms and formats, failure-report evidence, and safety boundaries are easy to find and consistent across docs. | Status, support, quality, roadmap, issue templates, README, and release artifacts agree on the stable/experimental/unavailable boundary. | 9 |

All ten dimensions scored 9. The weighted score for `26697bf` was **9.0 / 10**.

## 9/10 boundary

The 9/10 result covered integration, consumer testing, hosted CI, security,
fuzzing and downloaded artifacts at `26697bf` for the declared 0.1 scope.
The following items need separate decisions or evidence.

- a tag, GitHub Release, crate publication, or production distribution;
- a stable Windows runtime claim;
- hosted Linux consumer checks for the chosen release commit;
- promotion of schemas 2–5, workers, native packages, CI generation, or GitHub
  delivery into the supported surface; or
- a production signing, attestation, hermetic-sandbox, or response-time SLA.

Those remain separate product decisions and must not be inferred from the score.
