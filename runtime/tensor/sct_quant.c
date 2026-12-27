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

/* ---- to f32: the plain code that every fast kernel is compared with ---- */

static inline float half(const unsigned char *p) {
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
    const int64_t numbers = type < SCT_Q8_0 ? 1 : type == SCT_Q4_K || type == SCT_Q6_K ? 256 : 32;
    const int64_t bytes = sct_packed_bytes(type, numbers);
    for (int64_t i = 0; i < n; i += numbers, p += bytes, out += numbers) {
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

/* ---- activations ---- */

size_t sct_row8_bytes(int64_t k) {
    /* the numbers five times, and for each block a scale and a sum; room for 8 blocks more */
    const int64_t blocks = (k / 32 + 15) / 8 * 8;
    return (size_t)(blocks * (5 * 32 + 4 + 4));
}

static sct_row8 row8_in(void *room, int64_t k) {
    const int64_t blocks = (k / 32 + 15) / 8 * 8;
    char *p = (char *)room;
    return (sct_row8){(int8_t *)p, (uint8_t *)(p + 32 * blocks), (uint8_t *)(p + 64 * blocks),
                      (float *)(void *)(p + 160 * blocks), (float *)(void *)(p + 164 * blocks), (int8_t *)(p + 96 * blocks),
                      (uint8_t *)(p + 128 * blocks)};
}

#if defined(__AVX2__)
#include <immintrin.h>

/* Four blocks of 32 numbers, turned: four numbers of the first block, four of the second ... Then the products of vector 0 to 3
 * add up in the same place for each block (sct_dots8). */
static inline void turn4(const __m256i *w, __m256i *t) {
    const __m256i a = _mm256_unpacklo_epi32(w[0], w[1]), b = _mm256_unpackhi_epi32(w[0], w[1]);
    const __m256i c = _mm256_unpacklo_epi32(w[2], w[3]), d = _mm256_unpackhi_epi32(w[2], w[3]);
    t[0] = _mm256_unpacklo_epi64(a, c), t[1] = _mm256_unpackhi_epi64(a, c);
    t[2] = _mm256_unpacklo_epi64(b, d), t[3] = _mm256_unpackhi_epi64(b, d);
}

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
    memset(r.q + 32 * n, 0, (size_t)(32 * (all - n)));
    for (int64_t b = 0; b < all; b += 4) {
        __m256i w[4], t[4];
        for (int i = 0; i < 4; i++) w[i] = _mm256_loadu_si256((const __m256i *)(r.q + 32 * (b + i)));
        turn4(w, t);
        for (int i = 0; i < 4; i++) {
            _mm256_storeu_si256((__m256i *)(r.t + 32 * (b + i)), t[i]);
            _mm256_storeu_si256((__m256i *)(r.tu + 32 * (b + i)), _mm256_add_epi8(t[i], _mm256_set1_epi8((char)128)));
        }
    }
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

/* y += a * row, for a row of q8_0: what a neuron adds to the outputs (sct_t_silent). */
void sct_add8(const void *row, int64_t k, float a, float *restrict y) {
    typedef int8_t bytes8 __attribute__((vector_size(8)));
    typedef float floats8 __attribute__((vector_size(32), aligned(4)));
    const unsigned char *p = (const unsigned char *)row;
    for (int64_t i = 0; i < k; i += 32, p += 34) {
#if defined(__F16C__)
        const float s = a * _mm_cvtss_f32(_mm_cvtph_ps(_mm_loadu_si16(p)));
#elif defined(__aarch64__)
        __fp16 h;
        memcpy(&h, p, 2);
        const float s = a * (float)h;
#else
        const float s = a * half(p);
#endif
        _Pragma("GCC unroll 4") for (int j = 0; j < 32; j += 8) {
            bytes8 q;
            memcpy(&q, p + 2 + j, 8);
            *(floats8 *)(y + i + j) += s * __builtin_convertvector(q, floats8);
        }
    }
}

/* ---- the fast way ---- */

#if defined(__AVX2__) && defined(__FMA__) && defined(__F16C__)
#define FAST 1
#define INLINE static inline __attribute__((always_inline))

/* Four neighbouring products added up, eight times: u without a sign, s with one. */
INLINE __m256i products(__m256i u, __m256i s) {
#if defined(__AVXVNNI__)
#define WITH_VNNI 1
    return _mm256_dpbusd_avx_epi32(_mm256_setzero_si256(), u, s);
#elif defined(__AVX512VNNI__) && defined(__AVX512VL__)
#define WITH_VNNI 1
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

typedef int16_t short_ __attribute__((aligned(1), may_alias));

/* `count` numbers in f16 that are `apart` bytes apart; zeros behind them. */
INLINE __m256 scales(const unsigned char *p, int64_t apart, int count) {
    if (count == 8) { /* in registers: reading at once what was written in pieces makes the processor wait */
        __m128i h = _mm_loadu_si16(p);
        h = _mm_insert_epi16(h, *(const short_ *)(p + apart), 1);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 2 * apart), 2);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 3 * apart), 3);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 4 * apart), 4);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 5 * apart), 5);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 6 * apart), 6);
        h = _mm_insert_epi16(h, *(const short_ *)(p + 7 * apart), 7);
        return _mm256_cvtph_ps(h);
    }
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
    const int64_t ahead = sct_tune.ahead;
    __m256 sum = _mm256_setzero_ps();
    const int64_t n = k / 32;
    int64_t b = 0;
    for (; b + 8 <= n; b += 8) {
        for (int64_t i = 0; i < 8 * size; i += 64) _mm_prefetch((const char *)(p + b * size + ahead + i), _MM_HINT_T0);
        sum = blocks32(type, size, p + b * size, x, b, 8, sum);
    }
    if (b < n) sum = blocks32(type, size, p + b * size, x, b, (int)(n - b), sum);
    return total(sum);
}

