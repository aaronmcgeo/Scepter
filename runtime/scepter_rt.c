/* scepter_rt.c: the cold half of the Scepter runtime: errors, the allocator, text formatting. */
#if !defined(_WIN32)
#define _XOPEN_SOURCE 700 /* sigaltstack and sigaction, which -std=c11 would otherwise hide */
#endif

#include "scepter_rt.h"

#include <inttypes.h>
#include <string.h>

#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#include <windows.h>
#else
#include <signal.h>
#include <unistd.h>
#endif

/* ---- start-up ---- */

int64_t sct_depth = 0;

#ifdef SCT_RELEASE
/* A release build does not count calls, so a runaway recursion ends in the operating system's stack
 * limit. Catch that one failure and report it as E0504 (without a source location), like the
 * debug build does with one. Best effort: an optimizer may turn a recursion into a loop. */
static const char sct_overflow_message[] = "error[E0504]: stack overflow\n  = recursion is too deep\n";

#ifdef _WIN32
static LONG WINAPI on_stack_overflow(EXCEPTION_POINTERS *info) {
    if (info->ExceptionRecord->ExceptionCode == EXCEPTION_STACK_OVERFLOW) {
        DWORD written;
        WriteFile(GetStdHandle(STD_ERROR_HANDLE), sct_overflow_message,
                  (DWORD)(sizeof sct_overflow_message - 1), &written, NULL);
        ExitProcess(70);
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

static void install_overflow_handler(void) {
    ULONG guarantee = 32768; /* stack kept free for the handler itself */
    SetThreadStackGuarantee(&guarantee);
    AddVectoredExceptionHandler(1, on_stack_overflow);
}
#else
static void on_stack_overflow(int sig) {
    (void)sig;
    ssize_t n = write(2, sct_overflow_message, sizeof sct_overflow_message - 1);
    (void)n;
    _exit(70);
}

static void install_overflow_handler(void) {
    static char alt_stack[1 << 16];
    stack_t ss;
    ss.ss_sp = alt_stack;
    ss.ss_size = sizeof alt_stack;
    ss.ss_flags = 0;
    sigaltstack(&ss, NULL);
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_stack_overflow;
    sa.sa_flags = SA_ONSTACK;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGSEGV, &sa, NULL);
    sigaction(SIGBUS, &sa, NULL);
}
#endif
#endif /* SCT_RELEASE */

void sct_rt_init(void) {
#ifdef _WIN32
    /* Write "\n", not "\r\n", so a program prints the same bytes on every platform. */
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stderr), _O_BINARY);
#endif
#ifdef SCT_RELEASE
    install_overflow_handler();
#endif
    static char out_buffer[1 << 16];
    setvbuf(stdout, out_buffer, _IOFBF, sizeof out_buffer);
}

/* ---- the allocator: size classes with free lists (Atom Economy reuses memory in place) ---- */

/* Objects up to SCT_MAX_SMALL bytes are rounded up to a multiple of 16 and kept on a free list
 * per size, so the next object of that size reuses the memory at once. Bigger objects use malloc.
 * SCT_NO_POOL (sanitizer builds) turns the free lists off, so AddressSanitizer sees every free. */
#define SCT_MAX_SMALL 512
#define SCT_CLASSES (SCT_MAX_SMALL / 16 + 1)

static void *free_lists[SCT_CLASSES];

uint64_t sct_stat_allocs = 0, sct_stat_frees = 0, sct_stat_reuses = 0, sct_stat_live = 0,
         sct_stat_peak = 0, sct_stat_stack = 0;
#ifdef SCT_COUNT_RC
uint64_t sct_stat_rc_ops = 0;
#endif

#ifndef SCT_RELEASE
static sct_obj *live_objects = NULL; /* debug builds: every object that is alive, for leaks */
#endif

static SCT_NORETURN void out_of_memory(void) {
    fflush(stdout);
    fputs("error: out of memory\n", stderr);
    exit(70);
}

void *sct_xrealloc(void *p, size_t n) {
    void *q = realloc(p, n == 0 ? 1 : n);
    if (q == NULL) out_of_memory();
    return q;
}

static int collect_pending;
void sct_collect_cycles(void);

