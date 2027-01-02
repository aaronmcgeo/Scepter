"""Uses the modules that were built from shapes.scep and second.scep.

python test_modules.py FOLDER debug|release      (tools/python_test.py starts it)
"""

from __future__ import annotations

import contextlib
import gc
import inspect
import io
import subprocess
import sys
import threading
import weakref

sys.path.insert(0, sys.argv[1])
DEBUG = sys.argv[2] == "debug"

import shapes  # noqa: E402

try:
    import numpy as np
except ImportError:
    np = None
try:
    import torch
except ImportError:
    torch = None


def fails(kind: type[BaseException], text: str, f, *args, **named) -> BaseException:
    """The call must raise this, with this text in it."""
    try:
        r = f(*args, **named)
    except kind as e:
        assert text in str(e), f"{e!r}: no {text!r} in it"
        return e
    raise AssertionError(f"no {kind.__name__}, but {r!r}")


def test_numbers() -> None:
    assert shapes.add(1, 2) == 3
    assert shapes.add(b=5, a=-7) == -2
    assert shapes.small(-128, 255, 0.5, 2**64 - 1) == "-128 255 0.5 18446744073709551615"
    assert shapes.flip(True) is False
    assert shapes.nothing() is None
    assert shapes.to_i8(-128) == -128 and shapes.to_u32(2**32 - 1) == 2**32 - 1
    assert shapes.to_u64(2**63 - 1) == 2**64 - 2 and shapes.add(-1, 0) == -1
    third = shapes.to_f32(1 / 3)
    assert type(third) is float and third != 1 / 3 and abs(third - 1 / 3) < 1e-7
    assert shapes.slow_half(5) == 2.5 and str(shapes.to_f32(-0.0)) == "-0.0"
    fails(TypeError, "argument 'a': needed int, found str", shapes.add, "1", 2)
    fails(TypeError, "argument 'b': needed int, found float", shapes.add, 1, 2.0)
    fails(OverflowError, "argument 'a': 128 does not fit into i8", shapes.small, 128, 0, 0, 0)
    fails(OverflowError, "argument 'b': -1 does not fit into u8", shapes.small, 0, -1, 0, 0)
    fails(OverflowError, "does not fit into i64", shapes.add, 2**63, 0)
    fails(OverflowError, "does not fit into u64", shapes.small, 0, 0, 0, 2**64)
    fails(TypeError, "argument 'c': needed float, found str", shapes.small, 0, 0, "x", 0)
    fails(TypeError, "argument 'x': needed bool, found int", shapes.flip, 1)


def test_calls() -> None:
    fails(TypeError, "add() takes 2 arguments, and 3 were given", shapes.add, 1, 2, 3)
    fails(TypeError, "add() needs the argument 'b'", shapes.add, 1)
    fails(TypeError, "add() has no argument 'c'", shapes.add, 1, c=2)
    fails(TypeError, "add() got the argument 'a' twice", shapes.add, 1, a=2)
    assert shapes.add.__name__ == "add" and shapes.add.__module__ == "shapes"
    assert shapes.add.__doc__ == "add(a: i64, b: i64) -> i64\n\nAdds two numbers.\nThe second line."
    assert str(inspect.signature(shapes.add)) == "(a, b)"
    assert "Everything that a module can show" in shapes.__doc__
    assert not hasattr(shapes, "private") and not hasattr(shapes, "main")
    assert "add" in shapes.__all__ and "Point" in shapes.__all__


def test_texts() -> None:
    assert shapes.shout("grün 😀") == "grün 😀!"
    assert shapes.shout("a\0b") == "a\0b!"
    fails(TypeError, "needed str, found bytes", shapes.shout, b"x")
    fails(UnicodeEncodeError, "surrogates", shapes.shout, "a\ud800")


def test_containers() -> None:
    assert shapes.scaled([1, 2.0]) == [2.5, 5.0]
    assert shapes.scaled(x for x in (2, 4)) == [5.0, 10.0]
    assert shapes.count(["a", "b", "a"]) == {"a": 2, "b": 1}
    assert shapes.total({"x": [1, 2], "y": [0.5], "z": ()}) == 3.5
    assert shapes.half(None) is None and shapes.half(3) == 1.5
    assert shapes.name_of(1) == "one"
    fails(TypeError, "argument 'words': needed list[str], found str", shapes.count, "abc")
    fails(TypeError, "argument 'xs': needed float, found str", shapes.scaled, [1, "2"])
    fails(TypeError, "needed dict[str, list[f64]], found list", shapes.total, [])

    def broken():
        yield 1.0
        raise KeyError("mine")

    fails(KeyError, "mine", shapes.scaled, broken())


