/* sct_file.c: tensors in safetensors files (https://github.com/huggingface/safetensors), the format that
 * PyTorch models are shared in: 8 bytes with the length of a JSON header, the header, the data.
 *
 *     {"name": {"dtype": "F32", "shape": [2, 3], "data_offsets": [0, 24]}, ...}
 *
 * A file can come from anywhere: every number in the header is checked before it is used. */
#define _POSIX_C_SOURCE 200809L /* fseeko, ftello */
#define _FILE_OFFSET_BITS 64
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

/* What `sct_t_load` has open. After an error a module for Python goes on, and the file must not stay open. */
static struct {
    FILE *file;
    char *header;
} reading;

static void end_reading(void) {
    if (reading.file != NULL) fclose(reading.file);
    free(reading.header);
    reading.file = NULL;
    reading.header = NULL;
}

static SCT_NORETURN void bad_file(const char *what, sct_str path, const sct_loc *loc) {
    end_reading();
    char label[512];
    snprintf(label, sizeof label, "%s: %.*s", what, (int)(path.len < 400 ? path.len : 400), path.ptr);
    sct_panic("E0505", "cannot use this tensor file", loc, label);
}

static FILE *open_file(sct_str path, const char *mode, const sct_loc *loc) {
    if (memchr(path.ptr, 0, (size_t)path.len) != NULL) bad_file("bad path", path, loc);
    FILE *f = sct_open(path, mode);
    if (f == NULL) bad_file("cannot open", path, loc);
    return f;
}

sct_tensor sct_t_replace(sct_tensor value, sct_tensor old, const sct_loc *loc) {
    bool same = value->ndim == old->ndim;
    for (int i = 0; same && i < old->ndim; i++) same = value->shape[i] == old->shape[i];
    if (!same)
        sct_shape_error("a parameter keeps its shape", old->shape, old->ndim, value->shape, value->ndim, loc);
    return sct_t_share(value);
}

void sct_t_save(sct_str path, const sct_str *names, int64_t n, sct_tensor *tensors, int64_t count,
                const sct_loc *loc) {
    static const char *const TYPES[] = {"F32", "F64", "I32", "I64"};
    if (n != count) sct_shape_error("one name for every tensor", &n, 1, &count, 1, loc);
    sct_buf b = {NULL, 0, 0};
    int64_t at = 0;
    sct_buf_putc(&b, '{');
    for (int64_t i = 0; i < n; i++) {
        sct_tensor t = tensors[i];
        if (i > 0) sct_buf_putc(&b, ',');
        sct_buf_putc(&b, '"');
        for (int64_t k = 0; k < names[i].len; k++) {
            char c = names[i].ptr[k];
            if (c == '"' || c == '\\' || (unsigned char)c < 32) bad_file("a name has special characters", names[i], loc);
            sct_buf_putc(&b, c);
        }
        sct_buf_puts(&b, "\":{\"dtype\":\"");
        sct_buf_puts(&b, TYPES[t->dtype]);
        sct_buf_puts(&b, "\",\"shape\":[");
        for (int d = 0; d < t->ndim; d++) {
            if (d > 0) sct_buf_putc(&b, ',');
            sct_buf_i64(&b, t->shape[d]);
        }
        sct_buf_puts(&b, "],\"data_offsets\":[");
        sct_buf_i64(&b, at);
        sct_buf_putc(&b, ',');
        at += sct_t_numel(t) * (int64_t)sct_dtype_size(t->dtype);
        sct_buf_i64(&b, at);
        sct_buf_puts(&b, "]}");
    }
    sct_buf_putc(&b, '}');
    while (b.len % 8 != 0) sct_buf_putc(&b, ' ');
    FILE *f = open_file(path, "wb", loc);
    uint64_t size = (uint64_t)b.len; /* little-endian, like every machine this runs on */
    bool ok = fwrite(&size, 8, 1, f) == 1 && fwrite(b.data, 1, (size_t)b.len, f) == (size_t)b.len;
    free(b.data);
    for (int64_t i = 0; ok && i < n; i++) {
        sct_tensor c = sct_t_copy(tensors[i]), t = sct_t_to(c, SCT_CPU, loc);
        size_t items = (size_t)sct_t_numel(t);
        ok = fwrite(sct_t_data(t), sct_dtype_size(t->dtype), items, f) == items;
        sct_drop(&t->hdr);
        sct_drop(&c->hdr);
    }
    if (fclose(f) != 0 || !ok) bad_file("cannot write", path, loc);
}

