RATE = 0.9


def discounted(price):
    return round_money(price * RATE)


def round_money(value):
    return int(value * 100) / 100


def factorial(n):
    return 1 if n < 2 else n * factorial(n - 1)
