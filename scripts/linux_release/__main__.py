"""Rehearse a local relship Linux distribution. Never sign, publish or install on the host."""

import argparse
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile

from .inputs import ARCHES, ROOT, host_packager, images_for, run_text, rust_inputs, sha256, snapshot
from .run import HERE, RUNTIMES, build, checked, package, prepare_images, sums, validate, verify_report


def driver_hashes():
    paths = [HERE / name for name in ("__main__.py", "inputs.py", "run.py", "build.sh", "check.sh",
                                     "ARTIFACT-USAGE.md")]
    paths.append(ROOT / "examples/linux_release.rs")
    return {path.relative_to(ROOT).as_posix(): sha256(path) for path in paths}


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")


def render_inventory(work, output, jobs):
    # Before selection, run the host lab from the same snapshot. Expose only
    # the six logs the offline reader needs, never the entire build directory.
    shutil.copyfile(output / "inputs.json", work / "inputs.json")
    (work / "logs").mkdir()
    for kind, libc in RUNTIMES:
        name = f"check-{kind}-{libc}.log"
        shutil.copyfile(output / "logs" / name, work / "logs" / name)
    page = work / "accepted/distribution.html"
    checked(["cargo", "run", "--locked", "--offline", "--release", "--jobs", str(jobs),
             "--target-dir", ROOT / "target/linux-release-helper", "--bin", "relship-lab", "--",
             "distribution", "report", "--linux-run", work, "--format", "html", "--output", page],
            output / "logs/distribution.log", cwd=work / "source")
    return sha256(page)


def finish(work, output, meta, packages, checks, *, jobs=2):
    if driver_hashes() != meta["driver_sha256"]:
        raise ValueError("rehearsal scripts changed during the run")
    if [(item["format"], item["glibc"]) for item in checks] != list(RUNTIMES):
        raise ValueError("incomplete or unexpected runtime checks")
    # Recheck the actual output files after all containers have exited. The
    # container mount copies are never substituted for inspected artifacts.
    for label, data in packages.items():
        directory = work / label
        actual = verify_report(directory, meta, data["revision"], data["payload"])
        if actual != data["artifacts"]:
            raise ValueError(f"{label} artifacts changed after inspection")
        (directory / "SHA256SUMS").write_text(sums(actual))
        for name, digest in actual.items():
            (directory / (name + ".sha256")).write_text(sums({name: digest}))
    result = {
        "schema": 1, "status": "passed", "publication_ready": False,
        "scope": "local Linux container self-distribution rehearsal",
        "inputs": meta, "checks": checks, "packages": packages,
        "limits": [
            "Same application version, consecutive package revisions. No application migration.",
            "Container userspaces share the daemon kernel. No minimum kernel or physical CPU claim.",
            "Unsigned local files, no repository, hosted CI, protocol-6 qualification or publication.",
        ],
    }
    # One rename exposes the complete result, never a partial candidate.
    accepted = work / "accepted"
    accepted.mkdir()
    (work / "previous").rename(accepted / "upgrade-from")
    (work / "candidate").rename(accepted / "packages")
    write_json(accepted / "result.json", result)
    result["distribution_html_sha256"] = render_inventory(work, output, jobs)
    write_json(accepted / "result.json", result)
    if driver_hashes() != meta["driver_sha256"]:
        raise ValueError("rehearsal scripts changed during the run")
    accepted.rename(output / "accepted")


def workspace_paths(output, cache):
    output, cache = output.resolve(), cache.resolve()
    for path in (output, cache):
        if path.is_relative_to(ROOT) and not path.is_relative_to(ROOT / "target"):
            raise ValueError("in-repository output and cache paths must be under target/")
    if output == ROOT / "target" or cache == ROOT / "target":
        raise ValueError("choose a dedicated subdirectory under target/")
    if output == cache or output in cache.parents:
        raise ValueError("keep the tool cache outside the new output directory")
    return output, cache


def rehearse(args):
    output, cache = workspace_paths(args.output, args.cache)
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    logs = output / "logs"
    logs.mkdir()
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output, prefix=".work-") as scratch:
        work = Path(scratch)
        source = work / "source"
        meta = snapshot(source, working_tree=args.working_tree)
        server = run_text("docker", "info", "--format", "{{.OSType}}/{{.Architecture}}")
        os_name, _, daemon = server.partition("/")
        cpu = {"arm64": "aarch64", "amd64": "x86_64"}.get(daemon, daemon)
        if os_name != "linux" or cpu not in ARCHES:
            raise ValueError(f"expected a local Linux Docker engine, got {server}")
        arch = args.arch or cpu
        meta.update(arch=arch, platform=f"linux/{ARCHES[arch]}", target=f"{arch}-unknown-linux-gnu",
                    docker_server=server, host=f"{platform.system()}/{platform.machine()}",
                    cross_architecture=arch != cpu, revision=args.revision,
                    driver_sha256=driver_hashes(), images=images_for(source, arch))
        identity = meta["commit"] or f"working tree {meta['source_snapshot_sha256']}"
        print(f"Preparing {meta['target']} at {identity}", flush=True)
        if meta["cross_architecture"]:
            print("Cross-architecture run. Results will be marked as emulated.", flush=True)
        nfpm, meta["nfpm"] = host_packager(cache, work, args.offline)
        meta["rust_archives"] = rust_inputs(source, cache, work / "tools", meta["toolchain"],
                                             meta["target"], args.offline)
        write_json(output / "inputs.json", meta)
        prepare_images(meta["images"], meta["platform"], logs, args.offline)
        payload = build(work, logs, meta, args.jobs, args.offline)
        packages = package(payload, nfpm, logs, meta, args.jobs)
        checks = validate(work, logs, meta, packages)
        finish(work, output, meta, packages, checks, jobs=args.jobs)
    print(f"Local Linux rehearsal passed. Open {output / 'accepted/distribution.html'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=ARCHES, help="default to the Linux Docker engine architecture")
    parser.add_argument("--output", type=Path, required=True, help="new local directory for this run")
    parser.add_argument("--cache", type=Path, default=ROOT / "target/linux-release-inputs",
                        help="cache for checksum-pinned Rust and nFPM archives")
    parser.add_argument("--offline", action="store_true",
                        help="require cached downloads, Cargo dependencies and Docker images")
    parser.add_argument("--working-tree", action="store_true",
                        help="snapshot local source changes and record their digest instead of a commit")
    parser.add_argument("--jobs", type=int, default=4, help="Cargo build jobs")
    parser.add_argument("--revision", type=int, default=2,
                        help="candidate package revision, the upgrade starts one revision earlier")
    args = parser.parse_args()
    if args.jobs < 1 or not 2 <= args.revision <= 2**32 - 1:
        parser.error("jobs must be positive and revision must be in 2..4294967295")
    try:
        rehearse(args)
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError, tarfile.TarError) as exc:
        print(f"Linux rehearsal stopped: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
