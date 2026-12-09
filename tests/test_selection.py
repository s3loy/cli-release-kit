from pathlib import Path
import tempfile
import unittest

from release_kit.selection import require_files


class PackageSelection(unittest.TestCase):
    def test_hook_scratch_and_symlink_directories_cannot_be_exposed(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            package = root / "linux/deb/toy.deb"
            package.parent.mkdir(parents=True)
            package.write_bytes(b"package")
            require_files(root, {package})
            extra = package.with_name("debug.log")
            extra.write_text("private install output")
            with self.assertRaisesRegex(ValueError, "extra"):
                require_files(root, {package})
            extra.unlink()
            (root / "shortcut").symlink_to(package.parent, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "symlink"):
                require_files(root, {package})


if __name__ == "__main__":
    unittest.main()
