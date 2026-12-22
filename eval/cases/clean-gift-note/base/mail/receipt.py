def receipt_text(order):
    lines = ["Thank you for your order.", *order.items]
    return "\n".join(lines)
