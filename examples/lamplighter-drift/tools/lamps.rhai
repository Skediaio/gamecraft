// The lamps (README.md, *Lamps*): each lights when the glider passes its glass; a lamp is two
// entities, one dark and one lit in its halo, shown and hidden.
const LAMP_X = @LAMP_X@;
const LAMP_Y = @LAMP_Y@;
if variable("phase") == 1 {
  let x = variable("x");
  let y = variable("y");
  let lit = variable("lit");
  for i in 0..@LAMPS@ {
    if variable("l" + text(i)) == 0 && abs(x - LAMP_X[i]) < 1.4 && abs(y - (LAMP_Y[i] + 1.0)) < 1.8 {
      emit("entity.set", #{id: "Lamp " + text(i + 1), visible: false});
      emit("entity.set", #{id: "Lamp " + text(i + 1) + " lit", visible: true});
      emit("var.set", #{name: "l" + text(i), value: 1});
      emit("message.show", #{text: #{key: "ld.msg_lamp"}, seconds: 1.2, role: "objective"});
      emit("sound.emit", #{entity: "Glider", level_db: 86.0, event: "lamplighter.lamp"});
      lit = lit + 1;
    }
  }
  if lit != variable("lit") { emit("var.set", #{name: "lit", value: lit}); }
  if lit >= @LAMPS@ { emit("var.set", #{name: "phase", value: 3}); }
}
