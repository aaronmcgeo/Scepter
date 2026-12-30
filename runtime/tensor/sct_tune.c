/* sct_tune.c: settings for the processor that the program runs on (docs/tuning.md). When a program starts, they come from
 * the sizes of the caches, or from the file in which `scepter tune` has written what was fastest. */
#if !defined(_WIN32) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* clock_gettime */
#endif
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

#include <sys/stat.h>
#ifdef _WIN32
#include <direct.h>
#include <windows.h>
#else
#include <time.h>
#include <unistd.h>
#endif

#ifndef SCT_VERSION
#define SCT_VERSION "dev"
#endif

#define ANY_DISTANCE ((int64_t)1 << 40)
sct_settings sct_tune = {384, 4, 96, 65536, 1024, 32768, 0, 0, ANY_DISTANCE, 0, 0};
static const char *source = "the sizes of the caches";
static bool known = false; /* measured, now or before */
static unsigned kernels = 0; /* what they are made for */
static bool tied = false;    /* had the threads of a language model cores of their own when their number was measured? */

static int64_t between(int64_t x, int64_t low, int64_t high) { return x < low ? low : x > high ? high : x; }

/* `built`: what the kernels are made for. Their strips are as wide as two of their vectors. */
static void from_caches(unsigned built) {
    const sct_caches c = sct_cpu_caches();
    const int64_t l1 = c.l1 > 0 ? c.l1 : 32768, l2 = c.l2 > 0 ? c.l2 : 524288;
#if defined(__aarch64__)
    const int64_t strip = 16, high = 6;
    (void)built;
#else
    const int64_t strip = built & SCT_CPU_V4 ? 32 : built & SCT_CPU_V3 ? 16 : 8, high = built & SCT_CPU_V4 ? 12 : 6;
#endif
    /* A strip of the right matrix takes three quarters of the first-level cache; the strips of one task together less than
     * half of a thread's part of the second, and few rows, so that there are enough tasks for all threads. On an
     * i3-1215U these are the sizes that were fastest. With a small second level (256 KB on a Xeon of 2016) that would be only
     * 32 columns, and 96 were up to 7% faster (bench/phase6/kaggle-matmul-cause.md). */
    sct_tune.depth = between(l1 * 3 / 4 / (strip * 4) / 32 * 32, 128, 1024);
    sct_tune.rows = between(l2 / 14 / (sct_tune.depth * high * 4), 2, 32);
    sct_tune.columns = between(l2 * 2 / 7 / (sct_tune.depth * 4) / 32 * 32, 96, 512);
    /* Where rows are far apart, copying the left matrix first can pay off. Measured on two processors only, and the reason is not
     * known: with 256 KB for a core (that Xeon) products of 2,048 x 2,048 were 2% faster with the copy, with 512 KB and more (i3-1215U: 1.25 MB
     * for a fast core, 2 MB for four slow ones) 2 to 3% slower, and those of 1,536 6% (bench/phase6/kaggle-matmul-rounds.md). Up to 1,024 both
     * were as fast or faster without it. */
    sct_tune.in_place = c.l2_core > 0 && c.l2_core < 524288 ? 1024 : ANY_DISTANCE;
    sct_tune.block = 16384; /* one strip in most cases: larger blocks made reading with bf16 weights 5 to 11% slower */
}

/* ---- the file ---- */

#ifdef _WIN32
typedef wchar_t letter;
#define L_(text) L##text
#define join(to, n, ...) _snwprintf((to), (n), __VA_ARGS__)
#define open_file _wfopen
#define make_folder(p) _wmkdir(p)
#define variable _wgetenv
#define ANY L"%ls"
#else
typedef char letter;
#define L_(text) text
#define join(to, n, ...) snprintf((to), (n), __VA_ARGS__)
#define open_file fopen
#define make_folder(p) mkdir((p), 0755)
#define variable getenv
#define ANY "%s"
#endif
enum { PATH = 1024 };

