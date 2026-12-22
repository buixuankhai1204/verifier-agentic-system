from catalog.prices import price_of


def subtotal(lines):
    return sum(price_of(line.sku) * line.quantity for line in lines)
