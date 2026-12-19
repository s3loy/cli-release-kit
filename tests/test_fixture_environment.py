"""Keep fixture Git operations inside their own checkout during commit hooks."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


RUNNER = Path(__file__).resolve().parents[1] / "scripts/run_fixture_tests.py"


class FixtureEnvironment(unittest.TestCase):
    def test_git_add_uses_only_the_child_repository_and_index(self):
        with tempfile.TemporaryDirectory() as temp:
            parent = Path(temp) / "outer"
            child = Path(temp) / "child"
            clean = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
            for root in (parent, child):
                subprocess.run(["git", "init", "-q", root], check=True, env=clean)
                (root / "input").write_text(root.name)

            index = parent / ".git/index"
            subprocess.run(["git", "add", "input"], cwd=parent, env=clean, check=True)
            original = index.read_bytes()
            hook = dict(clean, GIT_DIR=str(parent / ".git"), GIT_WORK_TREE=str(parent),
                        GIT_INDEX_FILE=str(index), GIT_COMMON_DIR=str(parent / ".git"))
            subprocess.run([sys.executable, "-B", RUNNER, "git", "-C", child, "add", "input"],
                           cwd=parent, env=hook, check=True)

            self.assertEqual(original, index.read_bytes())
            for root in (parent, child):
                staged = subprocess.check_output(["git", "show", ":input"], cwd=root, env=clean)
                self.assertEqual(staged, root.name.encode())

    def test_hook_propagates_test_failures(self):
        result = subprocess.run(
            [sys.executable, "-B", RUNNER, sys.executable, "-c", "raise SystemExit(17)"],
            cwd=RUNNER.parents[1],
        )
        self.assertEqual(result.returncode, 17)
