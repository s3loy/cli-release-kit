# sparrow

Release integration fixture. `sparrow --json` prints a small JSON object;
`sparrow --version` prints the version. Other arguments exit with status 2.

The man page and Bash completion are generated during each target rehearsal.

`release.toml` is the current Rust-engine contract; `pyproject.toml` keeps
the independent legacy Python integration fixture.
