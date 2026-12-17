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

EXTENSIONS = (
    "minigame", "world-cloner", "arena-manager", "game-orchestrator", "stats-visualizer", "bedwars",
)
UPDATE_FILES = {
    "INSTALL.md", "CREDITS.md", "config/worlds.toml", "extensions/arena-manager/arenas.toml",
    "extensions/bedwars/config.toml", "extensions/game-orchestrator/signs.toml",
}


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
    parser.add_argument("--update-output", type=Path, help="also build an update for the original server bundle")
    parser.add_argument("--debug", action="store_true", help="build the server and extensions in debug mode")
    args = parser.parse_args()
    bedwars = Path(__file__).resolve().parents[1]
    examples = bedwars.parent
    steel = examples.parent
    output = args.output.resolve()
    update = args.update_output.resolve() if args.update_output else None
    if update == output:
        parser.error("the full bundle and update need separate output paths")
    output.parent.mkdir(parents=True, exist_ok=True)
    data = bedwars / "server-data"
    binary = build_server(steel, args.debug)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        staging = Path(temp)
        extensions = staging / "extensions"
        extensions.mkdir()
        shutil.copy2(binary, staging / binary.name)
        shutil.copy2(steel / "LICENSE", staging / "LICENSE")
        for child in data.iterdir():
            if child.is_dir():
                destination = staging if child.name in ("config", "saves") else extensions
                shutil.copytree(child, destination / child.name)
            else:
                shutil.copy2(child, staging / child.name)
        for name in EXTENSIONS:
            command = [sys.executable, str(steel / "package-extension.py"),
                       str(examples / name), "--output", str(extensions / f"{name}.zip")]
            if args.debug:
                command.append("--debug")
            subprocess.run(command, cwd=steel, check=True)
        files = sorted(path for path in staging.rglob("*") if path.is_file())
        write_zip(output, staging, files)
        if update:
            names = UPDATE_FILES | {binary.name} | {f"extensions/{name}.zip" for name in EXTENSIONS}
            paths = [staging / name for name in sorted(names)]
            paths.extend(sorted(p for p in (staging / "saves/minecraft/worlds/lobby").rglob("*") if p.is_file()))
            write_zip(update, staging, paths)
            print(update)
    print(output)


def write_zip(output, root, paths):
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        bundle = Path(temp) / "bundle.zip"
        with zipfile.ZipFile(bundle, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for path in paths:
                archive.write(path, path.relative_to(root))
        bundle.replace(output)


if __name__ == "__main__":
    main()
