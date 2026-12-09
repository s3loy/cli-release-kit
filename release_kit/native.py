"""Native tool discovery, plan interpretation and source identity."""
import json
from pathlib import Path
import re
import shutil
import subprocess

import yaml

from .content import digest
from .inventory import identifier, read_json


def tools(commands, dist=None, nfpm=None, *, packages=False):
    result = {}
    for name, supplied, expected in [("dist", dist, "0.33.0"), ("nfpm", nfpm, "2.48.0")]:
        if name == "nfpm" and not packages:
            continue
        located = supplied or shutil.which(name)
        if not located:
            raise ValueError(f"missing {name}; install the supported upstream tool or pass --{name}")
        path = Path(located).resolve(strict=True)
        version = commands.run([path, "--version"], name + "-version")
        pattern = r"^cargo-dist ([0-9][^\s]*)$" if name == "dist" else r"^GitVersion:\s+([^\s]+)\s*$"
        match = re.search(pattern, version, re.MULTILINE)
        if not match or match[1] != expected:
            raise ValueError(f"supported {name} version is exactly {expected}; got {version.strip()}")
        result[name] = {"path": str(path), "version": expected, "sha256": digest(path)}
    return result


def flags(targets=(), tag=None):
    result = []
    for target in targets:
        result.extend(["--target", identifier(target)])
    if tag:
        result.extend(["--tag", tag])
    return result


def plan(commands, tool, targets=(), tag=None):
    return read_json(commands.run([tool, "plan", "--output-format=json", *flags(targets, tag)], "plan"))


def executable_archives(manifest):
    return {name: artifact for name, artifact in manifest["artifacts"].items()
            if artifact["kind"] == "executable-zip"}


def interpret(manifest, contract):
    products = {product["name"]: product for product in contract["products"]}
    archives, targets = {}, set()
    for release in manifest["releases"]:
        name = release["app_name"]
        if name not in products:
            raise ValueError(f"native release lacks independent product content contract: {name}")
        for artifact_name in release["artifacts"]:
            artifact = manifest["artifacts"][artifact_name]
            if artifact["kind"] != "executable-zip":
                continue
            selected = artifact["target_triples"]
            if len(selected) != 1:
                raise ValueError("archive content integration requires one target per native archive")
            binaries = [a["path"] for a in artifact["assets"] if a["kind"] == "executable"]
            if not binaries:
                raise ValueError(f"native archive has no executable: {artifact_name}")
            for binary in binaries:
                identifier(binary)
            archives[artifact_name] = {"product": name, "version": release["app_version"],
                                      "target": selected[0], "binaries": binaries}
            targets.add(selected[0])
    if not archives:
        raise ValueError("native plan has no executable archives")
    for package in contract["packages"]:
        if package["target"] in targets and not any(a["product"] == package["product"] and
                a["target"] == package["target"] for a in archives.values()):
            raise ValueError("native package does not correspond to a selected product archive")
    return archives, sorted(targets)


def archive_prefix(name):
    if name.endswith(".zip"):
        return ""
    for suffix in [".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".tar"]:
        if name.endswith(suffix):
            return name[:-len(suffix)]
    raise ValueError(f"unsupported native executable archive extension: {name}")


def source_identity(root):
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=root, text=True).strip()
    return {"commit": git("rev-parse", "HEAD"), "dirty": bool(git("status", "--porcelain")),
            "repository_root": git("rev-parse", "--show-toplevel")}


def package_input(path, version, target, env, kind):
    from string import Template
    data = yaml.safe_load(Path(path).read_text())
    if not isinstance(data, dict):
        raise ValueError("native nFPM configuration must be a mapping")
    declared = Template(str(data.get("version", ""))).safe_substitute(env)
    if declared.removeprefix("v") != version:
        raise ValueError(f"nFPM version differs from native dist release: {declared} != {version}")
    arch = Template(str(data.get("arch", ""))).safe_substitute(env)
    supported = {"x86_64": {"amd64", "x86_64"}, "aarch64": {"arm64", "aarch64"}}
    if arch not in supported.get(target.split("-")[0], set()):
        raise ValueError("nFPM architecture does not match the selected native target")
    # nFPM Overridables contains format settings, not base version/architecture.
    # Check explicit native arch overrides without rendering or rewriting YAML.
    base = (data.get(kind) or {}).get("arch")
    override = ((data.get("overrides") or {}).get(kind) or {}).get(kind) or {}
    effective = override.get("arch") or base
    canonical = {"deb": {"x86_64": "amd64", "aarch64": "arm64"},
                 "rpm": {"x86_64": "x86_64", "aarch64": "aarch64"},
                 "archlinux": {"x86_64": "x86_64", "aarch64": "aarch64"}}
    if effective and effective != canonical[kind][target.split("-")[0]]:
        raise ValueError("nFPM format architecture override differs from selected target")
    return {"name": data.get("name"), "version": declared, "arch": arch,
            "format_arch": effective or canonical[kind][target.split("-")[0]]}


def input_hashes(root, config, contract):
    paths = {config, Path(root) / "Cargo.toml", Path(root) / "Cargo.lock",
             Path(root) / "dist-workspace.toml"}
    paths.update(Path(root) / p["config"] for p in contract["packages"])
    generated = [Path(root) / p for p in [*contract["generated"], "target/distrib"]]
    for policy in [*contract["products"], *contract["packages"]]:
        for source in policy["matches"].values():
            path = Path(root) / source
            if not any(p == path or p in path.parents for p in generated):
                if not path.is_file():
                    raise ValueError(f"missing static content source: {source}")
                paths.add(path)
    for hook in contract["prepare"] + [h for p in contract["products"] for h in p["smoke"]] + [
            h for p in contract["packages"] for h in p["smoke"]]:
        for arg in hook["command"]:
            candidate = Path(root) / arg
            if not Path(arg).is_absolute() and candidate.is_file() and Path(root) in candidate.resolve().parents:
                paths.add(candidate)
    return {str(p.relative_to(root)): digest(p) for p in sorted(paths) if p.is_file()}


def write_json(path, value):
    with Path(path).open("w", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2)
        stream.write("\n")