/* Where the settings are kept; false: nowhere. SCEPTER_TUNE: another file, or "off". */
static bool file_name(letter *to, bool make) {
    const letter *own = variable(L_("SCEPTER_TUNE"));
    to[PATH - 1] = 0;
    if (own != NULL && own[0] != 0) {
        const int n = join(to, PATH - 1, ANY, own);
        return n > 0 && n < PATH - 1 && !(own[0] == 'o' && own[1] == 'f' && own[2] == 'f' && own[3] == 0);
    }
#ifdef _WIN32
    const letter *home = variable(L"LOCALAPPDATA");
    const letter *const folder = L"%ls\\Scepter", *const file = L"%ls\\Scepter\\tune.json";
#else
    const letter *home = getenv("XDG_CACHE_HOME");
    const letter *const folder = "%s/scepter", *const file = "%s/scepter/tune.json";
    letter cache[PATH];
    if (home == NULL || home[0] == 0) {
        const char *user = getenv("HOME");
        if (user == NULL || user[0] == 0) return false;
        const int n = snprintf(cache, sizeof cache, "%s/.cache", user);
        if (n < 0 || n >= PATH) return false;
        if (make) make_folder(cache);
        home = cache;
    }
#endif
    if (home == NULL || home[0] == 0) return false;
    if (make) {
        const int n = join(to, PATH - 1, folder, home);
        if (n < 0 || n >= PATH - 1) return false;
        make_folder(to);
    }
    const int n = join(to, PATH - 1, file, home);
    return n > 0 && n < PATH - 1;
}

/* The settings are for one version, one processor, one kind of kernels and one number of threads. */
static int whose(char *to, size_t size) {
    char name[96];
    snprintf(name, sizeof name, "%s", sct_cpu_name());
    for (char *p = name; *p != 0; p++)
        if (*p == '"' || *p == '\\' || (unsigned char)*p < 32) *p = ' ';
    return snprintf(to, size, "{\n  \"scepter\": \"%s\",\n  \"processor\": \"%s\",\n  \"kernels\": \"%s\",\n  \"threads\": %d,\n",
                    SCT_VERSION, name, sct_cpu_kernels, (int)sct_i_cores());
}

static double number(const char *text, const char *name, double other) {
    char key[48];
    snprintf(key, sizeof key, "\"%s\": ", name);
    const char *at = strstr(text, key);
    if (at == NULL) return other;
    char *end;
    const double v = strtod(at + strlen(key), &end);
    return end == at + strlen(key) || v != v || v < 0 || v > 1e15 ? other : v;
}

/* What `scepter tune --evolve` found is built into the program; while it searches, the sizes come from SCEPTER_SETTINGS,
 * for example "depth=256,rows=2". */
static void from_search(void) {
#ifdef SCT_SET_DEPTH
    sct_tune.depth = SCT_SET_DEPTH;
    sct_tune.rows = SCT_SET_ROWS;
    sct_tune.columns = SCT_SET_COLUMNS;
#endif
    const char *text = getenv("SCEPTER_SETTINGS");
    if (text == NULL) return;
    int64_t *const to[] = {&sct_tune.depth, &sct_tune.rows, &sct_tune.columns};
    static const char *const names[] = {"depth=", "rows=", "columns="};
    static const int64_t least[] = {32, 1, 32}, most[] = {8192, 1024, 8192};
    for (int i = 0; i < 3; i++) {
        const char *at = strstr(text, names[i]);
        if (at != NULL) *to[i] = between(strtoll(at + strlen(names[i]), NULL, 10), least[i], most[i]);
    }
}

