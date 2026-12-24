/*
 * Puffkin worldgen worker ABI (core wasm32, imports from module "puffkin").
 *
 * x/z are 0..15 in the center chunk, dx/dz are -16..31 from its origin, y is world Y.
 * A pointer range outside linear memory traps. Functions taking (out, cap) return the full
 * length and write at most cap elements. Error statuses are negative and -(status + 1) bytes
 * of the message were written to err.
 */
#ifndef PUFFKIN_WORLDGEN_H
#define PUFFKIN_WORLDGEN_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#if defined(__wasm__)
#define PUFFKIN_IMPORT(name) __attribute__((import_module("puffkin"), import_name(#name)))
#define PUFFKIN_EXPORT(name) __attribute__((export_name(#name)))
#else
#define PUFFKIN_IMPORT(name)
#define PUFFKIN_EXPORT(name)
#endif

typedef uint16_t puffkin_block_state_t;

typedef enum {
    PUFFKIN_PHASE_BIOMES = 0,
    PUFFKIN_PHASE_NOISE = 1,
    PUFFKIN_PHASE_SURFACE = 2,
    PUFFKIN_PHASE_CARVERS = 3,
    PUFFKIN_PHASE_FEATURES = 4,
} puffkin_phase;

typedef enum {
    PUFFKIN_HEIGHTMAP_WORLD_SURFACE = 0,
    PUFFKIN_HEIGHTMAP_OCEAN_FLOOR = 1,
    PUFFKIN_HEIGHTMAP_MOTION_BLOCKING = 2,
    PUFFKIN_HEIGHTMAP_MOTION_BLOCKING_NO_LEAVES = 3,
} puffkin_heightmap_kind;

typedef enum {
    PUFFKIN_ROTATION_NONE = 0,
    PUFFKIN_ROTATION_CLOCKWISE_90 = 1,
    PUFFKIN_ROTATION_CLOCKWISE_180 = 2,
    PUFFKIN_ROTATION_COUNTERCLOCKWISE_90 = 3,
} puffkin_rotation;

typedef enum {
    PUFFKIN_MIRROR_NONE = 0,
    PUFFKIN_MIRROR_LEFT_RIGHT = 1,
    PUFFKIN_MIRROR_FRONT_BACK = 2,
} puffkin_mirror;

typedef enum {
    PUFFKIN_LOG_TRACE = 0,
    PUFFKIN_LOG_DEBUG = 1,
    PUFFKIN_LOG_INFO = 2,
    PUFFKIN_LOG_WARN = 3,
    PUFFKIN_LOG_ERROR = 4,
} puffkin_log_level;

typedef struct {
    uint8_t x;
    uint8_t z;
    puffkin_block_state_t state_id;
    int32_t y;
} puffkin_block_entry;

typedef struct {
    int8_t dx;
    int8_t dz;
    puffkin_block_state_t state_id;
    int32_t y;
} puffkin_neighbor_block_entry;

typedef struct {
    int32_t x;
    int32_t y;
    int32_t z;
} puffkin_spawn_position;

/* 256 values indexed x * 16 + z. */
typedef struct {
    int32_t y[256];
} puffkin_heightmap;

/* 4096 states ordered local_y * 256 + z * 16 + x. */
typedef struct {
    puffkin_block_state_t states[4096];
} puffkin_section_blocks;

/* Exports. Only memory and wg_generate_phase are required. wg_alloc is only needed when the
 * worker receives non-empty config bytes.
 * A trap disables the worker until restart; running out of fuel only fails that phase of that
 * chunk. Phases with a vanilla generator fall back to it; the others are skipped and the chunks
 * are saved without them. */

PUFFKIN_EXPORT(wg_alloc) void *wg_alloc(size_t size, size_t align);
/* config comes from wg_alloc(len, 1), or is null when len is 0. The guest owns it. */
PUFFKIN_EXPORT(wg_init) void wg_init(int64_t seed, uint8_t *config, size_t len);
PUFFKIN_EXPORT(wg_generate_phase) void wg_generate_phase(puffkin_phase phase);
/* Return a pointer to a static puffkin_spawn_position (read immediately by the host),
 * or NULL for the default spawn. */
