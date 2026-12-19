#!/usr/bin/env python3
"""Check repository identity, generated-file hygiene, and Cargo package scope."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]

PACKAGE_REQUIRED = {
    "CHANGELOG.md",
    "Cargo.lock",
    "Cargo.toml",
    "LICENSE",
    "README.md",
    "SECURITY.md",
    "build.rs",
    "docs/artifact-usage.md",
    "docs/quickstart.zh-CN.md",
    "docs/engine.md",
    "docs/distribution.md",
    "src/bin/relship-lab.rs",
    "src/lib.rs",
    "src/local_cli.rs",
    "src/main.rs",
    "src/manual_report.rs",
    "src/distribution/mod.rs",
    "src/distribution/report.html",
    "src/distribution/report.css",
    "src/distribution/report.js",
}

CHECKOUT_REQUIRED = PACKAGE_REQUIRED | {
    "rust-toolchain.toml",
    "release.toml",
    "scripts/smoke_release.py",
    "scripts/release_artifacts.py",
    "scripts/check_repository.py",
    "scripts/quality_fuzz.py",
    "scripts/run_fixture_tests.py",
    "scripts/linux_release/__main__.py",
    "scripts/linux_release/inputs.py",
    "scripts/linux_release/run.py",
    "scripts/linux_release/build.sh",
    "scripts/linux_release/check.sh",
    "scripts/linux_release/verify.py",
    "scripts/linux_release/ARTIFACT-USAGE.md",
    "examples/linux_release.rs",
    "fixtures/sparrow/Cargo.toml",
    "fixtures/sparrow/Cargo.lock",
    "fixtures/sparrow/release.toml",
    "fixtures/sparrow/prepare.py",
    "fixtures/sparrow/smoke.py",
    "fixtures/sparrow/src/main.rs",
    "tests/engine.rs",
    "tests/cli_surface.rs",
    "tests/test_artifact_guide.py",
    "tests/test_release_artifacts.py",
    "tests/test_linux_release.py",
    "tests/test_linux_verification.py",
    "tests/test_repository.py",
    "tests/test_fixture_environment.py",
}

PACKAGE_FORBIDDEN_PREFIXES = (
    "build/",
    "cli_release_kit.egg-info/",
    "dist/",
    "release_kit/",
    "target/",
)

PACKAGE_FORBIDDEN_PATHS = {"pyproject.toml", "tools.json", "src/bin/cli-release-kit-engine.rs"}
BINARY_TARGETS = {"relship": "src/main.rs", "relship-lab": "src/bin/relship-lab.rs"}

GENERATED_PROBES = (
    ".DS_Store",
    "build/probe",
    "dist/probe",
    "target/probe",
    "scripts/__pycache__/probe.pyc",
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


def binary_errors(metadata: dict) -> list[str]:
    packages = [p for p in metadata["packages"] if Path(p["manifest_path"]) == ROOT / "Cargo.toml"]
    if len(packages) != 1:
        return ["Cargo metadata is missing the root package"]
    actual = sorted(
        (target["name"], target["src_path"])
        for target in packages[0]["targets"] if "bin" in target["kind"]
    )
    expected = sorted((name, str(ROOT / path)) for name, path in BINARY_TARGETS.items())
    if actual != expected:
        return [f"expected only relship and relship-lab at their canonical paths, found {actual!r}"]
    return []


def tracking_errors(tracked: set[str], sources: set[str]) -> list[str]:
    errors = []
    missing = sorted((CHECKOUT_REQUIRED | sources) - tracked)
    if missing:
        errors.append(
            f"{len(missing)} release inputs are not in the Git index; a fresh checkout "
            f"would omit them ({', '.join(missing[:8])})"
        )
    stale = sorted(path for path in tracked if path.startswith("src/") and path not in sources)
    if stale:
        errors.append(f"a fresh checkout would restore removed engine files ({', '.join(stale[:8])})")
    return errors


def package_errors(entries: set[str], sources: set[str] | None = None) -> list[str]:
    errors = [f"Cargo package is missing required engine file {path!r}"
              for path in sorted((PACKAGE_REQUIRED | (sources or set())) - entries)]
    for path in sorted(entries):
        packaged = Path(path)
        if (path in PACKAGE_FORBIDDEN_PATHS or path.startswith(PACKAGE_FORBIDDEN_PREFIXES)
                or ".DS_Store" in packaged.parts or "__pycache__" in packaged.parts
                or any(part.endswith(".egg-info") for part in packaged.parts)
                or path.endswith((".pyc", ".pyo"))):
            errors.append(f"Cargo package includes a retired or generated path {path!r}")
    return errors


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

    if not package.get("version"):
        errors.append("Cargo.toml package.version must be present")

    metadata = run(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], check=False)
    if metadata.returncode:
        errors.append(f"cargo metadata failed: {metadata.stderr.strip()}")
    else:
        errors.extend(binary_errors(json.loads(metadata.stdout)))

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
        or "__pycache__" in Path(path).parts
        or path.endswith((".pyc", ".pyo"))
        or any(part.endswith(".egg-info") for part in Path(path).parts)
    )
    if tracked_generated:
        errors.append(f"generated files are tracked: {', '.join(tracked_generated[:8])}")

    # build.rs hashes every file in src/, including non-Rust assets. Cargo
    # --allow-dirty can list files that a clean clone would not have.
    sources = {path.relative_to(ROOT).as_posix()
               for path in (ROOT / "src").rglob("*") if path.is_file()}
    (errors if args.require_tracked else warnings).extend(tracking_errors(tracked, sources))

    package_result = run(["cargo", "package", "--locked", "--list", "--allow-dirty"], check=False)
    if package_result.returncode != 0:
        detail = package_result.stderr.strip().splitlines()
        errors.append(f"cargo package --list failed: {detail[-1] if detail else 'unknown error'}")
    else:
        entries = {line.strip() for line in package_result.stdout.splitlines() if line.strip()}
        errors.extend(package_errors(entries, sources))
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

    print(f"Repository check passed: relship {package['version']} builds only relship and relship-lab.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