/* False: there is no file for this processor. Whatever somebody writes into it, the sizes stay possible. */
static bool from_file(void) {
    letter path[PATH];
    if (!file_name(path, false)) return false;
    FILE *f = open_file(path, L_("rb"));
    if (f == NULL) return false;
    char text[2048], who[512];
    size_t n = 0;
    /* An editor may have put a \r in front of every \n. */
    for (int c; n < sizeof text - 1 && (c = getc(f)) != EOF;)
        if (c != '\r') text[n++] = (char)c;
    fclose(f);
    text[n] = 0;
    const int m = whose(who, sizeof who);
    if (strncmp(text, who, (size_t)m) != 0) return false;
    sct_settings *s = &sct_tune;
    s->depth = between((int64_t)number(text, "depth", (double)s->depth), 32, 8192);
    s->rows = between((int64_t)number(text, "rows", (double)s->rows), 1, 1024);
    s->columns = between((int64_t)number(text, "columns", (double)s->columns), 32, 8192) / 32 * 32;
    s->block = between((int64_t)number(text, "block", (double)s->block), 1024, 1 << 24);
    s->ahead = between((int64_t)number(text, "ahead", (double)s->ahead), 0, 65536);
    s->serial = between((int64_t)number(text, "serial", (double)s->serial), 0, 1 << 24);
    s->read_threads = between((int64_t)number(text, "read_threads", 0), 0, 256);
    s->write_threads = between((int64_t)number(text, "write_threads", 0), 0, 256);
    s->in_place = between((int64_t)number(text, "in_place", (double)s->in_place), 0, ANY_DISTANCE); /* not measured; for tests */
    tied = number(text, "tied", 0) != 0;
    s->memory = number(text, "memory", 0);
    s->peak = number(text, "peak", 0);
    source = "tune.json";
    known = true;
    return true;
}

static bool to_file(void) {
    letter path[PATH], own[PATH + 24];
    if (!file_name(path, true)) return false;
    /* Several programs may do this at once: each writes a file of its own and then gives it the name. */
#ifdef _WIN32
    join(own, PATH + 23, L"%ls.%lu", path, (unsigned long)GetCurrentProcessId());
    own[PATH + 23] = 0;
#else
    if (snprintf(own, sizeof own, "%s.%ld", path, (long)getpid()) >= (int)sizeof own) return false;
#endif
    FILE *f = open_file(own, L_("wb"));
    if (f == NULL) return false;
    char who[512];
    whose(who, sizeof who);
    const sct_settings *s = &sct_tune;
    fprintf(f, "%s  \"depth\": %lld,\n  \"rows\": %lld,\n  \"columns\": %lld,\n  \"block\": %lld,\n  \"ahead\": %lld,\n", who,
            (long long)s->depth, (long long)s->rows, (long long)s->columns, (long long)s->block, (long long)s->ahead);
    fprintf(f, "  \"serial\": %lld,\n  \"read_threads\": %lld,\n  \"write_threads\": %lld,\n  \"tied\": %d,\n  \"memory\": %.1f,\n  \"peak\": %.0f\n}\n",
            (long long)s->serial, (long long)s->read_threads, (long long)s->write_threads, tied, s->memory, s->peak);
    bool ok = !ferror(f);
    if (fclose(f) != 0) ok = false;
#ifdef _WIN32
    ok = ok && MoveFileExW(own, path, MOVEFILE_REPLACE_EXISTING);
    if (!ok) _wremove(own);
#else
    ok = ok && rename(own, path) == 0;
    if (!ok) remove(own);
#endif
    return ok;
}

/* ---- measuring ---- */

static double now(void) {
#ifdef _WIN32
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart;
#else
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec * 1e-9;
#endif
}

enum { WIDTH = 1024, HEIGHT = 2048, PARTS = 32, SIDES = 3, MOST = 16 };

/* What is measured: small pieces of what programs do. */
static struct {
    sct_tensor a[SIDES], b[SIDES]; /* products of matrices */
    sct_tensor w[PARTS];      /* the weights of a language model, far more than the caches hold */
    sct_tensor none, one, many; /* no bias; one token, and many */
    sct_tensor x, y;          /* an operation for each number */
    char *room;
    int64_t limit;
} m;

/* A size of a block that is best for large matrices can be bad for smaller ones: 192 instead of 384 made products of 768
 * numbers 8% faster and those of 512 numbers 20% slower. */
