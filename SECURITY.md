# Security Policy

## Supported versions

No `relship` binary, crate, or GitHub Release has been published yet. Security
fixes are applied to the current `main` branch and the next explicitly declared
pre-release. Actions artifacts are build outputs, not supported releases.

The release workflow builds and checksums artifacts with read-only repository
permissions and does not read publication secrets. A checksum protects against
changed bytes relative to its checksum file; it is not a signature or an
authenticated provenance statement.

## Reporting a vulnerability

Report suspected vulnerabilities through the repository's private GitHub
security advisory form:

https://github.com/s3loy/cli-release-kit/security/advisories/new

Do not open a public issue containing exploit details, credentials, private
source, or sensitive build artifacts. If the advisory form is unavailable,
contact the repository owner privately and include only enough information to
establish a secure follow-up channel.

Please include the affected commit or version, platform, reproduction steps,
impact, and any suggested mitigation. Reports are handled on a best-effort
basis; this project does not currently promise a response or remediation SLA.

For ordinary defects, use the issue template and include the sanitized output
requested in [support](docs/support.md#reporting-a-failure).

## Scope

The policy covers `relship`, `relship-lab`, their shared Rust engine, generated
release workflows and repository release scripts. Vulnerabilities in third-party
dependencies should also be reported upstream when the issue is not specific
to this repository. Dependency update pull requests are generated through the
configured Dependabot entries, but a green update PR is not a completed security
audit.

## Distribution reports

Local inventory checks do not upload packages. Explicit online lookups send
the selected project name to Repology or the repository and tag to GitHub.
They use public HTTPS endpoints without signing in. Keep confidential names
out of these options. The [distribution guide](docs/distribution.md) explains
how to supply saved responses offline.

Review a report before sharing it. It contains artifact names, member paths,
source identities and digests. Imported metadata and local reports are
unsigned observations. Compare them with an independently trusted release
record before installing software.
