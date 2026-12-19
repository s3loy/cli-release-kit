"""Repository requirements, CI reports and release artifacts."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from scripts import check_repository as repository
from scripts import quality_fuzz
from scripts import release_artifacts as artifacts


class RepositoryTests(unittest.TestCase):
    def test_tracking_includes_every_engine_input_and_the_release_checks(self):
        sources = {path for path in repository.CHECKOUT_REQUIRED if path.startswith("src/")}
        sources.add("src/new/embedded.css")
        tracked = repository.CHECKOUT_REQUIRED | sources
        self.assertEqual(repository.tracking_errors(tracked, sources), [])
        for path in ("src/new/embedded.css", "src/distribution/report.js", "release.toml",
                     "scripts/quality_fuzz.py",
                     "scripts/run_fixture_tests.py", "tests/test_fixture_environment.py",
                     "scripts/smoke_release.py", "scripts/release_artifacts.py"):
            with self.subTest(path=path):
                self.assertIn(path, repository.tracking_errors(tracked - {path}, sources)[0])
        self.assertIn("src/deleted.rs",
                      repository.tracking_errors(tracked | {"src/deleted.rs"}, sources)[0])
        self.assertTrue(repository.package_errors(repository.PACKAGE_REQUIRED, sources))

    def test_binary_targets_are_exact_and_bound_to_the_right_files(self):
        root = repository.ROOT
        targets = [
            {"name": name, "kind": ["bin"], "src_path": str(root / path)}
            for name, path in (("relship", "src/main.rs"), ("relship-lab", "src/bin/relship-lab.rs"))
        ]
        example = {"name": "linux_release", "kind": ["example"]}

        def errors(entries):
            return repository.binary_errors({"packages": [
                {"manifest_path": str(root / "Cargo.toml"), "targets": [example, *entries]}
            ]})

        self.assertEqual(errors(targets), [])
        self.assertTrue(errors(targets[:1]))
        self.assertTrue(errors([*targets, {**targets[0], "name": "another-command"}]))
        self.assertTrue(errors([targets[0], {**targets[1], "src_path": targets[0]["src_path"]}]))

    def test_source_package_contains_both_commands_and_no_retired_installer(self):
        entries = repository.PACKAGE_REQUIRED | {"tests/test_linux_release.py"}
        self.assertEqual(repository.package_errors(entries), [])
        for name in ("src/main.rs", "src/bin/relship-lab.rs", "src/local_cli.rs",
                     "src/manual_report.rs", "docs/quickstart.zh-CN.md", "docs/distribution.md"):
            with self.subTest(name=name):
                self.assertTrue(repository.package_errors(entries - {name}))
        for name in ("release_kit/cli.py", "pyproject.toml", "src/bin/cli-release-kit-engine.rs",
                     "build/lib/test.py", "scripts/__pycache__/test.pyc", "dist/obsolete.whl"):
            with self.subTest(name=name):
                self.assertTrue(repository.package_errors(entries | {name}))


class QualityReportTests(unittest.TestCase):
    def test_fuzz_timeout_keeps_partial_output_in_the_report(self):
        command = ["cargo", "fuzz", "build"]
        for partial, expected in (
            (None, ""),
            (b"compiling\n", "compiling\n"),
            (b"partial \xe2\x82", "partial \ufffd"),
            ("already decoded", "already decoded"),
        ):
            error = subprocess.TimeoutExpired(command, 1, output=partial)
            with self.subTest(partial=partial), patch.object(subprocess, "run", side_effect=error):
                step = quality_fuzz.run(command, timeout=1)
                self.assertEqual(step["status"], 124)
                self.assertEqual(step["output_tail"], expected)


class ReleaseArtifactTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.installed = self.root / "bin"
        self.installed.mkdir()
        self.info = {"version": "0.1.0", "target": "aarch64-apple-darwin",
                     "runner_os": "macOS", "engine_source_id": "a" * 64}
        for name in ("relship", "relship-lab"):
            path = self.installed / name
            path.write_text(name)
            path.chmod(0o755)

    def test_build_info_rejects_a_mismatched_commit_or_dirty_checkout(self):
        compiler = "rustc 1.96.0\nhost: aarch64-apple-darwin"
        for commit, status, error in (("b" * 40, "", "commit"), ("a" * 40, " M src/lib.rs", "changed")):
            with self.subTest(error=error), patch.dict(os.environ, GITHUB_SHA="a" * 40), \
                    patch.object(artifacts, "run_text", side_effect=[compiler, commit, status]), \
                    self.assertRaisesRegex(ValueError, error):
                artifacts.build_info()

    def test_both_formats_contain_only_checked_files_and_a_portable_sidecar(self):
        for platform, target, suffix, ext in (
            ("macOS", "aarch64-apple-darwin", "", ".tar.gz"),
            ("Windows", "x86_64-pc-windows-msvc", ".exe", ".zip"),
        ):
            with self.subTest(platform=platform):
                output = self.root / platform
                programs = {"relship": "relship" + suffix, "relship-lab": "relship-lab" + suffix}
                if suffix:
                    for name, filename in programs.items():
                        (self.installed / name).rename(self.installed / filename)
                info = {**self.info, "runner_os": platform, "target": target}

                def check(extracted, binaries, metadata):
                    self.assertNotEqual(extracted, self.installed)
                    self.assertEqual(binaries, programs)
                    self.assertEqual({p.name for p in extracted.iterdir()}, {
                        *programs.values(), "README.md", "LICENSE", "SECURITY.md", "CHANGELOG.md",
                        "ARTIFACT-USAGE.md", "BUILD-INFO.txt",
                    })
                    record = (extracted / "BUILD-INFO.txt").read_text().splitlines()
                    self.assertIn(f"target={target}", record)
                    for name, filename in binaries.items():
                        self.assertEqual((extracted / filename).read_text(), name)
                        key = name.replace("-", "_") + "_sha256"
                        digest = hashlib.sha256(name.encode()).hexdigest()
                        self.assertEqual(metadata[key], digest)
                        self.assertIn(f"{key}={digest}", record)

                with patch.object(artifacts, "smoke_test", side_effect=check) as smoke:
                    name = artifacts.package(self.installed, output, info)
                    smoke.assert_called_once()
                self.assertEqual(name, f"relship-0.1.0-{target}")
                archive = output / (name + ext)
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                self.assertEqual((output / f"{archive.name}.sha256").read_bytes(),
                                 f"{digest}  {archive.name}\n".encode())

    def test_extra_installed_command_or_wrong_extracted_identity_leaves_no_candidate(self):
        output = self.root / "result"
        extra = self.installed / "retired"
        extra.write_text("unexpected")
        with self.assertRaisesRegex(ValueError, "exactly"):
            artifacts.package(self.installed, output, self.info)
        self.assertFalse(output.exists())
        extra.unlink()
        bad_identity = json.dumps({**self.info, "engine_source_id": "b" * 64})
        responses = ["relship 0.1.0", "Usage: relship ...", "relship-lab 0.1.0",
                     "Usage: relship-lab ...", bad_identity]
        with patch.object(artifacts.subprocess, "check_output", side_effect=responses) as command, \
                patch("builtins.print"), self.assertRaisesRegex(ValueError, "engine_source_id"):
            artifacts.package(self.installed, output, self.info)
        self.assertEqual(command.call_count, 5)
        for call in command.call_args_list:
            self.assertEqual(call.args[0][0].parent, call.kwargs["cwd"])
            self.assertNotEqual(call.kwargs["cwd"], self.installed)
        self.assertFalse(output.exists())

    def test_checks_the_archive_before_executing_a_command(self):
        for ext in (".tar.gz", ".zip"):
            for case in ("extra", "changed"):
                with self.subTest(ext=ext, case=case):
                    archive = self.root / (case + ext)
                    files = {"relship": self.installed / "relship"}
                    expected = {"relship": artifacts.sha256(files["relship"])}
                    files["other" if case == "extra" else "relship"] = self.installed / "relship-lab"
                    artifacts.create_archive(archive, "candidate", files)
                    output = self.root / f"extracted-{ext}-{case}"
                    with self.assertRaises(ValueError):
                        artifacts.extract_checked(archive, "candidate", expected, output)
                    if case == "extra":
                        self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()
