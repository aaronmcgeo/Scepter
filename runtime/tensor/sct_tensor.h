/* sct_tensor.h: tensors for compiled Scepter programs (docs/tensors.md).
 *
 * A tensor is a small heap object (shape, strides, offset) that points to a storage: one buffer, shared
 * by every tensor that views it. Both are reference-counted like all Scepter objects. An operation never
 * changes a tensor that somebody else can see: results are new, or reuse a buffer only this tensor holds.
 *
 * Three groups of functions:
 *   - making, viewing and reading tensors;
 *   - the primitives, written plainly for any shape, stride and dtype: the reference;
 *   - the kernel driver and the matrix product, which do the same work fast. SCEPTER_TENSOR=reference
 *     makes the matrix product use the reference too, so that tests can compare the two.
 *
 * This file is compiled on its own, with optimization in debug builds too, and linked only into programs
 * that use tensors. */
#ifndef SCT_TENSOR_H
#define SCT_TENSOR_H

#include "scepter_rt.h"
#include "sct_level.h"

#define SCT_MAX_DIMS 8

enum { SCT_F32, SCT_F64, SCT_I32, SCT_I64 };
/* The formats of a packed tensor (sct_map.c): numbers as they are stored in a file. Only the functions for packed
 * tensors take these. `offset` counts bytes, and the strides mean nothing. */
enum { SCT_BYTES = 16, SCT_PACKED_F32, SCT_F16, SCT_BF16, SCT_Q8_0, SCT_Q4_0, SCT_Q4_K, SCT_Q6_K,
       SCT_Q4_1, SCT_Q5_0, SCT_Q5_1 };
enum { SCT_CPU, SCT_GPU };

typedef struct sct_storage {
    sct_obj hdr;
    void *ptr;    /* 64-byte aligned; NULL only for a GPU buffer the CPU cannot see */
    size_t bytes; /* what was asked for */
    int device;
    void *gpu;    /* the GPU back end's buffer (runtime/gpu/), or NULL */
    size_t mapped; /* not 0: a file in memory (sct_map.c), so many bytes; nobody may write to it */
    size_t zeros;  /* not 0: pages from the system, so many bytes (sct_zero_pages) */
    void *owner;   /* not NULL: memory of somebody else, who is told at the end (an array of NumPy); nobody may write to it */
    void (*owner_end)(void *owner);
} sct_storage;

struct sct_tensor_obj {
    sct_obj hdr;
    sct_storage *st;
    int64_t offset; /* of the first item, in items */
    int32_t dtype;
    int32_t ndim;
    int64_t shape[SCT_MAX_DIMS];
    int64_t stride[SCT_MAX_DIMS]; /* in items; 0 repeats one item along a dimension */
};

extern const sct_type sct_t_tensor;

/* ---- making and reading ---- */

size_t sct_dtype_size(int dtype);
int64_t sct_t_numel(sct_tensor t);
/* A new tensor with its own buffer (its contents are undefined) on `device`. */
sct_tensor sct_t_new(int dtype, int ndim, const int64_t *shape, int device);
/* The first item, in CPU memory (a GPU tensor is brought up to date first). */
void *sct_t_data(sct_tensor t);
bool sct_t_contiguous(sct_tensor t);
/* Does nobody but the caller hold this tensor and its buffer? */
bool sct_t_unique(sct_tensor t);

sct_tensor sct_t_full(double v, int dtype, const int64_t *dims, int n, const sct_loc *loc);
sct_tensor sct_t_full_int(int64_t v, int dtype, const int64_t *dims, int n, const sct_loc *loc);
sct_tensor sct_t_like(sct_tensor t, double v);
sct_tensor sct_t_arange(int64_t n, const sct_loc *loc);
/* Pseudo-random numbers that depend only on the seed and the position. normal: mean 0, variance 1;
 * otherwise uniform in [0, 1). */
sct_tensor sct_t_random(int normal, int64_t seed, const int64_t *dims, int n, const sct_loc *loc);
/* From the items of a list: `src` is the dtype of the list's items. */
sct_tensor sct_t_from(const void *items, int src, int dtype, int ndim, const int64_t *shape);
void sct_t_store_row(sct_tensor t, int64_t row, const void *items, int src, int64_t len,
                     const sct_loc *loc);

double sct_t_item(sct_tensor t, const sct_loc *loc);
int64_t sct_t_item_int(sct_tensor t, const sct_loc *loc);
/* Item number `i` in row-major order. */
double sct_t_at(sct_tensor t, int64_t i);
int64_t sct_t_at_int(sct_tensor t, int64_t i);
int64_t sct_t_size(sct_tensor t, int64_t axis, const sct_loc *loc);
void sct_t_format(sct_buf *b, sct_tensor t);

