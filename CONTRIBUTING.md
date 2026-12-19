# Contributing

## Project structure

The `relship` Cargo package builds two binaries from one Rust engine.
`relship` exposes the stable schema-1 Rust commands. `relship-lab` exposes
[experimental commands](docs/experimental.md). Both use the package version
from `Cargo.toml`. See [status](docs/status.md), [support](docs/support.md)
and [compatibility](docs/compatibility.md) for the product boundary.

Python scripts run repository checks, rehearse the
[Linux distribution](docs/linux-self-release.md) and implement consumer hooks
such as the preparation and smoke checks in [sparrow](fixtures/sparrow/release.toml).

## Before changing code

Read the guide for the contract you are changing:

- schema-1 engine: [docs/engine.md](docs/engine.md)
- Rust/Go and worker paths: [docs/multilang.md](docs/multilang.md)
- delivery formats: [docs/delivery.md](docs/delivery.md)
- catalog and controlled environments: [docs/catalog.md](docs/catalog.md) and
  [docs/linux-compatibility-design.md](docs/linux-compatibility-design.md)
- CI and GitHub delivery: [docs/ci.md](docs/ci.md) and [docs/github.md](docs/github.md)

Planning is intentionally source-bound. Tests and examples must commit every
declared input, must not depend on ignored files outside `target/`, and must not
turn a local passing record into a hosted or production qualification.

Keep stable documentation separate from experimental material. The README
quickstart covers only the `relship` stable path. Advanced
schemas, protocols, package formats, generated workflows, and draft delivery
belong in the experimental guides and the `relship-lab` entry. Do not move a
capability into the stable layer without the promotion
evidence in [roadmap](docs/roadmap.md).

## Checks

Use the pinned Rust toolchain and Python 3.12 or newer. These focused checks are
safe for metadata and documentation changes:

```sh
cargo metadata --locked --no-deps --format-version 1
python3 scripts/check_repository.py
python3 -m py_compile scripts/check_repository.py
pre-commit run repository-metadata --all-files
pre-commit run check-toml --files Cargo.toml rust-toolchain.toml
```

Run the engine tests, the Linux packaging helper tests and the repository
script tests from the repository root. Check tracked inputs in a fresh checkout.
The Unix tests exercise real Git, Go, tar and ZIP commands. CI uses Go 1.27.4.
On a minimal Linux image, check for `zip` as well as `unzip`.
The consumer fixtures reject external Cargo configuration. Keep their
`CARGO_HOME` free of configuration files. For an offline test build, pass
the vendor configuration directly to the outer Cargo invocation with
`cargo --config "$vendor_config" test --locked --offline`.

Hooks run tests through [run_fixture_tests.py](scripts/run_fixture_tests.py).
It clears repository-specific Git variables in the test process so that
fixture commits use their own repositories and indexes. Keep this wrapper
when adding a hook that runs tests with temporary Git checkouts.

```sh
cargo test --locked
cargo test --locked --example linux_release
python3 -B -m unittest discover -s tests -p 'test_*.py'
python3 scripts/check_repository.py --require-tracked
```

Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`,
and the relevant acceptance test for the path you touched. Mark or report
unverified platform, SDK, package-manager, hosted-CI, signing, and publication
work explicitly.

Documentation changes must keep relative links valid and command examples
consistent with the actual help output. Release-impacting changes must update
the [release checklist](docs/releasing.md) evidence and, when a score changes,
the [maturity](docs/maturity.md) and [quality](docs/quality.md) scorecards.

## Packaging

Inspect the Cargo package without publishing it:

```sh
cargo package --list --allow-dirty
cargo package --allow-dirty
```

Check that the listing includes both Rust binary targets and the intended
fixtures and documentation. Exclude bytecode, caches and generated output.
For Linux package work, follow the [self-distribution rehearsal](docs/linux-self-release.md)
to check the archives and native packages in disposable containers.

A successful `cargo package` or pre-commit run does not
replace hosted CI, a fresh consumer checkout, native runtime acceptance, or an
explicit release decision. Report the exact source state and what was actually
executed.
