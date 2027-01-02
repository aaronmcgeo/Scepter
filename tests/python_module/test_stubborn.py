"""Python that does something in the middle: calls the module again, raises, changes things.

python test_stubborn.py FOLDER debug|release      (tools/python_test.py starts it)
"""

from __future__ import annotations

import contextlib
import copy
import gc
import io
import multiprocessing
import pickle
import sys
import threading

sys.path.insert(0, sys.argv[1])

import stubborn as m  # noqa: E402
from test_modules import fails, main_of, np, run_in_thread  # noqa: E402


class Writer(io.StringIO):
    """A stdout that does something for every text."""

    def __init__(self, f) -> None:
        super().__init__()
        self.f = f
        self.busy = False

    def write(self, text: str) -> int:
        n = super().write(text)
        if not self.busy:
            self.busy = True
            try:
                self.f()
            finally:
                self.busy = False
        return n


def bag(n: int):
    b = m.Bag()
    for i in range(1, n + 1):
        b.add(i)
    return b


def fill() -> list:
    """Something new where the old things were."""
    return [m.Item(-1000) for _ in range(50)]


def test_print_changes_what_is_used() -> None:
    kept = []
    for name, want in (("first", 1), ("total", None), ("walk", 6)):
        b = bag(3)

        def change(b=b) -> None:
            b.clear()
            kept.extend(fill())

        with contextlib.redirect_stdout(Writer(change)):
            if want is None:
                # The list has become shorter: that is an error and no number from somewhere else.
                fails(IndexError, "", getattr(b, name))
            else:
                assert getattr(b, name)() == want, name


def test_results_that_change_meanwhile() -> None:
    b = bag(50)

    class Clears:
        def __init__(self) -> None:
            self.me = self

        def __del__(self) -> None:
            b.clear()

    gc.set_threshold(1)
    try:
        for _ in range(20):
            Clears()
            assert len(b.all()) in (0, 50) and len(b.all_named()) in (0, 50)
            for i in range(50):
                b.add(i)
            b.clear()
            for i in range(1, 51):
                b.add(i)
    finally:
        gc.set_threshold(700)

    # Another thread, as often as Python lets it
    done = threading.Event()

    def change() -> None:
        while not done.is_set():
            b.clear()
            fill()
            for i in range(200):
                b.add(i)

    t = threading.Thread(target=change)
    sys.setswitchinterval(1e-6)
    try:
        t.start()
        for _ in range(400):
            assert all(x.v >= 0 for x in b.all())
            assert all(int(k) == x.v for k, x in b.all_named().items())
    finally:
        sys.setswitchinterval(0.005)
        done.set()
        t.join()


def test_arguments_that_raise() -> None:
    class Stubborn:
        def __init__(self, e: BaseException) -> None:
            self.e = e

        def __iter__(self):
            raise self.e

        __index__ = __float__ = __iter__

    fails(RuntimeError, "mine", m.optional, Stubborn(RuntimeError("mine")))
    fails(KeyboardInterrupt, "", m.number, Stubborn(KeyboardInterrupt()), 1)
    fails(RuntimeError, "mine", m.number, 1.0, Stubborn(RuntimeError("mine")))
    fails(TypeError, "needed int, found Stubborn", m.number, 1.0, Stubborn(TypeError("x")))
    fails(OverflowError, "too large", m.number, 10**400, 1)
    if np is not None:
        fails(TypeError, "", m.optional, np.array(3))
        fails(TypeError, "at most 8", m.dims, np.zeros((1,) * 9, "f4"))
        assert m.dims(np.zeros((1,) * 8, "f4")) == 8
        fails(TypeError, "needed whole numbers, found an array of float64", m.whole, [1.9, 2.1])
    assert m.number(-1, -1) == -2.0
    assert m.optional(None) == -1 and m.optional([]) == 0


def test_errors_beside_a_function() -> None:
    fails(ZeroDivisionError, "division by zero", m.Zero, 1)
    assert m.Zero(1, 2).b == 2
    for _ in range(3):
        assert fails(SystemExit, "", m.leave_in_loop, 1000).code == 3
    fails(MemoryError, "out of memory", m.ones, 2**62 + 5)
    fails(MemoryError, "out of memory", m.ones, 2**50)
    if np is not None:
        assert m.ones(3).tolist() == [1.0] * 3
    assert m.leave_in_loop(50) == 1


def test_arguments_are_released_once_after_an_error() -> None:
    """When a default value fails, whoever still has the tuple of the arguments must not lose it.

    Two things see to that: a default value has a guarded call of its own, and `called()` in
    sct_py_module.h releases the tuple once even if an error goes past that (only without memory).
    This fails when both are gone.
    """
    caught = []
    fresh = [object()]  # only this list has it

    class Number:
        def __index__(self) -> int:
            caught.extend(t for t in gc.get_referrers(self) if type(t) is tuple and len(t) == 2)
            return 1

    for _ in range(3):
        fails(ZeroDivisionError, "division by zero", m.Zero, Number())
        assert len(caught) == 1  # the one with the place for `b`, which is missing
        assert sys.getrefcount(caught[0]) == sys.getrefcount(fresh[0])
        caught.clear()