/* Check the shape against dims[0..n): a size, or -1 for any. `rest` >= 0: any number of dimensions may
 * stand at that position. E0511 when it does not fit. */
void sct_t_check(sct_tensor t, int rest, const int64_t *dims, int n, const sct_loc *loc);

/* ---- views (no copy, except where noted) ---- */

sct_tensor sct_t_reshape(sct_tensor t, const int64_t *dims, int n, const sct_loc *loc); /* may copy */
sct_tensor sct_t_permute(sct_tensor t, const int64_t *axes, int n, const sct_loc *loc);
sct_tensor sct_t_transpose(sct_tensor t, int64_t a, int64_t b, const sct_loc *loc);
sct_tensor sct_t_expand(sct_tensor t, const int64_t *dims, int n, const sct_loc *loc);
sct_tensor sct_t_expand_as(sct_tensor t, sct_tensor like, const sct_loc *loc);
sct_tensor sct_t_unsqueeze(sct_tensor t, int64_t axis, const sct_loc *loc);
sct_tensor sct_t_squeeze(sct_tensor t, int64_t axis, const sct_loc *loc);
sct_tensor sct_t_flatten(sct_tensor t, int64_t first, const sct_loc *loc); /* may copy */
/* Another reference to the same tensor. */
sct_tensor sct_t_share(sct_tensor t);
sct_tensor sct_t_reshape_as(sct_tensor t, sct_tensor like, const sct_loc *loc);
sct_tensor sct_t_slice(sct_tensor t, int64_t axis, int64_t start, int64_t end, const sct_loc *loc);
sct_tensor sct_t_select(sct_tensor t, int64_t axis, int64_t i, const sct_loc *loc);
/* The same items in a buffer of its own, in row-major order. */
sct_tensor sct_t_copy(sct_tensor t);

/* ---- primitives ---- */

enum {
    SCT_ADD, SCT_SUB, SCT_MUL, SCT_DIV, SCT_POW, SCT_MAXIMUM, SCT_MINIMUM,
    SCT_LT, SCT_LE, SCT_GT, SCT_GE, SCT_EQ, SCT_NE
};
enum {
    SCT_NEG, SCT_EXP, SCT_LOG, SCT_SQRT, SCT_RSQRT, SCT_SIN, SCT_COS, SCT_TANH, SCT_ABS, SCT_FLOOR,
    SCT_ERF, SCT_GELU, SCT_GELU_SLOPE
};
enum { SCT_SUM, SCT_MEAN, SCT_MAX, SCT_MIN };

sct_tensor sct_t_unary(int op, sct_tensor a, const sct_loc *loc);
sct_tensor sct_t_binary(int op, sct_tensor a, sct_tensor b, const sct_loc *loc);
sct_tensor sct_t_where(sct_tensor c, sct_tensor a, sct_tensor b, const sct_loc *loc);
sct_tensor sct_t_cast(sct_tensor a, int dtype);
/* `axis`: one dimension, or SCT_ALL. */
#define SCT_ALL INT64_MAX
sct_tensor sct_t_reduce(int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc);
/* The sum of `g` over the dimensions along which a tensor of the shape of `like` was stretched to it. */
sct_tensor sct_t_sum_to(sct_tensor g, sct_tensor like, const sct_loc *loc);
sct_tensor sct_t_argmax(sct_tensor a, int64_t axis, const sct_loc *loc);
/* The positions of the `count` largest items of a tensor with one dimension, largest first; equal items in order. */
sct_tensor sct_t_top(sct_tensor a, int64_t count, const sct_loc *loc);
sct_tensor sct_t_matmul(sct_tensor a, sct_tensor b, const sct_loc *loc);
/* Several operations in one pass, for f32 (the end of sct_kernels.c).
 * linear: x @ w^T + bias. layer_norm: every row to mean 0 and variance 1, times w, plus bias. attention:
 * softmax(q @ k^T / sqrt(d)) @ v for every matrix of the batch; `causal`: a row only sees the ones up to it. */
sct_tensor sct_t_linear(sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc);
sct_tensor sct_t_layer_norm(sct_tensor x, sct_tensor w, sct_tensor bias, double eps, const sct_loc *loc);
sct_tensor sct_t_attention(sct_tensor q, sct_tensor k, sct_tensor v, bool causal, const sct_loc *loc);
/* The same over a cache: q [t, heads, d], keys and values [room, groups, d] with `at` + t positions filled. */
sct_tensor sct_t_attend(sct_tensor q, sct_tensor keys, sct_tensor values, int64_t at, const sct_loc *loc);
/* Rotary positions: pairs of numbers of x [t, heads, d], turned by the angles of positions at, at + 1 ... */
sct_tensor sct_t_turn(sct_tensor x, sct_tensor cos, sct_tensor sin, int64_t at, bool next, const sct_loc *loc);
sct_tensor sct_t_concat(sct_tensor *items, int64_t n, int64_t axis, const sct_loc *loc);
sct_tensor sct_t_stack(sct_tensor *items, int64_t n, int64_t axis, const sct_loc *loc);
sct_tensor sct_t_gather(sct_tensor a, sct_tensor index, int64_t axis, const sct_loc *loc);
/* `a` with values added at the positions `index` along `axis` (the opposite of gather). */
sct_tensor sct_t_scatter_add(sct_tensor a, sct_tensor index, sct_tensor v, int64_t axis,
                             const sct_loc *loc);
