# relship

Build and check the archives you hand to users of a Rust CLI. Describe
the binaries and files in `release.toml`, review a plan for a Git commit,
then test the **extracted archive**. You get a `.tar.gz` or Windows `.zip`
per package and target, plus `SHA256SUMS`. You choose what to publish.

[中文上手指南](docs/quickstart.zh-CN.md) · [Configuration](docs/engine.md#implemented-schema-1) · [Package inventory](docs/distribution.md) · [Tested hosts](docs/support.md#support-matrix)

## Install from source

Use Git and Rust 1.96.0. Run this in the relship source checkout.

```sh
cargo install --locked --path .
relship --version
```

The 0.1.0 release candidate supports local Rust archives on a matching host.
`relship` handles that workflow. The same install includes `relship-lab`
for [experimental tools](docs/experimental.md), including package reports.
No crate or binary release has been published.

## Quickstart

Switch to **your CLI repository**. The Git root must also be the Cargo
workspace root. Have a `Cargo.lock` and ignore `target/`. Run these commands
in the same POSIX shell.

### Choose what goes into the archive

```sh
relship init --print
relship init
```

The first command previews the TOML. The second creates `release.toml` once.
In a workspace, add `--package NAME` to both commands for each Cargo package
you ship. You can also [write the file by hand](docs/engine.md#implemented-schema-1).

Review the binary list, with the main CLI first. By default each binary must
print the Cargo package version on stdout with `--version`. Add assets and
a check for behavior your users rely on. For example, the
[xh configuration](examples/consumers/xh/release.toml) includes a man page
and shell completions. Its [smoke test](examples/consumers/xh/release/smoke.py)
runs the extracted executable against local HTTP and HTTPS servers.

**Commit the reviewed configuration, lockfile, assets and scripts.** Planning
requires a clean checkout. Even ignored files outside `target/` can block it.

### Review the plan

```sh
relship doctor &&
  mkdir -p target/release-kit &&
  run=$(mktemp -d target/release-kit/run.XXXXXX) &&
  relship plan --human --output "$run/plan.json"
```

Check the commit, archive names, features, binaries and file mappings.
Rehearsal clears each declared `generated` directory before preparing a
target. Review the hook arguments and any environment overrides in the saved plan.
Hooks run with your permissions.

### Build, test and verify

```sh
relship rehearse --human --plan "$run/plan.json" --output "$run/attempt-1" &&
  relship verify --output "$run/attempt-1"
```

After verification, take the archives and `SHA256SUMS` from
**`$run/attempt-1/verified/`**. These commands create no tags or uploads.
Keep the matching Git checkout, plan, receipt and verified files for offline
verification. After upgrading relship, create a new plan before rebuilding.

| When you need to… | Run or check |
| --- | --- |
| Inspect an earlier result and its logs | `relship status --output "$run/attempt-1"` reads the receipt. Use `verify` to check the bytes again. |
| Retry the same plan | Use `--output "$run/attempt-2"`. After a source change, commit and create a fresh plan. |
| Understand a build-only result | `--skip-runtime` puts files in `build-only/`. Run again on the matching host with runtime checks to pass `verify`. |

For scripts, use `plan --json` for stdout or `plan --output FILE` to save.
`doctor`, `rehearse`, `status` and `verify` also accept `--json`. A successful
`status` means the receipt was readable, even for failed runs. Require
`verify` to exit successfully.

## See what shipped

```sh
relship-lab distribution report --attempt "$run/attempt-1" \
  --format html --output "$run/packages.html"
```

Open `$run/packages.html` offline to inspect files, sizes, checks and SHA-256
digests. To [check public records](docs/distribution.md#compare-the-exact-release-and-downstream-repositories),
repeat the command with a **new output filename** and one or both options.

- `--github OWNER/REPO --tag TAG` compares your files with the release assets.
- `--repology PROJECT` compares a single product and version with downstream
  repositories. For multiple products run `relship-lab distribution versions
  PROJECT --version VERSION` for each.

Only explicit lookups contact these services. Matching versions alone cannot
establish that the bytes match.

## Further reading

- [Maintainer's guide](docs/engine.md) and [working examples](examples/consumers/README.md)
  cover multi-binary releases, generated assets, checks and recovery.
- [Packaging relship itself on Linux](docs/linux-self-release.md) covers the
  local tar.gz, deb and rpm candidates, install tests and upgrade checks.
- [Status](docs/status.md), [support](docs/support.md), [compatibility](docs/compatibility.md)
  and [roadmap](docs/roadmap.md) describe coverage and limitations.
- [Contributing](CONTRIBUTING.md), [workflow artifacts](docs/artifact-usage.md)
  and the [release checklist](docs/releasing.md) cover work on this repository.

Licensed under [MIT](LICENSE).
