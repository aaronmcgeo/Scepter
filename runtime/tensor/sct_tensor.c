/* sct_tensor.c: tensor objects, the buffer pool and the reference implementation of every primitive
 * (sct_tensor.h). The fast paths are in sct_kernels.c. */
#if !defined(_WIN32) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* clock_gettime, posix_memalign, madvise */
#endif
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

#ifdef SCT_PROFILE
#include <time.h>
#endif
#ifdef _WIN32
#include <malloc.h>
#if defined(SCT_GUARD) || defined(SCT_PROFILE)
#include <windows.h>
#endif
#elif defined(SCT_GUARD) || defined(__linux__)
#include <sys/mman.h>
#endif

#ifdef SCT_PROFILE
#define PROFILED 512
static struct {
    const char *name;
    int64_t ns, calls, items;
} profile[PROFILED];

int64_t sct_profile_now(void) {
    struct timespec t;
#ifdef _WIN32
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    (void)t;
    return (int64_t)((double)c.QuadPart * 1e9 / (double)f.QuadPart);
#else
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
#endif
}

static void print_profile(void) {
    int64_t all = 0;
    for (int i = 0; i < PROFILED; i++) all += profile[i].ns;
    fprintf(stderr, "%10s %6s %8s %12s %8s\n", "ms", "%", "calls", "items/call", "G/s");
    for (;;) {
        int top = 0;
        for (int i = 1; i < PROFILED; i++)
            if (profile[i].ns > profile[top].ns) top = i;
#ifndef SCT_PROFILE_FROM
#define SCT_PROFILE_FROM 200 /* leave out what took less than this part of the time */
#endif
        if (profile[top].ns * SCT_PROFILE_FROM < all || profile[top].ns == 0) return;
        fprintf(stderr, "%10.1f %6.1f %8lld %12lld %8.2f  %.90s\n", (double)profile[top].ns / 1e6,
                100.0 * (double)profile[top].ns / (double)all, (long long)profile[top].calls,
                (long long)(profile[top].items / profile[top].calls),
                (double)profile[top].items / (double)profile[top].ns, profile[top].name);
        profile[top].ns = 0;
    }
}

void sct_profile_end(sct_timer *t) {
    int64_t ns = sct_profile_now() - t->start;
    int i = 0;
    while (i < PROFILED - 1 && profile[i].name != NULL && strcmp(profile[i].name, t->name) != 0) i++;
    if (i == 0 && profile[0].name == NULL) atexit(print_profile);
    if (profile[i].name == NULL) profile[i].name = strcpy((char *)malloc(strlen(t->name) + 1), t->name);
    profile[i].ns += ns;
    profile[i].calls++;
    profile[i].items += t->items;
}
#endif

/* ---- the buffer pool ----
 *
 * Training makes and frees the same buffer sizes in every step. Buffers are rounded up to one of eight
 * sizes per power of two and kept on a free list per size. `with orb.step():` gives the pool a period: at
 * the end of a step, buffers that this step did not need go back to the system, so memory stays flat. */

#define CLASSES (64 * 8)

typedef struct block {
    struct block *next;
    uint32_t cls;
    uint32_t used; /* the step that used it last */
} block; /* 64 bytes in front of every buffer */

static block *pool[CLASSES];
static uint32_t step_now = 1;
static int64_t bytes_used, bytes_peak, bytes_pooled;
static int pool_lock_;

static void lock_pool(void) {
    if (sct_par_active)
        while (__atomic_test_and_set(&pool_lock_, __ATOMIC_ACQUIRE)) {}
}

static void unlock_pool(void) {
    if (sct_par_active) __atomic_clear(&pool_lock_, __ATOMIC_RELEASE);
}

uint32_t sct_size_class(size_t n, size_t *size) {
    if (n < 64) n = 64;
    int top = 63 - __builtin_clzll((unsigned long long)n);
    size_t step = (size_t)1 << (top - 3), eighths = (n - ((size_t)1 << top) + step - 1) / step;
    if (eighths == 8) {
        top++;
        step *= 2;
        eighths = 0;
    }
    *size = ((size_t)1 << top) + eighths * step;
    return (uint32_t)(top * 8 + (int)eighths);
}

static SCT_UNUSED void *system_alloc(size_t n) {
    __atomic_fetch_add(&sct_stat_system, 1, __ATOMIC_RELAXED);
#ifdef _WIN32
    return _aligned_malloc(n, 64);
#else
#ifdef __linux__
    /* Large pages, if the system has them for those who ask (`madvise`, which most have): the processor has to look up fewer
     * addresses. Products of 1,024 x 1,024 were 2 to 3% faster on a Xeon. */
    const size_t large = (size_t)2 << 20;
    void *p = NULL;
    if (n >= large && posix_memalign(&p, large, n) == 0) {
        madvise(p, n / large * large, MADV_HUGEPAGE);
        return p;
    }
#endif
    return aligned_alloc(64, (n + 63) / 64 * 64);
#endif
}

static void system_free(void *p) {
#ifdef _WIN32
    _aligned_free(p);
#else
    free(p);
#endif
}

#ifdef SCT_GUARD
/* For tests (SCEPTER_CFLAGS=-DSCT_GUARD), where there is no address sanitizer: no pool; every buffer ends at a page
 * that cannot be touched, and cannot be touched itself once it is given back; and it starts out full of NaN, so
 * that a result computed from items nobody wrote is NaN too. */
