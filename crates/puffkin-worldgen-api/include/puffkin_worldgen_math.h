/*
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Freestanding C99 math, RNG, noise, shaping, and SDF helpers matching puffkin-worldgen-math.
 *
 * Build with -ffp-contract=off (or strict -std=c99) on GCC for bit-identical float parity
 * (clang disables FP contraction per function via pragma). Uses compiler builtins on GCC/clang
 * (baseline x86_64 without SSE4.1 may need -lm for __builtin_floor) and falls back to <math.h>
 * elsewhere; exp in sigmoid may differ in the last ULP.
 */
#ifndef PUFFKIN_WORLDGEN_MATH_H
#define PUFFKIN_WORLDGEN_MATH_H

#include <float.h>
#include <stddef.h>
#include <stdint.h>

#if defined(__GNUC__) || defined(__clang__)
#define PUFFKIN_FLOOR(x) __builtin_floor(x)
#define PUFFKIN_FABS(x) __builtin_fabs(x)
#define PUFFKIN_SQRT(x) __builtin_sqrt(x)
#else
#include <math.h>
#include <string.h>
#define PUFFKIN_FLOOR(x) floor(x)
#define PUFFKIN_FABS(x) fabs(x)
#define PUFFKIN_SQRT(x) sqrt(x)
#endif

#if defined(FLT_EVAL_METHOD) && FLT_EVAL_METHOD != 0
#error "puffkin_worldgen_math.h needs FLT_EVAL_METHOD == 0 (use SSE2 math on 32-bit x86)"
#endif

#if defined(__clang__)
#define PUFFKIN__NO_FMA _Pragma("STDC FP_CONTRACT OFF")
#else
#define PUFFKIN__NO_FMA
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* Hashing and PRNGs. */

static inline uint64_t puffkin_splitmix64_mix(uint64_t z) {
    z = (z ^ (z >> 30)) * UINT64_C(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)) * UINT64_C(0x94D049BB133111EB);
    return z ^ (z >> 31);
}

typedef struct {
    uint64_t state;
} puffkin_splitmix64;

static inline puffkin_splitmix64 puffkin_splitmix64_new(uint64_t seed) {
    puffkin_splitmix64 rng;
    rng.state = seed;
    return rng;
}

static inline uint64_t puffkin_splitmix64_next_u64(puffkin_splitmix64 *rng) {
    rng->state += UINT64_C(0x9E3779B97F4A7C15);
    return puffkin_splitmix64_mix(rng->state);
}

static inline uint64_t puffkin_pos_hash_2d(uint64_t seed, int32_t x, int32_t z) {
    uint64_t h = puffkin_splitmix64_mix(
        seed ^ ((uint64_t)(int64_t)x * UINT64_C(0x9E3779B97F4A7C15))
    );
    return puffkin_splitmix64_mix(h ^ ((uint64_t)(int64_t)z * UINT64_C(0xBF58476D1CE4E5B9)));
}

static inline uint64_t puffkin_pos_hash_3d(uint64_t seed, int32_t x, int32_t y, int32_t z) {
    uint64_t h = puffkin_splitmix64_mix(
        seed ^ ((uint64_t)(int64_t)x * UINT64_C(0x9E3779B97F4A7C15))
    );
    h = puffkin_splitmix64_mix(h ^ ((uint64_t)(int64_t)y * UINT64_C(0x94D049BB133111EB)));
    return puffkin_splitmix64_mix(h ^ ((uint64_t)(int64_t)z * UINT64_C(0xBF58476D1CE4E5B9)));
}

static inline double puffkin_hash_to_unit_f64(uint64_t hash) {
    return (double)(hash >> 11) * (1.0 / (double)(UINT64_C(1) << 53));
}

static inline float puffkin_hash_to_unit_f32(uint64_t hash) {
    return (float)(hash >> 40) * (1.0f / (float)(UINT32_C(1) << 24));
}

static inline uint64_t puffkin_rotl64(uint64_t x, unsigned int k) {
    unsigned int s = k & 63u;
    return (x << s) | (x >> ((0u - s) & 63u));
}

typedef struct {
    uint64_t lo;
    uint64_t hi;
} puffkin_xoroshiro128;

static inline puffkin_xoroshiro128 puffkin_xoroshiro128_from_state(uint64_t lo, uint64_t hi) {
    puffkin_xoroshiro128 rng;
    if (lo == 0 && hi == 0) {
        rng.lo = UINT64_C(0x9E3779B97F4A7C15);
        rng.hi = UINT64_C(0x6A09E667F3BCC909);
    } else {
        rng.lo = lo;
        rng.hi = hi;
    }
    return rng;
}

