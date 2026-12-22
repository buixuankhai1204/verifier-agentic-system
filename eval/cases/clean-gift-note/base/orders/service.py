from mail.receipt import receipt_text
from orders.model import Order


def place_order(customer, items, repository, mailer):
    order = Order(email=customer.email, items=items)
    repository.save(order)
    mailer.send(order.email, receipt_text(order))
    return order
