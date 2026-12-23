/* sct_kernels.c: the fast paths of the tensor runtime (sct_tensor.h): the driver of fused elementwise
 * kernels with their reductions, and the matrix product.
 *
 * Work is cut into pieces whose sizes depend only on the shapes, never on the number of threads, and
 * partial sums are added in a fixed order: a program computes the same bits on every machine with the
 * same instruction set. */
#if defined(SCT_PROFILE) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* clock_gettime */
#endif
#include "sct_tensor.h"

#include "sct_kmath.h"
#include "sct_tensor_impl.h"

#if defined(SCT_PROFILE) && defined(_WIN32)
#include <windows.h>
#endif

#ifdef SCT_PROFILE
#include <time.h>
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
        if (profile[top].ns * 200 < all || profile[top].ns == 0) return;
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

#define BLOCK 1024      /* items a kernel sees at once: they fit the first-level cache */
#ifndef SCT_TASK
#define SCT_TASK 8
#endif
#define TASK (BLOCK * SCT_TASK) /* the smallest piece of work for a thread, in items */
#ifndef SCT_SERIAL
#define SCT_SERIAL 32768 /* below this many items one thread is faster than waking the others */
#endif
#define MAX_INPUTS 12

/* ---- packing: any view, as consecutive items ---- */

/* A tensor stretched to a result's shape, with neighbouring dimensions joined where possible. */
typedef struct view {
    const char *p;
    int size, ndim;
    int64_t shape[SCT_MAX_DIMS], stride[SCT_MAX_DIMS];
} view;

static void view_of(view *v, sct_tensor t, int ndim, const int64_t *shape) {
    v->p = (const char *)sct_t_read(t);
    v->size = (int)sct_dtype_size(t->dtype);
    v->ndim = 0;
    int off = ndim - t->ndim;
    for (int i = 0; i < ndim; i++) {
        if (shape[i] == 1) continue;
        int64_t s = i < off || t->shape[i - off] == 1 ? 0 : t->stride[i - off];
        int k = v->ndim;
        if (k > 0 && v->stride[k - 1] == s * shape[i]) {
            v->shape[k - 1] *= shape[i];
            v->stride[k - 1] = s;
        } else {
            v->shape[k] = shape[i];
            v->stride[k] = s;
            v->ndim++;
        }
    }
}

/* Is the view one run of consecutive items? */
static bool is_flat(const view *v) { return v->ndim == 0 || (v->ndim == 1 && v->stride[0] == 1); }

#define COPY_RUN(T) \
    do { \
        const T *q = (const T *)v->p + at; \
        T *o = (T *)out; \
        if (s == 1) memcpy(o, q, (size_t)run * sizeof(T)); \
        else if (s == 0) for (int64_t i = 0; i < run; i++) o[i] = *q; \
        else for (int64_t i = 0; i < run; i++) o[i] = q[i * s]; \
    } while (0)

/* Items lo .. lo + n of the view, in row-major order. */
static void pack(const view *v, int64_t lo, int64_t n, char *out) {
    if (v->ndim == 0) {
        const int64_t at = 0, s = 0, run = n;
        if (v->size == 4) COPY_RUN(int32_t);
        else COPY_RUN(int64_t);
        return;
    }
    int64_t index[SCT_MAX_DIMS], at = 0;
    for (int d = v->ndim - 1; d >= 0; d--) {
        index[d] = lo % v->shape[d];
        lo /= v->shape[d];
        at += index[d] * v->stride[d];
    }
    int last = v->ndim - 1;
    int64_t s = v->stride[last];
    while (n > 0) {
        int64_t run = v->shape[last] - index[last];
        if (run > n) run = n;
        if (v->size == 4) COPY_RUN(int32_t);
        else COPY_RUN(int64_t);
        out += run * v->size;
        n -= run;
        at -= index[last] * s;
        index[last] = 0;
        for (int d = last - 1; d >= 0; d--) {
            at += v->stride[d];
            if (++index[d] < v->shape[d]) break;
            at -= v->stride[d] * v->shape[d];
            index[d] = 0;
        }
    }
}

/* Run `body` over 0..tasks, on the thread pool when there is enough work. */
static void run_tasks(sct_par_body body, void *const *env, int64_t tasks, int64_t items) {
    if (items < SCT_SERIAL) body(env, 0, tasks);
    else sct_par_for(body, env, 0, tasks);
}

static void pack_body(void *const *env, int64_t lo, int64_t hi) {
    const view *v = (const view *)env[0];
    int64_t n = *(const int64_t *)env[2];
    int64_t from = lo * TASK, to = hi * TASK < n ? hi * TASK : n;
    pack(v, from, to - from, (char *)env[1] + from * v->size);
}

void sct_t_pack(sct_tensor t, void *out) {
    view v;
    int64_t n = sct_t_numel(t);
    if (n == 0) return;
    SCT_TIME("(copy)", n);
    view_of(&v, t, t->ndim, t->shape);
    void *env[] = {&v, out, &n};
    run_tasks(pack_body, env, (n + TASK - 1) / TASK, n);
}

/* ---- the kernel driver ---- */

static void same_f32(int64_t n, void *out, const void *const *in, const double *s) {
    (void)s;
    memcpy(out, in[0], (size_t)n * 4);
}
static void same_f64(int64_t n, void *out, const void *const *in, const double *s) {
    (void)s;
    memcpy(out, in[0], (size_t)n * 8);
}

typedef struct run {
    const sct_kernel *k;
    const double *scalars;
    int inputs;
    bool flat[MAX_INPUTS];
    view in[MAX_INPUTS];
    int64_t n; /* items before the reduction */
    char *out;
    int out_size;
    /* reductions: every result is folded from `count` items that are `inner` apart */
    int kind;
    int64_t inner, count, split; /* `split`: pieces of one reduction, folded on their own */
    double *acc;
    bool plain; /* the kernel only passes its input on */
} run;

/* Compute items lo .. lo + n (n <= BLOCK) into `out`. */
static void run_block(const run *r, int64_t lo, int64_t n, void *out) {
    _Alignas(64) char buf[MAX_INPUTS][BLOCK * 8];
    const void *in[MAX_INPUTS];
    for (int k = 0; k < r->inputs; k++) {
        if (r->flat[k]) {
            in[k] = r->in[k].p + lo * r->in[k].size;
        } else {
            in[k] = buf[k];
            /* a single repeated item stays the same in every block, but packing it again is cheap */
            pack(&r->in[k], lo, n, buf[k]);
        }
    }
    r->k->fn(n, out, in, r->scalars);
}

