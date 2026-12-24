/* sct_quant.c: products with quantized weights, in whole numbers (docs/quantization.md).
 *
 * A row of activations becomes whole numbers of 8 bits too, 32 of them with one scale: x = s * q. Then the product of 32
 * numbers is a sum of products of small whole numbers, and only that sum is scaled. Weights are read as they are in
 * the file, once, so that the memory is the limit and not the arithmetic.
 *
 * Eight blocks are done together: their sums are folded into one vector and scaled at once. One conversion and one
 * multiplication for 256 weights, not for 32, is what makes this faster than reading from memory. */
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

/* ---- activations ---- */

size_t sct_row8_bytes(int64_t k) {
    /* the numbers three times, and for each block a scale and a sum; room for 8 blocks more */
    const int64_t blocks = (k / 32 + 15) / 8 * 8;
    return (size_t)(blocks * (3 * 32 + 4 + 4));
}

static sct_row8 row8_in(void *room, int64_t k) {
    const int64_t blocks = (k / 32 + 15) / 8 * 8;
    char *p = (char *)room;
    return (sct_row8){(int8_t *)p, (uint8_t *)(p + 32 * blocks), (uint8_t *)(p + 64 * blocks),
                      (float *)(void *)(p + 96 * blocks), (float *)(void *)(p + 100 * blocks)};
}

#if defined(__AVX2__)
#include <immintrin.h>
sct_row8 sct_row8_make(const float *restrict x, int64_t k, void *room) {
    sct_row8 r = row8_in(room, k);
    const int64_t n = k / 32, all = (n + 15) / 8 * 8;
    const __m256 sign = _mm256_set1_ps(-0.0f);
    const __m256i order = _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7), ones8 = _mm256_set1_epi8(1), ones = _mm256_set1_epi16(1);
    for (int64_t b = 0; b < n; b++, x += 32) {
        __m256 v[4], top = _mm256_setzero_ps(), odd = _mm256_setzero_ps();
        for (int i = 0; i < 4; i++) {
            v[i] = _mm256_loadu_ps(x + 8 * i);
            top = _mm256_max_ps(top, _mm256_andnot_ps(sign, v[i]));
            odd = _mm256_or_ps(odd, _mm256_cmp_ps(v[i], v[i], _CMP_UNORD_Q));
        }
        __m128 t = _mm_max_ps(_mm256_castps256_ps128(top), _mm256_extractf128_ps(top, 1));
        t = _mm_max_ps(t, _mm_movehl_ps(t, t));
        const float most = _mm_cvtss_f32(_mm_max_ss(t, _mm_movehdup_ps(t)));
        const bool finite = _mm256_testz_ps(odd, odd) && most <= 3e38f, fine = finite && most >= 1e-30f;
        /* Infinity, and what is not a number, cannot be a whole number: such a block makes the result not a number. */
        const __m256 up = _mm256_set1_ps(fine ? 127.0f / most : 0.0f);
        __m256i w[4];
        for (int i = 0; i < 4; i++) w[i] = fine ? _mm256_cvtps_epi32(_mm256_mul_ps(v[i], up)) : _mm256_setzero_si256();
        const __m256i q = _mm256_permutevar8x32_epi32(
            _mm256_packs_epi16(_mm256_packs_epi32(w[0], w[1]), _mm256_packs_epi32(w[2], w[3])), order);
        _mm256_storeu_si256((__m256i *)(r.q + 32 * b), q);
        _mm256_storeu_si256((__m256i *)(r.a + 32 * b), _mm256_abs_epi8(q));
        _mm256_storeu_si256((__m256i *)(r.u + 32 * b), _mm256_add_epi8(q, _mm256_set1_epi8((char)128)));
        const __m256i s4 = _mm256_madd_epi16(_mm256_maddubs_epi16(ones8, q), ones);
        __m128i s2 = _mm_add_epi32(_mm256_castsi256_si128(s4), _mm256_extracti128_si256(s4, 1));
        s2 = _mm_add_epi32(s2, _mm_shuffle_epi32(s2, 0x4e));
        const int32_t sum = _mm_cvtsi128_si32(_mm_add_epi32(s2, _mm_shuffle_epi32(s2, 0xb1)));
        r.s[b] = !finite ? NAN : fine ? most / 127.0f : 0.0f;
        r.sum[b] = r.s[b] * (float)sum;
    }
    for (int64_t b = n; b < all; b++) r.s[b] = r.sum[b] = 0;
    return r;
}
#else
sct_row8 sct_row8_make(const float *restrict x, int64_t k, void *room) {
    sct_row8 r = row8_in(room, k);
    memset(room, 0, sct_row8_bytes(k));
    for (int64_t b = 0; b < k / 32; b++, x += 32) {
        int8_t *restrict q = r.q + 32 * b;
        uint8_t *restrict a = r.a + 32 * b, *restrict u = r.u + 32 * b;
        float top = 0;
        int32_t sum = 0;
        for (int i = 0; i < 32; i++) top = fabsf(x[i]) > top ? fabsf(x[i]) : top;
        /* Infinity, and what is not a number, cannot be a whole number: such a block makes the result not a number. */
        const bool fine = top <= 3e38f && top >= 1e-30f;
        const float up = fine ? 127.0f / top : 0.0f;
        bool nan = false;
        for (int i = 0; i < 32; i++) {
            nan |= x[i] != x[i];
            const float v = x[i] == x[i] ? x[i] * up : 0.0f;
            const int32_t n = (int32_t)(v + (v < 0 ? -0.5f : 0.5f));
            q[i] = (int8_t)n;
            a[i] = (uint8_t)(n < 0 ? -n : n);
            u[i] = (uint8_t)(n + 128);
            sum += n;
        }
        r.s[b] = nan || top > 3e38f ? NAN : fine ? top / 127.0f : 0.0f;
        r.sum[b] = r.s[b] * (float)sum;
    }
    return r;
}
#endif

