#!/usr/bin/env python3
"""Count the images a world names, by what decodes them (docs/design/streaming.md, *Reading
off the frame*): roads, walls, markings, terrain layers, decals, sheets, icons and the images
of its models, with the bytes and pixels of each file.

    tools/count_images.py examples/ridgeback-run/world.gamecraft [PACK_DIR ...]

A pack dir is a folder with an `assets/` folder; without one, the world's own folder and its
`project/` subfolder are searched, in that order. Only the Python standard library is used:
the sizes come from the PNG and JPEG headers, nothing is decoded.
"""

import json
import os
import struct
import sys


def png_size(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    if data[12:16] != b"IHDR":
        return None
    width, height = struct.unpack(">II", data[16:24])
    return width, height


def jpeg_size(data):
    if data[:2] != b"\xff\xd8":
        return None
    at = 2
    while at + 9 < len(data):
        if data[at] != 0xFF:
            at += 1
            continue
        marker = data[at + 1]
        if marker in (0xD8, 0x01) or 0xD0 <= marker <= 0xD7:
            at += 2
            continue
        length = struct.unpack(">H", data[at + 2 : at + 4])[0]
        if marker in (0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF):
            height, width = struct.unpack(">HH", data[at + 5 : at + 9])
            return width, height
        at += 2 + length
    return None


def image_size(data):
    return png_size(data) or jpeg_size(data)


def glb_images(path):
    """The images of a .glb: (name or uri, bytes of the encoded image, size or None)."""
    data = open(path, "rb").read()
    if data[:4] != b"glTF" or len(data) < 20:
        return []
    length = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20 : 20 + length])
    binary = b""
    if len(data) > 20 + length + 8:
        blength = struct.unpack("<I", data[20 + length : 24 + length])[0]
        binary = data[28 + length : 28 + length + blength]
    out = []
    for image in doc.get("images", []):
        uri = image.get("uri")
        if uri is not None:
            out.append((uri, None, None, "external"))
            continue
        view = doc["bufferViews"][image["bufferView"]]
        start = view.get("byteOffset", 0)
        blob = binary[start : start + view["byteLength"]]
        out.append((image.get("name", ""), blob, image_size(blob), "embedded"))
    return out


def components_of(world):
    for entity in world.get("entities", []):
        for component in entity.get("components", []):
            yield component
    for prefab in world.get("prefabs", []):
        for entity in prefab.get("entities", [prefab]):
            for component in entity.get("components", []):
                yield component


def find(packs, inside):
    for pack in packs:
        full = os.path.join(pack, "assets", inside)
        if os.path.isfile(full):
            return full
    return None


def main(argv):
    if len(argv) < 2:
        sys.exit(__doc__)
    world_path = argv[1]
    world = json.load(open(world_path, encoding="utf-8"))
    packs = argv[2:] or [os.path.dirname(world_path), os.path.join(os.path.dirname(world_path), "project")]
    rows = []  # (what, path, bytes, width, height)

    def add(what, path):
        full = find(packs, path)
        if full is None:
            rows.append((what, path, None, None, None))
            return
        data = open(full, "rb").read()
        size = image_size(data)
        rows.append((what, path, len(data), size[0] if size else None, size[1] if size else None))

    models = set()
    for component in components_of(world):
        kind = component.get("type")
        if kind == "road":
            for owner, material in (
                ("road", component.get("material")),
                ("wall", (component.get("flatten") or {}).get("wall", {}).get("material") if component.get("flatten") else None),
            ):
                if material:
                    for role in ("base", "normal"):
                        if material.get(role):
                            add(f"{owner} material {role}", material[role])
            if component.get("markings"):
                add("road markings (kind images)", f"<{len(component['markings'])} markings>")
        elif kind == "decal":
            add("decal", component["image"])
        elif kind in ("sprite", "tilemap"):
            sheet = (world.get("sheets") or {}).get(component.get("sheet"))
            if sheet:
                add(f"{kind} sheet", sheet["image"])
        elif kind == "item":
            if component.get("icon"):
                add("item icon", component["icon"])
        elif kind == "model":
            models.add(component["asset"])
        elif kind == "weapons":
            for slot in component.get("slots", []):
                if slot.get("model"):
                    models.add(slot["model"])
    for layer in (world.get("terrain") or {}).get("layers", []):
        material = layer.get("material")
        if material:
            for role in ("base", "normal"):
                if material.get(role):
                    add(f"terrain layer {layer.get('name')} {role}", material[role])
    for sheet in (world.get("sheets") or {}).values():
        add("sheet", sheet["image"])
    seen = set()
    rows = [row for row in rows if not (row[1] in seen or seen.add(row[1]))]
    for asset in sorted(models):
        full = find(packs, asset)
        if full is None or not full.endswith(".glb"):
            rows.append(("model", asset, os.path.getsize(full) if full else None, None, None))
            continue
        for name, blob, size, how in glb_images(full):
            if how == "external":
                add(f"model image of {asset}", os.path.normpath(os.path.join(os.path.dirname(asset), name)))
            else:
                rows.append((f"model image of {asset}", f"{asset}#{name}", len(blob), size[0] if size else None, size[1] if size else None))

    total_bytes = sum(row[2] or 0 for row in rows)
    total_pixels = sum((row[3] or 0) * (row[4] or 0) for row in rows)
    print(f"| what | file | bytes | pixels |")
    print(f"|---|---|---:|---:|")
    for what, path, nbytes, width, height in sorted(rows):
        pixels = f"{width} x {height} = {width * height:,}" if width and height else "-"
        print(f"| {what} | `{path}` | {nbytes:,} | {pixels} |" if nbytes is not None else f"| {what} | `{path}` | not found | - |")
    found = [row for row in rows if row[2] is not None]
    print(f"\n{len(found)} files, {total_bytes:,} bytes, {total_pixels:,} pixels")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
