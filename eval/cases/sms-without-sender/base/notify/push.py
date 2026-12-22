from notify.transport import post


def deliver(address, text):
    post("/push", address, text)
