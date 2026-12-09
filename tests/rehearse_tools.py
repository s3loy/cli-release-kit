"""Exercise the installed public CLI; native preparation/build logic stays in it."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--nfpm", type=Path, required=True)
    parser.add_argument("--target", default="x86_64-unknown-linux-gnu")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if ROOT / "target" not in output.parents:
        raise ValueError("fixture acceptance evidence must be below this checkout's target/")
    output.mkdir(parents=True, exist_ok=False)
    source = output / "source"
    shutil.copytree(ROOT / "fixtures/sparrow", source,
                    ignore=shutil.ignore_patterns("target", "__pycache__"))
    env = {**os.environ, "SOURCE_DATE_EPOCH": "1792368000"}
    command = [sys.executable, "-m", "release_kit"]
    common = ["--project", str(source), "--dist", str(args.dist.resolve()),
              "--nfpm", str(args.nfpm.resolve()), "--target", args.target]
    outcomes = {}

    def call(label, argv, *, passes=True):
        result = subprocess.run(command + argv, cwd=ROOT, env=env, text=True,
                                capture_output=True, timeout=1800)
        (output / (label + ".stdout")).write_text(result.stdout)
        (output / (label + ".stderr")).write_text(result.stderr)
        if (result.returncode == 0) != passes:
            raise RuntimeError(f"unexpected CLI result for {label}: {result.returncode}; see {output}/{label}.stderr")
        outcomes[label] = {"exit_code": result.returncode, "expected_success": passes}
        print(f"PASS: {label}", flush=True)

    for name in ["doctor", "plan"]:
        call(name, [name, *common, "--output", str(output / name)])
    for name in ["first", "repeat"]:
        call(name, ["rehearse", *common, "--output", str(output / name)])
        call(name + "-verify", ["verify", "--project", str(source), "--output", str(output / name)])
    first = json.loads((output / "first/report.json").read_text())
    repeat = json.loads((output / "repeat/report.json").read_text())
    packages = lambda report: {(p["id"], p["format"]): p["sha256"] for p in report["packages"]}
    if packages(first) != packages(repeat) or len(packages(first)) != 3:
        raise ValueError("three fixed-input native packages must reproduce")

    native = source / "dist-workspace.toml"
    saved_native = native.read_bytes()
    native.write_text(native.read_text().replace(', "target/release-assets/completions"', ''))
    call("missing-completion", ["rehearse", *common, "--output", str(output / "missing-completion")], passes=False)
    native.write_bytes(saved_native)
    prepare = source / "prepare.py"
    saved_prepare = prepare.read_bytes()
    prepare.write_text("raise SystemExit(42)\n")
    call("failed-prepare", ["rehearse", *common, "--output", str(output / "failed-prepare")], passes=False)
    prepare.write_bytes(saved_prepare)
    if (source / "target/release-assets").exists():
        raise ValueError("stale generated resources survived a failed producer")
    for name in ["missing-completion", "failed-prepare"]:
        if (output / name / "verified").exists():
            raise ValueError("failed rehearsal exposed accepted output")
        if json.loads((output / name / "report.json").read_text())["status"] != "failed":
            raise ValueError("failed rehearsal lost its failure report")

    archive = output / "first/verified/native" / next(iter(first["archive_checks"]))
    original = archive.read_bytes()
    archive.write_bytes(original + b"tampered")
    call("tampered-archive", ["verify", "--project", str(source), "--output", str(output / "first")], passes=False)
    archive.write_bytes(original)
    call("build-only", ["rehearse", *common, "--skip-runtime", "--output", str(output / "build-only")])
    call("build-only-rejected", ["verify", "--project", str(source), "--output", str(output / "build-only")], passes=False)
    if (output / "build-only/verified").exists():
        raise ValueError("build-only exposed accepted output")
    contract = (source / "pyproject.toml").read_text()
    header, *bindings = contract.split("[[tool.cli-release-kit.packages]]")
    selected = [b for b in bindings if f'target = "{args.target}"' in b]
    other = [b for b in bindings if b not in selected]
    if len(selected) != 1:
        raise ValueError("fixture must have one package binding for this target")
    leak = header + "".join("[[tool.cli-release-kit.packages]]" + b for b in other + selected)
    leak += '\n[[tool.cli-release-kit.packages.smoke]]\ncommand=["python3","leak.py"]\n'
    (source / "leak.toml").write_text(leak)
    (source / "leak.py").write_text(
        'import os\nfrom pathlib import Path\nPath(os.environ["KIT_PACKAGE_FILE"]).with_name("debug.log").write_text("private")\n')
    call("hook-scratch-rejected", ["rehearse", *common, "--config", "leak.toml", "--output", str(output / "hook-scratch")], passes=False)
    failure = json.loads((output / "hook-scratch/report.json").read_text())
    if (output / "hook-scratch/verified").exists() or "extra native package" not in failure.get("error", ""):
        raise ValueError("package hook scratch was not rejected at the final selection boundary")
    record = {"entry": "python -m release_kit", "target": args.target,
              "configured_checks_passed": True, "three_native_packages_repeat": True,
              "outcomes": outcomes, "publication_ready": False}
    (output / "results.json").write_text(json.dumps(record, indent=2) + "\n")
    print(f"public CLI acceptance passed; evidence={output / 'results.json'}", flush=True)


if __name__ == "__main__":
    main()
