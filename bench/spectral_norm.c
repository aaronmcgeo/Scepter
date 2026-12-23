/* Benchmark reference for bench/spectral_norm.scep, written by hand in C. */
#include <math.h>
#include <stdio.h>

#define N 1000

static double a(long i, long j) { return 1.0 / (double)((i + j) * (i + j + 1) / 2 + i + 1); }

static void times(const double *v, double *out) {
    for (long i = 0; i < N; i++) {
        double s = 0.0;
        for (long j = 0; j < N; j++) s += a(i, j) * v[j];
        out[i] = s;
    }
}

static void times_transposed(const double *v, double *out) {
    for (long i = 0; i < N; i++) {
        double s = 0.0;
        for (long j = 0; j < N; j++) s += a(j, i) * v[j];
        out[i] = s;
    }
}

static void times_ata(const double *v, double *out, double *tmp) {
    times(v, tmp);
    times_transposed(tmp, out);
}

int main(void) {
    static double u[N], v[N], tmp[N];
    for (int i = 0; i < N; i++) u[i] = 1.0;
    for (int k = 0; k < 10; k++) {
        times_ata(u, v, tmp);
        times_ata(v, u, tmp);
    }
    double vbv = 0.0, vv = 0.0;
    for (int i = 0; i < N; i++) {
        vbv += u[i] * v[i];
        vv += v[i] * v[i];
    }
    printf("%.17g\n", sqrt(vbv / vv));
    return 0;
}
