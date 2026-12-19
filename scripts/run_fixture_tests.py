"""Run a test hook without directing its temporary Git repositories at ours."""

import os
import subprocess
import sys


def main():
    # Hooks can inherit absolute repository and index paths. Changing the
    # current directory alone does not redirect Git to a test fixture.
    local = subprocess.check_output(
        ["git", "rev-parse", "--local-env-vars"], text=True
    ).splitlines()
    env = os.environ.copy()
    for name in local:
        env.pop(name, None)
    os.execvpe(sys.argv[1], sys.argv[1:], env)


if __name__ == "__main__":
    main()
