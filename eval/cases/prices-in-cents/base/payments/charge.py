class Payments:
    def __init__(self, gateway):
        self.gateway = gateway

    def charge(self, customer, amount):
        cents = round(amount * 100)
        return self.gateway.charge(customer.card, cents)