/* ---- a row times several rows of x ----
 *
 * The weights are unpacked once, and turned like x (turn4): then the products of a block add up in one place, and nothing has to be
 * folded for each row of x. Whole numbers have the same sum in every order, and what is done with these sums happens in the same
 * order as for one row of x, so the results are the same bits. */

/* to + u * s, four neighbouring products in each place. */
INLINE __m256i add_products(__m256i to, __m256i u, __m256i s) {
#if defined(__AVXVNNI__)
    return _mm256_dpbusd_avx_epi32(to, u, s);
#elif defined(__AVX512VNNI__) && defined(__AVX512VL__)
    return _mm256_dpbusd_epi32(to, u, s);
#else
    return _mm256_add_epi32(to, products(u, s));
#endif
}

/* Four turned vectors of weights times row x from block b on. `positive`: they have no sign. Weights with a sign are multiplied with
 * x + 128, and 128 times their sum is taken off afterwards; without VNNI that does not fit 16 bits, and the sign changes sides. */
INLINE __m256i turned_sums(const __m256i *w, const sct_row8 *x, int64_t b, bool positive) {
    __m256i s = _mm256_setzero_si256();
#pragma GCC unroll 4
    for (int j = 0; j < 4; j++) {
        if (positive) {
            s = add_products(s, w[j], bytes32(x->t + 32 * (b + j)));
        } else {
#ifdef WITH_VNNI
            s = add_products(s, bytes32(x->tu + 32 * (b + j)), w[j]);
#else
            const __m256i t = bytes32(x->t + 32 * (b + j));
            s = add_products(s, _mm256_abs_epi8(t), _mm256_sign_epi8(w[j], t));
#endif
        }
    }
    return s;
}

/* What has to be taken off: 128 times the sums of the weights. */
INLINE __m256i too_much(const __m256i *w) {
#ifdef WITH_VNNI
    __m256i s = _mm256_setzero_si256();
#pragma GCC unroll 4
    for (int j = 0; j < 4; j++) s = add_products(s, _mm256_set1_epi8(1), w[j]);
    return _mm256_slli_epi32(s, 7);
#else
    (void)w;
    return _mm256_setzero_si256();
#endif
}

/* The two halves of each block added up: blocks 0 to 3 are in a, 4 to 7 in b. */
INLINE __m256i halves_added(__m256i a, __m256i b) {
    return _mm256_add_epi32(_mm256_permute2x128_si256(a, b, 0x20), _mm256_permute2x128_si256(a, b, 0x31));
}

INLINE __m256i unpack32(int type, const unsigned char *q) {
    if (type == SCT_Q8_0) return bytes32(q + 2);
    if (type == SCT_Q4_0) return _mm256_sub_epi8(halves(q + 2), _mm256_set1_epi8(8));
    if (type == SCT_Q5_0)
        return _mm256_or_si256(halves(q + 6), _mm256_andnot_si256(spread(q + 2), _mm256_set1_epi8((char)0xf0)));
    if (type == SCT_Q4_1) return halves(q + 4);
    return _mm256_or_si256(halves(q + 8), _mm256_and_si256(spread(q + 4), _mm256_set1_epi8(16)));
}

INLINE void rows32(int type, int64_t size, const unsigned char *p, int64_t k, const sct_row8 *x, int m, float *out) {
    const int64_t ahead = sct_tune.ahead, n = k / 32;
    const bool min = type == SCT_Q4_1 || type == SCT_Q5_1;
    __m256 sum[8];
    for (int r = 0; r < m; r++) sum[r] = _mm256_setzero_ps();
    for (int64_t b = 0; b < n; b += 8) {
        const unsigned char *q = p + b * size;
        const int count = n - b < 8 ? (int)(n - b) : 8;
        for (int64_t i = 0; i < 8 * size; i += 64) _mm_prefetch((const char *)(q + ahead + i), _MM_HINT_T0);
        __m256i v[8], w[8];
        for (int i = 0; i < 8; i++) v[i] = i < count ? unpack32(type, q + i * size) : _mm256_setzero_si256();
        turn4(v, w);
        turn4(v + 4, w + 4);
        const __m256i less = min ? _mm256_setzero_si256() : halves_added(too_much(w), too_much(w + 4));
        const __m256 d = scales(q, size, count), low = min ? scales(q + 2, size, count) : _mm256_setzero_ps();
        for (int r = 0; r < m; r++) {
            const __m256 ds = _mm256_mul_ps(d, _mm256_loadu_ps(x[r].s + b));
            const __m256i both = halves_added(turned_sums(w, &x[r], b, min), turned_sums(w + 4, &x[r], b + 4, min));
            const __m256i all = min ? both : _mm256_sub_epi32(both, less);
            sum[r] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(all), ds, sum[r]);
            if (min) sum[r] = _mm256_fmadd_ps(low, _mm256_loadu_ps(x[r].sum + b), sum[r]);
        }
    }
    for (int r = 0; r < m; r++) out[r] = total(sum[r]);
}

