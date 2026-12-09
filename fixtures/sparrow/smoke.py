"""Product behavior assertions used identically in local and CI rehearsal."""
import json
import os
import subprocess

binary = os.environ["KIT_BINARY"]
output = subprocess.check_output([binary, "--json"], text=True)
assert json.loads(output) == {"message": "chirp", "ok": True}
assert subprocess.run([binary, "unknown"], check=False).returncode == 2
print("PASS: packaged sparrow JSON and invalid argument behavior")
