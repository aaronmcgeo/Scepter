/* sct_kernels.c: the fast paths of the tensor runtime (sct_tensor.h): the driver of fused elementwise
 * kernels with their reductions, and the matrix product.
 *
 * Work is cut into pieces whose sizes depend only on the shapes, never on the number of threads, and
 * partial sums are added in a fixed order: a program computes the same bits on every machine with the
 * same instruction set. */
#include "sct_tensor.h"

#include "sct_kmath.h"
#include "sct_tensor_impl.h"

#define BLOCK 1024      /* items a kernel sees at once: they fit the first-level cache */
#ifndef SCT_TASK
#define SCT_TASK 8
#endif
#define TASK (BLOCK * SCT_TASK) /* the smallest piece of work for a thread, in items */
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
    if (items < sct_tune.serial) body(env, 0, tasks);
    else sct_par_for(body, env, 0, tasks);
}

/* The same for a product with weights. These come from memory, which one thread cannot keep busy, so sharing pays off much
 * earlier than sct_tune.serial says, which was measured with numbers in the cache: small models wrote 12 to 21% faster. */
#define WEIGHTS_ALONE 8192
static void run_weights(sct_par_body body, void *const *env, int64_t tasks, int64_t items) {
    if (items < WEIGHTS_ALONE) body(env, 0, tasks);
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
 * kernel reads them, so that it always finds its data in the caches. Only the left one is not copied when its rows are in
 * one piece and not too far apart (sct_tune.in_place): the kernel reads MR of them at once, from left to right, which the processor foresees. The kernel computes MR x NR items
 * of the result; vectors of the compiler's own kind become AVX-512, AVX2 with FMA, NEON or whatever the machine
 * has. */

/* The size of a vector, and how many rows of the result the kernel computes: as many as there are registers for. The
 * columns are two vectors. Where vectors are smaller than 32 bytes but there are 32 of them (ARM), two make one.
 * `scepter tune --evolve matmul` tries others: SCT_MR rows, SCT_WIDE vectors of columns, and SCT_STEPS steps in a turn of
 * the innermost loop. None of them changes a bit of the result. */
#if defined(__AVX512F__) && defined(__AVX512BW__) && defined(__AVX512VL__)
#define VEC 64
#define DEFAULT_MR 12
#elif defined(__AVX2__) || defined(__ARM_NEON)
#define VEC 32
#define DEFAULT_MR 6
#else
#define VEC 16
#define DEFAULT_MR 6
#endif
#ifdef SCT_MR
#define MR SCT_MR
#else
#define MR DEFAULT_MR
#endif
#ifndef SCT_WIDE
#define SCT_WIDE 2
#endif
#ifndef SCT_STEPS
#define SCT_STEPS 1
#endif
#define NR_F32 (VEC / 4 * SCT_WIDE)
#define NR_F64 (VEC / 8 * SCT_WIDE)
/* The sizes of the blocks come from the caches (sct_tune.c). Any size gives the same bits: a sum goes on where the
 * block before it stopped. */
#define KC sct_tune.depth
#define MC (MR * sct_tune.rows) /* rows and columns of the result that one task computes */
#define NC (sct_tune.columns < NR_F32 ? NR_F32 : sct_tune.columns / NR_F32 * NR_F32) /* whole strips */

#define STRIPS_AT_ONCE 4 /* of b, when it is packed: then more than one line of each row is read */
#define LATE 64          /* so many steps before its end, the kernel asks for the next piece of c */

#if defined(__AVX__) && MR == 6
#include <immintrin.h>
#define PACK_SIX 1
/* 8 numbers of each of 6 rows, `row` apart, as 8 groups of 6. */
static inline void six_by_eight(const float *x, int64_t row, float *o) {
    const __m256 a = _mm256_loadu_ps(x), b = _mm256_loadu_ps(x + row), c = _mm256_loadu_ps(x + 2 * row);
    const __m256 d = _mm256_loadu_ps(x + 3 * row), e = _mm256_loadu_ps(x + 4 * row), f = _mm256_loadu_ps(x + 5 * row);
    const __m256 t0 = _mm256_unpacklo_ps(a, b), t1 = _mm256_unpackhi_ps(a, b), t2 = _mm256_unpacklo_ps(c, d), t3 = _mm256_unpackhi_ps(c, d);
    const __m256 u0 = _mm256_unpacklo_ps(e, f), u1 = _mm256_unpackhi_ps(e, f);
    const __m256 v0 = _mm256_shuffle_ps(t0, t2, 0x44), v1 = _mm256_shuffle_ps(t0, t2, 0xee);
    const __m256 v2 = _mm256_shuffle_ps(t1, t3, 0x44), v3 = _mm256_shuffle_ps(t1, t3, 0xee);
#define SIX(at, v, w, half, high) \
    _mm_storeu_ps(o + 6 * (at), _mm256_extractf128_ps(v, half)); \
    if (high) _mm_storeh_pi((__m64 *)(void *)(o + 6 * (at) + 4), _mm256_extractf128_ps(w, half)); \
    else _mm_storel_pi((__m64 *)(void *)(o + 6 * (at) + 4), _mm256_extractf128_ps(w, half));
    SIX(0, v0, u0, 0, 0) SIX(1, v1, u0, 0, 1) SIX(2, v2, u1, 0, 0) SIX(3, v3, u1, 0, 1)
    SIX(4, v0, u0, 1, 0) SIX(5, v1, u0, 1, 1) SIX(6, v2, u1, 1, 0) SIX(7, v3, u1, 1, 1)
#undef SIX
}
#else
#define PACK_SIX 0
static inline void six_by_eight(const float *x, int64_t row, float *o) { (void)x, (void)row, (void)o; }
#endif

#define EACH_SUM \
    _Pragma("GCC unroll 16") for (int i = 0; i < MR; i++) _Pragma("GCC unroll 4") for (int j = 0; j < SCT_WIDE; j++)

/* One row of b times one column of a, added to all of the result. */
#define GEMM_STEP(NAME) { \
    wide_##NAME y[SCT_WIDE]; \
    _Pragma("GCC unroll 4") for (int j = 0; j < SCT_WIDE; j++) y[j] = ((const wide_##NAME *)(const void *)b)[j]; \
    _Pragma("GCC unroll 16") for (int i = 0; i < MR; i++) { \
        const wide_##NAME x = at[i / 3][i % 3 * across] - (wide_##NAME){0}; \
        _Pragma("GCC unroll 4") for (int j = 0; j < SCT_WIDE; j++) r[i][j] += x * y[j]; \
    } \
    _Pragma("GCC unroll 8") for (int i = 0; i < TRIPLES; i++) at[i] += along; \
    b += SCT_WIDE * (VEC / sizeof *b); \
}
#define TRIPLES ((MR + 2) / 3)

#define DEFINE_GEMM(T, NAME, NR) \
    typedef T wide_##NAME __attribute__((vector_size(VEC), aligned(sizeof(T)))); \
    /* The kernel: MR x NR items of c, from k columns and rows. `add`: to what is there already. `next`: the piece of c that \
     * comes afterwards, or NULL. Its rows are far apart, so the processor does not guess that they are needed. \
     * Row i of a is at a + i * across, and its next column `along` further: 1 and MR in a packed strip. */ \
    static inline __attribute__((always_inline)) void core_##NAME(int64_t k, const T *restrict a, const T *restrict b, T *restrict c, int64_t ldc, \
                             int64_t mr, int64_t nr, bool add, const T *next, const int64_t across, const int64_t along) { \
        wide_##NAME r[MR][SCT_WIDE]; \
        T tmp[MR][NR]; \
        const bool all = mr == MR && nr == NR; \
        /* One vector after the other: when `r` is copied as a whole, gcc keeps it in memory and stores all of it in every step. */ \
        if (!add) EACH_SUM r[i][j] = (wide_##NAME){0}; \
        else if (all) EACH_SUM r[i][j] = ((const wide_##NAME *)(const void *)(c + i * ldc))[j]; \
        else { \
            memset(tmp, 0, sizeof tmp); \
            for (int64_t i = 0; i < mr; i++) \
                for (int64_t j = 0; j < nr; j++) tmp[i][j] = c[i * ldc + j]; \
            EACH_SUM r[i][j] = ((const wide_##NAME *)(const void *)tmp[i])[j]; \
        } \
        /* Three rows can be reached from one pointer without computing an address. With one pointer for all, clang computed three in \
         * every step, and an old Xeon was 12 to 15% slower. The empty instruction keeps it from putting them together again. */ \
        const T *at[TRIPLES]; \
        _Pragma("GCC unroll 8") for (int i = 0; i < TRIPLES; i++) { \
            at[i] = a + 3 * i * across; \
            if (across != 1) __asm__("" : "+r"(at[i])); \
        } \
        int64_t p = 0; \
        for (; SCT_STEPS > 1 && p + SCT_STEPS <= k; p += SCT_STEPS) \
            _Pragma("GCC unroll 8") for (int s = 0; s < SCT_STEPS; s++) GEMM_STEP(NAME) \
        if (next != NULL) { \
            for (; p < k - LATE; p++) GEMM_STEP(NAME) \
            for (int i = 0; i < MR; i++) { \
                __builtin_prefetch(next + i * ldc, 1); \
                __builtin_prefetch((const void *)((uintptr_t)(next + i * ldc) + (NR - 1) * sizeof(T)), 1); /* maybe behind the end */ \
            } \
        } \
        for (; p < k; p++) GEMM_STEP(NAME) \
        if (all) { \
            EACH_SUM ((wide_##NAME *)(void *)(c + i * ldc))[j] = r[i][j]; \
            return; \
        } \
        EACH_SUM ((wide_##NAME *)(void *)tmp[i])[j] = r[i][j]; \
        for (int64_t i = 0; i < mr; i++) \
            for (int64_t j = 0; j < nr; j++) c[i * ldc + j] = tmp[i][j]; \
    } \
    static __attribute__((noinline)) void micro_##NAME(int64_t k, const T *restrict a, const T *restrict b, T *restrict c, int64_t ldc, \
                             int64_t mr, int64_t nr, bool add, const T *next) { \
        core_##NAME(k, a, b, c, ldc, mr, nr, add, next, 1, MR); \
    } \
    /* MR rows of a where they are, `row` apart. */ \
    static __attribute__((noinline)) void micro_there_##NAME(int64_t k, const T *restrict a, const T *restrict b, T *restrict c, int64_t ldc, \
                             int64_t nr, bool add, const T *next, int64_t row) { \
        core_##NAME(k, a, b, c, ldc, MR, nr, add, next, row, 1); \
    } \
    typedef struct job_##NAME { \
        const T *a, *b; \
        T *c, *pa, *pb; \
        int64_t m, k, n, a_row, a_col, b_row, b_col, a_blocks; \
        const T *bias; /* added to every row of c, once its last block is there; or NULL */ \
        bool add, there; /* `there`: whole strips of a are read where they are */ \
    } job_##NAME; \
    /* `strips` whole strips of b from strip q on, whose rows are in one piece. */ \
    static void pack_strips_##NAME(const job_##NAME *g, int64_t q, int64_t strips) { \
        for (int64_t p = 0; p < g->k; p++) { \
            const T *x = g->b + p * g->b_row + q * NR; \
            for (int64_t i = 0; i < strips; i++) memcpy(g->pb + (q + i) * NR * g->k + p * NR, x + i * NR, sizeof(T) * NR); \
        } \
    } \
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
        int64_t p = 0; \
        if (PACK_SIX && sizeof(T) == 4 && g->a_col == 1 && h == MR) \
            for (; p + 8 <= g->k; p += 8, o += 8 * MR) \
                six_by_eight((const float *)(const void *)(g->a + q * MR * row + p), row, (float *)(void *)o); \
        for (; p < g->k; p++, o += MR) { \
            const T *x = g->a + q * MR * row + p * g->a_col; \
            for (int64_t j = 0; j < h; j++) o[j] = x[j * row]; \
            for (int64_t j = h; j < MR; j++) o[j] = 0; \
        } \
    } \
    static void pack_##NAME(void *const *env, int64_t lo, int64_t hi) { \
        const job_##NAME *g = (const job_##NAME *)env[0]; \
        for (int64_t i = lo; i < hi; i++) { \
            const int64_t q = i - g->a_blocks, whole = g->n / NR - q; \
            if (q < 0) pack_a_##NAME(g, i); \
            else if (g->b_col != 1 || whole < 1) pack_b_##NAME(g, q); \
            else { \
                int64_t strips = hi - i < STRIPS_AT_ONCE ? hi - i : STRIPS_AT_ONCE; \
                if (strips > whole) strips = whole; \
                pack_strips_##NAME(g, q, strips); \
                i += strips - 1; \
            } \
        } \
    } \
    static void part_##NAME(void *const *env, int64_t lo, int64_t hi) { \
        const job_##NAME *g = (const job_##NAME *)env[0]; \
        const int64_t mc = MC, nc = NC, wide = (g->n + nc - 1) / nc, n = g->n; \
        for (int64_t t = lo; t < hi; t++) { \
            int64_t i0 = t / wide * mc, j0 = t % wide * nc; \
            for (int64_t j = j0; j < j0 + nc && j < n; j += NR) \
                for (int64_t i = i0; i < i0 + mc && i < g->m; i += MR) \
                    if (g->there && i + MR <= g->m) \
                        micro_there_##NAME(g->k, g->a + i * g->a_row, g->pb + j * g->k, g->c + i * n + j, n, n - j < NR ? n - j : NR, g->add, \
                                           i + MR < i0 + mc && i + 2 * MR <= g->m ? g->c + (i + MR) * n + j \
                                           : j + 2 * NR <= n && i0 + MR <= g->m ? g->c + i0 * n + j + NR : NULL, g->a_row); \
                    else micro_##NAME(g->k, g->pa + i * g->k, g->pb + j * g->k, g->c + i * n + j, n, \
                                 g->m - i < MR ? g->m - i : MR, n - j < NR ? n - j : NR, g->add, \
                                 i + MR < i0 + mc && i + 2 * MR <= g->m ? g->c + (i + MR) * n + j \
                                 : j + 2 * NR <= n && i0 + MR <= g->m ? g->c + i0 * n + j + NR : NULL); \
            if (g->bias == NULL) continue; \
            const int64_t j1 = j0 + nc < n ? j0 + nc : n; \
            for (int64_t i = i0; i < i0 + mc && i < g->m; i++) \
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
        int64_t rows = (m + MR - 1) / MR, strips = (n + NR - 1) / NR; \
        /* Blocks of equal depth. With many rows up to a third deeper than the setting: 512 are one block and not 384 and 128, and the \
         * result is read and written less often. A result of few rows stays in the cache anyway. */ \
        const int64_t limit = m < 256 ? KC : KC * 4 / 3, blocks = (k + limit - 1) / limit, most = (k + blocks - 1) / blocks, deep = most; \
        T *pa = (T *)sct_buffer_new((size_t)((rows * MR + strips * NR) * deep) * sizeof(T)); \
        for (int64_t p = 0; p < k; p += most) { \
            int64_t kc = k - p < most ? k - p : most; \
            job_##NAME g = {a + p * a_col, b + p * b_row, c, pa, pa + rows * MR * deep, m, kc, n, \
                            a_row, a_col, b_row, b_col, rows, p + most < k ? NULL : bias, p > 0, a_col == 1 && a_row <= sct_tune.in_place && m >= MR}; \
            void *env[] = {&g}; \
            if (g.there) { \
                if (m % MR != 0) pack_a_##NAME(&g, rows - 1); \
                g.a_blocks = 0; \
                run_tasks(pack_##NAME, env, strips, (m + n) * kc); \
            } else run_tasks(pack_##NAME, env, rows + strips, (m + n) * kc); \
            run_tasks(part_##NAME, env, (m + MC - 1) / MC * ((n + NC - 1) / NC), m * n * kc / 8); \
        } \
        sct_buffer_free(pa); \
    }
DEFINE_GEMM(float, f32, NR_F32)
DEFINE_GEMM(double, f64, NR_F64)

/* ---- a few rows times a matrix ----
 *
 * What a language model does for every new token: x @ w^T, where x is one row and w is far larger than the
 * caches. Packing w, as above, would read it from memory twice and write it once. This reads each row of w
 * once and takes its products with all rows of x. */

/* Up to so many rows of x are multiplied with a matrix, and looked up in a cache (sct_t_attend), exactly like each of
 * them alone: the same bits. A language model that checks several guessed tokens at once (stdlib/orb/llm.scep) then writes
 * the same text as without guesses. More rows use kernels that add up in another order. */
#define SCT_EXACT 8

/* Up to so many rows; more when the matrix does not fit the caches, because then packing it costs most. */
#ifndef SCT_FEW
#define SCT_FEW 8
#endif
#ifndef SCT_FEW_LARGE
#define SCT_FEW_LARGE 48
#endif
/* For packed weights, which cannot be used without unpacking them. */
#ifndef SCT_FEW_PACKED
#define SCT_FEW_PACKED 16
#endif
static bool are_few(int64_t rows, int64_t items) { return rows <= (items < 262144 ? SCT_FEW : SCT_FEW_LARGE); }

#define LANES 8
typedef float vec_f32 __attribute__((vector_size(32), aligned(4)));
static inline vec_f32 load(const float *p) { return *(const vec_f32 *)p; }
static inline float lanes(vec_f32 v) {
    float t[LANES];
    memcpy(t, &v, sizeof t);
    return ((t[0] + t[4]) + (t[2] + t[6])) + ((t[1] + t[5]) + (t[3] + t[7]));
}

/* x . b. One row after the other, with eight sums: memory delivers a row fastest when it is read in one go, and
 * sct_tune.ahead bytes early (measured on an i3-1215U: 22 GB/s, against 17 for four rows at a time). */
static float dot(const float *restrict x, const float *restrict b, int64_t k) {
    const int64_t ahead = sct_tune.ahead;
    vec_f32 s[8];
    memset(s, 0, sizeof s);
    int64_t p = 0;
    for (; p + 8 * LANES <= k; p += 8 * LANES) {
        for (int i = 0; i < 4; i++) __builtin_prefetch((const char *)(b + p) + ahead + 64 * i);
        _Pragma("GCC unroll 8") for (int i = 0; i < 8; i++) s[i] += load(x + p + i * LANES) * load(b + p + i * LANES);
    }
    for (; p + LANES <= k; p += LANES) s[0] += load(x + p) * load(b + p);
    if (p < k) { /* the rest with zeros behind it: see dot_bf16 */
        float u[LANES] = {0}, v[LANES] = {0};
        memcpy(u, x + p, (size_t)(k - p) * sizeof(float));
        memcpy(v, b + p, (size_t)(k - p) * sizeof(float));
        s[0] += load(u) * load(v);
    }
    return lanes(((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7])));
}

/* r[i] = (row i of x) . b, for 4 rows that are `ldx` apart: b is loaded once for all four. */
static void dots(const float *restrict x, int64_t ldx, const float *restrict b, int64_t k, float *restrict r) {
    vec_f32 s[4][2];
    memset(s, 0, sizeof s);
    int64_t p = 0;
    for (; p + 2 * LANES <= k; p += 2 * LANES) {
        const vec_f32 b0 = load(b + p), b1 = load(b + p + LANES);
        _Pragma("GCC unroll 4") for (int i = 0; i < 4; i++) {
            s[i][0] += load(x + i * ldx + p) * b0;
            s[i][1] += load(x + i * ldx + p + LANES) * b1;
        }
    }
    for (int i = 0; i < 4; i++) {
        float sum = lanes(s[i][0] + s[i][1]);
        for (int64_t q = p; q < k; q++) sum += x[i * ldx + q] * b[q];
        r[i] = sum;
    }
}

/* The same as `dot` with a row of bf16: each number is the upper half of an f32. Also the same bits, so there is no loop
 * over single numbers at the end: a compiler may round such a loop once or twice for each number, and gcc did it
 * differently in the two functions. */
typedef uint16_t half8 __attribute__((vector_size(16), aligned(1)));
typedef uint32_t word8 __attribute__((vector_size(32)));
static inline vec_f32 load_bf16(const char *p) {
    return (vec_f32)(__builtin_convertvector(*(const half8 *)p, word8) << 16);
}
static float dot_bf16(const float *restrict x, const char *restrict b, int64_t k) {
    const int64_t ahead = sct_tune.ahead;
    vec_f32 s[8];
    memset(s, 0, sizeof s);
    int64_t p = 0;
    for (; p + 8 * LANES <= k; p += 8 * LANES) {
        __builtin_prefetch(b + 2 * p + ahead);
        __builtin_prefetch(b + 2 * p + ahead + 64);
        _Pragma("GCC unroll 8") for (int i = 0; i < 8; i++)
            s[i] += load(x + p + i * LANES) * load_bf16(b + 2 * (p + i * LANES));
    }
    for (; p + LANES <= k; p += LANES) s[0] += load(x + p) * load_bf16(b + 2 * p);
    if (p < k) {
        float u[LANES] = {0};
        char v[2 * LANES] = {0};
        memcpy(u, x + p, (size_t)(k - p) * sizeof(float));
        memcpy(v, b + 2 * p, (size_t)(k - p) * 2);
        s[0] += load(u) * load_bf16(v);
    }
    return lanes(((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7])));
}

typedef struct few {
    const float *a, *bias;
    const char *b;
    float *c;
    int64_t m, k, n, a_row, b_bytes; /* from one row of b to the next */
    int type;                        /* of b: SCT_F32 or a packed format */
    int64_t c_row;
} few;
#define FEW_ROWS 16 /* rows of the matrix that one task takes */

static void few_body(void *const *env, int64_t lo, int64_t hi) {
    const few *f = (const few *)env[0];
    const int64_t end = hi * FEW_ROWS < f->n ? hi * FEW_ROWS : f->n;
    const bool plain = f->type == SCT_F32, direct = f->type == SCT_BF16 && f->m <= 2;
    float *wide = plain || direct ? NULL : (float *)sct_buffer_new((size_t)f->k * sizeof(float));
    for (int64_t j = lo * FEW_ROWS; j < end; j++) {
        const char *b = f->b + j * f->b_bytes;
        const float add = f->bias != NULL ? f->bias[j] : 0;
        if (wide != NULL) sct_unpack_row(f->type, b, f->k, wide);
        const float *row = plain ? (const float *)b : wide;
        int64_t i = 0;
        for (; f->m > SCT_EXACT && i + 4 <= f->m; i += 4) {
            float r[4];
            dots(f->a + i * f->a_row, f->a_row, row, f->k, r);
            for (int q = 0; q < 4; q++) f->c[(i + q) * f->c_row + j] = add + r[q];
        }
        for (; i < f->m; i++) {
            const float *x = f->a + i * f->a_row;
            f->c[i * f->c_row + j] = add + (direct ? dot_bf16(x, b, f->k) : dot(x, row, f->k));
        }
    }
    if (wide != NULL) sct_buffer_free(wide);
}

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
    if (a->dtype == SCT_F32 && p.batches == 1 && are_few(p.m, p.n * p.k) && p.a_col == 1 && p.b_row == 1 &&
        work > 4096) {
        few f = {(const float *)q.a, q.bias, q.b, (float *)q.c, p.m, p.k, p.n, p.a_row, 4 * p.b_col, SCT_F32, p.n};
        void *few_env[] = {&f};
        run_tasks(few_body, few_env, (p.n + FEW_ROWS - 1) / FEW_ROWS, work / 8);
        return on_device(r, device);
    }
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
    for (int64_t q = 0; q * NR_F32 < n; q++) pack_b_f32(&g, q);
}

/* c (m x n, rows `ldc` apart) = or += a @ b, both packed. `b` may have been packed with more rows, `kb`. */
static void product_packed(int64_t m, int64_t k, int64_t n, const float *a, const float *b, int64_t kb, float *c,
                           int64_t ldc, bool add) {
    const int64_t most = KC;
    for (int64_t p = 0; p < k; p += most) {
        const int64_t deep = k - p < most ? k - p : most;
        for (int64_t j = 0; j < n; j += NR_F32)
            for (int64_t i = 0; i < m; i += MR)
                micro_f32(deep, a + i * k + p * MR, b + j * kb + p * NR_F32, c + i * ldc + j, ldc,
                          m - i < MR ? m - i : MR, n - j < NR_F32 ? n - j : NR_F32, add || p > 0, NULL);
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
    const int64_t keys = up(t, NR_F32) * d, values = up(d, NR_F32) * t;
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
    const int64_t wide = up(t, NR_F32) * d, deep = up(d, NR_F32) * t;
    const int64_t size = 2 * wide + deep + 2 * ROWS * t + up(most, MR) * (ROWS > d ? ROWS : d) + ROWS * most + up(d, NR_F32) * ROWS;
    float *buf = (float *)sct_buffer_new((size_t)size * sizeof(float));
    float *kt = buf, *vt = kt + wide, *k = vt + wide, *s = k + deep, *a = s + ROWS * t, *right = a + ROWS * t;
    float *left = right + up(d, NR_F32) * ROWS;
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

/* ---- attention over a cache ----
 *
 * What a language model does with the text so far. Rows are positions: q is [t, heads, d], and keys and values are
 * [room, groups, d], where the first `at + t` positions are filled. Row i of q stands at position at + i and sees
 * everything up to itself. Several heads in a row can share a group of keys and values; nothing is copied for
 * that. The result is [t, heads, d], so that joining the heads copies nothing either. */

typedef struct attend {
    strided q, k, v; /* of head 0 and group 0 */
    int64_t q_head, k_group, v_group, share, t, d, at;
    int64_t n, row; /* positions that are filled; from one position of `out` to the next */
    float *out, *scores;
} attend;

/* y = sum over j < n of s[j] * (row j of v). 64 columns at a time stay in registers for all rows. */
static void mix_rows(const float *restrict s, strided v, int64_t n, int64_t d, float *restrict y) {
    int64_t c = 0;
    for (; c + 8 * LANES <= d; c += 8 * LANES) {
        vec_f32 a[8];
        memset(a, 0, sizeof a);
        for (int64_t j = 0; j < n; j++) {
            const float *x = v.p + j * v.row + c;
            _Pragma("GCC unroll 8") for (int i = 0; i < 8; i++) a[i] += s[j] * load(x + i * LANES);
        }
        for (int i = 0; i < 8; i++) *(vec_f32 *)(y + c + i * LANES) = a[i];
    }
    for (; c + LANES <= d; c += LANES) {
        vec_f32 a = {0};
        for (int64_t j = 0; j < n; j++) a += s[j] * load(v.p + j * v.row + c);
        *(vec_f32 *)(y + c) = a;
    }
    for (; c < d; c++) {
        y[c] = 0;
        for (int64_t j = 0; j < n; j++) y[c] += s[j] * v.p[j * v.row + c];
    }
}

static void attend_body(void *const *env, int64_t lo, int64_t hi) {
    const attend *h = (const attend *)env[0];
    const int64_t d = h->d, most = h->n > d ? h->n : d;
    const float scale = 1.0f / sqrtf((float)d);
    const int64_t wide = up(h->n, NR_F32) * d, deep = up(d, NR_F32) * h->n;
    float *buf = h->scores != NULL ? NULL : (float *)sct_buffer_new((size_t)(wide + deep + ROWS * (h->n + most)) * sizeof(float));
    for (int64_t i = lo; i < hi; i++) {
        const int64_t g = i / h->share, row = h->row;
        const strided q = {h->q.p + i * h->q_head, h->q.row, 1};
        const strided k = {h->k.p + g * h->k_group, h->k.row, 1}, v = {h->v.p + g * h->v_group, h->v.row, 1};
        float *y = h->out + i * d;
        if (buf == NULL) { /* a few positions: straight from the cache */
            float *s = h->scores + i * h->n;
            for (int64_t r = 0; r < h->t; r++) {
                const int64_t sees = h->at + r + 1;
                const float *x = q.p + r * q.row;
                /* The rows are short: four keys at a time. */
                int64_t j = 0;
                for (; j + 4 <= sees; j += 4) dots(k.p + j * k.row, k.row, x, d, s + j);
                for (; j < sees; j++) s[j] = dot(x, k.p + j * k.row, d);
                softmax_row(s, sees, scale);
                mix_rows(s, v, sees, d, y + r * row);
            }
            continue;
        }
        float *kp = buf, *vp = kp + wide, *s = vp + deep, *left = s + ROWS * h->n;
        pack_right(kp, turned(k), d, h->n);
        pack_right(vp, v, h->n, d);
        for (int64_t i0 = 0; i0 < h->t; i0 += ROWS) {
            const int64_t r = h->t - i0 < ROWS ? h->t - i0 : ROWS, w = h->at + i0 + r;
            pack_left(left, from_row(q, i0), r, d);
            product_packed(r, d, w, left, kp, d, s, h->n, false);
            for (int64_t m = 0; m < r; m++) {
                const int64_t sees = h->at + i0 + m + 1;
                softmax_row(s + m * h->n, sees, scale);
                memset(s + m * h->n + sees, 0, (size_t)(w - sees) * sizeof(float));
            }
            pack_left(left, (strided){s, h->n, 1}, r, w);
            product_packed(r, w, d, left, vp, h->n, y + i0 * row, row, false);
        }
    }
    if (buf != NULL) sct_buffer_free(buf);
}

sct_tensor sct_t_attend(sct_tensor q, sct_tensor k, sct_tensor v, int64_t at, const sct_loc *loc) {
    need_f32(q, loc), need_f32(k, loc), need_f32(v, loc);
    if (q->ndim != 3 || k->ndim != 3 || k->shape[2] != q->shape[2] || k->shape[1] < 1 || q->shape[1] % k->shape[1] != 0)
        sct_shape_error("the keys do not fit the queries", q->shape, q->ndim, k->shape, k->ndim, loc);
    if (v->ndim != 3 || memcmp(v->shape, k->shape, 3 * sizeof(int64_t)) != 0)
        sct_shape_error("keys and values need the same shape", k->shape, k->ndim, v->shape, v->ndim, loc);
    const int64_t t = q->shape[0], heads = q->shape[1], d = q->shape[2];
    if (at < 0 || at > k->shape[0] - t)
        sct_shape_error("there is no room for these positions", q->shape, q->ndim, k->shape, k->ndim, loc);
    SCT_TIME("(attend)", heads * t * (at + t) * d);
    sct_tensor r = sct_t_new(SCT_F32, 3, q->shape, SCT_CPU);
    if (t * heads * d == 0) return r;
    sct_tensor in[3] = {flat(q), k->stride[2] == 1 ? sct_t_share(k) : sct_t_copy(k),
                        v->stride[2] == 1 ? sct_t_share(v) : sct_t_copy(v)};
    strided p[3];
    for (int i = 0; i < 3; i++) p[i] = (strided){(const float *)sct_t_read(in[i]), in[i]->stride[0], 1};
    attend h = {.q = p[0], .k = p[1], .v = p[2], .q_head = in[0]->stride[1], .k_group = in[1]->stride[1],
                .v_group = in[2]->stride[1], .share = heads / k->shape[1], .t = t, .d = d, .at = at, .n = at + t,
                .row = heads * d, .out = (float *)r->st->ptr};
    /* The room for the scores depends on the size of the cache, not on how full it is: no new buffer for every
     * token. */
    if (t <= SCT_EXACT) h.scores = (float *)sct_buffer_new((size_t)(heads * k->shape[0]) * sizeof(float));
    void *env[] = {&h};
    if (heads * t * h.n * d > 65536) sct_par_for(attend_body, env, 0, heads);
    else attend_body(env, 0, heads);
    if (h.scores != NULL) sct_buffer_free(h.scores);
    for (int i = 0; i < 3; i++) sct_drop(&in[i]->hdr);
    return on_device(r, q->st->device);
}

/* Turns every pair of numbers of x [t, heads, d] by the angle of its position and pair: the first row stands at
 * position `at` of cos and sin [positions, d / 2]. `next`: the numbers of a pair are next to each other, else half
 * a head apart. */
sct_tensor sct_t_turn(sct_tensor x, sct_tensor cos, sct_tensor sin, int64_t at, bool next, const sct_loc *loc) {
    need_f32(x, loc), need_f32(cos, loc), need_f32(sin, loc);
    const int64_t half = x->ndim == 3 ? x->shape[2] / 2 : 0;
    if (x->ndim != 3 || x->shape[2] != 2 * half || cos->ndim != 2 || cos->shape[1] != half || at < 0 ||
        at > cos->shape[0] - x->shape[0])
        sct_shape_error("the angles do not fit", x->shape, x->ndim, cos->shape, cos->ndim, loc);
    if (sin->ndim != 2 || sin->shape[0] != cos->shape[0] || sin->shape[1] != half)
        sct_shape_error("cos and sin need the same shape", cos->shape, cos->ndim, sin->shape, sin->ndim, loc);
    const int64_t t = x->shape[0], heads = x->shape[1], d = 2 * half;
    SCT_TIME("(turn)", t * heads * d);
    sct_tensor r = sct_t_new(SCT_F32, 3, x->shape, SCT_CPU), in[3] = {flat(x), flat(cos), flat(sin)};
    const float *from = (const float *)sct_t_read(in[0]);
    float *to = (float *)r->st->ptr;
    for (int64_t i = 0; i < t; i++) {
        const float *restrict c = (const float *)sct_t_read(in[1]) + (at + i) * half;
        const float *restrict s = (const float *)sct_t_read(in[2]) + (at + i) * half;
        for (int64_t h = 0; h < heads; h++, from += d, to += d) {
            const float *restrict a = from;
            float *restrict y = to;
            if (next) {
                for (int64_t j = 0; j < half; j++) {
                    y[2 * j] = a[2 * j] * c[j] - a[2 * j + 1] * s[j];
                    y[2 * j + 1] = a[2 * j] * s[j] + a[2 * j + 1] * c[j];
                }
            } else {
                const float *restrict b = from + half;
                float *restrict z = to + half;
                for (int64_t j = 0; j < half; j++) {
                    y[j] = a[j] * c[j] - b[j] * s[j];
                    z[j] = a[j] * s[j] + b[j] * c[j];
                }
            }
        }
    }
    for (int i = 0; i < 3; i++) sct_drop(&in[i]->hdr);
    return on_device(r, x->st->device);
}

/* ---- a product with weights as a file has them ----
 *
 * x @ w^T + bias for a packed w: [.., k] by [n, k]. A few rows of x: every row of w is read once, and what is not f32
 * becomes f32 on the way, in the registers or one row at a time. Many rows: a block of w is unpacked and packed for
 * the kernel of the matrix product, and x is packed only once. */

typedef struct project {
    const float *x, *left, *bias;
    const char *w;
    float *y;
    int64_t m, k, n, bytes, block; /* `block`: rows of w that a task unpacks */
    int type;
    int64_t y_row;
} project;

/* Whole strips, few enough that they fit the second-level cache twice. */
static int64_t block_rows(int64_t k) {
    const int64_t rows = sct_tune.block / k / NR_F32 * NR_F32;
    return rows < NR_F32 ? NR_F32 : rows > NC ? NC : rows;
}

/* Every other number of two vectors: the first halves, or the second halves. */
#define FIRST(a, b) __builtin_shufflevector(a, b, 0, 8, 1, 9, 2, 10, 3, 11)
#define SECOND(a, b) __builtin_shufflevector(a, b, 4, 12, 5, 13, 6, 14, 7, 15)

/* What pack_right makes of NR_F32 rows of k numbers, straight from bf16: 8 x 8 numbers are turned at a time, and
 * become f32 when they are written. Interleaving row i with row i + 4 three times turns them. */
static void pack_bf16(const char *w, int64_t bytes, int64_t k, float *restrict out) {
    int64_t p = 0;
    for (; p + 8 <= k; p += 8) {
        for (int part = 0; part < NR_F32 / 8; part++) {
            half8 r[8], t[8];
            for (int i = 0; i < 8; i++) {
                const char *row = w + (8 * part + i) * bytes + 2 * p;
                if (p % 32 == 0) __builtin_prefetch(row + 256);
                memcpy(&r[i], row, sizeof r[i]);
            }
            for (int step = 0; step < 3; step++) {
                for (int i = 0; i < 4; i++) t[2 * i] = FIRST(r[i], r[i + 4]), t[2 * i + 1] = SECOND(r[i], r[i + 4]);
                memcpy(r, t, sizeof r);
            }
            for (int i = 0; i < 8; i++)
                *(vec_f32 *)(out + (p + i) * NR_F32 + 8 * part) = load_bf16((const char *)&r[i]);
        }
    }
    for (; p < k; p++)
        for (int i = 0; i < NR_F32; i++) sct_unpack_row(SCT_BF16, w + i * bytes + 2 * p, 1, out + p * NR_F32 + i);
}

/* Quantized weights: x as whole numbers of 8 bits (sct_quant.c), and every row of w read once. */
typedef struct whole {
    const float *bias;
    const char *w;
    float *y;
    const sct_row8 *rows;
    int64_t m, k, n, bytes, y_row;
    int type;
    bool plain;
} whole;

static void whole_body(void *const *env, int64_t lo, int64_t hi) {
    const whole *g = (const whole *)env[0];
    const int64_t end = hi * FEW_ROWS < g->n ? hi * FEW_ROWS : g->n;
    for (int64_t j = lo * FEW_ROWS; j < end; j++) {
        const char *w = g->w + j * g->bytes;
        const float add = g->bias != NULL ? g->bias[j] : 0;
        if (g->m > 1 && !g->plain) {
            for (int64_t i = 0; i < g->m; i += SCT_EXACT) {
                const int m = g->m - i < SCT_EXACT ? (int)(g->m - i) : SCT_EXACT;
                float r[SCT_EXACT];
                sct_dots8(g->type, w, g->k, &g->rows[i], m, r);
                for (int c = 0; c < m; c++) g->y[(i + c) * g->y_row + j] = add + r[c];
            }
            continue;
        }
        for (int64_t i = 0; i < g->m; i++)
            g->y[i * g->y_row + j] = add + (g->plain ? sct_dot8_plain : sct_dot8)(g->type, w, g->k, &g->rows[i]);
    }
}

/* The same for more than SCT_EXACT rows of x: a task lays 16 rows of w side by side and multiplies them with all of x.
 * For three or four rows that would not be faster anyway. */
static void tiles_body(void *const *env, int64_t lo, int64_t hi) {
    const whole *g = (const whole *)env[0];
    void *strip = sct_buffer_new(sct_strip8_bytes(g->k));
    for (int64_t t = lo; t < hi; t++) {
        const int64_t j = 16 * t, n = g->n - j < 16 ? g->n - j : 16;
        sct_strip8(g->type, g->w + j * g->bytes, g->bytes, (int)n, g->k, strip);
        for (int64_t i = 0; i < g->m; i += SCT_TILE_ROWS) {
            const int m = g->m - i < SCT_TILE_ROWS ? (int)(g->m - i) : SCT_TILE_ROWS;
            float last[SCT_TILE_ROWS * 16], *y = n == 16 ? g->y + i * g->y_row + j : last;
            const int64_t ldy = n == 16 ? g->y_row : 16;
            sct_tiles8(g->type, strip, g->k, &g->rows[i], m, y, ldy);
            for (int r = 0; r < m; r++) {
                float *to = g->y + (i + r) * g->y_row + j;
                for (int64_t c = 0; c < n; c++) to[c] = y[r * ldy + c] + (g->bias != NULL ? g->bias[j + c] : 0);
            }
        }
    }
    sct_buffer_free(strip);
}

static void project_left(void *const *env, int64_t lo, int64_t hi) {
    const project *g = (const project *)env[0];
    const int64_t end = hi * MR < g->m ? hi * MR : g->m;
    pack_left((float *)(uintptr_t)g->left + lo * MR * g->k, (strided){g->x + lo * MR * g->k, g->k, 1}, end - lo * MR, g->k);
}

static void project_body(void *const *env, int64_t lo, int64_t hi) {
    const project *g = (const project *)env[0];
    float *rows = (float *)sct_buffer_new((size_t)(2 * g->block * g->k) * sizeof(float));
    float *right = rows + g->block * g->k;
    for (int64_t t = lo; t < hi; t++) {
        const int64_t j = t * g->block, n = g->n - j < g->block ? g->n - j : g->block;
        int64_t i = 0;
        if (g->type == SCT_BF16)
            for (; i + NR_F32 <= n; i += NR_F32) pack_bf16(g->w + (j + i) * g->bytes, g->bytes, g->k, right + i * g->k);
        for (int64_t q = i; q < n; q++) sct_unpack_row(g->type, g->w + (j + q) * g->bytes, g->k, rows + q * g->k);
        pack_right(right + i * g->k, (strided){rows + i * g->k, 1, g->k}, g->k, n - i);
        product_packed(g->m, g->k, n, g->left, right, g->k, g->y + j, g->y_row, false);
        if (g->bias == NULL) continue;
        for (int64_t i = 0; i < g->m; i++)
            for (int64_t c = 0; c < n; c++) g->y[i * g->y_row + j + c] += g->bias[j + c];
    }
    sct_buffer_free(rows);
}

/* What happens to a row of x before it is multiplied. */
enum { AS_IT_IS, NORMED, GATED };

typedef struct prepare {
    const float *x, *norm;
    float eps, *to; /* NULL: the row stays as it is */
    char *room;     /* for whole numbers, or NULL */
    sct_row8 *rows;
    int64_t from, k, each; /* numbers of a row before and after; bytes of `room` for a row */
    int how;
    float least; /* GATED: below 0 for silu; else what is smaller than this becomes 0, and the rest stays */
} prepare;

static void prepare_body(void *const *env, int64_t lo, int64_t hi) {
    const prepare *g = (const prepare *)env[0];
    for (int64_t i = lo; i < hi; i++) {
        const float *restrict x = g->x + i * g->from;
        const float *row = x;
        if (g->how == NORMED) { /* RMSNorm: x * norm / sqrt(mean(x * x) + eps) */
            float *restrict y = g->to + i * g->k;
            const float *restrict w = g->norm;
            const float scale = 1.0f / sqrtf(dot(x, x, g->k) / (float)g->k + g->eps);
            for (int64_t j = 0; j < g->k; j++) y[j] = x[j] * scale * w[j];
            row = y;
        } else if (g->how == GATED) { /* act(first half) * second half */
            float *restrict y = g->to + i * g->k;
            const float *restrict u = x + g->k;
            const float least = g->least;
            if (least >= 0) {
                for (int64_t j = 0; j < g->k; j++) y[j] = x[j] >= least ? x[j] * u[j] : 0.0f;
            } else {
                SCT_LOOP
                for (int64_t j = 0; j < g->k; j++) y[j] = x[j] / (1.0f + sct_k_exp_f32(-x[j])) * u[j];
            }
            row = y;
        }
        if (g->room != NULL) g->rows[i] = sct_row8_make(row, g->k, g->room + i * g->each);
    }
}

/* Several loops as one: threads are woken and waited for once. */
#define MOST_PARTS 4
typedef struct part {
    sct_par_body body;
    void *env[1];
    int64_t tasks;
    union {
        few f;
        whole w;
        project p;
    } as;
} part;

static void parts_body(void *const *env, int64_t lo, int64_t hi) {
    const part *p = (const part *)env[0];
    for (int64_t first = 0; first < hi; first += p->tasks, p++) {
        const int64_t a = lo > first ? lo - first : 0, b = hi - first < p->tasks ? hi - first : p->tasks;
        if (a < b) p->body(p->env, a, b);
    }
}

/* Each row of x, prepared once, times every matrix: their results stand next to each other. */
static sct_tensor project_all(sct_tensor x, int how, sct_tensor norm, double eps, double least, sct_tensor *w, int64_t count,
                              sct_tensor *bias, const sct_loc *loc) {
    need_f32(x, loc);
    if (count < 1 || count > MOST_PARTS) sct_shape_error("one to four matrices at once", &count, 1, NULL, 0, loc);
    const int64_t k = w[0]->ndim == 2 ? w[0]->shape[1] : -1, from = how == GATED ? 2 * k : k;
    int64_t n = 0;
    for (int64_t i = 0; i < count; i++) {
        if (x->ndim == 0 || w[i]->ndim != 2 || w[i]->shape[1] != k || x->shape[x->ndim - 1] != from)
            sct_shape_error("the weights do not fit", x->shape, x->ndim, w[i]->shape, w[i]->ndim, loc);
        need_f32(bias[i], loc);
        if (sct_t_numel(bias[i]) > 0 && (bias[i]->ndim != 1 || bias[i]->shape[0] != w[i]->shape[0]))
            sct_shape_error("a bias needs one item per output", w[i]->shape, w[i]->ndim, bias[i]->shape, bias[i]->ndim, loc);
        n += w[i]->shape[0];
    }
    if (how == NORMED) {
        need_f32(norm, loc);
        if (norm->ndim != 1 || norm->shape[0] != k)
            sct_shape_error("the norm does not fit", x->shape, x->ndim, norm->shape, norm->ndim, loc);
    }
    const int64_t m = k > 0 ? sct_t_numel(x) / from : 0;
#ifdef SCT_PROFILE
    char label[64];
    snprintf(label, sizeof label, "project [%lld, %lld] by %lld: [%lld, %lld]", (long long)m, (long long)k,
             (long long)count, (long long)n, (long long)k);
#endif
    SCT_TIME(label, m * n * k);
    int64_t shape[SCT_MAX_DIMS];
    memcpy(shape, x->shape, sizeof shape);
    shape[x->ndim - 1] = n;
    sct_tensor r = sct_t_new(SCT_F32, x->ndim, shape, SCT_CPU);
    if (m * n * k == 0) {
        memset(r->st->ptr, 0, r->st->bytes);
        return r;
    }
    part parts[MOST_PARTS];
    sct_tensor flat_x = flat(x), flat_norm = how == NORMED ? flat(norm) : NULL, flat_bias[MOST_PARTS];
    int types[MOST_PARTS];
    bool whole_numbers = false, others = false;
    for (int64_t i = 0; i < count; i++) {
        const char *p = (const char *)w[i]->st->ptr + w[i]->offset;
        types[i] = w[i]->dtype == SCT_PACKED_F32 && (uintptr_t)p % 4 == 0 ? SCT_F32 : w[i]->dtype;
        if (sct_dot8_known(types[i])) whole_numbers = true;
        else others = true;
        flat_bias[i] = flat(bias[i]);
    }

    /* 1. The rows of x. */
    const int64_t each = whole_numbers ? (int64_t)(sct_row8_bytes(k) + 63) / 64 * 64 : 0;
    const int64_t floats = how == AS_IT_IS ? 0 : m * k * (int64_t)sizeof(float);
    char *buffer = (char *)sct_buffer_new((size_t)(floats + m * (each + (int64_t)sizeof(sct_row8))));
    prepare g = {(const float *)sct_t_read(flat_x), flat_norm != NULL ? (const float *)sct_t_read(flat_norm) : NULL, (float)eps,
                 how == AS_IT_IS ? NULL : (float *)(void *)buffer, whole_numbers ? buffer + floats : NULL,
                 (sct_row8 *)(void *)(buffer + floats + m * each), from, k, each, how, (float)least};
    void *env[] = {&g};
    if (how != AS_IT_IS || whole_numbers) run_tasks(prepare_body, env, m, m * k);
    const float *rows = how == AS_IT_IS ? g.x : g.to;
    float *left = NULL;
    if (others && m > SCT_FEW_PACKED) { /* always more than SCT_EXACT */
        left = (float *)sct_buffer_new((size_t)(up(m, MR) * k) * sizeof(float));
        project q = {.x = rows, .left = left, .m = m, .k = k};
        void *left_env[] = {&q};
        run_tasks(project_left, left_env, (m + MR - 1) / MR, m * k);
    }

    /* 2. All matrices, in one loop. */
    int64_t at = 0, tasks = 0;
    for (int64_t i = 0; i < count; i++) {
        part *q = &parts[i];
        const int64_t outputs = w[i]->shape[0], bytes = sct_packed_bytes(w[i]->dtype, k);
        const float *add = sct_t_numel(bias[i]) > 0 ? (const float *)sct_t_read(flat_bias[i]) : NULL;
        const char *p = (const char *)w[i]->st->ptr + w[i]->offset;
        float *y = (float *)r->st->ptr + at;
        q->env[0] = &q->as;
        q->tasks = (outputs + FEW_ROWS - 1) / FEW_ROWS;
        if (sct_dot8_known(types[i])) {
            q->as.w = (whole){add, p, y, g.rows, m, k, outputs, bytes, n, types[i], use_reference()};
            q->body = m > SCT_EXACT && sct_tiles_known(types[i]) && !use_reference() ? tiles_body : whole_body;
        } else if (left == NULL) {
            q->as.f = (few){rows, add, p, y, m, k, outputs, k, bytes, types[i], n};
            q->body = few_body;
        } else {
            q->as.p = (project){rows, left, add, p, y, m, k, outputs, bytes, block_rows(k), w[i]->dtype, n};
            q->body = project_body;
            q->tasks = (outputs + q->as.p.block - 1) / q->as.p.block;
        }
        at += outputs;
        tasks += q->tasks;
    }
    void *all[] = {parts};
    run_weights(parts_body, all, tasks, m * n * k / 8);

    if (left != NULL) sct_buffer_free(left);
    sct_buffer_free(buffer);
    for (int64_t i = 0; i < count; i++) sct_drop(&flat_bias[i]->hdr);
    if (flat_norm != NULL) sct_drop(&flat_norm->hdr);
    sct_drop(&flat_x->hdr);
    return on_device(r, x->st->device);
}

sct_tensor sct_t_project(sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc) {
    return project_all(x, AS_IT_IS, NULL, 0, -1, &w, 1, &bias, loc);
}

sct_tensor sct_t_project_gated(sct_tensor x, sct_tensor w, sct_tensor bias, double least, const sct_loc *loc) {
    return project_all(x, GATED, NULL, 0, least, &w, 1, &bias, loc);
}

sct_tensor sct_t_project_normed(sct_tensor x, sct_tensor norm, double eps, sct_tensor *w, int64_t count,
                                sct_tensor *bias, int64_t biases, const sct_loc *loc) {
    if (biases != count) sct_shape_error("every matrix needs a bias, if only an empty one", &count, 1, &biases, 1, loc);
    return project_all(x, NORMED, norm, eps, -1, w, count, bias, loc);
}

/* ---- feed-forward parts of which only a piece is computed (docs/llm/sparse.md) ---- */

/* The bytes of a packed matrix, and the format its kernels take. */
static const char *packed_at(sct_tensor w) { return (const char *)w->st->ptr + w->offset; }
static int kernel_type(sct_tensor w) {
    return w->dtype == SCT_PACKED_F32 && (uintptr_t)packed_at(w) % 4 == 0 ? SCT_F32 : w->dtype;
}

/* `m` rows times a matrix of n rows at w, as one of several parts of a loop. */
typedef struct rows_of {
    const float *x; /* as f32, one after the other; only for formats without a kernel for whole numbers */
    const sct_row8 *rows;
    int64_t m, k;
} rows_of;

static int64_t part_of(part *q, rows_of x, int type, int packed, const char *w, int64_t n, float *y, int64_t y_row) {
    const int64_t bytes = sct_packed_bytes(packed, x.k);
    q->env[0] = &q->as;
    q->tasks = (n + FEW_ROWS - 1) / FEW_ROWS;
    if (sct_dot8_known(type)) {
        q->as.w = (whole){NULL, w, y, x.rows, x.m, x.k, n, bytes, y_row, type, use_reference()};
        q->body = x.m > SCT_EXACT && sct_tiles_known(type) && !use_reference() ? tiles_body : whole_body;
    } else {
        q->as.f = (few){x.x, NULL, w, y, x.m, x.k, n, x.k, bytes, type, y_row};
        q->body = few_body;
    }
    return q->tasks;
}

static int64_t whole_lines(int64_t bytes) { return (bytes + 63) / 64 * 64; }

static void need_matrix(sct_tensor w, int64_t a, int64_t b, int64_t c, const sct_loc *loc) {
    const int64_t want[3] = {a, b, c};
    const int from = a >= 0 ? 0 : b >= 0 ? 1 : 2;
    if (w->ndim != 3 - from || memcmp(w->shape, want + from, (size_t)(3 - from) * sizeof(int64_t)) != 0)
        sct_shape_error("the weights do not fit", want + from, 3 - from, w->shape, w->ndim, loc);
}

/* ---- a mixture of experts ----
 *
 * Every token goes to the `used` experts that the router likes best, and the answers are added up in proportion. The
 * tokens of an expert are computed together, so that its weights are read once; those of the others are not read. */

typedef struct routing {
    prepare rows;
    const float *router; /* [experts, k] */
    int64_t experts, used;
    int32_t *chosen; /* [m, used]: the best first */
    float *share;
} routing;

static void routing_body(void *const *env, int64_t lo, int64_t hi) {
    const routing *g = (const routing *)env[0];
    void *rows_env[] = {(void *)(uintptr_t)&g->rows};
    prepare_body(rows_env, lo, hi);
    const int64_t k = g->rows.k;
    for (int64_t i = lo; i < hi; i++) {
        int32_t *best = g->chosen + i * g->used;
        float *s = g->share + i * g->used;
        int64_t n = 0;
        for (int64_t e = 0; e < g->experts; e++) {
            const float v = dot(g->rows.to + i * k, g->router + e * k, k);
            int64_t at = n;
            if (n == g->used && !(v > s[n - 1])) continue;
            if (n < g->used) n++;
            else at--;
            for (; at > 0 && v > s[at - 1]; at--) s[at] = s[at - 1], best[at] = best[at - 1];
            s[at] = v, best[at] = (int32_t)e;
        }
        float all = 0;
        for (int64_t j = n - 1; j >= 0; j--) all += s[j] = expf(s[j] - s[0]);
        for (int64_t j = 0; j < n; j++) s[j] /= all;
    }
}

/* What one expert has to do. `down` needs the results of gate and up: whoever ends the last task of these prepares them. */
typedef struct expert {
    part in[2], down;
    prepare between;
    int64_t n, before, after; /* its tokens; the tasks of gate and up, and of down */
    int64_t left;             /* twice the tasks of `before` that are not done, and 1 for `between` (atomic) */
} expert;

#ifndef CREW_SPLIT
#define CREW_SPLIT 8 /* pieces for each thread, in each half */
#endif
static int64_t at_least_1(int64_t n) { return n > 1 ? n : 1; }

/* All experts as one loop: every thread takes tasks of gate and up until there are none, and then those of `down`, in the same
 * order. So it hardly ever waits for a result, and nobody waits for the slowest thread in the middle. */
typedef struct crew {
    expert *work;
    int64_t before, after, chunk[2]; /* tasks of all experts, and how many are taken at once */
    _Alignas(64) int64_t next[2];    /* atomic */
} crew;

static void crew_body(void *const *env, int64_t lo, int64_t hi) {
    (void)lo, (void)hi;
    crew *g = (crew *)env[0];
    for (int half = 0; half < 2; half++) {
        const int64_t all = half == 0 ? g->before : g->after, chunk = g->chunk[half];
        expert *q = g->work;
        int64_t first = 0; /* the number of the first task of `q` */
        for (;;) {
            const int64_t from = __atomic_fetch_add(&g->next[half], chunk, __ATOMIC_RELAXED);
            if (from >= all) break;
            const int64_t to = all - from < chunk ? all : from + chunk;
            for (int64_t at = from; at < to;) {
                int64_t count = half == 0 ? q->before : q->after;
                while (at >= first + count) first += count, q++, count = half == 0 ? q->before : q->after;
                const int64_t end = to < first + count ? to : first + count;
                if (half == 0) {
                    void *parts[] = {q->in};
                    parts_body(parts, at - first, end - first);
                    if (__atomic_sub_fetch(&q->left, 2 * (end - at), __ATOMIC_ACQ_REL) == 1) {
                        void *between[] = {&q->between};
                        prepare_body(between, 0, q->n);
                        __atomic_store_n(&q->left, 0, __ATOMIC_RELEASE);
                    }
                } else {
                    for (int turn = 1; __atomic_load_n(&q->left, __ATOMIC_ACQUIRE) != 0; turn++) sct_par_pause(turn);
                    q->down.body(q->down.env, at - first, end - first);
                }
                at = end;
            }
        }
    }
}

typedef struct mixing {
    const float *y, *share;
    const int64_t *place; /* [m, used]: the row of y */
    float *out;
    int64_t used, k;
} mixing;

static void mixing_body(void *const *env, int64_t lo, int64_t hi) {
    const mixing *g = (const mixing *)env[0];
    for (int64_t i = lo; i < hi; i++) {
        float *restrict to = g->out + i * g->k;
        memset(to, 0, (size_t)g->k * sizeof(float));
        for (int64_t j = 0; j < g->used; j++) {
            const float s = g->share[i * g->used + j], *restrict y = g->y + g->place[i * g->used + j] * g->k;
            for (int64_t c = 0; c < g->k; c++) to[c] += s * y[c];
        }
    }
}

sct_tensor sct_t_experts(sct_tensor x, sct_tensor norm, double eps, sct_tensor router, sct_tensor gate, sct_tensor up,
                         sct_tensor down, int64_t used, const sct_loc *loc) {
    need_f32(x, loc);
    need_f32(norm, loc);
    need_f32(router, loc);
    if (x->ndim != 2 || gate->ndim != 3) sct_shape_error("the weights do not fit", x->shape, x->ndim, gate->shape, gate->ndim, loc);
    const int64_t m = x->shape[0], k = x->shape[1], experts = gate->shape[0], h = gate->shape[1];
    need_matrix(norm, -1, -1, k, loc);
    need_matrix(router, -1, experts, k, loc);
    need_matrix(gate, experts, h, k, loc);
    need_matrix(up, experts, h, k, loc);
    need_matrix(down, experts, k, h, loc);
    if (used < 1 || used > experts) sct_shape_error("so many experts are not there", &used, 1, &experts, 1, loc);
    SCT_TIME("experts", m * used * 3 * h * k);
    sct_tensor r = sct_t_new(SCT_F32, 2, x->shape, SCT_CPU);
    if (m * k * h == 0) {
        memset(r->st->ptr, 0, r->st->bytes);
        return r;
    }
    const int tg = kernel_type(gate), tu = kernel_type(up), td = kernel_type(down);
    const bool whole_in = sct_dot8_known(tg) || sct_dot8_known(tu), float_in = !sct_dot8_known(tg) || !sct_dot8_known(tu);
    const bool whole_out = sct_dot8_known(td);
    const int64_t pairs = m * used;
    const int64_t each_in = whole_in ? whole_lines((int64_t)sct_row8_bytes(k)) : 0;
    const int64_t each_out = whole_out ? whole_lines((int64_t)sct_row8_bytes(h)) : 0;
    const int64_t f = (int64_t)sizeof(float);
    /* Everything that is needed on the way, in one buffer. */
    const int64_t sizes[] = {m * k * f, m * each_in, m * (int64_t)sizeof(sct_row8), pairs * 4, pairs * f, pairs * 8,
                             pairs * (int64_t)sizeof(sct_row8), float_in ? pairs * k * f : 0, pairs * 2 * h * f,
                             pairs * h * f, pairs * each_out, pairs * (int64_t)sizeof(sct_row8), pairs * k * f,
                             experts * (int64_t)sizeof(expert), (experts + 1) * 8};
    enum { NORMED_X, ROOM_IN, ROWS_IN, CHOSEN, SHARE, PLACE, ROWS_OF, GATHERED, WIDE, GATED_X, ROOM_OUT, ROWS_OUT, ANSWERS, WORK, FIRST_, PIECES };
    char *at[PIECES], *buffer;
    int64_t bytes = 0;
    for (int i = 0; i < PIECES; i++) bytes += whole_lines(sizes[i]);
    buffer = (char *)sct_buffer_new((size_t)bytes);
    bytes = 0;
    for (int i = 0; i < PIECES; i++) at[i] = buffer + bytes, bytes += whole_lines(sizes[i]);
    float *normed = (float *)(void *)at[NORMED_X], *share = (float *)(void *)at[SHARE], *wide = (float *)(void *)at[WIDE];
    float *gathered = (float *)(void *)at[GATHERED], *answers = (float *)(void *)at[ANSWERS];
    sct_row8 *rows_in = (sct_row8 *)(void *)at[ROWS_IN], *rows = (sct_row8 *)(void *)at[ROWS_OF];
    int32_t *chosen = (int32_t *)(void *)at[CHOSEN];
    int64_t *place = (int64_t *)(void *)at[PLACE], *first = (int64_t *)(void *)at[FIRST_];
    expert *work = (expert *)(void *)at[WORK];

    /* 1. Norm the tokens and choose their experts. */
    sct_tensor flat_x = flat(x), flat_norm = flat(norm), flat_router = flat(router);
    routing g = {{(const float *)sct_t_read(flat_x), (const float *)sct_t_read(flat_norm), (float)eps, normed,
                  whole_in ? at[ROOM_IN] : NULL, rows_in, k, k, each_in, NORMED, -1},
                 (const float *)sct_t_read(flat_router), experts, used, chosen, share};
    void *env[] = {&g};
    run_tasks(routing_body, env, m, m * k * experts / 8);

    /* 2. The tokens of every expert stand together: rows first[e] .. first[e + 1]. */
    memset(first, 0, (size_t)(experts + 1) * 8);
    for (int64_t p = 0; p < pairs; p++) first[chosen[p] + 1]++;
    for (int64_t e = 0; e < experts; e++) first[e + 1] += first[e];
    for (int64_t p = 0; p < pairs; p++) place[p] = first[chosen[p]]++;
    for (int64_t e = experts; e > 0; e--) first[e] = first[e - 1];
    first[0] = 0;
    for (int64_t p = 0; p < pairs; p++) {
        if (whole_in) rows[place[p]] = rows_in[p / used];
        if (float_in) memcpy(gathered + place[p] * k, normed + p / used * k, (size_t)(k * f));
    }

    /* 3. Every expert that was chosen: gate and up, silu(gate) * up, down. */
    const int64_t gate_bytes = h * sct_packed_bytes(gate->dtype, k), up_bytes = h * sct_packed_bytes(up->dtype, k);
    const int64_t down_bytes = k * sct_packed_bytes(down->dtype, h);
    float *gated = (float *)(void *)at[GATED_X];
    sct_row8 *rows_out = (sct_row8 *)(void *)at[ROWS_OUT];
    crew c = {.work = work};
    expert *q = work;
    for (int64_t e = 0; e < experts; e++) {
        const int64_t n = first[e + 1] - first[e];
        if (n == 0) continue;
        const rows_of in = {float_in ? gathered + first[e] * k : NULL, rows + first[e], n, k};
        const rows_of out = {gated + first[e] * h, rows_out + first[e], n, h};
        float *y = wide + first[e] * 2 * h;
        q->n = n;
        q->between = (prepare){y, NULL, 0, gated + first[e] * h, whole_out ? at[ROOM_OUT] + first[e] * each_out : NULL,
                               rows_out + first[e], 2 * h, h, each_out, GATED, -1};
        q->before = part_of(&q->in[0], in, tg, gate->dtype, packed_at(gate) + e * gate_bytes, h, y, 2 * h);
        q->before += part_of(&q->in[1], in, tu, up->dtype, packed_at(up) + e * up_bytes, h, y + h, 2 * h);
        q->after = part_of(&q->down, out, td, down->dtype, packed_at(down) + e * down_bytes, k, answers + first[e] * k, k);
        q->left = 2 * q->before + 1;
        c.before += q->before, c.after += q->after, q++;
    }
    const int64_t threads = sct_par_threads();
    c.chunk[0] = at_least_1(c.before / (threads * CREW_SPLIT)), c.chunk[1] = at_least_1(c.after / (threads * CREW_SPLIT));
    void *all[] = {&c};
    run_weights(crew_body, all, threads, pairs * 3 * h * k / 8);

    /* 4. Every token puts the answers together, the best expert first. */
    mixing mix = {answers, share, place, (float *)r->st->ptr, used, k};
    void *mix_env[] = {&mix};
    run_tasks(mixing_body, mix_env, m, pairs * k);

    sct_buffer_free(buffer);
    sct_drop(&flat_x->hdr);
    sct_drop(&flat_norm->hdr);
    sct_drop(&flat_router->hdr);
    return on_device(r, x->st->device);
}

/* ---- silent neurons ----
 *
 * y = down @ (act(gate @ x) * (up @ x)), where act makes everything below `least` zero. A neuron whose gate is zero adds
 * nothing, so its rows of `up` and `down` are not read. For that `turned` has a row for each neuron, not for each output:
 * it is `down` turned round (sct_t_turned). */

/* y += a * row, for the formats that sct_t_turned makes. */
static void add_row(int type, const char *restrict row, int64_t k, float a, float *restrict y) {
    if (type == SCT_Q8_0) {
        sct_add8(row, k, a, y);
    } else if (type == SCT_F32) {
        const float *restrict b = (const float *)(const void *)row;
        for (int64_t i = 0; i < k; i++) y[i] += a * b[i];
    } else {
        int64_t i = 0;
        for (; i + LANES <= k; i += LANES) *(vec_f32 *)(y + i) += a * load_bf16(row + 2 * i);
        for (; i < k; i++) {
            float v;
            sct_unpack_row(SCT_BF16, row + 2 * i, 1, &v);
            y[i] += a * v;
        }
    }
}

/* Neurons that are added up on their own. The sums are then added in this order, whoever computes them, so that the bits
 * depend neither on the threads nor on how many tokens there are. */
#define NEURONS 256

typedef struct silent {
    const float *gate; /* [m, h] */
    const sct_row8 *rows;
    const float *x;
    const char *up, *turned;
    float *sums; /* a task for each range of neurons: [ranges, m, k] */
    float *out;
    int64_t m, k, h, up_bytes, turned_bytes, ranges;
    int up_type, turned_type;
    float least;
    int64_t *active; /* for each task */
} silent;

/* What the neurons of a range add to `m` tokens from `first` on. */
static int64_t silent_range(const silent *g, int64_t range, int64_t first, int64_t m, float *restrict y, float *wide) {
    const int64_t end = (range + 1) * NEURONS < g->h ? (range + 1) * NEURONS : g->h, k = g->k;
    int64_t active = 0;
    memset(y, 0, (size_t)(m * k) * sizeof(float));
    for (int64_t j = range * NEURONS; j < end; j++) {
        const char *up = g->up + j * g->up_bytes, *turned = g->turned + j * g->turned_bytes;
        bool ready = false;
        for (int64_t i = 0; i < m; i++) {
            const float a = g->gate[(first + i) * g->h + j];
            if (!(a >= g->least)) continue;
            float v;
            if (g->rows != NULL) {
                v = (use_reference() ? sct_dot8_plain : sct_dot8)(g->up_type, up, k, &g->rows[first + i]);
            } else {
                if (!ready && g->up_type != SCT_F32) sct_unpack_row(g->up_type, up, k, wide);
                ready = true;
                v = dot(g->x + (first + i) * k, g->up_type == SCT_F32 ? (const float *)(const void *)up : wide, k);
            }
            add_row(g->turned_type, turned, k, a * v, y + i * k);
            active++;
        }
    }
    return active;
}

static void add_to(float *restrict y, const float *restrict x, int64_t n) {
    for (int64_t i = 0; i < n; i++) y[i] += x[i];
}

/* Few tokens: every task has a range of neurons and sums of its own. */
static void ranges_body(void *const *env, int64_t lo, int64_t hi) {
    const silent *g = (const silent *)env[0];
    float *wide = (float *)sct_buffer_new((size_t)g->k * sizeof(float));
    for (int64_t t = lo; t < hi; t++) g->active[t] = silent_range(g, t, 0, g->m, g->sums + t * g->m * g->k, wide);
    sct_buffer_free(wide);
}

/* Many: every task has some tokens and goes over all neurons. */
static void tokens_body(void *const *env, int64_t lo, int64_t hi) {
    const silent *g = (const silent *)env[0];
    float *y = (float *)sct_buffer_new((size_t)((SCT_EXACT + 1) * g->k) * sizeof(float));
    for (int64_t t = lo; t < hi; t++) {
        const int64_t first = t * SCT_EXACT, m = g->m - first < SCT_EXACT ? g->m - first : SCT_EXACT;
        g->active[t] = 0;
        for (int64_t range = 0; range < g->ranges; range++) {
            g->active[t] += silent_range(g, range, first, m, y, y + SCT_EXACT * g->k);
            if (range == 0) memcpy(g->out + first * g->k, y, (size_t)(m * g->k) * sizeof(float));
            else add_to(g->out + first * g->k, y, m * g->k);
        }
    }
    sct_buffer_free(y);
}

sct_tensor sct_t_silent(sct_tensor x, sct_tensor norm, double eps, sct_tensor gate, sct_tensor up, sct_tensor turned,
                        double least, const sct_loc *loc) {
    need_f32(x, loc);
    need_f32(norm, loc);
    if (x->ndim != 2 || gate->ndim != 2) sct_shape_error("the weights do not fit", x->shape, x->ndim, gate->shape, gate->ndim, loc);
    const int64_t m = x->shape[0], k = x->shape[1], h = gate->shape[0];
    need_matrix(norm, -1, -1, k, loc);
    need_matrix(gate, -1, h, k, loc);
    need_matrix(up, -1, h, k, loc);
    need_matrix(turned, -1, h, k, loc);
    const int tt = kernel_type(turned);
    if (tt != SCT_Q8_0 && tt != SCT_BF16 && tt != SCT_F32)
        sct_shape_error("this matrix has to come from _turned", turned->shape, turned->ndim, NULL, 0, loc);
    SCT_TIME("silent", m * h * k);
    sct_tensor r = sct_t_new(SCT_F32, 2, x->shape, SCT_CPU);
    if (m * k * h == 0) {
        memset(r->st->ptr, 0, r->st->bytes);
        return r;
    }
    const int tg = kernel_type(gate), tu = kernel_type(up);
    const bool whole = sct_dot8_known(tg) || sct_dot8_known(tu);
    const int64_t each = whole ? whole_lines((int64_t)sct_row8_bytes(k)) : 0, f = (int64_t)sizeof(float);
    const int64_t ranges = (h + NEURONS - 1) / NEURONS, blocks = (m + SCT_EXACT - 1) / SCT_EXACT;
    const bool few_tokens = m <= SCT_EXACT;
    const int64_t a = whole_lines(m * k * f), b = a + m * each, c = b + whole_lines(m * (int64_t)sizeof(sct_row8));
    const int64_t d = c + whole_lines(m * h * f), e = d + whole_lines((few_tokens ? ranges : blocks) * 8);
    char *buffer = (char *)sct_buffer_new((size_t)(e + (few_tokens ? ranges * m * k * f : 0)));
    float *normed = (float *)(void *)buffer, *gates = (float *)(void *)(buffer + c);
    sct_row8 *rows = (sct_row8 *)(void *)(buffer + b);
    int64_t *active = (int64_t *)(void *)(buffer + d);

    sct_tensor flat_x = flat(x), flat_norm = flat(norm);
    prepare g = {(const float *)sct_t_read(flat_x), (const float *)sct_t_read(flat_norm), (float)eps, normed,
                 whole ? buffer + a : NULL, rows, k, k, each, NORMED, -1};
    void *env[] = {&g};
    run_tasks(prepare_body, env, m, m * k);

    /* The gate decides, so it is computed for every neuron. A small model of it that only guesses which neurons matter was
     * tried: it would have to pass half of them to find nearly all (docs/llm/sparse.md). */
    part p;
    const int64_t tasks = part_of(&p, (rows_of){normed, rows, m, k}, tg, gate->dtype, packed_at(gate), h, gates, h);
    run_tasks(p.body, p.env, tasks, m * h * k / 8);

    silent s = {gates, sct_dot8_known(tu) ? rows : NULL, normed, packed_at(up), packed_at(turned), (float *)(void *)(buffer + e),
                (float *)r->st->ptr, m, k, h, sct_packed_bytes(up->dtype, k), sct_packed_bytes(turned->dtype, k), ranges, tu, tt,
                (float)least, active};
    void *silent_env[] = {&s};
    int64_t sum = 0;
    if (few_tokens) {
        run_tasks(ranges_body, silent_env, ranges, m * h * k / 8);
        memcpy(s.out, s.sums, (size_t)(m * k * f));
        for (int64_t t = 1; t < ranges; t++) add_to(s.out, s.sums + t * m * k, m * k);
        for (int64_t t = 0; t < ranges; t++) sum += active[t];
    } else {
        run_tasks(tokens_body, silent_env, blocks, m * h * k / 8);
        for (int64_t t = 0; t < blocks; t++) sum += active[t];
    }
    sct_neurons[0] += sum;
    sct_neurons[1] += m * h;
    sct_buffer_free(buffer);
    sct_drop(&flat_x->hdr);
    sct_drop(&flat_norm->hdr);
    return on_device(r, x->st->device);
}

/* ---- what the processor can do at most (sct_tune.c) ---- */

/* The bytes of p, a multiple of 256, read as in `dot`; or twelve sums that depend on nothing else, so that every
 * multiplier is busy all the time. */
int64_t sct_limit(int kind, const void *p, int64_t bytes) {
    typedef uint64_t bits __attribute__((vector_size(VEC), aligned(1)));
    static SCT_UNUSED volatile float keep; /* so that the compiler cannot leave the work out */
    if (kind == SCT_LIMIT_MEMORY) {
        bits s[4]; /* no memset: see `micro_f32` */
        _Pragma("GCC unroll 4") for (int k = 0; k < 4; k++) s[k] = (bits){0};
        for (int64_t i = 0; i < bytes; i += 4 * VEC) {
            const char *q = (const char *)p + i;
            for (int k = 0; k < 4 * VEC; k += 64) __builtin_prefetch(q + 1024 + k);
            _Pragma("GCC unroll 4") for (int k = 0; k < 4; k++) s[k] ^= *(const bits *)(q + k * VEC);
        }
        s[0] ^= s[1] ^ s[2] ^ s[3];
        keep = (float)(s[0][0] ^ s[0][1]);
        return bytes;
    }
    enum { STEPS = 200000, EACH = VEC / sizeof(float) };
    wide_f32 s[12], a = (wide_f32){0} + 1e-9f, b = (wide_f32){0} + 0.5f;
    /* Each begins with another number: a compiler computes equal sums only once. */
    _Pragma("GCC unroll 12") for (int k = 0; k < 12; k++) s[k] = (wide_f32){0} + (float)k;
    for (int64_t i = 0; i < STEPS; i++) {
        __asm__ volatile("" ::: "memory");
        _Pragma("GCC unroll 12") for (int k = 0; k < 12; k++) s[k] = s[k] * b + a;
    }
    _Pragma("GCC unroll 12") for (int k = 1; k < 12; k++) s[0] += s[k];
    keep = s[0][0];
    return (int64_t)STEPS * 12 * EACH * 2;
}
