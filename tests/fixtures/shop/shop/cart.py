"""Shopping cart."""
from . import prices
from .store import Store, save_order as persist


class Base:
    def describe(self):
        return self.label()


class Cart(Base):
    """Holds items until checkout."""

    def __init__(self, items):
        self.items = items
        self.store = Store()

    def label(self):
        return "cart"

    def total(self):
        """Add up the price of every item, with discounts."""
        amount = 0
        for item in self.items:
            if item.sale and item.count > 1:
                amount += prices.discounted(item.price)
            elif item.free or item.gift:
                continue
            else:
                amount += item.price
        return amount

    def checkout(self):
        self.describe()
        return persist(self.total())


def _forgotten(value):
    return value * 2
