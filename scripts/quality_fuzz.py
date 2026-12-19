#!/usr/bin/env python3
"""Build and smoke-run the isolated nightly fuzz harnesses."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FUZZ = ROOT / "fuzz"
TOOLCHAIN = "nightly-2026-06-07"
TARGETS = (
    "release_config",
    "json_records",
    "archive_zip",
    "archive_tar_gz",
    "safe_join",
)


def run(command: list[str], timeout: int) -> dict:
    started = time.monotonic()
    environment = os.environ.copy()
    environment["RUST_BACKTRACE"] = "1"
    try:
        result = subprocess.run(
            command,
            cwd=FUZZ,
            env=environment,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=timeout,
        )
        output = result.stdout
        status = result.returncode
    except subprocess.TimeoutExpired as error:
        # stderr is merged into stdout. A timeout can return undecoded bytes
        # even with text=True, including a partial final character.
        output = error.stdout or ""
        if isinstance(output, bytes):
            output = output.decode("utf-8", errors="replace")
        status = 124
    return {
        "command": command,
        "status": status,
        "elapsed_seconds": round(time.monotonic() - started, 3),
        "output_tail": output[-12_000:],
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=20, help="seconds per fuzz target")
    parser.add_argument("--build-only", action="store_true")
    parser.add_argument("--report", type=Path, default=ROOT / "target/quality-fuzz.json")
    args = parser.parse_args()
    if args.seconds <= 0:
        parser.error("--seconds must be positive")
    if shutil.which("cargo-fuzz") is None:
        print(
            "cargo-fuzz 0.13.2 is required; run "
            "`cargo +stable install cargo-fuzz --version 0.13.2 --locked`",
            file=sys.stderr,
        )
        return 1

    steps = [run(["cargo", f"+{TOOLCHAIN}", "fuzz", "build"], timeout=900)]
    if steps[-1]["status"] == 0 and not args.build_only:
        for target in TARGETS:
            seed = FUZZ / "corpus" / target
            work_corpus = ROOT / "target" / "fuzz-corpus" / target
            if work_corpus.exists():
                shutil.rmtree(work_corpus)
            work_corpus.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(seed, work_corpus)
            steps.append(
                run(
                    [
                        "cargo",
                        f"+{TOOLCHAIN}",
                        "fuzz",
                        "run",
                        target,
                        str(work_corpus),
                        "--",
                        f"-max_total_time={args.seconds}",
                        "-timeout=10",
                        "-rss_limit_mb=1024",
                        "-len_control=100",
                        "-print_final_stats=1",
                    ],
                    timeout=args.seconds + 300,
                )
            )
            if steps[-1]["status"] != 0:
                break

    failures = [step for step in steps if step["status"] != 0]
    report = {
        "schema": 1,
        "toolchain": TOOLCHAIN,
        "cargo_fuzz": "0.13.2",
        "seconds_per_target": args.seconds,
        "targets": TARGETS,
        "build_only": args.build_only,
        "steps": steps,
        "status": "passed" if not failures else "failed",
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")

    for step in steps:
        state = "ok" if step["status"] == 0 else f"failed ({step['status']})"
        print(f"{' '.join(step['command'])}: {state} in {step['elapsed_seconds']}s")
    if failures:
        print("\nLast fuzz output:\n", file=sys.stderr)
        print(failures[-1]["output_tail"], file=sys.stderr)
        return 1
    label = "Fuzz build" if args.build_only else "Fuzz smoke"
    print(f"{label} passed; report: {args.report}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