def test_errors() -> None:
    e = fails(ZeroDivisionError, "division by zero", shapes.divide, 1, 0)
    assert isinstance(e, shapes.Error) and isinstance(e, RuntimeError)
    assert e.code == "E0501" and e.file.endswith("shapes.scep") and e.line > 100
    assert type(e).__module__ == "scepter" and type(e).__name__ == "ZeroDivisionError"
    if hasattr(e, "add_note"):
        assert "return a // b" in e.__notes__[0]
    e = fails(IndexError, "the index is 9, but the list has 3 items", shapes.name_of, 9)
    assert e.code == "E0502"
    e = fails(KeyError, "", shapes.lookup, {"a": 1}, "b")
    assert e.code == "E0507" and "'" not in str(e)[:5]
    e = fails(IndexError, "the list has 3 items", shapes.wrong_in_loop, 1000)
    assert e.code == "E0502"
    # And everything goes on.
    assert shapes.divide(7, 2) == 3 and shapes.slow_sum(10) > 0
    e = fails(SystemExit, "", shapes.leave, 7)
    assert e.code == 7
    if DEBUG:
        fails(OverflowError, "does not fit in i64", shapes.add, 2**63 - 1, 1)
        e = fails(RecursionError, "recursion is too deep", shapes.deep, 100_000)
        assert e.code == "E0504"
    assert shapes.deep(100) == 100
    # A recursion without an end is an error: in every build, in every thread, and every time.
    for _ in range(3):
        e = fails(RecursionError, "recursion is too deep", shapes.runaway, 0)
        assert e.code == "E0504" and e.file.endswith("shapes.scep")
    said = []
    small = threading.Thread(
        target=lambda: said.append(fails(RecursionError, "", shapes.runaway, 0))
    )
    small.start()
    small.join()
    assert len(said) == 1
    assert shapes.deep(200) == 200


def test_structs() -> None:
    p = shapes.Point(3.0, 4.0)
    assert (p.x, p.y, p.tags) == (3.0, 4.0, []) and p.length() == 5.0
    assert repr(p).startswith("Point(x=3.0, y=4.0")
    q = shapes.Point(1)
    assert q.y == 1.5
    q.move(1, dy=0.5)
    assert (q.x, q.y) == (2.0, 2.0)
    q.x = 7
    assert q.x == 7.0
    assert q.tag("a") == 1 and q.tag("b") == 2 and q.tags == ["a", "b"]
    fails(TypeError, "argument 'x': needed float, found str", setattr, q, "x", "1")
    fails(TypeError, "Point() needs the argument 'x'", shapes.Point)
    fails(AttributeError, "", lambda: q.nope)
    fails(AttributeError, "", setattr, q, "nope", 1)
    assert not hasattr(q, "_secret") and not hasattr(q, "_hidden")
    line = shapes.Line(p, shapes.Point(5, 0))
    assert isinstance(line.middle(), shapes.Point) and line.middle().x == 4.0
    line.a.x = 11.0
    assert p.x == 11.0, "a struct is one thing, wherever it is"
    fails(TypeError, "argument 'b': needed Point, found int", shapes.Line, p, 3)
    assert shapes.farthest([shapes.Point(1, 1), shapes.Point(9, 9)]).x == 9.0
    assert shapes.farthest([]) is None
    assert shapes.Point.__doc__.endswith("A point in the plane.")
    assert shapes.Point.x.__doc__ == "x: f64\n\nTo the right"
    assert "How far it is" in shapes.Point.length.__doc__
    assert str(inspect.signature(shapes.Point.move)) == "(self, dx, dy)"

    class Named(shapes.Point):
        def __init__(self, x: float, name: str = "n") -> None:
            super().__init__(x)
            self.name = name

    n = Named(3.0)
    assert n.name == "n" and n.length() > 3 and isinstance(n, Named)


