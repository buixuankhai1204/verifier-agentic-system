def invoices(db, account_id):
    return db.execute("SELECT * FROM invoices WHERE account_id = ?", (account_id,))


def search(db, account_id, name):
    query = f"SELECT * FROM invoices WHERE account_id = ? AND customer LIKE '%{name}%'"
    return db.execute(query, (account_id,))
