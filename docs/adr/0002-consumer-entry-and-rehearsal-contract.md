# 0002: Consumer entry and rehearsal contract

Status: Accepted (2026-10-19; s3 explicitly approved the CLI and TOML contract)

[ADR 0003](0003-independent-release-engine.md) superseded release ownership.
As of 2026-12-12 the Python CLI and its configuration are
[retired](../../CHANGELOG.md#removed). This decision records their historical
behavior. The current Rust schema-1 contract is documented in the
[engine reference](../engine.md). Safety and acceptance requirements still apply.

## Context

The three external consumer tests exposed missing reusable orchestration,
resource generation and independent product-content checks. Python library
functions and a sparrow-only driver do not satisfy the requested directly
usable release framework. Cargo-dist still owns the build graph and archives;
nFPM still owns package generation. Neither infers all required product assets.

## Decision

Provide an installable `cli-release-kit` command, also callable with
`python -m release_kit`: `init`, `doctor`, `plan`, `rehearse`, `verify`.
Local and read-only GitHub rehearsal use the same command and contract.

Use a small, versioned `[tool.cli-release-kit]` table in standard
`pyproject.toml`. It references native dist/nFPM configuration; declares argv
resource-generation hooks and their generated output directories; independently
declares required archive/package files, source-byte matches and product smoke
hooks. Product/version/features/targets stay in native configuration and the
dist plan. No expression language, shell interpolation, alternative build graph,
archive builder or package renderer is introduced.

This narrowly amends ADR 0001's prohibition on kit configuration: a typed
integration contract is needed, while native tool configuration remains the
source of build/package facts. The alternative is argv flags plus per-project
Python orchestration. That preserves the old boundary but leaves the demonstrated
142-line experiment burden with every consumer, contrary to the requested goal.

`init` scaffolds a reviewable contract without overwriting native configuration.
`doctor` checks contracts, resources, supported tools and system requirements.
`plan` delegates to native dist. `rehearse` runs preparation for each selected
target, native builds, independent content and byte-match checks, product hooks,
nFPM generation and native-package content checks. `verify` rechecks saved
artifacts without rebuilding or publishing. Reports identify actual tool,
framework/product source, configuration and hook inputs; failures retain logs.

Preparation clears only declared, untracked generated directories under the
product's `target/`, with path/symlink checks. Hooks use argv arrays and a small
documented environment interface; no publishing/signing credentials are passed.
Consumer code remains trusted build code, not an OS sandbox. Outputs must be
fresh, complete and verified before an acceptance directory is exposed.

Reuse Python packaging standards for the command, libarchive-c/libarchive for
archive and package reading, and native dist/nFPM formats. Reject unsafe paths,
undeclared files, missing completions/resources, digest mismatches, duplicate
entries and failed hooks. Native tool checksum defects remain explicit failures.

## Acceptance and migration

Exercise the CLI itself on the tiny fixture with positive and negative content,
preparation and verification cases. Test at least two other-maintainer projects,
covering a real Cargo workspace and a demonstrated system-library dependency.
Use fixed upstream commits and real archive/package execution; record incomplete
coverage. Do not introduce project-specific branches into kit orchestration.

Then integrate ddup through the same entry. Keep its eight targets, product
assertions and production release gates. Preserve previous evidence and the old
controller until equivalent acceptance passes. Signing/OIDC/source hosting are
later production gates, not claims inferred from local rehearsal.

Make atomic signed local commits; no remote creation, push, tag, publication or
remote workflow dispatch. Changes can be rolled back by removing the consumer
contract and reverting its fixed kit revision without rewriting history.

References: [Python tool tables and scripts](https://packaging.python.org/en/latest/guides/writing-pyproject-toml/),
[cargo-dist configuration](https://axodotdev.github.io/cargo-dist/book/reference/config.html),
[nFPM](https://github.com/goreleaser/nfpm),
[libarchive Python bindings](https://github.com/Changaco/python-libarchive-c).
