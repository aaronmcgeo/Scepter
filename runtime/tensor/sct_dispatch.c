/* sct_dispatch.c: which kernels a program built with `--portable` uses (sct_level.h). Every call of a function that
 * exists once for each level goes through a table; these are calls for whole tensors, so that costs nothing. */
#include "sct_tensor.h"

#include "sct_tensor_impl.h"

/* result, name, parameters, arguments */
#define FUNCTIONS(F) \
    F(void, sct_t_pack, (sct_tensor t, void *out), (t, out)) \
    F(sct_tensor, sct_t_kernel, \
      (const sct_kernel *k, sct_tensor *in, const double *scalars, int reduce, int keep, int64_t axis, unsigned reuse, \
       const sct_loc *loc), \
      (k, in, scalars, reduce, keep, axis, reuse, loc)) \
    F(sct_tensor, sct_t_reduce_fast, (int kind, sct_tensor a, int keep, int64_t axis, const sct_loc *loc), \
      (kind, a, keep, axis, loc)) \
    F(sct_tensor, sct_t_accumulate, (sct_tensor a, sct_tensor b, const sct_loc *loc), (a, b, loc)) \
    F(sct_tensor, sct_t_matmul, (sct_tensor a, sct_tensor b, const sct_loc *loc), (a, b, loc)) \
    F(sct_tensor, sct_t_linear, (sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc), (x, w, bias, loc)) \
    F(sct_tensor, sct_t_layer_norm, (sct_tensor x, sct_tensor w, sct_tensor bias, double eps, const sct_loc *loc), \
      (x, w, bias, eps, loc)) \
    F(sct_tensor, sct_t_layer_norm_back, (sct_tensor g, sct_tensor x, sct_tensor w, double eps, const sct_loc *loc), \
      (g, x, w, eps, loc)) \
    F(sct_tensor, sct_t_attention, (sct_tensor q, sct_tensor k, sct_tensor v, bool causal, const sct_loc *loc), \
      (q, k, v, causal, loc)) \
    F(sct_tensor, sct_t_attention_back, \
      (sct_tensor g, sct_tensor q, sct_tensor k, sct_tensor v, bool causal, const sct_loc *loc), (g, q, k, v, causal, loc)) \
    F(sct_tensor, sct_t_attend, (sct_tensor q, sct_tensor k, sct_tensor v, int64_t at, const sct_loc *loc), \
      (q, k, v, at, loc)) \
    F(sct_tensor, sct_t_turn, (sct_tensor x, sct_tensor cos, sct_tensor sin, int64_t at, bool next, const sct_loc *loc), \
      (x, cos, sin, at, next, loc)) \
    F(sct_tensor, sct_t_project, (sct_tensor x, sct_tensor w, sct_tensor bias, const sct_loc *loc), (x, w, bias, loc)) \
    F(sct_tensor, sct_t_project_normed, \
      (sct_tensor x, sct_tensor norm, double eps, sct_tensor *w, int64_t count, sct_tensor *bias, int64_t biases, \
       const sct_loc *loc), \
      (x, norm, eps, w, count, bias, biases, loc)) \
    F(sct_tensor, sct_t_project_gated, (sct_tensor x, sct_tensor w, sct_tensor bias, double least, const sct_loc *loc), \
      (x, w, bias, least, loc)) \
    F(sct_tensor, sct_t_experts, \
      (sct_tensor x, sct_tensor norm, double eps, sct_tensor router, sct_tensor gate, sct_tensor up, sct_tensor down, \
       int64_t used, const sct_loc *loc), \
      (x, norm, eps, router, gate, up, down, used, loc)) \
    F(sct_tensor, sct_t_silent, \
      (sct_tensor x, sct_tensor norm, double eps, sct_tensor gate, sct_tensor up, sct_tensor turned, double least, \
       const sct_loc *loc), \
      (x, norm, eps, gate, up, turned, least, loc)) \
    F(int64_t, sct_limit, (int kind, const void *p, int64_t bytes), (kind, p, bytes)) \
    F(void, sct_unpack_row, (int type, const void *from, int64_t n, float *out), (type, from, n, out))

#define FIELD(result, name, parameters, arguments) result (*name) parameters;
typedef struct level {
    const char *name;
    unsigned needs;
    FUNCTIONS(FIELD)
} level;

#define DECLARE_plain(result, name, parameters, arguments) result name##_at_plain parameters;
#define DECLARE_sse42(result, name, parameters, arguments) result name##_at_sse42 parameters;
#define DECLARE_avx2(result, name, parameters, arguments) result name##_at_avx2 parameters;
#define DECLARE_avx2_vnni(result, name, parameters, arguments) result name##_at_avx2_vnni parameters;
#define DECLARE_avx512_vnni(result, name, parameters, arguments) result name##_at_avx512_vnni parameters;
#define DECLARE_neon(result, name, parameters, arguments) result name##_at_neon parameters;
#define DECLARE_neon_dotprod(result, name, parameters, arguments) result name##_at_neon_dotprod parameters;
#define DECLARE(level, text, needs) FUNCTIONS(DECLARE_##level)
SCT_LEVELS(DECLARE)

#define USE_plain(result, name, parameters, arguments) name##_at_plain,
#define USE_sse42(result, name, parameters, arguments) name##_at_sse42,
#define USE_avx2(result, name, parameters, arguments) name##_at_avx2,
#define USE_avx2_vnni(result, name, parameters, arguments) name##_at_avx2_vnni,
#define USE_avx512_vnni(result, name, parameters, arguments) name##_at_avx512_vnni,
#define USE_neon(result, name, parameters, arguments) name##_at_neon,
#define USE_neon_dotprod(result, name, parameters, arguments) name##_at_neon_dotprod,
#define ENTRY(level, text, needs) {text, needs, FUNCTIONS(USE_##level)},
static const level LEVELS[] = {SCT_LEVELS(ENTRY)};
enum { COUNT = sizeof LEVELS / sizeof *LEVELS };

int sct_level = 0;

#define CALL(result, name, parameters, arguments) \
    result name parameters { return LEVELS[sct_level].name arguments; }
FUNCTIONS(CALL)

/* The best level for this processor; SCEPTER_CPU asks for another one, to compare or to test. */
unsigned sct_level_choose(const char **name) {
    const unsigned has = sct_cpu_has();
    const char *wish = getenv("SCEPTER_CPU");
    if (wish != NULL && wish[0] != 0) {
        int i = 0;
        while (i < COUNT && strcmp(LEVELS[i].name, wish) != 0) i++;
        if (i < COUNT && (LEVELS[i].needs & ~has) == 0) {
            sct_level = i;
        } else {
            fprintf(stderr, "error: SCEPTER_CPU=%s: %s. There are:", wish,
                    i < COUNT ? "this processor cannot run these kernels" : "no such kernels");
            for (i = 0; i < COUNT; i++) fprintf(stderr, " %s", LEVELS[i].name);
            fprintf(stderr, "\n");
            exit(70);
        }
    } else {
        for (int i = 0; i < COUNT; i++)
            if ((LEVELS[i].needs & ~has) == 0) sct_level = i;
    }
    *name = LEVELS[sct_level].name;
    return LEVELS[sct_level].needs;
}