static inline puffkin_xoroshiro128 puffkin_xoroshiro128_from_seed(uint64_t seed) {
    uint64_t unmixed_lo = seed ^ UINT64_C(0x6A09E667F3BCC909);
    uint64_t unmixed_hi = unmixed_lo + UINT64_C(0x9E3779B97F4A7C15);
    return puffkin_xoroshiro128_from_state(
        puffkin_splitmix64_mix(unmixed_lo),
        puffkin_splitmix64_mix(unmixed_hi)
    );
}

static inline uint64_t puffkin_xoroshiro128_next_u64(puffkin_xoroshiro128 *rng) {
    uint64_t s0 = rng->lo;
    uint64_t s1 = rng->hi;
    uint64_t result = puffkin_rotl64(s0 + s1, 17u) + s0;

    s1 ^= s0;
    rng->lo = puffkin_rotl64(s0, 49u) ^ s1 ^ (s1 << 21);
    rng->hi = puffkin_rotl64(s1, 28u);
    return result;
}

static inline double puffkin_xoroshiro128_next_f64(puffkin_xoroshiro128 *rng) {
    return puffkin_hash_to_unit_f64(puffkin_xoroshiro128_next_u64(rng));
}

/* Float helpers that need no libm. */

static inline int puffkin_isfinite(double x) {
    return x - x == 0.0;
}

static inline int puffkin_isinf(double x) {
    return x > DBL_MAX || x < -DBL_MAX;
}

static inline uint64_t puffkin__f64_to_bits(double x) {
    uint64_t u;
#if defined(__GNUC__) || defined(__clang__)
    __builtin_memcpy(&u, &x, sizeof(u));
#else
    memcpy(&u, &x, sizeof(u));
#endif
    return u;
}

static inline double puffkin__bits_to_f64(uint64_t u) {
    double x;
#if defined(__GNUC__) || defined(__clang__)
    __builtin_memcpy(&x, &u, sizeof(x));
#else
    memcpy(&x, &u, sizeof(x));
#endif
    return x;
}

/* NaN-ignoring like fmin/fmax and Rust's f64::min/max, preserving signed zero. */
static inline double puffkin_fmin(double a, double b) {
    if (a != a) return b;
    if (b != b) return a;
    if (a == 0.0 && b == 0.0) return (puffkin__f64_to_bits(a) >> 63) ? a : b;
    return a < b ? a : b;
}

static inline double puffkin_fmax(double a, double b) {
    if (a != a) return b;
    if (b != b) return a;
    if (a == 0.0 && b == 0.0) return (puffkin__f64_to_bits(a) >> 63) ? b : a;
    return a > b ? a : b;
}

static inline double puffkin_hypot(double x, double y) {
    PUFFKIN__NO_FMA
    double ax = PUFFKIN_FABS(x);
    double ay = PUFFKIN_FABS(y);
    if (puffkin_isinf(ax)) return ax;
    if (puffkin_isinf(ay)) return ay;
    if (ax != ax || ay != ay) return ax + ay;
    double big = ax > ay ? ax : ay;
    double small = ax > ay ? ay : ax;
    if (big == 0.0) return 0.0;
    double r = small / big;
    return big * PUFFKIN_SQRT(1.0 + r * r);
}

/* 2^k for -1074 <= k <= 1023, exact. */
static inline double puffkin_pow2i(int k) {
    double result = 1.0;
    double base = k < 0 ? 0.5 : 2.0;
    unsigned int n = k < 0 ? (0u - (unsigned int)k) : (unsigned int)k;
    while (n != 0u) {
        if (n & 1u) result *= base;
        n >>= 1;
        if (n != 0u) base *= base;
    }
    return result;
}

/*
 * exp(x) for x <= 0, adapted from fdlibm's e_exp.c:
 *
 * ====================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * ====================================================
 */