#define PAGE 4096
static void *guard_pages(size_t n) {
#ifdef _WIN32
    char *p = (char *)VirtualAlloc(NULL, n + PAGE, MEM_RESERVE, PAGE_NOACCESS);
    return p != NULL ? VirtualAlloc(p, n, MEM_COMMIT, PAGE_READWRITE) : NULL;
#else
    char *p = (char *)mmap(NULL, n + PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    return p != (char *)MAP_FAILED && mprotect(p + n, PAGE, PROT_NONE) == 0 ? p : NULL;
#endif
}

void *sct_buffer_new(size_t bytes) {
    size_t size = (bytes + 63) / 64 * 64;
    if (size == 0) size = 64;
    size_t data = (size + PAGE - 1) / PAGE * PAGE;
    char *base = (char *)guard_pages(PAGE + data); /* the first page keeps the sizes */
    if (base == NULL) {
        fputs("error: out of memory (guard)\n", stderr);
        exit(70);
    }
    ((size_t *)base)[0] = bytes;
    ((size_t *)base)[1] = size;
    memset(base + PAGE, 0xff, data);
    sct_count_bytes((int64_t)size, 0);
    return base + PAGE + data - size;
}

void sct_buffer_free(void *p) {
    char *base = (char *)((uintptr_t)p / PAGE * PAGE - PAGE);
    size_t bytes = ((size_t *)base)[0], size = ((size_t *)base)[1], data = (size + PAGE - 1) / PAGE * PAGE;
    /* What the page cannot see: writes just before the buffer, and into the last bytes of its rounding. */
    bool ok = true;
    for (unsigned char *q = (unsigned char *)base + PAGE; q < (unsigned char *)p; q++) ok = ok && *q == 0xff;
    for (size_t i = bytes; i < size; i++) ok = ok && ((unsigned char *)p)[i] == 0xff;
    if (!ok) {
        sct_flush();
        fprintf(stderr, "error: something wrote outside of a buffer of %llu bytes\n", (unsigned long long)bytes);
        abort();
    }
    sct_count_bytes(-(int64_t)size, 0);
#ifdef _WIN32
    VirtualFree(base, PAGE + data, MEM_DECOMMIT);
#else
    mprotect(base, PAGE + data, PROT_NONE);
#endif
}
#else
void *sct_buffer_new(size_t bytes) {
    size_t size;
    uint32_t cls = sct_size_class(bytes, &size);
    lock_pool();
    block *b = pool[cls];
    if (b != NULL) {
        pool[cls] = b->next;
        bytes_pooled -= (int64_t)size;
    }
    bytes_used += (int64_t)size;
    if (bytes_used > bytes_peak) bytes_peak = bytes_used;
    unlock_pool();
    if (b == NULL) {
        b = (block *)system_alloc(size + 64);
        if (b == NULL) sct_out_of_memory();
        b->cls = cls;
    }
    return (char *)b + 64;
}

void sct_buffer_free(void *p) {
    block *b = (block *)((char *)p - 64);
    size_t size = ((size_t)1 << (b->cls / 8)) + (b->cls % 8) * ((size_t)1 << (b->cls / 8 - 3));
    lock_pool();
    bytes_used -= (int64_t)size;
#ifdef SCT_NO_POOL
    unlock_pool();
    system_free(b);
#else
    b->used = step_now;
    b->next = pool[b->cls];
    pool[b->cls] = b;
    bytes_pooled += (int64_t)size;
    unlock_pool();
#endif
}
#endif

void sct_count_bytes(int64_t used, int64_t pooled) {
    lock_pool();
    bytes_used += used;
    bytes_pooled += pooled;
    if (bytes_used > bytes_peak) bytes_peak = bytes_used;
    unlock_pool();
}

/* Give buffers back that were last used before step `since`. */
static void trim_pool(uint32_t since) {
    for (int c = 0; c < CLASSES; c++) {
        block **at = &pool[c];
        while (*at != NULL) {
            block *b = *at;
            if (b->used >= since) {
                at = &b->next;
                continue;
            }
            *at = b->next;
            bytes_pooled -= (int64_t)(((size_t)1 << (c / 8)) + (size_t)(c % 8) * ((size_t)1 << (c / 8 - 3)));
            system_free(b);
        }
    }
}

void sct_step_begin(void) { step_now++; }
void sct_step_end(void) {
    trim_pool(step_now);
    sct_gpu_trim();
    sct_flush(); /* training takes long: show what was printed */
}

int64_t sct_t_memory(int64_t what) {
    return what == 0 ? bytes_used : what == 1 ? bytes_peak : what == 2 ? bytes_pooled : (int64_t)sct_stat_system;
}

/* ---- objects ---- */

static void drop_storage(sct_obj *o) {
    sct_storage *s = (sct_storage *)o;
    if (s->owner != NULL) s->owner_end(s->owner);
    else if (s->mapped != 0) sct_unmap(s->ptr, s->mapped);
    else if (s->zeros != 0) sct_zero_free(s->ptr, s->zeros), sct_count_bytes(-(int64_t)s->zeros, 0);
    else if (s->gpu != NULL) sct_gpu_free(s);
    else if (s->ptr != NULL) sct_buffer_free(s->ptr);
}

static const sct_type storage_type = {"tensor buffer", drop_storage, NULL SCT_EACH(NULL)};

static void drop_tensor(sct_obj *o) { sct_drop(&((sct_tensor)o)->st->hdr); }

#ifdef SCT_RECOVER
static void each_of_tensor(sct_obj *o, sct_visit fn) { fn(&((sct_tensor)o)->st->hdr); }
#endif

const sct_type sct_t_tensor = {"Tensor", drop_tensor, NULL SCT_EACH(each_of_tensor)};

size_t sct_dtype_size(int dtype) { return dtype == SCT_F32 || dtype == SCT_I32 ? 4 : 8; }

static const char *const DTYPES[] = {"f32", "f64", "i32", "i64"};

int64_t sct_t_numel(sct_tensor t) {
    int64_t n = 1;
    for (int i = 0; i < t->ndim; i++) n *= t->shape[i];
    return n;
}

/* A tensor object over `st` (whose reference it takes), row-major. */
static sct_tensor object(sct_storage *st, int dtype, int ndim, const int64_t *shape) {
    sct_tensor t = (sct_tensor)sct_new(sizeof *t, &sct_t_tensor, "Tensor");
    t->st = st;
    t->offset = 0;
    t->dtype = dtype;
    t->ndim = ndim;
    int64_t step = 1;
    for (int i = ndim - 1; i >= 0; i--) {
        t->shape[i] = shape[i];
        t->stride[i] = step;
        step *= shape[i];
    }
    return t;
}

sct_storage *sct_t_storage(size_t bytes, int device) {
    sct_storage *st = (sct_storage *)sct_new(sizeof *st, &storage_type, "Tensor");
    st->bytes = bytes;
    st->device = device;
    st->gpu = NULL;
    st->ptr = NULL;
    st->mapped = st->zeros = 0;
    st->owner = NULL;
    st->owner_end = NULL;
    return st;
}

sct_tensor sct_t_over(sct_storage *st, sct_tensor t) {
    sct_tensor r = object(st, t->dtype, t->ndim, t->shape);
    r->offset = t->offset;
    memcpy(r->stride, t->stride, sizeof r->stride);
    return r;
}

sct_tensor sct_t_new(int dtype, int ndim, const int64_t *shape, int device) {
    size_t n = sct_dtype_size(dtype);
    bool fits = true, empty = false;
    for (int i = 0; i < ndim; i++) {
        empty = empty || shape[i] == 0;
        fits = !__builtin_mul_overflow(n, (size_t)shape[i], &n) && fits;
    }
    if (empty) n = 0;
    else if (!fits || n > SIZE_MAX / 4) sct_out_of_memory(); /* more numbers than any computer has room for */
    sct_storage *st = sct_t_storage(n, device);
    if (device == SCT_GPU || sct_gpu_shares()) sct_gpu_alloc(st);
    else st->ptr = sct_buffer_new(n);
    return object(st, dtype, ndim, shape);
}

/* A second tensor over the buffer of `t`, the same for now. */
static sct_tensor view(sct_tensor t) {
    sct_tensor v = (sct_tensor)sct_new(sizeof *v, &sct_t_tensor, "Tensor");
    sct_dup(&t->st->hdr);
    v->st = t->st;
    v->offset = t->offset;
    v->dtype = t->dtype;
    v->ndim = t->ndim;
    memcpy(v->shape, t->shape, sizeof v->shape);
    memcpy(v->stride, t->stride, sizeof v->stride);
    return v;
}

void *sct_t_data(sct_tensor t) {
    if (t->st->gpu != NULL) sct_gpu_sync(t->st, false); /* on either device: they share the buffer */
    return (char *)t->st->ptr + (size_t)t->offset * sct_dtype_size(t->dtype);
}

const void *sct_t_read(sct_tensor t) {
    if (t->st->gpu != NULL) sct_gpu_sync(t->st, true);
    return (const char *)t->st->ptr + (size_t)t->offset * sct_dtype_size(t->dtype);
}

bool sct_t_contiguous(sct_tensor t) {
    int64_t step = 1;
    for (int i = t->ndim - 1; i >= 0; i--) {
        if (t->shape[i] != 1 && t->stride[i] != step) return false;
        step *= t->shape[i];
    }
    return true;
}

bool sct_t_unique(sct_tensor t) {
    return t->hdr.rc == 1 && t->st->hdr.rc == 1 && t->st->mapped == 0 && t->st->owner == NULL && (t->st->gpu == NULL || sct_gpu_unique(t->st));
}

/* ---- errors ---- */

static int show_shape(char *out, size_t cap, const int64_t *shape, int n) {
    int k = snprintf(out, cap, "[");
    for (int i = 0; i < n && k < (int)cap - 24; i++)
        k += snprintf(out + k, cap - (size_t)k, "%s%lld", i ? ", " : "", (long long)shape[i]);
    return k + snprintf(out + k, cap - (size_t)k, "]");
}

SCT_NORETURN void sct_shape_error(const char *what, const int64_t *a, int na, const int64_t *b, int nb,
                                  const sct_loc *loc) {
    char x[256], y[256], label[640];
    show_shape(x, sizeof x, a, na);
    if (b != NULL) {
        show_shape(y, sizeof y, b, nb);
        snprintf(label, sizeof label, "%s: %s and %s", what, x, y);
    } else {
        snprintf(label, sizeof label, "%s: %s", what, x);
    }
    sct_panic("E0511", "shape mismatch", loc, label);
}

static int axis_of(sct_tensor t, int64_t axis, const sct_loc *loc) {
    int64_t k = axis < 0 ? axis + t->ndim : axis;
    if (k < 0 || k >= t->ndim) {
        char what[64];
        snprintf(what, sizeof what, "no dimension %lld", (long long)axis);
        sct_shape_error(what, t->shape, t->ndim, NULL, 0, loc);
    }
    return (int)k;
}

static void check_dims(const int64_t *dims, int n, const sct_loc *loc) {
    if (n > SCT_MAX_DIMS) sct_shape_error("too many dimensions", dims, SCT_MAX_DIMS, NULL, 0, loc);
    for (int i = 0; i < n; i++)
        if (dims[i] < 0) sct_shape_error("a size is negative", dims, n, NULL, 0, loc);
}

void sct_t_check(sct_tensor t, int rest, const int64_t *dims, int n, const sct_loc *loc) {
    bool ok = rest < 0 ? t->ndim == n : t->ndim >= n;
    for (int i = 0; ok && i < n; i++) {
        int k = rest >= 0 && i >= rest ? t->ndim - (n - i) : i;
        ok = dims[i] < 0 || dims[i] == t->shape[k];
    }
    if (ok) return;
    char want[256], have[256], label[640];
    int k = snprintf(want, sizeof want, "[");
    for (int i = 0; i <= n && k < 220; i++) {
        if (i == rest) k += snprintf(want + k, sizeof want - (size_t)k, "%s...", i ? ", " : "");
        if (i == n) break;
        const char *comma = i || rest == 0 ? ", " : "";
        if (dims[i] < 0) k += snprintf(want + k, sizeof want - (size_t)k, "%s?", comma);
        else k += snprintf(want + k, sizeof want - (size_t)k, "%s%lld", comma, (long long)dims[i]);
    }
    show_shape(have, sizeof have, t->shape, t->ndim);
    snprintf(label, sizeof label, "needed %s], found %s", want, have);
    sct_panic("E0511", "shape mismatch", loc, label);
}

/* ---- items ---- */

/* An item of any dtype. Floats are computed in double, integers in int64: more than either needs. */
static double get(const void *p, int dtype, int64_t i) {
    switch (dtype) {
    case SCT_F32: return ((const float *)p)[i];
    case SCT_F64: return ((const double *)p)[i];
    case SCT_I32: return ((const int32_t *)p)[i];
    default: return (double)((const int64_t *)p)[i];
    }
}

static int64_t get_int(const void *p, int dtype, int64_t i) {
    switch (dtype) {
    case SCT_F32: return (int64_t)((const float *)p)[i];
    case SCT_F64: return (int64_t)((const double *)p)[i];
    case SCT_I32: return ((const int32_t *)p)[i];
    default: return ((const int64_t *)p)[i];
    }
}

static void put(void *p, int dtype, int64_t i, double v) {
    switch (dtype) {
    case SCT_F32: ((float *)p)[i] = (float)v; break;
    case SCT_F64: ((double *)p)[i] = v; break;
    case SCT_I32: ((int32_t *)p)[i] = (int32_t)v; break;
    default: ((int64_t *)p)[i] = (int64_t)v;
    }
}

static void put_int(void *p, int dtype, int64_t i, int64_t v) {
    switch (dtype) {
    case SCT_F32: ((float *)p)[i] = (float)v; break;
    case SCT_F64: ((double *)p)[i] = (double)v; break;
    case SCT_I32: ((int32_t *)p)[i] = (int32_t)v; break;
    default: ((int64_t *)p)[i] = v;
    }
}

static bool is_float(int dtype) { return dtype <= SCT_F64; }

/* Walks a shape in row-major order and keeps the position of each operand. */
typedef struct walk {
    int ndim, n;
    int64_t shape[SCT_MAX_DIMS], index[SCT_MAX_DIMS];
    int64_t stride[4][SCT_MAX_DIMS], at[4];
    int64_t left;
} walk;

static void walk_start(walk *w, int ndim, const int64_t *shape) {
    memset(w, 0, sizeof *w);
    w->ndim = ndim;
    w->left = 1;
    for (int i = 0; i < ndim; i++) {
        w->shape[i] = shape[i];
        w->left *= shape[i];
    }
}

/* Add an operand, aligned at the last dimension; a size of 1 is repeated. */
static void walk_add(walk *w, sct_tensor t) {
    int64_t *s = w->stride[w->n++];
    int off = w->ndim - t->ndim;
    for (int i = 0; i < t->ndim; i++) s[off + i] = t->shape[i] == 1 ? 0 : t->stride[i];
}

static void walk_next(walk *w) {
    w->left--;
    for (int i = w->ndim - 1; i >= 0; i--) {
        w->index[i]++;
        for (int k = 0; k < w->n; k++) w->at[k] += w->stride[k][i];
        if (w->index[i] < w->shape[i]) return;
        for (int k = 0; k < w->n; k++) w->at[k] -= w->stride[k][i] * w->shape[i];
        w->index[i] = 0;
    }
}

int sct_broadcast(sct_tensor *in, int n, int64_t *shape, const sct_loc *loc) {
    int ndim = 0;
    for (int k = 0; k < n; k++)
        if (in[k]->ndim > ndim) ndim = in[k]->ndim;
    for (int i = 0; i < ndim; i++) shape[i] = 1;
    for (int k = 0; k < n; k++) {
        int off = ndim - in[k]->ndim;
        for (int i = 0; i < in[k]->ndim; i++) {
            int64_t s = in[k]->shape[i], *d = &shape[off + i];
            if (*d == 1) *d = s;
            else if (s != 1 && s != *d)
                sct_shape_error("cannot broadcast", in[0]->shape, in[0]->ndim, in[k]->shape, in[k]->ndim,
                                loc);
        }
    }
    return ndim;
}

/* The device results of an operation live on: the GPU if any operand does. */
static int device_of(sct_tensor a, sct_tensor b) {
    return a->st->device == SCT_GPU || (b != NULL && b->st->device == SCT_GPU) ? SCT_GPU : SCT_CPU;
}

/* A result computed on the CPU, moved to where the operands live. */
static sct_tensor placed(sct_tensor r, int device) {
    if (device == SCT_CPU) return r;
    sct_tensor g = sct_t_to(r, SCT_GPU, NULL);
    sct_drop(&r->hdr);
    return g;
}

/* ---- making and reading ---- */

/* So many zeros are not written: the cache of a language model has room for thousands of tokens, and most of it stays empty.
 * (A buffer that a program asks for again and again comes from the pool, which is faster than new pages.) */
#if defined(SCT_GUARD) || defined(SCT_NO_POOL)
#define MANY_ZEROS SIZE_MAX
#else
#define MANY_ZEROS ((size_t)1 << 20)
#endif

sct_tensor sct_t_full(double v, int dtype, const int64_t *dims, int n, const sct_loc *loc) {
    check_dims(dims, n, loc);
    size_t bytes = sct_dtype_size(dtype);
    for (int i = 0; i < n; i++) bytes *= (size_t)dims[i];
    if (v == 0 && bytes >= MANY_ZEROS && !sct_gpu_shares()) {
        void *p = sct_zero_pages(bytes);
        if (p != NULL) {
            sct_storage *st = sct_t_storage(bytes, SCT_CPU);
            st->ptr = p, st->zeros = bytes;
            sct_count_bytes((int64_t)bytes, 0);
            return object(st, dtype, n, dims);
        }
    }
    sct_tensor t = sct_t_new(dtype, n, dims, SCT_CPU);
    int64_t count = sct_t_numel(t);
    if (v == 0) memset(t->st->ptr, 0, t->st->bytes);
    else for (int64_t i = 0; i < count; i++) put(t->st->ptr, dtype, i, v);
    return t;
}

sct_tensor sct_t_full_int(int64_t v, int dtype, const int64_t *dims, int n, const sct_loc *loc) {
    check_dims(dims, n, loc);
    sct_tensor t = sct_t_new(dtype, n, dims, SCT_CPU);
    int64_t count = sct_t_numel(t);
    for (int64_t i = 0; i < count; i++) put_int(t->st->ptr, dtype, i, v);
    return t;
}

sct_tensor sct_t_like(sct_tensor t, double v) {
    /* one item, repeated along every dimension */
    sct_tensor one = sct_t_full(v, t->dtype, NULL, 0, NULL), r = sct_t_expand(one, t->shape, t->ndim, NULL);
    sct_drop(&one->hdr);
    return placed(r, t->st->device);
}

sct_tensor sct_t_arange(int64_t n, const sct_loc *loc) {
    check_dims(&n, 1, loc);
    sct_tensor t = sct_t_new(SCT_I64, 1, &n, SCT_CPU);
    for (int64_t i = 0; i < n; i++) ((int64_t *)t->st->ptr)[i] = i;
    return t;
}

static uint64_t mix(uint64_t x) { return sct_hash_u64(x + 0x9e3779b97f4a7c15ULL); }

sct_tensor sct_t_random(int normal, int64_t seed, const int64_t *dims, int n, const sct_loc *loc) {
    check_dims(dims, n, loc);
    sct_tensor t = sct_t_new(SCT_F32, n, dims, SCT_CPU);
    float *p = (float *)t->st->ptr;
    int64_t count = sct_t_numel(t);
    uint64_t key = mix((uint64_t)seed);
    for (int64_t i = 0; i < count; i++) {
        uint64_t r = mix(key ^ mix((uint64_t)i));
        if (!normal) {
            p[i] = (float)(r >> 40) * 0x1p-24f;
            continue;
        }
        /* Box and Muller, one normal number from two uniform ones. */
        double u = ((double)(r >> 32) + 0.5) * 0x1p-32, v = (double)(r & 0xffffffffu) * 0x1p-32;
        p[i] = (float)(sqrt(-2.0 * log(u)) * cos(6.283185307179586 * v));
    }
    return t;
}

sct_tensor sct_t_from(const void *items, int src, int dtype, int ndim, const int64_t *shape) {
    sct_tensor t = sct_t_new(dtype, ndim, shape, SCT_CPU);
    if (items == NULL) return t;
    int64_t n = sct_t_numel(t);
    for (int64_t i = 0; i < n; i++) {
        if (is_float(src)) put(t->st->ptr, dtype, i, get(items, src, i));
        else put_int(t->st->ptr, dtype, i, get_int(items, src, i));
    }
    return t;
}

void sct_t_store_row(sct_tensor t, int64_t row, const void *items, int src, int64_t len,
                     const sct_loc *loc) {
    if (len != t->shape[1]) {
        int64_t want = t->shape[1];
        sct_shape_error("the rows have different lengths", &want, 1, &len, 1, loc);
    }
    for (int64_t i = 0; i < len; i++) put(t->st->ptr, t->dtype, row * len + i, get(items, src, i));
}

double sct_t_at(sct_tensor t, int64_t i) {
    int64_t at = 0;
    for (int d = t->ndim - 1; d >= 0; d--) {
        at += i % t->shape[d] * t->stride[d];
        i /= t->shape[d];
    }
    return get(sct_t_read(t), t->dtype, at);
}

int64_t sct_t_at_int(sct_tensor t, int64_t i) {
    int64_t at = 0;
    for (int d = t->ndim - 1; d >= 0; d--) {
        at += i % t->shape[d] * t->stride[d];
        i /= t->shape[d];
    }
    return get_int(sct_t_read(t), t->dtype, at);
}

double sct_t_item(sct_tensor t, const sct_loc *loc) {
    if (sct_t_numel(t) != 1)
        sct_shape_error("`item` needs one item, not", t->shape, t->ndim, NULL, 0, loc);
    return get(sct_t_read(t), t->dtype, 0);
}

int64_t sct_t_item_int(sct_tensor t, const sct_loc *loc) {
    if (sct_t_numel(t) != 1)
        sct_shape_error("`item` needs one item, not", t->shape, t->ndim, NULL, 0, loc);
    return get_int(sct_t_read(t), t->dtype, 0);
}

int64_t sct_t_size(sct_tensor t, int64_t axis, const sct_loc *loc) {
    return t->shape[axis_of(t, axis, loc)];
}

/* Printing: nested brackets, like lists. Long dimensions show their first and last three items. */
static void format_dim(sct_buf *b, sct_tensor t, const char *p, int d, int64_t at) {
    if (d == t->ndim) {
        if (t->dtype == SCT_F32) sct_buf_f32(b, ((const float *)p)[at]);
        else if (t->dtype == SCT_F64) sct_buf_f64(b, ((const double *)p)[at]);
        else sct_buf_i64(b, get_int(p, t->dtype, at));
        return;
    }
    sct_buf_putc(b, '[');
    int64_t n = t->shape[d];
    for (int64_t i = 0; i < n; i++) {
        if (i > 0) sct_buf_puts(b, ", ");
        if (n > 1000 && i == 3) {
            sct_buf_puts(b, "..., ");
            i = n - 3;
        }
        format_dim(b, t, p, d + 1, at + i * t->stride[d]);
    }
    sct_buf_putc(b, ']');
}

void sct_t_format(sct_buf *b, sct_tensor t) {
    char head[64];
    if (t == NULL) {
        sct_buf_puts(b, "Tensor()");
        return;
    }
    sct_buf_puts(b, "Tensor(");
    if (t->dtype >= SCT_BYTES) { /* packed: only what it is */
        char shape[256];
        show_shape(shape, sizeof shape, t->shape, t->ndim);
        sct_buf_puts(b, shape);
        sct_buf_puts(b, ", ");
        sct_buf_str(b, sct_t_format_name(t), true);
        sct_buf_putc(b, ')');
        return;
    }
    format_dim(b, t, (const char *)sct_t_read(t), 0, 0);
    snprintf(head, sizeof head, ", %s", DTYPES[t->dtype]);
    sct_buf_puts(b, head);
    if (t->st->device == SCT_GPU) sct_buf_puts(b, ", gpu");
    sct_buf_putc(b, ')');
}

/* ---- views ---- */

sct_tensor sct_t_copy(sct_tensor t) {
    if (t->st->device == SCT_GPU) {
        sct_tensor g = sct_gpu_copy(t);
        if (g != NULL) return g;
    }
    sct_tensor r = sct_t_new(t->dtype, t->ndim, t->shape, SCT_CPU);
    sct_t_pack(t, r->st->ptr);
    return placed(r, t->st->device);
}

/* The strides that show the items of `t` in the shape `d` without a copy. A new dimension may be a part of an old
 * one, or go over several old ones that lie behind each other in memory. False: it takes a copy. */
static bool strides_for(sct_tensor t, int n, const int64_t *d, int64_t *stride) {
    int at = n - 1;
    for (int i = t->ndim - 1; i >= 0;) {
        if (t->shape[i] == 1) {
            i--;
            continue;
        }
        const int64_t step = t->stride[i];
        int64_t items = t->shape[i--], used = 1;
        for (; i >= 0 && (t->shape[i] == 1 || t->stride[i] == items * step); i--) items *= t->shape[i];
        for (; at >= 0 && (used < items || d[at] == 1); at--) {
            stride[at] = used * step;
            used *= d[at];
        }
        if (used != items) return false;
    }
    for (; at >= 0; at--) stride[at] = 1;
    return true;
}

sct_tensor sct_t_reshape(sct_tensor t, const int64_t *dims, int n, const sct_loc *loc) {
    int64_t d[SCT_MAX_DIMS], known = 1, count = sct_t_numel(t);
    int guess = -1;
    if (n > SCT_MAX_DIMS) check_dims(dims, n, loc);
    for (int i = 0; i < n; i++) {
        d[i] = dims[i];
        if (d[i] == -1 && guess < 0) guess = i;
        else known *= d[i];
    }
    if (guess >= 0) d[guess] = known != 0 ? count / known : 0;
    int64_t total = 1;
    for (int i = 0; i < n; i++) total *= d[i];
    if (total != count) sct_shape_error("a reshape must keep the number of items", t->shape, t->ndim, dims, n, loc);
    int64_t stride[SCT_MAX_DIMS];
    const bool same = count > 0 && !sct_t_contiguous(t) && strides_for(t, n, d, stride);
    sct_tensor from = same || sct_t_contiguous(t) ? t : sct_t_copy(t);
    sct_dup(&from->st->hdr);
    sct_tensor r = object(from->st, t->dtype, n, d);
    r->offset = from->offset;
    if (same) memcpy(r->stride, stride, (size_t)n * sizeof *stride);
    if (from != t) sct_drop(&from->hdr);
    return r;
}

sct_tensor sct_t_permute(sct_tensor t, const int64_t *axes, int n, const sct_loc *loc) {
    if (n != t->ndim) sct_shape_error("`permute` needs every dimension once", t->shape, t->ndim, axes, n, loc);
    sct_tensor r = view(t);
    for (int i = 0; i < n; i++) {
        int k = axis_of(t, axes[i], loc);
        r->shape[i] = t->shape[k];
        r->stride[i] = t->stride[k];
    }
    return r;
}

sct_tensor sct_t_transpose(sct_tensor t, int64_t a, int64_t b, const sct_loc *loc) {
    int i = axis_of(t, a, loc), j = axis_of(t, b, loc);
    sct_tensor r = view(t);
    r->shape[i] = t->shape[j];
    r->stride[i] = t->stride[j];
    r->shape[j] = t->shape[i];
    r->stride[j] = t->stride[i];
    return r;
}

sct_tensor sct_t_expand(sct_tensor t, const int64_t *dims, int n, const sct_loc *loc) {
    check_dims(dims, n, loc);
    int off = n - t->ndim;
    if (off < 0) sct_shape_error("cannot expand", t->shape, t->ndim, dims, n, loc);
    sct_tensor r = view(t);
    r->ndim = n;
    for (int i = 0; i < n; i++) {
        int64_t s = i < off ? 1 : t->shape[i - off];
        if (s != dims[i] && s != 1) {
            sct_shape_error("cannot expand", t->shape, t->ndim, dims, n, loc);
        }
        r->shape[i] = dims[i];
        r->stride[i] = s == dims[i] && i >= off ? t->stride[i - off] : 0;
    }
    return r;
}

sct_tensor sct_t_expand_as(sct_tensor t, sct_tensor like, const sct_loc *loc) {
    return sct_t_expand(t, like->shape, like->ndim, loc);
}

sct_tensor sct_t_share(sct_tensor t) {
    sct_dup(&t->hdr);
    return t;
}

sct_tensor sct_t_reshape_as(sct_tensor t, sct_tensor like, const sct_loc *loc) {
    return sct_t_reshape(t, like->shape, like->ndim, loc);
}

sct_tensor sct_t_unsqueeze(sct_tensor t, int64_t axis, const sct_loc *loc) {
    int64_t k = axis < 0 ? axis + t->ndim + 1 : axis;
    if (k < 0 || k > t->ndim || t->ndim == SCT_MAX_DIMS)
        sct_shape_error("no place for a new dimension", t->shape, t->ndim, NULL, 0, loc);
    sct_tensor r = view(t);
    for (int i = t->ndim; i > k; i--) {
        r->shape[i] = t->shape[i - 1];
        r->stride[i] = t->stride[i - 1];
    }
    r->ndim++;
    r->shape[k] = 1;
    r->stride[k] = 0;
    return r;
}

static sct_tensor without_dim(sct_tensor t, int k) {
    sct_tensor r = view(t);
    for (int i = k; i + 1 < t->ndim; i++) {
        r->shape[i] = t->shape[i + 1];
        r->stride[i] = t->stride[i + 1];
    }
    r->ndim--;
    return r;
}

sct_tensor sct_t_squeeze(sct_tensor t, int64_t axis, const sct_loc *loc) {
    int k = axis_of(t, axis, loc);
    if (t->shape[k] != 1)
        sct_shape_error("`squeeze` removes a dimension of size 1", t->shape, t->ndim, NULL, 0, loc);
    return without_dim(t, k);
}

sct_tensor sct_t_flatten(sct_tensor t, int64_t first, const sct_loc *loc) {
    if (t->ndim == 0) return sct_t_unsqueeze(t, 0, loc);
    int k = axis_of(t, first, loc);
    int64_t dims[SCT_MAX_DIMS];
    for (int i = 0; i < k; i++) dims[i] = t->shape[i];
    dims[k] = 1;
    for (int i = k; i < t->ndim; i++) dims[k] *= t->shape[i];
    return sct_t_reshape(t, dims, k + 1, loc);
}

sct_tensor sct_t_slice(sct_tensor t, int64_t axis, int64_t start, int64_t end, const sct_loc *loc) {
    int k = axis_of(t, axis, loc);
    if (start < 0 || end < start || end > t->shape[k]) {
        int64_t want[2] = {start, end};
        sct_shape_error("slice out of range", t->shape, t->ndim, want, 2, loc);
    }
    sct_tensor r = view(t);
    r->offset += start * t->stride[k];
    r->shape[k] = end - start;
    return r;
}

sct_tensor sct_t_select(sct_tensor t, int64_t axis, int64_t i, const sct_loc *loc) {
    int k = axis_of(t, axis, loc);
    if (i < 0 || i >= t->shape[k]) sct_index_error(loc, i, t->shape[k]);
    sct_tensor r = without_dim(t, k);
    r->offset += i * t->stride[k];
    return r;
}

/* ---- the reference primitives ---- */

static double unary_ref(int op, double x) {
    switch (op) {
    case SCT_NEG: return -x;
    case SCT_EXP: return exp(x);
    case SCT_LOG: return log(x);
    case SCT_SQRT: return sqrt(x);
    case SCT_RSQRT: return 1.0 / sqrt(x);
    case SCT_SIN: return sin(x);
    case SCT_COS: return cos(x);
    case SCT_TANH: return tanh(x);
    case SCT_ABS: return fabs(x);
    case SCT_FLOOR: return floor(x);
    case SCT_GELU: return x * 0.5 * (1.0 + erf(x * 0.7071067811865476));
    case SCT_GELU_SLOPE:
        return 0.5 * (1.0 + erf(x * 0.7071067811865476)) + x * exp(-0.5 * x * x) * 0.3989422804014327;
    default: return erf(x);
    }
}

sct_tensor sct_t_unary(int op, sct_tensor a, const sct_loc *loc) {
    (void)loc;
    sct_tensor r = sct_t_new(a->dtype, a->ndim, a->shape, SCT_CPU);
    const void *p = sct_t_data(a);
    walk w;
    walk_start(&w, a->ndim, a->shape);
    walk_add(&w, a);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        if (is_float(a->dtype)) {
            put(r->st->ptr, r->dtype, i, unary_ref(op, get(p, a->dtype, w.at[0])));
        } else {
            uint64_t x = (uint64_t)get_int(p, a->dtype, w.at[0]);
            put_int(r->st->ptr, r->dtype, i, (int64_t)(op == SCT_NEG || (int64_t)x < 0 ? 0 - x : x));
        }
    }
    return placed(r, a->st->device);
}

