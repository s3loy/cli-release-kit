"""Build the two release executables once and exercise their final Linux packages."""

import json
import os
from pathlib import Path
import shutil
import subprocess

from .inputs import ARCHES, GUIDES, ROOT, run_text, sha256


HERE = Path(__file__).resolve().parent
PROGRAMS = ("relship", "relship-lab")
RUNTIMES = (
    ("archive", "2.17"), ("archive", "2.31"), ("archive", "2.39"),
    ("rpm", "2.17"), ("deb", "2.31"), ("deb", "2.39"),
)


def checked(command, log, *, cwd=ROOT, marker=None):
    print(f"Running {log.stem}", flush=True)
    with log.open("x") as output:
        result = subprocess.run(command, cwd=cwd, stdout=output, stderr=subprocess.STDOUT)
    tail = log.read_text(errors="replace").rstrip()
    if result.returncode or (marker and tail.splitlines()[-1:] != [marker]):
        raise RuntimeError(f"failed {log.name} (exit {result.returncode}), see {log}\n{tail[-1800:]}")


def docker_command(platform, image, binds, script, *, out=None):
    command = [
        "docker", "run", "--rm", "--pull=never", "--network=none",
        "--platform", platform, "--security-opt=no-new-privileges",
        "--entrypoint", "/bin/bash", "--env", "RELSHIP_DISPOSABLE_LINUX=1",
    ]
    mounts = {**binds, script.name: script}
    if out is not None:
        command.extend(["--user", f"{os.getuid()}:{os.getgid()}", "--cap-drop=ALL"])
        mounts["out"] = out
    for name, path in mounts.items():
        if "," in str(path):
            raise ValueError(f"unsupported comma in Docker bind path: {path}")
        mode = "" if name == "out" else ",readonly"
        command.extend(["--mount", f"type=bind,src={path},dst=/{name}{mode}"])
    return [*command, image, f"/{script.name}"]


def prepare_images(images, platform, logs, offline):
    for name, reference in images.items():
        if not offline:
            checked(["docker", "pull", "--platform", platform, reference], logs / f"pull-{name}.log")
        found = run_text("docker", "image", "inspect", "--format", "{{.Os}}/{{.Architecture}}", reference)
        if found != platform:
            raise ValueError(f"{name} has platform {found}, expected {platform}")


def build(work, logs, meta, jobs, offline):
    inputs = {name: work / name for name in ("source", "vendor", "tools")}
    checked(["cargo", "vendor", "--locked", "--versioned-dirs",
             *(["--offline"] if offline else []), inputs["vendor"]],
            logs / "vendor.log", cwd=inputs["source"])
    payload = work / "payload"
    payload.mkdir()
    cmd = docker_command(meta["platform"], meta["images"]["build217"], inputs,
                         HERE / "build.sh", out=payload)
    checked([*cmd, meta["target"], meta["toolchain"], str(jobs), meta["version"],
             meta["engine_source_id"], str(meta["epoch"])], logs / "build.log",
            marker=f"RELSHIP_LINUX_BUILT={meta['target']}")
    # Treat the container's writable mount as untrusted until inspected.
    if set(regular_files(payload)) != set(PROGRAMS):
        raise ValueError("expected only relship and relship-lab from the builder")
    documents = [inputs["source"] / name for name in GUIDES] + [HERE / "ARTIFACT-USAGE.md"]
    for document in documents:
        dest = payload / document.name
        with document.open("rb") as src, dest.open("xb") as dst:
            shutil.copyfileobj(src, dst)
            os.fchmod(dst.fileno(), 0o644)
    return payload


def build_info(meta, hashes, revision):
    fields = {
        "name": "relship", "version": meta["version"], "target": meta["target"],
        "package_revision": revision, "source_commit": meta["commit"] or "uncommitted",
        "base_commit": meta["base_commit"], "source_snapshot_sha256": meta["source_snapshot_sha256"],
        "source_epoch": meta["epoch"], "engine_source_id": meta["engine_source_id"],
        "runner_os": "Linux", "rustc": meta["toolchain"], "build_image": meta["images"]["build217"],
        "scope": "local-linux-rehearsal", "publication_ready": "false",
        "cargo_lock_sha256": meta["cargo_lock_sha256"],
        "relship_sha256": hashes["relship"], "relship_lab_sha256": hashes["relship-lab"],
    }
    return "".join(f"{key}={value}\n" for key, value in fields.items())


def artifact_names(meta, revision):
    version, arch = meta["version"], meta["arch"]
    return {
        "archive": f"relship-{version}-{meta['target']}.tar.gz",
        "deb": f"relship_{version}-{revision}_{ARCHES[arch]}.deb",
        "rpm": f"relship-{version}-{revision}.{arch}.rpm",
    }


