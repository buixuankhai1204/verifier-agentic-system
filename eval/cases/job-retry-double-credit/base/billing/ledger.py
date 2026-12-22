class Ledger:
    def __init__(self, store):
        self.store = store

    def credit(self, account, cents):
        self.store.append(account.id, cents)
