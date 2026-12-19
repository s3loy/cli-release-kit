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
cargo test --locked --example linux_release
python3 -B -m unittest discover -s tests -p 'test_*.py'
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

## Historical scorecard for `26697bf`

The [integration assessment](integration-results.json) covers only commit
`26697bf9e9f220ff9b19f5b923d1e7089c9e1864`. The current source has yet to
be scored. Read every result in this table as an observation at that commit.

| Dimension | Weight | 9/10 requirement | Evidence at `26697bf` | Score |
| --- | ---: | --- | --- | ---: |
| Source-bound correctness | 20% | Plans, receipts, archive members, modes, hashes and engine identity are strictly checked. Historical records cannot masquerade as current evidence. | The git-cliff acceptance and hosted Linux suite passed. Strict source, archive, receipt and tamper checks passed. | 9 |
| Failure semantics | 15% | Every rejection path is explicit, actionable, tested, and leaves no false success selection. | The complete suite passed with tampered, extra, wrong-mode, dirty-source, missing-input, build-only and incompatible-record cases. | 9 |
| Portability | 15% | Each claimed host and target has a real build and runtime acceptance run, with product-specific failure behavior tested. | macOS ARM64 had real-consumer evidence. Linux x86_64 had hosted fresh-clone fixture evidence. Windows and historical Linux ARM64 remained unqualified for stable runtime support. | 9 |
| Reproducibility | 10% | Fresh clone, pinned toolchain, locked dependencies, repeated archive comparison, and recorded source/tool hashes work without local state. | Toolchain and dependencies are pinned; fresh-clone E2E passes; hosted artifacts contain binary and lockfile hashes and verify from downloaded bytes. | 9 |
| CLI behavior and UX | 10% | Stable help, quickstart, doctor recovery guidance, next-step hints, and experimental isolation agree with the binary. | Stable/lab help, rejection hints, doctor recovery, and quickstart tests pass against the installed binaries. | 9 |
| Compatibility | 10% | Schema, protocol, saved-record, alias, deprecation, and migration behavior has direct tests and clear rejection. | The compatibility matrix and strict reader/migration tests pass; unsupported versions fail closed. | 9 |
| Security and supply chain | 10% | Least privilege, immutable dependencies/actions, advisory handling, secret isolation, and artifact verification are exercised. | RustSec product/fuzz audits pass, Dependabot alerts are zero, Action SHAs are pinned, and release/security workflows are green. | 9 |
| Observability | 5% | Failures retain enough logs and structured state to diagnose without rerunning blindly. | Plans, receipts, command logs, status snapshots, quality reports, and release provenance are exercised by tests and hosted jobs. | 9 |
| Maintainability | 5% | Modules have narrow ownership, shared invariants are centralized, and tests target public contracts rather than implementation trivia. | Two god modules were split into bounded domain files; architecture, line-count, unsafe, panic-like, and oversized-file baselines enforce the new boundary. | 9 |
| Release engineering | 10% | Hosted CI and a hosted artifact run prove the exact release commit, archives, hashes, provenance fields, and consumer instructions. | Hosted main/security/fuzz/release runs passed at the evidence commit. All three artifacts were downloaded, checksum-verified, inspected, and macOS binaries were executed. | 9 |

The weighted engineering score for `26697bf` was **9.0 / 10**.

## 9/10 boundary

The score reflects the integrated source, fuzz/quality gates, dependency
audits, hosted workflows, downloaded artifacts and consumer tests at `26697bf`.
It does not turn experimental behavior into supported behavior, qualify Windows
for stable runtime use, or authorize publication.

Any future release must regenerate the evidence at its exact source commit.
