from shop.discounts import discount_for


def price_after_discount(price, tier):
    return price - price * discount_for(tier) // 100
