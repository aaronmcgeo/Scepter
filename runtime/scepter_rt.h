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

/* The widest integer type: used for shifts, conversions and printing. */
typedef __int128 sct_i128;

/* ---- values ---- */

typedef uint8_t sct_none;           /* the type of `None` (always 0) */
typedef void (*sct_fn)(void);       /* a function value (`grad(f)`); it cannot be called in v0 */
typedef void *sct_tensor;           /* tensors are syntax-only in v0 */

/* ---- heap objects: Atom Economy, layer 1 (precise reference counting) ---- */

struct sct_obj;

/* What the runtime needs to know about a kind of heap object: its name (for the leak report) and
 * how to drop the references it holds when it dies (NULL: it holds none). */
typedef void (*sct_visit)(struct sct_obj *child);
typedef struct sct_type {
    const char *name;
    void (*drop_children)(struct sct_obj *o);
    /* Cycle-capable kinds only (P3-M4): call `fn` on every cycle-capable child. NULL otherwise. */
    void (*each_child)(struct sct_obj *o, sct_visit fn);
} sct_type;

/* The header at the start of every heap object (structs, lists, string buffers, enum boxes). */
typedef struct sct_obj {
    uint32_t rc;      /* the number of references; the object is freed when it drops to 0 */
    uint16_t flags;   /* SCT_FLAG_*: stack object; later the cycle collector and thread sharing */
    uint16_t cls;     /* size class of the allocator (0: allocated with malloc directly) */
    const sct_type *type;
#ifndef SCT_RELEASE
    /* debug builds: every live object is on a list, so a leak can be reported at exit */
    struct sct_obj *dbg_prev;
    struct sct_obj *dbg_next;
    const char *dbg_site;
#endif
} sct_obj;

/* A new object of `size` bytes (header included) with one reference. `site` names the function
 * that allocated it, for the leak report. */
void *sct_new(size_t size, const sct_type *type, const char *site);
void sct_free_obj(sct_obj *o);

/* The object lives in a C local of the function that made it (escape analysis proved that no
 * reference outlives the function): when its count reaches 0 its children are dropped, nothing is
 * freed. */
#define SCT_FLAG_STACK 1u