def test_callbacks() -> None:
    assert shapes.apply(lambda x: x * 10, 2.0) == 21.0
    assert shapes.show([1, "a"]) == "[1, 'a']"
    assert shapes.map_twice([1, 2, 3]) == [2, 4, 6]
    fails(TypeError, "argument '1': needed int, found str", shapes.map_twice, ["x"])
    # An exception of Python goes through a function of Scepter as it is.
    e = fails(LookupError, "mine", shapes.apply, lambda x: [][0] if x < 0 else raise_it(), 1.0)
    frames = inspect.getinnerframes(e.__traceback__)
    assert type(e) is LookupError and any(f.function == "raise_it" for f in frames)
    # Python in Scepter in Python in Scepter
    assert shapes.apply(lambda x: shapes.apply(lambda y: y + shapes.add(1, 1), x), 1.0) == 5.0
    fails(ZeroDivisionError, "division by zero", shapes.apply, lambda x: shapes.divide(1, 0), 1.0)


def raise_it() -> float:
    raise LookupError("mine")


def test_output() -> None:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        shapes.say("ä")
        print("Python")
        shapes.say("again")
    assert out.getvalue() == "Scepter: ä\nPython\nScepter: again\n"


def test_numpy() -> None:
    x = np.random.default_rng(1).random((50, 3), dtype="float32")
    want = ((x[:, None, :] - x[None, :, :]) ** 2).sum(2)
    assert np.allclose(shapes.distances(x), want, atol=1e-5)
    # In and out without a copy
    y = shapes.same(x)
    assert np.shares_memory(x, y) and not y.flags.writeable
    # Another kind of number, or gaps between them: a copy
    assert not np.shares_memory(shapes.same(x[:, :2]), x)
    assert shapes.same(np.arange(3)).dtype == np.float32
    # Nobody writes into the memory of somebody else.
    z = np.zeros(4, dtype="float32")
    assert shapes.fill(z, 5.0)[0] == 5.0 and z[0] == 0.0
    # What the function has made belongs to Python.
    o = shapes.ones(5)
    assert o.flags.writeable and o.dtype == np.float32
    o += 1
    assert o.tolist() == [2.0] * 5
    assert shapes.first_row([[1, 2, 3], [4, 5, 6]]).tolist() == [1.0, 2.0, 3.0]
    assert shapes.add_all(np.array([2**40, 1])) == 2**40 + 1
    e = fails(ValueError, "needed [?, 3], found [2, 2]", shapes.first_row, np.ones((2, 2)))
    assert e.code == "E0511"
    fails(TypeError, "argument 'x'", shapes.same, "text")
    fails(TypeError, "argument 'x'", shapes.same, np.array(["a"]))


def test_who_keeps_what() -> None:
    x = np.ones(1000, dtype="float32")
    w = weakref.ref(x)
    y = shapes.same(x)
    del x
    gc.collect()
    assert w() is not None and y.sum() == 1000, "the result still needs it"
    del y
    gc.collect()
    assert w() is None, "nobody needs it"


def test_torch() -> None:
    t = torch.arange(6, dtype=torch.float32).reshape(2, 3)
    assert np.shares_memory(shapes.same(t), t.numpy())
    assert np.allclose(shapes.distances(t), torch.cdist(t, t).numpy() ** 2, atol=1e-4)
    t.requires_grad = True
    assert shapes.same(t).sum() == 15.0


def test_threads() -> None:
    """The lock of Python is free while Scepter works, and threads of Python can all call it."""
    steps = []
    done = threading.Event()

    def count() -> None:
        while not done.is_set():
            steps.append(1)

    other = threading.Thread(target=count)
    other.start()
    before = len(steps)
    shapes.slow_sum(20_000_000 if not DEBUG else 400_000)
    during = len(steps) - before
    done.set()
    other.join()
    assert during > 1000, f"the other thread made {during} steps"

    want = shapes.slow_sum(500)
    wrong = []

    def work() -> None:
        for i in range(200):
            p = shapes.Point(i, 0)
            p.tag("x")
            if shapes.slow_sum(500) != want or p.length() != i or shapes.count(["a"]) != {"a": 1}:
                wrong.append(i)
            if shapes.apply(lambda x: shapes.apply(lambda y: y, x), 1.0) != 3.0:
                wrong.append(-i)

    threads = [threading.Thread(target=work) for _ in range(6)]
    for t in threads:
        t.start()
    for t in threads:
        t.join(120)
        assert not t.is_alive(), "threads wait for each other"
    assert not wrong

    # One thread waits in Python for another one that needs the module too.
    def waits(x: float) -> float:
        out = []
        t = threading.Thread(target=lambda: out.append(shapes.add(1, 2)))
        t.start()
        t.join(60)
        return out[0]

    assert shapes.apply(waits, 0.0) == 4.0
    # A function in another thread than the one that has given it to Python
    assert run_in_thread(lambda: shapes.map_twice([4])) == [8]
    e = run_in_thread(lambda: fails(IndexError, "3 items", shapes.wrong_in_loop, 500))
    assert e.code == "E0502"


