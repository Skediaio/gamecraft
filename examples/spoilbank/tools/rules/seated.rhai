// The player gets into a machine: which one it works, and what kind of tool it has for the
// HUD (1 the excavator's bucket, 2 a dumper's body, 3 the dozer's blade). The better dumper
// stays locked until it is bought in the shop.
let v = event.target;
let m = "Excavator";
let k = 1;
if v == id("Dumper") { m = "Dumper"; k = 2; }
if v == id("Dumper HD") { m = "Dumper HD"; k = 2; }
if v == id("Dozer") { m = "Dozer"; k = 3; }
if m == "Dumper HD" && variable("owned_hd") == 0 {
  emit("vehicle.exit", #{entity: "Player"});
  emit("message.show", #{text: #{key: "sb.msg_locked", args: #{price: @HD_PRICE@}}, seconds: 4, role: "warning"});
} else {
  // The excavator works standing: seated, its parking brake holds its tracks under the
  // swings of its arm, and the throttle lets it go to drive.
  if m == "Excavator" { emit("vehicle.park", #{entity: "Excavator"}); }
  emit("var.set", #{name: "machine", value: m});
  emit("var.set", #{name: "kind", value: k});
  emit("message.show", #{text: #{key: "sb.msg_in_" + text(k)}, seconds: 5, role: "objective"});
}
