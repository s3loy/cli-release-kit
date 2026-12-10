# Engineering quality gates

This page defines the engineering evidence needed before a change can raise the
quality score. It is separate from the product-maturity score in
[maturity](maturity.md): product maturity measures whether the supported journey
is complete, while this page measures implementation confidence.

## Required gates

For changes to the stable `relship` path:

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 scripts/check_repository.py --require-tracked
pre-commit run --all-files
```

Also run the focused fresh-clone or consumer acceptance test for the changed
contract. The result must identify the exact commit, host, target, toolchain,
command, exit code, and evidence path.

A quality claim is rejected when:

- the source tree differs from the stated commit;
- generated files or ignored local inputs are required;
- a passed test does not exercise the user-facing entry point;
- a failure case has no assertion for the absence of successful output;
- a local record is presented as hosted CI;
- a platform is claimed from a matrix definition without an actual run; or
- release artifacts are not downloaded and checked from the hosted run.

## Scorecard

The engineering score uses fixed weights. Current audit state is commit
`59613faa` plus the documentation/release-workflow changes in review, before
final integration and hosted evidence.

| Dimension | Weight | 9/10 requirement | Current evidence | Score |
| --- | ---: | --- | --- | ---: |
| Source-bound correctness | 20% | Plans, receipts, archive members, modes, hashes, and engine identity are strictly checked; historical records cannot masquerade as current evidence. | Strong schema-1 source binding, strict records, archive validation, and offline verification tests are present. Current-source reruns are not attached. | 8 |
| Failure semantics | 15% | Every rejection path is explicit, actionable, tested, and leaves no false success selection. | Tests cover tampering, extra files, wrong modes, dirty source, missing inputs, skipped runtime, and source changes. The integrated failure matrix is not yet published. | 8 |
| Portability | 15% | Each claimed host and target has a real build and runtime acceptance run, with platform-specific failure behavior tested. | macOS ARM64 and Linux ARM64 have evidence; Windows has a subset; other claimed combinations remain unqualified. | 6 |
| Reproducibility | 10% | Fresh clone, pinned toolchain, locked dependencies, repeated archive comparison, and recorded source/tool hashes work without local state. | Toolchain and dependencies are pinned, repository/package checks exist, and offline verify is covered. No current hosted fresh-clone run is available. | 7 |
| CLI behavior and UX | 10% | Stable help, quickstart, doctor recovery guidance, next-step hints, and experimental isolation agree with the binary. | The stable path is documented and first-use tests exist. The final `relship` / `relship-lab` split and help-output evidence are still pending integration. | 6 |
| Compatibility | 10% | Schema, protocol, saved-record, alias, deprecation, and migration behavior has direct tests and clear rejection. | Compatibility rules are strict and documented; migration and legacy alias behavior have coverage. Released-history evidence does not exist yet. | 8 |
| Security and supply chain | 10% | Least privilege, immutable dependencies/actions, advisory handling, secret isolation, and artifact verification are exercised. | SECURITY, Dependabot, pinned Actions, dependency pins, repository checks, and checksum validation are present. No current advisory/SBOM run is recorded. | 7 |
| Observability | 5% | Failures retain enough logs and structured state to diagnose without rerunning blindly. | Plans, receipts, command logs, report files, and `status` exist. Current-user failure-report ergonomics need final integration verification. | 7 |
| Maintainability | 5% | Modules have narrow ownership, shared invariants are centralized, and tests target public contracts rather than implementation trivia. | The source is organized around planning, execution, archive, source, and verification concerns with a large contract test suite. This audit did not complete an independent architecture review. | 7 |
| Release engineering | 10% | Hosted CI and a hosted artifact run prove the exact release commit, archives, hashes, provenance fields, and consumer instructions. | Release workflow logic is hardened in review, and a local macOS archive assembly/extraction check passed. No hosted run or downloaded-artifact acceptance exists for the current commit. | 6 |

Weighted engineering score: **7.8 / 10** (hard-capped at 8.0 until a current
hosted CI result exists).

## What 9/10 would require

- Integrated stable/experimental entry points with matching help and tests.
- A green hosted matrix for every claimed platform and a recorded Windows
  qualification boundary.
- Fresh-clone stable-path E2E on every claimed real-consumer host.
- A hosted release-artifact run with downloaded archives, checksum verification,
  binary execution, and `BUILD-INFO.txt` review.
- Current failure proof, dependency advisory review, and evidence updates bound
  to the release commit.
- No unsupported claim left in README, help, status, or release notes.

The final integration report must provide those results. Workflow definitions,
local test runs, and this rubric do not substitute for them.
