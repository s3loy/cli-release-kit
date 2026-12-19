"""Exercise both extracted relship commands on a disposable Rust consumer."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def check(consumer, archive, target):
    def run(*args):
        return subprocess.check_output(args, cwd=consumer, text=True)

    # Only the disposable consumer receives a fixture commit.
    config = consumer / "release.toml"
    config.write_text(config.read_text().replace("x86_64-unknown-linux-gnu", target))
    run("git", "init", "-q")
    run("git", "add", "--all")
    run("git", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "fixture")

    cli = archive / "relship"
    lab = archive / "relship-lab"
    for binary in (cli, lab):
        if run(binary, "--version").strip() != f"{binary.name} {os.environ['KIT_VERSION']}":
            raise ValueError(f"unexpected --version for {binary.name}")

    plan = consumer.parent / "plan.json"
    attempt = consumer.parent / "attempt"
    run(cli, "doctor")
    run(cli, "plan", "--output", plan)
    run(cli, "rehearse", "--plan", plan, "--output", attempt)
    verified = json.loads(run(cli, "verify", "--json", "--output", attempt))
    if verified != json.loads(run(cli, "status", "--json", "--output", attempt)):
        raise ValueError("verified receipt and saved status differ")

    report = json.loads(run(lab, "distribution", "report", "--attempt", attempt, "--format", "json"))
    artifact, = report["artifacts"]
    name = f"sparrow-0.4.2-{target}.tar.gz"
    digest = hashlib.sha256((attempt / "verified" / name).read_bytes()).hexdigest()
    if (verified["status"] != "verified" or verified["publication_ready"]
            or artifact["name"] != name or artifact["sha256"] != digest
            or artifact["source_id"] != run("git", "rev-parse", "HEAD").strip()):
        raise ValueError("unexpected sparrow verification or distribution report")
    print(f"Verified {name} with the extracted binaries, SHA-256 {digest}")


def main():
    source = Path(os.environ["KIT_PROJECT_DIR"]) / "fixtures" / "sparrow"
    with tempfile.TemporaryDirectory(prefix="relship-smoke-") as tmp:
        consumer = Path(tmp).resolve() / "sparrow"
        shutil.copytree(source, consumer, ignore=shutil.ignore_patterns(".git", "target", "__pycache__"))
        check(consumer, Path(os.environ["KIT_ARCHIVE_DIR"]), os.environ["KIT_TARGET"])


if __name__ == "__main__":
    main()