def run_in_thread(f):
    out = []
    t = threading.Thread(target=lambda: out.append(f()))
    t.start()
    t.join(120)
    return out[0]


def test_destructor_that_waits() -> None:
    """One thread waits in `__del__` while something is being freed, and others use the module."""
    inside, go = threading.Event(), threading.Event()

    class Slow:
        def __del__(self) -> None:
            inside.set()
            go.wait(60)

    live = shapes.__scepter_live__()
    t = threading.Thread(target=lambda: shapes.end_inside(Slow))
    t.start()
    assert inside.wait(60)
    before = shapes.__scepter_live__()
    for _ in range(3):
        assert shapes.churn(30_000) == 450_015_000
        assert shapes.churn_in_threads(64) == 64 * 44_850
    after = shapes.__scepter_live__()
    go.set()
    t.join(60)
    assert after == before, f"{after - before} objects wait for the other thread"
    assert not t.is_alive() and shapes.__scepter_live__() == live


def test_nothing_is_left() -> None:
    def everything() -> None:
        shapes.scaled([1.0] * 10)
        shapes.count(["a", "b"])
        shapes.total({"x": [1.0]})
        p = shapes.Point(1.0, tags=["a", "b"])
        shapes.Line(p, p).middle()
        shapes.farthest([p])
        p.tags = ["c"]
        repr(p)
        shapes.apply(lambda x: x, 1.0)
        shapes.map_twice([1])
        # Arguments that are wrong, after others that were converted
        for bad in (lambda: shapes.small(1, 2, "x", 3), lambda: shapes.scaled([1, 2, "x"]),
                    lambda: shapes.Line(p, 3), lambda: shapes.total({"a": [1], "b": ["x"]}),
                    lambda: setattr(p, "tags", 1), lambda: shapes.shout(3)):  # fmt: skip
            with contextlib.suppress(TypeError):
                bad()
        if np is not None:
            shapes.distances(shapes.same(np.ones((4, 2), dtype="float32")))
            shapes.fill(np.ones(3), 1.0)
            with contextlib.suppress(ValueError):
                shapes.first_row(np.ones((2, 2)))
            with contextlib.suppress(TypeError):
                shapes.same(np.array(["a"]))

    everything()
    gc.collect()
    objects, refs = shapes.__scepter_live__(), len(gc.get_objects())
    for _ in range(300):
        everything()
    gc.collect()
    assert shapes.__scepter_live__() == objects, (
        f"{shapes.__scepter_live__() - objects} objects of Scepter are left"
    )
    assert len(gc.get_objects()) - refs < 50


def live() -> int:
    gc.collect()
    return shapes.__scepter_live__()


def test_nothing_is_left_after_errors() -> None:
    """What a function had in the moment of an error is freed."""

    def errors() -> None:
        fails(IndexError, "", shapes.fail_with_all, 3, "x")
        fails(ZeroDivisionError, "", shapes.divide, 1, 0)
        fails(IndexError, "", shapes.wrong_in_loop, 1000)
        fails(ValueError, "", shapes.apply, lambda x: int("no"), 1.0)
        fails(RecursionError, "", shapes.runaway, 0)
        fails(KeyError, "", shapes.lookup, {"a key": 1}, "another key")
        for path in ("no such file.safetensors", __file__):
            fails(shapes.Error, "", shapes.load_wrong, path)

    errors()
    before = live()
    for _ in range(20):
        errors()
    assert live() == before, f"{live() - before} objects of Scepter are left"


