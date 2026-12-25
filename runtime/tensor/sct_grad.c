/* sct_grad.c: operations that only the gradients written by Vizier use (docs/grad.md). An empty tensor
 * (NULL) stands for a gradient that nothing was added to. */
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

static bool same_shape(sct_tensor a, sct_tensor b) {
    if (a->ndim != b->ndim) return false;
    for (int i = 0; i < a->ndim; i++)
        if (a->shape[i] != b->shape[i]) return false;
    return true;
}

/* `f(x)` where x is not needed afterwards. */
#define THEN(x, call) \
    do { \
        sct_tensor next_ = (call); \
        sct_drop(&(x)->hdr); \
        (x) = next_; \
    } while (0)

sct_tensor sct_t_or_zero(sct_tensor g, sct_tensor like, const sct_loc *loc) {
    (void)loc;
    return g != NULL ? sct_t_share(g) : sct_t_like(like, 0);
}

sct_tensor sct_t_plus(sct_tensor a, sct_tensor b, const sct_loc *loc) {
    if (a == NULL || b == NULL) {
        sct_tensor t = a != NULL ? a : b;
        return t != NULL ? sct_t_share(t) : NULL;
    }
    return sct_t_accumulate(sct_t_share(a), b, loc);
}

sct_tensor sct_t_sum_to(sct_tensor g, sct_tensor like, const sct_loc *loc) {
    sct_tensor r = sct_t_share(g);
    if (same_shape(g, like)) return r;
    if (g->ndim > like->ndim + 1 && sct_t_contiguous(g) && g->dtype <= SCT_F64) {
        /* All the dimensions in front at once. */
        int64_t dims[SCT_MAX_DIMS] = {1};
        int off = g->ndim - like->ndim;
        for (int i = 0; i < off; i++) dims[0] *= g->shape[i];
        for (int i = 0; i < like->ndim; i++) dims[i + 1] = g->shape[off + i];
        THEN(r, sct_t_reshape(r, dims, like->ndim + 1, loc));
    }
    while (r->ndim > like->ndim) THEN(r, sct_t_reduce_fast(SCT_SUM, r, 0, 0, loc));
    for (int i = 0; i < like->ndim; i++)
        if (like->shape[i] == 1 && r->shape[i] != 1) THEN(r, sct_t_reduce_fast(SCT_SUM, r, 1, i, loc));
    /* `g` itself can be smaller than what it is the gradient of: one number for many items. */
    if (!same_shape(r, like)) THEN(r, sct_t_expand_as(r, like, loc));
    return r;
}

sct_tensor sct_t_to_as(sct_tensor g, sct_tensor like, const sct_loc *loc) {
    return sct_t_to(g, sct_t_device(like), loc);
}

/* Zeros of the shape of `like`, with `g` in the first corner. */
sct_tensor sct_t_fit(sct_tensor g, sct_tensor like, const sct_loc *loc) {
    sct_tensor r = sct_t_share(g);
    for (int i = 0; i < like->ndim; i++) {
        if (r->shape[i] == like->shape[i]) continue;
        sct_tensor zeros = sct_t_like(like, 0), part = sct_t_share(zeros);
        for (int k = 0; k < like->ndim; k++)
            if (k != i) THEN(part, sct_t_slice(part, k, 0, r->shape[k], loc));
        THEN(r, sct_t_unslice(r, part, i, 0, loc));
        sct_drop(&part->hdr);
        sct_drop(&zeros->hdr);
    }
    return r;
}

/* The two matrices of a product and its gradient, each with the row or column that a vector lacks. */
static sct_tensor full_a(sct_tensor a, const sct_loc *loc) {
    return a->ndim == 1 ? sct_t_unsqueeze(a, 0, loc) : sct_t_share(a);
}
static sct_tensor full_b(sct_tensor b, const sct_loc *loc) {
    return b->ndim == 1 ? sct_t_unsqueeze(b, 1, loc) : sct_t_share(b);
}
static sct_tensor full_g(sct_tensor g, sct_tensor a, sct_tensor b, const sct_loc *loc) {
    sct_tensor r = sct_t_share(g);
    if (b->ndim == 1) THEN(r, sct_t_unsqueeze(r, -1, loc));
    if (a->ndim == 1) THEN(r, sct_t_unsqueeze(r, -2, loc));
    return r;
}

/* [batch..., m, k] as one tall matrix. */
static sct_tensor tall(sct_tensor t, const sct_loc *loc) {
    int64_t dims[2] = {-1, t->shape[t->ndim - 1]};
    if (dims[1] == 0) dims[0] = 0;
    return sct_t_reshape(t, dims, 2, loc);
}

/* The gradient of `a @ b` for a: g @ b^T. */
sct_tensor sct_t_matmul_back_a(sct_tensor g, sct_tensor b, sct_tensor a, const sct_loc *loc) {
    sct_tensor x = full_g(g, a, b, loc), y = full_b(b, loc);
    THEN(y, sct_t_transpose(y, -2, -1, loc));
    sct_tensor r = sct_t_matmul(x, y, loc);
    if (a->ndim == 1) THEN(r, sct_t_select(r, -2, 0, loc));
    THEN(r, sct_t_sum_to(r, a, loc));
    sct_drop(&x->hdr);
    sct_drop(&y->hdr);
    return r;
}

