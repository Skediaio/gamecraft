// Ten times a second: what the bucket key (F) would do where the player is, for the HUD.
let h = 0;
if variable("phase") == 1 {
  let m = variable("machine");
  if m == "" {
    h = 5;
  } else if variable("load_m3") > 0.0 {
    h = 2;
  } else {
    let p = position(m);
    let stock = pow(pow(p[0] - @STOCKPILE_X@, 2.0) + pow(p[2] - @STOCKPILE_Z@, 2.0), 0.5);
    let pad = pow(pow(p[0] - @PAD_X@, 2.0) + pow(p[2] - @PAD_Z@, 2.0), 0.5);
    if stock <= @STOCKPILE_R@ && variable("capacity") > 0.0 {
      h = 1;
    } else if pad <= @PAD_R@ {
      h = 3;
    } else if variable("capacity") <= 0.0 {
      h = 4;
    }
  }
}
if h != variable("hint") {
  emit("var.set", #{name: "hint", value: h});
}
