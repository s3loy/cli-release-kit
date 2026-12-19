"""Exercise both extracted relship commands on a disposable Rust consumer."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

if __package__:
    from .run_fixture_tests import fixture_environment
else:
    # The self-release hook runs this script from a clean source checkout.
    sys.dont_write_bytecode = True
    from run_fixture_tests import fixture_environment


def check(consumer, archive, target):
    env = fixture_environment()

    def run(*args):
        return subprocess.check_output(args, cwd=consumer, env=env, text=True)

    # Only the disposable consumer receives a fixture commit.
    config = consumer / "release.toml"
    config.write_bytes(config.read_bytes().replace(b"x86_64-unknown-linux-gnu", target.encode("ascii")))
    run("git", "init", "-q")
    paths = run("git", "rev-parse", "--path-format=absolute", "--show-toplevel",
                "--absolute-git-dir", "--git-common-dir", "--git-path", "index")
    root = consumer.resolve()
    git = root / ".git"
    if [Path(p).resolve() for p in paths.splitlines()] != [root, git, git, git / "index"]:
        raise ValueError("refusing to stage files outside the disposable consumer repository")
    # Source snapshots compare the committed blob with the exact working bytes.
    run("git", "config", "--local", "core.autocrlf", "false")
    run("git", "add", "--all")
    run("git", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
        "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "fixture")

    windows = "-windows-" in target
    cli = archive / ("relship.exe" if windows else "relship")
    lab = archive / ("relship-lab.exe" if windows else "relship-lab")
    for binary in (cli, lab):
        if run(binary, "--version").strip() != f"{binary.stem} {env['KIT_VERSION']}":
            raise ValueError(f"unexpected --version for {binary.name}")

    plan = consumer.parent / "plan.json"
    identity = json.loads(run(lab, "build-info", "--json"))
    expected = env.get("KIT_ENGINE_SOURCE_ID", identity["engine_source_id"])
    if identity["target"] != target or identity["engine_source_id"] != expected:
        raise ValueError("relship-lab target or engine_source_id differs from the release")
    doctor = json.loads(run(cli, "doctor", "--json"))
    if doctor.get("engine_target") != target or doctor.get("engine_source_id") != expected:
        raise ValueError("relship target or engine_source_id differs from the release")
    run(cli, "plan", "--output", plan)
    if json.loads(plan.read_bytes()).get("engine_source_id") != expected:
        raise ValueError("saved plan engine_source_id differs from the release")
    if windows:
        print(f"Checked both extracted engines and the Sparrow plan for {target}")
        return

    attempt = consumer.parent / "attempt"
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
