/* sct_kmath.h: included by the generated kernels (kernels.c). The f32 functions are branch-free, so that
 * the C compiler turns a loop over them into vector instructions; the f64 ones are the C library's.
 * Polynomials: Cephes (S. L. Moshier). Errors stay within 3 units in the last place
 * (tools/tensor_test.py measures them). */
#ifndef SCT_KMATH_H
#define SCT_KMATH_H

#include <math.h>

#include "sct_tensor.h"

/* No iteration of a kernel depends on another one, even when it writes over one of its inputs. */
#if defined(__clang__)
#pragma clang diagnostic ignored "-Wpass-failed" /* a loop that calls the C library stays as it is */
#define SCT_LOOP _Pragma("clang loop vectorize(assume_safety)")
#else
#define SCT_LOOP _Pragma("GCC ivdep")
#endif
#define SCT_K static inline SCT_UNUSED

SCT_K float sct_bits_f32(int32_t i) {
    union { int32_t i; float f; } u = {i};
    return u.f;
}
SCT_K int32_t sct_f32_bits(float f) {
    union { float f; int32_t i; } u = {f};
    return u.i;
}

SCT_K float sct_k_exp_f32(float x) {
    /* What is not a number becomes one here: it must not be converted to an integer below. */
    float c = x > -104.0f ? (x < 89.0f ? x : 89.0f) : -104.0f;
    float k = c * 1.44269504088896341f + 12582912.0f; /* adding 1.5 * 2^23 rounds to a whole number */
    k -= 12582912.0f;
    float r = c - k * 0.693359375f + k * 2.12194440e-4f, z = r * r;
    float y = ((((1.9875691500e-4f * r + 1.3981999507e-3f) * r + 8.3334519073e-3f) * r +
                4.1665795894e-2f) * r + 1.6666665459e-1f) * r + 5.0000001201e-1f;
    y = y * z + r + 1.0f;
    int32_t n = (int32_t)k, half = n >> 1;
    y = y * sct_bits_f32((half + 127) << 23) * sct_bits_f32((n - half + 127) << 23);
    return x != x ? x : y;
}

SCT_K float sct_k_log_f32(float x) {
    float s = x < 1.17549435e-38f ? x * 8388608.0f : x;
    int32_t i = sct_f32_bits(s) - 0x3f3504f3;
    int32_t n = i >> 23;
    float e = (float)n - (x < 1.17549435e-38f ? 23.0f : 0.0f);
    float f = sct_bits_f32(sct_f32_bits(s) - (int32_t)((uint32_t)n << 23)) - 1.0f, z = f * f;
    float y = (((((((7.0376836292e-2f * f - 1.1514610310e-1f) * f + 1.1676998740e-1f) * f -
                   1.2420140846e-1f) * f + 1.4249322787e-1f) * f - 1.6668057665e-1f) * f +
                2.0000714765e-1f) * f - 2.4999993993e-1f) * f + 3.3333331174e-1f;
    y = y * f * z - 2.12194440e-4f * e - 0.5f * z;
    y = f + y + 0.693359375f * e;
    y = x == INFINITY ? x : y;
    y = x == 0.0f ? -INFINITY : y;
    return x < 0.0f || x != x ? NAN : y;
}

SCT_K float sct_k_tanh_f32(float x) {
    float a = fabsf(x), z = x * x;
    float small = ((((-5.70498872745e-3f * z + 2.06390887954e-2f) * z - 5.37397155531e-2f) * z +
                    1.33314422036e-1f) * z - 3.33332819422e-1f) * z * x + x;
    float big = 1.0f - 2.0f / (sct_k_exp_f32(2.0f * (a > 20.0f ? 20.0f : a)) + 1.0f);
    big = x < 0.0f ? -big : big;
    float y = a < 0.625f ? small : big;
    return x != x ? x : y;
}

/* sin(x + q * pi/2). Good for |x| up to 10^9; not a number for infinity. */
SCT_K float sct_k_sincos_f32(float x, int32_t q) {
    /* Larger numbers would not fit the integer below, and their sine means nothing anyway. */
    double d = fabsf(x) < 3e9f ? (double)x : 0.0, k = d * 0.63661977236758134 + 6755399441055744.0;
    k -= 6755399441055744.0;
    float r = (float)(d - k * 1.5707963267948966), z = r * r;
    q += (int32_t)k;
    float s = ((-1.9515295891e-4f * z + 8.3321608736e-3f) * z - 1.6666654611e-1f) * z * r + r;
    float c = ((2.443315711809948e-5f * z - 1.388731625493765e-3f) * z + 4.166664568298827e-2f) * z * z -
              0.5f * z + 1.0f;
    float y = q & 1 ? c : s;
    return (q & 2 ? -y : y) + (x - x);
}
SCT_K float sct_k_sin_f32(float x) { return sct_k_sincos_f32(x, 0); }
SCT_K float sct_k_cos_f32(float x) { return sct_k_sincos_f32(x, 1); }

