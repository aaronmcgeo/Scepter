/* sct_level.h: kernels for several kinds of processors in one program (docs/tuning.md).
 *
 * A program built with `--portable` has the files with the kernels (sct_kernels.c, sct_quant.c, and the program's own
 * kernels.c) once for each level, compiled with other flags and with SCT_LEVEL as an ending on every name. When the
 * program starts, sct_dispatch.c takes the best level that the processor can run. Without `--portable` everything is
 * compiled once, for the processor of this computer, and none of this is used. */
#ifndef SCT_LEVEL_H
#define SCT_LEVEL_H

#define SCT_JOIN_(a, b) a##_at_##b
#define SCT_JOIN(a, b) SCT_JOIN_(a, b)

/* From the plainest to the fastest: the name in C, the name for people, and what the processor needs. The flags are in
 * compiler/scepter-driver/src/build.rs. */
#if defined(__x86_64__)
#define SCT_LEVELS(L) \
    L(plain, "plain", 0) \
    L(sse42, "sse4.2", SCT_CPU_V2) \
    L(avx2, "avx2", SCT_CPU_V3) \
    L(avx2_vnni, "avx2-vnni", SCT_CPU_V3 | SCT_CPU_VNNI) \
    L(avx512_vnni, "avx512-vnni", SCT_CPU_V4 | SCT_CPU_VNNI512)
#elif defined(__aarch64__)
#define SCT_LEVELS(L) \
    L(neon, "neon", 0) \
    L(neon_dotprod, "neon-dotprod", SCT_CPU_DOT)
#else
#define SCT_LEVELS(L) L(plain, "plain", 0)
#endif

/* The number of the level that is used. */
extern int sct_level;

#ifdef SCT_LEVEL
#define sct_t_pack SCT_JOIN(sct_t_pack, SCT_LEVEL)
#define sct_t_kernel SCT_JOIN(sct_t_kernel, SCT_LEVEL)
#define sct_t_reduce_fast SCT_JOIN(sct_t_reduce_fast, SCT_LEVEL)
#define sct_t_accumulate SCT_JOIN(sct_t_accumulate, SCT_LEVEL)
#define sct_t_matmul SCT_JOIN(sct_t_matmul, SCT_LEVEL)
#define sct_t_linear SCT_JOIN(sct_t_linear, SCT_LEVEL)
#define sct_t_layer_norm SCT_JOIN(sct_t_layer_norm, SCT_LEVEL)
#define sct_t_layer_norm_back SCT_JOIN(sct_t_layer_norm_back, SCT_LEVEL)
#define sct_t_attention SCT_JOIN(sct_t_attention, SCT_LEVEL)
#define sct_t_attention_back SCT_JOIN(sct_t_attention_back, SCT_LEVEL)
#define sct_t_attend SCT_JOIN(sct_t_attend, SCT_LEVEL)
#define sct_t_turn SCT_JOIN(sct_t_turn, SCT_LEVEL)
#define sct_t_project SCT_JOIN(sct_t_project, SCT_LEVEL)
#define sct_t_project_normed SCT_JOIN(sct_t_project_normed, SCT_LEVEL)
#define sct_t_project_gated SCT_JOIN(sct_t_project_gated, SCT_LEVEL)
#define sct_t_experts SCT_JOIN(sct_t_experts, SCT_LEVEL)
#define sct_t_silent SCT_JOIN(sct_t_silent, SCT_LEVEL)
#define sct_limit SCT_JOIN(sct_limit, SCT_LEVEL)
#define sct_unpack_row SCT_JOIN(sct_unpack_row, SCT_LEVEL)
#define sct_row8_bytes SCT_JOIN(sct_row8_bytes, SCT_LEVEL)
#define sct_row8_make SCT_JOIN(sct_row8_make, SCT_LEVEL)
#define sct_dot8_known SCT_JOIN(sct_dot8_known, SCT_LEVEL)
#define sct_dot8 SCT_JOIN(sct_dot8, SCT_LEVEL)
#define sct_dot8_plain SCT_JOIN(sct_dot8_plain, SCT_LEVEL)
#define sct_dots8 SCT_JOIN(sct_dots8, SCT_LEVEL)
#define sct_add8 SCT_JOIN(sct_add8, SCT_LEVEL)
#define sct_tiles_known SCT_JOIN(sct_tiles_known, SCT_LEVEL)
#define sct_strip8_bytes SCT_JOIN(sct_strip8_bytes, SCT_LEVEL)
#define sct_strip8 SCT_JOIN(sct_strip8, SCT_LEVEL)
#define sct_tiles8 SCT_JOIN(sct_tiles8, SCT_LEVEL)
#endif

/* For kernels.c: the program's own kernels of every level. */
#define SCT_FUSED_OF(level, text, needs) extern const sct_kernel_fn sct_fused_at_##level[];
#define SCT_FUSED_NAME(level, text, needs) sct_fused_at_##level,
#define SCT_FUSED_TABLES \
    SCT_LEVELS(SCT_FUSED_OF) \
    static const sct_kernel_fn *const sct_fused[] = {SCT_LEVELS(SCT_FUSED_NAME)};

#endif
