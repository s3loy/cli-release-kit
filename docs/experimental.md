# Experimental `relship-lab` guides

The guides below document implemented experiments outside the `relship 0.1`
support promise. Experimental commands are exposed by the separate
`relship-lab` binary. The stable `relship` command rejects them with a migration
hint. The Linux self-distribution rehearsal runs as a separate repository task.

To build and test a local tar.gz, deb and rpm of the two binaries, run
`python3 -B -m scripts.linux_release --arch aarch64 --output target/linux-arm64`
from the repository root. The [Linux self-distribution guide](linux-self-release.md)
lists prerequisites, offline operation and the x86_64 command.

For experimental work:

- do not use experimental commands in the stable quickstart;
- do not treat an older experimental `relship` invocation as a stable API;
- create a new plan for the experimental contract you are testing; and
- record the exact source, host, SDK, tool, and trust boundaries in the result.

| Experiment | Guide |
| --- | --- |
| Schema 2 Rust and pure-Go archives | [Multilanguage](multilang.md) |
| Native deb/rpm/APK/pacman/ipk packages | [Delivery](delivery.md) |
| Local Linux tar.gz, deb and rpm for relship itself | [Linux self-distribution](linux-self-release.md) |
| Package inventory, GitHub asset comparison and Repology versions | [Distribution reports](distribution.md) |
| Catalog targets and controlled runtime profiles | [Catalog](catalog.md) |
| Workers, recovery, and trusted rebuilds | [Workers](workers.md) |
| Generated consumer CI and sealing | [CI](ci.md) |
| GitHub draft delivery | [GitHub](github.md) |
| Terminal settings and menus | [Interactive](interactive.md) |
| CMake C and controlled environments | [Linux compatibility design](linux-compatibility-design.md) |

The current evidence and promotion conditions are in [status](status.md) and
[roadmap](roadmap.md). Installation, compatibility, and reporting rules are in
[support](support.md).
