"""One local/CI rehearsal path around native tools and consumer contracts."""
from importlib.metadata import version as distribution_version
from pathlib import Path
import platform
import re
import shutil
import sys

from libarchive import ffi

from .artifacts import stage_dist_artifacts
from .config import load, within
from .content import check_content, digest, extract_checked, package_binaries
from .inventory import read_json
from .native import (archive_prefix, executable_archives, flags, input_hashes,
                     interpret, package_input, plan, source_identity, tools, write_json)
from .process import Commands, clear_generated, generated_paths
from .selection import require_files


def context(product, version, target):
    return {"KIT_PRODUCT": product, "KIT_VERSION": version, "KIT_TARGET": target}


def doctor(root, config_file, output, dist=None, nfpm=None, targets=(), tag=None):
    contract, config_path = load(root, config_file)
    commands = Commands(root, output / "logs", contract["timeout-seconds"])
    toolset = tools(commands, dist, nfpm, packages=bool(contract["packages"]))
    manifest = plan(commands, toolset["dist"]["path"], targets, tag)
    archives, selected = interpret(manifest, contract)
    generated_paths(root, contract["generated"])
    result = {"tools": toolset, "targets": selected, "archives": archives,
              "source": source_identity(root), "input_sha256": input_hashes(root, config_path, contract),
              "runtime": {"python": sys.version, "platform": platform.platform(),
                          "libarchive": ffi.version_number(),
                          "libarchive-c": distribution_version("libarchive-c"),
                          "PyYAML": distribution_version("PyYAML")}}
    write_json(output / "plan.json", manifest)
    return contract, commands, manifest, result


def verify_archive(commands, root, output, name, info, policy, *, skip_runtime):
    path = root / "target/distrib" / name
    prefix = archive_prefix(name)
    receipt = check_content(path, policy, root, binaries=info["binaries"], prefix=prefix)
    receipt.update({"archive_sha256": digest(path), **info, "prefix": prefix})
    if skip_runtime:
        receipt["runtime"] = {"passed": False, "reason": "explicit --skip-runtime"}
        return receipt
    extracted = extract_checked(path, output / ".private/runtime" / name, prefix=prefix)
    binary_name = policy["binary"] + (".exe" if "-windows-" in info["target"] else "")
    if binary_name not in info["binaries"]:
        raise ValueError(f"product smoke binary is absent from native archive: {binary_name}")
    binary = extracted / binary_name
    env = {**context(info["product"], info["version"], info["target"]),
           "KIT_BINARY": str(binary), "KIT_ARCHIVE_DIR": str(extracted)}
    version = commands.run([binary, *policy["version-args"]], name + "-version", env)
    if not re.search(r"(?<![\w.+-])" + re.escape(info["version"]) + r"(?![\w.+-])", version):
        raise ValueError(f"packaged version output differs from native release: {name}")
    commands.hooks(policy["smoke"], name + "-smoke", env)
    receipt["runtime"] = {"passed": True, "binary": binary_name, "product_hook_count": len(policy["smoke"])}
    return receipt


def build_packages(commands, root, output, contract, toolset, archives, receipts, target):
    packages = []
    for policy in contract["packages"]:
        if policy["target"] != target:
            continue
        name, info = next((n, a) for n, a in archives.items()
                          if a["target"] == target and a["product"] == policy["product"])
        env = {**context(info["product"], info["version"], target), "KIT_PACKAGE_ID": policy["id"]}
        native_config = within(root, policy["config"])
        for kind in policy["formats"]:
            metadata = package_input(native_config, info["version"], target, {**commands.env, **env}, kind)
            directory = output / ".private/packages" / policy["id"] / kind
            directory.mkdir(parents=True)
            label = policy["id"] + "-" + kind
            commands.run([toolset["nfpm"]["path"], "package", "--config", native_config,
                          "--packager", kind, "--target", str(directory)], label, env)
            candidates = list(directory.iterdir())
            if len(candidates) != 1 or not candidates[0].is_file() or candidates[0].is_symlink():
                raise ValueError("nFPM must produce exactly one regular native package per invocation")
            package = candidates[0]
            receipt = check_content(package, policy, root, kind=kind)
            matched = package_binaries(receipt, info, receipts[name])
            package_hash = digest(package)
            commands.hooks(policy["smoke"], label + "-smoke",
                           {**env, "KIT_PACKAGE_FILE": str(package), "KIT_PACKAGE_FORMAT": kind})
            if digest(package) != package_hash:
                raise ValueError("native package changed during product verification")
            packages.append({"id": policy["id"], "format": kind, "target": target,
                             "product": info["product"], "metadata": metadata,
                             "filename": package.name, "sha256": package_hash,
                             "content": receipt, "matched_binaries": matched,
                             "product_hook_count": len(policy["smoke"])})
    return packages


