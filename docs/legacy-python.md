# Legacy Python prototype

The Python command is `cli-release-kit`. It uses `[tool.cli-release-kit]` in
`pyproject.toml`, cargo-dist for build planning and archives, and nFPM for native
packages. See the [project README](../README.md) for the Rust engine.

## Install and enter a project

Use Python **3.12+**, system libarchive, cargo-dist **0.33.0** and nFPM **2.48.0**.
On Debian/Ubuntu `libarchive-tools` installs the runtime; macOS supplies it as
a system library. Other hosts need an available libarchive shared library.
Install the kit from this checkout; this does not publish a Python package:

```sh
python3 -m venv /ABS/PATH/kit-venv
/ABS/PATH/kit-venv/bin/pip install /ABS/PATH/cli-release-kit
/ABS/PATH/kit-venv/bin/cli-release-kit init --project /ABS/PATH/my-cli
```

`init` uses Cargo metadata to find workspace CLI members, appends a reviewable
`[tool.cli-release-kit]` table to `pyproject.toml` and refuses to overwrite an
existing contract. Review the scaffold: declare **all** product resources and
tests. Configure cargo-dist and nFPM with their own upstream tools and formats.
The kit does not rewrite native configuration or infer a complete product policy.

```sh
cli-release-kit doctor --project /ABS/PATH/my-cli --dist /ABS/PATH/dist --nfpm /ABS/PATH/nfpm
cli-release-kit plan --project /ABS/PATH/my-cli --dist /ABS/PATH/dist --nfpm /ABS/PATH/nfpm
cli-release-kit rehearse --project /ABS/PATH/my-cli --dist /ABS/PATH/dist \
  --nfpm /ABS/PATH/nfpm --target aarch64-unknown-linux-gnu \
  --output /ABS/PATH/evidence/attempt-1
cli-release-kit verify --project /ABS/PATH/my-cli --output /ABS/PATH/evidence/attempt-1
```

Every output directory must be absent. Failed attempts retain logs and a failed
report, and do not expose `verified/`. `doctor` validates configuration, cleanup
boundaries and exact supported tool versions, then obtains the native plan;
compilers/system libraries are finally checked by the real build. `plan` prints
the native plan. Repeat `--target` to select a subset; omit it to use native
targets. `--tag` selects a native workspace release; it never creates a Git tag.
Multiple binaries per product are read from the native archive graph.

`rehearse` clears only explicitly declared untracked directories below
`target/`, runs preparation for each selected target, invokes native local and
global builds, validates archive/package content, executes product tests and
checks the complete native checksum set. The default runtime check executes
the selected primary binary and checks its complete version token. Add product
hooks for meaningful behavior and package hooks for installation/removal.
Cross-target runtime needs a matching runner or consumer-provided environment.
Explicit `--skip-runtime` yields `build-only/`; `verify` refuses build-only evidence.

## Consumer contract

