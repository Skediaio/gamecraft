// A job chosen on the board: one that is not done and not running is taken; the board closes.
// The ask is set back to 0 once handled: a `var` event fires on a change only, so an ask
// left at 1 would not fire a second time.
if variable("pick") != 0 {
  let p = whole(variable("pick"));
  if p >= 1 && p <= 3 {
    let open = 0;
    if p == 1 && variable("job1_done") == 0 { open = 1; }
    if p == 2 && variable("job2_done") == 0 { open = 1; }
    if p == 3 && variable("job3_done") == 0 { open = 1; }
    if open == 1 {
      if variable("job") != p {
        emit("var.set", #{name: "job", value: p});
        emit("message.show", #{text: #{key: "sb.msg_job_" + text(p)}, seconds: 5, role: "objective"});
      }
    } else {
      emit("message.show", #{text: #{key: "sb.msg_job_done_already"}, seconds: 4, role: "warning"});
    }
  }
  emit("var.set", #{name: "screen", value: 0});
  emit("var.set", #{name: "pick", value: 0});
}
