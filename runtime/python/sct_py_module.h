/* sct_py_module.h: what is different in a module for Python (scepter build --python-module, docs/python-modules.md).
 *
 * A part of sct_py.c, which includes it twice: here are the lock and what happens after an error, and in the second half
 * the functions that Python sees.
 *
 * Two locks. The one of Python (the GIL) belongs to whoever calls Python, and is given back while a function of the module runs.
 * That lets other threads of Python run, and they may call the module too. So the module has a lock of its own, `own`: one thread
 * at a time runs code of Scepter in it. Two rules keep them from waiting for each other for ever:
 *   - nobody waits for the lock of Python with `own` in the hand,
 *   - and `own` is given back around every operation of Python, because that may run anything: also a function of this module,
 *     in another thread that this one waits for. */
#ifndef SCT_PY_EXPORTS

/* A call from Python into the module, as long as it lasts. Calls can be inside of each other. */
typedef struct session {
    bool can_jump; /* the function runs */
    int withs;     /* `with` blocks that were open before */
    void *thread;  /* what Python knows about this thread, while its lock is given back */
    bool gil;      /* do we have the lock of Python? */
    int held;     /* sct_py_begin */
    bool took;    /* did that take the lock? */
    int64_t depth;
    uintptr_t stack_low; /* sct_stack_low */
    void *frees;  /* what is being freed, while somebody else has `own` */
    bool failed;  /* an error has left its functions in the middle */
    sct_call call; /* the objects that it has made */
    keeper *over; /* what Python does not need any more */
    PyObject *kind, *value, *trace; /* the first exception, or NULL */
    int64_t catching; /* how many `try` blocks we are in */
    PyObject *waits;  /* the exception that has not been caught yet */
    PyObject *const *args; /* the arguments, if they came one after the other */
    int64_t whole;         /* the result, if it is a number */
    double real;
    struct {
        bool there, is_exit;
        int exit; /* its code */
        sct_loc loc;
        char code[12], title[200], label[400];
    } error;      /* the error of Scepter that ended the function */
    /* From `error.code` on, nothing is cleared at the beginning (`begin`): most calls need none of it. */
    sct_jump at;  /* where an error in the function goes */
    sct_jump out; /* where an error of Scepter goes that comes before or after it */
} session;

static void begin(session *s, int64_t depth) {
    memset(s, 0, offsetof(session, error.code));
    s->gil = true;
    s->depth = depth;
    s->stack_low = UINTPTR_MAX;
}

static session *now = NULL; /* that of whoever has `own` */

#ifdef _WIN32
static SRWLOCK own = SRWLOCK_INIT;
static void own_lock(void) { AcquireSRWLockExclusive(&own); }
static bool own_try(void) { return TryAcquireSRWLockExclusive(&own) != 0; }
static void own_unlock(void) { ReleaseSRWLockExclusive(&own); }
#else
static pthread_mutex_t own = PTHREAD_MUTEX_INITIALIZER;
static void own_lock(void) { pthread_mutex_lock(&own); }
static bool own_try(void) { return pthread_mutex_trylock(&own) == 0; }
static void own_unlock(void) { pthread_mutex_unlock(&own); }
#endif

/* Both locks, for somebody who has that of Python: without it while waiting, so that the others can go on. */
static void own_both(void) {
    while (!own_try()) {
        void *thread = py.PyEval_SaveThread();
        own_lock();
        own_unlock();
        py.PyEval_RestoreThread(thread);
    }
}

static session *leave(void) {
    session *s = now;
    s->depth = sct_depth;
    s->stack_low = sct_stack_low;
    s->frees = sct_other_frees(NULL);
    sct_call_enter(NULL);
    now = NULL;
    own_unlock();
    return s;
}

static void enter(session *s) {
    now = s;
    sct_depth = s->depth;
    sct_stack_low = s->stack_low;
    sct_other_frees(s->frees);
    sct_call_enter(&s->call);
}

/* Tensors that Python had, and which nobody there needs now. */
static void end_waiting(void) {
    while (now->over != NULL) {
        keeper *k = now->over;
        now->over = k->next;
        k->end(k->what);
        free(k);
    }
}

sct_py_lock sct_py_hold(const sct_loc *loc) {
    (void)loc;
    session *s = leave();
    const sct_py_lock lock = {s->gil ? -1 : 0, s};
    if (!s->gil) {
        py.PyEval_RestoreThread(s->thread);
        s->gil = true;
    }
    /* The list belongs to whoever has the lock of Python. */
    keeper **last = &s->over;
    while (*last != NULL) last = &(*last)->next;
    *last = waiting;
    waiting = NULL;
    if (atomic_load_explicit(&dropped_first, memory_order_relaxed) != NULL) end_dropped();
    return lock;
}

void sct_py_let_go(sct_py_lock lock) {
    session *s = (session *)lock.session;
    if (lock.state == 0) {
        s->thread = py.PyEval_SaveThread();
        s->gil = false;
        own_lock();
    } else {
        own_both();
    }
    enter(s);
    end_waiting();
}

/* In the middle of an operation of Python: something is made for the call that waits for it. That can also free objects, among them some
 * of Python, and it can fail; so it is as if the call went on for this moment. */
void sct_py_own(sct_py_lock lock) {
    own_both();
    enter((session *)lock.session);
}
void sct_py_disown(void) { leave(); }

void sct_py_begin(const sct_loc *loc) {
    (void)loc;
    if (now->held++ > 0) return;
    now->took = !now->gil;
    if (now->gil) return;
    session *s = leave();
    py.PyEval_RestoreThread(s->thread);
    s->gil = true;
    own_both();
    enter(s);
}