extern uint64_t sct_stat_stack;
static inline void sct_init_stack(sct_obj *o, const sct_type *type) {
    o->rc = 1;
    o->flags = SCT_FLAG_STACK;
    o->cls = 0;
    o->type = type;
    sct_stat_stack++; /* shortcut: not atomic, so a `par for` may lose counts (a statistic only) */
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
extern int sct_par_active;
#define SCT_PAR() SCT_UNLIKELY(sct_par_active)

/* Run `body(env, lo, hi)` on chunks of [lo, hi) on the thread pool (one thread per logical core,
 * SCEPTER_THREADS overrides; started on first use) and return when every chunk is done. A `par for`
 * inside a running one runs on the calling thread. */
typedef void (*sct_par_body)(void *const *env, int64_t lo, int64_t hi);
void sct_par_for(sct_par_body body, void *const *env, int64_t lo, int64_t hi);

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

/* `a + b` where the caller gives up its reference to `a` (`s = s + x`, `s += x`). When nobody else
 * holds `a` and its buffer has room, the bytes are appended in place: a loop that builds a string
 * is linear instead of quadratic. */
sct_str sct_str_append(sct_str a, sct_str b);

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
#define SCT_CALL_ENTER(loc)                                                               \
    do {                                                                                  \
        if (SCT_UNLIKELY((sct_depth += !sct_par_active) > SCT_MAX_DEPTH)) sct_stack_overflow(loc); \
    } while (0)
#define SCT_CALL_EXIT() (sct_depth -= !sct_par_active)
#endif

/* Control reached a place the compiler proved impossible: a bug, so say so in debug builds. */
#ifdef SCT_RELEASE
#define sct_unreachable() SCT_UNREACHABLE()
#else
#define sct_unreachable() sct_internal("unreachable code was reached")
#endif

/* Memory for list buffers (not objects themselves): malloc that stops the program when it fails. */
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
    return a.len == b.len && (a.len == 0 || memcmp(a.ptr, b.ptr, (size_t)a.len) == 0);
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
static inline uint64_t sct_hash_str(sct_str s) { /* FNV-1a, then mixed */
    uint64_t h = 0xcbf29ce484222325ULL;
    for (int64_t i = 0; i < s.len; i++) h = (h ^ (unsigned char)s.ptr[i]) * 0x100000001b3ULL;
    return sct_hash_u64(h);
}
#define SCT_HASH_INT(k) sct_hash_u64((uint64_t)(k))
#define SCT_HASH_STR(k) sct_hash_str(k)

#define SCT_DEFINE_DICT(NAME, K, V, TYPE, HASH, EQ, DUPK, DROPK, DUPV, DROPV)             \
    typedef struct NAME##_entry {                                                         \
        K key;                                                                            \
        V val;                                                                            \
        uint64_t hash;                                                                    \
        bool live;                                                                        \
    } NAME##_entry;                                                                       \
    struct NAME {                                                                         \
        sct_obj hdr;                                                                      \
        NAME##_entry *e; /* entries in insertion order, dead ones included */             \
        int64_t n;       /* entries used */                                               \
        int64_t cap;     /* entries allocated */                                          \
        int64_t len;     /* live entries */                                               \
        int64_t *idx;    /* the index: entry number, -1 empty, -2 deleted */              \
        int64_t mask;    /* index size - 1 (a power of two), -1 without an index */       \
    };                                                                                    \
    static inline SCT_UNUSED NAME *NAME##_new(const char *site) {                         \
        NAME *m = (NAME *)sct_new(sizeof(NAME), &TYPE, site);                             \
        m->e = NULL;                                                                      \
        m->n = m->cap = m->len = 0;                                                       \
        m->idx = NULL;                                                                    \
        m->mask = -1;                                                                     \
        return m;                                                                         \
    }                                                                                     \
    /* The index slot holding key `k` (hash `h`), or -1. */                               \
    static inline SCT_UNUSED int64_t NAME##_slot(NAME *m, K k, uint64_t h) {              \
        if (m->idx == NULL) return -1;                                                    \
        for (int64_t i = (int64_t)(h & (uint64_t)m->mask);; i = (i + 1) & m->mask) {      \
            int64_t j = m->idx[i];                                                        \
            if (j == -1) return -1;                                                       \
            if (j >= 0 && m->e[j].hash == h && EQ(m->e[j].key, k)) return i;              \
        }                                                                                 \
    }                                                                                     \
    /* Drop dead entries and build an index for `cap` entries (at most half full). */     \
    static SCT_UNUSED void NAME##_rebuild(NAME *m, int64_t cap) {                         \
        int64_t w = 0;                                                                    \
        for (int64_t r = 0; r < m->n; r++)                                                \
            if (m->e[r].live) m->e[w++] = m->e[r];                                        \
        m->n = w;                                                                         \
        if (cap > m->cap) {                                                               \
            m->e = (NAME##_entry *)sct_xrealloc(m->e, (size_t)cap * sizeof(NAME##_entry)); \
            m->cap = cap;                                                                 \
        }                                                                                 \
        int64_t size = 8;                                                                 \
        while (size < 2 * m->cap) size *= 2;                                              \
        free(m->idx);                                                                     \
        m->idx = (int64_t *)sct_xrealloc(NULL, (size_t)size * sizeof(int64_t));           \
        for (int64_t i = 0; i < size; i++) m->idx[i] = -1;                                \
        m->mask = size - 1;                                                               \
        for (int64_t j = 0; j < m->n; j++) {                                              \
            int64_t i = (int64_t)(m->e[j].hash & (uint64_t)m->mask);                      \
            while (m->idx[i] != -1) i = (i + 1) & m->mask;                                \
            m->idx[i] = j;                                                                \
        }                                                                                 \
    }                                                                                     \
    static inline SCT_UNUSED V *NAME##_find(NAME *m, K k) {                               \
        int64_t s = NAME##_slot(m, k, HASH(k));                                           \
        return s < 0 ? NULL : &m->e[m->idx[s]].val;                                       \
    }                                                                                     \
    /* m[k] = v, taking over the caller's references to k and v. */                       \
    static SCT_UNUSED void NAME##_set(NAME *m, K k, V v) {                                \
        uint64_t h = HASH(k);                                                             \
        int64_t s = NAME##_slot(m, k, h);                                                 \
        if (s >= 0) { /* the key stays where it is; the new key reference is not needed */ \
            NAME##_entry *en = &m->e[m->idx[s]];                                          \
            V old = en->val;                                                              \
            en->val = v;                                                                  \
            DROPK(k);                                                                     \
            DROPV(old);                                                                   \
            (void)old;                                                                    \
            return;                                                                       \
        }                                                                                 \
        if (m->n == m->cap) NAME##_rebuild(m, m->len + 1 > 4 ? 2 * (m->len + 1) : 8);     \
        int64_t j = m->n++;                                                               \
        m->e[j].key = k;                                                                  \
        m->e[j].val = v;                                                                  \
        m->e[j].hash = h;                                                                 \
        m->e[j].live = true;                                                              \
        m->len++;                                                                         \
        int64_t i = (int64_t)(h & (uint64_t)m->mask);                                     \
        while (m->idx[i] >= 0) i = (i + 1) & m->mask; /* reuse a deleted slot */          \
        m->idx[i] = j;                                                                    \
    }                                                                                     \
    static SCT_UNUSED bool NAME##_remove(NAME *m, K k) {                                  \
        int64_t s = NAME##_slot(m, k, HASH(k));                                           \
        if (s < 0) return false;                                                          \
        NAME##_entry *en = &m->e[m->idx[s]];                                              \
        m->idx[s] = -2;                                                                   \
        en->live = false;                                                                 \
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

