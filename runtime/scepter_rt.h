/* scepter_rt.h: the runtime API used by the C that the Scepter compiler generates.
 *
 * Small, portable C11 (plus a few GCC/clang builtins, with fallbacks). The hot paths (checked
 * arithmetic, list access, allocation) are `static inline` so that the C compiler can inline them
 * into the generated program; everything cold (errors, formatting, growing) is in scepter_rt.c.
 *
 * Two build modes, chosen with -D when the program is compiled:
 *   (default)       debug: integer overflow, bounds and division checks, call-depth limit.
 *   -DSCT_RELEASE   release: integer arithmetic wraps; bounds and division checks stay.
 *   -DSCT_UNCHECKED additionally drops the bounds and division checks (benchmarks only).
 * The error messages and codes (E05xx) are the ones the Python prototype prints.
 */
#ifndef SCEPTER_RT_H
#define SCEPTER_RT_H

#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(__GNUC__) || defined(__clang__)
#define SCT_NORETURN __attribute__((noreturn))
#define SCT_COLD __attribute__((cold, noinline))
#define SCT_LIKELY(x) __builtin_expect(!!(x), 1)
#define SCT_UNLIKELY(x) __builtin_expect(!!(x), 0)
#define SCT_UNREACHABLE() __builtin_unreachable()
#define SCT_UNUSED __attribute__((unused))
#else
#define SCT_NORETURN
#define SCT_COLD
#define SCT_LIKELY(x) (x)
#define SCT_UNLIKELY(x) (x)
#define SCT_UNREACHABLE() abort()
#define SCT_UNUSED
#endif

#ifdef SCT_UNCHECKED
#define SCT_CHECK_BOUNDS 0
#else
#define SCT_CHECK_BOUNDS 1
#endif

/* Is the 128-bit index `i` a position of a list of `n` items? (loop guards) */
#define SCT_WITHIN(i, n) ((i) >= 0 && (i) < (n))

/* The widest integer type: used for shifts, conversions and printing. */
typedef __int128 sct_i128;

/* ---- values ---- */

typedef uint8_t sct_none;           /* the type of `None` (always 0) */
typedef void (*sct_fn)(void);       /* a function value (`grad(f)`): only its type matters */
typedef struct sct_py_obj *sct_py;         /* runtime/python/sct_py.h */
typedef struct sct_tensor_obj *sct_tensor; /* runtime/tensor/sct_tensor.h */

extern int sct_par_active; /* a `par for` is running (see below) */

/* ---- heap objects: Atom Economy, layer 1 (precise reference counting) ---- */

struct sct_obj;

#if defined(SCT_MODULE) || defined(SCT_TEST)
#define SCT_RECOVER /* the program goes on after an error */
#endif

/* What the runtime needs to know about a kind of heap object: its name (for the leak report) and
 * how to drop the references it holds when it dies (NULL: it holds none). */
typedef void (*sct_visit)(struct sct_obj *child);
typedef struct sct_type {
    const char *name;
    void (*drop_children)(struct sct_obj *o);
    /* Cycle-capable kinds only (P3-M4): call `fn` on every cycle-capable child. NULL otherwise. */
    void (*each_child)(struct sct_obj *o, sct_visit fn);
#ifdef SCT_RECOVER
    /* Call `fn` on every object that this one has a reference to (sct_call_end). NULL: none; `fn` can get a NULL. */
    void (*each)(struct sct_obj *o, sct_visit fn);
#define SCT_EACH(f) , f
#else
#define SCT_EACH(f)
#endif
} sct_type;

/* What an object needs so that it can be freed if there is no memory for the rest of it */
#ifdef SCT_RECOVER
#define SCT_AFTER_ERROR(...) __VA_ARGS__
#else
#define SCT_AFTER_ERROR(...)
#endif

/* The header at the start of every heap object (structs, lists, string buffers, enum boxes). */
typedef struct sct_obj {
    uint32_t rc;      /* the number of references; the object is freed when it drops to 0 */
    uint8_t flags;    /* SCT_FLAG_* */
    uint8_t cls;      /* size class of the allocator (0: allocated with malloc directly) */
    uint16_t call;    /* which call has made it (sct_call), in programs that go on after an error */
    const sct_type *type;
#ifndef SCT_RELEASE
    /* debug builds: every live object is on a list, so a leak can be reported at exit */
    struct sct_obj *dbg_prev;
    struct sct_obj *dbg_next;
    const char *dbg_site;
#endif
} sct_obj;

/* An object of Python: it owns one reference to it. */
struct sct_py_obj {
    sct_obj hdr;
    void *ref;
};

/* A new object of `size` bytes (header included) with one reference. `site` names the function
 * that allocated it, for the leak report. */
void *sct_new(size_t size, const sct_type *type, const char *site);
void sct_free_obj(sct_obj *o);
void *sct_other_frees(void *list);

/* The object lives in a C local of the function that made it (escape analysis proved that no
 * reference outlives the function): when its count reaches 0 its children are dropped, nothing is
 * freed. */
#define SCT_FLAG_STACK 1u

extern uint64_t sct_stat_stack, sct_stat_system; /* `system`: how often memory was asked from the system */
static inline void sct_init_stack(sct_obj *o, const sct_type *type) {
    o->rc = 1;
    o->flags = SCT_FLAG_STACK;
    o->cls = 0;
    o->call = 0;
    o->type = type;
    if (!sct_par_active) sct_stat_stack++; /* a statistic: `par for` bodies are not counted */
}

/* Build with -DSCT_COUNT_RC to count every count change (docs/atom-economy-report.md). */
#ifdef SCT_COUNT_RC
extern uint64_t sct_stat_rc_ops;
#define SCT_COUNT_RC_OP() (sct_stat_rc_ops++)
#else
#define SCT_COUNT_RC_OP() ((void)0)
#endif

/* ---- `par for` (P3-M7, DQ-35, DQ-38) ----
 *
 * Counts are plain increments, except while a `par for` runs: then every thread (the main one
 * included) changes them with atomic instructions, because any object reachable from the loop's
 * captured values may be shared. `sct_par_active` is written only by the main thread, before the
 * workers start and after they all finished, so reading it needs no synchronization. */
#define SCT_PAR() SCT_UNLIKELY(sct_par_active)

/* Run `body(env, lo, hi)` on chunks of [lo, hi) on the thread pool (one thread per logical core,
 * SCEPTER_THREADS overrides; started on first use) and return when every chunk is done. A `par for`
 * inside a running one runs on the calling thread. */
typedef void (*sct_par_body)(void *const *env, int64_t lo, int64_t hi);
/* For a loop that waits for another thread: the core can do something else meanwhile. `turn` counts from 1. */
void sct_par_pause(int turn);
void sct_par_for(sct_par_body body, void *const *env, int64_t lo, int64_t hi);

/* The `with` blocks that are open. When an error ends the program, their `__exit__` runs first, the innermost one first: body(env, 0, 1),
 * where env[0] is the address of the variable that has the value. Its function is still on the stack then. */
void sct_with_push(sct_par_body body, void *const *env, int64_t lo, int64_t hi);
void sct_i_with_pop(void);
int sct_with_open(void);         /* how many there are */
extern void (*sct_before_close)(void); /* before an error calls `__exit__`: set by the bridge to Python */
void sct_with_close(int except); /* close all but the first `except` ones */
/* What sct_i_set_threads was last called with. */
int64_t sct_threads_wanted(void);
/* How many threads a loop that starts now gets. */
int64_t sct_par_threads(void);

/* ---- the processor ----
 *
 * Kernels exist for several kinds of processors. SCT_CPU_V2 to V4 are the levels x86-64-v2 to v4 of the x86-64 ABI:
 * SSE4.2; AVX2 with FMA and F16C; AVX-512 (F, BW, CD, DQ, VL). The others are the instructions that multiply numbers
 * of 8 bits and add up four products: AVX-VNNI, AVX512-VNNI, and `sdot` of ARM. */
enum { SCT_CPU_V2 = 1, SCT_CPU_V3 = 2, SCT_CPU_V4 = 4, SCT_CPU_VNNI = 8, SCT_CPU_VNNI512 = 16, SCT_CPU_DOT = 32 };

/* What the code of the file that includes this one was compiled for. */
#if defined(__SSE4_2__) && defined(__SSSE3__)
#define SCT_BUILT_V2 SCT_CPU_V2
#else
#define SCT_BUILT_V2 0
#endif
#if defined(__AVX2__) && defined(__FMA__) && defined(__F16C__)
#define SCT_BUILT_V3 SCT_CPU_V3
#else
#define SCT_BUILT_V3 0
#endif
#if defined(__AVX512F__) && defined(__AVX512BW__) && defined(__AVX512DQ__) && defined(__AVX512VL__)
#define SCT_BUILT_V4 SCT_CPU_V4
#else
#define SCT_BUILT_V4 0
#endif
#if defined(__AVXVNNI__)
#define SCT_BUILT_VNNI SCT_CPU_VNNI
#else
#define SCT_BUILT_VNNI 0
#endif
#if defined(__AVX512VNNI__) && defined(__AVX512VL__)
#define SCT_BUILT_VNNI512 SCT_CPU_VNNI512
#else
#define SCT_BUILT_VNNI512 0
#endif
#if defined(__ARM_FEATURE_DOTPROD)
#define SCT_BUILT_DOT SCT_CPU_DOT
#else
#define SCT_BUILT_DOT 0
#endif
#define SCT_CPU_BUILT \
    (SCT_BUILT_V2 | SCT_BUILT_V3 | SCT_BUILT_V4 | SCT_BUILT_VNNI | SCT_BUILT_VNNI512 | SCT_BUILT_DOT)

