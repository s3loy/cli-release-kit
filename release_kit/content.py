"""Independent content checks using libarchive for all supported package formats."""
from contextlib import contextmanager
import hashlib
from pathlib import Path
import posixpath

import libarchive

from .config import relative, within

LIMIT = 512 * 1024 * 1024
ARCH_METADATA = {".PKGINFO", ".MTREE", ".BUILDINFO"}


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def clean_name(name, *, directory=False):
    if not isinstance(name, str):
        raise ValueError("archive path must be Unicode")
    while name.startswith("./"):
        name = name[2:]
    name = name.rstrip("/") if directory else name
    if directory and name in {"", "."}:
        return ""
    return relative(name)


def bounded_bytes(entry):
    if entry.size is None or not 0 <= entry.size <= LIMIT:
        raise ValueError("invalid envelope member size")
    blocks, total = [], 0
    for block in entry.get_blocks():
        total += len(block)
        if total > LIMIT:
            raise ValueError("envelope member exceeds inspection limit")
        blocks.append(block)
    if total != entry.size:
        raise ValueError("envelope member size mismatch")
    return b"".join(blocks)


@contextmanager
def reader(path, kind=None):
    if kind != "deb":
        with libarchive.file_reader(str(path)) as entries:
            yield entries
        return
    # libarchive reads Debian's ar envelope and its compressed tar payload.
    # No package-format parser, decompressor or unpacking executable is added.
    data = None
    names = set()
    with libarchive.file_reader(str(path)) as outer:
        for entry in outer:
            name = clean_name(entry.pathname)
            if name in names or not entry.isfile:
                raise ValueError("invalid Debian package envelope")
            names.add(name)
            if name.startswith("data.tar"):
                if data is not None:
                    raise ValueError("multiple Debian payloads")
                data = bounded_bytes(entry)
            elif name == "debian-binary":
                if bounded_bytes(entry) != b"2.0\n":
                    raise ValueError("unsupported Debian package version")
            elif not name.startswith("control.tar"):
                raise ValueError(f"unexpected Debian envelope member: {name}")
    if data is None or "debian-binary" not in names or not any(n.startswith("control.tar") for n in names):
        raise ValueError("incomplete Debian package envelope")
    with libarchive.memory_reader(data) as entries:
        yield entries


def inspect_content(path, *, kind=None, prefix=""):
    records, seen, total = {}, set(), 0
    with reader(path, kind) as entries:
        for entry in entries:
            name = clean_name(entry.pathname, directory=entry.isdir)
            if not name:
                continue
            if name in seen:
                raise ValueError(f"duplicate archive member: {name}")
            seen.add(name)
            if prefix:
                if name == prefix and entry.isdir:
                    continue
                if not name.startswith(prefix + "/"):
                    raise ValueError(f"member outside declared archive root: {name}")
                name = name[len(prefix) + 1:]
            if entry.isdir:
                continue
            if entry.islnk or entry.isdev or entry.perm & 0o6000:
                raise ValueError(f"unsupported archive entry type or permissions: {name}")
            mode = entry.perm
            if entry.issym:
                link = entry.linkpath
                if not isinstance(link, str) or "\\" in link or link.startswith("/"):
                    raise ValueError(f"unsafe archive symlink: {name}")
                target = posixpath.normpath(posixpath.join(posixpath.dirname(name), link))
                relative(target)
                records[name] = {"type": "link", "target": link, "resolved": target, "mode": mode}
            elif entry.isfile:
                if entry.size is None or entry.size < 0 or total + entry.size > LIMIT:
                    raise ValueError("archive exceeds inspection limit")
                actual, hasher = 0, hashlib.sha256()
                for block in entry.get_blocks():
                    actual += len(block)
                    if total + actual > LIMIT:
                        raise ValueError("archive exceeds inspection limit")
                    hasher.update(block)
                if actual != entry.size:
                    raise ValueError(f"archive size mismatch: {name}")
                total += actual
                records[name] = {"type": "file", "size": actual, "sha256": hasher.hexdigest(), "mode": mode}
            else:
                raise ValueError(f"unsupported archive entry: {name}")
    for name, record in records.items():
        visited = {name}
        while record["type"] == "link":
            target = record["resolved"]
            if target in visited or target not in records:
                raise ValueError(f"cyclic or dangling archive link: {name}")
            visited.add(target)
            record = records[target]
    return records


def check_content(path, policy, root, *, binaries=(), prefix="", kind=None, expected_matches=None):
    records = inspect_content(path, kind=kind, prefix=prefix)
    metadata = {n: records.pop(n) for n in ARCH_METADATA if kind == "archlinux" and n in records}
    expected = {n.removeprefix("/") if kind else n for n in policy["files"]} | set(binaries)
    if set(records) != expected:
        raise ValueError(f"content mismatch in {Path(path).name}: missing={sorted(expected-set(records))}, extra={sorted(set(records)-expected)}")
    links = {k.removeprefix("/") if kind else k: v for k, v in policy["links"].items()}
    for name, entry in records.items():
        if (entry["type"] == "link") != (name in links) or (name in links and entry["target"] != links[name]):
            raise ValueError(f"undeclared or mismatched link: {name}")
    matches = {} if expected_matches is None else expected_matches
    if expected_matches is None:
        for name, source in policy["matches"].items():
            source_path = within(root, source)
            if not source_path.is_file():
                raise ValueError(f"missing content source: {source}")
            matches[name.removeprefix("/") if kind else name] = digest(source_path)
    for name, expected_hash in matches.items():
        if records[name].get("sha256") != expected_hash:
            raise ValueError(f"content bytes differ from declared source: {name}")
    for name in binaries:
        if records[name]["type"] != "file" or not records[name]["mode"] & 0o111:
            raise ValueError(f"native binary is not a regular executable: {name}")
    return {"members": records, "metadata": metadata, "source_matches": matches}


def extract_checked(path, destination, *, prefix=""):
    """Materialize already inspected regular files, then internal symlinks."""
    records = inspect_content(path, prefix=prefix)
    root = Path(destination)
    root.mkdir(parents=True, exist_ok=False)
    with reader(path) as entries:
        for entry in entries:
            name = clean_name(entry.pathname, directory=entry.isdir)
            if not name or entry.isdir:
                continue
            name = name[len(prefix) + 1:] if prefix else name
            if entry.issym:
                continue
            target = within(root, name)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as stream:
                for block in entry.get_blocks():
                    stream.write(block)
            target.chmod(records[name]["mode"] & 0o777)
    for name, entry in records.items():
        if entry["type"] == "link":
            target = within(root, name)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.symlink_to(entry["target"])
    return root


def package_binaries(receipt, info, archive_receipt):
    """Bind programs by native name and bytes; completions can share a basename."""
    matched = []
    for member, data in receipt["members"].items():
        binary = Path(member).name
        if (binary in info["binaries"] and data["type"] == "file"
                and data["sha256"] == archive_receipt["members"][binary]["sha256"]):
            if not data["mode"] & 0o111:
                raise ValueError("native package executable bytes or permissions differ from verified archive")
            matched.append(binary)
    if not matched:
        raise ValueError("native package contains no matching verified product executable")
    return matched