/* ---- the plain way: what the fast one is compared with ---- */

float sct_dot8_plain(int type, const void *row, int64_t k, const sct_row8 *x) {
    double all = 0;
    float w[256];
    for (int64_t at = 0; at < k; at += 256) {
        const int64_t n = k - at < 256 ? k - at : 256;
        sct_unpack_row(type, (const char *)row + sct_packed_bytes(type, at), n, w);
        for (int64_t i = 0; i < n; i++) all += (double)w[i] * (double)x->s[(at + i) / 32] * x->q[at + i];
    }
    return (float)all;
}

/* ---- the fast way ---- */

#if defined(__AVX2__) && defined(__FMA__) && defined(__F16C__)
#define INLINE static inline __attribute__((always_inline))
#define AHEAD 1024

/* Four neighbouring products added up, eight times: u without a sign, s with one. */
INLINE __m256i products(__m256i u, __m256i s) {
#if defined(__AVXVNNI__)
    return _mm256_dpbusd_avx_epi32(_mm256_setzero_si256(), u, s);
#elif defined(__AVX512VNNI__) && defined(__AVX512VL__)
    return _mm256_dpbusd_epi32(_mm256_setzero_si256(), u, s);
#else
    /* Two products fit 16 bits: 2 * 127 * 128 < 32768. */
    return _mm256_madd_epi16(_mm256_maddubs_epi16(u, s), _mm256_set1_epi16(1));
#endif
}

INLINE __m256i bytes32(const void *p) { return _mm256_loadu_si256((const __m256i *)p); }

/* Weights with a sign: it goes over to the other side, which then has none. */
INLINE __m256i signed_products(const sct_row8 *x, int64_t b, __m256i w) {
    return products(bytes32(x->a + 32 * b), _mm256_sign_epi8(w, bytes32(x->q + 32 * b)));
}

/* 16 bytes with two numbers of 4 bits each: the lower halves come first. */
INLINE __m256i halves(const unsigned char *p) {
    const __m128i v = _mm_loadu_si128((const __m128i *)p);
    return _mm256_and_si256(_mm256_set_m128i(_mm_srli_epi16(v, 4), v), _mm256_set1_epi8(15));
}

/* 32 bits as 32 bytes: all ones where the bit is set. */
INLINE __m256i spread(const unsigned char *p) {
    int32_t bits;
    memcpy(&bits, p, 4);
    const __m256i at = _mm256_set_epi64x(0x0303030303030303, 0x0202020202020202, 0x0101010101010101, 0);
    const __m256i mask = _mm256_set1_epi64x((long long)0x8040201008040201);
    const __m256i v = _mm256_shuffle_epi8(_mm256_set1_epi32(bits), at);
    return _mm256_cmpeq_epi8(_mm256_and_si256(v, mask), mask);
}

INLINE float total(__m256 v) {
    __m128 a = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps(v, 1));
    a = _mm_add_ps(a, _mm_movehl_ps(a, a));
    return _mm_cvtss_f32(_mm_add_ss(a, _mm_movehdup_ps(a)));
}

/* The eight lanes of each of s[0..8] added up: one number for each. */
INLINE __m256i fold(const __m256i *s) {
    const __m256i a = _mm256_hadd_epi32(_mm256_hadd_epi32(s[0], s[1]), _mm256_hadd_epi32(s[2], s[3]));
    const __m256i b = _mm256_hadd_epi32(_mm256_hadd_epi32(s[4], s[5]), _mm256_hadd_epi32(s[6], s[7]));
    return _mm256_add_epi32(_mm256_permute2x128_si256(a, b, 0x20), _mm256_permute2x128_si256(a, b, 0x31));
}

