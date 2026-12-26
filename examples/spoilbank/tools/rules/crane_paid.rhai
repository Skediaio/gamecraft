// The crane has been (crane.rhai): it takes its price, or what there is in cash, for a machine
// that stands again (nobody is left with a machine it cannot pay to have set up), and nothing
// where it found no room for one.
if variable("crane") == 2 {
  let m = variable("crane_for");
  emit("var.set", #{name: "crane", value: 0});
  if tilt(m) > @OVER_DEG@ {
    emit("message.show", #{text: #{key: "sb.msg_no_room", args: #{machine: m}}, seconds: 5, role: "objective"});
  } else {
    let price = @CRANE_PRICE@;
    if variable("cash") < price { price = variable("cash"); }
    emit("var.set", #{name: "cash", add: -price});
    emit("message.show", #{text: #{key: "sb.msg_righted", args: #{machine: m, price: price}}, seconds: 5, role: "objective"});
  }
}
