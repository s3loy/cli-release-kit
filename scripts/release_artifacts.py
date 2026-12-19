"""Package a fresh source installation for the read-only release workflow."""

import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

from .linux_release.inputs import GUIDES, ROOT, engine_source_id, sha256
from .linux_release.run import PROGRAMS
from .run_fixture_tests import fixture_environment


def run_text(*args):
    return subprocess.check_output(args, cwd=ROOT, env=fixture_environment(), text=True).strip()


def build_info():
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    channel = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    compiler = run_text("rustc", f"+{channel}", "-vV").splitlines()
    target, = [line.removeprefix("host: ") for line in compiler if line.startswith("host: ")]
    commit = run_text("git", "rev-parse", "HEAD")
    if commit != os.environ["GITHUB_SHA"]:
        raise ValueError("checked out commit differs from the workflow source")
    if run_text("git", "status", "--porcelain", "--untracked-files=all"):
        raise ValueError("release checkout changed after installation")
    return {
        "name": "relship", "version": version, "target": target,
        "source_commit": commit, "source_ref": os.environ["GITHUB_REF"],
        "workflow_run": f"{os.environ['GITHUB_RUN_ID']}/{os.environ['GITHUB_RUN_ATTEMPT']}",
        "runner_os": os.environ["RUNNER_OS"], "rustc": compiler[0],
        "engine_source_id": engine_source_id(ROOT), "cargo_lock_sha256": sha256(ROOT / "Cargo.lock"),
    }


def create_archive(archive, folder, files):
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as bundle:
            for name, path in files.items():
                bundle.write(path, f"{folder}/{name}")
    else:
        with tarfile.open(archive, "x:gz") as bundle:
            for name, path in files.items():
                bundle.add(path, f"{folder}/{name}", recursive=False)


def extract_checked(archive, folder, hashes, output):
    expected = sorted(f"{folder}/{name}" for name in hashes)
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as bundle:
            if (sorted(bundle.namelist()) != expected
                    or any(stat.S_ISLNK(item.external_attr >> 16) for item in bundle.infolist())):
                raise ValueError("unexpected ZIP contents")
            bundle.extractall(output)
    else:
        with tarfile.open(archive, "r:gz") as bundle:
            if sorted(bundle.getnames()) != expected or not all(item.isfile() for item in bundle):
                raise ValueError("unexpected tar contents")
            bundle.extractall(output, filter="data")
    extracted = output / folder
    for name, digest in hashes.items():
        if sha256(extracted / name) != digest:
            raise ValueError(f"archive changed the installed bytes of {name}")
    return extracted


def smoke_test(extracted, programs, info):
    def run(name, *args):
        return subprocess.check_output(
            [extracted / programs[name], *args], cwd=extracted, text=True, encoding="utf-8", timeout=30
        ).strip()

    for name in programs:
        version = run(name, "--version")
        if version != f"{name} {info['version']}":
            raise ValueError(f"unexpected version from {name}: {version}")
        help_text = run(name, "--help")
        if f"Usage: {name} " not in help_text:
            raise ValueError(f"missing usage from {name}")
        print(version, help_text, sep="\n")
    identity = json.loads(run("relship-lab", "build-info", "--json"))
    for key in ("version", "target", "engine_source_id"):
        if identity[key] != info[key]:
            raise ValueError(f"installed engine {key} differs from the checkout")
    env = dict(fixture_environment(), KIT_PROJECT_DIR=str(ROOT), KIT_ARCHIVE_DIR=str(extracted),
               KIT_TARGET=info["target"], KIT_VERSION=info["version"],
               KIT_ENGINE_SOURCE_ID=info["engine_source_id"])
    subprocess.run([sys.executable, "-B", ROOT / "scripts/smoke_release.py"],
                   cwd=extracted, env=env, check=True, timeout=300)


def package(installed, output, info):
    if output.exists() or output.is_symlink():
        raise FileExistsError(f"expected a fresh output path: {output}")
    suffix = ".exe" if info["runner_os"] == "Windows" else ""
    programs = {name: name + suffix for name in PROGRAMS}
    if sorted(path.name for path in installed.iterdir()) != sorted(programs.values()):
        raise ValueError("expected exactly relship and relship-lab in the installation")
    files = {name: installed / name for name in programs.values()}
    files.update({name: ROOT / name for name in GUIDES})
    files["ARTIFACT-USAGE.md"] = ROOT / "docs/artifact-usage.md"
    if any(path.is_symlink() or not path.is_file() for path in files.values()):
        raise ValueError("expected regular files in the release candidate")
    hashes = {name: sha256(path) for name, path in files.items()}
    info = {**info, "relship_sha256": hashes[programs["relship"]],
            "relship_lab_sha256": hashes[programs["relship-lab"]]}
    folder = f"relship-{info['version']}-{info['target']}"
    with tempfile.TemporaryDirectory(dir=output.parent) as scratch:
        work = Path(scratch)
        record = work / "BUILD-INFO.txt"
        record.write_text("".join(f"{key}={value}\n" for key, value in info.items()),
                          encoding="utf-8", newline="\n")
        files[record.name] = record
        hashes[record.name] = sha256(record)
        candidate = work / "candidate"
        candidate.mkdir()
        archive = candidate / (folder + (".zip" if suffix else ".tar.gz"))
        create_archive(archive, folder, files)
        extracted = extract_checked(archive, folder, hashes, work / "verified")
        smoke_test(extracted, programs, info)
        sidecar = candidate / f"{archive.name}.sha256"
        sidecar.write_bytes(f"{sha256(archive)}  {archive.name}\n".encode("ascii"))
        candidate.rename(output)
    return folder


if __name__ == "__main__":
    name = package(ROOT / "target/installation/bin", ROOT / "target/dist", build_info())
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8", newline="\n") as output:
        output.write(f"artifact={name}\n")
