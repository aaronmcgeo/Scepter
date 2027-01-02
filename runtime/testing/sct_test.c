/* sct_test.c: `scepter test` (docs/testing.md). Only in programs that it builds.
 *
 * A test gets its values from a list of whole numbers, the *choices*: every value that is drawn takes some from there. In a random
 * case the list grows while the test runs. A failure is made smaller by changing the list, whatever the types of the
 * values are: leave choices out, make them smaller, and keep what still fails. 0 is always the simplest choice, and so is a list
 * that has ended. The list itself, written short, is what `--replay` takes. */
#if !defined(_WIN32) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* _setjmp, which -std=c11 would otherwise hide */
#endif
#include "scepter_rt.h"

#include <ctype.h>
#include <float.h>
#include <math.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#include <time.h>
#include <unistd.h>
#endif

#define MOST_CHOICES 8192 /* then everything is 0, so that every value ends */
#define MOST_TRIES 3000   /* runs for making one failure smaller */

typedef struct {
    uint64_t v[MOST_CHOICES];
    int n;
} choices;

static choices now;       /* those of the case that runs */
static int at = 0;        /* the next one */
static bool given = false; /* they are there already; otherwise they are made */
static uint64_t random_state = 1;
static int size = 0; /* 0 to 64: the first cases are small */
static int items = 1; /* how many items lists have in this case, on average */
static int64_t level = 0; /* values inside of values: a struct in an enum in a struct */

/* How the last case ended. */
static struct {
    bool failed;
    char code[12], title[200], label[400];
    sct_loc loc;
} end;
static sct_jump *way_out = NULL; /* where an error goes: out of the case, or out of a function that Python has called */
static bool can_jump = false, showing = false;
static bool leaving = false; /* an error or `exit` is ending the case: what `__exit__` does now does not count */

static char name[200];
static int64_t wanted_cases, seed;
static int tests = 0, failures = 0;
static int number = 0; /* of this test in the file */

/* ---- one test must not stop the others ----
 *
 * Before each test the program writes down where it is, in a file that `scepter test` names. If a test ends the whole program (it
 * crashes, or a case takes too long), `scepter test` finds that there, says so, and starts the program again behind that test. */

static void print_token(FILE *out, const choices *c);

/* The one who watches writes too. */
static int state_lock = 0;
static void lock_state(void) {
    while (__atomic_exchange_n(&state_lock, 1, __ATOMIC_ACQUIRE)) {}
}
static void unlock_state(void) { __atomic_store_n(&state_lock, 0, __ATOMIC_RELEASE); }

static void write_state(const char *what, const choices *c) {
    const char *file = getenv("SCEPTER_TEST_STATE");
    FILE *f = file != NULL ? fopen(file, "w") : NULL;
    if (f == NULL) return;
    fprintf(f, "%d\n%d\n%d\n%s\n%s\n", number, tests, failures, what, name);
    if (c != NULL) print_token(f, c);
    fputc('\n', f);
    fclose(f);
}

static int case_number = 0;   /* one more for each case */
static int case_runs = 0;     /* does one run now? */
static int64_t limit_ms = 0;  /* for one case; 0: none */
#define TICK 20

static int64_t clock_ms(void) {
#ifdef _WIN32
    return (int64_t)GetTickCount64();
#else
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
#endif
}

/* Nobody can stop a function in the middle and go on, so this ends the program. A laptop that slept has not worked in that time: a tick
 * that took very long counts only a little. */
static void watch(void) {
    int seen = -1;
    int64_t waited = 0, last = clock_ms();
    for (;;) {
#ifdef _WIN32
        Sleep(TICK);
#else
        usleep(TICK * 1000);
#endif
        const int64_t t = clock_ms(), tick = t - last < 5 * TICK ? t - last : 5 * TICK;
        last = t;
        const int n = __atomic_load_n(&case_number, __ATOMIC_ACQUIRE);
        if (n != seen || !__atomic_load_n(&case_runs, __ATOMIC_ACQUIRE)) {
            seen = n;
            waited = 0;
        } else if ((waited += tick) >= limit_ms) {
            static choices c; /* it may be drawing: a copy that is a little too old does no harm */
            lock_state();
            if (__atomic_load_n(&case_number, __ATOMIC_ACQUIRE) != n || !__atomic_load_n(&case_runs, __ATOMIC_ACQUIRE)) {
                unlock_state(); /* it has ended just now */
                continue;
            }
            c = now;
            if (c.n < 0 || c.n > MOST_CHOICES) c.n = 0;
            write_state("time", &c);
            _exit(1);
        }
    }
}

