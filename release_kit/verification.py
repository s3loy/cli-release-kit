"""Recheck saved native and package bytes against the consumer content contract."""
from pathlib import Path

from .artifacts import verify_dist_directory
from .config import load
from .content import check_content, digest, package_binaries
from .inventory import identifier, read_json
from .native import archive_prefix, input_hashes, interpret
from .selection import require_files


def verify(root, config_file, output):
    root, output = Path(root).resolve(), Path(output).resolve(strict=True)
    contract, config_path = load(root, config_file)
    report = read_json((output / "report.json").read_bytes())
    if report.get("schema") != 1 or report.get("status") != "passed" or report.get("configured_checks_passed") is not True:
        raise ValueError("only a completed rehearsal with runtime evidence can be verified")
    if input_hashes(root, config_path, contract) != report["input_sha256"]:
        raise ValueError("consumer input set or bytes changed since rehearsal")
    manifest_path = output / "native-manifest.json"
    if manifest_path.is_symlink() or digest(manifest_path) != report["native_manifest_sha256"]:
        raise ValueError("native manifest differs from saved rehearsal")
    manifest = read_json(manifest_path.read_bytes())
    native = output / "verified/native"
    selected = output / "verified"
    if (selected.is_symlink() or any(p.is_symlink() for p in selected.iterdir())
            or {p.name for p in selected.iterdir()} - {"native", "packages"}):
        raise ValueError("unexpected files or links in verified selection root")
    verify_dist_directory(manifest, native)
    archives, targets = interpret(manifest, contract)
    if targets != report["targets"]:
        raise ValueError("saved target selection differs from native manifest")
    if set(archives) != set(report["archive_checks"]):
        raise ValueError("saved archive evidence does not cover the native release set")
    products = {p["name"]: p for p in contract["products"]}
    for name, info in archives.items():
        receipt = report["archive_checks"][name]
        if (any(receipt[k] != v for k, v in info.items()) or receipt["runtime"]["passed"] is not True
                or receipt["prefix"] != archive_prefix(name)
                or digest(native / name) != receipt["archive_sha256"]):
            raise ValueError("archive evidence differs from selected native bytes")
        policy = products[info["product"]]
        if set(receipt["source_matches"]) != set(policy["matches"]):
            raise ValueError("archive source-byte match evidence is incomplete")
        check_content(native / name, policy, root, prefix=receipt["prefix"], binaries=info["binaries"],
                      expected_matches=receipt["source_matches"])
    policies = {p["id"]: p for p in contract["packages"]}
    expected_files, observed = set(), set()
    for receipt in report["packages"]:
        identifier(receipt["filename"])
        policy = policies[receipt["id"]]
        key = receipt["id"], receipt["format"]
        if (key in observed or receipt["format"] not in policy["formats"]
                or receipt["target"] != policy["target"] or receipt["product"] != policy["product"]):
            raise ValueError("native package evidence has duplicate or unexpected variants")
        observed.add(key)
        package = output / "verified/packages" / receipt["id"] / receipt["format"] / receipt["filename"]
        expected_files.add(package)
        if package.is_symlink() or not package.is_file() or digest(package) != receipt["sha256"]:
            raise ValueError("native package bytes differ from verified rehearsal")
        matches = receipt["content"]["source_matches"]
        if set(matches) != {name.removeprefix("/") for name in policy["matches"]}:
            raise ValueError("native package source-byte match evidence is incomplete")
        content = check_content(package, policy, root, kind=receipt["format"], expected_matches=matches)
        name, info = next((n, a) for n, a in archives.items()
                          if a["product"] == policy["product"] and a["target"] == policy["target"])
        package_binaries(content, info, report["archive_checks"][name])
    selected_targets = set(targets)
    required = {(p["id"], kind) for p in contract["packages"] if p["target"] in selected_targets for kind in p["formats"]}
    if observed != required:
        raise ValueError("native package evidence is incomplete")
    package_root = output / "verified/packages"
    require_files(package_root, expected_files)
    print(f"verified rehearsal: archives={len(archives)}, packages={len(expected_files)}")
    return {"status": "verified", "archives": len(archives), "packages": len(expected_files), "publication_ready": False}