static double binary_ref(int op, double x, double y) {
    switch (op) {
    case SCT_ADD: return x + y;
    case SCT_SUB: return x - y;
    case SCT_MUL: return x * y;
    case SCT_DIV: return x / y;
    case SCT_POW: return pow(x, y);
    case SCT_MAXIMUM: return x > y || x != x ? x : y;
    case SCT_MINIMUM: return x < y || x != x ? x : y;
    case SCT_LT: return x < y;
    case SCT_LE: return x <= y;
    case SCT_GT: return x > y;
    case SCT_GE: return x >= y;
    case SCT_EQ: return x == y;
    default: return x != y;
    }
}

static int64_t binary_int(int op, int64_t x, int64_t y) {
    uint64_t a = (uint64_t)x, b = (uint64_t)y; /* wraps, like every fixed-size tensor library */
    switch (op) {
    case SCT_ADD: return (int64_t)(a + b);
    case SCT_SUB: return (int64_t)(a - b);
    case SCT_MUL: return (int64_t)(a * b);
    case SCT_MAXIMUM: return x > y ? x : y;
    case SCT_MINIMUM: return x < y ? x : y;
    default: return (int64_t)binary_ref(op, (x > y) - (x < y), 0);
    }
}

sct_tensor sct_t_binary(int op, sct_tensor a, sct_tensor b, const sct_loc *loc) {
    int64_t shape[SCT_MAX_DIMS];
    sct_tensor in[2] = {a, b};
    int ndim = sct_broadcast(in, 2, shape, loc);
    sct_tensor r = sct_t_new(a->dtype, ndim, shape, SCT_CPU);
    const void *p = sct_t_data(a), *q = sct_t_data(b);
    walk w;
    walk_start(&w, ndim, shape);
    walk_add(&w, a);
    walk_add(&w, b);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        if (is_float(a->dtype))
            put(r->st->ptr, r->dtype, i,
                binary_ref(op, get(p, a->dtype, w.at[0]), get(q, b->dtype, w.at[1])));
        else
            put_int(r->st->ptr, r->dtype, i,
                    binary_int(op, get_int(p, a->dtype, w.at[0]), get_int(q, b->dtype, w.at[1])));
    }
    return placed(r, device_of(a, b));
}

