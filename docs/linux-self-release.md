# Rehearsing a Linux distribution of relship

This repository task builds **relship itself** from a snapshot of the engine source.
It produces a local, unsigned tar.gz, deb and rpm for one GNU/Linux target, then
tests those exact files in disposable containers. It uses the Rust archive
writer, native package writer, independent package readers and ELF checks from
the engine. It adds no command or format to the stable schema-1 contract.

## Find the files

After a run completes, open `accepted/distribution.html`. Select a filename
to see its members, permissions, SHA-256 values and tested systems. The
archives and package files are in `accepted/packages/`. Keep `inputs.json`,
`accepted/result.json`, the HTML and the six runtime logs for verification.
The directory `accepted/upgrade-from/` contains only the inputs for upgrade tests.

For a combined view of both architectures, use the
[distribution guide](distribution.md#inspect-the-linux-distribution-of-relship).
It also shows how to check an already published GitHub release and compare
downstream package versions without uploading anything.

## Run one architecture

From the root of this repository, with the pinned Rust toolchain, Git, Python
3.12 or later, curl and a running local Linux Docker engine, run the following
command. Use a fresh output directory. The host packager runs on macOS or
Linux on ARM64 or x86_64. The builder runs with the caller's numeric user and
group IDs and must be able to write to the mounted output directory. Rootless
Docker and user-namespace remapping have not been validated.

```sh
python3 -B -m scripts.linux_release --arch aarch64 --output target/linux-arm64
```

To test the other architecture, use a separate output directory.

```sh
python3 -B -m scripts.linux_release --arch x86_64 --output target/linux-x86_64
```

Omitting `--arch` selects the Docker engine's architecture. Running a foreign
image requires an emulator already configured on that engine. The result
records both architectures and the `cross_architecture` flag. For a native
release decision, repeat on a matching Linux worker. The task does not install
an emulator, change the Docker daemon or modify host package databases.

The default is four Cargo build jobs. Use `--jobs 2` to reduce concurrency.
The first run needs network access to acquire the locked Cargo dependencies,
the pinned container images and the checked Rust and nFPM archives. The
archives are cached under `target/linux-release-inputs`. Use `--cache` to
choose a separate cache. After warming the caches, add `--offline` to require
that all inputs are already present. The Linux compilation and every package
check run without networking in either mode. In the working tree, put both
the output and tool cache in dedicated subdirectories of `target/`.

## Test local changes

By default the task takes the engine and four project documents from a Git
archive of HEAD. Changes to those files stop the run before compilation.
For a local development build, explicitly select the working tree.

```sh
python3 -B -m scripts.linux_release --working-tree --arch aarch64 --output target/linux-dev
```

This mode copies the current `Cargo.toml`, `Cargo.lock`, `build.rs`, `src/`,
`rust-toolchain.toml`, license, README, changelog and security policy. It
includes non-ignored new files under `src/`, skips deletions and rejects
links and special files. Neither mode stages files or creates a commit.
In working-tree mode the report sets `commit` to null. The shipped
`BUILD-INFO.txt` records `source_commit=uncommitted`, the base commit and the
snapshot SHA-256. The base commit supplies the timestamp for packaging.
Compare the snapshot digest across architectures before combining results.

## What the task checks

1. Record the source snapshot, version, lockfile digest and engine source ID.
   The Git directory, credentials and Docker socket stay outside the containers.
   Capture the rehearsal scripts' separate hashes, including the packaging
   helper and the [guide included in each package](../scripts/linux_release/ARTIFACT-USAGE.md).
2. Vendor the locked dependency graph. Verify Rust component archives against
   the recorded channel manifest. Use the corresponding pinned manylinux2014
   image to build optimized `relship` and `relship-lab` executables once.
   Check their version, target and engine identity. These are the only two
   programs installed by the packages.
3. Check the ELF architecture, dynamic loader, system-library dependencies
   and versioned glibc requirements before packaging. Reject incompatible
   programs instead of raising the glibc baseline. Assemble the tar.gz and
   use nFPM 2.49.0 for the two native formats. Read back the files and
   compare inventory, metadata, permissions and hashes to the build.
4. Test the following six combinations on the chosen architecture. Each check
   begins with a new container and checksums for the exact mounted files.

| Userspace | Archive | Native package |
| --- | --- | --- |
| CentOS 7, glibc 2.17 | Extract and run | rpm |
| Ubuntu 20.04, glibc 2.31 | Extract and run | deb |
| Ubuntu 24.04, glibc 2.39 | Extract and run | deb |

For every native combination, install the candidate from scratch and remove it.
Then install the previous revision, upgrade to the candidate, and remove it
again. At each installation verify the package manager's recorded identity,
all eight file hashes and modes, the two CLI versions and help surfaces, and
the lab build identity. Check for leftover files and records after each removal.
An unrelated sentinel file must survive. This uses the actual `rpm` and
`dpkg` databases inside the containers, with normal dependency checking.

Each successful container records a single `RELSHIP_LINUX_RUNTIME` line
immediately before its acceptance marker. It includes the observed CPU
architecture and glibc version, format, package revision and SHA-256 of the
mounted candidate. For upgrades it also includes the previous package's
SHA-256. Both offline readers compare these values to the selected packages
and runtime matrix. Logs from older runs without this record require a new
rehearsal. The records are unsigned and cannot authenticate their author.

The default upgrade is from revision 1 to 2 of the Cargo version. For example,
`0.1.0-1` and `0.1.0-2` both report `0.1.0` in the CLI. The installed
`BUILD-INFO.txt` changes so the upgrade must replace a real file. Use
`--revision N` with N at least 2 to test N−1 to N. Package revisions are
local to this rehearsal. Existing consumer protocols retain their own version
rules. This exercise does not validate a migration between application versions.

## Inspect the result

The task refuses to overwrite an existing run. It exposes `accepted/` in
one step after all six checks and a final comparison to the inspected bytes.

| Path inside the output directory | Contents |
| --- | --- |
| `inputs.json` | Source and packaging identities, host and Docker architectures, exact image and tool pins |
| `logs/` | Build and package logs plus a separate log per runtime and format |
| `accepted/result.json` | Completed checks, log hashes, payload and artifact digests, limitations and `publication_ready: false` |
| `accepted/distribution.html` | Searchable offline package, installation and checksum inventory for this architecture |
| `accepted/packages/` | The three candidate files, checksum sidecars, combined SHA256SUMS and inspection report |
| `accepted/upgrade-from/` | Prior revision used only for the upgrade exercise |

Check the selected output before copying it to a test machine.

```sh
python3 -B -m scripts.linux_release.verify target/linux-arm64 target/linux-x86_64
(cd target/linux-arm64/accepted/packages && shasum -a 256 -c SHA256SUMS)
```

To see both architectures together after verification, generate a combined
[distribution report](distribution.md) outside the package directories.

```sh
relship-lab distribution report --linux-run target/linux-arm64 \
  --linux-run target/linux-x86_64 --format html --output target/linux-packages.html
```

The verifier accepts a single run or a matched ARM64 and x86_64 pair. It checks
the source snapshot, tool and image pins, package revisions and packaging code
against the checkout. It checks all six log hashes, executable identities,
installation and removal sequences and success markers. The HTML checksum,
scripts, styles and displayed package identities are compared with the local
templates and checked files. It compares each package to the recorded inventory
and its sidecar, streams the tar.gz without extracting files, and checks both
programs and every document against the recorded payload. It then runs
`relship-lab` from the trusted checkout with Cargo in locked, offline mode.
The Rust readers open all three candidate files, including the deb and rpm,
and must reproduce the displayed inventory. No downloaded executable runs.
Use `--native` to require a matching Docker architecture and
`--commit "$(git rev-parse HEAD)"` to require a clean build of that commit.
For local changes use the same working tree that produced the packages.

On Linux, `sha256sum -c SHA256SUMS` works in the same directory. Use the
matching manifest for each architecture. If a run stops, inspect its logs,
resolve the first failure and choose another output directory. Preserve the
original evidence. A missing tool, failed upgrade or mismatching byte blocks
the result.

## Rehearse on hosted Linux workers

Manually running [repository checks](../.github/workflows/ci.yml) also runs
this task on the [GitHub-hosted Ubuntu runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)
for ARM64 and x86_64. The two jobs check the runner architecture, Docker
architecture and source commit. They keep the three candidates, checksums,
inspection report, inputs, acceptance report, offline inventory and six runtime
logs for seven days. The job summary lists the actual file names, byte sizes
and digests. Pushes and pull requests run the fast package and script checks.

Extract each Actions artifact into a separate directory, away from the
checkout's build directories and Cargo configuration. Use a clean checkout
of the reviewed workflow commit with Python 3.12+ and the pinned Rust toolchain.
If the locked dependencies are missing, run `cargo fetch --locked` from that
checkout first. Verification itself needs neither Docker nor network access.
Verify both directories before opening the downloaded pages or using the files.

```sh
python3 -B -m scripts.linux_release.verify --native --commit "$(git rev-parse HEAD)" \
  target/downloaded-arm64 target/downloaded-x86_64
```

This verifies consistency with the checkout and the retained evidence. A
checksum shipped beside an unsigned file cannot authenticate its origin. Check
the workflow owner, commit, run and artifact identity independently. The
separate release workflow still has its own archive and manifest requirements.

## Local results

The [December 19 candidate](candidate-results.json) used revision 3 on
both architectures. All twelve container checks passed. Upgrade tests used
revisions 2 and 3 built from the same source. ARM64 matched the Docker host.
x86_64 ran under emulation.

For each architecture, a separate container installed both commands from
the source archive with no network access. The source installation and the
extracted tar.gz produced the same SHA-256 for the Sparrow archive on that
architecture. Each source tree passed 40 stable-path tests. Both packaged
CLIs also built and verified the 13-file `git-cliff 2.14.2` archive for
their own targets. The earlier results below refer to a different engine
and package set.

The [2026-12-12 results](linux-self-release-results.json) record the package
names, sizes, SHA-256 values, tool versions and runtime checks for source
snapshot `b2a01a5a90d6` and engine source ID `59b821b5bb2f`. The run built
version 0.1.0 for GNU/Linux ARM64 and x86_64 on an ARM64 Docker server.
x86_64 ran under emulation.

| Candidate | ARM64 bytes | x86_64 bytes | Checks on both architectures |
| --- | ---: | ---: | --- |
| tar.gz | 8,879,095 | 9,643,882 | Extracted and ran both commands on glibc 2.17, 2.31 and 2.39 |
| deb, revision 2 | 9,146,422 | 9,761,728 | Installed, upgraded and removed on Ubuntu 20.04 and 24.04 |
| rpm, revision 2 | 9,331,019 | 10,030,222 | Installed, upgraded and removed on CentOS 7 |

Each package held eight files. Both programs, the license, README,
changelog, security policy, usage guide and build record were checked
against the package manifest. The highest glibc symbol required by either
program was 2.17 on ARM64 and 2.16 on x86_64. The oldest runtime tested
on either CPU was 2.17.

Two builds in fresh directories produced identical bytes for all six packages.
Both used the same machine, source snapshot, pinned tools, cached dependencies
and container images. Reproducibility across independent builders remains open.

In a separate check of all six deb and rpm combinations, the installed
`relship-lab` regenerated the combined two-architecture inventory and replayed a saved
[navi response](https://repology.org/project/navi/versions) with networking
disabled. The HTML inventory and the replayed JSON matched the macOS
command's offline outputs byte for byte.

A second upgrade test started from an older local build with different
executable bytes and checked both replacements. The application version
remained 0.1.0. A control binary requiring `GLIBC_2.34` failed both
the packaging check and startup on glibc 2.17. The readers also rejected
modified deb and rpm files after the surrounding hashes had been updated.

At 02:00 UTC, the [GitHub release lookup](https://github.com/s3loy/cli-release-kit/releases)
found no public release for `v0.1.0`. The [Repology project query](https://repology.org/api/v1/project/relship)
returned an empty list. The six files were local candidates. The queries
cover only the selected repository, tag and project at that time.

## Limits

This is local self-distribution evidence, separate from the
[Go fixture package tests](linux-package-current-results.json), the
[protocol 6 acceptance requirements](linux-compatibility-design.md) and the
[hosted release workflow](releasing.md). Containers share a kernel. Testing
these userspaces does not establish a minimum kernel, physical CPU, every
Linux distribution or a supported installation channel. Signing, repository
metadata, publishing and trusting downloaded binaries require separate review.
Source installation remains the supported acquisition method for 0.1.
