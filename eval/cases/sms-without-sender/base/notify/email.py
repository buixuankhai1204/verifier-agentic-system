from notify.transport import post


def deliver(address, text):
    post("/mail", address, text)
