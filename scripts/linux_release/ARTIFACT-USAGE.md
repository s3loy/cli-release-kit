# Local Linux rehearsal packages

These unsigned files are for local testing. They do not grant permission to
publish a release. The supported 0.1 installation path remains a source build.

Open the accompanying `accepted/distribution.html` to review the three
candidate files, their members, hashes and tested environments offline.
From a trusted installation, run
`relship-lab distribution report --linux-run /path/to/run` to recheck them.
For a consumer project, point `--attempt` at its completed attempt instead.

## Check the files

Use the package directory for your architecture. In a complete directory run
`sha256sum -c SHA256SUMS`. For a single file, keep its matching `.sha256`
sidecar and run `sha256sum -c FILENAME.sha256`. Compare the manifest against
an independently trusted copy before running code. Local checksums detect
changed bytes but cannot authenticate the distributor.

The tar.gz contains a top-level directory with both programs. Extract it into
a fresh location. Run `./relship --version`, `./relship --help` and
`./relship-lab build-info --json` from that directory. The first command is
the stable entry point. The lab program exposes experimental functionality.

## Check the installation

The deb and rpm install the two executables into `/usr/bin`, the license
under `/usr/share/licenses/relship` and documentation under
`/usr/share/relship`. The two package revisions test the package manager's
upgrade behavior with the same upstream version. The package revision is
recorded in `BUILD-INFO.txt`. It does not change the CLI version.

Use disposable Linux systems for installation tests. To actually build Rust
projects, supply Git, the required Rust toolchain and project dependencies.
These packages do not provide a compiler. The accompanying rehearsal report
records the tested userspaces and whether the Docker engine ran a different
CPU architecture. It makes no minimum kernel or physical CPU claim.
