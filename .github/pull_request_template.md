## Summary

Describe the problem, the user-visible change, and the evidence that proves it.

## Release track

- [ ] Stable `relship` engine
- [ ] Experimental `relship-lab` surface
- [ ] `cli-release-kit` Python legacy CLI
- [ ] Repository tooling or documentation only

## Maturity and quality gate

- [ ] README, help output, and the supported quickstart still describe the same
      stable `relship` path.
- [ ] Experimental behavior is not advertised as stable and, where applicable,
      the `relship-lab` integration evidence is updated.
- [ ] The support matrix, compatibility notes, changelog, or migration guidance
      was updated for any changed support boundary.
- [ ] User-facing failure paths have direct tests, including the absence of a
      false successful output selection.
- [ ] Local results are separated from hosted CI, native-platform, artifact, and
      publication evidence.
- [ ] Relative documentation links and command examples were checked.
- [ ] Release artifacts were content-checked when the release workflow changed.
- [ ] The maturity score was changed only when linked evidence was added; see
      `docs/maturity.md` and `docs/quality.md`.

## Verification

List the exact commands and results. Include the source commit, host, target,
toolchain, and evidence path for acceptance runs. Mark anything not run rather
than implying a pass.

## Release impact

- [ ] `CHANGELOG.md` is updated, or the change has no user-visible effect.
- [ ] Tag, GitHub Release, package-registry publication, and deployment remain
      separate actions requiring explicit authorization.
- [ ] New Actions use immutable commit SHAs and have the minimum permissions.
- [ ] Cargo package contents were checked when Rust package metadata or included
      files changed.
- [ ] `python3 scripts/check_repository.py --require-tracked` was run when the
      engine tracking or package boundary changed.
