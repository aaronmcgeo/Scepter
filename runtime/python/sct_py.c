/* sct_py.c: finding and loading Python, and every operation on its objects (sct_py.h, docs/python.md).
 *
 * Only functions of the stable ABI of Python 3.10 are used, so one Scepter works with every later version. What is easier to say
 * in Python than in C is said in Python, in `BRIDGE` below. */
#if !defined(_WIN32) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* dlfcn.h, realpath */
#endif
#if defined(_WIN32) && (!defined(_WIN32_WINNT) || _WIN32_WINNT < 0x0602)
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0602 /* GetCurrentThreadStackLimits */
#endif
#include "sct_py.h"

#include <stdatomic.h>
#include <string.h>
#include <sys/stat.h>
#ifdef _WIN32
#include <windows.h>
#ifdef SCT_MODULE
#define PSAPI_VERSION 2 /* they are in kernel32 */
#include <psapi.h>
#endif
#else
#include <dlfcn.h>
#include <pthread.h>
#include <sys/wait.h>
#include <unistd.h>
#endif

typedef struct PyObject PyObject; /* never looked into */
typedef PyObject *(*c_function)(PyObject *self, PyObject *args);
typedef struct {
    const char *name;
    c_function call;
    int flags;
    const char *doc;
} method_def;

/* The functions of the library: result, name, parameters. */
#define FUNCTIONS(F)                                                                                                    \
    F(void, Py_InitializeEx, (int signals))                                                                             \
    F(int, Py_FinalizeEx, (void))                                                                                       \
    F(void *, PyEval_SaveThread, (void))                                                                                \
    F(int, PyGILState_Ensure, (void))                                                                                   \
    F(void, PyGILState_Release, (int state))                                                                            \
    F(void, Py_IncRef, (PyObject * o))                                                                                  \
    F(void, Py_DecRef, (PyObject * o))                                                                                  \
    F(PyObject *, Py_BuildValue, (const char *format, ...))                                                             \
    F(PyObject *, Py_CompileString, (const char *text, const char *file, int start))                                    \
    F(PyObject *, PyEval_EvalCode, (PyObject * code, PyObject * globals, PyObject * locals))                            \
    F(PyObject *, PyImport_ImportModule, (const char *name))                                                            \
    F(PyObject *, PyObject_GetAttr, (PyObject * o, PyObject * name))                                                    \
    F(int, PyObject_SetAttr, (PyObject * o, PyObject * name, PyObject * v))                                             \
    F(PyObject *, PyObject_Call, (PyObject * f, PyObject * args, PyObject * named))                                     \
    F(PyObject *, PyObject_GetItem, (PyObject * o, PyObject * key))                                                     \
    F(PyObject *, PyObject_GetIter, (PyObject * o))                                                                     \
    F(PyObject *, PyIter_Next, (PyObject * o))                                                                          \
    F(PyObject *, PyObject_RichCompare, (PyObject * a, PyObject * b, int op))                                           \
    F(int, PyObject_IsTrue, (PyObject * o))                                                                             \
    F(ptrdiff_t, PyObject_Size, (PyObject * o))                                                                         \
    F(PyObject *, PyObject_Str, (PyObject * o))                                                                         \
    F(PyObject *, PyObject_Repr, (PyObject * o))                                                                        \
    F(PyObject *, PyNumber_Add, (PyObject * a, PyObject * b))                                                           \
    F(PyObject *, PyNumber_Subtract, (PyObject * a, PyObject * b))                                                      \
    F(PyObject *, PyNumber_Multiply, (PyObject * a, PyObject * b))                                                      \
    F(PyObject *, PyNumber_TrueDivide, (PyObject * a, PyObject * b))                                                    \
    F(PyObject *, PyNumber_FloorDivide, (PyObject * a, PyObject * b))                                                   \
    F(PyObject *, PyNumber_Remainder, (PyObject * a, PyObject * b))                                                     \
    F(PyObject *, PyNumber_Power, (PyObject * a, PyObject * b, PyObject * mod))                                         \
    F(PyObject *, PyNumber_MatrixMultiply, (PyObject * a, PyObject * b))                                                \
    F(PyObject *, PyNumber_And, (PyObject * a, PyObject * b))                                                           \
    F(PyObject *, PyNumber_Or, (PyObject * a, PyObject * b))                                                            \
    F(PyObject *, PyNumber_Xor, (PyObject * a, PyObject * b))                                                           \
    F(PyObject *, PyNumber_Lshift, (PyObject * a, PyObject * b))                                                        \
    F(PyObject *, PyNumber_Rshift, (PyObject * a, PyObject * b))                                                        \
    F(PyObject *, PyNumber_Negative, (PyObject * o))                                                                    \
    F(PyObject *, PyNumber_Invert, (PyObject * o))                                                                      \
    F(PyObject *, PyNumber_Long, (PyObject * o))                                                                        \
    F(PyObject *, PyNumber_Float, (PyObject * o))                                                                       \
    F(PyObject *, PyLong_FromLongLong, (long long v))                                                                   \
    F(PyObject *, PyLong_FromUnsignedLongLong, (unsigned long long v))                                                  \
    F(long long, PyLong_AsLongLong, (PyObject * o))                                                                     \
    F(unsigned long long, PyLong_AsUnsignedLongLong, (PyObject * o))                                                    \
    F(PyObject *, PyFloat_FromDouble, (double v))                                                                       \
    F(double, PyFloat_AsDouble, (PyObject * o))                                                                         \
    F(PyObject *, PyBool_FromLong, (long v))                                                                            \
    F(PyObject *, PyUnicode_DecodeUTF8, (const char *text, ptrdiff_t n, const char *errors))                            \
    F(void, PyUnicode_InternInPlace, (PyObject * *text))                                                                \
    F(const char *, PyUnicode_AsUTF8AndSize, (PyObject * o, ptrdiff_t * n))                                             \
    F(PyObject *, PyUnicode_AsEncodedString, (PyObject * o, const char *encoding, const char *errors))                  \
    F(int, PyBytes_AsStringAndSize, (PyObject * o, char **text, ptrdiff_t *n))                                          \
    F(PyObject *, PyNumber_InPlaceAdd, (PyObject * a, PyObject * b))                                                    \
    F(PyObject *, PyNumber_InPlaceSubtract, (PyObject * a, PyObject * b))                                               \
    F(PyObject *, PyNumber_InPlaceMultiply, (PyObject * a, PyObject * b))                                               \
    F(PyObject *, PyNumber_InPlaceTrueDivide, (PyObject * a, PyObject * b))                                             \
    F(PyObject *, PyNumber_InPlaceFloorDivide, (PyObject * a, PyObject * b))                                            \
    F(PyObject *, PyNumber_InPlaceRemainder, (PyObject * a, PyObject * b))                                              \
    F(PyObject *, PyNumber_InPlacePower, (PyObject * a, PyObject * b, PyObject * mod))                                  \
    F(PyObject *, PyTuple_New, (ptrdiff_t n))                                                                           \
    F(int, PyTuple_SetItem, (PyObject * t, ptrdiff_t i, PyObject * v))                                                  \
    F(PyObject *, PyTuple_GetItem, (PyObject * t, ptrdiff_t i))                                                         \
    F(PyObject *, PyList_New, (ptrdiff_t n))                                                                            \
    F(int, PyList_Append, (PyObject * l, PyObject * v))                                                                 \
    F(PyObject *, PyDict_New, (void))                                                                                   \
    F(int, PyDict_SetItem, (PyObject * d, PyObject * key, PyObject * v))                                                \
    F(PyObject *, PyDict_GetItemString, (PyObject * d, const char *key))                                                \
    F(PyObject *, PySet_New, (PyObject * from))                                                                         \
    F(int, PySet_Add, (PyObject * s, PyObject * v))                                                                     \
    F(PyObject *, PySlice_New, (PyObject * from, PyObject * to, PyObject * step))                                       \
    F(PyObject *, PyErr_Occurred, (void))                                                                               \
    F(void, PyErr_Fetch, (PyObject * *kind, PyObject * *value, PyObject * *trace))                                      \
    F(void, PyErr_NormalizeException, (PyObject * *kind, PyObject * *value, PyObject * *trace))                         \
    F(void, PyErr_Clear, (void))                                                                                        \
    F(PyObject *, PyCapsule_New, (void *p, const char *name, void (*end)(PyObject *)))                                  \
    F(void *, PyCapsule_GetPointer, (PyObject * o, const char *name))                                                   \
    F(PyObject *, PyCFunction_NewEx, (method_def * def, PyObject * self, PyObject * module))                            \
    F(void, PyEval_RestoreThread, (void *thread))                                                                       \
    F(void, PyErr_Restore, (PyObject * kind, PyObject * value, PyObject * trace))                                       \
    F(void, PyErr_SetObject, (PyObject * kind, PyObject * value))                                                       \
    F(PyObject *, PyObject_Type, (PyObject * o))                                                                        \
    F(PyObject *, PyNumber_Index, (PyObject * o))                                                                       \
    F(PyObject *, PyModule_Create2, (void *def, int version))                                                           \
    F(void *, PyInterpreterState_Get, (void))                                                                           \
    F(int, PyErr_GivenExceptionMatches, (PyObject * e, PyObject * kind))                                                \
    F(void *, PyModule_GetState, (PyObject * m))