/* ---- integer arithmetic: one set of functions per integer type ---- */

/* Debug builds check every operation and stop with E0503; release builds wrap around. The
 * division, shift and exponent checks are about the *operands*, so they stay in release builds. */
#ifdef SCT_RELEASE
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
            if (!SCT_IS_RELEASE) sct_overflow(l, NAME);                                   \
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
        if (a != 0 && !SCT_IS_RELEASE) sct_overflow(l, NAME);                             \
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
    return (sct_i128)t;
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
int64_t sct_i_arg_count(void);
sct_str sct_i_arg(int64_t i);
bool sct_i_env_has(sct_str name);
sct_str sct_i_env_get(sct_str name);
sct_str sct_i_read_line(void);
bool sct_i_stdin_eof(void);
void sct_i_eprint(sct_str text);
sct_str sct_i_file_read(sct_str path);
bool sct_i_file_write(sct_str path, sct_str text, bool append);
bool sct_i_file_exists(sct_str path);
bool sct_i_file_remove(sct_str path);
sct_str sct_i_io_error(void);
int64_t sct_i_str_byte_len(sct_str s);
int64_t sct_i_str_byte(sct_str s, int64_t i);
int64_t sct_i_str_find(sct_str s, sct_str sub, int64_t start);
sct_str sct_i_str_slice(sct_str s, int64_t a, int64_t b);
sct_str sct_i_str_upper(sct_str s);
sct_str sct_i_str_lower(sct_str s);
sct_str sct_i_fmt_fixed(double x, int64_t digits);
double sct_i_str_to_f64(sct_str s);

struct sct_loc;
SCT_NORETURN void sct_key_error(sct_buf *label, const struct sct_loc *loc);

#endif /* SCEPTER_RT_H */
