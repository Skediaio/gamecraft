#!/usr/bin/env python3
"""Writes the two players of Kindle Isle from the engine's mannequin:
assets/characters/liese.glb and assets/characters/senne.glb, with their licence records.

    python3 examples/kindle-isle/tools/make_players.py

The mannequin (`examples/characters/mannequin.glb`, CC0, made by `tools/characters/mannequin.py`
on the canonical humanoid skeleton) is one material and sixteen region nodes, a mesh each. Here
every region's primitive is pointed at one of four new materials: skin (the head, the neck and
the hands), boots (the feet), trousers (the pelvis, the thighs and the shins) and a shirt (the
torso and the arms) in the colour of the player's side, with a faint glow of that colour so a
player reads their own from across the arena at dusk. Nothing else changes: the binary chunk
(the meshes, the skin and the eleven clips, the stance poses and the locomotion, by which the
players stand, walk and run) is copied byte for byte. Standard library only, and the same
bytes come out every time.
"""

import json
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.join(HERE, "..")
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
MANNEQUIN = os.path.join(ROOT, "examples", "characters", "mannequin.glb")
OUT = os.path.join(GAME, "assets", "characters")
SOURCE = "https://github.com/Skediaio/gamecraft/tree/main/examples/kindle-isle/tools/make_players.py"

# What each region of the mannequin is dressed in.
CLOTHES = {
    "body_head": "skin", "body_neck": "skin", "body_hand_l": "skin", "body_hand_r": "skin",
    "body_foot_l": "boots", "body_foot_r": "boots",
    "body_pelvis": "trousers", "body_thigh_l": "trousers", "body_thigh_r": "trousers",
    "body_shin_l": "trousers", "body_shin_r": "trousers",
    "body_torso": "shirt", "body_upperarm_l": "shirt", "body_upperarm_r": "shirt",
    "body_forearm_l": "shirt", "body_forearm_r": "shirt",
}

# The players: Liese in the west in sea blue, Senne in the east in ember red. Colours are
# linear RGB (what a glTF `baseColorFactor` takes); a shirt glows with a 150th of its own: a
# glTF emissive colour of 1 is 1000 cd/m2 in the renderer (`GLTF_EMISSIVE_CD_M2`), and a
# twelfth (50 cd/m2) read as white at dusk, a 150th as the player's own colour.
PLAYERS = [
    ("liese", "Liese", [0.030, 0.333, 0.672], [0.012, 0.078, 0.190]),
    ("senne", "Senne", [0.745, 0.089, 0.030], [0.157, 0.024, 0.013]),
]
SKIN = [0.768, 0.439, 0.258]
BOOTS = [0.027, 0.022, 0.017]
GLOW = 1.0 / 150.0

GLB_MAGIC = 0x46546C67
CHUNK_JSON = 0x4E4F534A
CHUNK_BIN = 0x004E4942


def read_glb(path):
    """A GLB as (its JSON document, its binary chunk)."""
    data = open(path, "rb").read()
    magic, version, length = struct.unpack_from("<III", data, 0)
    assert magic == GLB_MAGIC and version == 2 and length == len(data), path
    at, doc, binary = 12, None, b""
    while at < length:
        size, kind = struct.unpack_from("<II", data, at)
        at += 8
        chunk = data[at:at + size]
        at += size
        if kind == CHUNK_JSON:
            doc = json.loads(chunk.decode("utf-8"))
        elif kind == CHUNK_BIN:
            binary = chunk
    assert doc is not None and binary, path
    return doc, binary


def write_glb(path, doc, binary):
    """A GLB of a JSON document and a binary chunk, each padded to four bytes."""
    text = json.dumps(doc, separators=(",", ":"), sort_keys=False).encode("utf-8")
    text += b" " * (-len(text) % 4)
    pad = b"\0" * (-len(binary) % 4)
    total = 12 + 8 + len(text) + 8 + len(binary) + len(pad)
    with open(path, "wb") as f:
        f.write(struct.pack("<III", GLB_MAGIC, 2, total))
        f.write(struct.pack("<II", len(text), CHUNK_JSON))
        f.write(text)
        f.write(struct.pack("<II", len(binary) + len(pad), CHUNK_BIN))
        f.write(binary)
        f.write(pad)


def srgb(linear):
    """A linear colour as the eight-bit sRGB values a person knows it by (for the record)."""
    out = []
    for v in linear:
        s = 12.0 * v if v <= 0.0031308 else 1.055 * v ** (1.0 / 2.4) - 0.055
        out.append(round(255.0 * s))
    return "#%02x%02x%02x" % tuple(out)


def material(name, color, emissive=0.0):
    out = {
        "name": name,
        "pbrMetallicRoughness": {
            "baseColorFactor": [color[0], color[1], color[2], 1],
            "metallicFactor": 0,
            "roughnessFactor": 0.75,
        },
    }
    if emissive > 0.0:
        out["emissiveFactor"] = [emissive * c for c in color]
    return out


def player(manquin_doc, binary, file, name, shirt, trousers):
    doc = json.loads(json.dumps(manquin_doc))
    doc["materials"] = [
        material("skin", SKIN),
        material("boots", BOOTS),
        material("trousers", trousers),
        material("shirt", shirt, GLOW),
    ]
    order = ["skin", "boots", "trousers", "shirt"]
    regions = []
    for node in doc["nodes"]:
        region = node.get("name")
        if region in CLOTHES and "mesh" in node:
            for primitive in doc["meshes"][node["mesh"]]["primitives"]:
                primitive["material"] = order.index(CLOTHES[region])
            regions.append(region)
    assert sorted(regions) == sorted(CLOTHES), regions
    doc["asset"] = dict(doc["asset"], copyright="CC0-1.0: made by tools/make_players.py (GameCraft)")
    path = os.path.join(OUT, file + ".glb")
    write_glb(path, doc, binary)
    with open(path + ".license.json", "w", encoding="utf-8") as f:
        json.dump({
            "license": "CC0-1.0",
            "author": "The GameCraft project",
            "source_url": SOURCE,
            "title": "%s, the %s player of Kindle Isle" % (name, "west" if file == "liese" else "east"),
            "changes": "Derived from examples/characters/mannequin.glb (CC0-1.0): the one "
                       "material of its sixteen region nodes replaced by four (skin, boots, "
                       "trousers in %s, a shirt in %s with a faint glow of its own colour); the "
                       "meshes, the skin and the clips are the mannequin's, byte for byte."
                       % (srgb(trousers), srgb(shirt)),
        }, f, indent=2)
        f.write("\n")
    print("wrote", os.path.relpath(path, ROOT), os.path.getsize(path), "bytes")


def main():
    os.makedirs(OUT, exist_ok=True)
    doc, binary = read_glb(MANNEQUIN)
    for file, name, shirt, trousers in PLAYERS:
        player(doc, binary, file, name, shirt, trousers)


if __name__ == "__main__":
    main()
