def save_channel(account, channel):
    account.channel = channel


def address_for(account):
    if account.channel == "push":
        return account.device_token
    if account.channel == "sms":
        return account.phone
    return account.email
