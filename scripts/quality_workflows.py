#!/usr/bin/env python3
"""Reject mutable or malformed third-party GitHub Action references."""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GITHUB = ROOT / ".github"
USES_RE = re.compile(r"^\s*(?:-\s*)?uses:\s*([^\s#]+)")
DIGEST_RE = re.compile(r"^[^/@]+/[^/@]+(?:/[^@]+)?@[0-9a-f]{40}$")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()

    references = []
    failures = []
    paths = sorted(GITHUB.rglob("*.yml")) + sorted(GITHUB.rglob("*.yaml"))
    for path in paths:
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            match = USES_RE.match(line)
            if not match:
                continue
            value = match.group(1)
            relative = path.relative_to(ROOT).as_posix()
            references.append({"path": relative, "line": number, "uses": value})
            if value.startswith("./") or value.startswith("docker://"):
                if value.startswith("docker://") and "@sha256:" not in value:
                    failures.append(f"{relative}:{number}: Docker action is not digest-pinned: {value}")
                continue
            if not DIGEST_RE.fullmatch(value):
                failures.append(
                    f"{relative}:{number}: third-party action must use a full 40-character "
                    f"commit SHA: {value}"
                )

    report = {
        "schema": 1,
        "references": references,
        "failures": failures,
    }
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    if failures:
        print("Workflow pin check failed:", file=sys.stderr)
        for failure in failures:
            print(f"- {failure}", file=sys.stderr)
        return 1
    print(f"Workflow pin check passed: {len(references)} action references are immutable or local.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
