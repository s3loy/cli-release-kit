import contextlib
import io
from pathlib import Path
import tempfile
import unittest

from release_kit.cli import main


class WorkspaceEntry(unittest.TestCase):
    def test_init_discovers_workspace_binaries_and_never_overwrites(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "Cargo.toml").write_text('[workspace]\nmembers=["app","library"]\nresolver="3"\n')
            (root / "Cargo.lock").write_text('version=4\n[[package]]\nname="app"\nversion="0.1.0"\n[[package]]\nname="library"\nversion="0.1.0"\n')
            for name, target in [("app", "main"), ("library", "lib")]:
                (root / name / "src").mkdir(parents=True)
                (root / name / "Cargo.toml").write_text(f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2024"\n')
                (root / name / "src" / f"{target}.rs").write_text("fn main() {}\n")
            (root / "README.md").write_text("workspace fixture")
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(main(["init", "--project", str(root)]), 0)
                original = (root / "pyproject.toml").read_bytes()
                self.assertEqual(main(["init", "--project", str(root)]), 1)
            self.assertEqual((root / "pyproject.toml").read_bytes(), original)
            self.assertIn('name = "app"', original.decode())
            self.assertNotIn('name = "library"', original.decode())


if __name__ == "__main__":
    unittest.main()