/* What this processor can do, and the system lets a program use. */
unsigned sct_cpu_has(void);
/* Its name, as it gives it itself. */
const char *sct_cpu_name(void);
/* In bytes, 0 if unknown. On a chip with fast and slow cores: the smaller first-level cache, and the smaller part of a
 * second-level cache for each thread that shares it; `l2_core`: for each core. */
typedef struct sct_caches {
    int64_t l1, l2, l3, l2_core;
} sct_caches;
sct_caches sct_cpu_caches(void);
/* Ends the program with a message when this processor does not have all of these. */
void sct_cpu_require(unsigned needed);
/* A function that runs on every processor, in a file that is compiled for a special one. It must not call `printf`,
 * `memcpy` and their relatives: on systems that check them (_FORTIFY_SOURCE, the default of gcc on Ubuntu) these are
 * inline functions of the special kind, and gcc refuses to put them in here. `fputs` and `__builtin_memcpy` are fine. */
#if defined(__x86_64__)
#define SCT_BASELINE __attribute__((target("no-avx,no-bmi,no-bmi2")))
#else
#define SCT_BASELINE
#endif
/* Which kernels the program uses, for people: "avx2-vnni"; "" without tensors. */
extern const char *sct_cpu_kernels;

static inline void sct_dup(sct_obj *o) {
    if (o != NULL) {
        SCT_COUNT_RC_OP();
        if (SCT_PAR()) __atomic_fetch_add(&o->rc, 1u, __ATOMIC_RELAXED);
        else o->rc++;
    }
}

/* The count after one reference is given up. */
static inline uint32_t sct_rc_dec(sct_obj *o) {
    return SCT_PAR() ? __atomic_sub_fetch(&o->rc, 1u, __ATOMIC_ACQ_REL) : --o->rc;
}

static inline void sct_drop(sct_obj *o) {
    if (o != NULL) {
        SCT_COUNT_RC_OP();
        if (sct_rc_dec(o) == 0) sct_free_obj(o);
    }
}

/* ---- cycles (P3-M4): synchronous trial deletion (Bacon and Rajan, 2001) ----
 *
 * Only objects of cycle-capable kinds (the compiler proves which kinds can be on a reference loop)
 * use `sct_drop_cyc`; every other drop is the plain `sct_drop` above and pays nothing. When a
 * cycle-capable object survives a drop, it may now be the last thing keeping a garbage cycle
 * alive, so it is remembered as a possible root. When enough roots pile up (and at exit), the
 * collector subtracts the references that roots and their children hold on each other: whatever
 * drops to zero is referenced only from inside the group, and is garbage. */
#define SCT_FLAG_BUFFERED 2u /* in the list of possible roots */
#define SCT_FLAG_ZOMBIE 4u   /* count reached 0 while buffered: children dropped, memory kept */
#define SCT_COLOR_SHIFT 3     /* two bits: black (in use), gray, white (garbage), purple */

void sct_possible_root(sct_obj *o);
void sct_collect_cycles(void);
extern uint64_t sct_stat_cycles_freed, sct_stat_collections;

static inline void sct_drop_cyc(sct_obj *o) {
    if (o != NULL) {
        SCT_COUNT_RC_OP();
        if (sct_rc_dec(o) == 0) sct_free_obj(o);
        else sct_possible_root(o);
    }
}

/* Debug builds: at the end of `main`, report every object still alive and exit with 71. */
void sct_rt_exit(void);
/* A program from `scepter build --profile`: write `counts` when it ends, to the file SCEPTER_PROFILE or `file`. `names` has a
 * line for every function: its name, a hash, and how many counters it has. */
void sct_profile_start(const char *names, const char *file, const uint64_t *counts);

/* Statistics for docs/atom-economy-report.md (debug builds count, release builds do not). */
extern uint64_t sct_stat_allocs, sct_stat_frees, sct_stat_reuses, sct_stat_live, sct_stat_peak;

/* An immutable UTF-8 string: a pointer and a length in bytes, not zero-terminated, and the heap
 * object that owns the bytes (NULL for a literal in the program, which lives forever). */
typedef struct sct_str {
    const char *ptr;
    int64_t len;
    sct_obj *owner;
} sct_str;

#define SCT_STR(literal, n) ((sct_str){(literal), (n), NULL})

static inline void sct_str_dup(sct_str s) { sct_dup(s.owner); }
static inline void sct_str_drop(sct_str s) { sct_drop(s.owner); }

/* A string object: the header, the size of its byte buffer and how much of the buffer is used. */
typedef struct sct_strobj {
    sct_obj hdr;
    int64_t cap;
    int64_t used;
} sct_strobj;

/* memcpy and memcmp for text, where most lengths are tiny: a call into the C library costs more than
 * the copy (on Windows it goes through a DLL). Up to 16 bytes are two loads that may overlap. */
static inline void sct_copy(char *d, const char *s, size_t n) {
    uint64_t a, b;
    uint32_t c, e;
    if (n > 16) {
        memcpy(d, s, n);
    } else if (n >= 8) {
        memcpy(&a, s, 8), memcpy(&b, s + n - 8, 8);
        memcpy(d, &a, 8), memcpy(d + n - 8, &b, 8);
    } else if (n >= 4) {
        memcpy(&c, s, 4), memcpy(&e, s + n - 4, 4);
        memcpy(d, &c, 4), memcpy(d + n - 4, &e, 4);
    } else if (n > 0) {
        char x = s[0], y = s[n / 2], z = s[n - 1];
        d[0] = x, d[n / 2] = y, d[n - 1] = z;
    }
}

static inline bool sct_bytes_eq(const char *p, const char *q, size_t n) {
    uint64_t a, b, c, d;
    uint32_t e, f, g, h;
    if (n > 16) return memcmp(p, q, n) == 0;
    if (n >= 8) {
        memcpy(&a, p, 8), memcpy(&b, q, 8), memcpy(&c, p + n - 8, 8), memcpy(&d, q + n - 8, 8);
        return ((a ^ b) | (c ^ d)) == 0;
    }
    if (n >= 4) {
        memcpy(&e, p, 4), memcpy(&f, q, 4), memcpy(&g, p + n - 4, 4), memcpy(&h, q + n - 4, 4);
        return ((e ^ f) | (g ^ h)) == 0;
    }
    return n == 0 || (p[0] == q[0] && p[n / 2] == q[n / 2] && p[n - 1] == q[n - 1]);
}

/* `a + b` where the caller gives up its reference to `a` (`s = s + x`, `s += x`). When nobody else
 * holds `a` and its buffer has room, the bytes are appended in place: a loop that builds a string
 * is linear instead of quadratic. */
sct_str sct_str_append_slow(sct_str a, sct_str b);
static inline sct_str sct_str_append(sct_str a, sct_str b) {
    sct_strobj *o = (sct_strobj *)a.owner;
    int64_t n = a.len + b.len;
    /* In place: only we hold the buffer, `a` is all of it, and the new bytes fit. When `b` is `a`
     * itself, the source and destination ranges do not overlap. */
    if (o != NULL && o->hdr.rc == 1 && a.len == o->used && a.ptr == (const char *)(o + 1) &&
        n <= o->cap) {
        sct_copy((char *)a.ptr + a.len, b.ptr, (size_t)b.len);
        o->used = n;
        a.len = n;
#if !defined(SCT_RELEASE) || defined(SCT_COUNT_RC)
        if (!sct_par_active) sct_stat_reuses++;
#endif
        return a;
    }
    return sct_str_append_slow(a, b);
}

/* ---- source locations and run-time errors ---- */

/* Where a run-time error points: the file, the position, the width of the underline and the text of
 * the source line, exactly what the compiler's own diagnostics show. */
typedef struct sct_loc {
    const char *file;
    int32_t line;
    int32_t col;
    int32_t width;
    const char *text;
} sct_loc;

/* Print `error[code]: title`, the source excerpt and the label, then exit with status 70. */
SCT_NORETURN SCT_COLD void sct_panic(const char *code, const char *title, const sct_loc *loc,
                                     const char *label);
