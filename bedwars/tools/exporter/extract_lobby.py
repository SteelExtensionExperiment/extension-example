"""Export Shorten's waiting room from its original Anvil chunks into converter JSON."""
import gzip
import io
import json
from pathlib import Path
import sys
import zipfile
import zlib

import nbtlib
from nbtlib import tag

from extract import ROOT, verify_source

# Metadata variants from vanilla's BlockStateData flattening for legacy stained glass.
GLASS = {0: "white_stained_glass", 1: "orange_stained_glass", 3: "light_blue_stained_glass"}
MODES = ((3, "Solo", "1v1"), (1, "Doubles", "2v2"), (-1, "Triples", "3v3"), (-3, "Squads", "4v4"))


def read_chunk(archive, cx, cz):
    region = archive.read(ROOT + f"region/r.{cx // 32}.{cz // 32}.mca")
    entry = ((cx % 32) + 32 * (cz % 32)) * 4
    sector = int.from_bytes(region[entry:entry + 3], "big") * 4096
    if not sector or region[sector + 4] != 2:
        raise ValueError(f"missing or unsupported lobby chunk {(cx, cz)}")
    length = int.from_bytes(region[sector:sector + 4], "big")
    payload = zlib.decompress(region[sector + 5:sector + 4 + length])
    level = nbtlib.File.parse(io.BytesIO(payload))["Level"]
    if (level["xPos"], level["zPos"]) != (cx, cz):
        raise ValueError(f"unexpected coordinates for lobby chunk {(cx, cz)}")
    return level


def sign_data(mode, size):
    front = tag.Compound({
        "messages": tag.List[tag.String](["Bed Wars", mode, size, "Right-click"]),
        "color": tag.String("black"),
    })
    buf = io.BytesIO()
    tag.Compound({"front_text": front, "is_waxed": tag.Byte(1)}).write(buf)
    return list(buf.getvalue())


def extract_lobby(source):
    verify_source(source)
    cells = {}
    with zipfile.ZipFile(source) as archive:
        level = nbtlib.File.parse(io.BytesIO(gzip.decompress(archive.read(ROOT + "level.dat"))))
        spawn = [int(level["Data"]["Spawn" + axis]) for axis in "XYZ"]
        if spawn != [0, 150, 50]:
            raise ValueError(f"unexpected original lobby spawn {spawn}")
        for cx in (-1, 0):
            for cz in (2, 3):
                for section in read_chunk(archive, cx, cz)["Sections"]:
                    section_y = int(section["Y"]) * 16
                    if section_y > 154 or section_y + 15 < 139:
                        continue
                    ids, meta = bytes(section["Blocks"]), bytes(section["Data"])
                    for i, block in enumerate(ids):
                        x, y, z = 16 * cx + i % 16, section_y + i // 256, 16 * cz + i // 16 % 16
                        if not (-10 <= x <= 10 and 139 <= y <= 154 and 46 <= z <= 54):
                            continue
                        if block == 95:
                            cells[x, y, z] = GLASS[(meta[i // 2] >> (4 * (i % 2))) & 15]
                        elif (x, y, z) == (0, 149, 50) and block == 137:
                            cells[x, y, z] = GLASS[0]  # Floor under the obsolete book dispenser.
                        elif (x, y, z) == (0, 151, 54) and block == 123:
                            cells[x, y, z] = GLASS[3]  # Former start lamp in the glass wall.
    palette = [{"name": "minecraft:air", "properties": {}}]
    for name in GLASS.values():
        palette.append({"name": "minecraft:" + name, "properties": {}})
    palette.append({"name": "minecraft:oak_wall_sign", "properties": {"facing": "north"}})
    entities = []
    for x, mode, size in MODES:
        pos = x, 151, 53
        if pos in cells or cells.get((x, 151, 54)) != GLASS[3]:
            raise ValueError(f"missing sign clearance or support at {pos}")
        cells[pos] = "oak_wall_sign"
        entities.append({"pos": pos, "type": "minecraft:sign", "nbt": sign_data(mode, size)})
    if cells.get((0, 149, 50)) != GLASS[0] or any((0, y, 50) in cells for y in (150, 151)):
        raise ValueError("the lobby spawn needs a solid floor and two clear blocks")
    ids = {state["name"].removeprefix("minecraft:"): i for i, state in enumerate(palette)}
    return {"spawn": spawn, "palette": palette, "block_entities": entities,
            "blocks": [[*pos, ids[state]] for pos, state in sorted(cells.items())]}


if __name__ == "__main__":
    json.dump(extract_lobby(Path(sys.argv[1])), sys.stdout, separators=(",", ":"))
