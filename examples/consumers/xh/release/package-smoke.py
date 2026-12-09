"""Run the product-owned installer hook in a matching disposable OS container."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import uuid

images = {
    "deb": os.environ["REHEARSAL_DEB_IMAGE"],
    "rpm": os.environ["REHEARSAL_RPM_IMAGE"],
}
kind = os.environ["KIT_PACKAGE_FORMAT"]
package = Path(os.environ["KIT_PACKAGE_FILE"])
assert package.is_relative_to("/work"), package
mounts = json.loads(subprocess.check_output(
    ["docker", "inspect", socket.gethostname(), "--format", "{{json .Mounts}}"], text=True))
workspace = next(m for m in mounts if m["Type"] == "bind" and m["Destination"] == "/work")
container_name = "kit-install-" + uuid.uuid4().hex
command = ["docker", "run", "--name", container_name, "--rm", "--network", "none", "--platform", "linux/arm64",
           "--mount", f"type=bind,source={workspace['Source']},target=/work,readonly",
           "--workdir", str(Path.cwd())]
for field in ["KIT_PACKAGE_FILE", "KIT_PACKAGE_FORMAT", "KIT_PACKAGE_ID", "KIT_PRODUCT", "KIT_VERSION", "KIT_TARGET"]:
    command += ["--env", field + "=" + os.environ[field]]
command += ["--entrypoint", "python3", images[kind], *sys.argv[1:]]
print(json.dumps({"phase": "install-start", "container": container_name, "format": kind}), flush=True)
try:
    subprocess.run(command, check=True, timeout=float(os.environ.get("REHEARSAL_INSTALL_TIMEOUT", "180")))
finally:
    cleanup = subprocess.run(["docker", "rm", "-f", container_name],
                             capture_output=True, text=True, timeout=30)
    print(json.dumps({"phase": "install-cleanup", "container": container_name,
                      "cleanup_exit": cleanup.returncode}), flush=True)