/* `count` numbers in f16 that are `apart` bytes apart; zeros behind them. */
INLINE __m256 scales(const unsigned char *p, int64_t apart, int count) {
    uint16_t h[8] = {0};
    for (int i = 0; i < count; i++) memcpy(&h[i], p + i * apart, 2);
    return _mm256_cvtph_ps(_mm_loadu_si128((const __m128i *)h));
}

/* Blocks b .. b + count (at most 8) of a format with blocks of 32 numbers, at p. */
INLINE __m256 blocks32(int type, int64_t size, const unsigned char *p, const sct_row8 *x, int64_t b, int count,
                       __m256 sum) {
    __m256i s[8];
    for (int i = 0; i < 8; i++) {
        if (i >= count) {
            s[i] = _mm256_setzero_si256();
            continue;
        }
        const unsigned char *q = p + i * size;
        const __m256i v = bytes32(x->q + 32 * (b + i));
        if (type == SCT_Q8_0) s[i] = signed_products(x, b + i, bytes32(q + 2));
        else if (type == SCT_Q4_0) s[i] = signed_products(x, b + i, _mm256_sub_epi8(halves(q + 2), _mm256_set1_epi8(8)));
        else if (type == SCT_Q5_0) /* minus 16 where the fifth bit is not set */
            s[i] = signed_products(x, b + i, _mm256_or_si256(halves(q + 6), _mm256_andnot_si256(spread(q + 2), _mm256_set1_epi8((char)0xf0))));
        else if (type == SCT_Q4_1) s[i] = products(halves(q + 4), v);
        else s[i] = products(_mm256_or_si256(halves(q + 8), _mm256_and_si256(spread(q + 4), _mm256_set1_epi8(16))), v);
    }
    const __m256 d = _mm256_mul_ps(scales(p, size, count), _mm256_loadu_ps(x->s + b));
    sum = _mm256_fmadd_ps(_mm256_cvtepi32_ps(fold(s)), d, sum);
    if (type == SCT_Q4_1 || type == SCT_Q5_1) sum = _mm256_fmadd_ps(scales(p + 2, size, count), _mm256_loadu_ps(x->sum + b), sum);
    return sum;
}

INLINE float row32(int type, int64_t size, const unsigned char *p, int64_t k, const sct_row8 *x) {
    __m256 sum = _mm256_setzero_ps();
    const int64_t n = k / 32;
    int64_t b = 0;
    for (; b + 8 <= n; b += 8) {
        for (int64_t i = 0; i < 8 * size; i += 64) _mm_prefetch((const char *)(p + b * size + AHEAD + i), _MM_HINT_T0);
        sum = blocks32(type, size, p + b * size, x, b, 8, sum);
    }
    if (b < n) sum = blocks32(type, size, p + b * size, x, b, (int)(n - b), sum);
    return total(sum);
}

/* 256 numbers: d and dmin in f16, 8 scales and 8 minima of 6 bits in 12 bytes, 128 bytes of numbers. */
INLINE float row_q4_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    __m256 sum = _mm256_setzero_ps();
    const __m256i low = _mm256_set1_epi8(15);
    for (int64_t b = 0; b < k / 32; b += 8, p += 144) {
        for (int i = 0; i < 144; i += 64) _mm_prefetch((const char *)(p + AHEAD + i), _MM_HINT_T0);
        uint32_t u[3], six = 0x3f3f3f3f, four = 0x0f0f0f0f, two = 0x30303030;
        memcpy(u, p + 4, 12);
        const uint32_t scale[2] = {u[0] & six, (u[2] & four) | (u[0] >> 2 & two)};
        const uint32_t min[2] = {u[1] & six, (u[2] >> 4 & four) | (u[1] >> 2 & two)};
        __m256i s[8];
        for (int i = 0; i < 4; i++) {
            const __m256i v = bytes32(p + 16 + 32 * i);
            s[2 * i] = products(_mm256_and_si256(v, low), bytes32(x->q + 32 * (b + 2 * i)));
            s[2 * i + 1] = products(_mm256_and_si256(_mm256_srli_epi16(v, 4), low), bytes32(x->q + 32 * (b + 2 * i + 1)));
        }
        const __m256 d = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p)));
        const __m256 m = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p + 2)));
        const __m256 ds = _mm256_mul_ps(d, _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_loadl_epi64((const __m128i *)scale))));
        const __m256 ms = _mm256_mul_ps(m, _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_loadl_epi64((const __m128i *)min))));
        sum = _mm256_fmadd_ps(_mm256_cvtepi32_ps(fold(s)), _mm256_mul_ps(ds, _mm256_loadu_ps(x->s + b)), sum);
        sum = _mm256_fnmadd_ps(ms, _mm256_loadu_ps(x->sum + b), sum);
    }
    return total(sum);
}

