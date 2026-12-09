import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest

from release_kit.config import load
from release_kit.content import check_content, digest, package_binaries
from release_kit.native import input_hashes, package_input, write_json
from release_kit.pipeline import verify_archive
from release_kit.process import Commands
from release_kit.verification import verify

CONTRACT = '''[tool.cli-release-kit]
schema=1
[[tool.cli-release-kit.products]]
name="toy"
files=["README.md"]
matches={"README.md"="README.md"}
'''


class RehearsalBoundaries(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "pyproject.toml").write_text(CONTRACT)
        (self.root / "README.md").write_text("toy docs")
        self.contract, _ = load(self.root)
        self.policy = self.contract["products"][0]
        self.name = "toy-x86_64-unknown-linux-gnu.tar.gz"
        self.info = {"product": "toy", "version": "1.2.3", "target": "x86_64-unknown-linux-gnu", "binaries": ["toy"]}
        self.archive("1.2.3")

    def archive(self, version):
        path = self.root / "target/distrib" / self.name
        path.parent.mkdir(parents=True, exist_ok=True)
        with tarfile.open(path, "w:gz") as output:
            for name, content, mode in [("toy", f"#!/bin/sh\nprintf 'toy {version}\\n'\n", 0o755),
                                        ("README.md", "toy docs", 0o644)]:
                data = content.encode()
                member = tarfile.TarInfo(self.name[:-7] + "/" + name)
                member.size, member.mode = len(data), mode
                output.addfile(member, io.BytesIO(data))
        return path

    def evidence(self):
        output = self.root / "attempt"
        native = output / "verified/native"
        native.mkdir(parents=True)
        path = self.root / "target/distrib" / self.name
        (native / self.name).write_bytes(path.read_bytes())
        manifest = {"releases": [{"app_name": "toy", "app_version": "1.2.3", "artifacts": [self.name]}],
                    "artifacts": {self.name: {"name": self.name, "kind": "executable-zip", "checksums": {"sha256": digest(path)},
                                             "target_triples": [self.info["target"]], "assets": [{"kind": "executable", "path": "toy"}]},
                                  "sha256.sum": {"name": "sha256.sum", "kind": "unified-checksum"}}}
        (native / "sha256.sum").write_text(f"{digest(path)} *{self.name}\n\n")
        write_json(output / "native-manifest.json", manifest)
        receipt = check_content(path, self.policy, self.root, binaries=["toy"], prefix=self.name[:-7])
        receipt.update({**self.info, "prefix": self.name[:-7], "archive_sha256": digest(path), "runtime": {"passed": True}})
        report = {"schema": 1, "status": "passed", "configured_checks_passed": True,
                  "native_manifest_sha256": digest(output / "native-manifest.json"), "targets": [self.info["target"]],
                  "input_sha256": input_hashes(self.root, self.root / "pyproject.toml", self.contract),
                  "archive_checks": {self.name: receipt}, "packages": []}
        write_json(output / "report.json", report)
        return output, report

    def test_version_prefix_and_build_only_cannot_pass_acceptance(self):
        self.archive("1.2.30")
        commands = Commands(self.root, self.root / "logs", 10)
        with self.assertRaisesRegex(ValueError, "version output"):
            verify_archive(commands, self.root, self.root / "runtime", self.name, self.info, self.policy, skip_runtime=False)
        receipt = verify_archive(commands, self.root, self.root / "skip", self.name, self.info, self.policy, skip_runtime=True)
        self.assertIs(receipt["runtime"]["passed"], False)
        output, report = self.evidence()
        report["status"] = "build-only"
        write_json(output / "report.json", report)
        with self.assertRaisesRegex(ValueError, "completed rehearsal"):
            verify(self.root, "pyproject.toml", output)

    def test_saved_bytes_and_static_sources_are_rechecked(self):
        output, _ = self.evidence()
        self.assertEqual(verify(self.root, "pyproject.toml", output)["archives"], 1)
        (self.root / "README.md").write_text("changed after rehearsal")
        with self.assertRaisesRegex(ValueError, "input"):
            verify(self.root, "pyproject.toml", output)
        (self.root / "README.md").write_text("toy docs")
        (output / "verified/native" / self.name).write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            verify(self.root, "pyproject.toml", output)

    def test_manifest_targets_cannot_be_removed_to_skip_required_packages(self):
        addition = '''\n[[tool.cli-release-kit.packages]]
id="linux"
product="toy"
target="x86_64-unknown-linux-gnu"
config="nfpm.yaml"
formats=["rpm"]
files=["/usr/bin/toy"]
'''
        (self.root / "nfpm.yaml").write_text("name: toy\nversion: 1.2.3\narch: amd64\n")
        (self.root / "pyproject.toml").write_text(CONTRACT + addition)
        self.contract, _ = load(self.root)
        output, report = self.evidence()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            verify(self.root, "pyproject.toml", output)
        report["targets"] = []
        write_json(output / "report.json", report)
        with self.assertRaisesRegex(ValueError, "target selection"):
            verify(self.root, "pyproject.toml", output)

    def test_package_executable_permissions_and_format_arch_are_checked(self):
        binary = {"type": "file", "mode": 0o644, "sha256": hashlib.sha256(b"toy").hexdigest()}
        with self.assertRaisesRegex(ValueError, "permissions"):
            package_binaries({"members": {"usr/bin/toy": binary}}, self.info, {"members": {"toy": binary}})
        executable = {**binary, "mode": 0o755}
        completion = {**binary, "sha256": hashlib.sha256(b"complete -W --version toy").hexdigest()}
        self.assertEqual(package_binaries({"members": {"usr/bin/toy": executable,
                         "usr/share/bash-completion/completions/toy": completion}}, self.info,
                         {"members": {"toy": executable}}), ["toy"])
        with self.assertRaisesRegex(ValueError, "no matching"):
            package_binaries({"members": {"usr/bin/toy": completion}}, self.info, {"members": {"toy": binary}})
        path = self.root / "nfpm.yaml"
        path.write_text("name: toy\nversion: ${KIT_VERSION}\narch: amd64\nrpm:\n  arch: aarch64\n")
        with self.assertRaisesRegex(ValueError, "override"):
            package_input(path, "1.2.3", self.info["target"], {"KIT_VERSION": "1.2.3"}, "rpm")
        path.write_text(path.read_text().replace("aarch64", "x86_64"))
        self.assertEqual(package_input(path, "1.2.3", self.info["target"], {"KIT_VERSION": "1.2.3"}, "rpm")["format_arch"], "x86_64")


if __name__ == "__main__":
    unittest.main()