def test_default_values_that_fail() -> None:
    def said(kind: type[BaseException], text: str, f, *args) -> str:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            fails(kind, text, f, *args)
        return out.getvalue()

    for _ in range(3):
        assert said(ZeroDivisionError, "division by zero", m.FailsInWith, 1) == "close default\n"
        assert said(ZeroDivisionError, "division by zero", m.FailsInTry, 1) == ""
        assert said(ValueError, "invalid literal", m.FailsInPython, 1) == ""
        assert said(ZeroDivisionError, "", m.FailsInMinus, 1) == ""
        # In the middle of another call, which has an open `with` block too
        both = said(ZeroDivisionError, "", m.call_in_with, lambda: m.FailsInWith(1))
        assert both == "close default\nclose outer\n"


def test_default_values() -> None:
    def parts(x) -> tuple:
        return x.b, x.c, x.d, x.e, x.f, x.g, x.h, x.i, x.j

    gc.collect()  # what other tests have left
    before = m.__scepter_live__()
    for _ in range(100):
        assert parts(m.Defaults(1)) == (12, 0.25, "xy", ["a", "b"], True, 5, 8, -5, [-1.5, 2.0])
        assert parts(m.Defaults(1, h=None, e=[])) == (
            12,
            0.25,
            "xy",
            [],
            True,
            5,
            None,
            -5,
            [-1.5, 2.0],
        )
        fails(TypeError, "argument 'a': needed int", m.Defaults, "x")
    gc.collect()
    assert m.__scepter_live__() == before


def test_print_buffer() -> None:
    class Loud:
        def __str__(self) -> str:
            m.say("inner", "x")
            return "loud"

    class Raises:
        def __str__(self) -> str:
            raise ValueError("no text")

    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        m.say("one", Loud())
        fails(ValueError, "no text", m.say, "two", Raises())
        m.say("three", 3)
    assert out.getvalue() == "a: inner x\na: one loud\na: three 3\n"

    class Once:
        n = 0

        def write(self, text: str) -> int:
            Once.n += 1
            if Once.n == 1:
                raise OSError("full")
            return out.write(text)

    out = io.StringIO()
    with contextlib.redirect_stdout(Once()):
        fails(OSError, "full", m.say, "lost", 1)
        m.say("kept", 2)
    assert out.getvalue() == "a: kept 2\n"
    with contextlib.redirect_stdout(None):
        m.say("nowhere", 1)

    # A list that is cleared while its text is made
    xs = []

    class Clears:
        def __repr__(self) -> str:
            gc.collect()
            fill()
            return "c"

    xs.extend(Clears() for _ in range(5))
    assert m.text_of(xs) == "[c, c, c, c, c]"


def test_print_from_threads() -> None:
    lines = []

    class Lines:
        def write(self, text: str) -> int:
            lines.append(text)
            return len(text)

    class Slow:
        def __str__(self) -> str:
            return "x" * 5

    def work(name: str) -> None:
        for _ in range(300):
            m.say(name, Slow())

    with contextlib.redirect_stdout(Lines()):
        threads = [threading.Thread(target=work, args=(f"t{i}",)) for i in range(4)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    assert sorted(lines) == sorted(f"a: t{i} xxxxx\n" for i in range(4) for _ in range(300))


def test_deep_and_round() -> None:
    assert m.chain(300_000) == 299_999
    assert run_in_thread(lambda: m.chain(100_000)) == 99_999
    n = m.Node(1)
    n.next = n
    assert repr(n).startswith("Node(v=1, next=Some(Node(v=1") and "..." in repr(n)
    n.next = None


def test_copies() -> None:
    b = bag(2)
    c = copy.copy(b)
    b.add(3)
    assert len(c.all()) == 2 and len(b.all()) == 3
    d = pickle.loads(pickle.dumps(b))
    assert [x.v for x in d.all()] == [1, 2, 3] and type(d) is m.Bag
    assert copy.deepcopy(m.Cls(1, 2)).self_ == 2
    assert pickle.loads(pickle.dumps(m.number)) is m.number

    class More(m.Item):
        def __init__(self, v: int, w: int) -> None:
            super().__init__(v)
            self.w = w

    x = copy.copy(More(1, 2))
    assert (x.v, x.w, type(x)) == (1, 2, More)
    x.v = 5
    assert x.v == 5


def test_names_and_handles() -> None:
    assert m.Cls(cls=3, self_=4).cls == 3
    item = m.Item(1)
    item._handle = bag(1)._handle
    fails(TypeError, "needed Item", repr, item)
    item._handle = 3
    fails((TypeError, ValueError), "", repr, item)
    item._handle = object()
    fails((TypeError, ValueError), "", lambda: item.v)


def test_import_twice() -> None:
    old = m.Item(1)
    del sys.modules["stubborn"]
    import stubborn as again

    assert again.Item is type(old) and again.Bag().all() == []
    sys.modules["stubborn"] = m
    for _ in range(2):
        try:
            import broken  # noqa: F401
        except IndexError as e:
            assert "5" in str(e)
        else:
            raise AssertionError("it was imported")


def test_pools() -> None:
    """Another process gets the function by its name."""
    context = multiprocessing.get_context("spawn")
    with context.Pool(1) as pool:
        assert pool.starmap(m.number, [(1.0, 2), (3.0, 4)]) == [3.0, 7.0]


if __name__ == "__main__":
    sys.exit(main_of(globals()))
