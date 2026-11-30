#!/usr/bin/env python3
"""Build a native Bedwars server bundle for the local platform."""
import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

EXTENSIONS = ("world-cloner", "arena-manager", "game-orchestrator", "stats-visualizer", "bedwars")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="destination .zip file")
    parser.add_argument("--debug", action="store_true", help="build debug libraries for local tests")
    args = parser.parse_args()
    bedwars = Path(__file__).resolve().parents[1]
    examples = bedwars.parent
    steel = examples.parent
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    data = bedwars / "server-data"
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staging = Path(temp)
        extensions = staging / "extensions"
        extensions.mkdir()
        for child in data.iterdir():
            if child.is_dir():
                shutil.copytree(child, extensions / child.name)
            else:
                shutil.copy2(child, staging / child.name)
        for name in EXTENSIONS:
            command = [sys.executable, str(steel / "package-extension.py"),
                       str(examples / name), "--output", str(extensions / f"{name}.zip")]
            if args.debug:
                command.append("--debug")
            subprocess.run(command, cwd=steel, check=True)
        bundle = staging / "bundle.zip"
        files = sorted(path for path in staging.rglob("*") if path.is_file())
        with zipfile.ZipFile(bundle, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for path in files:
                archive.write(path, path.relative_to(staging))
        bundle.replace(output)
    print(output)


if __name__ == "__main__":
    main()
