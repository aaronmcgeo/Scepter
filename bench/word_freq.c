/* Benchmark reference for bench/word_freq.scep, written by hand in C (open-addressing hash table). */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define WORDS 400000
#define PATH "word_freq_input.txt"
#define SLOTS (1 << 16)

static const char *syllables[10] = {"ka", "lo", "mi", "ne", "su", "ta", "ri", "po", "de", "fu"};

static size_t word(int64_t k, char *out) {
    size_t n = 0;
    do {
        memcpy(out + n, syllables[k % 10], 2);
        n += 2;
        k /= 10;
    } while (k > 0);
    return n;
}

typedef struct { const char *w; size_t len; int64_t count; } Slot;
static Slot table[SLOTS];

static uint64_t hash(const char *s, size_t n) {
    uint64_t h = 1469598103934665603ull;
    for (size_t i = 0; i < n; i++) h = (h ^ (unsigned char)s[i]) * 1099511628211ull;
    return h;
}

static int less(const Slot *a, const char *b, size_t blen) {
    size_t n = a->len < blen ? a->len : blen;
    int c = memcmp(a->w, b, n);
    return c < 0 || (c == 0 && a->len < blen);
}

int main(void) {
    size_t cap = (size_t)WORDS * 16, len = 0;
    char *text = malloc(cap);
    int64_t state = 42;
    for (int64_t i = 0; i < WORDS; i++) {
        state = (state * 1103515245 + 12345) % 2147483648;
        int64_t s = state / 16;
        int64_t index = (s % 1000) * ((s / 1000) % 1000) / 100;
        len += word(index, text + len);
        text[len++] = i % 12 == 11 ? '\n' : ' ';
    }
    FILE *f = fopen(PATH, "wb");
    if (!f || fwrite(text, 1, len, f) != len) return 1;
    fclose(f);
    free(text);
    f = fopen(PATH, "rb");
    if (!f) return 1;
    fseek(f, 0, SEEK_END);
    int64_t size = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *back = malloc((size_t)size + 1);
    if (fread(back, 1, (size_t)size, f) != (size_t)size) return 1;
    fclose(f);
    int64_t words = 0, distinct = 0;
    for (int64_t i = 0; i < size;) {
        while (i < size && (back[i] == ' ' || back[i] == '\n' || back[i] == '\t' || back[i] == '\r')) i++;
        int64_t start = i;
        while (i < size && !(back[i] == ' ' || back[i] == '\n' || back[i] == '\t' || back[i] == '\r')) i++;
        if (i == start) break;
        size_t n = (size_t)(i - start);
        words++;
        uint64_t h = hash(back + start, n) & (SLOTS - 1);
        while (table[h].w && !(table[h].len == n && memcmp(table[h].w, back + start, n) == 0))
            h = (h + 1) & (SLOTS - 1);
        if (!table[h].w) {
            table[h] = (Slot){back + start, n, 0};
            distinct++;
        }
        table[h].count++;
    }
    printf("%lld %lld\n", (long long)words, (long long)distinct);
    for (int r = 0; r < 5; r++) {
        Slot *best = NULL;
        for (int64_t i = 0; i < SLOTS; i++) {
            Slot *s = &table[i];
            if (!s->w || s->count < 0) continue;
            if (!best || s->count > best->count || (s->count == best->count && less(s, best->w, best->len)))
                best = s;
        }
        printf("%d %.*s %lld\n", r + 1, (int)best->len, best->w, (long long)best->count);
        best->count = -best->count - 1; /* chosen: skip it from now on */
    }
    remove(PATH);
    free(back);
    return 0;
}
