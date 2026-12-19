# sparrow

This fixture exercises the `relship` schema-1 archive workflow. During each
rehearsal, `release.toml` runs `prepare.py` to generate a man page and Bash
completion, then checks the packaged executable with `smoke.py`.

`sparrow --json` prints a small JSON object. `sparrow --version` prints the
version. Other arguments exit with status 2.
