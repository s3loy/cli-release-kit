"""Exercise the actual main CLI plus both shipped resource generators."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

binary = Path(os.environ["KIT_BINARY"])
archive = Path(os.environ["KIT_ARCHIVE_DIR"])
command = [str(binary), "--config", sys.argv[1], "--offline", "--no-exec",
           "--with-commit", "feat: cli-release-kit workspace smoke"]
result = subprocess.run(command, check=True, text=True, capture_output=True)
assert "cli-release-kit workspace smoke" in result.stdout, result.stdout
with tempfile.TemporaryDirectory(prefix="git-cliff-content-") as temp:
    destination = Path(temp)
    for helper, subdir in [("git-cliff-completions", "completions"), ("git-cliff-mangen", "man")]:
        output = destination / subdir
        output.mkdir()
        subprocess.run([str(archive / helper)], check=True,
                       env={**os.environ, "OUT_DIR": str(output)}, capture_output=True)
    expected = {"git-cliff.bash", "git-cliff.fish", "_git-cliff", "_git-cliff.ps1", "git-cliff.elv"}
    assert {p.name for p in (destination / "completions").iterdir()} == expected
    assert all(p.stat().st_size for p in (destination / "completions").iterdir())
    assert "git-cliff" in (destination / "man/git-cliff.1").read_text()
print(json.dumps({"workspace_changelog": True, "all_shipped_generators": True,
                  "completion_count": len(expected), "version": os.environ["KIT_VERSION"]}))
