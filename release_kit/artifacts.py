"""Exact-set checks for native dist artifacts, not publication authorization."""
import hashlib
from pathlib import Path
import re
import shutil
import tempfile

from .inventory import identifier


def artifact_names(manifest):
    artifacts = manifest["artifacts"]
    if not isinstance(artifacts, dict) or not artifacts:
        raise ValueError("dist manifest has no artifacts")
    for name, artifact in artifacts.items():
        identifier(name)
        if artifact.get("name") != name:
            raise ValueError(f"artifact name differs from native manifest key: {name}")
    return set(artifacts)


def verify_dist_directory(manifest, directory):
    """Reject undeclared files, missing payload digests and aggregate omissions.

    The engine manifest is the source of declared artifacts. This checks native
    output consistency; final manifest/proof signing and release identity remain
    separate acceptance requirements. Checksums are integrity, not authentication.
    """
    root = Path(directory)
    expected = artifact_names(manifest)
    actual = {p.name for p in root.iterdir()}
    if actual != expected:
        raise ValueError(f"artifact set mismatch: missing={sorted(expected-actual)}, extra={sorted(actual-expected)}")
    for name, artifact in manifest["artifacts"].items():
        path = root / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"artifact must be a regular file: {name}")
    checksum_names = {n for n, a in manifest["artifacts"].items() if a["kind"] == "checksum"}
    aggregate_names = {n for n, a in manifest["artifacts"].items() if a["kind"] == "unified-checksum"}
    if aggregate_names != {"sha256.sum"}:
        raise ValueError("exactly the native SHA-256 aggregate is required")
    consumed_checksums = set()
    payload_digests = {}
    for name, artifact in manifest["artifacts"].items():
        path = root / name
        if artifact["kind"] in {"checksum", "unified-checksum"}:
            continue
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if artifact.get("checksums", {}).get("sha256") != digest:
            raise ValueError(f"missing or incorrect native SHA-256: {name}")
        payload_digests[name] = digest
        sidecar = artifact.get("checksum")
        if sidecar is not None:
            if sidecar not in expected or manifest["artifacts"][sidecar]["kind"] != "checksum":
                raise ValueError(f"missing declared checksum sidecar: {name}")
            if sidecar in consumed_checksums:
                raise ValueError(f"checksum sidecar has multiple payload references: {sidecar}")
            consumed_checksums.add(sidecar)
            if (root / sidecar).read_text(encoding="utf-8").strip() != f"{digest} *{name}":
                raise ValueError(f"incorrect native checksum sidecar: {name}")
    if consumed_checksums != checksum_names:
        raise ValueError("unreferenced native checksum artifact")
    aggregate = root / "sha256.sum"
    if ("sha256.sum" not in expected
            or manifest["artifacts"]["sha256.sum"]["kind"] != "unified-checksum"):
        raise ValueError("native SHA-256 aggregate is required")
    recorded = {}
    for line in aggregate.read_text(encoding="utf-8").splitlines():
        # cargo-dist 0.33.0 appends an extra trailing newline.
        if not line:
            continue
        match = re.fullmatch(r"([0-9a-f]{64}) [ *](.+)", line)
        if not match:
            raise ValueError("malformed native aggregate entry")
        digest, name = match.groups()
        identifier(name)
        if name in recorded:
            raise ValueError(f"duplicate native aggregate entry: {name}")
        recorded[name] = digest
    if recorded != payload_digests:
        raise ValueError("native aggregate does not cover exactly the declared payloads")
    print(f"native artifact set verified: files={len(expected)}, payloads={len(payload_digests)}")
    return payload_digests


def stage_dist_artifacts(manifest, source, destination):
    """Select explicit native filenames, verify in isolation, then expose them.

    Scratch inputs, unpacked build trees and local dist manifests may coexist in
    source; none can enter the selected directory through a wildcard upload.
    Destination must be absent so failed runs cannot reuse a previous selection.
    """
    source, destination = Path(source), Path(destination)
    if destination.exists():
        raise ValueError("artifact selection destination already exists")
    names = artifact_names(manifest)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".kit-selection-", dir=destination.parent) as temp:
        staged = Path(temp) / "artifacts"
        staged.mkdir()
        for name in sorted(names):
            path = source / name
            if path.is_symlink() or not path.is_file():
                raise ValueError(f"missing or non-regular artifact: {name}")
            shutil.copyfile(path, staged / name)
        verify_dist_directory(manifest, staged)
        staged.rename(destination)
    return sorted(names)
