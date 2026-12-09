# External consumer examples

## Independent Rust archive consumers

The two `release.toml` files use `relship` directly. They retain
the full archive resource sets from the legacy experiments: git-cliff ships its
three binaries and ten resources; xh ships its binary and ten resources. These
contracts target **GNU Linux ARM64** and do not configure native packages.
The Rust engine does not require cargo-dist, nFPM or the legacy dist Cargo profile.

Start from the fixed upstream commits in the table below. For git-cliff, copy
only `release.toml`, `release/prepare-engine.py`, `release/smoke.py` and
`release/smoke-cliff.toml`. For xh, copy `release.toml` and `release/smoke.py`.
Leave upstream Rust source and Cargo.lock unchanged. Add any worker resource
limits, such as `[build] jobs = 2`, to a tracked `.cargo/config.toml`. Commit
the consumer contract, hooks and local Cargo config before planning. Keep the
legacy profile, TOML and package YAML out of this fresh Rust-only setup.

git-cliff's prepare hook runs the upstream generators using `KIT_TARGET` and
the release profile. Its `version-binaries = ["git-cliff"]` selects the main
version interface; the product check executes both archived generators and
validates five shell completions and a manpage. All three binaries remain in the
archive. xh selects `native-tls` with defaults disabled, proves system OpenSSL
linkage with readelf/ldd, sends HTTP and trusted-CA HTTPS JSON requests, and rejects
an untrusted CA. Its unused upstream source symlinks remain untouched and are
fingerprinted as link text, never packaged as resources.

Use a matching ARM64 Linux worker with Rust/Cargo, Python 3.12+, Git, system
OpenSSL development/runtime files, pkg-config, readelf/ldd and openssl. The builder
environment described below supplies these prerequisites. The Rust path does not
need the Docker socket or native package installation hooks. Pin the actual
worker image ID and record toolchain/package versions for each attempt.

The generic public-CLI evidence driver runs doctor, plan, rehearse, verify,
Python tarfile inspection, a second verify with only Git in PATH, and negative
checks for modified archives and extra files:

```sh
python3 /ABS/PATH/cli-release-kit/tests/rehearse_engine_consumers.py \
  --engine /ABS/PATH/relship \
  --project /ABS/PATH/git-cliff \
  --output /ABS/PATH/evidence/git-cliff/attempt-1
```

The output parent must exist; the attempt directory must be absent. Repeat for
xh in its own checkout. Use one active attempt per consumer checkout because
prepare hooks own shared generated directories under that checkout's `target/`.
Raw evidence keeps plan/receipt/command logs and the independent archive/member
checks. Success here establishes native archive/product behavior on the tested
worker; it does not reuse the older deb/rpm results as Rust-engine package proof.
The [Rust consumer evidence index](../../docs/engine-consumer-results.json) records
the tested engine/source/image identities, product assertions and raw-log hashes.

## Legacy Python consumer overlays

These are local rehearsal overlays for fixed upstream versions, not upstream
release configurations or supported distribution packages. Copy an overlay into
a fresh source checkout. No upstream Rust source, lockfile or license text is
vendored here. The three-line Cargo profile addition is the only Cargo edit:

```toml
[profile.dist]
inherits = "release"
```

