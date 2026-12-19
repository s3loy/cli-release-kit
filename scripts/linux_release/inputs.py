"""Resolve the exact engine, Rust distribution, nFPM and image inputs for a local rehearsal."""

import hashlib
import json
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[2]
GUIDES = ("LICENSE", "README.md", "CHANGELOG.md", "SECURITY.md")
ENGINE = ("Cargo.toml", "Cargo.lock", "build.rs", "src")
SOURCE = (*ENGINE, "rust-toolchain.toml", *GUIDES)
ARCHES = {"aarch64": "arm64", "x86_64": "amd64"}
# nFPM 2.49.0 release checksums. Linux values match src/ci/qualified.rs.
NFPM = {
    ("Darwin", "arm64"): "27728af45782962ab59a8ff13ae041c7d955fe51dd94ab7883d9c5966a233f5d",
    ("Darwin", "x86_64"): "182ba6c5ded85c87bf276dd80c0ecfd8a2f8b25f7db6ac5fb999557c5b4258ce",
    ("Linux", "arm64"): "d4eee71839e92c68cbd3b101640bad32d2856fc551acae0635be9118e48c9d9c",
    ("Linux", "x86_64"): "2afaa5ffb5e3493402e31e7c67a5a1fb42133e3f66fc315ca0051934125561c7",
}


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def run_text(*args):
    return subprocess.check_output(args, text=True, cwd=ROOT).strip()


def source_digest(source, inputs, domain):
    # build.rs uses sorted relative paths with 64-bit big-endian length prefixes.
    digest = hashlib.sha256(domain)
    # Rust PathBuf sorts by components (e.g. src/ci/foo.rs precedes src/ci.rs).
    for path in sorted(inputs, key=lambda p: p.parts):
        for data in (path.relative_to(source).as_posix().encode(), path.read_bytes()):
            digest.update(len(data).to_bytes(8, "big"))
            digest.update(data)
    return digest.hexdigest()


def engine_source_id(source):
    inputs = [source / name for name in ENGINE[:-1]]
    inputs.extend(path for path in (source / "src").rglob("*") if path.is_file())
    return source_digest(source, inputs, b"cli-release-kit-engine-source/v1\0")


def copy_working_tree(source):
    paths = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *SOURCE],
        cwd=ROOT,
    ).decode().split("\0")
    for name in filter(None, paths):
        relative = Path(name)
        if (relative.is_absolute() or ".." in relative.parts
                or (name not in SOURCE and relative.parts[0] != "src")):
            raise ValueError(f"unexpected release input: {name}")
        path = ROOT / relative
        if path.resolve() != path or path.is_symlink():
            raise ValueError(f"unexpected link in the release inputs: {name}")
        if not path.exists():
            continue  # Git still lists unstaged deletions.
        if not path.is_file() or path.stat().st_nlink != 1:
            raise ValueError(f"expected a regular unlinked file: {name}")
        dest = source / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        with path.open("rb") as reader, dest.open("xb") as writer:
            shutil.copyfileobj(reader, writer)


def archive_commit(source, commit):
    with tempfile.TemporaryFile() as data:
        subprocess.run(["git", "archive", "--format=tar", commit, "--", *SOURCE],
                       cwd=ROOT, stdout=data, check=True)
        data.seek(0)
        with tarfile.open(fileobj=data) as archive:
            if any(not (item.isdir() or item.isfile()) for item in archive):
                raise ValueError("unexpected link or special file in the release inputs")
            archive.extractall(source, filter="data")


def snapshot(source, *, working_tree=False):
    """Never mount a developer checkout, Git credentials, or ignored local state."""
    commit, epoch = run_text("git", "log", "-1", "--format=%H %ct", "HEAD").split()
    if working_tree:
        copy_working_tree(source)
    else:
        dirty = run_text("git", "status", "--porcelain", "--untracked-files=all", "--", *SOURCE)
        if dirty:
            raise ValueError(f"release inputs differ from HEAD. Use --working-tree for local changes:\n{dirty}")
        archive_commit(source, commit)
    files = [path for path in source.rglob("*") if path.is_file()]
    if not (source / "src").is_dir() or any(not (source / name).is_file() for name in SOURCE if name != "src"):
        raise ValueError("missing required release inputs")
    return {
        "commit": None if working_tree else commit, "base_commit": commit, "working_tree": working_tree,
        "source_snapshot_sha256": source_digest(source, files, b"relship-linux-source/v1\0"),
        "epoch": int(epoch), "engine_source_id": engine_source_id(source),
        "cargo_lock_sha256": sha256(source / "Cargo.lock"),
        "version": tomllib.loads((source / "Cargo.toml").read_text())["package"]["version"],
        "toolchain": tomllib.loads((source / "rust-toolchain.toml").read_text())["toolchain"]["channel"],
    }