SCT_NORETURN SCT_COLD void sct_overflow(const sct_loc *loc, const char *type_name);
SCT_NORETURN SCT_COLD void sct_div_zero(const sct_loc *loc);
SCT_NORETURN SCT_COLD void sct_index_error(const sct_loc *loc, sct_i128 index, int64_t len);
SCT_NORETURN SCT_COLD void sct_stack_overflow(const sct_loc *loc);
SCT_NORETURN SCT_COLD void sct_bad_shift(const sct_loc *loc, sct_i128 amount);
SCT_NORETURN SCT_COLD void sct_neg_exponent(const sct_loc *loc);
SCT_NORETURN SCT_COLD void sct_convert_overflow(const sct_loc *loc, const char *type_name,
                                                sct_i128 value);
SCT_NORETURN SCT_COLD void sct_convert_nonfinite(const sct_loc *loc, const char *type_name,
                                                 double value);
SCT_NORETURN SCT_COLD void sct_convert_toobig(const sct_loc *loc, const char *type_name,
                                              double value);
SCT_NORETURN SCT_COLD void sct_float_pow_error(const sct_loc *loc, int kind);
SCT_NORETURN SCT_COLD void sct_internal(const char *what);

/* The call depth (debug builds): a call that would make it deeper than the limit is E0504. Release
 * builds do not count calls; a runaway recursion there ends in the operating system's stack limit. */
/* Calls are not counted while a `par for` runs: the counter is not per thread (thread-local storage
 * crashes with some MinGW clang set-ups), so a runaway recursion in a `par for` body hits the stack
 * limit instead of E0504. */
extern int64_t sct_depth;
#define SCT_MAX_DEPTH 2500
#ifdef SCT_RELEASE
#define SCT_CALL_ENTER(loc) ((void)0)
#define SCT_CALL_EXIT() ((void)0)
#else
#define SCT_CALL_ENTER(loc)                                                                \
    do {                                                                                   \
        if (!sct_par_active && SCT_UNLIKELY(++sct_depth > SCT_MAX_DEPTH)) sct_stack_overflow(loc); \
    } while (0)
#define SCT_CALL_EXIT() ((void)(sct_par_active || --sct_depth))
#endif

/* Release builds that have to survive an error (modules for Python, tests): before a call of a function that can call itself. It
 * looks at the address, because to count would cost more. `sct_stack_low` is UINTPTR_MAX until the first such call. */
extern uintptr_t sct_stack_low;
SCT_COLD void sct_stack_check(uintptr_t here, const sct_loc *loc);
uintptr_t sct_stack_end(void); /* the lowest address of the stack of this thread; 0: not known */
#define SCT_CALL_DEEP(loc)                                                 \
    do {                                                                   \
        const uintptr_t sct_here = (uintptr_t)__builtin_frame_address(0);  \
        if (SCT_UNLIKELY(sct_here < sct_stack_low)) sct_stack_check(sct_here, loc); \
    } while (0)

/* Control reached a place the compiler proved impossible: a bug, so say so in debug builds. */
#ifdef SCT_RELEASE
#define sct_unreachable() SCT_UNREACHABLE()
#else
#define sct_unreachable() sct_internal("unreachable code was reached")
#endif

/* Memory for list buffers (not objects themselves): malloc that stops the program when it fails. */
SCT_NORETURN void sct_out_of_memory(void);
void *sct_xrealloc(void *p, size_t n);

/* Start-up: binary stdout, a big buffer. Called by the generated `main`. */
void sct_rt_init(int argc, char **argv);

/* ---- strings ---- */

sct_str sct_str_concat(sct_str a, sct_str b);
int64_t sct_str_len(sct_str s); /* length in characters (code points), like Python's len() */

static inline int sct_str_cmp(sct_str a, sct_str b) {
    int64_t n = a.len < b.len ? a.len : b.len;
    int c = n ? memcmp(a.ptr, b.ptr, (size_t)n) : 0;
    if (c != 0) return c < 0 ? -1 : 1;
    return a.len < b.len ? -1 : (a.len > b.len ? 1 : 0);
}

static inline bool sct_str_eq(sct_str a, sct_str b) {
    return a.len == b.len && sct_bytes_eq(a.ptr, b.ptr, (size_t)a.len);
}

/* ---- text buffers and value formatting (print, str) ---- */

typedef struct sct_buf {
    char *data;
    size_t len;
    size_t cap;
} sct_buf;

void sct_buf_grow(sct_buf *b, size_t extra);

static inline void sct_buf_putn(sct_buf *b, const char *s, size_t n) {
    if (b->cap - b->len < n) sct_buf_grow(b, n);
    memcpy(b->data + b->len, s, n);
    b->len += n;
}

static inline void sct_buf_puts(sct_buf *b, const char *s) { sct_buf_putn(b, s, strlen(s)); }

static inline void sct_buf_putc(sct_buf *b, char c) {
    if (b->cap - b->len < 1) sct_buf_grow(b, 1);
    b->data[b->len++] = c;
}

void sct_buf_i64(sct_buf *b, int64_t v);
void sct_buf_u64(sct_buf *b, uint64_t v);
void sct_buf_i128(sct_buf *b, sct_i128 v);
void sct_buf_f64(sct_buf *b, double v); /* Python's repr() of a float */
void sct_buf_f32(sct_buf *b, float v);  /* shortest text that reads back as the same 32-bit float */
void sct_buf_bool(sct_buf *b, bool v);
void sct_buf_str(sct_buf *b, sct_str s, int top); /* raw at the top level, quoted inside values */

/* The shared buffer `print` writes a line into; `sct_print_end` writes it and a newline. */
extern sct_buf sct_print_buf;
extern int sct_fmt_depth; /* structs inside of structs in what is being printed */
void sct_print_end(void);
/* Turn the contents of `b` into a new string (one reference) and clear `b`. */
sct_str sct_buf_take(sct_buf *b);

/* ---- lists: one typed list per element type, defined by SCT_DEFINE_LIST ---- */

/* `NAME` has been forward-declared as `typedef struct NAME NAME;`. A list is a heap object used
 * through a pointer, so `ys = xs` makes two names for the same list, like a Python list. `TYPE` is
 * its `sct_type` (whose drop_children drops the elements and frees `data`), `DUP` a statement-like
 * macro that adds a reference to one element (empty for numbers). */
#define SCT_DEFINE_LIST(NAME, T, TYPE, DUP)                                               \
    struct NAME {                                                                         \
        sct_obj hdr;                                                                      \
        T *data;                                                                          \
        int64_t len;                                                                      \
        int64_t cap;                                                                      \
    };                                                                                    \
    static inline SCT_UNUSED NAME *NAME##_new(int64_t n, const char *site) {              \
        NAME *l = (NAME *)sct_new(sizeof(NAME), &TYPE, site);                             \
        SCT_AFTER_ERROR(l->data = NULL; l->len = l->cap = 0;)                             \
        l->data = n > 0 ? (T *)sct_xrealloc(NULL, (size_t)n * sizeof(T)) : NULL;          \
        l->len = n;                                                                       \
        l->cap = n;                                                                       \
        return l;                                                                         \
    }                                                                                     \
    static inline SCT_UNUSED void NAME##_grow(NAME *l) {                                  \
        int64_t nc = l->cap > 0 ? l->cap * 2 : 4;                                         \
        l->data = (T *)sct_xrealloc(l->data, (size_t)nc * sizeof(T));                     \
        l->cap = nc;                                                                      \
    }                                                                                     \
    static inline SCT_UNUSED void NAME##_append(NAME *l, T v) {                           \
        if (SCT_UNLIKELY(l->len == l->cap)) NAME##_grow(l);                               \
        l->data[l->len++] = v;                                                            \
    }                                                                                     \
    static inline SCT_UNUSED NAME *NAME##_copy(const NAME *l, const char *site) {         \
        NAME *c = NAME##_new(l->len, site);                                               \
        for (int64_t i = 0; i < l->len; i++) {                                            \
            c->data[i] = l->data[i];                                                      \
            DUP(c->data[i]);                                                              \
        }                                                                                 \
        return c;                                                                         \
    }

/* The list methods of std.list (P3-M5), for any item type. `DUP`/`DROP` add or give up the
 * reference an item holds (empty for plain values). Each matches the prototype's list_method. */
