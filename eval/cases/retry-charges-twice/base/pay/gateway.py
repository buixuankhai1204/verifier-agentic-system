class Gateway:
    def __init__(self, http):
        self.http = http

    def charge(self, card, cents, idempotency_key=None):
        return self.http.post("/charges", card, cents, idempotency_key)