static const int64_t SIDE[SIDES] = {256, 512, 1024};
static void run_product(int k) {
    for (int i = 0; i < (k == 0 ? 8 : k == 1 ? 3 : 1); i++) sct_drop(&sct_t_matmul(m.a[k], m.b[k], NULL)->hdr);
}
static void run_write(int k) {
    (void)k;
    for (int i = 0; i < PARTS; i++) sct_drop(&sct_t_project(m.one, m.w[i], m.none, NULL)->hdr);
}
static void run_read(int k) {
    (void)k;
    sct_drop(&sct_t_project(m.many, m.w[0], m.none, NULL)->hdr);
}

static int by_size(const void *a, const void *b) {
    const double x = *(const double *)a, y = *(const double *)b;
    return x < y ? -1 : x > y;
}

typedef struct choice {
    int64_t *what; /* the setting, or NULL: the number of threads */
    int count;
    int64_t values[MOST];
    double seconds[MOST]; /* compared with the first one, whose seconds are 1 */
} choice;

/* Runs `work` 0 .. kinds with every value, taking turns, so that whatever else the computer does hits all of them. The
 * first value is what is used without measuring; another one has to be 3% faster (`enough`), on average over the kinds. Other
 * programs only ever make a run slower, so the faster quarter of the runs says more than the middle. */
static double enough = 0.97;

static int race(choice *c, void (*work)(int), int kinds, int rounds) {
    enum { ROUNDS = 64 };
    double t[MOST][ROUNDS];
    if (rounds > ROUNDS) rounds = ROUNDS;
    for (int i = 0; i < c->count; i++) c->seconds[i] = 0;
    for (int k = 0; k < kinds; k++) {
        for (int r = -1; r < rounds; r++) {
            for (int i = 0; i < c->count; i++) {
                if (c->what != NULL) *c->what = c->values[i];
                else sct_i_set_threads(c->values[i]);
                const double from = now();
                work(k);
                if (r >= 0) t[i][r] = now() - from;
            }
        }
        for (int i = 0; i < c->count; i++) qsort(t[i], (size_t)rounds, sizeof(double), by_size);
        for (int i = 0; i < c->count; i++) c->seconds[i] += t[i][rounds / 4] / t[0][rounds / 4] / kinds;
    }
    int best = 0;
    for (int i = 0; i < c->count; i++)
        if (c->seconds[i] < c->seconds[best]) best = i;
    return c->seconds[best] > enough ? 0 : best;
}

static int64_t fastest(choice *c, void (*work)(int), int kinds, int rounds) {
    int best = race(c, work, kinds, rounds);
    if (best != 0) {
        /* Once more, only against the first one: among many values one can win by luck, or because something disturbed the first. */
        choice two = {.what = c->what, .count = 2, .values = {c->values[0], c->values[best]}};
        if (race(&two, work, kinds, rounds) == 0) best = 0;
    }
    if (c->what != NULL) *c->what = c->values[best];
    return c->values[best];
}

static void add(choice *c, int64_t v) {
    for (int i = 0; i < c->count; i++)
        if (c->values[i] == v) return;
    if (c->count < MOST) c->values[c->count++] = v;
}

static void limit_body(void *const *env, int64_t lo, int64_t hi) {
    const int kind = *(const int *)env[0];
    for (int64_t i = lo; i < hi; i++) __atomic_fetch_add(&m.limit, sct_limit(kind, m.room + (i << 20), 1 << 20), __ATOMIC_RELAXED);
}

/* The most of one kind, in 1e9 a second: with any number of threads. */
static double most_of(int kind, int64_t pieces, int rounds) {
    double best = 0;
    const int64_t cores = sct_i_cores(), step = cores > 8 ? cores / 8 : 1;
    void *env[] = {&kind};
    for (int r = 0; r < rounds; r++) {
        for (int64_t n = step; n <= cores; n += step) {
            sct_i_set_threads(n);
            m.limit = 0;
            const double from = now();
            sct_par_for(limit_body, env, 0, pieces);
            const double rate = (double)m.limit / (now() - from) / 1e9;
            if (rate > best) best = rate;
        }
    }
    return best;
}

