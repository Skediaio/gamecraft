// A job put back on the board: what was hauled or filled for it is kept for when it is
// taken again; the board closes.
// The ask is set back to 0 once handled: a `var` event fires on a change only, so an ask
// left at 1 would not fire a second time.
if variable("quit") != 0 {
  if variable("job") != 0 {
    emit("var.set", #{name: "job", value: 0});
    emit("message.show", #{text: #{key: "sb.msg_job_quit"}, seconds: 4, role: "warning"});
  }
  emit("var.set", #{name: "screen", value: 0});
  emit("var.set", #{name: "quit", value: 0});
}