static void map_body(void *const *env, int64_t lo, int64_t hi) {
    const run *r = (const run *)env[0];
    int64_t end = hi * TASK < r->n ? hi * TASK : r->n;
    for (int64_t i = lo * TASK; i < end; i += BLOCK)
        run_block(r, i, end - i < BLOCK ? end - i : BLOCK, r->out + i * r->out_size);
}

/* Fold n consecutive items into one number. */
#define DEFINE_FOLD(T, NAME) \
    static double fold_##NAME(int kind, const T *x, int64_t n, double acc) { \
        T lane[16]; \
        int64_t i = 0; \
        if (kind <= SCT_MEAN) { \
            if (n >= 16) { \
                for (int j = 0; j < 16; j++) lane[j] = 0; \
                for (; i + 16 <= n; i += 16) \
                    for (int j = 0; j < 16; j++) lane[j] += x[i + j]; \
                for (int j = 0; j < 16; j++) acc += (double)lane[j]; \
            } \
            for (; i < n; i++) acc += (double)x[i]; \
            return acc; \
        } \
        bool nan = acc != acc; \
        T best = (T)acc; \
        if (kind == SCT_MAX) for (; i < n; i++) { nan |= x[i] != x[i]; best = x[i] > best ? x[i] : best; } \
        else for (; i < n; i++) { nan |= x[i] != x[i]; best = x[i] < best ? x[i] : best; } \
        return nan ? NAN : (double)best; \
    } \
    /* Fold n items into n numbers. */ \
    static void fold_each_##NAME(int kind, const T *x, int64_t n, double *acc) { \
        if (kind <= SCT_MEAN) for (int64_t i = 0; i < n; i++) acc[i] += (double)x[i]; \
        else if (kind == SCT_MAX) \
            for (int64_t i = 0; i < n; i++) acc[i] = (double)x[i] > acc[i] || x[i] != x[i] ? (double)x[i] : acc[i]; \
        else \
            for (int64_t i = 0; i < n; i++) acc[i] = (double)x[i] < acc[i] || x[i] != x[i] ? (double)x[i] : acc[i]; \
    }
DEFINE_FOLD(float, f32)
DEFINE_FOLD(double, f64)

static double fold_start(int kind) { return kind <= SCT_MEAN ? 0 : kind == SCT_MAX ? -INFINITY : INFINITY; }

/* Task t folds piece t % split of group t / split into its own row of `acc`. */
static void reduce_body(void *const *env, int64_t lo, int64_t hi) {
    const run *r = (const run *)env[0];
    _Alignas(64) char buf[BLOCK * 8];
    int64_t group = r->inner * r->count;
    for (int64_t t = lo; t < hi; t++) {
        int64_t piece = t % r->split, base = t / r->split * group;
        int64_t from = base + r->count * piece / r->split * r->inner;
        int64_t to = base + r->count * (piece + 1) / r->split * r->inner;
        double *acc = r->acc + t * r->inner;
        for (int64_t i = 0; i < r->inner; i++) acc[i] = fold_start(r->kind);
        for (int64_t i = from; i < to; i += BLOCK) {
            int64_t n = to - i < BLOCK ? to - i : BLOCK;
            const void *x = buf;
            if (r->plain) x = r->in[0].p + i * r->in[0].size; /* nothing to compute, only to add */
            else run_block(r, i, n, buf);
            if (r->inner == 1) {
                *acc = r->k->out == SCT_F32 ? fold_f32(r->kind, (const float *)x, n, *acc)
                                            : fold_f64(r->kind, (const double *)x, n, *acc);
                continue;
            }
            for (int64_t j = 0; j < n;) {
                int64_t at = (i + j - base) % r->inner, m = r->inner - at < n - j ? r->inner - at : n - j;
                if (r->k->out == SCT_F32) fold_each_f32(r->kind, (const float *)x + j, m, acc + at);
                else fold_each_f64(r->kind, (const double *)x + j, m, acc + at);
                j += m;
            }
        }
    }
}

static sct_tensor on_device(sct_tensor r, int device) {
    if (device == SCT_CPU) return r;
    sct_tensor g = sct_t_to(r, device, NULL);
    sct_drop(&r->hdr);
    return g;
}

static sct_tensor reduce_run(run *r, int ndim, const int64_t *shape, int keep, int axis) {
    int64_t to[SCT_MAX_DIMS];
    int n = sct_reduced_shape(ndim, shape, keep, axis, to);
    sct_tensor out = sct_t_new(r->k->out, n, to, SCT_CPU);
    r->inner = 1;
    r->count = axis < 0 ? r->n : shape[axis];
    if (axis >= 0)
        for (int i = axis + 1; i < ndim; i++) r->inner *= shape[i];
    int64_t results = sct_t_numel(out), groups = r->inner > 0 ? results / r->inner : 0;
    if (results == 0) return out;
    /* A few long reductions are split, so that every thread gets a part of each. */
    r->split = 1;
    if (r->n > TASK * 4 && groups < 16) {
        r->split = axis < 0 ? (r->n + TASK - 1) / TASK : 16;
        if (r->split > r->count) r->split = r->count;
        if (r->split < 1) r->split = 1;
    }
    r->acc = (double *)sct_buffer_new((size_t)(groups * r->split * r->inner) * sizeof(double));
    void *env[] = {r};
    run_tasks(reduce_body, env, groups * r->split, r->n);
    for (int64_t i = 0; i < results; i++) {
        double *a = r->acc + (i / r->inner * r->split) * r->inner + i % r->inner, v = a[0];
        for (int64_t s = 1; s < r->split; s++) fold_each_f64(r->kind, &a[s * r->inner], 1, &v);
        if (r->kind == SCT_MEAN) v /= (double)r->count;
        if (out->dtype == SCT_F32) ((float *)out->st->ptr)[i] = (float)v;
        else ((double *)out->st->ptr)[i] = v;
    }
    sct_buffer_free(r->acc);
    return out;
}