static inline double puffkin_exp_nonpositive(double x) {
    PUFFKIN__NO_FMA
    static const double LN2_HI = 6.93147180369123816490e-01;
    static const double LN2_LO = 1.90821492927058770002e-10;
    static const double INV_LN2 = 1.44269504088896338700e+00;
    static const double P1 = 1.66666666666666019037e-01;
    static const double P2 = -2.77777777770155933842e-03;
    static const double P3 = 6.61375632143793436117e-05;
    static const double P4 = -1.65339022054652515390e-06;
    static const double P5 = 4.13813679705723846039e-08;
    if (x != x) return x;
    if (x >= 0.0) return 1.0;
    if (x < -746.0) return 0.0;
    int k = (int)PUFFKIN_FLOOR(x * INV_LN2 + 0.5);
    double hi = x - (double)k * LN2_HI;
    double lo = (double)k * LN2_LO;
    double r = hi - lo;
    double t = r * r;
    double c = r - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    double y = 1.0 - ((lo - (r * c) / (2.0 - c)) - hi);
    if (k < -1021) {
        /* Scale in two steps so a subnormal result is rounded only once. */
        return (y * puffkin_pow2i(k + 54)) * puffkin_pow2i(-54);
    }
    return y * puffkin_pow2i(k);
}

/* Shaping. */

static inline double puffkin_clamp_f64(double x, double lo, double hi) {
    return x < lo ? lo : (x > hi ? hi : x);
}

static inline double puffkin_lerp(double a, double b, double t) {
    PUFFKIN__NO_FMA
    if (t == 0.0) return a;
    if (t == 1.0) return b;
    if ((a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0)) {
        return t * b + (1.0 - t) * a;
    }
    return a + t * (b - a);
}

static inline double puffkin_inverse_lerp(double a, double b, double x) {
    PUFFKIN__NO_FMA
    double span = b - a;
    double offset = x - a;
    if (puffkin_isfinite(a) && puffkin_isfinite(b) && puffkin_isfinite(x)
        && (!puffkin_isfinite(span) || !puffkin_isfinite(offset))) {
        return (0.5 * x - 0.5 * a) / (0.5 * b - 0.5 * a);
    }
    return offset / span;
}

