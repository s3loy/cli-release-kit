import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from release_kit.config import load
from release_kit.process import build_environment, clear_generated

CONTRACT = '''[tool.cli-release-kit]
schema=1
generated=["target/assets"]
[[tool.cli-release-kit.products]]
name="another-cli"
files=["README.md"]
matches={"README.md"="README.md"}
'''


class ConsumerContract(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "pyproject.toml").write_text(CONTRACT)
        subprocess.run(["git", "init", "--quiet", str(self.root)], check=True)

    def test_native_metadata_is_not_duplicated_and_unknown_fields_fail(self):
        config, _ = load(self.root)
        self.assertNotIn("targets", config)
        self.assertEqual(config["products"][0]["name"], "another-cli")
        (self.root / "pyproject.toml").write_text(CONTRACT.replace("schema=1", 'schema=1\ntargets=["invented"]'))
        with self.assertRaises(ValueError):
            load(self.root)

    def test_generation_only_clears_owned_untracked_target_directories(self):
        path = self.root / "target/assets"
        path.mkdir(parents=True)
        (path / "stale").write_text("old target")
        clear_generated(self.root, ["target/assets"])
        self.assertFalse(path.exists())
        path.mkdir()
        (path / "tracked").write_text("keep")
        subprocess.run(["git", "add", "target/assets/tracked"], cwd=self.root, check=True)
        with self.assertRaisesRegex(ValueError, "tracked"):
            clear_generated(self.root, ["target/assets"])
        self.assertTrue((path / "tracked").exists())
        (self.root / "target/alias").symlink_to(path, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "symlink"):
            clear_generated(self.root, ["target/alias"])

    def test_unsafe_generation_and_credential_hooks_fail(self):
        for value in ["src", "target", "../outside", "target/../src", "/absolute"]:
            (self.root / "pyproject.toml").write_text(CONTRACT.replace('"target/assets"', repr(value).replace("'", '"')))
            with self.assertRaises(ValueError):
                load(self.root)
        text = CONTRACT + '\n[[tool.cli-release-kit.prepare]]\ncommand=["python3","prepare.py"]\nenv={GH_TOKEN="never"}\n'
        (self.root / "pyproject.toml").write_text(text)
        with self.assertRaises(ValueError):
            load(self.root)

    def test_build_env_keeps_toolchain_but_not_publication_credentials(self):
        with patch.dict(os.environ, {"GH_TOKEN": "secret", "GITHUB_TOKEN": "secret", "RELEASE_APP_PRIVATE_KEY": "secret",
                                     "CARGO_REGISTRIES_CRATES_IO_TOKEN": "secret", "OPENSSL_DIR": "/system/ssl",
                                     "RUSTUP_TOOLCHAIN": "1.97.0"}):
            env = build_environment()
        self.assertEqual(env["OPENSSL_DIR"], "/system/ssl")
        self.assertEqual(env["RUSTUP_TOOLCHAIN"], "1.97.0")
        self.assertFalse(any("secret" == v for v in env.values()))


if __name__ == "__main__":
    unittest.main()
