/* sct_py_tensor.c: tensors and arrays of NumPy and PyTorch in the same memory (docs/python.md). */
#include "sct_py.h"

#include "sct_tensor_impl.h"

/* As NumPy writes them: little-endian f32, f64, i32, i64. */
static const char *const KINDS[] = {"<f4", "<f8", "<i4", "<i8"};

/* An array as a tensor of `dtype`. Its numbers are not copied if they are of this kind and in rows without gaps; then the tensor
 * keeps the array alive. */
static sct_tensor from_array(void *array, int dtype, const sct_loc *loc) {
    void *args[2] = {array, sct_py_new_text(KINDS[dtype])};
    void *all = sct_py_helper("_from_numpy", args, 2, loc);
    void *same = sct_py_item_at(all, 0), *shape = sct_py_item_at(all, 2);
    void *at = (void *)(intptr_t)sct_py_int_of(sct_py_item_at(all, 1));
    int64_t sizes[SCT_MAX_DIMS], count = 1;
    const int n = (int)sct_py_count(shape);
    if (n > SCT_MAX_DIMS) sct_panic("E0514", "this array has too many dimensions", loc, "a tensor has at most 8");
    for (int i = 0; i < n; i++) count *= sizes[i] = sct_py_int_of(sct_py_item_at(shape, i));
    const size_t bytes = (size_t)count * sct_dtype_size(dtype);
    sct_tensor t;
    if (count == 0 || sct_gpu_shares()) {
        /* A GPU cannot see the memory of Python. */
        t = sct_t_new(dtype, n, sizes, SCT_CPU);
        if (bytes > 0) memcpy(sct_t_data(t), at, bytes);
    } else {
        sct_storage *st = sct_t_storage(bytes, SCT_CPU);
        st->ptr = at;
        sct_py_add_reference(same);
        st->owner = same;
        st->owner_end = sct_py_drop_reference;
        struct sct_tensor_obj like = {.dtype = dtype, .ndim = n};
        int64_t step = 1;
        for (int i = n - 1; i >= 0; i--) {
            like.shape[i] = sizes[i];
            like.stride[i] = step;
            step *= sizes[i];
        }
        t = sct_t_over(st, &like);
    }
    sct_py_drop_reference(all);
    return t;
}

sct_tensor sct_py_from_numpy(sct_py x, int dtype, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    sct_py_add_reference(sct_py_object(x));
    sct_tensor t = from_array(sct_py_object(x), dtype, loc);
    sct_py_let_go(lock);
    return t;
}

sct_tensor sct_py_from_torch(sct_py x, int dtype, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    sct_py_add_reference(sct_py_object(x));
    void *arg = sct_py_object(x);
    sct_tensor t = from_array(sct_py_helper("_from_torch", &arg, 1, loc), dtype, loc);
    sct_py_let_go(lock);
    return t;
}

static void end_tensor(void *t) { sct_drop((sct_obj *)t); }

/* The numbers of a tensor as an array, which keeps the tensor alive. A tensor never changes under somebody who holds it, so the array
 * may only be read, unless `writable`: PyTorch has no tensors like that. */
static void *to_array(sct_tensor t, bool writable, const sct_loc *loc) {
    /* In rows without gaps, and in memory that the processor sees */
    sct_tensor whole = sct_t_contiguous(t) ? sct_t_share(t) : sct_t_copy(t);
    void *sizes[SCT_MAX_DIMS];
    for (int i = 0; i < whole->ndim; i++) sizes[i] = sct_py_new_int(whole->shape[i]);
    void *args[5] = {
        sct_py_new_int((int64_t)(intptr_t)sct_t_data(whole)),
        sct_py_new_tuple(sizes, whole->ndim),
        sct_py_new_text(KINDS[whole->dtype]),
        sct_py_keeper(whole, end_tensor),
        sct_py_new_int(writable),
    };
    return sct_py_helper("_numpy", args, 5, loc);
}

sct_py sct_py_numpy(sct_tensor t, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    void *a = to_array(t, false, loc);
    sct_py_let_go(lock);
    return sct_py_wrap(a);
}

sct_py sct_py_torch(sct_tensor t, const sct_loc *loc) {
    const sct_py_lock lock = sct_py_hold(loc);
    void *a = to_array(t, true, loc);
    void *r = sct_py_helper("_torch", &a, 1, loc);
    sct_py_let_go(lock);
    return sct_py_wrap(r);
}
