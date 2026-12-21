// The job board asked for from another screen (the paid card, the shop): the card goes and
// the board opens.
// The ask is set back to 0 once handled: a `var` event fires on a change only, so an ask
// left at 1 would not fire a second time.
if variable("open_jobs") != 0 {
  if variable("phase") == 2 {
    emit("var.set", #{name: "phase", value: 1});
  }
  emit("var.set", #{name: "screen", value: 1});
  emit("var.set", #{name: "open_jobs", value: 0});
}
