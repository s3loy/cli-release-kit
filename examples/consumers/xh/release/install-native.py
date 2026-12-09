"""Install normally, inspect installed content, exercise the product and remove it."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib

kind, product = os.environ["KIT_PACKAGE_FORMAT"], os.environ["KIT_PRODUCT"]
package = os.environ["KIT_PACKAGE_FILE"]
contract = tomllib.loads(Path("pyproject.toml").read_text())["tool"]["cli-release-kit"]
policy = next(p for p in contract["packages"] if p["id"] == os.environ["KIT_PACKAGE_ID"])
query = ["dpkg-query", "-W", product] if kind == "deb" else ["rpm", "-q", product]
assert subprocess.run(query, capture_output=True).returncode != 0, "product already installed"
install = ["dpkg", "-i", package] if kind == "deb" else ["rpm", "-i", package]
remove = ["dpkg", "-r", product] if kind == "deb" else ["rpm", "-e", product]
installed = False
try:
    subprocess.run(install, check=True)
    installed = True
    for name in policy["files"]:
        path = Path(name)
        if name in policy.get("links", {}):
            assert path.is_symlink() and os.readlink(path) == policy["links"][name], name
        else:
            assert path.is_file() and not path.is_symlink(), name
    for name, source in policy["matches"].items():
        assert hashlib.sha256(Path(name).read_bytes()).digest() == hashlib.sha256(Path(source).read_bytes()).digest(), name
    binary = Path("/usr/bin") / product
    version = subprocess.check_output([str(binary), "--version"], text=True)
    assert os.environ["KIT_VERSION"] in version, version
    subprocess.run(["python3", *sys.argv[1:]], check=True,
                   env={**os.environ, "KIT_BINARY": str(binary), "KIT_ARCHIVE_DIR": "/usr/bin"})
finally:
    if installed:
        subprocess.run(remove, check=True)
assert not Path("/usr/bin", product).exists()
print(json.dumps({"product": product, "format": kind, "install": True,
                  "installed_content_matches": True, "behavior": True, "uninstall": True}))
