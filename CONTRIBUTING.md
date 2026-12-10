# Contributing

## Repository tracks

The repository contains two independently versioned deliverables:

- **`relship`** is the Rust release engine. Its source is defined by
  `Cargo.toml`, `Cargo.lock`, `build.rs`, `src/`, the Rust tests, and its
  fixtures. `relship` is the stable command. `relship-lab` is the intended
  experimental entry; the split is not complete until the integrated binary,
  help output, tests, and release artifacts are recorded. The
  `cli-release-kit-engine` name is compatibility-only.
- **`cli-release-kit`** is the legacy Python CLI, built from `pyproject.toml` and
  `release_kit/`. It has its own command and release version, `0.1.0.dev0`.

The tracks share a repository, not an artifact. Keep Python wheel inputs and
generated files out of the Cargo package, and do not treat the Python version as
the `relship` version. The product support boundary is explained in
[the status page](docs/status.md), [support policy](docs/support.md), and
[compatibility policy](docs/compatibility.md).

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

Keep stable documentation separate from experimental material. README and the
supported quickstart may describe only the `relship` stable path. Advanced
schemas, protocols, package formats, generated workflows, and draft delivery
belong in the experimental guides and, after integration, the `relship-lab`
entry. Do not move a capability into the stable layer without the promotion
evidence in [roadmap](docs/roadmap.md).

## Checks

Use the pinned Rust toolchain and Python 3.12 or newer. These focused checks are
safe for metadata and documentation changes:

```sh
cargo metadata --locked --no-deps --format-version 1
python3 scripts/check_repository.py
python3 -m py_compile scripts/check_repository.py
pre-commit run repository-metadata --all-files
pre-commit run check-toml --files Cargo.toml pyproject.toml
```

Run the Rust suite with `cargo test --locked` and the legacy Python suite with
`python3 -m unittest discover -s tests -v` when changing those tracks. For a
fresh-checkout check, commit or otherwise provide the intended inputs and run:

```sh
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

The listing must contain the engine and its intended fixtures and documentation,
and must not contain `release_kit/`, `pyproject.toml`, egg metadata, Python
bytecode, or `build/` and `dist/` output. Build the Python wheel from
`pyproject.toml` separately when changing the legacy track.

A successful `cargo package`, Python wheel build, or pre-commit run does not
replace hosted CI, a fresh consumer checkout, native runtime acceptance, or an
explicit release decision. Report the exact source state and what was actually
executed.
