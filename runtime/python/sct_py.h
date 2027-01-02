/* sct_py.h: objects of Python in compiled Scepter programs (docs/python.md).
 *
 * A value of the type `py` is a small heap object like all others, and it owns one reference to an object of Python. When its
 * last reference goes, so does that one. Every function here takes the lock of Python (the GIL) for its own time only.
 *
 * Nothing is linked: the library of Python is loaded when the first of these functions is called. These two files are only part of
 * programs that use Python. */
#ifndef SCT_PY_H
#define SCT_PY_H

#include "scepter_rt.h"

enum {
    SCT_PY_ADD, SCT_PY_SUB, SCT_PY_MUL, SCT_PY_DIV, SCT_PY_FLOORDIV, SCT_PY_MOD, SCT_PY_POW, SCT_PY_MATMUL,
    SCT_PY_AND, SCT_PY_OR, SCT_PY_XOR, SCT_PY_SHL, SCT_PY_SHR,
    SCT_PY_EQ, SCT_PY_NE, SCT_PY_LT, SCT_PY_LE, SCT_PY_GT, SCT_PY_GE
};

/* Around several operations in a row: the lock is taken once for all of them. */
void sct_py_begin(const sct_loc *loc);
void sct_py_end(void);

/* An exception of Python ends the program with E0514, its traceback, and the line at `loc`. */
sct_py sct_py_import(sct_str module, sct_str what, const sct_loc *loc); /* `what`: a name in it, or "" */
sct_py sct_py_attr(sct_py o, sct_str name, const sct_loc *loc);
void sct_py_set_attr(sct_py o, sct_str name, sct_py v, const sct_loc *loc);
/* The last arguments have the names in `names`, with commas between them. */
sct_py sct_py_call(sct_py f, sct_str names, const sct_py *args, int64_t n, const sct_loc *loc);
/* The same; after an exception, `failed` is true for what it gives, and the three functions below say what it was. */
sct_py sct_py_try_call(sct_py f, sct_str names, const sct_py *args, int64_t n, const sct_loc *loc);
bool sct_py_failed(sct_py o, const sct_loc *loc);
sct_str sct_py_error_kind(sct_py error, const sct_loc *loc);
sct_str sct_py_error_message(sct_py error, const sct_loc *loc);
sct_str sct_py_error_traceback(sct_py error, const sct_loc *loc);

sct_py sct_py_item(sct_py o, sct_py index, const sct_loc *loc);
void sct_py_set_item(sct_py o, sct_py index, sct_py v, const sct_loc *loc);
sct_py sct_py_tuple(const sct_py *items, int64_t n, const sct_loc *loc);
sct_py sct_py_slice(sct_py from, sct_py to, sct_py step, const sct_loc *loc);
sct_py sct_py_binary(int op, sct_py a, sct_py b, const sct_loc *loc);
sct_py sct_py_inplace(int op, sct_py a, sct_py b, const sct_loc *loc);
sct_py sct_py_neg(sct_py o, const sct_loc *loc);
sct_py sct_py_invert(sct_py o, const sct_loc *loc);
sct_py sct_py_iter(sct_py o, const sct_loc *loc);
sct_py sct_py_next(sct_py iterator, const sct_loc *loc); /* NULL: there is no more */
bool sct_py_there(sct_py o, const sct_loc *loc);         /* not NULL? */
bool sct_py_is_none(sct_py o, const sct_loc *loc);

bool sct_py_truth(sct_py o, const sct_loc *loc);
int64_t sct_py_len(sct_py o, const sct_loc *loc);
int64_t sct_py_to_int(sct_py o, const sct_loc *loc);
uint64_t sct_py_to_uint(sct_py o, const sct_loc *loc);
double sct_py_to_float(sct_py o, const sct_loc *loc);
sct_str sct_py_to_str(sct_py o, const sct_loc *loc);

sct_py sct_py_none(const sct_loc *loc);
sct_py sct_py_from_int(int64_t v, const sct_loc *loc);
sct_py sct_py_from_uint(uint64_t v, const sct_loc *loc);
sct_py sct_py_from_float(double v, const sct_loc *loc);
sct_py sct_py_from_bool(bool v, const sct_loc *loc);
sct_py sct_py_from_str(sct_str v, const sct_loc *loc);
sct_py sct_py_new_list(const sct_loc *loc);
sct_py sct_py_new_dict(const sct_loc *loc);
sct_py sct_py_new_set(const sct_loc *loc);
void sct_py_list_add(sct_py list, sct_py v, const sct_loc *loc);
void sct_py_set_add(sct_py set, sct_py v, const sct_loc *loc);

/* `try: ... except PyError as e:` (compiler/scepter-ir/src/lower/tries.rs). Between `try` and `end_try` an exception ends nothing: the
 * operation gives something harmless, and `raised` is true until `caught` takes the exception. `set_aside` and `put_back` are for
 * `__exit__` on the way: the exception that was there first stays. */
void sct_py_try(const sct_loc *loc);
void sct_py_end_try(const sct_loc *loc);
bool sct_py_raised(const sct_loc *loc);
sct_py sct_py_caught(const sct_loc *loc); /* for error_kind and so on; it ends the `try` too */
sct_py sct_py_set_aside(const sct_loc *loc);
void sct_py_put_back(sct_py error, const sct_loc *loc);