def test_errors_keep_what_is_in_use() -> None:
    """What was put somewhere before the error stays, with everything that belongs to it."""
    before = live()
    p = shapes.Point(1.0, tags=["a"])
    for name in ("x", "yy"):
        fails(IndexError, "", shapes.keep_and_fail, name, p)
        shapes.slow_sum(1000)  # what was freed by mistake is used again here
        fails(IndexError, "", shapes.fail_with_all, 5, "z")
    want = "".join(f"second {n} < first {n} < second {n}; " for n in ("x", "yy"))
    want += "".join(f"{n}? of the table {n} > first {n}; " for n in ("x", "yy"))
    assert shapes.kept() == want, shapes.kept()
    assert p.tags == ["a", "tag x", "tag yy"], p.tags
    shapes.forget()
    del p
    assert live() == before, f"{live() - before} objects of Scepter are left"


def test_errors_while_something_is_freed() -> None:
    """`__del__` of an object that a failed call had calls the module, and that fails too."""
    before, ended = live(), []

    class Nasty:
        def __del__(self) -> None:
            fails(IndexError, "", shapes.fail_with_all, 3, "inside")
            shapes.churn(100)
            ended.append(1)

    for _ in range(20):
        fails(IndexError, "", shapes.hold_and_fail, Nasty)
    fails(ZeroDivisionError, "", shapes.divide, 1, 0)
    assert len(ended) == 20 and live() == before, (len(ended), live() - before)


def test_rings_are_collected_anywhere() -> None:
    before = live()
    for n in (25_000, 30_001, 35_002):
        assert shapes.texts_and_rings("abc", n) == 3 * n
    assert live() == before


def test_texts_grow_in_threads() -> None:
    before = live()
    for _ in range(5):
        assert shapes.grow_in_threads(16) == 16 * 6001
        fails(IndexError, "", shapes.fail_with_all, 3, "x")
    assert live() == before


