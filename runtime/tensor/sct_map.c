/* sct_map.c: packed tensors, `Tensor[packed, ...]`: numbers as they are stored in a model file (docs/quantization.md).
 *
 * A file is mapped into memory, not read: the system loads a page when somebody looks at it, and may drop it again.
 * The file itself is a packed tensor of bytes, and every weight in it is a view of that tensor. So the file is unmapped
 * when the last view is gone, like any other buffer.
 *
 * A file can come from anywhere. The readers in stdlib/orb/io check what they read; the functions here check again
 * and stop the program before anything outside of the file is touched. */
#define _POSIX_C_SOURCE 200809L
#define _DEFAULT_SOURCE  /* MAP_ANON, on Linux */
#define _DARWIN_C_SOURCE /* and on macOS */
#define _FILE_OFFSET_BITS 64
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

#include <errno.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

/* ---- files ---- */

static const char *map_file(sct_str path, void **data, size_t *size) {
    if (path.len == 0 || path.len > 32000 || memchr(path.ptr, 0, (size_t)path.len) != NULL) return "bad path";
#ifdef _WIN32
    int n = MultiByteToWideChar(CP_UTF8, 0, path.ptr, (int)path.len, NULL, 0);
    wchar_t *name = (wchar_t *)sct_xrealloc(NULL, ((size_t)n + 1) * sizeof *name);
    MultiByteToWideChar(CP_UTF8, 0, path.ptr, (int)path.len, name, n);
    name[n] = 0;
    HANDLE f = CreateFileW(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    free(name);
    if (f == INVALID_HANDLE_VALUE) return strerror(GetLastError() == ERROR_ACCESS_DENIED ? EACCES : ENOENT);
    LARGE_INTEGER bytes;
    HANDLE m = NULL;
    *data = NULL;
    if (GetFileSizeEx(f, &bytes) && bytes.QuadPart > 0) m = CreateFileMappingW(f, NULL, PAGE_READONLY, 0, 0, NULL);
    if (m != NULL) *data = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
    /* The view keeps the mapping alive, and the mapping the file. */
    if (m != NULL) CloseHandle(m);
    CloseHandle(f);
    if (*data == NULL) return bytes.QuadPart == 0 ? "the file is empty" : "cannot map the file";
    *size = (size_t)bytes.QuadPart;
#else
    char *name = (char *)sct_xrealloc(NULL, (size_t)path.len + 1);
    memcpy(name, path.ptr, (size_t)path.len);
    name[path.len] = 0;
    int f = open(name, O_RDONLY | O_CLOEXEC);
    int err = errno;
    free(name);
    if (f < 0) return strerror(err);
    struct stat st;
    const char *wrong = NULL;
    if (fstat(f, &st) != 0 || !S_ISREG(st.st_mode)) wrong = "not a file";
    else if (st.st_size == 0) wrong = "the file is empty";
    else {
        *data = mmap(NULL, (size_t)st.st_size, PROT_READ, MAP_PRIVATE, f, 0);
        if (*data == MAP_FAILED) wrong = "cannot map the file";
    }
    close(f);
    if (wrong != NULL) return wrong;
    *size = (size_t)st.st_size;
#endif
    return NULL;
}

void sct_unmap(void *data, size_t size) {
#ifdef _WIN32
    (void)size;
    UnmapViewOfFile(data);
#else
    munmap(data, size);
#endif
}

void *sct_zero_pages(size_t bytes) {
#ifdef _WIN32
    return VirtualAlloc(NULL, bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
#else
    void *p = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    return p == MAP_FAILED ? NULL : p;
#endif
}

void sct_zero_free(void *data, size_t bytes) {
#ifdef _WIN32
    (void)bytes;
    VirtualFree(data, 0, MEM_RELEASE);
#else
    munmap(data, bytes);
#endif
}

/* ---- formats ---- */

/* Rows are made of blocks: so many numbers in so many bytes. The order is that of the SCT_BYTES ... constants. */
static const struct {
    const char *name;
    int64_t numbers, bytes;
} FORMATS[] = {{"bytes", 1, 1},   {"f32", 1, 4},     {"f16", 1, 2},     {"bf16", 1, 2},
               {"q8_0", 32, 34},  {"q4_0", 32, 18},  {"q4_k", 256, 144}, {"q6_k", 256, 210},
               {"q4_1", 32, 20}, {"q5_0", 32, 22}, {"q5_1", 32, 24}};

static SCT_NORETURN void bad_view(const char *what, const sct_loc *loc) {
    sct_panic("E0505", "cannot use this part of the file", loc, what);
}

static sct_tensor over(sct_tensor file, int64_t at, int format, int ndim, const int64_t *shape) {
    struct sct_tensor_obj t = *file;
    t.offset = at; /* in bytes: a packed tensor has no items of a fixed size */
    t.dtype = SCT_BYTES + format;
    t.ndim = ndim;
    int64_t step = 1;
    for (int i = ndim - 1; i >= 0; i--) {
        t.shape[i] = shape[i];
        t.stride[i] = step;
        step *= shape[i];
    }
    sct_dup(&file->st->hdr);
    return sct_t_over(file->st, &t);
}

sct_tensor sct_t_map(sct_str path) {
    void *data = NULL;
    size_t size = 0;
    const char *wrong = map_file(path, &data, &size);
    sct_set_io_error(wrong);
    sct_storage *st = sct_t_storage(size, SCT_CPU);
    st->ptr = data;
    st->mapped = size;
    struct sct_tensor_obj t = {.dtype = SCT_BYTES, .ndim = 1, .shape = {(int64_t)size}, .stride = {1}};
    return sct_t_over(st, &t);
}

sct_tensor sct_t_view(sct_tensor file, int64_t at, sct_str format, const int64_t *dims, int64_t n,
                      const sct_loc *loc) {
    int f = 0;
    const int known = (int)(sizeof FORMATS / sizeof *FORMATS);
    while (f < known && !sct_str_eq(format, SCT_STR(FORMATS[f].name, (int64_t)strlen(FORMATS[f].name)))) f++;
    if (f == known) bad_view("unknown format", loc);
    if (file->dtype != SCT_BYTES) bad_view("not a file", loc);
    if (n > SCT_MAX_DIMS) bad_view("too many dimensions", loc);
    int64_t size = file->shape[0];
    int64_t row = n > 0 ? dims[n - 1] : 1;
    if (row < 0 || row % FORMATS[f].numbers != 0) bad_view("a row is not made of whole blocks", loc);
    int64_t bytes = FORMATS[f].bytes;
    if (__builtin_mul_overflow(row / FORMATS[f].numbers, bytes, &bytes)) bad_view("too large", loc);
    for (int64_t i = 0; i < n - 1; i++)
        if (dims[i] < 0 || __builtin_mul_overflow(bytes, dims[i], &bytes)) bad_view("too large", loc);
    if (at < 0 || at > size || bytes > size - at) bad_view("outside of the file", loc);
    return over(file, file->offset + at, f, (int)n, dims);
}

static void touch_body(void *const *env, int64_t lo, int64_t hi) {
    const volatile unsigned char *p = (const volatile unsigned char *)env[0];
    for (int64_t i = lo; i < hi; i++) (void)p[i * 4096];
}

void sct_t_touch(sct_tensor file) {
    const int64_t n = sct_packed_bytes(file->dtype, sct_t_numel(file));
    SCT_TIME("(touch)", n);
    void *env[] = {(char *)file->st->ptr + file->offset};
    sct_par_for(touch_body, env, 0, (n + 4095) / 4096);
}

sct_str sct_t_format_name(sct_tensor t) {
    const char *name = FORMATS[t->dtype - SCT_BYTES].name;
    return SCT_STR(name, (int64_t)strlen(name));
}

/* ---- single values, little-endian like every machine this runs on ---- */

static const unsigned char *bytes_at(sct_tensor file, int64_t at, int64_t n, const sct_loc *loc) {
    if (file->dtype != SCT_BYTES || at < 0 || n < 0 || at > file->shape[0] || n > file->shape[0] - at)
        bad_view("outside of the file", loc);
    return (const unsigned char *)file->st->ptr + file->offset + at;
}

int64_t sct_t_int_at(sct_tensor file, int64_t at, int64_t size, bool sign, const sct_loc *loc) {
    if (size != 1 && size != 2 && size != 4 && size != 8) bad_view("a number has 1, 2, 4 or 8 bytes", loc);
    uint64_t v = 0;
    memcpy(&v, bytes_at(file, at, size, loc), (size_t)size);
    int unused = 64 - 8 * (int)size;
    return sign ? (int64_t)(v << unused) >> unused : (int64_t)v;
}

double sct_t_float_at(sct_tensor file, int64_t at, int64_t size, const sct_loc *loc) {
    if (size != 4 && size != 8) bad_view("a float has 4 or 8 bytes", loc);
    const unsigned char *p = bytes_at(file, at, size, loc);
    float f;
    double d;
    if (size == 8) return memcpy(&d, p, 8), d;
    return memcpy(&f, p, 4), (double)f;
}

sct_str sct_t_text_at(sct_tensor file, int64_t at, int64_t size, const sct_loc *loc) {
    return sct_str_repair((const char *)bytes_at(file, at, size, loc), size);
}

/* ---- packed numbers and f32 ---- */

int64_t sct_packed_bytes(int type, int64_t n) {
    const int f = type - SCT_BYTES;
    return n / FORMATS[f].numbers * FORMATS[f].bytes;
}

#define UNPACK 8192 /* numbers of a task: whole blocks of every format */

static void unpack_body(void *const *env, int64_t lo, int64_t hi) {
    const int type = *(const int *)env[2];
    const int64_t all = *(const int64_t *)env[3], first = lo * UNPACK, end = hi * UNPACK < all ? hi * UNPACK : all;
    sct_unpack_row(type, (const char *)env[0] + sct_packed_bytes(type, first), end - first, (float *)env[1] + first);
}

sct_tensor sct_t_unpack(sct_tensor t) {
    const unsigned char *p = (const unsigned char *)t->st->ptr + t->offset;
    if (t->dtype == SCT_PACKED_F32 && (uintptr_t)p % 4 == 0) {
        /* Nothing to convert: another view of the file. */
        struct sct_tensor_obj v = *t;
        v.dtype = SCT_F32;
        v.offset = t->offset / 4;
        sct_dup(&t->st->hdr);
        return sct_t_over(t->st, &v);
    }
    int64_t n = sct_t_numel(t);
    SCT_TIME("unpack", n);
    sct_tensor r = sct_t_new(SCT_F32, t->ndim, t->shape, SCT_CPU);
    int type = t->dtype;
    void *env[] = {(void *)(uintptr_t)p, r->st->ptr, &type, &n};
    const int64_t tasks = (n + UNPACK - 1) / UNPACK;
    if (n < 100000) unpack_body(env, 0, tasks);
    else sct_par_for(unpack_body, env, 0, tasks);
    return r;
}

/* The rows of a packed matrix at these positions, as f32. */
sct_tensor sct_t_rows(sct_tensor t, sct_tensor index, const sct_loc *loc) {
    if (t->ndim != 2 || index->ndim != 1)
        sct_shape_error("rows are picked from a matrix by a list of positions", t->shape, t->ndim, index->shape,
                        index->ndim, loc);
    const int64_t n = index->shape[0], columns = t->shape[1], shape[2] = {n, columns};
    const int64_t bytes = sct_packed_bytes(t->dtype, columns);
    sct_tensor r = sct_t_new(SCT_F32, 2, shape, SCT_CPU);
    for (int64_t i = 0; i < n; i++) {
        const int64_t k = sct_t_at_int(index, i);
        if (k < 0 || k >= t->shape[0]) sct_index_error(loc, k, t->shape[0]);
        sct_unpack_row(t->dtype, (const char *)t->st->ptr + t->offset + k * bytes, columns,
                       (float *)r->st->ptr + i * columns);
    }
    return r;
}

/* ---- a matrix turned round ---- */

int64_t sct_neurons[2];
int64_t sct_t_neurons(int64_t which) { return sct_neurons[which != 0]; }

/* The nearest f16. */
static uint16_t half_of(float v) {
    uint32_t w, base;
    memcpy(&w, &v, 4);
    const uint32_t twice = w + w, sign = w & 0x80000000u;
    uint32_t bias = twice & 0xff000000u;
    if (bias < 0x71000000u) bias = 0x71000000u;
    bias = (bias >> 1) + 0x07800000u;
    float b;
    memcpy(&b, &bias, 4);
    b += (fabsf(v) * 0x1.0p+112f) * 0x1.0p-110f;
    memcpy(&base, &b, 4);
    const uint32_t bits = (base >> 13 & 0x7c00u) + (base & 0x0fffu);
    return (uint16_t)(sign >> 16 | (twice > 0xff000000u ? 0x7e00u : bits));
}

/* 32 rows of w become one block in every row of the result. */
static void turned_body(void *const *env, int64_t lo, int64_t hi) {
    const sct_tensor w = (sct_tensor)env[0];
    unsigned char *out = (unsigned char *)env[1];
    const int type = *(const int *)env[2];
    const int64_t n = w->shape[1], bytes = sct_packed_bytes(w->dtype, n), out_bytes = sct_packed_bytes(type, w->shape[0]);
    float *rows = (float *)sct_buffer_new((size_t)(32 * n) * sizeof(float));
    for (int64_t b = lo; b < hi; b++) {
        if (type != SCT_Q8_0) { /* the same numbers in another order */
            const size_t size = type == SCT_BF16 ? 2 : 4;
            for (int64_t i = 32 * b; i < 32 * b + 32; i++)
                for (int64_t j = 0; j < n; j++)
                    memcpy(out + j * out_bytes + i * (int64_t)size,
                           (const char *)w->st->ptr + w->offset + i * bytes + j * (int64_t)size, size);
            continue;
        }
        for (int64_t i = 0; i < 32; i++)
            sct_unpack_row(w->dtype, (const char *)w->st->ptr + w->offset + (32 * b + i) * bytes, n, rows + i * n);
        for (int64_t j = 0; j < n; j++) {
            unsigned char *to = out + j * out_bytes + 34 * b;
            float top = 0;
            for (int i = 0; i < 32; i++) top = fabsf(rows[i * n + j]) > top ? fabsf(rows[i * n + j]) : top;
            const float scale = top / 127.0f, up = top > 0 ? 127.0f / top : 0.0f;
            const uint16_t h = half_of(scale);
            memcpy(to, &h, 2);
            for (int i = 0; i < 32; i++) {
                /* The largest number can become a little more than 127; what is not a number becomes 0. */
                const float v = rows[i * n + j] * up;
                to[2 + i] = (unsigned char)(int8_t)(v > 127.0f ? 127 : v < -127.0f ? -127 : v == v ? lroundf(v) : 0);
            }
        }
    }
    sct_buffer_free(rows);
}

/* A packed matrix [m, n] as [n, m], in memory: f32 and bf16 as they are, everything else in q8_0. */
sct_tensor sct_t_turned(sct_tensor w, const sct_loc *loc) {
    if (w->ndim != 2 || w->shape[0] % 32 != 0)
        sct_shape_error("only a matrix with a multiple of 32 rows can be turned round", w->shape, w->ndim, NULL, 0, loc);
    const int64_t m = w->shape[0], n = w->shape[1];
    int type = w->dtype == SCT_BF16 || w->dtype == SCT_PACKED_F32 ? w->dtype : SCT_Q8_0;
    sct_storage *st = sct_t_storage((size_t)(n * sct_packed_bytes(type, m)), SCT_CPU);
    st->ptr = sct_buffer_new(st->bytes);
    struct sct_tensor_obj t = {.dtype = type, .ndim = 2, .shape = {n, m}, .stride = {m, 1}};
    void *env[] = {w, st->ptr, &type};
    sct_par_for(turned_body, env, 0, m / 32);
    return sct_t_over(st, &t);
}
