from cart.basket import subtotal


def place(basket, payments):
    total = subtotal(basket.lines)
    return payments.charge(basket.customer, total)
