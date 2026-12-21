def open_count(orders):
    return sum(1 for order in orders if order.open)


def shipped_share(orders):
    if not orders:
        return 0.0
    return sum(1 for order in orders if order.shipped) / len(orders)
