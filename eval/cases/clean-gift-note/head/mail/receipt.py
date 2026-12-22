def receipt_text(order):
    lines = ["Thank you for your order.", *order.items]
    if order.gift_note:
        lines.append(f"Gift note: {order.gift_note}")
    return "\n".join(lines)
