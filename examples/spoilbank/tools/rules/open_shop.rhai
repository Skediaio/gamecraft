// The shop asked for from another screen (the paid card, the job board).
// The ask is set back to 0 once handled: a `var` event fires on a change only, so an ask
// left at 1 would not fire a second time.
if variable("open_shop") != 0 {
  if variable("phase") == 2 {
    emit("var.set", #{name: "phase", value: 1});
  }
  emit("var.set", #{name: "screen", value: 2});
  emit("var.set", #{name: "open_shop", value: 0});
}
