"""Strict, small consumer contract; native tools retain their own configuration."""
from pathlib import Path, PurePosixPath
import re
import tomllib

from .inventory import identifier


def keys(value, allowed, label):
    if not isinstance(value, dict) or set(value) - set(allowed):
        raise ValueError(f"unknown fields or invalid table: {label}")


def relative(value):
    if (not isinstance(value, str) or not value or "\\" in value
            or any(c in value for c in "\n\r\0:")
            or value.startswith("/") or any(p in {"", ".", ".."} for p in value.split("/"))):
        raise ValueError(f"unsafe relative path: {value!r}")
    return value


def within(root, value):
    path = Path(root) / relative(value)
    if Path(root).resolve() not in path.resolve().parents:
        raise ValueError(f"path leaves the project: {value}")
    return path


def secret_name(name):
    return bool(re.search(r"(^|_)(TOKEN|SECRET|PASSWORD|PRIVATE_KEY|CREDENTIALS?)($|_)", name.upper()))


def hooks(value, label):
    if not isinstance(value, list):
        raise ValueError(f"{label} must be an array of hook tables")
    for hook in value:
        keys(hook, {"command", "env"}, label)
        command = hook.get("command")
        if (not isinstance(command, list) or not command
                or any(not isinstance(x, str) or not x or "\0" in x for x in command)):
            raise ValueError(f"{label}.command requires an argv array")
        env = hook.setdefault("env", {})
        if (not isinstance(env, dict) or any(not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", k)
                or not isinstance(v, str) or "\0" in v or secret_name(k) or k.startswith("KIT_")
                for k, v in env.items())):
            raise ValueError(f"{label}.env has invalid, reserved or credential fields")


def content(policy, label, *, package=False):
    files = policy.setdefault("files", [])
    if (not isinstance(files, list) or any(not isinstance(n, str) for n in files)
            or len(files) != len(set(files))):
        raise ValueError(f"{label}.files must be a unique array")
    for name in files:
        relative(name.removeprefix("/") if package and isinstance(name, str) else name)
    for field in ["matches", "links"]:
        values = policy.setdefault(field, {})
        if not isinstance(values, dict) or set(values) - set(files):
            raise ValueError(f"{label}.{field} must reference declared files")
        for name, value in values.items():
            if field == "matches":
                relative(value)
            elif not isinstance(value, str) or not value or "\0" in value or "\\" in value:
                raise ValueError(f"invalid link target: {label}.{name}")
    if set(policy["matches"]) & set(policy["links"]):
        raise ValueError(f"a content path cannot be both a source match and link: {label}")


def load(root, filename="pyproject.toml"):
    root = Path(root).resolve(strict=True)
    path = within(root, filename)
    full = tomllib.loads(path.read_text(encoding="utf-8"))
    contract = full.get("tool", {}).get("cli-release-kit")
    keys(contract, {"schema", "generated", "prepare", "products", "packages", "timeout-seconds"}, "cli-release-kit")
    if type(contract.get("schema")) is not int or contract["schema"] != 1:
        raise ValueError("unsupported cli-release-kit contract schema")
    contract.setdefault("generated", [])
    contract.setdefault("prepare", [])
    contract.setdefault("packages", [])
    contract.setdefault("timeout-seconds", 1200)
    if type(contract["timeout-seconds"]) is not int or not 1 <= contract["timeout-seconds"] <= 3600:
        raise ValueError("timeout-seconds must be 1..3600")
    generated = contract["generated"]
    if (not isinstance(generated, list) or any(not isinstance(n, str) for n in generated)
            or len(set(generated)) != len(generated)):
        raise ValueError("generated requires a unique path array")
    for name in generated:
        relative(name)
        if PurePosixPath(name).parts[0] != "target" or len(PurePosixPath(name).parts) < 2:
            raise ValueError("generated directories must be beneath target/")
    for name in generated:
        if any(name.startswith(other + "/") for other in generated if other != name):
            raise ValueError("generated directories must not overlap")
    hooks(contract["prepare"], "prepare")
    products = contract.get("products")
    if not isinstance(products, list) or not products:
        raise ValueError("declare at least one product content contract")
    names = []
    for product in products:
        keys(product, {"name", "files", "matches", "links", "smoke", "binary", "version-args"}, "products")
        names.append(identifier(product["name"]))
        product.setdefault("smoke", [])
        product.setdefault("binary", product["name"])
        identifier(product["binary"])
        args = product.setdefault("version-args", ["--version"])
        if not isinstance(args, list) or not args or any(not isinstance(x, str) or "\0" in x for x in args):
            raise ValueError("version-args requires an argv array")
        hooks(product["smoke"], "product.smoke")
        content(product, product["name"])
    if len(set(names)) != len(names):
        raise ValueError("duplicate product content contracts")
    if not isinstance(contract["packages"], list):
        raise ValueError("packages requires an array of tables")
    package_names = []
    for package in contract["packages"]:
        keys(package, {"id", "product", "target", "config", "formats", "files", "matches", "links", "smoke"}, "packages")
        package_names.append(identifier(package["id"]))
        if package["product"] not in names:
            raise ValueError("package product has no content contract")
        identifier(package["target"])
        if "-linux-" not in package["target"]:
            raise ValueError("native package integration currently supports Linux targets")
        if not within(root, package["config"]).is_file():
            raise ValueError(f"missing native nFPM configuration: {package['config']}")
        formats = package["formats"]
        if (not isinstance(formats, list) or not formats or any(not isinstance(n, str) for n in formats)
                or len(set(formats)) != len(formats)
                or set(formats) - {"deb", "rpm", "archlinux"}):
            raise ValueError("supported native formats: deb, rpm, archlinux")
        if not package.get("files"):
            raise ValueError("native packages require an independent exact content contract")
        content(package, package["id"], package=True)
        package.setdefault("smoke", [])
        hooks(package["smoke"], "package.smoke")
    if len(set(package_names)) != len(package_names):
        raise ValueError("duplicate native package ids")
    return contract, path
