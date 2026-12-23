/* Times sct_t_matmul on the shapes the small GPT uses, so the block sizes can be tried quickly:
 *
 *   gcc -std=c11 -O3 -march=native -ffp-contract=fast -fno-math-errno -fno-trapping-math -fwrapv \
 *       -DSCT_RELEASE -DSCT_KC=512 -I runtime -I runtime/tensor bench/phase4/gemm_bench.c \
 *       runtime/scepter_rt.c runtime/tensor/sct_tensor.c runtime/tensor/sct_kernels.c \
 *       runtime/tensor/sct_grad.c runtime/tensor/sct_file.c -lm -pthread -o gemm_bench
 *
 * Each line: the shape, the best of N runs in ms, and billions of multiply-adds per second. */
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#include "sct_tensor.h"

#ifdef _WIN32
#include <windows.h>
static double now(void) {
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart;
}
#else
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec * 1e-9;
}
#endif

/* [batch, m, k] @ [batch, k, n], with a batch of 1 written as a plain matrix. */
static void run(const char *what, int64_t batch, int64_t m, int64_t k, int64_t n, int64_t runs) {
    int64_t sa[3] = {batch, m, k}, sb[3] = {batch, k, n};
    int from = batch == 1 ? 1 : 0;
    sct_tensor a = sct_t_random(1, 1, sa + from, 3 - from, SCT_CPU);
    sct_tensor b = sct_t_random(1, 2, sb + from, 3 - from, SCT_CPU);
    double best = 1e9, total = 0;
    for (int64_t i = 0; i < runs + 2; i++) {
        double t = now();
        sct_tensor c = sct_t_matmul(a, b, NULL);
        t = now() - t;
        sct_drop(&c->hdr);
        if (i < 2) continue; /* warm up */
        if (t < best) best = t;
        total += t;
    }
    double macs = (double)(batch * m * k * n);
    printf("%-34s %8.2f ms %7.1f G/s  (mean %7.1f)\n", what, best * 1e3, macs / best / 1e9,
           macs / (total / (double)runs) / 1e9);
    sct_drop(&a->hdr);
    sct_drop(&b->hdr);
}

/* The same product, but every run reads matrices it has not touched for a while, as in a real network
 * where each result comes from the operation before it. */
static void run_cold(const char *what, int64_t m, int64_t k, int64_t n, int64_t runs) {
    enum { COPIES = 6 };
    int64_t sa[2] = {m, k}, sb[2] = {k, n};
    sct_tensor a[COPIES], b[COPIES];
    for (int i = 0; i < COPIES; i++) {
        a[i] = sct_t_random(1, i + 1, sa, 2, SCT_CPU);
        b[i] = sct_t_random(1, i + 100, sb, 2, SCT_CPU);
    }
    double best = 1e9, total = 0;
    for (int64_t i = 0; i < runs + 2; i++) {
        int w = (int)(i % COPIES);
        double t = now();
        sct_tensor c = sct_t_matmul(a[w], b[w], NULL);
        t = now() - t;
        sct_drop(&c->hdr);
        if (i < 2) continue;
        if (t < best) best = t;
        total += t;
    }
    double macs = (double)(m * k * n);
    printf("%-34s %8.2f ms %7.1f G/s  (mean %7.1f)\n", what, best * 1e3, macs / best / 1e9,
           macs / (total / (double)runs) / 1e9);
    for (int i = 0; i < COPIES; i++) {
        sct_drop(&a[i]->hdr);
        sct_drop(&b[i]->hdr);
    }
}

/* A batch of products with one shared matrix on the right, the shape a layer of a network makes. With
 * `view` the left side is a transposed view instead of a plain block of memory. */
static void run_batched(const char *what, int64_t batch, int64_t m, int64_t k, int64_t n, int view,
                        int64_t runs) {
    /* view 2: the matrix on the right is transposed, as `x @ w.transpose(0, 1)` makes it. */
    int64_t sa[3] = {batch, m, k}, flipped[3] = {batch, k, m}, sb[2] = {k, n};
    sct_tensor made = sct_t_random(1, 1, view ? flipped : sa, 3, SCT_CPU);
    sct_tensor a = view ? sct_t_transpose(made, -2, -1, NULL) : sct_t_share(made);
    int64_t sbt[2] = {n, k};
    sct_tensor madeb = sct_t_random(1, 2, view == 2 ? sbt : sb, 2, SCT_CPU);
    sct_tensor b = view == 2 ? sct_t_transpose(madeb, 0, 1, NULL) : sct_t_share(madeb);
    double best = 1e9;
    for (int64_t i = 0; i < runs + 2; i++) {
        double t = now();
        sct_tensor c = sct_t_matmul(a, b, NULL);
        t = now() - t;
        sct_drop(&c->hdr);
        if (i >= 2 && t < best) best = t;
    }
    double macs = (double)(batch * m * k * n);
    printf("%-34s %8.2f ms %7.1f G/s\n", what, best * 1e3, macs / best / 1e9);
    sct_drop(&a->hdr);
    sct_drop(&made->hdr);
    sct_drop(&b->hdr);
    sct_drop(&madeb->hdr);
}

int main(int argc, char **argv) {
    int64_t runs = argc > 1 ? atoi(argv[1]) : 20;
    printf("blocks: %s\n", argc > 2 ? argv[2] : "the defaults of sct_kernels.c");
    /* What the GPT's layers do, as the profile reports them. */
    run("qkv: [2048, 192] @ [192, 576]", 1, 2048, 192, 576, runs);
    run("out: [2048, 192] @ [192, 192]", 1, 2048, 192, 192, runs);
    run("up:  [2048, 192] @ [192, 768]", 1, 2048, 192, 768, runs);
    run("down:[2048, 768] @ [768, 192]", 1, 2048, 768, 192, runs);
    run("head:[2048, 192] @ [192, 65]", 1, 2048, 192, 65, runs);
    run("scores: 96 x [128, 32] @ [32, 128]", 96, 128, 32, 128, runs);
    run("values: 96 x [128, 128] @ [128, 32]", 96, 128, 128, 32, runs);
    run("square 1024", 1, 1024, 1024, 1024, runs);
    run("square 512", 1, 512, 512, 512, runs);
    printf("\nthe same, but reading matrices that are not in the caches:\n");
    run_cold("qkv: [2048, 192] @ [192, 576]", 2048, 192, 576, runs);
    run_cold("up:  [2048, 192] @ [192, 768]", 2048, 192, 768, runs);
    run_cold("down:[2048, 768] @ [768, 192]", 2048, 768, 192, runs);
    printf("\na batch of products with one matrix on the right:\n");
    run_batched("16 x [128, 768] @ [768, 192] block", 16, 128, 768, 192, 0, runs);
    run_batched("16 x [128, 768] @ [768, 192] view ", 16, 128, 768, 192, 1, runs);
    run_batched("16 x [128, 192] @ [192, 768] block", 16, 128, 192, 768, 0, runs);
    run_batched("16 x [128, 192] @ [192, 768] view ", 16, 128, 192, 768, 1, runs);
    run_batched("16 x [128, 768] @ [768, 192] w^T  ", 16, 128, 768, 192, 2, runs);
    run_batched("16 x [128, 192] @ [192, 768] w^T  ", 16, 128, 192, 768, 2, runs);
    run_batched("16 x [128, 192] @ [192, 576] w^T  ", 16, 128, 192, 576, 2, runs);
    return 0;
}