sct_tensor sct_t_where(sct_tensor c, sct_tensor a, sct_tensor b, const sct_loc *loc) {
    int64_t shape[SCT_MAX_DIMS];
    sct_tensor in[3] = {c, a, b};
    int ndim = sct_broadcast(in, 3, shape, loc);
    sct_tensor r = sct_t_new(a->dtype, ndim, shape, SCT_CPU);
    const void *p[3] = {sct_t_data(c), sct_t_data(a), sct_t_data(b)};
    walk w;
    walk_start(&w, ndim, shape);
    for (int k = 0; k < 3; k++) walk_add(&w, in[k]);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        int k = get(p[0], c->dtype, w.at[0]) != 0 ? 1 : 2;
        if (is_float(a->dtype)) put(r->st->ptr, r->dtype, i, get(p[k], a->dtype, w.at[k]));
        else put_int(r->st->ptr, r->dtype, i, get_int(p[k], a->dtype, w.at[k]));
    }
    return placed(r, device_of(a, b));
}

sct_tensor sct_t_cast(sct_tensor a, int dtype) {
    if (a->dtype == dtype) {
        sct_dup(&a->hdr);
        return a;
    }
    sct_tensor r = sct_t_new(dtype, a->ndim, a->shape, SCT_CPU);
    const void *p = sct_t_data(a);
    walk w;
    walk_start(&w, a->ndim, a->shape);
    walk_add(&w, a);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        if (is_float(a->dtype)) put(r->st->ptr, dtype, i, get(p, a->dtype, w.at[0]));
        else put_int(r->st->ptr, dtype, i, get_int(p, a->dtype, w.at[0]));
    }
    return placed(r, a->st->device);
}

