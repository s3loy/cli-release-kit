"""Observable, credential-free rehearsal subprocesses and generated resources."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

from .config import secret_name, within

EXACT_ENV = {
    "PATH", "HOME", "USER", "USERPROFILE", "SYSTEMROOT", "COMSPEC", "PATHEXT",
    "TEMP", "TMP", "TMPDIR", "LANG", "LC_ALL", "TERM", "CI", "LIBARCHIVE",
    "CARGO_HOME", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET", "CARGO_ENCODED_RUSTFLAGS",
    "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "RUSTFLAGS", "RUSTDOCFLAGS",
    "SDKROOT", "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET", "CC", "CXX", "AR", "LD",
    "CFLAGS", "CXXFLAGS", "CPPFLAGS", "LDFLAGS", "LIBRARY_PATH", "CPATH",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "SOURCE_DATE_EPOCH", "TZ",
    "GITHUB_REPOSITORY", "GITHUB_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_REF",
}
PREFIX_ENV = ("CARGO_TARGET_", "CARGO_PROFILE_", "PKG_CONFIG_", "OPENSSL_", "CC_", "CXX_", "AR_")


def build_environment():
    return {k: v for k, v in os.environ.items()
            if (k in EXACT_ENV or k.startswith(PREFIX_ENV)) and not secret_name(k)}


class Commands:
    def __init__(self, root, logs, timeout):
        self.root, self.logs, self.timeout = Path(root), Path(logs), timeout
        self.logs.mkdir(parents=True, exist_ok=True)
        self.env = build_environment()
        self.records = []

    def run(self, command, label, extra=None):
        stdout, stderr = self.logs / f"{label}.stdout", self.logs / f"{label}.stderr"
        env = {**self.env, **(extra or {})}
        started = time.monotonic()
        print(f"kit: {label}", file=sys.stderr, flush=True)
        timed_out = False
        with stdout.open("w") as out, stderr.open("w") as err:
            child = subprocess.Popen([str(x) for x in command], cwd=self.root, env=env,
                                     stdout=out, stderr=err, start_new_session=os.name != "nt")
            try:
                child.wait(timeout=self.timeout)
            except subprocess.TimeoutExpired:
                timed_out = True
                if os.name == "nt":
                    subprocess.run(["taskkill", "/PID", str(child.pid), "/T", "/F"], check=False,
                                   stdout=err, stderr=err)
                else:
                    os.killpg(child.pid, signal.SIGKILL)
                child.wait()
        self.records.append({"label": label, "command": [str(x) for x in command],
                             "exit_code": child.returncode, "timeout": timed_out,
                             "seconds": round(time.monotonic() - started, 3)})
        (self.logs / "commands.json").write_text(json.dumps(self.records, indent=2) + "\n")
        if timed_out or child.returncode:
            raise RuntimeError(f"{label} failed (exit={child.returncode}, timeout={timed_out}); see {stderr}")
        return stdout.read_text(encoding="utf-8")

    def hooks(self, hooks, label, context):
        for index, hook in enumerate(hooks):
            self.run(hook["command"], f"{label}-{index}", {**hook["env"], **context})


def generated_paths(root, paths):
    root = Path(root)
    # Validate the complete set before deleting any prior generated resources.
    outputs = []
    for name in paths:
        path = within(root, name)
        cursor = root
        for part in Path(name).parts:
            cursor = cursor / part
            if cursor.is_symlink():
                raise ValueError(f"generated path crosses a symlink: {name}")
        tracked = subprocess.check_output(["git", "ls-files", "--", name], cwd=root, text=True)
        if tracked:
            raise ValueError(f"generated cleanup would remove tracked files: {name}")
        outputs.append(path)
    return outputs


def clear_generated(root, paths):
    outputs = generated_paths(root, paths)
    for path in outputs:
        if path.is_dir():
            shutil.rmtree(path)
        elif path.exists():
            path.unlink()