/* 256 numbers: d and dmin in f16, 8 scales and 8 minima of 6 bits in 12 bytes, 128 bytes of numbers. */
INLINE void scales_q4_k(const unsigned char *p, __m256 *ds, __m256 *ms) {
    uint32_t u[3], six = 0x3f3f3f3f, four = 0x0f0f0f0f, two = 0x30303030;
    memcpy(u, p + 4, 12);
    const uint32_t scale[2] = {u[0] & six, (u[2] & four) | (u[0] >> 2 & two)};
    const uint32_t min[2] = {u[1] & six, (u[2] >> 4 & four) | (u[1] >> 2 & two)};
    const __m256 d = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p)));
    const __m256 m = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p + 2)));
    *ds = _mm256_mul_ps(d, _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_loadl_epi64((const __m128i *)scale))));
    *ms = _mm256_mul_ps(m, _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_loadl_epi64((const __m128i *)min))));
}
INLINE float row_q4_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    const int64_t ahead = sct_tune.ahead;
    __m256 sum = _mm256_setzero_ps();
    const __m256i low = _mm256_set1_epi8(15);
    for (int64_t b = 0; b < k / 32; b += 8, p += 144) {
        for (int i = 0; i < 144; i += 64) _mm_prefetch((const char *)(p + ahead + i), _MM_HINT_T0);
        __m256i s[8];
        for (int i = 0; i < 4; i++) {
            const __m256i v = bytes32(p + 16 + 32 * i);
            s[2 * i] = products(_mm256_and_si256(v, low), bytes32(x->q + 32 * (b + 2 * i)));
            s[2 * i + 1] = products(_mm256_and_si256(_mm256_srli_epi16(v, 4), low), bytes32(x->q + 32 * (b + 2 * i + 1)));
        }
        __m256 ds, ms;
        scales_q4_k(p, &ds, &ms);
        sum = _mm256_fmadd_ps(_mm256_cvtepi32_ps(fold(s)), _mm256_mul_ps(ds, _mm256_loadu_ps(x->s + b)), sum);
        sum = _mm256_fnmadd_ps(ms, _mm256_loadu_ps(x->sum + b), sum);
    }
    return total(sum);
}

/* 256 numbers: 128 bytes with the lower 4 bits, 64 with the upper 2, a scale of 8 bits for every 16, d in f16. */
INLINE float row_q6_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    const int64_t ahead = sct_tune.ahead;
    __m256 sum = _mm256_setzero_ps();
    const __m256i low = _mm256_set1_epi8(15), two = _mm256_set1_epi8(0x30), middle = _mm256_set1_epi8(32);
    /* The first 16 numbers of a block are in the lower half of a vector, the others in the upper half. */
    const __m128i order = _mm_setr_epi8(0, 2, 4, 6, 1, 3, 5, 7, 8, 10, 12, 14, 9, 11, 13, 15);
    for (int64_t b = 0; b < k / 32; b += 8, p += 210) {
        for (int i = 0; i < 210; i += 64) _mm_prefetch((const char *)(p + ahead + i), _MM_HINT_T0);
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

INLINE void rows_q4_k(const unsigned char *p, int64_t k, const sct_row8 *x, int m, float *out) {
    const int64_t ahead = sct_tune.ahead;
    const __m256i low = _mm256_set1_epi8(15);
    __m256 sum[8];
    for (int r = 0; r < m; r++) sum[r] = _mm256_setzero_ps();
    for (int64_t b = 0; b < k / 32; b += 8, p += 144) {
        for (int i = 0; i < 144; i += 64) _mm_prefetch((const char *)(p + ahead + i), _MM_HINT_T0);
        __m256i v[8], w[8];
        for (int i = 0; i < 4; i++) {
            const __m256i both = bytes32(p + 16 + 32 * i);
            v[2 * i] = _mm256_and_si256(both, low), v[2 * i + 1] = _mm256_and_si256(_mm256_srli_epi16(both, 4), low);
        }
        turn4(v, w);
        turn4(v + 4, w + 4);
        __m256 ds, ms;
        scales_q4_k(p, &ds, &ms);
        for (int r = 0; r < m; r++) {
            const __m256i all = halves_added(turned_sums(w, &x[r], b, true), turned_sums(w + 4, &x[r], b + 4, true));
            const __m256 t = _mm256_mul_ps(ds, _mm256_loadu_ps(x[r].s + b));
            sum[r] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(all), t, sum[r]);
            sum[r] = _mm256_fnmadd_ps(ms, _mm256_loadu_ps(x[r].sum + b), sum[r]);
        }
    }
    for (int r = 0; r < m; r++) out[r] = total(sum[r]);
}

INLINE void rows_q6_k(const unsigned char *p, int64_t k, const sct_row8 *x, int m, float *out) {
    const int64_t ahead = sct_tune.ahead;
    const __m256i low = _mm256_set1_epi8(15), two = _mm256_set1_epi8(0x30), middle = _mm256_set1_epi8(32);
    const __m128i order = _mm_setr_epi8(0, 2, 4, 6, 1, 3, 5, 7, 8, 10, 12, 14, 9, 11, 13, 15);
    __m256 sum[8];
    for (int r = 0; r < m; r++) sum[r] = _mm256_setzero_ps();
    for (int64_t b = 0; b < k / 32; b += 8, p += 210) {
        for (int i = 0; i < 210; i += 64) _mm_prefetch((const char *)(p + ahead + i), _MM_HINT_T0);
        const __m128i scale = _mm_shuffle_epi8(_mm_loadu_si128((const __m128i *)(p + 192)), order);
        const __m256 d = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p + 208)));
        for (int g = 0; g < 2; g++) {
            const __m256i a = bytes32(p + 64 * g), c = bytes32(p + 64 * g + 32), h = bytes32(p + 128 + 32 * g);
            __m256i v[4] = {
                _mm256_or_si256(_mm256_and_si256(a, low), _mm256_and_si256(_mm256_slli_epi16(h, 4), two)),
                _mm256_or_si256(_mm256_and_si256(c, low), _mm256_and_si256(_mm256_slli_epi16(h, 2), two)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(a, 4), low), _mm256_and_si256(h, two)),
                _mm256_or_si256(_mm256_and_si256(_mm256_srli_epi16(c, 4), low), _mm256_and_si256(_mm256_srli_epi16(h, 2), two)),
            }, w[4];
            for (int i = 0; i < 4; i++) v[i] = _mm256_sub_epi8(v[i], middle);
            turn4(v, w);
            const __m256i less = too_much(w);
            const __m256 of = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(g == 0 ? scale : _mm_srli_si128(scale, 8)));
            const __m256 ds = _mm256_mul_ps(d, of);
            for (int r = 0; r < m; r++) {
                const __m256i all = _mm256_sub_epi32(turned_sums(w, &x[r], b + 4 * g, false), less);
                const __m256 xs = _mm256_broadcast_ps((const __m128 *)(const void *)(x[r].s + b + 4 * g));
                sum[r] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(all), _mm256_mul_ps(ds, xs), sum[r]);
            }
        }
    }
    for (int r = 0; r < m; r++) out[r] = total(sum[r]);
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

