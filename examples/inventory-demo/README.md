# Inventory demo

A flat field of 128 m with two characters 1.5 m apart, Marine and Insurgent, each with a
container, and the item prefabs of the looting walkthrough of `docs/design/inventory.md`
(neutral ids: `vest_a`, `mag_a`, `mag_b`, `rig_b`, `pack_a`, ...). The pack lays the inventory
screen out (`docs/design/ui.md`):

| File | What it is |
|---|---|
| `ui/inventory.json` | The screen's layout: a standing figure behind each pane, slot boxes on it, colours and the words for refusals |
| `prefabs/*.json` | The items, each with an `icon` |
| `ammo.json` | The one round the magazines hold |
| `assets/ui/inventory/*.png` | The figure and the icons (CC0, with licence records), drawn by `tools/make_art.py` (standard library only) |
| `evidence.json` | Kits both characters out, puts the Insurgent down, opens the screen on the body and renders it: looting, a refused move, a move under way |
| `evidence-plain.json` | A world without a layout: the own pane alone as plain lists |

```sh
gamecraft-cli run examples/inventory-demo --script examples/inventory-demo/evidence.json --out out/loot.gamecraft
gamecraft-cli run --script examples/inventory-demo/evidence-plain.json --out out/plain.gamecraft
```

The pictures are written beside the `--out` file: its folder is the write root.
