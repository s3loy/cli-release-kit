# Worker results, recovery and trusted preparation

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

Execution protocol 3 uses the existing schema 2 `release.toml`. It adds worker
assignments, completed-unit checkpoints, candidate imports and policy-authorized
result collections. A unit is one product and target combination. Each worker
runs its assigned units serially; independent workers can run concurrently.

The engine prepares and verifies the artifact set. The separate
[GitHub draft adapter](github.md) consumes a verified collection for upload.
This worker protocol does not provide GitHub OIDC attestation verification or qualify a
platform merely because its target appears in a plan. Signing uses project-owned
Ed25519 keys. This guide retains the protocol 3 contract. For multiple formats,
separate payload/package checkpoints and Linux native packages, see
[schema 3 / protocol 4](delivery.md). Local parallel scheduling remains separate
work.

## Plan and assign

Initialize and review a schema 2 consumer as described in the
[Rust and Go guide](multilang.md), then commit the configuration and inputs.
Generate a protocol 3 plan from the Git root:

```sh
relship-lab plan --protocol 3 --output target/release-kit/plan-v3.json
relship-lab assign \
  --plan target/release-kit/plan-v3.json \
  --unit go-cli-macos-aarch64 \
  --output target/release-kit/go-assignment.json
```

Use unit IDs from the plan's `units` array. Repeat `--unit` to select several;
omitting it selects all units. Assignments contain a canonical, nonempty selection
and bind the complete plan ID. They do not rewrite the approved plan. A worker
only probes tools needed by its selected products: a Go assignment does not
require Cargo or rustc, and a Rust assignment does not require Go.

The machine creating the full plan needs the tools required to resolve all
products. Workers need Git, the saved plan, the same committed source bytes and
their selected toolchains. Automatic checkout filters, including CRLF conversion,
remain unsupported. Use an appropriate checkout configuration on Windows.

The plan binds an engine source identity derived from the Rust sources, build
script, Cargo manifest and lockfile. Execution and recovery require that approved
identity. Each record separately saves the actual worker executable digest and
tool observations. Platform-specific binary digests need not be equal. Compatible
readers can inspect and verify old producer records without pretending to be
that producer; they do not gain permission to execute its plan.

## Run and inspect

```sh
relship-lab worker \
  --plan target/release-kit/plan-v3.json \
  --assignment target/release-kit/go-assignment.json \
  --output target/release-kit/go-attempt
relship-lab status --output target/release-kit/go-attempt
relship-lab status --output target/release-kit/go-attempt --json
```

Use a fresh attempt path whose parent exists. Outputs can be outside the source
checkout or below its ignored root `target/` directory. Every invocation checks
out the exact planned commit into its own source directory and has separate work,
staging and logs. Preparation and checks run from that isolated Git root.
`KIT_PROJECT_DIR`, `KIT_PRODUCT_DIR` and the other hook paths refer to this
invocation, not the original checkout.

A successful worker automatically exports `ATTEMPT/result`. An explicit export
to another fresh directory is also available:

```sh
relship-lab export \
  --attempt target/release-kit/go-attempt \
  --output target/release-kit/go-result
```

The bundle carries the full immutable plan, assignment and completed-unit records,
plus only their declared archive files. It omits source checkouts, scratch build
directories and bulk logs. All paths, file sets, sizes and digests are checked;
links, unknown members and ambiguous JSON objects are rejected.

## Recover an interrupted attempt

The attempt keeps `plan.json`, `assignment.json`, `receipt.json`, `invocations/`
and `units/`. A unit checkpoint becomes reusable only after its entire chain has
completed: preparation, builds, archive checks, version checks and behavior checks.
The checkpoint includes archive bytes, member digests, task outcomes and tool
identities. Signed attempts also sign each checkpoint before committing it.

```sh
relship-lab resume --output target/release-kit/go-attempt
```

Resume acquires the attempt's advisory writer lock, revalidates the source,
assignment and committed checkpoints, and probes the current tools before reuse.
A second writer is rejected. Changed checkpoint bytes, missing evidence or changed
tool identities fail instead of relabeling old results. If a checkpoint committed
just before the engine stopped, resume can recover it even when the final receipt
update did not persist.

Unfinished work runs in a new invocation. Old directories and logs stay available,
and completed units keep their original record identities. The engine does not
infer success from a command exit log or a half-written archive.

For an incomplete unit that declares preparation or check hooks, the default
state is `needs-decision` once any task in that unit has started. This conservative
rule also covers failures before the first hook runs. Review possible side
effects, then explicitly permit that unit's retry:

```sh
relship-lab resume \
  --output target/release-kit/go-attempt \
  --allow-retry go-cli-macos-aarch64
```

A workflow can declare replay-safe units when creating the assignment with
`--retry-safe-unit UNIT`. That declaration is bound into its ID. It covers all
hooks for that unit; do not declare it for scripts with unresolved external
operations. Units without such hooks use the conventional assumption that their
build can be repeated. Cargo build scripts and other trusted build code may
still have side effects. Recovery does not provide exactly-once execution.

A killed engine can leave descendants running. Recovery uses a fresh checkout
and work paths rather than killing a PID whose ownership it cannot establish.
It does not provide an OS sandbox or clean up arbitrary external side effects.
The status command reports the last saved snapshot, not process liveness.

