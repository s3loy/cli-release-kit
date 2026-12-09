"""Validate target inventory cohorts before exporting native dist extras."""
import hashlib
import json
from pathlib import Path
import re


def identifier(value):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]*", value):
        raise ValueError(f"unsafe artifact identifier: {value!r}")
    return value


def read_json(payload):
    def unique_pairs(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate JSON key: {key}")
            result[key] = value
        return result
    return json.loads(payload, object_pairs_hook=unique_pairs)


def collect(input_dir, output_dir, *, name, version, targets, lock_digest, identity):
    """Export only a complete, matching cohort; the consumer validates schemas.

    No GitHub API, environment discovery or downloads happen here. Transport
    must supply an isolated directory containing precisely the expected inputs.
    A producer failure must abort the caller's dist build; stale output files
    are never a successful result. This is not an atomic publication primitive.
    """
    identifier(name)
    targets = list(targets)
    if not targets or len(targets) != len(set(targets)):
        raise ValueError("expected a nonempty, unique target set")
    for target in targets:
        identifier(target)
    if not re.fullmatch(r"[0-9a-f]{64}", lock_digest):
        raise ValueError("expected a SHA-256 lockfile digest")
    if set(identity) != {"repository", "source-sha", "run-id", "run-attempt"}:
        raise ValueError("identity requires repository, source-sha, run-id and run-attempt")
    if any(not isinstance(v, str) or not v for v in identity.values()):
        raise ValueError("identity values must be nonempty strings")
    if not re.fullmatch(r"[0-9a-f]{40}", identity["source-sha"]):
        raise ValueError("expected a full source commit")
    source, destination = Path(input_dir).resolve(), Path(output_dir).resolve()
    if source == destination or source in destination.parents or destination in source.parents:
        raise ValueError("input and export directories must be separate")
    expected_inputs = {f"{name}-{target}.input.cdx.json" for target in targets}
    if {p.name for p in source.iterdir()} != expected_inputs:
        raise ValueError("inventory input set differs from declared targets")
    payloads = {}
    for target in targets:
        path = source / f"{name}-{target}.input.cdx.json"
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"inventory is not a regular file: {path.name}")
        payload = path.read_bytes()
        bom = read_json(payload)
        metadata = bom["metadata"]
        if (bom.get("bomFormat"), bom.get("specVersion")) != ("CycloneDX", "1.5"):
            raise ValueError(f"wrong inventory format: {path.name}")
        component = metadata["component"]
        if (component["name"], component["version"]) != (name, version):
            raise ValueError(f"wrong product/version: {path.name}")
        expected = {"target": target, "lockfile-sha256": lock_digest, **identity}
        for key, value in expected.items():
            key = f"{name}:{key}"
            values = [p["value"] for p in metadata["properties"] if p["name"] == key]
            if values != [value]:
                raise ValueError(f"wrong or ambiguous {key}: {path.name}")
        payloads[f"{name}-{target}.cdx.json"] = payload
    destination.mkdir(parents=True, exist_ok=True)
    if any(p.name not in payloads or p.is_symlink() or not p.is_file() for p in destination.iterdir()):
        raise ValueError("unexpected file in inventory export directory")
    for filename, payload in payloads.items():
        (destination / filename).write_bytes(payload)
        print(f"inventory verified: {filename} sha256={hashlib.sha256(payload).hexdigest()}")
    return list(payloads)
