"""Retain native Rust-engine consumer acceptance through the public command.

This driver does not build products itself or change their source/contracts.
Run on a worker matching release.toml targets, with product check prerequisites.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import time
import tomllib


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def inspect_archives(project, directory, plan):
    """Read content with Python's archive implementation and the source contract."""
    config = tomllib.loads((project / "release.toml").read_text())
    products = {product["package"]: product for product in config["products"]}
    results = []
    for output in plan["outputs"]:
        product = products[output["product"]]
        archive_path = directory / output["filename"]
        expected = {name: None for name in product["binaries"]}
        expected.update({asset["path"]: project / asset["source"]
                         for asset in product.get("assets", [])})
        assert archive_path.name.endswith(".tar.gz"), "driver supports native Unix archives"
        with tarfile.open(archive_path, "r:gz") as archive:
            members = archive.getmembers()
            assert len(members) == len(expected), "duplicate/missing/extra archive entries"
            assert {member.name for member in members} == set(expected)
            for member in members:
                assert member.isfile(), f"non-regular archive member: {member.name}"
                source = expected[member.name]
                assert member.mode == (0o644 if source else 0o755), member.name
                if source:
                    with archive.extractfile(member) as stream:
                        assert hashlib.file_digest(stream, "sha256").hexdigest() == sha256(source), member.name
        results.append({"filename": archive_path.name, "sha256": sha256(archive_path),
                        "members": sorted(expected), "member_count": len(expected)})
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--project", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    engine, project = args.engine.resolve(strict=True), args.project.resolve(strict=True)
    output = args.output.absolute()
    output.mkdir()
    records = []
    summary = {"status": "failed", "publication_ready": False,
               "scope": "native archive/content/product checks; no native package or publication acceptance",
               "engine_sha256": sha256(engine)}

    def run(label, command, *, env=None, expected=0):
        started = time.monotonic()
        with (output / f"{label}.stdout").open("wb") as stdout, (output / f"{label}.stderr").open("wb") as stderr:
            process = subprocess.run([str(item) for item in command], cwd=project,
                                     env=env, stdout=stdout, stderr=stderr, timeout=7200)
        records.append({"label": label, "argv": [str(item) for item in command],
                        "exit_code": process.returncode, "expected_exit": expected,
                        "elapsed_seconds": round(time.monotonic() - started, 3)})
        (output / "commands.json").write_text(json.dumps(records, indent=2) + "\n")
        assert process.returncode == expected, f"{label}: exit {process.returncode}; see {output}"

    command = [engine, "--project", project]
    try:
        run("source", ["git", "rev-parse", "HEAD", "HEAD^{tree}"])
        run("doctor", command + ["doctor"])
        run("plan", command + ["plan", "--output", output / "plan.json"])
        plan = json.loads((output / "plan.json").read_text())
        attempt = output / "attempt"
        run("rehearse", command + ["rehearse", "--plan", output / "plan.json", "--output", attempt])
        run("verify", command + ["verify", "--output", attempt])
        summary.update(plan_id=plan["id"], source=plan["source"], targets=plan["config"]["targets"],
                       archives=inspect_archives(project, attempt / "verified", plan))
        git = shutil.which("git")
        assert git, "Git is required for offline verification"
        tools = output / "git-only"
        tools.mkdir()
        (tools / "git").symlink_to(git)
        run("verify-git-only", command + ["verify", "--output", attempt],
            env={**os.environ, "PATH": str(tools)})
        archive = attempt / "verified" / plan["outputs"][0]["filename"]
        original = archive.read_bytes()
        try:
            archive.write_bytes(b"tampered\n")
            run("tampered-rejected", command + ["verify", "--output", attempt], expected=1)
        finally:
            archive.write_bytes(original)
        extra = attempt / "verified" / "unexpected-scratch"
        try:
            extra.write_text("must not enter the verified set\n")
            run("extra-rejected", command + ["verify", "--output", attempt], expected=1)
        finally:
            extra.unlink(missing_ok=True)
        run("final-verify", command + ["verify", "--output", attempt])
        summary.update(status="passed", offline_git_only=True,
                       tampered_archive="rejected", extra_file="rejected")
    finally:
        summary["commands"] = records
        (output / "results.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({key: summary[key] for key in ["status", "plan_id", "targets", "archives"]}, indent=2))


if __name__ == "__main__":
    main()
