# External consumer examples

These schema-1 `relship` contracts build and verify native archives. Each
example pairs a pinned checkout with a `release.toml` and product-specific
checks. The checked-in target is **GNU Linux ARM64**.

| Consumer | Upstream commit | Archive contents |
| --- | --- | --- |
| `git-cliff/` | [orhun/git-cliff v2.14.2](https://github.com/orhun/git-cliff/tree/5d996de8220d26c0cb8ff329d31791570cab262f) | Three binaries, a man page, five shell completions and four documentation and license files |
| `xh/` | [ducaale/xh v0.26.2](https://github.com/ducaale/xh/tree/3255393e10e5d2ed4c49eb036c0c7679d4653796) | One binary, a man page, six shell completions and three documentation and license files |

## Prepare a checkout

Start from the linked commit. Copy the example's `release.toml` and `release/`
directory into the checkout root. Leave the upstream Rust source, manifests and
`Cargo.lock` unchanged. The optional `.cargo/config.toml` sets `build.jobs = 2`.
Merge this setting if the project already has a Cargo config. Commit the
contract, hooks and any Cargo config in the consumer checkout before planning.
For a GNU Linux x86_64 worker, change the single target in the copied
`release.toml` to `x86_64-unknown-linux-gnu` before recording the checkout.
Keep the two target configurations in separate consumer checkouts.

- **git-cliff** runs its upstream generators with `KIT_TARGET` and the release
  profile. The version check selects the main binary. The smoke test runs both
  archived generators and checks the generated man page and five completions.
- **xh** builds with `native-tls` and default features disabled. The smoke test
  checks system OpenSSL linkage using `readelf` and `ldd`, sends JSON requests
  over HTTP and HTTPS with a trusted local CA, and rejects an untrusted CA.
  Unused upstream symlinks remain in the source fingerprint and outside the
  archive.

## Run the checks

Use a matching Linux worker with `relship`, Rust, Cargo, Python 3.12+, Git,
OpenSSL development and runtime files, `pkg-config`, `readelf`, `ldd` and
`openssl`. Set `OPENSSL_NO_VENDOR=1` to use the system OpenSSL installation.
The optional [builder image](environment/Dockerfile) supplies the prerequisites
apart from the `relship` binary. Build it from this directory and record the
image ID and toolchain versions for each attempt.

```sh
docker build --platform linux/arm64 -f environment/Dockerfile -t relship-consumer:local .
docker image inspect relship-consumer:local --format '{{.Id}}'
```

For x86_64, use `--platform linux/amd64` and a separate image tag. An
emulated container can test the archive and the checks inside that userspace.
Record it as emulated when the Docker server CPU differs from the target.

Run the [consumer driver](../../tests/rehearse_engine_consumers.py) on the worker
with an existing output parent and a fresh attempt directory. Repeat for `xh`
with its own checkout and output path. Run one attempt at a time per checkout
because the preparation hooks share generated directories under `target/`.

```sh
python3 /ABS/PATH/cli-release-kit/tests/rehearse_engine_consumers.py \
  --engine /ABS/PATH/relship \
  --project /ABS/PATH/git-cliff \
  --output /ABS/PATH/evidence/git-cliff/attempt-1
```

The driver runs `doctor`, `plan`, `rehearse` and `verify`. It independently
inspects archive contents with Python's `tarfile`, repeats verification with
only Git in `PATH`, checks that tampering and extra files are rejected, then
restores and verifies the archive. The attempt directory contains the plan,
receipt, command logs and `results.json`.

From the consumer checkout, inspect the files the driver actually packaged.
Use the nested `attempt/` directory for the verified output.

```sh
relship-lab distribution report \
  --attempt /ABS/PATH/evidence/git-cliff/attempt-1/attempt \
  --format html --output /ABS/PATH/evidence/git-cliff/packages.html
```

The [distribution guide](../../docs/distribution.md) shows how to compare
the same inventory with GitHub and observe downstream versions on Repology.

The [2026-12-12 comparisons](../../docs/distribution.md#read-a-real-comparison)
show two ways that a local package can differ from upstream. The xh GNU
archive had no matching release filename. The git-cliff ARM64 filename
matched but its bytes differed. Both local archives passed the behavior
tests. Neither qualified as an identical copy of an upstream asset.

In the [2026-12-12 run](../../docs/linux-self-release-results.json), the
`relship` binary from each Linux archive built both projects from clean
clones. The 11-file xh and 13-file git-cliff archives passed the checks on
ARM64 and emulated x86_64. Each entry records the executable hash, project
commit, archive digest and comparison with the public release.

[Earlier runs](../../docs/engine-consumer-results.json) identify their own
engine, source commits, worker image, checks and log hashes. Installing native
packages of xh or git-cliff and publishing them are outside this test.
