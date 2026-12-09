#!/usr/bin/env python3
"""Check repository identity, generated-file hygiene, and Cargo package scope."""

from __future__ import annotations

import argparse
import subprocess
import sys
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]

ENGINE_TRACKING_INPUTS = (
    "Cargo.lock",
    "Cargo.toml",
    "build.rs",
    "rust-toolchain.toml",
    "src/bin/cli-release-kit-engine.rs",
    "src/lib.rs",
    "src/main.rs",
    "tests/engine.rs",
)

PACKAGE_REQUIRED = {
    "CHANGELOG.md",
    "Cargo.lock",
    "Cargo.toml",
    "LICENSE",
    "README.md",
    "SECURITY.md",
    "build.rs",
    "src/lib.rs",
    "src/main.rs",
}

PACKAGE_FORBIDDEN_PREFIXES = (
    "build/",
    "cli_release_kit.egg-info/",
    "dist/",
    "release_kit/",
    "target/",
)

PACKAGE_FORBIDDEN_PATHS = {".DS_Store", "pyproject.toml"}

GENERATED_PROBES = (
    ".DS_Store",
    "build/probe",
    "dist/probe",
    "target/probe",
    "release_kit/__pycache__/probe.pyc",
    "tests/sample.pyc",
)


def run(command: list[str], *, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        command,
        cwd=ROOT,
        check=check,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


def load_toml(name: str) -> dict:
    with (ROOT / name).open("rb") as handle:
        return tomllib.load(handle)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--require-tracked",
        action="store_true",
        help="fail when fresh-checkout engine inputs are not present in the Git index",
    )
    args = parser.parse_args()

    errors: list[str] = []
    warnings: list[str] = []

    try:
        cargo = load_toml("Cargo.toml")
        python = load_toml("pyproject.toml")
    except (OSError, tomllib.TOMLDecodeError) as error:
        print(f"error: cannot read project metadata: {error}", file=sys.stderr)
        return 1

    package = cargo.get("package", {})
    expected = {
        "name": "relship",
        "default-run": "relship",
        "homepage": "https://github.com/s3loy/cli-release-kit",
        "license": "MIT",
        "readme": "README.md",
        "repository": "https://github.com/s3loy/cli-release-kit",
    }
    for key, value in expected.items():
        if package.get(key) != value:
            errors.append(f"Cargo.toml package.{key}: expected {value!r}, got {package.get(key)!r}")

    if not package.get("exclude"):
        errors.append("Cargo.toml package.exclude must separate the Rust package from Python artifacts")
    if not package.get("version"):
        errors.append("Cargo.toml package.version must be present")

    project = python.get("project", {})
    legacy_expected = {
        "name": "cli-release-kit",
        "license": "MIT",
        "readme": "README.md",
    }
    for key, value in legacy_expected.items():
        if project.get(key) != value:
            errors.append(f"pyproject.toml project.{key}: expected {value!r}, got {project.get(key)!r}")
    if not project.get("version"):
        errors.append("pyproject.toml project.version must be present")

    scripts = project.get("scripts", {})
    if scripts.get("cli-release-kit") != "release_kit.cli:main":
        errors.append("pyproject.toml must retain the legacy cli-release-kit console entry point")

    for probe in GENERATED_PROBES:
        checked = run(["git", "check-ignore", "--no-index", "--quiet", probe], check=False)
        if checked.returncode != 0:
            errors.append(f".gitignore does not cover generated path {probe!r}")

    tracked = set(run(["git", "ls-files", "-z"]).stdout.split("\0"))
    tracked.discard("")
    tracked_generated = sorted(
        path
        for path in tracked
        if path.endswith("/.DS_Store")
        or ".DS_Store" in Path(path).parts
        or path.startswith(("build/", "dist/", "target/"))
        or "/__pycache__/" in path
        or path.endswith((".pyc", ".pyo"))
        or any(part.endswith(".egg-info") for part in Path(path).parts)
        or path.startswith("release_kit/__pycache__/")
    )
    if tracked_generated:
        errors.append(f"generated files are tracked: {', '.join(tracked_generated[:8])}")

    missing_tracking = [path for path in ENGINE_TRACKING_INPUTS if path not in tracked]
    if missing_tracking:
        message = (
            f"{len(missing_tracking)} engine inputs are not in the Git index; a fresh checkout "
            f"would omit them ({', '.join(missing_tracking[:4])})"
        )
        (errors if args.require_tracked else warnings).append(message)

    package_result = run(["cargo", "package", "--list", "--allow-dirty"], check=False)
    if package_result.returncode != 0:
        detail = package_result.stderr.strip().splitlines()
        errors.append(f"cargo package --list failed: {detail[-1] if detail else 'unknown error'}")
    else:
        entries = {line.strip() for line in package_result.stdout.splitlines() if line.strip()}
        for path in sorted(PACKAGE_REQUIRED - entries):
            errors.append(f"Cargo package is missing required engine file {path!r}")
        for path in sorted(entries):
            packaged = Path(path)
            if (
                path in PACKAGE_FORBIDDEN_PATHS
                or packaged.name == ".DS_Store"
                or path.startswith(PACKAGE_FORBIDDEN_PREFIXES)
                or packaged.match("tests/test_*.py")
            ):
                errors.append(f"Cargo package includes legacy/generated path {path!r}")
            if "/__pycache__/" in path or path.endswith((".pyc", ".pyo")):
                errors.append(f"Cargo package includes Python bytecode {path!r}")
        warnings.extend(
            line.removeprefix("warning: ").strip()
            for line in package_result.stderr.splitlines()
            if line.startswith("warning: ")
        )

    if warnings:
        print("Warnings:")
        for warning in dict.fromkeys(warnings):
            print(f"- {warning}")

    if errors:
        print("Repository check failed:", file=sys.stderr)
        for error in dict.fromkeys(errors):
            print(f"- {error}", file=sys.stderr)
        return 1

    print(
        f"Repository check passed: relship {package['version']} is the Rust engine package; "
        f"cli-release-kit {project['version']} remains the separately packaged Python legacy CLI."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