| Overlay | Source | Purpose |
| --- | --- | --- |
| `git-cliff/` | [orhun/git-cliff v2.14.2](https://github.com/orhun/git-cliff/tree/5d996de8220d26c0cb8ff329d31791570cab262f) | Real workspace; three shipped binaries; upstream man and five-shell completion generators |
| `xh/` | [ducaale/xh v0.26.2](https://github.com/ducaale/xh/tree/3255393e10e5d2ed4c49eb036c0c7679d4653796) | `native-tls` with default features disabled; actual system OpenSSL linkage and local HTTP/HTTPS tests |

Each overlay supplies the standard kit TOML, native dist TOML/nFPM YAML and
product-owned resource/behavior/install hooks. They use **GNU Linux ARM64** and
**deb + rpm**. They do not establish other architectures, musl portability,
Homebrew, SBOM generation or official upstream support. The generic framework
contains no branches for these product names.

The two Dockerfiles under `environment/` define the tested builder/Debian runtime
and Fedora runtime prerequisites. Build them on an ARM64 Docker host, or with an
explicit compatible `--platform linux/arm64`. Their base images are digest-pinned;
APT/DNF installs resolve current distribution packages. Record resulting image
IDs and package versions for each new attempt. Run these commands from this
directory.

```sh
docker build -f environment/Dockerfile -t cli-release-kit-consumer-debian:local .
docker build -f environment/Fedora.Dockerfile -t cli-release-kit-consumer-fedora:local .
docker image inspect cli-release-kit-consumer-debian:local --format '{{.Id}}'
docker image inspect cli-release-kit-consumer-fedora:local --format '{{.Id}}'
```

Set `REHEARSAL_DEB_IMAGE` and `REHEARSAL_RPM_IMAGE` in each overlay's
`packages.smoke.env` table to those immutable local IDs. The checked-in values
record this machine's successful test images; they are **not public registry
references** and cannot be pulled on another computer. No Python edit is needed.
Keep both formats and their file/byte/behavior assertions enabled.

The package hook expects the builder's workspace bind mounted as `/work`, with
consumer checkouts `/work/git-cliff` and `/work/xh`, and evidence below `/work`.
The builder uses Docker CLI with the local Docker socket to start disposable
matching installation containers. Those child containers receive only the
read-only workspace bind, no Docker socket, and no network. Use this trusted
local test environment for these example hooks; it is not an untrusted-code
sandbox or a recommendation to expose a Docker socket in pull-request CI.

Install Python 3.12+, this kit wheel and the checksum-verified native ARM tools
from the root `tools.json` in the builder. Set `OPENSSL_NO_VENDOR=1` (also defined
in the builder image), and keep its system OpenSSL development libraries,
`pkg-config`, `readelf`, `ldd` and `openssl` available. Keep a single shared Cargo
cache and `CARGO_BUILD_JOBS=2` if resources are limited. Copy the project overlay,
append the Cargo profile, then run the public entry; no separate build driver is
used. A concrete builder launch from the host is:

```sh
REHEARSAL_WORKSPACE=/ABS/PATH/containing/git-cliff-and-xh
REHEARSAL_TOOLS=/ABS/PATH/verified-linux-arm64-tools
REHEARSAL_SOCKET=/var/run/docker.sock
KIT_CHECKOUT=/ABS/PATH/cli-release-kit
KIT_PYTHON=/ABS/PATH/kit-venv/bin/python
"$KIT_PYTHON" -m pip install build==1.3.0
"$KIT_PYTHON" -m build --wheel --outdir "$KIT_CHECKOUT/dist" "$KIT_CHECKOUT"
docker run --rm --interactive --tty --name cli-release-kit-local \
  --mount "type=bind,source=$REHEARSAL_WORKSPACE,target=/work" \
  --mount "type=bind,source=$REHEARSAL_TOOLS,target=/tools,readonly" \
  --mount "type=bind,source=$KIT_CHECKOUT,target=/kit,readonly" \
  --mount "type=bind,source=$REHEARSAL_SOCKET,target=/var/run/docker.sock" \
  --workdir /work cli-release-kit-consumer-debian:local bash
```

Use the actual Unix socket of the local Docker context on Docker Desktop.
The workspace must already contain the two fixed-version source checkouts with
their overlays/profile applied; the tools bind must contain `dist` and `nfpm`.
`KIT_PYTHON` is the host's development venv from the root installation guide.
Inside the builder, install the wheel into a separate venv, then run:

```sh
python3 -m venv /work/kit-venv
/work/kit-venv/bin/pip install /kit/dist/cli_release_kit-*.whl
export PATH="/work/kit-venv/bin:$PATH"
export CARGO_HOME=/work/cargo-home
export CARGO_TARGET_DIR=/work/build-cache
```

The same public commands exercise preparation, native builds and install hooks:

```sh
cli-release-kit doctor --project /work/xh --dist /tools/dist --nfpm /tools/nfpm
cli-release-kit plan --project /work/xh --dist /tools/dist --nfpm /tools/nfpm
cli-release-kit rehearse --project /work/xh --dist /tools/dist --nfpm /tools/nfpm \
  --output /work/evidence/xh/attempt-1
cli-release-kit verify --project /work/xh --output /work/evidence/xh/attempt-1
```

Repeat with `/work/git-cliff` and a fresh evidence directory. Its prepare hooks
run the **upstream** completion/man generators with explicit `OUT_DIR`, then
cargo-dist builds all three native binaries. `xh` checks `readelf`/`ldd` for OS
`libssl.so.3` and `libcrypto.so.3`, sends JSON POST requests to local HTTP and
trusted-CA HTTPS servers, and rejects an untrusted CA. Package hooks perform
normal `dpkg -i`/`rpm -i`, verify installed bytes/resources/links, repeat product
behavior and remove the packages. They never bypass dependency checks.

The evidence index in `docs/consumer-cli-results.json` records actual code,
source commits, overlays and results. Local success is not hosted CI success or
production publication approval. The framework's native checksum and final
selection checks remain enabled throughout.
