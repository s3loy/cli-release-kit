# cli-release-kit

`relship` is a source-bound release rehearsal tool for Rust command-line
applications. It plans from a committed Git checkout, builds the selected CLI,
checks the archive it produced, and verifies the saved evidence without
rebuilding.

> **0.1 status:** `relship` is pre-release. Source installation is the only
> supported acquisition method, and the supported path is the schema-1 local
> Rust archive flow on a matching native host. No binary, crate, or GitHub
> Release is currently published. The broader schemas and protocols remain
> experimental and are not part of the 0.1 contract. See [status](docs/status.md),
> [support](docs/support.md), and [maturity](docs/maturity.md).

The entry-point split is implemented: `relship` exposes only the supported
schema-1 flow, while a separate `relship-lab` binary exposes experimental
commands. Experimental command reachability does not promote it into the 0.1
support promise. The current evidence-backed score is **9/10 for product
maturity and 9/10 for engineering quality within that declared pre-release
scope**; see [integration evidence](docs/integration-results.json),
[maturity](docs/maturity.md), and [quality](docs/quality.md).

## Install from source

Requirements are the pinned Rust toolchain, Git, a Cargo workspace root with a
`Cargo.lock`, a clean tracked checkout, and a native host matching the selected
target.

```sh
git clone https://github.com/s3loy/cli-release-kit.git
cd cli-release-kit
cargo install --locked --path .
relship --version
```

The qualified host combinations for the 0.1 local path are listed in the
[support matrix](docs/support.md#support-matrix). Other hosts may build the
engine, but they are not qualified release hosts until evidence is recorded for
them.

## Quickstart

Run these commands in the Rust CLI project you want to rehearse:

```sh
relship init
```

Review the generated `release.toml`, declare the resources and behavior checks
the CLI needs, commit the configuration and every declared input, and keep
generated output below `target/`.

```sh
relship doctor
relship plan --output target/release-kit/plan.json
relship rehearse \
  --plan target/release-kit/plan.json \
  --output target/release-kit/attempt-1
relship status --output target/release-kit/attempt-1
relship verify --output target/release-kit/attempt-1
```

`doctor` must report that the checkout is ready to plan before you continue.
Planning blockers now make `doctor` exit non-zero, so scripts must inspect the
exit status as well as the report. A passing attempt exposes `verified/`
containing the archive and `SHA256SUMS`.
`--skip-runtime` produces `build-only/`; `verify` rejects that result by design.
Use a new attempt directory for every run.

Verify the saved archive before handing it to another tool:

```sh
(cd target/release-kit/attempt-1/verified && sha256sum -c SHA256SUMS)
```

Use `shasum -a 256 -c SHA256SUMS` on macOS. The exact schema-1 fields and source
rules are in the [engine contract](docs/engine.md#implemented-schema-1).

For a workspace with multiple products, each product normally produces its own
archive. Its binaries are stored at the archive root, and each product's checks
run separately against that product's extracted directory through
`KIT_ARCHIVE_DIR`. This differs from installing every workspace binary into one
shared package.

`--project` selects the source checkout but does not change the process working
directory. Relative `--plan`, `--output`, and policy paths are resolved from the
directory where you invoke `relship`. Run commands from the project root or pass
absolute paths when invoking it elsewhere.

## Support boundary

| Surface | Status | What it means |
| --- | --- | --- |
| `relship` schema-1 local Rust archive path | Supported 0.1 path | Intended for committed Rust CLI checkouts on a matching, qualified native host. |
| Schema 2 Rust/pure-Go, schemas 3–5, native packages, workers, CI generation, GitHub drafts, terminal flows | Experimental | Implemented and reviewable, but outside the 0.1 compatibility and support promise. The integration target is `relship-lab`. |
| Production signing or attestation, automatic final publication, a hosted six-platform qualification, arbitrary build systems, hermetic execution, and a published engine distribution | Not provided | Do not infer these from a command name, a generated workflow, or a local passing record. |

The [status record](docs/status.md) links the evidence behind each layer.
[Compatibility](docs/compatibility.md) explains schema and protocol versions.
[Support](docs/support.md) covers upgrades, deprecation, artifact verification,
and failure reports. The [roadmap](docs/roadmap.md) lists promotion gates.

## Artifacts and releases

Release workflow artifacts are checksummed evidence candidates. They are not
supported distributions unless a release note explicitly says so. Use the
[artifact instructions](docs/artifact-usage.md) to verify an archive and inspect
its `BUILD-INFO.txt`. Maintainers should follow the [release checklist](docs/releasing.md).

The workflow never creates a GitHub Release, tag, crate, or secret-backed
publication. A tag can trigger artifact construction, but publication remains a
separate, explicit action.

## Advanced and historical material

These guides describe experimental or legacy tracks. Read the support matrix
before relying on any command in them. Experimental material is indexed in the
[`relship-lab` guide](docs/experimental.md).

| Topic | Guide |
| --- | --- |
| Schema-1 local engine contract | [Engine](docs/engine.md) |
| Rust/Go and worker experiments | [Multilanguage](docs/multilang.md) |
| Linux package formats | [Delivery](docs/delivery.md) |
| Catalog and controlled environments | [Catalog](docs/catalog.md), [Linux environments](docs/linux-compatibility-design.md) |
| Generated consumer CI | [CI guide](docs/ci.md) |
| Worker recovery and rebuilds | [Workers](docs/workers.md) |
| GitHub draft delivery | [GitHub](docs/github.md) |
| Terminal flows | [Interactive](docs/interactive.md) |
| Earlier Python implementation | [Legacy Python](docs/legacy-python.md) |
| Examples and decisions | [Consumers](examples/consumers/README.md), [ADR 0003](docs/adr/0003-independent-release-engine.md) |

## Development

```sh
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
python3 scripts/check_repository.py --require-tracked
pre-commit run --all-files
```

The repository also contains the independently versioned Python
`cli-release-kit` legacy CLI. It is not part of the Cargo package or the
`relship` release. See [CONTRIBUTING.md](CONTRIBUTING.md) and the
[legacy guide](docs/legacy-python.md).

Local test results are not hosted CI results. Workflow existence is not evidence
that a workflow ran. See the [quality gates](docs/quality.md) for the evidence
required before changing the maturity score.

## License

Original cli-release-kit code is licensed under [MIT](LICENSE). Third-party code,
libraries, and tools retain their own licenses.
