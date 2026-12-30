/* sct_tensor_impl.h: what the files of the tensor runtime share. */
#ifndef SCT_TENSOR_IMPL_H
#define SCT_TENSOR_IMPL_H

#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "sct_tensor.h"

/* A matrix product: the sizes, the strides within a matrix, and the batch dimensions in front. */
typedef struct sct_product {
    int64_t m, k, n, a_row, a_col, b_row, b_col;
    int batch;
    int64_t batches, a_step[SCT_MAX_DIMS], b_step[SCT_MAX_DIMS];
    int ndim;
    int64_t shape[SCT_MAX_DIMS + 2];
} sct_product;

/* ---- settings for this processor (sct_tune.c) ----
 * From the sizes of the caches, or measured once by `scepter tune`. They decide how fast a program is and never what it
 * computes: every value gives the same bits. */
typedef struct sct_settings {
    int64_t depth;         /* of a block in a product of matrices: a strip of it stays in the first-level cache */
    int64_t rows, columns; /* of the result that a task computes: strips of rows, and columns (a multiple of 32) */
    int64_t block;         /* numbers of packed weights that are unpacked at once */
    int64_t ahead;         /* how many bytes early memory is asked for */
    int64_t serial;        /* below this many items one thread is faster than waking the others */
    int64_t read_threads, write_threads; /* of a language model; 0: not measured */
    int64_t in_place;      /* the left matrix of a product is copied when its rows are further apart than this, in numbers */
    double memory, peak;   /* what the processor can do at most, in GB/s and GFLOP/s; 0: not measured */
} sct_settings;
extern sct_settings sct_tune;
/* A piece of work that does nothing but reading memory, or multiplying and adding: how many bytes, or operations, it was. */
enum { SCT_LIMIT_MEMORY, SCT_LIMIT_PEAK };
int64_t sct_limit(int kind, const void *p, int64_t bytes);

void *sct_buffer_new(size_t bytes);
/* The number of the size class of a buffer, and its real size. */
uint32_t sct_size_class(size_t bytes, size_t *size);
/* Add to the bytes in use and in the pool (sct_t_memory). */
void sct_count_bytes(int64_t used, int64_t pooled);
/* A storage without a buffer, and a tensor over a storage (whose reference it takes) that looks like `t`. */
sct_storage *sct_t_storage(size_t bytes, int device);
sct_tensor sct_t_over(sct_storage *st, sct_tensor t);
void sct_buffer_free(void *p);
void sct_unmap(void *data, size_t size);
/* Memory full of zeros. The system gives a page of it when somebody writes there: until then it costs nothing. NULL: none left. */
void *sct_zero_pages(size_t bytes);
void sct_zero_free(void *data, size_t bytes);
/* n numbers of a packed format (whole blocks) as f32, and how many bytes they have. */
void sct_unpack_row(int type, const void *from, int64_t n, float *out);
int64_t sct_packed_bytes(int type, int64_t n);

/* ---- products with quantized weights (sct_quant.c) ----
 * A row as whole numbers: x = s * q for every 32 numbers. `a` is |q|, `u` is q + 128, `sum` the sum of the 32
 * values. `t` is q in the order of sct_dots8, and `tu` is t + 128 (only with AVX2). */
typedef struct sct_row8 {
    int8_t *q;
    uint8_t *a, *u;
    float *s, *sum;
    int8_t *t;
    uint8_t *tu;
} sct_row8;
size_t sct_row8_bytes(int64_t k);
sct_row8 sct_row8_make(const float *x, int64_t k, void *room);
/* Is there a fast kernel for this format on this processor? */
bool sct_dot8_known(int type);
/* One row of weights times x, and the same in the plain way. */
float sct_dot8(int type, const void *row, int64_t k, const sct_row8 *x);
float sct_dot8_plain(int type, const void *row, int64_t k, const sct_row8 *x);
/* The same for up to 8 rows of x: the same bits as sct_dot8 for each of them. */
void sct_dots8(int type, const void *row, int64_t k, const sct_row8 *x, int m, float *out);
/* y += a * row, for a row of q8_0. */
void sct_add8(const void *row, int64_t k, float a, float *y);
/* How many neurons sct_t_silent has computed so far, and how many there were. */
extern int64_t sct_neurons[2];
/* 16 rows of weights next to each other, and up to SCT_TILE_ROWS rows of x times all of them: as many as there are
 * registers for. */
