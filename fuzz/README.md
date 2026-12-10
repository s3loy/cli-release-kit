# Fuzzing

These harnesses target the untrusted-input boundaries used by `relship`:
`release.toml` parsing, strict JSON records, TAR.GZ/ZIP inspection, and safe
path joining. They are a separate Cargo workspace so normal product builds and
`cargo test` keep the Rust 1.96 MSRV.

Use the pinned nightly only for fuzzing:

```sh
rustup toolchain install 1.96.0 --profile minimal
rustup toolchain install nightly-2026-06-07 --profile minimal \
  --component llvm-tools --component rust-src --component rustfmt
cargo +1.96.0 install cargo-fuzz --version 0.13.2 --locked
cd fuzz
cargo +nightly-2026-06-07 fuzz build
cargo +nightly-2026-06-07 fuzz run release_config -- -max_total_time=30
```

CI runs every target for a short smoke interval. Seed corpora are intentionally
checked in; new crash/timeout artifacts must be minimized and committed under
`fuzz/corpus/<target>/` before the finding is considered fixed.
