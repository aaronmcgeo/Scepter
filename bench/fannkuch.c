/* Benchmark reference for bench/fannkuch.scep, written by hand in C. */
#include <stdio.h>

#define N 10

int main(void) {
    long perm1[N], perm[N], count[N] = {0};
    for (int i = 0; i < N; i++) perm1[i] = i;
    long max_flips = 0, checksum = 0, sign = 1, r = N;
    for (;;) {
        while (r != 1) {
            count[r - 1] = r;
            r--;
        }
        for (int i = 0; i < N; i++) perm[i] = perm1[i];
        long flips = 0, k = perm[0];
        while (k != 0) {
            for (long lo = 0, hi = k; lo < hi; lo++, hi--) {
                long t = perm[lo];
                perm[lo] = perm[hi];
                perm[hi] = t;
            }
            flips++;
            k = perm[0];
        }
        if (flips > max_flips) max_flips = flips;
        checksum += sign * flips;
        sign = -sign;
        for (;;) {
            if (r == N) {
                printf("%ld %ld\n", checksum, max_flips);
                return 0;
            }
            long p0 = perm1[0];
            for (long i = 0; i < r; i++) perm1[i] = perm1[i + 1];
            perm1[r] = p0;
            if (--count[r] > 0) break;
            r++;
        }
    }
}
