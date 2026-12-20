// The shop: the better dumper, once, for its price; without the money the shop says so.
// The ask is set back to 0 once handled: a `var` event fires on a change only, so an ask
// left at 1 would not fire a second time.
if variable("buy") != 0 {
  if variable("owned_hd") == 0 {
    if variable("cash") >= @HD_PRICE@ {
      emit("var.set", #{name: "cash", value: variable("cash") - @HD_PRICE@});
      emit("var.set", #{name: "owned_hd", value: 1});
      emit("var.set", #{name: "shop_refused", value: 0});
      emit("sound.emit", #{entity: "Dumper HD", level_db: 96.0, event: "spoilbank.bought"});
      emit("message.show", #{text: #{key: "sb.msg_bought"}, seconds: 5, role: "objective"});
    } else {
      emit("var.set", #{name: "shop_refused", value: 1});
    }
  }
  emit("var.set", #{name: "buy", value: 0});
}