#define DECLARE(result, name, params) result(*name) params;
static struct {
    FUNCTIONS(DECLARE)
} py;

/* While Python ends, it may still call functions of the program (atexit, __del__), and they may use it. */
static enum { NOT_YET, RUNNING, ENDING, ENDED } state = NOT_YET;
static PyObject *bridge = NULL; /* the names of BRIDGE, a dict */
static PyObject *caller = NULL, *setter = NULL; /* `_call` and `_set_item` in it */
static PyObject *none = NULL;
/* Something of the program that Python needs, a tensor for example. */
typedef struct keeper {
    const char *kind; /* the name of the struct, if it is one */
    void *what;
    void (*end)(void *what);
    struct keeper *next, *before;
} keeper;

static keeper *keepers = NULL; /* all of them; changed with the lock of Python */
/* Those that another thread gave up: the counts of the program are not made for two threads at a time. */
static keeper *waiting = NULL;
static void end_waiting(void);
#ifndef SCT_MODULE
static void no_more_tries(void);
#endif
/* Where in the program objects are turned into text just now. */
static const sct_loc nowhere = {"", 0, 1, 0, ""}, *place = &nowhere;

#ifndef SCT_MODULE
/* How many calls of Python are running: more than 0 in a function that Python has called back. */
static int inside = 0;
/* How often the main thread has the lock for longer than one operation. */
static int held = 0;
static int held_state;
/* The thread that loaded Python. Only it runs code of the program: threads of Python must not. */
#ifdef _WIN32
static DWORD home;
static DWORD this_thread(void) { return GetCurrentThreadId(); }
static bool at_home(void) { return GetCurrentThreadId() == home; }
#else
static pthread_t home;
static pthread_t this_thread(void) { return pthread_self(); }
static bool at_home(void) { return pthread_equal(pthread_self(), home) != 0; }
#endif
#endif

static const char BRIDGE[] =
    "import io, sys, traceback\n"
    "_ends = (SystemExit, KeyboardInterrupt)\n"
    /* Where an exception of the program comes from. It means nothing in a copy or in another process. */
    "class _Place:\n"
    "    __slots__ = ('at',)\n"
    "    def __init__(self, at):\n"
    "        self.at = at\n"
    "    def __reduce__(self):\n"
    "        return type(None), ()\n"
    "__name__ = '__main__'\n"
    "def _setup(argv, folder):\n"
    "    sys.argv = argv\n"
    "    if folder:\n"
    "        sys.path.insert(0, folder)\n"
    /* Scepter writes to the same place, so nothing may wait in a buffer: neither in the one of the text nor in the one below. */
    "    for name in ('stdout', 'stderr'):\n"
    "        s = getattr(sys, name)\n"
    "        try:\n"
    "            s.flush()\n"
    "            how = 'replace' if name == 'stdout' else 'backslashreplace'\n"
    "            s = io.TextIOWrapper(s.detach().detach(), 'utf-8', how, '\\n', write_through=True)\n"
    "            setattr(sys, name, s)\n"
    "            setattr(sys, f'__{name}__', s)\n"
    "        except Exception:\n"
    "            pass\n"
    /* Some libraries look at who called them, and there has to be somebody: these two are in every traceback, and are taken out
     * again below. */
    "def _call(f, /, *args, **named):\n"
    "    return f(*args, **named)\n"
    "def _set_item(o, key, value):\n"
    "    o[key] = value\n"
    "def _describe(kind, value, trace):\n"
    "    while trace is not None and trace.tb_frame.f_code.co_filename == '<scepter>':\n"
    "        trace = trace.tb_next\n"
    "    try:\n"
    "        text = str(value)\n"
    "    except Exception:\n"
    "        text = '?'\n"
    "    code = value.code if isinstance(value, SystemExit) else 0\n"
    "    if code is None or isinstance(code, int):\n"
    "        code = int(code or 0)\n"
    "    else:\n"
    "        print(code, file=sys.stderr)\n"
    "        code = 1\n"
    "    lines = traceback.format_exception(kind, value.with_traceback(trace), trace)\n"
    /* A file name on Linux may be no UTF-8, and has half letters then. */
    "    text, trace = (x.encode('utf-8', 'backslashreplace').decode() for x in (text, ''.join(lines)))\n"
    "    return kind.__name__, text, trace, int(isinstance(value, SystemExit)), code\n"
    "class _Memory:\n"
    "    def __init__(self, interface, owner):\n"
    "        self.__array_interface__ = interface\n"
    "        self.owner = owner\n"
    "def _numpy(address, shape, kind, owner, writable):\n"
    "    import numpy\n"
    "    i = {'version': 3, 'shape': shape, 'typestr': kind, 'data': (address, not writable)}\n"
    "    return numpy.asarray(_Memory(i, owner))\n"
    "def _torch(array):\n"
    "    import torch\n"
    "    return torch.from_numpy(array)\n"
    "def _from_numpy(x, kind):\n"
    "    import numpy\n"
    "    a = numpy.asarray(x)\n"
    "    f = a.flags\n"
    "    if a.ndim > 8:\n"
    "        raise ValueError(f'an array of {a.ndim} dimensions: a tensor has at most 8')\n"
    "    if a.dtype != numpy.dtype(kind) or not (f.c_contiguous and f.aligned):\n"
    "        if a.dtype.kind not in 'fiub':\n"
    "            raise TypeError(f'an array of {a.dtype} cannot become a tensor of {numpy.dtype(kind)}')\n"
    "        if numpy.dtype(kind).kind == 'i' and a.size:\n"
    "            i = numpy.iinfo(kind)\n"
    "            for x in (int(a.min()), int(a.max())):\n" /* nan and inf are errors here */
    "                if not i.min <= x <= i.max:\n"
    "                    raise OverflowError(f'{x} does not fit into {numpy.dtype(kind)}')\n"
    "        a = numpy.array(a, dtype=kind, order='C')\n"
    "    return a, a.__array_interface__['data'][0], a.shape\n"
    "def _from_torch(t):\n"
    "    return t.detach().cpu().numpy()\n";

#ifndef SCT_MODULE
/* ---- finding Python ---- */

static SCT_NORETURN SCT_COLD void no_python(const char *why, const sct_loc *loc) {
    char label[1200];
    snprintf(label, sizeof label, "%s", why[0] ? why : "no Python was found. Install 3.10 or newer from python.org, or name one with SCEPTER_PYTHON");
    sct_panic("E0514", "Python cannot be used", loc, label);
}

typedef struct {
    int major, minor, bits, no_gil;
    char executable[1024], library[1024];
} found;

/* What an interpreter says about itself: version, bits, free-threaded or not, itself, its library. */
static const char ASK[] =
    /* `-c` looks in the current folder first, and somebody may have a struct.py there. */
    "import sys\n"
    "sys.path[:]=[p for p in sys.path if p]\n"
    "import os,struct,sysconfig\n"
    "g=sysconfig.get_config_var\n"
    "a,b=sys.version_info[:2]\n"
    "t='t' if g('Py_GIL_DISABLED') else ''\n"
    "if os.name=='nt':\n"
    " c=[os.path.join(sys.base_prefix,'python%d%d%s.dll'%(a,b,t))]\n"
    "else:\n"
    " n=[g('INSTSONAME'),g('LDLIBRARY'),'libpython%d.%d%s.so.1.0'%(a,b,t),'libpython%d.%d%s.so'%(a,b,t),'libpython%d.%d%s.dylib'%(a,b,t)]\n"
    " l=g('LIBDIR') or ''\n"
    " d=[g('PYTHONFRAMEWORKPREFIX'),l,os.path.join(l,g('MULTIARCH') or ''),os.path.join(sys.base_prefix,'lib'),g('LIBPL')]\n"
    " c=[os.path.join(x,y) for x in d if x for y in n if y and not y.endswith('.a')]\n"
    "c=[x for x in c if os.path.exists(x)]+['']\n"
    "o='%d\\n%d\\n%d\\n%d\\n%s\\n%s\\n'%(a,b,struct.calcsize('P')*8,bool(t),sys.executable,c[0])\n"
    "sys.stdout.buffer.write(o.encode('utf-8'))\n";

#ifdef _WIN32
static wchar_t *wide(const char *s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    wchar_t *w = (wchar_t *)sct_xrealloc(NULL, (size_t)(n < 1 ? 1 : n) * sizeof *w);
    if (MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n) == 0) w[0] = 0;
    return w;
}