int sct_reduced_shape(int ndim, const int64_t *from, int keep, int axis, int64_t *shape) {
    int n = 0;
    for (int i = 0; i < ndim; i++) {
        if (axis < 0 || i == axis) {
            if (keep) shape[n++] = 1;
        } else {
            shape[n++] = from[i];
        }
    }
    return n;
}

sct_tensor sct_t_reduce(int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc) {
    int k = axis == SCT_ALL ? -1 : axis_of(a, axis, loc);
    int64_t shape[SCT_MAX_DIMS], count = k < 0 ? sct_t_numel(a) : a->shape[k];
    int ndim = sct_reduced_shape(a->ndim, a->shape, keep, k, shape);
    if ((kind == SCT_MAX || kind == SCT_MIN) && count == 0)
        sct_shape_error("the largest item of nothing", a->shape, a->ndim, NULL, 0, loc);
    sct_tensor r = sct_t_new(a->dtype, ndim, shape, SCT_CPU);
    const void *p = sct_t_data(a);
    int64_t n = sct_t_numel(r), step = k < 0 ? 0 : a->stride[k];
    /* Walk the other dimensions; for each result, walk the reduced one(s). */
    walk w;
    int64_t outer[SCT_MAX_DIMS];
    for (int i = 0; i < a->ndim; i++) outer[i] = k < 0 || i == k ? 1 : a->shape[i];
    walk_start(&w, a->ndim, k < 0 ? a->shape : outer);
    memcpy(w.stride[0], a->stride, sizeof w.stride[0]);
    w.n = 1;
    for (int64_t i = 0; i < n; i++) {
        double s = 0, best = 0;
        int64_t si = 0, besti = 0;
        for (int64_t j = 0; j < count; j++) {
            int64_t at = w.at[0] + (k < 0 ? 0 : j * step);
            if (is_float(a->dtype)) {
                double x = get(p, a->dtype, at);
                s += x;
                if (j == 0 || (kind == SCT_MAX ? x > best : x < best) || x != x) best = x;
            } else {
                int64_t x = get_int(p, a->dtype, at);
                si = (int64_t)((uint64_t)si + (uint64_t)x);
                if (j == 0 || (kind == SCT_MAX ? x > besti : x < besti)) besti = x;
            }
            if (k < 0) walk_next(&w);
        }
        if (k >= 0) walk_next(&w);
        if (is_float(a->dtype))
            put(r->st->ptr, r->dtype, i,
                kind == SCT_SUM ? s : kind == SCT_MEAN ? s / (double)count : best);
        else
            put_int(r->st->ptr, r->dtype, i, kind == SCT_SUM ? si : besti);
    }
    return placed(r, a->st->device);
}

