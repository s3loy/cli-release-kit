"""Check downloaded Linux candidates against this checkout without running their code."""

import argparse
from functools import lru_cache
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib

from .__main__ import driver_hashes
from .inputs import ARCHES, GUIDES, NFPM, ROOT, images_for, run_text, sha256, snapshot
from .run import HERE, PROGRAMS, RUNTIMES, artifact_names, build_info, regular_files, sums


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_file(path):
    require(path.is_file() and not path.is_symlink(), f"expected a regular file: {path}")
    return path.read_bytes().decode("utf-8")


def unique_object(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "duplicate key in Linux verification data")
    return obj


def decode(data):
    return json.loads(data, object_pairs_hook=unique_object)


@lru_cache(maxsize=1)
def rust_packages(manifest):
    return tomllib.loads(manifest)["pkg"]


def check_tool_pins(meta):
    system, machine = meta["host"].split("/")
    machine = {"aarch64": "arm64", "amd64": "x86_64"}.get(machine, machine)
    tool = meta["nfpm"]
    require(tool["archive"] == f"nfpm_2.49.0_{system}_{machine}.tar.gz"
            and tool["archive_sha256"] == NFPM[system, machine], "nFPM archive pin mismatch")
    pins = ROOT / "src/compatibility/pins"
    manifest = pins / f"channel-rust-{meta['toolchain']}.toml"
    require(sha256(manifest) == read_file(pins / (manifest.name + ".sha256")).split()[0],
            "Rust channel checksum mismatch")
    packages = rust_packages(read_file(manifest))
    items = [packages[name]["target"][meta["target"]] for name in ("cargo", "rustc", "rust-std")]
    require(meta["rust_archives"] == {item["xz_url"].rsplit("/", 1)[-1]: item["xz_hash"] for item in items},
            "Rust distribution pins mismatch")


def check_log(path, meta, check, packages):
    kind = check["format"]
    version, revision = meta["version"], meta["revision"]
    marker = f"RELSHIP_LINUX_ACCEPTED={kind}"
    lines = read_file(path).splitlines()
    require(lines[-1:] == [marker] and sha256(path) == check["log_sha256"], f"invalid runtime evidence: {path.name}")
    candidate = packages["candidate"]["artifacts"][artifact_names(meta, revision)[kind]]
    previous = ("-" if kind == "archive" else
                packages["previous"]["artifacts"][artifact_names(meta, revision - 1)[kind]])
    identity = (f"RELSHIP_LINUX_RUNTIME={kind} arch={meta['arch']} glibc={check['glibc']} revision={revision} "
                f"candidate_sha256={candidate} previous_sha256={previous}")
    require(lines[-2:-1] == [identity] and not any(line.startswith("RELSHIP_LINUX_RUNTIME=") for line in lines[:-2]),
            f"missing or conflicting runtime identity: {path.name}")
    expected = []
    if kind == "archive":
        expected.append("build-info")
    else:
        arch = ARCHES[meta["arch"]] + " install ok installed" if kind == "deb" else meta["arch"]
        for operation, number in (("install", revision), ("install", revision - 1), ("upgrade", revision)):
            expected.extend([f"{operation} {kind} {version}-{number}",
                             f"Installed relship {version}-{number} {arch}", "build-info"])
            if number == revision:
                expected.append(f"Removed {kind} and verified the unrelated file")
    events = []
    for index, line in enumerate(lines):
        if line.startswith(("install ", "upgrade ", "Installed relship ", "Removed ")):
            events.append(line)
        elif line.startswith("engine: "):
            info, _ = json.JSONDecoder(object_pairs_hook=unique_object).raw_decode("\n".join(lines[index + 1:]))
            require(line == f"engine: relship/{version}" and info["package"] == "relship"
                    and info["schema"] == 1 and all(info[k] == meta[k] for k in ("version", "target", "engine_source_id")),
                    f"incorrect engine in {path.name}")
            events.append("build-info")
    require(events == expected, f"incomplete runtime sequence: {path.name}")


