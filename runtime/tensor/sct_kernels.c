/* sct_kernels.c: the fast paths of the tensor runtime (sct_tensor.h): the driver of fused elementwise
 * kernels with their reductions, and the matrix product.
 *
 * Work is cut into pieces whose sizes depend only on the shapes, never on the number of threads, and
 * partial sums are added in a fixed order: a program computes the same bits on every machine with the
 * same instruction set. */
#include "sct_tensor.h"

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
#define TASK (BLOCK * 8) /* the smallest piece of work for a thread, in items */
#define MAX_INPUTS 12

/* ---- packing: any view, as consecutive items ---- */

/* A tensor stretched to a result's shape, with neighbouring dimensions joined where possible. */
typedef struct view {
    const char *p;
    int size, ndim;
    int64_t shape[SCT_MAX_DIMS], stride[SCT_MAX_DIMS];
} view;

static void view_of(view *v, sct_tensor t, int ndim, const int64_t *shape) {
    v->p = (const char *)sct_t_data(t);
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
    if (items < TASK * 4) body(env, 0, tasks);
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

static const sct_kernel SAME[2] = {{"same", same_f32, 1, SCT_F32, NULL, 0}, {"same", same_f64, 1, SCT_F64, NULL, 0}};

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
static const sct_kernel ADD[2] = {{"add", add_f32, 2, SCT_F32, NULL, 0}, {"add", add_f64, 2, SCT_F64, NULL, 0}};

sct_tensor sct_t_reduce_fast(int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc) {
    if (a->dtype > SCT_F64) return sct_t_reduce(kind, a, keep, axis, loc);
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
    return t->dtype == SCT_F32 ? *(float *)t->st->ptr == 0 : t->dtype == SCT_F64 && *(double *)t->st->ptr == 0;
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

#define MR 6
#define KC 384
#define MC (MR * 8)  /* rows and columns of the result that one task computes */
#define NC 96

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
        } \
    } \
    /* c (m x n, row-major) = a @ b */ \
    static void gemm_##NAME(int64_t m, int64_t k, int64_t n, const T *a, int64_t a_row, int64_t a_col, \
                            const T *b, int64_t b_row, int64_t b_col, T *restrict c) { \
        if (m * n * k <= 4096) { \
            memset(c, 0, (size_t)(m * n) * sizeof(T)); \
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
                            a_row, a_col, b_row, b_col, rows, p > 0}; \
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
                     p->b_row, p->b_col, (float *)q->c + oc);
        else
            gemm_f64(p->m, p->k, p->n, (const double *)q->a + oa, p->a_row, p->a_col, (const double *)q->b + ob,
                     p->b_row, p->b_col, (double *)q->c + oc);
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

sct_tensor sct_t_matmul(sct_tensor a, sct_tensor b, const sct_loc *loc) {
    if (use_reference()) return sct_t_matmul_ref(a, b, loc);
    sct_product p;
    sct_matmul_shapes(a, b, &p, loc);
#ifdef SCT_PROFILE
    char label[64];
    snprintf(label, sizeof label, "matmul %lld x [%lld, %lld] @ [%lld, %lld]", (long long)p.batches, (long long)p.m,
             (long long)p.k, (long long)p.k, (long long)p.n);
#endif
    SCT_TIME(label, p.batches * p.m * p.n * p.k);
    int device = a->st->device == SCT_GPU || b->st->device == SCT_GPU ? SCT_GPU : SCT_CPU;
    if (device == SCT_GPU) {
        sct_tensor g = sct_gpu_matmul(a, b, &p);
        if (g != NULL) return g;
    }
    sct_tensor r = sct_t_new(a->dtype, p.ndim, p.shape, SCT_CPU);
    /* One big matrix on the left with a single matrix on the right: join the batch and the rows. */
    if (p.batches > 1 && b->ndim <= 2 && a->ndim > 2 && sct_t_contiguous(a)) {
        p.m *= p.batches;
        p.batches = 1;
        p.batch = 0;
    }
    product q = {&p, (const char *)sct_t_data(a), (const char *)sct_t_data(b), (char *)r->st->ptr, a->dtype};
    void *env[] = {&q};
    int64_t work = p.m * p.n * p.k;
    /* Many small products: one per thread. Few large ones: threads inside each. */
    if (p.batches >= 4 && work * p.batches > 65536 && work < 50000000) sct_par_for(product_body, env, 0, p.batches);
    else product_body(env, 0, p.batches);
    return on_device(r, device);
}
