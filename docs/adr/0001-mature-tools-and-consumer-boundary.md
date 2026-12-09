# 0001: Integrate mature tools before adopting in a consumer

Status: Accepted (2026-10-19; s3's local kit-first implementation instruction)

Ownership restrictions are partially superseded by
[ADR 0003](0003-independent-release-engine.md). The native-controller boundary
below records the legacy prototype; credential, evidence and migration safeguards
remain applicable. The independent Rust engine now implements local planning,
locked Cargo builds, archive creation and offline verification. The
[engine reference](../engine.md) and
[consumer acceptance record](../engine-consumer-results.json) describe its
implemented scope and remaining limits.

The configuration/entry boundary is amended by
[ADR 0002](0002-consumer-entry-and-rehearsal-contract.md): a typed standard TOML
integration contract and reusable CLI replace consumer-written orchestration.

Build the kit independently, then integrate ddup at a fixed local commit. The
kit owns reusable acceptance checks and narrow integrations with cargo-dist
0.33.0, nFPM 2.48.0 and standard repository/signing tools. Consumers own native
tool configuration, target policy, metadata, documentation, inventory production
and product smoke assertions. There is no kit configuration language, archive
builder, release controller, binary parser or package renderer.

Use a different tiny CLI as the first integration fixture. A passing fixture
does not certify ddup or a production release. Native tool defects remain
explicit compatibility gates; local upstream patches are not supported engines.
Historical ddup outputs are useful test inputs, never new kit build evidence.

Python 3.12 is the supported integration runtime. Scratch inputs use a separate
directory and artifact namespace. Public outputs are selected from the native
dist manifest, with exact-set and digest checks; never upload a workspace glob.
Inventory identity includes repository, source, target, lockfile, run and attempt.
These comparisons establish cohort consistency, not publisher authentication or
a full CycloneDX schema check. Consumers retain pinned schema validation.

No signing/publication credentials enter product hooks. Rehearsal components
request read-only permissions. Future remote workflow consumers must pin both
workflow and executable code to the same commit; unpublished commits are tested
using explicit local checkouts. No remote repository or publication is created
in this phase. GitHub OIDC, native runner execution and live signed-source
delivery need later authorized hosted verification.

The old ddup release controller remains available until equivalent acceptance
passes. A consumer can revert its adapter without rewriting either history.

References: [cargo-dist concepts](https://axodotdev.github.io/cargo-dist/book/reference/concepts.html),
[configuration](https://axodotdev.github.io/cargo-dist/book/reference/config.html),
[nFPM](https://github.com/goreleaser/nfpm),
[GitHub reusable workflows](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows).
