def refund(order, gateway):
    gateway.refund(order.charge_id)
