// The player gets out of a machine: the load stays in that machine's bucket or bed (its own
// variable keeps it) and is in hand again when the player comes back to that machine.
if event.who == id("Player") {
  emit("var.set", #{name: "machine", value: ""});
  emit("var.set", #{name: "load_m3", value: 0.0});
  emit("var.set", #{name: "capacity", value: 0.0});
}