def download(cache, url, expected, offline):
    name = url.rsplit("/", 1)[-1]
    path = cache / name
    if path.is_symlink():
        raise ValueError(f"refusing a symlink in the download cache: {path}")
    if not path.exists():
        if offline:
            raise ValueError(f"missing offline input: {path}")
        with tempfile.TemporaryDirectory(dir=cache) as tmp:
            fresh = Path(tmp) / name
            subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                            "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
                            "--connect-timeout", "30", "--max-time", "900",
                            "--output", fresh, url], check=True)
            if sha256(fresh) != expected:
                raise ValueError(f"unexpected SHA-256 for {url}")
            fresh.replace(path)
    if not path.is_file() or sha256(path) != expected:
        raise ValueError(f"invalid cached input: {path}")
    return path


def host_packager(cache, work, offline):
    system = platform.system()
    machine = {"aarch64": "arm64", "amd64": "x86_64"}.get(platform.machine(), platform.machine())
    expected = NFPM.get((system, machine))
    if not expected:
        raise ValueError(f"no reviewed nFPM archive for {system}/{machine}")
    name = f"nfpm_2.49.0_{system}_{machine}.tar.gz"
    url = f"https://github.com/goreleaser/nfpm/releases/download/v2.49.0/{name}"
    path = download(cache, url, expected, offline)
    # The cache can be shared. Extract only from the rechecked private copy.
    staged = work / name
    with path.open("rb") as src, staged.open("xb") as dest:
        shutil.copyfileobj(src, dest)
    if sha256(staged) != expected:
        raise ValueError(f"nFPM archive changed while staging: {name}")
    program = work / "nfpm"
    with tarfile.open(staged) as archive:
        member = archive.getmember("nfpm")
        if not member.isfile():
            raise ValueError("missing regular nFPM executable")
        with archive.extractfile(member) as stream, program.open("xb") as out:
            shutil.copyfileobj(stream, out)
    program.chmod(0o755)
    return program, {"archive": name, "archive_sha256": expected, "sha256": sha256(program)}


def rust_inputs(source, cache, tools, version, target, offline):
    pins = source / "src/compatibility/pins"
    manifest = pins / f"channel-rust-{version}.toml"
    if sha256(manifest) != (pins / f"{manifest.name}.sha256").read_text().split()[0]:
        raise ValueError("Rust channel checksum mismatch")
    packages = tomllib.loads(manifest.read_text())["pkg"]
    hashes = {}
    tools.mkdir()
    for component in ("cargo", "rustc", "rust-std"):
        item = packages[component]["target"][target]
        path = download(cache, item["xz_url"], item["xz_hash"], offline)
        # Only these three files are visible inside the build container.
        staged = tools / path.name
        shutil.copyfile(path, staged)
        if sha256(staged) != item["xz_hash"]:
            raise ValueError(f"Rust archive changed while staging: {path.name}")
        hashes[path.name] = item["xz_hash"]
    return hashes


def images_for(source, arch):
    name = "arm64" if arch == "aarch64" else arch
    pins = source / "src/compatibility" / f"{name}-image-pins.json"
    entries = json.loads(pins.read_text())
    images = {item["name"]: item["reference"] for item in entries}
    if set(images) != {"build217", "runtime217", "runtime231", "runtime239"} or len(entries) != 4:
        raise ValueError("incomplete or duplicate Linux profile")
    for item in entries:
        if (item["platform"] != f"linux/{ARCHES[arch]}"
                or not item["reference"].endswith("@" + item["manifest_digest"])
                or not re.fullmatch(r"sha256:[0-9a-f]{64}", item["manifest_digest"])):
            raise ValueError(f"invalid image pin: {item['name']}")
    return images
