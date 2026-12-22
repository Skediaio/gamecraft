// The player gets out of a machine: no machine's readings on the HUD. What the machine
// holds stays in its bucket or its body.
if event.who == id("Player") {
  emit("var.set", #{name: "machine", value: ""});
  emit("var.set", #{name: "kind", value: 0});
}