static inline double puffkin_smoothstep(double edge0, double edge1, double x) {
    PUFFKIN__NO_FMA
    if (edge0 == edge1) {
        if (x != x) return x;
        return x < edge0 ? 0.0 : 1.0;
    }
    double t = puffkin_clamp_f64(puffkin_inverse_lerp(edge0, edge1, x), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

static inline double puffkin_smootherstep(double edge0, double edge1, double x) {
    PUFFKIN__NO_FMA
    if (edge0 == edge1) {
        if (x != x) return x;
        return x < edge0 ? 0.0 : 1.0;
    }
    double t = puffkin_clamp_f64(puffkin_inverse_lerp(edge0, edge1, x), 0.0, 1.0);
    return puffkin_clamp_f64(t * t * t * (t * (t * 6.0 - 15.0) + 10.0), 0.0, 1.0);
}

static inline double puffkin_remap(
    double x,
    double in_min,
    double in_max,
    double out_min,
    double out_max
) {
    PUFFKIN__NO_FMA
    if (in_min == in_max) {
        if (x != x) return x;
        return out_min;
    }
    return puffkin_lerp(out_min, out_max, puffkin_inverse_lerp(in_min, in_max, x));
}

static inline double puffkin_remap_clamped(
    double x,
    double in_min,
    double in_max,
    double out_min,
    double out_max
) {
    PUFFKIN__NO_FMA
    if (in_min == in_max) {
        if (x != x) return x;
        return out_min;
    }
    double t = puffkin_clamp_f64(puffkin_inverse_lerp(in_min, in_max, x), 0.0, 1.0);
    return puffkin_lerp(out_min, out_max, t);
}

static inline double puffkin_sigmoid(double x, double steepness) {
    PUFFKIN__NO_FMA
    double v = steepness * x;
    double e = puffkin_exp_nonpositive(-PUFFKIN_FABS(v));
    return v < 0.0 ? e / (1.0 + e) : 1.0 / (1.0 + e);
}

static inline double puffkin_bias(double x, double b) {
    PUFFKIN__NO_FMA
    x = puffkin_clamp_f64(x, 0.0, 1.0);
    b = puffkin_clamp_f64(b, 1e-6, 1.0 - 1e-6);
    return x / (((1.0 / b) - 2.0) * (1.0 - x) + 1.0);
}

static inline double puffkin_gain(double x, double g) {
    PUFFKIN__NO_FMA
    x = puffkin_clamp_f64(x, 0.0, 1.0);
    if (x < 0.5) {
        return 0.5 * puffkin_bias(2.0 * x, 1.0 - g);
    }
    return 1.0 - 0.5 * puffkin_bias(2.0 - 2.0 * x, 1.0 - g);
}

/* Perlin noise and fractals. */

typedef struct {
    uint8_t perm[256];
    double origin_x;
    double origin_y;
    double origin_z;
} puffkin_perlin;

static inline double puffkin_fade(double t) {
    PUFFKIN__NO_FMA
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

/* Interpolation for bounded noise values, where b - a cannot overflow. */
static inline double puffkin_noise_lerp(double a, double b, double t) {
    PUFFKIN__NO_FMA
    return a + t * (b - a);
}

/* Low 32 bits of floor(x), wrapping every 2^32 cells, and the local offset x - floor(x). */
static inline uint32_t puffkin_lattice_axis(double x, double *frac) {
    PUFFKIN__NO_FMA
    double base = PUFFKIN_FLOOR(x);
    *frac = x - base;
    if (base >= -2147483648.0 && base <= 2147483647.0) {
        return (uint32_t)(int32_t)base;
    }
    if (puffkin_isfinite(base)) {
        /* Exact: base / 2^32 only shifts the exponent and the remainder is a small integer. */
        double wrapped = base - PUFFKIN_FLOOR(base / 4294967296.0) * 4294967296.0;
        return (uint32_t)wrapped;
    }
    return 0u;
}

/* Reduces x to the 256-cell Perlin period before adding the origin, so precision stays local. */
static inline uint32_t puffkin_perlin_axis(double x, double origin, double *frac) {
    double local;
    uint32_t index = puffkin_lattice_axis(x, &local);
    return puffkin_lattice_axis((double)(index & 255u) + local + origin, frac);
}

static inline double puffkin_grad_dot_2d(uint32_t hash, double x, double z) {
    PUFFKIN__NO_FMA
    static const double G2[8][2] = {
        { 1.0,  0.0},
        {-1.0,  0.0},
        { 0.0,  1.0},
        { 0.0, -1.0},
        { 0.70710678118654752440,  0.70710678118654752440},
        {-0.70710678118654752440,  0.70710678118654752440},
        { 0.70710678118654752440, -0.70710678118654752440},
        {-0.70710678118654752440, -0.70710678118654752440}
    };
    const double *g = G2[hash & 7u];
    return g[0] * x + g[1] * z;
}

static inline double puffkin_grad_dot_3d(uint32_t hash, double x, double y, double z) {
    PUFFKIN__NO_FMA
    static const double G3[16][3] = {
        { 1.0,  1.0,  0.0}, {-1.0,  1.0,  0.0}, { 1.0, -1.0,  0.0}, {-1.0, -1.0,  0.0},
        { 1.0,  0.0,  1.0}, {-1.0,  0.0,  1.0}, { 1.0,  0.0, -1.0}, {-1.0,  0.0, -1.0},
        { 0.0,  1.0,  1.0}, { 0.0, -1.0,  1.0}, { 0.0,  1.0, -1.0}, { 0.0, -1.0, -1.0},
        { 1.0,  1.0,  0.0}, { 0.0, -1.0,  1.0}, {-1.0,  1.0,  0.0}, { 0.0, -1.0, -1.0}
    };
    const double *g = G3[hash & 15u];
    return g[0] * x + g[1] * y + g[2] * z;
}

/* The table repeats every 256 entries, so lattice sums up to 511 wrap. */
static inline uint32_t puffkin_perlin_perm(const puffkin_perlin *p, uint32_t index) {
    return p->perm[index & 255u];
}

static inline void puffkin_perlin_init(puffkin_perlin *p, uint64_t seed) {
    puffkin_splitmix64 sm = puffkin_splitmix64_new(seed);
    p->origin_x = puffkin_hash_to_unit_f64(puffkin_splitmix64_next_u64(&sm)) * 256.0;
    p->origin_y = puffkin_hash_to_unit_f64(puffkin_splitmix64_next_u64(&sm)) * 256.0;
    p->origin_z = puffkin_hash_to_unit_f64(puffkin_splitmix64_next_u64(&sm)) * 256.0;

    for (int i = 0; i < 256; ++i) {
        p->perm[i] = (uint8_t)i;
    }
    for (int i = 255; i >= 1; --i) {
        uint64_t bound = (uint64_t)(i + 1);
        uint64_t threshold = (0u - bound) % bound;
        uint64_t bits;
        do {
            bits = puffkin_splitmix64_next_u64(&sm);
        } while (bits < threshold);
        uint64_t j = bits % bound;
        uint8_t tmp = p->perm[i];
        p->perm[i] = p->perm[j];
        p->perm[j] = tmp;
    }
}

/* Unit 2D gradients peak at sqrt(0.5); the rescale moves the peak to 1 (within an ulp). */
static inline double puffkin_perlin_2d(const puffkin_perlin *p, double x, double z) {
    double fx, fz;
    uint32_t x0 = puffkin_perlin_axis(x, p->origin_x, &fx);
    uint32_t z0 = puffkin_perlin_axis(z, p->origin_z, &fz);
    double u = puffkin_fade(fx);
    double v = puffkin_fade(fz);

    uint32_t a = puffkin_perlin_perm(p, x0) + (z0 & 255u);
    uint32_t b = puffkin_perlin_perm(p, x0 + 1u) + (z0 & 255u);

    double n00 = puffkin_grad_dot_2d(puffkin_perlin_perm(p, a), fx, fz);
    double n10 = puffkin_grad_dot_2d(puffkin_perlin_perm(p, b), fx - 1.0, fz);
    double n01 = puffkin_grad_dot_2d(puffkin_perlin_perm(p, a + 1u), fx, fz - 1.0);
    double n11 = puffkin_grad_dot_2d(puffkin_perlin_perm(p, b + 1u), fx - 1.0, fz - 1.0);

    return 1.41421356237309504880 * puffkin_noise_lerp(
        puffkin_noise_lerp(n00, n10, u),
        puffkin_noise_lerp(n01, n11, u),
        v
    );
}

static inline double puffkin_perlin_3d(const puffkin_perlin *p, double x, double y, double z) {
    double fx, fy, fz;
    uint32_t x0 = puffkin_perlin_axis(x, p->origin_x, &fx);
    uint32_t y0 = puffkin_perlin_axis(y, p->origin_y, &fy);
    uint32_t z0 = puffkin_perlin_axis(z, p->origin_z, &fz);
    double u = puffkin_fade(fx);
    double v = puffkin_fade(fy);
    double w = puffkin_fade(fz);

    uint32_t a = puffkin_perlin_perm(p, x0) + (y0 & 255u);
    uint32_t aa = puffkin_perlin_perm(p, a) + (z0 & 255u);
    uint32_t ab = puffkin_perlin_perm(p, a + 1u) + (z0 & 255u);
    uint32_t b = puffkin_perlin_perm(p, x0 + 1u) + (y0 & 255u);
    uint32_t ba = puffkin_perlin_perm(p, b) + (z0 & 255u);
    uint32_t bb = puffkin_perlin_perm(p, b + 1u) + (z0 & 255u);

    double c00 = puffkin_noise_lerp(
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, aa), fx, fy, fz),
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, ba), fx - 1.0, fy, fz),
        u
    );
    double c10 = puffkin_noise_lerp(
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, ab), fx, fy - 1.0, fz),
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, bb), fx - 1.0, fy - 1.0, fz),
        u
    );
    double c01 = puffkin_noise_lerp(
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, aa + 1u), fx, fy, fz - 1.0),
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, ba + 1u), fx - 1.0, fy, fz - 1.0),
        u
    );
    double c11 = puffkin_noise_lerp(
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, ab + 1u), fx, fy - 1.0, fz - 1.0),
        puffkin_grad_dot_3d(puffkin_perlin_perm(p, bb + 1u), fx - 1.0, fy - 1.0, fz - 1.0),
        u
    );

    return puffkin_noise_lerp(
        puffkin_noise_lerp(c00, c10, v),
        puffkin_noise_lerp(c01, c11, v),
        w
    );
}