void *sct_new(size_t size, const sct_type *type, const char *site) {
    if (collect_pending) sct_collect_cycles(); /* a safe point: see SCT_ROOTS_LIMIT */
    sct_obj *o;
    size_t cls = (size + 15) / 16;
#ifdef SCT_NO_POOL
    cls = 0;
#endif
    if (cls > 0 && cls < SCT_CLASSES) {
        if (free_lists[cls] != NULL) {
            o = (sct_obj *)free_lists[cls];
            free_lists[cls] = *(void **)o;
            sct_stat_reuses++;
        } else {
            o = (sct_obj *)malloc(cls * 16);
            if (o == NULL) out_of_memory();
        }
    } else {
        cls = 0;
        o = (sct_obj *)malloc(size);
        if (o == NULL) out_of_memory();
    }
    o->rc = 1;
    o->flags = 0;
    o->cls = (uint16_t)cls;
    o->type = type;
    sct_stat_allocs++;
    if (++sct_stat_live > sct_stat_peak) sct_stat_peak = sct_stat_live;
#ifndef SCT_RELEASE
    o->dbg_site = site;
    o->dbg_prev = NULL;
    o->dbg_next = live_objects;
    if (live_objects != NULL) live_objects->dbg_prev = o;
    live_objects = o;
#else
    (void)site;
#endif
    return o;
}

static void release(sct_obj *o);

void sct_free_obj(sct_obj *o) {
    if (o->type->drop_children != NULL) o->type->drop_children(o);
    if (o->flags & SCT_FLAG_STACK) return; /* the memory belongs to a C local */
    if (o->flags & SCT_FLAG_BUFFERED) {
        o->flags |= SCT_FLAG_ZOMBIE; /* the cycle collector's root list still points here */
        return;
    }
    release(o);
}

/* Give the memory of a dead object back (its children are already dropped). */
static void release(sct_obj *o) {
#ifndef SCT_RELEASE
    if (o->dbg_prev != NULL) o->dbg_prev->dbg_next = o->dbg_next;
    else live_objects = o->dbg_next;
    if (o->dbg_next != NULL) o->dbg_next->dbg_prev = o->dbg_prev;
#endif
    sct_stat_frees++;
    sct_stat_live--;
    uint16_t cls = o->cls; /* read it first: the link below overwrites the header */
    if (cls != 0) {
        *(void **)o = free_lists[cls];
        free_lists[cls] = o;
    } else {
        free(o);
    }
}

/* ---- the cycle collector (see scepter_rt.h) ---- */

enum { BLACK = 0, GRAY = 1, WHITE = 2, PURPLE = 3 };
#define SCT_FLAG_GARBAGE 32u /* found to be garbage by the running collection */
#define COLOR(o) (((unsigned)(o)->flags >> SCT_COLOR_SHIFT) & 3u)
#define SET_COLOR(o, c)                                                                            \
    ((o)->flags = (uint16_t)(((o)->flags & ~(3u << SCT_COLOR_SHIFT)) | ((unsigned)(c) << SCT_COLOR_SHIFT)))

/* Collect when this many possible roots are waiting (at the next allocation, a safe point: a drop
 * can happen in the middle of freeing an object, an allocation cannot). */
#define SCT_ROOTS_LIMIT 10000

uint64_t sct_stat_cycles_freed = 0, sct_stat_collections = 0;

typedef struct objvec {
    sct_obj **v;
    size_t n, cap;
} objvec;

static void vec_push(objvec *s, sct_obj *o) {
    if (s->n == s->cap) {
        s->cap = s->cap ? s->cap * 2 : 256;
        s->v = (sct_obj **)sct_xrealloc(s->v, s->cap * sizeof *s->v);
    }
    s->v[s->n++] = o;
}

static objvec roots, work, work2, garbage;

void sct_possible_root(sct_obj *o) {
    if (o->flags & (SCT_FLAG_STACK | SCT_FLAG_GARBAGE)) return;
    SET_COLOR(o, PURPLE);
    if (!(o->flags & SCT_FLAG_BUFFERED)) {
        o->flags |= SCT_FLAG_BUFFERED;
        vec_push(&roots, o);
        if (roots.n >= SCT_ROOTS_LIMIT) collect_pending = 1;
    }
}