#define ROWS_OF(M) \
    case M: \
        switch (type) { \
        case SCT_Q8_0: rows32(SCT_Q8_0, 34, p, k, x, M, out); return; \
        case SCT_Q4_0: rows32(SCT_Q4_0, 18, p, k, x, M, out); return; \
        case SCT_Q5_0: rows32(SCT_Q5_0, 22, p, k, x, M, out); return; \
        case SCT_Q4_1: rows32(SCT_Q4_1, 20, p, k, x, M, out); return; \
        case SCT_Q5_1: rows32(SCT_Q5_1, 24, p, k, x, M, out); return; \
        case SCT_Q4_K: rows_q4_k(p, k, x, M, out); return; \
        case SCT_Q6_K: rows_q6_k(p, k, x, M, out); return; \
        default: break; \
        } \
        break;

void sct_dots8(int type, const void *row, int64_t k, const sct_row8 *x, int m, float *out) {
    const unsigned char *p = (const unsigned char *)row;
    switch (m) {
        ROWS_OF(2)
        ROWS_OF(3)
        ROWS_OF(4)
        ROWS_OF(5)
        ROWS_OF(6)
        ROWS_OF(7)
        ROWS_OF(8)
    }
    for (int r = 0; r < m; r++) out[r] = sct_dot8(type, row, k, &x[r]);
}
#define DOTS 1

/* ---- a strip: 16 rows of weights side by side (see below) ---- */

/* What 32 columns of 16 rows become: 4 numbers of the first row, 4 of the second, and so on. A scale belongs to 32
 * numbers of a row, or to 16 (Q6_K). */
typedef struct tile {
    float scale[2][16];
    int32_t start[2][16]; /* takes away what the 128 adds (below), or 0 */
    float min[16];
    int8_t w[8][16][4];
} tile;

static bool halves_scaled(int type) { return type == SCT_Q6_K; }
static bool has_min(int type) { return type == SCT_Q4_K || type == SCT_Q4_1 || type == SCT_Q5_1; }

/* Block b of a row as whole numbers with a sign. `size`: the bytes of 256 numbers. */
INLINE __m256i block_of(int type, const unsigned char *row, int64_t size, int64_t b) {
    const __m256i low = _mm256_set1_epi8(15);
    const int j = (int)(b % 8);
    if (type == SCT_Q6_K) {
        const unsigned char *p = row + b / 8 * size;
        const int g = j / 4, i = j % 4;
        __m256i v = bytes32(p + 64 * g + 32 * (i & 1)), h = bytes32(p + 128 + 32 * g);
        if (i >= 2) v = _mm256_srli_epi16(v, 4);
        h = i == 0 ? _mm256_slli_epi16(h, 4) : i == 1 ? _mm256_slli_epi16(h, 2) : i == 2 ? h : _mm256_srli_epi16(h, 2);
        v = _mm256_or_si256(_mm256_and_si256(v, low), _mm256_and_si256(h, _mm256_set1_epi8(0x30)));
        return _mm256_sub_epi8(v, _mm256_set1_epi8(32));
    }
    const unsigned char *p = row + b * (size / 8);
    if (type == SCT_Q8_0) return bytes32(p + 2);
    if (type == SCT_Q4_0) return _mm256_sub_epi8(halves(p + 2), _mm256_set1_epi8(8));
    if (type == SCT_Q5_0) return _mm256_or_si256(halves(p + 6), _mm256_andnot_si256(spread(p + 2), _mm256_set1_epi8((char)0xf0)));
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

/* The scales and minima of 8 rows (`count` of them are there), for blocks b .. b + 8 if a scale is computed from numbers for 256
 * (Q4_K and Q6_K), else for block b. They go to places at .. at + 8 of the tiles. */
INLINE void scales_of(int type, const unsigned char *w, int64_t bytes, int count, tile *t, int at) {
    if (type != SCT_Q4_K && type != SCT_Q6_K) {
        _mm256_storeu_ps(&t->scale[0][at], scales(w, bytes, count));
        if (has_min(type)) _mm256_storeu_ps(&t->min[at], scales(w + 2, bytes, count));
        return;
    }
    __m256i a[8], c[8];
    for (int r = 0; r < 8; r++) {
        __m256 one = _mm256_setzero_ps(), two = one;
        const unsigned char *p = w + r * bytes;
        if (r < count && type == SCT_Q4_K) {
            scales_q4_k(p, &one, &two);
            two = _mm256_xor_ps(two, _mm256_set1_ps(-0.0f));
        } else if (r < count) {
            const __m256 d = _mm256_broadcastss_ps(_mm_cvtph_ps(_mm_loadu_si16(p + 208)));
            const __m128i v = _mm_shuffle_epi8(_mm_loadu_si128((const __m128i *)(p + 192)),
                                               _mm_setr_epi8(0, 2, 4, 6, 8, 10, 12, 14, 1, 3, 5, 7, 9, 11, 13, 15));
            one = _mm256_mul_ps(d, _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(v)));
            two = _mm256_mul_ps(d, _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128(v, 8))));
        }
        a[r] = _mm256_castps_si256(one), c[r] = _mm256_castps_si256(two);
    }
    turn(a), turn(c);
    for (int b = 0; b < 8; b++) {
        _mm256_storeu_si256((__m256i *)&t[b].scale[0][at], a[b]);
        _mm256_storeu_si256((__m256i *)(type == SCT_Q4_K ? &t[b].min[at] : &t[b].scale[1][at]), c[b]);
    }
}

