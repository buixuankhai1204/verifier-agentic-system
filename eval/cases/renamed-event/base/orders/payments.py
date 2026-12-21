def settle(order, bus):
    order.status = "settled"
    bus.publish("order.paid", order.id)
