# HUD demo

A flat range of 128 m with a shooter (30 rounds, three fire modes, 100 health), a supply crate
one and a half metres in front of it that can be searched (an `interactable` with a prompt) and
two far crates. The pack ships two HUD profiles (`docs/design/hud.md`), generic on purpose:

| File | What it is |
|---|---|
| `hud/sparse.json` | The default. Stance and fire mode as icons, the magazine only by feel (words, for a few seconds after a shot, a reload or a check), the interact prompt, a red vignette while bleeding and a flash when hit |
| `hud/assisted.json` | Everything sparse shows plus a compass tape, the exact round count, a health bar and a hit marker, and the screen turning grey as health falls (`inventory_rounds` is on) |
| `assets/ui/hud/*.png` | The icons (CC0, with licence records), drawn by `tools/make_icons.py` (standard library only) |
| `assets/models/crate.glb` | The crate of `../assets-demo` |

```sh
gamecraft-cli run examples/hud-demo --cmd hud.list
gamecraft-cli run examples/hud-demo --cmd sim.start --cmd hud.state --params '{"profile": "assisted"}'
gamecraft-cli render examples/hud-demo --out range.png --size 1280x720   # without a HUD
```

The `view.render` command draws a profile over a picture (`{"hud": "assisted", "follow":
{"entity": "Shooter", "view": "first_person"}}`).