/* The rows of `a` at the positions in `index`. */
sct_tensor sct_t_take(sct_tensor a, sct_tensor index, const sct_loc *loc);
/* `a` with the rows of `v` added at the positions in `index` (the opposite of take). */
sct_tensor sct_t_put_add(sct_tensor a, sct_tensor index, sct_tensor v, const sct_loc *loc);
/* `a` with item `i` of its first dimension replaced by `v`. Takes over the caller's reference to `a`:
 * writes in place when nobody else holds it. */
sct_tensor sct_t_set(sct_tensor a, int64_t i, sct_tensor v, const sct_loc *loc);
/* Zeros of the shape of `like` with `g` where a slice from `start`, or the item `i`, was taken. */
sct_tensor sct_t_unslice(sct_tensor g, sct_tensor like, int64_t axis, int64_t start, const sct_loc *loc);
sct_tensor sct_t_unselect(sct_tensor g, sct_tensor like, int64_t axis, int64_t i, const sct_loc *loc);
/* a + b, where the caller gives up `a` (NULL: nothing yet; also for b). Writes into `a` when it may. */
sct_tensor sct_t_accumulate(sct_tensor a, sct_tensor b, const sct_loc *loc);

/* ---- models and files (sct_file.c) ---- */

/* `value`, to take the place of `old` in a model; E0511 unless it has the same shape. */
sct_tensor sct_t_replace(sct_tensor value, sct_tensor old, const sct_loc *loc);
/* The safetensors format (docs/orb/files.md). Loading converts to f32. */
void sct_t_save(sct_str path, const sct_str *names, int64_t n, sct_tensor *tensors, int64_t count,
                const sct_loc *loc);
void sct_t_load(sct_str path, const sct_str *names, int64_t n, sct_tensor *out, const sct_loc *loc);

/* ---- packed tensors (sct_map.c) ---- */

/* The bytes of a file. When it cannot be opened: no bytes, and sct_i_io_error() says why. */
sct_tensor sct_t_map(sct_str path);
/* The tensor at byte `at` of a file. */
sct_tensor sct_t_view(sct_tensor file, int64_t at, sct_str format, const int64_t *dims, int64_t n,
                      const sct_loc *loc);
sct_str sct_t_format_name(sct_tensor t);
/* Bring all of it into memory now, not when it is needed. */
void sct_t_touch(sct_tensor file);
/* A whole number of 1, 2, 4 or 8 bytes, a float of 4 or 8, or text at byte `at` of a file. */
int64_t sct_t_int_at(sct_tensor file, int64_t at, int64_t size, bool sign, const sct_loc *loc);
double sct_t_float_at(sct_tensor file, int64_t at, int64_t size, const sct_loc *loc);
sct_str sct_t_text_at(sct_tensor file, int64_t at, int64_t size, const sct_loc *loc);
/* As f32: a view when it is f32 in the file, else a new tensor. */
sct_tensor sct_t_unpack(sct_tensor t);
/* Rows of a packed matrix as f32. x @ w^T + bias with a packed w, which stays as it is; a bias without items
 * is none (sct_kernels.c). */
sct_tensor sct_t_rows(sct_tensor w, sct_tensor index, const sct_loc *loc);
sct_tensor sct_t_project(sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc);
/* The same after an RMSNorm of x, with up to four matrices in one pass (their results stand next to each other);
 * and for act(first half of x) * second half, where act is silu, or with `least` >= 0: smaller numbers become 0. */
sct_tensor sct_t_project_normed(sct_tensor x, sct_tensor norm, double eps, sct_tensor *w, int64_t count,
                                sct_tensor *bias, int64_t biases, const sct_loc *loc);
sct_tensor sct_t_project_gated(sct_tensor x, sct_tensor w, sct_tensor bias, double least, const sct_loc *loc);
/* Feed-forward parts of which only a piece is computed (docs/llm/sparse.md), with the RMSNorm in front of them: the `used`
 * experts of [experts, h, k] that the router [experts, k] likes best; and only the neurons whose gate is at least `least`,
 * with the last matrix from sct_t_turned. sct_t_neurons: how many of them were computed (0), and how many there were (1). */