#ifdef _WIN32
static DWORD WINAPI watch_thread(void *none) {
    (void)none;
    watch();
    return 0;
}
#else
static void *watch_thread(void *none) {
    (void)none;
    watch();
    return NULL;
}
#endif

static void start_watching(void) {
    static bool started = false;
    if (started) return;
    started = true;
    const char *t = getenv("SCEPTER_TEST_TIMEOUT");
    limit_ms = (int64_t)((t != NULL ? atof(t) : 10) * 1000);
    if (limit_ms <= 0 || getenv("SCEPTER_TEST_STATE") == NULL) return;
#ifdef _WIN32
    HANDLE h = CreateThread(NULL, 0, watch_thread, NULL, 0, NULL);
    if (h != NULL) CloseHandle(h);
#else
    pthread_t h;
    if (pthread_create(&h, NULL, watch_thread, NULL) == 0) pthread_detach(h);
#endif
}

/* splitmix64 */
static uint64_t next_random(void) {
    uint64_t z = random_state += 0x9e3779b97f4a7c15ull;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    return z ^ (z >> 31);
}

/* One of the numbers 0 to `most`. `small`: rather a small one, and sometimes one of the largest. */
static uint64_t choose(uint64_t most, bool small) {
    if (at >= MOST_CHOICES) return 0;
    if (given) {
        const uint64_t v = at < now.n ? now.v[at] : 0;
        at++;
        return v <= most ? v : most;
    }
    uint64_t v = next_random();
    if (small) {
        /* Half of them have up to 8 bits: mistakes that need several numbers which fit together are found among small ones. */
        const uint64_t kind = next_random() % 16, limit = kind < 9 ? 8 : kind < 13 ? 16 : 64;
        const uint64_t bits = next_random() % ((uint64_t)size < limit ? (uint64_t)size + 1 : limit + 1);
        if (kind == 15) v = most - v % 3;
        else v = bits == 0 ? 0 : v >> (64 - bits);
    }
    if (most != UINT64_MAX && v > most) v %= most + 1;
    now.v[at++] = v;
    now.n = at;
    return v;
}

/* `v`, unless the numbers are given: then the next one of them, up to `most`. */
static uint64_t choose_this(uint64_t v, uint64_t most) {
    if (given || at >= MOST_CHOICES) return choose(most, false);
    now.v[at++] = v;
    now.n = at;
    return v;
}

/* ---- what tests draw ---- */

/* The whole numbers from `low` to `high`, the simplest first: that is 0, then 1, -1, 2, -2, or the one that is closest to 0. */
int64_t sct_i_draw_int(int64_t low, int64_t high) {
    if (high <= low) return low;
    const uint64_t below = low < 0 && high >= 0 ? (uint64_t)0 - (uint64_t)low : 0;
    const uint64_t above = low <= 0 && high > 0 ? (uint64_t)high : 0;
    const uint64_t c = choose((uint64_t)high - (uint64_t)low, true);
    if (low > 0) return (int64_t)((uint64_t)low + c);
    if (high < 0) return (int64_t)((uint64_t)high - c);
    /* In turns, until one side is used up */
    const uint64_t both = below < above ? below : above;
    if (c <= 2 * both) return c % 2 == 1 ? (int64_t)(c / 2 + 1) : (int64_t)((uint64_t)0 - c / 2);
    const uint64_t rest = c - both;
    return above > below ? (int64_t)rest : (int64_t)((uint64_t)0 - rest);
}

uint64_t sct_i_draw_uint(uint64_t high) { return choose(high, true); }

