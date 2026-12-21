def open_count(orders):
    return sum(1 for order in orders if order.open)
