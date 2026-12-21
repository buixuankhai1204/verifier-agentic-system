def charge(gateway, order):
    return gateway.charge(order.card, order.cents)