/* A finite number: mostly a simple one. */
double sct_i_draw_float(void) {
    const uint64_t kind = choose(7, false);
    if (kind <= 3) return (double)sct_i_draw_int(-100, 100);
    if (kind <= 5) return (double)sct_i_draw_int(-10000, 10000) / (double)((uint64_t)1 << choose(12, true));
    if (kind == 6) return (double)sct_i_draw_int(-999999, 999999) * pow(10.0, (double)sct_i_draw_int(-30, 30));
    static const double edges[] = {-0.0, 1e-300, DBL_MIN, DBL_EPSILON, DBL_MAX, -DBL_MAX, 4.9e-324, 1e300};
    return edges[choose(7, false)];
}

/* A finite number for an f32 */
double sct_i_draw_single(void) {
    const double v = sct_i_draw_float();
    return v > FLT_MAX ? FLT_MAX : v < -FLT_MAX ? -FLT_MAX : (double)(float)v;
}

/* Deeper than this, everything becomes simple: a tree with two branches would never end otherwise. */
static bool too_deep(void) { return level > 4 + size / 8; }

/* One more item for a list that has `count` already? */
bool sct_i_draw_more(int64_t count) {
    if (count >= 100) return false;
    const uint64_t average = (uint64_t)(level > 1 && items > 2 ? 2 : items);
    return choose_this(!too_deep() && next_random() % (average + 1) != 0, 1) != 0;
}

/* Which of `n` variants? The first one is the simplest, and it ends. */
int64_t sct_i_draw_case(int64_t n) {
    const uint64_t c = next_random() % (uint64_t)n;
    return (int64_t)choose_this(too_deep() ? 0 : c, (uint64_t)n - 1);
}

void sct_i_draw_level(int64_t change) { level += change; }

/* The letters of texts, the simplest first */
static int64_t draw_letter(void) {
    static const char first[] = "abcdefghijklmnopqrstuvwxyzABCXYZ0123456789 .,-_/\\\"'\n\t{}<>%";
    static const int64_t others[] = {0xe4, 0xdf, 0x3b1, 0x4f60, 0x1f600, 0x301, 0x200d, 0xfeff, 0x7f, 0x10ffff, 0};
    const uint64_t c = choose(99, true);
    if (c < sizeof first - 1) return first[c];
    const uint64_t k = (c - (sizeof first - 1)) % (sizeof others / sizeof *others + 1);
    if (k < sizeof others / sizeof *others) return others[k];
    const int64_t any = (int64_t)choose(0x10ffff, false);
    return any >= 0xd800 && any < 0xe000 ? 0x3f : any;
}

sct_str sct_i_draw_str(void) {
    sct_buf b = {NULL, 0, 0};
    for (int64_t n = 0; sct_i_draw_more(n); n++) {
        const sct_str s = sct_i_str_char(draw_letter());
        sct_buf_str(&b, s, 1);
        sct_str_drop(s);
    }
    const sct_str r = sct_str_repair(b.data != NULL ? b.data : "", (int64_t)b.len);
    free(b.data);
    return r;
}

/* ---- running ---- */

static bool passing = false; /* is an error on its way through functions of Python, as an exception? */
/* Is what a failed case had being freed? Then `__del__` in Python can still call the program. The case is over, so an error in there is
 * an exception for Python and nothing else. */
static bool cleaning = false;

static void on_error(const char *code, const char *title, const sct_loc *loc, const char *label) {
    if (!can_jump || way_out == NULL) return;
    passing = false; /* the `__exit__` that are called now work as always */
    /* The first error counts, and an error more than an `exit`. */
    if (!cleaning && (!leaving || (strcmp(end.code, "exit") == 0 && strcmp(code, "exit") != 0))) {
        leaving = end.failed = true;
        snprintf(end.code, sizeof end.code, "%s", code);
        snprintf(end.title, sizeof end.title, "%s", title);
        snprintf(end.label, sizeof end.label, "%s", label != NULL ? label : "");
        if (loc != NULL) end.loc = *loc;
    }
    sct_with_close(0);
    SCT_LONGJMP(*way_out);
}

/* The program is called by Python: nobody may jump over the functions of Python in between (3.11 crashes afterwards). So an error ends
 * the innermost call, Python gets an exception (`sct_test_passes`), and the next time that an operation of Python comes back to the
 * program, `sct_test_go_on` goes on from there: also if somebody in Python has caught the exception. */
