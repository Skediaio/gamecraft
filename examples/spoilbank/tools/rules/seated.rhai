// The player gets into a machine: which one it drives, how much its bucket or bed holds and
// what that one carries already (a load stays with its machine when the player gets out).
// The better dumper stays locked until it is bought in the shop.
let v = event.target;
let m = "Loader";
let key = "loader";
let cap = @CAP_LOADER@;
if v == id("Dumper") { m = "Dumper"; key = "dumper"; cap = @CAP_DUMPER@; }
if v == id("Dumper HD") { m = "Dumper HD"; key = "hd"; cap = @CAP_HD@; }
if v == id("Excavator") { m = "Excavator"; key = "excavator"; cap = 0.0; }
if v == id("Dozer") { m = "Dozer"; key = "dozer"; cap = 0.0; }
if m == "Dumper HD" && variable("owned_hd") == 0 {
  emit("vehicle.exit", #{entity: "Player"});
  emit("message.show", #{text: #{key: "sb.msg_locked", args: #{price: @HD_PRICE@}}, seconds: 4, role: "warning"});
} else {
  emit("var.set", #{name: "machine", value: m});
  emit("var.set", #{name: "capacity", value: cap});
  emit("var.set", #{name: "load_m3", value: variable("load_" + key)});
  emit("message.show", #{text: #{key: "sb.msg_driving", args: #{machine: m}}, seconds: 4, role: "objective"});
}