/* A setting, in UTF-8. */
static bool setting(const char *name, char *out, size_t size) {
    wchar_t *key = wide(name), value[1024];
    const DWORD n = GetEnvironmentVariableW(key, value, 1024);
    free(key);
    return n > 0 && n < 1024 && WideCharToMultiByte(CP_UTF8, 0, value, -1, out, (int)size, NULL, NULL) > 0;
}

static bool is_long(const char *name, size_t size) {
    wchar_t *key = wide(name);
    const DWORD n = GetEnvironmentVariableW(key, NULL, 0);
    free(key);
    return n >= size;
}

/* Run an interpreter with ASK and read what it prints. */
static bool ask(const char *program, const char *option, char *out, size_t size) {
    char line[4096];
    /* ASK has no quotes that a command line would change. */
    snprintf(line, sizeof line, "\"%s\" %s -c \"%s\"", program, option, ASK);
    wchar_t *command = wide(line);
    SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
    HANDLE read = NULL, write = NULL;
    size_t n = 0;
    bool good = false;
    if (CreatePipe(&read, &write, &inherit, 0) && SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0)) {
        HANDLE nothing = CreateFileW(L"NUL", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, OPEN_EXISTING, 0, NULL);
        STARTUPINFOW s = {.cb = sizeof s, .dwFlags = STARTF_USESTDHANDLES, .hStdInput = nothing, .hStdOutput = write, .hStdError = nothing};
        PROCESS_INFORMATION p;
        if (CreateProcessW(NULL, command, NULL, NULL, TRUE, CREATE_NO_WINDOW, NULL, NULL, &s, &p)) {
            CloseHandle(write);
            write = NULL;
            DWORD got = 0, code = 1;
            while (n + 1 < size && ReadFile(read, out + n, (DWORD)(size - n - 1), &got, NULL) && got > 0) n += got;
            WaitForSingleObject(p.hProcess, INFINITE);
            GetExitCodeProcess(p.hProcess, &code);
            CloseHandle(p.hProcess);
            CloseHandle(p.hThread);
            good = code == 0;
        }
        CloseHandle(nothing);
    }
    if (read != NULL) CloseHandle(read);
    if (write != NULL) CloseHandle(write);
    free(command);
    out[n] = '\0';
    return good;
}