def rehearse(root, config_file, output, dist=None, nfpm=None, targets=(), tag=None, skip_runtime=False):
    root, output = Path(root).resolve(), Path(output).resolve()
    if output.exists():
        raise ValueError("rehearsal output must be absent; previous attempt evidence is preserved")
    contract, _ = load(root, config_file)
    reserved = [root / "target/distrib", *(within(root, p) for p in contract["generated"])]
    if any(p == output or p in output.parents or output in p.parents for p in reserved):
        raise ValueError("rehearsal output overlaps native or generated resources")
    output.mkdir(parents=True)
    report = {"schema": 1, "status": "failed", "publication_ready": False,
              "archive_checks": {}, "packages": []}
    try:
        contract, commands, manifest, facts = doctor(root, config_file, output, dist, nfpm, targets, tag)
        report.update(facts)
        report["config_file"] = config_file
        report["framework_code_sha256"] = {p.name: digest(p) for p in Path(__file__).parent.glob("*.py")}
        archives, selected = facts["archives"], facts["targets"]
        policies = {p["name"]: p for p in contract["products"]}
        if "SOURCE_DATE_EPOCH" not in commands.env:
            import subprocess
            commands.env["SOURCE_DATE_EPOCH"] = subprocess.check_output(
                ["git", "show", "-s", "--format=%ct", "HEAD"], cwd=root, text=True).strip()
        for target in selected:
            clear_generated(root, contract["generated"])
            env = {"KIT_TARGET": target, "KIT_PROJECT_DIR": str(root)}
            commands.hooks(contract["prepare"], target + "-prepare", env)
            for generated in contract["generated"]:
                if not within(root, generated).is_dir():
                    raise ValueError(f"preparation did not create declared directory: {generated}")
            result = commands.run([facts["tools"]["dist"]["path"], "build", "--artifacts=local",
                                   "--output-format=json", *flags([target], tag)], target + "-build")
            local_manifest = read_json(result)
            if set(executable_archives(local_manifest)) != {n for n, a in archives.items() if a["target"] == target}:
                raise ValueError("native local build differs from the planned archive set")
            write_json(root / "target/distrib" / (target + "-dist-manifest.json"), local_manifest)
            for name, info in archives.items():
                if info["target"] == target:
                    report["archive_checks"][name] = verify_archive(
                        commands, root, output, name, info, policies[info["product"]], skip_runtime=skip_runtime)
            report["packages"].extend(build_packages(commands, root, output, contract, facts["tools"],
                                                     archives, report["archive_checks"], target))
        result = commands.run([facts["tools"]["dist"]["path"], "build", "--artifacts=global",
                               "--output-format=json", *flags(selected, tag)], "global-build")
        final = read_json(result)
        if interpret(final, contract)[0] != archives:
            raise ValueError("native global build differs from the planned archive set")
        write_json(output / "native-manifest.json", final)
        report["native_manifest_sha256"] = digest(output / "native-manifest.json")
        staging = output / ".private/selection"
        staging.mkdir(parents=True, exist_ok=False)
        stage_dist_artifacts(final, root / "target/distrib", staging / "native")
        for name, receipt in report["archive_checks"].items():
            if digest(staging / "native" / name) != receipt["archive_sha256"]:
                raise ValueError("archive changed after content/runtime verification")
        package_root = output / ".private/packages"
        expected = {package_root / p["id"] / p["format"] / p["filename"] for p in report["packages"]}
        require_files(package_root, expected)
        if package_root.exists():
            for receipt in report["packages"]:
                package = output / ".private/packages" / receipt["id"] / receipt["format"] / receipt["filename"]
                if package.is_symlink() or digest(package) != receipt["sha256"]:
                    raise ValueError("native package changed after content/runtime verification")
            shutil.move(package_root, staging / "packages")
        if input_hashes(root, root / config_file, contract) != report["input_sha256"]:
            raise ValueError("consumer static inputs changed during rehearsal")
        report["status"] = "build-only" if skip_runtime else "passed"
        report["configured_checks_passed"] = not skip_runtime
        if skip_runtime:
            staging.rename(output / "build-only")
        else:
            staging.rename(output / "verified")
    except Exception as error:
        report["error"] = str(error)
        write_json(output / "report.json", report)
        raise
    write_json(output / "report.json", report)
    return report
