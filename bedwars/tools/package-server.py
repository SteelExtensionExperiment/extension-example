#!/usr/bin/env python3
"""Build a native Bedwars server bundle for the local platform."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

EXTENSIONS = ("world-cloner", "arena-manager", "game-orchestrator", "stats-visualizer", "bedwars")


def build_server(checkout, debug):
    command = ["cargo", "build", "--locked", "--package", "steel", "--message-format=json-render-diagnostics"]
    if not debug:
        command.append("--release")
    result = subprocess.run(command, cwd=checkout, stdout=subprocess.PIPE, text=True, check=True)
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if (message.get("reason") == "compiler-artifact" and message["target"]["name"] == "steel"
                and message.get("executable")):
            return Path(message["executable"])
    raise RuntimeError("cargo did not produce the Steel executable")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="destination .zip file")
    parser.add_argument("--debug", action="store_true", help="build the server and extensions in debug mode")
    args = parser.parse_args()
    bedwars = Path(__file__).resolve().parents[1]
    examples = bedwars.parent
    steel = examples.parent
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    data = bedwars / "server-data"
    binary = build_server(steel, args.debug)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staging = Path(temp)
        extensions = staging / "extensions"
        extensions.mkdir()
        shutil.copy2(binary, staging / binary.name)
        shutil.copy2(steel / "LICENSE", staging / "LICENSE")
        shutil.copytree(data / "config", staging / "config")
        for child in data.iterdir():
            if child.name == "config":
                continue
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