PUFFKIN_EXPORT(wg_find_spawn_position)
const puffkin_spawn_position *wg_find_spawn_position(void);
/* INT64_MIN keeps vanilla's estimate. */
PUFFKIN_EXPORT(wg_structure_surface) int64_t wg_structure_surface(int32_t x, int32_t z);
/* -1 keeps the vanilla biome source. */
PUFFKIN_EXPORT(wg_structure_biome) int32_t wg_structure_biome(int32_t x, int32_t y, int32_t z);

/* Imports. Block state lookups return -1 when not found. */

PUFFKIN_IMPORT(log) void puffkin_log(puffkin_log_level level, const char *msg, size_t len);

PUFFKIN_IMPORT(get_default_block_state)
int32_t puffkin_get_default_block_state(const char *name, size_t name_len);
/* props is "key=value,key=value". */
PUFFKIN_IMPORT(resolve_block_state)
int32_t puffkin_resolve_block_state(const char *name, size_t name_len, const char *props,
                                    size_t props_len);
PUFFKIN_IMPORT(is_block_in_tag)
bool puffkin_is_block_in_tag(puffkin_block_state_t state_id, const char *tag, size_t tag_len);
PUFFKIN_IMPORT(rotate_block_state)
int32_t puffkin_rotate_block_state(puffkin_block_state_t state_id, puffkin_rotation rotation);
PUFFKIN_IMPORT(mirror_block_state)
int32_t puffkin_mirror_block_state(puffkin_block_state_t state_id, puffkin_mirror mirror);

PUFFKIN_IMPORT(get_x) int32_t puffkin_get_x(void);
PUFFKIN_IMPORT(get_z) int32_t puffkin_get_z(void);
PUFFKIN_IMPORT(get_min_y) int32_t puffkin_get_min_y(void);
PUFFKIN_IMPORT(get_height) uint32_t puffkin_get_height(void);
PUFFKIN_IMPORT(get_sea_level) int32_t puffkin_get_sea_level(void);
PUFFKIN_IMPORT(get_dimension) size_t puffkin_get_dimension(char *out, size_t cap);

/* Runs at most once per phase. */
PUFFKIN_IMPORT(run_vanilla) bool puffkin_run_vanilla(void);
PUFFKIN_IMPORT(sample_vanilla_biome_id)
int32_t puffkin_sample_vanilla_biome_id(int32_t x, int32_t y, int32_t z);
/* INT64_MIN without a vanilla generator. */
PUFFKIN_IMPORT(sample_vanilla_height) int64_t puffkin_sample_vanilla_height(int32_t x, int32_t z);

PUFFKIN_IMPORT(get_block_state_id)
puffkin_block_state_t puffkin_get_block_state_id(uint8_t x, int32_t y, uint8_t z);
PUFFKIN_IMPORT(set_block_state_id)
void puffkin_set_block_state_id(uint8_t x, int32_t y, uint8_t z, puffkin_block_state_t state_id);
PUFFKIN_IMPORT(is_air) bool puffkin_is_air(uint8_t x, int32_t y, uint8_t z);
PUFFKIN_IMPORT(is_solid) bool puffkin_is_solid(uint8_t x, int32_t y, uint8_t z);
PUFFKIN_IMPORT(is_liquid) bool puffkin_is_liquid(uint8_t x, int32_t y, uint8_t z);
PUFFKIN_IMPORT(replace_block)
bool puffkin_replace_block(uint8_t x, int32_t y, uint8_t z, puffkin_block_state_t expected,
                           puffkin_block_state_t new_state);
PUFFKIN_IMPORT(get_top_y) int32_t puffkin_get_top_y(uint8_t x, uint8_t z);
PUFFKIN_IMPORT(get_top_y_by_kind)
int32_t puffkin_get_top_y_by_kind(uint8_t x, uint8_t z, puffkin_heightmap_kind kind);
PUFFKIN_IMPORT(fill_layer) void puffkin_fill_layer(int32_t y, puffkin_block_state_t state_id);
PUFFKIN_IMPORT(fill_cuboid)
void puffkin_fill_cuboid(uint8_t min_x, int32_t min_y, uint8_t min_z, uint8_t max_x, int32_t max_y,
                         uint8_t max_z, puffkin_block_state_t state_id);

