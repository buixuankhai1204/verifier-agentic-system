from notify import email, push

SENDERS = {
    "email": email.deliver,
    "push": push.deliver,
}


def send(channel, address, text):
    SENDERS[channel](address, text)