`--skip-runtime` is fixed by the assignment and yields `build-only` checkpoints.
Resume cannot upgrade them to runtime-checked evidence. Old schema 1/2 attempts
retain their original verification path and are not converted into protocol 3
checkpoints.

## Receive external candidates

```sh
relship-lab import \
  --plan target/release-kit/plan-v3.json \
  --bundle downloaded-go-result \
  --output target/release-kit/go-candidate
```

Import copies a verified snapshot beneath `OUTPUT/bundle` and writes a
`candidate.json` marker. It does not execute supplied binaries or scripts.
Candidate receipt fields and contributed public keys cannot grant trust. Imports
remain candidate data even if they carry signatures; collection assembly applies
an explicit project policy independently.

## Rebuild under project control

Create a project signing key outside the consumer source tree. Keep the private
file in a protected workflow or operator environment. Register only its public
key in the project's trust policy.

```sh
relship-lab keygen \
  --private-key ../release-keys/project.key.json \
  --public-key ../release-keys/project.pub.json
```

Both parent directories must already exist, and key outputs must be unused. On
Unix the private file is created with mode 0600; loading rejects group or other
access. Protect the corresponding ACLs on Windows. The public file is JSON with
`schema` and `public_key`; it contains no secret material.

A project-controlled job rebuilds reviewed source from the approved plan:

```sh
relship-lab rebuild \
  --plan target/release-kit/plan-v3.json \
  --candidate target/release-kit/go-candidate \
  --key ../release-keys/project.key.json \
  --output target/release-kit/trusted-go-attempt
```

Without `--unit`, a candidate supplies the selection; without a candidate, all
planned units are selected. Repeated `--unit` can narrow it. Rebuild never executes
candidate code. It runs the approved source and hooks in a fresh invocation,
signs completed units and exports `OUTPUT/result`. Source and build scripts are
trusted code: never give this key to a job executing unreviewed contribution
source. The key is not added to command environments or result bundles.

Each signed unit binds the plan, assignment, engine source identity, task closure,
tool observations and exact archive. Candidate comparisons also bind the original
bundle ID and selected digests. `candidate_match=true` records equal archive
bytes; `false` records a different, newly built result. Both describe the fresh
project rebuild. Ordinary runtime checks alone do not establish that contributed
binary bytes came from the declared source.

A signed attempt can resume with the same `--key`; its existing checkpoints must
carry valid signatures from that key. The same hook-retry rules apply. An unsigned
candidate attempt cannot be upgraded by supplying a key during resume. Start a
fresh `rebuild` instead.

## Merge the complete set

A trust policy uses schema 1. Copy the public key from the generated public JSON
into a reviewed policy file:

```toml
schema = 1

[[trusted-keys]]
public-key = "replace-with-the-64-character-public-key"
products = ["go-cli"]
targets = ["macos-aarch64"]
```

Optional `source-commit` and `engine-source-id` pin narrower scopes. Empty product
or target arrays permit all units in the explicitly supplied plan. Add entries
for the project keys responsible for other units. The policy is an operator input,
not a trust file taken from a candidate bundle. Removing a key or changing its
scope affects later verification with that policy.

```sh
relship-lab merge \
  --plan target/release-kit/plan-v3.json \
  --result target/release-kit/trusted-go-attempt/result \
  --result trusted-rust-result \
  --policy release-trust.toml \
  --output target/release-kit/collection
relship-lab verify \
  --output target/release-kit/collection \
  --policy release-trust.toml
```

Merge checks each result and signature against the explicit current policy. Every
planned unit must appear exactly once; duplicate bundles, repeated units, missing
units, conflicting results and signed build-only evidence are rejected. Worker
observations remain separate, including probes with the same task ID on different
machines. Tools and hosts are evaluated per unit rather than forced into one
cross-platform toolchain string.

The collection preserves witness bundles and contains the selected archives with
an exact `SHA256SUMS`. It is built and reverified in a private sibling directory
before atomic installation at the requested output. Failed preparation leaves no
public collection at that path. A successful collection has status `prepared`
and `publication_ready=false`; it is not a record of remote publication.

Verification needs the source checkout and Git, the explicit trust policy and
artifact bytes, but no Rust/Go compilers or network. `verify` on a local worker
attempt checks consistency without a policy; this does not authorize publication.
A collection always requires `--policy`.

Bundle and collection snapshots are limited to 10,000 files and 2 GiB; individual
files are limited to 512 MiB and JSON to 16 MiB. Existing archive inspection limits
also apply. Checkpoint/snapshot writes synchronize files and atomically replace
records, with directory synchronization on Unix. These mechanisms target process
interruption; filesystem and platform behavior still governs power-loss durability.


## Acceptance evidence

The [protocol 3 acceptance record](cohort-results.json) includes source fingerprints,
checks and local evidence paths. A GoAWK v1.30.1 plan was completed by native
macOS ARM64 and Linux ARM64 workers, then merged and verified with Git available
and Rust/Go compilers absent. Independent archive inspection checked the member
set, resource bytes and executable format. A forced engine kill left a child
running; resume preserved the completed unit and used a fresh invocation for the
remaining work. The owned test child and container were cleaned up afterward.

The Rust tests also exercise mixed Rust/Go assignments, candidate handling,
policy checks and recovery failures. This acceptance does not qualify Windows,
x86_64, dependency-heavy Go modules, hosted workflows or publication.