static void *open_library(const char *path) {
    wchar_t *w = wide(path);
    /* Next to it are the libraries that it needs itself. */
    HMODULE m = LoadLibraryExW(w, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
    free(w);
    return (void *)m;
}

static void *symbol(void *library, const char *name) { return (void *)(uintptr_t)GetProcAddress((HMODULE)library, name); }
#else
static bool setting(const char *name, char *out, size_t size) {
    const char *v = getenv(name);
    return v != NULL && v[0] != '\0' && snprintf(out, size, "%s", v) < (int)size;
}

static bool is_long(const char *name, size_t size) {
    const char *v = getenv(name);
    return v != NULL && strlen(v) >= size;
}

static bool ask(const char *program, const char *option, char *out, size_t size) {
    (void)option;
    int ends[2];
    if (pipe(ends) != 0) return false;
    const pid_t child = fork();
    if (child == 0) {
        dup2(ends[1], 1);
        close(ends[0]);
        close(ends[1]);
        if (freopen("/dev/null", "r", stdin) == NULL || freopen("/dev/null", "w", stderr) == NULL) _exit(126);
        execlp(program, program, "-c", ASK, (char *)NULL);
        _exit(127);
    }
    close(ends[1]);
    size_t n = 0;
    ssize_t got;
    while (child > 0 && n + 1 < size && (got = read(ends[0], out + n, size - n - 1)) > 0) n += (size_t)got;
    close(ends[0]);
    out[n] = '\0';
    int status = 1;
    return child > 0 && waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

/* The extension modules of Python look for its functions in what is loaded already. */
static void *open_library(const char *path) { return dlopen(path, RTLD_NOW | RTLD_GLOBAL); }
static void *symbol(void *library, const char *name) { return dlsym(library, name); }
#endif

/* The next line of `*text`. */
static bool line_of(char **text, char *out, size_t size) {
    char *end = strchr(*text, '\n');
    if (end == NULL || (size_t)(end - *text) >= size) return false;
    memcpy(out, *text, (size_t)(end - *text));
    out[end - *text] = '\0';
    if (end > *text && end[-1] == '\r') out[end - *text - 1] = '\0';
    *text = end + 1;
    return true;
}

/* Is this a Python that can be used? Otherwise `why` says what is wrong with it; it stays empty when there is nothing. */
static bool look_at(const char *program, const char *option, found *f, char *why, size_t size) {
    char text[4096], number[4][16], *at = text;
    if (!ask(program, option, text, sizeof text)) return false;
    for (int i = 0; i < 4; i++)
        if (!line_of(&at, number[i], sizeof number[i])) return false;
    f->major = atoi(number[0]);
    f->minor = atoi(number[1]);
    f->bits = atoi(number[2]);
    f->no_gil = atoi(number[3]);
    if (!line_of(&at, f->executable, sizeof f->executable) || !line_of(&at, f->library, sizeof f->library)) return false;
    if (f->major != 3 || f->minor < 10) snprintf(why, size, "%s is Python %d.%d, and 3.10 is the oldest that works", program, f->major, f->minor);
    else if (f->bits != 64) snprintf(why, size, "%s is a Python for %d bits, and this program has 64", program, f->bits);
    else if (f->no_gil) snprintf(why, size, "%s is a free-threaded Python, which Scepter cannot use yet", program);
    else if (f->library[0] == '\0')
        snprintf(why, size,
                 "%s has no shared library (libpython3.%d). On Ubuntu and Debian: sudo apt install libpython3.%d; a Python of pyenv needs --enable-shared", program,
                 f->minor, f->minor);
    else return true;
    return false;
}

static found find_python(const sct_loc *loc) {
    found f;
    char folder[900], path[1024], why[1200] = "";
#ifdef _WIN32
    const char *below = "%s\\Scripts\\python.exe", *in_conda = "%s\\python.exe";
#else
    const char *below = "%s/bin/python", *in_conda = "%s/bin/python";
#endif
    if (is_long("SCEPTER_PYTHON", sizeof path)) no_python("the path in SCEPTER_PYTHON is too long", loc);
    if (setting("SCEPTER_PYTHON", path, sizeof path)) {
        if (look_at(path, "", &f, why, sizeof why)) return f;
        if (why[0] == '\0') snprintf(why, sizeof why, "SCEPTER_PYTHON is %.900s, and that does not start", path);
        no_python(why, loc);
    }
    const struct {
        const char *name, *below;
    } places[] = {{"VIRTUAL_ENV", below}, {"CONDA_PREFIX", in_conda}};
    for (int i = 0; i < 2; i++) {
        if (!setting(places[i].name, folder, sizeof folder)) continue;
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wformat-nonliteral"
        snprintf(path, sizeof path, places[i].below, folder);
#pragma GCC diagnostic pop
        if (look_at(path, "", &f, why, sizeof why)) return f;
    }
    /* On Windows `python` may be a door to the store, which says nothing; `py` knows the installed ones. */
    const struct {
        const char *name, *option;
    } names[] = {
#ifdef _WIN32
        {"python", ""}, {"py", "-3"}, {"python3", ""}
#else
        {"python3", ""}, {"python", ""}
#endif
    };
    for (size_t i = 0; i < sizeof names / sizeof *names; i++)
        if (look_at(names[i].name, names[i].option, &f, why, sizeof why)) return f;
    no_python(why, loc);
}

/* ---- loading it ---- */

/* The end of Python, in order: its files are written, and what it registered with atexit runs. */
static void finish(void) {
    if (state != RUNNING) return;
    if (inside > 0) {
        /* In the middle of a call that is not possible; the system takes everything back. */
        state = ENDED;
        return;
    }
    const bool before = sct_leaving;
    state = ENDING;
    sct_leaving = true; /* whoever ends the program from here on, ends it at once */
    py.PyGILState_Ensure();
    held++;
    py.Py_FinalizeEx();
    held--;
    state = ENDED;
    sct_leaving = before;
    /* What Python did not give back: some objects live until the process ends. */
    while (keepers != NULL) {
        keeper *k = keepers;
        keepers = k->next;
        k->end(k->what);
        free(k);
    }
    end_waiting();
}

#ifndef _WIN32
/* UTF-8 as numbers of letters. The C library would do it, but only in the language that somebody has set. */
static void wide_path(const char *s, wchar_t *out, size_t size) {
    size_t n = 0;
    while (*s != '\0' && n + 1 < size) {
        const unsigned char c = (unsigned char)*s++;
        const int more = c >= 0xf0 ? 3 : c >= 0xe0 ? 2 : c >= 0xc0 ? 1 : 0;
        uint32_t v = more > 0 ? c & (0x3fu >> more) : c;
        for (int i = 0; i < more && ((unsigned char)*s & 0xc0) == 0x80; i++) v = v << 6 | ((unsigned char)*s++ & 0x3fu);
        out[n++] = (wchar_t)v;
    }
    out[n] = 0;
}
#endif

/* From 3.15 on the only way to say which interpreter this stands for: that is how its packages are found. */
static bool start_new_way(void *library, const char *executable) {
    void *(*create)(void) = (void *(*)(void))(uintptr_t)symbol(library, "PyInitConfig_Create");
    int (*set)(void *, const char *, const char *) = (int (*)(void *, const char *, const char *))(uintptr_t)symbol(library, "PyInitConfig_SetStr");
    int (*start)(void *) = (int (*)(void *))(uintptr_t)symbol(library, "Py_InitializeFromInitConfig");
    int (*number)(void *, const char *, int64_t) = (int (*)(void *, const char *, int64_t))(uintptr_t)symbol(library, "PyInitConfig_SetInt");
    if (create == NULL || set == NULL || start == NULL || number == NULL) return false;
    void *config = create();
    if (config == NULL || set(config, "program_name", executable) != 0) return false;
    /* It begins with the settings for a program that wants nothing of the user. Here his PYTHONPATH and his packages count. */
    const struct {
        const char *name;
        int64_t value;
    } wanted[] = {{"isolated", 0}, {"use_environment", 1}, {"user_site_directory", 1}, {"install_signal_handlers", 0}};
    for (size_t i = 0; i < sizeof wanted / sizeof *wanted; i++)
        if (number(config, wanted[i].name, wanted[i].value) != 0) return false;
    return start(config) == 0;
}

#ifdef SCT_RECOVER
static void each_kept(sct_visit fn);
#endif

#ifdef SCT_TEST
static void after_error(void);
#endif
static void load(const sct_loc *loc) {
    const found f = find_python(loc);
    char label[1200];
    void *library = open_library(f.library);
    if (library == NULL) {
        snprintf(label, sizeof label, "cannot load %.1000s", f.library);
        no_python(label, loc);
    }
#define FIND(result, name, params)                                                            \
    py.name = (result(*) params)(uintptr_t)symbol(library, #name);                            \
    if (py.name == NULL) {                                                                    \
        snprintf(label, sizeof label, "%.1000s has no function %s", f.library, #name);        \
        no_python(label, loc);                                                                \
    }
    FUNCTIONS(FIND)
    void (*set_program)(const wchar_t *) = (void (*)(const wchar_t *))(uintptr_t)symbol(library, "Py_SetProgramName");
    if (set_program != NULL) {
#ifdef _WIN32
        static wchar_t *name; /* Python keeps the pointer */
        name = wide(f.executable);
#else
        static wchar_t name[1024];
        wide_path(f.executable, name, 1024);
#endif
        set_program(name);
#ifdef _WIN32
        /* Python 3.10 looks for its files next to the program that runs, whatever its name was set to. This variable is what the
         * `python.exe` of an environment uses to say where it is. It has to be put into the C library that Python has. */
        int (*put)(const wchar_t *, const wchar_t *) = NULL;
        HMODULE c = f.minor == 10 ? LoadLibraryA("ucrtbase.dll") : NULL;
        if (c != NULL) put = (int (*)(const wchar_t *, const wchar_t *))(uintptr_t)GetProcAddress(c, "_wputenv_s");
        if (put != NULL) put(L"__PYVENV_LAUNCHER__", name);
#endif
        /* Ctrl+C stays what it is in every program (scepter_rt.c). */
        py.Py_InitializeEx(0);
#ifdef _WIN32
        if (put != NULL) put(L"__PYVENV_LAUNCHER__", L""); /* not for the programs that this one starts */
#endif
    } else if (!start_new_way(library, f.executable)) {
        no_python("this Python does not start inside of a program", loc);
    }
    state = RUNNING;
    home = this_thread();
    inside++;
    none = py.Py_BuildValue("");
    bridge = py.PyDict_New();
    PyObject *builtins = py.PyImport_ImportModule("builtins");
    PyObject *key = py.PyUnicode_DecodeUTF8("__builtins__", 12, NULL);
    py.PyDict_SetItem(bridge, key, builtins);
    PyObject *code = py.Py_CompileString(BRIDGE, "<scepter>", 257 /* a file */);
    PyObject *done = code != NULL ? py.PyEval_EvalCode(code, bridge, bridge) : NULL;
    if (done == NULL) no_python("the part of Scepter that is written in Python does not run", loc);
    caller = py.PyDict_GetItemString(bridge, "_call");
    setter = py.PyDict_GetItemString(bridge, "_set_item");
    py.Py_DecRef(done);
    py.Py_DecRef(code);
    py.Py_DecRef(key);
    py.Py_DecRef(builtins);

    PyObject *argv = py.PyList_New(0);
    const int64_t count = sct_i_arg_count();
    for (int64_t i = -1; i < count; i++) {
        sct_str a = i < 0 ? sct_i_program() : sct_i_arg(i);
        PyObject *text = py.PyUnicode_DecodeUTF8(a.ptr, (ptrdiff_t)a.len, "replace");
        py.PyList_Append(argv, text);
        py.Py_DecRef(text);
        sct_str_drop(a);
    }
    /* Modules next to the program are found: `scepter run` says where its source is. */
    char folder[1024];
    if (!setting("SCEPTER_SOURCE_DIR", folder, sizeof folder)) folder[0] = '\0';
    void *args[2] = {argv, py.PyUnicode_DecodeUTF8(folder, (ptrdiff_t)strlen(folder), "replace")};
    const sct_py_lock lock = {0, NULL};
    py.Py_DecRef((PyObject *)sct_py_helper("_setup", args, 2, lock, loc));
    inside--;
    sct_before_close = no_more_tries;
#ifdef SCT_TEST
    sct_after_error = after_error;
    sct_each_kept = each_kept;
#endif
    sct_before_end = finish; /* before the program looks for objects that were never freed */
    atexit(finish);
    py.PyEval_SaveThread(); /* from here on the lock is taken for each operation */
}

#endif

/* ---- the lock ---- */


/* References that a thread of `par for` gave up. */
typedef struct dropped {
    PyObject *o;
    struct dropped *next;
} dropped;
static _Atomic(dropped *) dropped_first = NULL;

static void end_dropped(void) {
    dropped *d = atomic_exchange(&dropped_first, NULL);
    while (d != NULL) {
        dropped *next = d->next;
        py.Py_DecRef(d->o);
        free(d);
        d = next;
    }
}

/* An exception in a `try` of the program: what `fetch` says about it, and then its kind, the object and its traceback. */
static bool keep(PyObject **waits, const sct_loc *loc);

#ifdef SCT_MODULE
#include "sct_py_module.h"
#define CATCHING (now->catching)
#define WAITS (now->waits)
#else
static int64_t CATCHING = 0; /* how many `try` blocks we are in */
static PyObject *WAITS = NULL; /* the exception that has not been caught yet */

/* An error ends the program: no `try` catches anything any more, also not in the `__exit__` that are called now. */
static void no_more_tries(void) {
    CATCHING = 0;
    if (WAITS != NULL) {
        PyObject *o = WAITS;
        WAITS = NULL;
        sct_py_drop_reference(o);
    }
}

#ifdef SCT_TEST
/* A test has ended in the middle: nobody lets go of the lock any more. */
static void after_error(void) {
    no_more_tries();
    inside = 0;
    if (held > 0) {
        held = 0;
        py.PyGILState_Release(held_state);
    }
}
#endif

static void end_waiting(void) {
    while (waiting != NULL) {
        keeper *k = waiting;
        waiting = k->next;
        k->end(k->what);
        free(k);
    }
}

static void look_after(const sct_loc *loc) {
    if (state == NOT_YET) load(loc);
    if (state == ENDED) no_python("it has ended already", loc);
    /* The checker does not let it get here. */
    if (!at_home()) sct_internal("Python in a thread of `par for`");
}

sct_py_lock sct_py_hold(const sct_loc *loc) {
    look_after(loc);
    sct_flush_waiting(); /* Python may print, and that comes after what was printed before */
    const sct_py_lock lock = {held > 0 ? -1 : py.PyGILState_Ensure(), NULL};
    inside++;
    if (waiting != NULL) end_waiting();
    if (atomic_load_explicit(&dropped_first, memory_order_relaxed) != NULL) end_dropped();
    return lock;
}

void sct_py_let_go(sct_py_lock lock) {
    inside--;
    if (lock.state >= 0) py.PyGILState_Release(lock.state);
#ifdef SCT_TEST
    /* An error of the program itself, which `called_back` has given to Python: nothing stops that, no `except` and no `try`. */
    if (sct_test_over()) sct_test_go_on();
#endif
}

void sct_py_begin(const sct_loc *loc) {
    look_after(loc);
    if (held++ == 0) held_state = py.PyGILState_Ensure();
}

void sct_py_end(void) {
    if (--held == 0) py.PyGILState_Release(held_state);
}

void sct_py_own(sct_py_lock lock) { (void)lock; }
void sct_py_disown(void) {}
#endif

/* ---- exceptions ---- */

static sct_str made_str(const char *text, ptrdiff_t n, sct_py_lock lock) {
    sct_py_own(lock);
    const sct_str r = sct_str_repair(text, (int64_t)n);
    sct_py_disown();
    return r;
}

static sct_str text_of(PyObject *o, sct_py_lock lock) {
    ptrdiff_t n = 0;
    const char *s = o != NULL ? py.PyUnicode_AsUTF8AndSize(o, &n) : NULL;
    if (s != NULL) return made_str(s, n, lock);
    py.PyErr_Clear();
    PyObject *bytes = o != NULL ? py.PyUnicode_AsEncodedString(o, "utf-8", "backslashreplace") : NULL;
    char *at = NULL;
    sct_str r = SCT_STR("?", 1);
    if (bytes != NULL && py.PyBytes_AsStringAndSize(bytes, &at, &n) == 0) r = made_str(at, n, lock);
    else py.PyErr_Clear();
    if (bytes != NULL) py.Py_DecRef(bytes);
    return r;
}

/* The exception that has just happened, as a tuple: kind, message, traceback, 1 if it ends the program, and with which code. */
static PyObject *fetch(void) {
    PyObject *kind = NULL, *value = NULL, *trace = NULL;
    py.PyErr_Fetch(&kind, &value, &trace);
    py.PyErr_NormalizeException(&kind, &value, &trace);
    PyObject *args = py.PyTuple_New(3);
    PyObject *all[3] = {kind, value, trace};
    for (int i = 0; i < 3; i++) {
        if (all[i] == NULL) all[i] = none;
        py.Py_IncRef(all[i]);
        py.PyTuple_SetItem(args, i, all[i]);
    }
    PyObject *said = py.PyObject_Call(py.PyDict_GetItemString(bridge, "_describe"), args, NULL);
    py.Py_DecRef(args);
    if (said == NULL) {
        /* For example because there is no room for another call. Then at least the kind. */
        py.PyErr_Clear();
        PyObject *key = py.PyUnicode_DecodeUTF8("__name__", 8, NULL);
        PyObject *name = kind != NULL ? py.PyObject_GetAttr(kind, key) : NULL;
        if (name == NULL) name = py.PyUnicode_DecodeUTF8("?", 1, NULL);
        said = py.Py_BuildValue("(Nssii)", name, "(its text cannot be shown)", "", 0, 0);
        py.PyErr_Clear();
        py.Py_DecRef(key);
    }
    if (kind != NULL) py.Py_DecRef(kind);
    if (value != NULL) py.Py_DecRef(value);
    if (trace != NULL) py.Py_DecRef(trace);
    return said;
}

/* Is the exception that has just happened one that nothing stops: `sys.exit()`, or Ctrl+C? */
static SCT_COLD bool ends_all(void) {
#ifdef SCT_TEST
    if (sct_test_over()) return true;
#endif
    PyObject *kind = NULL, *value = NULL, *trace = NULL;
    py.PyErr_Fetch(&kind, &value, &trace);
    const bool ends = kind != NULL && py.PyErr_GivenExceptionMatches(kind, py.PyDict_GetItemString(bridge, "_ends")) != 0;
    py.PyErr_Restore(kind, value, trace);
    return ends;
}

/* False: it goes on. */
static SCT_COLD bool keep(PyObject **waits, const sct_loc *loc) {
    if (ends_all()) return false;
    PyObject *all[3] = {NULL, NULL, NULL};
    py.PyErr_Fetch(&all[0], &all[1], &all[2]);
    py.PyErr_NormalizeException(&all[0], &all[1], &all[2]);
    for (int i = 0; i < 3; i++) py.Py_IncRef(all[i] != NULL ? all[i] : none);
    py.PyErr_Restore(all[0], all[1], all[2]);
    PyObject *said = fetch();
    PyObject *t = py.PyTuple_New(7);
    py.PyTuple_SetItem(t, 6, py.PyCapsule_New((void *)(uintptr_t)loc, "scepter.place", NULL));
    for (int i = 0; i < 3; i++) {
        PyObject *part = py.PyTuple_GetItem(said, i);
        py.Py_IncRef(part);
        py.PyTuple_SetItem(t, i, part);
        py.PyTuple_SetItem(t, i + 3, all[i] != NULL ? all[i] : none);
    }
    py.Py_DecRef(said);
    if (*waits == NULL) *waits = t;
    else py.Py_DecRef(t); /* the first one counts */
    return true;
}

#ifndef SCT_MODULE
/* An exception can go from a function of the program through Python to another operation of the program, and end it there. Where it
 * comes from says more, so `called_back` gives the exception that place on its way, and the next operation takes it from there again. */
static const char PLACE[] = "scepter.place";

static PyObject *place_name(void) { return py.PyUnicode_DecodeUTF8("_scepter_place", 14, NULL); }

/* The exception that has just happened: where it comes from, or `loc`. */
static SCT_COLD const sct_loc *place_of_error(const sct_loc *loc) {
    PyObject *kind = NULL, *value = NULL, *trace = NULL;
    py.PyErr_Fetch(&kind, &value, &trace);
    py.PyErr_NormalizeException(&kind, &value, &trace);
    if (value != NULL) {
        PyObject *key = place_name(), *at_name = py.PyUnicode_DecodeUTF8("at", 2, NULL);
        PyObject *known = py.PyObject_GetAttr(value, key), *at = known != NULL ? py.PyObject_GetAttr(known, at_name) : NULL;
        const sct_loc *before = at != NULL ? (const sct_loc *)py.PyCapsule_GetPointer(at, PLACE) : NULL;
        if (before != NULL) loc = before;
        /* Only for this time: Python can raise the same one again somewhere else. */
        if (known != NULL) py.PyObject_SetAttr(value, key, NULL);
        py.PyErr_Clear();
        if (at != NULL) py.Py_DecRef(at);
        if (known != NULL) py.Py_DecRef(known);
        py.Py_DecRef(at_name);
        py.Py_DecRef(key);
    }
    py.PyErr_Restore(kind, value, trace);
    return loc;
}

/* `value` goes back to Python. `at`: a capsule with its place. */
static SCT_COLD void take_place_along(PyObject *value, PyObject *at) {
    PyObject *args = py.PyTuple_New(1), *key = place_name();
    py.Py_IncRef(at);
    py.PyTuple_SetItem(args, 0, at);
    PyObject *it = py.PyObject_Call(py.PyDict_GetItemString(bridge, "_Place"), args, NULL);
    if (it != NULL) py.PyObject_SetAttr(value, key, it);
    py.PyErr_Clear(); /* it takes no attributes */
    if (it != NULL) py.Py_DecRef(it);
    py.Py_DecRef(key);
    py.Py_DecRef(args);
}

static int number_of(PyObject *said, int i) { return (int)py.PyLong_AsLongLong(py.PyTuple_GetItem(said, i)); }

/* `sys.exit()` */
static void end_if_wanted(PyObject *said, sct_py_lock lock, const sct_loc *loc) {
    (void)lock, (void)loc;
    if (number_of(said, 3) == 0) return;
    sct_flush();
    inside--;
    sct_i_exit(number_of(said, 4));
}

/* An exception. If nobody catches it, that is the end. */
static SCT_COLD void fail(sct_py_lock lock, const sct_loc *loc) {
#ifdef SCT_TEST
    if (sct_test_over()) {
        py.PyErr_Clear();
        sct_py_let_go(lock); /* and that does not come back */
    }
#endif
    loc = place_of_error(loc);
    if (CATCHING > 0 && keep(&WAITS, loc)) return;
    PyObject *said = fetch();
    end_if_wanted(said, lock, loc);
    const sct_str kind = text_of(py.PyTuple_GetItem(said, 0), lock), message = text_of(py.PyTuple_GetItem(said, 1), lock);
    sct_flush();
    sct_i_eprint(text_of(py.PyTuple_GetItem(said, 2), lock));
    char title[160], label[400];
    snprintf(title, sizeof title, "an exception of Python: %.*s", (int)(kind.len < 120 ? kind.len : 120), kind.ptr);
    int64_t n = 0;
    while (n < message.len && n < 300 && message.ptr[n] != '\n') n++;
    while (n > 0 && n < message.len && ((unsigned char)message.ptr[n] & 0xc0) == 0x80) n--; /* whole letters */
    snprintf(label, sizeof label, "%.*s", (int)n, message.ptr);
    inside--; /* if this was the only call that was running, Python ends in order: its files are written */
    sct_panic("E0514", title, loc, label);
}
#endif

/* ---- values ---- */

static void end_object(sct_obj *o) { sct_py_drop_reference(((sct_py)(void *)o)->ref); }
static const sct_type py_type = {"py", end_object, NULL SCT_EACH(NULL)};
/* What `try_call` gives after an exception: the tuple of `fetch`. */
static const sct_type error_type = {"py", end_object, NULL SCT_EACH(NULL)};

sct_py sct_py_wrap(void *new_reference) {
    sct_py o = (sct_py)sct_new(sizeof *o, &py_type, "Python");
    o->ref = new_reference;
    return o;
}

void *sct_py_object(sct_py o) { return o->ref; }
static PyObject *ref(sct_py o) { return (PyObject *)o->ref; }

void sct_py_add_reference(void *o) { py.Py_IncRef((PyObject *)o); }

#ifndef SCT_MODULE
void sct_py_drop_reference(void *o) {
    if (state == ENDED) return; /* Python has ended before, and took everything with it */
    if (!at_home()) {
        /* The end of a tensor in a thread of `par for`. The main thread waits for this one, maybe with the lock. */
        dropped *d = (dropped *)sct_xrealloc(NULL, sizeof *d);
        d->o = (PyObject *)o;
        d->next = atomic_load(&dropped_first);
        while (!atomic_compare_exchange_weak(&dropped_first, &d->next, d)) {}
        return;
    }
    const int lock = held > 0 ? -1 : py.PyGILState_Ensure();
    inside++;
    py.Py_DecRef((PyObject *)o);
    inside--;
    if (lock >= 0) py.PyGILState_Release(lock);
}
#endif

/* The end of an operation that gives a new reference, or NULL after an exception. */
static sct_py give(PyObject *o, sct_py_lock lock, const sct_loc *loc) {
    if (o == NULL) {
        fail(lock, loc);
        py.Py_IncRef(o = none); /* only a module gets here: something harmless, until the function ends */
    }
    sct_py_let_go(lock);
    return sct_py_wrap(o);
}

/* The end of one that gives -1 after an exception. */
static void check(int status, sct_py_lock lock, const sct_loc *loc) {
    if (status < 0) fail(lock, loc);
    sct_py_let_go(lock);
}

static PyObject *new_text(sct_str s) { return py.PyUnicode_DecodeUTF8(s.ptr, (ptrdiff_t)s.len, "replace"); }

/* ---- operations ---- */

sct_py sct_py_import(sct_str module, sct_str what, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *name = new_text(module), *item = new_text(what);
    PyObject *args = py.PyTuple_New(1);
    py.PyTuple_SetItem(args, 0, name);
    PyObject *lib = py.PyImport_ImportModule("importlib");
    PyObject *key = py.PyUnicode_DecodeUTF8("import_module", 13, NULL);
    PyObject *import = lib != NULL ? py.PyObject_GetAttr(lib, key) : NULL;
    PyObject *m = import != NULL ? py.PyObject_Call(import, args, NULL) : NULL;
    if (m == NULL) return give(NULL, lock, loc);
    if (what.len > 0) {
        PyObject *found_ = py.PyObject_GetAttr(m, item);
        if (found_ == NULL) {
            /* `from python.a import b`, where b is a module that nobody has imported yet */
            py.PyErr_Clear();
            sct_buf b = {NULL, 0, 0};
            sct_buf_str(&b, module, 1);
            sct_buf_putc(&b, '.');
            sct_buf_str(&b, what, 1);
            args = py.PyTuple_New(1);
            py.PyTuple_SetItem(args, 0, py.PyUnicode_DecodeUTF8(b.data, (ptrdiff_t)b.len, "replace"));
            free(b.data);
            found_ = py.PyObject_Call(import, args, NULL);
            if (found_ == NULL) return give(NULL, lock, loc);
        }
        py.Py_DecRef(m);
        m = found_;
    }
    py.Py_DecRef(args);
    py.Py_DecRef(import);
    py.Py_DecRef(key);
    py.Py_DecRef(lib);
    py.Py_DecRef(item);
    return give(m, lock, loc);
}

/* The text of an attribute as an object. The names in a program are constants, so the address of one says which it is. */
static PyObject *attribute_name(sct_str s) {
    static struct {
        const char *at;
        int64_t len;
        PyObject *name;
    } known[256];
    const size_t k = ((uintptr_t)s.ptr ^ ((uintptr_t)s.ptr >> 8)) % 256;
    if (known[k].at != s.ptr || known[k].len != s.len) {
        if (known[k].name != NULL) py.Py_DecRef(known[k].name);
        known[k].name = new_text(s);
        py.PyUnicode_InternInPlace(&known[k].name);
        known[k].at = s.ptr;
        known[k].len = s.len;
    }
    return known[k].name;
}

sct_py sct_py_attr(sct_py o, sct_str name, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyObject_GetAttr(ref(o), attribute_name(name)), lock, loc);
}

void sct_py_set_attr(sct_py o, sct_str name, sct_py v, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    check(py.PyObject_SetAttr(ref(o), attribute_name(name), ref(v)), lock, loc);
}

static PyObject *call(sct_py f, sct_str names, const sct_py *args, int64_t n) {
    int64_t named = names.len > 0;
    for (int64_t i = 0; i < names.len; i++) named += names.ptr[i] == ',';
    PyObject *plain = py.PyTuple_New((ptrdiff_t)(n - named + 1)), *with_names = named > 0 ? py.PyDict_New() : NULL;
    py.Py_IncRef(ref(f));
    py.PyTuple_SetItem(plain, 0, ref(f));
    for (int64_t i = 0; i < n - named; i++) {
        py.Py_IncRef(ref(args[i]));
        py.PyTuple_SetItem(plain, (ptrdiff_t)i + 1, ref(args[i]));
    }
    const char *at = names.ptr, *end = names.ptr + names.len;
    for (int64_t i = n - named; i < n; i++) {
        const char *stop = memchr(at, ',', (size_t)(end - at));
        if (stop == NULL) stop = end;
        PyObject *key = py.PyUnicode_DecodeUTF8(at, stop - at, "replace");
        py.PyDict_SetItem(with_names, key, ref(args[i]));
        py.Py_DecRef(key);
        at = stop + 1;
    }
    PyObject *r = py.PyObject_Call(caller, plain, with_names);
    py.Py_DecRef(plain);
    if (with_names != NULL) py.Py_DecRef(with_names);
    return r;
}

sct_py sct_py_call(sct_py f, sct_str names, const sct_py *args, int64_t n, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(call(f, names, args, n), lock, loc);
}

sct_py sct_py_try_call(sct_py f, sct_str names, const sct_py *args, int64_t n, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *r = call(f, names, args, n);
    if (r != NULL || ends_all()) return give(r, lock, loc);
#ifndef SCT_MODULE
    place_of_error(loc); /* this one is over: its place must not stay on it */
#endif
    r = fetch();
    sct_py_let_go(lock);
    sct_py o = sct_py_wrap(r);
    o->hdr.type = &error_type;
    return o;
}

bool sct_py_failed(sct_py o, const sct_loc *loc) {
    (void)loc;
    return o->hdr.type == &error_type;
}

void sct_py_try(const sct_loc *loc) {
    (void)loc;
    CATCHING++;
}

void sct_py_end_try(const sct_loc *loc) {
    (void)loc;
    CATCHING--;
}

bool sct_py_raised(const sct_loc *loc) {
    (void)loc;
    return WAITS != NULL;
}

sct_py sct_py_set_aside(const sct_loc *loc) {
    (void)loc;
    sct_py o = sct_py_wrap(WAITS);
    o->hdr.type = &error_type;
    WAITS = NULL;
    return o;
}

void sct_py_put_back(sct_py error, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *other = NULL;
#ifdef SCT_MODULE
    session *s = (session *)lock.session;
    other = s->waits;
    s->waits = ref(error);
#else
    other = WAITS;
    WAITS = ref(error);
#endif
    py.Py_IncRef(ref(error));
    if (other != NULL) py.Py_DecRef(other);
    sct_py_let_go(lock);
}

sct_py sct_py_caught(const sct_loc *loc) {
    CATCHING--;
    return sct_py_set_aside(loc);
}

static sct_str part_of(sct_py error, int i, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    const sct_str s = text_of(py.PyTuple_GetItem(ref(error), i), lock);
    sct_py_let_go(lock);
    return s;
}
sct_str sct_py_error_kind(sct_py error, const sct_loc *loc) { return part_of(error, 0, loc); }
sct_str sct_py_error_message(sct_py error, const sct_loc *loc) { return part_of(error, 1, loc); }
sct_str sct_py_error_traceback(sct_py error, const sct_loc *loc) { return part_of(error, 2, loc); }

sct_py sct_py_item(sct_py o, sct_py index, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyObject_GetItem(ref(o), ref(index)), lock, loc);
}

void sct_py_set_item(sct_py o, sct_py index, sct_py v, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *all[3] = {ref(o), ref(index), ref(v)};
    for (int i = 0; i < 3; i++) py.Py_IncRef(all[i]);
    PyObject *args = (PyObject *)sct_py_new_tuple((void *const *)all, 3), *r = py.PyObject_Call(setter, args, NULL);
    py.Py_DecRef(args);
    if (r != NULL) py.Py_DecRef(r);
    check(r != NULL ? 0 : -1, lock, loc);
}

sct_py sct_py_tuple(const sct_py *items, int64_t n, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *t = py.PyTuple_New((ptrdiff_t)n);
    for (int64_t i = 0; i < n; i++) {
        py.Py_IncRef(ref(items[i]));
        py.PyTuple_SetItem(t, (ptrdiff_t)i, ref(items[i]));
    }
    return give(t, lock, loc);
}

sct_py sct_py_slice(sct_py from, sct_py to, sct_py step, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PySlice_New(ref(from), ref(to), ref(step)), lock, loc);
}

sct_py sct_py_binary(int op, sct_py x, sct_py y, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *a = ref(x), *b = ref(y), *r = NULL;
    switch (op) {
        case SCT_PY_ADD: r = py.PyNumber_Add(a, b); break;
        case SCT_PY_SUB: r = py.PyNumber_Subtract(a, b); break;
        case SCT_PY_MUL: r = py.PyNumber_Multiply(a, b); break;
        case SCT_PY_DIV: r = py.PyNumber_TrueDivide(a, b); break;
        case SCT_PY_FLOORDIV: r = py.PyNumber_FloorDivide(a, b); break;
        case SCT_PY_MOD: r = py.PyNumber_Remainder(a, b); break;
        case SCT_PY_POW: r = py.PyNumber_Power(a, b, none); break;
        case SCT_PY_MATMUL: r = py.PyNumber_MatrixMultiply(a, b); break;
        case SCT_PY_AND: r = py.PyNumber_And(a, b); break;
        case SCT_PY_OR: r = py.PyNumber_Or(a, b); break;
        case SCT_PY_XOR: r = py.PyNumber_Xor(a, b); break;
        case SCT_PY_SHL: r = py.PyNumber_Lshift(a, b); break;
        case SCT_PY_SHR: r = py.PyNumber_Rshift(a, b); break;
        /* The numbers of Py_LT, Py_LE, Py_EQ, Py_NE, Py_GT, Py_GE */
        case SCT_PY_LT: r = py.PyObject_RichCompare(a, b, 0); break;
        case SCT_PY_LE: r = py.PyObject_RichCompare(a, b, 1); break;
        case SCT_PY_EQ: r = py.PyObject_RichCompare(a, b, 2); break;
        case SCT_PY_NE: r = py.PyObject_RichCompare(a, b, 3); break;
        case SCT_PY_GT: r = py.PyObject_RichCompare(a, b, 4); break;
        default: r = py.PyObject_RichCompare(a, b, 5); break;
    }
    return give(r, lock, loc);
}

/* `x += y`: a list or an array changes itself, a number gives another one. */
sct_py sct_py_inplace(int op, sct_py x, sct_py y, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *a = ref(x), *b = ref(y), *r = NULL;
    switch (op) {
        case SCT_PY_ADD: r = py.PyNumber_InPlaceAdd(a, b); break;
        case SCT_PY_SUB: r = py.PyNumber_InPlaceSubtract(a, b); break;
        case SCT_PY_MUL: r = py.PyNumber_InPlaceMultiply(a, b); break;
        case SCT_PY_DIV: r = py.PyNumber_InPlaceTrueDivide(a, b); break;
        case SCT_PY_FLOORDIV: r = py.PyNumber_InPlaceFloorDivide(a, b); break;
        case SCT_PY_MOD: r = py.PyNumber_InPlaceRemainder(a, b); break;
        default: r = py.PyNumber_InPlacePower(a, b, none); break;
    }
    return give(r, lock, loc);
}

sct_py sct_py_neg(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyNumber_Negative(ref(o)), lock, loc);
}