sct_tensor sct_t_argmax(sct_tensor a, int64_t axis, const sct_loc *loc) {
    SCT_TIME("(argmax)", sct_t_numel(a));
    int k = axis_of(a, axis, loc);
    if (a->shape[k] == 0) sct_shape_error("the largest item of nothing", a->shape, a->ndim, NULL, 0, loc);
    int64_t shape[SCT_MAX_DIMS], outer[SCT_MAX_DIMS];
    int ndim = sct_reduced_shape(a->ndim, a->shape, 0, k, shape);
    if (a->st->device == SCT_GPU) {
        sct_tensor g = sct_gpu_argmax(a, k, ndim, shape);
        if (g != NULL) return g;
    }
    sct_tensor r = sct_t_new(SCT_I64, ndim, shape, SCT_CPU);
    const void *p = sct_t_data(a);
    for (int i = 0; i < a->ndim; i++) outer[i] = i == k ? 1 : a->shape[i];
    walk w;
    walk_start(&w, a->ndim, outer);
    memcpy(w.stride[0], a->stride, sizeof w.stride[0]);
    w.n = 1;
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        int64_t best = 0;
        double top = get(p, a->dtype, w.at[0]);
        if (a->dtype == SCT_F32 && a->stride[k] == 1 && top == top) {
            /* First the largest item, many at a time; then where it is. */
            const float *x = (const float *)p + w.at[0];
            const int64_t n = a->shape[k];
            float most = x[0], lane[64];
            int64_t j = 0;
            /* 64 at a time: a compiler may not do that by itself, because of what is not a number. Those are never larger. */
            for (int c = 0; c < 64; c++) lane[c] = most;
            for (; j + 64 <= n; j += 64)
                for (int c = 0; c < 64; c++) lane[c] = x[j + c] > lane[c] ? x[j + c] : lane[c];
            for (int c = 0; c < 64; c++) most = lane[c] > most ? lane[c] : most;
            for (; j < n; j++) most = x[j] > most ? x[j] : most;
            while (x[best] != most) best++;
            ((int64_t *)r->st->ptr)[i] = best;
            continue;
        }
        for (int64_t j = 1; j < a->shape[k]; j++) {
            double x = get(p, a->dtype, w.at[0] + j * a->stride[k]);
            if (x > top) {
                top = x;
                best = j;
            }
        }
        ((int64_t *)r->st->ptr)[i] = best;
    }
    return placed(r, a->st->device);
}

typedef struct ranked {
    double x;
    int64_t at;
} ranked;

static bool before(ranked a, ranked b) { return a.x > b.x || (a.x == b.x && a.at < b.at); }

/* Put `v` into a heap of n items whose worst one is at the top, below place i. */
static void sift(ranked *heap, int64_t n, int64_t i, ranked v) {
    for (;;) {
        int64_t c = 2 * i + 1;
        if (c >= n) break;
        if (c + 1 < n && before(heap[c], heap[c + 1])) c++;
        if (!before(v, heap[c])) break;
        heap[i] = heap[c];
        i = c;
    }
    heap[i] = v;
}

sct_tensor sct_t_top(sct_tensor a, int64_t count, const sct_loc *loc) {
    if (a->ndim != 1) sct_shape_error("`top` needs a tensor with one dimension", a->shape, a->ndim, NULL, 0, loc);
    const int64_t n = a->shape[0], k = count < 0 ? 0 : count < n ? count : n;
    const void *p = sct_t_data(a);
    sct_tensor r = sct_t_new(SCT_I64, 1, &k, SCT_CPU);
    if (k == 0) return r;
    ranked *heap = (ranked *)sct_buffer_new((size_t)k * sizeof(ranked));
    for (int64_t i = 0; i < n; i++) {
        double x = get(p, a->dtype, i * a->stride[0]);
        ranked v = {x == x ? x : -INFINITY, i}; /* what is not a number comes last */
        if (i < k) {
            heap[i] = v;
            if (i == k - 1)
                for (int64_t j = k / 2 - 1; j >= 0; j--) sift(heap, k, j, heap[j]);
        } else if (before(v, heap[0])) {
            sift(heap, k, 0, v);
        }
    }
    for (int64_t j = k - 1; j >= 0; j--) { /* the worst one left goes to the end */
        ((int64_t *)r->st->ptr)[j] = heap[0].at;
        if (j > 0) sift(heap, j, 0, heap[j]);
    }
    sct_buffer_free(heap);
    return placed(r, a->st->device);
}

/* The shapes of a matrix product: the batch shape, and views of a and b as [batch..., m, k] and
 * [batch..., k, n]. Returns the number of batch dimensions; `shape` gets the result's shape. */
void sct_matmul_shapes(sct_tensor a, sct_tensor b, sct_product *p, const sct_loc *loc) {
    if (a->ndim == 0 || b->ndim == 0)
        sct_shape_error("`@` needs tensors with dimensions", a->shape, a->ndim, b->shape, b->ndim, loc);
    int ab = a->ndim >= 2 ? a->ndim - 2 : 0, bb = b->ndim >= 2 ? b->ndim - 2 : 0;
    p->m = a->ndim >= 2 ? a->shape[a->ndim - 2] : 1;
    p->k = a->shape[a->ndim - 1];
    p->n = b->ndim >= 2 ? b->shape[b->ndim - 1] : 1;
    int64_t kb = b->ndim >= 2 ? b->shape[b->ndim - 2] : b->shape[0];
    if (p->k != kb) sct_shape_error("`@` needs [.., m, k] @ [.., k, n]", a->shape, a->ndim, b->shape, b->ndim, loc);
    p->a_row = a->ndim >= 2 ? a->stride[a->ndim - 2] : 0;
    p->a_col = a->stride[a->ndim - 1];
    p->b_row = b->ndim >= 2 ? b->stride[b->ndim - 2] : b->stride[0];
    p->b_col = b->ndim >= 2 ? b->stride[b->ndim - 1] : 0;
    p->batch = ab > bb ? ab : bb;
    p->batches = 1;
    for (int i = 0; i < p->batch; i++) {
        int x = i - (p->batch - ab), y = i - (p->batch - bb);
        int64_t s = x < 0 ? 1 : a->shape[x], t = y < 0 ? 1 : b->shape[y];
        if (s != t && s != 1 && t != 1)
            sct_shape_error("`@` cannot broadcast", a->shape, a->ndim, b->shape, b->ndim, loc);
        p->shape[i] = s == 1 ? t : s;
        p->a_step[i] = x < 0 || s == 1 ? 0 : a->stride[x];
        p->b_step[i] = y < 0 || t == 1 ? 0 : b->stride[y];
        p->batches *= p->shape[i];
    }
    p->ndim = p->batch;
    if (a->ndim >= 2) p->shape[p->ndim++] = p->m;
    if (b->ndim >= 2) p->shape[p->ndim++] = p->n;
}

