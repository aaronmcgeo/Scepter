/* sct_map.c: packed tensors, `Tensor[packed, ...]`: numbers as they are stored in a model file (docs/quantization.md).
 *
 * A file is mapped into memory, not read: the system loads a page when somebody looks at it, and may drop it again.
 * The file itself is a packed tensor of bytes, and every weight in it is a view of that tensor. So the file is unmapped
 * when the last view is gone, like any other buffer.
 *
 * A file can come from anywhere. The readers in stdlib/orb/io check what they read; the functions here check again
 * and stop the program before anything outside of the file is touched. */
#define _POSIX_C_SOURCE 200809L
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

/* ---- to f32: the plain code that every fast kernel is compared with ---- */

static float half(const unsigned char *p) {
    uint16_t h;
    memcpy(&h, p, 2);
    uint32_t sign = (uint32_t)(h & 0x8000) << 16, exponent = (h >> 10) & 31, fraction = h & 1023;
    if (exponent == 0) { /* zero, and numbers below 2^-14 */
        float f = (float)fraction * 0x1p-24f;
        return sign ? -f : f;
    }
    uint32_t bits = sign | (exponent == 31 ? 255u << 23 : (exponent + 112) << 23) | fraction << 13;
    float f;
    memcpy(&f, &bits, 4);
    return f;
}

static void unpack_q8_0(const unsigned char *b, float *out) {
    float d = half(b);
    for (int i = 0; i < 32; i++) out[i] = (float)(int8_t)b[2 + i] * d;
}

static void unpack_q4_0(const unsigned char *b, float *out) {
    float d = half(b);
    for (int i = 0; i < 16; i++) {
        out[i] = (float)((b[2 + i] & 15) - 8) * d;
        out[i + 16] = (float)((b[2 + i] >> 4) - 8) * d;
    }
}

/* Like q4_0, but from a minimum instead of around 0. */
static void unpack_q4_1(const unsigned char *b, float *out) {
    float d = half(b), min = half(b + 2);
    for (int i = 0; i < 16; i++) {
        out[i] = (float)(b[4 + i] & 15) * d + min;
        out[i + 16] = (float)(b[4 + i] >> 4) * d + min;
    }
}

/* The fifth bits of all 32 numbers come first, in 4 bytes. q5_0 is around 0, q5_1 has a minimum. */
static void unpack_q5(const unsigned char *b, float *out, bool minimum) {
    float d = half(b), min = minimum ? half(b + 2) : -16 * d;
    const unsigned char *high = b + (minimum ? 4 : 2), *q = high + 4;
    for (int i = 0; i < 32; i++) {
        int low = i < 16 ? q[i] & 15 : q[i - 16] >> 4;
        out[i] = (float)(low | ((high[i / 8] >> (i % 8)) & 1) << 4) * d + min;
    }
}

/* 256 numbers: a scale and a minimum in f16, 8 scales and 8 minima of 6 bits in 12 bytes, 128 bytes of numbers. */
static void unpack_q4_k(const unsigned char *b, float *out) {
    float d = half(b), dmin = half(b + 2);
    const unsigned char *s = b + 4, *q = b + 16;
    for (int j = 0; j < 8; j++) {
        int k = j & 3;
        int scale = j < 4 ? s[k] & 63 : (s[k + 8] & 15) | ((s[k] >> 2) & 48);
        int min = j < 4 ? s[k + 4] & 63 : (s[k + 8] >> 4) | ((s[k + 4] >> 2) & 48);
        /* 64 numbers share 32 bytes: the first 32 are the lower halves, the next 32 the upper ones. */
        const unsigned char *from = q + j / 2 * 32;
        float a = d * (float)scale, m = dmin * (float)min;
        for (int i = 0; i < 32; i++) out[32 * j + i] = a * (float)(j & 1 ? from[i] >> 4 : from[i] & 15) - m;
    }
}

/* 256 numbers: the lower 4 bits of each, the upper 2, 16 scales of 8 bits, one scale in f16. */
static void unpack_q6_k(const unsigned char *b, float *out) {
    const unsigned char *low = b, *high = b + 128;
    float d = half(b + 208);
    for (int i = 0; i < 256; i++) {
        /* In each group of 128, byte i of `low` holds numbers i and i + 64; byte i of `high` holds four. */
        int group = i / 128, at = i % 128;
        int l = low[group * 64 + at % 64], h = high[group * 32 + at % 32];
        int v = (at < 64 ? l & 15 : l >> 4) | ((h >> (at / 32 * 2)) & 3) << 4;
        out[i] = d * (float)(int8_t)b[192 + i / 16] * (float)(v - 32);
    }
}

void sct_unpack_row(int type, const void *from, int64_t n, float *out) {
    const unsigned char *p = (const unsigned char *)from;
    const int f = type - SCT_BYTES;
    if (type == SCT_BF16) { /* the upper half of an f32; what models are published in */
        for (int64_t i = 0; i < n; i++) {
            uint16_t h;
            memcpy(&h, p + 2 * i, 2);
            const uint32_t bits = (uint32_t)h << 16;
            memcpy(out + i, &bits, 4);
        }
        return;
    }
    if (type == SCT_PACKED_F32) {
        memcpy(out, p, (size_t)n * 4);
        return;
    }
    for (int64_t i = 0; i < n; i += FORMATS[f].numbers, p += FORMATS[f].bytes, out += FORMATS[f].numbers) {
        switch (type) {
        case SCT_BYTES: *out = (float)*p; break;
        case SCT_F16: *out = half(p); break;
        case SCT_Q8_0: unpack_q8_0(p, out); break;
        case SCT_Q4_0: unpack_q4_0(p, out); break;
        case SCT_Q4_K: unpack_q4_k(p, out); break;
        case SCT_Q4_1: unpack_q4_1(p, out); break;
        case SCT_Q5_0: unpack_q5(p, out, false); break;
        case SCT_Q5_1: unpack_q5(p, out, true); break;
        default: unpack_q6_k(p, out);
        }
    }
}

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
