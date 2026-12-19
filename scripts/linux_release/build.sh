#!/bin/bash
# Run inside the pinned manylinux2014 builder. All inputs are read-only.
set -euo pipefail
# Keep diagnostics ordered with the final marker across Docker's log streams.
exec 2>&1
[[ -f /.dockerenv && ${RELSHIP_DISPOSABLE_LINUX:-} == 1 ]]
target=$1
toolchain=$2
jobs=$3
version=$4
source_id=$5
export SOURCE_DATE_EPOCH=$6
test "$(uname -m)-unknown-linux-gnu" = "$target"
test "$(getconf GNU_LIBC_VERSION)" = "glibc 2.17"

work=$(mktemp -d)
export HOME="$work" CARGO_HOME="$work/cargo" CARGO_TARGET_DIR="$work/target"
cd "$work"
for component in rustc rust-std cargo; do
    name="$component-$toolchain-$target"
    tar -xJf "/tools/$name.tar.xz"
    "./$name/install.sh" --prefix="$work/rust" --disable-ldconfig
done
export PATH="$work/rust/bin:$PATH"
rustc -vV
rustc -vV | grep -Fx "host: $target"
rustc -vV | grep -Fx "release: $toolchain"
cargo --version
mkdir -p "$CARGO_HOME"
cat > "$CARGO_HOME/config.toml" <<'CONFIG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/vendor"
CONFIG

cd /source
cargo build --release --locked --offline --jobs "$jobs" --bin relship --bin relship-lab
cd "$CARGO_TARGET_DIR/release"
for name in relship relship-lab; do
    test "$(./"$name" --version)" = "$name $version"
    "./$name" --help > /dev/null
done
./relship-lab build-info --json --expect-source-id "$source_id" --expect-version "$version"
install -m 0755 relship relship-lab /out/
printf 'RELSHIP_LINUX_BUILT=%s\n' "$target"