sct_tensor sct_t_kernel(const sct_kernel *k, sct_tensor *in, const double *scalars, int reduce, int keep,
                        int64_t axis, unsigned reuse, const sct_loc *loc) {
    int64_t shape[SCT_MAX_DIMS];
    int ndim = sct_broadcast(in, k->inputs, shape, loc), device = SCT_CPU, ax = -1;
    for (int i = 0; i < k->inputs; i++)
        if (in[i]->st->device == SCT_GPU) device = SCT_GPU;
    if (reduce >= 0 && axis != SCT_ALL) {
        ax = (int)(axis < 0 ? axis + ndim : axis);
        if (ax < 0 || ax >= ndim) sct_shape_error("no such dimension to reduce", shape, ndim, NULL, 0, loc);
    }
    if (device == SCT_GPU) {
        sct_tensor g = sct_gpu_kernel(k, in, scalars, reduce, keep, ax, ndim, shape);
        if (g != NULL) return g;
    }
    SCT_TIME(k->name, sct_t_numel(in[0]));
    run r = {.k = k, .scalars = scalars, .inputs = k->inputs, .n = 1, .kind = reduce};
    for (int i = 0; i < ndim; i++) r.n *= shape[i];
    if (reduce >= SCT_MAX && (ax < 0 ? r.n : shape[ax]) == 0)
        sct_shape_error("the largest item of nothing", shape, ndim, NULL, 0, loc);
    if (reduce >= 0 && k->out > SCT_F64) {
        /* whole numbers do not fit a double: reduce them with the reference */
        sct_tensor t = sct_t_kernel(k, in, scalars, -1, 0, 0, reuse, loc);
        sct_tensor s = sct_t_reduce(reduce, t, keep, axis, loc);
        sct_drop(&t->hdr);
        return s;
    }
    for (int i = 0; i < k->inputs; i++) {
        view_of(&r.in[i], in[i], ndim, shape);
        r.flat[i] = is_flat(&r.in[i]) && sct_t_numel(in[i]) == r.n;
    }
    r.plain = (k->fn == same_f32 || k->fn == same_f64) && r.flat[0];
    if (reduce >= 0) return on_device(reduce_run(&r, ndim, shape, keep, ax), device);

    sct_tensor out = NULL;
    r.out_size = (int)sct_dtype_size(k->out);
    for (int i = 0; i < k->inputs && out == NULL && device == SCT_CPU; i++) {
        if ((reuse >> i & 1u) && r.flat[i] && r.in[i].size == r.out_size && in[i]->ndim == ndim &&
            sct_t_unique(in[i])) {
            /* The caller is done with this input: write over it. */
            sct_dup(&in[i]->hdr);
            out = sct_t_reshape(in[i], shape, ndim, loc);
            sct_drop(&in[i]->hdr);
            out->dtype = k->out;
        }
    }
    if (out == NULL) out = sct_t_new(k->out, ndim, shape, SCT_CPU);
    if (r.n == 0) return out;
    r.out = (char *)sct_t_data(out);
    void *env[] = {&r};
    run_tasks(map_body, env, (r.n + TASK - 1) / TASK, r.n);
    return on_device(out, device);
}

/* ---- kernels the runtime needs itself ---- */

static const sct_kernel SAME[2] = {{"same", same_f32, 1, SCT_F32, NULL, NULL, 0, 0, 0, false}, {"same", same_f64, 1, SCT_F64, NULL, NULL, 0, 0, 0, false}};

static void add_f32(int64_t n, void *out, const void *const *in, const double *s) {
    (void)s;
    const float *a = (const float *)in[0], *b = (const float *)in[1];
    for (int64_t i = 0; i < n; i++) ((float *)out)[i] = a[i] + b[i];
}
static void add_f64(int64_t n, void *out, const void *const *in, const double *s) {
    (void)s;
    const double *a = (const double *)in[0], *b = (const double *)in[1];
    for (int64_t i = 0; i < n; i++) ((double *)out)[i] = a[i] + b[i];
}
static const sct_kernel ADD[2] = {{"add", add_f32, 2, SCT_F32, NULL, NULL, 0, 0, 0, false}, {"add", add_f64, 2, SCT_F64, NULL, NULL, 0, 0, 0, false}};

sct_tensor sct_t_reduce_fast(int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc) {
    if (a->dtype > SCT_F64) {
        sct_tensor g = a->st->device == SCT_GPU && (axis == SCT_ALL || (axis >= -a->ndim && axis < a->ndim))
                           ? sct_gpu_reduce(kind, a, keep, axis) : NULL;
        return g != NULL ? g : sct_t_reduce(kind, a, keep, axis, loc);
    }
    return sct_t_kernel(&SAME[a->dtype], &a, NULL, kind, keep, axis, 0, loc);
}

static void add_body(void *const *env, int64_t lo, int64_t hi) {
    int64_t n = *(const int64_t *)env[2], from = lo * TASK, to = hi * TASK < n ? hi * TASK : n;
    if (env[3] != NULL) {
        float *a = (float *)env[0];
        const float *b = (const float *)env[1];
        for (int64_t i = from; i < to; i++) a[i] += b[i];
    } else {
        double *a = (double *)env[0];
        const double *b = (const double *)env[1];
        for (int64_t i = from; i < to; i++) a[i] += b[i];
    }
}

/* Is every item the same zero (a gradient nothing was added to yet)? */
static bool is_zero(sct_tensor t) {
    if (t->st->bytes != sct_dtype_size(t->dtype) || t->st->device != SCT_CPU) return false;
    const void *p = sct_t_read(t);
    return t->dtype == SCT_F32 ? *(const float *)p == 0 : t->dtype == SCT_F64 && *(const double *)p == 0;
}

sct_tensor sct_t_accumulate(sct_tensor a, sct_tensor b, const sct_loc *loc) {
    if (b == NULL) return a;
    if (a == NULL) {
        sct_dup(&b->hdr);
        return b;
    }
    bool same = a->ndim == b->ndim && a->dtype == b->dtype;
    for (int i = 0; same && i < a->ndim; i++) same = a->shape[i] == b->shape[i];
    sct_tensor r = NULL;
    if (same && is_zero(a)) {
        sct_dup(&b->hdr);
        r = b;
    } else if (same && a->dtype <= SCT_F64 && a->st->device == SCT_CPU && b->st->device == SCT_CPU &&
               sct_t_unique(a) && sct_t_contiguous(a) && sct_t_contiguous(b)) {
        int64_t n = sct_t_numel(a);
        SCT_TIME("(accumulate)", n);
        void *env[] = {sct_t_data(a), sct_t_data(b), &n, a->dtype == SCT_F32 ? a : NULL};
        run_tasks(add_body, env, (n + TASK - 1) / TASK, n);
        return a;
    } else {
        sct_tensor in[] = {a, b};
        r = a->dtype <= SCT_F64 ? sct_t_kernel(&ADD[a->dtype], in, NULL, -1, 0, 0, 0, loc)
                                : sct_t_binary(SCT_ADD, a, b, loc);
    }
    sct_drop(&a->hdr);
    return r;
}

/* ---- the matrix product ----
 *
 * The method of GotoBLAS and BLIS: copy blocks of both matrices into the order in which the innermost
 * kernel reads them, so that it always finds its data in the caches. The kernel computes MR x NR items
 * of the result, in 12 vector registers; vectors of the compiler's own kind become AVX2 with FMA, NEON
 * or whatever the machine has. */