void sct_py_end(void) {
    if (--now->held > 0 || !now->took) return;
    now->thread = py.PyEval_SaveThread();
    now->gil = false;
}

void sct_py_drop_reference(void *o) {
    if (sct_par_active) {
        /* In a thread of `par for`. The caller waits for all of them, and drops it later. */
        dropped *d = (dropped *)sct_xrealloc(NULL, sizeof *d);
        d->o = (PyObject *)o;
        d->next = atomic_load(&dropped_first);
        while (!atomic_compare_exchange_weak(&dropped_first, &d->next, d)) {}
        return;
    }
    const sct_py_lock lock = sct_py_hold(&nowhere);
    py.Py_DecRef((PyObject *)o);
    sct_py_let_go(lock);
}

/* Before the way out: `__exit__` of the `with` blocks in this call. The first exception counts. */
static void close_blocks(session *s) {
    s->catching = 0; /* no `try` catches anything any more */
    if (s->waits != NULL) {
        PyObject *o = s->waits;
        s->waits = NULL;
        sct_py_drop_reference(o);
    }
    if (sct_with_open() > s->withs) sct_with_close(s->withs);
}

/* Not an error in `__exit__` while another one is on its way out: that one is the reason. After an `exit` it does count. */
static bool first_one(session *s) {
    if (s->error.there && s->error.is_exit) s->error.there = false;
    return !s->error.there && s->kind == NULL;
}

/* An exception in an operation of Python. It ends the function, or, while arguments are converted, is kept for the end. */
static SCT_COLD void fail(sct_py_lock lock, const sct_loc *loc) {
    session *s = (session *)lock.session;
    if (s->catching > 0 && keep(&s->waits, loc)) return;
    if (first_one(s)) py.PyErr_Fetch(&s->kind, &s->value, &s->trace);
    else py.PyErr_Clear();
    if (!s->can_jump) return;
    own_both();
    enter(s);
    close_blocks(s);
    SCT_LONGJMP(s->at);
}

/* An error of Scepter: scepter_rt.c calls this before it would end the process. */
static void on_error(const char *code, const char *title, const sct_loc *loc, const char *label) {
    session *s = now;
    if (s == NULL) return;
    if (first_one(s)) {
        s->error.there = true;
        s->error.is_exit = false;
        snprintf(s->error.code, sizeof s->error.code, "%s", code);
        snprintf(s->error.title, sizeof s->error.title, "%s", title);
        snprintf(s->error.label, sizeof s->error.label, "%s", label != NULL ? label : "");
        s->error.loc = loc != NULL ? *loc : nowhere;
    }
    if (s->can_jump) {
        close_blocks(s);
        SCT_LONGJMP(s->at);
    }
    SCT_LONGJMP(s->out);
}

static void on_exit_(int code) {
    session *s = now;
    if (s == NULL) return;
    if (!s->error.there && s->kind == NULL) {
        s->error.there = s->error.is_exit = true;
        s->error.exit = code;
    }
    if (s->can_jump) {
        close_blocks(s);
        SCT_LONGJMP(s->at);
    }
    SCT_LONGJMP(s->out);
}

/* Python does not need something any more: end it now, if nobody is in the module, and otherwise soon. */
static void end_now(void) {
    if (!own_try()) return;
    session s;
    begin(&s, 1);
    sct_call_begin(&s.call);
    enter(&s);
    s.over = waiting;
    waiting = NULL;
    end_waiting();
    sct_call_enter(NULL);
    sct_call_end(&s.call, false);
    leave();
}

#else /* the second half */

static PyObject *of_bridge(const char *name) { return py.PyDict_GetItemString(bridge, name); }

/* Calls a function of the bridge and takes the references `args`. NULL after an exception. */
static PyObject *ask_bridge(const char *name, void *const *args, int n) {
    PyObject *t = (PyObject *)sct_py_new_tuple(args, n), *r = py.PyObject_Call(of_bridge(name), t, NULL);
    py.Py_DecRef(t);
    return r;
}