def regular_files(directory):
    result = {}
    for path in directory.iterdir():
        if path.is_symlink() or not path.is_file() or path.stat().st_nlink != 1:
            raise ValueError(f"unexpected package input: {path.name}")
        result[path.name] = sha256(path)
    return result


def verify_report(directory, meta, revision, payload):
    report = json.loads((directory / "package-report.json").read_text())
    for field in ("target", "arch", "version"):
        if report[field] != meta[field]:
            raise ValueError(f"unexpected {field} for {directory}")
    if (report["revision"] != revision or report["nfpm"]["sha256"] != meta["nfpm"]["sha256"]
            or report["glibc_baseline"] != "2.17" or report["publication_ready"] is not False):
        raise ValueError("unexpected package identity or readiness")
    if payload != {name: value["sha256"] for name, value in report["payload"].items()}:
        raise ValueError("packaged payload differs from the build")
    files = regular_files(directory)
    del files["package-report.json"]
    if (set(files) != set(artifact_names(meta, revision).values())
            or files != {name: value["sha256"] for name, value in report["artifacts"].items()}):
        raise ValueError("artifact inventory differs from the inspected packages")
    return files


def sums(hashes):
    return "".join(f"{digest}  {name}\n" for name, digest in sorted(hashes.items()))


def package(payload, nfpm, logs, meta, jobs):
    # Compile the packaging helper against exactly the same engine snapshot.
    # Copy it after the Linux build so it cannot affect binary discovery there.
    source = payload.parent / "source"
    example = source / "examples/linux_release.rs"
    example.parent.mkdir()
    shutil.copyfile(ROOT / "examples/linux_release.rs", example)
    if sha256(example) != meta["driver_sha256"]["examples/linux_release.rs"]:
        raise ValueError("packaging helper changed after input selection")
    # Both revisions use the very same executables. Only the revision and its
    # installed BUILD-INFO.txt change, so a no-op reinstall cannot pass.
    original = regular_files(payload)
    packages = {}
    for label, revision in (("previous", meta["revision"] - 1), ("candidate", meta["revision"])):
        info = payload / "BUILD-INFO.txt"
        info.write_text(build_info(meta, original, revision))
        info.chmod(0o644)
        expected = {**original, info.name: sha256(info)}
        dest = payload.parent / label
        checked(["cargo", "run", "--locked", "--offline", "--release", "--jobs", str(jobs),
                 "--target-dir", ROOT / "target/linux-release-helper",
                 "--example", "linux_release", "--", "--payload", payload, "--output", dest,
                 "--target", meta["target"], "--revision", str(revision), "--nfpm", nfpm],
                logs / f"package-{label}.log", cwd=source)
        artifacts = verify_report(dest, meta, revision, expected)
        packages[label] = {"payload": expected, "artifacts": artifacts, "revision": revision}
    return packages


def stage_check(work, kind, meta, packages):
    directory = work / f"checks-{kind}"
    directory.mkdir()
    hashes = {}
    labels = ("candidate",) if kind == "archive" else ("candidate", "previous")
    for label in labels:
        data = packages[label]
        filename = artifact_names(meta, data["revision"])[kind]
        extension = "tar.gz" if kind == "archive" else kind
        staged = directory / f"{label}.{extension}"
        shutil.copyfile(work / label / filename, staged)
        hashes[staged.name] = data["artifacts"][filename]
        manifest = directory / f"{label}.sha256"
        manifest.write_text(sums(data["payload"]))
        hashes[manifest.name] = sha256(manifest)
    (directory / "SHA256SUMS").write_text(sums(hashes))
    return directory


def validate(work, logs, meta, packages, *, previous_source_id=None):
    inputs = {kind: stage_check(work, kind, meta, packages) for kind in ("archive", "rpm", "deb")}
    results = []
    for kind, glibc in RUNTIMES:
        image = meta["images"]["runtime" + glibc.replace(".", "")]
        command = docker_command(meta["platform"], image, {"packages": inputs[kind]}, HERE / "check.sh")
        log = logs / f"check-{kind}-{glibc}.log"
        checked([*command, kind, meta["target"], meta["version"], meta["engine_source_id"], glibc,
                 str(meta["revision"] - 1), str(meta["revision"]),
                 previous_source_id or meta["engine_source_id"]], log,
                marker=f"RELSHIP_LINUX_ACCEPTED={kind}")
        results.append({"format": kind, "glibc": glibc, "image": image,
                        "install_upgrade_remove": kind != "archive", "log_sha256": sha256(log)})
    return results