See [sparrow's complete contract](../fixtures/sparrow/pyproject.toml),
[native dist TOML](../fixtures/sparrow/dist-workspace.toml) and
[nFPM YAML](../fixtures/sparrow/nfpm.yaml). Native configuration remains the sole
source of versions, targets, feature choices and package contents.

```toml
[tool.cli-release-kit]
schema = 1
generated = ["target/release-assets"]
timeout-seconds = 1200

[[tool.cli-release-kit.prepare]]
command = ["python3", "release/prepare.py"]
# Optional environment table; argv is never interpreted as a shell string.
env = {OUT_DIR = "target/release-assets"}

[[tool.cli-release-kit.products]]
name = "my-cli"
files = ["README.md", "man/my-cli.1"]
matches = {"README.md" = "README.md", "man/my-cli.1" = "target/release-assets/man/my-cli.1"}
# binary = "alternate-primary-name"
# version-args = ["--version"]

[[tool.cli-release-kit.products.smoke]]
command = ["python3", "release/smoke.py"]
```

`files` independently lists every non-binary archive file. All native executable
assets are added automatically. Unix native archive prefixes are removed before
comparison. `matches` binds members to source bytes, including generated man
pages and completions. `links` declares exact internal relative symlinks; link
paths must also appear in `files`. Missing/extra/duplicate files, unsafe entries,
escaping/dangling links, wrong bytes or missing executable permissions fail.

Each `[[tool.cli-release-kit.packages]]` binds an `id`, `product`, Linux `target`,
native YAML `config` and `formats` (`deb`, `rpm`, `archlinux`). Its `files`,
`matches`, `links` and optional `smoke` hooks independently describe the complete
installed payload. Native package executables must match verified archive bytes
and be executable; version/base and format-specific architecture must agree with
the native plan. Package format parsing is delegated to libarchive. Real package
header queries and distribution-specific install tests belong in consumer hooks.

Preparation receives `KIT_PROJECT_DIR` and `KIT_TARGET`. Product hooks receive
`KIT_PRODUCT`, `KIT_VERSION`, `KIT_TARGET`, `KIT_BINARY` and `KIT_ARCHIVE_DIR`.
Package hooks receive product/version/target plus `KIT_PACKAGE_ID`,
`KIT_PACKAGE_FILE` and `KIT_PACKAGE_FORMAT`. Hooks run from the product root.
They must create declared generated directories. Toolchain variables are
allowlisted; publishing tokens and signing credentials are not forwarded.
Consumer hooks are trusted build code, not an OS sandbox.

`report.json` records source identity, input/framework/tool hashes, runtime
versions, native graph and per-artifact checks. `logs/commands.json` records
argv, exit status, elapsed time and timeouts; stdout/stderr stay separate.
`verify` rechecks current static inputs and saved native/archive/package bytes.
These local receipts are not signed attestations or proof of immutable release
closure. `publication_ready` remains false.

## CI, development and integrations

The [consumer rehearsal action](../.github/actions/rehearse/action.yml) installs this
checkout and calls the same public CLI. Callers install checksum-verified native
tools and select matching runners/system dependencies. It needs no publication
secrets. Before a kit remote exists, use a local checkout/action path; a future
external `uses:` reference must pin a reviewed full commit. The kit's own
[CI](../.github/workflows/ci.yml) exercises this action on PRs, branch pushes and
manual runs, with pinned Actions and read-only permissions. Hosted execution
requires a later authorized push; local validation does not claim hosted success.

```sh
python3 -m pip install -e . pre-commit==4.6.2
python3 -m unittest discover -s tests -v
pre-commit run --all-files --show-diff-on-failure
```

[Public CLI acceptance](cli-results.json) records the installed wheel,
real native packages and failure cases. [External consumer overlays](../examples/consumers/README.md)
show workspace and system-library integration through the same command.
[Tool download pins](../tools.json), [earlier real-tool evidence](local-results.json)
and [earlier external consumers](consumer-results.json) remain separate from
new CLI evidence. The tiny fixture is not a universal target or package policy.

`release_kit.inventory.collect` remains available for complete target inventory
cohorts; consumers own CycloneDX schema/license policy. The
[inventory-inputs action](../.github/actions/inventory-inputs/action.yml) downloads
current-run private inputs through the official artifact action into a separate
namespace. Native cargo-dist global-job transport and generated publication
permissions remain explicit adoption work; scratch inputs must never enter its
public `artifacts-*` namespace. Missing native checksums fail rather than being
replaced with a second kit checksum implementation.

## Upstream integrations

The prototype uses these tools and libraries under their upstream licenses.
Pinned download information is in [tools.json](../tools.json).

| Project | Use in cli-release-kit | Upstream license |
| --- | --- | --- |
| [cargo-dist](https://github.com/axodotdev/cargo-dist) 0.33.0 | Native build planning, archives and installer generation through its CLI | [MIT](https://github.com/axodotdev/cargo-dist/blob/v0.33.0/LICENSE-MIT) OR [Apache-2.0](https://github.com/axodotdev/cargo-dist/blob/v0.33.0/LICENSE-APACHE) |
| [nFPM](https://github.com/goreleaser/nfpm) 2.48.0 | Native Linux packages through its CLI | [MIT](https://github.com/goreleaser/nfpm/blob/v2.48.0/LICENSE.md) |
| [libarchive-c](https://github.com/Changaco/python-libarchive-c) 5.3 | Python bindings for reading archive/package contents | [CC0-1.0](https://github.com/Changaco/python-libarchive-c/blob/5.3/LICENSE.md) |
| [libarchive](https://github.com/libarchive/libarchive) | System-provided archive reader used by the bindings | [BSD terms and per-file exceptions](https://github.com/libarchive/libarchive/blob/v3.7.4/COPYING); consult the installed library's version |
| [PyYAML](https://github.com/yaml/pyyaml) 6.0.3 | Reading native nFPM configuration | [MIT](https://github.com/yaml/pyyaml/blob/6.0.3/LICENSE) |