sct_py sct_py_invert(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyNumber_Invert(ref(o)), lock, loc);
}

sct_py sct_py_iter(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *r = py.PyObject_GetIter(ref(o));
    if (r == NULL) {
        /* Only a module goes on after this: then there is nothing to loop over. */
        fail(lock, loc);
        PyObject *empty = py.PyTuple_New(0);
        r = py.PyObject_GetIter(empty);
        py.Py_DecRef(empty);
    }
    return give(r, lock, loc);
}

sct_py sct_py_next(sct_py iterator, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *r = py.PyIter_Next(ref(iterator));
    if (r != NULL) return give(r, lock, loc);
    if (py.PyErr_Occurred() != NULL) fail(lock, loc);
    sct_py_let_go(lock);
    return NULL;
}

bool sct_py_there(sct_py o, const sct_loc *loc) {
    (void)loc;
    return o != NULL;
}

bool sct_py_is_none(sct_py o, const sct_loc *loc) {
    (void)loc;
    return ref(o) == none;
}

bool sct_py_truth(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    const int r = py.PyObject_IsTrue(ref(o));
    check(r, lock, loc);
    return r != 0;
}

int64_t sct_py_len(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    const ptrdiff_t n = py.PyObject_Size(ref(o));
    check(n < 0 ? -1 : 0, lock, loc);
    return (int64_t)n;
}

