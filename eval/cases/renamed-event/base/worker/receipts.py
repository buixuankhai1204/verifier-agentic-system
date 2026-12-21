def register(bus, mailer):
    bus.subscribe("order.paid", mailer.send_receipt)
