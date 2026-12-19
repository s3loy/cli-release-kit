# Release checklist

This checklist covers the `relship` Cargo package and its two Rust binaries.

A release is ready only when every applicable item has an evidence link or a
recorded result. A checked box without a command, hosted run, or artifact is not
evidence.

## 1. Scope and identity

- [ ] Confirm the release version in `Cargo.toml`, `Cargo.lock`, the changelog,
      and the intended tag all agree.
- [ ] Install from source into an empty directory. In a POSIX shell, run
      `prefix=$(mktemp -d) && cargo install --locked --path . --root "$prefix"`. Check that
      its `bin/` contains exactly `relship` and `relship-lab` (with `.exe`
      on Windows). Check the help and version output of both binaries.
- [ ] Review the stable support matrix in [support](support.md). Remove or mark
      any claim that lacks current-source evidence.
- [ ] Review [compatibility](compatibility.md) for schema, protocol, saved-record,
      command and deprecation changes.

## 2. Source and test gates

- [ ] Run `cargo fmt --all -- --check`.
- [ ] Run `cargo clippy --locked --all-targets -- -D warnings`.
- [ ] Run `cargo test --locked`.
- [ ] Run `cargo test --locked --example linux_release`.
- [ ] Run `python3 -B -m unittest discover -s tests -p 'test_*.py'`.
- [ ] Run `python3 scripts/check_repository.py --require-tracked`.
- [ ] Run `pre-commit run --all-files`.
- [ ] Run the relevant fresh-clone or real-consumer acceptance test for the
      stable path.
- [ ] Record the exact commit, toolchain, host, target, command, exit code, and
      result location. Local results remain local results.

### Local self-test on Apple Silicon

Use the checked-in [release.toml](../release.toml) from a clean clone
after installing into the temporary prefix above. The self-test runs
the same commands a consumer uses. Its [smoke check](../scripts/smoke_release.py)
runs the extracted binaries against an isolated copy of Sparrow, then
checks that the inventory matches the resulting archive.

```sh
mkdir -p target/release-kit &&
  run=$(mktemp -d target/release-kit/self.XXXXXX) &&
  "$prefix/bin/relship" doctor &&
  "$prefix/bin/relship" plan --human --output "$run/plan.json"
```

Review the plan before continuing.

```sh
"$prefix/bin/relship" rehearse --human --plan "$run/plan.json" --output "$run/attempt" &&
  "$prefix/bin/relship" verify --output "$run/attempt" &&
  (cd "$run/attempt/verified" && shasum -a 256 -c SHA256SUMS)
```

This local archive has flat executable paths and includes both user guides.
The hosted workflow builds its own archive with a versioned directory,
provenance and download instructions. It tests both extracted commands
on all three runners and exercises Sparrow on Linux and macOS. Use the
[hosted download procedure](artifact-usage.md) for those files.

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

- [ ] For Linux distribution work, run the [local self-distribution rehearsal](linux-self-release.md)
      on each intended architecture. Record the engine ID, package revisions,
      whether the run was emulated, checksums, clean installation, upgrade and
      removal results. Keep the local unsigned output separate from hosted artifacts.
- [ ] For hosted Linux evidence, run the manual repository checks at the reviewed
      commit and [verify both downloaded Linux candidates](linux-self-release.md#rehearse-on-hosted-linux-workers)
      against that checkout. Record each runner architecture and run ID.
- [ ] Run the release workflow from the reviewed commit or matching version tag.
- [ ] Compare the job summary with each downloaded archive, its size and SHA-256.
      For an already authorized public release, use the [distribution report](distribution.md)
      to separate matching assets, unverified assets and repository observations.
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

The [December 19 candidate record](candidate-results.json) describes local
tests of an uncommitted snapshot. Its fixture commit is for offline replay.
Select a reviewed project commit before applying the checklist above.

The release workflow may build and upload Actions artifacts. It does not publish
a GitHub Release or promote an artifact into the support matrix. Hosted run
[48460277373](https://github.com/s3loy/cli-release-kit/actions/runs/48460277373)
passed for commit `26697bf`. All three artifacts were downloaded and verified
for that commit. Repeat these checks for the source selected for release.