/* ---- out of Python ---- */

static SCT_COLD void too_large(sct_py_lock lock, const sct_loc *loc, const char *type) {
#ifdef SCT_MODULE
    (void)type;
    fail(lock, loc); /* it is an OverflowError */
#else
    (void)lock;
    py.PyErr_Clear();
    inside--;
    sct_overflow(loc, type);
#endif
}

int64_t sct_py_to_int(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *n = py.PyNumber_Long(ref(o));
    long long v = 0;
    if (n == NULL) {
        fail(lock, loc);
    } else {
        v = py.PyLong_AsLongLong(n);
        if (v == -1 && py.PyErr_Occurred() != NULL) too_large(lock, loc, "i64");
        py.Py_DecRef(n);
    }
    sct_py_let_go(lock);
    return (int64_t)v;
}

uint64_t sct_py_to_uint(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *n = py.PyNumber_Long(ref(o));
    unsigned long long v = 0;
    if (n == NULL) {
        fail(lock, loc);
    } else {
        v = py.PyLong_AsUnsignedLongLong(n);
        if (v == (unsigned long long)-1 && py.PyErr_Occurred() != NULL) too_large(lock, loc, "u64");
        py.Py_DecRef(n);
    }
    sct_py_let_go(lock);
    return (uint64_t)v;
}