/* 256 numbers: 128 bytes with the lower 4 bits, 64 with the upper 2, a scale of 8 bits for every 16, d in f16. */
INLINE float row_q6_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    __m256 sum = _mm256_setzero_ps();
    const __m256i low = _mm256_set1_epi8(15), two = _mm256_set1_epi8(0x30), middle = _mm256_set1_epi8(32);
    /* The first 16 numbers of a block are in the lower half of a vector, the others in the upper half. */
    const __m128i order = _mm_setr_epi8(0, 2, 4, 6, 1, 3, 5, 7, 8, 10, 12, 14, 9, 11, 13, 15);
    for (int64_t b = 0; b < k / 32; b += 8, p += 210) {
        for (int i = 0; i < 210; i += 64) _mm_prefetch((const char *)(p + AHEAD + i), _MM_HINT_T0);
        const __m128i scale = _mm_shuffle_epi8(_mm_loadu_si128((const __m128i *)(p + 192)), order);
        const __m256 d = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p + 208)));
        for (int g = 0; g < 2; g++) {
            const __m256i a = bytes32(p + 64 * g), c = bytes32(p + 64 * g + 32), h = bytes32(p + 128 + 32 * g);
            const __m256i w[4] = {
                _mm256_or_si256(_mm256_and_si256(a, low), _mm256_and_si256(_mm256_slli_epi16(h, 4), two)),
                _mm256_or_si256(_mm256_and_si256(c, low), _mm256_and_si256(_mm256_slli_epi16(h, 2), two)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(a, 4), low), _mm256_and_si256(h, two)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(c, 4), low), _mm256_and_si256(_mm256_srli_epi16(h, 2), two)),
            };
            __m256i s[4];
            for (int i = 0; i < 4; i++) s[i] = signed_products(x, b + 4 * g + i, _mm256_sub_epi8(w[i], middle));
            const __m256i sums = _mm256_hadd_epi32(_mm256_hadd_epi32(s[0], s[1]), _mm256_hadd_epi32(s[2], s[3]));
            const __m256 of = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(g == 0 ? scale : _mm_srli_si128(scale, 8)));
            const __m256 xs = _mm256_broadcast_ps((const __m128 *)(const void *)(x->s + b + 4 * g));
            sum = _mm256_fmadd_ps(_mm256_cvtepi32_ps(sums), _mm256_mul_ps(_mm256_mul_ps(d, of), xs), sum);
        }
    }
    return total(sum);
}

bool sct_dot8_known(int type) { return type >= SCT_Q8_0 && type <= SCT_Q5_1; }

float sct_dot8(int type, const void *row, int64_t k, const sct_row8 *x) {
    const unsigned char *p = (const unsigned char *)row;
    switch (type) {
    case SCT_Q8_0: return row32(SCT_Q8_0, 34, p, k, x);
    case SCT_Q4_0: return row32(SCT_Q4_0, 18, p, k, x);
    case SCT_Q5_0: return row32(SCT_Q5_0, 22, p, k, x);
    case SCT_Q4_1: return row32(SCT_Q4_1, 20, p, k, x);
    case SCT_Q5_1: return row32(SCT_Q5_1, 24, p, k, x);
    case SCT_Q4_K: return row_q4_k(p, k, x);
    default: return row_q6_k(p, k, x);
    }
}

/* ---- many rows of x: a product of matrices ----
 *
 * 16 rows of weights are laid side by side: 4 numbers of the first row, 4 of the second, and so on. One instruction then
 * multiplies 4 numbers of x with 4 numbers of each of 8 rows and adds up, and nothing has to be folded afterwards.
 * The instruction wants one side without a sign: x + 128, and what that adds is taken away again. It has to add
 * four products without overflow, which only the VNNI instructions do. */
#if defined(__AVXVNNI__) || (defined(__AVX512VNNI__) && defined(__AVX512VL__))
#define TILES 1
#if defined(__AVXVNNI__)
#define ADD_PRODUCTS(to, u, s) _mm256_dpbusd_avx_epi32(to, u, s)
#else
#define ADD_PRODUCTS(to, u, s) _mm256_dpbusd_epi32(to, u, s)
#endif

/* What 32 columns of 16 rows become. A scale belongs to 32 numbers of a row, or to 16 (Q6_K). */
typedef struct tile {
    float scale[2][16];
    int32_t start[2][16]; /* takes away what the 128 adds */
    float min[16];
    int8_t w[8][16][4];
} tile;

size_t sct_strip8_bytes(int64_t k) { return (size_t)(k / 32) * sizeof(tile); }

static bool halves_scaled(int type) { return type == SCT_Q6_K; }
static bool has_min(int type) { return type == SCT_Q4_K || type == SCT_Q4_1 || type == SCT_Q5_1; }

