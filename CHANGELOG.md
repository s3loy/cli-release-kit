# Changelog

All notable changes to `relship` are recorded here. The project follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

No `relship` version has been tagged or published yet. An entry under a version
heading below will only be treated as released when the corresponding release
and artifacts exist.

## [Unreleased]

### 0.1.0 release candidate

The first candidate supports source installation and native schema-1 Rust
archives. Local archives and Linux packages are unsigned. Experimental
commands remain under `relship-lab`.

### Added

- The repository's [release.toml](release.toml) builds both commands on
  Apple Silicon. The extracted commands build and verify the Sparrow fixture
  and compare its archive with the offline inventory.
- Schema-1 plans record the engine source digest. New receipts list completed
  runtime checks in order. Recreate older plans before running them again.
  Earlier completed attempts remain readable under their [original contract](docs/compatibility.md#saved-plans-and-receipts).
- `relship init --print` previews a configuration. Repeat `--package NAME`
  to select the Cargo packages to distribute.
- Human-readable plans list cleanup directories, assets, targets and checks
  before the build. Rehearsal and verification show the resulting filenames
  and SHA-256 digests. Scripts can select `--json` explicitly.
- `relship-lab distribution report` checks completed attempts and Linux
  candidates and shows package contents, versions, targets and checksums.
  Optional read-only comparisons cover GitHub release assets and Repology
  package versions. Reports support offline HTML, JSON, Markdown and text.
- `relship-lab distribution versions` accepts a Repology project name or
  versions-page URL and supports replaying a saved API response.
- The [Linux self-distribution rehearsal](docs/linux-self-release.md) builds
  local tar.gz, deb and rpm candidates for `relship` and `relship-lab` on
  aarch64 and x86_64. It checks a glibc 2.17 baseline and exercises installation,
  package revision upgrades and removal in disposable containers.
- Current-source Linux package acceptance now generates deb, RPM, APK, pacman
  and ipk on aarch64 and x86_64 and records real package-manager lifecycle runs
  across the two hosts.
- A manual and `v*` tag-triggered workflow now builds native Linux, macOS, and
  Windows release archives in GitHub Actions.
- Release archives include the canonical `relship` binary, license, README,
  changelog, security policy, artifact instructions, and build provenance. Each
  archive has a SHA-256 checksum, and a separate manifest checks every archive
  from all matrix jobs.
- Added a security reporting policy and a pull request release-impact checklist.
- Added a product-maturity scorecard, engineering-quality gates, support and
  lifecycle policy, release checklist, artifact-consumption guide, and
  structured bug-report template.
- Split the product entry points: `relship` now exposes only the supported
  schema-1 flow, while `relship-lab` carries experimental commands. Both binaries
  are installed from source and included in release workflow artifacts.

### Changed

- Cargo package metadata now identifies the canonical GitHub repository and
  project homepage.
- Experimental guides and next-step prompts now consistently use
  `relship-lab`; the default `relship` help describes its Rust-only stable scope.
- `doctor` exits non-zero when planning is blocked, and human output now reports
  targets, required blockers, attempts, archives, and recovery actions.
- Recorded the bounded glibc 2.17 x86_64 feasibility run and clarified that the
  Linux x86_64 stable path is fixture-qualified, not a real-consumer claim.

### Removed

- Removed the Python `cli-release-kit` CLI, its cargo-dist release path and
  the `cli-release-kit-engine` compatibility binary. Use `relship` for local
  schema-1 Rust releases and `relship-lab` for experimental commands.

### Fixed

- Initialization respects Cargo’s primary binary and reports feature-gated
  binaries. Planning checks required package features. A missing package
  version uses Cargo's default `0.0.0`.
- Cleanup protects existing regular files and case variants of reserved paths.
  Rehearsal rechecks the saved plan and archive bytes after hooks. Verification
  checks the recorded host, engine digest and runtime task sequence.
- Release packaging checks the fresh installation, archive contents and both
  extracted commands before handing the files to the upload step.
- Multi-Product Rust hints select a fresh attempt directory instead of suggesting
  an existing `attempt-1`.
- CMake-only Linux users can generate a reviewed environment lock with
  `relship-lab environment import --cmake-only`.
- Tool cache directories are created with private permissions regardless of the
  caller's umask, and Docker runtime preflight now runs before bulky tool input
  acquisition.
- README and support documentation now lead with the narrow schema-1 source
  installation path and keep experimental capabilities out of the stable
  quickstart.

### Security

- Updated `zip` to 9.0.5 to address the open Dependabot advisories for unsafe
  extraction, parser differentials, and decompression denial of service.
- Updated `serde_json` to 1.0.157, `zstd` to 0.14.5, `rustix` to 1.1.6, and
  `ed25519-dalek`/`curve25519-dalek` to patched releases. RustSec audits for the
  product and fuzz lockfiles now pass with zero open Dependabot alerts.
- Added deterministic fuzz targets for configuration, JSON, TOML, TAR.GZ, ZIP,
  and safe-path boundaries, plus CI-enforced unsafe/panic and module-size
  baselines.

[Unreleased]: https://github.com/s3loy/cli-release-kit/commits/main
