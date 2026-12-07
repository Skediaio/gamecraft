"""Talks to a `gamecraft-cli serve` process over its stdin and stdout, one JSON line each way.

The pack's tools use it on a build server, where the CLI is built (`target/debug/gamecraft-cli`
from the root of the checkout): run cargo on a build server, never where you edit (AGENTS.md).
"""

import json
import os
import subprocess


def build(root):
    """Builds the CLI in the checkout on the build server (a pool slot may hold another
    checkout's engine)."""
    subprocess.run(["cargo", "build", "-q", "-p", "gamecraft-cli"], cwd=root, check=True)


class Cli:
    """A `serve` process. `ask(command, **params)` sends one line and returns the reply;
    a reply that is not `ok` raises with its error."""

    def __init__(self, root, cli="target/debug/gamecraft-cli", file_=None, extra=(), pre=(),
                 write=False):
        """`write`: the server may read files of the checkout and write into it
        (`--automation-read-root` and `--automation-write-root`): pictures, saves, imports."""
        if write:
            extra = ("--automation-read-root", ".", "--automation-write-root", ".") + tuple(extra)
        # `pre` are the words before `serve`: `cli` for the `AppRun` of an exported bundle.
        cmd = [os.path.join(root, cli), *pre, "serve"]
        if file_:
            cmd += ["--file", os.path.join(root, file_) if not os.path.isabs(file_) else file_]
        cmd += list(extra)
        self.root = root
        self.n = 0
        self.proc = subprocess.Popen(cmd, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True, bufsize=1)

    def ask(self, command, **params):
        self.n += 1
        line = json.dumps({"id": self.n, "method": "engine.execute",
                          "params": {"command": command, "params": params}})
        assert "\n" not in line
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        reply = self.proc.stdout.readline()
        while reply.startswith("{") and json.loads(reply).get("id") != self.n:
            reply = self.proc.stdout.readline()  # an event the host pushed: skipped
        if not reply:
            err = self.proc.stderr.read()
            raise RuntimeError(f"{command}: the CLI ended: {err[-2000:]}")
        reply = json.loads(reply)
        if not reply.get("ok"):
            raise RuntimeError(f"{command} {json.dumps(params)[:200]}: {json.dumps(reply)[:800]}")
        return {"result": reply.get("result"), "ms": reply.get("ms")}

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
