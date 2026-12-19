"""Local rehearsal invariants. No Docker daemon, downloads or native package manager needed."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts.linux_release import inputs, run
from scripts.linux_release.__main__ import driver_hashes, finish, workspace_paths


class LinuxReleaseTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.meta = {
            "version": "0.1.0", "revision": 2, "arch": "aarch64", "platform": "linux/arm64",
            "target": "aarch64-unknown-linux-gnu", "nfpm": {"sha256": "a" * 64},
            "driver_sha256": driver_hashes(), "engine_source_id": "b" * 64,
            "base_commit": "c" * 40, "source_snapshot_sha256": "e" * 64,
            "images": inputs.images_for(inputs.ROOT, "aarch64"),
        }

    def test_output_and_cache_cannot_pollute_engine_source(self):
        cache = self.root / "cache"
        out = self.root / "out"
        self.assertEqual(workspace_paths(out, cache), (out.resolve(), cache.resolve()))
        for output, tools in ((inputs.ROOT / "src/out", cache), (out, inputs.ROOT / "src/cache"),
                              (out, out), (out, out / "tools"), (inputs.ROOT, cache)):
            with self.subTest(output=output, tools=tools), self.assertRaises(ValueError):
                workspace_paths(output, tools)
        self.assertFalse(out.exists())

    def test_source_order_matches_rust_path_components(self):
        # The directory component "name" sorts before its sibling "name.rs".
        order = ["Cargo.lock", "Cargo.toml", "build.rs", "src/name/item.rs", "src/name.rs"]
        expected = hashlib.sha256(b"cli-release-kit-engine-source/v1\0")
        for name in order:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"data")
            for field in (name.encode(), b"data"):
                expected.update(len(field).to_bytes(8, "big") + field)
        self.assertEqual(inputs.engine_source_id(self.root), expected.hexdigest())
        path.write_bytes(b"changed")
        self.assertNotEqual(inputs.engine_source_id(self.root), expected.hexdigest())

    def test_dirty_inputs_are_rejected_before_archiving(self):
        with patch.object(inputs, "run_text", side_effect=["a" * 40 + " 1", " M src/main.rs"]), \
                patch.object(inputs.subprocess, "run") as command:
            with self.assertRaisesRegex(ValueError, "differ from HEAD"):
                inputs.snapshot(self.root)
            command.assert_not_called()

    def test_working_tree_binds_local_bytes_without_claiming_a_commit(self):
        checkout = self.root / "checkout"
        (checkout / "src").mkdir(parents=True)
        paths = [name for name in inputs.SOURCE if name != "src"] + ["src/main.rs"]
        for name in paths:
            (checkout / name).write_text("test")
        (checkout / "Cargo.toml").write_text('[package]\nversion = "0.1.0"\n')
        (checkout / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.96.0"\n')
        (checkout / "src/ignored").write_text("excluded local data")
        listed = "\0".join([*paths, "src/deleted.rs", ""]).encode()
        with patch.object(inputs, "ROOT", checkout), \
                patch.object(inputs, "run_text", return_value="a" * 40 + " 123"), \
                patch.object(inputs.subprocess, "check_output", return_value=listed) as git:
            first = inputs.snapshot(self.root / "one", working_tree=True)
            self.assertIn("--exclude-standard", git.call_args.args[0])
            self.assertTrue(first["working_tree"])
            self.assertIsNone(first["commit"])
            self.assertEqual(first["base_commit"], "a" * 40)
            self.assertEqual(first["epoch"], 123)
            self.assertEqual([p.name for p in (self.root / "one/src").iterdir()], ["main.rs"])
            (checkout / "README.md").write_text("new guide")
            second = inputs.snapshot(self.root / "two", working_tree=True)
            self.assertNotEqual(first["source_snapshot_sha256"], second["source_snapshot_sha256"])
            self.assertEqual(first["engine_source_id"], second["engine_source_id"])
            (checkout / "src/main.rs").write_text("new engine")
            third = inputs.snapshot(self.root / "three", working_tree=True)
            self.assertNotEqual(second["engine_source_id"], third["engine_source_id"])

    def test_working_tree_refuses_links_and_paths_outside_source(self):
        checkout = self.root / "checkout"
        (checkout / "src").mkdir(parents=True)
        other = self.root / "other"
        other.write_text("external")
        (checkout / "src/linked").symlink_to(other)
        (checkout / "src/shared").hardlink_to(other)
        for path in ("src/linked", "src/shared", "src/../../other", "unrelated", str(other)):
            with self.subTest(path=path), patch.object(inputs, "ROOT", checkout), \
                    patch.object(inputs.subprocess, "check_output", return_value=path.encode()), \
                    self.assertRaises(ValueError):
                inputs.copy_working_tree(self.root / "snapshot")
        self.assertFalse((self.root / "snapshot").exists())

    def test_offline_cache_requires_a_matching_regular_file(self):
        path = self.root / "archive"
        args = (self.root, "https://example.invalid/archive", hashlib.sha256(b"ok").hexdigest(), True)
        with patch.object(inputs.subprocess, "run") as download:
            with self.assertRaisesRegex(ValueError, "missing offline"):
                inputs.download(*args)
            path.write_bytes(b"ok")
            self.assertEqual(inputs.download(*args), path)
            path.write_bytes(b"bad")
            with self.assertRaisesRegex(ValueError, "invalid cached"):
                inputs.download(*args)
            download.assert_not_called()

    def test_packager_rechecks_the_private_copy_before_extraction(self):
        original = self.root / "cache.tar.gz"
        original.write_bytes(b"unexpected replacement after the cache lookup")
        work = self.root / "private"
        work.mkdir()
        with patch.object(inputs.platform, "system", return_value="Linux"), \
                patch.object(inputs.platform, "machine", return_value="aarch64"), \
                patch.object(inputs, "download", return_value=original), \
                patch.object(inputs.tarfile, "open") as extract:
            with self.assertRaisesRegex(ValueError, "nFPM archive changed"):
                inputs.host_packager(self.root, work, True)
            extract.assert_not_called()
        self.assertFalse((work / "nfpm").exists())

    def test_unexpected_builder_output_cannot_overwrite_a_host_file(self):
        (self.root / "source").mkdir()
        (self.root / "source/LICENSE").write_text("replacement")
        outside = self.root / "unrelated"
        outside.write_text("unchanged")
        outside.chmod(0o600)
        self.meta.update(toolchain="1.96.0", epoch=1)

        def builder(command, log, **kwargs):
            if log.name == "build.log":
                for name in run.PROGRAMS:
                    (self.root / "payload" / name).write_text("test")
                (self.root / "payload/LICENSE").symlink_to(outside)

        with patch.object(run, "checked", side_effect=builder), \
                self.assertRaisesRegex(ValueError, "unexpected package input"):
            run.build(self.root, self.root, self.meta, 2, True)
        self.assertEqual(outside.read_text(), "unchanged")
        self.assertEqual(outside.stat().st_mode & 0o777, 0o600)

    def test_builder_and_runtime_bind_only_explicit_files(self):
        for arch, cpu in inputs.ARCHES.items():
            images = inputs.images_for(inputs.ROOT, arch)
            for reference in images.values():
                self.assertRegex(reference, r"@sha256:[0-9a-f]{64}$")
            for stage, out in (("build217", self.root / "out"), ("runtime217", None)):
                command = run.docker_command(f"linux/{cpu}", images[stage],
                                             {"inputs": self.root}, self.root / "check.sh", out=out)
                self.assertIn("--network=none", command)
                self.assertIn("--pull=never", command)
                self.assertNotIn("--privileged", command)
                self.assertNotIn("docker.sock", " ".join(command))
                self.assertIn(f"linux/{cpu}", command)
                mounts = [option for option in command if option.startswith("type=bind,")]
                writable = [mount for mount in mounts if not mount.endswith(",readonly")]
                if out:
                    self.assertEqual(writable, [f"type=bind,src={out},dst=/out"])
                    self.assertIn("--cap-drop=ALL", command)
                else:
                    self.assertEqual(writable, [])

    def test_revisions_change_only_package_identity(self):
        self.meta.update(commit="c" * 40, epoch=1, toolchain="1.96.0", cargo_lock_sha256="f" * 64)
        binaries = {"relship": "a" * 64, "relship-lab": "b" * 64}
        old, new = [run.build_info(self.meta, binaries, i) for i in (1, 2)]
        self.assertEqual(old.replace("package_revision=1", "package_revision=2"), new)
        names = run.artifact_names(self.meta, 2)
        self.assertEqual(names["deb"], "relship_0.1.0-2_arm64.deb")
        self.assertEqual(names["rpm"], "relship-0.1.0-2.aarch64.rpm")
        self.assertIn("version=0.1.0\n", new)
        self.assertIn("publication_ready=false\n", new)
        self.assertIn(f"source_commit={self.meta['commit']}\n", new)
        local = run.build_info({**self.meta, "commit": None}, binaries, 2)
        self.assertIn("source_commit=uncommitted\n", local)
        self.assertIn(f"base_commit={self.meta['base_commit']}\n", local)
        self.assertIn(f"source_snapshot_sha256={self.meta['source_snapshot_sha256']}\n", local)

    def make_packages(self):
        packages = {}
        for label, revision in (("previous", 1), ("candidate", 2)):
            directory = self.root / label
            directory.mkdir()
            for name in run.artifact_names(self.meta, revision).values():
                (directory / name).write_bytes(label.encode())
            payload = {"BUILD-INFO.txt": hashlib.sha256(label.encode()).hexdigest()}
            artifacts = run.regular_files(directory)
            packages[label] = {"payload": payload, "artifacts": artifacts, "revision": revision}
            report = {
                **self.meta, "revision": revision, "glibc_baseline": "2.17", "publication_ready": False,
                "payload": {k: {"sha256": v} for k, v in payload.items()},
                "artifacts": {k: {"sha256": v} for k, v in artifacts.items()},
            }
            (directory / "package-report.json").write_text(json.dumps(report))
        return packages

    def test_only_required_files_enter_disposable_checks(self):
        packages = self.make_packages()
        for kind, ext in (("archive", "tar.gz"), ("deb", "deb"), ("rpm", "rpm")):
            directory = run.stage_check(self.root, kind, self.meta, packages)
            actual = run.regular_files(directory)
            del actual["SHA256SUMS"]
            expected = {f"candidate.{ext}", "candidate.sha256"}
            if kind != "archive":
                expected.update({f"previous.{ext}", "previous.sha256"})
            self.assertEqual(set(actual), expected)
            self.assertEqual((directory / "SHA256SUMS").read_text(), run.sums(actual))

    def test_runtime_binds_both_expected_engine_identities(self):
        packages = self.make_packages()

        def capture(command, log, *, marker):
            self.assertEqual(command[-1], "f" * 64)
            self.assertEqual(command[-5], self.meta["engine_source_id"])
            log.write_text(marker + "\n")

        with patch.object(run, "checked", side_effect=capture):
            checks = run.validate(self.root, self.root, self.meta, packages, previous_source_id="f" * 64)
        self.assertEqual(len(checks), 6)

    def test_incomplete_checks_or_late_tamper_cannot_select_packages(self):
        packages = self.make_packages()
        checks = [{"format": kind, "glibc": libc} for kind, libc in run.RUNTIMES]
        with self.assertRaisesRegex(ValueError, "incomplete"):
            finish(self.root, self.root, self.meta, packages, checks[:-1])
        (self.root / "candidate" / run.artifact_names(self.meta, 2)["rpm"]).write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "inventory"):
            finish(self.root, self.root, self.meta, packages, checks)
        self.assertFalse((self.root / "accepted").exists())

    def test_inventory_failure_cannot_expose_an_accepted_directory(self):
        output = self.root / "output"
        output.mkdir()
        packages = self.make_packages()
        checks = [{"format": kind, "glibc": libc} for kind, libc in run.RUNTIMES]
        with patch("scripts.linux_release.__main__.render_inventory", side_effect=RuntimeError("report failed")), \
                self.assertRaisesRegex(RuntimeError, "report failed"):
            finish(self.root, output, self.meta, packages, checks)
        self.assertFalse((output / "accepted").exists())

    def test_extra_artifact_or_wrong_target_fails_closed(self):
        candidate = self.make_packages()["candidate"]
        directory = self.root / "candidate"
        with self.assertRaisesRegex(ValueError, "target"):
            run.verify_report(directory, {**self.meta, "target": "unexpected"}, 2, candidate["payload"])
        (directory / "extra").write_bytes(b"unknown")
        with self.assertRaisesRegex(ValueError, "inventory"):
            run.verify_report(directory, self.meta, 2, candidate["payload"])


if __name__ == "__main__":
    unittest.main()
