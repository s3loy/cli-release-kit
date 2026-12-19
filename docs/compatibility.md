# Schema, protocol, and command compatibility

`relship` uses several version numbers for different things. They are related by
the implementation, but they are not interchangeable and their numbers do not
have to match.

## Terms

- **`release.toml` schema** identifies the authoring configuration consumed by
  the project.
- **Plan or receipt schema** identifies a saved execution record.
- **Execution protocol** identifies how planned units are scheduled, checked,
  packaged, recovered, or sealed.
- **Engine source identity** identifies the source that produced or is allowed
  to resume a saved record.
- **CI contract** identifies the workflow/bootstrap interface used by generated
  consumer automation.

A newer number is not automatically more stable.

## Current matrix

The following is the implemented dispatch matrix for `relship 0.1.0`. Only the
first row is in the 0.1 support promise. Use `relship-lab` for every other row.

| `release.toml` schema | Saved plan/receipt | Execution path | Product status |
| --- | --- | --- | --- |
| 1 | 1 | Local Rust archive plan/build/verify | Stable local path within 0.1 |
| 2 | 2 | Protocol 2 serial Rust/pure-Go archive path | Experimental |
| 2 | 3 | Protocol 3 worker assignments, candidate import, trusted rebuild/merge | Experimental |
| 3 | 4 | Protocol 4 multi-format delivery and package recovery | Experimental |
| 4 | 5 | Protocol 5 catalog targets and controlled runtime evidence | Experimental |
| 5 | 6 | Protocol 6 controlled environments, CMake C, final-package validation, sealing | Experimental |

The `relship-lab migrate` command accepts explicit schema-4 and schema-5
upgrades. Older schema upgrades follow the migration guidance in the relevant
guide. A migration is a reviewed source change, not a claim that old plans or
receipts become valid under the new contract.

## Compatibility rules

### Command names

Source installation provides `relship` and `relship-lab`. Update scripts to
invoke `relship` for the supported schema-1 local Rust path and `relship-lab`
for [experimental commands](experimental.md). Start a new Rust consumer with
`relship init --print` to preview the configuration. Use `relship init` to
create it, review `release.toml` and commit all declared inputs before planning.
See the [changelog](../CHANGELOG.md) for removed entry points.

Saved records retain the `cli-release-kit-engine/<version>` implementation
identifier. Treat it as protocol data. Keep the recorded identifier and
engine source digest intact when verifying historical evidence.

### Saved plans and receipts

Saved JSON records are strict and versioned. A reader may verify a historical
record without turning it into evidence for a new source, host, or engine.
Resume, rebuild, and execution paths are allowed only when the recorded engine
source identity and contract requirements match. Offline verification is about
the saved bytes and declared inputs; it does not rerun behavior or authorize a
different execution environment.

New schema-1 plans bind `engine_source_id` into the plan ID. Rehearsal,
including build-only mode, refuses a different or absent source digest
before creating an attempt. Generate and review a fresh plan after upgrading.
New receipts record `runtime_checks` in execution order. The 0.1.0 reader
can still verify otherwise valid earlier 0.1.0 attempts that lack both fields.
It checks those records under their original contract and cannot reconstruct
missing check history. Earlier strict readers reject the new fields.

When changing source, configuration, environment, SDK, dependency, or build
options, create a new plan. Do not edit a saved plan to make an old attempt look
current.

### Configuration changes

Use the explicit migration/review flow and inspect the complete proposed
document. Preserve the original backup until it is either committed as a
reviewed source artifact or moved outside the clean planning input set. Do not
silently rewrite consumer configuration as part of `doctor` or `plan`.

The engine must reject unknown fields and unsupported combinations rather than
accepting a setting that has no effect. A migration that cannot represent a
setting must report the loss instead of inventing behavior.

### Before 1.0

There is no blanket semantic-version stability promise before 1.0. The 0.1
supported local path is the compatibility target: documented schema-1 behavior
and its ordinary saved-record readers should not be silently reinterpreted in a
0.1 patch release.

For experimental paths, output formats and command details may change while
their evidence and usability are being completed. A breaking change must use a
new contract where saved records would otherwise be ambiguous, provide a clear
rejection/error, and document the migration path. Removing a schema or protocol
requires a release note and a migration window; it is not an internal cleanup.

Upgrade, deprecation, and support channels are defined in [support](support.md).

## Common mistakes

- Treating a plan schema number as a `release.toml` schema number.
- Treating a generated CI workflow as proof that a native runner executed it.
- Treating an unsigned local receipt as authenticated provenance.
- Reusing a protocol-4, protocol-5, or protocol-6 attempt after changing the
  engine source or environment pins.
- Assuming a passed package-file inspection covers installation, dependency
  resolution, upgrade, service behavior, or package-signature trust.

See [status](status.md) for the current evidence boundary and
[roadmap](roadmap.md) for the promotion gates. Releasable workflows follow the
[release checklist](releasing.md).
