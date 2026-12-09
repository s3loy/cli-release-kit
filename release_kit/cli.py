"""Installable consumer commands shared by local and CI rehearsals."""
import argparse
import json
from pathlib import Path
import sys
import subprocess
import tomllib
import uuid

from .config import within


def initialize(root, filename):
    from .process import build_environment
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1", "--manifest-path", str(root / "Cargo.toml")],
        cwd=root, env=build_environment(), text=True))
    packages = [p for p in metadata["packages"] if p["id"] in metadata["workspace_members"]
                and any("bin" in target["kind"] for target in p["targets"])
                and (p.get("metadata") or {}).get("dist", {}).get("dist") is not False]
    if not packages:
        raise ValueError("Cargo metadata has no CLI workspace members")
    path = within(root, filename)
    text = path.read_text() if path.exists() else ""
    if tomllib.loads(text).get("tool", {}).get("cli-release-kit") is not None:
        raise ValueError("consumer contract already exists; init never overwrites it")
    quote = lambda value: json.dumps(value, ensure_ascii=False)
    addition = "[tool.cli-release-kit]\nschema = 1\ngenerated = []\n"
    for package in packages:
        sources = {}
        member = Path(package["manifest_path"]).parent
        candidates = [root / p for p in ["README.md", "LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "CHANGELOG.md"]]
        if isinstance(package.get("readme"), str):
            candidates.append(member / package["readme"])
        for source in candidates:
            if source.is_file() and root in source.resolve().parents:
                sources[source.name] = str(source.resolve().relative_to(root))
        addition += ("\n[[tool.cli-release-kit.products]]\nname = " + quote(package["name"])
                     + "\nfiles = " + quote(list(sources)) + "\nmatches = {"
                     + ", ".join(quote(k) + " = " + quote(v) for k, v in sources.items()) + "}\n")
    path.write_text(text.rstrip() + ("\n\n" if text.strip() else "") + addition)
    return {"contract": str(path), "status": "initialized", "next": "declare generated resources, all product files and smoke hooks; configure native cargo-dist/nFPM"}


def main(argv=None):
    parser = argparse.ArgumentParser(prog="cli-release-kit", description=__doc__)
    parser.add_argument("--version", action="version", version="cli-release-kit 0.1.0.dev0")
    subs = parser.add_subparsers(dest="command", required=True)
    for command in ["init", "doctor", "plan", "rehearse", "verify"]:
        sub = subs.add_parser(command)
        sub.add_argument("--project", type=Path, default=Path.cwd())
        sub.add_argument("--config", default="pyproject.toml")
        if command in {"doctor", "plan", "rehearse"}:
            sub.add_argument("--dist", type=Path)
            sub.add_argument("--nfpm", type=Path)
            sub.add_argument("--target", action="append", default=[])
            sub.add_argument("--tag", help="native workspace release selection only; no Git tag is created")
        if command != "init":
            sub.add_argument("--output", type=Path, required=command in {"rehearse", "verify"})
        if command == "rehearse":
            sub.add_argument("--skip-runtime", action="store_true", help="build-only evidence; never produces verified output")
    args = parser.parse_args(argv)
    try:
        root = args.project.resolve(strict=True)
        if args.command == "init":
            result = initialize(root, args.config)
        elif args.command == "verify":
            from .verification import verify
            result = verify(root, args.config, args.output)
        else:
            from .pipeline import doctor, rehearse
            if args.command == "rehearse":
                result = rehearse(root, args.config, args.output, args.dist, args.nfpm,
                                  args.target, args.tag, args.skip_runtime)
                result = {"status": result["status"], "output": str(args.output.resolve()),
                          "configured_checks_passed": result["configured_checks_passed"], "publication_ready": False}
            else:
                output = (args.output or root / "target/cli-release-kit" / (args.command + "-" + uuid.uuid4().hex)).resolve()
                output.mkdir(parents=True, exist_ok=False)
                _, _, manifest, facts = doctor(root, args.config, output, args.dist, args.nfpm, args.target, args.tag)
                result = manifest if args.command == "plan" else {"status": "ready", **facts, "logs": str(output / "logs")}
        print(json.dumps(result, indent=2))
        return 0
    except Exception as error:
        print(f"cli-release-kit: {type(error).__name__}: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