/* A function of the program that Python can call: it gets the tuple of its arguments. */
typedef sct_py (*sct_py_function)(sct_py arguments);
sct_py sct_py_func(sct_py_function f, sct_str name, int64_t count, const sct_loc *loc);

/* Tensors and arrays in the same memory (sct_py_tensor.c, only in programs with tensors). `dtype`: SCT_F32 ... */
sct_tensor sct_py_from_numpy(sct_py x, int dtype, const sct_loc *loc);
sct_tensor sct_py_from_torch(sct_py x, int dtype, const sct_loc *loc);
sct_py sct_py_numpy(sct_tensor t, const sct_loc *loc);
sct_py sct_py_torch(sct_tensor t, const sct_loc *loc);

/* ---- modules for Python (scepter build --python-module, docs/python-modules.md) ---- */

/* An argument that is wrong does not end anything: they give something harmless, and `wrong` is true from then on. `name`: that
 * of the argument, for the message. */
sct_py sct_py_argument(sct_py arguments, int64_t i, const sct_loc *loc);
sct_py sct_py_peek(sct_py arguments, int64_t i, const sct_loc *loc); /* only as long as `arguments` is there */
bool sct_py_given(sct_py arguments, int64_t i, const sct_loc *loc);
bool sct_py_wrong(const sct_loc *loc);
void sct_py_keep_int(int64_t v, const sct_loc *loc);
int64_t sct_py_kept_int(const sct_loc *loc);
void sct_py_keep_float(double v, const sct_loc *loc);
double sct_py_kept_float(const sct_loc *loc);
int64_t sct_py_arg_int(sct_py o, sct_str name, int64_t bits, const sct_loc *loc);
uint64_t sct_py_arg_uint(sct_py o, sct_str name, int64_t bits, const sct_loc *loc);
double sct_py_arg_float(sct_py o, sct_str name, const sct_loc *loc);
bool sct_py_arg_bool(sct_py o, sct_str name, const sct_loc *loc);
sct_str sct_py_arg_str(sct_py o, sct_str name, const sct_loc *loc);
sct_py sct_py_arg_items(sct_py o, sct_str name, sct_str what, const sct_loc *loc);
void *sct_py_arg_struct(sct_py o, sct_str name, sct_str type, const sct_loc *loc);
sct_py sct_py_from_struct(void *object, sct_str type, const sct_loc *loc);
sct_tensor sct_py_arg_tensor(sct_py o, sct_str name, int dtype, const sct_loc *loc);
sct_py sct_py_give_numpy(sct_tensor t, const sct_loc *loc);

/* Runs body(env, 0, 1) without the lock of Python; an error in it is an exception afterwards. */
void sct_py_run(void (*body)(void *const *env, int64_t lo, int64_t hi), void *const *env, int64_t lo, int64_t hi);

typedef struct sct_py_export {
    int kind;          /* the numbers of scepter_ir::ExportKind */
    const char *owner; /* the struct, or "" */
    const char *name;
    const char *doc;   /* with the signature in front, as Python wants it */
    sct_py_function f;
    int count;
    const char *const *params;
    const char *optional; /* a letter for each parameter: 1 if it may be missing */
} sct_py_export;
/* What PyInit_<name> returns. `init` computes the constants of the module; it may be NULL. */
void *sct_py_module(const char *name, const char *doc, const sct_py_export *all, int count, void (*init)(void));

/* For print and str: as Python shows it. `at` comes first and says where in the program that is. */
void sct_py_at(const sct_loc *loc);
void sct_py_format(sct_buf *b, sct_py o, int top);

/* For sct_py_tensor.c. An object of the bridge's own Python code (`_numpy` ...), called with `n` new references that it takes;
 * a new reference comes back, never NULL. `hold` and `let_go` are around everything. */
typedef struct sct_py_lock {
    int state; /* -1: the lock was there already */
    void *session; /* in a module: whose operation it is */
} sct_py_lock;
sct_py_lock sct_py_hold(const sct_loc *loc);
void sct_py_let_go(sct_py_lock lock);
void *sct_py_helper(const char *name, void *const *args, int n, sct_py_lock lock, const sct_loc *loc);
/* Between the two, objects of the program may be made or dropped in the middle of an operation (only a module needs that). */
void sct_py_own(sct_py_lock lock);
void sct_py_disown(void);
sct_py sct_py_wrap(void *new_reference);
void *sct_py_object(sct_py o); /* not a new reference */
void *sct_py_new_int(int64_t v);
void *sct_py_new_text(const char *text);
void *sct_py_new_tuple(void *const *items, int n); /* takes the references */
void *sct_py_item_at(void *tuple, int i);          /* not a new reference */
int64_t sct_py_int_of(void *o);
int64_t sct_py_count(void *o); /* how many items */
/* An object that calls `end(what)` when nobody in Python needs it any more. */
void *sct_py_keeper(void *what, void (*end)(void *what));
void sct_py_add_reference(void *o);
void sct_py_drop_reference(void *o); /* takes the lock itself */

#endif
