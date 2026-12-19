# Interactive terminal

> **Experimental `relship-lab` surface.** This guide is outside the 0.1
> support promise. Use `relship-lab` for the commands below; the stable
> `relship` binary rejects experimental commands with a migration hint. See
> [experimental](experimental.md).

Run `relship-lab` in a terminal to open the integrated menu. `relship-lab menu`
opens the same menu explicitly; `relship-lab settings` opens project settings first.
Use `--project PATH` to work with another project.

```sh
relship-lab
relship-lab --project /path/to/project settings
```

Use the arrow keys and Enter to choose an action. Space toggles selections in
target and unit lists. Esc or `q` returns from a selection prompt. An empty
text response cancels that action; Ctrl-C exits. Saving settings, starting a
build, and making remote changes each require an explicit confirmation.

The menu provides:

- Project initialization, target settings, and CMake build settings.
- Source-bound plan review, saving, and local or worker execution.
- Saved task status, verification, and protocol 3/4/5/6 recovery.
- GitHub account selection and draft preparation or recovery.

Explicit subcommands keep their existing behavior. With redirected input,
output, or error streams, a bare invocation prints help and exits. Explicit
`menu` and `settings` commands require terminal streams and reject `TERM=dumb`.
Automation should use the existing noninteractive subcommands.

## Project settings

Settings edits the existing `release.toml`. It preserves resources, hooks,
features, and other fields outside the selected target settings. The review
shows the complete original and proposed documents before saving. Canceling
leaves the file unchanged. Saving checks the original bytes and file identity
again before replacing it, and refuses observed concurrent edits, same-byte
file replacements, changed project directories or symbolic links. The settings
editors use the same save transaction. The candidate is written to a temporary
file, reread and validated before the final snapshot check and atomic rename;
the save preserves the original permissions. This check does not provide an atomic compare-and-swap against unrelated
writers during the final filesystem replacement.

For schema 2/3, each product can keep its existing scope, select explicit targets,
or inherit global targets. Adding a global target does not expand an explicit
product scope automatically. Removing every target from an explicit scope fails
unless a compatible replacement is selected. Rust and pure Go products use
their respective target and ABI rules.

For the older schemas, architecture names `x64` and `amd64` map to `x86_64`;
`arm64` maps to `aarch64`. Bare ARM does not select ARM64. ARM32 variants need a separate target
and ABI contract. Schema 4 provides those explicit catalog profiles.

The capability catalog distinguishes current support from planned backends.
Schemas 1/2/3 support Linux, macOS, and Windows on x86_64 and ARM64.
Linux Rust targets select GNU or musl; Windows Rust targets select MSVC.
Schema 1/2 keep fixed archives: Linux/macOS use `tar.gz` and Windows uses ZIP.
Choose **Review upgrade to schema 3** to inspect an explicit migration, then
**Choose package formats** to select global OS defaults or a product override.
Schema 3 supports tar.gz and ZIP on all three systems, plus Linux deb, rpm,
APK v2, pacman and ipk. Native selections collect missing package metadata.
Lists replace the complete selection for that scope and OS; choosing inheritance
removes a product override. The review shows the complete TOML before saving.
See the [delivery contract](delivery.md) for nFPM, version mapping and file-only
installation limits. Other OSes, architectures and installers require backend
support before selection. Schema 4 adds the cataloged Linux ARMv6/v7 and x86-32
profiles described below.

Terminal initialization first selects Rust, Go, or CMake C. Rust/Go discovery
retains schema 3; Go asks for an explicit application version. CMake asks for the
relative source directory, explicit semantic application version, and
`BINARY=TARGET` mappings. It lists visible
source-provided configure presets and accepts an optional generator. The review
shows the complete schema-5 contract before creating it without overwriting an
existing file. CMake is not run to discover targets. The explicit initialization
commands are in the [multi-language guide](multilang.md). Builder inputs must
already be tracked. Settings never creates a Git commit;
planning requires a matching, clean, committed source tree.

## Catalog settings (schema 4)

Choose **Review upgrade to catalog schema 4** to inspect an explicit conversion
from schema 1, 2 or 3. The review preserves product scopes, builder fields, hooks
and packaging metadata, and selects native runtime for existing targets. Saving
also creates the exact original `release.toml.schema-N.backup`. Review and commit
that backup, or move it into an ignored preservation directory, before planning;
an untracked backup can make the source tree dirty. Shared schema-1 hooks that
cannot be represented per product still require manual migration.

