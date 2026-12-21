from orders.status import Status


def refund(order, gateway):
    gateway.refund(order.charge_id)
    order.status = Status.REFUNDED
