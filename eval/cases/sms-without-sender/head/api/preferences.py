from accounts.preferences import save_channel

CHANNELS = ("email", "push", "sms")


def update(account, form):
    channel = form["channel"]
    if channel not in CHANNELS:
        raise ValueError("unknown channel")
    save_channel(account, channel)