INLINE float f16(const unsigned char *p) { return _mm_cvtss_f32(_mm_cvtph_ps(_mm_loadu_si16(p))); }

/* Block b of a row as whole numbers with a sign; its scales and its minimum go into place r of the tile. */
INLINE __m256i block_of(int type, const unsigned char *row, int64_t b, tile *t, int r) {
    const __m256i low = _mm256_set1_epi8(15);
    if (type == SCT_Q4_K) {
        const unsigned char *p = row + b / 8 * 144, *s = p + 4;
        const int j = (int)(b % 8), i = j & 3;
        const int scale = j < 4 ? s[i] & 63 : (s[i + 8] & 15) | ((s[i] >> 2) & 48);
        const int min = j < 4 ? s[i + 4] & 63 : (s[i + 8] >> 4) | ((s[i + 4] >> 2) & 48);
        t->scale[0][r] = f16(p) * (float)scale;
        t->min[r] = -f16(p + 2) * (float)min;
        const __m256i v = bytes32(p + 16 + 32 * (j / 2));
        return _mm256_and_si256(j & 1 ? _mm256_srli_epi16(v, 4) : v, low);
    }
    if (type == SCT_Q6_K) {
        const unsigned char *p = row + b / 8 * 210;
        const int j = (int)(b % 8), g = j / 4, i = j % 4;
        const float d = f16(p + 208);
        t->scale[0][r] = d * (float)(int8_t)p[192 + 2 * j];
        t->scale[1][r] = d * (float)(int8_t)p[193 + 2 * j];
        __m256i v = bytes32(p + 64 * g + 32 * (i & 1)), h = bytes32(p + 128 + 32 * g);
        if (i >= 2) v = _mm256_srli_epi16(v, 4);
        h = i == 0 ? _mm256_slli_epi16(h, 4) : i == 1 ? _mm256_slli_epi16(h, 2) : i == 2 ? h : _mm256_srli_epi16(h, 2);
        v = _mm256_or_si256(_mm256_and_si256(v, low), _mm256_and_si256(h, _mm256_set1_epi8(0x30)));
        return _mm256_sub_epi8(v, _mm256_set1_epi8(32));
    }
    const int64_t size = sct_packed_bytes(type, 32);
    const unsigned char *p = row + b * size;
    t->scale[0][r] = f16(p);
    if (type == SCT_Q8_0) return bytes32(p + 2);
    if (type == SCT_Q4_0) return _mm256_sub_epi8(halves(p + 2), _mm256_set1_epi8(8));
    if (type == SCT_Q5_0) return _mm256_or_si256(halves(p + 6), _mm256_andnot_si256(spread(p + 2), _mm256_set1_epi8((char)0xf0)));
    t->min[r] = f16(p + 2);
    if (type == SCT_Q4_1) return halves(p + 4);
    return _mm256_or_si256(halves(p + 8), _mm256_and_si256(spread(p + 4), _mm256_set1_epi8(16)));
}

/* 8 rows of 8 pieces of 4 bytes: piece i of every row next to each other. */
INLINE void turn(__m256i *r) {
    __m256i a[8], b[8];
    for (int i = 0; i < 4; i++) {
        a[2 * i] = _mm256_unpacklo_epi32(r[2 * i], r[2 * i + 1]);
        a[2 * i + 1] = _mm256_unpackhi_epi32(r[2 * i], r[2 * i + 1]);
    }
    for (int i = 0; i < 2; i++) {
        b[4 * i] = _mm256_unpacklo_epi64(a[4 * i], a[4 * i + 2]);
        b[4 * i + 1] = _mm256_unpackhi_epi64(a[4 * i], a[4 * i + 2]);
        b[4 * i + 2] = _mm256_unpacklo_epi64(a[4 * i + 1], a[4 * i + 3]);
        b[4 * i + 3] = _mm256_unpackhi_epi64(a[4 * i + 1], a[4 * i + 3]);
    }
    for (int i = 0; i < 4; i++) {
        r[i] = _mm256_permute2x128_si256(b[i], b[i + 4], 0x20);
        r[i + 4] = _mm256_permute2x128_si256(b[i], b[i + 4], 0x31);
    }
}