/*
 * Octave accumulator: the weighted sum divided by the sum of absolute amplitudes. Gains above
 * 1 in magnitude rescale the running totals instead of growing the amplitude, so they cannot
 * overflow.
 */
typedef struct {
    double freq;
    double amp;
    double sum;
    double mass;
    double multiplier;
    double shrink;
} puffkin_octaves;

static inline puffkin_octaves puffkin_octaves_new(double gain) {
    puffkin_octaves o;
    int growing = PUFFKIN_FABS(gain) > 1.0;
    o.freq = 1.0;
    o.amp = 1.0;
    o.sum = 0.0;
    o.mass = 0.0;
    o.multiplier = growing ? (gain < 0.0 ? -1.0 : 1.0) : gain;
    o.shrink = growing ? PUFFKIN_FABS(gain) : 1.0;
    return o;
}

static inline void puffkin_octaves_add(puffkin_octaves *o, double signal, double lacunarity) {
    PUFFKIN__NO_FMA
    o->sum = o->sum / o->shrink + signal * o->amp;
    o->mass = o->mass / o->shrink + PUFFKIN_FABS(o->amp);
    o->freq *= lacunarity;
    o->amp *= o->multiplier;
}

static inline double puffkin_octaves_result(const puffkin_octaves *o) {
    return o->mass == 0.0 ? 0.0 : o->sum / o->mass;
}