def check_upgrade(meta, packages):
    previous, candidate = packages["previous"], packages["candidate"]
    revision = meta["revision"] - 1
    expected = candidate["payload"].copy()
    expected["BUILD-INFO.txt"] = hashlib.sha256(build_info(meta, expected, revision).encode()).hexdigest()
    require(previous["revision"] == revision and previous["payload"] == expected, "wrong previous revision or payload")
    names = artifact_names(meta, revision)
    require(set(previous["artifacts"]) == set(names.values()), "wrong previous artifact inventory")
    for kind, name in names.items():
        digest = previous["artifacts"][name]
        current = candidate["artifacts"][artifact_names(meta, meta["revision"])[kind]]
        require(re.fullmatch("[0-9a-f]{64}", digest) and digest != current, "missing distinct previous artifact")


def check_packages(directory, meta, candidate):
    revision = meta["revision"]
    expected = candidate["artifacts"]
    payload = candidate["payload"]
    require(set(payload) == {*PROGRAMS, *GUIDES, "ARTIFACT-USAGE.md", "BUILD-INFO.txt"},
            "unexpected installed files")
    require(candidate["revision"] == revision and set(expected) == set(artifact_names(meta, revision).values()),
            "unexpected package names or revision")
    actual = regular_files(directory)
    require(set(actual) == {*expected, *(name + ".sha256" for name in expected),
                            "SHA256SUMS", "package-report.json"}, "unexpected candidate inventory")
    report = decode(read_file(directory / "package-report.json"))
    require(all(report[key] == meta[key] for key in ("arch", "target", "version", "revision"))
            and report["schema"] == 1 and report["publication_ready"] is False
            and report["glibc_baseline"] == "2.17" and report["nfpm"]["version"] == "2.49.0"
            and report["nfpm"]["sha256"] == meta["nfpm"]["sha256"], "unexpected inspection report")
    require({name: item["sha256"] for name, item in report["payload"].items()} == payload,
            "unexpected inspected payload")
    require(set(report["binaries"]) == set(PROGRAMS) and all(
        report["binaries"][name]["sha256"] == payload[name] and report["binaries"][name]["arch"] == meta["arch"]
        for name in PROGRAMS), "unexpected inspected binaries")
    require({name: item["sha256"] for name, item in report["artifacts"].items()} == expected,
            "package report differs from acceptance evidence")
    require(read_file(directory / "SHA256SUMS") == sums(expected), "changed checksum manifest")
    for name, digest in expected.items():
        require(actual[name] == digest and (directory / name).stat().st_size == report["artifacts"][name]["size"],
                f"changed package: {name}")
        require(read_file(directory / (name + ".sha256")) == sums({name: digest}), f"changed sidecar: {name}")
    # Read members directly. Never extract an untrusted path or run an executable.
    archive = directory / artifact_names(meta, revision)["archive"]
    prefix = archive.name.removesuffix(".tar.gz") + "/"
    remaining = 512 * 1024 * 1024  # src/archive.rs CONTENT_LIMIT
    pending = {prefix + name for name in payload}
    with tarfile.open(archive, "r|gz") as bundle:
        for item in bundle:
            require(item.name in pending, "unexpected archive inventory")
            pending.remove(item.name)
            name = item.name.removeprefix(prefix)
            mode = 0o755 if name in PROGRAMS else 0o644
            inspected = report["payload"][name]
            require(item.isfile() and 0 < item.size <= remaining and item.uid == item.gid == 0
                    and item.mode == mode == inspected["mode"] and item.size == inspected["size"],
                    f"invalid member: {name}")
            remaining -= item.size
            with bundle.extractfile(item) as stream:
                digest = hashlib.sha256()
                while chunk := stream.read(1024 * 1024):
                    digest.update(chunk)
            require(digest.hexdigest() == payload[name], f"changed member: {name}")
            if name == "BUILD-INFO.txt":
                info = build_info(meta, payload, revision).encode()
                require(hashlib.sha256(info).hexdigest() == payload[name], "unexpected build information")
            if name in GUIDES or name == "ARTIFACT-USAGE.md":
                origin = (ROOT if name in GUIDES else HERE) / name
                require(sha256(origin) == payload[name], f"unexpected document: {name}")
    require(not pending, "incomplete archive inventory")