double sct_py_to_float(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *n = py.PyNumber_Float(ref(o));
    double v = 0;
    if (n == NULL) {
        fail(lock, loc);
    } else {
        v = py.PyFloat_AsDouble(n);
        py.Py_DecRef(n);
    }
    sct_py_let_go(lock);
    return v;
}

sct_str sct_py_to_str(sct_py o, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *t = py.PyObject_Str(ref(o));
    ptrdiff_t n = 0;
    const char *s = t != NULL ? py.PyUnicode_AsUTF8AndSize(t, &n) : NULL;
    sct_str r = SCT_STR("", 0);
    if (s == NULL) fail(lock, loc); /* also: half of a pair of UTF-16 */
    else r = made_str(s, n, lock);
    if (t != NULL) py.Py_DecRef(t);
    sct_py_let_go(lock);
    return r;
}

void sct_py_at(const sct_loc *loc) { place = loc; }

void sct_py_format(sct_buf *b, sct_py o, int top) {
    const sct_loc *loc = place;
    const int depth = sct_fmt_depth;
    /* `__str__` may call a function of the program that prints something itself, and in a module other threads may print. So the
     * text so far is taken out of the buffer, and that is empty again when we come back. */
    const sct_buf so_far = *b;
    *b = (sct_buf){NULL, 0, 0};
    const sct_py_lock lock = sct_py_hold(loc);
    PyObject *t = top ? py.PyObject_Str(ref(o)) : py.PyObject_Repr(ref(o));
    if (t == NULL) fail(lock, loc);
    const sct_str s = text_of(t, lock);
    if (t != NULL) py.Py_DecRef(t);
    sct_py_let_go(lock);
    free(b->data);
    *b = so_far;
    sct_fmt_depth = depth;
    sct_buf_str(b, s, 1);
    sct_str_drop(s);
    place = loc;
}

/* ---- into Python ---- */

sct_py sct_py_none(const sct_loc *loc) {
#ifdef SCT_MODULE
    if (now->gil) {
        py.Py_IncRef(none);
        return sct_py_wrap(none);
    }
#endif
    const sct_py_lock lock = sct_py_hold(loc);
    py.Py_IncRef(none);
    return give(none, lock, loc);
}