#if defined(__AVX512F__) && defined(__AVX512VNNI__)
#define SCT_TILE_ROWS 12
#elif defined(__AVXVNNI__)
#define SCT_TILE_ROWS 6
#elif defined(__AVX2__)
#ifndef SCT_TILE_ROWS
#define SCT_TILE_ROWS 4 /* one product takes three instructions, and registers between them */
#endif
#elif defined(__ARM_NEON)
#define SCT_TILE_ROWS 4
#else
#define SCT_TILE_ROWS 2
#endif
bool sct_tiles_known(int type);
size_t sct_strip8_bytes(int64_t k);
void sct_strip8(int type, const void *w, int64_t bytes, int rows, int64_t k, void *strip);
void sct_tiles8(int type, const void *strip, int64_t k, const sct_row8 *x, int m, float *y, int64_t ldy);
/* The first item, only to read it: does not wait for a GPU that reads it as well. */
const void *sct_t_read(sct_tensor t);
SCT_NORETURN void sct_shape_error(const char *what, const int64_t *a, int na, const int64_t *b, int nb,
                                  const sct_loc *loc);
int sct_broadcast(sct_tensor *in, int n, int64_t *shape, const sct_loc *loc);
/* The shape after reducing dimension `axis` (-1: all). Returns the number of dimensions. */
int sct_reduced_shape(int ndim, const int64_t *from, int keep, int axis, int64_t *shape);
void sct_matmul_shapes(sct_tensor a, sct_tensor b, sct_product *p, const sct_loc *loc);
void sct_batch_at(const sct_product *p, int64_t i, int64_t *a, int64_t *b);
sct_tensor sct_t_matmul_ref(sct_tensor a, sct_tensor b, const sct_loc *loc);
sct_tensor sct_t_reduce_fast(int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc);
/* A copy of `t` in CPU memory, row-major, into `out` (sct_t_numel items). */
void sct_t_pack(sct_tensor t, void *out);

/* Built with SCEPTER_CFLAGS=-DSCT_PROFILE, a program prints at its end how long each kernel and each large
 * operation took: SCT_TIME(name) at the start of a function measures until it returns. */
#ifdef SCT_PROFILE
typedef struct sct_timer {
    const char *name;
    int64_t start, items;
} sct_timer;
int64_t sct_profile_now(void);
void sct_profile_end(sct_timer *t);
#define SCT_TIME(what, count) \
    __attribute__((cleanup(sct_profile_end), unused)) sct_timer sct_timer_ = {(what), sct_profile_now(), (count)}
#else
#define SCT_TIME(what, count) ((void)0)
#endif

/* ---- the GPU back end (runtime/gpu/); a program that never asks for a GPU is built without it ---- */

#ifdef SCT_GPU_BACKEND
bool sct_gpu_available(void);
/* From now on every tensor is in memory that the GPU sees. */
bool sct_gpu_shares(void);
/* A step has ended: give back buffers that it did not use. */
void sct_gpu_trim(void);
/* Is no other storage in the same buffer? */
bool sct_gpu_unique(const sct_storage *s);
/* same and add for each dtype, written by the compiler (kernels.c). */
extern const sct_kernel sct_gpu_kernels[8];
/* The shaders that come from no kernel (compiler/scepter-vizier/src/gpu/programs.rs). `tile`: rows and columns
 * of a matrix product that one workgroup computes. */
enum { SCT_PLACE, SCT_GATHER, SCT_SCATTER, SCT_ARGMAX, SCT_PRODUCT, SCT_SHADERS };
typedef struct sct_shader {
    const char *name;
    const uint32_t *code;
    size_t words;
    uint32_t local, tile;
} sct_shader;
extern const sct_shader sct_gpu_shaders[SCT_SHADERS];
void sct_gpu_alloc(sct_storage *s);
void sct_gpu_free(sct_storage *s);
/* Wait until the GPU has finished writing `s`, so that the CPU can read it. */
void sct_gpu_sync(sct_storage *s, bool only_read);
sct_tensor sct_gpu_move(sct_tensor t, int device);
/* NULL: not possible on the GPU, do it on the CPU. */
sct_tensor sct_gpu_kernel(const sct_kernel *k, sct_tensor *in, const double *scalars, int reduce, int keep,
                          int64_t axis, int ndim, const int64_t *shape);
