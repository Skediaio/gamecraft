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
| `evidence-fold.json` | A kit of seven bandages in the pack: the screen on the ground, the kit folded (one row with its count) and unfolded by `ui.act fold` |

```sh
gamecraft-cli run examples/inventory-demo --script examples/inventory-demo/evidence.json --out out/loot.gamecraft
gamecraft-cli run --script examples/inventory-demo/evidence-plain.json --out out/plain.gamecraft
gamecraft-cli run examples/inventory-demo --script examples/inventory-demo/evidence-fold.json --out out/fold.gamecraft
```

The pictures are written beside the `--out` file: its folder is the write root.

A container inside a container starts **folded** on the screen (`docs/design/ui.md`): one row
with a count of what it holds, until a press (`ui.act {op: "fold", item}`, the key bound to
`inventory_fold` or the right button) unfolds it. The vest, the rig and the pack here say
`starts_folded: false`, so their few slots show from the start; the kit inside the pack does
not, so it is the folded one.