/* From how many items on all threads together are faster than one. */
static int64_t worth_waking(int rounds) {
    const int64_t kept = sct_tune.serial;
    int64_t from = 1 << 17;
    for (int64_t n = 1 << 17; n >= 1 << 14; n >>= 1) {
        double t[2][64];
        const int64_t row = n;
        sct_tensor a = sct_t_slice(m.x, 0, 0, row, NULL), b = sct_t_slice(m.y, 0, 0, row, NULL);
        sct_tensor own = sct_t_copy(a);
        for (int r = 0; r < rounds && r < 64; r++) {
            for (int k = 0; k < 2; k++) {
                sct_tune.serial = k == 0 ? INT64_MAX : 0;
                const double at = now();
                for (int i = 0; i < 8; i++) own = sct_t_accumulate(own, b, NULL);
                t[k][r] = now() - at;
            }
        }
        sct_drop(&own->hdr), sct_drop(&a->hdr), sct_drop(&b->hdr);
        const int all = rounds < 64 ? rounds : 64;
        for (int k = 0; k < 2; k++) qsort(t[k], (size_t)all, sizeof(double), by_size);
        if (t[1][all / 2] > 0.95 * t[0][all / 2]) break;
        from = n;
    }
    /* Twice as much or half as much is within what differs from run to run. */
    sct_tune.serial = from >= kept / 2 && from <= kept * 2 ? kept : from;
    return sct_tune.serial;
}

/* Weights of 8 bits; what they are does not matter. */
static sct_tensor made_up(void) {
    const int64_t shape[2] = {HEIGHT, WIDTH}, bytes = HEIGHT * sct_packed_bytes(SCT_Q8_0, WIDTH);
    sct_tensor t = sct_t_new(SCT_I32, 1, (int64_t[]){bytes / 4}, SCT_CPU);
    unsigned char *p = (unsigned char *)t->st->ptr;
    for (int64_t i = 0; i < bytes; i++) p[i] = (unsigned char)(i * 37 >> 3);
    for (int64_t i = 0; i < bytes; i += 34) p[i] = 0, p[i + 1] = 0x3c; /* the scale: 1.0 as f16 */
    t->dtype = SCT_Q8_0;
    t->ndim = 2;
    t->shape[0] = shape[0], t->shape[1] = shape[1];
    return t;
}

static void say(sct_buf *b, const char *what, const choice *c, int64_t picked) {
    char line[160];
    double first = c->seconds[0], own = first;
    for (int i = 0; i < c->count; i++)
        if (c->values[i] == picked) own = c->seconds[i];
    snprintf(line, sizeof line, "%-34s %8lld", what, (long long)picked);
    sct_buf_puts(b, line);
    if (picked == c->values[0]) snprintf(line, sizeof line, "   as before\n");
    else snprintf(line, sizeof line, "   %.0f%% faster than %lld\n", 100 * (first / own - 1), (long long)c->values[0]);
    sct_buf_puts(b, line);
}

