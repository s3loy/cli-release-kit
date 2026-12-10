# Experimental `relship-lab` guides

The guides below document implemented experiments outside the `relship 0.1`
support promise. Experimental commands are exposed by the separate
`relship-lab` binary. The stable `relship` command rejects them with a migration
hint.

For experimental work:

- do not use experimental commands in the stable quickstart;
- do not treat an older experimental `relship` invocation as a stable API;
- create a new plan for the experimental contract you are testing; and
- record the exact source, host, SDK, tool, and trust boundaries in the result.

| Experiment | Guide |
| --- | --- |
| Schema 2 Rust and pure-Go archives | [Multilanguage](multilang.md) |
| Native deb/rpm/APK/pacman/ipk packages | [Delivery](delivery.md) |
| Catalog targets and controlled runtime profiles | [Catalog](catalog.md) |
| Workers, recovery, and trusted rebuilds | [Workers](workers.md) |
| Generated consumer CI and sealing | [CI](ci.md) |
| GitHub draft delivery | [GitHub](github.md) |
| Terminal settings and menus | [Interactive](interactive.md) |
| CMake C and controlled environments | [Linux compatibility design](linux-compatibility-design.md) |

The current evidence and promotion conditions are in [status](status.md) and
[roadmap](roadmap.md). Installation, compatibility, and reporting rules are in
[support](support.md).
