class Mailer:
    def __init__(self, smtp):
        self.smtp = smtp

    def send_refund_notice(self, account, cents):
        self.smtp.send(account.email, f"We refunded ${cents / 100:.2f}")