/* The offsets of batch number `i`. */
void sct_batch_at(const sct_product *p, int64_t i, int64_t *a, int64_t *b) {
    *a = *b = 0;
    for (int d = p->batch - 1; d >= 0; d--) {
        *a += i % p->shape[d] * p->a_step[d];
        *b += i % p->shape[d] * p->b_step[d];
        i /= p->shape[d];
    }
}

sct_tensor sct_t_matmul_ref(sct_tensor a, sct_tensor b, const sct_loc *loc) {
    sct_product p;
    sct_matmul_shapes(a, b, &p, loc);
    sct_tensor r = sct_t_new(a->dtype, p.ndim, p.shape, SCT_CPU);
    const void *x = sct_t_data(a), *y = sct_t_data(b);
    int64_t at = 0;
    for (int64_t q = 0; q < p.batches; q++) {
        int64_t oa, ob;
        sct_batch_at(&p, q, &oa, &ob);
        for (int64_t i = 0; i < p.m; i++) {
            for (int64_t j = 0; j < p.n; j++) {
                double s = 0;
                for (int64_t k = 0; k < p.k; k++)
                    s += get(x, a->dtype, oa + i * p.a_row + k * p.a_col) *
                         get(y, b->dtype, ob + k * p.b_row + j * p.b_col);
                put(r->st->ptr, r->dtype, at++, s);
            }
        }
    }
    return placed(r, device_of(a, b));
}

/* Copy the items of `src` into the part of `dst` that starts at item `at` with strides `stride`. */
static void copy_into(sct_tensor dst, int64_t at, const int64_t *stride, sct_tensor src) {
    if (dst->st->device == SCT_GPU && sct_gpu_place(dst, at, stride, src, false)) return;
    (void)sct_t_data(dst); /* the GPU may still have to read what is there now (x[i] = v) */
    bool rows = dst->dtype == src->dtype && dst->st->device == SCT_CPU && src->st->device == SCT_CPU;
    for (int64_t d = src->ndim - 1, n = 1; rows && d >= 0; n *= src->shape[d--]) rows = src->shape[d] == 1 || stride[d] == n;
    if (rows) {
        sct_t_pack(src, (char *)dst->st->ptr + (size_t)at * sct_dtype_size(dst->dtype));
        return;
    }
    const void *p = sct_t_data(src);
    walk w;
    walk_start(&w, src->ndim, src->shape);
    walk_add(&w, src);
    memcpy(w.stride[1], stride, (size_t)src->ndim * sizeof *stride);
    w.n = 2;
    for (; w.left > 0; walk_next(&w)) {
        if (is_float(dst->dtype)) put(dst->st->ptr, dst->dtype, at + w.at[1], get(p, src->dtype, w.at[0]));
        else put_int(dst->st->ptr, dst->dtype, at + w.at[1], get_int(p, src->dtype, w.at[0]));
    }
}

sct_tensor sct_t_concat(sct_tensor *items, int64_t n, int64_t axis, const sct_loc *loc) {
    if (n == 0) sct_shape_error("`concat` of no tensors", &n, 0, NULL, 0, loc);
    int k = axis_of(items[0], axis, loc);
    int64_t shape[SCT_MAX_DIMS];
    memcpy(shape, items[0]->shape, sizeof shape);
    for (int64_t i = 1; i < n; i++) {
        bool ok = items[i]->ndim == items[0]->ndim;
        for (int d = 0; ok && d < items[0]->ndim; d++) ok = d == k || items[i]->shape[d] == shape[d];
        if (!ok) sct_shape_error("`concat` needs the same sizes besides its axis", items[0]->shape, items[0]->ndim, items[i]->shape, items[i]->ndim, loc);
        shape[k] += items[i]->shape[k];
    }
    int device = items[0]->st->device;
    sct_tensor r = sct_t_new(items[0]->dtype, items[0]->ndim, shape, device);
    int64_t at = 0;
    for (int64_t i = 0; i < n; i++) {
        copy_into(r, at, r->stride, items[i]);
        at += items[i]->shape[k] * r->stride[k];
    }
    return r;
}

sct_tensor sct_t_stack(sct_tensor *items, int64_t n, int64_t axis, const sct_loc *loc) {
    if (n == 0) sct_shape_error("`stack` of no tensors", &n, 0, NULL, 0, loc);
    sct_tensor *v = (sct_tensor *)sct_xrealloc(NULL, (size_t)n * sizeof *v);
    for (int64_t i = 0; i < n; i++) v[i] = sct_t_unsqueeze(items[i], axis, loc);
    sct_tensor r = sct_t_concat(v, n, axis, loc);
    for (int64_t i = 0; i < n; i++) sct_drop(&v[i]->hdr);
    free(v);
    return r;
}

static int64_t position(const void *p, sct_tensor index, int64_t at, int64_t size, const sct_loc *loc) {
    int64_t i = get_int(p, index->dtype, at);
    if (i < 0 || i >= size) sct_index_error(loc, i, size);
    return i;
}

/* The positions of an operation that the GPU does: a shader cannot stop the program. */
static void check_positions(sct_tensor index, int64_t size, const sct_loc *loc) {
    const void *p = sct_t_read(index);
    walk w;
    walk_start(&w, index->ndim, index->shape);
    walk_add(&w, index);
    for (; w.left > 0; walk_next(&w)) (void)position(p, index, w.at[0], size, loc);
}

static void check_gather(sct_tensor a, sct_tensor index, int k, const sct_loc *loc) {
    bool ok = a->ndim == index->ndim;
    for (int d = 0; ok && d < a->ndim; d++) ok = d == k || index->shape[d] <= a->shape[d];
    if (!ok) sct_shape_error("the index does not fit the tensor", a->shape, a->ndim, index->shape, index->ndim, loc);
}

/* Zeros of the shape of `like`, in a buffer of their own. */
static sct_tensor zeros_on(int device, sct_tensor like, const sct_loc *loc) {
    if (device == SCT_CPU) { /* for gradients, in every step: from the pool */
        sct_tensor r = sct_t_new(like->dtype, like->ndim, like->shape, SCT_CPU);
        memset(r->st->ptr, 0, r->st->bytes);
        return r;
    }
    sct_tensor one = sct_t_full(0, like->dtype, NULL, 0, loc), moved = sct_t_to(one, device, loc);
    sct_tensor wide = sct_t_expand(moved, like->shape, like->ndim, loc), r = sct_t_copy(wide);
    sct_drop(&one->hdr);
    sct_drop(&moved->hdr);
    sct_drop(&wide->hdr);
    return r;
}

sct_tensor sct_t_unslice(sct_tensor g, sct_tensor like, int64_t axis, int64_t start, const sct_loc *loc) {
    SCT_TIME("(unslice)", sct_t_numel(like));
    int k = axis_of(like, axis, loc);
    sct_tensor r = zeros_on(g->st->device, like, loc);
    copy_into(r, start * r->stride[k], r->stride, g);
    return r;
}

sct_tensor sct_t_unselect(sct_tensor g, sct_tensor like, int64_t axis, int64_t i, const sct_loc *loc) {
    int k = axis_of(like, axis, loc);
    sct_tensor u = sct_t_unsqueeze(g, k, loc), r = sct_t_unslice(u, like, k, i, loc);
    sct_drop(&u->hdr);
    return r;
}

sct_tensor sct_t_gather(sct_tensor a, sct_tensor index, int64_t axis, const sct_loc *loc) {
    SCT_TIME("(gather)", sct_t_numel(index));
    int k = axis_of(a, axis, loc);
    check_gather(a, index, k, loc);
    if (a->st->device == SCT_GPU) {
        int64_t stride[SCT_MAX_DIMS];
        memcpy(stride, a->stride, sizeof stride);
        stride[k] = 0;
        check_positions(index, a->shape[k], loc);
        sct_tensor g = sct_gpu_gather(a, stride, a->stride[k], index, index->stride, index->ndim, index->shape);
        if (g != NULL) return g;
    }
    sct_tensor r = sct_t_new(a->dtype, index->ndim, index->shape, SCT_CPU);
    const void *p = sct_t_data(a), *q = sct_t_data(index);
    walk w;
    walk_start(&w, index->ndim, index->shape);
    walk_add(&w, index);
    memcpy(w.stride[1], a->stride, sizeof w.stride[1]);
    w.stride[1][k] = 0;
    w.n = 2;
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        int64_t at = w.at[1] + position(q, index, w.at[0], a->shape[k], loc) * a->stride[k];
        if (is_float(a->dtype)) put(r->st->ptr, r->dtype, i, get(p, a->dtype, at));
        else put_int(r->st->ptr, r->dtype, i, get_int(p, a->dtype, at));
    }
    return placed(r, a->st->device);
}