INLINE void strip_of(int type, const unsigned char *w, int64_t bytes, int rows, int64_t k, tile *t) {
    const int64_t size = sct_packed_bytes(type, 256); /* 210 for Q6_K: a block of 32 has no whole number of bytes there */
    const bool by_256 = type == SCT_Q4_K || type == SCT_Q6_K;
    if (type == SCT_Q4_K) { /* two blocks at a time: they are the halves of the same bytes */
        const __m256i low = _mm256_set1_epi8(15);
        for (int64_t b = 0; b < k / 32; b += 2, t += 2) {
            for (int half = 0; half < 2; half++) {
                const unsigned char *first = w + 8 * half * bytes;
                const int count = rows - 8 * half < 0 ? 0 : rows - 8 * half < 8 ? rows - 8 * half : 8;
                if (b % 8 == 0) scales_of(type, first + b / 8 * size, bytes, count, t, 8 * half);
                __m256i r[8];
                for (int i = 0; i < 8; i++) {
                    const unsigned char *p = first + i * bytes + b / 8 * size + 16 + 16 * (b % 8);
                    if (i < count) _mm_prefetch((const char *)(p + 320), _MM_HINT_T0);
                    r[i] = i < count ? bytes32(p) : _mm256_setzero_si256();
                }
                turn(r);
                for (int i = 0; i < 8; i++) {
                    _mm256_storeu_si256((__m256i *)t[0].w[i][8 * half], _mm256_and_si256(r[i], low));
                    _mm256_storeu_si256((__m256i *)t[1].w[i][8 * half], _mm256_and_si256(_mm256_srli_epi16(r[i], 4), low));
                }
            }
            memset(t[0].start, 0, sizeof t->start), memset(t[1].start, 0, sizeof t->start);
        }
        return;
    }
    for (int64_t b = 0; b < k / 32; b++, t++) {
        for (int half = 0; half < 2; half++) {
            const unsigned char *first = w + 8 * half * bytes;
            const int count = rows - 8 * half < 0 ? 0 : rows - 8 * half < 8 ? rows - 8 * half : 8;
            if (!by_256 || b % 8 == 0) scales_of(type, first + b * size / 8, bytes, count, t, 8 * half);
            __m256i r[8];
            for (int i = 0; i < 8; i++) {
                if (i < count) {
                    if (type == SCT_Q8_0 || b % 2 == 0) _mm_prefetch((const char *)(first + i * bytes + b * size / 8 + 320), _MM_HINT_T0);
                    r[i] = block_of(type, first + i * bytes, size, b);
                } else {
                    r[i] = _mm256_setzero_si256();
                }
            }
            turn(r);
            for (int i = 0; i < 8; i++) _mm256_storeu_si256((__m256i *)t->w[i][8 * half], r[i]);
            /* What x + 128 adds, for weights with a sign (add_four). */
            __m256i sum[2] = {_mm256_setzero_si256(), _mm256_setzero_si256()};
#ifdef WITH_VNNI
            if (!has_min(type)) {
                for (int i = 0; i < 8; i++) {
                    __m256i *s = &sum[halves_scaled(type) ? i / 4 : 0];
                    *s = _mm256_sub_epi32(*s, products(_mm256_set1_epi8((char)128), r[i]));
                }
            }
#endif
            for (int g = 0; g < 2; g++) _mm256_storeu_si256((__m256i *)&t->start[g][8 * half], sum[g]);
        }
    }
}

#elif defined(__ARM_NEON) || defined(__SSSE3__)
#define FAST 1
#define INLINE static inline __attribute__((always_inline))

/* 16 bytes at once: ARM, and x86 before AVX2. The compiler's own vectors do everything but one step: multiplying 16
 * pairs of numbers with a sign and adding up four neighbours. */
typedef int8_t s8x16 __attribute__((vector_size(16)));
typedef uint8_t u8x16 __attribute__((vector_size(16)));
typedef int32_t i32x4 __attribute__((vector_size(16)));
typedef float f32x4 __attribute__((vector_size(16)));

#if defined(__ARM_NEON)
#include <arm_neon.h>
INLINE i32x4 add_products(i32x4 to, s8x16 w, s8x16 x) {
    const int8x16_t a = (int8x16_t)w, b = (int8x16_t)x;
#if defined(__ARM_FEATURE_DOTPROD)
    return (i32x4)vdotq_s32((int32x4_t)to, a, b);
#else
    /* Two products fit 16 bits: 2 * 127 * 128 < 32768. */
    const int16x8_t two = vpaddq_s16(vmull_s8(vget_low_s8(a), vget_low_s8(b)), vmull_high_s8(a, b));
    return (i32x4)vpadalq_s16((int32x4_t)to, two);
#endif
}
INLINE float f16(const unsigned char *p) {
    uint16_t h;
    memcpy(&h, p, 2);
    return vgetq_lane_f32(vcvt_f32_f16(vreinterpret_f16_u16(vdup_n_u16(h))), 0);
}
#else
#include <tmmintrin.h>
INLINE i32x4 add_products(i32x4 to, s8x16 w, s8x16 x) {
    /* The sign of x goes over to w. */
    const __m128i two = _mm_maddubs_epi16(_mm_abs_epi8((__m128i)x), _mm_sign_epi8((__m128i)w, (__m128i)x));
    return to + (i32x4)_mm_madd_epi16(two, _mm_set1_epi16(1));
}
INLINE float f16(const unsigned char *p) { return half(p); }
#endif

