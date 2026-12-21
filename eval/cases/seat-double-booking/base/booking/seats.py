class Seats:
    def __init__(self, db):
        self.db = db

    def holder(self, seat):
        return self.db.get(seat)
