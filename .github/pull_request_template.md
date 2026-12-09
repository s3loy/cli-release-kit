## Summary

Describe the problem and the implemented change.

## Release track

- [ ] `relship` Rust engine
- [ ] `cli-release-kit` Python legacy CLI
- [ ] Repository tooling or documentation only

## Verification

List the commands run and their results. Separate locally observed behavior from
hosted CI, platform, packaging, signing, and publication evidence that was not
verified.

## Release impact

- [ ] `CHANGELOG.md` is updated, or the change has no user-visible effect.
- [ ] This change does not create a tag, GitHub Release, crate publication, or
  deployment unless separately authorized.
- [ ] New Actions use immutable commit SHAs and have the minimum permissions
  required.
- [ ] Cargo package contents were checked when Rust package metadata or included
  files changed.