typedef struct block {
    s8x16 a, b;
} block;

INLINE u8x16 bytes16(const void *p) {
    u8x16 v;
    memcpy(&v, p, 16);
    return v;
}
INLINE f32x4 floats4(const float *p) {
    f32x4 v;
    memcpy(&v, p, 16);
    return v;
}

/* 16 bits as 16 bytes: all ones where the bit is set. */
INLINE u8x16 spread(const unsigned char *p) {
    const u8x16 mask = {1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128};
    const uint8_t a = p[0], b = p[1];
    const u8x16 v = {a, a, a, a, a, a, a, a, b, b, b, b, b, b, b, b};
    return (u8x16)((v & mask) == mask);
}

/* The 32 numbers of a block, as whole numbers. */
INLINE block numbers(int type, const unsigned char *p) {
    if (type == SCT_Q8_0) return (block){(s8x16)bytes16(p + 2), (s8x16)bytes16(p + 18)};
    const u8x16 v = bytes16(p + (type == SCT_Q4_0 ? 2 : type == SCT_Q5_0 ? 6 : type == SCT_Q4_1 ? 4 : 8));
    u8x16 a = v & 15, b = v >> 4;
    if (type == SCT_Q4_0) a -= 8, b -= 8;
    if (type == SCT_Q5_0) a |= ~spread(p + 2) & 0xf0, b |= ~spread(p + 4) & 0xf0; /* minus 16 without the fifth bit */
    if (type == SCT_Q5_1) a |= spread(p + 4) & 16, b |= spread(p + 6) & 16;
    return (block){(s8x16)a, (s8x16)b};
}

/* Block j of the 8 in 256 numbers of Q4_K, its scale and its minimum. */
INLINE block numbers_q4_k(const unsigned char *p, int j, int *scale, int *min) {
    const unsigned char *s = p + 4;
    const int i = j & 3;
    *scale = j < 4 ? s[i] & 63 : (s[i + 8] & 15) | ((s[i] >> 2) & 48);
    *min = j < 4 ? s[i + 4] & 63 : (s[i + 8] >> 4) | ((s[i + 4] >> 2) & 48);
    const u8x16 u = bytes16(p + 16 + 32 * (j / 2)), v = bytes16(p + 32 + 32 * (j / 2));
    return j & 1 ? (block){(s8x16)(u >> 4), (s8x16)(v >> 4)} : (block){(s8x16)(u & 15), (s8x16)(v & 15)};
}

/* The same for Q6_K, where every 16 numbers have a scale. */
INLINE block numbers_q6_k(const unsigned char *p, int j) {
    const int g = j / 4, i = j % 4;
    s8x16 r[2];
    for (int half = 0; half < 2; half++) {
        u8x16 v = bytes16(p + 64 * g + 32 * (i & 1) + 16 * half), h = bytes16(p + 128 + 32 * g + 16 * half);
        v = i >= 2 ? v >> 4 : v & 15;
        h = i == 0 ? h << 4 : i == 1 ? h << 2 : i == 2 ? h : h >> 2;
        r[half] = (s8x16)((v | (h & 0x30)) - 32);
    }
    return (block){r[0], r[1]};
}

INLINE i32x4 product(block w, const int8_t *x) {
    return add_products(add_products((i32x4){0}, w.a, (s8x16)bytes16(x)), w.b, (s8x16)bytes16(x + 16));
}

/* 4 x 4 numbers, turned: rows become columns. */
INLINE void turn(i32x4 *r) {
    const i32x4 a = __builtin_shufflevector(r[0], r[1], 0, 4, 1, 5), b = __builtin_shufflevector(r[2], r[3], 0, 4, 1, 5);
    const i32x4 c = __builtin_shufflevector(r[0], r[1], 2, 6, 3, 7), d = __builtin_shufflevector(r[2], r[3], 2, 6, 3, 7);
    r[0] = __builtin_shufflevector(a, b, 0, 1, 4, 5), r[1] = __builtin_shufflevector(a, b, 2, 3, 6, 7);
    r[2] = __builtin_shufflevector(c, d, 0, 1, 4, 5), r[3] = __builtin_shufflevector(c, d, 2, 3, 6, 7);
}

/* The four numbers of each of s[0..4] added up. */
INLINE f32x4 fold(i32x4 *s) {
    turn(s);
    return __builtin_convertvector(s[0] + s[1] + s[2] + s[3], f32x4);
}
INLINE float total(f32x4 v) { return (v[0] + v[2]) + (v[1] + v[3]); }

INLINE float row32(int type, int64_t size, const unsigned char *p, int64_t k, const sct_row8 *x) {
    const int64_t ahead = sct_tune.ahead;
    const bool min = type == SCT_Q4_1 || type == SCT_Q5_1;
    const int64_t n = k / 32;
    f32x4 sum = {0};
    for (int64_t b = 0; b < n; b += 4) { /* four sums are folded into one vector and scaled at once */
        const unsigned char *q = p + b * size;
        const int count = n - b < 4 ? (int)(n - b) : 4;
        if (count == 4)
            for (int64_t i = 0; i < 4 * size; i += 64) __builtin_prefetch(q + ahead + i);
        i32x4 s[4] = {{0}};
        f32x4 d = {0}, low = {0};
        for (int i = 0; i < count; i++) {
            s[i] = product(numbers(type, q + i * size), x->q + 32 * (b + i));
            d[i] = f16(q + i * size);
            if (min) low[i] = f16(q + i * size + 2);
        }
        /* Behind the last block there are zeros for four more (row8_in). */
        sum += fold(s) * (d * floats4(x->s + b));
        if (min) sum += low * floats4(x->sum + b);
    }
    return total(sum);
}

