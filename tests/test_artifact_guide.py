"""Exercise the copyable download checks before a maintainer extracts an archive."""

import hashlib
import io
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile


GUIDE = Path(__file__).resolve().parents[1] / "docs/artifact-usage.md"


class ArtifactGuideTests(unittest.TestCase):
    def check_download(self, language, command, filename):
        guide = GUIDE.read_text().split("## Verify a downloaded workflow artifact")[1]
        script = re.search(rf"^```{language}\n(.*?)^```", guide, re.M | re.S).group(1)
        for case in ("ok", "tampered", "wrong-name", "missing-checksum", "multiple"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                archive = root / filename
                folder = filename.removesuffix(".tar.gz").removesuffix(".zip")
                member = f"{folder}/BUILD-INFO.txt"
                data = b"version=0.1.0\n"
                if filename.endswith(".zip"):
                    with zipfile.ZipFile(archive, "x") as bundle:
                        bundle.writestr(member, data)
                else:
                    with tarfile.open(archive, "x:gz") as bundle:
                        item = tarfile.TarInfo(member)
                        item.size = len(data)
                        bundle.addfile(item, io.BytesIO(data))
                digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                recorded = "another-package" if case == "wrong-name" else filename
                if case != "missing-checksum":
                    (root / f"{filename}.sha256").write_text(f"{digest}  {recorded}\n")
                if case == "tampered":
                    with archive.open("ab") as stream:
                        stream.write(b"tampered")
                if case == "multiple":
                    shutil.copyfile(archive, root / f"relship-second-{filename}")

                result = subprocess.run([*command, script], cwd=root, capture_output=True, timeout=30)
                extracted = root / "verified"
                if case == "ok":
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual((extracted / member).read_bytes(), data)
                    self.assertIn(b"version=0.1.0", result.stdout)
                else:
                    self.assertNotEqual(result.returncode, 0, case)
                    self.assertFalse(extracted.exists(), case)

    @unittest.skipUnless(shutil.which("sh"), "POSIX shell unavailable")
    def test_unix_download(self):
        self.check_download("sh", ["sh", "-c"], "relship-0.1.0-aarch64-apple-darwin.tar.gz")

    @unittest.skipUnless(shutil.which("pwsh"), "PowerShell unavailable")
    def test_windows_download(self):
        self.check_download("powershell", ["pwsh", "-NoProfile", "-NonInteractive", "-Command"],
                            "relship-0.1.0-x86_64-pc-windows-msvc.zip")