static const char BRIDGE_MODULE[] =
    "def _exit(code):\n"
    "    raise SystemExit(code)\n"
    "def _write(text, error):\n"
    "    out = sys.stderr if error else sys.stdout\n"
    "    if out is not None:\n"
    "        out.write(text)\n"
    /* One class for all modules: `scepter.Error`, and one below it for each kind that Python has an exception for. */
    "def _errors():\n"
    "    import types\n"
    "    m = sys.modules.get('scepter')\n"
    "    if m is not None and hasattr(m, 'Error'):\n"
    "        return m\n"
    "    all = types.ModuleType('scepter', 'The errors of modules that were made with Scepter.')\n"
    "    class Error(RuntimeError):\n"
    "        '''An error in a function of Scepter: `code` (E0502), `file` and `line`.'''\n"
    "        code = file = line = None\n"
    "        def __str__(self):\n"
    "            return str(self.args[0]) if self.args else ''\n"
    "    Error.__module__, Error.__qualname__, all.Error = 'scepter', 'Error', Error\n"
    "    for base in (ZeroDivisionError, IndexError, KeyError, OverflowError, RecursionError, ValueError, MemoryError):\n"
    "        name = base.__name__\n"
    "        setattr(all, name, type(name, (Error, base), {'__module__': 'scepter'}))\n"
    "    if m is None:\n"
    "        sys.modules['scepter'] = all\n"
    "    return all\n"
    "_KINDS = {'E0501': 'ZeroDivisionError', 'E0502': 'IndexError', 'E0503': 'OverflowError', 'E0504': 'RecursionError',\n"
    "          'E0505': 'ValueError', 'E0507': 'KeyError', 'E0511': 'ValueError', 'memory': 'MemoryError'}\n"
    "def _error(code, title, label, file, line, text):\n"
    "    said = f'{title}: {label}' if label else title\n"
    "    e = getattr(_errors(), _KINDS.get(code, 'Error'))(f'{said} ({file}, line {line})' if line else said)\n"
    "    e.code, e.file, e.line = code, file or None, line or None\n"
    "    if text and hasattr(e, 'add_note'):\n"
    "        e.add_note(f'  {file}:{line}\\n    {text.strip()}')\n"
    "    raise e\n"
    /* Arguments */
    "def _must(name, what, x):\n"
    "    if isinstance(x, str) and what == 'str':\n"
    "        x.encode()\n" /* says what is wrong with it */
    "    raise TypeError(f'argument {name!r}: needed {what}, found {type(x).__name__}')\n"
    "def _range(name, what, x):\n"
    "    raise OverflowError(f'argument {name!r}: {x} does not fit into {what}')\n"
    "def _bool(name, x):\n"
    "    if type(x).__name__ in ('bool_', 'bool'):\n"
    "        return bool(x)\n"
    "    _must(name, 'bool', x)\n"
    "def _items(name, what, x):\n"
    "    if what.startswith('dict'):\n"
    "        if hasattr(x, 'keys') and hasattr(x, '__getitem__'):\n"
    "            return dict(x)\n" /* a copy, also of a Series of pandas: nobody changes it while it is read */
    "        good = False\n"
    "    else:\n"
    "        good = hasattr(x, '__iter__') and not isinstance(x, (str, bytes, dict, set, frozenset))\n"
    "    return x if good else _must(name, what, x)\n"
    "def _tensor(name, x, kind):\n"
    "    if hasattr(x, 'detach'):\n"
    "        x = x.detach().cpu()\n"
    "    try:\n"
    "        if '<i' in kind:\n"
    "            import numpy\n"
    "            x = numpy.asarray(x)\n"
    "            if x.dtype.kind == 'f' and x.size:\n"
    "                raise TypeError(f'needed whole numbers, found an array of {x.dtype}')\n"
    "        return _from_numpy(x, kind)\n"
    "    except (TypeError, ValueError) as e:\n"
    "        raise TypeError(f'argument {name!r}: {e}') from None\n"
    "    except OverflowError as e:\n"
    "        raise OverflowError(f'argument {name!r}: {e}') from None\n"
    /* Structs: a class around the struct itself */
    "_classes = {}\n"
    "def _handle(name, type_, x):\n"
    "    if not isinstance(x, _classes[type_]):\n"
    "        _must(name, type_, x)\n"
    "    return x._handle\n"
    "def _instance(type_, handle):\n"
    "    o = object.__new__(_classes[type_])\n"
    "    o._handle = handle\n"
    "    return o\n"
    "def _method(owner, name, f):\n"
    "    def method(self, /, *args, **named):\n"
    "        return f(self, *args, **named)\n"
    "    method.__name__, method.__qualname__, method.__doc__, method.__wrapped__ = name, f'{owner}.{name}', f.__doc__, f\n"
    "    return method\n"
    "def _class(module, owner, parts):\n"
    "    new = next(f for kind, name, f in parts if kind == 1)\n"
    "    getters = {name: f for kind, name, f in parts if kind == 2}\n"
    "    setters = {name: f for kind, name, f in parts if kind == 3}\n"
    "    def __new__(cls, /, *args, **named):\n"
    "        return new(*args, **named) if cls is made else object.__new__(cls)\n"
    /* A class that is made of this one calls `super().__init__` with the arguments of this one. */
    "    def __init__(self, /, *args, **named):\n"
    "        if type(self) is not made:\n"
    "            self._handle = new(*args, **named)._handle\n"
    /* For copy and pickle: the values of all fields */
    "    def _from_fields(cls, fields):\n"
    "        o = object.__new__(cls)\n"
    "        o._handle = new(*fields)._handle\n"
    "        return o\n"
    "    def __reduce__(self):\n"
    "        fields = tuple(f(self) for f in getters.values())\n"
    "        return made._from_fields, (type(self), fields), getattr(self, '__dict__', None) or None\n"
    "    _from_fields.__module__, _from_fields.__qualname__ = module, f'{owner}._from_fields'\n"
    "    space = {'__slots__': ('_handle', '__weakref__'), '__module__': module, '__doc__': new.__doc__,\n"
    "             '__new__': __new__, '__init__': __init__, '__text_signature__': new.__text_signature__,\n"
    "             '_from_fields': staticmethod(_from_fields), '__reduce__': __reduce__}\n"
    "    for kind, name, f in parts:\n"
    "        if kind == 2 and not name.startswith('_'):\n"
    "            space[name] = property(f, setters[name], doc=f.__doc__)\n"
    "        elif kind == 4:\n"
    "            space[name] = _method(owner, name, f)\n"
    "        elif kind == 5:\n"
    "            space[name] = lambda self, f=f: f(self)\n"
    "    made = type(owner, (), space)\n"
    "    return made\n"
    "def _build(m, all):\n"
    "    parts, names = {}, ['Error']\n"
    "    m.Error = _errors().Error\n"
    "    for kind, owner, name, f in all:\n"
    "        if owner:\n"
    "            parts.setdefault(owner, []).append((kind, name, f))\n"
    "        else:\n"
    "            setattr(m, name, f)\n"
    "            names.append(name)\n"
    "    for owner, its in parts.items():\n"
    "        if owner not in _classes:\n" /* the module can be imported again, and objects of it may still be there */
    "            _classes[owner] = _class(m.__name__, owner, its)\n"
    "        setattr(m, owner, _classes[owner])\n"
    "        names.append(owner)\n"
    "    m.__all__ = names\n";

