// Six times a second, what the ground says of the jobs: the loose soil within reach of the
// crusher and of the hollow, and the stakes whose ground is at the pad's height. A job on
// hand that is done is paid at once and its card shows (all three: the site is done).
if variable("phase") == 1 {
  let job = variable("job");
  let ok = 0;
  for n in 1..=9 {
    let s = position("Stake " + text(n));
    if abs(ground(s[0], s[2]) - @PAD_H@) <= @LEVEL_TOL@ { ok = ok + 1; }
  }
  if ok != variable("level_ok") { emit("var.set", #{name: "level_ok", value: ok}); }
  let hauled = round(10.0 * loose_soil(@CRUSHER_X@, @CRUSHER_Z@, @CRUSHER_R@)) / 10.0;
  if hauled != variable("hauled_m3") { emit("var.set", #{name: "hauled_m3", value: hauled}); }
  let filled = round(10.0 * loose_soil(@HOLLOW_X@, @HOLLOW_Z@, @HOLLOW_R@)) / 10.0;
  if filled != variable("filled_m3") { emit("var.set", #{name: "filled_m3", value: filled}); }
  let pay = 0;
  if job == 1 && hauled >= @HAUL_M3@ { pay = @PAY_HAUL@; }
  if job == 2 && ok >= 9 { pay = @PAY_LEVEL@; }
  if job == 3 && filled >= @FILL_M3@ { pay = @PAY_FILL@; }
  if pay > 0 {
    let oid = ["haul", "level", "fill"][whole(job) - 1];
    emit("var.set", #{name: "paid_job", value: oid});
    emit("var.set", #{name: "job" + text(job) + "_done", value: 1});
    emit("objective.set", #{id: oid, status: "done"});
    emit("var.set", #{name: "last_pay", value: pay});
    emit("var.set", #{name: "cash", add: pay});
    emit("var.set", #{name: "jobs_done", add: 1});
    emit("var.set", #{name: "job", value: 0});
    emit("sound.emit", #{entity: "Player", level_db: 98.0, event: "spoilbank.cash"});
    emit("message.show", #{text: #{key: "sb.msg_paid_" + oid, args: #{pay: pay}}, seconds: 5, role: "objective"});
    if variable("jobs_done") + 1 >= 3 {
      emit("var.set", #{name: "phase", value: 3});
    } else {
      emit("var.set", #{name: "phase", value: 2});
    }
  }
}
