def charge(gateway, order):
    for attempt in range(3):
        try:
            return gateway.charge(order.card, order.cents)
        except TimeoutError:
            if attempt == 2:
                raise
