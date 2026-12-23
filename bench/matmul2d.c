/* The hand-written C reference for bench/matmul2d.scep: plain double arrays, the same loop order. */
#include <stdint.h>
#include <stdio.h>

#define N 256
#define REPS 10

static double a[N][N], b[N][N], c[N][N];

static void make(double m[N][N], int64_t seed) {
    for (int64_t i = 0; i < N; i++)
        for (int64_t j = 0; j < N; j++)
            m[i][j] = (double)((i * 31 + j * 17 + seed) % 101) / 16.0;
}

static void multiply(void) {
    for (int64_t i = 0; i < N; i++)
        for (int64_t j = 0; j < N; j++) {
            double s = 0.0;
            for (int64_t k = 0; k < N; k++) s += a[i][k] * b[k][j];
            c[i][j] = s;
        }
}

int main(void) {
    make(a, 1);
    make(b, 2);
    make(c, 0);
    for (int r = 0; r < REPS; r++) multiply();
    double total = 0.0;
    for (int64_t i = 0; i < N; i++)
        for (int64_t j = 0; j < N; j++) total += c[i][j];
    printf("%.17g %.17g %.17g\n", total, c[0][0], c[N - 1][N - 1]);
    return 0;
}