/* Measures and writes the file. `thorough`: with more runs. */
static void measure(sct_buf *b, bool thorough) {
    const int64_t threads = sct_threads_wanted(), cores = sct_i_cores();
    const int rounds = thorough ? 60 : 12;
    /* Not from what was found the last time. */
    from_caches(kernels);
    sct_tune.ahead = 1024, sct_tune.serial = 32768;
    char line[256];
    for (int i = 0; i < SIDES; i++) {
        m.a[i] = sct_t_random(1, 1, (int64_t[]){SIDE[i], SIDE[i]}, 2, NULL);
        m.b[i] = sct_t_random(1, 2, (int64_t[]){SIDE[i], SIDE[i]}, 2, NULL);
    }
    m.x = sct_t_random(1, 3, (int64_t[]){1 << 18}, 1, NULL), m.y = sct_t_random(1, 4, (int64_t[]){1 << 18}, 1, NULL);
    m.one = sct_t_random(1, 5, (int64_t[]){1, WIDTH}, 2, NULL), m.many = sct_t_random(1, 6, (int64_t[]){128, WIDTH}, 2, NULL);
    m.none = sct_t_full(0, SCT_F32, (int64_t[]){0}, 1, NULL);
    for (int i = 0; i < PARTS; i++) m.w[i] = made_up();
    const int64_t pieces = 256;
    m.room = (char *)sct_buffer_new((size_t)pieces << 20);
    for (int64_t i = 0; i < pieces << 17; i++) ((int64_t *)(void *)m.room)[i] = i * 0x9E3779B97F4A7C1;

    sct_tune.memory = most_of(SCT_LIMIT_MEMORY, pieces, thorough ? 5 : 1);
    sct_tune.peak = most_of(SCT_LIMIT_PEAK, 32 * cores, thorough ? 5 : 2);
    snprintf(line, sizeof line, "%s, %s kernels, %lld threads\n%-34s %8.1f GB/s\n%-34s %8.0f GFLOP/s\n", sct_cpu_name(),
             sct_cpu_kernels, (long long)cores, "reads from memory at most", sct_tune.memory, "multiplies and adds at most", sct_tune.peak);
    sct_buf_puts(b, line);

    sct_i_set_threads(0);
    choice depth = {.what = &sct_tune.depth};
    const int64_t d = sct_tune.depth;
    add(&depth, d), add(&depth, d / 2 / 32 * 32), add(&depth, d * 3 / 4 / 32 * 32), add(&depth, d * 3 / 2 / 32 * 32), add(&depth, d * 2);
    say(b, "depth of a block", &depth, fastest(&depth, run_product, SIDES, rounds));
    choice rows = {.what = &sct_tune.rows}, columns = {.what = &sct_tune.columns};
    add(&rows, sct_tune.rows), add(&rows, between(sct_tune.rows / 2, 1, 64)), add(&rows, sct_tune.rows * 2);
    say(b, "strips of rows in a task", &rows, fastest(&rows, run_product, SIDES, rounds));
    add(&columns, sct_tune.columns), add(&columns, between(sct_tune.columns / 64 * 32, 32, 512)), add(&columns, sct_tune.columns * 2);
    say(b, "columns in a task", &columns, fastest(&columns, run_product, SIDES, rounds));
    const int64_t serial = sct_tune.serial, woken = worth_waking(rounds);
    snprintf(line, sizeof line, "%-34s %8lld   %s\n", "one thread for less items than", (long long)woken, woken == serial ? "as before" : "measured");
    sct_buf_puts(b, line);

    sct_i_own_cores(2); /* as in a language model */
    tied = sct_fast_cores() > 1;
    choice read = {.what = NULL}, write = {.what = NULL};
    /* With up to one thread for each core, all of them tied, reading looks nearly as fast here as with all threads, and this measurement
     * found now one and now the other. In whole texts all threads were 7 to 14% faster (three models on an i3-1215U). So also here
     * another number has to win clearly. */
    if (sct_fast_cores() > 1) add(&read, cores);
    add(&read, between(cores * 3 / 4, 1, cores));
    /* Writing with a fast core for each thread was the fastest with three models on an i3-1215U, by 2 to 5%. This measurement does not
     * see that: it is too short for the threads to end up on the wrong cores by themselves. So another number has to win clearly. */
    if (sct_fast_cores() > 1) add(&write, between(sct_fast_cores(), 1, cores));
    add(&write, between(cores / 2, 1, cores));
    for (int64_t i = 1; i <= 8; i++) add(&read, between(cores * i / 8, 1, cores)), add(&write, between(cores * i / 8, 1, cores));
    enough = sct_fast_cores() > 1 ? 0.9 : 0.97;
    sct_tune.read_threads = fastest(&read, run_read, 1, rounds);
    say(b, "threads that read a text", &read, sct_tune.read_threads);
    sct_i_own_cores(1);
    sct_tune.write_threads = fastest(&write, run_write, 1, rounds);
    enough = 0.97;
    say(b, "threads that write", &write, sct_tune.write_threads);
    sct_i_set_threads(sct_tune.write_threads);
    choice ahead = {.what = &sct_tune.ahead};
    add(&ahead, sct_tune.ahead), add(&ahead, 256), add(&ahead, 512), add(&ahead, 2048), add(&ahead, 4096);
    say(b, "bytes that memory is asked for early", &ahead, fastest(&ahead, run_write, 1, rounds));
    sct_i_own_cores(0);
    sct_i_set_threads(threads);

    sct_buffer_free(m.room);
    for (int i = 0; i < SIDES; i++) sct_drop(&m.a[i]->hdr), sct_drop(&m.b[i]->hdr);
    sct_tensor all[] = {m.x, m.y, m.one, m.many, m.none};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) sct_drop(&all[i]->hdr);
    for (int i = 0; i < PARTS; i++) sct_drop(&m.w[i]->hdr);
    source = "measuring";
    known = true;
}