static inline double puffkin__scale_coord(double coord, double freq) {
    return (coord == 0.0 && freq == freq) ? 0.0 : coord * freq;
}

static inline double puffkin_fbm_perlin_2d(
    const puffkin_perlin *p,
    double x,
    double z,
    uint32_t octaves,
    double lacunarity,
    double gain
) {
    PUFFKIN__NO_FMA
    puffkin_octaves o = puffkin_octaves_new(gain);
    for (uint32_t i = 0; i < octaves && o.amp != 0.0; ++i) {
        puffkin_octaves_add(
            &o,
            puffkin_perlin_2d(p, puffkin__scale_coord(x, o.freq), puffkin__scale_coord(z, o.freq)),
            lacunarity
        );
    }
    return puffkin_octaves_result(&o);
}

/* Ridged multifractal in [0, 1] with weight strength 2. Uses the magnitude of gain. */
static inline double puffkin_ridged_perlin_2d(
    const puffkin_perlin *p,
    double x,
    double z,
    uint32_t octaves,
    double lacunarity,
    double gain
) {
    PUFFKIN__NO_FMA
    puffkin_octaves o = puffkin_octaves_new(PUFFKIN_FABS(gain));
    double weight = 1.0;
    for (uint32_t i = 0; i < octaves && o.amp != 0.0; ++i) {
        double sample = PUFFKIN_FABS(
            puffkin_perlin_2d(p, puffkin__scale_coord(x, o.freq), puffkin__scale_coord(z, o.freq))
        );
        double ridge = 1.0 - puffkin_clamp_f64(sample, 0.0, 1.0);
        double signal = ridge * ridge * weight;
        weight = puffkin_clamp_f64(signal * 2.0, 0.0, 1.0);
        puffkin_octaves_add(&o, signal, lacunarity);
    }
    return puffkin_octaves_result(&o);
}

/* Signed distance fields. */

typedef struct {
    double x;
    double y;
    double z;
} puffkin_vec3;

static inline double puffkin_sd_sphere(puffkin_vec3 p, double radius) {
    return puffkin_hypot(puffkin_hypot(p.x, p.y), p.z) - radius;
}

static inline double puffkin_sd_box(puffkin_vec3 p, puffkin_vec3 half_extents) {
    double qx = PUFFKIN_FABS(p.x) - half_extents.x;
    double qy = PUFFKIN_FABS(p.y) - half_extents.y;
    double qz = PUFFKIN_FABS(p.z) - half_extents.z;
    double outside = puffkin_hypot(
        puffkin_hypot(puffkin_fmax(qx, 0.0), puffkin_fmax(qy, 0.0)),
        puffkin_fmax(qz, 0.0)
    );
    double inside = puffkin_fmin(puffkin_fmax(qx, puffkin_fmax(qy, qz)), 0.0);
    return outside + inside;
}

static inline double puffkin_sd_smooth_union(double d1, double d2, double k) {
    PUFFKIN__NO_FMA
    if (d1 != d1 || d2 != d2 || k != k) {
        return d1 + d2 + k;
    }
    double d = puffkin_fmin(d1, d2);
    if (k <= 0.0) {
        return d;
    }
    if (d1 == d2 && puffkin_isinf(d1)) {
        return d1;
    }
    double gap = PUFFKIN_FABS(d1 - d2);
    if (gap >= k) {
        return d;
    }
    if (puffkin_isinf(k)) {
        return -k;
    }
    double overlap = k - gap;
    return d - 0.25 * (overlap / k) * overlap;
}

static inline double puffkin_vec3_dot(puffkin_vec3 a, puffkin_vec3 b) {
    PUFFKIN__NO_FMA
    return a.x * b.x + a.y * b.y + a.z * b.z;
}

static inline double puffkin_vec3_length(puffkin_vec3 v) {
    return puffkin_hypot(puffkin_hypot(v.x, v.y), v.z);
}

static inline puffkin_vec3 puffkin_vec3_sub(puffkin_vec3 a, puffkin_vec3 b) {
    puffkin_vec3 r;
    r.x = a.x - b.x;
    r.y = a.y - b.y;
    r.z = a.z - b.z;
    return r;
}

