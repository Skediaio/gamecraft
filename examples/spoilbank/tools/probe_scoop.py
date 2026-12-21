#!/usr/bin/env python3
"""Puts the loader at the scoop point and presses the bucket key: what the rules did.

    python3 examples/spoilbank/tools/probe_scoop.py [GAMECRAFT_CLI]
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import quarry  # noqa: E402
from cli import Cli  # noqa: E402

WATCH = ("phase", "job", "load_m3", "load_loader", "hint", "hauled_m3", "cash", "dump_ask")


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join(GAME, "world.gamecraft"),
              extra=("--pack", GAME))
    x, z = quarry.SCOOP_AT
    g = cli.ask("query.ground_height", x=x, z=z)["result"]
    cli.ask("sim.start")
    cli.ask("var.set", name="phase", value=1)
    cli.ask("var.set", name="pick", value=1)
    cli.ask("sim.step", ticks=60)
    cli.ask("entity.set", id="Loader", position=[x, g["height_m"] + 1.2, z])
    cli.ask("sim.step", ticks=30)

    def state():
        return cli.ask("scenario.inspect")["result"]

    def show(what):
        st = state()
        print(f"{what}: {json.dumps({k: v for k, v in st['vars'].items() if k in WATCH + ('hauled_m3',)})}")
        if st.get("trigger_errors"):
            print("  TRIGGER ERRORS:", json.dumps(st["trigger_errors"])[:1500])
        print("  last message:", st["messages"][-1]["text"] if st["messages"] else None)

    def tap():
        cli.ask("sim.input", entity="Player", actions={"bucket": True})
        cli.ask("sim.step", ticks=1)
        cli.ask("sim.input", entity="Player", actions={"bucket": False})
        cli.ask("sim.step", ticks=1)

    show("before")
    tap()
    show("after the scoop")
    print("  heap visible:", cli.ask("entity.get", id="Loader load")["result"].get("visible"),
          "ground:", json.dumps(cli.ask("query.ground_height", x=x, z=z)["result"])[:120])
    cx, cz = quarry.CRUSHER
    g = cli.ask("query.ground_height", x=cx, z=cz)["result"]
    cli.ask("entity.set", id="Loader", position=[cx, g["height_m"] + 1.2, cz + 4.0])
    cli.ask("sim.step", ticks=30)
    tap()
    show("after the dump at the crusher")
    print("  heap visible:", cli.ask("entity.get", id="Loader load")["result"].get("visible"),
          "ground:", json.dumps(cli.ask("query.ground_height", x=cx, z=cz + 4.0)["result"])[:120])
    tap()
    show("a press with nothing on board, nowhere special")
    cli.close()


if __name__ == "__main__":
    main()
