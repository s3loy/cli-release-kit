# GitHub draft uploads and recovery

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

The GitHub adapter consumes a complete, policy-authorized
[worker collection](workers.md#merge-the-complete-set). It uploads its selected
artifacts and original `SHA256SUMS` to a draft on GitHub.com. Protocol 3 archive
collections and [protocol 4 multi-format collections](delivery.md) use their
respective offline verifiers before entering the same upload contract.
[Protocol 5 catalog collections](catalog.md) enter through an explicit
protocol-5 verification wrapper. Final publication is manual. It does not rebuild
products or execute consumer hooks.

## Protocol 5 collections

The existing `github plan`, `stage`, `resume`, `verify` and `status` commands also
handle protocol-5 collections. Supply the schema-5 policy that authorizes both
signing keys and the collection's exact native or emulated runtime constraints.
The wrapper verifies the complete collection, package profiles, artifact bytes
and policy before using the existing draft, upload snapshot and recovery state.
Delivery-state packets retain the original protocol-5 collection and its
validated executable modes. Runtime tools are unnecessary for these data checks.

A compatible offline reader can check historical collection data; draft writes
retain the upload plan's engine identity requirement. Uploading an emulated
collection does not change its runtime evidence into native acceptance. The
protocol-5 adapter's local checks and any retained FakeApi tests must be assessed
separately from remote GitHub acceptance. This increment has no new remote
protocol-5 acceptance claim. The historical live observations below retain their
recorded protocol and source identity.

## Credentials and inputs

By default, set `GH_TOKEN` or `GITHUB_TOKEN` in the process environment. `GH_TOKEN`
takes precedence. Use a token authorized for the target repository and the operations
you request. Creating refs, drafts and assets requires repository write access;
repository rules and workflow permissions can impose additional restrictions.
The adapter reports permission failures without broadening token privileges.

The source checkout, collection and explicit trust policy must pass the existing
offline verifier. The adapter rechecks them at each stage, resume and verify.
Keep the private build-signing key out of the upload job; only the public trust
policy is needed. Tokens are not saved in plans or receipts. HTTP debug and trace
logging is disabled at compile time to avoid exposing signed download URLs.

## Select an account

For a locally stored GitHub CLI login, pass `--account LOGIN` anywhere after
`github`. This selects that account's stored credential and verifies its actual
GitHub user identity before planning, uploading, resuming or verifying. It does
not change the globally active `gh` account. Missing accounts and identity
mismatches fail without falling back to environment tokens or another login.

```sh
relship-lab github auth accounts --json
relship-lab github --account alice auth status --json
relship-lab github --account alice auth status --repo my-org/my-cli
```

These auth commands need no source checkout or compiler. Account listing exposes
only host, login, active state and credential status. It never returns token or
credential-source fields. `gh` is needed only for stored-account selection and
listing; it supplies credentials, while the kit owns the release API operations.
The helper has bounded output and a 20-second deadline, disables interactive
prompts and automatic refresh, and reads credentials only into memory. Reauthenticate
with `gh auth login --hostname github.com` if the selected credential has expired.

Without `--account`, the environment path is unchanged and does not require a
human `/user` lookup before release operations. This supports Actions and GitHub
App installation tokens. For such credentials, `github auth status --repo OWNER/REPO`
can check repository read access even when a user identity is unavailable. Its
output distinguishes an unverified user identity from a readable repository and
always reports `write_access_checked=false`. It performs no test write.
The existing `github status` command remains a source-free, credential-free
local snapshot reader, including when `--account` is supplied.

## Organization repositories

The selected login and target repository owner are independent. A personal
account such as `alice` can target `my-org/my-cli` when its credential has the
required organization and repository access. The organization name is not a
login account. Use the same `--repo OWNER/REPO` plan argument for personal and
organization repositories.

Organization policies can require token approval, restrict credential types or
require SSO authorization. A token cannot grant more access than its owner.
Read-only auth checks do not prove release-write privileges; GitHub enforces
those on the requested operation. A confirmed SSO-required response is reported
without exposing its authorization URL. See
[organization token approval](https://docs.github.com/en/organizations/managing-programmatic-access-to-your-organization/managing-requests-for-personal-access-tokens-in-your-organization)
and [SSO authorization](https://docs.github.com/en/enterprise-cloud%40latest/authentication/authenticating-with-single-sign-on/authorizing-a-personal-access-token-for-use-with-single-sign-on).

An Actions `GITHUB_TOKEN` is scoped to the repository containing the workflow.
Cross-repository delivery needs a credential with access to the destination,
such as an appropriately installed GitHub App token. The kit does not create
Apps, grant organization permissions or bypass repository rules. See
[GITHUB_TOKEN](https://docs.github.com/en/actions/concepts/security/github_token).

## Review a draft plan

From the consumer Git root:

```sh
relship-lab github plan \
  --collection target/release-kit/collection \
  --policy release-trust.toml \
  --repo OWNER/REPO \
  --tag v1.2.3 \
  --title 'Release v1.2.3' \
  --notes-file target/release-kit/notes.md \
  --create-tag-if-missing \
  --output target/release-kit/github-plan.json
```

Planning performs read-only GitHub queries. It binds the repository's numeric ID
and name, collection and policy identities, full source commit, tag, initial title
and notes, prerelease setting, and each asset's exact name, size and SHA-256.
Review the saved JSON before executing it. `--prerelease` marks the draft as a
prerelease. Omit `--notes-file` for empty notes and `--title` to use the tag.
Keep generated notes beneath ignored `target/` or outside the checkout so that
preparing notes does not change the source bound into the collection.

The commit must already exist in the remote repository. An existing tag must
resolve to that commit; annotated tags are dereferenced with a depth limit.
Without `--create-tag-if-missing`, a missing tag fails planning. With it, stage
may create a lightweight tag at the bound commit. It never moves or deletes a
tag, and it does not push local commits. A later upload failure leaves a created
tag in place. See the [Git references API](https://docs.github.com/en/rest/git/refs).

Asset filenames must start with an ASCII letter or digit, contain only ASCII
letters, digits, dots, underscores and hyphens, and not end in a dot. This keeps
the uploaded filenames identical to the checksum manifest. Unsupported names
fail planning rather than being silently renamed.

## Upload the draft

```sh
relship-lab github stage \
  --plan target/release-kit/github-plan.json \
  --collection target/release-kit/collection \
  --policy release-trust.toml \
  --output target/release-kit/github-attempt
```

Choose a fresh attempt directory outside the collection. It contains an immutable
plan, a mutable receipt and a private snapshot of the selected upload bytes.
The source collection remains unchanged. A local advisory lock prevents two
writers using the same attempt simultaneously.
Receipts retain the most recent 10,000 audit events; archive attempts externally
when longer operational history is required.

The adapter checks repository and tag identity before writing. The draft contains
a reserved comment correlating it with this plan, collection and attempt. This
comment supports recovery; repository write access remains the remote authority.
Only the matching draft can be continued. Foreign releases or drafts sharing
the tag, duplicate candidates, changed metadata and unexpected assets cause a
conflict. The adapter never takes over an unrelated draft.

Uploads stream from the verified local snapshot with explicit content lengths.
The client uses bounded timeouts and does not automatically replay mutating
requests. Every mutation has a saved intent before it is sent. Initial notes
and the correlation comment must remain intact while this attempt is active.
Read requests retry only `429/502/503/504`, at most twice, with at most two seconds
of total backoff. Longer or unsupported `Retry-After` values fail for operator
handling instead of causing an unbounded wait.

## Recover and inspect

```sh
relship-lab github resume \
  --collection target/release-kit/collection \
  --policy release-trust.toml \
  --output target/release-kit/github-attempt
relship-lab github verify \
  --collection target/release-kit/collection \
  --policy release-trust.toml \
  --output target/release-kit/github-attempt
relship-lab github status \
  --output target/release-kit/github-attempt --json
```

Resume queries actual remote state. A saved success field alone does not authorize
reuse. An uploaded asset is reusable only when its name, state, size and SHA-256
match. When GitHub omits a usable digest, the adapter downloads the asset and
hashes its bytes. Downloads have size limits and constrained HTTPS redirects;
authorization is never forwarded to the asset storage host.

If a tag creation response is lost, the exact tag can be queried again. A matching
commit allows continuation, regardless of which concurrent request created it.
If a draft creation response is lost, the adapter searches for the unique matching
draft. An inconclusive search leaves `needs-decision`; it does not automatically
send another create request. After checking GitHub and resolving that uncertainty,
an operator can explicitly retry:

```sh
relship-lab github resume \
  --collection target/release-kit/collection \
  --policy release-trust.toml \
  --output target/release-kit/github-attempt \
  --retry-create-draft
```

An explicit retry can create a duplicate if the earlier request becomes visible
later. Multiple matching drafts are a conflict requiring operator resolution.
Same-name assets with different bytes, extra assets and incomplete `starter`
assets are also conflicts. Resolve those on GitHub, then resume. The adapter
does not delete or overwrite remote assets. GitHub documents the duplicate-name
and partial-upload behavior in the
[release assets API](https://docs.github.com/en/rest/releases/assets).

`github verify` makes remote reads without creating tags, drafts or assets.
`github status` reads only the last saved local snapshot and needs no token,
source checkout, Git, compiler or network. It reports saved state, not process
liveness or current remote state. Execution and recovery require the engine
source identity approved by the draft plan; compatible readers may inspect and
verify supported older producer records.

## Finish manually

`draft_complete` means the last remote check found the intended tag, matching
draft and exact complete asset set. Open that draft on GitHub and publish it
manually. If it has already been published manually, verification can record
`published_observed`; the adapter does not unpublish it or continue uploads.

Use repository/tag-level CI concurrency or an exclusive operator window while
uploading. GitHub asset uploads have no atomic condition requiring the release
to remain a draft between checks. The adapter checks before and after writes
and stops on observed changes, but cannot lock out independent remote writers.
Create-tag events can also interact with existing repository automation; the
result depends on the workflow configuration and token type. See
[workflow triggering](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/trigger-a-workflow).

GitHub Enterprise Server, automatic final publication, native package signing and
GitHub OIDC attestation verification remain outside this adapter. Local fault
tests exercise the protocol and HTTP boundary; they do not establish that a
particular repository's permissions, rules or hosted workflows have been qualified.
Source fingerprints, checked failure cases and local evidence paths are recorded
in the [draft acceptance record](github-results.json).

The [live acceptance record](github-live-results.json) covers an installed engine
uploading Rust and Go archives to a dedicated private GitHub.com repository,
resuming the completed draft and verifying its exact asset set. Independently
downloaded archives passed version and JSON behavior checks on macOS ARM64.
The repository, tag and draft are retained for review. This qualifies that
fixture and credential path; organization policies and other target platforms
still need their own acceptance. Stored-account checks and the later read-only
verification are recorded separately in the
[account acceptance record](github-auth-results.json).
