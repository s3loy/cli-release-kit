import copy
import hashlib
from pathlib import Path
import tempfile
import unittest

from release_kit.artifacts import stage_dist_artifacts, verify_dist_directory


class NativeArtifactSelection(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / "dist"
        self.source.mkdir()
        self.destination = self.root / "selected"
        self.manifest = {"artifacts": {}}
        for name in ["sparrow-alpha.tar.gz", "sparrow-alpha.cdx.json"]:
            payload = name.encode()
            (self.source / name).write_bytes(payload)
            self.manifest["artifacts"][name] = {
                "name": name, "kind": "extra-artifact", "checksums": {
                    "sha256": hashlib.sha256(payload).hexdigest()}}
        self.manifest["artifacts"]["sha256.sum"] = {"name": "sha256.sum", "kind": "unified-checksum"}
        self.aggregate = "".join(f'{a["checksums"]["sha256"]} *{name}\n'
                                 for name, a in self.manifest["artifacts"].items() if "checksums" in a)
        self.aggregate += "\n"  # Match the native writer, including its extra newline.
        (self.source / "sha256.sum").write_text(self.aggregate)

    def test_selection_excludes_scratch_and_native_build_metadata(self):
        (self.source / "sparrow-alpha.input.cdx.json").write_text("scratch")
        (self.source / "local-dist-manifest.json").write_text("private build metadata")
        (self.source / "unpacked").mkdir()
        names = stage_dist_artifacts(self.manifest, self.source, self.destination)
        self.assertEqual(set(names), set(self.manifest["artifacts"]))
        verify_dist_directory(self.manifest, self.destination)

    def test_direct_public_directory_check_rejects_leak(self):
        (self.source / "scratch.input.cdx.json").write_text("scratch")
        with self.assertRaisesRegex(ValueError, "extra="):
            verify_dist_directory(self.manifest, self.source)

    def test_tampered_missing_or_unhashed_payload_never_exposes_selection(self):
        payload = self.source / "sparrow-alpha.cdx.json"
        original = payload.read_bytes()
        payload.write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            stage_dist_artifacts(self.manifest, self.source, self.destination)
        self.assertFalse(self.destination.exists())
        payload.unlink()
        with self.assertRaises(ValueError):
            stage_dist_artifacts(self.manifest, self.source, self.destination)
        self.assertFalse(self.destination.exists())
        payload.write_bytes(original)
        manifest = copy.deepcopy(self.manifest)
        del manifest["artifacts"][payload.name]["checksums"]
        with self.assertRaises(ValueError):
            stage_dist_artifacts(manifest, self.source, self.destination)
        self.assertFalse(self.destination.exists())

    def test_aggregate_omissions_duplicates_and_extra_entries_fail(self):
        lines = self.aggregate.splitlines(keepends=True)
        for bad in [lines[0], self.aggregate + lines[0], self.aggregate + "0" * 64 + " *scratch\n"]:
            (self.source / "sha256.sum").write_text(bad)
            with self.assertRaises(ValueError):
                stage_dist_artifacts(self.manifest, self.source, self.destination)
            self.assertFalse(self.destination.exists())

    def test_symlink_path_traversal_and_reusing_output_fail(self):
        path = self.source / "sparrow-alpha.cdx.json"
        path.unlink()
        path.symlink_to(self.source / "sparrow-alpha.tar.gz")
        with self.assertRaises(ValueError):
            stage_dist_artifacts(self.manifest, self.source, self.destination)

    def test_unreferenced_or_unknown_checksum_roles_and_bad_sidecars_fail(self):
        for name, kind in [("orphan.sha256", "checksum"), ("other.sum", "unified-checksum")]:
            manifest = copy.deepcopy(self.manifest)
            manifest["artifacts"][name] = {"name": name, "kind": kind}
            path = self.source / name
            path.write_text("not a checksum")
            with self.assertRaises(ValueError):
                verify_dist_directory(manifest, self.source)
            path.unlink()
        name = "sparrow-alpha.tar.gz"
        sidecar = name + ".sha256"
        self.manifest["artifacts"][sidecar] = {"name": sidecar, "kind": "checksum"}
        self.manifest["artifacts"][name]["checksum"] = sidecar
        path = self.source / sidecar
        path.write_text("wrong digest")
        with self.assertRaisesRegex(ValueError, "incorrect native checksum sidecar"):
            verify_dist_directory(self.manifest, self.source)
        digest = self.manifest["artifacts"][name]["checksums"]["sha256"]
        path.write_text(f"{digest} *{name}\n\n")
        verify_dist_directory(self.manifest, self.source)
        manifest = copy.deepcopy(self.manifest)
        manifest["artifacts"]["../escape"] = {"name": "../escape", "kind": "extra-artifact"}
        with self.assertRaises(ValueError):
            stage_dist_artifacts(manifest, self.source, self.destination)
        self.destination.mkdir()
        with self.assertRaisesRegex(ValueError, "already exists"):
            stage_dist_artifacts(self.manifest, self.source, self.destination)


if __name__ == "__main__":
    unittest.main()