/* ---- reading: just enough JSON for the header ---- */

typedef struct reader {
    const char *p, *end;
    bool bad;
} reader;

static void blanks(reader *r) {
    while (r->p < r->end && (*r->p == ' ' || *r->p == '\n' || *r->p == '\t' || *r->p == '\r')) r->p++;
}

static bool eat(reader *r, char c) {
    blanks(r);
    if (r->p < r->end && *r->p == c) {
        r->p++;
        return true;
    }
    return false;
}

static void need(reader *r, char c) {
    if (!eat(r, c)) r->bad = true;
}

/* A string without its quotes. Escapes stay as they are: names with escapes are simply not found. */
static sct_str text(reader *r) {
    need(r, '"');
    const char *start = r->p;
    while (r->p < r->end && *r->p != '"') r->p += *r->p == '\\' ? 2 : 1;
    if (r->p >= r->end) {
        r->bad = true;
        r->p = r->end;
        return SCT_STR("", 0);
    }
    return SCT_STR(start, r->p++ - start);
}

static int64_t number(reader *r) {
    blanks(r);
    int64_t v = 0;
    if (r->p >= r->end || *r->p < '0' || *r->p > '9') r->bad = true;
    while (r->p < r->end && *r->p >= '0' && *r->p <= '9') {
        if (v > INT64_MAX / 16) r->bad = true;
        else v = v * 10 + (*r->p - '0');
        r->p++;
    }
    return v;
}

/* Skip any value (the metadata, and keys this reader does not know). */
static void skip(reader *r) {
    int depth = 0;
    do {
        blanks(r);
        if (r->p >= r->end) {
            r->bad = true;
            return;
        }
        char c = *r->p;
        if (c == '"') {
            text(r);
        } else {
            if (c == '{' || c == '[') depth++;
            if (c == '}' || c == ']') depth--;
            r->p++;
        }
        blanks(r);
    } while (depth > 0 || (r->p < r->end && *r->p != ',' && *r->p != '}' && *r->p != ']'));
}

typedef struct entry {
    sct_str dtype;
    int ndim;
    int64_t shape[SCT_MAX_DIMS], from, to;
} entry;

static entry read_entry(reader *r) {
    entry e = {.dtype = SCT_STR("", 0)};
    need(r, '{');
    do {
        sct_str key = text(r);
        need(r, ':');
        if (sct_str_eq(key, SCT_STR("dtype", 5))) {
            e.dtype = text(r);
        } else if (sct_str_eq(key, SCT_STR("shape", 5))) {
            need(r, '[');
            if (!eat(r, ']')) {
                do {
                    int64_t size = number(r);
                    if (e.ndim == SCT_MAX_DIMS) r->bad = true;
                    else e.shape[e.ndim++] = size;
                } while (!r->bad && eat(r, ','));
                need(r, ']');
            }
        } else if (sct_str_eq(key, SCT_STR("data_offsets", 12))) {
            need(r, '[');
            e.from = number(r);
            need(r, ',');
            e.to = number(r);
            need(r, ']');
        } else {
            skip(r);
        }
    } while (!r->bad && eat(r, ','));
    need(r, '}');
    return e;
}

