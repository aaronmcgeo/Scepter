/* A second C reference for bench/matmul2d.scep: the matrices are built the way Scepter builds a
 * list[list[f64]] (a header {data, len, cap} per row, rows reached through pointers), so the cost of
 * that layout can be told apart from the cost of Scepter's bounds checks.
 *   cc ...             no checks
 *   cc -DCHECKED ...   the same bounds checks Scepter makes (an index outside the list stops the program)
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#define N 256
#define REPS 10

typedef struct list {
    double *data;
    int64_t len;
    int64_t cap;
} list;

typedef struct matrix {
    list **data;
    int64_t len;
    int64_t cap;
} matrix;

#ifdef CHECKED
#define CHECK(i, len) ((uint64_t)(i) >= (uint64_t)(len) ? (abort(), 0) : 0)
#else
#define CHECK(i, len) 0
#endif

static matrix *make(int64_t seed) {
    matrix *m = malloc(sizeof *m);
    m->data = malloc(N * sizeof *m->data);
    m->len = m->cap = N;
    for (int64_t i = 0; i < N; i++) {
        list *row = malloc(sizeof *row);
        row->data = malloc(N * sizeof *row->data);
        row->len = row->cap = N;
        for (int64_t j = 0; j < N; j++) row->data[j] = (double)((i * 31 + j * 17 + seed) % 101) / 16.0;
        m->data[i] = row;
    }
    return m;
}

#define AT(m, i, j) (CHECK((i), (m)->len), CHECK((j), (m)->data[(i)]->len), (m)->data[(i)]->data[(j)])

static void multiply(matrix *a, matrix *b, matrix *c) {
    for (int64_t i = 0; i < N; i++)
        for (int64_t j = 0; j < N; j++) {
            double s = 0.0;
            for (int64_t k = 0; k < N; k++) s += AT(a, i, k) * AT(b, k, j);
            (void)CHECK(i, c->len);
            (void)CHECK(j, c->data[i]->len);
            c->data[i]->data[j] = s;
        }
}

int main(void) {
    matrix *a = make(1), *b = make(2), *c = make(0);
    for (int r = 0; r < REPS; r++) multiply(a, b, c);
    double total = 0.0;
    for (int64_t i = 0; i < N; i++)
        for (int64_t j = 0; j < N; j++) total += c->data[i]->data[j];
    printf("%.17g %.17g %.17g\n", total, c->data[0]->data[0], c->data[N - 1]->data[N - 1]);
    return 0;
}