/* ---- arguments ---- */

/* `arguments` is a tuple, and it is not needed when the arguments of the call are just what the function takes. */
static PyObject *argument(sct_py arguments, int64_t i) {
    return now->args != NULL ? now->args[i] : py.PyTuple_GetItem(ref(arguments), (ptrdiff_t)i);
}

sct_py sct_py_argument(sct_py arguments, int64_t i, const sct_loc *loc) {
    (void)loc;
    PyObject *o = argument(arguments, i);
    if (o == NULL) o = none;
    py.Py_IncRef(o);
    return sct_py_wrap(o);
}

/* An object that somebody else keeps alive */
static const sct_type borrowed_type = {"py", NULL, NULL SCT_EACH(NULL)};

sct_py sct_py_peek(sct_py arguments, int64_t i, const sct_loc *loc) {
    (void)loc;
    PyObject *o = argument(arguments, i);
    sct_py r = sct_py_wrap(o != NULL ? o : none);
    r->hdr.type = &borrowed_type;
    return r;
}

bool sct_py_given(sct_py arguments, int64_t i, const sct_loc *loc) {
    (void)loc;
    return argument(arguments, i) != NULL;
}

/* A result that is a number goes from the function to its wrapper like this. */
void sct_py_keep_int(int64_t v, const sct_loc *loc) {
    (void)loc;
    now->whole = v;
}
int64_t sct_py_kept_int(const sct_loc *loc) {
    (void)loc;
    return now->whole;
}
void sct_py_keep_float(double v, const sct_loc *loc) {
    (void)loc;
    now->real = v;
}
double sct_py_kept_float(const sct_loc *loc) {
    (void)loc;
    return now->real;
}

bool sct_py_wrong(const sct_loc *loc) {
    (void)loc;
    return now->kind != NULL;
}

/* TypeError or OverflowError: what is needed, and what is there. */
static void complain(const char *how, sct_str name, const char *what, PyObject *o, sct_py_lock lock, const sct_loc *loc) {
    PyObject *e = py.PyErr_Occurred();
    /* An exception that has nothing to do with the type: Ctrl+C, or one in `__index__` */
    const bool other = e != NULL && !py.PyErr_GivenExceptionMatches(e, of_bridge("TypeError")) &&
                       !(strcmp(how, "_range") == 0 && py.PyErr_GivenExceptionMatches(e, of_bridge("OverflowError")));
    if (other) {
        fail(lock, loc);
        return;
    }
    py.PyErr_Clear();
    py.Py_IncRef(o);
    void *args[3] = {new_text(name), sct_py_new_text(what), o};
    ask_bridge(how, args, 3);
    fail(lock, loc);
}

static PyObject *yes = NULL, *no = NULL, *int_type = NULL, *float_type = NULL;

/* Is it exactly an `int`, or a `float`? Then nothing of Python runs when its number is read. */
static bool is_exactly(sct_py o, PyObject *type) {
    PyObject *t = py.PyObject_Type(ref(o));
    py.Py_DecRef(t); /* the object still has it */
    return t == type && now->gil;
}

int64_t sct_py_arg_int(sct_py o, sct_str name, int64_t bits, const sct_loc *loc) {
    static const char *const names[] = {"i8", "i16", "i32", "i64"};
    const char *type = names[bits == 8 ? 0 : bits == 16 ? 1 : bits == 32 ? 2 : 3];
    if (bits == 64 && is_exactly(o, int_type)) {
        const long long quick = py.PyLong_AsLongLong(ref(o));
        if (quick != -1) return (int64_t)quick;
        py.PyErr_Clear(); /* it may be -1, or too large: see below */
    }
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *n = py.PyNumber_Index(ref(o));
    long long v = 0;
    if (n == NULL) {
        complain("_must", name, "int", ref(o), lock, loc);
    } else {
        v = py.PyLong_AsLongLong(n);
        const long long most = bits == 64 ? INT64_MAX : ((int64_t)1 << (bits - 1)) - 1;
        if ((v == -1 && py.PyErr_Occurred() != NULL) || v > most || v < -most - 1) {
            complain("_range", name, type, n, lock, loc);
            v = 0;
        }
        py.Py_DecRef(n);
    }
    sct_py_let_go(lock);
    return (int64_t)v;
}

uint64_t sct_py_arg_uint(sct_py o, sct_str name, int64_t bits, const sct_loc *loc) {
    static const char *const names[] = {"u8", "u16", "u32", "u64"};
    const char *type = names[bits == 8 ? 0 : bits == 16 ? 1 : bits == 32 ? 2 : 3];
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *n = py.PyNumber_Index(ref(o));
    unsigned long long v = 0;
    if (n == NULL) {
        complain("_must", name, "int", ref(o), lock, loc);
    } else {
        v = py.PyLong_AsUnsignedLongLong(n);
        if ((v == (unsigned long long)-1 && py.PyErr_Occurred() != NULL) || (bits < 64 && v >> bits != 0)) {
            complain("_range", name, type, n, lock, loc);
            v = 0;
        }
        py.Py_DecRef(n);
    }
    sct_py_let_go(lock);
    return (uint64_t)v;
}