/* erf(x), where `e` is exp(-x * x). */
SCT_K float sct_erf_with(float x, float e) {
    float a = fabsf(x), z = x * x;
    float small = (((((7.853861353153693e-5f * z - 8.010193625184903e-4f) * z + 5.188327685732524e-3f) * z -
                     2.685381193529856e-2f) * z + 1.128358514861418e-1f) * z - 3.761262582423300e-1f) * z +
                  1.128379165726710f;
    small *= x;
    float b = a < 1.0f ? 1.0f : a > 10.0f ? 10.0f : a, q = 1.0f / b, y = q * q;
    float p = (((((((2.326819970068386e-2f * y - 1.387039388740657e-1f) * y + 3.687424674597105e-1f) * y -
                   5.824733027278666e-1f) * y + 6.210004621745983e-1f) * y - 4.944515323274145e-1f) * y +
                3.404879937665872e-1f) * y - 2.741127028184656e-1f) * y + 5.638259427386472e-1f;
    float r = ((((((-1.047766399936249e+1f * y + 1.297719955372516e+1f) * y - 7.495518717768503f) * y +
                  2.921019019210786f) * y - 1.015265279202700f) * y + 4.218463358204948e-1f) * y -
               2.820767439740514e-1f) * y + 5.641895067754075e-1f;
    float big = 1.0f - e * q * (b < 2.0f ? p : r);
    big = x < 0.0f ? -big : big;
    float v = a < 1.0f ? small : big;
    return x != x ? x : v;
}

SCT_K float sct_k_erf_f32(float x) { return sct_erf_with(x, sct_k_exp_f32(-x * x)); }

/* x * P(Z <= x) for a normal Z, and its derivative P(Z <= x) + x * density(x). */
SCT_K float sct_k_gelu_f32(float x) {
    return x * 0.5f * (1.0f + sct_k_erf_f32(x * 0.70710678118654752f));
}
SCT_K float sct_k_gelu_slope_f32(float x) {
    float u = x * 0.70710678118654752f, e = sct_k_exp_f32(-u * u);
    return 0.5f * (1.0f + sct_erf_with(u, e)) + x * e * 0.39894228040143268f;
}
SCT_K float sct_k_sqrt_f32(float x) { return sqrtf(x); }
SCT_K float sct_k_rsqrt_f32(float x) { return 1.0f / sqrtf(x); }
SCT_K float sct_k_floor_f32(float x) { return floorf(x); }
SCT_K float sct_k_abs_f32(float x) { return fabsf(x); }
SCT_K float sct_k_pow_f32(float x, float y) { return (float)pow((double)x, (double)y); }
SCT_K double sct_k_exp_f64(double x) { return exp(x); }
SCT_K double sct_k_log_f64(double x) { return log(x); }
SCT_K double sct_k_tanh_f64(double x) { return tanh(x); }
SCT_K double sct_k_sin_f64(double x) { return sin(x); }
SCT_K double sct_k_cos_f64(double x) { return cos(x); }
SCT_K double sct_k_erf_f64(double x) { return erf(x); }
SCT_K double sct_k_gelu_f64(double x) { return x * 0.5 * (1.0 + erf(x * 0.7071067811865476)); }
SCT_K double sct_k_gelu_slope_f64(double x) {
    return 0.5 * (1.0 + erf(x * 0.7071067811865476)) + x * exp(-0.5 * x * x) * 0.3989422804014327;
}
SCT_K double sct_k_sqrt_f64(double x) { return sqrt(x); }
SCT_K double sct_k_rsqrt_f64(double x) { return 1.0 / sqrt(x); }
SCT_K double sct_k_floor_f64(double x) { return floor(x); }
SCT_K double sct_k_abs_f64(double x) { return fabs(x); }
SCT_K double sct_k_pow_f64(double x, double y) { return pow(x, y); }
SCT_K int32_t sct_k_abs_i32(int32_t x) { return x < 0 ? -x : x; }
SCT_K int64_t sct_k_abs_i64(int64_t x) { return x < 0 ? -x : x; }

#endif
