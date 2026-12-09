# Contributing

## Repository tracks

This repository currently contains two independently versioned deliverables:

- **`relship`** is the Rust release engine. Its source is defined by `Cargo.toml`,
  `Cargo.lock`, `build.rs`, and `src/`. `relship` is the canonical command;
  `cli-release-kit-engine` is a compatibility binary name.
- **`cli-release-kit`** is the legacy Python CLI. It is built from
  `pyproject.toml` and `release_kit/` and keeps its own command and release
  version, `0.1.0.dev0`.

The tracks share a repository, not an artifact. Do not mix the Python wheel or
its generated files into the Cargo package. Keeping this boundary lets the
engine evolve without silently replacing the legacy command.

## Fresh checkouts

Git is the source of truth. Generated directories such as `build/`, `dist/`,
`target/`, egg metadata, and `__pycache__/` are never inputs. Before handing off
or publishing, confirm that every required engine input is tracked:

```sh
python3 scripts/check_repository.py --require-tracked
```

During a migration, omit `--require-tracked` to validate metadata and package
contents while the existing untracked engine tree is still being reviewed.

## Local checks

Use the pinned Rust toolchain in `rust-toolchain.toml` and Python 3.12 or newer.
These focused checks are safe for metadata changes:

```sh
cargo metadata --locked --no-deps --format-version 1
python3 scripts/check_repository.py
python3 -m py_compile scripts/check_repository.py
pre-commit run repository-metadata --all-files
pre-commit run check-toml --files Cargo.toml pyproject.toml
```

Run the Rust and Python test suites from the relevant track when changing their
code. Use `cargo test --locked` for the engine and
`python3 -m unittest discover -s tests -v` for the legacy Python CLI. A
successful local package listing is not a published package or hosted CI run.

## Packaging

Inspect the Cargo package without publishing it:

```sh
cargo package --list --allow-dirty
cargo package --allow-dirty
```

The listing must contain the engine, its fixtures and documentation, and must
not contain `release_kit/`, `pyproject.toml`, egg metadata, Python bytecode, or
`build/` and `dist/` output. The Python wheel remains the legacy track's output
and is built from `pyproject.toml` separately.

Do not commit, tag, publish, or deploy generated packages without explicit
authorization. The repository currently has no configured Git remote, so remote
crate or wheel availability is not implied by these local checks.
