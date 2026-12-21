class Seats:
    def __init__(self, db):
        self.db = db

    def holder(self, seat):
        return self.db.get(seat)

    def reserve(self, seat, user):
        if self.holder(seat) is not None:
            return False
        self.db.put(seat, user)
        return True
