/* Benchmark reference for bench/mandelbrot.scep, written by hand in C. */
#include <stdio.h>

#define SIZE 1000
#define LIMIT 100

int main(void) {
    long inside = 0, total = 0;
    for (long y = 0; y < SIZE; y++) {
        double ci = 2.0 * (double)y / (double)SIZE - 1.0;
        for (long x = 0; x < SIZE; x++) {
            double cr = 2.5 * (double)x / (double)SIZE - 2.0, zr = 0.0, zi = 0.0;
            long n = 0;
            while (n < LIMIT && zr * zr + zi * zi <= 4.0) {
                double t = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = t;
                n++;
            }
            if (n == LIMIT) inside++;
            total += n;
        }
    }
    printf("%ld %ld\n", inside, total);
    return 0;
}