/* Sizes of the blocks. They can be set when compiling, so that bench/phase4/gemm_bench.c can try others
 * without a new compiler: -DSCT_KC=512 and so on. */
#define MR 6
#ifndef SCT_KC
#define SCT_KC 384
#endif
#ifndef SCT_MC
#define SCT_MC (MR * 8)
#endif
#ifndef SCT_NC
#define SCT_NC 96
#endif
#define KC SCT_KC
#define MC SCT_MC /* rows and columns of the result that one task computes */
#define NC SCT_NC

#define DEFINE_GEMM(T, NAME, NR) \
    typedef T vec_##NAME __attribute__((vector_size(32), aligned(sizeof(T)))); \
    /* The kernel: MR x NR items of c, from k columns and rows. `add`: to what is there already. */ \
    static void micro_##NAME(int64_t k, const T *restrict a, const T *restrict b, T *restrict c, int64_t ldc, \
                             int64_t mr, int64_t nr, bool add) { \
        enum { L = 32 / sizeof(T) }; \
        vec_##NAME r[MR][2]; \
        memset(r, 0, sizeof r); \
        for (int64_t p = 0; p < k; p++, a += MR, b += NR) { \
            vec_##NAME b0 = *(const vec_##NAME *)b, b1 = *(const vec_##NAME *)(b + L); \
            _Pragma("GCC unroll 6") for (int i = 0; i < MR; i++) { \
                vec_##NAME x = a[i] - (vec_##NAME){0}; \
                r[i][0] += x * b0; \
                r[i][1] += x * b1; \
            } \
        } \
        if (mr == MR && nr == NR) { \
            for (int i = 0; i < MR; i++) { \
                vec_##NAME *o = (vec_##NAME *)(c + i * ldc), *q = (vec_##NAME *)(c + i * ldc + L); \
                *o = add ? *o + r[i][0] : r[i][0]; \
                *q = add ? *q + r[i][1] : r[i][1]; \
            } \
            return; \
        } \
        T tmp[MR][NR]; \
        memcpy(tmp, r, sizeof tmp); \
        for (int64_t i = 0; i < mr; i++) \
            for (int64_t j = 0; j < nr; j++) c[i * ldc + j] = add ? c[i * ldc + j] + tmp[i][j] : tmp[i][j]; \
    } \
    typedef struct job_##NAME { \
        const T *a, *b; \
        T *c, *pa, *pb; \
        int64_t m, k, n, a_row, a_col, b_row, b_col, a_blocks; \
        const T *bias; /* added to every row of c, once its last block is there; or NULL */ \
        bool add; \
    } job_##NAME; \
    /* Columns q * NR ... of b, row by row. */ \
    static void pack_b_##NAME(const job_##NAME *g, int64_t q) { \
        T *o = g->pb + q * NR * g->k; \
        const int64_t col = g->b_col, w = g->n - q * NR < NR ? g->n - q * NR : NR; \
        for (int64_t p = 0; p < g->k; p++, o += NR) { \
            const T *x = g->b + p * g->b_row + q * NR * col; \
            if (col == 1 && w == NR) memcpy(o, x, sizeof(T) * NR); \
            else { \
                for (int64_t j = 0; j < w; j++) o[j] = x[j * col]; \
                for (int64_t j = w; j < NR; j++) o[j] = 0; \
            } \
        } \
    } \
    /* Rows q * MR ... of a, column by column. */ \
    static void pack_a_##NAME(const job_##NAME *g, int64_t q) { \
        T *o = g->pa + q * MR * g->k; \
        const int64_t row = g->a_row, h = g->m - q * MR < MR ? g->m - q * MR : MR; \
        for (int64_t p = 0; p < g->k; p++, o += MR) { \
            const T *x = g->a + q * MR * row + p * g->a_col; \
            for (int64_t j = 0; j < h; j++) o[j] = x[j * row]; \
            for (int64_t j = h; j < MR; j++) o[j] = 0; \
        } \
    } \
    static void pack_##NAME(void *const *env, int64_t lo, int64_t hi) { \
        const job_##NAME *g = (const job_##NAME *)env[0]; \
        for (int64_t i = lo; i < hi; i++) { \
            if (i < g->a_blocks) pack_a_##NAME(g, i); \
            else pack_b_##NAME(g, i - g->a_blocks); \
        } \
    } \
    static void part_##NAME(void *const *env, int64_t lo, int64_t hi) { \
        const job_##NAME *g = (const job_##NAME *)env[0]; \
        const int64_t wide = (g->n + NC - 1) / NC, n = g->n; \
        for (int64_t t = lo; t < hi; t++) { \
            int64_t i0 = t / wide * MC, j0 = t % wide * NC; \
            for (int64_t j = j0; j < j0 + NC && j < n; j += NR) \
                for (int64_t i = i0; i < i0 + MC && i < g->m; i += MR) \
                    micro_##NAME(g->k, g->pa + i * g->k, g->pb + j * g->k, g->c + i * n + j, n, \
                                 g->m - i < MR ? g->m - i : MR, n - j < NR ? n - j : NR, g->add); \
            if (g->bias == NULL) continue; \
            const int64_t j1 = j0 + NC < n ? j0 + NC : n; \
            for (int64_t i = i0; i < i0 + MC && i < g->m; i++) \
                for (int64_t j = j0; j < j1; j++) g->c[i * n + j] += g->bias[j]; \
        } \
    } \
    /* c (m x n, row-major) = a @ b */ \
    static void gemm_##NAME(int64_t m, int64_t k, int64_t n, const T *a, int64_t a_row, int64_t a_col, \
                            const T *b, int64_t b_row, int64_t b_col, const T *bias, T *restrict c) { \
        if (m * n * k <= 4096) { \
            for (int64_t i = 0; i < m; i++) \
                for (int64_t j = 0; j < n; j++) c[i * n + j] = bias != NULL ? bias[j] : 0; \
            for (int64_t i = 0; i < m; i++) \
                for (int64_t p = 0; p < k; p++) { \
                    const T x = a[i * a_row + p * a_col]; \
                    const T *y = b + p * b_row; \
                    T *o = c + i * n; \
                    if (b_col == 1) for (int64_t j = 0; j < n; j++) o[j] += x * y[j]; \
                    else for (int64_t j = 0; j < n; j++) o[j] += x * y[j * b_col]; \
                } \
            return; \
        } \
        int64_t rows = (m + MR - 1) / MR, strips = (n + NR - 1) / NR, deep = k < KC ? k : KC; \
        T *pa = (T *)sct_buffer_new((size_t)((rows * MR + strips * NR) * deep) * sizeof(T)); \
        for (int64_t p = 0; p < k; p += KC) { \
            int64_t kc = k - p < KC ? k - p : KC; \
            job_##NAME g = {a + p * a_col, b + p * b_row, c, pa, pa + rows * MR * deep, m, kc, n, \
                            a_row, a_col, b_row, b_col, rows, p + KC < k ? NULL : bias, p > 0}; \
            void *env[] = {&g}; \
            run_tasks(pack_##NAME, env, rows + strips, (m + n) * kc); \
            run_tasks(part_##NAME, env, (m + MC - 1) / MC * ((n + NC - 1) / NC), m * n * kc / 8); \
        } \
        sct_buffer_free(pa); \
    }
DEFINE_GEMM(float, f32, 16)
DEFINE_GEMM(double, f64, 8)

typedef struct product {
    const sct_product *p;
    const char *a, *b;
    const float *bias;
    char *c;
    int dtype;
} product;

static void product_body(void *const *env, int64_t lo, int64_t hi) {
    const product *q = (const product *)env[0];
    const sct_product *p = q->p;
    for (int64_t i = lo; i < hi; i++) {
        int64_t oa, ob, oc = i * p->m * p->n;
        sct_batch_at(p, i, &oa, &ob);
        if (q->dtype == SCT_F32)
            gemm_f32(p->m, p->k, p->n, (const float *)q->a + oa, p->a_row, p->a_col, (const float *)q->b + ob,
                     p->b_row, p->b_col, q->bias, (float *)q->c + oc);
        else
            gemm_f64(p->m, p->k, p->n, (const double *)q->a + oa, p->a_row, p->a_col, (const double *)q->b + ob,
                     p->b_row, p->b_col, NULL, (double *)q->c + oc);
    }
}

static bool use_reference(void) {
    static int known = -1;
    if (known < 0) {
        const char *e = getenv("SCEPTER_TENSOR");
        known = e != NULL && strcmp(e, "reference") == 0;
    }
    return known;
}

/* `bias`: NULL, or f32, contiguous, one item for each column. */
static sct_tensor matmul(sct_tensor a, sct_tensor b, sct_tensor bias, const sct_loc *loc) {
    sct_product p;
    sct_matmul_shapes(a, b, &p, loc);
#ifdef SCT_PROFILE
    char label[64];
    snprintf(label, sizeof label, "matmul %lld x [%lld, %lld] @ [%lld, %lld]", (long long)p.batches, (long long)p.m,
             (long long)p.k, (long long)p.k, (long long)p.n);
#endif
    SCT_TIME(label, p.batches * p.m * p.n * p.k);
    int device = a->st->device == SCT_GPU || b->st->device == SCT_GPU ? SCT_GPU : SCT_CPU;
    /* One big matrix on the left with a single matrix on the right: join the batch and the rows. */
    if (p.batches > 1 && b->ndim <= 2 && a->ndim > 2 && sct_t_contiguous(a)) {
        p.m *= p.batches;
        p.batches = 1;
        p.batch = 0;
    }
    if (device == SCT_GPU && bias == NULL) {
        sct_tensor g = sct_gpu_matmul(a, b, &p);
        if (g != NULL) return g;
    }
    sct_tensor r = sct_t_new(a->dtype, p.ndim, p.shape, SCT_CPU);
    product q = {&p, (const char *)sct_t_read(a), (const char *)sct_t_read(b),
                 bias != NULL ? (const float *)sct_t_read(bias) : NULL, (char *)r->st->ptr, a->dtype};
    void *env[] = {&q};
    int64_t work = p.m * p.n * p.k;
    /* Many small products: one per thread. Few large ones: threads inside each. */
    if (p.batches >= 4 && work * p.batches > 65536 && work < 50000000) sct_par_for(product_body, env, 0, p.batches);
    else product_body(env, 0, p.batches);
    return on_device(r, device);
}

sct_tensor sct_t_matmul(sct_tensor a, sct_tensor b, const sct_loc *loc) {
    return use_reference() ? sct_t_matmul_ref(a, b, loc) : matmul(a, b, NULL, loc);
}

/* ---- several operations of a transformer in one pass (f32) ----
 *
 * The same numbers as the operations in stdlib/orb would give, apart from rounding. What is saved are passes
 * over tensors that do not fit the caches. The work is cut by the shapes alone, never by the number of
 * threads, so the results do not depend on it. */

/* `t` with its items one after the other: itself, or a copy. The caller drops it. */
static sct_tensor flat(sct_tensor t) { return sct_t_contiguous(t) ? sct_t_share(t) : sct_t_copy(t); }

static void need_f32(sct_tensor t, const sct_loc *loc) {
    if (t->dtype != SCT_F32) sct_shape_error("this operation needs f32", t->shape, t->ndim, NULL, 0, loc);
}

sct_tensor sct_t_linear(sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc) {
    sct_tensor turned = sct_t_transpose(w, 0, 1, loc);
    if (bias->ndim != 1 || bias->shape[0] != w->shape[0])
        sct_shape_error("a bias needs one item per output", w->shape, w->ndim, bias->shape, bias->ndim, loc);
    need_f32(x, loc), need_f32(w, loc), need_f32(bias, loc);
    sct_tensor b = flat(bias), r = matmul(x, turned, b, loc);
    sct_drop(&turned->hdr);
    sct_drop(&b->hdr);
    return r;
}

/* ---- layer_norm ---- */

#define LANES 8
static inline vec_f32 load(const float *p) { return *(const vec_f32 *)p; }
static inline float lanes(vec_f32 v) {
    float t[LANES];
    memcpy(t, &v, sizeof t);
    return ((t[0] + t[4]) + (t[2] + t[6])) + ((t[1] + t[5]) + (t[3] + t[7]));
}

/* The mean of a row, and 1 / sqrt(variance + eps). */
static void row_scale(const float *x, int64_t d, float eps, float *mean, float *scale) {
    vec_f32 a = {0}, b = {0};
    int64_t j = 0;
    float s = 0;
    for (; j + 2 * LANES <= d; j += 2 * LANES) a += load(x + j), b += load(x + j + LANES);
    s = lanes(a + b);
    for (int64_t k = j; k < d; k++) s += x[k];
    const float m = s / (float)d;
    a = b = (vec_f32){0};
    for (j = 0; j + 2 * LANES <= d; j += 2 * LANES) {
        vec_f32 u = load(x + j) - m, v = load(x + j + LANES) - m;
        a += u * u, b += v * v;
    }
    s = lanes(a + b);
    for (; j < d; j++) s += (x[j] - m) * (x[j] - m);
    *mean = m;
    *scale = 1.0f / sqrtf(s / (float)d + eps);
}

typedef struct norm {
    const float *x, *w, *b, *g;
    float *y, *part;
    int64_t rows, d, each; /* `each`: rows of a task */
    float eps;
} norm;

static void norm_body(void *const *env, int64_t lo, int64_t hi) {
    const norm *n = (const norm *)env[0];
    const int64_t d = n->d, end = hi * n->each < n->rows ? hi * n->each : n->rows;
    for (int64_t i = lo * n->each; i < end; i++) {
        const float *restrict x = n->x + i * d, *restrict w = n->w, *restrict b = n->b;
        float *restrict y = n->y + i * d, m, s;
        row_scale(x, d, n->eps, &m, &s);
        for (int64_t j = 0; j < d; j++) y[j] = (x[j] - m) * s * w[j] + b[j];
    }
}

static norm norm_of(sct_tensor x, sct_tensor w, double eps, const sct_loc *loc) {
    need_f32(x, loc), need_f32(w, loc);
    if (x->ndim == 0 || w->ndim != 1 || w->shape[0] != x->shape[x->ndim - 1])
        sct_shape_error("the weight does not fit the last dimension", x->shape, x->ndim, w->shape, w->ndim, loc);
    norm n = {.d = w->shape[0], .eps = (float)eps};
    n.rows = n.d > 0 ? sct_t_numel(x) / n.d : 0;
    /* At most 64 tasks: each has its own sums on the way back. */
    n.each = n.d > 0 ? (TASK + n.d - 1) / n.d : 1;
    if (n.each < (n.rows + 63) / 64) n.each = (n.rows + 63) / 64;
    return n;
}

sct_tensor sct_t_layer_norm(sct_tensor x, sct_tensor w, sct_tensor bias, double eps, const sct_loc *loc) {
    norm n = norm_of(x, w, eps, loc);
    need_f32(bias, loc);
    if (bias->ndim != 1 || bias->shape[0] != n.d)
        sct_shape_error("the bias does not fit the last dimension", x->shape, x->ndim, bias->shape, bias->ndim, loc);
    SCT_TIME("(layer_norm)", n.rows * n.d);
    sct_tensor r = sct_t_new(SCT_F32, x->ndim, x->shape, SCT_CPU), in[3] = {flat(x), flat(w), flat(bias)};
    n.x = (const float *)sct_t_read(in[0]);
    n.w = (const float *)sct_t_read(in[1]);
    n.b = (const float *)sct_t_read(in[2]);
    n.y = (float *)r->st->ptr;
    void *env[] = {&n};
    run_tasks(norm_body, env, (n.rows + n.each - 1) / n.each, n.rows * n.d);
    for (int i = 0; i < 3; i++) sct_drop(&in[i]->hdr);
    return on_device(r, x->st->device);
}

/* With z = (x - mean) * s and h = g * w: dx = s * (h - mean(h) - z * mean(h * z)), dw = sum(g * z), db = sum(g). */
static void norm_back_body(void *const *env, int64_t lo, int64_t hi) {
    const norm *n = (const norm *)env[0];
    const int64_t d = n->d;
    for (int64_t t = lo; t < hi; t++) {
        float *restrict dw = n->part + t * 2 * d, *restrict db = dw + d;
        memset(dw, 0, (size_t)(2 * d) * sizeof(float));
        const int64_t end = (t + 1) * n->each < n->rows ? (t + 1) * n->each : n->rows;
        for (int64_t i = t * n->each; i < end; i++) {
            const float *restrict x = n->x + i * d, *restrict g = n->g + i * d, *restrict w = n->w;
            float *restrict y = n->y + i * d, m, s;
            row_scale(x, d, n->eps, &m, &s);
            vec_f32 a = {0}, b = {0};
            int64_t j = 0;
            for (; j + LANES <= d; j += LANES) {
                vec_f32 z = (load(x + j) - m) * s, u = load(g + j), h = u * load(w + j);
                a += h, b += h * z;
                *(vec_f32 *)(dw + j) += u * z;
                *(vec_f32 *)(db + j) += u;
            }
            float hs = lanes(a), hz = lanes(b);
            for (; j < d; j++) {
                float z = (x[j] - m) * s, h = g[j] * w[j];
                hs += h, hz += h * z;
                dw[j] += g[j] * z;
                db[j] += g[j];
            }
            hs /= (float)d, hz /= (float)d;
            for (j = 0; j < d; j++) y[j] = s * (g[j] * w[j] - hs - (x[j] - m) * s * hz);
        }
    }
}

sct_tensor sct_t_layer_norm_back(sct_tensor g, sct_tensor x, sct_tensor w, double eps, const sct_loc *loc) {
    norm n = norm_of(x, w, eps, loc);
    need_f32(g, loc);
    const int64_t items = n.rows * n.d, all = items + 2 * n.d, tasks = (n.rows + n.each - 1) / n.each;
    SCT_TIME("(layer_norm_back)", items);
    sct_tensor r = sct_t_new(SCT_F32, 1, &all, SCT_CPU), in[3] = {flat(x), flat(w), flat(g)};
    n.x = (const float *)sct_t_read(in[0]);
    n.w = (const float *)sct_t_read(in[1]);
    n.g = (const float *)sct_t_read(in[2]);
    n.y = (float *)r->st->ptr;
    n.part = (float *)sct_buffer_new((size_t)(tasks * 2 * n.d) * sizeof(float));
    void *env[] = {&n};
    run_tasks(norm_back_body, env, tasks, items);
    float *sum = n.y + items;
    memset(sum, 0, (size_t)(2 * n.d) * sizeof(float));
    for (int64_t t = 0; t < tasks; t++)
        for (int64_t j = 0; j < 2 * n.d; j++) sum[j] += n.part[t * 2 * n.d + j];
    sct_buffer_free(n.part);
    for (int i = 0; i < 3; i++) sct_drop(&in[i]->hdr);
    return on_device(r, g->st->device);
}

sct_tensor sct_t_part(sct_tensor all, sct_tensor like, int64_t k, const sct_loc *loc) {
    if (all->ndim == like->ndim + 1 && all->ndim > 1 && all->shape[0] == 3) return sct_t_select(all, 0, k, loc);
    const int64_t n = sct_t_numel(like), at = k == 0 ? 0 : sct_t_numel(all) - (3 - k) * n;
    sct_tensor cut = sct_t_slice(all, 0, at, at + n, loc), r = sct_t_reshape_as(cut, like, loc);
    sct_drop(&cut->hdr);
    return r;
}

sct_tensor sct_t_unpart(sct_tensor g, sct_tensor all, int64_t k, const sct_loc *loc) {
    if (all->ndim == g->ndim + 1 && all->ndim > 1 && all->shape[0] == 3) return sct_t_unselect(g, all, 0, k, loc);
    const int64_t n = sct_t_numel(g), at = k == 0 ? 0 : sct_t_numel(all) - (3 - k) * n;
    sct_tensor row = sct_t_reshape(g, &n, 1, loc), r = sct_t_unslice(row, all, 0, at, loc);
    sct_drop(&row->hdr);
    return r;
}

/* ---- attention ----
 *
 * One task computes one head, with rows of q in blocks: the scores of a block fit the first-level caches, and
 * the whole matrix of scores never exists. With `causal` a block leaves out the columns it cannot see, which
 * is nearly half of the work. */

#define ROWS (MR * 8)

typedef struct strided {
    const float *p;
    int64_t row, col;
} strided;

/* Rows of `a` (m x k) in the order the kernel reads them. */
static void pack_left(float *to, strided a, int64_t m, int64_t k) {
    job_f32 g = {.a = a.p, .pa = to, .m = m, .k = k, .a_row = a.row, .a_col = a.col};
    for (int64_t q = 0; q * MR < m; q++) pack_a_f32(&g, q);
}

/* Columns of `b` (k x n). */
static void pack_right(float *to, strided b, int64_t k, int64_t n) {
    job_f32 g = {.b = b.p, .pb = to, .n = n, .k = k, .b_row = b.row, .b_col = b.col};
    for (int64_t q = 0; q * 16 < n; q++) pack_b_f32(&g, q);
}

/* c (m x n, rows `ldc` apart) = or += a @ b, both packed. `b` may have been packed with more rows, `kb`. */
static void product_packed(int64_t m, int64_t k, int64_t n, const float *a, const float *b, int64_t kb, float *c,
                           int64_t ldc, bool add) {
    for (int64_t p = 0; p < k; p += KC) {
        const int64_t deep = k - p < KC ? k - p : KC;
        for (int64_t j = 0; j < n; j += 16)
            for (int64_t i = 0; i < m; i += MR)
                micro_f32(deep, a + i * k + p * MR, b + j * kb + p * 16, c + i * ldc + j, ldc,
                          m - i < MR ? m - i : MR, n - j < 16 ? n - j : 16, add || p > 0);
    }
}

/* softmax(x * scale) of n items, in place. */
static void softmax_row(float *restrict x, int64_t n, float scale) {
    float top[16], sum[16] = {0}, best = -INFINITY, s = 0;
    for (int j = 0; j < 16; j++) top[j] = -INFINITY;
    int64_t i = 0;
    for (; i + 16 <= n; i += 16)
        for (int j = 0; j < 16; j++) top[j] = x[i + j] > top[j] ? x[i + j] : top[j];
    for (int j = 0; j < 16; j++) best = top[j] > best ? top[j] : best;
    for (; i < n; i++) best = x[i] > best ? x[i] : best;
    SCT_LOOP
    for (int64_t j = 0; j < n; j++) x[j] = sct_k_exp_f32((x[j] - best) * scale);
    for (i = 0; i + 16 <= n; i += 16)
        for (int j = 0; j < 16; j++) sum[j] += x[i + j];
    for (int j = 0; j < 16; j++) s += sum[j];
    for (; i < n; i++) s += x[i];
    s = 1.0f / s;
    for (int64_t j = 0; j < n; j++) x[j] *= s;
}

typedef struct heads {
    sct_tensor g, q, k, v;
    float *out;
    int64_t t, d, n;          /* rows and columns of a head, and the number of heads */
    int64_t row, head, group; /* of `out`: from one row, head and group of heads to the next */
    int64_t per_group;
    bool causal;
} heads;

/* Head number i of a tensor. */
static strided head_of(sct_tensor t, int64_t i) {
    int64_t at = 0;
    for (int d = t->ndim - 3; d >= 0; d--) {
        at += i % t->shape[d] * t->stride[d];
        i /= t->shape[d];
    }
    return (strided){(const float *)sct_t_read(t) + at, t->stride[t->ndim - 2], t->stride[t->ndim - 1]};
}

static strided turned(strided a) { return (strided){a.p, a.col, a.row}; }
static strided from_row(strided a, int64_t i) { return (strided){a.p + i * a.row, a.row, a.col}; }

/* `n` rounded up to whole strips. */
static int64_t up(int64_t n, int64_t strip) { return (n + strip - 1) / strip * strip; }

/* The weights of rows i0 .. i0 + r: `s` (r x t). `w`: the columns they can see. */
static void weights(const heads *h, strided q, const float *keys, int64_t i0, int64_t r, int64_t w, float *left,
                    float *s) {
    const float scale = 1.0f / sqrtf((float)h->d);
    pack_left(left, from_row(q, i0), r, h->d);
    product_packed(r, h->d, w, left, keys, h->d, s, h->t, false);
    for (int64_t i = 0; i < r; i++) {
        const int64_t sees = h->causal ? i0 + i + 1 : w;
        softmax_row(s + i * h->t, sees, scale);
        memset(s + i * h->t + sees, 0, (size_t)(w - sees) * sizeof(float));
    }
}

static float *head_out(const heads *h, int64_t i) {
    return h->out + i / h->per_group * h->group + i % h->per_group * h->head;
}

static void attention_body(void *const *env, int64_t lo, int64_t hi) {
    const heads *h = (const heads *)env[0];
    const int64_t t = h->t, d = h->d, most = t > d ? t : d;
    const int64_t keys = up(t, 16) * d, values = up(d, 16) * t;
    float *buf = (float *)sct_buffer_new((size_t)(keys + values + ROWS * (t + most)) * sizeof(float));
    float *k = buf, *v = k + keys, *s = v + values, *left = s + ROWS * t;
    for (int64_t i = lo; i < hi; i++) {
        const strided q = head_of(h->q, i);
        float *y = head_out(h, i);
        pack_right(k, turned(head_of(h->k, i)), d, t);
        pack_right(v, head_of(h->v, i), t, d);
        for (int64_t i0 = 0; i0 < t; i0 += ROWS) {
            const int64_t r = t - i0 < ROWS ? t - i0 : ROWS, w = h->causal ? i0 + r : t;
            weights(h, q, k, i0, r, w, left, s);
            pack_left(left, (strided){s, t, 1}, r, w);
            product_packed(r, w, d, left, v, t, y + i0 * h->row, h->row, false);
        }
    }
    sct_buffer_free(buf);
}

/* With p the weights and y = p @ v: dv = p^T @ g; the gradient of the scores is e = p * (a - sum(p * a)) with
 * a = g @ v^T; dq = e @ k and dk = e^T @ q, both times the scale. p is computed again: it fits the cache, and
 * keeping it for the way back would be a tensor larger than all the others. */
static void attention_back_body(void *const *env, int64_t lo, int64_t hi) {
    const heads *h = (const heads *)env[0];
    const int64_t t = h->t, d = h->d, most = t > d ? t : d, third = h->n * t * d;
    const int64_t wide = up(t, 16) * d, deep = up(d, 16) * t;
    const int64_t size = 2 * wide + deep + 2 * ROWS * t + up(most, MR) * (ROWS > d ? ROWS : d) + ROWS * most + up(d, 16) * ROWS;
    float *buf = (float *)sct_buffer_new((size_t)size * sizeof(float));
    float *kt = buf, *vt = kt + wide, *k = vt + wide, *s = k + deep, *a = s + ROWS * t, *right = a + ROWS * t;
    float *left = right + up(d, 16) * ROWS;
    const float scale = 1.0f / sqrtf((float)d);
    for (int64_t i = lo; i < hi; i++) {
        const strided g = head_of(h->g, i), q = head_of(h->q, i), keys = head_of(h->k, i), v = head_of(h->v, i);
        float *dq = head_out(h, i), *dk = dq + third, *dv = dk + third;
        for (int64_t j = 0; j < t; j++) {
            memset(dk + j * h->row, 0, (size_t)d * sizeof(float));
            memset(dv + j * h->row, 0, (size_t)d * sizeof(float));
        }
        pack_right(kt, turned(keys), d, t);
        pack_right(vt, turned(v), d, t);
        pack_right(k, keys, t, d);
        for (int64_t i0 = 0; i0 < t; i0 += ROWS) {
            const int64_t r = t - i0 < ROWS ? t - i0 : ROWS, w = h->causal ? i0 + r : t;
            weights(h, q, kt, i0, r, w, left, s);
            pack_left(left, from_row(g, i0), r, d);
            product_packed(r, d, w, left, vt, d, a, t, false);
            pack_right(right, from_row(g, i0), r, d);
            pack_left(left, (strided){s, 1, t}, w, r);
            product_packed(w, r, d, left, right, r, dv, h->row, true);
            for (int64_t m = 0; m < r; m++) {
                float *restrict e = a + m * t, sum = 0;
                const float *restrict p = s + m * t;
                vec_f32 all = {0};
                int64_t j = 0;
                for (; j + LANES <= w; j += LANES) all += load(p + j) * load(e + j);
                for (; j < w; j++) sum += p[j] * e[j];
                sum += lanes(all);
                for (j = 0; j < w; j++) e[j] = scale * p[j] * (e[j] - sum);
            }
            pack_left(left, (strided){a, t, 1}, r, w);
            product_packed(r, w, d, left, k, t, dq + i0 * h->row, h->row, false);
            pack_right(right, from_row(q, i0), r, d);
            pack_left(left, (strided){a, 1, t}, w, r);
            product_packed(w, r, d, left, right, r, dk, h->row, true);
        }
    }
    sct_buffer_free(buf);
}

/* A new tensor of the shape of `like` (`first` > 0: with that dimension in front), whose rows lie in memory in
 * the order [..., row, head, column]: afterwards the heads are joined again, and that then copies nothing. */
static sct_tensor heads_new(heads *h, sct_tensor like, int64_t first) {
    int64_t shape[SCT_MAX_DIMS];
    int off = first > 0, n = like->ndim + off;
    shape[0] = first;
    for (int i = 0; i < like->ndim; i++) shape[off + i] = like->shape[i];
    const bool swap = like->ndim >= 3;
    if (swap) shape[n - 3] = like->shape[like->ndim - 2], shape[n - 2] = like->shape[like->ndim - 3];
    sct_tensor r = sct_t_new(SCT_F32, n, shape, SCT_CPU);
    if (swap) {
        int64_t s = r->stride[n - 3];
        r->stride[n - 3] = r->stride[n - 2], r->stride[n - 2] = s;
        s = r->shape[n - 3];
        r->shape[n - 3] = r->shape[n - 2], r->shape[n - 2] = s;
    }
    h->out = (float *)r->st->ptr;
    h->row = r->stride[n - 2];
    h->per_group = swap ? like->shape[like->ndim - 3] : 1;
    h->head = swap ? r->stride[n - 3] : 0;
    h->group = h->per_group * h->t * h->d;
    return r;
}

static heads heads_of(sct_tensor q, sct_tensor k, sct_tensor v, bool causal, const sct_loc *loc) {
    sct_tensor other[2] = {k, v};
    bool ok = q->ndim >= 2 && q->ndim < SCT_MAX_DIMS;
    need_f32(q, loc);
    for (int i = 0; i < 2; i++) {
        need_f32(other[i], loc);
        ok = ok && other[i]->ndim == q->ndim;
        for (int d = 0; ok && d < q->ndim; d++) ok = other[i]->shape[d] == q->shape[d];
        if (!ok) sct_shape_error("q, k and v need the same shape", q->shape, q->ndim, other[i]->shape, other[i]->ndim, loc);
    }
    heads h = {.q = q, .k = k, .v = v, .t = q->shape[q->ndim - 2], .d = q->shape[q->ndim - 1], .causal = causal};
    h.n = h.t * h.d > 0 ? sct_t_numel(q) / (h.t * h.d) : 0;
    return h;
}

static void run_heads(sct_par_body body, heads *h) {
    void *env[] = {h};
    if (h->n * h->t * h->t * h->d > 65536) sct_par_for(body, env, 0, h->n);
    else body(env, 0, h->n);
}

sct_tensor sct_t_attention(sct_tensor q, sct_tensor k, sct_tensor v, bool causal, const sct_loc *loc) {
    heads h = heads_of(q, k, v, causal, loc);
    SCT_TIME("(attention)", h.n * h.t * h.t * h.d);
    sct_tensor r = heads_new(&h, q, 0);
    if (h.n > 0) run_heads(attention_body, &h);
    return on_device(r, q->st->device);
}

sct_tensor sct_t_attention_back(sct_tensor g, sct_tensor q, sct_tensor k, sct_tensor v, bool causal,
                                const sct_loc *loc) {
    heads h = heads_of(q, k, v, causal, loc);
    (void)heads_of(g, q, q, causal, loc);
    SCT_TIME("(attention_back)", h.n * h.t * h.t * h.d);
    h.g = g;
    sct_tensor r = heads_new(&h, q, 3);
    if (h.n > 0) run_heads(attention_back_body, &h);
    return on_device(r, g->st->device);
}