sct_jump *sct_test_way(sct_jump *to) {
    sct_jump *const before = way_out;
    way_out = to;
    return before;
}
void sct_test_passes(void) { passing = can_jump && !cleaning; }
bool sct_test_over(void) { return passing; }
void sct_test_go_on(void) {
    passing = false;
    sct_with_close(0); /* one that was opened since then: `__del__` hides an exception until the next operation */
    SCT_LONGJMP(*way_out);
}

static void on_exit_(int code) {
    char title[60];
    snprintf(title, sizeof title, "the program was ended with `exit(%d)`", code);
    on_error("exit", title, NULL, NULL);
}

/* `exit` before the first test. Without a word it would look as if all of them had passed. */
void sct_test_early(int code) {
    sct_on_exit = NULL;
    sct_with_close(0);
    sct_flush();
    fprintf(stderr, "error: the program was ended with `exit(%d)` before the first test\n  = help: statements at the top level run before the tests\n", code);
    sct_leave(1);
}

/* What a test prints is only interesting for the case that is shown. */
static void on_output(const char *text, size_t n, bool error) {
    if (showing || !can_jump) fwrite(text, 1, n, error ? stderr : stdout);
}

void sct_i_test_fail(void) {
    end.failed = true;
    snprintf(end.code, sizeof end.code, "False");
}

void sct_i_test_show(sct_str what, sct_str text) {
    if (!showing) return;
    printf("  %.*s = ", (int)what.len, what.ptr);
    fwrite(text.ptr, 1, (size_t)text.len, stdout); /* it may have a NUL in it */
    putchar('\n');
    fflush(stdout); /* it may never come back */
}

bool sct_i_test_showing(void) { return showing; }

/* One case. True: it failed. */
static bool run(sct_par_body body, void *const *env) {
    const int64_t depth = sct_depth;
    at = 0;
    level = 0;
    leaving = passing = false;
    if (!given) {
        now.n = 0;
        /* Mostly short lists, sometimes a long one */
        const uint64_t kind = next_random() % 8;
        items = kind < 4 ? 2 : kind < 6 ? 8 : kind < 7 ? 30 : 120;
        if (items > 1 + 2 * size) items = 1 + 2 * size;
    }
    memset(&end, 0, sizeof end);
    sct_jump out;
    sct_call call;
    sct_call_begin(&call);
    sct_call_enter(&call);
    volatile bool jumped = false;
    way_out = &out;
    __atomic_add_fetch(&case_number, 1, __ATOMIC_RELEASE);
    __atomic_store_n(&case_runs, 1, __ATOMIC_RELEASE);
    if (SCT_SETJMP(out) == 0) {
        can_jump = true;
        body(env, 0, 1);
    } else {
        jumped = true;
        sct_recovered();
        if (sct_after_error != NULL) sct_after_error();
    }
    passing = false;
    cleaning = true;
    way_out = NULL; /* nobody may jump out of the cleaning: without memory it ends the program */
    sct_depth = depth;
    sct_call_enter(NULL);
    sct_call_end(&call, jumped);
    cleaning = can_jump = false;
    __atomic_store_n(&case_runs, 0, __ATOMIC_RELEASE);
    if (at < now.n) now.n = at;
    return end.failed;
}

/* ---- making a failure smaller ---- */

static int tries;

static void set_all(choices *c, const int *where, int n, uint64_t v) {
    for (int i = 0; i < n; i++) c->v[where[i]] = v;
}

/* Does it still fail like this, in the same way? Then it stays. */
static bool try_it(sct_par_body body, void *const *env, const choices *c, choices *best, const char *code) {
    if (tries >= MOST_TRIES) return false;
    tries++;
    now = *c;
    given = true;
    if (!run(body, env) || strcmp(end.code, code) != 0) return false;
    /* Shorter, or as long and smaller at the first difference: so this ends. */
    if (now.n > best->n) return false;
    if (now.n == best->n) {
        int i = 0;
        while (i < now.n && now.v[i] == best->v[i]) i++;
        if (i == now.n || now.v[i] > best->v[i]) return false;
    }
    *best = now;
    return true;
}

