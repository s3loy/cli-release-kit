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
first row is in the 0.1 support promise. The product target moves all other rows
behind the experimental `relship-lab` entry; the final integration report must
prove that split before it is treated as available.

| `release.toml` schema | Saved plan/receipt | Execution path | Product status |
| --- | --- | --- | --- |
| 1 | 1 | Local Rust archive plan/build/verify | Stable local path within 0.1 |
| 2 | 2 | Protocol 2 serial Rust/pure-Go archive path | Experimental |
| 2 | 3 | Protocol 3 worker assignments, candidate import, trusted rebuild/merge | Experimental |
| 3 | 4 | Protocol 4 multi-format delivery and package recovery | Experimental |
| 4 | 5 | Protocol 5 catalog targets and controlled runtime evidence | Experimental |
| 5 | 6 | Protocol 6 controlled environments, CMake C, final-package validation, sealing | Experimental |

The `migrate` command accepts explicit schema-4 and schema-5 upgrades in the
current CLI. Older schema upgrades follow the migration guidance in the relevant
guide. A migration is a reviewed source change, not a claim that old plans or
receipts become valid under the new contract.

## Compatibility rules

### Command names

`relship` is the only supported command and the canonical name. The
`relship-lab` binary is the intended experimental entry for schemas and
protocols outside the first row of the matrix. Experimental commands are not a
0.1 compatibility promise merely because they are reachable from a development
binary.

The `cli-release-kit-engine` binary name is retained as a compatibility entry
point for existing Rust callers. New documentation uses `relship` unless a task
specifically exercises the alias. The alias receives no new user-facing feature
path and is announced for at least one pre-1.0 minor release before removal.

The legacy Python command is a separate deliverable. Its `0.1.0.dev0` version,
installation, and release boundary do not imply compatibility with the Rust
engine or the Cargo package.

### Saved plans and receipts

Saved JSON records are strict and versioned. A reader may verify a historical
record without turning it into evidence for a new source, host, or engine.
Resume, rebuild, and execution paths are allowed only when the recorded engine
source identity and contract requirements match. Offline verification is about
the saved bytes and declared inputs; it does not rerun behavior or authorize a
different execution environment.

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
- Mixing the Python wheel and the Cargo package as one release artifact.
- Assuming a passed package-file inspection covers installation, dependency
  resolution, upgrade, service behavior, or package-signature trust.

See [status](status.md) for the current evidence boundary and
[roadmap](roadmap.md) for the promotion gates. Releasable workflows follow the
[release checklist](releasing.md).
