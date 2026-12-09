"""Tiny deterministic resource producer, deliberately outside the framework."""
from pathlib import Path

root = Path("target/release-assets")
(root / "man").mkdir(parents=True)
(root / "completions").mkdir()
(root / "man/sparrow.1").write_text(
    '.TH SPARROW 1\n.SH NAME\nsparrow \\- release integration fixture\n'
    '.SH SYNOPSIS\nsparrow --version | --json\n')
(root / "completions/sparrow.bash").write_text(
    "complete -W '--version --json' sparrow\n")