#define SCT_DEFINE_LIST_METHODS(NAME, T, DUP, DROP)                                      \
    static inline SCT_UNUSED T NAME##_pop(NAME *l, const sct_loc *loc) {                  \
        if (SCT_UNLIKELY(l->len == 0))                                                    \
            sct_panic("E0502", "index out of range", loc, "the list is empty");           \
        return l->data[--l->len]; /* the list's reference goes to the caller */           \
    }                                                                                     \
    /* Python's rule: a negative index counts from the end; out of range is clamped. */   \
    static inline SCT_UNUSED void NAME##_insert(NAME *l, int64_t i, T v) {                \
        if (i < 0) i += l->len;                                                           \
        if (i < 0) i = 0;                                                                 \
        if (i > l->len) i = l->len;                                                       \
        if (l->len == l->cap) NAME##_grow(l);                                             \
        memmove(l->data + i + 1, l->data + i, (size_t)(l->len - i) * sizeof(T));          \
        l->data[i] = v;                                                                   \
        l->len++;                                                                         \
    }                                                                                     \
    static inline SCT_UNUSED void NAME##_remove_at(NAME *l, int64_t i) {                  \
        T gone = l->data[i];                                                              \
        memmove(l->data + i, l->data + i + 1, (size_t)(l->len - i - 1) * sizeof(T));      \
        l->len--;                                                                         \
        (void)gone; /* plain items have nothing to drop */                                \
        DROP(gone);                                                                       \
    }                                                                                     \
    static inline SCT_UNUSED void NAME##_reverse(NAME *l) {                               \
        for (int64_t i = 0, j = l->len - 1; i < j; i++, j--) {                            \
            T t = l->data[i];                                                             \
            l->data[i] = l->data[j];                                                      \
            l->data[j] = t;                                                               \
        }                                                                                 \
    }                                                                                     \
    static inline SCT_UNUSED void NAME##_clear(NAME *l) {                                 \
        int64_t n = l->len;                                                               \
        l->len = 0; /* first, so a drop that reaches this list sees it empty */           \
        for (int64_t i = 0; i < n; i++) DROP(l->data[i]);                                 \
    }                                                                                     \
    /* `other` may be `l` itself: read its length once, its items through l->data. */     \
    static inline SCT_UNUSED void NAME##_extend(NAME *l, NAME *other) {                   \
        int64_t n = other->len;                                                           \
        for (int64_t i = 0; i < n; i++) {                                                 \
            T v = other->data[i];                                                         \
            DUP(v);                                                                       \
            NAME##_append(l, v);                                                          \
        }                                                                                 \
    }

/* `index`, `contains` and `remove` for items with `==` (numbers, bool, str). */
#define SCT_DEFINE_LIST_EQ(NAME, T, EQ)                                                   \
    static inline SCT_UNUSED int64_t NAME##_index(NAME *l, T v) {                         \
        for (int64_t i = 0; i < l->len; i++)                                              \
            if (EQ(l->data[i], v)) return i;                                              \
        return -1;                                                                        \
    }                                                                                     \
    static inline SCT_UNUSED bool NAME##_contains(NAME *l, T v) {                         \
        return NAME##_index(l, v) >= 0;                                                   \
    }                                                                                     \
    static inline SCT_UNUSED bool NAME##_remove(NAME *l, T v) {                           \
        int64_t i = NAME##_index(l, v);                                                   \
        if (i < 0) return false;                                                          \
        NAME##_remove_at(l, i);                                                           \
        return true;                                                                      \
    }

/* `sort` for items with an order (numbers, str): a stable merge sort, so equal items keep their
 * order exactly as in Python (it matters for -0.0 and 0.0, which are equal but print apart). */
#define SCT_DEFINE_LIST_SORT(NAME, T, LESS)                                               \
    static inline SCT_UNUSED void NAME##_sort(NAME *l) {                                  \
        int64_t n = l->len;                                                               \
        if (n < 2) return;                                                                \
        T *a = l->data;                                                                   \
        T *b = (T *)sct_xrealloc(NULL, (size_t)n * sizeof(T));                            \
        for (int64_t width = 1; width < n; width *= 2) {                                  \
            for (int64_t lo = 0; lo < n; lo += 2 * width) {                               \
                int64_t mid = lo + width < n ? lo + width : n;                            \
                int64_t hi = lo + 2 * width < n ? lo + 2 * width : n;                     \
                int64_t i = lo, j = mid, k = lo;                                          \
                while (i < mid && j < hi) b[k++] = LESS(a[j], a[i]) ? a[j++] : a[i++];    \
                while (i < mid) b[k++] = a[i++];                                          \
                while (j < hi) b[k++] = a[j++];                                           \
            }                                                                             \
            T *t = a;                                                                     \
            a = b;                                                                        \
            b = t;                                                                        \
        }                                                                                 \
        if (a != l->data) {                                                               \
            memcpy(l->data, a, (size_t)n * sizeof(T));                                    \
            b = a;                                                                        \
        }                                                                                 \
        free(b);                                                                          \
    }

/* ---- dict[K, V] and set[T] (P3-M5) ----
 * A compact hash map, like CPython's dict: entries are appended to an array in insertion order
 * (iteration walks it, so the order is deterministic), and an open-addressing index (linear
 * probing; -1 empty, -2 deleted) maps hashes to entries. A removed entry stays as a dead slot until
 * the next rebuild. A set is a dict whose values are `bool`. Keys are integers, bool or str. */
static inline uint64_t sct_hash_u64(uint64_t x) { /* splitmix64's finalizer */
    x ^= x >> 30;
    x *= 0xbf58476d1ce4e5b9ULL;
    x ^= x >> 27;
    x *= 0x94d049bb133111ebULL;
    return x ^ (x >> 31);
}
/* The positions count up in size_t: a compiler that inlines this for a string of known length can
 * then see that every read stays inside it (with int64_t, GCC reports a negative range instead). */
static inline uint64_t sct_hash_str(sct_str s) { /* eight bytes at a time, then mixed */
    const size_t n = (size_t)s.len;
    uint64_t h = 0xcbf29ce484222325ULL ^ (uint64_t)s.len, w;
    size_t i = 0;
    for (; i + 8 <= n; i += 8) {
        memcpy(&w, s.ptr + i, 8);
        h = (h ^ w) * 0x9e3779b97f4a7c15ULL;
        h ^= h >> 32;
    }
    for (w = 0; i < n; i++) w = w << 8 | (unsigned char)s.ptr[i];
    return sct_hash_u64(h ^ w);
}
#define SCT_HASH_INT(k) sct_hash_u64((uint64_t)(k))
#define SCT_HASH_STR(k) sct_hash_str(k)

