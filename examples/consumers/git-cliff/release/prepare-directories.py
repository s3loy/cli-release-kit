from pathlib import Path
for name in ["man", "completions"]:
    (Path("target/kit-resources") / name).mkdir(parents=True, exist_ok=True)
