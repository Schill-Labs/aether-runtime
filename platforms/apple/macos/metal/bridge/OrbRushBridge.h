#ifndef AETHER_ORB_RUSH_BRIDGE_H
#define AETHER_ORB_RUSH_BRIDGE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct AetherOrbRush AetherOrbRush;

typedef struct {
    int32_t id;
    float x, y, z, yaw, scale;
} AetherOrbRushEntity;

typedef struct {
    float x, y, z, yaw, pitch;
    float distance;
    int32_t player_id, goal_id;
    bool won;
} AetherOrbRushFrame;

AetherOrbRush *aether_orb_rush_create(void);
void aether_orb_rush_destroy(AetherOrbRush *session);
size_t aether_orb_rush_entity_count(const AetherOrbRush *session);
const char *aether_orb_rush_entity_name(const AetherOrbRush *session, size_t index);

// The session is confined to its owning thread. Names live until destroy.
// Movement bits 0–3 represent W, A, S and D. Look delta is in pixels.
bool aether_orb_rush_step(AetherOrbRush *session, uint8_t down, float seconds,
                         float look_x, float look_y, AetherOrbRushFrame *frame,
                         AetherOrbRushEntity *entities, size_t capacity);

#endif
