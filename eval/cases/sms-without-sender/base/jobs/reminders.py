from accounts.preferences import address_for
from notify.dispatch import send


def remind(accounts):
    for account in accounts:
        send(account.channel, address_for(account), "Your basket is waiting")