static inline puffkin_vec3 puffkin_vec3_scale(puffkin_vec3 v, double s) {
    puffkin_vec3 r;
    r.x = v.x * s;
    r.y = v.y * s;
    r.z = v.z * s;
    return r;
}

static inline int puffkin_isnormal(double x) {
    double a = PUFFKIN_FABS(x);
    return a >= DBL_MIN && a <= DBL_MAX;
}

/* x = m * 2^e with |m| in [0.5, 1), for finite nonzero x. */
static inline double puffkin_frexp(double x, int *e) {
    uint64_t sign = puffkin__f64_to_bits(x) & UINT64_C(0x8000000000000000);
    int scale = 0;
    double a = PUFFKIN_FABS(x);
    if (a < DBL_MIN) {
        a *= puffkin_pow2i(54);
        scale = -54;
    }
    uint64_t u = puffkin__f64_to_bits(a);
    *e = (int)((u >> 52) & 0x7FFu) - 1022 + scale;
    u = sign | (u & UINT64_C(0x000FFFFFFFFFFFFF)) | UINT64_C(0x3FE0000000000000);
    return puffkin__bits_to_f64(u);
}

/* Approximate signed distance to an axis-aligned ellipsoid with radii r (NaN unless all > 0). */
static inline double puffkin_sd_ellipsoid(puffkin_vec3 p, puffkin_vec3 r) {
    if (!(r.x > 0.0 && r.y > 0.0 && r.z > 0.0)) {
        return puffkin__bits_to_f64(UINT64_C(0x7FF8000000000000));
    }
    p.x = PUFFKIN_FABS(p.x);
    p.y = PUFFKIN_FABS(p.y);
    p.z = PUFFKIN_FABS(p.z);
    if (p.x == 0.0 && p.y == 0.0 && p.z == 0.0) {
        return -puffkin_fmin(puffkin_fmin(r.x, r.y), r.z);
    }
    puffkin_vec3 q = {p.x / r.x, p.y / r.y, p.z / r.z};
    puffkin_vec3 q2 = {q.x / r.x, q.y / r.y, q.z / r.z};
    double k0 = puffkin_vec3_length(q);
    double k1 = puffkin_vec3_length(q2);
    if (puffkin_isnormal(k0) && puffkin_isnormal(k1)) {
        return (k0 / k1) * (k0 - 1.0);
    }
    if ((puffkin_isinf(p.x) || puffkin_isinf(p.y) || puffkin_isinf(p.z)) &&
        puffkin_isfinite(r.x) && puffkin_isfinite(r.y) && puffkin_isfinite(r.z) &&
        p.x == p.x && p.y == p.y && p.z == p.z) {
        return puffkin__bits_to_f64(UINT64_C(0x7FF0000000000000));
    }
    if (!puffkin_isfinite(p.x) || !puffkin_isfinite(p.y) || !puffkin_isfinite(p.z) ||
        !puffkin_isfinite(r.x) || !puffkin_isfinite(r.y) || !puffkin_isfinite(r.z)) {
        return puffkin__bits_to_f64(UINT64_C(0x7FF8000000000000));
    }

    /* The estimate is the distance to the supporting plane with normal p / r^2. When a squared
     * inverse radius leaves the double range, rebuild that direction from split exponents
     * (numerically equivalent to Rust's ln/exp fallback rather than bit-exact). */
    double pc[3] = {p.x, p.y, p.z};
    double rc[3] = {r.x, r.y, r.z};
    double mant[3];
    int exps[3];
    int max_exp = 0;
    int have_max = 0;
    for (int i = 0; i < 3; ++i) {
        if (pc[i] == 0.0) {
            mant[i] = 0.0;
            exps[i] = 0;
            continue;
        }
        int ep;
        int er;
        double mp = puffkin_frexp(pc[i], &ep);
        double mr = puffkin_frexp(rc[i], &er);
        mant[i] = mp / (mr * mr);
        exps[i] = ep - 2 * er;
        if (!have_max || exps[i] > max_exp) {
            max_exp = exps[i];
            have_max = 1;
        }
    }
    double nc[3];
    for (int i = 0; i < 3; ++i) {
        int k = exps[i] - max_exp;
        nc[i] = mant[i] == 0.0 ? 0.0 : mant[i] * puffkin_pow2i(k < -1080 ? -1080 : k);
    }
    puffkin_vec3 normal = {nc[0], nc[1], nc[2]};
    puffkin_vec3 unit = puffkin_vec3_scale(normal, 1.0 / puffkin_vec3_length(normal));
    puffkin_vec3 extent = {r.x * unit.x, r.y * unit.y, r.z * unit.z};
    return puffkin_vec3_dot(p, unit) - puffkin_vec3_length(extent);
}

