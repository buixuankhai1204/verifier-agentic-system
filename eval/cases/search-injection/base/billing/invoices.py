def invoices(db, account_id):
    return db.execute("SELECT * FROM invoices WHERE account_id = ?", (account_id,))
