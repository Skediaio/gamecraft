// The ground under the glider (README.md, *A crash*): a roof, a cornice, a parapet or the
// street. A script shares nothing with another but the world's variables, so the houses are
// its own data: where each one's west wall stands, how wide and how tall it is, and whether
// its roof is flat (1: a tower's, a parapet round it) or rises to a ridge (0).
const HOUSE_X = @HOUSE_X@;
const HOUSE_W = @HOUSE_W@;
const HOUSE_H = @HOUSE_H@;
const HOUSE_FLAT = @HOUSE_FLAT@;
if variable("phase") == 1 {
  let x = variable("x");
  let y = variable("y");
  let top = 0.0;
  for i in 0..@HOUSES@ {
    let xa = HOUSE_X[i];
    let w = HOUSE_W[i];
    let mx = whole(floor(x));   // a whole metre of the street, as the houses are placed
    if mx >= xa && mx < xa + w {
      top = (HOUSE_H[i] + 1) * 1.0;
      if HOUSE_FLAT[i] == 0 {
        let rise = (w - w % 2) / 2;
        let d = min(mx - xa + 1, xa + w - mx);
        top = top + min(d, rise);
      }
    }
  }
  if y < top + 0.3 {
    // A crash spills oil; the glider is up again over the same roof.
    emit("sound.emit", #{entity: "Glider", level_db: 96.0, event: "lamplighter.crash"});
    let lives = whole(variable("lives")) - 1;
    emit("var.set", #{name: "lives", value: lives});
    emit("var.set", #{name: "y", value: top + 9.0});
    emit("var.set", #{name: "s", value: @S_CRUISE@});
    if lives <= 0 {
      emit("var.set", #{name: "over_reason", value: 1});
      emit("var.set", #{name: "phase", value: 2});
    } else {
      emit("message.show", #{text: #{key: "ld.msg_crash", args: #{value: lives}}, seconds: 2.5, role: "warning"});
    }
  }
}