#define SCT_DEFINE_DICT(NAME, K, V, TYPE, HASH, EQ, DUPK, DROPK, DUPV, DROPV)             \
    typedef struct NAME##_entry {                                                         \
        K key;                                                                            \
        V val;                                                                            \
        uint64_t hash : 63; /* its lower bits */                                          \
        uint64_t live : 1;                                                                \
    } NAME##_entry;                                                                       \
    struct NAME {                                                                         \
        sct_obj hdr;                                                                      \
        NAME##_entry *e; /* entries in insertion order, dead ones included */             \
        int64_t n;       /* entries used */                                               \
        int64_t cap;     /* entries allocated */                                          \
        int64_t len;     /* live entries */                                               \
        int32_t *idx;    /* the index: entry number, -1 empty, -2 deleted */              \
        int64_t mask;    /* index size - 1 (a power of two), -1 without an index */       \
        int64_t last;    /* the entry found last: a hint, checked at every use */         \
    };                                                                                    \
    static inline SCT_UNUSED NAME *NAME##_new(const char *site) {                         \
        NAME *m = (NAME *)sct_new(sizeof(NAME), &TYPE, site);                             \
        m->e = NULL;                                                                      \
        m->n = m->cap = m->len = 0;                                                       \
        m->idx = NULL;                                                                    \
        m->mask = -1;                                                                     \
        m->last = 0;                                                                      \
        return m;                                                                         \
    }                                                                                     \
    /* The index slot holding key `k` (hash `h`), or -1. */                               \
    static inline SCT_UNUSED int64_t NAME##_slot(NAME *m, K k, uint64_t h) {              \
        if (m->idx == NULL) return -1;                                                    \
        for (int64_t i = (int64_t)(h & (uint64_t)m->mask);; i = (i + 1) & m->mask) {      \
            int64_t j = m->idx[i];                                                        \
            if (j == -1) return -1;                                                       \
            if (j >= 0 && m->e[j].hash == (h << 1 >> 1) && EQ(m->e[j].key, k)) return i;  \
        }                                                                                 \
    }                                                                                     \
    /* Drop dead entries and build an index for `cap` entries (at most half full). */     \
    static SCT_UNUSED void NAME##_rebuild(NAME *m, int64_t cap) {                         \
        if (cap > INT32_MAX) sct_out_of_memory(); /* more than the index can count */     \
        /* First the memory: if there is none, a program that goes on has the dict as it was. */\
        const int64_t room = cap > m->cap ? cap : m->cap;                                 \
        if (room > m->cap)                                                                \
            m->e = (NAME##_entry *)sct_xrealloc(m->e, (size_t)room * sizeof(NAME##_entry));\
        int64_t size = 8;                                                                 \
        while (size < 2 * room) size *= 2;                                                \
        int32_t *const idx = (int32_t *)sct_xrealloc(NULL, (size_t)size * sizeof(int32_t));\
        free(m->idx);                                                                     \
        m->idx = idx;                                                                     \
        m->cap = room;                                                                    \
        int64_t w = 0;                                                                    \
        for (int64_t r = 0; r < m->n; r++)                                                \
            if (m->e[r].live) m->e[w++] = m->e[r];                                        \
        m->n = w;                                                                         \
        for (int64_t i = 0; i < size; i++) m->idx[i] = -1;                                \
        m->mask = size - 1;                                                               \
        for (int64_t j = 0; j < m->n; j++) {                                              \
            int64_t i = (int64_t)(m->e[j].hash & (uint64_t)m->mask);                      \
            while (m->idx[i] != -1) i = (i + 1) & m->mask;                                \
            m->idx[i] = (int32_t)j;                                                       \
        }                                                                                 \
    }                                                                                     \
    /* The entry of key `k`, or -1. `m[k] = f(m[k])` looks a key up twice, and a loop over */ \
    /* the keys looks up each next one: try the last entry and the one after it before */ \
    /* hashing. The hint is atomic: `par for` bodies may read one map together. */        \
    static inline SCT_UNUSED int64_t NAME##_entry_of(NAME *m, K k) {                      \
        int64_t j = __atomic_load_n(&m->last, __ATOMIC_RELAXED);                          \
        if (j < m->n && m->e[j].live && EQ(m->e[j].key, k)) return j;                     \
        if (++j < m->n && m->e[j].live && EQ(m->e[j].key, k)) {                           \
            __atomic_store_n(&m->last, j, __ATOMIC_RELAXED);                              \
            return j;                                                                     \
        }                                                                                 \
        int64_t s = NAME##_slot(m, k, HASH(k));                                           \
        if (s < 0) return -1;                                                             \
        j = m->idx[s];                                                                    \
        __atomic_store_n(&m->last, j, __ATOMIC_RELAXED);                                  \
        return j;                                                                         \
    }                                                                                     \
    static inline SCT_UNUSED V *NAME##_find(NAME *m, K k) {                               \
        int64_t j = NAME##_entry_of(m, k);                                                \
        return j < 0 ? NULL : &m->e[j].val;                                               \
    }                                                                                     \
    /* m[k] = v, taking over the caller's references to k and v. */                       \
    static SCT_UNUSED void NAME##_set(NAME *m, K k, V v) {                                \
        int64_t at = NAME##_entry_of(m, k);                                               \
        if (at >= 0) { /* the key stays where it is; the new key reference is not needed */ \
            NAME##_entry *en = &m->e[at];                                                 \
            V old = en->val;                                                              \
            en->val = v;                                                                  \
            DROPK(k);                                                                     \
            DROPV(old);                                                                   \
            (void)old;                                                                    \
            return;                                                                       \
        }                                                                                 \
        uint64_t h = HASH(k);                                                             \
        if (m->n == m->cap) NAME##_rebuild(m, m->len + 1 > 4 ? 2 * (m->len + 1) : 8);     \
        int64_t j = m->n++;                                                               \
        m->e[j].key = k;                                                                  \
        m->e[j].val = v;                                                                  \
        m->e[j].hash = h << 1 >> 1;                                                       \
        m->e[j].live = 1;                                                                 \
        m->len++;                                                                         \
        int64_t i = (int64_t)(h & (uint64_t)m->mask);                                     \
        while (m->idx[i] >= 0) i = (i + 1) & m->mask; /* reuse a deleted slot */          \
        m->idx[i] = (int32_t)j;                                                           \
    }                                                                                     \
    static SCT_UNUSED bool NAME##_remove(NAME *m, K k) {                                  \
        int64_t s = NAME##_slot(m, k, HASH(k));                                           \
        if (s < 0) return false;                                                          \
        NAME##_entry *en = &m->e[m->idx[s]];                                              \
        m->idx[s] = -2;                                                                   \
        en->live = 0;                                                                     \
        m->len--;                                                                         \
        DROPK(en->key);                                                                   \
        DROPV(en->val);                                                                   \
        return true;                                                                      \
    }                                                                                     \
    static SCT_UNUSED void NAME##_clear(NAME *m) {                                        \
        int64_t n = m->n;                                                                 \
        m->n = m->len = 0; /* first, so a drop that reaches this map sees it empty */     \
        for (int64_t i = 0; i <= m->mask; i++) m->idx[i] = -1;                            \
        for (int64_t j = 0; j < n; j++) {                                                 \
            if (m->e[j].live) {                                                           \
                DROPK(m->e[j].key);                                                       \
                DROPV(m->e[j].val);                                                       \
            }                                                                             \
        }                                                                                 \
    }                                                                                     \
    static SCT_UNUSED NAME *NAME##_copy(NAME *m, const char *site) {                      \
        NAME *c = NAME##_new(site);                                                       \
        for (int64_t j = 0; j < m->n; j++) {                                              \
            if (!m->e[j].live) continue;                                                  \
            K k = m->e[j].key;                                                            \
            V v = m->e[j].val;                                                            \
            DUPK(k);                                                                      \
            DUPV(v);                                                                      \
            NAME##_set(c, k, v);                                                          \
        }                                                                                 \
        return c;                                                                         \
    }

#define SCT_LESS_NUM(a, b) ((a) < (b))
#define SCT_EQ_NUM(a, b) ((a) == (b))
#define SCT_LESS_STR(a, b) (sct_str_cmp((a), (b)) < 0)
#define SCT_EQ_STR(a, b) sct_str_eq((a), (b))

/* A bounds check for `index` into a list of `len` items; `index` may be any integer type. */
#define SCT_CHECK_INDEX(index, len, loc)                                                  \
    do {                                                                                  \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY((uint64_t)(index) >= (uint64_t)(len)))       \
            sct_index_error((loc), (sct_i128)(index), (len));                             \
    } while (0)

/* ---- vec[T, N]: SIMD vectors of f32 or f64 (DQ-37) ----
 * A value is a plain array, so it has no special alignment and may be passed and stored anywhere;
 * the arithmetic goes through GCC and clang vector types, which become registers. The sum adds the
 * two halves until one lane is left. */
#define SCT_VEC_OP(NAME, OP, SYM) \
    static inline SCT_UNUSED NAME NAME##_##OP(NAME a, NAME b) { \
        NAME##_simd r = NAME##_in(a) SYM NAME##_in(b); \
        return NAME##_out(&r); \
    }
#define SCT_DEFINE_VEC(NAME, T, N)                                                       \
    typedef struct NAME { T v[N]; } NAME;                                                \
    typedef T NAME##_simd __attribute__((vector_size(N * sizeof(T))));                   \
    static inline NAME##_simd NAME##_in(NAME a) {                                        \
        NAME##_simd s;                                                                   \
        memcpy(&s, &a, sizeof s);                                                        \
        return s;                                                                        \
    }                                                                                    \
    static inline NAME NAME##_out(NAME##_simd *s) {                                      \
        NAME a;                                                                          \
        memcpy(&a, s, sizeof a);                                                         \
        return a;                                                                        \
    }                                                                                    \
    SCT_VEC_OP(NAME, add, +)                                                             \
    SCT_VEC_OP(NAME, sub, -)                                                             \
    SCT_VEC_OP(NAME, mul, *)                                                             \
    SCT_VEC_OP(NAME, div, /)                                                             \
    static inline SCT_UNUSED NAME NAME##_fill(T x) {                                     \
        NAME a;                                                                          \
        for (int i = 0; i < N; i++) a.v[i] = x;                                          \
        return a;                                                                        \
    }                                                                                    \
    static inline SCT_UNUSED T NAME##_max(NAME a) {                                      \
        for (int n = N / 2; n > 0; n /= 2)                                               \
            for (int i = 0; i < n; i++)                                                  \
                a.v[i] = a.v[i] > a.v[i + n] || a.v[i] != a.v[i] ? a.v[i] : a.v[i + n];  \
        return a.v[0];                                                                   \
    }                                                                                    \
    static inline SCT_UNUSED T NAME##_min(NAME a) {                                      \
        for (int n = N / 2; n > 0; n /= 2)                                               \
            for (int i = 0; i < n; i++)                                                  \
                a.v[i] = a.v[i] < a.v[i + n] || a.v[i] != a.v[i] ? a.v[i] : a.v[i + n];  \
        return a.v[0];                                                                   \
    }                                                                                    \
    static inline SCT_UNUSED T NAME##_sum(NAME a) {                                      \
        for (int n = N / 2; n > 0; n /= 2)                                               \
            for (int i = 0; i < n; i++) a.v[i] += a.v[i + n];                            \
        return a.v[0];                                                                   \
    }

/* Comparisons give a mask: whole-number lanes of the same width, all ones where it holds and zero
 * elsewhere (DQ-66). `select` then picks lane by lane. `&`, `|` and `^` are for whole numbers only,
 * and `fma` rounds `a * b + c` once (the program is compiled with -ffp-contract=off, so plain
 * arithmetic never fuses by itself). */
#define SCT_VEC_CMP(NAME, MASK, OP, SYM)                                                 \
    static inline SCT_UNUSED MASK NAME##_##OP(NAME a, NAME b) {                          \
        NAME##_simd c = NAME##_in(a) SYM NAME##_in(b);                                   \
        MASK r;                                                                          \
        memcpy(&r, &c, sizeof r);                                                        \
        return r;                                                                        \
    }
