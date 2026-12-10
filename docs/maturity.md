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

This audit covers repository commit `59613faa` plus the documentation and
release-workflow changes in the current review. It runs before the final
four-agent integration and hosted release evidence. The dated JSON records in
`docs/` remain bound to the source identities they name; they do not
automatically qualify this source state.

## Current score

| Dimension | 9/10 requirement | Current evidence | Score |
| --- | --- | --- | ---: |
| Installation and fresh checkout | One supported acquisition path works from a clean environment with pinned inputs, exact version output, and a documented upgrade. | README provides a source install and quickstart. Cargo metadata, lockfile, toolchain, and repository checks exist. No published distribution or current fresh-install artifact run is recorded, and source installation remains the only supported path. | 5 |
| Stable entry and command boundary | One stable `relship` entry; experimental behavior is isolated behind `relship-lab`; help, README, compatibility, and tests agree. | The stable path is documented, but the current binary still exposes broad experimental surfaces and the final `relship-lab` integration is not yet evidenced. | 4 |
| Support matrix and compatibility | Every supported host, target, schema, and saved-record path has a current evidence link and explicit downgrade/rejection behavior. | The support document now names qualified macOS ARM64 and Linux ARM64 evidence and marks other hosts unqualified. Schema and protocol rules are documented. The matrix is based on older source records and lacks current-source reruns. | 7 |
| Real consumers and fresh-clone E2E | Multiple maintained real CLIs complete plan, build, package, runtime checks, and offline verify from a fresh clone on each claimed stable host. | Two real Rust CLIs have strong Linux ARM64 evidence, including failure rejection and offline verification. A workspace fixture E2E exists. Coverage remains one claimed real-consumer host and does not establish macOS consumers or dependency diversity. | 6 |
| Failure proof | Tampering, extra files, bad modes, dirty source, missing inputs, skipped runtime, and incompatible records have direct tests and user-visible outcomes on the supported path. | The engine tests and recorded evidence exercise tampered archives, extra files, build-only results, dirty/source identity changes, and questionable archive members. The final integrated failure matrix has not been rerun and exposed as current release evidence. | 8 |
| Cross-platform CI | Actual hosted runs pass every claimed platform with exact command results, not merely workflow definitions or native subsets. | CI defines repository, Rust, Windows-subset, and legacy-package jobs; release artifacts target three operating systems. No current hosted run result is recorded in the repository or available through this audit. | 6 |
| Release artifacts | A hosted workflow produces self-describing, checksummed archives with binary, documentation, provenance, content checks, and consumer instructions. | The workflow now assembles the required files, verifies archive content and hashes, and emits artifact instructions and a combined manifest. A local macOS rehearsal of the assembly and extraction checks passed. No hosted artifact run has exercised the result, and artifacts are not supported releases. | 7 |
| Versioning, changelog, and migration | Versioned release notes map source, artifacts, compatibility changes, migrations, and deprecations without ambiguity. | Changelog, compatibility matrix, and deprecation policy exist. There is no completed release history, tag-to-artifact run, or exercised migration for a released version. | 7 |
| Security and supply chain | Private reporting, dependency update coverage, immutable Actions, least privilege, release provenance, and secret handling are documented and verified. | SECURITY, Dependabot, pinned Action SHAs, read-only release permissions, dependency pinning, and checksum verification are present. No current advisory audit, SBOM, hosted secret/permission run, or response exercise is recorded; no publication SLA is claimed. | 6 |
| Unsupported scope and reporting | Non-goals, unsupported platforms and formats, failure-report evidence, and safety boundaries are easy to find and consistent across docs. | Status, support, compatibility, and issue templates make the exclusions and reporting path explicit. Consistency still needs a final cross-document link and command check after integration. | 8 |

Weighted score: **6.1 / 10**.

Points: `(5×15 + 4×15 + 7×10 + 6×15 + 8×10 + 6×10 + 7×10 + 7×5 + 6×5 + 8×5) / 100 = 6.10`.

## Distance to 9/10

The current gap is **2.9 points**. The largest deficits are structural:

1. Integrate and verify the `relship` / `relship-lab` command split.
2. Record a current-source fresh-install and fresh-clone path instead of relying
   on a source tree that happens to work locally.
3. Run the stable path on every claimed host and attach the actual hosted CI
   results.
4. Produce and consume release artifacts from a hosted run, including checksum,
   `BUILD-INFO.txt`, archive contents, and binary smoke evidence.
5. Re-run the failure proof against the integrated source and publish the exact
   command/result matrix.
6. Add an advisory/SBOM or equivalent supply-chain review without claiming a
   production trust chain.

Until those items exist, the correct product statement is “narrow pre-release
with a documented local path,” not “9/10 release-ready product.” The final
integration review must either preserve this score or attach new evidence for
each changed dimension.