sct_tensor sct_t_scatter_add(sct_tensor a, sct_tensor index, sct_tensor v, int64_t axis,
                             const sct_loc *loc) {
    SCT_TIME("(scatter_add)", sct_t_numel(v));
    int k = axis_of(a, axis, loc);
    check_gather(a, index, k, loc);
    check_gather(v, index, k, loc);
    if (a->st->device == SCT_GPU) {
        /* Everything but dimension k is counted through; k comes last. */
        int64_t shape[SCT_MAX_DIMS], s[3][SCT_MAX_DIMS];
        sct_tensor g = sct_t_copy(a), of[3] = {g, index, v};
        for (int t = 0; t < 3; t++) {
            int n = 0;
            for (int d = 0; d < a->ndim; d++)
                if (d != k) s[t][n++] = of[t]->stride[d];
            s[t][n] = of[t]->stride[k];
        }
        int n = sct_reduced_shape(index->ndim, index->shape, 0, k, shape);
        check_positions(index, a->shape[k], loc);
        if (sct_gpu_scatter(g, s[0], index, s[1], v, s[2], index->shape[k], n, shape)) return g;
        sct_drop(&g->hdr);
    }
    sct_tensor c = sct_t_to(a, SCT_CPU, loc), r = sct_t_copy(c);
    sct_drop(&c->hdr);
    const void *p = sct_t_data(v), *q = sct_t_data(index);
    walk w;
    walk_start(&w, index->ndim, index->shape);
    walk_add(&w, index);
    memcpy(w.stride[1], v->stride, sizeof w.stride[1]);
    memcpy(w.stride[2], r->stride, sizeof w.stride[2]);
    w.stride[2][k] = 0;
    w.n = 3;
    for (; w.left > 0; walk_next(&w)) {
        int64_t at = w.at[2] + position(q, index, w.at[0], r->shape[k], loc) * r->stride[k];
        if (is_float(r->dtype)) put(r->st->ptr, r->dtype, at, get(r->st->ptr, r->dtype, at) + get(p, v->dtype, w.at[1]));
        else put_int(r->st->ptr, r->dtype, at, get_int(r->st->ptr, r->dtype, at) + get_int(p, v->dtype, w.at[1]));
    }
    return placed(r, a->st->device);
}

sct_tensor sct_t_take(sct_tensor a, sct_tensor index, const sct_loc *loc) {
    SCT_TIME("(take)", sct_t_numel(index));
    if (a->ndim == 0 || a->ndim - 1 + index->ndim > SCT_MAX_DIMS)
        sct_shape_error("`take` cannot pick rows", a->shape, a->ndim, index->shape, index->ndim, loc);
    int64_t shape[SCT_MAX_DIMS], row = 1;
    int n = 0;
    for (int i = 0; i < index->ndim; i++) shape[n++] = index->shape[i];
    for (int i = 1; i < a->ndim; i++) {
        shape[n++] = a->shape[i];
        row *= a->shape[i];
    }
    if (a->st->device == SCT_GPU) {
        int64_t rows[SCT_MAX_DIMS] = {0}, at[SCT_MAX_DIMS] = {0};
        for (int i = 0; i < index->ndim; i++) at[i] = index->stride[i];
        for (int i = 1; i < a->ndim; i++) rows[index->ndim + i - 1] = a->stride[i];
        check_positions(index, a->shape[0], loc);
        sct_tensor g = sct_gpu_gather(a, rows, a->stride[0], index, at, n, shape);
        if (g != NULL) return g;
    }
    sct_tensor from = sct_t_contiguous(a) ? a : sct_t_copy(a);
    sct_tensor r = sct_t_new(a->dtype, n, shape, SCT_CPU);
    const char *p = (const char *)sct_t_data(from);
    const void *q = sct_t_data(index);
    size_t bytes = (size_t)row * sct_dtype_size(a->dtype);
    walk w;
    walk_start(&w, index->ndim, index->shape);
    walk_add(&w, index);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w))
        memcpy((char *)r->st->ptr + (size_t)i * bytes,
               p + (size_t)position(q, index, w.at[0], a->shape[0], loc) * bytes, bytes);
    if (from != a) sct_drop(&from->hdr);
    return placed(r, a->st->device);
}

sct_tensor sct_t_put_add(sct_tensor a, sct_tensor index, sct_tensor v, const sct_loc *loc) {
    SCT_TIME("(put_add)", sct_t_numel(v));
    int64_t row = 1;
    for (int i = 1; i < a->ndim; i++) row *= a->shape[i];
    if (sct_t_numel(v) != row * sct_t_numel(index))
        sct_shape_error("the rows do not fit", a->shape, a->ndim, v->shape, v->ndim, loc);
    if (a->st->device == SCT_GPU) {
        /* Count through the items of a row; the positions come last. */
        int64_t n = sct_t_numel(index), wide[2] = {n, row}, zero[SCT_MAX_DIMS] = {0}, to[SCT_MAX_DIMS];
        sct_tensor g = sct_t_copy(a), i = sct_t_reshape(index, &n, 1, loc), x = sct_t_reshape(v, wide, 2, loc);
        int64_t of_v[2] = {x->stride[1], x->stride[0]};
        zero[1] = i->stride[0];
        to[0] = 1; /* `g` is contiguous: its rows are one dimension */
        to[1] = row;
        check_positions(i, a->shape[0], loc);
        bool ok = sct_gpu_scatter(g, to, i, zero, x, of_v, n, 1, &row);
        sct_drop(&i->hdr);
        sct_drop(&x->hdr);
        if (ok) return g;
        sct_drop(&g->hdr);
    }
    sct_tensor c = sct_t_to(a, SCT_CPU, loc), r = sct_t_copy(c);
    sct_drop(&c->hdr);
    sct_tensor from = sct_t_contiguous(v) ? v : sct_t_copy(v);
    const void *p = sct_t_data(from), *q = sct_t_data(index);
    walk w;
    walk_start(&w, index->ndim, index->shape);
    walk_add(&w, index);
    for (int64_t i = 0; w.left > 0; i++, walk_next(&w)) {
        int64_t at = position(q, index, w.at[0], a->shape[0], loc) * row;
        for (int64_t j = 0; j < row; j++) {
            if (r->dtype == SCT_F32) ((float *)r->st->ptr)[at + j] += ((const float *)p)[i * row + j];
            else put(r->st->ptr, r->dtype, at + j, get(r->st->ptr, r->dtype, at + j) + get(p, v->dtype, i * row + j));
        }
    }
    if (from != v) sct_drop(&from->hdr);
    return placed(r, a->st->device);
}

sct_tensor sct_t_set(sct_tensor a, int64_t i, sct_tensor v, const sct_loc *loc) {
    if (a->ndim == 0) sct_shape_error("no items to set", a->shape, 0, NULL, 0, loc);
    if (i < 0 || i >= a->shape[0]) sct_index_error(loc, i, a->shape[0]);
    if (!sct_t_unique(a) || !sct_t_contiguous(a)) {
        sct_tensor own = sct_t_copy(a);
        sct_drop(&a->hdr);
        a = own;
    }
    sct_tensor item = sct_t_expand(v, a->shape + 1, a->ndim - 1, loc);
    copy_into(a, a->offset + i * a->stride[0], a->stride + 1, item);
    sct_drop(&item->hdr);
    return a;
}

/* ---- devices ---- */

int64_t sct_t_device(sct_tensor t) { return t->st->device; }

int64_t sct_t_device_named(sct_str name, const sct_loc *loc) {
    if (name.len == 3 && memcmp(name.ptr, "cpu", 3) == 0) return SCT_CPU;
    bool gpu = name.len == 3 && memcmp(name.ptr, "gpu", 3) == 0;
    if (!gpu && !(name.len == 4 && memcmp(name.ptr, "auto", 4) == 0))
        sct_panic("E0505", "unknown device", loc, "a device is \"cpu\", \"gpu\" or \"auto\"");
    if (sct_gpu_available()) return SCT_GPU;
    if (gpu) {
        sct_flush();
        fputs("scepter: no usable GPU found, using the CPU\n", stderr);
    }
    return SCT_CPU;
}

sct_tensor sct_t_to(sct_tensor t, int64_t device, const sct_loc *loc) {
    (void)loc;
    if (device != SCT_CPU && !sct_gpu_available()) device = SCT_CPU;
    if (t->st->device == (int)device) {
        sct_dup(&t->hdr);
        return t;
    }
    return sct_gpu_move(t, (int)device);
}