/* Numbers and texts are made without running anything of Python: a module that has its lock can keep its own one. */
#ifdef SCT_MODULE
#define QUICK(make) if (now->gil) return sct_py_wrap(make);
#else
#define QUICK(make)
#endif
#define FROM(name, type, make)                             \
    sct_py sct_py_##name(type v, const sct_loc *loc) {     \
        QUICK(make)                                        \
        const sct_py_lock lock = sct_py_hold(loc);         \
        return give(make, lock, loc);                      \
    }
FROM(from_int, int64_t, py.PyLong_FromLongLong(v))
FROM(from_uint, uint64_t, py.PyLong_FromUnsignedLongLong(v))
FROM(from_float, double, py.PyFloat_FromDouble(v))
FROM(from_bool, bool, py.PyBool_FromLong(v))
FROM(from_str, sct_str, new_text(v))

sct_py sct_py_new_list(const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyList_New(0), lock, loc);
}

sct_py sct_py_new_dict(const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PyDict_New(), lock, loc);
}

sct_py sct_py_new_set(const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    return give(py.PySet_New(NULL), lock, loc);
}

void sct_py_list_add(sct_py list, sct_py v, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    check(py.PyList_Append(ref(list), ref(v)), lock, loc);
}

void sct_py_set_add(sct_py set, sct_py v, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    check(py.PySet_Add(ref(set), ref(v)), lock, loc);
}

/* ---- functions that Python can call ---- */

#ifndef SCT_MODULE
typedef struct {
    method_def def;
    sct_py_function f;
    int64_t count;
    char name[200];
} callback;

static const char FUNCTION[] = "scepter.function";

#ifdef SCT_TEST
/* The case has failed in a function that Python called. Not an `Exception`: Python code that catches those shall not go on. */
static PyObject *passes(void) {
    sct_test_passes();
    PyObject *code = py.Py_CompileString("raise type('ScepterError', (BaseException,), {})('an error in a function of Scepter')", "<scepter>", 257);
    if (code != NULL) py.PyEval_EvalCode(code, bridge, bridge);
    return NULL;
}
#endif

static PyObject *called_back(PyObject *self, PyObject *args) {
    const callback *c = (const callback *)py.PyCapsule_GetPointer(self, FUNCTION);
    if (c == NULL) return NULL;
    const ptrdiff_t n = py.PyObject_Size(args);
    if (n != c->count || !at_home()) {
        /* An exception, made in Python: the addresses of its kinds are no part of the functions above. */
        char text[400];
        if (!at_home())
            snprintf(text, sizeof text, "raise RuntimeError('%s() is a function of Scepter, and only the main thread can call it')", c->name);
        else
            snprintf(text, sizeof text, "raise TypeError('%s() takes %d argument(s), and %d were given')", c->name, (int)c->count, (int)n);
        PyObject *code = py.Py_CompileString(text, "<scepter>", 257);
        if (code != NULL) py.PyEval_EvalCode(code, bridge, bridge);
        return NULL;
    }
#ifdef SCT_TEST
    if (sct_test_over()) return passes(); /* nothing of the program runs any more */
#endif
    py.Py_IncRef(args);
    held++; /* for as long as the function runs, unless Python calls something that lets go of it */
    const int64_t catching = CATCHING;
    /* It can run while an exception is on its way: `__del__`, when something is dropped there. That one has nothing to do with it. */
    PyObject *const before = WAITS;
    WAITS = NULL;
    CATCHING = 1; /* an exception in it goes back to Python, which called it, as from a function of Python */
    void *const frees = sct_other_frees(NULL); /* `__del__` runs while something is being freed */
#ifdef SCT_TEST
    sct_jump here;
    sct_jump *const way = sct_test_way(&here);
    const int held_here = held, inside_here = inside;
    const int64_t depth = sct_depth;
    if (SCT_SETJMP(here) != 0) {
        /* The case has failed in there. It goes on through Python, as an exception. */
        sct_test_way(way);
        sct_recovered();
        no_more_tries();
        held = held_here - 1;
        inside = inside_here;
        sct_depth = depth;
        CATCHING = catching;
        WAITS = before;
        sct_other_frees(frees);
        return passes();
    }
#endif
    sct_py all = sct_py_wrap(args), result = c->f(all);
#ifdef SCT_TEST
    sct_test_way(way);
#endif
    CATCHING = catching;
    held--;
    PyObject *const raised = WAITS;
    WAITS = before;
    if (raised != NULL) {
        /* It goes on through Python, which may catch it, up to the operation of ours that called Python. */
        PyObject *parts[3];
        for (int i = 0; i < 3; i++) {
            parts[i] = py.PyTuple_GetItem(raised, i + 3);
            if (parts[i] == none) parts[i] = NULL;
            else py.Py_IncRef(parts[i]);
        }
        if (parts[1] != NULL) take_place_along(parts[1], py.PyTuple_GetItem(raised, 6));
        py.Py_DecRef(raised);
        sct_drop((sct_obj *)result);
        sct_drop((sct_obj *)all);
        sct_other_frees(frees);
        py.PyErr_Restore(parts[0], parts[1], parts[2]);
        return NULL;
    }
    PyObject *r = ref(result);
    py.Py_IncRef(r);
    sct_drop((sct_obj *)result);
    sct_drop((sct_obj *)all);
    sct_other_frees(frees);
    return r;
}

static void end_callback(PyObject *capsule) { free(py.PyCapsule_GetPointer(capsule, FUNCTION)); }

sct_py sct_py_func(sct_py_function f, sct_str name, int64_t count, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    callback *c = (callback *)sct_xrealloc(NULL, sizeof *c);
    snprintf(c->name, sizeof c->name, "%.*s", (int)(name.len < 190 ? name.len : 190), name.ptr);
    c->def = (method_def){c->name, called_back, 1 /* the arguments as a tuple */, NULL};
    c->f = f;
    c->count = count;
    /* Python keeps the pointer to `def` as long as the function lives, and the function keeps the capsule. */
    PyObject *capsule = py.PyCapsule_New(c, FUNCTION, end_callback);
    PyObject *r = capsule != NULL ? py.PyCFunction_NewEx(&c->def, capsule, NULL) : NULL;
    if (capsule != NULL) py.Py_DecRef(capsule);
    return give(r, lock, loc);
}
#endif

/* ---- for sct_py_tensor.c ---- */

void *sct_py_helper(const char *name, void *const *args, int n, sct_py_lock lock, const sct_loc *loc) {
    PyObject *t = (PyObject *)sct_py_new_tuple(args, n);
    PyObject *r = py.PyObject_Call(py.PyDict_GetItemString(bridge, name), t, NULL);
    py.Py_DecRef(t);
    if (r == NULL) fail(lock, loc);
    return r;
}

void *sct_py_new_int(int64_t v) { return py.PyLong_FromLongLong(v); }
void *sct_py_new_text(const char *text) { return py.PyUnicode_DecodeUTF8(text, (ptrdiff_t)strlen(text), NULL); }

void *sct_py_new_tuple(void *const *items, int n) {
    PyObject *t = py.PyTuple_New(n);
    for (int i = 0; i < n; i++) py.PyTuple_SetItem(t, i, (PyObject *)items[i]);
    return t;
}

void *sct_py_item_at(void *tuple, int i) { return py.PyTuple_GetItem((PyObject *)tuple, i); }
int64_t sct_py_count(void *o) { return (int64_t)py.PyObject_Size((PyObject *)o); }
int64_t sct_py_int_of(void *o) { return (int64_t)py.PyLong_AsLongLong((PyObject *)o); }

static const char KEEPER[] = "scepter.keeper";

static void end_keeper(PyObject *capsule) {
    keeper *k = (keeper *)py.PyCapsule_GetPointer(capsule, KEEPER);
    if (k->before != NULL) k->before->next = k->next;
    else keepers = k->next;
    if (k->next != NULL) k->next->before = k->before;
    k->next = waiting;
    waiting = k;
#ifdef SCT_MODULE
    end_now();
#else
    if (at_home()) end_waiting();
#endif
}

#ifdef SCT_RECOVER
/* What Python has: the structs and tensors in its objects, also those that wait for their end. */
static void each_kept(sct_visit fn) {
    for (keeper *k = keepers; k != NULL; k = k->next) fn((sct_obj *)k->what);
    for (keeper *k = waiting; k != NULL; k = k->next) fn((sct_obj *)k->what);
}
#endif

void *sct_py_keeper(void *what, void (*end)(void *what)) {
    keeper *k = (keeper *)sct_xrealloc(NULL, sizeof *k);
    *k = (keeper){NULL, what, end, keepers, NULL};
    if (keepers != NULL) keepers->before = k;
    keepers = k;
    return py.PyCapsule_New(k, KEEPER, end_keeper);
}

#ifdef SCT_MODULE
#define SCT_PY_EXPORTS
#include "sct_py_module.h"
#endif
