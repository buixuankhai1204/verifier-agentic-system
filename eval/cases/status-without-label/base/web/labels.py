from orders.status import Status

LABELS = {
    Status.OPEN: "Open",
    Status.SHIPPED: "On its way",
}


def label(order):
    return LABELS[order.status]
