/* What this machine can do at most: reading memory (GB/s) and multiplying and adding f32 (GFLOP/s), with 1 to 8 threads
 * or as many as asked for. The numbers of language models are shown as a part of these (tools/llm_speed.py).
 *
 *     clang -O3 -march=native -pthread bench/llm/limits.c -o limits && ./limits [threads]
 *
 * Both are measured with the simplest loop that does only this. Work is handed out in small pieces, so that fast and
 * slow cores finish together. The best of 7 rounds counts. */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef float vec __attribute__((vector_size(32)));
typedef uint64_t bits __attribute__((vector_size(32)));
#define SIZE ((int64_t)1 << 30)
#define PIECE ((int64_t)1 << 20)
#define STEPS 2000000 /* of the arithmetic, in a piece */

static char *memory;
static int64_t next_piece, pieces;
static int reading;
static volatile uint64_t sink;
static volatile float sink_f;

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec * 1e-9;
}

static void read_piece(const char *p) {
    bits s[4];
    memset(s, 0, sizeof s);
    for (int64_t i = 0; i < PIECE; i += 128) {
        __builtin_prefetch(p + i + 1024);
        __builtin_prefetch(p + i + 1088);
        for (int k = 0; k < 4; k++) s[k] ^= *(const bits *)(p + i + 32 * k);
    }
    s[0] ^= s[1] ^ s[2] ^ s[3];
    sink = s[0][0] ^ s[0][1] ^ s[0][2] ^ s[0][3];
}

/* 12 independent sums: enough to keep every multiplier busy. */
static void multiply_piece(void) {
    vec s[12];
    const vec a = {1e-9f, 1e-9f, 1e-9f, 1e-9f, 1e-9f, 1e-9f, 1e-9f, 1e-9f};
    vec b = {0.5f, 0.5f, 0.5f, 0.5f, 0.5f, 0.5f, 0.5f, 0.5f};
    memset(s, 0, sizeof s);
    __asm__ volatile("" : "+x"(b));
    for (int64_t i = 0; i < STEPS; i++)
#pragma GCC unroll 12
        for (int k = 0; k < 12; k++) s[k] = s[k] * b + a;
    for (int k = 1; k < 12; k++) s[0] += s[k];
    sink_f = s[0][0];
}

static void *work(void *arg) {
    (void)arg;
    for (;;) {
        int64_t i = __atomic_fetch_add(&next_piece, 1, __ATOMIC_RELAXED);
        if (i >= pieces) return NULL;
        if (reading) read_piece(memory + i * PIECE);
        else multiply_piece();
    }
}

static double best(int threads) {
    double seconds = 1e9;
    for (int round = 0; round < 7; round++) {
        pthread_t t[256];
        next_piece = 0;
        double start = now();
        for (int i = 1; i < threads; i++) pthread_create(&t[i], NULL, work, NULL);
        work(NULL);
        for (int i = 1; i < threads; i++) pthread_join(t[i], NULL);
        double s = now() - start;
        if (s < seconds) seconds = s;
    }
    return seconds;
}

int main(int argc, char **argv) {
    int most = argc > 1 ? atoi(argv[1]) : 8;
    if (most < 1 || most > 256) most = 8;
    memory = (char *)malloc((size_t)SIZE + 64);
    if (memory == NULL) return 1;
    memory += 64 - (uintptr_t)memory % 64;
    /* Different everywhere: the system can merge pages with the same contents, and then they fit the cache. */
    for (int64_t i = 0; i < SIZE / 8; i++) ((int64_t *)(void *)memory)[i] = i * 0x9E3779B97F4A7C1;
    for (int threads = 1; threads <= most; threads++) {
        reading = 1, pieces = SIZE / PIECE;
        double gb = (double)SIZE / best(threads) / 1e9;
        reading = 0, pieces = 24 * threads;
        double flops = (double)pieces * STEPS * 12 * 8 * 2 / best(threads) / 1e9;
        printf("%d %.1f %.0f\n", threads, gb, flops);
        fflush(stdout);
    }
    return 0;
}