/* The gradient of `a @ b` for b: a^T @ g. */
sct_tensor sct_t_matmul_back_b(sct_tensor g, sct_tensor a, sct_tensor b, const sct_loc *loc) {
    sct_tensor x = full_g(g, a, b, loc), y = full_a(a, loc);
    if (b->ndim <= 2 && y->ndim > 2 && x->ndim == y->ndim) {
        /* One matrix b for a whole batch: the sum over the batch is one product of tall matrices. */
        THEN(x, tall(x, loc));
        THEN(y, tall(y, loc));
    }
    THEN(y, sct_t_transpose(y, -2, -1, loc));
    sct_tensor r = sct_t_matmul(y, x, loc);
    if (b->ndim == 1) THEN(r, sct_t_select(r, -1, 0, loc));
    THEN(r, sct_t_sum_to(r, b, loc));
    sct_drop(&x->hdr);
    sct_drop(&y->hdr);
    return r;
}

/* Rows lo .. hi of a slice: env = {to, from, rows of `to` apart, items of a row, is it f32}. */
static void add_slice_body(void *const *env, int64_t lo, int64_t hi) {
    const int64_t apart = *(const int64_t *)env[2], n = *(const int64_t *)env[3];
    for (int64_t i = lo; i < hi; i++) {
        if (env[4] != NULL) {
            float *restrict y = (float *)env[0] + i * apart;
            const float *restrict x = (const float *)env[1] + i * n;
            for (int64_t j = 0; j < n; j++) y[j] += x[j];
        } else {
            double *restrict y = (double *)env[0] + i * apart;
            const double *restrict x = (const double *)env[1] + i * n;
            for (int64_t j = 0; j < n; j++) y[j] += x[j];
        }
    }
}

sct_tensor sct_t_add_slice(sct_tensor to, sct_tensor g, sct_tensor like, int64_t axis, int64_t start,
                           const sct_loc *loc) {
    if (to == NULL) to = sct_t_like(like, 0);
    if (to->st->device == SCT_GPU && to->dtype == SCT_F32) {
        if (!sct_t_unique(to) || !sct_t_contiguous(to)) THEN(to, sct_t_copy(to));
        int k = (int)(axis < 0 ? axis + to->ndim : axis);
        if (sct_gpu_place(to, to->offset + start * to->stride[k], to->stride, g, true)) return to;
    }
    if (g->st->device != SCT_CPU || to->dtype > SCT_F64) {
        sct_tensor part = sct_t_unslice(g, like, axis, start, loc);
        to = sct_t_accumulate(to, part, loc);
        sct_drop(&part->hdr);
        return to;
    }
    if (!sct_t_unique(to) || !sct_t_contiguous(to)) THEN(to, sct_t_copy(to));
    int k = (int)(axis < 0 ? axis + to->ndim : axis);
    int64_t outer = 1, inner = 1, n = g->shape[k];
    for (int i = 0; i < k; i++) outer *= to->shape[i];
    for (int i = k + 1; i < to->ndim; i++) inner *= to->shape[i];
    sct_tensor from = sct_t_contiguous(g) ? sct_t_share(g) : sct_t_copy(g);
    SCT_TIME("(add_slice)", outer * n * inner);
    int64_t apart = to->shape[k] * inner, row = n * inner;
    char *y = (char *)sct_t_data(to) + (size_t)(start * inner) * sct_dtype_size(to->dtype);
    void *env[] = {y, sct_t_data(from), &apart, &row, to->dtype == SCT_F32 ? to : NULL};
    if (outer * row > 32768) sct_par_for(add_slice_body, env, 0, outer);
    else add_slice_body(env, 0, outer);
    sct_drop(&from->hdr);
    return to;
}

sct_tensor sct_t_add_item(sct_tensor to, sct_tensor g, sct_tensor like, int64_t axis, int64_t i,
                          const sct_loc *loc) {
    int k = (int)(axis < 0 ? axis + like->ndim : axis);
    sct_tensor u = sct_t_unsqueeze(g, k, loc);
    to = sct_t_add_slice(to, u, like, k, i, loc);
    sct_drop(&u->hdr);
    return to;
}

void sct_t_concat_back(sct_tensor *grads, int64_t n, sct_tensor g, int64_t axis, int stacked,
                       const sct_loc *loc) {
    int64_t at = 0;
    if (axis < 0) axis += g->ndim;
    for (int64_t i = 0; i < n; i++) {
        /* A gradient has the shape of its part, even when nothing was added to it. */
        int64_t len = stacked ? 1 : grads[i]->shape[axis];
        sct_tensor piece = stacked ? sct_t_select(g, axis, i, loc) : sct_t_slice(g, axis, at, at + len, loc);
        grads[i] = sct_t_accumulate(grads[i], piece, loc);
        sct_drop(&piece->hdr);
        at += len;
    }
}

/* ---- the parts of a gradient that three operands share ---- */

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
