// Ten times a second: the levelling of the building pad, judged at the nine stakes, and
// whether the job on hand is done. A job done is paid at once: its objective is done, the
// money is on the HUD, and the card shows (the site is done when all three are).
if variable("phase") == 1 {
  let job = variable("job");
  let ok = 0;
  if job == 2 {
    for n in 1..=9 {
      let s = position("Stake " + text(n));
      if abs(ground(s[0], s[2]) - @PAD_H@) <= @LEVEL_TOL@ { ok = ok + 1; }
    }
  }
  if ok != variable("level_ok") {
    emit("var.set", #{name: "level_ok", value: ok});
  }
  let pay = 0;
  if job == 1 && variable("hauled_m3") >= @HAUL_M3@ { pay = @PAY_HAUL@; }
  if job == 2 && ok >= 9 { pay = @PAY_LEVEL@; }
  if job == 3 && variable("filled_m3") >= @FILL_M3@ { pay = @PAY_FILL@; }
  if pay > 0 {
    let oid = "haul";
    let mk = "sb.msg_paid_haul";
    if job == 2 { oid = "level"; mk = "sb.msg_paid_level"; }
    if job == 3 { oid = "fill"; mk = "sb.msg_paid_fill"; }
    emit("var.set", #{name: "paid_job", value: oid});
    emit("var.set", #{name: "job" + text(job) + "_done", value: 1});
    emit("objective.set", #{id: oid, status: "done"});
    emit("var.set", #{name: "last_pay", value: pay});
    emit("var.set", #{name: "cash", add: pay});
    emit("var.set", #{name: "jobs_done", add: 1});
    emit("var.set", #{name: "job", value: 0});
    emit("sound.emit", #{entity: "Player", level_db: 98.0, event: "spoilbank.cash"});
    emit("message.show", #{text: #{key: mk, args: #{pay: pay}}, seconds: 5, role: "objective"});
    if variable("jobs_done") + 1 >= 3 {
      emit("var.set", #{name: "phase", value: 3});
    } else {
      emit("var.set", #{name: "phase", value: 2});
    }
  }
}