sct_tensor sct_gpu_matmul(sct_tensor a, sct_tensor b, const sct_product *p);
sct_tensor sct_gpu_reduce(int kind, sct_tensor a, int keep, int64_t axis);
sct_tensor sct_gpu_copy(sct_tensor t);
/* Write `src` into `dst` from item `at` on, with these strides, or add it. False: not possible, and nothing
 * was changed. */
bool sct_gpu_place(sct_tensor dst, int64_t at, const int64_t *stride, sct_tensor src, bool add);
/* The items a[i + step * index[i]] for every i of `shape`. The positions have to be in range. */
sct_tensor sct_gpu_gather(sct_tensor a, const int64_t *a_stride, int64_t step, sct_tensor index,
                          const int64_t *i_stride, int ndim, const int64_t *shape);
/* For every i of `shape` and j < count: out[i + index[i, j]] += v[i, j]. The last stride of each operand is the
 * one along j (of `out`: along the position). */
bool sct_gpu_scatter(sct_tensor out, const int64_t *o_stride, sct_tensor index, const int64_t *i_stride,
                     sct_tensor v, const int64_t *v_stride, int64_t count, int ndim, const int64_t *shape);
/* `ndim`, `shape`: of the result. */
sct_tensor sct_gpu_argmax(sct_tensor a, int axis, int ndim, const int64_t *shape);
#else
static inline bool sct_gpu_available(void) { return false; }
static inline bool sct_gpu_shares(void) { return false; }
static inline void sct_gpu_trim(void) {}
static inline bool sct_gpu_unique(const sct_storage *s) {
    (void)s;
    return true;
}
static inline void sct_gpu_alloc(sct_storage *s) { s->ptr = sct_buffer_new(s->bytes); }
static inline void sct_gpu_free(sct_storage *s) { sct_buffer_free(s->ptr); }
static inline void sct_gpu_sync(sct_storage *s, bool only_read) { (void)s, (void)only_read; }
static inline sct_tensor sct_gpu_move(sct_tensor t, int device) {
    (void)device;
    sct_dup(&t->hdr);
    return t;
}
static inline sct_tensor sct_gpu_kernel(const sct_kernel *k, sct_tensor *in, const double *scalars, int reduce,
                                        int keep, int64_t axis, int ndim, const int64_t *shape) {
    (void)k, (void)in, (void)scalars, (void)reduce, (void)keep, (void)axis, (void)ndim, (void)shape;
    return NULL;
}
static inline sct_tensor sct_gpu_matmul(sct_tensor a, sct_tensor b, const sct_product *p) {
    (void)a, (void)b, (void)p;
    return NULL;
}
static inline sct_tensor sct_gpu_reduce(int kind, sct_tensor a, int keep, int64_t axis) {
    (void)kind, (void)a, (void)keep, (void)axis;
    return NULL;
}
static inline sct_tensor sct_gpu_copy(sct_tensor t) {
    (void)t;
    return NULL;
}
static inline bool sct_gpu_place(sct_tensor dst, int64_t at, const int64_t *stride, sct_tensor src, bool add) {
    (void)dst, (void)at, (void)stride, (void)src, (void)add;
    return false;
}
static inline sct_tensor sct_gpu_gather(sct_tensor a, const int64_t *a_stride, int64_t step, sct_tensor index,
                                        const int64_t *i_stride, int ndim, const int64_t *shape) {
    (void)a, (void)a_stride, (void)step, (void)index, (void)i_stride, (void)ndim, (void)shape;
    return NULL;
}
static inline bool sct_gpu_scatter(sct_tensor out, const int64_t *o_stride, sct_tensor index,
                                   const int64_t *i_stride, sct_tensor v, const int64_t *v_stride, int64_t count,
                                   int ndim, const int64_t *shape) {
    (void)out, (void)o_stride, (void)index, (void)i_stride, (void)v, (void)v_stride, (void)count, (void)ndim,
        (void)shape;
    return false;
}
static inline sct_tensor sct_gpu_argmax(sct_tensor a, int axis, int ndim, const int64_t *shape) {
    (void)a, (void)axis, (void)ndim, (void)shape;
    return NULL;
}
#endif

#endif