sct_tensor sct_t_experts(sct_tensor x, sct_tensor norm, double eps, sct_tensor router, sct_tensor gate, sct_tensor up,
                         sct_tensor down, int64_t used, const sct_loc *loc);
sct_tensor sct_t_silent(sct_tensor x, sct_tensor norm, double eps, sct_tensor gate, sct_tensor up, sct_tensor turned,
                        double least, const sct_loc *loc);
sct_tensor sct_t_turned(sct_tensor w, const sct_loc *loc);
int64_t sct_t_neurons(int64_t which);

/* ---- for gradients (sct_grad.c); NULL stands for zero ---- */

sct_tensor sct_t_or_zero(sct_tensor g, sct_tensor like, const sct_loc *loc);
sct_tensor sct_t_plus(sct_tensor a, sct_tensor b, const sct_loc *loc);
sct_tensor sct_t_to_as(sct_tensor g, sct_tensor like, const sct_loc *loc);
sct_tensor sct_t_fit(sct_tensor g, sct_tensor like, const sct_loc *loc);
/* The gradients of the three operands of layer_norm and attention in one tensor, and operand `k`'s part. */
sct_tensor sct_t_layer_norm_back(sct_tensor g, sct_tensor x, sct_tensor w, double eps, const sct_loc *loc);
sct_tensor sct_t_attention_back(sct_tensor g, sct_tensor q, sct_tensor k, sct_tensor v, bool causal,
                                const sct_loc *loc);
sct_tensor sct_t_part(sct_tensor all, sct_tensor like, int64_t k, const sct_loc *loc);
/* Zeros of the shape of `all`, with `g` as operand `k`'s part. */
sct_tensor sct_t_unpart(sct_tensor g, sct_tensor all, int64_t k, const sct_loc *loc);
sct_tensor sct_t_matmul_back_a(sct_tensor g, sct_tensor b, sct_tensor a, const sct_loc *loc);
sct_tensor sct_t_matmul_back_b(sct_tensor g, sct_tensor a, sct_tensor b, const sct_loc *loc);
/* `to` (which the caller gives up; NULL is zero) with `g` added where a slice from `start`, or the item
 * `i`, was taken from a tensor of the shape of `like`. */
sct_tensor sct_t_add_slice(sct_tensor to, sct_tensor g, sct_tensor like, int64_t axis, int64_t start,
                           const sct_loc *loc);
sct_tensor sct_t_add_item(sct_tensor to, sct_tensor g, sct_tensor like, int64_t axis, int64_t i,
                          const sct_loc *loc);
/* Cut the gradient `g` of a concat (or stack) and add the pieces to the gradients of its parts. */
void sct_t_concat_back(sct_tensor *grads, int64_t n, sct_tensor g, int64_t axis, int stacked,
                       const sct_loc *loc);

/* ---- fused kernels (Vizier) ---- */

/* The inner loop of a kernel: `n` items, every input and the output packed. in[k] is an array of the
 * input's own dtype. `out` may be one of the inputs. */
typedef void (*sct_kernel_fn)(int64_t n, void *out, const void *const *in, const double *scalars);
typedef struct sct_kernel {
    const char *name;
    sct_kernel_fn fn;
    int inputs;
    int out;                  /* dtype of the result, before a reduction */
    /* The same loop as compute shaders (compiler/scepter-vizier/src/gpu.rs), or NULL: one item per
     * invocation, and folding up to 256 items into one. */
    const uint32_t *map, *reduce;
    size_t map_words, reduce_words;
    int scalars;
    bool int64;               /* the shaders need 64-bit integers */
} sct_kernel;

/* Run a kernel over the broadcast shape of its inputs. `reduce`: -1, or SCT_SUM ... with `keep` and
 * `axis` as in sct_t_reduce. `reuse`: bit k is set when the caller gives input k up after this call, so
 * its buffer may become the result's. */
sct_tensor sct_t_kernel(const sct_kernel *k, sct_tensor *in, const double *scalars, int reduce,
                        int keep, int64_t axis, unsigned reuse, const sct_loc *loc);

/* ---- devices and steps ---- */

/* 0: the CPU; 1: the GPU (the CPU, with a warning, when there is none). */
sct_tensor sct_t_to(sct_tensor t, int64_t device, const sct_loc *loc);
int64_t sct_t_device(sct_tensor t);
/* The number of the device called "cpu", "gpu" or "auto" (the GPU if there is one). */
int64_t sct_t_device_named(sct_str name, const sct_loc *loc);
void sct_step_begin(void);
void sct_step_end(void);
/* Bytes of tensor buffers in use, the most that ever were, what the pool holds, and how often the program has
 * asked the system for memory, for anything. */
int64_t sct_t_memory(int64_t what);

#endif
