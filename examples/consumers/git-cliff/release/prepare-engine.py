"""Generate upstream man and shell resources for the selected native worker."""
import json
import os
from pathlib import Path
import subprocess

root = Path(os.environ["KIT_PROJECT_DIR"])
target = os.environ["KIT_TARGET"]
resources = root / "target/kit-engine-resources"
build = root / "target/kit-engine-build"
build.mkdir(parents=True, exist_ok=True)

for binary, directory in [
    ("git-cliff-completions", "completions"),
    ("git-cliff-mangen", "man"),
]:
    destination = resources / directory
    destination.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["cargo", "run", "--locked", "--release", "--manifest-path",
         "git-cliff/Cargo.toml", "--target", target, "--target-dir", str(build),
         "--bin", binary],
        cwd=root,
        env={**os.environ, "OUT_DIR": str(destination)},
        check=True,
    )

expected = {
    "man/git-cliff.1",
    "completions/git-cliff.bash",
    "completions/git-cliff.fish",
    "completions/_git-cliff",
    "completions/_git-cliff.ps1",
    "completions/git-cliff.elv",
}
actual = {path.relative_to(resources).as_posix()
          for path in resources.rglob("*") if path.is_file()}
assert actual == expected, (actual, expected)
assert all((resources / name).stat().st_size for name in expected)
print(json.dumps({"target": target, "generated": sorted(actual)}))
