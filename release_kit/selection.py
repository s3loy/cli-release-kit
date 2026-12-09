"""Exact artifact selection boundaries shared by rehearsal and saved verification."""
from pathlib import Path


def require_files(root, expected):
    root = Path(root)
    if root.is_symlink():
        raise ValueError("artifact selection root must not be a symlink")
    actual = set()
    if root.exists():
        for path in root.rglob("*"):
            if path.is_symlink():
                raise ValueError(f"symlink in artifact selection: {path}")
            if not path.is_dir():
                actual.add(path)
    if actual != set(expected):
        raise ValueError("missing or extra native package files in selection")
