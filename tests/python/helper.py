"""Things that are easier to write in Python, for the programs next to it."""


class Last:
    """Calls a function when it is deleted.

    With `cycle` that is only when Python ends.
    """

    def __init__(self, f, cycle=False):
        self.f = f
        self.me = self if cycle else None

    def __del__(self):
        self.f(1)


class Loud:
    """Calls a function when it is turned into text."""

    def __init__(self, f):
        self.f = f

    def __str__(self):
        self.f(1)
        return "loud"


class Silent:
    def __str__(self):
        raise ValueError("no text")


saved = {}
