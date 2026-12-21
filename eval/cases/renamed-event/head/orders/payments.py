def settle(order, bus):
    order.status = "settled"
    bus.publish("order.settled", order.id)