INLINE void strip_of(int type, const unsigned char *w, int64_t bytes, int rows, int64_t k, tile *t) {
    const int64_t step = sct_packed_bytes(type, 256) / 8;
    for (int64_t b = 0; b < k / 32; b++, t++) {
        memset(t, 0, offsetof(tile, w));
        for (int half = 0; half < 2; half++) {
            __m256i r[8], sum[2] = {_mm256_setzero_si256(), _mm256_setzero_si256()};
            for (int i = 0; i < 8; i++) {
                const int at = 8 * half + i;
                const unsigned char *row = w + at * bytes;
                if (at < rows) {
                    _mm_prefetch((const char *)(row + b * step + 320), _MM_HINT_T0);
                    r[i] = block_of(type, row, b, t, at);
                } else {
                    r[i] = _mm256_setzero_si256();
                }
            }
            turn(r);
            for (int i = 0; i < 8; i++) {
                __m256i *s = &sum[halves_scaled(type) ? i / 4 : 0];
                *s = ADD_PRODUCTS(*s, _mm256_set1_epi8((char)128), r[i]);
                _mm256_storeu_si256((__m256i *)t->w[i][8 * half], r[i]);
            }
            for (int g = 0; g < 2; g++)
                _mm256_storeu_si256((__m256i *)&t->start[g][8 * half], _mm256_sub_epi32(_mm256_setzero_si256(), sum[g]));
        }
    }
}

bool sct_tiles_known(int type) { return sct_dot8_known(type); }

/* 16 rows of weights (or fewer: zeros take their place), ready for sct_tiles8. */
void sct_strip8(int type, const void *w, int64_t bytes, int rows, int64_t k, void *strip) {
    const unsigned char *p = (const unsigned char *)w;
    tile *t = (tile *)strip;
    switch (type) {
    case SCT_Q8_0: strip_of(SCT_Q8_0, p, bytes, rows, k, t); break;
    case SCT_Q4_0: strip_of(SCT_Q4_0, p, bytes, rows, k, t); break;
    case SCT_Q5_0: strip_of(SCT_Q5_0, p, bytes, rows, k, t); break;
    case SCT_Q4_1: strip_of(SCT_Q4_1, p, bytes, rows, k, t); break;
    case SCT_Q5_1: strip_of(SCT_Q5_1, p, bytes, rows, k, t); break;
    case SCT_Q4_K: strip_of(SCT_Q4_K, p, bytes, rows, k, t); break;
    default: strip_of(SCT_Q6_K, p, bytes, rows, k, t);
    }
}

/* `m` rows of x (at most 6) times the 16 rows of a strip: 12 sums, 2 registers of weights and one of x. */
INLINE void tiles(const tile *t, int64_t k, const sct_row8 *x, int m, bool split, bool min, float *y, int64_t ldy) {
    __m256 f[6][2];
    for (int i = 0; i < m; i++) f[i][0] = f[i][1] = _mm256_setzero_ps();
    for (int64_t b = 0; b < k / 32; b++, t++) {
        for (int g = 0; g < (split ? 2 : 1); g++) {
            const __m256i s0 = bytes32(&t->start[g][0]), s1 = bytes32(&t->start[g][8]);
            __m256i a[6][2];
            for (int i = 0; i < m; i++) a[i][0] = s0, a[i][1] = s1;
            const int from = split ? 4 * g : 0, to = split ? 4 * g + 4 : 8;
#pragma GCC unroll 8
            for (int q = from; q < to; q++) {
                const __m256i w0 = bytes32(t->w[q][0]), w1 = bytes32(t->w[q][8]);
#pragma GCC unroll 6
                for (int i = 0; i < m; i++) {
                    int32_t four;
                    memcpy(&four, x[i].u + 32 * b + 4 * q, 4);
                    const __m256i u = _mm256_set1_epi32(four);
                    a[i][0] = ADD_PRODUCTS(a[i][0], u, w0);
                    a[i][1] = ADD_PRODUCTS(a[i][1], u, w1);
                }
            }
            const __m256 d0 = _mm256_loadu_ps(&t->scale[g][0]), d1 = _mm256_loadu_ps(&t->scale[g][8]);
#pragma GCC unroll 6
            for (int i = 0; i < m; i++) {
                const __m256 s = _mm256_broadcast_ss(&x[i].s[b]);
                f[i][0] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(a[i][0]), _mm256_mul_ps(d0, s), f[i][0]);
                f[i][1] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(a[i][1]), _mm256_mul_ps(d1, s), f[i][1]);
            }
        }
        if (!min) continue;
        const __m256 m0 = _mm256_loadu_ps(&t->min[0]), m1 = _mm256_loadu_ps(&t->min[8]);
        for (int i = 0; i < m; i++) {
            const __m256 s = _mm256_broadcast_ss(&x[i].sum[b]);
            f[i][0] = _mm256_fmadd_ps(m0, s, f[i][0]);
            f[i][1] = _mm256_fmadd_ps(m1, s, f[i][1]);
        }
    }
    for (int i = 0; i < m; i++) _mm256_storeu_ps(y + i * ldy, f[i][0]), _mm256_storeu_ps(y + i * ldy + 8, f[i][1]);
}

#define TILES_OF(M) \
    case M: \
        if (split) tiles(t, k, x, M, true, false, y, ldy); \
        else if (min) tiles(t, k, x, M, false, true, y, ldy); \
        else tiles(t, k, x, M, false, false, y, ldy); \
        break;