def page_parts():
    templates = ROOT / "src/distribution"
    page = read_file(templates / "report.html")
    for kind in ("css", "js"):
        page = page.replace(f"/* REPORT_{kind.upper()} */", read_file(templates / f"report.{kind}"))
    before, after = page.split("<!-- REPORT_DATA -->")
    return before, after


def page_items(meta, report):
    """Reconstruct the displayed paths and lifecycle checks from the checked inputs."""
    systems = {"2.17": "CentOS 7", "2.31": "Ubuntu 20.04", "2.39": "Ubuntu 24.04"}
    items = []
    for kind, name in artifact_names(meta, meta["revision"]).items():
        archive = kind == "archive"
        operation = "extract and run" if archive else "install, upgrade and remove"
        members = {}
        for source, entry in report["payload"].items():
            if archive:
                path = f"{name.removesuffix('.tar.gz')}/{source}"
            elif source in PROGRAMS:
                path = f"usr/bin/{source}"
            elif source == "LICENSE":
                path = "usr/share/licenses/relship/LICENSE"
            else:
                path = f"usr/share/relship/{source}"
            members[path] = entry
        items.append({
            "name": name, "product": "relship", "version": meta["version"],
            "revision": None if archive else meta["revision"],
            "target": meta["target"], "arch": meta["arch"], "format": "tar.gz" if archive else kind,
            "size": report["artifacts"][name]["size"], "sha256": report["artifacts"][name]["sha256"],
            "files": members, "source_id": meta["source_snapshot_sha256"], "evidence": "Linux rehearsal",
            "checks": [f"{systems[v]} · glibc {v} · {operation}" for k, v in RUNTIMES if k == kind],
            "emulated": meta["cross_architecture"],
        })
    return sorted(items, key=lambda item: item["format"])


def lab_inventory(directory):
    """Decode the real archive, deb and rpm using the trusted checkout, never the downloads."""
    data = subprocess.check_output([
        "cargo", "run", "--quiet", "--locked", "--offline", "--release",
        "--target-dir", ROOT / "target/linux-release-helper", "--bin", "relship-lab", "--",
        "distribution", "report", "--linux-run", directory.absolute(), "--format", "json",
    ], cwd=ROOT)
    return decode(data)


def check_inventory_page(directory, result):
    path = directory / "accepted/distribution.html"
    require(path.lstat().st_size <= 2 * 1024 * 1024, "oversized distribution page")
    page = read_file(path)
    require(sha256(path) == result["distribution_html_sha256"], "changed distribution page")
    # A digest stored next to a page cannot authenticate its scripts. Compare
    # every byte outside the JSON element to the local templates before review.
    before, after = page_parts()
    require(page.startswith(before) and page.endswith(after), "unrecognized distribution page template")
    raw = page[len(before):-len(after)]
    require("<" not in raw, "unexpected markup in the package inventory")
    inventory = decode(raw)
    require(inventory["schema"] == 1 and inventory["publication_ready"] is False
            and inventory["github"] is None and inventory["repology"] is None,
            "unexpected online or publication claim in the distribution page")
    report = decode(read_file(directory / "accepted/packages/package-report.json"))
    expected = {"schema": 1, "publication_ready": False, "github": None, "repology": None,
                "artifacts": page_items(result["inputs"], report)}
    require(json.dumps(inventory, sort_keys=True) == json.dumps(expected, sort_keys=True),
            "wrong distribution page identity, contents or checks")
    require(json.dumps(inventory, sort_keys=True) == json.dumps(lab_inventory(directory), sort_keys=True),
            "package contents differ from the distribution page")


