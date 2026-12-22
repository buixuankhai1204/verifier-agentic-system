from dataclasses import dataclass


@dataclass
class Order:
    email: str
    items: list
    gift_note: str = ""