void sct_tiles8(int type, const void *strip, int64_t k, const sct_row8 *x, int m, float *y, int64_t ldy) {
    const tile *t = (const tile *)strip;
    const bool split = halves_scaled(type), min = has_min(type);
    switch (m) {
        TILES_OF(1)
        TILES_OF(2)
        TILES_OF(3)
        TILES_OF(4)
        TILES_OF(5)
        TILES_OF(6)
    }
}
#endif

#elif defined(__ARM_NEON) && defined(__ARM_FEATURE_DOTPROD)
#include <arm_neon.h>
#define INLINE static inline __attribute__((always_inline))
#define AHEAD 1024

/* ARM: `sdot` multiplies 16 pairs of numbers with a sign and adds up four at a time, so nothing has to change sides. */
typedef struct block {
    int8x16_t a, b;
} block;

INLINE float f16(const unsigned char *p) {
    uint16_t h;
    memcpy(&h, p, 2);
    return vgetq_lane_f32(vcvt_f32_f16(vreinterpret_f16_u16(vdup_n_u16(h))), 0);
}

INLINE uint8x16_t bytes16(const unsigned char *p) { return vld1q_u8(p); }
INLINE block with_sign(uint8x16_t a, uint8x16_t b) { return (block){vreinterpretq_s8_u8(a), vreinterpretq_s8_u8(b)}; }

/* 16 bits as 16 bytes: all ones where the bit is set. */
INLINE uint8x16_t spread(const unsigned char *p) {
    static const uint8_t mask[16] = {1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128};
    return vtstq_u8(vcombine_u8(vdup_n_u8(p[0]), vdup_n_u8(p[1])), vld1q_u8(mask));
}

/* The 32 numbers of a block, as whole numbers. */
INLINE block numbers(int type, const unsigned char *p) {
    if (type == SCT_Q8_0) return with_sign(bytes16(p + 2), bytes16(p + 18));
    const uint8x16_t v = bytes16(p + (type == SCT_Q4_0 ? 2 : type == SCT_Q5_0 ? 6 : type == SCT_Q4_1 ? 4 : 8));
    uint8x16_t a = vandq_u8(v, vdupq_n_u8(15)), b = vshrq_n_u8(v, 4);
    if (type == SCT_Q4_0) a = vsubq_u8(a, vdupq_n_u8(8)), b = vsubq_u8(b, vdupq_n_u8(8));
    if (type == SCT_Q5_0) /* minus 16 where the fifth bit is not set */
        a = vorrq_u8(a, vbicq_u8(vdupq_n_u8(0xf0), spread(p + 2))), b = vorrq_u8(b, vbicq_u8(vdupq_n_u8(0xf0), spread(p + 4)));
    if (type == SCT_Q5_1)
        a = vorrq_u8(a, vandq_u8(spread(p + 4), vdupq_n_u8(16))), b = vorrq_u8(b, vandq_u8(spread(p + 6), vdupq_n_u8(16)));
    return with_sign(a, b);
}

INLINE int32x4_t half_product(int8x16_t w, const int8_t *x) { return vdotq_s32(vdupq_n_s32(0), w, vld1q_s8(x)); }
INLINE int32x4_t product(block w, const int8_t *x) { return vdotq_s32(half_product(w.a, x), w.b, vld1q_s8(x + 16)); }

INLINE float row32(int type, int64_t size, const unsigned char *p, int64_t k, const sct_row8 *x) {
    const bool min = type == SCT_Q4_1 || type == SCT_Q5_1;
    const int64_t n = k / 32;
    float32x4_t sum = vdupq_n_f32(0);
    float rest = 0;
    int64_t b = 0;
    for (; b + 4 <= n; b += 4) { /* four sums are folded into one vector and scaled at once */
        const unsigned char *q = p + b * size;
        for (int64_t i = 0; i < 4 * size; i += 64) __builtin_prefetch(q + AHEAD + i);
        int32x4_t s[4];
        float d[4], m[4];
        for (int i = 0; i < 4; i++) {
            s[i] = product(numbers(type, q + i * size), x->q + 32 * (b + i));
            d[i] = f16(q + i * size);
            m[i] = min ? f16(q + i * size + 2) : 0;
        }
        const int32x4_t all = vpaddq_s32(vpaddq_s32(s[0], s[1]), vpaddq_s32(s[2], s[3]));
        sum = vfmaq_f32(sum, vcvtq_f32_s32(all), vmulq_f32(vld1q_f32(d), vld1q_f32(x->s + b)));
        if (min) sum = vfmaq_f32(sum, vld1q_f32(m), vld1q_f32(x->sum + b));
    }
    for (; b < n; b++) {
        const unsigned char *q = p + b * size;
        rest += (float)vaddvq_s32(product(numbers(type, q), x->q + 32 * b)) * f16(q) * x->s[b];
        if (min) rest += f16(q + 2) * x->sum[b];
    }
    return vaddvq_f32(sum) + rest;
}

