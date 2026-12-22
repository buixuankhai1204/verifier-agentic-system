from catalog.prices import price_of


def heading(name, sku):
    return f"{name}: ${price_of(sku) / 100:.2f}"
