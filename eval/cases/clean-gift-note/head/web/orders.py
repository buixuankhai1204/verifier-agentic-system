from orders.service import place_order


def submit(form, customer, repository, mailer):
    items = form.getlist("item")
    if not items:
        raise ValueError("an order needs an item")
    gift_note = form.get("gift_note", "").strip()
    if len(gift_note) > 200:
        raise ValueError("a gift note has at most 200 characters")
    return place_order(customer, items, gift_note, repository, mailer)