/* The three walks use explicit stacks: a long linked list must not overflow the C stack. */
static void gray_child(sct_obj *t) {
    t->rc--;
    if (COLOR(t) != GRAY) {
        SET_COLOR(t, GRAY);
        vec_push(&work, t);
    }
}

static void mark_gray(sct_obj *s) {
    if (COLOR(s) == GRAY) return;
    SET_COLOR(s, GRAY);
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        x->type->each_child(x, gray_child);
    }
}

static void black_child(sct_obj *t) {
    t->rc++;
    if (COLOR(t) != BLACK) {
        SET_COLOR(t, BLACK);
        vec_push(&work2, t);
    }
}

static void scan_black(sct_obj *s) {
    SET_COLOR(s, BLACK);
    vec_push(&work2, s);
    while (work2.n > 0) {
        sct_obj *x = work2.v[--work2.n];
        x->type->each_child(x, black_child);
    }
}

static void push_child(sct_obj *t) { vec_push(&work, t); }

static void scan(sct_obj *s) {
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        if (COLOR(x) != GRAY) continue;
        if (x->rc > 0) {
            scan_black(x); /* referenced from outside the group: in use, with all it reaches */
        } else {
            SET_COLOR(x, WHITE);
            x->type->each_child(x, push_child);
        }
    }
}

static void gather_white(sct_obj *s) {
    vec_push(&work, s);
    while (work.n > 0) {
        sct_obj *x = work.v[--work.n];
        if (COLOR(x) != WHITE || (x->flags & SCT_FLAG_GARBAGE)) continue;
        x->flags |= SCT_FLAG_GARBAGE;
        vec_push(&garbage, x);
        x->type->each_child(x, push_child);
    }
}

static void inc_child(sct_obj *t) { t->rc++; }

void sct_collect_cycles(void) {
    collect_pending = 0;
    sct_stat_collections++;
    /* 1. Dead roots go; trial-delete the references inside the group of the live ones. */
    size_t live = 0;
    for (size_t i = 0; i < roots.n; i++) {
        sct_obj *r = roots.v[i];
        r->flags &= (uint16_t)~SCT_FLAG_BUFFERED;
        if (r->flags & SCT_FLAG_ZOMBIE) {
            r->flags &= (uint16_t)~SCT_FLAG_ZOMBIE;
            release(r);
        } else {
            roots.v[live++] = r;
        }
    }
    roots.n = live;
    for (size_t i = 0; i < roots.n; i++) mark_gray(roots.v[i]);
    /* 2. What still has references is in use (restore its counts); the rest is white. */
    for (size_t i = 0; i < roots.n; i++) scan(roots.v[i]);
    for (size_t i = 0; i < roots.n; i++) gather_white(roots.v[i]);
    roots.n = 0; /* drops below may queue new roots */
    /* 3. Free the garbage: give back the counts along its own edges, hold each object so none is
     * freed early, drop everything they hold (untracked children are freed normally), then
     * release the memory. */
    for (size_t i = 0; i < garbage.n; i++) garbage.v[i]->type->each_child(garbage.v[i], inc_child);
    for (size_t i = 0; i < garbage.n; i++) garbage.v[i]->rc++;
    for (size_t i = 0; i < garbage.n; i++) garbage.v[i]->type->drop_children(garbage.v[i]);
    for (size_t i = 0; i < garbage.n; i++) {
        sct_obj *g = garbage.v[i];
        if (g->rc != 1) sct_internal("the cycle collector found a wrong reference count");
        SET_COLOR(g, BLACK);
        g->flags &= (uint16_t)~SCT_FLAG_GARBAGE;
        release(g);
    }
    sct_stat_cycles_freed += garbage.n;
    garbage.n = 0;
}

