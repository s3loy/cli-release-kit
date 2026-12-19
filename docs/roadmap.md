# Roadmap and release gates

The [local 0.1.0 candidate](candidate-results.json) covers source installation,
the Apple Silicon self-test, `git-cliff 2.14.2` on three targets and both
GNU/Linux package sets from a working-tree snapshot.
The next release decision needs a reviewed commit, a native x86_64 run
and hosted results for that same commit. Keep unsigned local packages
separate from files selected for publication.

## 0.1 release gate

The supported 0.1 path remains the schema-1 local Rust archive flow. Before the
project presents a broader 0.1 release, all of the following need to be true.

1. **One stable entry point.** The README, CLI help, tests, and release notes
   lead with `relship`. Experimental schemas and protocols are isolated behind
   `relship-lab`. Check that a fresh source installation and the distribution
   archives contain exactly those two binaries. Record their help output,
   versions and command boundary tests.
2. **Fresh-checkout proof.** A clean clone can install or build the engine,
   restore tracked inputs, produce a plan, rehearse, and verify without relying
   on ignored files or local state.
3. **Current-source evidence.** The schema-1 local path has a recorded run for
   every platform it claims to support. Each record identifies the commit,
   engine source, toolchain, host, fixture or consumer, and exact result.
4. **Real consumer coverage.** The local path is exercised on at least one
   maintained real CLI beyond a synthetic fixture, with a dependency or behavior
   pattern representative of the intended audience.
5. **Failure proof.** Tampered archives, extra files, changed source inputs, and
   skipped runtime checks remain rejected; the failure paths retain useful
   logs and do not expose a success selection.
6. **Distribution decision.** For 0.1, source installation is the only supported
   acquisition mode. Release-workflow archives remain reviewable evidence
   candidates until a separately authorized publication changes that decision.
   Any later binary distribution must have reviewed URL/hash/source identity
   metadata and a downloaded-artifact acceptance record.
7. **Documentation check.** README, status, compatibility, and the linked guides
   agree on stable, experimental, and unavailable behavior. No local result is
   described as hosted, production, or six-platform acceptance.
8. **Maturity evidence.** The current [maturity scorecard](maturity.md) is
   updated against the release commit. A score of 9/10 requires the weighted
   threshold, current-source evidence, a hosted CI result, and a consumed
   release-artifact run; workflow definitions and local tests do not qualify.

## Promotion gates for experimental paths

### Schema-2 Rust and Go

Promotion requires more than the existing GoAWK record: a dependency-heavy Go
consumer, a representative Rust workspace, clean-checkout planning, runtime
checks on each claimed host, offline verification, and explicit failure records.
The version matrix and source identities must be recorded with the result.

### Schema 3 and native packages

Promotion requires real package-manager installation and upgrade tests on each
claimed distribution and architecture, including the package dependency,
service, configuration, script, and signature boundaries the product intends to
support. Building a valid deb/rpm/APK/pacman/ipk file is not enough.

The [schema-4 Go fixture](linux-package-current-results.json) generated all
five formats on Linux aarch64 and x86_64 and exercised real lifecycles across
the two hosts. The [Linux self-distribution task](linux-self-release.md) tests
the engine's own tar.gz, deb and rpm with two package revisions. Still open
are repository metadata, dependency resolution, service and script coverage,
package signing, physical x86 hardware and publication.

### Schema 4 and catalog runtime profiles

Promotion requires current-source native runs for the advertised targets. The
historical controlled ARM32/x86-32 records remain useful design evidence but do
not qualify a different engine source or a new native profile.

### Schema 5 and protocol 6

Promotion requires the complete native six-platform matrix, real SDK inputs,
fresh candidate/rebuild comparison, independent sealing on a protected runner,
Windows CRT runtime acceptance, and a real CMake C consumer. A generated macOS
fixture and static package inspection are prerequisites, not completion.

### CI and GitHub draft delivery

Promotion requires an actual hosted run on the configured branch and runners,
artifact transfer through the real CI system, protected-environment behavior,
and a reviewed draft. GitHub draft success remains separate from final
publication. Local generated YAML and API fakes do not close this gate.

## Compatibility work before promotion

The schema and protocol matrix is already large enough to hide user intent.
Future work should prefer:

- one canonical authoring path and explicit opt-in for advanced contracts;
- migrations with a review diff and preserved source records;
- saved-plan readers that either prove a compatible contract or reject it
  clearly;
- removal of a schema or protocol only after a documented migration window; and
- evidence and status pages generated or checked from the same source of truth.

Adding another schema or protocol version is not a substitute for reducing
ambiguity in the supported path unless the new contract solves a demonstrated
user problem.

## Explicit non-goals for 0.1

The project is not trying to become a general-purpose release platform in 0.1.
It does not promise arbitrary language support, full hermetic builds,
cross-platform acceptance by generation, package-repository hosting,
infrastructure provisioning, final publication, or a production trust service.
Those are separate product decisions, not documentation gaps.