double sct_py_arg_float(sct_py o, sct_str name, const sct_loc *loc) {
    if (is_exactly(o, float_type)) return py.PyFloat_AsDouble(ref(o));
    const sct_py_lock lock = sct_py_hold(loc);
    double v = py.PyFloat_AsDouble(ref(o));
    if (v == -1.0 && py.PyErr_Occurred() != NULL) {
        complain("_must", name, "float", ref(o), lock, loc);
        v = 0;
    }
    sct_py_let_go(lock);
    return v;
}


bool sct_py_arg_bool(sct_py o, sct_str name, const sct_loc *loc) {
    if (ref(o) == yes || ref(o) == no) return ref(o) == yes;
    const sct_py_lock lock = sct_py_hold(loc);
    py.Py_IncRef(ref(o));
    void *args[2] = {new_text(name), ref(o)};
    PyObject *r = ask_bridge("_bool", args, 2);
    const bool v = r == yes;
    if (r == NULL) fail(lock, loc);
    else py.Py_DecRef(r);
    sct_py_let_go(lock);
    return v;
}

sct_str sct_py_arg_str(sct_py o, sct_str name, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    ptrdiff_t n = 0;
    const char *s = py.PyUnicode_AsUTF8AndSize(ref(o), &n);
    sct_str r = SCT_STR("", 0);
    if (s != NULL) r = made_str(s, n, lock);
    else {
        py.PyErr_Clear(); /* `_must` says it better, also for half letters */
        complain("_must", name, "str", ref(o), lock, loc);
    }
    sct_py_let_go(lock);
    return r;
}

sct_py sct_py_arg_items(sct_py o, sct_str name, sct_str what, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    py.Py_IncRef(ref(o));
    void *args[3] = {new_text(name), new_text(what), ref(o)};
    PyObject *r = ask_bridge("_items", args, 3);
    if (r == NULL) {
        fail(lock, loc);
        r = py.PyTuple_New(0); /* a loop over it does nothing */
    }
    return give(r, lock, loc);
}

/* ---- structs ---- */

static void end_struct(void *o) { sct_drop((sct_obj *)o); }

/* The struct in a handle, if it is one of this type. */
static void *struct_in(PyObject *handle, sct_str type) {
    const keeper *k = handle != NULL ? (const keeper *)py.PyCapsule_GetPointer(handle, KEEPER) : NULL;
    if (k == NULL) return NULL;
    return k->kind != NULL && strlen(k->kind) == (size_t)type.len && memcmp(k->kind, type.ptr, (size_t)type.len) == 0 ? k->what : NULL;
}

/* The class of a struct. The names in a program are constants, so the address of one says which it is. */
static PyObject *class_of(sct_str type) {
    static struct {
        const char *at;
        PyObject *class;
    } known[64];
    const size_t k = ((uintptr_t)type.ptr ^ ((uintptr_t)type.ptr >> 6)) % 64;
    if (known[k].at != type.ptr) {
        PyObject *name = new_text(type);
        known[k].class = py.PyObject_GetItem(of_bridge("_classes"), name); /* they are never given back */
        known[k].at = type.ptr;
        py.Py_DecRef(name);
    }
    return known[k].class;
}

void *sct_py_arg_struct(sct_py o, sct_str name, sct_str type, const sct_loc *loc) {
    if (is_exactly(o, class_of(type))) {
        PyObject *handle = py.PyObject_GetAttr(ref(o), attribute_name(SCT_STR("_handle", 7)));
        void *it = struct_in(handle, type);
        if (handle != NULL) py.Py_DecRef(handle); /* the object still has it */
        if (it != NULL) {
            sct_dup((sct_obj *)it);
            return it;
        }
        py.PyErr_Clear();
    }
    const sct_py_lock lock = sct_py_hold(loc);
    py.Py_IncRef(ref(o));
    void *args[3] = {new_text(name), new_text(type), ref(o)};
    PyObject *handle = ask_bridge("_handle", args, 3);
    void *r = struct_in(handle, type);
    if (r == NULL) {
        py.Py_IncRef(ref(o));
        void *more[3] = {new_text(name), new_text(type), ref(o)};
        if (py.PyErr_Occurred() == NULL) ask_bridge("_must", more, 3);
        fail(lock, loc);
    }
    sct_py_let_go(lock);
    /* `o` still has the handle, so it cannot be gone. */
    if (r != NULL) sct_dup((sct_obj *)r);
    if (handle != NULL) sct_py_drop_reference(handle);
    return r;
}

sct_py sct_py_from_struct(void *object, sct_str type, const sct_loc *loc) {
    sct_dup((sct_obj *)object);
    const sct_py_lock lock = sct_py_hold(loc);
    void *handle = sct_py_keeper(object, end_struct);
    ((keeper *)py.PyCapsule_GetPointer((PyObject *)handle, KEEPER))->kind = type.ptr; /* a constant, with a 0 at its end */
    void *args[2] = {new_text(type), handle};
    return give(ask_bridge("_instance", args, 2), lock, loc);
}

/* ---- calls ---- */