void sct_rt_exit(void) {
    if (roots.n > 0) sct_collect_cycles();
    fflush(stdout);
    if (getenv("SCEPTER_STATS") != NULL) {
        fprintf(stderr,
                "scepter stats: %llu allocations, %llu frees, %llu reused from a free list, "
                "peak %llu objects alive, %llu on the stack\n",
                (unsigned long long)sct_stat_allocs, (unsigned long long)sct_stat_frees,
                (unsigned long long)sct_stat_reuses, (unsigned long long)sct_stat_peak,
                (unsigned long long)sct_stat_stack);
#ifdef SCT_COUNT_RC
        fprintf(stderr, "scepter stats: %llu reference count operations\n",
                (unsigned long long)sct_stat_rc_ops);
#endif
        fprintf(stderr, "scepter stats: %llu cycle collections, %llu objects freed in cycles\n",
                (unsigned long long)sct_stat_collections,
                (unsigned long long)sct_stat_cycles_freed);
    }
#ifndef SCT_RELEASE
    if (live_objects == NULL) return;
    size_t count = 0;
    for (sct_obj *o = live_objects; o != NULL; o = o->dbg_next) count++;
    fprintf(stderr, "error: memory leak: %zu object%s never freed\n", count, count == 1 ? " was" : "s were");
    /* one line per (type, site), at most 10 */
    int shown = 0;
    for (sct_obj *o = live_objects; o != NULL && shown < 10; o = o->dbg_next) {
        int seen = 0;
        for (sct_obj *p = live_objects; p != o; p = p->dbg_next) {
            if (p->type == o->type && p->dbg_site == o->dbg_site) seen = 1;
        }
        if (seen) continue;
        size_t n = 0;
        for (sct_obj *p = o; p != NULL; p = p->dbg_next) {
            if (p->type == o->type && p->dbg_site == o->dbg_site) n++;
        }
        fprintf(stderr, "  %zu x %s, allocated in %s\n", n, o->type->name, o->dbg_site);
        shown++;
    }
    exit(71);
#endif
}

const sct_type sct_type_str = {"str", NULL, NULL};

/* A string object: the header, the size of its byte buffer and how much of the buffer is used. */
typedef struct sct_strobj {
    sct_obj hdr;
    int64_t cap;
    int64_t used;
} sct_strobj;

/* A new string of `n` bytes copied from `bytes` (left for the caller to fill if NULL), in a buffer of
 * `cap` >= n bytes. */
static sct_str new_str_cap(const char *bytes, size_t n, size_t cap) {
    sct_strobj *o = (sct_strobj *)sct_new(sizeof(sct_strobj) + cap, &sct_type_str, "str");
    o->cap = (int64_t)cap;
    o->used = (int64_t)n;
    char *p = (char *)(o + 1);
    if (n > 0 && bytes != NULL) memcpy(p, bytes, n);
    return (sct_str){p, (int64_t)n, &o->hdr};
}

static sct_str new_str(const char *bytes, size_t n) { return new_str_cap(bytes, n, n); }

/* ---- errors ---- */

static void digits_of(char *out, size_t cap, sct_i128 v) {
    char tmp[48];
    size_t n = 0;
    int neg = v < 0;
    unsigned __int128 u = neg ? (unsigned __int128)0 - (unsigned __int128)v : (unsigned __int128)v;
    do {
        tmp[n++] = (char)('0' + (int)(u % 10));
        u /= 10;
    } while (u != 0 && n < sizeof tmp);
    size_t k = 0;
    if (neg && k + 1 < cap) out[k++] = '-';
    while (n > 0 && k + 1 < cap) out[k++] = tmp[--n];
    out[k] = '\0';
}

void sct_panic(const char *code, const char *title, const sct_loc *loc, const char *label) {
    fflush(stdout);
    char number[16];
    snprintf(number, sizeof number, "%d", (int)loc->line);
    int pad = (int)strlen(number);
    fprintf(stderr, "error[%s]: %s\n", code, title);
    fprintf(stderr, "%*s--> %s:%d:%d\n", pad, "", loc->file, (int)loc->line, (int)loc->col);
    fprintf(stderr, "%*s |\n", pad, "");
    fprintf(stderr, "%s | %s\n", number, loc->text);
    fprintf(stderr, "%*s | %*s", pad, "", (int)(loc->col - 1), "");
    for (int i = 0; i < loc->width; i++) fputc('^', stderr);
    if (label != NULL && label[0] != '\0') fprintf(stderr, " %s", label);
    fputc('\n', stderr);
    fflush(stderr);
    exit(70);
}

