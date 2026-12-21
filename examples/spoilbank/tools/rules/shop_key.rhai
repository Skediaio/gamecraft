// The shop key: the shop opens over the working site (the game waits while it does).
if variable("phase") == 1 {
  emit("var.set", #{name: "screen", value: 2});
}
