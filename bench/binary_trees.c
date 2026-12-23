/* Benchmark reference for bench/binary_trees.scep, written by hand in C (malloc and free). */
#include <stdio.h>
#include <stdlib.h>

#define MAX_DEPTH 16

typedef struct Node { struct Node *left, *right; } Node;

static Node *build(int depth) {
    Node *n = malloc(sizeof *n);
    if (depth == 0) {
        n->left = n->right = NULL;
    } else {
        n->left = build(depth - 1);
        n->right = build(depth - 1);
    }
    return n;
}

static long count(const Node *n) {
    long total = 1;
    if (n->left) total += count(n->left);
    if (n->right) total += count(n->right);
    return total;
}

static void destroy(Node *n) {
    if (n->left) destroy(n->left);
    if (n->right) destroy(n->right);
    free(n);
}

int main(void) {
    Node *stretch = build(MAX_DEPTH + 1);
    printf("stretch %d %ld\n", MAX_DEPTH + 1, count(stretch));
    destroy(stretch);
    Node *long_lived = build(MAX_DEPTH);
    for (int d = 4; d <= MAX_DEPTH; d += 2) {
        long iterations = 1L << (MAX_DEPTH - d + 4), checks = 0;
        for (long i = 0; i < iterations; i++) {
            Node *t = build(d);
            checks += count(t);
            destroy(t);
        }
        printf("%ld %d %ld\n", iterations, d, checks);
    }
    printf("long lived %d %ld\n", MAX_DEPTH, count(long_lived));
    destroy(long_lived);
    return 0;
}