/* `again`: what `scepter tune` does. Otherwise only if it was never done for this processor. The answer says what was
 * found; "" when nothing was measured. */
static sct_str tune(bool again) {
    letter path[PATH];
    /* Kernels that are only tried out do not get settings of their own. */
    const char *other = getenv("SCEPTER_CPU");
    if (!again && (known || !file_name(path, false) || (other != NULL && other[0] != 0))) return SCT_STR("", 0);
    if (!again) fprintf(stderr, "scepter: measuring this processor, once (docs/tuning.md)\n");
    sct_buf b = {0};
    measure(&b, again);
    if (!to_file()) sct_buf_puts(&b, "(not saved: there is no place for the file)\n");
    const sct_str r = sct_str_repair(b.data, (int64_t)b.len);
    free(b.data);
    return r;
}

static double setting(sct_str name) {
    /* Two threads with a fast core each write faster than four that move around, but slower without that: in a module for Python, or with
     * SCEPTER_PIN=off. Then the program takes what is best without a measurement. All threads are as good in both cases. */
    const bool fits = tied == (sct_fast_cores() > 1);
    const int64_t read = fits || sct_tune.read_threads >= sct_i_cores() ? sct_tune.read_threads : 0, write = fits ? sct_tune.write_threads : 0;
    const struct {
        const char *name;
        double value;
    } all[] = {{"read_threads", (double)read}, {"write_threads", (double)write},
               {"memory", sct_tune.memory},  {"peak", sct_tune.peak}};
    for (size_t i = 0; i < sizeof all / sizeof *all; i++)
        if (sct_str_eq(name, SCT_STR(all[i].name, (int64_t)strlen(all[i].name)))) return all[i].value;
    return 0;
}

/* ---- when the program starts ---- */

unsigned sct_level_choose(const char **name);

#ifndef SCT_PORTABLE
static const char *name_of(unsigned built) {
    if (built & SCT_CPU_V4) return built & SCT_CPU_VNNI512 ? "avx512-vnni" : "avx512";
    if (built & SCT_CPU_V3) return built & SCT_CPU_VNNI ? "avx2-vnni" : "avx2";
    if (built & SCT_CPU_DOT) return "neon-dotprod";
#if defined(__aarch64__)
    return "neon";
#else
    return built & SCT_CPU_V2 ? "sse4.2" : "plain";
#endif
}
#endif

static void say_what_is_used(void) {
    fprintf(stderr, "scepter: %s kernels on %s; settings from %s: blocks of %lld x (%lld x %lld)", sct_cpu_kernels,
            sct_cpu_name(), source, (long long)sct_tune.depth, (long long)sct_tune.rows, (long long)sct_tune.columns);
    if (sct_tune.in_place < ANY_DISTANCE) fprintf(stderr, ", rows further apart than %lld are copied", (long long)sct_tune.in_place);
    fputc('\n', stderr);
}

SCT_BASELINE __attribute__((constructor)) static void start(void) {
    sct_cpu_require(SCT_CPU_BUILT);
#ifdef SCT_PORTABLE
    const unsigned built = sct_level_choose(&sct_cpu_kernels);
#else
    const unsigned built = SCT_CPU_BUILT;
    sct_cpu_kernels = name_of(built);
#endif
    kernels = built;
    from_caches(built);
    from_file();
    from_search();
    sct_tune_run = tune;
    sct_tune_get = setting;
    const char *wish = getenv("SCEPTER_VERBOSE");
    if (wish != NULL && wish[0] != 0 && wish[0] != '0') say_what_is_used();
}