/* After an error of Scepter: with the lock of Python, and its exception as that of the call. */
static void take_error(session *s) {
    sct_recovered();
    s->failed = true;
    if (!s->gil) {
        leave();
        py.PyEval_RestoreThread(s->thread);
        s->gil = true;
        own_both();
        enter(s);
    }
    if (!s->error.there) return;
    s->error.there = false;
    const sct_py_lock lock = sct_py_hold(&nowhere);
    if (s->error.is_exit) {
        void *code = sct_py_new_int(s->error.exit);
        ask_bridge("_exit", &code, 1);
    } else {
        const sct_loc *l = &s->error.loc;
        void *args[6] = {sct_py_new_text(s->error.code), sct_py_new_text(s->error.title), sct_py_new_text(s->error.label),
                         sct_py_new_text(l->file),       sct_py_new_int(l->line),         sct_py_new_text(l->text)};
        ask_bridge("_error", args, 6);
    }
    fail(lock, &nowhere);
    sct_py_let_go(lock);
}

/* lo = 1: the function is over in no time (scepter_vizier::short). Then it keeps the lock of Python: to give it back and to take it
 * again costs more than such a function. */
void sct_py_run(sct_par_body body, void *const *env, int64_t lo, int64_t hi) {
    session *const s = now;
    const int64_t depth = sct_depth;
    if (lo == 0) {
        s->thread = py.PyEval_SaveThread();
        s->gil = false;
    }
    volatile bool failed = true;
    if (SCT_SETJMP(s->at) == 0) {
        s->can_jump = true;
        s->withs = sct_with_open();
        body(env, lo, hi);
        failed = false;
    }
    s->can_jump = false;
    if (failed) {
        s->held = 0;
        s->catching = 0;
        sct_depth = depth;
        take_error(s);
    } else if (!s->gil) {
        leave();
        py.PyEval_RestoreThread(s->thread);
        s->gil = true;
        own_both();
        enter(s);
    }
}

#ifdef SCT_RELEASE
static int64_t first_depth(void) { return 1; }
#else
/* The threads of Python have small stacks. So that a recursion that is too deep is still an error and no crash, the counter of calls
 * starts higher there: 2 KB for a call is more than nearly every function of a debug build needs. */
static int64_t first_depth(void) {
    const uintptr_t end = sct_stack_end();
    const int64_t room = end != 0 ? (int64_t)((uintptr_t)__builtin_frame_address(0) - end) : 1 << 20;
    const int64_t calls = room / 2048;
    return calls >= SCT_MAX_DEPTH ? 1 : calls < 50 ? SCT_MAX_DEPTH - 50 : SCT_MAX_DEPTH - calls;
}
#endif

/* PyModuleDef: its layout is a part of the stable ABI. */
typedef struct {
    ptrdiff_t references;
    void *type;
    PyObject *(*init)(void);
    ptrdiff_t index;
    PyObject *copy;
    const char *name, *doc;
    ptrdiff_t size;
    method_def *methods;
    void *slots, *traverse, *clear, *end;
} module_def;

/* A function of the module as Python has it. */
typedef struct {
    method_def def;
    sct_py_export of;
    char name[200];
} function;

static void wrong_call(const char *text) {
    void *what = sct_py_new_text(text);
    py.PyErr_SetObject(of_bridge("TypeError"), (PyObject *)what);
    py.Py_DecRef((PyObject *)what);
}

/* The arguments of a call, each in its place. NULL: they do not fit. */
static PyObject *arrange(const function *f, PyObject *const *args, ptrdiff_t n, PyObject *names) {
    const sct_py_export *x = &f->of;
    const ptrdiff_t named = names != NULL ? py.PyObject_Size(names) : 0;
    char text[500];
    if (n > x->count) {
        snprintf(text, sizeof text, "%s() takes %d argument%s, and %d were given", f->name, x->count, x->count == 1 ? "" : "s", (int)n);
        wrong_call(text);
        return NULL;
    }
    PyObject *all = py.PyTuple_New(x->count);
    for (ptrdiff_t i = 0; i < n; i++) {
        py.Py_IncRef(args[i]);
        py.PyTuple_SetItem(all, i, args[i]);
    }
    text[0] = '\0';
    for (ptrdiff_t k = 0; k < named && text[0] == '\0'; k++) {
        ptrdiff_t len = 0;
        const char *name = py.PyUnicode_AsUTF8AndSize(py.PyTuple_GetItem(names, k), &len);
        int i = 0;
        if (name == NULL) name = "?";
        while (i < x->count && (x->params == NULL || strcmp(x->params[i], name) != 0)) i++;
        if (i == x->count) {
            snprintf(text, sizeof text, "%s() has no argument '%.200s'", f->name, name);
        } else if (py.PyTuple_GetItem(all, i) != NULL) {
            snprintf(text, sizeof text, "%s() got the argument '%.200s' twice", f->name, name);
        } else {
            py.Py_IncRef(args[n + k]);
            py.PyTuple_SetItem(all, i, args[n + k]);
        }
    }
    for (int i = 0; i < x->count && text[0] == '\0'; i++)
        if (py.PyTuple_GetItem(all, i) == NULL && (x->optional == NULL || x->optional[i] != '1')) {
            if (x->params != NULL) snprintf(text, sizeof text, "%s() needs the argument '%.200s'", f->name, x->params[i]);
            else snprintf(text, sizeof text, "%s() takes %d arguments, and %d were given", f->name, x->count, (int)n);
        }
    if (text[0] == '\0') return all;
    wrong_call(text);
    py.Py_DecRef(all);
    return NULL;
}

