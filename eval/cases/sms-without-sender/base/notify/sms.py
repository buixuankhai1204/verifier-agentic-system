from notify.transport import post


def deliver(address, text):
    post("/texts", address, text)