Schema-4 settings select exact [catalog IDs](catalog.md#compiler-profiles).
Target and format review shows the compiler CPU/FPU and ABI profile, package
architectures and rejection reasons. Rust and Go products keep compatible
product filters, and format lists retain their global-default/product-override
behavior. Rust soft-float ARM rejects APK and pacman; pure Go's wider package
selection still carries the distribution hardware limits recorded in each
profile.

Choose **Choose native or controlled-emulator runtime** for a selected target.
Native execution checks the observed host. Controlled emulation shows the fixed
QEMU CPU model and asks for an existing executable; GNU targets also ask for a
materialized matching loader/library rootfs. The menu inspects their identities
and shows the hashes before saving the reviewed TOML. Symlinks in that rootfs
must first be materialized as regular files. The menu does not install these
tools or qualify an untested target environment.

Existing Rust/Go initialization paths retain their schema defaults. For a new
schema-4 project through the CLI, use `relship-lab init --schema 4` with
the appropriate builder and Go application version when needed.

## CMake and compatibility settings (schema 5)

From schema-4 settings, choose **Review CMake and compatibility upgrade** to
review the explicit conversion to schema 5. Saving retains the exact original
`release.toml.schema-4.backup` and refuses to replace an existing backup. Existing
plans/receipts keep their old reader. A controlled-emulator/rootfs target needs
review before conversion because this path uses native workers.

Schema-5 settings provide compatible global targets and explicit/inherited
product scopes on Linux, macOS, and Windows for x86_64/ARM64. CMake uses Linux
GNU, Darwin, or Windows MSVC target IDs. CMake settings edit the explicit source
version, configuration, tracked configure preset, generator, complete
binary/target mapping, and cache variables. Choose **Choose Windows CRT and
review app-local DLL inputs** to review SDK provider filenames, sources,
architectures, DLL hashes, and license source/destination hashes. **Windows CRT
mode** offers **Follow project / preset (default)**, **Require static CRT**, and
**Require dynamic CRT with app-local DLL delivery**. Saving changes only
`compatibility.windows.crt` through the complete before/after document review.
An explicit conflicting CMake CRT cache variable stops the change before saving.
Removing a preset or generator is an explicit choice. A mapping must cover every declared binary exactly once.

Package settings select tar.gz/ZIP and Linux deb/rpm, with the existing
global-default/product-override behavior. Native selections ask for missing
package metadata. Other package formats retain their older execution paths.
The full-document review preserves inputs, assets, hooks, and unrelated fields.
Canceling leaves the file unchanged; the shared save transaction rejects
observed concurrent changes.

**Review broad Linux compatibility and SDK requirements** shows the selected
native targets, formats, glibc-2.17 policy, and SDK requirements. Use **Build
environments and exact toolchains** to import or inspect the lock, select compiler
versions, or choose a local profile for a target. The local override applies to
terminal plans and `relship-lab plan`. The generated CI workflow uses the default
profile. **Run project doctor** displays local readiness and compiler probes,
including checks for source closure and whether SDK paths and cached archives
are present.

**Choose source submodule policy** enables the pinned recursive Git closure.
**Inspect shared tool cache and prepare inputs** displays the cache location and
lets you explicitly prepare tool downloads or fixed public HTTPS submodules.
**Configure executable version matching** selects a full token or literal
prefix/suffix rule for a product. See the [environment guide](environments.md)
for configuration and the noninteractive commands.

macOS and Windows need reviewed SDK expectations in the environment lock or
`release-ci.toml`. Run `relship-lab ci inspect-sdk` on the native worker with the chosen SDK
roots and tool paths before importing its JSON. Native Rust and Go need their
complete toolchain roots and standard libraries. Windows dynamic CRT delivery
needs reviewed provider DLL and license pins under the environment's
`windows_runtime` policy. Use `relship-lab ci inspect-windows-runtime` with explicit SDK
redistributable directories and license files.

Use the [controlled-environment contract](linux-compatibility-design.md) for
CMake CLI initialization, dependency/license assets, source-bound plans,
checkpoints, native SDK requirements, Windows CRT/DLL delivery, and required
final-package checks. Checks use the exact source scripts, final package paths,
and reverified controlled inputs, with the same placeholder expansion in commands
and environment values. Installation checks use the declared destination.
Protocol 6 attempts use `plan`, `rehearse`, `status`, `verify`, `resume`, and `export`;
independent sealed CI collections use `ci verify-seal`. The new generated CI flow
ends with a sealed collection and has no terminal GitHub draft/publication path.
Real generated six-platform CI and platform qualification remain pending.

## Plans and build attempts

Plan review displays the source commit, execution protocol, and expected
artifacts. Choose the complete-plan view to inspect resolved products and
targets, exact commands, hooks, and input identities. Returning from review writes nothing. Saving
keeps the reviewed plan and creates a fresh path below
`target/relship/interactive/`. Building requires another confirmation and keeps
runtime checks enabled. A target still needs a compatible worker, toolchain,
SDK, and runtime environment.

For older contracts, local execution uses schema 1 or protocol 2. Protocol 3
execution creates an
assignment and a worker attempt. Select its units explicitly; retry-safe
permission is separate and starts with no units selected. A worker result is
unsigned preparation evidence until a trusted rebuild and policy merge.

Schema 3 plans use protocol 4. Plan review lists separate build and package
counts. Select build units and retry-safe permissions separately. Each selected
build produces every format planned for that build. Native builds ask whether
to use nFPM from PATH or an explicit executable path before the final assignment
review and execution confirmation.

The task menu reads the last saved snapshot. An unfinished snapshot does not
prove that a process is running. Recovery is available for protocol 3/4/5/6
attempts; schema 1 and 2 attempts require a fresh build. Worker recovery for
protocols 3/4/5 rechecks completed units and retains the engine, source, key, and
retry requirements from its contract. Verification for those protocols requires
the matching source, with no compilers or network access.
Protocol 4 review shows saved runtime choices, payload/package checkpoints and
the complete assignment. A package failure reuses a valid sealed payload;
completed payloads do not need hook retry permission. Build-only assignments
remain build-only after recovery.

Schema-4 plans use protocol 5. Review includes canonical target descriptors,
runtime constraints, build/package counts and exact package profiles. Execution
asks for local paths matching the pinned QEMU and rootfs identities when needed,
then reviews the assignment before starting. The task menu can inspect, verify
and resume protocol-5 attempts. Recovery retains each completed payload/package
and its native or emulated evidence; changing runtime mode needs a new plan.
Compatible offline verification of historical records does not authorize
execution with a different engine source identity or implementation/version.

Schema-5 plan review uses protocol 6 and shows the exact environment, build,
package, and validation graph. **Save and build this plan (environment checks
required)** keeps the reviewed plan, then asks **Build this saved qualified plan
now?** before execution. The local attempt needs its matching native host and
planned SDK/container inputs; a multi-host plan belongs in the generated CI
profiles.

For a protocol-6 attempt, the task menu provides **Verify saved qualified
evidence** and **Resume protocol 6 attempt**. Verification checks the saved plan,
package, environment, and validation bytes without running product code. Resume
requires the original matching source and rechecks completed payload/package/
validation checkpoints. Retrying an incomplete build needs explicit unit retry
permission because preparation side effects can repeat. Package/runtime-only
recovery reuses its verified payload. The menu shows the retry selection before
**Resume this qualified attempt with these explicit retry permissions?**
Protocol 6 requires every planned runtime check and rejects build-only skips.

## Accounts and GitHub drafts

Choose a stored GitHub account from safe account metadata or use environment
credentials. This selection lasts for the interactive session. It does not
switch the globally active `gh` account or store a credential in project files.
Identity and repository access checks use the existing authentication adapter.

Draft preparation requires an existing policy-authorized protocol 3, 4 or 5 collection
and its trusted policy. The menu can create a plan through read-only GitHub
queries, or review a saved plan. Review includes the repository, tag, source
commit, collection and policy identities, title, notes, prerelease status,
missing-tag policy, and exact asset names, sizes, and SHA256 values.

Staging requires a separate confirmation after review. It may create the draft,
upload assets, and create the bound tag if the saved plan explicitly permits
it. Draft recovery also requires confirmation; retrying an uncertain draft
creation is a separate choice. Final publication remains manual. See the
[GitHub draft guide](github.md) and [worker contract](workers.md) for the trust
and recovery requirements. Protocol 5 uses its schema-5 key and runtime policy
through the same reviewed draft flow; this interface description does not claim
a new remote GitHub acceptance run.

## Recorded acceptance

The [terminal acceptance record](interactive-results.json) covers the source and
flows recorded there. Later catalog behavior has separate regression coverage;
the historical record does not establish Windows terminal execution or a new
remote GitHub run.
