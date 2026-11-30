"""Extract the arena structures and placements from the pinned Java map into JSON."""
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import zipfile

import nbtlib

SOURCE_SHA256 = "2ceac97b5dacfc447612b97eead109d4cef4f898102c2fa2a6ae8322e17a2ab7"
ROOT = "[1.1.0]BedWars-Shorten/"

def verify_source(source):
    if hashlib.sha256(source.read_bytes()).hexdigest() != SOURCE_SHA256:
        raise ValueError("the input must be Ex-BedWars 1.1.0 (CurseForge file 7025210)")


def extract(source):
    verify_source(source)
    palette = [{"name": "minecraft:air", "properties": {}}]
    blocks = {}
    with zipfile.ZipFile(source) as archive:
        reset = archive.read(ROOT + "data/functions/BedWars/Reset.mcfunction").decode()
        placements = re.findall(r'blockdata (-?\d+) (\d+) (-?\d+) \{ignoreEntities:0b,mode:"LOAD",name:"([\w-]+)"\}', reset)
        if len(placements) != 7:
            raise ValueError("expected two home islands, four resource islands and a center")
        for x0, y0, z0, name in placements:
            data = archive.read(ROOT + "structures/" + name.lower() + ".nbt")
            structure = nbtlib.File.parse(io.BytesIO(gzip.decompress(data)))
            for block in structure["blocks"]:
                state = structure["palette"][block["state"]]
                key = str(state["Name"])
                if key == "minecraft:air":
                    continue
                props = dict(state.get("Properties", {}))
                if key == "minecraft:bed":
                    # Bed colors were stored in the block entity before the flattening.
                    color = {11: "blue", 14: "red"}[int(block["nbt"]["color"])]
                    key = "minecraft:" + color + "_bed"
                elif key == "minecraft:sandstone":
                    # BlockStateData flattening for the three source palette entries.
                    variant = {"smooth_sandstone": "cut_sandstone", "chiseled_sandstone": "chiseled_sandstone", "sandstone": "sandstone"}[props.pop("type")]
                    key = "minecraft:" + variant
                entry = {"name": key, "properties": props}
                if entry not in palette:
                    palette.append(entry)
                x, y, z = block["pos"]
                # Saved structure blocks load at (0, 1, 0) relative to their position.
                pos = (int(x0)+int(x), int(y0)+int(y)+1, int(z0)+int(z))
                if pos in blocks:
                    raise ValueError(f"intersecting source islands at {pos}")
                blocks[pos] = palette.index(entry)
    return {"palette": palette, "blocks": [[*pos, state] for pos,state in sorted(blocks.items())]}

if __name__ == "__main__":
    json.dump(extract(Path(sys.argv[1])), sys.stdout, separators=(",", ":"))
