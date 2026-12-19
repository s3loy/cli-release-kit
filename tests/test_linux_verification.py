"""Isolate Python checks from Rust package decoding, Docker and Cargo."""

import hashlib
import io
import json
from pathlib import Path
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

from scripts.linux_release import inputs, run
from scripts.linux_release.__main__ import driver_hashes, write_json
from scripts.linux_release.verify import lab_inventory, page_items, page_parts, verify, verify_runs


class LinuxVerificationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        manifest = inputs.ROOT / "src/compatibility/pins/channel-rust-1.96.0.toml"
        packages = tomllib.loads(manifest.read_text())["pkg"]
        cls.rust_pins = {
            f"{k}-1.96.0-aarch64-unknown-linux-gnu.tar.xz": packages[k]["target"]["aarch64-unknown-linux-gnu"]["xz_hash"]
            for k in ("rustc", "rust-std", "cargo")
        }

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.directory = self.root / "accepted/packages"
        self.directory.mkdir(parents=True)
        (self.root / "logs").mkdir()
        self.meta = {
            "arch": "aarch64", "target": "aarch64-unknown-linux-gnu", "platform": "linux/arm64",
            "docker_server": "linux/aarch64", "cross_architecture": False,
            "working_tree": False, "commit": "a" * 40, "base_commit": "a" * 40,
            "epoch": 1, "version": "0.1.0", "revision": 2, "toolchain": "1.96.0",
            "cargo_lock_sha256": "b" * 64, "engine_source_id": "c" * 64,
            "source_snapshot_sha256": "d" * 64, "driver_sha256": driver_hashes(),
            "images": inputs.images_for(inputs.ROOT, "aarch64"),
            "host": "Linux/aarch64",
            "nfpm": {"version": "2.49.0", "sha256": "e" * 64,
                     "archive": "nfpm_2.49.0_Linux_arm64.tar.gz",
                     "archive_sha256": inputs.NFPM["Linux", "arm64"]},
        }
        self.meta["rust_archives"] = self.rust_pins.copy()
        frozen = {"source_snapshot_sha256": self.meta["source_snapshot_sha256"]}
        snapshot = patch("scripts.linux_release.verify.snapshot", return_value=frozen)
        snapshot.start()
        self.addCleanup(snapshot.stop)
        # The actual decoder runs on both architectures in the Linux workflow.
        decoder = patch("scripts.linux_release.verify.lab_inventory")
        self.decoded = decoder.start()
        self.addCleanup(decoder.stop)
        self.names = run.artifact_names(self.meta, 2)
        self.bundle()

    def bundle(self, *, replace_program=False):
        files = {name: (inputs.ROOT / name).read_bytes() for name in inputs.GUIDES}
        files["ARTIFACT-USAGE.md"] = (run.HERE / "ARTIFACT-USAGE.md").read_bytes()
        files.update({name: name.encode() for name in run.PROGRAMS})
        payload = {name: hashlib.sha256(data).hexdigest() for name, data in files.items()}
        files["BUILD-INFO.txt"] = run.build_info(self.meta, payload, 2).encode()
        payload["BUILD-INFO.txt"] = hashlib.sha256(files["BUILD-INFO.txt"]).hexdigest()
        if replace_program:
            files["relship"] = b"altered"
        archive = self.directory / self.names["archive"]
        with tarfile.open(archive, "w:gz") as bundle:
            for name, data in files.items():
                item = tarfile.TarInfo(archive.name.removesuffix(".tar.gz") + "/" + name)
                item.size = len(data)
                item.mode = 0o755 if name in run.PROGRAMS else 0o644
                bundle.addfile(item, io.BytesIO(data))
        for kind in ("deb", "rpm"):
            (self.directory / self.names[kind]).write_bytes(kind.encode())
        artifacts = {name: inputs.sha256(self.directory / name) for name in self.names.values()}
        self.checks = []
        for kind, glibc in run.RUNTIMES:
            log = self.root / f"logs/check-{kind}-{glibc}.log"
            info = {"schema": 1, "package": "relship", "engine_source_id": self.meta["engine_source_id"],
                    "version": "0.1.0", "target": self.meta["target"]}
            identity = "engine: relship/0.1.0\n" + json.dumps(info) + "\n"
            if kind == "archive":
                body = identity
            else:
                arch = "arm64 install ok installed" if kind == "deb" else "aarch64"
                body = ""
                for label, revision in (("install", 2), ("install", 1), ("upgrade", 2)):
                    body += f"{label} {kind} 0.1.0-{revision}\nInstalled relship 0.1.0-{revision} {arch}\n" + identity
                    if revision == 2:
                        body += f"Removed {kind} and verified the unrelated file\n"
            previous_digest = "-" if kind == "archive" else "1" * 64
            runtime = (f"RELSHIP_LINUX_RUNTIME={kind} arch=aarch64 glibc={glibc} revision=2 "
                       f"candidate_sha256={artifacts[self.names[kind]]} previous_sha256={previous_digest}\n")
            log.write_text(body + runtime + f"RELSHIP_LINUX_ACCEPTED={kind}\n")
            self.checks.append({
                "format": kind, "glibc": glibc, "log_sha256": inputs.sha256(log),
                "image": self.meta["images"]["runtime" + glibc.replace(".", "")],
                "install_upgrade_remove": kind != "archive",
            })
        for name, digest in artifacts.items():
            (self.directory / (name + ".sha256")).write_text(run.sums({name: digest}))
        (self.directory / "SHA256SUMS").write_text(run.sums(artifacts))
        write_json(self.directory / "package-report.json", {
            **self.meta, "schema": 1, "publication_ready": False, "glibc_baseline": "2.17",
            "artifacts": {k: {"sha256": v, "size": (self.directory / k).stat().st_size} for k, v in artifacts.items()},
            "payload": {k: {"sha256": v, "size": len(files[k]), "mode": 0o755 if k in run.PROGRAMS else 0o644}
                        for k, v in payload.items()},
            "binaries": {k: {"sha256": payload[k], "arch": "aarch64"} for k in run.PROGRAMS},
        })
        previous = payload.copy()
        previous["BUILD-INFO.txt"] = hashlib.sha256(run.build_info(self.meta, payload, 1).encode()).hexdigest()
        write_json(self.root / "inputs.json", self.meta)
        page = self.root / "accepted/distribution.html"
        before, after = page_parts()
        inventory = {
            "schema": 1, "publication_ready": False, "github": None, "repology": None,
            "artifacts": page_items(self.meta, json.loads((self.directory / "package-report.json").read_text())),
        }
        page.write_text(before + json.dumps(inventory) + after)
        self.decoded.return_value = inventory
        write_json(self.root / "accepted/result.json", {
            "distribution_html_sha256": inputs.sha256(page),
            "schema": 1, "status": "passed", "publication_ready": False, "inputs": self.meta,
            "checks": self.checks, "packages": {
                "candidate": {"revision": 2, "artifacts": artifacts, "payload": payload},
                "previous": {"revision": 1, "payload": previous,
                             "artifacts": {n: "1" * 64 for n in run.artifact_names(self.meta, 1).values()}},
            },
        })

    def test_decoded_package_contents_must_agree_with_the_inventory(self):
        for kind in ("rpm", "deb", "tar.gz"):
            self.bundle()
            packages = self.decoded.return_value["artifacts"]
            next(item for item in packages if item["format"] == kind)["files"] = {}
            with self.subTest(kind=kind), self.assertRaisesRegex(ValueError, "package contents"):
                verify(self.root)
        self.decoded.assert_called_with(self.root)

    def test_package_decoder_runs_from_checkout_and_never_from_download(self):
        with patch("scripts.linux_release.verify.subprocess.check_output", return_value=b"{}") as command:
            self.assertEqual(lab_inventory(self.root), {})
        args = command.call_args.args[0]
        self.assertEqual(command.call_args.kwargs["cwd"], inputs.ROOT)
        self.assertEqual(args[:2], ["cargo", "run"])
        self.assertIn("--locked", args)
        self.assertIn("--offline", args)
        self.assertEqual(args[args.index("--bin"):], [
            "--bin", "relship-lab", "--", "distribution", "report", "--linux-run", self.root, "--format", "json",
        ])

    def test_rejects_changed_markup_and_rehashed_wrong_inventory(self):
        page = self.root / "accepted/distribution.html"
        receipt = self.root / "accepted/result.json"
        original = page.read_text()
        for modified, error in (
            ("<script>unexpected</script>" + original, "template"),
            (original.replace('"product": "relship"', '"product": "other"'), "page identity"),
            (original.replace('usr/bin/relship', 'usr/bin/unexpected'), "page identity"),
            (original.replace('CentOS 7', 'untested system'), "page identity"),
            (original.replace('"revision": 2', '"revision": 3'), "page identity"),
            (original.replace('"github": null', '"github": {}'), "online or publication"),
            (original.replace('"github": null', '"github": {}, "github": null'), "duplicate key"),
            (original.replace('"github": null', '"github": "</script>"'), "unexpected markup"),
        ):
            page.write_text(modified)
            with self.assertRaisesRegex(ValueError, "changed distribution page"):
                verify(self.root)
            result = json.loads(receipt.read_text())
            result["distribution_html_sha256"] = inputs.sha256(page)
            write_json(receipt, result)
            with self.assertRaisesRegex(ValueError, error):
                verify(self.root)

    def test_native_and_commit_constraints(self):
        with patch("scripts.linux_release.verify.run_text", return_value=""):
            self.assertEqual(verify(self.root, native=True, commit="a" * 40), self.meta)
        with patch("scripts.linux_release.verify.run_text", return_value=" M scripts/linux_release/run.py"), \
                self.assertRaisesRegex(ValueError, "packaging code differs"):
            verify(self.root, commit="a" * 40)
        with self.assertRaisesRegex(ValueError, "wrong source commit"):
            verify(self.root, commit="b" * 40)
        self.meta.update(docker_server="linux/x86_64", cross_architecture=True)
        self.bundle()
        self.assertTrue(verify(self.root)["cross_architecture"])
        with self.assertRaisesRegex(ValueError, "native architecture"):
            verify(self.root, native=True)

    def test_collection_rejects_duplicate_architectures_and_mixed_revisions(self):
        with self.assertRaisesRegex(ValueError, "one aarch64"):
            verify_runs([self.root, self.root])
        other = {**self.meta, "arch": "x86_64"}
        with patch("scripts.linux_release.verify.verify", side_effect=[self.meta, other]):
            self.assertEqual(len(verify_runs(["a", "b"])), 2)
        for key in ("revision", "version", "source_snapshot_sha256", "engine_source_id", "working_tree", "commit"):
            with self.subTest(key=key), patch("scripts.linux_release.verify.verify",
                                              side_effect=[self.meta, {**other, key: "different"}]), \
                    self.assertRaisesRegex(ValueError, key):
                verify_runs(["a", "b"])

    def test_success_marker_alone_cannot_prove_an_upgrade(self):
        log = self.root / "logs/check-rpm-2.17.log"
        original = log.read_text()
        data = self.root / "accepted/result.json"
        for change in ("RELSHIP_LINUX_ACCEPTED=rpm\n", original.replace("upgrade rpm", "install rpm"),
                       original.replace("c" * 64, "9" * 64), original.replace("Removed rpm", "Missing rpm")):
            log.write_text(change)
            result = json.loads(data.read_text())
            next(c for c in result["checks"] if c["format"] == "rpm")["log_sha256"] = inputs.sha256(log)
            write_json(data, result)
            with self.assertRaises(ValueError):
                verify(self.root)

    def test_rehashed_runtime_log_must_identify_the_tested_bytes_and_userspace(self):
        receipt = self.root / "accepted/result.json"
        result = json.loads(receipt.read_text())
        for kind, glibc in run.RUNTIMES:
            log = self.root / f"logs/check-{kind}-{glibc}.log"
            original = log.read_text()
            runtime, = [line for line in original.splitlines(keepends=True)
                        if line.startswith("RELSHIP_LINUX_RUNTIME=")]
            record, = [c for c in result["checks"] if (c["format"], c["glibc"]) == (kind, glibc)]
            changes = [original.replace(runtime, ""), original.replace(runtime, runtime * 2),
                       original.replace("arch=aarch64", "arch=x86_64"),
                       original.replace("revision=2", "revision=1"),
                       original.replace(f"RELSHIP_LINUX_RUNTIME={kind}", "RELSHIP_LINUX_RUNTIME=other"),
                       original.replace("candidate_sha256=", "candidate_sha256=0"),
                       original.replace("previous_sha256=", "previous_sha256=0")]
            if glibc == "2.39":
                changes.append((self.root / f"logs/check-{kind}-2.31.log").read_text())
            for index, change in enumerate(changes):
                self.assertNotEqual(change, original)
                log.write_text(change)
                record["log_sha256"] = inputs.sha256(log)
                write_json(receipt, result)
                with self.subTest(kind=kind, glibc=glibc, case=index), self.assertRaisesRegex(
                        ValueError, "runtime identity"):
                    verify(self.root)
            log.write_text(original)
            record["log_sha256"] = inputs.sha256(log)
        write_json(receipt, result)
        verify(self.root)

    def test_previous_payload_and_tool_pins_are_checked(self):
        data = self.root / "accepted/result.json"
        result = json.loads(data.read_text())
        result["packages"]["previous"]["payload"]["relship"] = "3" * 64
        write_json(data, result)
        with self.assertRaisesRegex(ValueError, "wrong previous"):
            verify(self.root)
        self.meta["nfpm"]["archive_sha256"] = "7" * 64
        self.bundle()
        with self.assertRaisesRegex(ValueError, "nFPM archive"):
            verify(self.root)
        self.meta["nfpm"]["archive_sha256"] = inputs.NFPM["Linux", "arm64"]
        self.meta["rust_archives"] = {}
        self.bundle()
        with self.assertRaisesRegex(ValueError, "Rust distribution"):
            verify(self.root)

    def test_rehashed_archive_cannot_substitute_another_executable(self):
        self.bundle(replace_program=True)
        with self.assertRaisesRegex(ValueError, "changed member"):
            verify(self.root)

    def test_inspection_metadata_must_match_the_downloaded_archive(self):
        path = self.directory / "package-report.json"
        original = path.read_text()
        for key, value in (("mode", 0o644), ("size", 300)):
            report = json.loads(original)
            report["payload"]["relship"][key] = value
            write_json(path, report)
            with self.subTest(field=key), self.assertRaisesRegex(ValueError, "invalid member"):
                verify(self.root)

    def test_missing_or_changed_evidence_is_rejected(self):
        for path in (self.root / "logs/check-deb-2.31.log", self.directory / "SHA256SUMS",
                     self.directory / self.names["rpm"], self.directory / (self.names["deb"] + ".sha256")):
            with self.subTest(path=path):
                original = path.read_bytes()
                path.write_bytes(original + b"other")
                with self.assertRaises(ValueError):
                    verify(self.root)
                path.write_bytes(original)
        data = json.loads((self.root / "accepted/result.json").read_text())
        data["checks"].pop()
        write_json(self.root / "accepted/result.json", data)
        with self.assertRaisesRegex(ValueError, "runtime matrix"):
            verify(self.root)


if __name__ == "__main__":
    unittest.main()
