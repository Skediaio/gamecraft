# A shot heard from 600 m

The play test of sound in the window (`docs/design/sound.md`, *When it reaches the ear*,
*The crack*, *Playback*): a gun post at the origin, you 600 m downrange and 5 m beside its
line of fire, and a butt for the rounds to stop in. Every shot, you hear the round pass
(a crack, from above and beside) and then, a second later, its report from the gun.

Everything here was made with engine commands only, nothing else.

| File | What it is |
|---|---|
| `build.json` | The `gamecraft-cli run` script that builds the world: flat ground, sound settings, the post, you and the butt |
| `world.gamecraft` | The result of that script |

## Build

```sh
gamecraft-cli run --new '{"name": "Sound range", "seed": 11}' \
    --script examples/sound-range/build.json --out examples/sound-range/world.gamecraft
```

A pack that wants its own samples adds a `sounds` key to its `pack.json`
(`design/sound.md`, *The samples a pack gives*); this world has none, so the window's own sound.

## Play

The world has `sound` settings, so the shot travels: the round of 900 m/s passes you at
0.67 s and its crack reaches you 13 ms later; the blast, 600 m of air away, at 1.75 s.

- **In the browser** (Web Audio): open the page with `?world=examples/sound-range/world.gamecraft`
  and click once (a browser waits for the first press before it sounds). You are `Listener`,
  in the first person. The gun fires nothing by itself: a trigger may not fire a launcher
  (`control-protocol.md`, *Scenarios*), so send the shots over the window's control channel:

  ```sh
  cargo run -p gamecraft --features native-audio -- --stdin examples/sound-range/world.gamecraft
  ```

  and, in another terminal or from the same shell as below, one request every four seconds:

  ```sh
  ( while sleep 4; do echo '{"id": 1, "method": "engine.execute", "params": {"command": "sim.fire",
      "params": {"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0.2223}}}'; done ) | gamecraft --stdin examples/sound-range/world.gamecraft
  ```

- **Natively** the release binaries play through the default output device; a build from
  source needs `--features native-audio` (Linux: ALSA's development files to compile, see
  `development.md`). A build without it, or a machine without a device, says so on the console
  and plays nothing.
- **What you hear**: a sharp crack on your left and above, then about 1.1 s later a duller
  blast from behind you (the gun is 600 m to the south: `direction_deg` 180). `M` mutes; the
  console and the title say "Muted". The window's own samples sound where the pack gives none.

The pitch of 0.2223 degrees raises the bore for the drop over 600 m (2.18 m in 2/3 s) and
the 15 cm from the bore to your eyes, so the round passes 5 m from your ear at its height.
Turn around (`--follow Listener` is the default: the first character by id) and the gun is
600 m to the south, behind the butt at 1000 m is nothing: the rounds stop in it.

## Over the control protocol, without a window

```sh
gamecraft-cli serve examples/sound-range/world.gamecraft
{"id": 1, "method": "engine.execute", "params": {"command": "sim.listen", "params": {"at": [5, 1.65, -600]}}}
{"id": 2, "method": "engine.execute", "params": {"command": "sim.fire", "params": {"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0.2223}}}
{"id": 3, "method": "engine.execute", "params": {"command": "sim.step", "params": {"seconds": 2}}}
```

The step's answer holds the `heard` events: the crack at tick 42 (`kind: "crack"`,
`miss_m: 5.0`) and the blast at tick 106 (`kind: "blast"`, `distance_band: "far"`), for you and
for the ear.