static PyObject *called(PyObject *self, PyObject *const *args, ptrdiff_t n, PyObject *names) {
    const function *f = *(function **)py.PyModule_GetState(self);
    const bool simple = n == f->of.count && names == NULL;
    PyObject *volatile all = simple ? NULL : arrange(f, args, n, names);
    if (all == NULL && !simple) return NULL;
    session s;
    begin(&s, first_depth());
    if (simple) s.args = args; /* whoever calls keeps them alive */
    own_both();
    sct_call_begin(&s.call);
    enter(&s);
    PyObject *volatile r = NULL;
    if (SCT_SETJMP(s.out) == 0) {
        sct_py arguments = sct_py_wrap(all);
        arguments->hdr.type = &borrowed_type; /* `all` is released below, also after an error, which frees this object */
        sct_py result = f->of.f(arguments);
        r = ref(result);
        if (result->hdr.rc == 1) result->hdr.type = &borrowed_type; /* its reference is for Python */
        else py.Py_IncRef(r);
        sct_drop((sct_obj *)result);
        sct_drop((sct_obj *)arguments);
    } else {
        s.held = 0;
        take_error(&s);
    }
    end_waiting();
    sct_call_enter(NULL);
    sct_call_end(&s.call, s.failed);
    leave();
    if (all != NULL) py.Py_DecRef(all);
    if (s.waits != NULL) py.Py_DecRef(s.waits); /* an error has ended a `try` */
    if (s.kind == NULL) return r;
    if (r != NULL) py.Py_DecRef(r);
    py.PyErr_Restore(s.kind, s.value, s.trace);
    return NULL;
}

/* `self` of a function has to be a module: pickle takes functions apart otherwise, and process pools need that. So every function gets
 * one of its own, which nobody sees; `function` is its state. */
static void end_function(PyObject *m) {
    function **f = (function **)py.PyModule_GetState(m);
    if (f != NULL) free(*f);
}

static PyObject *new_function(const sct_py_export *x, PyObject *module) {
    static module_def of_function = {.references = 1, .name = "scepter.function", .size = sizeof(function *), .end = (void *)end_function};
    function *f = (function *)sct_xrealloc(NULL, sizeof *f);
    f->of = *x;
    snprintf(f->name, sizeof f->name, "%s", x->name);
    if (x->params == NULL) f->of.name = f->name; /* it comes from a text that will not stay */
    /* METH_FASTCALL | METH_KEYWORDS */
    f->def = (method_def){f->of.name, (c_function)(void (*)(void))called, 0x82, x->doc};
    PyObject *self = py.PyModule_Create2(&of_function, 1013);
    if (self == NULL) {
        free(f);
        return NULL;
    }
    *(function **)py.PyModule_GetState(self) = f;
    PyObject *r = py.PyCFunction_NewEx(&f->def, self, module);
    py.Py_DecRef(self);
    return r;
}

/* A function of the module that is given to Python as an argument */
sct_py sct_py_func(sct_py_function f, sct_str name, int64_t count, const sct_loc *loc) {
    char text[200];
    snprintf(text, sizeof text, "%.*s", (int)(name.len < 190 ? name.len : 190), name.ptr);
    const sct_py_export x = {0, "", text, NULL, f, (int)count, NULL, NULL};
    const sct_py_lock lock = sct_py_hold(loc);
    return give(new_function(&x, NULL), lock, loc);
}

/* ---- the module ---- */

/* What `print` writes. Python has a buffer of its own, and in a notebook another place altogether. */
static void on_output(const char *text, size_t n, bool error) {
    if (now == NULL) return;
    const sct_py_lock lock = sct_py_hold(&nowhere);
    void *args[2] = {py.PyUnicode_DecodeUTF8(text, (ptrdiff_t)n, "replace"), sct_py_new_int(error)};
    PyObject *r = ask_bridge("_write", args, 2);
    if (r != NULL) py.Py_DecRef(r);
    else fail(lock, &nowhere);
    sct_py_let_go(lock);
}