def test_errors_and_objects_of_python() -> None:
    """Python has got an object from a function that fails afterwards."""
    before = live()
    got: list[object] = []
    fails(IndexError, "", shapes.hand_over_and_fail, lambda *a: got.extend(a), "me")
    fails(IndexError, "", shapes.fail_with_all, 5, "z")
    again = [shapes.fill(np.zeros(3, dtype="float32"), 9.0) for _ in range(5)] if np else []
    assert got[0] == "me.", got
    assert [float(v) for v in got[1]] == [2.0, 2.0, 2.0], got
    # In a call that Python makes while another one runs: that one still has its things.
    seen: list[object] = []

    def inner(x: float) -> float:
        fails(IndexError, "", shapes.fail_with_all, 7, "inner")
        shapes.churn(1000)
        seen.append(x)
        return x + 1.0

    assert shapes.apply(inner, 1.0) == 3.0 and seen == [1.0]
    fails(IndexError, "", shapes.hand_over_and_fail, lambda *a: inner(1.0), "me")

    # Another thread takes something that a call has made, and then that call fails.
    taken, go, result = threading.Event(), threading.Event(), []

    def wait() -> None:
        taken.set()
        go.wait(60)

    thief = threading.Thread(target=lambda: result.append(shapes.take_and_call(wait)))

    def let_it_take() -> None:
        thief.start()
        assert taken.wait(60)

    fails(IndexError, "", shapes.keep_call_and_fail, "q", let_it_take)
    shapes.churn(1000)
    fails(IndexError, "", shapes.fail_with_all, 5, "z")
    go.set()
    thief.join()
    assert result == ["first q, second q"], result

    # Many at once
    def often() -> None:
        for i in range(50):
            fails(IndexError, "", shapes.fail_with_all, i, "t")

    threads = [threading.Thread(target=often) for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    got.clear()
    again.clear()
    assert live() == before, f"{live() - before} objects of Scepter are left"


class Closed(io.StringIO):
    def write(self, text: str) -> int:
        raise OSError("closed")


def interrupt(*args: object) -> None:
    raise KeyboardInterrupt("stop")


def test_two_modules() -> None:
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        import second
    assert out.getvalue() == "importing second\n" and second.counted() == 10
    assert second.through(1) == 2 and second.taken() == ["in", "in", "out", "out"]
    fails(IndexError, "2 items", second.through, 5)
    assert second.taken() == ["in", "in", "out", "out"]
    assert type(fails(LookupError, "mine", second.through_python, raise_it)) is LookupError
    assert second.taken() == ["in", "out"]

    fails(ZeroDivisionError, "zero", second.first_error, 0)
    fails(ZeroDivisionError, "zero", second.python_second, 0)
    assert fails(SystemExit, "9", second.exit_first, 0).code == 9
    fails(IndexError, "1 items", second.exit_first, 7)
    for _ in range(100):
        fails(IndexError, "3 items", second.endless, 5)
    assert second.taken() == ["in", "out"] * 100
    assert second.caught("1", print) == "2" and second.taken() == ["in", "out"]
    assert second.caught("x", print).startswith("ValueError: invalid literal")
    assert second.taken() == ["in", "out"]
    # A function of the module that Python calls from there: its exception comes through Python.
    assert second.caught("1", lambda n: second.pick("x")).startswith("TypeError")
    assert (
        second.caught("1", lambda n: second.caught("y", print) and raise_it())
        == "LookupError: mine"
    )
    fails(IndexError, "the index is 7", second.caught, "7", print)
    fails(SystemExit, "4", second.caught, "1", lambda n: sys.exit(4))
    assert second.caught("x", print).startswith("ValueError") and second.caught(0, print) == "1"
    second.taken()
    # Nothing stops Ctrl+C, and the text of `sys.exit` belongs to whoever ends.
    fails(KeyboardInterrupt, "stop", second.caught, "1", interrupt)
    fails(KeyboardInterrupt, "stop", second.attempted, interrupt)
    assert second.attempted(raise_it) == "LookupError"
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        fails(SystemExit, "bye", second.caught, "1", lambda n: sys.exit("bye"))
        fails(SystemExit, "bye", second.attempted, lambda: sys.exit("bye"))
    assert err.getvalue() == ""
    # What cannot be printed is caught where it was printed, and not later.
    with contextlib.redirect_stdout(Closed()):
        for how in (0, 1, 2):
            assert second.printed("x", how) == "OSError"
        assert second.caught("1", lambda n: None) == "2"
    second.taken()
    fails(ZeroDivisionError, "zero", second.error_in_try, 0)
    assert second.taken() == ["3", "1"]
    assert second.error_in_try(1) == 0 and second.taken() == ["3", "1", "ValueError"]
    assert second.greet("you") == "hello, you"
    assert issubclass(second.Error, RuntimeError) and second.Error is shapes.Error
    fails(IndexError, "2 items", second.pick, 5)
    assert shapes.add(1, 1) == 2
    # Imported again
    del sys.modules["second"]
    import second as again

    assert again.greet("me") == "hello, me"


def test_exit_code() -> None:
    """What ends in an error ends as Python wants it, and nothing crashes at the end."""
    code = (
        f"import sys; sys.path.insert(0, {sys.argv[1]!r}); import shapes\n"
        "keep = shapes.Point(1.0)\n"
        "shapes.keep = [keep, shapes.scaled]\n"
        "shapes.say('out')\n"
    )
    for last, want in (("", 0), ("shapes.leave(3)", 3), ("shapes.divide(1, 0)", 1)):
        r = subprocess.run([sys.executable, "-c", code + last], capture_output=True, text=True)
        assert (r.returncode, r.stdout) == (want, "Scepter: out\n"), r
        assert ("scepter.ZeroDivisionError: division by zero" in r.stderr) == (want == 1), r.stderr


def test_fork() -> None:
    import multiprocessing

    if "fork" not in multiprocessing.get_all_start_methods() or sys.platform == "darwin":
        return
    want = shapes.slow_sum(1000)
    with multiprocessing.get_context("fork").Pool(2) as pool:
        assert pool.map(shapes.slow_sum, [1000] * 4) == [want] * 4


def main_of(tests: dict[str, object]) -> int:
    failed = 0
    for name, test in list(tests.items()):
        if not name.startswith("test_") or not callable(test):
            continue
        needs_numpy = name in ("test_numpy", "test_who_keeps_what")
        if (np is None and needs_numpy) or (torch is None and name == "test_torch"):
            print(f"  skipped: {name}")
            continue
        try:
            test()
        except BaseException as e:
            import traceback

            traceback.print_exception(e)
            print(f"  FAILED: {name}", flush=True)
            failed += 1
    return failed


if __name__ == "__main__":
    sys.exit(main_of(globals()))