PUFFKIN_IMPORT(get_heightmap_by_kind)
size_t puffkin_get_heightmap_by_kind(puffkin_heightmap_kind kind, puffkin_heightmap *out);
/* Ranges taller than the chunk return 0. */
PUFFKIN_IMPORT(get_column_blocks)
size_t puffkin_get_column_blocks(uint8_t x, uint8_t z, int32_t min_y, int32_t max_y,
                                 puffkin_block_state_t *out, size_t cap);
PUFFKIN_IMPORT(set_column_blocks)
void puffkin_set_column_blocks(uint8_t x, uint8_t z, int32_t min_y,
                               const puffkin_block_state_t *states, size_t count);
PUFFKIN_IMPORT(set_blocks_batch)
void puffkin_set_blocks_batch(const puffkin_block_entry *entries, size_t count);
PUFFKIN_IMPORT(get_section_blocks)
size_t puffkin_get_section_blocks(int32_t section_y, puffkin_section_blocks *out);
PUFFKIN_IMPORT(set_section_blocks)
void puffkin_set_section_blocks(int32_t section_y, const puffkin_block_state_t *states,
                                size_t count);

PUFFKIN_IMPORT(get_biome_id) uint8_t puffkin_get_biome_id(uint8_t x, int32_t y, uint8_t z);
PUFFKIN_IMPORT(set_biome_id)
void puffkin_set_biome_id(uint8_t x, int32_t y, uint8_t z, uint8_t biome_id);
PUFFKIN_IMPORT(fill_biome_id) void puffkin_fill_biome_id(uint8_t biome_id);
PUFFKIN_IMPORT(get_biomes_grid) size_t puffkin_get_biomes_grid(uint8_t *out, size_t cap);
PUFFKIN_IMPORT(set_biomes_grid) void puffkin_set_biomes_grid(const uint8_t *biomes, size_t len);

PUFFKIN_IMPORT(set_block_entity_nbt)
int32_t puffkin_set_block_entity_nbt(uint8_t x, int32_t y, uint8_t z, const uint8_t *nbt,
                                     size_t nbt_len, char *err, size_t err_cap);
/* Pass (NULL, 0) for no NBT. */
PUFFKIN_IMPORT(spawn_initial_entity)
int32_t puffkin_spawn_initial_entity(const char *entity_type, size_t entity_type_len, double x,
                                     double y, double z, const uint8_t *nbt, size_t nbt_len,
                                     char *err, size_t err_cap);
/* Returns the number of blocks placed. */
PUFFKIN_IMPORT(place_structure_nbt)
int32_t puffkin_place_structure_nbt(int32_t dx, int32_t y, int32_t dz, const uint8_t *nbt,
                                    size_t nbt_len, puffkin_rotation rotation,
                                    puffkin_mirror mirror, char *err, size_t err_cap);

/* Neighbor access exists only during PUFFKIN_PHASE_FEATURES. */
PUFFKIN_IMPORT(has_neighbor_access) bool puffkin_has_neighbor_access(void);
PUFFKIN_IMPORT(get_neighbor_block)
puffkin_block_state_t puffkin_get_neighbor_block(int8_t dx, int32_t y, int8_t dz);
PUFFKIN_IMPORT(set_neighbor_block)
void puffkin_set_neighbor_block(int8_t dx, int32_t y, int8_t dz, puffkin_block_state_t state_id);
PUFFKIN_IMPORT(set_neighbor_blocks_batch)
void puffkin_set_neighbor_blocks_batch(const puffkin_neighbor_block_entry *entries,
                                       size_t count);

#undef PUFFKIN_IMPORT
#undef PUFFKIN_EXPORT

#ifdef __cplusplus
}
#endif

#endif