void sct_overflow(const sct_loc *loc, const char *type_name) {
    char label[64];
    snprintf(label, sizeof label, "does not fit in %s", type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_div_zero(const sct_loc *loc) {
    sct_panic("E0501", "division by zero", loc, "the divisor is zero");
}

void sct_index_error(const sct_loc *loc, sct_i128 index, int64_t len) {
    char num[48];
    char label[128];
    digits_of(num, sizeof num, index);
    snprintf(label, sizeof label, "the index is %s, but the list has %" PRId64 " items", num, len);
    sct_panic("E0502", "index out of range", loc, label);
}

void sct_stack_overflow(const sct_loc *loc) {
    sct_panic("E0504", "stack overflow", loc, "recursion is too deep");
}

void sct_bad_shift(const sct_loc *loc, sct_i128 amount) {
    char num[48];
    char label[80];
    digits_of(num, sizeof num, amount);
    snprintf(label, sizeof label, "shift by %s", num);
    sct_panic("E0505", "invalid shift amount", loc, label);
}

void sct_neg_exponent(const sct_loc *loc) {
    sct_panic("E0505", "negative exponent for an integer", loc, "");
}

void sct_convert_overflow(const sct_loc *loc, const char *type_name, sct_i128 value) {
    char num[48];
    char label[128];
    digits_of(num, sizeof num, value);
    snprintf(label, sizeof label, "%s does not fit in %s", num, type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_convert_nonfinite(const sct_loc *loc, const char *type_name, double value) {
    char title[96];
    const char *shown = isnan(value) ? "nan" : (value < 0 ? "-inf" : "inf");
    snprintf(title, sizeof title, "cannot convert %s to %s", shown, type_name);
    sct_panic("E0503", title, loc, "");
}

void sct_convert_toobig(const sct_loc *loc, const char *type_name, double value) {
    char num[400];
    if (fabs(value) < 1.0e38) {
        digits_of(num, sizeof num, (sct_i128)value);
    } else {
        snprintf(num, sizeof num, "%.0f", value);
    }
    char label[512];
    snprintf(label, sizeof label, "%s does not fit in %s", num, type_name);
    sct_panic("E0503", "integer overflow", loc, label);
}

void sct_float_pow_error(const sct_loc *loc, int kind) {
    if (kind == 0) sct_panic("E0501", "division by zero", loc, "zero to a negative power");
    if (kind == 1) sct_panic("E0505", "result is not a real number", loc, "");
    sct_panic("E0503", "result is too large", loc, "");
}

void sct_internal(const char *what) {
    fflush(stdout);
    fprintf(stderr, "internal error: %s\n", what);
    exit(70);
}

/* ---- floating point with Python's rules ---- */

double sct_fdiv_f64(double vx, double wx, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && wx == 0.0) sct_div_zero(l);
    double mod = fmod(vx, wx);
    double div = (vx - mod) / wx;
    if (mod != 0.0) {
        /* make the remainder have the same sign as the divisor */
        if ((wx < 0.0) != (mod < 0.0)) {
            mod += wx;
            div -= 1.0;
        }
    }
    double floordiv;
    if (div != 0.0) {
        /* snap the quotient to the nearest integral value */
        floordiv = floor(div);
        if (div - floordiv > 0.5) floordiv += 1.0;
    } else {
        floordiv = copysign(0.0, vx / wx);
    }
    return floordiv;
}

double sct_mod_f64(double vx, double wx, const sct_loc *l) {
    if (SCT_CHECK_BOUNDS && wx == 0.0) sct_div_zero(l);
    double mod = fmod(vx, wx);
    if (mod != 0.0) {
        if ((wx < 0.0) != (mod < 0.0)) mod += wx;
    } else {
        mod = copysign(0.0, wx);
    }
    return mod;
}

#ifdef _WIN32
/* On Windows, MinGW's own pow() is not correctly rounded (10.0 ** 300.0 comes out one digit off),
 * while CPython uses the Universal C Runtime's pow(). Use the same one, so a compiled program prints
 * what the interpreter prints. If ucrtbase.dll cannot be found, fall back to the linked pow(). */
typedef double (*sct_pow_fn)(double, double);
static double libm_pow(double a, double b) {
    static sct_pow_fn fn = NULL;
    if (fn == NULL) {
        HMODULE h = LoadLibraryA("ucrtbase.dll");
        void *p = h ? (void *)GetProcAddress(h, "pow") : NULL;
        fn = p ? (sct_pow_fn)p : pow;
    }
    return fn(a, b);
}
#else
#define libm_pow pow
#endif

double sct_pow_f64(double v, double w, const sct_loc *l) {
    if (v == 0.0 && w < 0.0) sct_float_pow_error(l, 0);
    if (v < 0.0 && isfinite(v) && isfinite(w) && w != floor(w)) sct_float_pow_error(l, 1);
    double r = libm_pow(v, w);
    if (isinf(r) && isfinite(v) && isfinite(w)) sct_float_pow_error(l, 2);
    return r;
}

/* ---- strings ---- */

/* The result always carries one reference of its own (the caller drops it). */
sct_str sct_str_concat(sct_str a, sct_str b) {
    if (a.len == 0) {
        sct_str_dup(b);
        return b;
    }
    if (b.len == 0) {
        sct_str_dup(a);
        return a;
    }
    sct_str r = new_str(NULL, (size_t)(a.len + b.len));
    memcpy((char *)r.ptr, a.ptr, (size_t)a.len);
    memcpy((char *)r.ptr + a.len, b.ptr, (size_t)b.len);
    return r;
}

sct_str sct_str_append(sct_str a, sct_str b) {
    if (b.len == 0) return a;
    sct_strobj *o = (sct_strobj *)a.owner;
    int64_t n = a.len + b.len;
    /* In place: only we hold the buffer, `a` is all of it, and the new bytes fit. When `b` is `a`
     * itself, the source and destination ranges do not overlap. */
    if (o != NULL && o->hdr.rc == 1 && a.ptr == (const char *)(o + 1) && a.len == o->used &&
        n <= o->cap) {
        memcpy((char *)a.ptr + a.len, b.ptr, (size_t)b.len);
        o->used = n;
        a.len = n;
        sct_stat_reuses++;
        return a;
    }
    /* A new buffer with room to grow (x1.5), so repeated appends are amortized O(1) per byte. */
    size_t cap = (size_t)n + (size_t)n / 2;
    if (cap < 16) cap = 16;
    sct_str r = new_str_cap(NULL, (size_t)n, cap);
    memcpy((char *)r.ptr, a.ptr, (size_t)a.len);
    memcpy((char *)r.ptr + a.len, b.ptr, (size_t)b.len);
    sct_str_drop(a);
    return r;
}

int64_t sct_str_len(sct_str s) {
    int64_t n = 0;
    for (int64_t i = 0; i < s.len; i++) {
        if (((unsigned char)s.ptr[i] & 0xC0u) != 0x80u) n++;
    }
    return n;
}

/* ---- text buffers ---- */

sct_buf sct_print_buf = {NULL, 0, 0};

void sct_buf_grow(sct_buf *b, size_t extra) {
    size_t need = b->len + extra;
    size_t cap = b->cap ? b->cap : 256;
    while (cap < need) cap *= 2;
    char *p = (char *)realloc(b->data, cap);
    if (p == NULL) {
        fputs("error: out of memory\n", stderr);
        exit(70);
    }
    b->data = p;
    b->cap = cap;
}

void sct_print_end(void) {
    sct_buf_putc(&sct_print_buf, '\n');
    fwrite(sct_print_buf.data, 1, sct_print_buf.len, stdout);
    sct_print_buf.len = 0;
}

sct_str sct_buf_take(sct_buf *b) {
    sct_str s = new_str(b->data, b->len);
    b->len = 0;
    return s;
}

void sct_buf_i64(sct_buf *b, int64_t v) {
    char tmp[32];
    int n = snprintf(tmp, sizeof tmp, "%" PRId64, v);
    sct_buf_putn(b, tmp, (size_t)n);
}

void sct_buf_u64(sct_buf *b, uint64_t v) {
    char tmp[32];
    int n = snprintf(tmp, sizeof tmp, "%" PRIu64, v);
    sct_buf_putn(b, tmp, (size_t)n);
}

void sct_buf_i128(sct_buf *b, sct_i128 v) {
    char tmp[64];
    digits_of(tmp, sizeof tmp, v);
    sct_buf_puts(b, tmp);
}

void sct_buf_bool(sct_buf *b, bool v) { sct_buf_puts(b, v ? "True" : "False"); }

void sct_buf_str(sct_buf *b, sct_str s, int top) {
    if (top) {
        sct_buf_putn(b, s.ptr, (size_t)s.len);
        return;
    }
    sct_buf_putc(b, '"');
    for (int64_t i = 0; i < s.len; i++) {
        char c = s.ptr[i];
        switch (c) {
        case '\\': sct_buf_puts(b, "\\\\"); break;
        case '"': sct_buf_puts(b, "\\\""); break;
        case '\n': sct_buf_puts(b, "\\n"); break;
        case '\t': sct_buf_puts(b, "\\t"); break;
        case '\0': sct_buf_puts(b, "\\0"); break;
        default: sct_buf_putc(b, c);
        }
    }
    sct_buf_putc(b, '"');
}

/* Lay out the shortest digits `D` (no point) and decimal exponent `e` of a positive number the way
 * Python's repr() does: fixed notation for exponents -4 to 15, scientific outside. */
static void put_float_layout(sct_buf *b, const char *digits, int e) {
    int n = (int)strlen(digits);
    int decpt = e + 1; /* the value is 0.DIGITS * 10^decpt */
    char tmp[32];
    if (decpt <= -4 || decpt > 16) {
        sct_buf_putc(b, digits[0]);
        if (n > 1) {
            sct_buf_putc(b, '.');
            sct_buf_putn(b, digits + 1, (size_t)(n - 1));
        }
        int x = decpt - 1;
        int len = snprintf(tmp, sizeof tmp, "e%c%02d", x < 0 ? '-' : '+', x < 0 ? -x : x);
        sct_buf_putn(b, tmp, (size_t)len);
    } else if (decpt <= 0) {
        sct_buf_puts(b, "0.");
        for (int i = 0; i < -decpt; i++) sct_buf_putc(b, '0');
        sct_buf_putn(b, digits, (size_t)n);
    } else if (decpt >= n) {
        sct_buf_putn(b, digits, (size_t)n);
        for (int i = 0; i < decpt - n; i++) sct_buf_putc(b, '0');
        sct_buf_puts(b, ".0");
    } else {
        sct_buf_putn(b, digits, (size_t)decpt);
        sct_buf_putc(b, '.');
        sct_buf_putn(b, digits + decpt, (size_t)(n - decpt));
    }
}

/* The shortest `%.{p}e` text that reads back as the same number (as a double, or as a float). */
static void shortest_digits(double x, int is_f32, char *digits, int *exp10) {
    char tmp[64];
    int max_p = is_f32 ? 9 : 17;
    for (int p = 1; p <= max_p; p++) {
        snprintf(tmp, sizeof tmp, "%.*e", p - 1, x);
        double back = strtod(tmp, NULL);
        int same = is_f32 ? ((float)back == (float)x) : (back == x);
        if (same || p == max_p) break;
    }
    /* tmp looks like d.ddde+XX or de+XX */
    int k = 0;
    const char *q = tmp;
    for (; *q && *q != 'e'; q++) {
        if (*q != '.') digits[k++] = *q;
    }
    digits[k] = '\0';
    *exp10 = (*q == 'e') ? (int)strtol(q + 1, NULL, 10) : 0;
}

static void buf_float(sct_buf *b, double v, int is_f32) {
    if (isnan(v)) {
        sct_buf_puts(b, "nan");
        return;
    }
    if (isinf(v)) {
        sct_buf_puts(b, v < 0 ? "-inf" : "inf");
        return;
    }
    if (signbit(v)) sct_buf_putc(b, '-');
    double x = fabs(v);
    char digits[40];
    int e = 0;
    shortest_digits(x, is_f32, digits, &e);
    put_float_layout(b, digits, e);
}

void sct_buf_f64(sct_buf *b, double v) { buf_float(b, v, 0); }

void sct_buf_f32(sct_buf *b, float v) { buf_float(b, (double)v, 1); }