/* The data of `e`, as f32. */
static sct_tensor read_tensor(FILE *f, int64_t base, int64_t size, const entry *e, sct_str path,
                              const sct_loc *loc) {
    static const struct {
        const char *name;
        int dtype, bytes;
    } KNOWN[] = {{"F32", SCT_F32, 4}, {"F64", SCT_F64, 8}, {"I32", SCT_I32, 4}, {"I64", SCT_I64, 8},
                 {"BF16", -1, 2}, {"U8", -2, 1}};
    int k = 0;
    while (k < 6 && !sct_str_eq(e->dtype, SCT_STR(KNOWN[k].name, (int64_t)strlen(KNOWN[k].name)))) k++;
    if (k == 6) bad_file("a tensor has a dtype that is not supported", path, loc);
    int64_t items = 1;
    for (int i = 0; i < e->ndim; i++) {
        if (e->shape[i] != 0 && items > size / e->shape[i]) bad_file("a shape is larger than the file", path, loc);
        items *= e->shape[i];
    }
    if (e->from < 0 || e->to > size || e->to - e->from != items * KNOWN[k].bytes)
        bad_file("a tensor does not fit its place", path, loc);
#ifdef _WIN32
    int moved = _fseeki64(f, base + e->from, SEEK_SET);
#else
    int moved = fseeko(f, base + e->from, SEEK_SET);
#endif
    sct_tensor raw = sct_t_new(KNOWN[k].dtype < 0 ? SCT_F32 : KNOWN[k].dtype, e->ndim, e->shape, SCT_CPU);
    size_t bytes = (size_t)(e->to - e->from);
    if (moved != 0 || fread(raw->st->ptr, 1, bytes, f) != bytes) bad_file("cannot read", path, loc);
    float *out = (float *)raw->st->ptr;
    if (KNOWN[k].bytes == 2) {
        /* bfloat16 is the upper half of a float: widen from the end, in place. */
        const uint16_t *half = (const uint16_t *)raw->st->ptr;
        for (int64_t i = items - 1; i >= 0; i--) {
            uint32_t bits = (uint32_t)half[i] << 16;
            memcpy(&out[i], &bits, 4);
        }
    } else if (KNOWN[k].bytes == 1) {
        const uint8_t *byte = (const uint8_t *)raw->st->ptr;
        for (int64_t i = items - 1; i >= 0; i--) out[i] = byte[i];
    }
    sct_tensor r = sct_t_cast(raw, SCT_F32);
    sct_drop(&raw->hdr);
    return r;
}

void sct_t_load(sct_str path, const sct_str *names, int64_t n, sct_tensor *out, const sct_loc *loc) {
    for (int64_t i = 0; i < n; i++) out[i] = NULL; /* an error can end this at every point */
    FILE *f = reading.file = open_file(path, "rb", loc);
    uint64_t length = 0;
#ifdef _WIN32
    _fseeki64(f, 0, SEEK_END);
    int64_t size = _ftelli64(f);
#else
    fseeko(f, 0, SEEK_END);
    int64_t size = (int64_t)ftello(f);
#endif
    rewind(f);
    if (size < 8 || fread(&length, 8, 1, f) != 1 || length > (uint64_t)(size - 8) || length > 100000000)
        bad_file("not a safetensors file", path, loc);
    char *header = reading.header = (char *)sct_xrealloc(NULL, (size_t)length + 1);
    if (fread(header, 1, (size_t)length, f) != (size_t)length) bad_file("cannot read", path, loc);
    reader r = {header, header + length, false};
    int64_t base = 8 + (int64_t)length;
    need(&r, '{');
    if (!eat(&r, '}')) {
        do {
            sct_str name = text(&r);
            need(&r, ':');
            int64_t i = 0;
            while (i < n && !sct_str_eq(name, names[i])) i++;
            if (i == n) {
                skip(&r);
                continue;
            }
            entry e = read_entry(&r);
            if (r.bad) break;
            if (out[i] != NULL) bad_file("a name occurs twice", path, loc);
            out[i] = read_tensor(f, base, size - base, &e, path, loc);
        } while (!r.bad && eat(&r, ','));
        need(&r, '}');
    }
    if (r.bad) bad_file("the header is damaged", path, loc);
    end_reading();
    for (int64_t i = 0; i < n; i++)
        if (out[i] == NULL) {
            char what[256];
            snprintf(what, sizeof what, "there is no tensor `%.*s` in", (int)(names[i].len < 200 ? names[i].len : 200),
                     names[i].ptr);
            bad_file(what, path, loc);
        }
}