INLINE float row_q4_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    float sum = 0;
    for (int64_t b = 0; b < k / 32; b += 8, p += 144) {
        for (int i = 0; i < 144; i += 64) __builtin_prefetch(p + AHEAD + i);
        const unsigned char *s = p + 4;
        const float d = f16(p), dmin = f16(p + 2);
        for (int j = 0; j < 8; j++) {
            const int i = j & 3;
            const int scale = j < 4 ? s[i] & 63 : (s[i + 8] & 15) | ((s[i] >> 2) & 48);
            const int min = j < 4 ? s[i + 4] & 63 : (s[i + 8] >> 4) | ((s[i + 4] >> 2) & 48);
            const uint8x16_t u = bytes16(p + 16 + 32 * (j / 2)), v = bytes16(p + 32 + 32 * (j / 2)), low = vdupq_n_u8(15);
            const block w = j & 1 ? with_sign(vshrq_n_u8(u, 4), vshrq_n_u8(v, 4)) : with_sign(vandq_u8(u, low), vandq_u8(v, low));
            sum += (float)vaddvq_s32(product(w, x->q + 32 * (b + j))) * (d * (float)scale) * x->s[b + j];
            sum -= dmin * (float)min * x->sum[b + j];
        }
    }
    return sum;
}

INLINE float row_q6_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    float sum = 0;
    const uint8x16_t low = vdupq_n_u8(15), two = vdupq_n_u8(0x30), middle = vdupq_n_u8(32);
    for (int64_t b = 0; b < k / 32; b += 8, p += 210) {
        for (int i = 0; i < 210; i += 64) __builtin_prefetch(p + AHEAD + i);
        const float d = f16(p + 208);
        for (int j = 0; j < 8; j++) {
            const int g = j / 4, i = j % 4;
            float part = 0;
            for (int half = 0; half < 2; half++) { /* every 16 numbers have a scale of their own */
                uint8x16_t v = bytes16(p + 64 * g + 32 * (i & 1) + 16 * half), h = bytes16(p + 128 + 32 * g + 16 * half);
                v = i >= 2 ? vshrq_n_u8(v, 4) : vandq_u8(v, low);
                h = i == 0 ? vshlq_n_u8(h, 4) : i == 1 ? vshlq_n_u8(h, 2) : i == 2 ? h : vshrq_n_u8(h, 2);
                const int8x16_t w = vreinterpretq_s8_u8(vsubq_u8(vorrq_u8(v, vandq_u8(h, two)), middle));
                const float scale = (float)(int8_t)p[192 + 2 * j + half];
                part += (float)vaddvq_s32(half_product(w, x->q + 32 * (b + j) + 16 * half)) * scale;
            }
            sum += part * d * x->s[b + j];
        }
    }
    return sum;
}

bool sct_dot8_known(int type) { return type >= SCT_Q8_0 && type <= SCT_Q5_1; }

float sct_dot8(int type, const void *row, int64_t k, const sct_row8 *x) {
    const unsigned char *p = (const unsigned char *)row;
    switch (type) {
    case SCT_Q8_0: return row32(SCT_Q8_0, 34, p, k, x);
    case SCT_Q4_0: return row32(SCT_Q4_0, 18, p, k, x);
    case SCT_Q5_0: return row32(SCT_Q5_0, 22, p, k, x);
    case SCT_Q4_1: return row32(SCT_Q4_1, 20, p, k, x);
    case SCT_Q5_1: return row32(SCT_Q5_1, 24, p, k, x);
    case SCT_Q4_K: return row_q4_k(p, k, x);
    default: return row_q6_k(p, k, x);
    }
}

#else

/* Without a kernel for this processor, weights become f32 (sct_kernels.c). */
bool sct_dot8_known(int type) {
    (void)type;
    return false;
}

float sct_dot8(int type, const void *row, int64_t k, const sct_row8 *x) { return sct_dot8_plain(type, row, k, x); }

#endif

#ifndef TILES
/* Without such an instruction, the rows of x are multiplied one after the other. */
bool sct_tiles_known(int type) {
    (void)type;
    return false;
}
size_t sct_strip8_bytes(int64_t k) { return (size_t)k; }
void sct_strip8(int type, const void *w, int64_t bytes, int rows, int64_t k, void *strip) {
    (void)type, (void)w, (void)bytes, (void)rows, (void)k, (void)strip;
}
void sct_tiles8(int type, const void *strip, int64_t k, const sct_row8 *x, int m, float *y, int64_t ldy) {
    (void)type, (void)strip, (void)k, (void)x, (void)m, (void)y, (void)ldy;
}
#endif
