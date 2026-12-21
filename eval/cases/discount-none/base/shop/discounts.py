RATES = {"gold": 10, "silver": 5}


def discount_for(tier):
    return RATES.get(tier, 0)
