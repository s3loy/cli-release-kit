# Changelog

All notable changes to `relship` are recorded here. The project follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

No `relship` version has been tagged or published yet. An entry under a version
heading below will only be treated as released when the corresponding release
and artifacts exist.

## [Unreleased]

### Added

- A manual and `v*` tag-triggered workflow now builds native Linux, macOS, and
  Windows release archives in GitHub Actions.
- Release archives include the canonical `relship` binary, license, README,
  changelog, security policy, and build provenance. Each archive has a SHA-256
  checksum, and a separate manifest checks every archive from all matrix jobs.
- Added a security reporting policy and a pull request release-impact checklist.

### Changed

- Cargo package metadata now identifies the canonical GitHub repository and
  project homepage.

### Security

- Updated `zip` to 9.0.5 to address the open Dependabot advisories for unsafe
  extraction, parser differentials, and decompression denial of service.

[Unreleased]: https://github.com/s3loy/cli-release-kit/commits/main