INLINE float row_q4_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    const int64_t ahead = sct_tune.ahead;
    f32x4 sum = {0};
    for (int64_t b = 0; b < k / 32; b += 8, p += 144) {
        for (int i = 0; i < 144; i += 64) __builtin_prefetch(p + ahead + i);
        const float d = f16(p), dmin = f16(p + 2);
        for (int g = 0; g < 8; g += 4) {
            i32x4 s[4], scale = {0}, min = {0};
            for (int i = 0; i < 4; i++) {
                int a, m;
                s[i] = product(numbers_q4_k(p, g + i, &a, &m), x->q + 32 * (b + g + i));
                scale[i] = a, min[i] = m;
            }
            sum += fold(s) * (d * __builtin_convertvector(scale, f32x4) * floats4(x->s + b + g));
            sum -= dmin * __builtin_convertvector(min, f32x4) * floats4(x->sum + b + g);
        }
    }
    return total(sum);
}

INLINE float row_q6_k(const unsigned char *p, int64_t k, const sct_row8 *x) {
    const int64_t ahead = sct_tune.ahead;
    f32x4 sum = {0};
    for (int64_t b = 0; b < k / 32; b += 8, p += 210) {
        for (int i = 0; i < 210; i += 64) __builtin_prefetch(p + ahead + i);
        const float d = f16(p + 208);
        for (int j = 0; j < 8; j += 2) {
            i32x4 s[4], scale = {0};
            f32x4 of = {0};
            for (int i = 0; i < 2; i++) {
                const block w = numbers_q6_k(p, j + i);
                const int8_t *v = x->q + 32 * (b + j + i);
                s[2 * i] = add_products((i32x4){0}, w.a, (s8x16)bytes16(v));
                s[2 * i + 1] = add_products((i32x4){0}, w.b, (s8x16)bytes16(v + 16));
                for (int h = 0; h < 2; h++) scale[2 * i + h] = (int8_t)p[192 + 2 * (j + i) + h], of[2 * i + h] = x->s[b + j + i];
            }
            sum += fold(s) * (d * __builtin_convertvector(scale, f32x4) * of);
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

/* ---- a strip: 16 rows of weights side by side (see below) ---- */

/* What 32 columns of 16 rows become: 4 numbers of the first row, 4 of the second, and so on. A scale belongs to 32
 * numbers of a row, or to 16 (Q6_K). */
typedef struct tile {
    float scale[2][16];
    int32_t start[2][16]; /* takes away what the 128 adds (below), or 0 */
    float min[16];
    int8_t w[8][16][4];
} tile;

static bool halves_scaled(int type) { return type == SCT_Q6_K; }
static bool has_min(int type) { return type == SCT_Q4_K || type == SCT_Q4_1 || type == SCT_Q5_1; }

INLINE void strip_of(int type, const unsigned char *w, int64_t bytes, int rows, int64_t k, tile *t) {
    const int64_t step = sct_packed_bytes(type, 256) / 8;
    for (int64_t b = 0; b < k / 32; b++, t++) {
        memset(t, 0, rows < 16 ? sizeof *t : offsetof(tile, w));
        for (int four = 0; four < rows; four += 4) {
            i32x4 r[2][4] = {{{0}}};
            for (int at = four; at < four + 4 && at < rows; at++) {
                const unsigned char *row = w + at * bytes, *p = row + b * step;
                __builtin_prefetch(p + 320);
                block v;
                if (type == SCT_Q4_K) {
                    int scale, min;
                    p = row + b / 8 * 144;
                    v = numbers_q4_k(p, (int)(b % 8), &scale, &min);
                    t->scale[0][at] = f16(p) * (float)scale;
                    t->min[at] = -f16(p + 2) * (float)min;
                } else if (type == SCT_Q6_K) {
                    p = row + b / 8 * 210;
                    v = numbers_q6_k(p, (int)(b % 8));
                    for (int h = 0; h < 2; h++) t->scale[h][at] = f16(p + 208) * (float)(int8_t)p[192 + 2 * (b % 8) + h];
                } else {
                    v = numbers(type, p);
                    t->scale[0][at] = f16(p);
                    if (has_min(type)) t->min[at] = f16(p + 2);
                }
                r[0][at - four] = (i32x4)v.a, r[1][at - four] = (i32x4)v.b;
            }
            for (int h = 0; h < 2; h++) {
                turn(r[h]);
                for (int i = 0; i < 4; i++) memcpy(t->w[4 * h + i][four], &r[h][i], 16);
            }
        }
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

#ifdef FAST
/* ---- many rows of x: a product of matrices ----
 *
 * One instruction multiplies 4 numbers of a row of x with 4 numbers of each of 4, 8 or 16 rows of weights and adds up,
 * and nothing has to be folded afterwards. The VNNI instructions want one side without a sign: x + 128, and what that
 * adds is taken away again (`start`). The other ways need no such thing. */
#if defined(__AVX512F__) && defined(__AVX512VNNI__)
#define WIDE 64
#elif defined(__AVX2__)
#define WIDE 32
#else
#define WIDE 16
#endif
#define PARTS (64 / WIDE) /* vectors for the 16 rows of a strip */
/* A loop that is written out completely: the sums of a tile have to stay in registers. */
#if defined(__clang__)
#define UNROLLED _Pragma("clang loop unroll(full)")
#else
#define UNROLLED _Pragma("GCC unroll 16")
#endif
/* The same for each of them. Written out and not as a loop: a compiler unrolls only the innermost loop completely, and
 * that has to be the one over the rows of x, or the sums do not stay in registers. */
#define PART(v, ...) { enum { v }; __VA_ARGS__ }
#if WIDE == 64
#define EACH_PART(v, ...) { PART(v = 0, __VA_ARGS__) }
#elif WIDE == 32
#define EACH_PART(v, ...) { PART(v = 0, __VA_ARGS__) PART(v = 1, __VA_ARGS__) }
#else
#define EACH_PART(v, ...) \
    { PART(v = 0, __VA_ARGS__) PART(v = 1, __VA_ARGS__) PART(v = 2, __VA_ARGS__) PART(v = 3, __VA_ARGS__) }
#endif
typedef int32_t wide_i __attribute__((vector_size(WIDE), aligned(4), may_alias)); /* also over bytes */
typedef float wide_f __attribute__((vector_size(WIDE), aligned(4)));

/* `to` plus the products of four numbers of x, at `at`, with a vector of weights. `positive`: no weight has a sign. */
INLINE wide_i add_four(wide_i to, const sct_row8 *x, int64_t at, wide_i w, bool positive) {
    int32_t four;
#if defined(WITH_VNNI)
    /* One side has to be without a sign: the weights, or x + 128 (then `start` takes away what that adds). */
    memcpy(&four, positive ? (const char *)x->q + at : (const char *)x->u + at, 4);
#if WIDE == 64
    const __m512i v = _mm512_set1_epi32(four);
    return (wide_i)_mm512_dpbusd_epi32((__m512i)to, positive ? (__m512i)w : v, positive ? v : (__m512i)w);
#else
    const __m256i v = _mm256_set1_epi32(four);
#if defined(__AVXVNNI__)
    return (wide_i)_mm256_dpbusd_avx_epi32((__m256i)to, positive ? (__m256i)w : v, positive ? v : (__m256i)w);
#else
    return (wide_i)_mm256_dpbusd_epi32((__m256i)to, positive ? (__m256i)w : v, positive ? v : (__m256i)w);
#endif
#endif
#elif defined(__AVX2__)
    memcpy(&four, x->q + at, 4);
    const __m256i v = _mm256_set1_epi32(four), ones = _mm256_set1_epi16(1);
    if (positive) return to + (wide_i)_mm256_madd_epi16(_mm256_maddubs_epi16((__m256i)w, v), ones);
    int32_t size;
    memcpy(&size, x->a + at, 4);
    return to + (wide_i)_mm256_madd_epi16(_mm256_maddubs_epi16(_mm256_set1_epi32(size), _mm256_sign_epi8((__m256i)w, v)), ones);
#else
    (void)positive;
    memcpy(&four, x->q + at, 4);
    return (wide_i)add_products((i32x4)to, (s8x16)w, (s8x16)(i32x4){four, four, four, four});
#endif
}

size_t sct_strip8_bytes(int64_t k) { return (size_t)(k / 32) * sizeof(tile); }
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

/* `m` rows of x (at most SCT_TILE_ROWS) times the 16 rows of a strip. The sums stay in registers. */
INLINE void tiles(const tile *t, int64_t k, const sct_row8 *x, int m, bool split, bool min, float *y, int64_t ldy) {
    wide_f f[SCT_TILE_ROWS][PARTS];
    UNROLLED
    for (int i = 0; i < m; i++) EACH_PART(v, f[i][v] = (wide_f){0};)
    for (int64_t b = 0; b < k / 32; b++, t++) {
        for (int g = 0; g < (split ? 2 : 1); g++) {
            const wide_i *start = (const wide_i *)t->start[g];
            const wide_f *scale = (const wide_f *)t->scale[g];
            wide_i a[SCT_TILE_ROWS][PARTS];
            UNROLLED
            for (int i = 0; i < m; i++) EACH_PART(v, a[i][v] = start[v];)
            const int from = split ? 4 * g : 0, to = split ? 4 * g + 4 : 8;
            UNROLLED
            for (int q = from; q < to; q++) {
                const wide_i *w = (const wide_i *)(const void *)t->w[q];
                UNROLLED
                for (int i = 0; i < m; i++) EACH_PART(v, a[i][v] = add_four(a[i][v], &x[i], 32 * b + 4 * q, w[v], min);)
            }
            UNROLLED
            for (int i = 0; i < m; i++)
                EACH_PART(v, f[i][v] += __builtin_convertvector(a[i][v], wide_f) * (scale[v] * x[i].s[b]);)
        }
        if (!min) continue;
        const wide_f *low = (const wide_f *)t->min;
        UNROLLED
        for (int i = 0; i < m; i++) EACH_PART(v, f[i][v] += low[v] * x[i].sum[b];)
    }
    for (int i = 0; i < m; i++) memcpy(y + i * ldy, f[i], sizeof f[i]);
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
#if SCT_TILE_ROWS > 2
        TILES_OF(3)
        TILES_OF(4)
#endif
#if SCT_TILE_ROWS > 4
        TILES_OF(5)
        TILES_OF(6)
#endif
#if SCT_TILE_ROWS > 6
        TILES_OF(7)
        TILES_OF(8)
        TILES_OF(9)
        TILES_OF(10)
        TILES_OF(11)
        TILES_OF(12)
#endif
    }
}

#else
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

#ifndef DOTS
void sct_dots8(int type, const void *row, int64_t k, const sct_row8 *x, int m, float *out) {
    for (int r = 0; r < m; r++) out[r] = sct_dot8(type, row, k, &x[r]);
}
#endif
