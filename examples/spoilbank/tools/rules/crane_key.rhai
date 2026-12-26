// The crane key, by a machine that lies over (tick.rhai keeps its name in `over`): the crane
// is called for it, and is there after a while (crane.rhai).
if variable("phase") == 1 && variable("over") != "" && variable("crane") == 0 {
  emit("var.set", #{name: "crane_for", value: variable("over")});
  emit("var.set", #{name: "crane", value: 1});
  emit("timer.start", #{id: "crane"});
}