#define SCT_DEFINE_VEC_CMP(NAME, MASK, N)                                                \
    SCT_VEC_CMP(NAME, MASK, lt, <)                                                       \
    SCT_VEC_CMP(NAME, MASK, le, <=)                                                      \
    SCT_VEC_CMP(NAME, MASK, gt, >)                                                       \
    SCT_VEC_CMP(NAME, MASK, ge, >=)                                                      \
    SCT_VEC_CMP(NAME, MASK, eq, ==)                                                      \
    SCT_VEC_CMP(NAME, MASK, ne, !=)                                                      \
    static inline SCT_UNUSED NAME NAME##_select(MASK m, NAME a, NAME b) {                \
        NAME r;                                                                          \
        for (int i = 0; i < N; i++) r.v[i] = m.v[i] ? a.v[i] : b.v[i];                   \
        return r;                                                                        \
    }
#define SCT_DEFINE_VEC_INT(NAME)                                                         \
    SCT_VEC_OP(NAME, and, &)                                                             \
    SCT_VEC_OP(NAME, or, |)                                                              \
    SCT_VEC_OP(NAME, xor, ^)
#define SCT_DEFINE_VEC_FLOAT(NAME, T, N, FMA)                                            \
    static inline SCT_UNUSED NAME NAME##_fma(NAME a, NAME b, NAME c) {                   \
        NAME r;                                                                          \
        for (int i = 0; i < N; i++) r.v[i] = FMA(a.v[i], b.v[i], c.v[i]);                \
        return r;                                                                        \
    }

/* `n` items from `index` on must be items of a list of `len`. */
#define SCT_CHECK_SPAN(index, n, len, loc) \
    do { \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY((index) < 0 || (index) > (len) - (n))) \
            sct_index_error((loc), (index) < 0 || (index) >= (len) ? (index) : (index) + (n) - 1, (len)); \
    } while (0)

/* ---- integer arithmetic: one set of functions per integer type ---- */

/* Debug builds check every operation and stop with E0503; release builds wrap around. The
 * division, shift and exponent checks are about the *operands*, so they stay in release builds. */
#if defined(SCT_RELEASE) && !defined(SCT_OVERFLOW_CHECKS)
#define SCT_WRAPS 1
#else
#define SCT_WRAPS 0
#endif
#if SCT_WRAPS
#define SCT_ADD(SUF, T, a, b, loc, NAME) ((T)((a) + (b)))
#define SCT_SUB(SUF, T, a, b, loc, NAME) ((T)((a) - (b)))
#define SCT_MUL(SUF, T, a, b, loc, NAME) ((T)((a) * (b)))
#else
#define SCT_ADD(SUF, T, a, b, loc, NAME) sct_add_##SUF((a), (b), (loc))
#define SCT_SUB(SUF, T, a, b, loc, NAME) sct_sub_##SUF((a), (b), (loc))
#define SCT_MUL(SUF, T, a, b, loc, NAME) sct_mul_##SUF((a), (b), (loc))
#endif

/* Functions shared by signed and unsigned types: checked add, sub, mul, pow, shifts. */
#define SCT_NEG_SIGNED(b) ((b) < 0)
#define SCT_NEG_UNSIGNED(b) 0

#define SCT_DEFINE_INT_COMMON(SUF, T, NAME, MINV, MAXV, ISNEG)                           \
    static inline T sct_add_##SUF(T a, T b, const sct_loc *l) {                           \
        T r;                                                                              \
        if (SCT_UNLIKELY(__builtin_add_overflow(a, b, &r))) sct_overflow(l, NAME);        \
        return r;                                                                         \
    }                                                                                     \
    static inline T sct_sub_##SUF(T a, T b, const sct_loc *l) {                           \
        T r;                                                                              \
        if (SCT_UNLIKELY(__builtin_sub_overflow(a, b, &r))) sct_overflow(l, NAME);        \
        return r;                                                                         \
    }                                                                                     \
    static inline T sct_mul_##SUF(T a, T b, const sct_loc *l) {                           \
        T r;                                                                              \
        if (SCT_UNLIKELY(__builtin_mul_overflow(a, b, &r))) sct_overflow(l, NAME);        \
        return r;                                                                         \
    }                                                                                     \
    static inline T sct_pow_##SUF(T a, T b, const sct_loc *l) {                           \
        if (SCT_UNLIKELY(ISNEG(b))) sct_neg_exponent(l);                                  \
        T r = 1;                                                                          \
        T base = a;                                                                       \
        uint64_t e = (uint64_t)b;                                                         \
        while (e) {                                                                       \
            if (e & 1u) r = SCT_MUL(SUF, T, r, base, l, NAME);                            \
            e >>= 1;                                                                      \
            if (e) base = SCT_MUL(SUF, T, base, base, l, NAME);                           \
        }                                                                                 \
        return r;                                                                         \
    }                                                                                     \
    static inline T sct_shl_##SUF(T a, T b, const sct_loc *l) {                           \
        if (SCT_UNLIKELY(ISNEG(b) || (sct_i128)b >= 64)) sct_bad_shift(l, (sct_i128)b);    \
        sct_i128 r = (sct_i128)a * ((sct_i128)1 << (int)b);                               \
        if (SCT_UNLIKELY(r < (sct_i128)(MINV) || r > (sct_i128)(MAXV)))                   \
            sct_overflow(l, NAME);                                                        \
        return (T)r;                                                                      \
    }                                                                                     \
    static inline T sct_shr_##SUF(T a, T b, const sct_loc *l) {                           \
        if (SCT_UNLIKELY(ISNEG(b) || (sct_i128)b >= 64)) sct_bad_shift(l, (sct_i128)b);    \
        return (T)((sct_i128)a >> (int)b);                                                \
    }

#define SCT_DEFINE_INT_SIGNED(SUF, T, NAME, MINV, MAXV)                                   \
    SCT_DEFINE_INT_COMMON(SUF, T, NAME, MINV, MAXV, SCT_NEG_SIGNED)                       \
    static inline T sct_neg_##SUF(T a, const sct_loc *l) {                                \
        if (SCT_UNLIKELY(a == (T)(MINV))) {                                               \
            if (!SCT_WRAPS) sct_overflow(l, NAME);                                        \
            return a;                                                                     \
        }                                                                                 \
        return (T)-a;                                                                     \
    }                                                                                     \
    static inline T sct_abs_##SUF(T a, const sct_loc *l) {                                \
        return a < 0 ? sct_neg_##SUF(a, l) : a;                                           \
    }                                                                                     \
    /* floor division: rounds toward minus infinity, like Python's // */                  \
    static inline T sct_fdiv_##SUF(T a, T b, const sct_loc *l) {                          \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0)) sct_div_zero(l);                    \
        if (b == -1) return sct_neg_##SUF(a, l);                                          \
        T q = (T)(a / b);                                                                 \
        if ((a % b != 0) && ((a < 0) != (b < 0))) q--;                                    \
        return q;                                                                         \
    }                                                                                     \
    /* modulo: the result has the sign of the divisor, like Python's % */                 \
    static inline T sct_mod_##SUF(T a, T b, const sct_loc *l) {                           \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0)) sct_div_zero(l);                    \
        if (b == -1) return 0;                                                            \
        T r = (T)(a % b);                                                                 \
        if (r != 0 && ((r < 0) != (b < 0))) r = (T)(r + b);                               \
        return r;                                                                         \
    }

#define SCT_DEFINE_INT_UNSIGNED(SUF, T, NAME, MINV, MAXV)                                 \
    SCT_DEFINE_INT_COMMON(SUF, T, NAME, MINV, MAXV, SCT_NEG_UNSIGNED)                     \
    static inline T sct_neg_##SUF(T a, const sct_loc *l) {                                \
        if (a != 0 && !SCT_WRAPS) sct_overflow(l, NAME);                                  \
        return (T)(0u - a);                                                               \
    }                                                                                     \
    static inline T sct_abs_##SUF(T a, const sct_loc *l) {                                \
        (void)l;                                                                          \
        return a;                                                                         \
    }                                                                                     \
    static inline T sct_fdiv_##SUF(T a, T b, const sct_loc *l) {                          \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0)) sct_div_zero(l);                    \
        return (T)(a / b);                                                                \
    }                                                                                     \
    static inline T sct_mod_##SUF(T a, T b, const sct_loc *l) {                           \
        if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0)) sct_div_zero(l);                    \
        return (T)(a % b);                                                                \
    }

#ifdef SCT_RELEASE
#define SCT_IS_RELEASE 1
#else
#define SCT_IS_RELEASE 0
#endif

SCT_DEFINE_INT_SIGNED(i8, int8_t, "i8", INT8_MIN, INT8_MAX)
SCT_DEFINE_INT_SIGNED(i16, int16_t, "i16", INT16_MIN, INT16_MAX)
SCT_DEFINE_INT_SIGNED(i32, int32_t, "i32", INT32_MIN, INT32_MAX)
SCT_DEFINE_INT_SIGNED(i64, int64_t, "i64", INT64_MIN, INT64_MAX)
SCT_DEFINE_INT_UNSIGNED(u8, uint8_t, "u8", 0, UINT8_MAX)
SCT_DEFINE_INT_UNSIGNED(u16, uint16_t, "u16", 0, UINT16_MAX)
SCT_DEFINE_INT_UNSIGNED(u32, uint32_t, "u32", 0, UINT32_MAX)
SCT_DEFINE_INT_UNSIGNED(u64, uint64_t, "u64", 0, UINT64_MAX)

