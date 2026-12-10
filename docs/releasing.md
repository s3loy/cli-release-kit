# Release checklist

This checklist covers the `relship` release track. The Python
`cli-release-kit` track is independent and must not be combined with a Cargo or
GitHub artifact release.

A release is ready only when every applicable item has an evidence link or a
recorded result. A checked box without a command, hosted run, or artifact is not
evidence.

## 1. Scope and identity

- [ ] Confirm the release version in `Cargo.toml`, `Cargo.lock`, the changelog,
      and the intended tag all agree.
- [ ] Confirm the stable entry is `relship` and that `relship-lab` remains an
      explicitly experimental entry. Do not advertise a binary name that is not
      present in the built release.
- [ ] Review the stable support matrix in [support](support.md). Remove or mark
      any claim that lacks current-source evidence.
- [ ] Confirm the Python legacy version and artifacts are excluded from the
      Rust package and release archive.
- [ ] Review [compatibility](compatibility.md) for schema, protocol, saved-record,
      alias, and deprecation changes.

## 2. Source and test gates

- [ ] Run `cargo fmt --all -- --check`.
- [ ] Run `cargo clippy --locked --all-targets -- -D warnings`.
- [ ] Run `cargo test --locked`.
- [ ] Run `python3 scripts/check_repository.py --require-tracked`.
- [ ] Run `pre-commit run --all-files`.
- [ ] Run the relevant fresh-clone or real-consumer acceptance test for the
      stable path.
- [ ] Record the exact commit, toolchain, host, target, command, exit code, and
      result location. Local results remain local results.

## 3. Failure and compatibility proof

- [ ] Confirm tampered archives, extra files, wrong permissions, dirty source,
      missing inputs, and skipped-runtime results are rejected.
- [ ] Confirm an unsupported schema or engine source is rejected before an
      attempt can be reused.
- [ ] Confirm an older saved record either verifies under its documented
      contract or is rejected clearly.
- [ ] Confirm user-facing errors include the next actionable step.
- [ ] Confirm no experimental command is presented as part of the stable
      quickstart.

## 4. Hosted CI

- [ ] Open the actual workflow run for the release commit.
- [ ] Confirm every claimed platform job passed; distinguish skipped and failed
      jobs from passed jobs.
- [ ] Confirm the Windows job's stated subset is not described as full Windows
      qualification.
- [ ] Confirm workflow Actions are pinned to immutable commit SHAs and
      permissions remain read-only unless a separately reviewed publication
      workflow requires more.
- [ ] Attach or link the workflow run result in the release review.

## 5. Release artifacts

- [ ] Run the release workflow from the reviewed commit or matching version tag.
- [ ] Confirm both binaries report `relship <version>` and
      `relship-lab <version>` on Linux, macOS, and Windows.
- [ ] Confirm each archive contains both binaries, README, CHANGELOG,
      SECURITY, LICENSE, `BUILD-INFO.txt`, and `ARTIFACT-USAGE.md`.
- [ ] Confirm each archive has a SHA-256 file and the combined manifest verifies
      all native archives.
- [ ] Confirm `BUILD-INFO.txt` records the expected source commit, target,
      runner, Rust version, both binary hashes, and `Cargo.lock` hash.
- [ ] Download the generated artifacts from the hosted run and follow
      [artifact usage](artifact-usage.md). Do not substitute a local build.
- [ ] Confirm the workflow did not create a GitHub Release, tag, crate, or
      secret-backed publication.

## 6. Documentation and publication decision

- [ ] Update `CHANGELOG.md` with user-visible changes and known limitations.
- [ ] Confirm README quickstart, help output, support matrix, status, and release
      notes describe the same stable path.
- [ ] Record the artifact retention period and supported acquisition method.
- [ ] State clearly whether source installation remains the only supported
      acquisition method or a published artifact has been approved.
- [ ] Complete the maturity delta in [maturity](maturity.md); do not raise a
      score without linked evidence.
- [ ] Obtain separate authorization for tags, GitHub Releases, crates.io, other
      package registries, deployment, or production publication.

## Current boundary

The release workflow may build and upload Actions artifacts. It does not publish
a GitHub Release or promote an artifact into the support matrix. Hosted run
[48456964037](https://github.com/s3loy/cli-release-kit/actions/runs/48456964037)
passed for commit `2ab7398`; all three artifacts were downloaded and verified,
but they remain evidence candidates until a release decision explicitly names
them supported distributions.
