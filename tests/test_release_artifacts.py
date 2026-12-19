"""Ensure native archives contain compatible stable and experimental commands."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from scripts import release_artifacts, smoke_release


class ReleaseIdentityTests(unittest.TestCase):
    def check_package(self, platform, target, fault):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            installed = root / "bin"
            installed.mkdir()
            output = root / "candidate"
            suffix = ".exe" if platform == "Windows" else ""
            for name in ("relship", "relship-lab"):
                (installed / (name + suffix)).write_text(name)

            info = {"runner_os": platform, "target": target,
                    "version": "0.1.0", "engine_source_id": "a" * 64}
            doctor = {"engine_target": target, "engine_source_id": info["engine_source_id"]}
            if fault == "source":
                doctor["engine_source_id"] = "b" * 64
            if fault == "target":
                doctor["engine_target"] = "other-architecture"
            plan = {"engine_source_id": "c" * 64 if fault == "plan" else info["engine_source_id"]}
            commands = []
            real_run = subprocess.run

            def run(argv, **options):
                # Run Git and archive handling for real. Model the extracted
                # commands so that every platform can exercise the ZIP path.
                argv = list(argv)
                if argv[0] == "git":
                    return real_run(argv, **options)
                if argv[0] == sys.executable:
                    self.assertEqual(argv[-1], release_artifacts.ROOT / "scripts/smoke_release.py")
                    self.assertEqual(options["env"]["KIT_ENGINE_SOURCE_ID"], info["engine_source_id"])
                    with patch.dict(os.environ, options["env"], clear=True):
                        smoke_release.main()
                    return subprocess.CompletedProcess(argv, 0)

                binary = Path(argv[0])
                self.assertEqual(binary.suffix, suffix)
                self.assertEqual(binary.read_text(), binary.stem)
                self.assertNotEqual(binary.parent, installed)
                commands.append((binary.stem, argv[1]))
                if argv[1:] == ["--version"]:
                    text = f"{binary.stem} 0.1.0"
                elif argv[1:] == ["--help"]:
                    text = f"Usage: {binary.stem} [OPTIONS]"
                elif argv[1:] == ["build-info", "--json"]:
                    text = json.dumps(info)
                elif argv[1:] == ["doctor", "--json"]:
                    text = json.dumps(doctor)
                elif argv[1:3] == ["plan", "--output"]:
                    Path(argv[3]).write_text(json.dumps(plan))
                    text = ""
                else:
                    self.fail(f"Unexpected command before completion of the identity check: {argv}")
                return subprocess.CompletedProcess(argv, 0, stdout=text)

            with patch.object(subprocess, "run", side_effect=run), patch("builtins.print"):
                if fault:
                    with self.assertRaisesRegex(ValueError, "engine_source_id|target"):
                        release_artifacts.package(installed, output, info)
                    self.assertFalse(output.exists())
                else:
                    name = release_artifacts.package(installed, output, info)
                    self.assertTrue((output / f"{name}.zip").is_file())
            self.assertIn(("relship-lab", "build-info"), commands)
            self.assertIn(("relship", "doctor"), commands)
            if fault in ("plan", None):
                self.assertIn(("relship", "plan"), commands)

    def test_mixed_engines_never_expose_a_candidate(self):
        for platform, target in (("macOS", "aarch64-apple-darwin"), ("Windows", "x86_64-pc-windows-msvc")):
            for fault in ("source", "target", "plan"):
                with self.subTest(platform=platform, fault=fault):
                    self.check_package(platform, target, fault)

    def test_windows_package_checks_the_saved_plan_before_exposing_the_zip(self):
        self.check_package("Windows", "x86_64-pc-windows-msvc", None)