/* The functions of the Python that has loaded this module. It is in this process already. */
#ifdef _WIN32
static bool find_functions(void) {
    HMODULE all[1024];
    DWORD bytes = 0;
    if (!EnumProcessModules(GetCurrentProcess(), all, sizeof all, &bytes)) return false;
    for (DWORD i = 0; i < bytes / sizeof *all && i < 1024; i++) {
        /* A free-threaded Python has other objects. */
        if (GetProcAddress(all[i], "PyModule_Create2") == NULL || GetProcAddress(all[i], "_Py_DecRefShared") != NULL) continue;
        bool good = true;
#define FIND(result, name, params)                                                 \
    py.name = (result(*) params)(uintptr_t)GetProcAddress(all[i], #name);          \
    good = good && py.name != NULL;
        FUNCTIONS(FIND)
#undef FIND
        if (good) return true;
    }
    return false;
}

static void *any_symbol(const char *name) {
    HMODULE all[1024];
    DWORD bytes = 0;
    if (!EnumProcessModules(GetCurrentProcess(), all, sizeof all, &bytes)) return NULL;
    for (DWORD i = 0; i < bytes / sizeof *all && i < 1024; i++) {
        void *p = (void *)(uintptr_t)GetProcAddress(all[i], name);
        if (p != NULL) return p;
    }
    return NULL;
}
#else
static void *any_symbol(const char *name) { return dlsym(RTLD_DEFAULT, name); }

static bool find_functions(void) {
    bool good = dlsym(RTLD_DEFAULT, "_Py_DecRefShared") == NULL;
#define FIND(result, name, params)                                  \
    py.name = (result(*) params)(uintptr_t)dlsym(RTLD_DEFAULT, #name); \
    good = good && py.name != NULL;
    FUNCTIONS(FIND)
#undef FIND
    return good;
}
#endif

static bool run_text(const char *text) {
    PyObject *code = py.Py_CompileString(text, "<scepter>", 257 /* a file */);
    PyObject *done = code != NULL ? py.PyEval_EvalCode(code, bridge, bridge) : NULL;
    if (code != NULL) py.Py_DecRef(code);
    if (done != NULL) py.Py_DecRef(done);
    return done != NULL;
}

#ifndef _WIN32
/* After fork() there is only the thread that called it, and it was in Python. */
static void own_after_fork(void) {
    pthread_mutex_init(&own, NULL);
    now = NULL;
}
#endif

static void run_init(void *const *env, int64_t lo, int64_t hi) {
    (void)lo, (void)hi;
    void (*init)(void);
    memcpy(&init, env[0], sizeof init);
    init();
}

/* In a Python that does not have all the functions */
static void raise_import_error(const char *text) {
    void (*set)(PyObject *, const char *) = (void (*)(PyObject *, const char *))(uintptr_t)any_symbol("PyErr_SetString");
    PyObject **kind = (PyObject **)any_symbol("PyExc_ImportError");
    if (set != NULL && kind != NULL) set(*kind, text);
    else fprintf(stderr, "error: %s\n", text);
}

/* How many objects of the program there are, for tests. Rings that nobody needs do not count. */
static PyObject *count_objects(PyObject *self, PyObject *args) {
    (void)self, (void)args;
    session s;
    begin(&s, 1);
    own_both();
    sct_call_begin(&s.call);
    enter(&s);
    sct_collect_cycles();
    end_waiting();
    sct_call_enter(NULL);
    sct_call_end(&s.call, false);
    leave();
    return py.PyLong_FromLongLong((long long)sct_stat_live);
}

void *sct_py_module(const char *name, const char *doc, const sct_py_export *all, int count, void (*init)(void)) {
    static void *interpreter = NULL;
    static module_def def;
    static method_def counter = {"__scepter_live__", count_objects, 4 /* no arguments */, NULL};
    if (state == NOT_YET && !find_functions()) {
        raise_import_error("this module needs Python 3.10 or newer, and not a free-threaded one");
        return NULL;
    }
    if (state != NOT_YET && interpreter != py.PyInterpreterState_Get()) {
        py.PyErr_SetObject(of_bridge("ImportError"), (PyObject *)sct_py_new_text("a module of Scepter works in one interpreter only"));
        return NULL;
    }
    static bool ready = false;
    if (state == NOT_YET) {
        state = RUNNING;
        interpreter = py.PyInterpreterState_Get();
        none = py.Py_BuildValue("");
        yes = py.PyBool_FromLong(1);
        no = py.PyBool_FromLong(0);
        PyObject *builtins = py.PyImport_ImportModule("builtins");
        PyObject *key = py.PyUnicode_DecodeUTF8("__builtins__", 12, NULL);
        bridge = py.PyDict_New();
        py.PyDict_SetItem(bridge, key, builtins);
        if (!run_text(BRIDGE) || !run_text(BRIDGE_MODULE) || !run_text("TypeError, ImportError, OverflowError, int, float = TypeError, ImportError, OverflowError, int, float")) return NULL;
        int_type = of_bridge("int");
        float_type = of_bridge("float");
        caller = of_bridge("_call");
        setter = of_bridge("_set_item");
        sct_on_error = on_error;
        sct_on_exit = on_exit_;
        sct_on_output = on_output;
        sct_module_init();
        sct_each_kept = each_kept;
#ifndef _WIN32
        pthread_atfork(NULL, NULL, own_after_fork);
#endif
        def = (module_def){.references = 1, .name = name, .doc = doc, .size = -1};
    }
    PyObject *m = py.PyModule_Create2(&def, 1013);
    if (m == NULL) return NULL;
    if (!ready && init != NULL) {
        session s;
        begin(&s, first_depth());
        own_both();
        sct_call_begin(&s.call);
        enter(&s);
        void *const env[1] = {&init};
        if (SCT_SETJMP(s.out) == 0) sct_py_run(run_init, env, 0, 1);
        else take_error(&s);
        sct_call_enter(NULL);
        sct_call_end(&s.call, false); /* the module cannot be used after an error */
        leave();
        if (s.kind != NULL) {
            /* The next import begins again. */
            py.PyErr_Restore(s.kind, s.value, s.trace);
            py.Py_DecRef(m);
            return NULL;
        }
    }
    ready = true;
    PyObject *label = (PyObject *)sct_py_new_text(name), *list = py.PyList_New(0);
    for (int i = 0; i < count; i++) {
        void *parts[4] = {sct_py_new_int(all[i].kind), sct_py_new_text(all[i].owner), sct_py_new_text(all[i].name),
                          new_function(&all[i], label)};
        PyObject *t = (PyObject *)sct_py_new_tuple(parts, 4);
        py.PyList_Append(list, t);
        py.Py_DecRef(t);
    }
    py.Py_IncRef(m);
    void *args[2] = {m, list};
    PyObject *done = ask_bridge("_build", args, 2);
    if (done != NULL) {
        py.Py_DecRef(done);
        PyObject *live = py.PyCFunction_NewEx(&counter, NULL, label);
        PyObject *live_name = (PyObject *)sct_py_new_text("__scepter_live__");
        py.PyObject_SetAttr(m, live_name, live);
        py.Py_DecRef(live_name);
        py.Py_DecRef(live);
    }
    py.Py_DecRef(label);
    if (done == NULL) {
        py.Py_DecRef(m);
        return NULL;
    }
    return m;
}
#endif