/* Make the numbers at `where` smaller, which are all the same: as small as possible, if smaller ones fail too. */
static bool smaller_number(sct_par_body body, void *const *env, choices *best, const char *code, const int *where, int n) {
    static choices c;
    bool better = false;
#define TRY(value) (c = *best, set_all(&c, where, n, (value)), try_it(body, env, &c, best, code) && (better = true))
    if (best->v[where[0]] == 0 || TRY(0)) return better;
    /* In steps of two first, because numbers above and below 0 come in turns; then the other side. */
    for (int side = 0; side < 2; side++) {
        if (where[n - 1] >= best->n) return better;
        uint64_t v = best->v[where[0]], low = 0, high = v / 2; /* v - 2 * low fails; v - 2 * (high + 1) is less than 0 */
        while (low < high) {
            const uint64_t middle = high - (high - low) / 2;
            if (TRY(v - 2 * middle)) low = middle;
            else high = middle - 1;
            if (where[n - 1] >= best->n) return better;
        }
        if (best->v[where[0]] == 0 || !TRY(best->v[where[0]] - 1)) return better;
    }
#undef TRY
    return better;
}

static void make_smaller(sct_par_body body, void *const *env, choices *best) {
    static choices c;
    char code[12];
    snprintf(code, sizeof code, "%s", end.code);
    tries = 0;
    bool better = true;
    while (better && tries < MOST_TRIES) {
        better = false;
        /* Leave some out: that makes lists and texts shorter. Every small number of them, because an item of a list can be made of any. */
        for (int piece = best->n / 2 > 16 ? best->n / 2 : 16; piece > 0; piece = piece > 8 ? piece / 2 : piece - 1)
            for (int i = best->n - piece; i >= 0; i--) {
                if (i + piece > best->n) continue;
                c = *best;
                memmove(c.v + i, c.v + i + piece, (size_t)(c.n - i - piece) * sizeof *c.v);
                c.n -= piece;
                if (try_it(body, env, &c, best, code)) better = true;
                /* The number before may have said how many follow. */
                else if (i > 0 && best->v[i - 1] > 0) {
                    c = *best;
                    memmove(c.v + i, c.v + i + piece, (size_t)(c.n - i - piece) * sizeof *c.v);
                    c.n -= piece;
                    c.v[i - 1]--;
                    if (try_it(body, env, &c, best, code)) better = true;
                }
            }
        for (int i = 0; i < best->n; i++)
            if (smaller_number(body, env, best, code, &i, 1)) better = true;
        /* Two that belong together, for example equal ones */
        for (int i = 0; i + 1 < best->n; i++)
            for (int k = i + 1; k < best->n && k < i + 9; k++) {
                const int both[2] = {i, k};
                if (i < best->n && best->v[i] > 0 && best->v[i] == best->v[k] && smaller_number(body, env, best, code, both, 2)) better = true;
            }
    }
}

/* ---- the token ---- */

static void print_token(FILE *out, const choices *c) {
    fprintf(out, "%s:", name);
    int n = c->n;
    while (n > 0 && c->v[n - 1] == 0) n--; /* a list that has ended is 0 */
    for (int i = 0; i < n; i++) {
        char text[16];
        int k = 0;
        uint64_t v = c->v[i];
        do {
            const int d = (int)(v % 36);
            text[k++] = (char)(d < 10 ? '0' + d : 'a' + d - 10);
            v /= 36;
        } while (v > 0);
        if (i > 0) fputc('.', out);
        while (k > 0) fputc(text[--k], out);
    }
    if (n == 0) fputc('0', out);
}

static bool read_token(const char *text, choices *c) {
    c->n = 0;
    while (*text != '\0') {
        uint64_t v = 0;
        if (!isalnum((unsigned char)*text)) return false;
        for (; isalnum((unsigned char)*text); text++) {
            const int d = isdigit((unsigned char)*text) ? *text - '0' : tolower((unsigned char)*text) - 'a' + 10;
            v = v * 36 + (uint64_t)d;
        }
        if (c->n < MOST_CHOICES) c->v[c->n++] = v;
        if (*text == '.') text++;
        else if (*text != '\0') return false;
    }
    return true;
}

/* ---- the tests ---- */

