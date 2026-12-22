from orders.service import place_order


def submit(form, customer, repository, mailer):
    items = form.getlist("item")
    if not items:
        raise ValueError("an order needs an item")
    return place_order(customer, items, repository, mailer)