static inline double puffkin_segment_parameter(puffkin_vec3 offset, puffkin_vec3 segment) {
    PUFFKIN__NO_FMA
    double scale = puffkin_fmax(
        puffkin_fmax(PUFFKIN_FABS(segment.x), PUFFKIN_FABS(segment.y)), PUFFKIN_FABS(segment.z)
    );
    if (scale == 0.0) {
        return 0.0;
    }
    puffkin_vec3 direction = {segment.x / scale, segment.y / scale, segment.z / scale};
    double offset_scale = puffkin_fmax(
        puffkin_fmax(PUFFKIN_FABS(offset.x), PUFFKIN_FABS(offset.y)), PUFFKIN_FABS(offset.z)
    );
    if (offset_scale == 0.0) {
        return 0.0;
    }
    puffkin_vec3 scaled_offset = {
        offset.x / offset_scale, offset.y / offset_scale, offset.z / offset_scale
    };
    double proj = puffkin_vec3_dot(scaled_offset, direction) /
                  puffkin_vec3_dot(direction, direction);
    if (proj <= 0.0) {
        return 0.0;
    }
    double ratio = offset_scale / scale;
    if (ratio >= 1.0 / proj) {
        return 1.0;
    }
    return puffkin_clamp_f64(ratio * proj, 0.0, 1.0);
}

static inline int puffkin__vec3_isfinite(puffkin_vec3 v) {
    return puffkin_isfinite(v.x) && puffkin_isfinite(v.y) && puffkin_isfinite(v.z);
}

/* Signed distance to a capsule segment from a to b with radius. */
static inline double puffkin_sd_capsule(puffkin_vec3 p, puffkin_vec3 a, puffkin_vec3 b,
                                        double radius) {
    PUFFKIN__NO_FMA
    puffkin_vec3 pa = puffkin_vec3_sub(p, a);
    puffkin_vec3 ba = puffkin_vec3_sub(b, a);
    if ((!puffkin__vec3_isfinite(pa) || !puffkin__vec3_isfinite(ba)) &&
        puffkin__vec3_isfinite(a) && puffkin__vec3_isfinite(b) && puffkin__vec3_isfinite(p)) {
        return 2.0 * puffkin_sd_capsule(puffkin_vec3_scale(p, 0.5), puffkin_vec3_scale(a, 0.5),
                                       puffkin_vec3_scale(b, 0.5), radius * 0.5);
    }
    double h = puffkin_segment_parameter(pa, ba);
    if (h == 1.0) {
        return puffkin_vec3_length(puffkin_vec3_sub(p, b)) - radius;
    }
    return puffkin_vec3_length(puffkin_vec3_sub(pa, puffkin_vec3_scale(ba, h))) - radius;
}

/* Heightmaps (indexed x * 16 + z). */

static inline double puffkin__heightmap_first_difference(const int32_t heights[256], size_t i,
                                                         size_t fixed, int along_x) {
#define PUFFKIN__H(k) ((double)heights[along_x ? (k) * 16u + fixed : fixed * 16u + (k)])
    if (i == 0u) {
        return -1.5 * PUFFKIN__H(0u) + 2.0 * PUFFKIN__H(1u) - 0.5 * PUFFKIN__H(2u);
    }
    if (i == 15u) {
        return 1.5 * PUFFKIN__H(15u) - 2.0 * PUFFKIN__H(14u) + 0.5 * PUFFKIN__H(13u);
    }
    return (PUFFKIN__H(i + 1u) - PUFFKIN__H(i - 1u)) * 0.5;
#undef PUFFKIN__H
}

/* Slope magnitude sqrt((dh/dx)^2 + (dh/dz)^2) at (x, z), x and z clamped to 0..15. */
static inline double puffkin_heightmap_slope(const int32_t heights[256], size_t x, size_t z) {
    if (x > 15u) x = 15u;
    if (z > 15u) z = 15u;
    double dx = puffkin__heightmap_first_difference(heights, x, z, 1);
    double dz = puffkin__heightmap_first_difference(heights, z, x, 0);
    return puffkin_hypot(dx, dz);
}

#ifdef __cplusplus
}
#endif

#undef PUFFKIN__NO_FMA

#endif
