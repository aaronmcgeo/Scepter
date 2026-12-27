/* How fast the processor runs right now, in GHz, for the tables of tools/llm_speed.py: a laptop that is hot, on battery or saving power
 * runs slower, and that explains many a strange number.
 *
 *     clang -O2 bench/llm/clock.c -o clock && ./clock
 *
 * Multiplications of which each needs the result of the last one take 3 cycles on every x86-64 processor since 2008 and on current ARM
 * ones. It takes about 4 milliseconds, and the fastest of five rounds counts. */
#include <stdint.h>
#include <stdio.h>
#include <time.h>

static double now(void) {
    struct timespec t;
    timespec_get(&t, TIME_UTC);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

int main(int argc, char **argv) {
    (void)argv;
    const int64_t rounds = 200000;
    volatile uint64_t keep;
    double best = 0;
    for (int i = 0; i < 5; i++) {
        uint64_t x = (uint64_t)argc, by = 3;
        const double from = now();
        for (int64_t r = 0; r < rounds; r++)
            for (int k = 0; k < 4; k++) {
#if defined(__x86_64__)
                __asm__ volatile("imulq %1, %0" : "+r"(x) : "r"(by));
#elif defined(__aarch64__)
                __asm__ volatile("mul %0, %0, %1" : "+r"(x) : "r"(by));
#else
                x *= by;
#endif
            }
        const double ghz = 3.0 * 4.0 * (double)rounds / (now() - from) / 1e9;
        if (ghz > best) best = ghz;
        keep = x;
    }
    (void)keep;
    printf("%.2f\n", best);
}
