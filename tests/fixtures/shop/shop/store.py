import subprocess


class Store:
    def fetch_rows(self, table):
        handle = open(table)
        return handle.read()


def save_order(total):
    from .cart import Cart
    return Cart([]), total


def run_report():
    name = input("report: ")
    command = "report " + name
    subprocess.call(command, shell=True)
