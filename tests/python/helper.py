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


class Told:
    """Says when it is entered and left."""

    def __init__(self, name):
        self.name = name

    def __enter__(self):
        print("in", self.name)
        return self

    def __exit__(self, kind, value, trace):
        print("out", self.name)


class Silent:
    def __str__(self):
        raise ValueError("no text")


saved = {}


class Broken:
    """Nothing works with it."""

    def __str__(self):
        raise ValueError("no text")

    def __enter__(self):
        raise RuntimeError("no way in")

    def __exit__(self, kind, value, trace):
        print("wrong")


def twice(f, x):
    """Calls it two times. What goes wrong the first time does not matter."""
    try:
        f(x)
    except ValueError as e:
        print("python:", e)
    return f(x)