void sct_i_test_next(sct_str test, int64_t cases, int64_t own_seed) {
    lock_state();
    snprintf(name, sizeof name, "%.*s", (int)test.len, test.ptr);
    unlock_state();
    const char *c = getenv("SCEPTER_TEST_CASES"), *s = getenv("SCEPTER_TEST_SEED");
    wanted_cases = c != NULL && atoll(c) > 0 ? atoll(c) : cases;
    seed = s != NULL ? (int64_t)strtoull(s, NULL, 10) : own_seed;
    number++;
}

static void show(sct_par_body body, void *const *env, const choices *c) {
    now = *c;
    given = showing = true;
    fflush(stdout);
    run(body, env);
    showing = false;
    if (strcmp(end.code, "False") == 0) {
        printf("  it is False\n");
    } else if (strcmp(end.code, "exit") == 0) {
        printf("  %s\n", end.title);
    } else if (end.failed) {
        printf("  error[%s]: %s%s%s\n", end.code, end.title, end.label[0] ? ": " : "", end.label);
        if (end.loc.line > 0) printf("    --> %s:%d:%d\n    %s\n", end.loc.file, (int)end.loc.line, (int)end.loc.col, end.loc.text + strspn(end.loc.text, " "));
    } else {
        printf("  it does not fail now\n");
    }
}

void sct_test_run(sct_par_body body, void *const *env, int64_t lo, int64_t hi) {
    static choices best;
    (void)lo, (void)hi;
    sct_on_error = on_error;
    sct_on_exit = on_exit_;
    sct_on_output = on_output;
    const char *replay = getenv("SCEPTER_TEST_REPLAY"), *only = getenv("SCEPTER_TEST_ONLY");
    if (only != NULL && strstr(name, only) == NULL) return;
    /* After a test that has ended the program: the number of that one, and how many ran and failed up to there. */
    const char *behind = getenv("SCEPTER_TEST_BEHIND");
    if (behind != NULL) {
        static int last = 0;
        if (last == 0) sscanf(behind, "%d %d %d", &last, &tests, &failures);
        if (number <= last) return;
    }
    if (replay != NULL) {
        const size_t n = strlen(name);
        if (strncmp(replay, name, n) != 0 || replay[n] != ':') return;
        tests++;
        if (!read_token(replay + n + 1, &best)) {
            printf("%s: `%s` is no token of this test\n", name, replay);
            failures++;
            return;
        }
        printf("%s:\n", name);
        lock_state();
        write_state("run", &best);
        unlock_state();
        start_watching();
        show(body, env, &best);
        failures += end.failed;
        return;
    }
    tests++;
    fflush(stdout);
    lock_state();
    write_state("run", NULL);
    unlock_state();
    start_watching();
    uint64_t start = 14695981039346656037ull ^ (uint64_t)seed;
    for (const char *p = name; *p != '\0'; p++) start = (start ^ (unsigned char)*p) * 1099511628211ull;
    for (int64_t i = 0; i < wanted_cases; i++) {
        random_state = start + (uint64_t)i * 0x2545f4914f6cdd1dull;
        size = i < 64 ? (int)i : 64;
        given = false;
        if (!run(body, env)) continue;
        best = now;
        make_smaller(body, env, &best);
        failures++;
        printf("FAIL  %s, in case %lld of %lld, made smaller in %d steps:\n", name, (long long)i + 1, (long long)wanted_cases, tries);
        show(body, env, &best);
        const char *file = getenv("SCEPTER_TEST_FILE");
        printf("  again: scepter test %s --replay ", file != NULL ? file : "...");
        print_token(stdout, &best);
        printf("\n");
        return;
    }
    printf("ok    %s (%lld cases)\n", name, (long long)wanted_cases);
}

/* The end of the program: its exit code. */
void sct_i_test_done(void) {
    lock_state();
    write_state("done", NULL);
    unlock_state();
    if (tests == 0) printf("no test has this name\n");
    else if (getenv("SCEPTER_TEST_REPLAY") == NULL) printf("\n%d passed, %d failed\n", tests - failures, failures);
    sct_on_exit = NULL;
    if (failures > 0 || tests == 0) sct_leave(1);
}