def verify(directory, *, native=False, commit=None):
    require(directory.is_dir() and not directory.is_symlink(), "missing or linked verification root")
    for name in ("logs", "accepted", "accepted/packages"):
        path = directory / name
        require(path.is_dir() and not path.is_symlink(), f"missing or linked verification directory: {name}")
    result = decode(read_file(directory / "accepted/result.json"))
    meta = result["inputs"]
    require(result["schema"] == 1 and result["status"] == "passed" and result["publication_ready"] is False,
            "missing local acceptance")
    require(meta == decode(read_file(directory / "inputs.json")), "input reports disagree")
    if commit is not None:
        require(meta["commit"] == commit and meta["working_tree"] is False, "wrong source commit")
        require(not run_text("git", "status", "--porcelain", "--untracked-files=all", "--",
                             *driver_hashes(), "scripts/linux_release/verify.py"),
                "packaging code differs from HEAD")
    arch = meta["arch"]
    require(type(meta["revision"]) is int and 2 <= meta["revision"] <= 2**32 - 1, "invalid revision")
    require(arch in ARCHES and meta["platform"] == f"linux/{ARCHES[arch]}"
            and meta["target"] == f"{arch}-unknown-linux-gnu", "inconsistent target")
    server = meta["docker_server"]
    require(server in ("linux/arm64", "linux/aarch64", "linux/amd64", "linux/x86_64"), "unknown Docker architecture")
    matching = server in (f"linux/{arch}", meta["platform"])
    require(meta["cross_architecture"] is (not matching) and (matching or not native),
            "native architecture required or inconsistent emulation flag")
    require(meta["images"] == images_for(ROOT, arch) and meta["driver_sha256"] == driver_hashes(),
            "image pins or packaging code differ from the checkout")
    with tempfile.TemporaryDirectory() as scratch:
        identity = snapshot(Path(scratch) / "source", working_tree=meta["working_tree"])
    require(all(meta[key] == value for key, value in identity.items()), "source snapshot differs from checkout")
    check_tool_pins(meta)
    checks = result["checks"]
    require([(item["format"], item["glibc"]) for item in checks] == list(RUNTIMES), "incomplete runtime matrix")
    for check in checks:
        kind, glibc = check["format"], check["glibc"]
        log = directory / f"logs/check-{kind}-{glibc}.log"
        require(check["image"] == meta["images"]["runtime" + glibc.replace(".", "")]
                and check["install_upgrade_remove"] is (kind != "archive"), f"invalid runtime evidence: {log.name}")
        check_log(log, meta, check, result["packages"])
    require(set(result["packages"]) == {"previous", "candidate"}, "expected both package revisions")
    check_packages(directory / "accepted/packages", meta, result["packages"]["candidate"])
    check_upgrade(meta, result["packages"])
    previous = directory / "accepted/upgrade-from"
    require(not previous.is_symlink(), "linked previous package directory")
    if previous.exists():
        check_packages(previous, {**meta, "revision": meta["revision"] - 1}, result["packages"]["previous"])
    check_inventory_page(directory, result)
    return meta


def verify_runs(directories, **options):
    runs = [verify(directory, **options) for directory in directories]
    if len(runs) > 1:
        require(sorted(meta["arch"] for meta in runs) == sorted(ARCHES),
                "expected one aarch64 and one x86_64 run")
        for key in ("version", "revision", "source_snapshot_sha256", "engine_source_id", "working_tree", "commit"):
            require(runs[0][key] == runs[1][key], f"runs differ in {key}")
    return runs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path, nargs="+", help="rehearsal outputs or extracted CI artifacts")
    parser.add_argument("--native", action="store_true", help="reject cross-architecture runs")
    parser.add_argument("--commit", help="require the specified clean source commit")
    args = parser.parse_args()
    try:
        for meta in verify_runs(args.run, native=args.native, commit=args.commit):
            print(f"Verified {meta['target']} revision {meta['revision']} against {meta['source_snapshot_sha256']}")
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError, tarfile.TarError) as exc:
        print(f"Linux verification stopped: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
