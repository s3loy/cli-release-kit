"""Keep fixture Git operations inside their own checkout during commit hooks."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from scripts import smoke_release

RUNNER = Path(__file__).resolve().parents[1] / "scripts/run_fixture_tests.py"


class FixtureEnvironment(unittest.TestCase):
    def test_release_smoke_commits_only_in_the_disposable_consumer(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            outer = root / "outer"
            outer.mkdir()
            clean = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}

            def git(*args, cwd=outer):
                return subprocess.check_output(["git", *args], cwd=cwd, env=clean)

            git("init", "-q")
            (outer / "input").write_text("committed")
            git("add", "input")
            git("-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
                "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "outer")
            (outer / "input").write_text("staged")
            git("add", "input")
            (outer / "input").write_text("unfinished")
            (outer / "untracked").write_text("private")
            index = outer / ".git/index"
            head = git("rev-parse", "HEAD")
            status = git("status", "--porcelain")
            original = index.read_bytes()
            hook = dict(clean, GIT_DIR=str(outer / ".git"), GIT_INDEX_FILE=str(index))
            for mode in ("absolute-index", "explicit-worktree"):
                if mode == "explicit-worktree":
                    hook.update(GIT_WORK_TREE=str(outer), GIT_COMMON_DIR=str(outer / ".git"))
                with self.subTest(mode=mode), patch.dict(os.environ, hook, clear=True):
                    child = root / mode
                    child.mkdir()
                    (child / "release.toml").write_text("schema = 1\n")
                    # Stop at the first binary lookup after the real Git operations.
                    with self.assertRaises(FileNotFoundError) as error:
                        smoke_release.check(child, root / "missing", "aarch64-apple-darwin")
                    self.assertEqual(Path(error.exception.filename).stem, "relship")
                    self.assertEqual(git("rev-parse", "HEAD"), head)
                    self.assertEqual(index.read_bytes(), original)
                    self.assertEqual(git("status", "--porcelain"), status)
                    self.assertEqual(git("ls-files", cwd=child).splitlines(), [b"release.toml"])
                    self.assertEqual(git("log", "-1", "--format=%s", cwd=child).strip(), b"fixture")

    def test_release_smoke_rejects_a_separate_git_directory_before_staging(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            child = root / "child"
            git = root / "elsewhere"
            clean = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
            subprocess.run(["git", "init", "-q", "--separate-git-dir", git, child], env=clean, check=True)
            (child / "release.toml").write_text("schema = 1\n")
            with self.assertRaisesRegex(ValueError, "disposable consumer"):
                smoke_release.check(child, root / "missing", "aarch64-apple-darwin")
            self.assertFalse((git / "index").exists())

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