/* ---- loops that check many whole numbers at once (scepter build --release --overflow-checks) ----
 *
 * `sct_may_*` give bits when a result may not fit, without a branch, so that they work on every lane of a vector. For `add` and `sub`
 * the sign counts, for `mul` any bit. A mark is only a suspicion: then the loop runs again with a check behind every operation
 * (compiler/scepter-vizier/src/overflow.rs). Without a mark everything fits. */

#define SCT_FITS_I64(x) ((x) >= INT64_MIN && (x) <= INT64_MAX)
#define SCT_WRAP_ADD(SUF, a, b) ((sct_int_##SUF)((sct_bits_##SUF)(a) + (sct_bits_##SUF)(b)))
#define SCT_WRAP_SUB(SUF, a, b) ((sct_int_##SUF)((sct_bits_##SUF)(a) - (sct_bits_##SUF)(b)))
#define SCT_WRAP_MUL(SUF, a, b) ((sct_int_##SUF)((uint64_t)(sct_bits_##SUF)(a) * (sct_bits_##SUF)(b)))
/* Processors multiply vectors with 32 bits much faster than with 64. */
#define SCT_WRAP_MUL_SMALL(SUF, a, b) ((sct_int_##SUF)((sct_wide_##SUF)(sct_half_##SUF)(a) * (sct_half_##SUF)(b)))

#define SCT_DEFINE_MAY_BASE(SUF, T, U, S, HALF, WIDE)                                     \
    typedef T sct_int_##SUF;                                                              \
    typedef U sct_bits_##SUF;                                                             \
    typedef HALF sct_half_##SUF;                                                          \
    typedef WIDE sct_wide_##SUF;

#define SCT_DEFINE_MAY_SIGNED(SUF, T, U, S)                                               \
    static inline S sct_may_size_##SUF(T a) { return (S)(a ^ (a < 0 ? -1 : 0)); }          \
    static inline S sct_may_add_##SUF(T a, T b) {                                         \
        const U r = (U)((U)a + (U)b);                                                     \
        return (S)(((U)a ^ r) & ((U)b ^ r));                                              \
    }                                                                                     \
    static inline S sct_may_sub_##SUF(T a, T b) {                                         \
        const U r = (U)((U)a - (U)b);                                                     \
        return (S)(((U)a ^ (U)b) & ((U)a ^ r));                                           \
    }

#define SCT_DEFINE_MAY_UNSIGNED(SUF, T, U, S)                                             \
    static inline T sct_may_size_##SUF(T a) { return a; }                                 \
    static inline S sct_may_add_##SUF(T a, T b) {                                         \
        const U r = (U)(a + b);                                                           \
        return (S)((a & b) | ((a | b) & (U)~r));                                          \
    }                                                                                     \
    static inline S sct_may_sub_##SUF(T a, T b) {                                         \
        const U r = (U)(a - b);                                                           \
        return (S)(((U)~a & b) | (((U)~a | b) & r));                                      \
    }

/* A product with twice the bits */
#define SCT_DEFINE_MAY_MUL(SUF, T, S, W)                                                  \
    static inline S sct_may_mul_##SUF(T a, T b) {                                         \
        const W p = (W)((W)a * (W)b);                                                     \
        return (S)(p != (W)(T)p);                                                         \
    }

/* `count` numbers that are not larger than `sizes` says are added to `start`, or subtracted. */
#define SCT_DEFINE_SUM_FITS(SUF, T, MINV, MAXV, ISSIGNED)                                 \
    static inline bool sct_sum_fits_##SUF(T start, T sizes, int64_t from, int64_t to, bool down) { \
        const sct_i128 count = (sct_i128)to - from;                                       \
        /* -1 has the size 0, as 0 has; and `sizes` is an `or` of all of them, so it is at least as large as the largest. */ \
        const sct_i128 most = (sct_i128)sizes + (ISSIGNED ? 1 : 0);                       \
        if (most > ((sct_i128)1 << 62)) return false;                                     \
        const sct_i128 all = count * most;                                                \
        const bool low = (sct_i128)start - all >= (sct_i128)(MINV), high = (sct_i128)start + all <= (sct_i128)(MAXV); \
        return ISSIGNED ? low && high : down ? low : high;                                \
    }

#define SCT_DEFINE_MAY(SUF, T, U, S, HALF, WIDE, MINV, MAXV, KIND, ISSIGNED)              \
    SCT_DEFINE_MAY_BASE(SUF, T, U, S, HALF, WIDE)                                         \
    SCT_DEFINE_MAY_##KIND(SUF, T, U, S)                                                   \
    SCT_DEFINE_SUM_FITS(SUF, T, MINV, MAXV, ISSIGNED)

SCT_DEFINE_MAY(i8, int8_t, uint8_t, int8_t, int8_t, int32_t, INT8_MIN, INT8_MAX, SIGNED, 1)
SCT_DEFINE_MAY(i16, int16_t, uint16_t, int16_t, int16_t, int32_t, INT16_MIN, INT16_MAX, SIGNED, 1)
SCT_DEFINE_MAY(i32, int32_t, uint32_t, int32_t, int32_t, int64_t, INT32_MIN, INT32_MAX, SIGNED, 1)
SCT_DEFINE_MAY(i64, int64_t, uint64_t, int64_t, int32_t, int64_t, INT64_MIN, INT64_MAX, SIGNED, 1)
SCT_DEFINE_MAY(u8, uint8_t, uint8_t, int8_t, uint8_t, uint32_t, 0, UINT8_MAX, UNSIGNED, 0)
SCT_DEFINE_MAY(u16, uint16_t, uint16_t, int16_t, uint16_t, uint32_t, 0, UINT16_MAX, UNSIGNED, 0)
SCT_DEFINE_MAY(u32, uint32_t, uint32_t, int32_t, uint32_t, uint64_t, 0, UINT32_MAX, UNSIGNED, 0)
SCT_DEFINE_MAY(u64, uint64_t, uint64_t, int64_t, uint32_t, uint64_t, 0, UINT64_MAX, UNSIGNED, 0)
SCT_DEFINE_MAY_MUL(i8, int8_t, int8_t, int32_t)
SCT_DEFINE_MAY_MUL(i16, int16_t, int16_t, int32_t)
SCT_DEFINE_MAY_MUL(i32, int32_t, int32_t, int64_t)
SCT_DEFINE_MAY_MUL(u8, uint8_t, int8_t, uint32_t)
SCT_DEFINE_MAY_MUL(u16, uint16_t, int16_t, uint32_t)
SCT_DEFINE_MAY_MUL(u32, uint32_t, int32_t, uint64_t)

/* For 64 bits already when one of the two numbers does not fit into 32. */
static inline int64_t sct_may_mul_i64(int64_t a, int64_t b) {
    const uint64_t half = (uint64_t)1 << 31;
    return (int64_t)((((uint64_t)a + half) | ((uint64_t)b + half)) >> 32);
}
static inline int64_t sct_may_mul_u64(uint64_t a, uint64_t b) { return (int64_t)((a | b) >> 32); }

/* Where the next piece of a loop from `cur` to `stop` ends. `cur < stop` holds. */
static inline int64_t sct_piece_end(int64_t cur, int64_t stop, int64_t most) {
    return (uint64_t)stop - (uint64_t)cur > (uint64_t)most ? cur + most : stop;
}

/* ---- floating point: division, floor division, modulo and power with Python's rules ---- */

static inline double sct_div_f64(double a, double b, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0.0)) sct_div_zero(l);
    return a / b;
}

static inline float sct_div_f32(float a, float b, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && SCT_UNLIKELY(b == 0.0f)) sct_div_zero(l);
    return a / b;
}

double sct_fdiv_f64(double a, double b, const sct_loc *l);
double sct_mod_f64(double a, double b, const sct_loc *l);
double sct_pow_f64(double a, double b, const sct_loc *l);

static inline float sct_fdiv_f32(float a, float b, const sct_loc *l) {
    return (float)sct_fdiv_f64((double)a, (double)b, l);
}
static inline float sct_mod_f32(float a, float b, const sct_loc *l) {
    return (float)sct_mod_f64((double)a, (double)b, l);
}
static inline float sct_pow_f32(float a, float b, const sct_loc *l) {
    return (float)sct_pow_f64((double)a, (double)b, l);
}

/* ---- conversions: i8(x) ... f64(x) ---- */

/* An integer to an integer type, stopping with E0503 when it does not fit. */
static inline sct_i128 sct_convert_int(sct_i128 v, sct_i128 lo, sct_i128 hi, const char *name,
                                       const sct_loc *loc) {
    if (SCT_UNLIKELY(v < lo || v > hi)) sct_convert_overflow(loc, name, v);
    return v;
}

