import io
from pathlib import Path
import tarfile
import tempfile
import unittest

from release_kit.content import check_content, extract_checked, inspect_content


class ProductContent(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.archive = self.root / "product.tar.gz"
        (self.root / "completion").write_bytes(b"fresh completion\n")
        self.policy = {"files": ["completions/_app"], "matches": {"completions/_app": "completion"}, "links": {}}

    def write(self, members):
        with tarfile.open(self.archive, "w:gz") as archive:
            for name, payload, mode in members:
                entry = tarfile.TarInfo(name)
                entry.size, entry.mode = len(payload), mode
                archive.addfile(entry, io.BytesIO(payload))

    def test_independent_completion_contract_and_source_bytes(self):
        members = [("product/app", b"binary", 0o755),
                   ("product/completions/_app", b"fresh completion\n", 0o644)]
        self.write(members)
        result = check_content(self.archive, self.policy, self.root, binaries=["app"], prefix="product")
        self.assertEqual(set(result["members"]), {"app", "completions/_app"})
        extracted = extract_checked(self.archive, self.root / "runtime", prefix="product")
        self.assertEqual((extracted / "completions/_app").read_bytes(), b"fresh completion\n")
        self.write(members[:1])
        with self.assertRaisesRegex(ValueError, "missing=.*completions"):
            check_content(self.archive, self.policy, self.root, binaries=["app"], prefix="product")
        self.write([members[0], (members[1][0], b"stale target completion", 0o644)])
        with self.assertRaisesRegex(ValueError, "bytes differ"):
            check_content(self.archive, self.policy, self.root, binaries=["app"], prefix="product")

    def test_extra_duplicate_traversal_and_wrong_modes_rejected(self):
        for members in [[("../escape", b"x", 0o644)], [("/absolute", b"x", 0o644)],
                        [("same", b"x", 0o644), ("same", b"y", 0o644)],
                        [("setuid", b"x", 0o4755)]]:
            self.write(members)
            with self.assertRaises(ValueError):
                inspect_content(self.archive)
        self.write([("app", b"binary", 0o644), ("extra", b"x", 0o644)])
        with self.assertRaises(ValueError):
            check_content(self.archive, {"files": [], "matches": {}, "links": {}}, self.root, binaries=["app"])
        self.write([("app", b"binary", 0o644)])
        with self.assertRaisesRegex(ValueError, "not a regular executable"):
            check_content(self.archive, {"files": [], "matches": {}, "links": {}}, self.root, binaries=["app"])

    def test_declared_internal_symlink_and_escaping_symlink(self):
        for target in ["app", "../../escape"]:
            with tarfile.open(self.archive, "w:gz") as archive:
                binary = tarfile.TarInfo("usr/bin/app")
                binary.size, binary.mode = 1, 0o755
                archive.addfile(binary, io.BytesIO(b"x"))
                link = tarfile.TarInfo("usr/bin/alias")
                link.type, link.linkname = tarfile.SYMTYPE, target
                archive.addfile(link)
            policy = {"files": ["/usr/bin/app", "/usr/bin/alias"], "matches": {},
                      "links": {"/usr/bin/alias": target}}
            if target == "app":
                check_content(self.archive, policy, self.root, kind="rpm")
            else:
                with self.assertRaises(ValueError):
                    check_content(self.archive, policy, self.root, kind="rpm")


if __name__ == "__main__":
    unittest.main()