/* A float to an integer: truncate toward zero; `lo` and `hi_excl` are the bounds as doubles
 * (the type's minimum, and one more than its maximum: both exactly representable). */
static inline sct_i128 sct_float_to_int(double x, double lo, double hi_excl, const char *name,
                                        const sct_loc *loc) {
    if (SCT_UNLIKELY(!isfinite(x))) sct_convert_nonfinite(loc, name, x);
    double t = trunc(x);
    if (SCT_UNLIKELY(t < lo || t >= hi_excl)) sct_convert_toobig(loc, name, t);
    /* Not at once to 128 bits: compilers call a function for that, which the libraries of Microsoft do not have. */
    return t < 0x1p63 ? (sct_i128)(int64_t)t : (sct_i128)(uint64_t)t;
}


/* ---- standard library intrinsics (stdlib/intrinsics.txt; strings count bytes) ---- */
double sct_i_sin(double x);
double sct_i_cos(double x);
double sct_i_tan(double x);
double sct_i_asin(double x);
double sct_i_acos(double x);
double sct_i_atan(double x);
double sct_i_atan2(double y, double x);
double sct_i_exp(double x);
double sct_i_log(double x);
double sct_i_log10(double x);
double sct_i_floor(double x);
double sct_i_ceil(double x);
int64_t sct_i_clock_ns(void);
void sct_i_sleep_ms(int64_t ms);
int64_t sct_i_today(void);
void sct_i_set_threads(int64_t n);
int64_t sct_i_peak_memory(void);
int64_t sct_i_free_memory(void);
int64_t sct_i_cores(void);
sct_str sct_i_topology(void);
void sct_i_own_cores(int64_t which);
int64_t sct_fast_cores(void);
sct_str sct_i_processor(void);
sct_str sct_i_kernels(void);
sct_str sct_i_tune(bool again);
double sct_i_setting(sct_str name);
/* Settings for this processor (runtime/tensor/sct_tune.c); NULL without tensors. */
extern sct_str (*sct_tune_run)(bool again);
extern double (*sct_tune_get)(sct_str name);
int64_t sct_i_arg_count(void);
sct_str sct_i_arg(int64_t i);
bool sct_i_env_has(sct_str name);
sct_str sct_i_env_get(sct_str name);
void sct_i_exit(int64_t code);
sct_str sct_i_read_line(void);
bool sct_i_stdin_eof(void);
/* fflush(stdout), in the only right way: a signal may come in the middle. */
void sct_flush(void);
/* The same if something waits; for calls of Python, which writes there too. */
void sct_flush_waiting(void);
#ifdef SCT_RECOVER
/* A module for Python lives in the process of somebody else: no error may end it. What would print a message and exit goes
 * through these first (runtime/python/sct_py_module.h), and they only come back if nobody waits for the error. */
extern void (*sct_on_error)(const char *code, const char *title, const sct_loc *loc, const char *label);
extern void (*sct_on_exit)(int code);
extern void (*sct_on_output)(const char *text, size_t n, bool error);
void sct_module_init(void);
extern void (*sct_after_error)(void); /* in a test: set by the bridge to Python */
/* What is made while a function runs that can end in the middle: a list of objects for each call from Python, and for each case of a
 * test. After an error nobody is there who drops what the functions had, so what is in use is looked for from the other side: it is
 * reached from older objects, or Python has it. (The variables at the top level are older: functions cannot change what they are, only
 * what is in them.) The rest of the list is freed.
 * The links are in front of the objects, so the generated code does not know about them. Memory that is free again stays in the list:
 * mostly the same call uses it once more, and then there is nothing to do. */
typedef struct sct_made {
    struct sct_made *before, *next;
} sct_made;
typedef struct sct_call {
    sct_made *made;  /* its list: for a call that is alone the one that the calls before it have left empty */
    uint64_t live;   /* how many objects there were when it began */
    uint16_t number; /* 1 to 65535, then again from 1. Two with the same number do no harm: an object can stay in the older list */
} sct_call;
void sct_call_begin(sct_call *c);             /* `sct_call_enter` comes next */
void sct_call_enter(sct_call *c);             /* what is made from now on belongs to it; NULL: to nobody */
void sct_call_end(sct_call *c, bool failed);  /* it is over, and none of its functions is on the stack any more */
extern void (*sct_each_kept)(sct_visit fn);      /* what Python has: set by the bridge */
#ifdef SCT_TEST
/* `scepter test` (runtime/testing/sct_test.c) */
void sct_test_early(int code);
void sct_test_run(sct_par_body body, void *const *env, int64_t lo, int64_t hi);
void sct_i_test_next(sct_str test, int64_t cases, int64_t own_seed);
void sct_i_test_show(sct_str what, sct_str text);
bool sct_i_test_showing(void);
void sct_i_test_fail(void);
void sct_i_test_done(void);
int64_t sct_i_draw_int(int64_t low, int64_t high);
uint64_t sct_i_draw_uint(uint64_t high);
double sct_i_draw_float(void);
double sct_i_draw_single(void);
bool sct_i_draw_more(int64_t count);
int64_t sct_i_draw_case(int64_t n);
void sct_i_draw_level(int64_t change);
sct_str sct_i_draw_str(void);
#endif
void sct_recovered(void); /* after an error has left a function in the middle */
/* A way out of a function that has gone wrong, without looking at what is on the stack: programs of the LLVM back end have no notes
 * about that, and the longjmp of Windows wants them unless there is no frame in the buffer. */
#include <setjmp.h>
typedef struct sct_jump {
    jmp_buf at;
} sct_jump;
#if defined(_MSC_VER) /* clang with the headers of Microsoft, which put the frame in themselves: so it is taken out before the jump */
#define SCT_SETJMP(j) _setjmp((j).at)
#define SCT_LONGJMP(j) (((_JUMP_BUFFER *)(j).at)->Frame = 0, longjmp((j).at, 1))
#elif defined(_WIN32)
#define SCT_SETJMP(j) _setjmp((j).at, NULL)
#define SCT_LONGJMP(j) longjmp((j).at, 1)
#else
#define SCT_SETJMP(j) _setjmp((j).at)
#define SCT_LONGJMP(j) _longjmp((j).at, 1)
#endif
#ifdef SCT_TEST /* for the bridge to Python (testing/sct_test.c) */
sct_jump *sct_test_way(sct_jump *to);
void sct_test_passes(void);
bool sct_test_over(void);
SCT_NORETURN void sct_test_go_on(void);
#endif
#endif

/* exit(), or at once if the program is already ending: `sct_leaving` is set around what runs then and can fail itself. */
extern bool sct_leaving;
SCT_NORETURN void sct_leave(int code);
extern void (*sct_before_end)(void); /* runs after `main`, before the look for objects that were never freed */
sct_str sct_i_program(void); /* the name of the program itself */
/* fopen for a path in UTF-8, on every system. */
FILE *sct_open(sct_str path, const char *mode);
#ifdef _WIN32
/* A path for the functions of Windows, also a long one. Free it. */
wchar_t *sct_wide_path(sct_str path);
#endif
void sct_i_eprint(sct_str text);
void sct_i_write(sct_str text);
sct_str sct_i_file_read(sct_str path);
#ifndef SCT_TEST
int64_t sct_i_draw_int(int64_t low, int64_t high);
double sct_i_draw_float(void);
double sct_i_draw_single(void);
bool sct_i_draw_more(int64_t count);
int64_t sct_i_draw_case(int64_t n);
void sct_i_draw_level(int64_t change);
sct_str sct_i_draw_str(void);
#endif
int64_t sct_i_handle_open(sct_str path, sct_str mode);
sct_str sct_i_handle_line(int64_t handle);
bool sct_i_handle_put(int64_t handle, sct_str text);
bool sct_i_handle_close(int64_t handle);
bool sct_i_file_write(sct_str path, sct_str text, bool append);
bool sct_i_file_exists(sct_str path);
bool sct_i_file_remove(sct_str path);
sct_str sct_i_io_error(void);
/* What sct_i_io_error returns next; NULL: nothing went wrong. */
void sct_set_io_error(const char *what);
/* A string of these bytes, with U+FFFD for each one that is not UTF-8. */
sct_str sct_str_repair(const char *text, int64_t n);
int64_t sct_i_str_byte_len(sct_str s);
static inline int64_t sct_i_str_byte(sct_str s, int64_t i) {
    return (i >= 0 && i < s.len) ? (int64_t)(unsigned char)s.ptr[i] : -1;
}
int64_t sct_i_str_find(sct_str s, sct_str sub, int64_t start);
sct_str sct_i_str_slice(sct_str s, int64_t a, int64_t b);
sct_str sct_i_str_upper(sct_str s);
sct_str sct_i_str_lower(sct_str s);
sct_str sct_i_str_char(int64_t n);
sct_str sct_i_fmt_fixed(double x, int64_t digits);
double sct_i_str_to_f64(sct_str s);

struct sct_loc;
SCT_NORETURN void sct_key_error(sct_buf *label, const struct sct_loc *loc);

#endif /* SCEPTER_RT_H */
